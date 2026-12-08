#!/usr/bin/env python3
"""Publish already-qualified SDK artifacts. This is the explicit uploading boundary.

Preparation commands remain upload-free. Every existing publication must match
the saved candidate; neither release assets nor registry versions are overwritten.
"""

from __future__ import annotations

import argparse
import base64
import hashlib
import json
import os
import pathlib
import subprocess
import tempfile
import time
import urllib.parse

from cd_candidate import read, verify
from cd_common import (
    REPOSITORY,
    artifact_record,
    command,
    extract_zip,
    find_release,
    gh,
    gh_optional,
    http,
    maven_hashes,
    output,
    tar_hashes,
    write_json,
    zip_files,
)
from cd_common import (
    maven_payloads as payloads,
)
from cd_release import release_lock
from release_common import ROOT, archive_zip, sha256
from release_remote import verify_remote
from release_validation import require
from release_version import Version, current

CENTRAL = "https://central.sonatype.com/api/v1/publisher"
MAVEN = "https://repo.maven.apache.org/maven2/"
WORK = ROOT / "artifacts/publish"
MANIFEST = "cd-manifest.json"


def tag_context():
    version = current()
    Version.parse(version)
    tag = "v" + version
    require(
        os.environ.get("GITHUB_REF") == "refs/tags/" + tag,
        "Publication requires a matching tag-push run",
    )
    require(
        os.environ.get("GITHUB_EVENT_NAME") == "push",
        "Publication requires the original tag-push event",
    )
    ref = gh("git/ref/tags/" + tag)
    require(ref["object"]["type"] == "tag", "Release tag has no CD handoff")
    tagged = gh("git/tags/" + ref["object"]["sha"])
    handoff = json.loads(tagged["message"])
    require(handoff.get("schemaVersion") == 2, "Unsupported CD tag handoff")
    commit = command(["git", "rev-parse", "HEAD"]).decode().strip()
    require(
        tagged["object"]["type"] == "commit"
        and tagged["object"]["sha"] == commit
        and handoff["sourceCommit"] == commit
        and handoff["version"] == version,
        "Tag candidate mismatch",
    )
    state = read(ROOT / "release/candidate.json")
    require(
        state["dryRun"] is False
        and str(state["preparationRunId"]) == str(handoff["preparationRunId"]),
        "Tag was not selected for publication",
    )
    preparation = gh(f"actions/runs/{int(state['preparationRunId'])}")
    require(
        preparation.get("path") == ".github/workflows/release.yml"
        and preparation.get("event") == "workflow_dispatch"
        and preparation.get("head_branch") == "main"
        and preparation.get("head_sha") == state["baseCommit"],
        "Unexpected release launcher identity",
    )
    return tag, handoff


def identify():
    tag, handoff = tag_context()
    output("run_id", int(handoff["qualificationRunId"]))
    output("tag", tag)
    output(
        "pub_exists",
        "true"
        if http("https://pub.dev/api/packages/ondevice_guard", missing=True, limit=2_000_000)
        is not None
        else "false",
    )


def release_asset(tag, name, *, required=False):
    release = find_release(tag)
    matches = [a for a in release["assets"] if a["name"] == name] if release else []
    require(len(matches) <= 1, "Ambiguous release asset")
    if not matches:
        require(not required, "Required release checkpoint is missing")
        return None
    with tempfile.TemporaryDirectory(dir=WORK) as folder:
        command(
            [
                "gh",
                "release",
                "download",
                tag,
                "--repo",
                REPOSITORY,
                "--pattern",
                name,
                "--dir",
                folder,
            ],
            timeout=300,
        )
        data = (pathlib.Path(folder) / name).read_bytes()
    require(len(data) == matches[0]["size"], "Truncated release asset")
    return data


def upload_once(tag, path):
    existing = release_asset(tag, path.name)
    if existing is not None:
        require(
            hashlib.sha256(existing).hexdigest() == sha256(path),
            "Published release asset conflicts with candidate",
        )
        return
    command(["gh", "release", "upload", tag, str(path), "--repo", REPOSITORY], timeout=300)


def checkpoint(tag, name, value):
    path = WORK / name
    write_json(path, value)
    upload_once(tag, path)


def key_environment(home):
    return {
        k: v
        for k, v in os.environ.items()
        if k
        not in {
            "ONDEVICE_GUARD_SIGNING_KEY",
            "ONDEVICE_GUARD_SIGNING_PASSWORD",
            "MAVEN_CENTRAL_USERNAME",
            "MAVEN_CENTRAL_PASSWORD",
            "CARGO_REGISTRY_TOKEN",
            "GH_TOKEN",
            "GITHUB_TOKEN",
            "ACTIONS_ID_TOKEN_REQUEST_TOKEN",
        }
    } | {"GNUPGHOME": str(home)}


