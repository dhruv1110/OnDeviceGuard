#!/usr/bin/env python3
"""Prepare reviewable artifacts and report publication blockers. Never uploads anything."""

import argparse
import http.client
import json
import pathlib
import re
import shutil
import subprocess
import tempfile
import tomllib
import urllib.error
import urllib.request
import xml.etree.ElementTree as ET
import zipfile

from release_common import ROOT, archive_zip, sha256, source_fingerprint
from release_remote import failed_reason, verify_remote
from release_validation import (
    publication_blockers,
    require,
    require_recent_report,
    verify_attested_files,
)

REPOSITORY = "https://github.com/dhruv1110/OnDeviceGuard"
PUBLIC_DOCS = [
    "README.md",
    "CONTRIBUTING.md",
    "SECURITY.md",
    "llms.txt",
    "docs/PACKS.md",
    "docs/WORKFLOWS.md",
    "docs/MODERATION.md",
    "docs/agents/SKILL.md",
    "docs/agents/INTEGRATION.md",
    "docs/agents/capabilities.json",
    "docs/ARCHITECTURE.md",
    "docs/COVERAGE.md",
    "docs/THIRD_PARTY.md",
    "docs/QUALIFICATION.md",
    "docs/RELEASING.md",
]


def read_json(path):
    return json.loads(pathlib.Path(path).read_text())


def copy_file(source, target):
    source, target = pathlib.Path(source), pathlib.Path(target)
    require(
        source.is_file() and not source.is_symlink(),
        "Missing/unsafe publication input: " + source.name,
    )
    target.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy(source, target)


def check_private_files(paths):
    patterns_path = ROOT / ".local/publication-private-patterns.json"
    patterns = (
        [re.compile(p, re.I) for p in read_json(patterns_path)] if patterns_path.exists() else []
    )
    for path in paths:
        path = pathlib.Path(path)
        require(not path.is_symlink(), "Publication input may not be a symlink")
        require(
            not any(p in {".local", ".git", ".tools"} for p in path.parts),
            "Private publication input",
        )
        if path.suffix.lower() in {".md", ".yaml", ".yml"} or path.name == "llms.txt":
            text = path.read_text()
            require(
                not any(p.search(text) for p in patterns),
                "Private-document content detected in " + path.name,
            )


def validate_native_attestations():
    """Reject any native output that differs from the stable producer candidate."""
    fingerprint = source_fingerprint()
    folders = {
        "apple": ROOT / "artifacts/apple/OnDeviceGuardFFI.xcframework",
        "android": ROOT / "native/android/guard/src/main/jniLibs",
    }
    for platform, folder in folders.items():
        report = read_json(ROOT / f"artifacts/{platform}-build.json")
        verify_attested_files(folder, report, fingerprint, ROOT, label=platform)
    return fingerprint


def validate_compliance():
    folder = ROOT / "artifacts/compliance"
    inventory = read_json(folder / "inventory.json")
    require(not inventory["missingLicenseTexts"], "Missing dependency licenses")
    for name, digest in inventory["lockHashes"].items():
        require(sha256(ROOT / name) == digest, "Dependency inventory is stale")
    for component in inventory["components"]:
        require(component["licenseTexts"], "Unattributed dependency")
        for record in component["licenseTexts"] + component["sourceArchives"]:
            path = folder / record["path"]
            require(
                path.resolve().is_relative_to(folder) and not path.is_symlink(),
                "Invalid compliance path",
            )
            require(sha256(path) == record["sha256"], "Notice/source checksum mismatch")
        if component["selectedLicense"] == "MPL-2.0":
            require(component["sourceArchives"], "Covered source is missing")
    return inventory


