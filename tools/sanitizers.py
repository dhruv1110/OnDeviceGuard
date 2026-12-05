#!/usr/bin/env python3
"""Run instrumented Rust core contracts with an isolated, dated nightly toolchain.

The SDK producer/compiler pin is unchanged. These are diagnostic builds; they
are never copied into any SDK artifact or treated as mobile-host qualification.
"""

from __future__ import annotations

import argparse
import datetime as dt
import json
import os
import pathlib
import re
import shutil
import subprocess

from release_common import ROOT, sha256, source_fingerprint

TOOLCHAIN = "nightly-2026-12-04"

CONTROLS = {
    "address": """fn main() {
    let pointer = Box::into_raw(Box::new(7u64));
    unsafe {
        drop(Box::from_raw(pointer));
        std::hint::black_box(std::ptr::read_volatile(pointer));
    }
}""",
    "thread": """use std::sync::{Arc, Barrier};
static mut VALUE: u64 = 0;
fn main() {
    let barrier = Arc::new(Barrier::new(2));
    let handles: Vec<_> = (0..2).map(|value| {
        let barrier = barrier.clone();
        std::thread::spawn(move || {
            barrier.wait();
            for _ in 0..1000 {
                unsafe { std::ptr::addr_of_mut!(VALUE).write_volatile(value); }
            }
        })
    }).collect();
    for handle in handles { handle.join().unwrap(); }
}""",
}


def environment(kind):
    env = os.environ.copy()
    if (ROOT / ".tools/cargo/bin/rustup").is_file():
        env["CARGO_HOME"] = str(ROOT / ".tools/cargo")
        env["RUSTUP_HOME"] = str(ROOT / ".tools/rustup")
        env["PATH"] = str(ROOT / ".tools/cargo/bin") + os.pathsep + env["PATH"]
    env["CARGO_TARGET_DIR"] = str(ROOT / ".tools/sanitizer-target" / kind)
    env["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(
        [
            "-Zsanitizer=" + kind,
            "-Cforce-frame-pointers=yes",
            f"--remap-path-prefix={ROOT}=/ondeviceguard",
        ]
    )
    env["ASAN_OPTIONS" if kind == "address" else "TSAN_OPTIONS"] = "halt_on_error=1"
    return env


def command(kind, host):
    return [
        str(ROOT / "tools/cargo.sh"),
        "+" + TOOLCHAIN,
        "test",
        "-Zbuild-std",
        "--locked",
        "--target",
        host,
        "-p",
        "ondevice-guard-core",
        "--lib",
        "--tests",
    ]


def positive_control(kind, host, env):
    """Require the diagnostic runtime to detect a deliberate producer-only bug."""
    folder = ROOT / ".tools/sanitizer-control" / kind
    folder.mkdir(parents=True, exist_ok=True)
    source = folder / "src/main.rs"
    source.parent.mkdir(exist_ok=True)
    source.write_text(CONTROLS[kind])
    name = "odg-sanitizer-control-" + kind
    manifest = folder / "Cargo.toml"
    manifest.write_text(
        f'[package]\nname = "{name}"\nversion = "0.0.0"\nedition = "2024"\n[workspace]\n'
    )
    subprocess.run(
        [
            str(ROOT / "tools/cargo.sh"),
            "+" + TOOLCHAIN,
            "build",
            "-Zbuild-std",
            "--manifest-path",
            str(manifest),
            "--target",
            host,
        ],
        cwd=ROOT,
        env=env,
        check=True,
    )
    executable = pathlib.Path(env["CARGO_TARGET_DIR"]) / host / "debug" / name
    result = subprocess.run([str(executable)], env=env, capture_output=True, text=True, timeout=30)
    expected = (
        "AddressSanitizer: heap-use-after-free"
        if kind == "address"
        else "ThreadSanitizer: data race"
    )
    return result.returncode != 0 and expected in result.stderr


def run(kind, *, install=False):
    before = source_fingerprint()
    env = environment(kind)
    rustup = shutil.which("rustup", path=env["PATH"])
    if not rustup:
        raise ValueError("rustup is required for diagnostic toolchains")
    if install:
        subprocess.run(
            [
                rustup,
                "toolchain",
                "install",
                TOOLCHAIN,
                "--profile",
                "minimal",
                "--component",
                "rust-src",
            ],
            env=env,
            check=True,
        )
    version = subprocess.check_output(
        [str(ROOT / "tools/cargo.sh"), "+" + TOOLCHAIN, "-vV"], cwd=ROOT, env=env, text=True
    )
    host = re.search(r"^host: (.+)$", version, re.M)[1]
    control_passed = positive_control(kind, host, env)
    if not control_passed:
        raise ValueError("Sanitizer positive control did not detect its deliberate test bug")
    output = ROOT / ".local/security/sanitizers"
    output.mkdir(parents=True, exist_ok=True)
    log = output / f"{kind}.log"
    with log.open("w") as stream:
        result = subprocess.run(
            command(kind, host), cwd=ROOT, env=env, stdout=stream, stderr=subprocess.STDOUT
        )
    report = dict(
        schemaVersion=1,
        checkedAt=dt.datetime.now(dt.timezone.utc).isoformat(),
        kind=kind,
        toolchain=TOOLCHAIN,
        target=host,
        sourceFingerprint=before,
        lockSha256=sha256(ROOT / "Cargo.lock"),
        logSha256=sha256(log),
        positiveControlPassed=control_passed,
        passed=result.returncode == 0 and before == source_fingerprint(),
        scope="Instrumented Rust core unit/contract tests, including instrumented standard library. No native FFI, mobile-host, physical-device or independent audit qualification is inferred.",
    )
    (output / f"{kind}.json").write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps(report, indent=2))
    if not report["passed"]:
        print("\n".join(log.read_text().splitlines()[-35:]))
    return report["passed"]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--kind", choices=["address", "thread"], default="address")
    parser.add_argument(
        "--install",
        action="store_true",
        help="Install the dated diagnostic toolchain and rust-src; never changes the default toolchain",
    )
    args = parser.parse_args()
    return run(args.kind, install=args.install)


if __name__ == "__main__":
    raise SystemExit(0 if main() else 1)
