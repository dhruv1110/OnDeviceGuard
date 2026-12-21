#!/usr/bin/env python3
"""Export allowlisted qualification receipts and verify one exact hosted CI run.

This preparation/verification module never creates releases or publishes packages.
Only the three explicitly named JSON receipts leave .local; raw logs never do.
"""

from __future__ import annotations

import argparse
import datetime as dt
import json
import os
import pathlib
import re

from cd_common import REPOSITORY, command, gh, verify_artifacts, write_json
from release_common import ROOT, sha256, source_fingerprint
from release_validation import require, require_recent_report
from release_version import check

JOBS = (
    "core",
    "flutter-source",
    "compliance",
    "apple",
    "android-build",
    "android-runtime",
    "core-sanitizers",
    "assemble",
)
RECEIPTS = ("native", "sanitizers", "android")
FIELDS = {
    "passed",
    "checkedAt",
    "queriedAt",
    "sourceFingerprint",
    "sourceCommit",
    "deviceClass",
    "pageSizeBytes",
    "positiveControlPassed",
    "positiveControl",
    "logInspectionCompleted",
    "appLogInspectionCompleted",
    "syntheticMarkerHits",
    "appLogSyntheticMarkerHits",
    "observedOutboundAttempts",
    "observedNetworkApiAttempts",
    "capturedOutputContainsSentinel",
    "cleanupPassed",
    "artifactAndInputRecheckPassed",
    "apkSha256",
    "coreLibrarySha256",
    "appleBuildAttestationSha256",
    "lockSha256",
    "inventorySha256",
    "logSha256",
    "kind",
    "runnerSourceFingerprint",
    "toolchain",
    "helperSha256",
    "corpusPassed",
    "observerLoaded",
    "releaseAppRedactionPassed",
    "handleCleanupCompleted",
    "scope",
}


def read(path):
    require(path.is_file() and not path.is_symlink(), "Missing/unsafe receipt")
    return json.loads(path.read_text())


def identity():
    return dict(
        schemaVersion=1,
        checkedAt=dt.datetime.now(dt.timezone.utc).isoformat(),
        passed=True,
        sourceCommit=command(["git", "rev-parse", "HEAD"]).decode().strip(),
        sourceTreeFingerprint=source_fingerprint(include_inventory=False),
        runId=os.environ.get("GITHUB_RUN_ID"),
        runAttempt=os.environ.get("GITHUB_RUN_ATTEMPT"),
    )


def receipt(path, *, fingerprint=None):
    value = read(ROOT / path)
    require_recent_report(
        value, "queriedAt" if "queriedAt" in value else "checkedAt", label="qualification"
    )
    if fingerprint:
        require(value.get("sourceFingerprint") == fingerprint, "Receipt candidate mismatch")
    return {k: v for k, v in value.items() if k in FIELDS}


def export(kind):
    result = identity()
    tree = result["sourceTreeFingerprint"]
    if kind == "native":
        manifest = read(ROOT / "artifacts/distribution/publication-manifest.json")
        fingerprint = manifest["sourceFingerprint"]
        result.update(
            manifestSha256=sha256(ROOT / "artifacts/distribution/publication-manifest.json"),
            sourceFingerprint=fingerprint,
            iosSimulatorSmoke=receipt(
                ".local/qualification/ios-simulator/report.json", fingerprint=fingerprint
            ),
            iosHostPrivacy=receipt(
                ".local/qualification/host-privacy/ios.json", fingerprint=fingerprint
            ),
            corePrivacy=receipt(".local/security/privacy/report.json", fingerprint=fingerprint),
            osv=receipt(".local/security/osv-report.json"),
            rustsec=receipt(".local/security/rustsec-evidence.json"),
        )
        require(
            result["rustsec"]["lockSha256"] == sha256(ROOT / "Cargo.lock"), "Stale RustSec evidence"
        )
        require(
            result["osv"]["inventorySha256"]
            == sha256(ROOT / "artifacts/compliance/inventory.json"),
            "Stale compliance evidence",
        )
        require(manifest["sourceCommit"] == result["sourceCommit"], "Manifest commit mismatch")
    elif kind == "sanitizers":
        for sanitizer in ("address", "thread"):
            result[sanitizer] = receipt(
                f".local/security/sanitizers/{sanitizer}.json", fingerprint=tree
            )
            require(
                result[sanitizer]["positiveControlPassed"] is True, "Sanitizer control did not pass"
            )
            require(
                result[sanitizer]["lockSha256"] == sha256(ROOT / "Cargo.lock"),
                "Stale sanitizer lock",
            )
    elif kind == "android":
        result.update(
            android16kEmulatorSmoke=receipt(".local/qualification/android-runtime.json"),
            androidHostPrivacy=receipt(".local/qualification/host-privacy/android.json"),
        )
        require(
            result["android16kEmulatorSmoke"]["runnerSourceFingerprint"] == tree,
            "Android runner source mismatch",
        )
    else:
        raise ValueError("Unknown qualification lane")
    write_json(ROOT / f"artifacts/qualification/{kind}.json", result)


