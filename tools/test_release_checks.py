"""Publication regressions: unsafe inputs and broad advisory exemptions must fail."""

import datetime as dt
import os
import pathlib
import tempfile
import unittest
from unittest import mock

import compliance
from compliance import selected_license
from release_common import archive_zip
from security_scan import disposition


class ReleaseChecks(unittest.TestCase):
    def test_reproducible_zip(self):
        with tempfile.TemporaryDirectory() as directory:
            root = pathlib.Path(directory)
            source = root / "source"
            source.mkdir()
            (source / "a.txt").write_text("SDK")
            self.assertEqual(
                archive_zip(source, root / "one.zip")["sha256"],
                archive_zip(source, root / "two.zip")["sha256"],
            )

    def test_private_and_symlink_entries_rejected(self):
        with tempfile.TemporaryDirectory() as directory:
            root = pathlib.Path(directory)
            source = root / "source"
            source.mkdir()
            (source / ".local").mkdir()
            (source / ".local/private.md").write_text("private")
            with self.assertRaises(ValueError):
                archive_zip(source, root / "bad.zip")
            (source / ".local/private.md").unlink()
            (source / ".local").rmdir()
            (source / "link").symlink_to("/etc/passwd")
            with self.assertRaises(ValueError):
                archive_zip(source, root / "bad.zip")

    def test_unreviewed_license_rejected(self):
        with self.assertRaises(ValueError):
            selected_license("GPL-3.0-only")
        self.assertEqual(selected_license("Apache-2.0 OR LGPL-2.1-or-later"), "Apache-2.0")

    def test_maintenance_exception_cannot_hide_runtime_or_vulnerability(self):
        entry = dict(
            id="TEST-1",
            purl="pkg:cargo/build-only@1.0",
            kind="unmaintained",
            runtimeAllowed=False,
            expires="2027-01-01",
            reason="producer only",
        )
        component = dict(purl=entry["purl"], runtime=False)
        advisory = dict(
            id=entry["id"],
            affected=[
                dict(
                    package=dict(purl="pkg:cargo/build-only"),
                    database_specific=dict(informational="unmaintained"),
                )
            ],
        )
        policy = dict(reviewedInformationalAdvisories=[entry])
        today = dt.date(2026, 12, 5)
        self.assertEqual(
            disposition(advisory, component, policy, today)[0], "reviewed-producer-maintenance"
        )
        self.assertEqual(
            disposition(advisory, {**component, "runtime": True}, policy, today)[0], "blocking"
        )
        self.assertEqual(
            disposition({**advisory, "severity": [{"score": "9.8"}]}, component, policy, today)[0],
            "blocking",
        )
        self.assertEqual(
            disposition(advisory, component, policy, dt.date(2027, 1, 2))[0], "blocking"
        )

    def test_compliance_manifest_detects_tampering_and_mixed_attempts(self):
        with tempfile.TemporaryDirectory() as directory:
            root = pathlib.Path(directory)
            (root / "Cargo.lock").write_text("lock")
            bundle = root / "artifacts/compliance"
            bundle.mkdir(parents=True)
            (bundle / "inventory.json").write_text("{}")
            (bundle / "THIRD_PARTY_NOTICES.txt").write_text("notices")
            manifest = root / "artifacts/compliance-manifest.json"
            with (
                mock.patch.object(compliance.subprocess, "check_output", return_value="commit\n"),
                mock.patch.object(compliance, "source_fingerprint", return_value="tree"),
                mock.patch.dict(os.environ, {"GITHUB_RUN_ID": "99", "GITHUB_RUN_ATTEMPT": "1"}),
            ):
                compliance.write_compliance_manifest(bundle, manifest, root=root)
                compliance.verify_compliance_manifest(bundle, manifest, root=root, stage=True)
                self.assertEqual(
                    (root / "generated/ThirdPartyNotices.txt").read_text(), "notices"
                )
                (bundle / "THIRD_PARTY_NOTICES.txt").write_text("tampered")
                with self.assertRaisesRegex(ValueError, "digests differ"):
                    compliance.verify_compliance_manifest(bundle, manifest, root=root, stage=False)
                (bundle / "THIRD_PARTY_NOTICES.txt").write_text("notices")
                with mock.patch.dict(os.environ, {"GITHUB_RUN_ATTEMPT": "2"}):
                    with self.assertRaisesRegex(ValueError, "different CI run or attempt"):
                        compliance.verify_compliance_manifest(
                            bundle, manifest, root=root, stage=False
                        )


if __name__ == "__main__":
    unittest.main()
