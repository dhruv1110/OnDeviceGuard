#!/usr/bin/env python3
"""Build fresh registry consumers without native staging or path dependency overrides."""

from __future__ import annotations

import argparse
import json
import os
import pathlib
import re
import shutil
import subprocess
import tempfile

from cd_common import command, write_json
from check_native import check as check_native
from ios_integration import cleanup_simulator, simulator_configuration
from publish_release import WORK, published
from release_common import ROOT, sha256
from release_validation import require


def swift_build(folder):
    """Expose bounded compiler diagnostics, never SDK runtime output or source excerpts."""
    result = subprocess.run(["swift", "build"], cwd=folder, capture_output=True, timeout=900)
    if result.returncode:
        messages = []
        for line in (
            (result.stdout + b"\n" + result.stderr).decode("utf-8", errors="replace").splitlines()
        ):
            match = re.match(r"^(?:.*?:\d+:\d+: )?error: (.+)$", line)
            if match:
                message = re.sub(r"(['\"]).*?\1", "<quoted>", match[1])
                message = re.sub(r"/[^\s,;]+", "<path>", message)
                message = re.sub(r"\d{8,}", "<number>", message)
                messages.append(message[:500])
        for message in dict.fromkeys(messages[:10]):
            print("Swift compiler: " + message, flush=True)
    require(result.returncode == 0, "Published Swift consumer build failed")


def swift(version, *, root=ROOT):
    with tempfile.TemporaryDirectory(dir=root / ".local") as temporary:
        folder = pathlib.Path(temporary)
        (folder / "Sources/Consumer").mkdir(parents=True)
        (folder / "Package.swift").write_text(
            "// swift-tools-version: 5.9\nimport PackageDescription\n"
            'let package = Package(name: "Consumer", platforms: [.macOS(.v12)], '
            'dependencies: [.package(url: "https://github.com/dhruv1110/OnDeviceGuard", '
            f'exact: "{version}")], targets: [.executableTarget(name: "Consumer", '
            'dependencies: [.product(name: "OnDeviceGuard", package: "OnDeviceGuard")])])\n'
        )
        (folder / "Sources/Consumer/main.swift").write_text("""import OnDeviceGuard
let engine = try GuardEngine(limits: nil)
let policy = try engine.validatePolicy(policy: defaultPolicy())
let snapshot = try engine.captureText("4111111111111111")
let job = try engine.startText(snapshot: snapshot, policy: policy)
let result = try await job.result()
precondition(result.status == .complete && result.action == .redact)
let redacted = try job.readRedactedText()
let notices = try thirdPartyNotices()
precondition(redacted == "[REDACTED_PAYMENT_CARD]")
precondition(!notices.isEmpty)
job.release()
snapshot.release()
await engine.shutdown()
""")
        print(command(["swift", "--version"]).decode().strip(), flush=True)
        swift_build(folder)
        print("Published Swift consumer compiled; exercising SDK operations.", flush=True)
        command(["swift", "run", "--skip-build"], cwd=folder, timeout=900)


def rust(version, *, root=ROOT):
    with tempfile.TemporaryDirectory(dir=root / ".local") as temporary:
        folder = pathlib.Path(temporary)
        (folder / "src").mkdir()
        (folder / "Cargo.toml").write_text(
            '[workspace]\n\n[package]\nname="published-consumer"\nversion="0.0.0"\nedition="2024"\n'
            f'[dependencies]\nondevice-guard-core="={version}"\n'
        )
        (
            folder / "src/main.rs"
        ).write_text("""use ondevice_guard_core::{Action, GuardEngine, Limits, Policy, Status};
use std::{future::Future, sync::Arc, task::{Context, Poll, Wake, Waker}};
struct ThreadWake(std::thread::Thread);
impl Wake for ThreadWake { fn wake(self: Arc<Self>) { self.0.unpark(); } }
fn block_on<F: Future>(future: F) -> F::Output {
    let waker = Waker::from(Arc::new(ThreadWake(std::thread::current())));
    let mut context = Context::from_waker(&waker);
    let mut future = std::pin::pin!(future);
    loop { match future.as_mut().poll(&mut context) {
        Poll::Ready(value) => return value, Poll::Pending => std::thread::park(),
    } }
}
fn main() { block_on(async {
    let engine = GuardEngine::new(Limits::default()).unwrap();
    let policy = engine.validate_policy(Policy::default()).unwrap();
    let snapshot = engine.capture_text("4111111111111111").unwrap();
    let job = engine.start_text(&snapshot, policy).unwrap();
    let result = job.completion().await.unwrap();
    assert_eq!(result.status, Status::Complete);
    assert_eq!(result.action, Action::Redact);
    assert_eq!(job.read_redacted_text().unwrap(), "[REDACTED_PAYMENT_CARD]");
    job.release(); snapshot.release(); engine.close().await;
}); }
""")
        command(
            [root / "tools/cargo.sh", "run", "--manifest-path", folder / "Cargo.toml"],
            cwd=folder,
            timeout=900,
        )


