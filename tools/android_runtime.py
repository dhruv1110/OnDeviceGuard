#!/usr/bin/env python3
"""Run the synthetic release-app smoke test on a selected Android test device.

An emulator result is always labelled as an emulator result. This command never
marks a physical-device or full-host egress publication gate as passed.
"""

from __future__ import annotations

import argparse
import datetime as dt
import hashlib
import json
import os
import pathlib
import re
import subprocess
import time
import xml.etree.ElementTree as ET
import zipfile

from check_native import check as check_native
from release_common import ROOT, sha256, source_fingerprint
from release_validation import require

PACKAGE = "io.github.dhruv1110.ondevice_guard_example"
SYNTHETIC_MARKERS = (
    "4111111111111111",
    "4111 1111 1111 1111",
    "ODG_SYNTHETIC_PRIVACY_CANARY",
)


def device_class(properties: dict[str, str]) -> str:
    """Treat qemu/AVD devices as emulators even if one property is absent."""
    if properties.get("ro.kernel.qemu") == "1" or properties.get("ro.boot.qemu.avd_name"):
        return "emulator"
    return "physical"


def check_target(properties: dict[str, str], page_size: int, allow_physical: bool) -> str:
    kind = device_class(properties)
    require(kind == "emulator" or allow_physical, "Physical device requires --allow-physical")
    require(page_size == 16384, "This smoke test requires an actual 16 KB page-size runtime")
    require(properties.get("ro.product.cpu.abi") in {"arm64-v8a", "x86_64"}, "Unsupported ABI")
    return kind


def button_center(xml: str, label: str) -> tuple[int, int] | None:
    """Extract accessibility bounds without logging the UI's input text."""
    for node in ET.fromstring(xml).iter("node"):
        if label not in {node.get(key, "").strip() for key in ("text", "content-desc")}:
            continue
        bounds = re.fullmatch(r"\[(\d+),(\d+)\]\[(\d+),(\d+)\]", node.get("bounds", ""))
        if bounds:
            left, top, right, bottom = map(int, bounds.groups())
            if 0 <= left < right <= 10000 and 0 <= top < bottom <= 10000:
                return (left + right) // 2, (top + bottom) // 2
    return None


def redaction_visible(xml: str) -> bool:
    nodes = ET.fromstring(xml).iter("node")
    values = [node.get(key, "") for node in nodes for key in ("text", "content-desc")]
    return any(
        "complete / redact" in value and "[REDACTED_PAYMENT_CARD]" in value for value in values
    )


class Android:
    def __init__(self, adb: pathlib.Path, serial: str):
        require(
            bool(re.fullmatch(r"[A-Za-z0-9_.:]+(?:-[A-Za-z0-9_.:]+)*", serial)), "Invalid device ID"
        )
        self.prefix = [str(adb), "-s", serial]

    def run(self, *args: str, timeout=45) -> str:
        result = subprocess.run(
            self.prefix + list(args), capture_output=True, text=True, timeout=timeout
        )
        require(result.returncode == 0, "Android test command failed: " + args[0])
        return result.stdout.strip()

    def property(self, name: str) -> str:
        return self.run("shell", "getprop", name)

    def ui(self) -> str:
        self.run("shell", "uiautomator", "dump", "/sdcard/ondeviceguard-smoke.xml")
        return self.run("shell", "cat", "/sdcard/ondeviceguard-smoke.xml")


def wait_for(observe, accepted, *, seconds=90):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        try:
            value = observe()
            if accepted(value):
                return value
        except (ValueError, ET.ParseError, subprocess.TimeoutExpired):
            pass  # Accessibility can be unavailable while Android starts the app.
        time.sleep(1)
    raise ValueError("Synthetic Android UI smoke test timed out")


def verify_candidate(apk, manifest, abi):
    """Require the installed engine to match its producer manifest."""
    with zipfile.ZipFile(apk) as archive:
        digest = hashlib.sha256(archive.read(f"lib/{abi}/libondevice_guard.so")).hexdigest()
    require(
        digest == manifest.get("androidNativeHashes", {}).get(abi),
        "APK core differs from candidate manifest",
    )
    return digest


