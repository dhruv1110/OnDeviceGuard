#!/usr/bin/env python3
"""Run the shared Flutter/native corpus on a newly owned iOS simulator only."""

from __future__ import annotations

import argparse
import datetime as dt
import json
import pathlib
import re
import subprocess

from release_common import ROOT, sha256, source_fingerprint
from release_validation import require


def runtime_identifier(runtimes):
    available = [
        runtime
        for runtime in runtimes
        if runtime.get("isAvailable") is True and ".iOS-" in runtime["identifier"]
    ]
    require(available, "Install an available iOS simulator runtime before this check")
    return max(
        available, key=lambda runtime: tuple(map(int, re.findall(r"\d+", runtime["version"])))
    )["identifier"]


def run(flutter, output):
    fingerprint = source_fingerprint()
    runtimes = json.loads(
        subprocess.check_output(["xcrun", "simctl", "list", "runtimes", "--json"], text=True)
    )["runtimes"]
    runtime = runtime_identifier(runtimes)
    device = subprocess.check_output(
        [
            "xcrun",
            "simctl",
            "create",
            "OnDeviceGuard-qualification",
            "com.apple.CoreSimulator.SimDeviceType.iPhone-16",
            runtime,
        ],
        text=True,
    ).strip()
    require(bool(re.fullmatch(r"[A-Fa-f0-9-]{36}", device)), "Unexpected simulator identifier")
    output.mkdir(parents=True, exist_ok=True)
    log = output / "integration.log"
    result = None
    try:
        subprocess.run(["xcrun", "simctl", "boot", device], check=True)
        with log.open("w") as stream:
            result = subprocess.run(
                [
                    str(flutter),
                    "test",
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
        subprocess.run(["xcrun", "simctl", "shutdown", device], capture_output=True)
        subprocess.run(["xcrun", "simctl", "delete", device], check=True)
    report = dict(
        schemaVersion=1,
        checkedAt=dt.datetime.now(dt.timezone.utc).isoformat(),
        sourceFingerprint=fingerprint,
        runtime=runtime,
        deviceClass="simulator",
        logSha256=sha256(log),
        passed=result is not None
        and result.returncode == 0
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