def gpg_home(home):
    home.chmod(0o700)
    env = key_environment(home)
    command(["gpg", "--batch", "--import", ROOT / "release/signing-key.asc"], env=env)
    fingerprint = read(ROOT / "release/policy.json")["signingFingerprint"]
    listed = command(["gpg", "--batch", "--with-colons", "--list-keys"], env=env).decode()
    require(f"fpr:::::::::{fingerprint}:" in listed, "Pinned release signing identity is missing")
    return env, fingerprint


def verify_signatures(files, version):
    targets = payloads(files, version)
    with tempfile.TemporaryDirectory(dir=WORK) as temporary:
        folder = pathlib.Path(temporary)
        home = folder / "gnupg"
        home.mkdir(mode=0o700)
        env, fingerprint = gpg_home(home)
        for name in sorted(targets):
            require(name + ".asc" in files, "Unsigned Maven payload")
            source = folder / pathlib.PurePosixPath(name).name
            source.write_bytes(files[name])
            signature = source.with_name(source.name + ".asc")
            signature.write_bytes(files[name + ".asc"])
            status = command(
                [
                    "gpg",
                    "--batch",
                    "--no-auto-key-retrieve",
                    "--status-fd",
                    "1",
                    "--verify",
                    signature,
                    source,
                ],
                env=env,
            ).decode()
            require(
                not any(
                    f"[GNUPG:] {flag} " in status
                    for flag in (
                        "EXPKEYSIG",
                        "REVKEYSIG",
                        "BADSIG",
                        "ERRSIG",
                        "KEYEXPIRED",
                        "SIGEXPIRED",
                    )
                ),
                "Expired, revoked or invalid Maven signature",
            )
            valid = [
                line.split()
                for line in status.splitlines()
                if line.startswith("[GNUPG:] VALIDSIG ")
            ]
            require(
                len(valid) == 1 and fingerprint in (valid[0][2], valid[0][-1]),
                "Unexpected Maven signer",
            )


def sign_maven(unsigned, destination, version):
    original = zip_files(unsigned)
    targets = payloads(original, version)
    require(
        not any(name.endswith(".asc") for name in original), "Producer bundle should be unsigned"
    )
    with tempfile.TemporaryDirectory(dir=WORK) as temporary:
        folder = pathlib.Path(temporary)
        home = folder / "gnupg"
        home.mkdir(mode=0o700)
        env, fingerprint = gpg_home(home)
        key, password = (
            os.environ.get("ONDEVICE_GUARD_SIGNING_KEY"),
            os.environ.get("ONDEVICE_GUARD_SIGNING_PASSWORD"),
        )
        require(
            key and password,
            "Configure the OpenPGP release key and passphrase in the release environment",
        )
        try:
            command(["gpg", "--batch", "--import"], env=env, data=key.encode())
            stage = folder / "bundle"
            for name in sorted(targets):
                path = stage / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(original[name])
                command(
                    [
                        "gpg",
                        "--batch",
                        "--yes",
                        "--pinentry-mode",
                        "loopback",
                        "--passphrase-fd",
                        "0",
                        "--armor",
                        "--local-user",
                        fingerprint,
                        "--detach-sign",
                        "--output",
                        str(path) + ".asc",
                        path,
                    ],
                    env=env,
                    data=(password + "\n").encode(),
                )
            for path in list(stage.rglob("*")):
                if path.is_file():
                    for algorithm in ("md5", "sha1", "sha256"):
                        path.with_name(path.name + "." + algorithm).write_text(
                            hashlib.new(algorithm, path.read_bytes()).hexdigest()
                        )
            archive_zip(stage, destination)
        finally:
            subprocess.run(
                ["gpgconf", "--homedir", str(home), "--kill", "gpg-agent"],
                env=env,
                capture_output=True,
                timeout=30,
            )
    signed = zip_files(destination)
    require(
        all(signed[name] == original[name] for name in targets),
        "Signing changed tested Maven payloads",
    )
    verify_signatures(signed, version)


