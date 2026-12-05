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
import time

from release_common import ROOT, sha256, source_fingerprint

TOOLCHAIN = "nightly-2026-12-04"
BUILD_TIMEOUT_SECONDS = 600
SUITE_TIMEOUT_SECONDS = 300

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


def command(host):
    """Compile tests without allowing Cargo's configurable runner to execute them."""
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
        "--no-run",
        "--message-format=json",
    ]


def test_artifacts(messages, host, env):
    """Select core test executables from this successful Cargo build, never a glob.

    Dependency tests, build scripts, examples and normal library artifacts are not
    runtime qualification. Both the core unit harness and locked contract harness
    must be present. Additional core integration harnesses run automatically.
    """
    core = (ROOT / "crates/engine").resolve()
    target = (pathlib.Path(env["CARGO_TARGET_DIR"]) / host).resolve()
    required = {core / "src/lib.rs", core / "tests/contract.rs"}
    sources, executables, artifacts = set(), set(), []
    finished = False
    for line in messages.splitlines():
        message = json.loads(line)
        if not isinstance(message, dict):
            raise ValueError("Cargo diagnostics must contain JSON objects")
        if message.get("reason") == "build-finished":
            if message.get("success") is not True:
                raise ValueError("Cargo did not report a successful test build")
            finished = True
        if message.get("reason") != "compiler-artifact" or message.get("manifest_path") != str(
            core / "Cargo.toml"
        ):
            continue
        profile = message.get("profile")
        if not isinstance(profile, dict) or profile.get("test") is not True:
            continue
        description = message.get("target")
        if not isinstance(description, dict):
            raise ValueError("Missing core test target metadata")
        kind = description.get("kind")
        if kind not in (["lib"], ["test"]):
            continue
        if not isinstance(description.get("src_path"), str) or not isinstance(
            description.get("name"), str
        ):
            raise ValueError("Missing core test target name or source")
        source = pathlib.Path(description["src_path"]).resolve()
        if (kind == ["lib"] and source != core / "src/lib.rs") or (
            kind == ["test"] and not source.is_relative_to(core / "tests")
        ):
            raise ValueError("Unexpected source for a core test artifact")
        if not isinstance(message.get("executable"), str):
            raise ValueError("Core test artifact did not contain an executable")
        executable = pathlib.Path(message["executable"])
        if (
            not executable.is_absolute()
            or executable.is_symlink()
            or not executable.is_file()
            or not executable.resolve().is_relative_to(target)
        ):
            raise ValueError("Core test executable is missing or outside the diagnostic target")
        executable = executable.resolve()
        if source in sources or executable in executables:
            raise ValueError("Duplicate core test artifact")
        sources.add(source)
        executables.add(executable)
        artifacts.append(
            {
                "target": description["name"],
                "source": source.relative_to(ROOT).as_posix(),
                "executable": executable,
            }
        )
    if not finished or not required.issubset(sources):
        raise ValueError(
            "Successful Cargo build must include core unit and contract test artifacts"
        )
    return artifacts


def execution_summary(output):
    """Reject a successful no-op or filtered harness instead of trusting its exit status."""
    summaries = re.findall(
        r"^test result: ok\. (\d+) passed; (\d+) failed; (\d+) ignored; "
        r"(\d+) measured; (\d+) filtered out;.*$",
        output,
        re.M,
    )
    if len(summaries) != 1:
        raise ValueError("Core test executable did not report exactly one passing libtest summary")
    passed, failed, ignored, measured, filtered = map(int, summaries[0])
    if passed == 0 or failed or measured or filtered:
        raise ValueError("Core test execution must be nonempty, passing, and unfiltered")
    return {"passedTests": passed, "ignoredTests": ignored}


