"""A recorded bootstrap discrepancy must not waive SDK or consumer qualification."""

import copy
import datetime as dt
import hashlib
import io
import json
import os
import pathlib
import shutil
import subprocess
import tempfile
import unittest
import zipfile
from contextlib import redirect_stdout
from unittest import mock

import publish_release
import recover_flutter_bootstrap as recovery
import verify_published_consumers
from release_common import ROOT, sha256


class SwiftConsumerDiagnosticsTests(unittest.TestCase):
    def test_build_failure_reports_only_bounded_compiler_diagnostics(self):
        result = subprocess.CompletedProcess(
            ["swift", "build"],
            1,
            stdout=b"private process output",
            stderr=(
                b"/private/build/main.swift:4:2: error: cannot find 'syntheticSecret' in scope\n"
                b'4 | let input = "4111111111111111"\n'
                b"error: failed to read /private/build/input.swift\n"
                b"native exception: private process output\n"
            ),
        )
        output = io.StringIO()
        with (
            mock.patch.object(verify_published_consumers.subprocess, "run", return_value=result),
            redirect_stdout(output),
            self.assertRaisesRegex(ValueError, "consumer build failed"),
        ):
            verify_published_consumers.swift_build(pathlib.Path("/private/build"))
        self.assertIn("cannot find <quoted> in scope", output.getvalue())
        self.assertIn("failed to read <path>", output.getvalue())
        for value in ("syntheticSecret", "4111111111111111", "/private", "private process output"):
            self.assertNotIn(value, output.getvalue())


class BootstrapFilesTests(unittest.TestCase):
    def setUp(self):
        self.expected = {f"synthetic/{i}.txt": "a" * 64 for i in range(807)}
        self.policy = json.loads(recovery.POLICY.read_text())
        self.observed = self.expected | self.policy["generatedFiles"]

    def test_only_the_three_recorded_additions_are_accepted(self):
        recovery.check_flutter_files(self.expected, self.observed, self.policy)
        for change in ("changed-input", "missing-input", "changed-generated", "extra-file"):
            with self.subTest(change=change):
                observed = dict(self.observed)
                if change == "changed-input":
                    observed["synthetic/0.txt"] = "b" * 64
                elif change == "missing-input":
                    del observed["synthetic/0.txt"]
                elif change == "changed-generated":
                    observed[next(iter(recovery.REGISTRANTS))] = "b" * 64
                else:
                    observed["synthetic/unreviewed.txt"] = "a" * 64
                with self.assertRaises(ValueError):
                    recovery.check_flutter_files(self.expected, observed, self.policy)

    def test_another_version_or_generated_path_cannot_reuse_the_exception(self):
        for change in ("version", "path"):
            policy = copy.deepcopy(self.policy)
            if change == "version":
                policy["version"] = "0.1.0-beta.3"
            else:
                policy["generatedFiles"]["lib/unreviewed.dart"] = "a" * 64
            with self.assertRaises(ValueError):
                recovery.check_flutter_files(self.expected, self.observed, policy)

    def test_future_pub_inputs_ignore_generated_example_registrants(self):
        rules = (ROOT / "packages/ondevice_guard/.pubignore").read_text().splitlines()
        self.assertTrue(recovery.REGISTRANTS <= set(rules))

    def test_changed_tag_or_source_is_rejected_before_downloading_artifacts(self):
        ref = {"object": {"type": "tag", "sha": self.policy["tagSha"]}}
        handoff = {
            key: self.policy[key]
            for key in ("version", "sourceCommit", "qualificationRunId", "preparationRunId")
        }
        cases = [
            [{"object": {"type": "tag", "sha": "different"}}],
            [
                ref,
                {"object": {"type": "commit", "sha": "different"}, "message": json.dumps(handoff)},
            ],
        ]
        for responses in cases:
            with (
                mock.patch.object(recovery, "gh", side_effect=responses),
                mock.patch.object(recovery, "download") as download,
                self.assertRaises(ValueError),
            ):
                recovery.context(ROOT)
            download.assert_not_called()

    def test_regeneration_uses_pinned_locks_and_rejects_modified_inputs(self):
        with tempfile.TemporaryDirectory() as temporary:
            source = pathlib.Path(temporary) / "source"
            package_source = source / "packages/ondevice_guard"
            (package_source / "example").mkdir(parents=True)
            for name in ("pubspec.lock", "example/pubspec.lock"):
                (package_source / name).write_text("synthetic pinned graph\n")
            action = source / ".github/actions/flutter/action.yml"
            action.parent.mkdir(parents=True)
            action.write_bytes((ROOT / ".github/actions/flutter/action.yml").read_bytes())
            archive = pathlib.Path(temporary) / "inputs.zip"
            with zipfile.ZipFile(archive, "w") as bundle:
                bundle.writestr("pubspec.yaml", "name: synthetic_package\n")
                bundle.writestr("example/pubspec.yaml", "name: synthetic_example\n")
            policy = dict(self.policy)
            generated = {name: b"synthetic generated bytes\n" for name in recovery.REGISTRANTS}
            policy["generatedFiles"] = {
                name: hashlib.sha256(data).hexdigest() for name, data in generated.items()
            }
            for mutate in (False, True):
                calls = []
                warmed = False

                def command(args, *, cwd=None, timeout=None):
                    nonlocal warmed
                    calls.append(args)
                    if args == ["flutter", "--version"]:
                        warmed = True
                        return (
                            b"Building flutter tool...\nResolving dependencies...\nFlutter 3.44.6\n"
                        )
                    if args == ["flutter", "--version", "--machine"]:
                        report = json.dumps(
                            {"frameworkVersion": "3.44.6", "dartSdkVersion": "3.12.2"}
                        ).encode()
                        return report if warmed else b"Building flutter tool...\n" + report
                    self.assertEqual(args, ["flutter", "pub", "get", "--enforce-lockfile"])
                    self.assertFalse(cwd.resolve().is_relative_to(ROOT.resolve()))
                    for name in ("pubspec.lock", "example/pubspec.lock"):
                        self.assertEqual((cwd / name).read_text(), "synthetic pinned graph\n")
                    for name, data in generated.items():
                        target = cwd / name
                        target.parent.mkdir(parents=True, exist_ok=True)
                        target.write_bytes(data)
                    if mutate:
                        (cwd / "pubspec.yaml").write_text("changed input\n")
                    return b""

                with mock.patch.object(recovery, "command", side_effect=command):
                    if mutate:
                        with self.assertRaisesRegex(ValueError, "modified a qualified input"):
                            recovery.regenerate(archive, source, policy)
                    else:
                        recovery.regenerate(archive, source, policy)
                self.assertEqual(len(calls), 3)