def authorities():
    require(gh("").get("private") is False, "Publication requires a public source repository")
    require(
        os.environ.get("MAVEN_NAMESPACE_VERIFIED") == "true"
        and os.environ.get("PUB_PUBLISHER_VERIFIED") == "true",
        "Record verified Maven namespace and pub publisher authority in the release environment",
    )
    require(
        os.environ.get("CRATES_IO_READY") == "true",
        "Configure crates.io trusted publishing or the scoped bootstrap token",
    )
    policy = read(ROOT / "release/policy.json")
    require(
        policy["qualificationProfile"] == "hosted"
        and policy["physicalDeviceQualification"] == "not-performed",
        "Unexpected CD qualification policy",
    )
    publisher = http(
        "https://pub.dev/api/packages/ondevice_guard/publisher", missing=True, limit=100000
    )
    if publisher is not None:
        require(
            json.loads(publisher).get("publisherId") == policy["pubPublisher"],
            "pub.dev publisher does not match the configured owner",
        )
    require(
        gh("private-vulnerability-reporting").get("enabled") is True,
        "Private vulnerability reporting is unavailable or disabled",
    )


def release_marker(handoff):
    return f"<!-- ondeviceguard-cd:{handoff['sourceCommit']}:{handoff['qualificationRunId']} -->"


def validate_release_owner(release, handoff):
    require(
        release.get("target_commitish") == handoff["sourceCommit"]
        and release_marker(handoff) in (release.get("body") or ""),
        "Existing release or draft conflicts with the selected CD candidate",
    )


def stage(folder):
    tag, handoff = tag_context()
    manifest = verify(folder, int(handoff["qualificationRunId"]))
    require(
        manifest["artifacts"] == handoff["inputArtifacts"]
        and manifest["sourceFingerprint"] == handoff["sourceFingerprint"],
        "Qualified inputs differ from the immutable tag anchors",
    )
    authorities()
    WORK.mkdir(parents=True, exist_ok=True)
    lock = gh_optional("git/ref/heads/codex/release-lock")
    finished = release_asset(tag, "publication-complete.json")
    if finished is not None:
        completed = json.loads(finished)
        require(
            completed.get("sourceCommit") == manifest["sourceCommit"]
            and completed.get("qualificationRunId") == int(handoff["qualificationRunId"])
            and completed.get("allChannelsVerified") is True,
            "Completed publication checkpoint mismatch",
        )
    else:
        require(lock is not None, "Release serialization lock is missing")
        lock_value = gh("git/commits/" + lock["object"]["sha"])
        require(
            json.loads(lock_value["message"])["preparationRunId"]
            == str(handoff["preparationRunId"]),
            "A different release owns the lock",
        )
    version = manifest["version"]
    existing = find_release(tag)
    if existing is not None:
        validate_release_owner(existing, handoff)
    if existing is None:
        gh(
            "releases",
            method="POST",
            payload={
                "tag_name": tag,
                "target_commitish": manifest["sourceCommit"],
                "name": "OnDeviceGuard " + tag,
                "draft": True,
                "prerelease": Version.parse(version).beta is not None,
                "body": release_marker(handoff)
                + "\n\nCD status: **incomplete**. Registry promotion and published-consumer verification are pending.\n\n"
                + read(ROOT / "release/candidate.json")["releaseNotes"]
                + "\n\n"
                + "Qualified on GitHub-hosted iOS simulator and Android 16 KB emulator, with sanitizer and scoped host privacy checks. "
                "Physical-device qualification has not been performed.\n\n"
                f"[Qualification run](https://github.com/{REPOSITORY}/actions/runs/{handoff['qualificationRunId']}).",
            },
        )
    central_name = f"OnDeviceGuard-Central-{version}-signed.zip"
    signed = WORK / central_name
    saved = release_asset(tag, central_name)
    unsigned = folder / f"OnDeviceGuard-Central-{version}-unsigned.zip"
    require(
        maven_hashes(zip_files(unsigned), version) == handoff["mavenPayloadSha256"],
        "Maven payloads differ from the immutable tag anchors",
    )
    if saved is None:
        require(
            existing is None or existing["draft"], "A public release is missing its signed artifact"
        )
        sign_maven(unsigned, signed, version)
    else:
        signed.write_bytes(saved)
        signed_files, original = zip_files(signed), zip_files(unsigned)
        require(
            all(signed_files[name] == original[name] for name in payloads(original, version)),
            "Saved signed publication conflicts with tested payloads",
        )
        verify_signatures(signed_files, version)
    public = dict(manifest)
    public.pop(
        "remoteChecks", None
    )  # Preparation observations predate the completed candidate run/tag.
    public.update(
        status="qualified-publication-pending",
        publicationBlockers=["Registry publication and fresh public consumers pending"],
        publicationReady=False,
        privateVulnerabilityReporting=True,
        privateVulnerabilityReportingCheck={"passed": True, "enabled": True},
        published=False,
        qualificationRunId=int(handoff["qualificationRunId"]),
        inputManifestSha256=sha256(folder / "publication-manifest.json"),
        qualificationReceiptSha256={
            name: sha256(folder / f"{name}.json") for name in ("native", "sanitizers", "android")
        },
        physicalDeviceQualification="not-performed",
        pgpCryptographicallyVerified=True,
        signingFingerprint=read(ROOT / "release/policy.json")["signingFingerprint"],
        mavenPayloadSha256=handoff["mavenPayloadSha256"],
        artifacts=[
            artifact_record(signed) if a["name"].endswith("-unsigned.zip") else a
            for a in manifest["artifacts"]
        ],
    )
    saved_manifest = release_asset(tag, MANIFEST)
    if saved_manifest is not None:
        saved_public = json.loads(saved_manifest)
        for key in (
            "version",
            "sourceCommit",
            "sourceFingerprint",
            "qualificationRunId",
            "artifacts",
            "signingFingerprint",
        ):
            require(
                saved_public[key] == public[key],
                "Public candidate manifest conflicts with qualified artifacts",
            )
        # Refreshing expired CI evidence never replaces the original public checkpoint.
        public = saved_public
    for record in public["artifacts"]:
        upload_once(tag, signed if record["name"] == central_name else folder / record["name"])
    checkpoint(tag, MANIFEST, public)
    for name in ("native", "sanitizers", "android"):
        if saved_manifest is None:
            upload_once(tag, folder / f"{name}.json")
        else:
            saved_receipt = release_asset(tag, f"{name}.json", required=True)
            require(
                hashlib.sha256(saved_receipt).hexdigest()
                == public["qualificationReceiptSha256"][name],
                "Original public qualification receipt changed",
            )
    checksums = WORK / "SHA256SUMS"
    checksums.write_text("".join(f"{a['sha256']}  {a['name']}\n" for a in public["artifacts"]))
    upload_once(tag, checksums)
    release = find_release(tag)
    require(release is not None, "Staged release disappeared")
    if release["draft"]:
        gh(
            f"releases/{release['id']}",
            method="PATCH",
            payload={
                "draft": False,
                "make_latest": "false" if Version.parse(version).beta else "true",
            },
        )
    binary = next(a for a in public["artifacts"] if a["name"].startswith("OnDeviceGuardFFI-"))
    remote = verify_remote(
        version,
        manifest["sourceCommit"],
        binary,
        fetch=lambda path: gh(path),
        ci_run_id=handoff["qualificationRunId"],
    )
    require(
        all(v.get("passed") is True for v in remote.values()) and len(remote) == 4,
        "Public source/Swift asset verification failed",
    )
    write_json(WORK / MANIFEST, public)
    print(
        "Published source tag and checksum-pinned SDK assets verified; registry promotion remains pending."
    )


