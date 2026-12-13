"""Keep simulator timeouts bounded, private and fail-closed."""

import json
import pathlib
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import host_privacy


class HostLogTests(unittest.TestCase):
    def setUp(self):
        self.now = 0
        clock = patch.object(host_privacy, "time")
        self.addCleanup(clock.stop)
        fake = clock.start()
        fake.monotonic.side_effect = lambda: self.now
        fake.sleep.side_effect = self.advance

    def advance(self, seconds):
        self.now += seconds

    def test_slow_log_read_rechecks_the_same_pid_from_launch(self):
        self.now = 220
        attempts = []

        def read(args, *, timeout):
            attempts.append(args)
            if len(attempts) == 1:
                self.advance(timeout)
                raise subprocess.TimeoutExpired(args, timeout, output=b"ODG_HOST_CORPUS_PASSED")
            return b"ODG_HOST_CORPUS_FAILED"

        with patch.object(host_privacy, "command", side_effect=read):
            logs = host_privacy.ios_corpus_logs("device", 123, 0)
        self.assertEqual(logs, "ODG_HOST_CORPUS_FAILED")
        self.assertEqual(len(attempts), 2)
        for args in attempts:
            self.assertEqual(args[:6], ["xcrun", "simctl", "spawn", "device", "log", "show"])
            self.assertEqual(args[-1], "processID == 123")
        last = attempts[-1]
        self.assertGreater(int(last[last.index("--last") + 1][:-1]), self.now)

    def test_missing_or_partial_logs_cannot_pass_or_extend_the_deadline(self):
        def timeout_read(args, *, timeout):
            self.advance(timeout)
            raise subprocess.TimeoutExpired(args, timeout, output=b"ODG_HOST_CORPUS_PASSED")

        for read in (timeout_read, lambda *args, **kwargs: b"[]"):
            with self.subTest(read=read), patch.object(host_privacy, "command", side_effect=read):
                self.now = 0
                with self.assertRaises(subprocess.TimeoutExpired):
                    host_privacy.ios_corpus_logs("device", 123, 0)
                self.assertEqual(self.now, 240)


class PrivacyReceiptTests(unittest.TestCase):
    def test_boot_timeout_identifies_stage_without_disclosing_command_or_output(self):
        device = "11111111-1111-1111-1111-111111111111"

        def command(args, **kwargs):
            if args[1:3] == ["simctl", "list"]:
                return b'{"runtimes":[]}'
            if args[1:3] == ["simctl", "create"]:
                return device.encode()
            if args[1:3] == ["simctl", "bootstatus"]:
                raise subprocess.TimeoutExpired(
                    ["private-command"], kwargs["timeout"], output=b"private-output"
                )
            return b"synthetic"

        with (
            tempfile.TemporaryDirectory() as tmp,
            patch.object(host_privacy, "OUT", pathlib.Path(tmp)),
            patch.object(host_privacy, "command", side_effect=command),
            patch.object(host_privacy, "source_fingerprint", return_value="fingerprint"),
            patch.object(host_privacy, "verified_inputs"),
            patch.object(host_privacy, "simulator_configuration", return_value=("iOS", "phone")),
            patch.object(
                host_privacy.subprocess, "run", return_value=subprocess.CompletedProcess([], 0)
            ),
            patch.object(host_privacy, "cleanup_simulator", return_value=[]) as cleanup,
            patch("builtins.print") as emit,
        ):
            self.assertFalse(host_privacy.ios("flutter"))
            receipt = (pathlib.Path(tmp) / "ios.json").read_text()
        cleanup.assert_called_once_with(device)
        report = json.loads(receipt)
        self.assertFalse(report["passed"])
        self.assertFalse(report["positiveControlPassed"])
        self.assertFalse(report["logInspectionCompleted"])
        self.assertTrue(report["cleanupPassed"])
        self.assertEqual(report["failureStage"], "wait-for-boot")
        self.assertEqual(report["failureType"], "TimeoutExpired")
        self.assertEqual(report["timeoutSeconds"], 480)
        self.assertNotIn("private-", receipt)
        self.assertNotIn("private-", str(emit.call_args_list))
