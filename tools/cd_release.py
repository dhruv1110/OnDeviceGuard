#!/usr/bin/env python3
"""GitHub-only CD orchestration. Mutations are explicit subcommands, never implicit preparation."""

from __future__ import annotations

import argparse
import datetime as dt
import json
import os
import pathlib
import re
import shutil
import time
import urllib.parse
import xml.etree.ElementTree as ET

from cd_candidate import download, verify
from cd_common import (
    LOCK_BRANCH,
    REPOSITORY,
    acquire_lock,
    command,
    delete_lock,
    find_release,
    gh,
    gh_optional,
    http,
    lock_branch_for,
    maven_hashes,
    output,
    read_lock,
    step_summary,
    update_lock,
    write_json,
    zip_files,
)
from prepare_release import update_swift_checksum
from release_common import ROOT, archive_zip
from release_validation import require
from release_version import VERSION_FILES, Version, current, newest, select, synchronize

STATE = ROOT / ".local/cd-selection.json"
CHANGED = (*VERSION_FILES, "packages/ondevice_guard/CHANGELOG.md")
HEX64 = re.compile(r"^[a-f0-9]{64}$")


def release_lock(owner, *, release=False, state=None, base_sha=None, dry_run=False):
    """Acquire or release the durable Git-ref lock for a live release or isolated dry run."""
    branch = lock_branch_for(owner, dry_run=dry_run)
    if release:
        delete_lock(owner, branch=branch)
    else:
        acquire_lock(
            owner,
            state or {},
            base_sha=base_sha,
            branch=branch,
        )


def runner_only():
    require(
        os.environ.get("GITHUB_ACTIONS") == "true"
        and pathlib.Path(os.environ.get("GITHUB_WORKSPACE", "/")).resolve() == ROOT,
        "This mutating command requires a disposable GitHub Actions checkout",
    )
    require(os.environ.get("GITHUB_REPOSITORY") == REPOSITORY, "Unexpected release repository")


