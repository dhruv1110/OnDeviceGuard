#!/usr/bin/env python3
"""GitHub-only CD orchestration. Mutations are explicit subcommands, never implicit preparation."""

from __future__ import annotations

import argparse
import datetime as dt
import json
import os
import pathlib
import time
import urllib.parse
import xml.etree.ElementTree as ET

from cd_candidate import verify, verify_run
from cd_common import (
    REPOSITORY,
    command,
    find_release,
    gh,
    gh_optional,
    http,
    maven_hashes,
    output,
    write_json,
    zip_files,
)
from prepare_release import update_swift_checksum
from release_common import ROOT, archive_zip
from release_validation import require
from release_version import VERSION_FILES, Version, current, newest, select, synchronize

STATE = ROOT / ".local/cd-selection.json"
METADATA = "release/candidate.json"
CHANGED = (*VERSION_FILES, "packages/ondevice_guard/CHANGELOG.md", METADATA)
LOCK = "git/refs/heads/codex/release-lock"


def release_lock(owner, *, release=False):
    reference = gh_optional("git/ref/heads/codex/release-lock")
    if reference:
        commit = gh("git/commits/" + reference["object"]["sha"])
        require(
            json.loads(commit["message"]).get("preparationRunId") == str(owner),
            "Another release owns the publication lock; resume or explicitly abandon that release",
        )
        if release:
            gh(LOCK, method="DELETE")
    elif not release:
        base = gh("git/commits/" + os.environ["GITHUB_SHA"])
        commit = gh(
            "git/commits",
            method="POST",
            payload={
                "message": json.dumps({"preparationRunId": str(owner)}),
                "tree": base["tree"]["sha"],
                "parents": [base["sha"]],
            },
        )
        gh(
            "git/refs",
            method="POST",
            payload={"ref": "refs/heads/codex/release-lock", "sha": commit["sha"]},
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
        branch = f"codex/release/{version}" + (f"-dry-run-{run_id}" if dry_run else "")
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
    release_lock(run_id)
    write_json(STATE, state)
    synchronize(state["version"], notes=state["releaseNotes"])
    write_json(ROOT / METADATA, state)
    output("version", state["version"])
    output("branch", state["branch"])


def checksum():
    runner_only()
    version = current()
    # Only the XCFramework belongs in the binary ZIP, never intermediate archives.
    import shutil

    stage = ROOT / "artifacts/checksum-stage"
    stage.mkdir(parents=True, exist_ok=True)
    shutil.copytree(
        ROOT / "artifacts/apple/OnDeviceGuardFFI.xcframework",
        stage / "OnDeviceGuardFFI.xcframework",
    )
    binary = archive_zip(stage, ROOT / "artifacts" / f"OnDeviceGuardFFI-{version}.xcframework.zip")
    update_swift_checksum(binary)


def commit_candidate():
    runner_only()
    state = json.loads(STATE.read_text())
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
    output("candidate", commit["sha"])
    output("branch", state["branch"])
    output("version", state["version"])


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


def wait(run_id, commit):
    runner_only()
    deadline = time.monotonic() + 130 * 60
    while time.monotonic() < deadline:
        run = gh(f"actions/runs/{int(run_id)}")
        require(run["head_sha"] == commit, "Qualification commit changed")
        if run["status"] == "completed":
            jobs = gh(
                f"actions/runs/{int(run_id)}/attempts/{run['run_attempt']}/jobs?per_page=100"
            )["jobs"]
            verify_run(run, jobs, commit)
            return
        time.sleep(20)
    raise ValueError("Qualification exceeded its deadline; rerun the release launcher to resume")


def promote(run_id, folder, dry_run):
    runner_only()
    manifest = verify(folder, run_id)
    state = json.loads((ROOT / METADATA).read_text())
    require(
        state["dryRun"] == dry_run and state["version"] == manifest["version"],
        "Release intent mismatch",
    )
    if dry_run:
        release_lock(state["preparationRunId"], release=True)
        print("Dry run passed. No tag, GitHub release or registry publication was created.")
        return
    tag = "v" + manifest["version"]
    message = dict(
        schemaVersion=2,
        qualificationRunId=int(run_id),
        preparationRunId=state["preparationRunId"],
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
        "pulls?state=open&head=" + urllib.parse.quote("dhruv1110:" + state["branch"], safe="")
    )
    if not pulls:
        body = (
            f"Synchronize SDK version {manifest['version']}, changelog and Swift artifact checksum.\n\n"
            f"The exact release commit passed full hosted qualification: https://github.com/{REPOSITORY}/actions/runs/{run_id}.\n\n"
            f"Publication status: https://github.com/{REPOSITORY}/actions/workflows/publish.yml. "
            "Physical-device qualification has not been performed. Publication does not wait for this PR."
        )
        gh(
            "pulls",
            method="POST",
            payload={
                "title": f"Sync release {tag} metadata",
                "head": state["branch"],
                "base": "main",
                "draft": True,
                "body": body,
            },
        )
    print(f"Tag {tag} created; follow the tag-triggered Publish SDK workflow.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="action", required=True)
    start = sub.add_parser("select")
    start.add_argument("--type", default="next-beta")
    start.add_argument("--version", default="")
    start.add_argument("--dry-run", choices=["true", "false"], required=True)
    sub.add_parser("checksum")
    sub.add_parser("commit")
    kick = sub.add_parser("dispatch")
    kick.add_argument("--branch", required=True)
    kick.add_argument("--commit", required=True)
    kick.add_argument("--release-id", required=True)
    watch = sub.add_parser("wait")
    watch.add_argument("--run-id", required=True, type=int)
    watch.add_argument("--commit", required=True)
    tagger = sub.add_parser("promote")
    tagger.add_argument("--run-id", required=True, type=int)
    tagger.add_argument("--folder", required=True, type=pathlib.Path)
    tagger.add_argument("--dry-run", choices=["true", "false"], required=True)
    args = parser.parse_args()
    if args.action == "select":
        choose(args.type, args.version, args.dry_run == "true")
    elif args.action == "checksum":
        checksum()
    elif args.action == "commit":
        commit_candidate()
    elif args.action == "dispatch":
        dispatch(args.branch, args.commit, args.release_id)
    elif args.action == "wait":
        wait(args.run_id, args.commit)
    else:
        promote(args.run_id, args.folder, args.dry_run == "true")
