"""Bounded transport and safe archive helpers for the explicitly uploading CD tools."""

from __future__ import annotations

import email.utils
import hashlib
import io
import json
import os
import pathlib
import stat
import subprocess
import tarfile
import time
import urllib.error
import urllib.parse
import urllib.request
import zipfile

from release_common import ROOT, sha256
from release_validation import require

REPOSITORY = "dhruv1110/OnDeviceGuard"
MAX_ARCHIVE = 512 * 1024 * 1024
LOCK_BRANCH = "release/lock"


def lock_branch_for(owner, *, dry_run=False):
    return f"release/dry-run-lock-{owner}" if dry_run else LOCK_BRANCH


def command(args, *, cwd=ROOT, env=None, data=None, timeout=180):
    result = subprocess.run(
        [str(x) for x in args], cwd=cwd, env=env, input=data, capture_output=True, timeout=timeout
    )
    if (
        result.returncode
        and pathlib.Path(args[0]).name == "cargo.sh"
        and args[1:2] in (["publish"], ["package"])
    ):
        # Use a fixed vocabulary. Never include Cargo output, URLs or credentials.
        stderr = result.stderr.lower()
        category = "other"
        for label, patterns in (
            ("authorization", (b"403", b"401", b"token", b"permission denied")),
            ("already exists", (b"already uploaded", b"already exists")),
            ("rate limit", (b"429", b"rate limit")),
            ("network", (b"timed out", b"could not resolve", b"failed to download")),
            ("packaging", (b"failed to prepare", b"lock file", b"uncommitted")),
        ):
            if any(phrase in stderr for phrase in patterns):
                category = label
                break
        raise ValueError(f"Cargo {args[1]} failed ({category}, exit {result.returncode})")
    require(
        result.returncode == 0,
        f"Command failed (exit {result.returncode}): {pathlib.Path(args[0]).name}",
    )
    return result.stdout


def gh(path, *, method="GET", payload=None):
    endpoint = f"repos/{REPOSITORY}" + ("/" + path.lstrip("/") if path else "")
    args = ["gh", "api", "--method", method, endpoint]
    data = None
    if payload is not None:
        args += ["--input", "-"]
        data = json.dumps(payload).encode()
    output = command(args, data=data)
    return json.loads(output) if output.strip() else None


def gh_optional(path):
    # Only an observed 404 means absent; permission errors and outages remain failures.
    result = subprocess.run(
        ["gh", "api", f"repos/{REPOSITORY}/{path.lstrip('/')}"],
        capture_output=True,
        timeout=90,
    )
    if result.returncode == 0:
        return json.loads(result.stdout)
    try:
        missing = str(json.loads(result.stdout).get("status")) == "404"
    except (ValueError, AttributeError):
        missing = False
    # gh's JSON error body often has documentation_url/message but no status.
    if missing or b"(HTTP 404)" in result.stderr:
        return None
    raise ValueError("GitHub metadata lookup failed")


def find_release(tag):
    """Resolve published releases or pending drafts; the tag endpoint excludes drafts."""
    published = gh_optional("releases/tags/" + tag)
    if published is not None:
        return published
    matches = []
    for page in range(1, 101):
        releases = gh(f"releases?per_page=100&page={page}")
        matches.extend(release for release in releases if release["tag_name"] == tag)
        if len(releases) < 100:
            require(len(matches) <= 1, "Conflicting releases share the pending tag")
            return matches[0] if matches else None
    raise ValueError("Release listing exceeded its bound")


class SafeRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        require(urllib.parse.urlsplit(newurl).scheme == "https", "Unsafe registry redirect")
        require(not req.has_header("Authorization"), "Authenticated registry redirect refused")
        return super().redirect_request(req, fp, code, msg, headers, newurl)