def stage_pub(output):
    package = ROOT / "packages/ondevice_guard"
    stage = output / "flutter/ondevice_guard"
    if stage.exists():
        shutil.rmtree(stage)
    tracked = (
        subprocess.check_output(
            [
                "git",
                "ls-files",
                "--cached",
                "--others",
                "--exclude-standard",
                "-z",
                "--",
                str(package.relative_to(ROOT)),
            ],
            cwd=ROOT,
        )
        .decode()
        .split("\0")
    )
    for name in sorted(set(n for n in tracked if n)):
        source = ROOT / name
        relative = source.relative_to(package)
        hidden = any(part.startswith(".") for part in relative.parts)
        if (hidden and relative != pathlib.Path(".pubignore")) or source.suffix == ".lock":
            continue
        check_private_files([source])
        copy_file(source, stage / relative)
    # Explicit allowlist for ignored, generated publication inputs.
    for name in [
        "THIRD_PARTY_NOTICES.txt",
        "ios/ondevice_guard/Sources/ondevice_guard/OnDeviceGuard.g.swift",
        "ios/ondevice_guard/Sources/ondevice_guard/ThirdPartyNotices.txt",
    ]:
        copy_file(package / name, stage / name)
    for source in [
        package / "ThirdParty",
        package / "ios/ondevice_guard/Frameworks/OnDeviceGuardFFI.xcframework",
    ]:
        for file in source.rglob("*"):
            if file.is_file():
                check_private_files([file])
                copy_file(file, stage / file.relative_to(package))
    return stage


def verify_maven_identity(pom, version, sources, root=ROOT):
    """Verify the actual consumer coordinates and Kotlin API bundled with the AAR."""
    ns = "{http://maven.apache.org/POM/4.0.0}"
    for key, value in {
        "groupId": "io.github.dhruv1110",
        "artifactId": "ondevice-guard",
        "version": version,
    }.items():
        fields = pom.findall(ns + key)
        require(len(fields) == 1 and fields[0].text == value, "Stale Maven coordinates")
    expected = [
        root / "generated/io/github/dhruv1110/ondeviceguard/ondevice_guard.kt",
        *(root / "native/android/shared/src/main/kotlin").glob("*.kt"),
    ]
    for path in expected:
        require(
            sources.namelist().count(path.name) == 1
            and sources.read(path.name) == path.read_bytes(),
            "Stale Maven API source",
        )


def maven_bundle(output, version):
    staged = ROOT / "native/android/build/maven/io/github/dhruv1110/ondevice-guard" / version
    attestation = read_json(ROOT / "artifacts/maven-build.json")
    verify_attested_files(
        staged, attestation, source_fingerprint(), ROOT, label="Maven publication"
    )
    name = f"ondevice-guard-{version}"
    required = [
        f"{name}.aar",
        f"{name}.pom",
        f"{name}-sources.jar",
        f"{name}-javadoc.jar",
        f"{name}-third-party.zip",
    ]
    for file in required:
        require((staged / file).is_file(), "Missing Maven publication artifact: " + file)
    ns = {"m": "http://maven.apache.org/POM/4.0.0"}
    pom = ET.parse(staged / f"{name}.pom").getroot()
    with zipfile.ZipFile(staged / f"{name}-sources.jar") as sources:
        verify_maven_identity(pom, version, sources)
    for field in [
        "groupId",
        "artifactId",
        "version",
        "name",
        "description",
        "url",
        "licenses/license/name",
        "developers/developer/id",
        "scm/connection",
        "scm/developerConnection",
        "scm/url",
    ]:
        require(
            pom.findtext("m:" + field.replace("/", "/m:"), namespaces=ns),
            "Missing Central POM field: " + field,
        )
    with zipfile.ZipFile(staged / f"{name}-javadoc.jar") as jar:
        require(
            "index.html" in jar.namelist() and len(jar.read("index.html")) > 1000,
            "Empty documentation JAR",
        )
    with zipfile.ZipFile(staged / f"{name}.aar") as aar:
        require(
            "assets/ondevice_guard/THIRD_PARTY_NOTICES.txt" in aar.namelist(),
            "AAR does not carry notices",
        )
        require(
            aar.read("assets/ondevice_guard/THIRD_PARTY_NOTICES.txt")
            == (ROOT / "artifacts/compliance/THIRD_PARTY_NOTICES.txt").read_bytes(),
            "AAR notice bundle is stale",
        )
        for abi in ["arm64-v8a", "x86_64"]:
            expected = ROOT / f"native/android/guard/src/main/jniLibs/{abi}/libondevice_guard.so"
            import hashlib

            require(
                hashlib.sha256(aar.read(f"jni/{abi}/libondevice_guard.so")).hexdigest()
                == sha256(expected),
                "AAR native binary is stale or unexpectedly transformed",
            )
    bundle = output / "central"
    if bundle.exists():
        shutil.rmtree(bundle)
    missing_signatures = []
    allowed = set(required + [f"{name}.module"])
    for source in sorted(staged.iterdir()):
        if source.name.endswith((".md5", ".sha1", ".sha256", ".sha512")):
            continue
        require(source.is_file() and not source.is_symlink(), "Invalid Maven publication entry")
        require(source.name.removesuffix(".asc") in allowed, "Unexpected Maven publication entry")
        copy_file(source, bundle / "io/github/dhruv1110/ondevice-guard" / version / source.name)
        if not source.name.endswith(".asc") and not source.with_name(source.name + ".asc").exists():
            missing_signatures.append(source.name)
    for file in list(bundle.rglob("*")):
        if file.is_file():
            import hashlib

            for algorithm in ["md5", "sha1", "sha256"]:
                file.with_name(file.name + "." + algorithm).write_text(
                    hashlib.new(algorithm, file.read_bytes()).hexdigest()
                )
    suffix = "unsigned" if missing_signatures else "signed"
    return archive_zip(
        bundle, output / f"OnDeviceGuard-Central-{version}-{suffix}.zip"
    ), missing_signatures


