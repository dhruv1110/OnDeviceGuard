#!/usr/bin/env python3
"""Prepare registry inputs and a self-contained, inspectable Swift SDK. Never uploads."""

import argparse
import json
import os
import pathlib
import shutil
import subprocess

from prepare_release import PUBLIC_DOCS, ROOT, check_private_files, copy_file, prepare
from release_common import archive_zip, sha256


def assemble(
    online=False,
    pgp_public_key=None,
    *,
    check_checksum=False,
    include_core=False,
    qualification_profile="physical",
):
    prepare(
        online=online,
        pgp_public_key=pgp_public_key,
        check_checksum=check_checksum,
        qualification_profile=qualification_profile,
    )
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
        "generated/PackAccess.swift",
        "generated/PackIds.swift",
        "generated/NoticeAccess.swift",
        "generated/PrivacyInfo.xcprivacy",
        "generated/ThirdPartyNotices.txt",
        "generated/OnDeviceGuardFFI.h",
        "generated/OnDeviceGuardFFI.modulemap",
        "native/apple/Tests/ContractTests.swift",
        "native/apple/Tests/DeveloperNoticeTests.swift",
        "fixtures/contract-v1.json",
        "fixtures/contract-v2.json",
        "fixtures/contract-v1.sha256",
        "fixtures/contract-v2.sha256",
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
    if include_core:
        subprocess.run(
            [str(ROOT / "tools/cargo.sh"), "package", "-p", "ondevice-guard-core", "--locked"],
            cwd=ROOT,
            check=True,
        )
        name = f"ondevice-guard-core-{manifest['version']}.crate"
        copy_file(ROOT / "target/package" / name, output / name)
        manifest["artifacts"].append(
            dict(name=name, bytes=(output / name).stat().st_size, sha256=sha256(output / name))
        )
        manifest["schemaVersion"] = 2
        manifest["producerRunId"] = os.environ.get("GITHUB_RUN_ID")
        manifest["producerRunAttempt"] = os.environ.get("GITHUB_RUN_ATTEMPT")
    (output / "publication-manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")
    (ROOT / ".local/publication-readiness.json").write_text(json.dumps(manifest, indent=2) + "\n")
    print("Self-contained SPM candidate prepared.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--online", action="store_true")
    parser.add_argument("--pgp-public-key", type=pathlib.Path)
    parser.add_argument("--check-checksum", action="store_true")
    parser.add_argument("--include-core", action="store_true")
    parser.add_argument(
        "--qualification-profile", choices=["physical", "hosted"], default="physical"
    )
    args = parser.parse_args()
    assemble(
        online=args.online,
        pgp_public_key=args.pgp_public_key,
        check_checksum=args.check_checksum,
        include_core=args.include_core,
        qualification_profile=args.qualification_profile,
    )