def validate_public_manifest(value, handoff):
    require(
        value.get("version") == handoff["version"]
        and value.get("sourceCommit") == handoff["sourceCommit"]
        and value.get("sourceFingerprint") == handoff["sourceFingerprint"]
        and value.get("qualificationRunId") == handoff["qualificationRunId"],
        "Published candidate identity mismatch",
    )
    records = value.get("artifacts", [])
    expected = [
        a for a in handoff["inputArtifacts"] if not a["name"].startswith("OnDeviceGuard-Central-")
    ]
    observed = [a for a in records if not a["name"].startswith("OnDeviceGuard-Central-")]
    central = [a["name"] for a in records if a["name"].startswith("OnDeviceGuard-Central-")]
    require(
        len(records) == 5
        and len(expected) == 4
        and observed == expected
        and central == [f"OnDeviceGuard-Central-{handoff['version']}-signed.zip"],
        "Public artifacts differ from the immutable tag anchors",
    )
    require(
        value.get("mavenPayloadSha256") == handoff["mavenPayloadSha256"],
        "Public Maven payload hashes differ from the immutable tag anchors",
    )


def published():
    tag, handoff = tag_context()
    WORK.mkdir(parents=True, exist_ok=True)
    value = json.loads(release_asset(tag, MANIFEST, required=True))
    validate_public_manifest(value, handoff)
    require(
        value["sourceCommit"] == handoff["sourceCommit"]
        and value["qualificationRunId"] == handoff["qualificationRunId"],
        "Published candidate identity mismatch",
    )
    require(
        value["pgpCryptographicallyVerified"] is True and value["qualificationProfile"] == "hosted",
        "Unqualified publication",
    )
    return tag, value


