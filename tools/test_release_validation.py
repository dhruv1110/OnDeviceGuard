"""Exercise rejection paths with temporary candidates; no mobile SDKs or network needed."""

import datetime as dt
import http.client
import importlib
import io
import json
import pathlib
import tempfile
import unittest
import urllib.error
from unittest import mock

from release_common import sha256, source_fingerprint
from release_validation import (
    CANDIDATE_EVIDENCE,
    PUBLISHER_EVIDENCE,
    REMOTE_EVIDENCE,
    publication_blockers,
    require_recent_report,
    verify_attested_files,
)


class ArtifactAttestationTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = pathlib.Path(temporary.name).resolve()
        self.folder = self.root / "candidate"
        self.folder.mkdir()
        self.binary = self.folder / "library.bin"
        self.binary.write_bytes(b"synthetic SDK output")
        self.report = {
            "sourceFingerprint": "candidate-source",
            "artifacts": {"candidate/library.bin": sha256(self.binary)},
        }

    def verify(self, fingerprint="candidate-source"):
        verify_attested_files(self.folder, self.report, fingerprint, self.root, label="test SDK")

    def test_complete_candidate_passes(self):
        self.verify()

    def test_changed_source_is_rejected(self):
        with self.assertRaisesRegex(ValueError, "source is stale"):
            self.verify("different-source")

    def test_changed_binary_is_rejected(self):
        self.binary.write_bytes(b"a different wrapper or native library")
        with self.assertRaisesRegex(ValueError, "artifact changed"):
            self.verify()

    def test_missing_binary_is_rejected(self):
        self.binary.unlink()
        with self.assertRaisesRegex(ValueError, "missing"):
            self.verify()

    def test_extra_binary_is_rejected(self):
        (self.folder / "stale-abi.bin").write_bytes(b"old library")
        with self.assertRaisesRegex(ValueError, "Unexpected"):
            self.verify()

    def test_symlink_file_is_rejected(self):
        self.binary.unlink()
        self.binary.symlink_to(self.root / "outside.bin")
        with self.assertRaisesRegex(ValueError, "symlink"):
            self.verify()

    def test_symlink_directory_is_rejected(self):
        (self.folder / "external").symlink_to(self.root, target_is_directory=True)
        with self.assertRaisesRegex(ValueError, "symlink"):
            self.verify()


class SecurityReportFreshnessTests(unittest.TestCase):
    def test_only_explicitly_passing_recent_aware_reports_pass(self):
        now = dt.datetime(2026, 1, 20, tzinfo=dt.timezone.utc)
        valid = {"passed": True, "queriedAt": (now - dt.timedelta(days=6)).isoformat()}
        require_recent_report(valid, "queriedAt", label="audit", now=now)
        invalid_reports = [
            {**valid, "passed": False},
            {**valid, "passed": "true"},
            {**valid, "queriedAt": (now - dt.timedelta(days=8)).isoformat()},
            {**valid, "queriedAt": (now + dt.timedelta(minutes=1)).isoformat()},
            {**valid, "queriedAt": "2026-01-20T00:00:00"},
            {**valid, "queriedAt": "not a timestamp"},
            {"passed": True},
        ]
        for report in invalid_reports:
            with self.subTest(report=report), self.assertRaises(ValueError):
                require_recent_report(report, "queriedAt", label="audit", now=now)


class ComplianceFreshnessTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = pathlib.Path(temporary.name).resolve()
        self.bundle = self.root / "artifacts/compliance"
        self.bundle.mkdir(parents=True)
        self.input = self.root / "android-dependencies.kts"
        self.input.write_text("synthetic resolved dependency configuration")
        self.license = self.bundle / "license.txt"
        self.license.write_text("synthetic upstream notice")
        self.inventory = {
            "missingLicenseTexts": [],
            "lockHashes": {"android-dependencies.kts": sha256(self.input)},
            "components": [
                {
                    "selectedLicense": "MIT",
                    "licenseTexts": [{"path": "license.txt", "sha256": sha256(self.license)}],
                    "sourceArchives": [],
                }
            ],
        }

    def verify(self):
        import prepare_release

        (self.bundle / "inventory.json").write_text(json.dumps(self.inventory))
        with mock.patch.object(prepare_release, "ROOT", self.root):
            return prepare_release.validate_compliance()

    def test_current_dependency_inputs_and_notices_pass(self):
        self.assertEqual(self.verify(), self.inventory)

    def test_android_dependency_change_invalidates_inventory(self):
        self.input.write_text("changed Android dependency")
        with self.assertRaisesRegex(ValueError, "inventory is stale"):
            self.verify()

    def test_changed_notice_fails_checksum(self):
        self.license.write_text("different notice")
        with self.assertRaisesRegex(ValueError, "checksum mismatch"):
            self.verify()

    def test_mpl_component_requires_corresponding_source(self):
        self.inventory["components"][0]["selectedLicense"] = "MPL-2.0"
        with self.assertRaisesRegex(ValueError, "Covered source is missing"):
            self.verify()


