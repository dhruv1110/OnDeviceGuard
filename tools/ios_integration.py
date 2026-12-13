#!/usr/bin/env python3
"""Run the shared Flutter/native corpus on a newly owned iOS simulator only."""

from __future__ import annotations

import argparse
import datetime as dt
import hashlib
import json
import pathlib
import re
import subprocess
import sys

from release_common import ROOT, sha256, source_fingerprint
from release_validation import require, verify_attested_files

APPLE_FRAMEWORK = pathlib.Path("artifacts/apple/OnDeviceGuardFFI.xcframework")
FLUTTER_FRAMEWORK = pathlib.Path(
    "packages/ondevice_guard/ios/ondevice_guard/Frameworks/OnDeviceGuardFFI.xcframework"
)
APPLE_ATTESTATION = pathlib.Path("artifacts/apple-build.json")
INTEGRATION_INPUTS = (
    "packages/ondevice_guard/example/integration_test/plugin_integration_test.dart",
    "packages/ondevice_guard/example/assets/contract-v1.json",
    "packages/ondevice_guard/example/assets/contract-v2.json",
)


def simulator_configuration(runtimes):
    """Select an available runtime and a phone type that runtime actually supports."""
    preferred = "com.apple.CoreSimulator.SimDeviceType.iPhone-16"
    available = []
    for runtime in runtimes:
        if runtime.get("isAvailable") is not True or ".iOS-" not in runtime["identifier"]:
            continue
        phones = [
            device["identifier"]
            for device in runtime.get("supportedDeviceTypes", [])
            if device.get("productFamily") == "iPhone"
        ]
        if phones:
            available.append((runtime, preferred if preferred in phones else phones[0]))
    require(available, "Install an available iOS simulator runtime with a supported phone type")
    runtime, device_type = max(
        available,
        key=lambda pair: (
            tuple(map(int, re.findall(r"\d+", pair[0]["version"]))),
            pair[1] == preferred,
        ),
    )
    return runtime["identifier"], device_type


def verified_inputs(fingerprint):
    """Bind the simulator's native copy and test inputs before distribution assembly."""
    attestation_path = ROOT / APPLE_ATTESTATION
    require(not attestation_path.is_symlink(), "Apple build attestation cannot be a symlink")
    attestation_bytes = attestation_path.read_bytes()
    attestation = json.loads(attestation_bytes)
    verify_attested_files(ROOT / APPLE_FRAMEWORK, attestation, fingerprint, ROOT, label="Apple SDK")
    copied_artifacts = {
        str(FLUTTER_FRAMEWORK / pathlib.Path(name).relative_to(APPLE_FRAMEWORK)): digest
        for name, digest in attestation["artifacts"].items()
    }
    verify_attested_files(
        ROOT / FLUTTER_FRAMEWORK,
        {**attestation, "artifacts": copied_artifacts},
        fingerprint,
        ROOT,
        label="Flutter Apple SDK",
    )
    input_hashes = {}
    for name in INTEGRATION_INPUTS:
        path = ROOT / name
        require(
            not path.is_symlink() and path.resolve().is_relative_to(ROOT.resolve()),
            "Unsafe integration input: " + name,
        )
        input_hashes[name] = sha256(path)
    return dict(
        appleBuildAttestationSha256=hashlib.sha256(attestation_bytes).hexdigest(),
        integrationInputSha256=input_hashes,
    )


def cleanup_simulator(device):
    """Attempt both owned cleanup operations, even if shutdown fails or times out."""
    errors = []
    for operation in ("shutdown", "delete"):
        try:
            subprocess.run(
                ["xcrun", "simctl", operation, device],
                capture_output=True,
                check=operation == "delete",
                timeout=60,
            )
        except (OSError, subprocess.SubprocessError) as error:
            errors.append(error)
    return errors


def run(flutter, output):
    fingerprint = source_fingerprint()
    binding = verified_inputs(fingerprint)
    runtimes = json.loads(
        subprocess.check_output(
            ["xcrun", "simctl", "list", "runtimes", "--json"], text=True, timeout=60
        )
    )["runtimes"]
    runtime, device_type = simulator_configuration(runtimes)
    device = subprocess.check_output(
        [
            "xcrun",
            "simctl",
            "create",
            "OnDeviceGuard-qualification",
            device_type,
            runtime,
        ],
        text=True,
        timeout=60,
    ).strip()
    require(bool(re.fullmatch(r"[A-Fa-f0-9-]{36}", device)), "Unexpected simulator identifier")
    try:
        output.mkdir(parents=True, exist_ok=True)
        log = output / "integration.log"
        subprocess.run(["xcrun", "simctl", "boot", device], check=True, timeout=60)
        subprocess.run(["xcrun", "simctl", "bootstatus", device, "-b"], check=True, timeout=240)
        with log.open("w") as stream:
            result = subprocess.run(
                [
                    str(flutter),
                    "test",
                    "--verbose",
                    "integration_test/plugin_integration_test.dart",
                    "-d",
                    device,
                ],
                cwd=ROOT / "packages/ondevice_guard/example",
                stdout=stream,
                stderr=subprocess.STDOUT,
                timeout=1200,
            )
    finally:
        original_error = sys.exception()
        cleanup_errors = cleanup_simulator(device)
        if original_error is not None:
            for error in cleanup_errors:
                original_error.add_note(
                    "Owned simulator cleanup also failed: " + type(error).__name__
                )
    try:
        unchanged_inputs = verified_inputs(fingerprint) == binding
    except (OSError, ValueError, KeyError, TypeError):
        unchanged_inputs = False
    report = dict(
        schemaVersion=1,
        checkedAt=dt.datetime.now(dt.timezone.utc).isoformat(),
        sourceFingerprint=fingerprint,
        **binding,
        runtime=runtime,
        simulatorDeviceType=device_type,
        deviceClass="simulator",
        logSha256=sha256(log),
        cleanupPassed=not cleanup_errors,
        cleanupErrorTypes=[type(error).__name__ for error in cleanup_errors],
        artifactAndInputRecheckPassed=unchanged_inputs,
        passed=result.returncode == 0
        and not cleanup_errors
        and unchanged_inputs
        and source_fingerprint() == fingerprint,
        scope="Shared synthetic corpus through Dart/Pigeon/Swift/Rust on an owned simulator; no physical-device, minimum-OS or full-host egress claim.",
    )
    (output / "report.json").write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps(report, indent=2))
    if not report["passed"]:
        print("\n".join(log.read_text().splitlines()[-30:]))
    return report["passed"]


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--flutter", type=pathlib.Path, default="flutter")
    parser.add_argument(
        "--output", type=pathlib.Path, default=ROOT / ".local/qualification/ios-simulator"
    )
    args = parser.parse_args()
    raise SystemExit(0 if run(args.flutter, args.output) else 1)
