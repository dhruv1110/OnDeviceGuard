"""Diagnostic qualification must execute core harnesses, even with a Cargo runner."""

import copy
import io
import json
import os
import pathlib
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

import sanitizers

HOST = "aarch64-apple-darwin"
SUMMARY = "test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s\n"


class SanitizerTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = pathlib.Path(temporary.name).resolve()
        self.core = self.root / "crates/engine"
        self.target = self.root / ".tools/sanitizer-target/thread" / HOST
        self.target.mkdir(parents=True)
        for source in ["src/lib.rs", "tests/contract.rs", "tests/extra.rs"]:
            path = self.core / source
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text("// Synthetic source metadata for artifact discovery.\n")
        (self.core / "Cargo.toml").write_text("# Synthetic manifest metadata.\n")
        (self.root / "Cargo.lock").write_text("# Synthetic lockfile.\n")
        self.env = {
            **os.environ,
            "CARGO_TARGET_DIR": str(self.target.parent),
            "CARGO_TARGET_AARCH64_APPLE_DARWIN_RUNNER": "/usr/bin/true",
        }
        patch = mock.patch.object(sanitizers, "ROOT", self.root)
        patch.start()
        self.addCleanup(patch.stop)
        self.unit = self.artifact("ondevice_guard_core", "lib", "src/lib.rs")
        self.contract = self.artifact("contract", "test", "tests/contract.rs")

    def executable(self, name, body=None):
        path = self.target / name
        path.write_text(
            f"#!{sys.executable}\n" + (body if body is not None else f"print({SUMMARY!r})\n")
        )
        path.chmod(0o755)
        return path

    def artifact(self, name, kind, source):
        return {
            "reason": "compiler-artifact",
            "manifest_path": str(self.core / "Cargo.toml"),
            "profile": {"test": True},
            "target": {"name": name, "kind": [kind], "src_path": str(self.core / source)},
            "executable": str(self.executable(name)),
        }

    def messages(self, *artifacts, success=True):
        return "\n".join(
            json.dumps(message)
            for message in [*artifacts, {"reason": "build-finished", "success": success}]
        )

    def discover(self, *artifacts):
        return sanitizers.test_artifacts(self.messages(*artifacts), HOST, self.env)

    def test_build_discovers_and_directly_executes_tests_with_a_noop_runner(self):
        marker = self.root / "executed"
        for event in [self.unit, self.contract]:
            self.executable(
                event["target"]["name"],
                f"from pathlib import Path\n"
                f"with Path({str(marker)!r}).open('a') as stream: stream.write('ran\\n')\n"
                f"print({SUMMARY!r})\n",
            )
        actual_run = subprocess.run

        def run(args, **kwargs):
            if args[0] == str(self.root / "tools/cargo.sh"):
                self.assertIn("--no-run", args)
                self.assertIn("--message-format=json", args)
                self.assertIn("-Zbuild-std", args)
                self.assertIn("+" + sanitizers.TOOLCHAIN, args)
                self.assertGreater(kwargs["timeout"], 0)
                return subprocess.CompletedProcess(
                    args, 0, self.messages(self.unit, self.contract), ""
                )
            self.assertEqual(args[1:], ["--color", "never"])
            # Cargo's runner remains present; it cannot substitute for direct execution.
            self.assertEqual(
                kwargs["env"]["CARGO_TARGET_AARCH64_APPLE_DARWIN_RUNNER"], "/usr/bin/true"
            )
            return actual_run(args, **kwargs)

        with mock.patch.object(sanitizers.subprocess, "run", side_effect=run):
            executions = sanitizers.core_tests(HOST, self.env, io.StringIO())
        self.assertEqual(marker.read_text(), "ran\nran\n")
        self.assertEqual([item["passedTests"] for item in executions], [2, 2])
        self.assertTrue(all(len(item["executableSha256"]) == 64 for item in executions))

    def test_discovery_excludes_non_harness_artifacts_and_includes_extra_core_tests(self):
        dependency = self.artifact("dependency", "test", "tests/extra.rs")
        dependency["manifest_path"] = str(self.root / "dependency/Cargo.toml")
        normal_library = copy.deepcopy(self.unit)
        normal_library["profile"]["test"] = False
        build_script = self.artifact("build_script_build", "custom-build", "build.rs")
        example = self.artifact("benchmark", "example", "examples/benchmark.rs")
        extra = self.artifact("extra", "test", "tests/extra.rs")
        artifacts = self.discover(
            dependency, normal_library, build_script, example, self.unit, extra, self.contract
        )
        self.assertEqual(
            [artifact["target"] for artifact in artifacts],
            ["ondevice_guard_core", "extra", "contract"],
        )

    def test_missing_unit_or_contract_harness_is_rejected(self):
        for events in [[], [self.unit], [self.contract]]:
            with (
                self.subTest(events=events),
                self.assertRaisesRegex(ValueError, "unit and contract"),
            ):
                self.discover(*events)

    def test_cargo_build_must_explicitly_finish_successfully(self):
        for success in [False, "true", None]:
            with self.subTest(success=success), self.assertRaisesRegex(ValueError, "successful"):
                sanitizers.test_artifacts(
                    self.messages(self.unit, self.contract, success=success), HOST, self.env
                )
        with self.assertRaisesRegex(ValueError, "Successful Cargo build"):
            sanitizers.test_artifacts(json.dumps(self.unit), HOST, self.env)

    def test_duplicate_sources_or_executables_are_rejected(self):
        same_executable = copy.deepcopy(self.contract)
        same_executable["executable"] = self.unit["executable"]
        for events in [
            [self.unit, self.contract, self.unit],
            [self.unit, same_executable],
        ]:
            with self.subTest(events=events), self.assertRaisesRegex(ValueError, "Duplicate"):
                self.discover(*events)

    def test_missing_outside_relative_and_symlink_executables_are_rejected(self):
        outside = self.root / "outside"
        outside.write_text("synthetic")
        link = self.target / "link"
        link.symlink_to(self.target / "contract")
        for executable in [None, str(self.target / "missing"), str(outside), "relative", str(link)]:
            event = copy.deepcopy(self.contract)
            event["executable"] = executable
            with self.subTest(executable=executable), self.assertRaises(ValueError):
                self.discover(self.unit, event)

    def test_core_harness_sources_must_belong_to_the_core(self):
        event = copy.deepcopy(self.contract)
        event["target"]["src_path"] = str(self.root / "dependency/tests/contract.rs")
        with self.assertRaisesRegex(ValueError, "Unexpected source"):
            self.discover(self.unit, event)

    def test_malformed_artifact_messages_are_rejected(self):
        for messages in ["not json", "[]"]:
            with self.subTest(messages=messages), self.assertRaises(ValueError):
                sanitizers.test_artifacts(messages, HOST, self.env)
        for key in ["name", "src_path"]:
            event = copy.deepcopy(self.contract)
            del event["target"][key]
            with self.subTest(key=key), self.assertRaises(ValueError):
                self.discover(self.unit, event)

    def test_empty_or_filtered_success_is_not_execution_evidence(self):
        for output in [
            "",
            SUMMARY.replace("2 passed", "0 passed"),
            SUMMARY.replace("0 failed", "1 failed"),
            SUMMARY.replace("0 measured", "1 measured"),
            SUMMARY.replace("0 filtered out", "1 filtered out"),
            SUMMARY + SUMMARY,
        ]:
            with self.subTest(output=output), self.assertRaises(ValueError):
                sanitizers.execution_summary(output)
        self.assertEqual(
            sanitizers.execution_summary(SUMMARY), {"passedTests": 2, "ignoredTests": 0}
        )

    def test_successful_noop_binary_cannot_qualify(self):
        self.executable("contract", "pass\n")
        with self.assertRaisesRegex(ValueError, "libtest summary"):
            sanitizers.execute_tests(
                self.discover(self.unit, self.contract), self.env, io.StringIO()
            )

    def test_nonzero_exit_rejects_even_a_printed_passing_summary(self):
        self.executable("contract", f"print({SUMMARY!r})\nraise SystemExit(1)\n")
        with self.assertRaises(subprocess.CalledProcessError):
            sanitizers.execute_tests(
                self.discover(self.unit, self.contract), self.env, io.StringIO()
            )

    def test_empty_suite_is_rejected(self):
        with self.assertRaisesRegex(ValueError, "No core test"):
            sanitizers.execute_tests([], self.env, io.StringIO())

    def test_suite_execution_is_bounded(self):
        self.executable("ondevice_guard_core", "import time\ntime.sleep(10)\n")
        with self.assertRaises(subprocess.TimeoutExpired):
            sanitizers.execute_tests(
                self.discover(self.unit, self.contract), self.env, io.StringIO(), timeout=0.05
            )

    def test_all_harnesses_share_one_suite_time_budget(self):
        with (
            mock.patch.object(sanitizers.time, "monotonic", side_effect=[10, 11, 18]),
            mock.patch.object(
                sanitizers.subprocess,
                "run",
                return_value=subprocess.CompletedProcess([], 0, SUMMARY, ""),
            ) as run,
        ):
            sanitizers.execute_tests(
                self.discover(self.unit, self.contract), self.env, io.StringIO(), timeout=10
            )
        self.assertEqual([call.kwargs["timeout"] for call in run.call_args_list], [9, 2])

    def test_build_wait_is_bounded(self):
        with mock.patch.object(
            sanitizers.subprocess,
            "run",
            side_effect=subprocess.TimeoutExpired("cargo", sanitizers.BUILD_TIMEOUT_SECONDS),
        ) as run:
            with self.assertRaises(subprocess.TimeoutExpired):
                sanitizers.core_tests(HOST, self.env, io.StringIO())
        self.assertEqual(run.call_args.kwargs["timeout"], sanitizers.BUILD_TIMEOUT_SECONDS)

    def test_controls_require_the_expected_sanitizer_report_and_nonzero_exit(self):
        for kind, expected in [
            ("address", "AddressSanitizer: heap-use-after-free"),
            ("thread", "ThreadSanitizer: data race"),
        ]:
            for code, diagnostic, passed in [
                (1, expected, True),
                (0, expected, False),
                (1, "", False),
            ]:
                with self.subTest(kind=kind, code=code, diagnostic=diagnostic):
                    with mock.patch.object(
                        sanitizers.subprocess,
                        "run",
                        side_effect=[
                            subprocess.CompletedProcess([], 0),
                            subprocess.CompletedProcess([], code, "", diagnostic),
                        ],
                    ) as run:
                        self.assertEqual(
                            sanitizers.positive_control(kind, HOST, self.env, io.StringIO()), passed
                        )
                    self.assertEqual(
                        run.call_args_list[0].kwargs["timeout"], sanitizers.BUILD_TIMEOUT_SECONDS
                    )
                    self.assertEqual(run.call_args_list[1].kwargs["timeout"], 30)

    def test_failed_control_or_suite_replaces_old_success_receipt(self):
        output = self.root / ".local/security/sanitizers"
        output.mkdir(parents=True)
        receipt = output / "thread.json"
        for control_passed, suite_error in [
            (False, None),
            (True, subprocess.TimeoutExpired("synthetic-test", 1, output=b"partial diagnostic")),
        ]:
            receipt.write_text(json.dumps({"passed": True}))
            with (
                self.subTest(control_passed=control_passed),
                mock.patch.object(
                    sanitizers, "source_fingerprint", return_value="synthetic-source"
                ),
                mock.patch.object(sanitizers, "environment", return_value=self.env),
                mock.patch.object(sanitizers.shutil, "which", return_value="synthetic-rustup"),
                mock.patch.object(
                    sanitizers.subprocess, "check_output", return_value=f"host: {HOST}\n"
                ),
                mock.patch.object(sanitizers, "positive_control", return_value=control_passed),
                mock.patch.object(sanitizers, "core_tests", side_effect=suite_error) as suite,
                mock.patch("builtins.print"),
            ):
                self.assertFalse(sanitizers.run("thread"))
            report = json.loads(receipt.read_text())
            self.assertIs(report["passed"], False)
            self.assertEqual(report["positiveControlPassed"], control_passed)
            self.assertEqual(report["testExecutions"], [])
            if not control_passed:
                suite.assert_not_called()
            else:
                self.assertIn("partial diagnostic", (output / "thread.log").read_text())


if __name__ == "__main__":
    unittest.main()