class BootstrapCompletionTests(unittest.TestCase):
    def setUp(self):
        self.policy = json.loads(recovery.POLICY.read_text())
        self.manifest = {
            "sourceCommit": self.policy["sourceCommit"],
            "sourceFingerprint": "source",
            "androidNativeHashes": {"arm64-v8a": "core"},
        }
        self.run = {"id": 99, "run_attempt": 2, "head_sha": "verifier"}
        self.result = recovery.proof(self.manifest, self.policy, self.run) | {
            "generatedByPinnedFlutter": True,
            "publishedSwiftRustFlutterConsumersPassed": True,
        }
        runtime = {
            "passed": True,
            "checkedAt": dt.datetime.now(dt.timezone.utc).isoformat(),
            "sourceCommit": self.policy["sourceCommit"],
            "sourceFingerprint": "source",
            "coreLibrarySha256": "core",
            "deviceClass": "emulator",
            "pageSizeBytes": 16384,
            "releaseAppRedactionPassed": True,
            "handleCleanupCompleted": True,
            "appLogInspectionCompleted": True,
            "appLogSyntheticMarkerHits": 0,
        }
        self.android = {
            key: self.result[key]
            for key in (
                "recoveryRunId",
                "recoveryRunAttempt",
                "verifierCommit",
                "recoveryPolicySha256",
            )
        } | {"runtime": runtime}
        self.jobs = [
            {"name": name, "conclusion": "success"}
            for name in ("verify-consumers", "verify-android-consumer")
        ]

    def check(self):
        recovery.check_completion(
            self.result, self.android, self.manifest, self.policy, self.run, self.jobs
        )

    def test_complete_evidence_passes_but_missing_skipped_or_failed_jobs_do_not(self):
        self.check()
        for status in ("failure", "skipped", "cancelled", None):
            self.jobs[1]["conclusion"] = status
            with self.subTest(status=status), self.assertRaises(ValueError):
                self.check()
        self.jobs.pop()
        with self.assertRaises(ValueError):
            self.check()

    def test_mixed_attempt_or_unreproduced_files_fail(self):
        self.android["recoveryRunAttempt"] = 1
        with self.assertRaises(ValueError):
            self.check()
        self.android["recoveryRunAttempt"] = 2
        self.result["generatedByPinnedFlutter"] = False
        with self.assertRaises(ValueError):
            self.check()

    def test_runtime_failure_log_hit_or_another_core_fails(self):
        for key, value in (
            ("passed", False),
            ("appLogSyntheticMarkerHits", 1),
            ("coreLibrarySha256", "different"),
        ):
            original = self.android["runtime"][key]
            self.android["runtime"][key] = value
            with self.subTest(key=key), self.assertRaises(ValueError):
                self.check()
            self.android["runtime"][key] = original

    def test_failed_consumer_never_writes_a_completion_or_releases_a_lock(self):
        self.jobs[1]["conclusion"] = "failure"
        with (
            mock.patch.object(recovery, "recovery_run", return_value=self.run),
            mock.patch.object(
                recovery,
                "context",
                return_value=("v0.1.0-beta.2", self.manifest, self.policy, None),
            ),
            mock.patch.object(publish_release, "read", side_effect=[self.result, self.android]),
            mock.patch.object(publish_release, "gh", return_value={"jobs": self.jobs}),
            mock.patch.object(publish_release, "checkpoint") as checkpoint,
            mock.patch.object(publish_release, "release_lock") as lock,
        ):
            with self.assertRaises(ValueError):
                publish_release.complete_bootstrap(ROOT)
        checkpoint.assert_not_called()
        lock.assert_not_called()

    def test_recovery_cannot_run_as_a_tag_publishing_workflow(self):
        with mock.patch.dict(os.environ, {"GITHUB_EVENT_NAME": "push"}):
            with self.assertRaises(ValueError):
                recovery.recovery_run()

    def test_consumer_apk_from_another_attempt_is_rejected(self):
        with tempfile.TemporaryDirectory() as temporary:
            folder = pathlib.Path(temporary)
            (folder / "app-release.apk").write_bytes(b"synthetic APK")
            (folder / "publication-manifest.json").write_text(json.dumps({"sourceCommit": "sdk"}))
            (folder / "consumer.json").write_text(
                json.dumps(
                    {
                        "sourceCommit": "sdk",
                        "publicationRunId": "99",
                        "publicationRunAttempt": "1",
                        "apkSha256": sha256(folder / "app-release.apk"),
                        "version": "0.1.0-beta.2",
                    }
                )
            )
            with (
                mock.patch.dict(os.environ, {"GITHUB_RUN_ID": "99", "GITHUB_RUN_ATTEMPT": "2"}),
                mock.patch.object(verify_published_consumers, "command", return_value=b"sdk\n"),
                self.assertRaisesRegex(ValueError, "another publication attempt"),
            ):
                verify_published_consumers.verify_android_input(root=ROOT, folder=folder)

    @unittest.skipUnless(
        shutil.which("cargo") or (ROOT / ".tools/cargo/bin/cargo").is_file(), "Cargo is unavailable"
    )
    def test_published_rust_consumer_has_an_independent_workspace(self):
        def locate(args, *, cwd, timeout):
            result = subprocess.run(
                [
                    str(ROOT / "tools/cargo.sh"),
                    "locate-project",
                    "--workspace",
                    "--manifest-path",
                    str(cwd / "Cargo.toml"),
                ],
                cwd=cwd,
                capture_output=True,
                text=True,
                timeout=60,
            )
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(pathlib.Path(json.loads(result.stdout)["root"]).parent, cwd)
            return b""

        with mock.patch.object(verify_published_consumers, "command", side_effect=locate):
            verify_published_consumers.rust("0.1.0-beta.2")


if __name__ == "__main__":
    unittest.main()