def run_smoke(adb, serial, apk, output, manifest_path, *, allow_physical=False):
    runner_fingerprint = source_fingerprint()
    manifest = json.loads(manifest_path.read_text())
    commit = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip()
    require(commit == manifest["sourceCommit"], "Checkout differs from candidate commit")
    runtime_changes = subprocess.check_output(
        [
            "git",
            "status",
            "--porcelain",
            "--untracked-files=normal",
            "--",
            "crates",
            "packages",
            "native",
            "generated",
            "Cargo.toml",
            "Cargo.lock",
            "Package.swift",
        ],
        cwd=ROOT,
        text=True,
    )
    require(not runtime_changes.strip(), "Commit SDK/runtime edits before device qualification")
    native = check_native(apk)
    require(native["passed"], "APK native ABI/alignment checks failed")
    android = Android(adb, serial)
    properties = {
        name: android.property(name)
        for name in [
            "ro.kernel.qemu",
            "ro.boot.qemu.avd_name",
            "ro.product.cpu.abi",
            "ro.build.version.sdk",
        ]
    }
    page_size = int(android.run("shell", "getconf", "PAGE_SIZE"))
    kind = check_target(properties, page_size, allow_physical)
    core_digest = verify_candidate(apk, manifest, properties["ro.product.cpu.abi"])
    android.run("install", "-r", str(apk), timeout=180)
    android.run("shell", "am", "force-stop", PACKAGE)
    launched = android.run("shell", "am", "start", "-W", "-n", PACKAGE + "/.MainActivity")
    ui = wait_for(android.ui, lambda xml: button_center(xml, "Check text") is not None)
    x, y = button_center(ui, "Check text")
    android.run("shell", "input", "tap", str(x), str(y))
    wait_for(android.ui, redaction_visible)
    pid = android.run("shell", "pidof", PACKAGE).split()[0]
    logs = android.run("logcat", "-d", "--pid=" + pid, "-v", "brief")
    marker_hits = sum(logs.count(marker) for marker in SYNTHETIC_MARKERS)
    report = dict(
        schemaVersion=1,
        checkedAt=dt.datetime.now(dt.timezone.utc).isoformat(),
        sourceFingerprint=manifest["sourceFingerprint"],
        runnerSourceFingerprint=runner_fingerprint,
        sourceCommit=commit,
        coreLibrarySha256=core_digest,
        apkSha256=sha256(apk),
        deviceClass=kind,
        pageSizeBytes=page_size,
        abi=properties["ro.product.cpu.abi"],
        androidApi=properties["ro.build.version.sdk"],
        releaseAppRedactionPassed=True,
        appLogSyntheticMarkerHits=marker_hits,
        activityLaunchReportedMillis=next(
            (
                int(line.split(":", 1)[1].strip())
                for line in launched.splitlines()
                if line.startswith("TotalTime:")
            ),
            None,
        ),
        passed=marker_hits == 0 and source_fingerprint() == runner_fingerprint,
        scope="Synthetic release UI smoke and app-PID log inspection on the selected runtime. Activity timing is not SDK incremental latency. No physical-device or full-host network qualification is inferred.",
    )
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps(report, indent=2))
    return report["passed"]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sdk = pathlib.Path(
        os.environ.get("ANDROID_HOME", str(pathlib.Path.home() / "Library/Android/sdk"))
    )
    parser.add_argument("--adb", type=pathlib.Path, default=sdk / "platform-tools/adb")
    parser.add_argument(
        "--device", required=True, help="Explicit adb device ID; never auto-select a phone"
    )
    parser.add_argument(
        "--apk",
        type=pathlib.Path,
        default=ROOT
        / "packages/ondevice_guard/example/build/app/outputs/flutter-apk/app-release.apk",
    )
    parser.add_argument(
        "--output", type=pathlib.Path, default=ROOT / ".local/qualification/android-runtime.json"
    )
    parser.add_argument(
        "--allow-physical",
        action="store_true",
        help="Explicitly allow installing/running the synthetic example on a physical test device",
    )
    parser.add_argument(
        "--candidate-manifest",
        type=pathlib.Path,
        default=ROOT / "artifacts/distribution/publication-manifest.json",
    )
    args = parser.parse_args()
    return run_smoke(
        args.adb,
        args.device,
        args.apk,
        args.output,
        args.candidate_manifest,
        allow_physical=args.allow_physical,
    )


if __name__ == "__main__":
    raise SystemExit(0 if main() else 1)