def verify_run(run, jobs, commit):
    require(run.get("head_sha") == commit, "CI qualified a different source commit")
    require(
        run.get("repository", {}).get("full_name") == REPOSITORY,
        "CI belongs to a different repository",
    )
    require(run.get("path") == ".github/workflows/ci.yml", "Unexpected qualification workflow")
    require(
        run.get("event") == "workflow_dispatch",
        "Full release qualification must be explicitly dispatched",
    )
    require(
        run.get("status") == "completed" and run.get("conclusion") == "success",
        "CI run did not pass",
    )
    named = {}
    for job in jobs:
        require(job["name"] not in named, "Duplicate qualification job")
        named[job["name"]] = job
    require(
        all(named.get(name, {}).get("conclusion") == "success" for name in JOBS),
        "Missing, failed or skipped qualification job",
    )


def verify_receipts(manifest, receipts, run, *, tree, lock_sha):
    fingerprint = manifest["sourceFingerprint"]
    for name in RECEIPTS:
        value = receipts[name]
        require_recent_report(value, "checkedAt", label=name)
        require(
            value["sourceCommit"] == manifest["sourceCommit"]
            and value["sourceTreeFingerprint"] == tree,
            "Qualification source identity mismatch",
        )
        require(
            str(value["runId"]) == str(run["id"])
            and str(value["runAttempt"]) == str(run["run_attempt"]),
            "Mixed CI run/attempt receipts; rerun all qualification jobs",
        )
    native, sanitizers, android = (receipts[name] for name in RECEIPTS)
    for parent, key, device in (
        (native, "iosSimulatorSmoke", "simulator"),
        (native, "iosHostPrivacy", "simulator"),
        (android, "android16kEmulatorSmoke", "emulator"),
        (android, "androidHostPrivacy", "emulator"),
    ):
        value = parent[key]
        require_recent_report(value, "checkedAt", label=key)
        require(
            value.get("sourceFingerprint") == fingerprint and value.get("deviceClass") == device,
            "Hosted evidence belongs to a different candidate/runtime",
        )
        if key.startswith("android"):
            require(
                value.get("pageSizeBytes") == 16384, "Hosted Android did not execute on 16 KB pages"
            )
            require(
                value.get("coreLibrarySha256") in manifest["androidNativeHashes"].values(),
                "Different Android engine was tested",
            )
        if key == "iosSimulatorSmoke":
            require(
                value.get("cleanupPassed") is True
                and value.get("artifactAndInputRecheckPassed") is True,
                "iOS simulator artifact recheck/cleanup did not complete",
            )
        if key == "android16kEmulatorSmoke":
            require(
                value.get("releaseAppRedactionPassed") is True
                and value.get("handleCleanupCompleted") is True
                and value.get("appLogInspectionCompleted") is True
                and value.get("appLogSyntheticMarkerHits") == 0,
                "Android redaction, cleanup or log inspection did not complete",
            )
        if key.endswith("HostPrivacy"):
            require(
                value.get("positiveControlPassed") is True
                and value.get("logInspectionCompleted") is True
                and value.get("cleanupPassed") is True
                and value.get("syntheticMarkerHits") == 0
                and value.get("observedOutboundAttempts") == 0,
                "Incomplete or failed host privacy observation",
            )
    apple_binding = native["iosHostPrivacy"].get("appleBuildAttestationSha256")
    require(
        isinstance(apple_binding, str)
        and bool(apple_binding)
        and apple_binding == native["iosSimulatorSmoke"].get("appleBuildAttestationSha256"),
        "iOS host tests observed different Apple artifacts",
    )
    for name in ("osv", "rustsec", "corePrivacy"):
        value = native[name]
        require_recent_report(value, "queriedAt" if name == "osv" else "checkedAt", label=name)
    require(native["rustsec"]["lockSha256"] == lock_sha, "Stale RustSec dependency graph")
    require(
        native["corePrivacy"]["sourceFingerprint"] == fingerprint
        and native["corePrivacy"].get("positiveControl") is True
        and native["corePrivacy"].get("observedNetworkApiAttempts") == 0
        and native["corePrivacy"].get("capturedOutputContainsSentinel") is False,
        "Core privacy evidence mismatch",
    )
    for name in ("address", "thread"):
        value = sanitizers[name]
        require_recent_report(value, "checkedAt", label=name)
        require(
            value.get("positiveControlPassed") is True
            and value.get("sourceFingerprint") == tree
            and value.get("lockSha256") == lock_sha,
            "Sanitizer candidate/control mismatch",
        )


