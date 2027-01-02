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
import shutil
import subprocess
import tempfile
import time
import urllib.parse
import uuid

from cd_candidate import read, verify
from cd_common import (
    LOCK_BRANCH,
    REPOSITORY,
    artifact_record,
    command,
    delete_lock,
    extract_zip,
    find_release,
    gh,
    http,
    maven_hashes,
    output,
    read_lock,
    step_summary,
    tar_hashes,
    update_lock,
    write_json,
    zip_files,
)
from cd_common import (
    maven_payloads as payloads,
)
from release_common import ROOT, archive_zip, sha256
from release_remote import verify_remote
from release_validation import require
from release_version import Version, changelog_notes, current

CENTRAL = "https://central.sonatype.com/api/v1/publisher"
MAVEN = "https://repo.maven.apache.org/maven2/"
WORK = ROOT / "artifacts/publish"
MANIFEST = "cd-manifest.json"
REQUIRED_PUBLISH_JOBS = {
    "stage-github",
    "publish-maven",
    "publish-crates",
    "publish-pub",
    "verify-apple-consumers",
    "verify-rust-and-android-build",
    "verify-android-emulator",
}
CREDENTIAL_ENV_VARS = {
    "ONDEVICE_GUARD_SIGNING_KEY",
    "ONDEVICE_GUARD_SIGNING_PASSWORD",
    "MAVEN_CENTRAL_USERNAME",
    "MAVEN_CENTRAL_PASSWORD",
    "CARGO_REGISTRY_TOKEN",
    "GH_TOKEN",
    "GITHUB_TOKEN",
    "ACTIONS_ID_TOKEN_REQUEST_TOKEN",
    "ACTIONS_ID_TOKEN_REQUEST_URL",
    "ACTIONS_RUNTIME_TOKEN",
}


def stripped_env(*, keep=()):
    blocked = CREDENTIAL_ENV_VARS - set(keep)
    return {k: v for k, v in os.environ.items() if k not in blocked}


# One incomplete release needs a corrected consumer runner. Its annotated
# tag pins the original qualification and every artifact, including Maven.
RECOVERY_TAG = "f27ba7a8ea62916ae79eb1d1f2a64c9dad72f64f"
RECOVERY_COMMIT = "c02896f817e5eefb715dbe25e00f23c980be4466"


def check_recovery(tag, tag_sha):
    require(
        tag == "v0.2.0"
        and tag_sha == RECOVERY_TAG
        and os.environ.get("GITHUB_EVENT_NAME") == "workflow_dispatch"
        and os.environ.get("GITHUB_REF") == "refs/heads/main"
        and os.environ.get("GITHUB_WORKFLOW_REF")
        == f"{REPOSITORY}/.github/workflows/publish.yml@refs/heads/main",
        "Recovery requires the original v0.2.0 tag and trusted main workflow",
    )
    check_incomplete_release()


def check_incomplete_release():
    run = gh("actions/runs/53224612454")
    require(
        run.get("path") == ".github/workflows/publish.yml"
        and run.get("repository", {}).get("full_name") == REPOSITORY
        and run.get("head_branch") == "v0.2.0"
        and run.get("head_sha") == RECOVERY_COMMIT
        and run.get("event") == "push"
        and run.get("conclusion") == "failure",
        "Original tag publication has not failed",
    )
    _, lock = read_lock()
    require(
        lock
        and lock.get("dryRun") is False
        and lock.get("candidateCommit") == RECOVERY_COMMIT
        and lock.get("preparationRunId") == "53219234889"
        and lock.get("version") == "0.2.0",
        "Missing original live lock for recovery",
    )


