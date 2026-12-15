#!/usr/bin/env python3
"""Apply the official simulator log-readiness fix to an owned Flutter 3.44.6 clone.

The production-only backport of flutter/flutter#193142 changes host tooling, not
the Flutter engine or SDK/runtime dependencies. Global and FVM SDKs are rejected.
"""

from __future__ import annotations

import argparse
import json
import pathlib
import subprocess

from release_common import ROOT, sha256
from release_validation import require

BASE_REVISION = "ee80f08bbf97172ec030b8751ceab557177a34a6"
UPSTREAM_COMMIT = "c3ed85ef987759ee54a6bce275490cde2a238dc1"
UPSTREAM_PATCH_SHA256 = "31ff005d55f21527520575335ce30627726b11fe12b6672a3b5e98cefe3d1efb"
PATCH_SHA256 = "18c7542f1383a9369db113833552c45abd0e31cdbecd6d022f65788c0f0b02eb"
ORIGINAL_SOURCE_SHA256 = "06f47d1bf5f51a604f4a90a18e17832af1948798c8922b16976921496a0dd465"
PATCHED_SOURCE_SHA256 = "0fcf4bd1ae9c67f13f57d67882f23bed2cf71430cc0c3a2206605bcffb847605"
SOURCE = pathlib.Path("packages/flutter_tools/lib/src/ios/simulators.dart")
PATCH = pathlib.Path("tools/patches/flutter-simulator-log-readiness.patch")
CACHE_FILES = (
    pathlib.Path("bin/cache/flutter_tools.stamp"),
    pathlib.Path("bin/cache/flutter_tools.snapshot"),
)


def require_owned_path(path):
    """Reject symlinks in any relevant path, including the .tools ancestor."""
    require(path.is_relative_to(ROOT), "Path must stay inside the workspace")
    for entry in (path, *path.parents):
        if entry == ROOT.parent:
            break
        require(not entry.is_symlink(), "Qualification SDK paths cannot contain symlinks")
    require(path.resolve().is_relative_to(ROOT.resolve()), "Path escaped the workspace")


def prepare(sdk):
    sdk = pathlib.Path(sdk).absolute()
    owned = ROOT / ".tools"
    require(sdk != owned and sdk.is_relative_to(owned), "SDK must be a clone beneath ROOT/.tools")
    require_owned_path(sdk)
    require(sdk.resolve().is_relative_to(owned.resolve()), "SDK escaped ROOT/.tools")
    require(sdk.is_dir(), "Create the task-owned Flutter clone first")
    require_owned_path(sdk / ".git")
    require((sdk / ".git").is_dir(), "SDK must be a task-owned Git clone")
    revision = subprocess.check_output(
        ["git", "-C", str(sdk), "rev-parse", "HEAD"], text=True, timeout=30
    ).strip()
    require(
        revision == BASE_REVISION, "Qualification SDK revision differs from pinned Flutter 3.44.6"
    )
    source = sdk / SOURCE
    require_owned_path(source)
    require(source.is_file(), "Missing Flutter simulator implementation")
    original_digest = sha256(source)
    require(
        original_digest in {ORIGINAL_SOURCE_SHA256, PATCHED_SOURCE_SHA256},
        "Unexpected Flutter simulator source; refusing to patch",
    )
    patch = ROOT / PATCH
    require_owned_path(patch)
    require(sha256(patch) == PATCH_SHA256, "Vendored Flutter patch checksum differs")
    # Validate the cache targets before changing source. Only these two files are invalidated.
    for relative in CACHE_FILES:
        cache = sdk / relative
        require_owned_path(cache)
        require(not cache.exists() or cache.is_file(), "Unsafe Flutter tool cache entry")
    if original_digest == ORIGINAL_SOURCE_SHA256:
        subprocess.run(["git", "apply", "--check", str(patch)], cwd=sdk, check=True, timeout=30)
        subprocess.run(["git", "apply", str(patch)], cwd=sdk, check=True, timeout=30)
    require(sha256(source) == PATCHED_SOURCE_SHA256, "Patched Flutter simulator checksum differs")
    # Flutter's bootstrap stamp keys on HEAD/arguments, not Dart source mtimes.
    # Only invalidate when transitioning from unpatched -> patched so already-patched clones keep their rebuilt snapshot.
    invalidated = []
    if original_digest == ORIGINAL_SOURCE_SHA256:
        for relative in CACHE_FILES:
            cache = sdk / relative
            if cache.exists():
                cache.unlink()
                invalidated.append(str(relative))
    report = dict(
        schemaVersion=1,
        sdk=str(sdk.relative_to(ROOT)),
        baseRevision=revision,
        upstreamCommit=UPSTREAM_COMMIT,
        upstreamPatchSha256=UPSTREAM_PATCH_SHA256,
        adaptedPatchSha256=PATCH_SHA256,
        simulatorToolSourceSha256=PATCHED_SOURCE_SHA256,
        alreadyApplied=original_digest == PATCHED_SOURCE_SHA256,
        invalidatedCacheFiles=invalidated,
        scope="Simulator qualification host-tool backport only; engine and runtime dependency pins unchanged.",
    )
    print(json.dumps(report, indent=2))
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--sdk", type=pathlib.Path, default=ROOT / ".tools/flutter")
    prepare(parser.parse_args().sdk)