def verify(folder, run_id, *, root=ROOT):
    manifest = read(folder / "publication-manifest.json")
    commit = command(["git", "rev-parse", "HEAD"], cwd=root).decode().strip()
    require(
        manifest.get("schemaVersion") == 2 and manifest.get("sourceCommit") == commit,
        "Invalid candidate manifest identity",
    )
    require(
        manifest.get("qualificationProfile") == "hosted", "CD requires the explicit hosted profile"
    )
    require(manifest.get("localPreparationPassed") is True, "Candidate preparation did not pass")
    check(manifest["version"], root=root)
    verify_artifacts(folder, manifest)
    version = manifest["version"]
    expected = {
        f"OnDeviceGuardFFI-{version}.xcframework.zip",
        f"OnDeviceGuard-SPM-{version}.zip",
        f"ondevice_guard-{version}-pub-inputs.zip",
        f"OnDeviceGuard-Central-{version}-unsigned.zip",
        f"ondevice-guard-core-{version}.crate",
    }
    require(
        {a["name"] for a in manifest["artifacts"]} == expected, "Unexpected/missing SDK artifacts"
    )
    binary = next(a for a in manifest["artifacts"] if a["name"].startswith("OnDeviceGuardFFI-"))
    checksum = re.findall(
        r'^let releaseChecksum = "([a-f0-9]{64})"$', (root / "Package.swift").read_text(), re.M
    )
    require(checksum == [binary["sha256"]], "Swift checksum differs from committed candidate")
    run = gh(f"actions/runs/{int(run_id)}")
    jobs = gh(f"actions/runs/{int(run_id)}/attempts/{int(run['run_attempt'])}/jobs?per_page=100")[
        "jobs"
    ]
    verify_run(run, jobs, commit)
    require(
        str(manifest["producerRunId"]) == str(run_id)
        and str(manifest["producerRunAttempt"]) == str(run["run_attempt"]),
        "Stale producer attempt",
    )
    receipts = {name: read(folder / f"{name}.json") for name in RECEIPTS}
    require(
        receipts["native"]["manifestSha256"] == sha256(folder / "publication-manifest.json"),
        "Producer manifest was modified",
    )
    verify_receipts(
        manifest,
        receipts,
        run,
        tree=source_fingerprint(root, include_inventory=False),
        lock_sha=sha256(root / "Cargo.lock"),
    )
    return manifest


