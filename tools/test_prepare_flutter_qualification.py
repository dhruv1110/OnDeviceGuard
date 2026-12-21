"""The simulator-tool backport must never mutate a global SDK or unrelated inputs."""

import difflib
import hashlib
import pathlib
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import prepare_flutter_qualification as qualification
from release_common import sha256


class FlutterQualificationPreparationTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = pathlib.Path(temporary.name).resolve()
        self.sdk = self.root / ".tools/flutter"
        self.sdk.mkdir(parents=True)
        # A disposable, uncommitted repository lets git apply exercise actual file mutation.
        subprocess.run(["git", "init", "--quiet", str(self.sdk)], check=True, timeout=30)
        self.source = self.sdk / qualification.SOURCE
        self.source.parent.mkdir(parents=True)
        self.before = b"before readiness\n"
        self.after = b"after readiness\n"
        self.source.write_bytes(self.before)
        self.patch_file = self.root / qualification.PATCH
        self.patch_file.parent.mkdir(parents=True)
        self.patch_file.write_text(
            "".join(
                difflib.unified_diff(
                    self.before.decode().splitlines(keepends=True),
                    self.after.decode().splitlines(keepends=True),
                    fromfile="a/" + str(qualification.SOURCE),
                    tofile="b/" + str(qualification.SOURCE),
                )
            )
        )
        self.cache_paths = [self.sdk / name for name in qualification.CACHE_FILES]
        for cache in self.cache_paths:
            cache.parent.mkdir(parents=True, exist_ok=True)
            cache.write_bytes(b"unpatched tool cache")
        self.untouched = [
            self.sdk / "bin/internal/engine.version",
            self.sdk / "packages/flutter_tools/pubspec.yaml",
            self.sdk / "packages/flutter_tools/pubspec.lock",
            self.sdk / "bin/cache/unrelated-artifact",
        ]
        for path in self.untouched:
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(b"unchanged input")
        for name, value in {
            "ROOT": self.root,
            "ORIGINAL_SOURCE_SHA256": hashlib.sha256(self.before).hexdigest(),
            "PATCHED_SOURCE_SHA256": hashlib.sha256(self.after).hexdigest(),
            "PATCH_SHA256": sha256(self.patch_file),
        }.items():
            self.start_patch(patch.object(qualification, name, value))
        self.revision = self.start_patch(
            patch.object(
                qualification.subprocess,
                "check_output",
                return_value=qualification.BASE_REVISION + "\n",
            )
        )
        self.start_patch(patch("builtins.print"))

    def start_patch(self, patcher):
        self.addCleanup(patcher.stop)
        return patcher.start()

    def test_application_invalidates_only_tool_snapshot_and_stamp(self):
        before = {path: path.read_bytes() for path in self.untouched}
        report = qualification.prepare(self.sdk)
        self.assertEqual(self.source.read_bytes(), self.after)
        self.assertFalse(report["alreadyApplied"])
        self.assertEqual(report["upstreamCommit"], qualification.UPSTREAM_COMMIT)
        self.assertEqual(report["invalidatedCacheFiles"], list(map(str, qualification.CACHE_FILES)))
        self.assertTrue(all(not path.exists() for path in self.cache_paths))
        self.assertEqual({path: path.read_bytes() for path in self.untouched}, before)

    def test_reapplication_preserves_source_and_rebuilt_tool_cache(self):
        qualification.prepare(self.sdk)
        for path in self.cache_paths:
            path.write_bytes(b"rebuilt cache")
        report = qualification.prepare(self.sdk)
        self.assertTrue(report["alreadyApplied"])
        self.assertEqual(report["invalidatedCacheFiles"], [])
        self.assertEqual(self.source.read_bytes(), self.after)
        self.assertTrue(all(path.exists() for path in self.cache_paths))

    def test_wrong_revision_is_rejected_without_mutation(self):
        self.revision.return_value = "wrong-revision\n"
        with self.assertRaisesRegex(ValueError, "revision differs"):
            qualification.prepare(self.sdk)
        self.assertEqual(self.source.read_bytes(), self.before)
        self.assertTrue(all(path.exists() for path in self.cache_paths))

    def test_source_tampering_is_rejected_without_cache_invalidation(self):
        self.source.write_bytes(b"unexpected source")
        with self.assertRaisesRegex(ValueError, "Unexpected Flutter simulator source"):
            qualification.prepare(self.sdk)
        self.assertTrue(all(path.exists() for path in self.cache_paths))

    def test_patch_tampering_is_rejected_without_mutation(self):
        self.patch_file.write_bytes(self.patch_file.read_bytes() + b"\n")
        with self.assertRaisesRegex(ValueError, "patch checksum differs"):
            qualification.prepare(self.sdk)
        self.assertEqual(self.source.read_bytes(), self.before)
        self.assertTrue(all(path.exists() for path in self.cache_paths))

    def test_global_and_fvm_paths_are_rejected_before_running_git(self):
        for path in (
            self.root / "fvm/versions/3.44.6",
            pathlib.Path("/opt/flutter"),
            self.root / ".tools",
            self.root / ".tools/../../global-sdk",
        ):
            with self.subTest(path=path), self.assertRaises(ValueError):
                qualification.prepare(path)
        self.revision.assert_not_called()

    def test_sdk_symlink_is_rejected(self):
        link = self.root / ".tools/linked-sdk"
        link.symlink_to(self.sdk, target_is_directory=True)
        with self.assertRaisesRegex(ValueError, "symlinks"):
            qualification.prepare(link)
        self.revision.assert_not_called()

    def test_tools_ancestor_symlink_is_rejected(self):
        actual_tools = self.root / "owned-tool-files"
        (self.root / ".tools").rename(actual_tools)
        (self.root / ".tools").symlink_to(actual_tools, target_is_directory=True)
        with self.assertRaisesRegex(ValueError, "symlinks"):
            qualification.prepare(self.sdk)
        self.revision.assert_not_called()

    def test_source_symlink_is_rejected(self):
        self.source.unlink()
        target = self.root / "global-source.dart"
        target.write_bytes(self.before)
        self.source.symlink_to(target)
        with self.assertRaisesRegex(ValueError, "symlinks"):
            qualification.prepare(self.sdk)
        self.assertEqual(target.read_bytes(), self.before)

    def test_cache_symlink_is_rejected_before_source_changes(self):
        target = self.root / "global-tool-cache"
        target.write_bytes(b"global cache")
        self.cache_paths[0].unlink()
        self.cache_paths[0].symlink_to(target)
        with self.assertRaisesRegex(ValueError, "symlinks"):
            qualification.prepare(self.sdk)
        self.assertEqual(target.read_bytes(), b"global cache")
        self.assertEqual(self.source.read_bytes(), self.before)

    def test_cache_directory_is_rejected_before_source_changes(self):
        self.cache_paths[0].unlink()
        self.cache_paths[0].mkdir()
        with self.assertRaisesRegex(ValueError, "Unsafe Flutter tool cache entry"):
            qualification.prepare(self.sdk)
        self.assertEqual(self.source.read_bytes(), self.before)

    def test_unexpected_post_application_bytes_cannot_be_accepted(self):
        with patch.object(qualification.subprocess, "run"):
            with self.assertRaisesRegex(ValueError, "Patched Flutter simulator checksum differs"):
                qualification.prepare(self.sdk)
        self.assertTrue(all(path.exists() for path in self.cache_paths))


class VendoredFlutterPatchTests(unittest.TestCase):
    def test_pinned_patch_has_only_the_six_simulator_production_hunks(self):
        patch_file = qualification.ROOT / qualification.PATCH
        self.assertEqual(sha256(patch_file), qualification.PATCH_SHA256)
        lines = patch_file.read_text().splitlines()
        self.assertEqual(
            [line for line in lines if line.startswith("--- ")],
            ["--- a/" + str(qualification.SOURCE)],
        )
        self.assertEqual(
            [line for line in lines if line.startswith("+++ ")],
            ["+++ b/" + str(qualification.SOURCE)],
        )
        self.assertEqual(sum(line.startswith("@@ ") for line in lines), 6)


if __name__ == "__main__":
    unittest.main()
