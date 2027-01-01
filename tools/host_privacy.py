#!/usr/bin/env python3
"""Candidate-bound mobile test-host network/log observations. Never probes a phone.

iOS observes connect/sendto/getaddrinfo in a standalone debug Flutter simulator
host containing the Release XCFramework. Android observes UID-attributed IPv4/6
OUTPUT attempts in the release example on a rooted 16 KB emulator. Positive
controls are mandatory. These scoped probes do not cover other applications,
OS-mediated side channels, all networking APIs, or physical devices.
"""

from __future__ import annotations

import argparse
import collections
import datetime as dt
import json
import os
import pathlib
import re
import shlex
import subprocess
import time
import uuid

from android_runtime import PACKAGE, Android, run_smoke
from cd_common import command, write_json
from ios_integration import cleanup_simulator, simulator_configuration, verified_inputs
from release_common import ROOT, sha256, source_fingerprint
from release_validation import require

HELPERS = ROOT / "tools/host_privacy"
OUT = ROOT / ".local/qualification/host-privacy"


def marker_hits(text):
    markers = {"4111111111111111", "4111 1111 1111 1111", "ODG_SYNTHETIC_PRIVACY_CANARY"}
    for version in ("v1", "v2"):
        corpus = json.loads((ROOT / f"fixtures/contract-{version}.json").read_text())
        markers.update(c["text"] for c in corpus["cases"] if c["detectors"] and len(c["text"]) >= 8)
    return sum(text.count(marker) for marker in markers)


def report_start(kind):
    return dict(
        schemaVersion=1,
        passed=False,
        checkedAt=dt.datetime.now(dt.timezone.utc).isoformat(),
        sourceCommit=command(["git", "rev-parse", "HEAD"]).decode().strip(),
        deviceClass=kind,
        positiveControlPassed=False,
        logInspectionCompleted=False,
        syntheticMarkerHits=0,
        observedOutboundAttempts=0,
    )


def ios_corpus_logs(device, pid, launch_started):
    """Retry only read-only log collection, keeping the entire launch in scope."""
    deadline = time.monotonic() + 240
    while (remaining := deadline - time.monotonic()) > 0:
        timeout = min(120, remaining)
        # A slow launch or retry must not age earlier markers out of the query.
        window = max(300, int(time.monotonic() - launch_started + timeout) + 2)
        try:
            logs = command(
                [
                    "xcrun",
                    "simctl",
                    "spawn",
                    device,
                    "log",
                    "show",
                    "--last",
                    f"{window}s",
                    "--style",
                    "json",
                    "--info",
                    "--debug",
                    "--predicate",
                    f"processID == {pid}",
                ],
                timeout=timeout,
            ).decode()
        except subprocess.TimeoutExpired:
            # Discard partial output. Never restart the host or its observer.
            pass
        else:
            if "ODG_HOST_CORPUS_PASSED" in logs or "ODG_HOST_CORPUS_FAILED" in logs:
                return logs
        time.sleep(min(2, max(0, deadline - time.monotonic())))
    raise subprocess.TimeoutExpired("ios-corpus-logs", 240)