def maven_files(tag, manifest):
    name = f"OnDeviceGuard-Central-{manifest['version']}-signed.zip"
    data = release_asset(tag, name, required=True)
    record = next(a for a in manifest["artifacts"] if a["name"] == name)
    require(hashlib.sha256(data).hexdigest() == record["sha256"], "Saved Maven bundle changed")
    path = WORK / name
    path.write_bytes(data)
    files = zip_files(path)
    verify_signatures(files, manifest["version"])
    require(
        maven_hashes(files, manifest["version"]) == manifest["mavenPayloadSha256"],
        "Signed Maven payloads differ from the immutable tag anchors",
    )
    return files, path


def maven_available(files, version):
    complete = True
    for name in sorted(payloads(files, version)):
        for suffix in ("", ".asc"):
            data = http(MAVEN + name + suffix, missing=True)
            if data is None:
                complete = False
            else:
                require(
                    data == files[name + suffix], "Maven Central version conflicts with candidate"
                )
    return complete


def central_request(path, *, data=b"", content_type="application/json"):
    username, password = (
        os.environ.get("MAVEN_CENTRAL_USERNAME"),
        os.environ.get("MAVEN_CENTRAL_PASSWORD"),
    )
    require(username and password, "Configure Central Portal user-token credentials")
    token = base64.b64encode(f"{username}:{password}".encode()).decode()
    result = http(
        CENTRAL + path,
        method="POST",
        data=data,
        headers={"Authorization": "Bearer " + token, "Content-Type": content_type},
        limit=2_000_000,
    )
    return result


def central():
    tag, manifest = published()
    version = manifest["version"]
    files, bundle = maven_files(tag, manifest)
    if maven_available(files, version):
        print("Matching Maven Central artifacts and signatures already published.")
        return
    name = f"OnDeviceGuard {version} {sha256(bundle)}"
    prior = release_asset(tag, "central-deployment.json")
    if prior:
        saved = json.loads(prior)
        require(
            saved["bundleSha256"] == sha256(bundle) and saved["deploymentName"] == name,
            "Central checkpoint mismatch",
        )
        deployment = saved["deploymentId"]
    else:
        intent = release_asset(tag, "central-upload-intent.json")
        recovery = os.environ.get("CENTRAL_RECOVERY_DEPLOYMENT_ID")
        if intent:
            require(
                json.loads(intent)["bundleSha256"] == sha256(bundle),
                "Central upload intent mismatch",
            )
            require(
                recovery,
                "Central upload outcome is ambiguous; set CENTRAL_RECOVERY_DEPLOYMENT_ID to the matching Portal deployment and rerun",
            )
            deployment = recovery
        else:
            checkpoint(
                tag,
                "central-upload-intent.json",
                {"bundleSha256": sha256(bundle), "deploymentName": name},
            )
            boundary = "OnDeviceGuardCentralBundle"
            data = (
                (
                    f'--{boundary}\r\nContent-Disposition: form-data; name="bundle"; filename="bundle.zip"\r\n'
                    "Content-Type: application/zip\r\n\r\n"
                ).encode()
                + bundle.read_bytes()
                + f"\r\n--{boundary}--\r\n".encode()
            )
            deployment = (
                central_request(
                    "/upload?"
                    + urllib.parse.urlencode({"name": name, "publishingType": "USER_MANAGED"}),
                    data=data,
                    content_type="multipart/form-data; boundary=" + boundary,
                )
                .decode()
                .strip()
            )
        require(
            1 <= len(deployment) <= 100 and all(c.isalnum() or c == "-" for c in deployment),
            "Invalid Central deployment identity",
        )
        status = json.loads(
            central_request("/status?" + urllib.parse.urlencode({"id": deployment}))
        )
        require(
            status.get("deploymentName") == name, "Central recovery/deployment identity mismatch"
        )
        checkpoint(
            tag,
            "central-deployment.json",
            {"deploymentId": deployment, "bundleSha256": sha256(bundle), "deploymentName": name},
        )
    deadline, requested = time.monotonic() + 45 * 60, False
    while time.monotonic() < deadline:
        status = json.loads(
            central_request("/status?" + urllib.parse.urlencode({"id": deployment}))
        )
        require(status.get("deploymentName") == name, "Central deployment changed")
        state = status["deploymentState"]
        require(
            state in {"PENDING", "VALIDATING", "VALIDATED", "PUBLISHING", "PUBLISHED"},
            "Central deployment validation failed",
        )
        if state == "VALIDATED" and not requested:
            central_request("/deployment/" + deployment)
            requested = True
        if state == "PUBLISHED" and maven_available(files, version):
            print("Maven Central publication and payloads verified.")
            return
        time.sleep(15)
    raise ValueError("Central publication is still pending; rerun the same tag workflow to resume")