def online_status():
    """Record reporting availability; an outage remains an unresolved release gate."""
    try:
        request = urllib.request.Request(
            "https://api.github.com/repos/dhruv1110/OnDeviceGuard/private-vulnerability-reporting",
            headers={"User-Agent": "OnDeviceGuard-publication-check"},
        )
        with urllib.request.urlopen(request, timeout=30) as response:
            enabled = json.load(response)["enabled"]
        require(isinstance(enabled, bool), "Unexpected GitHub reporting status")
        return dict(passed=enabled, enabled=enabled)
    except (OSError, http.client.HTTPException, ValueError, KeyError, TypeError) as error:
        return dict(passed=False, enabled=None, reason=failed_reason(error))


def verify_pgp(folder, public_key, *, expected_fingerprint=None):
    executable = shutil.which("gpg")
    if not executable or not public_key:
        return False
    policy_path = ROOT / "release/policy.json"
    fingerprint = expected_fingerprint
    if not fingerprint and policy_path.is_file():
        fingerprint = read_json(policy_path).get("signingFingerprint")
    with tempfile.TemporaryDirectory(dir=ROOT / ".local/security") as home:
        pathlib.Path(home).chmod(0o700)
        imported = subprocess.run(
            [executable, "--batch", "--homedir", home, "--import", str(public_key)],
            capture_output=True,
        )
        if imported.returncode:
            return False
        listed = subprocess.run(
            [executable, "--batch", "--homedir", home, "--with-colons", "--list-keys"],
            capture_output=True,
            text=True,
        )
        if listed.returncode:
            return False
        fingerprints = [
            line.split(":")[9]
            for line in listed.stdout.splitlines()
            if line.startswith("fpr:") and len(line.split(":")) > 9
        ]
        if not fingerprints:
            return False
        if fingerprint and fingerprint not in fingerprints:
            return False
        pinned = fingerprint or fingerprints[0]
        files = [
            p
            for p in folder.iterdir()
            if p.is_file() and not p.name.endswith((".asc", ".sha256", ".sha512", ".sha1", ".md5"))
        ]
        if not files:
            return False
        for path in files:
            if not path.with_name(path.name + ".asc").is_file():
                return False
            result = subprocess.run(
                [
                    executable,
                    "--batch",
                    "--homedir",
                    home,
                    "--no-auto-key-retrieve",
                    "--status-fd",
                    "1",
                    "--verify",
                    str(path.with_name(path.name + ".asc")),
                    str(path),
                ],
                capture_output=True,
                text=True,
            )
            if result.returncode:
                return False
            status = result.stdout
            if any(
                f"[GNUPG:] {flag} " in status
                for flag in (
                    "EXPKEYSIG",
                    "REVKEYSIG",
                    "BADSIG",
                    "ERRSIG",
                    "KEYEXPIRED",
                    "SIGEXPIRED",
                )
            ):
                return False
            valid = [
                line.split()
                for line in status.splitlines()
                if line.startswith("[GNUPG:] VALIDSIG ")
            ]
            if len(valid) != 1 or pinned not in (valid[0][2], valid[0][-1]):
                return False
    return True


