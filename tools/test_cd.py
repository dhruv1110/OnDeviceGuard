"""Synthetic release regressions: failures must never become publication approval."""

from __future__ import annotations

import copy
import datetime as dt
import hashlib
import io
import json
import os
import pathlib
import shutil
import subprocess
import tarfile
import tempfile
import tomllib
import unittest
import urllib.error
import urllib.request
import zipfile
from unittest import mock

import cd_candidate
import cd_common
import cd_release
import prepare_release
import publish_release
import release_version
import verify_published_consumers
from release_common import ROOT, archive_zip, sha256, source_fingerprint
from release_validation import (
    HOSTED_EVIDENCE,
    PUBLISHER_EVIDENCE,
    REMOTE_EVIDENCE,
    publication_blockers,
)


class RegistryReadTests(unittest.TestCase):
    url = "https://registry.example.invalid/sdk"

    def failure(self, code=429, delay="7"):
        return urllib.error.HTTPError(self.url, code, "synthetic", {"Retry-After": delay}, None)

    def test_rate_limit_then_verified_read(self):
        response = mock.MagicMock()
        response.__enter__.return_value = response
        response.geturl.return_value = self.url
        response.read.return_value = b"synthetic"
        with (
            mock.patch.object(urllib.request, "build_opener") as opener,
            mock.patch.object(cd_common.time, "sleep") as sleep,
        ):
            opener.return_value.open.side_effect = [self.failure(), response]
            self.assertEqual(cd_common.http(self.url, missing=True), b"synthetic")
            sleep.assert_called_once_with(7)
            self.assertEqual(opener.return_value.open.call_count, 2)

    def test_never_retry_writes_or_treat_rate_limits_as_absence(self):
        for kwargs, attempts in [
            ({}, 4),
            ({"method": "POST"}, 1),
            ({"method": "PUT"}, 1),
            ({"data": b"body"}, 1),
        ]:
            with (
                self.subTest(kwargs=kwargs),
                mock.patch.object(urllib.request, "build_opener") as opener,
                mock.patch.object(cd_common.time, "sleep") as sleep,
            ):
                opener.return_value.open.side_effect = [self.failure() for _ in range(4)]
                with self.assertRaisesRegex(ValueError, "429"):
                    cd_common.http(self.url, missing=True, **kwargs)
                self.assertEqual(opener.return_value.open.call_count, attempts)
                self.assertEqual(sleep.call_count, attempts - 1)

    def test_retry_after_deadline_and_errors(self):
        with mock.patch.object(cd_common.time, "time", return_value=0):
            self.assertEqual(cd_common.registry_delay("Thu, 01 Jan 1970 00:00:31 GMT", 0), 31)
        self.assertEqual(cd_common.registry_delay(None, 2), 20)
        self.assertIsNone(cd_common.registry_delay("3600", 0))
        self.assertIsNone(cd_common.registry_delay("bad header", 0))
        with (
            mock.patch.object(urllib.request, "build_opener") as opener,
            mock.patch.object(cd_common.time, "sleep") as sleep,
        ):
            opener.return_value.open.side_effect = [
                self.failure(404),
                self.failure(401),
                self.failure(429, "61"),
            ]
            self.assertIsNone(cd_common.http(self.url, missing=True))
            for code in (401, 429):
                with self.assertRaisesRegex(ValueError, str(code)):
                    cd_common.http(self.url, missing=True)
            sleep.assert_not_called()