def download(run_id, folder, *, root=ROOT):
    commit = command(["git", "rev-parse", "HEAD"], cwd=root).decode().strip()
    run = gh(f"actions/runs/{int(run_id)}")
    jobs = gh(f"actions/runs/{int(run_id)}/attempts/{int(run['run_attempt'])}/jobs?per_page=100")[
        "jobs"
    ]
    verify_run(run, jobs, commit)  # Establish provenance before gh extracts any downloaded bytes.
    require(not folder.exists(), "Candidate download folder already exists")
    folder.mkdir(parents=True)
    for artifact in (
        "sdk-local-distributions",
        "sdk-native-qualification",
        "sdk-sanitizer-qualification",
        "sdk-android-qualification",
    ):
        command(
            [
                "gh",
                "run",
                "download",
                str(int(run_id)),
                "--repo",
                REPOSITORY,
                "--name",
                artifact,
                "--dir",
                str(folder),
            ],
            timeout=300,
        )


def write_android_meta(apk_path, central_zip_path, output_path, *, root=ROOT):
    """Record a cross-job integrity manifest for the candidate APK and Central bundle."""
    require(apk_path.is_file() and not apk_path.is_symlink(), "Missing candidate APK")
    require(
        central_zip_path.is_file() and not central_zip_path.is_symlink(),
        "Missing unsigned Central bundle",
    )
    commit = command(["git", "rev-parse", "HEAD"], cwd=root).decode().strip()
    meta = dict(
        schemaVersion=1,
        sourceCommit=commit,
        sourceFingerprint=source_fingerprint(root),
        sourceTreeFingerprint=source_fingerprint(root, include_inventory=False),
        apkSha256=sha256(apk_path),
        centralZipSha256=sha256(central_zip_path),
        androidNativeHashes={
            abi: sha256(root / f"native/android/guard/src/main/jniLibs/{abi}/libondevice_guard.so")
            for abi in ("arm64-v8a", "x86_64")
        },
        runId=os.environ.get("GITHUB_RUN_ID"),
        runAttempt=os.environ.get("GITHUB_RUN_ATTEMPT"),
    )
    write_json(output_path, meta)
    return meta


def verify_android_meta(meta_path, apk_path, *, root=ROOT):
    """Verify the candidate APK passed from android-build matches this commit and attempt."""
    meta = read(meta_path)
    require(apk_path.is_file() and not apk_path.is_symlink(), "Missing candidate APK")
    commit = command(["git", "rev-parse", "HEAD"], cwd=root).decode().strip()
    require(meta.get("sourceCommit") == commit, "Android build metadata commit mismatch")
    require(
        meta.get("sourceTreeFingerprint") == source_fingerprint(root, include_inventory=False),
        "Android build metadata source tree mismatch",
    )
    if os.environ.get("GITHUB_RUN_ID"):
        require(
            str(meta.get("runId")) == str(os.environ.get("GITHUB_RUN_ID"))
            and str(meta.get("runAttempt")) == str(os.environ.get("GITHUB_RUN_ATTEMPT")),
            "Android candidate APK belongs to a different CI run or attempt",
        )
    require(meta.get("apkSha256") == sha256(apk_path), "Candidate APK digest mismatch")
    return meta


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="action", required=True)
    sub.add_parser("export").add_argument("lane", choices=RECEIPTS)
    validate = sub.add_parser("verify")
    validate.add_argument("--run-id", required=True, type=int)
    validate.add_argument("--folder", type=pathlib.Path, default=ROOT / "artifacts/candidate")
    validate.add_argument("--download", action="store_true")
    android_meta = sub.add_parser("android-meta")
    android_meta.add_argument("--mode", choices=["write", "verify"], required=True)
    android_meta.add_argument(
        "--apk", type=pathlib.Path, default=ROOT / "artifacts/qualification/app-release.apk"
    )
    android_meta.add_argument("--central-zip", type=pathlib.Path)
    android_meta.add_argument(
        "--output", type=pathlib.Path, default=ROOT / "artifacts/android-build-meta.json"
    )
    args = parser.parse_args()
    if args.action == "export":
        export(args.lane)
    elif args.action == "android-meta":
        if args.mode == "write":
            require(args.central_zip is not None, "Provide --central-zip when writing android-meta")
            write_android_meta(args.apk, args.central_zip, args.output)
            print("Android build metadata written.")
        else:
            verify_android_meta(args.output, args.apk)
            print("Android build metadata and APK digest verified.")
    else:
        if args.download:
            download(args.run_id, args.folder)
        verify(args.folder, args.run_id)
        print("Exact candidate, artifacts and hosted qualification verified.")