def http(url, *, method="GET", data=None, headers=None, missing=False, limit=MAX_ARCHIVE):
    require(urllib.parse.urlsplit(url).scheme == "https", "HTTPS is required")
    request = urllib.request.Request(
        url,
        data=data,
        headers={
            "User-Agent": "OnDeviceGuard-CD/1",
            **(headers or {}),
        },
        method=method,
    )
    # Only replay body-free reads. An upload may have been accepted before
    # the client saw an error. Its existing checkpoint must handle recovery.
    retries = 3 if method == "GET" and data is None else 0
    opener = urllib.request.build_opener(SafeRedirect())
    for attempt in range(retries + 1):
        try:
            with opener.open(request, timeout=90) as response:
                require(
                    urllib.parse.urlsplit(response.geturl()).scheme == "https", "Unsafe redirect"
                )
                value = response.read(limit + 1)
                require(len(value) <= limit, "Remote response exceeded its bound")
                return value
        except urllib.error.HTTPError as error:
            status = error.code
            retry_after = error.headers.get("Retry-After") if error.headers else None
            error.close()
            if missing and status == 404:
                return None
            if status != 429 or attempt == retries:
                raise ValueError(f"Registry request failed (HTTP {status})") from None
            delay = registry_delay(retry_after, attempt)
            if delay is None:
                raise ValueError("Registry read rate limited (HTTP 429). Retry later.") from None
            time.sleep(delay)
        except (OSError, TimeoutError):
            raise ValueError("Registry request unavailable") from None
    raise ValueError("Registry read retries exhausted")


def registry_delay(header, attempt):
    """Honor Retry-After without letting a registry stall a release indefinitely."""
    delay = 5 * 2**attempt
    if header is not None:
        try:
            value = header.strip()
            if value.isascii() and value.isdecimal():
                requested = int(value)
            else:
                date = email.utils.parsedate_to_datetime(value)
                if date.tzinfo is None:
                    return None
                requested = date.timestamp() - time.time()
            delay = max(delay, requested)
        except (OverflowError, OSError, ValueError, TypeError):
            return None
    return delay if delay <= 60 else None


def safe_name(name):
    parsed = pathlib.PurePosixPath(name)
    require(
        name
        and not parsed.is_absolute()
        and ".." not in parsed.parts
        and "\\" not in name
        and "\x00" not in name
        and not any(p in {".local", ".tools", ".git"} for p in parsed.parts),
        "Unsafe archive entry",
    )
    return parsed


def zip_files(path):
    result, total = {}, 0
    with zipfile.ZipFile(path) as archive:
        require(len(archive.infolist()) <= 20000, "Archive has too many entries")
        for entry in archive.infolist():
            name = str(safe_name(entry.filename))
            mode = entry.external_attr >> 16
            require(not stat.S_ISLNK(mode) and not entry.flag_bits & 1, "Unsafe ZIP member")
            if entry.is_dir():
                continue
            require(name not in result, "Duplicate archive member")
            total += entry.file_size
            require(total <= MAX_ARCHIVE, "Archive expands beyond its bound")
            result[name] = archive.read(entry)
    require(result, "Empty archive")
    return result


def extract_zip(path, destination):
    require(not destination.exists(), "Extraction destination already exists")
    files = zip_files(path)
    destination.mkdir(parents=True)
    for name, data in files.items():
        target = destination / name
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(data)


def tar_hashes(data):
    result, total = {}, 0
    with tarfile.open(fileobj=io.BytesIO(data), mode="r:gz") as archive:
        for index, entry in enumerate(archive):
            require(index < 20000, "Archive has too many entries")
            name = str(safe_name(entry.name))
            if entry.isdir():
                continue
            require(entry.isfile() and name not in result, "Unsafe tar member")
            total += entry.size
            require(total <= MAX_ARCHIVE, "Archive expands beyond its bound")
            result[name] = hashlib.sha256(archive.extractfile(entry).read()).hexdigest()
    require(result, "Empty archive")
    return result


def artifact_record(path):
    return dict(name=path.name, bytes=path.stat().st_size, sha256=sha256(path))


def verify_artifacts(folder, manifest):
    records = manifest.get("artifacts")
    require(isinstance(records, list) and len(records) >= 5, "Incomplete SDK artifact inventory")
    names = set()
    for record in records:
        name = record["name"]
        require(str(safe_name(name)) == pathlib.PurePosixPath(name).name, "Invalid artifact name")
        require(name not in names, "Duplicate artifact")
        names.add(name)
        path = folder / name
        require(path.is_file() and not path.is_symlink(), "Missing/unsafe artifact")
        require(artifact_record(path) == record, "Artifact digest/size mismatch")