class VersionTests(unittest.TestCase):
    def test_bumps_and_stable_promotion(self):
        self.assertEqual(release_version.select("0.1.0-beta.1", "next-beta"), "0.1.0-beta.2")
        self.assertEqual(release_version.select("0.1.0-beta.2", "stable"), "0.1.0")
        self.assertEqual(release_version.select("1.2.3", "next-beta"), "1.2.4-beta.1")
        for bump, expected in (("patch", "1.2.4"), ("minor", "1.3.0"), ("major", "2.0.0")):
            self.assertEqual(release_version.select("1.2.3-beta.1", bump), expected)

    def test_invalid_downgrade_duplicate_or_ambiguous_versions_fail(self):
        for text in (
            "01.2.3",
            "1.2.3+build",
            "v1.2.3",
            "1.2.3-beta.0",
            "1.2.3\n",
            "1.2.3-rc.1",
            "$(secret)",
        ):
            with self.subTest(text=text), self.assertRaises(ValueError):
                release_version.Version.parse(text)
        for exact in ("1.2.2", "1.2.3", "1.2.3-beta.99"):
            with self.subTest(exact=exact), self.assertRaises(ValueError):
                release_version.select("1.2.3", "exact", exact)
        with self.assertRaises(ValueError):
            release_version.select("1.2.3", "patch", "2.0.0")
        with self.assertRaises(ValueError):
            release_version.select("1.2.3", "stable")

    def test_numeric_beta_ordering(self):
        versions = [
            release_version.Version.parse(v) for v in ("1.0.0", "1.0.0-beta.10", "1.0.0-beta.2")
        ]
        self.assertEqual(
            [str(v) for v in sorted(versions)], ["1.0.0-beta.2", "1.0.0-beta.10", "1.0.0"]
        )

    def test_synchronize_all_sdk_slots_without_upgrading_dependencies(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = pathlib.Path(temporary)
            for name in (*release_version.VERSION_FILES, "packages/ondevice_guard/CHANGELOG.md"):
                path = root / name
                path.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(ROOT / name, path)
            original = copy.deepcopy(tomllib.loads((root / "Cargo.lock").read_text()))
            initial_version = release_version.current(root)
            manifest = root / "Cargo.toml"
            manifest.write_text(
                manifest.read_text().replace(
                    "[workspace.dependencies]\n",
                    f'[workspace.dependencies]\nunrelated = {{ version = "{initial_version}" }}\n',
                )
            )
            spec = root / "packages/ondevice_guard/pubspec.yaml"
            spec.write_text(
                spec.read_text().replace(
                    "dependencies:\n", f"dependencies:\n  unrelated: ^{initial_version}\n", 1
                )
            )
            changelog = root / "packages/ondevice_guard/CHANGELOG.md"
            changelog.write_text("## Unreleased\n\n- Preview note\n\n## 0.0.1\n\n- Older note\n")
            for increment in ("next-beta", "next-beta", "stable"):
                version = release_version.select(release_version.current(root), increment)
                with self.subTest(version=version):
                    release_version.synchronize(version, root)
                    release_version.check(version, root)
                    fuzz = tomllib.loads((root / "fuzz/Cargo.lock").read_text())
                    self.assertEqual(
                        [
                            x["version"]
                            for x in fuzz["package"]
                            if x["name"] == "ondevice-guard-core"
                        ],
                        [version],
                    )
                    self.assertNotIn("README.md", release_version.VERSION_FILES)
                    self.assertIn(version, release_version.changelog_notes(version, root))
                    self.assertNotIn("## Unreleased", changelog.read_text())
                    self.assertEqual(changelog.read_text().count("- Preview note"), 1)
                    self.assertIn("- Older note", changelog.read_text())
                    self.assertEqual(
                        tomllib.loads(manifest.read_text())["workspace"]["dependencies"][
                            "unrelated"
                        ]["version"],
                        initial_version,
                    )
                    self.assertIn(f"unrelated: ^{initial_version}", spec.read_text())
                    updated = tomllib.loads((root / "Cargo.lock").read_text())
                    for before, after in zip(original["package"], updated["package"], strict=True):
                        expected = dict(before)
                        if before["name"] in {"ondevice-guard-core", "ondevice-guard-bindings"}:
                            expected["version"] = version
                        self.assertEqual(expected, after)

    def test_missing_version_slot_does_not_partially_mutate(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = pathlib.Path(temporary)
            for name in (*release_version.VERSION_FILES, "packages/ondevice_guard/CHANGELOG.md"):
                path = root / name
                path.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(ROOT / name, path)
            (root / "Package.swift").write_text("missing version slot")
            before = (root / "Cargo.toml").read_bytes()
            version = release_version.select(release_version.current(root), "next-beta")
            with self.assertRaisesRegex(ValueError, "Version slot is missing/inconsistent"):
                release_version.synchronize(version, root)
            self.assertEqual(before, (root / "Cargo.toml").read_bytes())


class ChecksumAndArchiveTests(unittest.TestCase):
    def test_qualifying_checksum_mismatch_never_rewrites_source(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = pathlib.Path(temporary)
            manifest = root / "Package.swift"
            manifest.write_text('let releaseChecksum = "original"\n')
            with mock.patch.object(prepare_release, "ROOT", root):
                with self.assertRaises(ValueError):
                    prepare_release.update_swift_checksum({"sha256": "other"}, check_only=True)
                self.assertEqual(manifest.read_text(), 'let releaseChecksum = "original"\n')

    def test_workflows_and_privacy_harness_invalidate_source_identity(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = pathlib.Path(temporary)
            (root / "Package.swift").write_text('let releaseChecksum = "x"\n')
            base = source_fingerprint(root)
            folder = root / ".github/workflows"
            folder.mkdir(parents=True)
            (folder / "ci.yml").write_text("workflow")
            self.assertNotEqual(source_fingerprint(root), base)

    def test_archive_rejects_traversal_private_members_duplicates_and_symlinks(self):
        for name, link in (
            ("../outside", False),
            (".local/private", False),
            ("a\\b", False),
            ("link", True),
        ):
            with self.subTest(name=name), tempfile.TemporaryDirectory() as temporary:
                path = pathlib.Path(temporary) / "bad.zip"
                with zipfile.ZipFile(path, "w") as archive:
                    info = zipfile.ZipInfo(name)
                    if link:
                        info.external_attr = 0o120777 << 16
                    archive.writestr(info, b"synthetic")
                with self.assertRaises(ValueError):
                    cd_common.zip_files(path)

    def test_registry_tar_rejects_links(self):
        stream = io.BytesIO()
        with tarfile.open(fileobj=stream, mode="w:gz") as archive:
            member = tarfile.TarInfo("link")
            member.type = tarfile.SYMTYPE
            member.linkname = "outside"
            archive.addfile(member)
        with self.assertRaises(ValueError):
            cd_common.tar_hashes(stream.getvalue())

    def test_authenticated_redirects_and_https_downgrades_fail(self):
        request = urllib.request.Request(
            "https://central.sonatype.com/upload", headers={"Authorization": "Bearer synthetic"}
        )
        handler = cd_common.SafeRedirect()
        with self.assertRaises(ValueError):
            handler.redirect_request(request, None, 302, "", {}, "https://other.invalid/")
        request = urllib.request.Request("https://pub.dev/archive")
        with self.assertRaises(ValueError):
            handler.redirect_request(request, None, 302, "", {}, "http://other.invalid/")


class QualificationTests(unittest.TestCase):
    def setUp(self):
        self.now = dt.datetime.now(dt.timezone.utc).isoformat()
        self.run = dict(
            id=42,
            run_attempt=1,
            head_sha="commit",
            repository={"full_name": cd_common.REPOSITORY},
            path=".github/workflows/ci.yml",
            event="workflow_dispatch",
            status="completed",
            conclusion="success",
        )
        self.jobs = [dict(name=name, conclusion="success") for name in cd_candidate.JOBS]
        base = dict(
            passed=True, checkedAt=self.now, sourceFingerprint="full", sourceCommit="commit"
        )
        ios = {
            **base,
            "deviceClass": "simulator",
            "appleBuildAttestationSha256": "apple",
            "cleanupPassed": True,
            "artifactAndInputRecheckPassed": True,
        }
        android = {
            **base,
            "deviceClass": "emulator",
            "pageSizeBytes": 16384,
            "coreLibrarySha256": "engine",
            "releaseAppRedactionPassed": True,
            "handleCleanupCompleted": True,
            "appLogInspectionCompleted": True,
            "appLogSyntheticMarkerHits": 0,
        }
        privacy = dict(
            positiveControlPassed=True,
            logInspectionCompleted=True,
            cleanupPassed=True,
            syntheticMarkerHits=0,
            observedOutboundAttempts=0,
        )
        identity = dict(
            passed=True,
            checkedAt=self.now,
            sourceCommit="commit",
            sourceTreeFingerprint="tree",
            runId="42",
            runAttempt="1",
        )
        self.manifest = dict(
            sourceFingerprint="full",
            sourceCommit="commit",
            androidNativeHashes={"x86_64": "engine"},
        )
        self.receipts = {
            "native": {
                **identity,
                "iosSimulatorSmoke": ios,
                "iosHostPrivacy": {**ios, **privacy},
                "corePrivacy": {
                    **base,
                    "positiveControl": True,
                    "observedNetworkApiAttempts": 0,
                    "capturedOutputContainsSentinel": False,
                },
                "osv": {**base, "queriedAt": self.now},
                "rustsec": {**base, "lockSha256": "lock"},
            },
            "android": {
                **identity,
                "android16kEmulatorSmoke": android,
                "androidHostPrivacy": {**android, **privacy},
            },
            "sanitizers": {
                **identity,
                **{
                    name: {
                        **base,
                        "sourceFingerprint": "tree",
                        "lockSha256": "lock",
                        "positiveControlPassed": True,
                    }
                    for name in ("address", "thread")
                },
            },
        }

    def verify(self):
        cd_candidate.verify_receipts(
            self.manifest, self.receipts, self.run, tree="tree", lock_sha="lock"
        )

    def test_all_hosted_checks_for_one_candidate_pass(self):
        cd_candidate.verify_run(self.run, self.jobs, "commit")
        self.verify()

    def test_missing_apple_artifact_bindings_never_count_as_matching_evidence(self):
        self.receipts["native"]["iosSimulatorSmoke"].pop("appleBuildAttestationSha256")
        self.receipts["native"]["iosHostPrivacy"].pop("appleBuildAttestationSha256")
        with self.assertRaises(ValueError):
            self.verify()

    def test_wrong_candidate_run_is_rejected_before_artifact_extraction(self):
        with tempfile.TemporaryDirectory() as temporary:
            folder = pathlib.Path(temporary) / "download"
            for source in (ROOT, pathlib.Path(temporary) / "frozen-source"):
                with (
                    self.subTest(source=source),
                    mock.patch.object(cd_candidate, "command", return_value=b"commit\n") as command,
                    mock.patch.object(
                        cd_candidate,
                        "gh",
                        side_effect=[{**self.run, "head_sha": "other"}, {"jobs": self.jobs}],
                    ),
                ):
                    with self.assertRaises(ValueError):
                        cd_candidate.download(42, folder, root=source)
                self.assertFalse(folder.exists())
                self.assertEqual(
                    command.call_args_list, [mock.call(["git", "rev-parse", "HEAD"], cwd=source)]
                )

    def test_failed_skipped_missing_or_cancelled_job_is_not_approval(self):
        for state in ("failure", "skipped", "cancelled", None):
            with self.subTest(state=state):
                jobs = copy.deepcopy(self.jobs)
                jobs[-1]["conclusion"] = state
                with self.assertRaises(ValueError):
                    cd_candidate.verify_run(self.run, jobs, "commit")
        with self.assertRaises(ValueError):
            cd_candidate.verify_run(self.run, self.jobs[:-1], "commit")

    def test_success_from_wrong_workflow_commit_or_repository_is_rejected(self):
        for field, value in (
            ("head_sha", "other"),
            ("path", "other.yml"),
            ("event", "pull_request"),
            ("repository", {"full_name": "other/repo"}),
            ("conclusion", "failure"),
        ):
            with self.subTest(field=field), self.assertRaises(ValueError):
                cd_candidate.verify_run({**self.run, field: value}, self.jobs, "commit")

    def test_mixed_attempts_and_stale_receipts_fail(self):
        for field, value in (
            ("runAttempt", "2"),
            ("sourceCommit", "other"),
            ("sourceTreeFingerprint", "other"),
            ("checkedAt", "2020-01-01T00:00:00+00:00"),
        ):
            with self.subTest(field=field):
                previous = self.receipts["android"][field]
                self.receipts["android"][field] = value
                with self.assertRaises(ValueError):
                    self.verify()
                self.receipts["android"][field] = previous

    def test_host_privacy_requires_controls_logs_and_no_attempts_or_leaks(self):
        for field, value in (
            ("positiveControlPassed", False),
            ("logInspectionCompleted", False),
            ("cleanupPassed", False),
            ("syntheticMarkerHits", 1),
            ("observedOutboundAttempts", 1),
        ):
            with self.subTest(field=field):
                previous = self.receipts["native"]["iosHostPrivacy"][field]
                self.receipts["native"]["iosHostPrivacy"][field] = value
                with self.assertRaises(ValueError):
                    self.verify()
                self.receipts["native"]["iosHostPrivacy"][field] = previous

    def test_android_requires_real_16k_execution_and_matching_engine(self):
        for field, value in (
            ("pageSizeBytes", 4096),
            ("coreLibrarySha256", "other"),
            ("deviceClass", "physical"),
        ):
            with self.subTest(field=field):
                previous = self.receipts["android"]["android16kEmulatorSmoke"][field]
                self.receipts["android"]["android16kEmulatorSmoke"][field] = value
                with self.assertRaises(ValueError):
                    self.verify()
                self.receipts["android"]["android16kEmulatorSmoke"][field] = previous

    def test_hosted_profile_never_fabricates_physical_evidence(self):
        evidence = {
            name: dict(
                passed=True,
                sourceFingerprint="full",
                checkedAt=self.now,
                deviceClass="simulator" if name.startswith("ios") else "emulator",
                pageSizeBytes=16384,
                positiveControlPassed=True,
                logInspectionCompleted=True,
                cleanupPassed=True,
                syntheticMarkerHits=0,
                observedOutboundAttempts=0,
                artifactAndInputRecheckPassed=True,
                releaseAppRedactionPassed=True,
                handleCleanupCompleted=True,
                appLogInspectionCompleted=True,
                appLogSyntheticMarkerHits=0,
            )
            for name in HOSTED_EVIDENCE
        }
        evidence.update({name: {"passed": True} for name in PUBLISHER_EVIDENCE})
        options = dict(
            signatures_verified=True,
            private_reporting=True,
            source_dirty=False,
            remote_checks={name: {"passed": True} for name in REMOTE_EVIDENCE},
        )
        self.assertEqual(
            publication_blockers("full", evidence, qualification_profile="hosted", **options), []
        )
        self.assertTrue(publication_blockers("full", evidence, **options))
        self.assertNotIn("physicalIosSmoke", evidence)
        evidence["iosHostPrivacy"]["positiveControlPassed"] = False
        self.assertTrue(
            publication_blockers("full", evidence, qualification_profile="hosted", **options)
        )


class ConsumerRecoveryTests(unittest.TestCase):
    def test_consumer_verifier_rejects_apk_without_native_libraries(self):
        with tempfile.TemporaryDirectory() as directory:
            apk = pathlib.Path(directory) / "empty.apk"
            with zipfile.ZipFile(apk, "w"):
                pass
            self.assertFalse(verify_published_consumers.check_native(apk)["passed"])

    def test_cargo_error_diagnostics_do_not_echo_credentials(self):
        result = subprocess.CompletedProcess([], 101, b"", b"403 synthetic private value")
        with mock.patch.object(cd_common.subprocess, "run", return_value=result):
            with self.assertRaisesRegex(
                ValueError, r"^Cargo publish failed \(authorization, exit 101\)$"
            ):
                cd_common.command(["cargo.sh", "publish"])

    def test_dispatch_requires_original_release_main_and_active_lock(self):
        env = {
            "GITHUB_REF": "refs/heads/main",
            "GITHUB_EVENT_NAME": "workflow_dispatch",
            "GITHUB_WORKFLOW_REF": f"{cd_common.REPOSITORY}/.github/workflows/publish.yml@refs/heads/main",
        }
        run = dict(
            path=".github/workflows/publish.yml",
            repository={"full_name": cd_common.REPOSITORY},
            head_branch="v0.2.0",
            head_sha=publish_release.RECOVERY_COMMIT,
            event="push",
            conclusion="failure",
        )
        lock = dict(
            candidateCommit=publish_release.RECOVERY_COMMIT,
            version="0.2.0",
            preparationRunId="53219234889",
            dryRun=False,
        )

        def check():
            publish_release.check_recovery("v0.2.0", publish_release.RECOVERY_TAG)

        with (
            mock.patch.dict(os.environ, env),
            mock.patch.object(publish_release, "gh", return_value=run),
            mock.patch.object(publish_release, "read_lock", return_value=("sha", lock)),
        ):
            check()
            with self.assertRaises(ValueError):
                publish_release.check_recovery("v0.2.0", "other")
            for mapping, key, value in [
                (os.environ, "GITHUB_REF", "refs/heads/other"),
                (os.environ, "GITHUB_WORKFLOW_REF", "untrusted"),
                (os.environ, "GITHUB_EVENT_NAME", "pull_request"),
                (run, "conclusion", "success"),
                (run, "head_sha", "unrelated"),
                (lock, "dryRun", True),
                (lock, "preparationRunId", "other"),
                (lock, "candidateCommit", "other"),
            ]:
                with (
                    self.subTest(key=key),
                    mock.patch.dict(mapping, {key: value}),
                    self.assertRaises(ValueError),
                ):
                    check()

    def test_local_pub_recovery_rejects_ci_wrong_tag_and_other_qualified_sources(self):
        with (
            mock.patch.dict(os.environ, {"GITHUB_ACTIONS": "true"}),
            self.assertRaisesRegex(ValueError, "workstation"),
        ):
            publish_release.resume_flutter_020(ROOT)
        with (
            mock.patch.dict(os.environ, {}, clear=True),
            mock.patch.object(publish_release, "check_incomplete_release"),
            mock.patch.object(publish_release, "gh") as api,
            mock.patch.object(publish_release, "verify", return_value={"sourceCommit": "other"}),
            mock.patch.object(publish_release, "publish_flutter_archive") as upload,
        ):
            api.return_value = {"object": {"type": "tag", "sha": "other"}}
            with self.assertRaisesRegex(ValueError, "release tag"):
                publish_release.resume_flutter_020(ROOT)
            api.side_effect = [
                {"object": {"type": "tag", "sha": publish_release.RECOVERY_TAG}},
                {
                    "object": {"sha": publish_release.RECOVERY_COMMIT},
                    "message": json.dumps(
                        dict(
                            sourceCommit=publish_release.RECOVERY_COMMIT,
                            version="0.2.0",
                            qualificationRunId=1,
                        )
                    ),
                },
            ]
            with self.assertRaisesRegex(ValueError, "Local qualification"):
                publish_release.resume_flutter_020(ROOT)
            upload.assert_not_called()

    def test_recovery_cannot_issue_pub_upload(self):
        with (
            mock.patch.dict(os.environ, {"GITHUB_EVENT_NAME": "workflow_dispatch"}),
            mock.patch.object(publish_release, "published", return_value=("v0.2.0", {}, {})),
            mock.patch.object(publish_release, "pub_expected", return_value=("archive", {})),
            mock.patch.object(publish_release, "pub_available", return_value=False),
            mock.patch.object(publish_release, "command") as command,
        ):
            with self.assertRaisesRegex(ValueError, "existing pub.dev"):
                publish_release.pub()
            command.assert_not_called()


class RecoveryTests(unittest.TestCase):
    def test_dry_run_does_not_reserve_the_live_release_branch(self):
        branches = []
        for dry_run in (True, False):
            with tempfile.TemporaryDirectory() as temporary:
                root = pathlib.Path(temporary)

                def git(args, **kwargs):
                    return {
                        "rev-parse": b"base\n",
                        "tag": b"v0.1.0-beta.1\n",
                        "log": b"Implement CD (abcdef0)\n",
                    }[args[1]]

                with (
                    mock.patch.object(cd_release, "runner_only"),
                    mock.patch.object(cd_release, "ROOT", root),
                    mock.patch.object(cd_release, "STATE", root / "selection.json"),
                    mock.patch.object(cd_release, "newest", return_value="0.1.0-beta.1"),
                    mock.patch.object(cd_release, "gh", return_value={"artifacts": []}),
                    mock.patch.object(cd_release, "gh_optional", return_value=None),
                    mock.patch.object(cd_release, "find_release", return_value=None),
                    mock.patch.object(cd_release, "http", return_value=None),
                    mock.patch.object(cd_release, "command", side_effect=git),
                    mock.patch.object(cd_release, "release_lock") as lock,
                    mock.patch.dict(
                        os.environ,
                        {
                            "GITHUB_REF": "refs/heads/main",
                            "GITHUB_RUN_ID": "55",
                            "GITHUB_SHA": "base",
                        },
                    ),
                ):
                    cd_release.choose("next-beta", "", dry_run)
                lock.assert_called_once()
                self.assertEqual(lock.call_args.kwargs["dry_run"], dry_run)
                state = json.loads((root / "selection.json").read_text())
                self.assertEqual(state["version"], "0.1.0-beta.2")
                self.assertIn("Implement CD", state["releaseNotes"])
                branches.append(state["branch"])
        self.assertNotEqual(*branches)
        self.assertEqual(branches[1], "release/0.1.0-beta.2")

    def test_pending_draft_conflict_fails_before_lock_or_source_mutation(self):
        with (
            mock.patch.object(cd_release, "runner_only"),
            mock.patch.object(cd_release, "gh", return_value={"artifacts": []}),
            mock.patch.object(cd_release, "gh_optional", return_value=None),
            mock.patch.object(cd_release, "find_release", return_value={"draft": True}),
            mock.patch.object(cd_release, "newest", return_value="0.1.0-beta.1"),
            mock.patch.object(cd_release, "http", return_value=None),
            mock.patch.object(cd_release, "release_lock") as lock,
            mock.patch.object(cd_release, "synchronize") as edit,
            mock.patch.dict(os.environ, {"GITHUB_REF": "refs/heads/main", "GITHUB_RUN_ID": "55"}),
        ):
            with self.assertRaisesRegex(ValueError, "pending draft"):
                cd_release.choose("next-beta", "", False)
            lock.assert_not_called()
            edit.assert_not_called()

    def test_remote_existing_version_is_rejected_before_lock_or_source_mutation(self):
        with (
            mock.patch.object(cd_release, "runner_only"),
            mock.patch.object(cd_release, "gh", return_value={"artifacts": []}),
            mock.patch.object(cd_release, "newest", return_value="0.1.0-beta.1"),
            mock.patch.object(
                cd_release,
                "http",
                side_effect=[b'{"versions":[{"version":"0.1.0-beta.2"}]}', None, None],
            ),
            mock.patch.object(cd_release, "release_lock") as lock,
            mock.patch.object(cd_release, "synchronize") as edit,
            mock.patch.dict(os.environ, {"GITHUB_REF": "refs/heads/main", "GITHUB_RUN_ID": "55"}),
        ):
            with self.assertRaises(ValueError):
                cd_release.choose("exact", "0.1.0-beta.2", False)
            lock.assert_not_called()
            edit.assert_not_called()

    def test_pub_stages_outside_checkout_to_avoid_ancestor_ignore_rules(self):
        (ROOT / ".local").mkdir(exist_ok=True)
        with tempfile.TemporaryDirectory(dir=ROOT / ".local") as temporary:
            root = pathlib.Path(temporary)
            work = root / "artifacts/publish"
            work.mkdir(parents=True)
            archive = root / "pub-inputs.zip"
            specification = b"name: synthetic_package\nversion: 1.0.0\n"
            with zipfile.ZipFile(archive, "w") as bundle:
                bundle.writestr("pubspec.yaml", specification)
                bundle.writestr("LICENSE", "Synthetic test license")
            commands = []

            def flutter(args, *, cwd, env, timeout):
                self.assertFalse(pathlib.Path(cwd).resolve().is_relative_to(ROOT.resolve()))
                self.assertEqual((cwd / "pubspec.yaml").read_bytes(), specification)
                commands.append((args, env))
                return b""

            with (
                mock.patch.object(publish_release, "WORK", work),
                mock.patch.object(
                    publish_release,
                    "published",
                    return_value=("v1.0.0", {"version": "1.0.0"}, {"preparationRunId": "55"}),
                ),
                mock.patch.object(publish_release, "pub_expected", return_value=(archive, {})),
                mock.patch.object(publish_release, "pub_available", side_effect=[False, True]),
                mock.patch.object(
                    publish_release,
                    "http",
                    return_value=b'{"publisherId":"dhruv.dev"}',
                ),
                mock.patch.object(publish_release, "command", side_effect=flutter),
                mock.patch.dict(
                    os.environ,
                    {
                        "GH_TOKEN": "synthetic",
                        "ACTIONS_ID_TOKEN_REQUEST_TOKEN": "oidc-token",
                        "ACTIONS_ID_TOKEN_REQUEST_URL": "https://oidc.invalid",
                    },
                ),
            ):
                publish_release.pub()
            self.assertEqual(
                [args for args, _ in commands],
                [
                    ["flutter", "pub", "get", "--enforce-lockfile"],
                    ["flutter", "pub", "publish", "--dry-run"],
                    ["flutter", "pub", "publish", "--force"],
                ],
            )
            for _, env in commands[:2]:
                self.assertNotIn("GH_TOKEN", env)
                self.assertNotIn("ACTIONS_ID_TOKEN_REQUEST_TOKEN", env)
            self.assertNotIn("GH_TOKEN", commands[2][1])
            self.assertEqual(commands[2][1]["ACTIONS_ID_TOKEN_REQUEST_TOKEN"], "oidc-token")

    def test_pub_existing_contents_must_match_before_skipping_publication(self):
        stream = io.BytesIO()
        with tarfile.open(fileobj=stream, mode="w:gz") as archive:
            member = tarfile.TarInfo("pubspec.yaml")
            member.size = len(b"conflict")
            archive.addfile(member, io.BytesIO(b"conflict"))
        with mock.patch.object(
            publish_release,
            "http",
            side_effect=[
                b'{"archive_url":"https://pub.dev/api/archives/test.tar.gz"}',
                stream.getvalue(),
            ],
        ):
            with self.assertRaisesRegex(ValueError, "conflicts"):
                publish_release.pub_available(
                    {"version": "1.0.0"}, {"pubspec.yaml": hashlib.sha256(b"synthetic").hexdigest()}
                )

    def test_another_release_cannot_take_or_delete_the_lock(self):
        with (
            mock.patch.object(cd_common, "gh_optional", return_value={"object": {"sha": "lock"}}),
            mock.patch.object(
                cd_common,
                "gh",
                return_value={"message": json.dumps({"preparationRunId": "owner"})},
            ) as remote,
        ):
            for release in (False, True):
                with self.assertRaises(ValueError):
                    cd_release.release_lock("other", release=release)
            self.assertFalse(
                any(call.kwargs.get("method") == "DELETE" for call in remote.call_args_list)
            )

    def test_matching_release_assets_are_reused_and_conflicts_never_overwritten(self):
        with tempfile.TemporaryDirectory() as temporary:
            path = pathlib.Path(temporary) / "asset.zip"
            path.write_bytes(b"synthetic")
            with (
                mock.patch.object(publish_release, "release_asset", return_value=b"synthetic"),
                mock.patch.object(publish_release, "command") as upload,
            ):
                publish_release.upload_once("v1.0.0", path)
                upload.assert_not_called()
            with (
                mock.patch.object(publish_release, "release_asset", return_value=b"conflict"),
                mock.patch.object(publish_release, "command") as upload,
            ):
                with self.assertRaises(ValueError):
                    publish_release.upload_once("v1.0.0", path)
                upload.assert_not_called()

    def test_partial_central_upload_reuses_saved_deployment_without_reupload(self):
        manifest = {"version": "1.0.0"}
        handoff = {"preparationRunId": "55"}
        with tempfile.TemporaryDirectory() as temporary:
            bundle = pathlib.Path(temporary) / "bundle.zip"
            bundle.write_bytes(b"synthetic")
            name = "OnDeviceGuard 1.0.0 " + sha256(bundle)
            lock_state = {
                "preparationRunId": "55",
                "centralDeployment": dict(
                    bundleSha256=sha256(bundle), deploymentName=name, deploymentId="id"
                ),
            }
            with (
                mock.patch.object(
                    publish_release, "published", return_value=("v1.0.0", manifest, handoff)
                ),
                mock.patch.object(publish_release, "maven_files", return_value=({}, bundle)),
                mock.patch.object(publish_release, "maven_available", side_effect=[False, True]),
                mock.patch.object(publish_release, "read_lock", return_value=("sha", lock_state)),
                mock.patch.object(
                    publish_release,
                    "central_request",
                    return_value=json.dumps(
                        dict(deploymentName=name, deploymentState="PUBLISHED")
                    ).encode(),
                ) as request,
            ):
                publish_release.central()
                self.assertFalse(any("/upload" in call.args[0] for call in request.call_args_list))

    def test_ambiguous_central_upload_does_not_upload_again(self):
        with tempfile.TemporaryDirectory() as temporary:
            bundle = pathlib.Path(temporary) / "bundle.zip"
            bundle.write_bytes(b"synthetic")
            lock_state = {
                "preparationRunId": "55",
                "centralIntent": dict(bundleSha256=sha256(bundle)),
            }
            with (
                mock.patch.object(
                    publish_release,
                    "published",
                    return_value=("v1.0.0", {"version": "1.0.0"}, {"preparationRunId": "55"}),
                ),
                mock.patch.object(publish_release, "maven_files", return_value=({}, bundle)),
                mock.patch.object(publish_release, "maven_available", return_value=False),
                mock.patch.object(publish_release, "read_lock", return_value=("sha", lock_state)),
                mock.patch.object(publish_release, "central_request") as request,
                mock.patch.dict(os.environ, {"CENTRAL_RECOVERY_DEPLOYMENT_ID": ""}),
            ):
                with self.assertRaisesRegex(ValueError, "ambiguous"):
                    publish_release.central()
                request.assert_not_called()

    def test_existing_crate_requires_exact_qualified_archive(self):
        manifest = {
            "version": "1.0.0",
            "artifacts": [
                {"name": "core.crate", "sha256": hashlib.sha256(b"synthetic").hexdigest()}
            ],
        }
        with mock.patch.object(publish_release, "http", side_effect=[b"{}", b"conflict"]):
            with self.assertRaises(ValueError):
                publish_release.crate_available(manifest)

    def test_rust_package_verification_does_not_receive_publish_credentials(self):
        manifest = {"version": "1.0.0", "artifacts": [{"name": "core.crate", "sha256": "digest"}]}
        with (
            mock.patch.object(
                publish_release,
                "published",
                return_value=("v1.0.0", manifest, {"preparationRunId": "55"}),
            ),
            mock.patch.object(publish_release, "crate_available", side_effect=[False, True]),
            mock.patch.object(publish_release, "sha256", return_value="digest"),
            mock.patch.object(publish_release, "command") as command,
            mock.patch.dict(
                os.environ,
                {
                    "CARGO_REGISTRY_TOKEN": "synthetic",
                    "GH_TOKEN": "synthetic",
                    "ACTIONS_ID_TOKEN_REQUEST_TOKEN": "synthetic",
                },
            ),
        ):
            publish_release.rust()
            verifier_env = command.call_args_list[0].kwargs["env"]
            for name in ("CARGO_REGISTRY_TOKEN", "GH_TOKEN", "ACTIONS_ID_TOKEN_REQUEST_TOKEN"):
                self.assertNotIn(name, verifier_env)
            self.assertIn("--no-verify", command.call_args_list[0].args[0])
            self.assertIn("--no-verify", command.call_args_list[1].args[0])
            publish_env = command.call_args_list[1].kwargs["env"]
            self.assertEqual(publish_env["CARGO_REGISTRY_TOKEN"], "synthetic")
            self.assertNotIn("GH_TOKEN", publish_env)

    def test_abandon_blocks_active_publish_and_preserves_existing_tags(self):
        lock = {
            "preparationRunId": "55",
            "version": "0.1.0-beta.4",
            "branch": "release/0.1.0-beta.4",
        }
        with (
            mock.patch.object(cd_release, "runner_only"),
            mock.patch.object(cd_release, "read_lock", return_value=("sha", lock)),
            mock.patch.object(
                cd_release,
                "gh",
                return_value={"workflow_runs": [{"status": "in_progress"}]},
            ),
        ):
            with self.assertRaisesRegex(ValueError, "Publish SDK run is active"):
                cd_release.abandon("55")
        with (
            mock.patch.object(cd_release, "runner_only"),
            mock.patch.object(cd_release, "read_lock", return_value=("sha", lock)),
            mock.patch.object(cd_release, "gh", return_value={"workflow_runs": []}) as api,
            mock.patch.object(cd_release, "gh_optional", side_effect=[{"object": {}}, None]),
            mock.patch.object(cd_release, "delete_lock") as unlock,
        ):
            cd_release.abandon("55")
            unlock.assert_called_once_with("55", branch=cd_common.LOCK_BRANCH)
            self.assertFalse(
                any(call.kwargs.get("method") == "DELETE" for call in api.call_args_list)
            )

    def test_resolve_lock_for_branch_rejects_mismatched_title_or_dry_run_id(self):
        with self.assertRaises(ValueError):
            cd_release.resolve_lock_for_branch("release/0.1.0-beta.4", "SDK validation abc")
        with self.assertRaises(ValueError):
            cd_release.resolve_lock_for_branch(
                "release/0.1.0-beta.4-dry-run-99", "SDK validation release-55"
            )

    def test_android_meta_rejects_tampered_apk_and_mixed_attempts(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = pathlib.Path(temporary)
            for abi in ("arm64-v8a", "x86_64"):
                path = root / f"native/android/guard/src/main/jniLibs/{abi}/libondevice_guard.so"
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(b"so-" + abi.encode())
            apk = root / "app-release.apk"
            apk.write_bytes(b"apk-bytes")
            central = root / "central.zip"
            central.write_bytes(b"central-bytes")
            meta_path = root / "android-build-meta.json"
            with (
                mock.patch.object(cd_candidate, "command", return_value=b"commit\n"),
                mock.patch.object(cd_candidate, "source_fingerprint", return_value="fp"),
                mock.patch.dict(os.environ, {"GITHUB_RUN_ID": "10", "GITHUB_RUN_ATTEMPT": "1"}),
            ):
                cd_candidate.write_android_meta(apk, central, meta_path, root=root)
                cd_candidate.verify_android_meta(meta_path, apk, root=root)
                apk.write_bytes(b"tampered")
                with self.assertRaisesRegex(ValueError, "APK digest mismatch"):
                    cd_candidate.verify_android_meta(meta_path, apk, root=root)
                apk.write_bytes(b"apk-bytes")
                with mock.patch.dict(os.environ, {"GITHUB_RUN_ATTEMPT": "2"}):
                    with self.assertRaisesRegex(ValueError, "different CI run or attempt"):
                        cd_candidate.verify_android_meta(meta_path, apk, root=root)


class DraftReleaseTests(unittest.TestCase):
    def test_draft_lookup_scans_past_the_first_page_and_keeps_saved_assets(self):
        draft = dict(tag_name="v1.0.0", draft=True, assets=[{"name": "saved.zip"}])
        with (
            mock.patch.object(cd_common, "gh_optional", return_value=None),
            mock.patch.object(
                cd_common,
                "gh",
                side_effect=[[dict(tag_name="other")] * 100, [draft]],
            ) as api,
        ):
            self.assertEqual(cd_common.find_release("v1.0.0"), draft)
            self.assertEqual(api.call_args_list[-1], mock.call("releases?per_page=100&page=2"))

    def test_duplicate_pending_tags_fail_instead_of_choosing_a_draft(self):
        with (
            mock.patch.object(cd_common, "gh_optional", return_value=None),
            mock.patch.object(cd_common, "gh", return_value=[dict(tag_name="v1.0.0")] * 2),
            self.assertRaises(ValueError),
        ):
            cd_common.find_release("v1.0.0")

    def test_published_release_does_not_need_draft_listing(self):
        with (
            mock.patch.object(cd_common, "gh_optional", return_value={"id": 1}),
            mock.patch.object(cd_common, "gh") as api,
        ):
            self.assertEqual(cd_common.find_release("v1.0.0"), {"id": 1})
            api.assert_not_called()

    def test_only_the_original_candidate_can_resume_its_draft(self):
        handoff = dict(sourceCommit="commit", qualificationRunId=42)
        release = dict(target_commitish="commit", body=publish_release.release_marker(handoff))
        publish_release.validate_release_owner(release, handoff)
        for changed in ({"body": "Unrelated draft"}, {"target_commitish": "other"}):
            with self.subTest(changed=changed), self.assertRaises(ValueError):
                publish_release.validate_release_owner({**release, **changed}, handoff)


class TagAnchorTests(unittest.TestCase):
    def setUp(self):
        names = [
            "OnDeviceGuardFFI-1.0.0.xcframework.zip",
            "ondevice_guard-1.0.0-pub-inputs.zip",
            "OnDeviceGuard-SPM-1.0.0.zip",
            "ondevice-guard-core-1.0.0.crate",
        ]
        artifacts = [dict(name=name, bytes=10, sha256="a" * 64) for name in names]
        self.handoff = dict(
            version="1.0.0",
            sourceCommit="commit",
            sourceFingerprint="source",
            qualificationRunId=42,
            inputArtifacts=[
                *artifacts,
                dict(name="OnDeviceGuard-Central-1.0.0-unsigned.zip", bytes=10, sha256="b" * 64),
            ],
            mavenPayloadSha256={"payload.aar": "c" * 64},
        )
        self.public = {
            **copy.deepcopy(self.handoff),
            "artifacts": [
                *copy.deepcopy(artifacts),
                dict(name="OnDeviceGuard-Central-1.0.0-signed.zip", bytes=20, sha256="d" * 64),
            ],
        }

    def test_matching_qualified_publication_passes(self):
        publish_release.validate_public_manifest(self.public, self.handoff)

    def test_public_package_cannot_be_swapped_by_changing_mutable_release_metadata(self):
        for index in range(4):
            changed = copy.deepcopy(self.public)
            changed["artifacts"][index]["sha256"] = "e" * 64
            with self.subTest(index=index), self.assertRaises(ValueError):
                publish_release.validate_public_manifest(changed, self.handoff)

    def test_changed_version_or_maven_payload_hashes_are_rejected(self):
        for field, value in (
            ("version", "2.0.0"),
            ("sourceFingerprint", "different"),
            ("mavenPayloadSha256", {"payload.aar": "e" * 64}),
        ):
            with self.subTest(field=field), self.assertRaises(ValueError):
                publish_release.validate_public_manifest(
                    {**self.public, field: value}, self.handoff
                )


class SigningTests(unittest.TestCase):
    def test_signatures_bind_every_tested_payload_and_reject_tampering(self):
        gpg = shutil.which("gpg") or str(ROOT / ".tools/gnupg/bin/gpg")
        if not pathlib.Path(gpg).is_file():
            self.skipTest("GnuPG is unavailable")
        with tempfile.TemporaryDirectory() as temporary:
            root = pathlib.Path(temporary)
            home = root / "keys"
            home.mkdir(mode=0o700)
            env = {
                **os.environ,
                "PATH": str(pathlib.Path(gpg).parent) + os.pathsep + os.environ["PATH"],
                "GNUPGHOME": str(home),
            }

            def run(args, data=None):
                return cd_common.command(
                    [gpg, "--batch", "--pinentry-mode", "loopback", *args], env=env, data=data
                )

            try:
                run(
                    [
                        "--passphrase",
                        "synthetic-passphrase",
                        "--quick-generate-key",
                        "Synthetic CD Test",
                        "rsa2048",
                        "sign",
                        "1d",
                    ]
                )
                listed = run(["--with-colons", "--list-keys"]).decode()
                fingerprint = next(
                    line.split(":")[9] for line in listed.splitlines() if line.startswith("fpr:")
                )
                public = run(["--armor", "--export", fingerprint])
                secret = run(
                    ["--passphrase-fd", "0", "--armor", "--export-secret-keys", fingerprint],
                    b"synthetic-passphrase\n",
                )
                (root / "release").mkdir()
                (root / "release/signing-key.asc").write_bytes(public)
                (root / "release/policy.json").write_text(
                    json.dumps({"signingFingerprint": fingerprint})
                )
                stage = root / "maven"
                prefix = stage / "io/github/dhruv1110/ondevice-guard/1.0.0"
                prefix.mkdir(parents=True)
                for suffix in (
                    ".aar",
                    ".pom",
                    "-sources.jar",
                    "-javadoc.jar",
                    "-third-party.zip",
                    ".module",
                ):
                    (prefix / ("ondevice-guard-1.0.0" + suffix)).write_bytes(b"synthetic-payload")
                unsigned, signed = root / "unsigned.zip", root / "signed.zip"
                archive_zip(stage, unsigned)
                with (
                    mock.patch.object(publish_release, "ROOT", root),
                    mock.patch.object(publish_release, "WORK", root),
                    mock.patch.dict(
                        os.environ,
                        {
                            **env,
                            "ONDEVICE_GUARD_SIGNING_KEY": secret.decode(),
                            "ONDEVICE_GUARD_SIGNING_PASSWORD": "synthetic-passphrase",
                        },
                    ),
                ):
                    publish_release.sign_maven(unsigned, signed, "1.0.0")
                    files = cd_common.zip_files(signed)
                    self.assertEqual(
                        cd_common.maven_hashes(cd_common.zip_files(unsigned), "1.0.0"),
                        cd_common.maven_hashes(files, "1.0.0"),
                    )
                    target = next(name for name in files if name.endswith(".aar"))
                    self.assertEqual(files[target], b"synthetic-payload")
                    files[target] = b"tampered"
                    with self.assertRaises(ValueError):
                        publish_release.verify_signatures(files, "1.0.0")
            finally:
                subprocess.run(
                    [
                        str(pathlib.Path(gpg).with_name("gpgconf")),
                        "--homedir",
                        str(home),
                        "--kill",
                        "gpg-agent",
                    ],
                    env=env,
                    capture_output=True,
                    timeout=30,
                )


if __name__ == "__main__":
    unittest.main()
