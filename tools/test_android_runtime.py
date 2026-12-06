"""Qualification must distinguish runtime evidence from physical-device claims."""

import hashlib
import pathlib
import tempfile
import unittest
import zipfile
from unittest import mock

from android_runtime import (
    PACKAGE,
    Android,
    Process,
    ProcessLost,
    button_center,
    check_target,
    crash_summary,
    device_class,
    exercise_app,
    package_process,
    redaction_visible,
    run_smoke,
    target_crash_logs,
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
        xml = '<hierarchy><node enabled="true" text="Check text" bounds="[10,20][110,80]"/></hierarchy>'
        self.assertEqual(button_center(xml, "Check text"), (60, 50))
        self.assertIsNone(button_center(xml, "Cancel"))
        self.assertFalse(redaction_visible(xml))
        terminal = '<hierarchy><node content-desc="complete / redact&#10;[REDACTED_PAYMENT_CARD]"/></hierarchy>'
        self.assertTrue(redaction_visible(terminal))
        self.assertIsNone(
            button_center(xml.replace('enabled="true"', 'enabled="false"'), "Check text")
        )

    def test_invalid_bounds_do_not_generate_input_events(self):
        for bounds in ["[50,20][10,80]", "[0,0][20000,30]", "invalid"]:
            xml = (
                f'<hierarchy><node enabled="true" text="Check text" bounds="{bounds}"/></hierarchy>'
            )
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

    def test_full_process_name_is_required_and_unique(self):
        table = f"PID UID NAME\n12 10123 {PACKAGE}\n13 10124 {PACKAGE}:worker\n"
        self.assertEqual(package_process(table), Process(12, 10123))
        for invalid in [table.replace(PACKAGE, PACKAGE[:15]), table + table, "PID UID NAME"]:
            with self.assertRaises(ValueError):
                package_process(invalid)

    def test_only_the_victim_crash_is_retained_and_console_has_no_message(self):
        logs = (
            f"F/DEBUG ( 90): pid: 12, tid: 12, >>> {PACKAGE} <<<\n"
            "F/DEBUG ( 90): signal 6 (SIGABRT), private text\n"
            "F/DEBUG ( 90): #00 pc 0000000000001234 /data/app/libfoo.so (private text)\n"
            "E/AndroidRuntime( 91): Process: other.package, PID: 14\n"
            "E/AndroidRuntime( 91): java.lang.IllegalStateException: private text"
        )
        selected = target_crash_logs(logs, 12)
        self.assertNotIn("other.package", selected)
        self.assertEqual(target_crash_logs(logs, 13), "")
        summary = crash_summary(selected)
        self.assertEqual(summary["signals"], ["6"])
        self.assertEqual(
            summary["nativeFrames"], [{"pc": "0000000000001234", "module": "libfoo.so"}]
        )
        self.assertNotIn("private text", str(summary))

    def exercise(self, processes, logs=""):
        android = mock.Mock()
        android.process.side_effect = processes
        ready = (
            '<hierarchy><node enabled="true" text="Check text" bounds="[0,0][20,20]"/></hierarchy>'
        )
        terminal = ready.replace(
            "</hierarchy>", '<node text="complete / redact [REDACTED_PAYMENT_CARD]"/></hierarchy>'
        )
        android.ui.side_effect = [ready, terminal]
        android.run.side_effect = lambda *args: (
            logs if args[0] == "logcat" and "--pid=12" in args else ""
        )
        report = {}
        with (
            tempfile.TemporaryDirectory() as folder,
            mock.patch("android_runtime.ROOT", pathlib.Path(folder)),
        ):
            try:
                exercise_app(android, report)
            finally:
                saved = pathlib.Path(folder) / ".local/qualification/android-runtime-logs/app.log"
                self.saved_logs = saved.read_text() if saved.exists() else None
                self.report = report
        return report

    def test_cleanup_and_original_process_must_survive(self):
        self.assertTrue(self.exercise([Process(12, 10123, "100")] * 5)["handleCleanupCompleted"])
        for replacement in [
            Process(13, 10123, "101"),
            Process(12, 10123, "101"),
            ValueError("gone"),
        ]:
            with self.assertRaises(ProcessLost):
                self.exercise([Process(12, 10123, "100")] * 2 + [replacement], "old process log")
            self.assertEqual(self.saved_logs, "old process log")
            self.assertNotIn("releaseAppRedactionPassed", self.report)

    def test_marker_leaks_fail_even_with_successful_ui(self):
        with self.assertRaisesRegex(ValueError, "Synthetic input"):
            self.exercise([Process(12, 10123)] * 5, "4111111111111111")
        self.assertEqual(self.report["appLogSyntheticMarkerHits"], 1)

    def test_app_fatal_log_fails_without_a_complete_crash_buffer_record(self):
        for log in [
            "F/libc (12): Fatal signal 11 (SIGSEGV)",
            "E/AndroidRuntime (12): FATAL EXCEPTION: main",
        ]:
            with self.assertRaisesRegex(ValueError, "crash record"):
                self.exercise([Process(12, 10123)] * 5, log)
            self.assertTrue(self.report["appFatalCrashRecordObserved"])

    def test_setup_failure_invalidates_an_old_success_receipt(self):
        with tempfile.TemporaryDirectory() as folder:
            root = pathlib.Path(folder)
            output = root / "report.json"
            output.write_text('{"passed": true}')
            with mock.patch("android_runtime.source_fingerprint", return_value="test"):
                with self.assertRaises(FileNotFoundError):
                    run_smoke(
                        root / "adb",
                        "emulator-5584",
                        root / "app.apk",
                        output,
                        root / "missing.json",
                    )
            self.assertIn('"passed": false', output.read_text())

    def test_stale_ui_dump_is_deleted_before_capture_and_after_read(self):
        android = Android(pathlib.Path("adb"), "emulator-5584")
        path = "/sdcard/ondeviceguard-smoke.xml"
        with mock.patch.object(
            android, "run", side_effect=["", "", ValueError("no fresh dump"), ""]
        ) as run:
            with self.assertRaisesRegex(ValueError, "no fresh dump"):
                android.ui()
            self.assertEqual(
                run.call_args_list,
                [
                    mock.call("shell", "rm", "-f", path),
                    mock.call("shell", "uiautomator", "dump", path),
                    mock.call("shell", "cat", path),
                    mock.call("shell", "rm", "-f", path),
                ],
            )

    def test_failed_pid_log_does_not_skip_crash_capture_or_replace_process_loss(self):
        android = mock.Mock()
        android.process.side_effect = [Process(12, 10123), ValueError("gone")]

        def command(*args):
            if "--pid=12" in args:
                raise ValueError("app logs unavailable")
            return ""

        android.run.side_effect = command
        report = {}
        with (
            tempfile.TemporaryDirectory() as folder,
            mock.patch("android_runtime.ROOT", pathlib.Path(folder)),
        ):
            with self.assertRaises(ProcessLost):
                exercise_app(android, report)
        android.run.assert_any_call("logcat", "-b", "crash", "-d", "-t", "300", "-v", "brief")
        self.assertFalse(report["appLogInspectionCompleted"])
        self.assertEqual(report["logCollectionErrors"], ["ValueError"])


if __name__ == "__main__":
    unittest.main()
