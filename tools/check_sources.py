#!/usr/bin/env python3
"""Check source ownership and locked fixture copies, optionally including built SDKs."""

import argparse
import hashlib
import pathlib
import subprocess

ROOT = pathlib.Path(__file__).resolve().parents[1]


def require(condition, message):
    if not condition:
        raise ValueError(message)


def tree_hashes(folder):
    return {
        str(path.relative_to(folder)): hashlib.sha256(path.read_bytes()).hexdigest()
        for path in folder.rglob("*")
        if path.is_file()
    }


def check_sources(root=ROOT, *, artifacts=False, scope="all"):
    """Run read-only invariants; importing this module never runs subprocesses."""
    root = pathlib.Path(root)
    tracked = subprocess.check_output(["git", "ls-files", "-z"], cwd=root).decode().split("\0")
    require(
        not any(".local" in pathlib.PurePosixPath(name).parts for name in tracked),
        "Private local files must not be tracked.",
    )
    for version in ("v1", "v2"):
        fixture = root / f"fixtures/contract-{version}.json"
        require(
            hashlib.sha256(fixture.read_bytes()).hexdigest()
            == fixture.with_suffix(".sha256").read_text().split()[0],
            "Locked corpus hash changed; review and version the corpus.",
        )
        for folder in ["packages/ondevice_guard/example/assets", "crates/engine/tests/data"]:
            require(
                fixture.read_bytes() == (root / folder / fixture.name).read_bytes(),
                "Corpus copy drifted: " + folder + "/" + fixture.name,
            )
    require(
        (root / "generated/PrivacyInfo.xcprivacy").read_bytes()
        == (
            root
            / "packages/ondevice_guard/ios/ondevice_guard/Sources/ondevice_guard/PrivacyInfo.xcprivacy"
        ).read_bytes(),
        "Apple privacy manifest copies drifted.",
    )
    for name in ["LICENSE-MIT", "LICENSE-APACHE"]:
        require(
            (root / name).read_bytes() == (root / "crates/engine" / name).read_bytes(),
            "Packaged Rust license drifted: " + name,
        )
    dart_sources = (root / "packages/ondevice_guard/lib").rglob("*.dart")
    require(
        "getPlatformVersion" not in "".join(path.read_text() for path in dart_sources),
        "Template API remains.",
    )
    bindings = (root / "generated/io/github/dhruv1110/ondeviceguard/ondevice_guard.kt").read_text()
    require(
        "Native.register(" in bindings,
        "JNA direct-mapping assumption changed: repeat first-use FFI type safety review.",
    )
    if artifacts:
        check_packaged_artifacts(root, scope=scope)


def check_packaged_artifacts(root, *, scope="all"):
    """Require producer outputs and their copied consumer inputs to be identical."""
    package = root / "packages/ondevice_guard"
    for relative in [
        "generated/ThirdPartyNotices.txt",
        "packages/ondevice_guard/THIRD_PARTY_NOTICES.txt",
        "packages/ondevice_guard/ios/ondevice_guard/Sources/ondevice_guard/ThirdPartyNotices.txt",
    ]:
        require(
            (root / relative).read_bytes()
            == (root / "artifacts/compliance/THIRD_PARTY_NOTICES.txt").read_bytes(),
            "Packaged notices drifted: " + relative,
        )
    if scope in {"all", "apple"}:
        for name in [
            "ios/ondevice_guard/Sources/ondevice_guard/OnDeviceGuard.g.swift",
            "ios/ondevice_guard/Frameworks/OnDeviceGuardFFI.xcframework/Info.plist",
        ]:
            require((package / name).exists(), "Missing Flutter native artifact: " + name)
        require(
            tree_hashes(root / "artifacts/apple/OnDeviceGuardFFI.xcframework")
            == tree_hashes(package / "ios/ondevice_guard/Frameworks/OnDeviceGuardFFI.xcframework"),
            "Packaged XCFramework drifted or contains stale files.",
        )
        require(
            (root / "generated/OnDeviceGuard.swift").read_bytes()
            == (
                package / "ios/ondevice_guard/Sources/ondevice_guard/OnDeviceGuard.g.swift"
            ).read_bytes(),
            "Generated packaging drifted: packages/ondevice_guard/ios/ondevice_guard/Sources/ondevice_guard/OnDeviceGuard.g.swift",
        )
    if scope in {"all", "android"}:
        require(
            (root / "generated/io/github/dhruv1110/ondeviceguard/ondevice_guard.kt").read_bytes()
            == (root / "native/android/guard/src/main/kotlin/ondevice_guard.kt").read_bytes(),
            "Generated packaging drifted: native/android/guard/src/main/kotlin/ondevice_guard.kt",
        )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--artifacts", action="store_true", help="Also verify built/copied native SDKs"
    )
    parser.add_argument(
        "--scope",
        choices=["all", "apple", "android"],
        default="all",
        help="Artifact scope to check when --artifacts is set",
    )
    args = parser.parse_args()
    import release_version

    release_version.check(release_version.current())
    check_sources(artifacts=args.artifacts, scope=args.scope)
    print("Source invariants passed.")


if __name__ == "__main__":
    main()