def crate_available(manifest):
    version = manifest["version"]
    data = http(
        f"https://crates.io/api/v1/crates/ondevice-guard-core/{version}",
        missing=True,
        limit=2_000_000,
    )
    if data is None:
        return False
    record = next(a for a in manifest["artifacts"] if a["name"].endswith(".crate"))
    remote = http(f"https://crates.io/api/v1/crates/ondevice-guard-core/{version}/download")
    require(
        hashlib.sha256(remote).hexdigest() == record["sha256"],
        "crates.io version conflicts with qualified crate",
    )
    return True


def rust():
    _, manifest = published()
    if crate_available(manifest):
        print("Matching Rust core crate already published.")
        return
    require(
        os.environ.get("CARGO_REGISTRY_TOKEN"),
        "Configure crates.io OIDC or the scoped bootstrap token",
    )
    build_env = {
        k: v
        for k, v in os.environ.items()
        if k
        not in {
            "CARGO_REGISTRY_TOKEN",
            "GH_TOKEN",
            "GITHUB_TOKEN",
            "ACTIONS_ID_TOKEN_REQUEST_TOKEN",
            "ACTIONS_ID_TOKEN_REQUEST_URL",
            "ACTIONS_RUNTIME_TOKEN",
        }
    }
    command(
        [ROOT / "tools/cargo.sh", "package", "--locked", "-p", "ondevice-guard-core"],
        env=build_env,
        timeout=900,
    )
    record = next(a for a in manifest["artifacts"] if a["name"].endswith(".crate"))
    require(
        sha256(ROOT / "target/package" / record["name"]) == record["sha256"],
        "Repacked Rust crate differs from qualified artifact",
    )
    command(
        [
            ROOT / "tools/cargo.sh",
            "publish",
            "--locked",
            "--no-verify",
            "-p",
            "ondevice-guard-core",
        ],
        timeout=600,
    )
    deadline = time.monotonic() + 300
    while time.monotonic() < deadline:
        if crate_available(manifest):
            return
        time.sleep(10)
    raise ValueError("Published crate is not yet observable; rerun the same tag workflow")


def pub_expected(tag, manifest):
    name = f"ondevice_guard-{manifest['version']}-pub-inputs.zip"
    data = release_asset(tag, name, required=True)
    record = next(a for a in manifest["artifacts"] if a["name"] == name)
    require(hashlib.sha256(data).hexdigest() == record["sha256"], "Saved Flutter inputs changed")
    archive = WORK / name
    archive.write_bytes(data)
    return archive, {
        k: hashlib.sha256(v).hexdigest() for k, v in zip_files(archive).items() if k != ".pubignore"
    }


def pub_available(manifest, expected):
    metadata = http(
        f"https://pub.dev/api/packages/ondevice_guard/versions/{manifest['version']}",
        missing=True,
        limit=2_000_000,
    )
    if metadata is None:
        return False
    value = json.loads(metadata)
    url = urllib.parse.urlsplit(value["archive_url"])
    require(url.scheme == "https" and url.hostname == "pub.dev", "Unexpected pub archive location")
    hashes = tar_hashes(http(value["archive_url"]))
    hashes.pop(".pubignore", None)
    require(hashes == expected, "pub.dev version conflicts with qualified package contents")
    return True


def pub():
    tag, manifest = published()
    archive, expected = pub_expected(tag, manifest)
    if pub_available(manifest, expected):
        print("Matching Flutter package already published.")
        return
    package = http("https://pub.dev/api/packages/ondevice_guard", missing=True, limit=2_000_000)
    require(
        package is not None,
        "pub.dev requires a one-time first publication: download the verified pub-inputs ZIP, publish it with Flutter, assign dhruv.dev, enable v{{version}} OIDC for environment release, then rerun this tag workflow",
    )
    owner = json.loads(http("https://pub.dev/api/packages/ondevice_guard/publisher", limit=100000))
    require(owner.get("publisherId") == "dhruv.dev", "Unexpected Flutter publisher")
    # Ancestor Git ignore rules can hide every file even when .pubignore is present.
    with tempfile.TemporaryDirectory(prefix="ondeviceguard-pub-") as temporary:
        stage = pathlib.Path(temporary) / "package"
        extract_zip(archive, stage)
        command(["flutter", "pub", "get"], cwd=stage, timeout=600)
        command(["flutter", "pub", "publish", "--dry-run"], cwd=stage, timeout=600)
        command(["flutter", "pub", "publish", "--force"], cwd=stage, timeout=600)
    deadline = time.monotonic() + 300
    while time.monotonic() < deadline:
        if pub_available(manifest, expected):
            return
        time.sleep(10)
    raise ValueError("Flutter publication is not yet observable; rerun this tag workflow")


