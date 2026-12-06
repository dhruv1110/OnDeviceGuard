#!/usr/bin/env python3
"""Prepare registry inputs and a self-contained, inspectable Swift SDK. Never uploads."""

import argparse
import json
import pathlib
import shutil

from prepare_release import PUBLIC_DOCS, ROOT, check_private_files, copy_file, prepare
from release_common import archive_zip


def assemble(online=False, pgp_public_key=None):
    prepare(online=online, pgp_public_key=pgp_public_key)
    output = ROOT / "artifacts/distribution"
    manifest = json.loads((output / "publication-manifest.json").read_text())
    stage = output / "spm/OnDeviceGuard"
    if stage.exists():
        shutil.rmtree(stage)
    files = [
        "Package.swift",
        "LICENSE-MIT",
        "LICENSE-APACHE",
        *PUBLIC_DOCS,
        "generated/OnDeviceGuard.swift",
        "generated/TextAccess.swift",
        "generated/NoticeAccess.swift",
        "generated/PrivacyInfo.xcprivacy",
        "generated/ThirdPartyNotices.txt",
        "generated/OnDeviceGuardFFI.h",
        "generated/OnDeviceGuardFFI.modulemap",
        "native/apple/Tests/ContractTests.swift",
        "fixtures/contract-v1.json",
        "fixtures/contract-v1.sha256",
    ]
    for name in files:
        check_private_files([ROOT / name])
        copy_file(ROOT / name, stage / name)
    for source, destination in [
        (
            ROOT / "artifacts/apple/OnDeviceGuardFFI.xcframework",
            stage / "artifacts/apple/OnDeviceGuardFFI.xcframework",
        ),
        (ROOT / "artifacts/compliance", stage / "ThirdParty"),
    ]:
        check_private_files(list(source.rglob("*")))
        shutil.copytree(source, destination)
    manifest["artifacts"].append(
        archive_zip(stage, output / f"OnDeviceGuard-SPM-{manifest['version']}.zip")
    )
    (output / "publication-manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")
    (ROOT / ".local/publication-readiness.json").write_text(json.dumps(manifest, indent=2) + "\n")
    print("Self-contained SPM candidate prepared.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--online", action="store_true")
    parser.add_argument("--pgp-public-key", type=pathlib.Path)
    args = parser.parse_args()
    assemble(online=args.online, pgp_public_key=args.pgp_public_key)