class CandidateFingerprintTests(unittest.TestCase):
    def test_swift_checksum_rotation_is_the_only_manifest_exemption(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = pathlib.Path(temporary)
            manifest = root / "Package.swift"
            manifest.write_text('let releaseChecksum = "first"\nlet version = "1"\n')
            first = source_fingerprint(root)
            manifest.write_text('let releaseChecksum = "second"\nlet version = "1"\n')
            self.assertEqual(source_fingerprint(root), first)
            manifest.write_text('let releaseChecksum = "second"\nlet version = "2"\n')
            self.assertNotEqual(source_fingerprint(root), first)

    def test_ambiguous_or_missing_checksum_slots_fail(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = pathlib.Path(temporary)
            for text in [
                'let version = "1"\n',
                'let releaseChecksum = "a"\nlet releaseChecksum = "b"\n',
            ]:
                (root / "Package.swift").write_text(text)
                with self.subTest(text=text), self.assertRaises(ValueError):
                    source_fingerprint(root)


class PrivacyEvidenceTests(unittest.TestCase):
    def test_only_boolean_success_for_this_candidate_passes(self):
        import prepare_release

        with tempfile.TemporaryDirectory() as temporary:
            root = pathlib.Path(temporary).resolve()
            inventory = root / "artifacts/compliance/inventory.json"
            inventory.parent.mkdir(parents=True)
            inventory.write_text("{}")
            lock = root / "Cargo.lock"
            lock.write_text("synthetic locked dependencies")
            reports = root / ".local/security"
            (reports / "privacy").mkdir(parents=True)
            now = dt.datetime.now(dt.timezone.utc).isoformat()
            (reports / "osv-report.json").write_text(
                json.dumps(
                    {
                        "passed": True,
                        "queriedAt": now,
                        "inventorySha256": sha256(inventory),
                    }
                )
            )
            (reports / "rustsec-evidence.json").write_text(
                json.dumps(
                    {
                        "passed": True,
                        "checkedAt": now,
                        "lockSha256": sha256(lock),
                    }
                )
            )
            for value in [True, False, "false", "true", 1, None]:
                (reports / "privacy/report.json").write_text(
                    json.dumps(
                        {
                            "passed": value,
                            "sourceFingerprint": "candidate",
                        }
                    )
                )
                with self.subTest(passed=value), mock.patch.object(prepare_release, "ROOT", root):
                    if value is True:
                        prepare_release.validate_security_evidence("candidate")
                    else:
                        with self.assertRaisesRegex(ValueError, "privacy probe"):
                            prepare_release.validate_security_evidence("candidate")


class PublicationEvidenceTests(unittest.TestCase):
    def complete_evidence(self):
        return {
            **{
                name: {"passed": True, "sourceFingerprint": "candidate"}
                for name in CANDIDATE_EVIDENCE
            },
            **{name: {"passed": True} for name in PUBLISHER_EVIDENCE},
        }

    def evaluate(self, evidence, **overrides):
        flags = dict(
            signatures_verified=True,
            private_reporting=True,
            source_dirty=False,
            remote_checks={name: {"passed": True} for name in REMOTE_EVIDENCE},
        )
        return publication_blockers("candidate", evidence, **{**flags, **overrides})

    def test_all_verified_evidence_passes(self):
        self.assertEqual(self.evaluate(self.complete_evidence()), [])

    def test_reporting_outage_stays_unresolved_and_blocks_publication(self):
        import prepare_release

        body = io.BytesIO(b"rate limited")
        errors = [
            urllib.error.HTTPError(
                "https://api.github.com/reporting", 403, "rate limited", {}, body
            ),
            urllib.error.URLError("unavailable"),
            http.client.IncompleteRead(b"partial metadata", 100),
        ]
        for error in errors:
            with (
                self.subTest(error=type(error).__name__),
                mock.patch.object(prepare_release.urllib.request, "urlopen", side_effect=error),
            ):
                observation = prepare_release.online_status()
                self.assertIs(observation["passed"], False)
                self.assertIsNone(observation["enabled"])
                self.assertIn("GitHub verification", observation["reason"])
                blockers = self.evaluate(
                    self.complete_evidence(), private_reporting=observation["enabled"]
                )
                self.assertEqual(len(blockers), 1)
                self.assertIn("private vulnerability reporting", blockers[0])
        self.assertTrue(body.closed)

    def test_reporting_response_requires_an_explicit_boolean_status(self):
        import prepare_release

        for enabled in [True, False, "true", 1, None]:
            body = io.BytesIO(json.dumps({"enabled": enabled}).encode())
            with (
                self.subTest(enabled=enabled),
                mock.patch.object(prepare_release.urllib.request, "urlopen", return_value=body),
            ):
                observation = prepare_release.online_status()
                if isinstance(enabled, bool):
                    self.assertIs(observation["enabled"], enabled)
                    self.assertIs(observation["passed"], enabled)
                else:
                    self.assertIsNone(observation["enabled"])
                    self.assertIs(observation["passed"], False)
                blockers = self.evaluate(
                    self.complete_evidence(), private_reporting=observation["enabled"]
                )
                self.assertEqual(bool(blockers), enabled is not True)
            self.assertTrue(body.closed)

    def test_device_evidence_cannot_be_reused_for_a_new_candidate(self):
        evidence = self.complete_evidence()
        evidence["physicalAndroid16kSmoke"]["sourceFingerprint"] = "older-candidate"
        blockers = self.evaluate(evidence)
        self.assertEqual(len(blockers), 1)
        self.assertIn("physicalAndroid16kSmoke", blockers[0])

    def test_qualification_cannot_be_inferred_from_a_nonempty_record(self):
        evidence = self.complete_evidence()
        evidence["physicalIosSmoke"]["passed"] = "true"
        self.assertIn("physicalIosSmoke", self.evaluate(evidence)[0])

    def test_missing_authority_and_external_gates_remain_separate(self):
        blockers = self.evaluate(
            {},
            signatures_verified=False,
            private_reporting=None,
            source_dirty=True,
            remote_checks=None,
        )
        self.assertEqual(len(blockers), 12)
        self.assertTrue(any("signatures" in item for item in blockers))
        self.assertTrue(any("mavenNamespaceVerified" in item for item in blockers))
        self.assertTrue(any("pubPublisherVerified" in item for item in blockers))

    def test_manual_tag_and_asset_flags_cannot_replace_remote_verification(self):
        evidence = self.complete_evidence()
        evidence.update(
            {
                "publishedSourceTagVerified": {"passed": True},
                "swiftReleaseAssetVerified": {"passed": True},
            }
        )
        blockers = self.evaluate(evidence, remote_checks={})
        self.assertEqual(len(blockers), 4)
        self.assertTrue(all("Remote release check" in item for item in blockers))


class ToolImportTests(unittest.TestCase):
    def test_importing_commands_does_not_change_cwd_or_execute_checks(self):
        with (
            mock.patch("os.chdir", side_effect=AssertionError("changed process directory")),
            mock.patch("subprocess.run", side_effect=AssertionError("ran command during import")),
            mock.patch(
                "subprocess.check_output", side_effect=AssertionError("ran check during import")
            ),
        ):
            for module in ["build_native", "check_sources"]:
                importlib.reload(importlib.import_module(module))


if __name__ == "__main__":
    unittest.main()
