"""Read-only verification of hosted CI, source tags and immutable Swift assets."""

from __future__ import annotations

import hashlib
import http.client
import json
import urllib.error
import urllib.parse
import urllib.request

REPOSITORY = "dhruv1110/OnDeviceGuard"
API = "https://api.github.com/repos/" + REPOSITORY
NATIVE_JOBS = (
    "compliance",
    "apple",
    "android-build",
    "android-runtime",
    "core-sanitizers",
    "assemble",
)


def get_json(path):
    request = urllib.request.Request(
        API + path, headers={"User-Agent": "OnDeviceGuard-release-verifier"}
    )
    with urllib.request.urlopen(request, timeout=30) as response:
        if urllib.parse.urlsplit(response.geturl()).hostname != "api.github.com":
            raise ValueError("Unexpected GitHub API redirect")
        data = response.read(2_000_001)
        if len(data) > 2_000_000:
            raise ValueError("GitHub metadata exceeded its bound")
        return json.loads(data)


def downloaded_digest(url, expected_size):
    """Hash a bounded asset stream; never execute or extract remote content."""
    if not 0 < expected_size <= 256 * 1024 * 1024:
        raise ValueError("Unexpected Swift asset size")
    request = urllib.request.Request(url, headers={"User-Agent": "OnDeviceGuard-release-verifier"})
    with urllib.request.urlopen(request, timeout=45) as response:
        destination = urllib.parse.urlsplit(response.geturl())
        if destination.scheme != "https" or destination.hostname not in {
            "github.com",
            "release-assets.githubusercontent.com",
            "objects.githubusercontent.com",
        }:
            raise ValueError("Unexpected release asset redirect")
        digest = hashlib.sha256()
        size = 0
        while block := response.read(1024 * 1024):
            size += len(block)
            if size > expected_size:
                raise ValueError("Release asset exceeded its expected size")
            digest.update(block)
    if size != expected_size:
        raise ValueError("Release asset was truncated")
    return digest.hexdigest()


def failed_reason(error):
    if isinstance(error, urllib.error.HTTPError):
        code = error.code
        error.close()
        return f"GitHub verification unavailable (HTTP {code})"
    return "GitHub verification failed: " + type(error).__name__


def ci_checks(commit, fetch, *, run_id=None):
    if run_id is not None:
        run = fetch(f"/actions/runs/{int(run_id)}")
        if not (
            run.get("head_sha") == commit
            and run.get("path") == ".github/workflows/ci.yml"
            and run.get("repository", {}).get("full_name") == REPOSITORY
            and run.get("event") == "workflow_dispatch"
            and run.get("status") == "completed"
            and run.get("conclusion") == "success"
        ):
            raise ValueError("Pinned qualification run did not pass for this candidate")
        runs = [run]
    else:
        runs = fetch(
            "/actions/workflows/ci.yml/runs?"
            + urllib.parse.urlencode({"head_sha": commit, "per_page": 10})
        )["workflow_runs"]
    source = dict(passed=False, reason="No matching source CI run")
    native = dict(passed=False, reason="No matching complete native qualification run")
    source_seen = native_seen = False
    for run in runs:
        if run.get("head_sha") != commit:
            continue
        jobs_path = (
            f"/actions/runs/{run['id']}/jobs?per_page=100"
            if run_id is None
            else (f"/actions/runs/{run['id']}/attempts/{run['run_attempt']}/jobs?per_page=100")
        )
        jobs = {job["name"]: job for job in fetch(jobs_path)["jobs"]}
        if not source_seen and all(name in jobs for name in ("core", "flutter-source")):
            source_seen = True
            source = dict(
                passed=all(
                    jobs[name].get("conclusion") == "success" for name in ("core", "flutter-source")
                ),
                runUrl=run["html_url"],
                headCommit=commit,
            )
        # Source-only runs must not hide a full qualification run. Main pushes
        # now qualify automatically; manual dispatch still supports rechecking.
        applicable = run.get("event") == "workflow_dispatch" or (
            run.get("event") == "push"
            and any(
                name in jobs and jobs[name].get("conclusion") != "skipped" for name in NATIVE_JOBS
            )
        )
        if not native_seen and applicable:
            native_seen = True
            native = dict(
                passed=all(
                    jobs.get(name, {}).get("conclusion") == "success" for name in NATIVE_JOBS
                ),
                runUrl=run["html_url"],
                headCommit=commit,
                requiredJobs=list(NATIVE_JOBS),
            )
        if source_seen and native_seen:
            break
    return source, native


def verify_remote(
    version, commit, binary_asset, *, fetch=get_json, digest=downloaded_digest, ci_run_id=None
):
    """Return observations, never inferred account/device qualifications.

    A caller-supplied evidence flag cannot replace a source/tag check or download
    checksum. Missing tags/assets and unavailable CI remain explicit failures.
    """
    checks = {}
    try:
        checks["hostedSourceCi"], checks["hostedNativeCi"] = ci_checks(
            commit, fetch, run_id=ci_run_id
        )
    except (OSError, http.client.HTTPException, ValueError, KeyError, TypeError) as error:
        checks["hostedSourceCi"] = checks["hostedNativeCi"] = dict(
            passed=False, reason=failed_reason(error)
        )
    tag = "v" + version
    try:
        reference = fetch("/git/ref/tags/" + urllib.parse.quote(tag, safe=""))["object"]
        for _ in range(4):
            if reference["type"] != "tag":
                break
            reference = fetch("/git/tags/" + reference["sha"])["object"]
        checks["publishedSourceTag"] = dict(
            passed=reference["type"] == "commit" and reference["sha"] == commit,
            tag=tag,
            expectedCommit=commit,
            observedCommit=reference["sha"],
        )
    except (OSError, http.client.HTTPException, ValueError, KeyError, TypeError) as error:
        checks["publishedSourceTag"] = dict(passed=False, tag=tag, reason=failed_reason(error))
    try:
        release = fetch("/releases/tags/" + urllib.parse.quote(tag, safe=""))
        expected_url = (
            f"https://github.com/{REPOSITORY}/releases/download/{tag}/{binary_asset['name']}"
        )
        assets = [asset for asset in release["assets"] if asset["name"] == binary_asset["name"]]
        if release.get("draft") or len(assets) != 1:
            raise ValueError("A public unique Swift asset is required")
        asset = assets[0]
        if asset["browser_download_url"] != expected_url or asset["size"] != binary_asset["bytes"]:
            raise ValueError("Swift asset location or size does not match")
        observed = digest(expected_url, binary_asset["bytes"])
        checks["swiftReleaseAsset"] = dict(
            passed=observed == binary_asset["sha256"],
            assetUrl=expected_url,
            expectedSha256=binary_asset["sha256"],
            observedSha256=observed,
        )
    except (OSError, http.client.HTTPException, ValueError, KeyError, TypeError) as error:
        checks["swiftReleaseAsset"] = dict(passed=False, reason=failed_reason(error))
    return checks