def choose(release_type, exact, dry_run):
    runner_only()
    require(os.environ.get("GITHUB_REF") == "refs/heads/main", "Start releases from main")
    run_id = os.environ["GITHUB_RUN_ID"]
    previous = gh(f"actions/runs/{int(run_id)}/artifacts?per_page=100")["artifacts"]
    found = [a for a in previous if a["name"] == "release-selection" and not a["expired"]]
    if found:
        require(len(found) == 1, "Ambiguous saved release selection")
        saved = ROOT / ".local/saved-selection"
        command(
            [
                "gh",
                "run",
                "download",
                run_id,
                "--repo",
                REPOSITORY,
                "--name",
                "release-selection",
                "--dir",
                saved,
            ]
        )
        state = json.loads((saved / STATE.name).read_text())
        require(
            state["releaseType"] == release_type
            and state["exact"] == exact
            and state["dryRun"] == dry_run,
            "A retry cannot change its release selection",
        )
    else:
        versions = [Version.parse(newest())]
        for ecosystem, url in (
            ("pub", "https://pub.dev/api/packages/ondevice_guard"),
            ("rust", "https://crates.io/api/v1/crates/ondevice-guard-core"),
            (
                "maven",
                "https://repo.maven.apache.org/maven2/io/github/dhruv1110/ondevice-guard/maven-metadata.xml",
            ),
        ):
            value = http(url, missing=True, limit=2_000_000)
            if value is not None:
                if ecosystem == "maven":
                    names = [
                        v.text
                        for v in ET.fromstring(value).findall("./versioning/versions/version")
                    ]
                else:
                    names = [
                        v["version" if ecosystem == "pub" else "num"]
                        for v in json.loads(value)["versions"]
                    ]
                versions.extend(Version.parse(v) for v in names)
        version = select(str(max(versions)), release_type, exact)
        branch = f"release/{version}" + (f"-dry-run-{run_id}" if dry_run else "")
        require(gh_optional(f"git/ref/tags/v{version}") is None, "Release tag already exists")
        require(find_release("v" + version) is None, "Release or pending draft already exists")
        require(
            gh_optional("git/ref/heads/" + branch) is None,
            "Release branch already exists; resume its original run",
        )
        state = dict(
            schemaVersion=1,
            version=version,
            branch=branch,
            baseCommit=command(["git", "rev-parse", "HEAD"]).decode().strip(),
            preparationRunId=run_id,
            releaseType=release_type,
            exact=exact,
            dryRun=dry_run,
            createdAt=dt.datetime.now(dt.timezone.utc).isoformat(),
        )
        previous_tags = []
        for tag in command(["git", "tag", "--list", "v*"]).decode().splitlines():
            try:
                parsed = Version.parse(tag[1:])
            except ValueError:
                continue
            if parsed < Version.parse(version):
                previous_tags.append((parsed, tag))
        previous = max(previous_tags)[1] if previous_tags else None
        span = f"{previous}..{state['baseCommit']}" if previous else state["baseCommit"]
        changes = (
            command(["git", "log", "--no-merges", "-100", "--format=%s (%h)", span])
            .decode()
            .splitlines()
        )
        state["releaseNotes"] = (
            "\n".join("- " + line[:300] for line in changes)
            or "- Rebuild and qualify the synchronized SDK release."
        )
    require(
        state["preparationRunId"] == run_id and state["baseCommit"] == os.environ["GITHUB_SHA"],
        "Saved candidate identity mismatch",
    )
    lock_payload = {
        key: state[key]
        for key in (
            "schemaVersion",
            "preparationRunId",
            "version",
            "branch",
            "baseCommit",
            "dryRun",
        )
    }
    release_lock(run_id, state=lock_payload, base_sha=state["baseCommit"], dry_run=dry_run)
    write_json(STATE, state)
    output("version", state["version"])
    output("branch", state["branch"])
    output("base_commit", state["baseCommit"])
    step_summary(
        f"### Release Selection\n"
        f"- **Version:** `{state['version']}`\n"
        f"- **Mode:** `{'dry-run' if dry_run else 'live'}`\n"
        f"- **Branch:** `{state['branch']}`\n"
        f"- **Preparation Run:** `{run_id}`"
    )


def prepare_sources(selection_path):
    """Apply version & changelog edits in a zero-secret build checkout without committing."""
    state = json.loads(pathlib.Path(selection_path).read_text())
    head = command(["git", "rev-parse", "HEAD"]).decode().strip()
    require(head == state["baseCommit"], "Checkout commit differs from selected baseCommit")
    synchronize(state["version"], notes=state["releaseNotes"])


def checksum():
    """Pack the deterministic Apple XCFramework ZIP and emit only its SHA-256 digest."""
    version = current()
    stage = ROOT / "artifacts/checksum-stage"
    if stage.exists():
        shutil.rmtree(stage)
    stage.mkdir(parents=True, exist_ok=True)
    shutil.copytree(
        ROOT / "artifacts/apple/OnDeviceGuardFFI.xcframework",
        stage / "OnDeviceGuardFFI.xcframework",
    )
    binary = archive_zip(stage, ROOT / "artifacts" / f"OnDeviceGuardFFI-{version}.xcframework.zip")
    output("release_checksum", binary["sha256"])
    print("Apple XCFramework checksum: " + binary["sha256"])
    return binary["sha256"]