def validate_security_evidence(fingerprint):
    """Bind passing advisory/privacy reports to the exact dependency and source inputs."""
    audit_path = ROOT / ".local/security/osv-report.json"
    audit = read_json(audit_path)
    require(
        audit.get("passed")
        and audit["inventorySha256"] == sha256(ROOT / "artifacts/compliance/inventory.json"),
        "Dependency security review is missing or stale",
    )
    require_recent_report(audit, "queriedAt", label="OSV report")
    rustsec = read_json(ROOT / ".local/security/rustsec-evidence.json")
    require(
        rustsec["passed"] and rustsec["lockSha256"] == sha256(ROOT / "Cargo.lock"),
        "RustSec review is missing or stale",
    )
    require_recent_report(rustsec, "checkedAt", label="RustSec report")
    privacy = read_json(ROOT / ".local/security/privacy/report.json")
    require(
        privacy.get("passed") is True and privacy.get("sourceFingerprint") == fingerprint,
        "Core privacy probe is missing or stale",
    )


def update_swift_checksum(binary, *, check_only=False):
    manifest = ROOT / "Package.swift"
    original = manifest.read_text()
    updated, count = re.subn(
        r'let releaseChecksum = "[^"\r\n]*"',
        f'let releaseChecksum = "{binary["sha256"]}"',
        original,
    )
    require(count == 1, "Swift release checksum slot is missing")
    if check_only:
        require(updated == original, "Built Apple checksum differs from the committed candidate")
    elif updated != original:
        manifest.write_text(updated)


def check_apple_checksum():
    """Build the deterministic Apple binary ZIP and verify Package.swift matches it."""
    version = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["package"]["version"]
    with tempfile.TemporaryDirectory(prefix="ondeviceguard-apple-check-") as temporary:
        stage = pathlib.Path(temporary) / "stage"
        shutil.copytree(
            ROOT / "artifacts/apple/OnDeviceGuardFFI.xcframework",
            stage / "OnDeviceGuardFFI.xcframework",
        )
        binary = archive_zip(stage, pathlib.Path(temporary) / f"OnDeviceGuardFFI-{version}.zip")
    update_swift_checksum(binary, check_only=True)
    return binary


