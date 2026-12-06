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
import sys
import time
import xml.etree.ElementTree as ET
import zipfile
from dataclasses import dataclass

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
        if node.get("enabled") != "true" or label not in {
            node.get(key, "").strip() for key in ("text", "content-desc")
        }:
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


@dataclass(frozen=True)
class Process:
    pid: int
    uid: int
    start_ticks: str | None = None


def package_process(table: str) -> Process:
    """Use the full ps NAME, never a substring or Linux's truncated comm field."""
    matches = []
    for line in table.splitlines():
        fields = line.split()
        if len(fields) == 3 and fields[2] == PACKAGE and all(x.isdecimal() for x in fields[:2]):
            matches.append(Process(int(fields[0]), int(fields[1])))
    require(len(matches) == 1, "Expected exactly one running example process")
    return matches[0]


def target_crash_logs(logs: str, pid: int | None) -> str:
    """Keep only crash-buffer emitters identifying this exact victim process."""
    groups = {}
    for line in logs.splitlines():
        entry = re.match(r"[VDIWEF]/[^\n]*?\(\s*(\d+)\):\s?(.*)", line)
        if entry:
            groups.setdefault(entry[1], []).append(entry[2])
    selected = []
    for lines in groups.values():
        block = "\n".join(lines)
        victim = str(pid) if pid is not None else r"\d+"
        native = re.search(r">>> " + re.escape(PACKAGE) + r" <<<", block) and re.search(
            rf"\bpid:\s*{victim}\b", block
        )
        java = re.search(r"Process: " + re.escape(PACKAGE) + rf", PID: {victim}\b", block)
        if native or java:
            selected.append(block)
    return "\n".join(selected)


def crash_summary(logs: str) -> dict:
    """Allowlist code locations/types; never echo exception messages or app text."""
    return dict(
        signals=sorted(set(re.findall(r"\bsignal (\d+)\b", logs))),
        exceptionTypes=sorted(
            set(re.findall(r"\b([A-Za-z_$][A-Za-z0-9_$.]*(?:Exception|Error))(?=:)", logs))
        )[:16],
        nativeFrames=[
            {"pc": pc, "module": pathlib.PurePosixPath(module).name}
            for pc, module in re.findall(
                r"#\d+\s+pc\s+([0-9a-f]{8,16})\s+(/[A-Za-z0-9_./!+-]+\.so)\b", logs
            )[:16]
        ],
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

    def process(self) -> Process:
        process = package_process(self.run("shell", "ps", "-A", "-w", "-o", "PID,UID,NAME"))
        # /proc access varies by Android build. When readable, also detect PID reuse.
        result = subprocess.run(
            self.prefix + ["shell", "cat", f"/proc/{process.pid}/stat"],
            capture_output=True,
            text=True,
            timeout=15,
        )
        fields = result.stdout.rpartition(") ")[2].split() if result.returncode == 0 else []
        start_ticks = fields[19] if len(fields) > 19 and fields[19].isdecimal() else None
        return Process(process.pid, process.uid, start_ticks)

    def ui(self) -> str:
        path = "/sdcard/ondeviceguard-smoke.xml"
        # A null/not-idle root can leave the previous dump despite a zero exit code.
        self.run("shell", "rm", "-f", path)
        try:
            self.run("shell", "uiautomator", "dump", path)
            return self.run("shell", "cat", path)
        finally:
            self.run("shell", "rm", "-f", path)


class ProcessLost(RuntimeError):
    """Unlike transient accessibility errors, process loss must fail immediately."""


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


def exercise_app(android, report):
    """Keep the original PID for logs even if the app exits during handle cleanup."""
    process = None
    try:
        report["stage"] = "launch"
        android.run("shell", "am", "start", "-W", "-n", PACKAGE + "/.MainActivity")
        process = android.process()
        report["processId"] = process.pid

        def observe():
            try:
                require(android.process() == process, "Example process exited or restarted")
            except ValueError as error:
                raise ProcessLost("Example process exited or restarted") from error
            return android.ui()

        report["stage"] = "ready"
        ui = wait_for(observe, lambda xml: button_center(xml, "Check text") is not None)
        x, y = button_center(ui, "Check text")
        android.run("shell", "input", "tap", str(x), str(y))
        report["stage"] = "redaction-and-cleanup"
        wait_for(
            observe,
            lambda xml: redaction_visible(xml) and button_center(xml, "Check text") is not None,
        )
        # Observe once more after the completed cleanup, rather than accepting an old UI dump.
        require(android.process() == process, "Example process exited or restarted")
        report["releaseAppRedactionPassed"] = True
        report["handleCleanupCompleted"] = True
    finally:
        original_error = sys.exception()
        report["appLogInspectionCompleted"] = False
        logs = ""
        crash = ""
        collection_errors = []
        if process is not None:
            try:
                logs = android.run("logcat", "-d", "--pid=" + str(process.pid), "-v", "brief")
            except (ValueError, OSError, subprocess.SubprocessError) as error:
                collection_errors.append(type(error).__name__)
        try:
            crash = target_crash_logs(
                android.run("logcat", "-b", "crash", "-d", "-t", "300", "-v", "brief"),
                process.pid if process else None,
            )
        except (ValueError, OSError, subprocess.SubprocessError) as error:
            collection_errors.append(type(error).__name__)
        private = ROOT / ".local/qualification/android-runtime-logs"
        private.mkdir(parents=True, exist_ok=True)
        (private / "app.log").write_text(logs)
        (private / "crash.log").write_text(crash)
        report["appLogSyntheticMarkerHits"] = sum(
            logs.count(marker) for marker in SYNTHETIC_MARKERS
        )
        report["crashDiagnostics"] = crash_summary(logs + "\n" + crash)
        report["appFatalCrashRecordObserved"] = bool(
            re.search(r"\bFatal signal \d+\b|\bFATAL EXCEPTION:", logs)
        )
        report["logCollectionErrors"] = collection_errors
        report["appLogInspectionCompleted"] = process is not None and not collection_errors
        if original_error is None:
            require(report["appLogInspectionCompleted"], "App log inspection did not complete")
            require(
                not crash and not report["appFatalCrashRecordObserved"],
                "Example process emitted a crash record",
            )
            require(
                report["appLogSyntheticMarkerHits"] == 0, "Synthetic input appeared in app logs"
            )
            require(android.process() == process, "Example process exited during log inspection")


def run_smoke(adb, serial, apk, output, manifest_path, *, allow_physical=False):
    # Invalidate a prior success before any qualification can fail.
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_text(json.dumps({"schemaVersion": 2, "passed": False}) + "\n")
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
    report = dict(
        schemaVersion=2,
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
        releaseAppRedactionPassed=False,
        handleCleanupCompleted=False,
        passed=False,
        scope="Synthetic release UI smoke, completed handle cleanup, process continuity and app-PID log inspection on the selected runtime. No physical-device or full-host network qualification is inferred.",
    )
    try:
        exercise_app(android, report)
        require(source_fingerprint() == runner_fingerprint, "Runner inputs changed during check")
        report["passed"] = True
    except (ValueError, OSError, subprocess.SubprocessError, ET.ParseError, ProcessLost) as error:
        # Error text can contain native/host output. Record only the exception type.
        report["failureType"] = type(error).__name__
    finally:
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
