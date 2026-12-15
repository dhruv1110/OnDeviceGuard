#!/usr/bin/env python3
"""Build from the locked Rust core; no dependency download at SDK runtime."""

import argparse
import json
import os
import pathlib
import platform
import plistlib
import shutil
import subprocess

from binding_notice_hooks import apply_constructor_hooks
from release_common import sha256, source_fingerprint

ROOT = pathlib.Path(__file__).resolve().parents[1]


def run(*args, env=None):
    subprocess.run(args, check=True, env=env, cwd=ROOT)


def cargo(*args, env=None):
    run(str(ROOT / "tools/cargo.sh"), *args, env=env)


def release_environment(*, android=False):
    env = os.environ.copy()
    flags = [f"--remap-path-prefix={ROOT}=/ondeviceguard"]
    if android:
        flags += ["-C", "link-arg=-Wl,-z,max-page-size=16384"]
    env["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(flags)
    if not android:
        env["IPHONEOS_DEPLOYMENT_TARGET"] = "15.0"
    return env


def attest(platform, before, paths):
    after = source_fingerprint()
    if after != before:
        raise SystemExit(
            "Build inputs changed during native compilation; rebuild a stable candidate."
        )
    report = dict(
        schemaVersion=1,
        sourceFingerprint=after,
        artifacts={str(p.relative_to(ROOT)): sha256(p) for p in paths},
    )
    (ROOT / "artifacts" / f"{platform}-build.json").write_text(json.dumps(report, indent=2) + "\n")


def bindings():
    cargo("build", "--locked", "-p", "ondevice-guard-bindings", "--features", "bindgen-cli")
    library = (
        "target/debug/libondevice_guard.dylib"
        if platform.system() == "Darwin"
        else "target/debug/libondevice_guard.so"
    )
    cargo(
        "run",
        "--locked",
        "-p",
        "ondevice-guard-bindings",
        "--features",
        "bindgen-cli",
        "--bin",
        "uniffi-bindgen",
        "--",
        "generate",
        library,
        "--language",
        "swift",
        "--language",
        "kotlin",
        "--out-dir",
        "generated",
        "--metadata-no-deps",
        "--no-format",
    )
    apply_constructor_hooks(ROOT / "generated")


def apple():
    before = source_fingerprint()
    output = ROOT / "artifacts/apple"
    output.mkdir(parents=True, exist_ok=True)
    version = subprocess.check_output([str(ROOT / "tools/cargo.sh"), "-vV"], text=True, cwd=ROOT)
    host = next(
        line.split(": ", 1)[1] for line in version.splitlines() if line.startswith("host: ")
    )
    if not host.endswith("-apple-darwin"):
        raise SystemExit("Apple artifact production requires a macOS Rust host.")
    for target in ["aarch64-apple-ios", "aarch64-apple-ios-sim", "x86_64-apple-ios", host]:
        env = release_environment()
        cargo(
            "build",
            "--locked",
            "--release",
            "-p",
            "ondevice-guard-bindings",
            "--target",
            target,
            env=env,
        )
    headers = output / "headers"
    headers.mkdir(exist_ok=True)
    shutil.copy(ROOT / "generated/OnDeviceGuardFFI.h", headers)
    shutil.copy(ROOT / "generated/OnDeviceGuardFFI.modulemap", headers / "module.modulemap")
    run(
        "lipo",
        "-create",
        "target/aarch64-apple-ios-sim/release/libondevice_guard.a",
        "target/x86_64-apple-ios/release/libondevice_guard.a",
        "-output",
        str(output / "libsimulator.a"),
    )
    for source, name in [
        ("target/aarch64-apple-ios/release/libondevice_guard.a", "libios.a"),
        (f"target/{host}/release/libondevice_guard.a", "libmacos.a"),
    ]:
        # Preserve deterministic archive headers; strip otherwise timestamps SYMDEF.
        run("xcrun", "strip", "-D", "-S", "-o", str(output / name), source)
    run("xcrun", "strip", "-D", "-S", str(output / "libsimulator.a"))
    xc = output / "OnDeviceGuardFFI.xcframework"
    if xc.exists():
        shutil.rmtree(xc)
    args = ["xcodebuild", "-create-xcframework"]
    for library in [
        str(output / "libios.a"),
        str(output / "libsimulator.a"),
        str(output / "libmacos.a"),
    ]:
        args += ["-library", library, "-headers", str(headers)]
    run(*args, "-output", str(xc))
    # xcodebuild can emit the same slices in a different order on each invocation.
    # Canonicalize only container metadata; library bytes and slice selection stay intact.
    info_path = xc / "Info.plist"
    info = plistlib.loads(info_path.read_bytes())
    info["AvailableLibraries"].sort(key=lambda item: item["LibraryIdentifier"])
    info_path.write_bytes(plistlib.dumps(info, sort_keys=True))
    shutil.copytree(ROOT / "artifacts/compliance", xc / "ThirdParty")
    notices = ROOT / "artifacts/compliance/THIRD_PARTY_NOTICES.txt"
    shutil.copy(notices, ROOT / "generated/ThirdPartyNotices.txt")
    # Flutter's CocoaPods distribution consumes the identical generated Swift and XCFramework.
    plugin = ROOT / "packages/ondevice_guard/ios"
    dst = plugin / "ondevice_guard/Frameworks"
    dst.mkdir(exist_ok=True)
    plugin_xc = dst / xc.name
    if plugin_xc.exists():
        shutil.rmtree(plugin_xc)
    shutil.copytree(xc, plugin_xc)
    shutil.copy(
        ROOT / "generated/OnDeviceGuard.swift",
        plugin / "ondevice_guard/Sources/ondevice_guard/OnDeviceGuard.g.swift",
    )
    shutil.copy(notices, plugin / "ondevice_guard/Sources/ondevice_guard/ThirdPartyNotices.txt")
    attest("apple", before, [p for p in xc.rglob("*") if p.is_file()])


def android():
    before = source_fingerprint()
    native = ROOT / "native/android/guard/src/main/jniLibs"
    if native.exists():
        shutil.rmtree(native)
    sdk = pathlib.Path(
        os.environ.get("ANDROID_HOME", str(pathlib.Path.home() / "Library/Android/sdk"))
    )
    prebuilt = "darwin-x86_64" if platform.system() == "Darwin" else "linux-x86_64"
    ndk = sdk / f"ndk/28.2.13676358/toolchains/llvm/prebuilt/{prebuilt}/bin"
    if not ndk.exists():
        raise SystemExit(f"Set ANDROID_HOME; NDK 28.2.13676358 ({prebuilt}) is required.")
    for target, abi, cc in [
        ("aarch64-linux-android", "arm64-v8a", "aarch64-linux-android24-clang"),
        ("x86_64-linux-android", "x86_64", "x86_64-linux-android24-clang"),
    ]:
        env = release_environment(android=True)
        env["CARGO_TARGET_" + target.upper().replace("-", "_") + "_LINKER"] = str(ndk / cc)
        cargo(
            "build",
            "--locked",
            "--release",
            "-p",
            "ondevice-guard-bindings",
            "--target",
            target,
            env=env,
        )
        dst = ROOT / "native/android/guard/src/main/jniLibs" / abi
        dst.mkdir(parents=True, exist_ok=True)
        shutil.copy(ROOT / "target" / target / "release/libondevice_guard.so", dst)
        run(str(ndk / "llvm-strip"), "--strip-unneeded", str(dst / "libondevice_guard.so"))
    dst = ROOT / "native/android/guard/src/main/kotlin"
    dst.mkdir(parents=True, exist_ok=True)
    shutil.copy(
        ROOT / "generated/io/github/dhruv1110/ondeviceguard/ondevice_guard.kt",
        dst / "ondevice_guard.kt",
    )
    attest(
        "android",
        before,
        list((ROOT / "native/android/guard/src/main/jniLibs").glob("*/libondevice_guard.so")),
    )


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("platform", choices=["bindings", "apple", "android", "all"])
    args = parser.parse_args()
    if args.platform in ["bindings", "all"]:
        bindings()
    if args.platform in ["apple", "all"]:
        apple()
    if args.platform in ["android", "all"]:
        android()


if __name__ == "__main__":
    main()