def complete():
    tag, manifest = published()
    files, _ = maven_files(tag, manifest)
    _, expected = pub_expected(tag, manifest)
    require(
        maven_available(files, manifest["version"])
        and crate_available(manifest)
        and pub_available(manifest, expected),
        "Some registry publications are incomplete",
    )
    binary = next(a for a in manifest["artifacts"] if a["name"].startswith("OnDeviceGuardFFI-"))
    remote = verify_remote(
        manifest["version"],
        manifest["sourceCommit"],
        binary,
        fetch=lambda path: gh(path),
        ci_run_id=manifest["qualificationRunId"],
    )
    require(
        len(remote) == 4 and all(v.get("passed") is True for v in remote.values()),
        "Published source or Swift binary verification failed",
    )
    run_id = os.environ["GITHUB_RUN_ID"]
    jobs = gh(f"actions/runs/{int(run_id)}/jobs?per_page=100")["jobs"]
    passed = {j["name"] for j in jobs if j["conclusion"] == "success"}
    require(
        {"publish", "verify-consumers", "verify-android-consumer"} <= passed,
        "Published consumers have not passed",
    )
    release = gh("releases/tags/" + tag)
    body = release["body"].replace(
        "CD status: **incomplete**. Registry promotion and published-consumer verification are pending.",
        "CD status: **complete**. GitHub/SwiftPM, Maven Central, crates.io and pub.dev are published and clean consumers passed.",
    )
    previous = release_asset(tag, "publication-complete.json")
    if previous is None:
        checkpoint(
            tag,
            "publication-complete.json",
            {
                "sourceCommit": manifest["sourceCommit"],
                "version": manifest["version"],
                "qualificationRunId": manifest["qualificationRunId"],
                "publicationRunId": run_id,
                "allChannelsVerified": True,
                "publishedConsumersPassed": True,
                "physicalDeviceQualification": "not-performed",
            },
        )
    else:
        saved = json.loads(previous)
        require(
            saved.get("sourceCommit") == manifest["sourceCommit"]
            and saved.get("allChannelsVerified") is True,
            "Existing completion checkpoint conflicts with candidate",
        )
    gh(f"releases/{release['id']}", method="PATCH", payload={"body": body})
    _, handoff = tag_context()
    lock = gh_optional("git/ref/heads/codex/release-lock")
    if lock:
        owner = json.loads(gh("git/commits/" + lock["object"]["sha"])["message"])[
            "preparationRunId"
        ]
        if owner == str(handoff["preparationRunId"]):
            release_lock(owner, release=True)


