"""Qualification must distinguish runtime evidence from physical-device claims."""

import hashlib
import pathlib
import tempfile
import unittest
import zipfile

from android_runtime import (
    button_center,
    check_target,
    device_class,
    redaction_visible,
    verify_candidate,
)


class AndroidRuntimeTests(unittest.TestCase):
    def test_emulator_classification_uses_both_signals(self):
        self.assertEqual(device_class({"ro.kernel.qemu": "1"}), "emulator")
        self.assertEqual(device_class({"ro.boot.qemu.avd_name": "test"}), "emulator")
        self.assertEqual(device_class({"ro.kernel.qemu": "0"}), "physical")

    def test_4k_runtime_cannot_pass_a_16k_check(self):
        with self.assertRaisesRegex(ValueError, "actual 16 KB"):
            check_target({"ro.kernel.qemu": "1", "ro.product.cpu.abi": "arm64-v8a"}, 4096, False)

    def test_physical_device_is_never_selected_implicitly(self):
        properties = {"ro.kernel.qemu": "0", "ro.product.cpu.abi": "arm64-v8a"}
        with self.assertRaisesRegex(ValueError, "allow-physical"):
            check_target(properties, 16384, False)
        self.assertEqual(check_target(properties, 16384, True), "physical")

    def test_accessibility_click_and_terminal_result(self):
        xml = '<hierarchy><node text="Check text" bounds="[10,20][110,80]"/></hierarchy>'
        self.assertEqual(button_center(xml, "Check text"), (60, 50))
        self.assertIsNone(button_center(xml, "Cancel"))
        self.assertFalse(redaction_visible(xml))
        terminal = '<hierarchy><node content-desc="complete / redact&#10;[REDACTED_PAYMENT_CARD]"/></hierarchy>'
        self.assertTrue(redaction_visible(terminal))

    def test_invalid_bounds_do_not_generate_input_events(self):
        for bounds in ["[50,20][10,80]", "[0,0][20000,30]", "invalid"]:
            xml = f'<hierarchy><node text="Check text" bounds="{bounds}"/></hierarchy>'
            self.assertIsNone(button_center(xml, "Check text"))

    def test_runtime_uses_the_candidate_engine_not_another_library(self):
        with tempfile.TemporaryDirectory() as folder:
            apk = pathlib.Path(folder) / "example.apk"
            with zipfile.ZipFile(apk, "w") as archive:
                archive.writestr("lib/x86_64/libondevice_guard.so", b"candidate engine")
            digest = hashlib.sha256(b"candidate engine").hexdigest()
            manifest = {"androidNativeHashes": {"x86_64": digest}}
            self.assertEqual(verify_candidate(apk, manifest, "x86_64"), digest)
            manifest["androidNativeHashes"]["x86_64"] = "0" * 64
            with self.assertRaisesRegex(ValueError, "differs from candidate"):
                verify_candidate(apk, manifest, "x86_64")


if __name__ == "__main__":
    unittest.main()