def _stage_flutter_consumer(version, destination, *, root=ROOT):
    source = root / "packages/ondevice_guard/example"
    require(not destination.exists(), "Consumer workspace already exists")
    files = (
        command(["git", "ls-files", "-z", "--", "packages/ondevice_guard/example"], cwd=root)
        .decode()
        .split("\0")
    )
    for name in filter(None, files):
        path = root / name
        relative = path.relative_to(source)
        # Resolve fresh registry locks; never copy local SDK products or caches.
        if path.name == "pubspec.lock":
            continue
        require(path.is_file() and not path.is_symlink(), "Unsafe consumer source")
        target = destination / relative
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(path, target)
    spec = destination / "pubspec.yaml"
    text, count = re.subn(
        r"(?m)^  ondevice_guard:\n(?:    [^\n]*\n)+",
        f"  ondevice_guard: '{version}'\n",
        spec.read_text(),
    )
    require(count == 1 and "path: ../" not in text, "Consumer still has a local SDK dependency")
    spec.write_text(text)
    environment = {k: v for k, v in os.environ.items() if k != "ONDEVICE_GUARD_MAVEN_REPOSITORY"}
    command(["flutter", "pub", "get"], cwd=destination, env=environment, timeout=600)
    return environment


def flutter_android(version, manifest, *, root=ROOT, output=None):
    destination = root / ".local/published-flutter-android-consumer"
    environment = _stage_flutter_consumer(version, destination, root=root)
    command(
        ["flutter", "build", "apk", "--release", "--target-platform", "android-arm64,android-x64"],
        cwd=destination,
        env=environment,
        timeout=1200,
    )
    apk = destination / "build/app/outputs/flutter-apk/app-release.apk"
    require(check_native(apk)["passed"], "Published consumer APK failed ABI/alignment checks")
    output = output or root / "artifacts/consumer"
    output.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(apk, output / "app-release.apk")
    write_json(output / "publication-manifest.json", manifest)
    write_json(
        output / "consumer.json",
        dict(
            sourceCommit=manifest["sourceCommit"],
            apkSha256=sha256(apk),
            version=version,
            publicationRunId=os.environ["GITHUB_RUN_ID"],
            publicationRunAttempt=os.environ["GITHUB_RUN_ATTEMPT"],
        ),
    )


def flutter_ios(version, *, root=ROOT):
    destination = root / ".local/published-flutter-ios-consumer"
    environment = _stage_flutter_consumer(version, destination, root=root)
    device = None
    try:
        runtimes = json.loads(command(["xcrun", "simctl", "list", "runtimes", "--json"]))[
            "runtimes"
        ]
        runtime, kind = simulator_configuration(runtimes)
        device = (
            command(
                ["xcrun", "simctl", "create", "OnDeviceGuard-published-consumer", kind, runtime]
            )
            .decode()
            .strip()
        )
        require(re.fullmatch(r"[A-Fa-f0-9-]{36}", device), "Invalid simulator identity")
        command(["xcrun", "simctl", "boot", device])
        command(["xcrun", "simctl", "bootstatus", device, "-b"], timeout=240)
        command(
            ["flutter", "test", "integration_test/plugin_integration_test.dart", "-d", device],
            cwd=destination,
            env=environment,
            timeout=1200,
        )
    finally:
        if device:
            require(not cleanup_simulator(device), "Published-consumer simulator cleanup failed")


def verify_android_input(*, root=ROOT, folder=None):
    folder = folder or root / "artifacts/consumer"
    manifest = json.loads((folder / "publication-manifest.json").read_text())
    receipt = json.loads((folder / "consumer.json").read_text())
    commit = command(["git", "rev-parse", "HEAD"], cwd=root).decode().strip()
    require(
        receipt["sourceCommit"] == manifest["sourceCommit"] == commit,
        "Consumer source commit mismatch",
    )
    require(
        receipt["publicationRunId"] == os.environ["GITHUB_RUN_ID"],
        "Consumer belongs to another publication run",
    )
    require(
        receipt["publicationRunAttempt"] == os.environ["GITHUB_RUN_ATTEMPT"],
        "Consumer belongs to another publication attempt; rerun all consumer jobs",
    )
    require(
        receipt["version"] == manifest["version"]
        and receipt["apkSha256"] == sha256(folder / "app-release.apk"),
        "Published consumer APK/identity mismatch",
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--mode",
        choices=["all", "apple", "rust-android", "android-input"],
        default="all",
    )
    parser.add_argument("--android-input", action="store_true")
    args = parser.parse_args()
    mode = "android-input" if args.android_input else args.mode
    if mode == "android-input":
        verify_android_input()
        raise SystemExit(0)
    WORK.mkdir(parents=True, exist_ok=True)
    (ROOT / ".local").mkdir(exist_ok=True)
    _, manifest, _ = published()
    if mode in {"all", "apple"}:
        swift(manifest["version"])
        flutter_ios(manifest["version"])
        print("Fresh SwiftPM and Flutter/pub.dev iOS consumers passed.")
    if mode in {"all", "rust-android"}:
        rust(manifest["version"])
        flutter_android(manifest["version"], manifest)
        print("Fresh crates.io consumer and Maven Central Android APK build passed.")
