#!/usr/bin/env python3
"""Scoped macOS process probe; never captures other processes' network traffic."""

import datetime as dt
import hashlib
import json
import os
import pathlib
import re
import subprocess

from release_common import source_fingerprint

ROOT = pathlib.Path(__file__).resolve().parents[1]
OUT = ROOT / ".local/security/privacy"


def run():
    fingerprint = source_fingerprint()
    OUT.mkdir(parents=True, exist_ok=True)
    subprocess.run(
        [
            str(ROOT / "tools/cargo.sh"),
            "build",
            "--locked",
            "--release",
            "-p",
            "ondevice-guard-core",
            "--example",
            "privacy_probe",
        ],
        cwd=ROOT,
        check=True,
    )
    version = subprocess.check_output([str(ROOT / "tools/cargo.sh"), "-vV"], cwd=ROOT, text=True)
    host = re.search(r"^host: (.+)$", version, re.M)[1]
    if not host.endswith("apple-darwin"):
        raise SystemExit("This probe uses macOS sandbox-exec and DYLD interposition")
    arch = "arm64" if host.startswith("aarch64") else "x86_64"
    library = OUT / "network_guard.dylib"
    subprocess.run(
        [
            "xcrun",
            "clang",
            "-arch",
            arch,
            "-std=c11",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-dynamiclib",
            str(ROOT / "tools/privacy_interpose.c"),
            "-o",
            str(library),
        ],
        check=True,
    )
    control_source = OUT / "control.c"
    control_source.write_text(
        "#include <sys/socket.h>\n#include <errno.h>\nint main(void){int fd=socket(AF_INET,SOCK_STREAM,0);return fd==-1 && errno==EPERM ? 0 : 1;}\n"
    )
    control = OUT / "control"
    subprocess.run(
        ["xcrun", "clang", "-arch", arch, str(control_source), "-o", str(control)], check=True
    )
    environment = {"PATH": os.defpath, "LC_ALL": "C"}
    prefix = [
        "/usr/bin/sandbox-exec",
        "-p",
        "(version 1)(allow default)(deny network*)",
        "/usr/bin/env",
        "DYLD_INSERT_LIBRARIES=" + str(library),
    ]
    canary = subprocess.run(
        prefix + [str(control)], env=environment, capture_output=True, text=True, timeout=20
    )
    count = re.search(r"ODG_NETWORK_ATTEMPTS=(\d+)", canary.stderr)
    if canary.returncode or not count or int(count[1]) < 1:
        raise RuntimeError("Network-denial positive control failed")
    executable = ROOT / "target/release/examples/privacy_probe"
    process = subprocess.run(
        prefix + [str(executable)], env=environment, capture_output=True, text=True, timeout=30
    )
    (OUT / "stdout.txt").write_text(process.stdout)
    (OUT / "stderr.txt").write_text(process.stderr)
    count = re.search(r"ODG_NETWORK_ATTEMPTS=(\d+)", process.stderr)
    marker_free = (
        "ODG_SYNTHETIC_PRIVACY_CANARY" not in process.stdout + process.stderr
        and "4111111111111111" not in process.stdout + process.stderr
    )
    passed = (
        process.returncode == 0
        and count is not None
        and int(count[1]) == 0
        and marker_free
        and source_fingerprint() == fingerprint
    )
    report = dict(
        schemaVersion=1,
        checkedAt=dt.datetime.now(dt.timezone.utc).isoformat(),
        passed=passed,
        executableSha256=hashlib.sha256(executable.read_bytes()).hexdigest(),
        sourceFingerprint=fingerprint,
        positiveControl=True,
        observedNetworkApiAttempts=int(count[1]) if count else None,
        capturedOutputContainsSentinel=not marker_free,
        scope="Synthetic Rust-core producer-host process under macOS network denial and interposed socket/connect/sendto/getaddrinfo. No global packet capture. This does not qualify Android/iOS host applications or rule out every OS-mediated side channel.",
    )
    (OUT / "report.json").write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps(report, indent=2))
    return passed


if __name__ == "__main__":
    raise SystemExit(0 if run() else 1)