def execute_tests(artifacts, env, stream, *, timeout=SUITE_TIMEOUT_SECONDS):
    """Run actual binaries directly, independent of environment or Cargo-config runners."""
    if not artifacts:
        raise ValueError("No core test executables to run")
    deadline = time.monotonic() + timeout
    executions = []
    for artifact in artifacts:
        executable = artifact["executable"]
        digest = sha256(executable)
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            raise ValueError("Sanitizer test suite exceeded its execution time budget")
        result = subprocess.run(
            [str(executable), "--color", "never"],
            cwd=ROOT,
            env=env,
            capture_output=True,
            text=True,
            timeout=remaining,
        )
        stream.write(result.stdout)
        stream.write(result.stderr)
        result.check_returncode()
        summary = execution_summary(result.stdout)
        if sha256(executable) != digest:
            raise ValueError("Core test executable changed during execution")
        executions.append(
            {
                "target": artifact["target"],
                "source": artifact["source"],
                "executableSha256": digest,
                **summary,
            }
        )
    return executions


def core_tests(host, env, stream):
    build = subprocess.run(
        command(host),
        cwd=ROOT,
        env=env,
        capture_output=True,
        text=True,
        timeout=BUILD_TIMEOUT_SECONDS,
    )
    stream.write(build.stdout)
    stream.write(build.stderr)
    build.check_returncode()
    return execute_tests(test_artifacts(build.stdout, host, env), env, stream)


def positive_control(kind, host, env, stream):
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
        stdout=stream,
        stderr=subprocess.STDOUT,
        timeout=BUILD_TIMEOUT_SECONDS,
    )
    executable = pathlib.Path(env["CARGO_TARGET_DIR"]) / host / "debug" / name
    result = subprocess.run([str(executable)], env=env, capture_output=True, text=True, timeout=30)
    stream.write(result.stdout)
    stream.write(result.stderr)
    expected = (
        "AddressSanitizer: heap-use-after-free"
        if kind == "address"
        else "ThreadSanitizer: data race"
    )
    return result.returncode != 0 and expected in result.stderr


def run(kind, *, install=False):
    before = source_fingerprint()
    env = environment(kind)
    output = ROOT / ".local/security/sanitizers"
    output.mkdir(parents=True, exist_ok=True)
    log = output / f"{kind}.log"
    report = dict(
        schemaVersion=1,
        checkedAt=dt.datetime.now(dt.timezone.utc).isoformat(),
        kind=kind,
        toolchain=TOOLCHAIN,
        target=None,
        sourceFingerprint=before,
        lockSha256=sha256(ROOT / "Cargo.lock"),
        positiveControlPassed=False,
        testExecutions=[],
        passed=False,
        scope="Instrumented Rust core unit/contract tests, including instrumented standard library. No native FFI, mobile-host, physical-device or independent audit qualification is inferred.",
    )
    with log.open("w") as stream:
        try:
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
                    stdout=stream,
                    stderr=subprocess.STDOUT,
                    timeout=BUILD_TIMEOUT_SECONDS,
                )
            version = subprocess.check_output(
                [str(ROOT / "tools/cargo.sh"), "+" + TOOLCHAIN, "-vV"],
                cwd=ROOT,
                env=env,
                text=True,
                timeout=30,
            )
            match = re.search(r"^host: (.+)$", version, re.M)
            if not match:
                raise ValueError("Cargo did not report a diagnostic host target")
            host = report["target"] = match[1]
            report["positiveControlPassed"] = positive_control(kind, host, env, stream)
            if not report["positiveControlPassed"]:
                raise ValueError(
                    "Sanitizer positive control did not detect its deliberate test bug"
                )
            report["testExecutions"] = core_tests(host, env, stream)
            if before != source_fingerprint():
                raise ValueError("Source changed during sanitizer qualification")
            report["passed"] = True
        except (OSError, ValueError, subprocess.SubprocessError) as error:
            report["failure"] = str(error)
            if isinstance(error, subprocess.TimeoutExpired):
                for partial in (error.stdout, error.stderr):
                    if partial:
                        stream.write(
                            partial.decode(errors="replace")
                            if isinstance(partial, bytes)
                            else partial
                        )
            stream.write("\nSanitizer qualification failed: " + str(error) + "\n")
    report["logSha256"] = sha256(log)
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