def commit_and_dispatch(selection_path, release_checksum):
    """Create the Verified candidate commit via Git Data API, update lock, and dispatch ci.yml."""
    runner_only()
    require(bool(HEX64.fullmatch(release_checksum)), "Invalid Apple XCFramework checksum")
    state = json.loads(pathlib.Path(selection_path).read_text())
    run_id = os.environ["GITHUB_RUN_ID"]
    require(
        state["preparationRunId"] == run_id and state["baseCommit"] == os.environ["GITHUB_SHA"],
        "Candidate selection identity mismatch",
    )
    synchronize(state["version"], notes=state["releaseNotes"])
    update_swift_checksum({"sha256": release_checksum})
    changed = set(command(["git", "diff", "--name-only"]).decode().splitlines())
    require(changed <= set(CHANGED), "Unexpected source changes during release preparation")
    base = gh(f"git/commits/{state['baseCommit']}")
    tree = gh(
        "git/trees",
        method="POST",
        payload={
            "base_tree": base["tree"]["sha"],
            "tree": [
                {
                    "path": name,
                    "mode": "100644",
                    "type": "blob",
                    "content": (ROOT / name).read_text(),
                }
                for name in CHANGED
            ],
        },
    )
    existing = gh_optional("git/ref/heads/" + state["branch"])
    if existing:
        commit = gh("git/commits/" + existing["object"]["sha"])
        require(
            commit["tree"]["sha"] == tree["sha"]
            and commit["parents"][0]["sha"] == state["baseCommit"],
            "Saved release branch conflicts with the prepared candidate",
        )
    else:
        author = dict(
            name="OnDeviceGuard release",
            email="41898282+github-actions[bot]@users.noreply.github.com",
            date=state["createdAt"],
        )
        commit = gh(
            "git/commits",
            method="POST",
            payload={
                "message": f"Prepare OnDeviceGuard v{state['version']}",
                "tree": tree["sha"],
                "parents": [state["baseCommit"]],
                "author": author,
                "committer": author,
            },
        )
        gh(
            "git/refs",
            method="POST",
            payload={"ref": "refs/heads/" + state["branch"], "sha": commit["sha"]},
        )
    lock_branch = lock_branch_for(run_id, dry_run=state["dryRun"])
    update_lock(run_id, {"candidateCommit": commit["sha"]}, branch=lock_branch)
    run = dispatch(state["branch"], commit["sha"], run_id)
    output("candidate", commit["sha"])
    output("branch", state["branch"])
    output("version", state["version"])
    step_summary(
        f"### Qualification Dispatched (Zero-Polling)\n"
        f"- **Candidate Commit:** `{commit['sha']}` on `{state['branch']}`\n"
        f"- **Qualification Run:** {run['html_url']}\n"
        f"- **Next Step:** `promote.yml` will automatically trigger on completion."
    )


def dispatch(branch, commit, release_id):
    runner_only()
    title = "SDK validation release-" + str(int(release_id))
    path = "actions/workflows/ci.yml/runs?" + urllib.parse.urlencode(
        {"head_sha": commit, "event": "workflow_dispatch", "per_page": 100}
    )

    def matching():
        return [
            r
            for r in gh(path)["workflow_runs"]
            if r["head_sha"] == commit and r["display_title"] == title
        ]

    runs = matching()
    require(len(runs) <= 1, "Ambiguous release qualification runs")
    if runs:
        run = runs[0]
        if run["status"] == "completed" and run["conclusion"] != "success":
            gh(f"actions/runs/{run['id']}/rerun", method="POST")
            old_attempt = run["run_attempt"]
            deadline = time.monotonic() + 180
            while time.monotonic() < deadline:
                restarted = gh(f"actions/runs/{run['id']}")
                if restarted["run_attempt"] > old_attempt:
                    run = restarted
                    break
                time.sleep(5)
            require(run["run_attempt"] > old_attempt, "Qualification rerun did not start")
    else:
        gh(
            "actions/workflows/ci.yml/dispatches",
            method="POST",
            payload={
                "ref": branch,
                "inputs": {
                    "release_candidate": "true",
                    "release_id": "release-" + str(int(release_id)),
                },
            },
        )
        deadline = time.monotonic() + 180
        while not runs and time.monotonic() < deadline:
            time.sleep(5)
            runs = matching()
        require(len(runs) == 1, "Dispatched CI run could not be resolved")
        run = runs[0]
    output("run_id", run["id"])
    print("Qualification: " + run["html_url"])
    return run