def ios(flutter):
    OUT.mkdir(parents=True, exist_ok=True)
    output = OUT / "ios.json"
    report = report_start("simulator")
    write_json(output, report)
    device = None
    fingerprint = source_fingerprint()
    report.update(sourceFingerprint=fingerprint, scope=__doc__.split("iOS observes", 1)[1].strip())
    stage = "verify-inputs"
    started = time.monotonic()
    try:
        binding = verified_inputs(fingerprint)
        stage = "build-observer"
        sdk = command(["xcrun", "--sdk", "iphonesimulator", "--show-sdk-path"]).decode().strip()
        arch = (
            "arm64"
            if command(["sysctl", "-n", "hw.optional.arm64"]).decode().strip() == "1"
            else "x86_64"
        )
        common = [
            "xcrun",
            "clang",
            "-target",
            f"{arch}-apple-ios15.0-simulator",
            "-isysroot",
            sdk,
            "-Wall",
            "-Wextra",
            "-Werror",
        ]
        helper, control = OUT / "ios_watch.dylib", OUT / "ios_control"
        command(common + ["-dynamiclib", HELPERS / "ios_watch.c", "-o", helper])
        command(common + [HELPERS / "ios_control.c", "-o", control])
        config = OUT / "host.xcconfig"
        config.write_text(
            f"ARCHS = {arch}\nONLY_ACTIVE_ARCH = YES\nCOMPILER_INDEX_STORE_ENABLE = NO\n"
        )
        stage = "build-host"
        with (OUT / "ios-build.log").open("w") as stream:
            built = subprocess.run(
                [
                    str(flutter),
                    "build",
                    "ios",
                    "--simulator",
                    "--debug",
                    "--target",
                    str(HELPERS / "host_main.dart"),
                ],
                cwd=ROOT / "packages/ondevice_guard/example",
                stdout=stream,
                stderr=subprocess.STDOUT,
                timeout=1200,
                env={**os.environ, "XCODE_XCCONFIG_FILE": str(config)},
            )
        require(built.returncode == 0, "Host build failed")
        stage = "select-runtime"
        runtimes = json.loads(command(["xcrun", "simctl", "list", "runtimes", "--json"]))[
            "runtimes"
        ]
        runtime, kind = simulator_configuration(runtimes)
        report["runtime"] = runtime
        stage = "create-simulator"
        device = (
            command(["xcrun", "simctl", "create", "OnDeviceGuard-CD-privacy", kind, runtime])
            .decode()
            .strip()
        )
        require(re.fullmatch(r"[A-Fa-f0-9-]{36}", device), "Invalid simulator identity")
        stage = "boot-simulator"
        command(["xcrun", "simctl", "boot", device])
        stage = "wait-for-boot"
        command(["xcrun", "simctl", "bootstatus", device, "-b"], timeout=480)
        stage = "read-host-identity"
        app = ROOT / "packages/ondevice_guard/example/build/ios/iphonesimulator/Runner.app"
        bundle = (
            command(
                ["/usr/libexec/PlistBuddy", "-c", "Print CFBundleIdentifier", app / "Info.plist"]
            )
            .decode()
            .strip()
        )
        require(re.fullmatch(r"[A-Za-z0-9.-]+", bundle), "Invalid host identity")
        stage = "install-host"
        command(["xcrun", "simctl", "install", device, app], timeout=300)
        environment = {**os.environ, "SIMCTL_CHILD_DYLD_INSERT_LIBRARIES": str(helper)}
        stdout, stderr = OUT / "ios-stdout.log", OUT / "ios-stderr.log"
        stage = "launch-host"
        launch_started = time.monotonic()
        launch = command(
            [
                "xcrun",
                "simctl",
                "launch",
                "--stdout=" + str(stdout),
                "--stderr=" + str(stderr),
                device,
                bundle,
                "--disable-vm-service-publication",
            ],
            env=environment,
            timeout=300,
        ).decode()
        match = re.search(r": (\d+)", launch)
        require(match is not None, "Missing host PID")
        pid = int(match[1])
        process_identity = command(["ps", "-p", str(pid), "-o", "lstart=,comm="])
        stage = "collect-host-logs"
        logs = ios_corpus_logs(device, pid, launch_started)
        (OUT / "ios-unified.log").write_text(logs)
        stage = "inspect-host"
        # Also require that the original process remains alive through log inspection.
        require(
            command(["ps", "-p", str(pid), "-o", "lstart=,comm="]) == process_identity,
            "Observed iOS host exited or its process identity changed",
        )
        text = "\n".join(x.get("eventMessage", "") for x in json.loads(logs))
        text += stdout.read_text() + stderr.read_text()
        container = pathlib.Path(
            command(["xcrun", "simctl", "get_app_container", device, bundle, "data"])
            .decode()
            .strip()
        )
        events = (container / "tmp/odg-host-watch.events").read_text()
        counts = collections.Counter(re.findall(r"event=(\w+)", events))
        # The control is a different process: its deliberate events cannot contaminate the host receipt.
        # Interposer writes to stderr, which command() intentionally does not return.
        stage = "positive-control"
        tested = subprocess.run(
            ["xcrun", "simctl", "spawn", device, str(control)],
            env=environment,
            capture_output=True,
            timeout=120,
        )
        positive = tested.stdout + tested.stderr
        expected = ("loaded", "external_connect", "external_sendto", "external_lookup")
        report.update(
            positiveControlPassed=tested.returncode == 0
            and all(f"event={x}".encode() in positive for x in expected),
            logInspectionCompleted=True,
            syntheticMarkerHits=marker_hits(text),
            observedOutboundAttempts=sum(v for k, v in counts.items() if k.startswith("external_")),
            observerLoaded=counts["loaded"] == 1,
            corpusPassed="ODG_HOST_CORPUS_PASSED" in text and "ODG_HOST_CORPUS_FAILED" not in text,
            appleBuildAttestationSha256=binding["appleBuildAttestationSha256"],
            helperSha256=sha256(helper),
        )
        stage = "verify-evidence"
        report["passed"] = (
            report["positiveControlPassed"]
            and report["observerLoaded"]
            and report["corpusPassed"]
            and report["syntheticMarkerHits"] == 0
            and report["observedOutboundAttempts"] == 0
            and verified_inputs(fingerprint) == binding
            and source_fingerprint() == fingerprint
        )
    except (OSError, ValueError, KeyError, TypeError, subprocess.SubprocessError) as error:
        # Never print exception text, command arguments, or captured host output.
        report.update(failureType=type(error).__name__, failureStage=stage)
        if isinstance(error, subprocess.TimeoutExpired):
            report["timeoutSeconds"] = error.timeout
    finally:
        report["elapsedSeconds"] = round(time.monotonic() - started, 2)
        if device:
            errors = cleanup_simulator(device)
            report["cleanupPassed"] = not errors
            report["passed"] = report["passed"] and not errors
        write_json(output, report)
    print(json.dumps(report, indent=2))
    return report["passed"]