def write_json(path, value):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(value, indent=2) + "\n")


def output(name, value):
    require("\n" not in str(value) and "\r" not in str(value), "Invalid workflow output")
    if os.environ.get("GITHUB_OUTPUT"):
        with open(os.environ["GITHUB_OUTPUT"], "a") as stream:
            stream.write(f"{name}={value}\n")


def step_summary(markdown):
    if os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a") as stream:
            stream.write(markdown.rstrip() + "\n")


def read_lock(branch=LOCK_BRANCH):
    reference = gh_optional("git/ref/heads/" + branch)
    if reference is None:
        return None, None
    sha = reference["object"]["sha"]
    commit = gh("git/commits/" + sha)
    return sha, json.loads(commit["message"])


def acquire_lock(owner, state, *, base_sha=None, branch=LOCK_BRANCH):
    sha, existing = read_lock(branch)
    if existing is not None:
        require(
            existing.get("preparationRunId") == str(owner),
            "Another release owns the publication lock; resume or explicitly abandon that release",
        )
        return sha, existing
    base = gh("git/commits/" + (base_sha or os.environ["GITHUB_SHA"]))
    payload = {**state, "preparationRunId": str(owner)}
    commit = gh(
        "git/commits",
        method="POST",
        payload={
            "message": json.dumps(payload),
            "tree": base["tree"]["sha"],
            "parents": [base["sha"]],
        },
    )
    gh(
        "git/refs",
        method="POST",
        payload={"ref": "refs/heads/" + branch, "sha": commit["sha"]},
    )
    return commit["sha"], payload


def update_lock(owner, updates, *, branch=LOCK_BRANCH):
    sha, existing = read_lock(branch)
    require(existing is not None, "Release serialization lock is missing")
    require(
        existing.get("preparationRunId") == str(owner),
        "Another release owns the publication lock; resume or explicitly abandon that release",
    )
    current_commit = gh("git/commits/" + sha)
    merged = {**existing, **updates, "preparationRunId": str(owner)}
    commit = gh(
        "git/commits",
        method="POST",
        payload={
            "message": json.dumps(merged),
            "tree": current_commit["tree"]["sha"],
            "parents": [sha],
        },
    )
    # Non-force ref update provides atomic compare-and-swap on the lock head.
    gh(
        "git/refs/heads/" + branch,
        method="PATCH",
        payload={"sha": commit["sha"], "force": False},
    )
    return commit["sha"], merged


def delete_lock(owner, *, branch=LOCK_BRANCH):
    _, existing = read_lock(branch)
    if existing is None:
        return
    require(
        existing.get("preparationRunId") == str(owner),
        "Another release owns the publication lock; resume or explicitly abandon that release",
    )
    gh("git/refs/heads/" + branch, method="DELETE")


def maven_payloads(files, version):
    prefix = f"io/github/dhruv1110/ondevice-guard/{version}/ondevice-guard-{version}"
    expected = {
        prefix + suffix
        for suffix in (
            ".aar",
            ".pom",
            "-sources.jar",
            "-javadoc.jar",
            "-third-party.zip",
            ".module",
        )
    }
    actual = {
        name for name in files if not name.endswith((".asc", ".md5", ".sha1", ".sha256", ".sha512"))
    }
    require(actual == expected, "Incomplete or unexpected Maven publication")
    require(
        all(name.removesuffix(".asc").rsplit(".", 1)[0] not in {"", "/"} for name in files),
        "Invalid Maven path",
    )
    allowed = actual | {
        name + suffix
        for name in actual
        for suffix in (".asc", ".md5", ".sha1", ".sha256", ".sha512")
    }
    # Checksums of signatures are also produced by the existing assembler.
    allowed |= {
        name + ".asc" + suffix
        for name in actual
        for suffix in (".md5", ".sha1", ".sha256", ".sha512")
    }
    require(set(files) <= allowed, "Unexpected Maven bundle member")
    return actual


def maven_hashes(files, version):
    return {
        name: hashlib.sha256(files[name]).hexdigest()
        for name in sorted(maven_payloads(files, version))
    }