def complete_bootstrap(source):
    # This is verification/completion only, never an alternate registry-publishing path.
    from recover_flutter_bootstrap import (
        check_completion,
        context,
        proof,
        recovery_run,
    )

    run = recovery_run()
    tag, manifest, policy, _ = context(source.resolve())
    result = read(ROOT / "artifacts/bootstrap-recovery.json")
    android = read(ROOT / "artifacts/bootstrap-android.json")
    jobs = gh(f"actions/runs/{run['id']}/attempts/{run['run_attempt']}/jobs?per_page=100")["jobs"]
    check_completion(result, android, manifest, policy, run, jobs)
    consumer = read(ROOT / "artifacts/consumer/consumer.json")
    require(
        consumer["sourceCommit"] == policy["sourceCommit"]
        and consumer["publicationRunId"] == str(run["id"])
        and consumer["publicationRunAttempt"] == str(run["run_attempt"])
        and consumer["apkSha256"]
        == android["runtime"]["apkSha256"]
        == sha256(ROOT / "artifacts/consumer/app-release.apk"),
        "Recovery Android did not test this run's published-consumer APK",
    )
    binary = next(a for a in manifest["artifacts"] if a["name"].startswith("OnDeviceGuardFFI-"))
    remote = verify_remote(
        policy["version"],
        policy["sourceCommit"],
        binary,
        fetch=lambda path: gh(path),
        ci_run_id=policy["qualificationRunId"],
    )
    require(
        len(remote) == 4 and all(value.get("passed") is True for value in remote.values()),
        "Published immutable source or Swift checksum verification failed",
    )
    previous = release_asset(tag, "publication-complete.json")
    if previous is None:
        name = f"flutter-bootstrap-recovery-{run['id']}-{run['run_attempt']}.json"
        # Stable bytes within an attempt; timestamps come only from the tested receipt.
        recovered = proof(manifest, policy, run) | {
            "generatedByPinnedFlutter": True,
            "publishedSwiftRustFlutterConsumersPassed": True,
            "androidRuntime": android["runtime"],
        }
        checkpoint(tag, name, recovered)
        completed = {
            "sourceCommit": policy["sourceCommit"],
            "version": policy["version"],
            "qualificationRunId": policy["qualificationRunId"],
            "publicationRunId": policy["originalPublicationRunId"],
            "recoveryRunId": run["id"],
            "recoveryRunAttempt": run["run_attempt"],
            "flutterBootstrapRecoveryAsset": name,
            "allChannelsVerified": True,
            "publishedConsumersPassed": True,
            "physicalDeviceQualification": "not-performed",
        }
        checkpoint(tag, "publication-complete.json", completed)
    else:
        completed = json.loads(previous)
        require(
            completed.get("sourceCommit") == policy["sourceCommit"]
            and completed.get("version") == policy["version"]
            and completed.get("qualificationRunId") == policy["qualificationRunId"]
            and completed.get("allChannelsVerified") is True
            and completed.get("publishedConsumersPassed") is True,
            "Existing recovery completion conflicts with this SDK",
        )
        saved = json.loads(
            release_asset(tag, completed["flutterBootstrapRecoveryAsset"], required=True)
        )
        saved_run = gh(f"actions/runs/{int(saved['recoveryRunId'])}")
        require(
            saved_run.get("path") == ".github/workflows/recover-flutter-bootstrap.yml"
            and saved_run.get("event") == "workflow_dispatch"
            and saved_run.get("head_branch") == "main"
            and saved_run.get("head_sha") == saved["verifierCommit"],
            "Existing recovery checkpoint has an unexpected verifier",
        )
        saved_run["run_attempt"] = saved["recoveryRunAttempt"]
        saved_jobs = gh(
            f"actions/runs/{saved_run['id']}/attempts/{saved_run['run_attempt']}/jobs?per_page=100"
        )["jobs"]
        check_completion(
            saved,
            {
                key: saved[key]
                for key in (
                    "recoveryRunId",
                    "recoveryRunAttempt",
                    "verifierCommit",
                    "recoveryPolicySha256",
                )
            }
            | {"runtime": saved["androidRuntime"]},
            manifest,
            policy,
            saved_run,
            saved_jobs,
        )
    release = gh("releases/tags/" + tag)
    pending = "CD status: **incomplete**. Registry promotion and published-consumer verification are pending."
    complete_line = "CD status: **complete**. GitHub/SwiftPM, Maven Central, crates.io and pub.dev are published and clean consumers passed."
    require(
        pending in release["body"] or complete_line in release["body"],
        "Unexpected release status text",
    )
    body = release["body"].replace(pending, complete_line)
    marker = "<!-- flutter-bootstrap-recovery -->"
    if marker not in body:
        body += (
            f"\n\n{marker}\nFlutter bootstrap verification: all 807 qualified files are unchanged. "
            "Flutter 3.44.6 generated three additional example plugin registrants; their exact hashes "
            "were reviewed and reproduced with the pinned toolchain. "
            f"[Hosted recovery and fresh consumers](https://github.com/{REPOSITORY}/actions/runs/{completed['recoveryRunId']}) "
            f"passed. See `{completed['flutterBootstrapRecoveryAsset']}` for the public evidence. "
            "The original tag-push run retains the bootstrap failure history. No SDK tag or asset was replaced.\n"
        )
    gh(f"releases/{release['id']}", method="PATCH", payload={"body": body})
    lock = gh_optional("git/ref/heads/codex/release-lock")
    if lock:
        owner = json.loads(gh("git/commits/" + lock["object"]["sha"])["message"])[
            "preparationRunId"
        ]
        if owner == str(policy["preparationRunId"]):
            release_lock(owner, release=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "action",
        choices=["identify", "stage", "central", "rust", "pub", "complete", "complete-bootstrap"],
    )
    parser.add_argument("--folder", type=pathlib.Path, default=ROOT / "artifacts/candidate")
    parser.add_argument("--source", type=pathlib.Path)
    args = parser.parse_args()
    try:
        if args.action == "identify":
            identify()
        elif args.action == "stage":
            stage(args.folder)
        elif args.action == "complete-bootstrap":
            require(args.source is not None, "Provide the frozen SDK source checkout")
            complete_bootstrap(args.source)
        else:
            {"central": central, "rust": rust, "pub": pub, "complete": complete}[args.action]()
    except (ValueError, OSError, KeyError, TypeError, subprocess.SubprocessError) as error:
        # Only authored validation messages, never registry bodies, native exceptions or secrets.
        print(
            str(error)
            if isinstance(error, ValueError)
            else "Publication failed: " + type(error).__name__
        )
        raise SystemExit(1) from None