def tag_context():
    version = current()
    Version.parse(version)
    tag = "v" + version
    ref = gh("git/ref/tags/" + tag)
    require(ref["object"]["type"] == "tag", "Release tag has no CD handoff")
    if os.environ.get("GITHUB_EVENT_NAME") == "workflow_dispatch":
        check_recovery(tag, ref["object"]["sha"])
    else:
        require(
            os.environ.get("GITHUB_EVENT_NAME") == "push"
            and os.environ.get("GITHUB_REF") == "refs/tags/" + tag,
            "Publication requires a matching tag-push run",
        )
    tagged = gh("git/tags/" + ref["object"]["sha"])
    handoff = json.loads(tagged["message"])
    schema = handoff.get("schemaVersion")
    require(schema in {2, 3}, "Unsupported CD tag handoff")
    commit = command(["git", "rev-parse", "HEAD"]).decode().strip()
    require(
        tagged["object"]["type"] == "commit"
        and tagged["object"]["sha"] == commit
        and handoff["sourceCommit"] == commit
        and handoff["version"] == version,
        "Tag candidate mismatch",
    )
    if schema == 3:
        base_commit = handoff.get("baseCommit")
        require(isinstance(base_commit, str) and bool(base_commit), "Missing handoff baseCommit")
        parent = command(["git", "rev-parse", "HEAD^"]).decode().strip()
        require(parent == base_commit, "Tag parent commit differs from handoff baseCommit")
    else:
        state = read(ROOT / "release/candidate.json")
        require(
            state["dryRun"] is False
            and str(state["preparationRunId"]) == str(handoff["preparationRunId"]),
            "Tag was not selected for publication",
        )
        base_commit = state["baseCommit"]
    preparation = gh(f"actions/runs/{int(handoff['preparationRunId'])}")
    require(
        preparation.get("path") == ".github/workflows/release.yml"
        and preparation.get("event") == "workflow_dispatch"
        and preparation.get("head_branch") == "main"
        and preparation.get("head_sha") == base_commit,
        "Unexpected release launcher identity",
    )
    return tag, handoff


def identify():
    tag, handoff = tag_context()
    output("run_id", int(handoff["qualificationRunId"]))
    output("tag", tag)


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
    return stripped_env() | {"GNUPGHOME": str(home)}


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
    publisher = http("https://pub.dev/api/packages/ondevice_guard/publisher", limit=100000)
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
        and (release.get("body") or "").startswith(release_marker(handoff)),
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
    _, lock = read_lock(LOCK_BRANCH)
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
        require(
            lock.get("preparationRunId") == str(handoff["preparationRunId"]),
            "A different release owns the lock",
        )
    version = manifest["version"]
    existing = find_release(tag)
    if os.environ.get("GITHUB_EVENT_NAME") == "workflow_dispatch":
        require(existing and not existing["draft"], "Recovery requires an existing public release")
        saved_public = json.loads(release_asset(tag, MANIFEST, required=True))
        validate_public_manifest(saved_public, handoff)
    if existing is not None:
        validate_release_owner(existing, handoff)
    if existing is None:
        notes = changelog_notes(version)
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
                + notes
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
    public.pop("remoteChecks", None)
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
        value["pgpCryptographicallyVerified"] is True and value["qualificationProfile"] == "hosted",
        "Unqualified publication",
    )
    return tag, value, handoff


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
    return http(
        CENTRAL + path,
        method="POST",
        data=data,
        headers={"Authorization": "Bearer " + token, "Content-Type": content_type},
        limit=2_000_000,
    )


