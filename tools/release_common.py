"""Shared deterministic producer helpers; paths and metadata never include private plans."""

import hashlib
import pathlib
import re
import zipfile

ROOT = pathlib.Path(__file__).resolve().parents[1]


def sha256(path):
    digest = hashlib.sha256()
    with pathlib.Path(path).open("rb") as source:
        for block in iter(lambda: source.read(1_048_576), b""):
            digest.update(block)
    return digest.hexdigest()


def source_fingerprint(root=ROOT, *, include_inventory=True):
    """Hash authored producer/runtime inputs and the resolved compliance inventory.

    Copied UniFFI bindings are represented by their canonical generated sources.
    Only SwiftPM's post-build checksum slot is normalized; all other manifest
    behavior participates in the fingerprint. This avoids a checksum cycle while
    ensuring a manifest edit invalidates old producer attestations.
    """
    root = pathlib.Path(root)
    patterns = [
        "Cargo.toml",
        "Cargo.lock",
        "Package.swift",
        "pyproject.toml",
        "requirements-dev.txt",
        ".github/workflows/*.yml",
        ".github/actions/**/*.yml",
        "release/*.asc",
        "release/*.json",
        "llms.txt",
        "docs/agents/*",
        "docs/PACKS.md",
        "fixtures/*.json",
        "fixtures/*.sha256",
        "tools/host_privacy/*",
        "packages/ondevice_guard/example/lib/*.dart",
        "packages/ondevice_guard/example/integration_test/*.dart",
        "packages/ondevice_guard/example/android/**/*.xml",
        "packages/ondevice_guard/example/android/**/*.kts",
        "packages/ondevice_guard/example/pubspec.yaml",
        "packages/ondevice_guard/example/pubspec.lock",
        "rust-toolchain.toml",
        "crates/**/*.rs",
        "crates/engine/src/packs/catalog.json",
        "packages/ondevice_guard/doc/**/*",
        "crates/**/*.toml",
        "generated/*.swift",
        "generated/*.h",
        "generated/*.modulemap",
        "generated/*.xcprivacy",
        "generated/io/**/*.kt",
        "native/android/**/*.gradle.kts",
        "native/android/**/src/**/*.kt",
        "native/android/**/src/**/*.xml",
        "tools/*.py",
        "tools/*.c",
        "tools/*.sh",
        "tools/patches/*",
        ".cargo/*.toml",
        "packages/ondevice_guard/lib/**/*.dart",
        "packages/ondevice_guard/pigeons/*.dart",
        "packages/ondevice_guard/pubspec.yaml",
        "packages/ondevice_guard/pubspec.lock",
        "packages/ondevice_guard/android/src/**/*.kt",
        "packages/ondevice_guard/android/*.kts",
        "packages/ondevice_guard/ios/ondevice_guard/Sources/ondevice_guard/*.swift",
        "third_party/*.json",
        "packages/ondevice_guard/ios/ondevice_guard/Package.swift",
        "packages/ondevice_guard/ios/*.podspec",
        "native/android/guard/*.pro",
        "native/android/gradle/wrapper/*.properties",
    ]
    files = set()
    for pattern in patterns:
        files.update(p for p in root.glob(pattern) if p.is_file())
    copied_bindings = {
        "native/android/guard/src/main/kotlin/ondevice_guard.kt",
        "packages/ondevice_guard/ios/ondevice_guard/Sources/ondevice_guard/OnDeviceGuard.g.swift",
    }
    digest = hashlib.sha256()
    for path in sorted(files):
        relative = path.relative_to(root).as_posix()
        if "/build/" in "/" + relative or relative in copied_bindings:
            continue
        if path.is_symlink():
            raise ValueError("Build input cannot be a symlink: " + relative)
        digest.update(relative.encode())
        digest.update(b"\0")
        content = path.read_bytes()
        if relative == "Package.swift":
            content, slots = re.subn(
                rb'(?m)^let releaseChecksum = "[^"\r\n]*"$',
                b'let releaseChecksum = "POST_BUILD_CHECKSUM"',
                content,
            )
            if slots != 1:
                raise ValueError("Swift release checksum slot is missing or ambiguous")
        digest.update(content)
        digest.update(b"\0")
    inventory = root / "artifacts/compliance/inventory.json"
    if include_inventory and inventory.exists():
        digest.update(inventory.read_bytes())
    return digest.hexdigest()


def archive_zip(folder, output):
    folder, output = pathlib.Path(folder), pathlib.Path(output)
    output.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(output, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as archive:
        for path in sorted(folder.rglob("*")):
            relative = path.relative_to(folder)
            if path.is_symlink() or ".local" in relative.parts or ".git" in relative.parts:
                raise ValueError("Unsafe/private archive entry: " + relative.as_posix())
            if not path.is_file():
                continue
            entry = zipfile.ZipInfo(relative.as_posix(), date_time=(2020, 1, 1, 0, 0, 0))
            entry.compress_type = zipfile.ZIP_DEFLATED
            entry.external_attr = 0o100644 << 16
            archive.writestr(entry, path.read_bytes())
    return dict(name=output.name, bytes=output.stat().st_size, sha256=sha256(output))