def packet_count(text):
    counts = []
    for line in text.splitlines():
        fields = line.split()
        if len(fields) >= 3 and fields[0].isdigit() and fields[2] == "REJECT":
            counts.append(int(fields[0]))
    require(len(counts) == 1, "Network counter is missing or ambiguous")
    return counts[0]


def wait_for_rooted_emulator(target):
    """adb root restarts adbd. Wait only for read-only readiness before installing."""
    deadline = time.monotonic() + 45
    while (remaining := deadline - time.monotonic()) > 0:
        try:
            if target.run("shell", "id", "-u", timeout=min(5, remaining)).strip() == "0":
                return
        except (ValueError, subprocess.TimeoutExpired):
            # Device may disappear during the adbd restart.
            pass
        time.sleep(min(1, max(0, deadline - time.monotonic())))
    raise ValueError("Rooted emulator unavailable")


def android(adb, serial, apk, manifest, smoke_output=None):
    OUT.mkdir(parents=True, exist_ok=True)
    output = OUT / "android.json"
    smoke = smoke_output or (ROOT / ".local/qualification/android-runtime.json")
    report = report_start("emulator")
    write_json(output, report)
    target = Android(adb, serial)
    chain = "ODG_CD_" + uuid.uuid4().hex[:12]
    installed = []
    fingerprint = source_fingerprint()
    stage = "verify-emulator"
    try:
        require(target.property("ro.kernel.qemu") == "1", "A selected emulator is required")
        require(
            target.run("shell", "getconf", "PAGE_SIZE").strip() == "16384",
            "Actual 16 KB pages required",
        )
        stage = "restart-adbd"
        target.run("root")
        stage = "wait-for-root"
        wait_for_rooted_emulator(target)
        stage = "install-host"
        target.run("install", "-r", str(apk), timeout=180)
        stage = "bind-host-uid"
        packages = target.run("shell", "cmd", "package", "list", "packages", "-U", PACKAGE)
        matched = re.fullmatch(r"package:" + re.escape(PACKAGE) + r" uid:(\d+)\s*", packages)
        require(matched, "Cannot bind the test host UID")
        uid = matched[1]
        for tool, address in (("iptables", "127.0.0.1"), ("ip6tables", "::1")):
            stage = "install-firewall-" + tool
            target.run("shell", tool, "-w", "-N", chain)
            installed.append((tool, False))
            target.run("shell", tool, "-w", "-A", chain, "-j", "REJECT")
            target.run(
                "shell",
                tool,
                "-w",
                "-I",
                "OUTPUT",
                "1",
                "-m",
                "owner",
                "--uid-owner",
                uid,
                "-j",
                chain,
            )
            installed[-1] = (tool, True)
            # Loopback positive controls do not send anything off-device. The same UID crosses the same hooks.
            for protocol in ("", "-u "):
                stage = "control-" + tool + ("-udp" if protocol else "-tcp")
                before = packet_count(
                    target.run("shell", tool, "-w", "-L", chain, "-n", "-v", "-x")
                )
                script = f"printf odg | toybox nc {protocol}-w 1 {address} 9"
                remote = shlex.join(["su", uid, "sh", "-c", script])
                subprocess.run(
                    [str(adb), "-s", serial, "shell", remote], capture_output=True, timeout=15
                )
                count = packet_count(target.run("shell", tool, "-w", "-L", chain, "-n", "-v", "-x"))
                require(count > before, "Network protocol positive control failed")
            stage = "reset-counters-" + tool
            target.run("shell", tool, "-w", "-Z", chain)
        report["positiveControlPassed"] = True
        stage = "host-smoke"
        require(run_smoke(adb, serial, apk, smoke, manifest), "Observed host smoke failed")
        stage = "verify-evidence"
        counts = [
            packet_count(target.run("shell", tool, "-w", "-L", chain, "-n", "-v", "-x"))
            for tool, _ in installed
        ]
        tested = json.loads(smoke.read_text())
        report.update(
            sourceFingerprint=tested["sourceFingerprint"],
            apkSha256=tested["apkSha256"],
            coreLibrarySha256=tested["coreLibrarySha256"],
            pageSizeBytes=tested["pageSizeBytes"],
            observedOutboundAttempts=sum(counts),
            logInspectionCompleted=tested["appLogInspectionCompleted"],
            syntheticMarkerHits=tested["appLogSyntheticMarkerHits"],
            scope="Release Flutter/Kotlin/JNA/Rust host under UID-attributed IPv4/IPv6 OUTPUT denial and counters with TCP/UDP positive controls, process continuity and app log inspection. No other-host, physical-device, pre-kernel API or OS-mediated-side-channel assurance.",
        )
        report["passed"] = sum(counts) == 0 and source_fingerprint() == fingerprint
    except (OSError, ValueError, KeyError, TypeError, subprocess.SubprocessError) as error:
        report.update(failureType=type(error).__name__, failureStage=stage)
    finally:
        cleanup = True
        for tool, hooked in reversed(installed):
            try:
                if hooked:
                    target.run(
                        "shell",
                        tool,
                        "-w",
                        "-D",
                        "OUTPUT",
                        "-m",
                        "owner",
                        "--uid-owner",
                        uid,
                        "-j",
                        chain,
                    )
                target.run("shell", tool, "-w", "-F", chain)
                target.run("shell", tool, "-w", "-X", chain)
            except (OSError, ValueError, subprocess.SubprocessError):
                cleanup = False
        report["cleanupPassed"] = cleanup
        report["passed"] = report["passed"] and cleanup
        write_json(output, report)
    print(json.dumps(report, indent=2))
    return report["passed"]


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("platform", choices=["ios", "android"])
    parser.add_argument("--flutter", type=pathlib.Path, default=ROOT / ".tools/flutter/bin/flutter")
    parser.add_argument(
        "--adb",
        type=pathlib.Path,
        default=pathlib.Path(os.environ.get("ANDROID_HOME", "")) / "platform-tools/adb",
    )
    parser.add_argument("--device")
    parser.add_argument(
        "--apk", type=pathlib.Path, default=ROOT / "artifacts/qualification/app-release.apk"
    )
    parser.add_argument(
        "--manifest",
        type=pathlib.Path,
        default=ROOT / "artifacts/distribution/publication-manifest.json",
    )
    parser.add_argument(
        "--smoke-output",
        type=pathlib.Path,
        default=ROOT / ".local/qualification/android-runtime.json",
    )
    args = parser.parse_args()
    if args.platform == "android":
        require(args.device, "Explicit emulator selection required")
    raise SystemExit(
        0
        if (
            ios(args.flutter)
            if args.platform == "ios"
            else android(args.adb, args.device, args.apk, args.manifest, args.smoke_output)
        )
        else 1
    )