def central():
    tag, manifest, handoff = published()
    version = manifest["version"]
    files, bundle = maven_files(tag, manifest)
    if maven_available(files, version):
        print("Matching Maven Central artifacts and signatures already published.")
        return
    bundle_sha = sha256(bundle)
    name = f"OnDeviceGuard {version} {bundle_sha}"
    owner = str(handoff["preparationRunId"])
    _, lock = read_lock(LOCK_BRANCH)
    require(
        lock is not None and lock.get("preparationRunId") == owner,
        "Active release lock is required to checkpoint Maven Central publication",
    )
    prior = lock.get("centralDeployment")
    if prior:
        require(
            prior.get("bundleSha256") == bundle_sha and prior.get("deploymentName") == name,
            "Central checkpoint mismatch",
        )
        deployment = prior["deploymentId"]
    else:
        require(
            os.environ.get("GITHUB_EVENT_NAME") != "workflow_dispatch",
            "Recovery cannot create a new Central deployment",
        )
        intent = lock.get("centralIntent")
        recovery = os.environ.get("CENTRAL_RECOVERY_DEPLOYMENT_ID")
        if intent:
            require(
                intent.get("bundleSha256") == bundle_sha,
                "Central upload intent mismatch",
            )
            require(
                recovery,
                "Central upload outcome is ambiguous; set CENTRAL_RECOVERY_DEPLOYMENT_ID to the matching Portal deployment and rerun",
            )
            deployment = recovery
        else:
            update_lock(
                owner,
                {"centralIntent": {"bundleSha256": bundle_sha, "deploymentName": name}},
                branch=LOCK_BRANCH,
            )
            boundary = "OnDeviceGuardCentralBundle-" + uuid.uuid4().hex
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
        update_lock(
            owner,
            {
                "centralDeployment": {
                    "deploymentId": deployment,
                    "bundleSha256": bundle_sha,
                    "deploymentName": name,
                }
            },
            branch=LOCK_BRANCH,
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
    raise ValueError("Central publication is still pending; rerun failed jobs to resume")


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
    _, manifest, _ = published()
    if crate_available(manifest):
        print("Matching Rust core crate already published.")
        return
    require(
        os.environ.get("CARGO_REGISTRY_TOKEN"),
        "Configure crates.io OIDC or the scoped bootstrap token",
    )
    # --no-verify avoids compiling Rust code/build scripts on the publishing runner while
    # producing the exact byte-identical .crate verified against the qualified SHA-256 below.
    command(
        [
            ROOT / "tools/cargo.sh",
            "package",
            "--locked",
            "--no-verify",
            "-p",
            "ondevice-guard-core",
        ],
        env=stripped_env(),
        timeout=300,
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
        env=stripped_env(keep=("CARGO_REGISTRY_TOKEN",)),
        timeout=600,
    )
    deadline = time.monotonic() + 300
    while time.monotonic() < deadline:
        if crate_available(manifest):
            return
        time.sleep(10)
    raise ValueError("Published crate is not yet observable; rerun failed jobs to resume")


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


def resume_flutter_020(folder):
    """Explicit, local publisher login for the already signed, incomplete 0.2.0 only."""
    require(
        not os.environ.get("CI")
        and not os.environ.get("GITHUB_ACTIONS")
        and not os.environ.get("GITHUB_EVENT_NAME")
        and not os.environ.get("PUB_HOSTED_URL"),
        "Local pub.dev recovery requires a publisher workstation",
    )
    check_incomplete_release()
    tag = "v0.2.0"
    ref = gh("git/ref/tags/" + tag)["object"]
    require(
        ref.get("type") == "tag" and ref["sha"] == RECOVERY_TAG, "Unexpected Flutter release tag"
    )
    tagged = gh("git/tags/" + RECOVERY_TAG)
    handoff = json.loads(tagged["message"])
    require(
        tagged["object"]["sha"] == handoff["sourceCommit"] == RECOVERY_COMMIT
        and handoff["version"] == "0.2.0",
        "Wrong Flutter release",
    )
    qualified = verify(folder, int(handoff["qualificationRunId"]))
    require(
        qualified["sourceCommit"] == RECOVERY_COMMIT
        and qualified["artifacts"] == handoff["inputArtifacts"],
        "Local qualification does not match the original handoff",
    )
    release = find_release(tag)
    require(release and not release["draft"], "Missing public release")
    validate_release_owner(release, handoff)
    WORK.mkdir(parents=True, exist_ok=True)
    manifest = json.loads(release_asset(tag, MANIFEST, required=True))
    validate_public_manifest(manifest, handoff)
    require(
        manifest["pgpCryptographicallyVerified"] is True
        and manifest["qualificationProfile"] == "hosted",
        "Unverified release",
    )
    publish_flutter_archive(tag, manifest)


def pub():
    tag, manifest, _ = published()
    publish_flutter_archive(tag, manifest)


def publish_flutter_archive(tag, manifest):
    archive, expected = pub_expected(tag, manifest)
    if pub_available(manifest, expected):
        print("Matching Flutter package already published.")
        return
    require(
        os.environ.get("GITHUB_EVENT_NAME") != "workflow_dispatch",
        "Recovery verifies existing pub.dev contents only. Publishing requires tag OIDC.",
    )
    owner = json.loads(http("https://pub.dev/api/packages/ondevice_guard/publisher", limit=100000))
    require(owner.get("publisherId") == "dhruv.dev", "Unexpected Flutter publisher")
    # Ancestor Git ignore rules can hide every file even when .pubignore is present.
    # Copy the committed pubspec.lock (excluded by .pubignore) so resolution stays locked and
    # run pub get / --dry-run with all credentials stripped from the environment.
    with tempfile.TemporaryDirectory(prefix="ondeviceguard-pub-") as temporary:
        stage = pathlib.Path(temporary) / "package"
        extract_zip(archive, stage)
        for rel in ("pubspec.lock", "example/pubspec.lock"):
            lockfile = ROOT / "packages/ondevice_guard" / rel
            target = stage / rel
            if lockfile.is_file() and target.parent.is_dir():
                shutil.copyfile(lockfile, target)
        clean_env = stripped_env()
        command(
            ["flutter", "pub", "get", "--enforce-lockfile"],
            cwd=stage,
            env=clean_env,
            timeout=600,
        )
        command(["flutter", "pub", "publish", "--dry-run"], cwd=stage, env=clean_env, timeout=600)
        oidc_env = stripped_env(
            keep=("ACTIONS_ID_TOKEN_REQUEST_TOKEN", "ACTIONS_ID_TOKEN_REQUEST_URL")
        )
        command(["flutter", "pub", "publish", "--force"], cwd=stage, env=oidc_env, timeout=600)
    deadline = time.monotonic() + 300
    while time.monotonic() < deadline:
        if pub_available(manifest, expected):
            return
        time.sleep(10)
    raise ValueError("Flutter publication is not yet observable; rerun failed jobs to resume")


def enable_sync_pr_automerge(version, lock):
    """Un-draft and queue the metadata-sync PR for native GitHub Auto-Merge after full verification."""
    pr_number = lock.get("syncPrNumber") if lock else None
    if not pr_number:
        branch = (lock or {}).get("branch") or f"release/{version}"
        pulls = gh("pulls?state=open&head=" + urllib.parse.quote("dhruv1110:" + branch, safe=""))
        pr_number = pulls[0]["number"] if pulls else None
    if not pr_number:
        return "No open metadata-sync PR found."
    try:
        command(["gh", "pr", "ready", str(pr_number), "--repo", REPOSITORY], timeout=60)
    except ValueError:
        pass  # Already marked ready on a prior retry.
    try:
        command(
            [
                "gh",
                "pr",
                "merge",
                str(pr_number),
                "--repo",
                REPOSITORY,
                "--auto",
                "--merge",
                "--delete-branch",
            ],
            timeout=60,
        )
        return f"Metadata-sync PR #{pr_number} marked ready and queued for Auto-Merge."
    except ValueError:
        return f"Metadata-sync PR #{pr_number} marked ready; enable GitHub Auto-Merge or merge manually."


def complete():
    tag, manifest, handoff = published()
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
    run_attempt = int(os.environ.get("GITHUB_RUN_ATTEMPT", "1"))
    jobs = gh(f"actions/runs/{int(run_id)}/attempts/{run_attempt}/jobs?per_page=100")["jobs"]
    passed = {j["name"] for j in jobs if j["conclusion"] == "success"}
    require(
        REQUIRED_PUBLISH_JOBS <= passed,
        "Published channels or consumers have not passed on this attempt",
    )
    release = gh("releases/tags/" + tag)
    pending = "CD status: **incomplete**. Registry promotion and published-consumer verification are pending."
    complete_line = "CD status: **complete**. GitHub/SwiftPM, Maven Central, crates.io and pub.dev are published and clean consumers passed."
    require(
        pending in release["body"] or complete_line in release["body"],
        "Unexpected release status text",
    )
    body = release["body"].replace(pending, complete_line, 1)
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
                "publicationRunAttempt": run_attempt,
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
    _, lock = read_lock(LOCK_BRANCH)
    sync_status = enable_sync_pr_automerge(manifest["version"], lock)
    if lock and lock.get("preparationRunId") == str(handoff["preparationRunId"]):
        delete_lock(str(handoff["preparationRunId"]), branch=LOCK_BRANCH)
    step_summary(
        f"### Publication Complete: `{tag}`\n"
        f"- **Channels Verified:** GitHub/SwiftPM, Maven Central, crates.io, pub.dev\n"
        f"- **Sync PR:** {sync_status}\n"
        f"- **Release Lock:** Released"
    )
    print("All four channels and consumers verified; release marked complete.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "action",
        choices=["identify", "stage", "central", "rust", "pub", "complete", "resume-flutter-020"],
    )
    parser.add_argument("--folder", type=pathlib.Path, default=ROOT / "artifacts/candidate")
    args = parser.parse_args()
    try:
        if args.action == "identify":
            identify()
        elif args.action == "stage":
            stage(args.folder)
        elif args.action == "resume-flutter-020":
            resume_flutter_020(args.folder)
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