def prepare(
    online=False,
    verify_publication=False,
    pgp_public_key=None,
    *,
    check_checksum=False,
    qualification_profile="physical",
):
    version = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["package"]["version"]
    inventory = validate_compliance()
    fingerprint = validate_native_attestations()
    subprocess.run(
        ["python3", str(ROOT / "tools/check_sources.py"), "--artifacts"], check=True, cwd=ROOT
    )
    output = ROOT / "artifacts/distribution"
    output.mkdir(parents=True, exist_ok=True)
    asset = output / "binary-asset"
    if asset.exists():
        shutil.rmtree(asset)
    shutil.copytree(
        ROOT / "artifacts/apple/OnDeviceGuardFFI.xcframework",
        asset / "OnDeviceGuardFFI.xcframework",
    )
    binary = archive_zip(asset, output / f"OnDeviceGuardFFI-{version}.xcframework.zip")
    # Keep local developer builds working while a plain Git checkout resolves the
    # immutable release asset after publication.
    update_swift_checksum(binary, check_only=check_checksum)
    archive = stage_pub(output)
    flutter = archive_zip(archive, output / f"ondevice_guard-{version}-pub-inputs.zip")
    central, missing_signatures = maven_bundle(output, version)
    signature_verification = (
        verify_pgp(
            ROOT / "native/android/build/maven/io/github/dhruv1110/ondevice-guard" / version,
            pgp_public_key,
        )
        if not missing_signatures
        else False
    )
    reporting = (
        online_status()
        if online
        else dict(passed=False, enabled=None, reason="GitHub reporting was not queried")
    )
    enabled = reporting["enabled"]
    source_dirty = bool(
        subprocess.check_output(["git", "status", "--porcelain"], cwd=ROOT, text=True).strip()
    )
    evidence_path = ROOT / ".local/publication-evidence.json"
    evidence = read_json(evidence_path) if evidence_path.exists() else {}
    commit = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip()
    remote_checks = verify_remote(version, commit, binary) if online else {}
    blockers = publication_blockers(
        fingerprint,
        evidence,
        signatures_verified=signature_verification,
        private_reporting=enabled,
        source_dirty=source_dirty,
        remote_checks=remote_checks,
        qualification_profile=qualification_profile,
    )
    validate_security_evidence(fingerprint)
    report = dict(
        schemaVersion=1,
        version=version,
        status="prepared-unpublished",
        sourceFingerprint=fingerprint,
        sourceCommit=commit,
        qualificationProfile=qualification_profile,
        artifacts=[binary, flutter, central],
        dependencyComponents=len(inventory["components"]),
        localPreparationPassed=True,
        publicationReady=not blockers,
        publicationBlockers=blockers,
        privateVulnerabilityReporting=enabled,
        published=False,
    )
    report["pgpCryptographicallyVerified"] = signature_verification
    report["privateVulnerabilityReportingCheck"] = reporting
    report["remoteChecks"] = remote_checks
    report["androidNativeHashes"] = {
        abi: sha256(ROOT / f"native/android/guard/src/main/jniLibs/{abi}/libondevice_guard.so")
        for abi in ("arm64-v8a", "x86_64")
    }
    (output / "publication-manifest.json").write_text(json.dumps(report, indent=2) + "\n")
    private = ROOT / ".local/publication-readiness.json"
    private.parent.mkdir(exist_ok=True)
    private.write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps(report, indent=2))
    return not verify_publication or not blockers


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--check-checksum",
        action="store_true",
        help="Verify, never edit, the committed Swift checksum",
    )
    parser.add_argument(
        "--qualification-profile", choices=["physical", "hosted"], default="physical"
    )
    parser.add_argument(
        "--online",
        action="store_true",
        help="Verify public GitHub reporting, CI, source tag and Swift asset; read-only requests",
    )
    parser.add_argument(
        "--verify-publication",
        action="store_true",
        help="Fail unless all publication gates pass; still never uploads",
    )
    parser.add_argument(
        "--pgp-public-key",
        type=pathlib.Path,
        help="Public verification key only; never a signing secret",
    )
    parser.add_argument(
        "--check-apple-only",
        action="store_true",
        help="Verify the built Apple XCFramework matches Package.swift releaseChecksum and exit",
    )
    parser.add_argument(
        "--maven-bundle-only",
        action="store_true",
        help="Validate staged Maven outputs and build the unsigned Central ZIP only",
    )
    args = parser.parse_args()
    if args.check_apple_only:
        binary = check_apple_checksum()
        print(f"Apple checksum verified: {binary['sha256']}")
        raise SystemExit(0)
    if args.maven_bundle_only:
        cargo_toml = tomllib.loads((ROOT / "Cargo.toml").read_text())
        version = cargo_toml["workspace"]["package"]["version"]
        validate_compliance()
        output = ROOT / "artifacts/distribution"
        output.mkdir(parents=True, exist_ok=True)
        bundle, _ = maven_bundle(output, version)
        print(json.dumps(bundle, indent=2))
        raise SystemExit(0)
    raise SystemExit(
        0
        if prepare(
            args.online,
            args.verify_publication,
            args.pgp_public_key,
            check_checksum=args.check_checksum,
            qualification_profile=args.qualification_profile,
        )
        else 1
    )