def resolve_lock_for_branch(head_branch, display_title):
    """Resolve the App-authored lock matching a dispatched qualification run."""
    match = re.fullmatch(r"SDK validation release-(\d+)", display_title or "")
    require(match is not None, "Qualification run title does not match CD dispatch format")
    prep_id = match[1]
    dry_match = re.search(r"-dry-run-(\d+)$", head_branch or "")
    dry_run = dry_match is not None
    if dry_run:
        require(dry_match[1] == prep_id, "Dry-run branch ID does not match preparationRunId")
    branch = lock_branch_for(prep_id, dry_run=dry_run)
    _, lock = read_lock(branch)
    require(lock is not None, "Active release lock is missing for this qualification run")
    require(
        lock.get("preparationRunId") == prep_id and bool(lock.get("dryRun")) is dry_run,
        "Release lock identity mismatch",
    )
    return branch, lock


def promote_from_run(run_id, head_sha, head_branch, display_title, candidate_source, folder):
    """Verify a completed workflow_run from trusted main, then tag+PR or clean up dry run."""
    runner_only()
    lock_branch, lock = resolve_lock_for_branch(head_branch, display_title)
    require(
        lock.get("candidateCommit") == head_sha and lock.get("branch") == head_branch,
        "Qualification run does not match the locked candidate commit/branch",
    )
    candidate_root = pathlib.Path(candidate_source).resolve()
    download(run_id, folder, root=candidate_root)
    manifest = verify(folder, run_id, root=candidate_root)
    require(
        manifest["version"] == lock["version"] and manifest["sourceCommit"] == head_sha,
        "Qualified manifest does not match locked release version/commit",
    )
    if lock["dryRun"]:
        if gh_optional("git/ref/heads/" + lock["branch"]) is not None:
            gh("git/refs/heads/" + lock["branch"], method="DELETE")
        delete_lock(lock["preparationRunId"], branch=lock_branch)
        step_summary(
            f"### Dry Run Passed\n"
            f"- **Version:** `{manifest['version']}`\n"
            f"- **Qualification Run:** https://github.com/{REPOSITORY}/actions/runs/{run_id}\n"
            f"- Dry-run branch `{lock['branch']}` and lock were automatically cleaned up."
        )
        print("Dry run passed. Branch and lock cleaned up; no tag or publication was created.")
        return
    tag = "v" + manifest["version"]
    message = dict(
        schemaVersion=3,
        qualificationRunId=int(run_id),
        preparationRunId=lock["preparationRunId"],
        baseCommit=lock["baseCommit"],
        sourceCommit=manifest["sourceCommit"],
        version=manifest["version"],
        sourceFingerprint=manifest["sourceFingerprint"],
        inputArtifacts=manifest["artifacts"],
        mavenPayloadSha256=maven_hashes(
            zip_files(folder / f"OnDeviceGuard-Central-{manifest['version']}-unsigned.zip"),
            manifest["version"],
        ),
    )
    existing = gh_optional("git/ref/tags/" + tag)
    if existing:
        require(existing["object"]["type"] == "tag", "Release tag has no CD handoff")
        tagged = gh("git/tags/" + existing["object"]["sha"])
        require(
            json.loads(tagged["message"]) == message
            and tagged["object"]["sha"] == manifest["sourceCommit"],
            "Existing release tag conflicts with candidate",
        )
    else:
        tagged = gh(
            "git/tags",
            method="POST",
            payload={
                "tag": tag,
                "message": json.dumps(message),
                "object": manifest["sourceCommit"],
                "type": "commit",
            },
        )
        gh("git/refs", method="POST", payload={"ref": "refs/tags/" + tag, "sha": tagged["sha"]})
    pulls = gh(
        "pulls?state=open&head=" + urllib.parse.quote("dhruv1110:" + lock["branch"], safe="")
    )
    if pulls:
        pr_number = pulls[0]["number"]
    else:
        body = (
            f"Synchronize SDK version {manifest['version']}, changelog and Swift artifact checksum.\n\n"
            f"The exact release commit passed full hosted qualification: https://github.com/{REPOSITORY}/actions/runs/{run_id}.\n\n"
            f"Publication status: https://github.com/{REPOSITORY}/actions/workflows/publish.yml. "
            "Physical-device qualification has not been performed. "
            "This PR will automatically be marked ready and queued for Auto-Merge once all four channels and published consumers pass."
        )
        created = gh(
            "pulls",
            method="POST",
            payload={
                "title": f"Sync release {tag} metadata",
                "head": lock["branch"],
                "base": "main",
                "draft": True,
                "body": body,
            },
        )
        pr_number = created["number"]
    update_lock(lock["preparationRunId"], {"syncPrNumber": pr_number}, branch=lock_branch)
    step_summary(
        f"### Release Tag Created\n"
        f"- **Tag:** `{tag}` (`{manifest['sourceCommit']}`)\n"
        f"- **Qualification Run:** https://github.com/{REPOSITORY}/actions/runs/{run_id}\n"
        f"- **Sync PR:** #{pr_number} (draft until publication completes)\n"
        f"- **Next Step:** `publish.yml` has been triggered by the tag push."
    )
    print(f"Tag {tag} created; follow the tag-triggered Publish SDK workflow.")


