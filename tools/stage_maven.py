#!/usr/bin/env python3
"""Build and attest every staged Maven artifact against stable candidate source."""

import json
import shutil
import subprocess
import tomllib

from release_common import ROOT, sha256, source_fingerprint


def stage():
    before = source_fingerprint()
    version = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["package"]["version"]
    folder = ROOT / "native/android/build/maven/io/github/dhruv1110/ondevice-guard" / version
    if folder.exists():
        shutil.rmtree(folder)
    subprocess.run(
        [
            str(ROOT / "native/android/gradlew"),
            "-p",
            str(ROOT / "native/android"),
            ":guard:publishReleasePublicationToStagingRepository",
            "--no-daemon",
        ],
        check=True,
        cwd=ROOT,
    )
    if before != source_fingerprint():
        raise ValueError("Source changed during Maven staging")
    files = [p for p in folder.rglob("*") if p.is_file()]
    if not files or any(p.is_symlink() for p in files):
        raise ValueError("Empty/unsafe Maven publication")
    report = dict(
        schemaVersion=1,
        sourceFingerprint=before,
        artifacts={str(p.relative_to(ROOT)): sha256(p) for p in files},
    )
    (ROOT / "artifacts/maven-build.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    stage()
