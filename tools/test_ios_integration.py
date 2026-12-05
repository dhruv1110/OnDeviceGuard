"""Simulator qualification chooses an available iOS runtime, never a device."""

import json
import pathlib
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import ios_integration
from ios_integration import (
    APPLE_ATTESTATION,
    APPLE_FRAMEWORK,
    FLUTTER_FRAMEWORK,
    INTEGRATION_INPUTS,
    simulator_configuration,
)
from release_common import sha256


class IosRuntimeTests(unittest.TestCase):
    def test_numeric_version_order_ignores_unavailable_and_other_platforms(self):
        def runtime(platform, version, available=True):
            return {
                "identifier": "com.apple.CoreSimulator.SimRuntime." + platform + "-" + version,
                "version": version,
                "isAvailable": available,
                "supportedDeviceTypes": [{"identifier": "phone", "productFamily": "iPhone"}],
            }

        selected, phone = simulator_configuration(
            [
                runtime("iOS", "27.9"),
                runtime("iOS", "27.10"),
                runtime("iOS", "28.0", False),
                runtime("tvOS", "30.0"),
            ]
        )
        self.assertTrue(selected.endswith("iOS-27.10"))
        self.assertEqual(phone, "phone")

    def test_missing_available_ios_runtime_stays_blocked(self):
        with self.assertRaisesRegex(ValueError, "available iOS simulator"):
            simulator_configuration([])

    def test_specialized_runtime_never_gets_an_incompatible_device_type(self):
        specialized = {
            "identifier": "com.apple.CoreSimulator.SimRuntime.iOS-27-2-specialized",
            "version": "27.2",
            "isAvailable": True,
            "supportedDeviceTypes": [{"identifier": "special-phone", "productFamily": "iPhone"}],
        }
        self.assertEqual(
            simulator_configuration([specialized]), (specialized["identifier"], "special-phone")
        )


class IosIntegrationOrchestrationTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = pathlib.Path(temporary.name)
        self.output = self.root / "receipt"
        self.fingerprint = "candidate-source"
        self.device = "11111111-1111-1111-1111-111111111111"
        self.framework_file = "ios-arm64_x86_64-simulator/libguard.a"
        for folder in (APPLE_FRAMEWORK, FLUTTER_FRAMEWORK):
            library = self.root / folder / self.framework_file
            library.parent.mkdir(parents=True)
            library.write_bytes(b"synthetic native candidate")
        for name in INTEGRATION_INPUTS:
            path = self.root / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text("synthetic integration input")
        self.attestation = self.root / APPLE_ATTESTATION
        self.attestation.write_text(
            json.dumps(
                {
                    "sourceFingerprint": self.fingerprint,
                    "artifacts": {
                        str(APPLE_FRAMEWORK / self.framework_file): sha256(
                            self.root / APPLE_FRAMEWORK / self.framework_file
                        )
                    },
                }
            )
        )
        self.start_patch(patch.object(ios_integration, "ROOT", self.root))
        self.start_patch(
            patch.object(ios_integration, "source_fingerprint", return_value=self.fingerprint)
        )
        self.runtime_response = json.dumps(
            {
                "runtimes": [
                    {
                        "identifier": "com.apple.CoreSimulator.SimRuntime.iOS-27-2",
                        "version": "27.2",
                        "isAvailable": True,
                        "supportedDeviceTypes": [
                            {"identifier": "phone", "productFamily": "iPhone"}
                        ],
                    }
                ]
            }
        )
        self.discovery = self.start_patch(
            patch.object(
                ios_integration.subprocess,
                "check_output",
                side_effect=[self.runtime_response, self.device],
            )
        )
        self.commands = self.start_patch(
            patch.object(ios_integration.subprocess, "run", side_effect=self.execute)
        )
        self.start_patch(patch("builtins.print"))

    def start_patch(self, patcher):
        self.addCleanup(patcher.stop)
        return patcher.start()

    def execute(self, command, **kwargs):
        if command[0] != "xcrun":
            kwargs["stdout"].write("Synthetic integration completed.\n")
        return subprocess.CompletedProcess(command, 0)

    def run_integration(self):
        return ios_integration.run(pathlib.Path("flutter"), self.output)

    def report(self):
        return json.loads((self.output / "report.json").read_text())

    def operations(self):
        return [
            call.args[0][2] for call in self.commands.call_args_list if call.args[0][0] == "xcrun"
        ]

    def test_receipt_binds_both_framework_copies_and_exact_test_inputs(self):
        self.assertTrue(self.run_integration())
        report = self.report()
        self.assertEqual(report["appleBuildAttestationSha256"], sha256(self.attestation))
        self.assertEqual(
            report["integrationInputSha256"],
            {name: sha256(self.root / name) for name in INTEGRATION_INPUTS},
        )
        self.assertTrue(report["artifactAndInputRecheckPassed"])
        self.assertTrue(report["cleanupPassed"])
        self.assertEqual(self.operations(), ["boot", "bootstatus", "shutdown", "delete"])
        for call in self.discovery.call_args_list + self.commands.call_args_list:
            self.assertGreater(call.kwargs["timeout"], 0)
        for call in self.commands.call_args_list:
            if call.args[0][0] == "xcrun":
                self.assertIn(self.device, call.args[0])

    def test_output_setup_failure_still_deletes_the_created_simulator(self):
        with patch.object(pathlib.Path, "mkdir", side_effect=PermissionError("setup failed")):
            with self.assertRaisesRegex(PermissionError, "setup failed"):
                self.run_integration()
        self.assertEqual(self.operations(), ["shutdown", "delete"])

    def test_shutdown_timeout_still_attempts_delete_and_cannot_pass(self):
        def execute(command, **kwargs):
            if command[0] == "xcrun" and command[2] == "shutdown":
                raise subprocess.TimeoutExpired(command, kwargs["timeout"])
            return self.execute(command, **kwargs)

        self.commands.side_effect = execute
        self.assertFalse(self.run_integration())
        self.assertEqual(self.operations()[-2:], ["shutdown", "delete"])
        self.assertEqual(self.report()["cleanupErrorTypes"], ["TimeoutExpired"])

    def test_cleanup_failures_preserve_the_original_boot_error(self):
        original = subprocess.CalledProcessError(1, ["xcrun", "simctl", "boot", self.device])

        def execute(command, **kwargs):
            if command[2] == "boot":
                raise original
            raise subprocess.TimeoutExpired(command, kwargs["timeout"])

        self.commands.side_effect = execute
        with self.assertRaises(subprocess.CalledProcessError) as raised:
            self.run_integration()
        self.assertIs(raised.exception, original)
        self.assertEqual(self.operations(), ["boot", "shutdown", "delete"])
        self.assertEqual(len(original.__notes__), 2)

    def test_integration_timeout_still_cleans_up_the_owned_simulator(self):
        def execute(command, **kwargs):
            if command[0] != "xcrun":
                raise subprocess.TimeoutExpired(command, kwargs["timeout"])
            return self.execute(command, **kwargs)

        self.commands.side_effect = execute
        with self.assertRaises(subprocess.TimeoutExpired):
            self.run_integration()
        self.assertEqual(self.operations()[-2:], ["shutdown", "delete"])

    def test_creation_timeout_has_no_valid_device_to_clean_up(self):
        self.discovery.side_effect = [
            self.runtime_response,
            subprocess.TimeoutExpired(["xcrun", "simctl", "create"], 60),
        ]
        with self.assertRaises(subprocess.TimeoutExpired):
            self.run_integration()
        self.commands.assert_not_called()

    def test_canonical_native_candidate_mismatch_blocks_before_simulator_creation(self):
        (self.root / APPLE_FRAMEWORK / self.framework_file).write_bytes(b"changed native library")
        with self.assertRaisesRegex(ValueError, "Apple SDK artifact changed"):
            self.run_integration()
        self.discovery.assert_not_called()

    def test_flutter_native_copy_mismatch_blocks_before_simulator_creation(self):
        (self.root / FLUTTER_FRAMEWORK / self.framework_file).write_bytes(b"changed copied library")
        with self.assertRaisesRegex(ValueError, "Flutter Apple SDK artifact changed"):
            self.run_integration()
        self.discovery.assert_not_called()

    def test_unattested_flutter_file_blocks_before_simulator_creation(self):
        (self.root / FLUTTER_FRAMEWORK / "extra-library").write_bytes(b"unattested")
        with self.assertRaisesRegex(ValueError, "Unexpected or missing Flutter Apple SDK files"):
            self.run_integration()
        self.discovery.assert_not_called()

    def test_stale_source_attestation_blocks_before_simulator_creation(self):
        report = json.loads(self.attestation.read_text())
        report["sourceFingerprint"] = "old source"
        self.attestation.write_text(json.dumps(report))
        with self.assertRaisesRegex(ValueError, "Apple SDK source is stale"):
            self.run_integration()
        self.discovery.assert_not_called()

    def test_artifact_change_during_execution_cannot_pass(self):
        def execute(command, **kwargs):
            if command[0] != "xcrun":
                (self.root / FLUTTER_FRAMEWORK / self.framework_file).write_bytes(b"replaced")
            return self.execute(command, **kwargs)

        self.commands.side_effect = execute
        self.assertFalse(self.run_integration())
        self.assertFalse(self.report()["artifactAndInputRecheckPassed"])

    def test_test_and_fixture_changes_during_execution_cannot_pass(self):
        def execute(command, **kwargs):
            if command[0] != "xcrun":
                for name in INTEGRATION_INPUTS:
                    (self.root / name).write_text("changed test input")
            return self.execute(command, **kwargs)

        self.commands.side_effect = execute
        self.assertFalse(self.run_integration())
        self.assertFalse(self.report()["artifactAndInputRecheckPassed"])

    def test_attestation_change_during_execution_cannot_pass(self):
        def execute(command, **kwargs):
            if command[0] != "xcrun":
                self.attestation.write_text(self.attestation.read_text() + "\n")
            return self.execute(command, **kwargs)

        self.commands.side_effect = execute
        self.assertFalse(self.run_integration())
        self.assertFalse(self.report()["artifactAndInputRecheckPassed"])

    def test_source_change_during_execution_cannot_pass(self):
        with patch.object(
            ios_integration, "source_fingerprint", side_effect=[self.fingerprint, "new source"]
        ):
            self.assertFalse(self.run_integration())
        self.assertFalse(self.report()["passed"])


if __name__ == "__main__":
    unittest.main()