def abandon(preparation_run_id):
    """Safely abandon an inactive release lock and untagged candidate branch."""
    runner_only()
    _, lock = read_lock(LOCK_BRANCH)
    require(lock is not None, "No active live release lock exists")
    require(
        lock.get("preparationRunId") == str(preparation_run_id),
        "Lock is owned by a different preparationRunId",
    )
    publish_runs = gh("actions/workflows/publish.yml/runs?per_page=20")["workflow_runs"]
    active = [r for r in publish_runs if r.get("status") in {"queued", "in_progress", "waiting"}]
    require(not active, "Cannot abandon lock while a Publish SDK run is active")
    version = lock.get("version")
    branch = lock.get("branch")
    tag_exists = bool(version) and gh_optional("git/ref/tags/v" + version) is not None
    if branch and not tag_exists and gh_optional("git/ref/heads/" + branch) is not None:
        gh("git/refs/heads/" + branch, method="DELETE")
    delete_lock(str(preparation_run_id), branch=LOCK_BRANCH)
    step_summary(
        f"### Release Lock Abandoned\n"
        f"- **Preparation Run:** `{preparation_run_id}`\n"
        f"- **Version:** `{version}`\n"
        f"- **Candidate Branch Removed:** `{'no (tag already exists)' if tag_exists else branch}`\n"
        f"- Existing tags and published releases were never modified."
    )
    print(f"Abandoned lock for preparationRunId={preparation_run_id}.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="action", required=True)
    start = sub.add_parser("select")
    start.add_argument("--type", default="next-beta")
    start.add_argument("--version", default="")
    start.add_argument("--dry-run", choices=["true", "false"], required=True)
    prep = sub.add_parser("prepare-sources")
    prep.add_argument("--selection", required=True, type=pathlib.Path)
    sub.add_parser("checksum")
    cad = sub.add_parser("commit-and-dispatch")
    cad.add_argument("--selection", required=True, type=pathlib.Path)
    cad.add_argument("--checksum", required=True)
    promo = sub.add_parser("promote-from-run")
    promo.add_argument("--run-id", required=True, type=int)
    promo.add_argument("--head-sha", required=True)
    promo.add_argument("--head-branch", required=True)
    promo.add_argument("--display-title", required=True)
    promo.add_argument("--candidate-source", required=True, type=pathlib.Path)
    promo.add_argument("--folder", type=pathlib.Path, default=ROOT / "artifacts/candidate")
    ab = sub.add_parser("abandon")
    ab.add_argument("--preparation-run-id", required=True)
    args = parser.parse_args()
    if args.action == "select":
        choose(args.type, args.version, args.dry_run == "true")
    elif args.action == "prepare-sources":
        prepare_sources(args.selection)
    elif args.action == "checksum":
        checksum()
    elif args.action == "commit-and-dispatch":
        commit_and_dispatch(args.selection, args.checksum)
    elif args.action == "promote-from-run":
        promote_from_run(
            args.run_id,
            args.head_sha,
            args.head_branch,
            args.display_title,
            args.candidate_source,
            args.folder,
        )
    else:
        abandon(args.preparation_run_id)
