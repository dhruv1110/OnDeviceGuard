"""Pure release checks shared by packaging commands and offline regression tests.

These checks never build, download, upload, or mutate candidate files. Keeping
them separate makes it possible to test rejection paths without mobile SDKs.
"""

from __future__ import annotations

import datetime as dt
from collections.abc import Mapping
from pathlib import Path

from release_common import sha256

CANDIDATE_EVIDENCE = (
    "physicalIosSmoke",
    "physicalAndroid16kSmoke",
    "fullHostEgressCheck",
)
HOSTED_EVIDENCE = (
    "iosSimulatorSmoke",
    "android16kEmulatorSmoke",
    "iosHostPrivacy",
    "androidHostPrivacy",
)
PUBLISHER_EVIDENCE = ("mavenNamespaceVerified", "pubPublisherVerified")
REMOTE_EVIDENCE = ("hostedSourceCi", "hostedNativeCi", "publishedSourceTag", "swiftReleaseAsset")


def require(condition: object, message: str) -> None:
    """Reject incomplete evidence instead of treating it as a passing check."""
    if not condition:
        raise ValueError(message)


def verify_attested_files(
    folder: Path,
    report: Mapping,
    fingerprint: str,
    workspace: Path,
    *,
    label: str,
) -> None:
    """Verify source identity, the complete file set, and every artifact digest.

    File names in reports are workspace-relative. Symlinks are rejected for both
    files and directories so traversal cannot silently follow external inputs.
    """
    require(report.get("sourceFingerprint") == fingerprint, f"{label} source is stale")
    require(folder.is_dir() and not folder.is_symlink(), f"Missing/unsafe {label} directory")
    require(folder.resolve().is_relative_to(workspace.resolve()), f"Invalid {label} root")
    paths = list(folder.rglob("*"))
    require(not any(path.is_symlink() for path in paths), f"{label} contains a symlink")
    current = {str(path.relative_to(workspace)): path for path in paths if path.is_file()}
    recorded = report.get("artifacts")
    require(isinstance(recorded, dict) and recorded, f"Empty {label} attestation")
    require(set(current) == set(recorded), f"Unexpected or missing {label} files")
    for name, path in current.items():
        require(sha256(path) == recorded[name], f"{label} artifact changed: {name}")


def require_recent_report(
    report: Mapping,
    timestamp_key: str,
    *,
    label: str,
    now: dt.datetime | None = None,
) -> None:
    """Require an explicitly passing, timezone-aware report no older than seven days."""
    require(report.get("passed") is True, f"{label} did not pass")
    try:
        checked_at = dt.datetime.fromisoformat(report[timestamp_key])
    except (KeyError, TypeError, ValueError) as error:
        raise ValueError(f"Invalid {label} timestamp") from error
    require(checked_at.utcoffset() is not None, f"{label} timestamp needs a timezone")
    age = (now or dt.datetime.now(dt.timezone.utc)) - checked_at
    require(dt.timedelta(0) <= age <= dt.timedelta(days=7), f"{label} is expired or future-dated")


def publication_blockers(
    fingerprint: str,
    evidence: Mapping,
    *,
    signatures_verified: bool,
    private_reporting: bool | None,
    source_dirty: bool,
    remote_checks: Mapping | None = None,
    qualification_profile: str = "physical",
) -> list[str]:
    """Evaluate maintainer evidence without I/O or inventing a passing qualification.

    Device and full-host privacy records must refer to this candidate. Source,
    CI and published assets require read-only remote verification, rather than
    caller-provided success flags. Publisher authority is an account attestation.
    """
    require(qualification_profile in {"physical", "hosted"}, "Unknown qualification profile")
    blockers = []
    if not signatures_verified:
        blockers.append(
            "Maven PGP signatures and cryptographic verification are required; "
            "candidate is deliberately unsigned"
        )
    if private_reporting is not True:
        blockers.append(
            "GitHub private vulnerability reporting is disabled or has not been verified"
        )
    if source_dirty:
        blockers.append("Source changes must be committed before publication")
    for name in HOSTED_EVIDENCE if qualification_profile == "hosted" else CANDIDATE_EVIDENCE:
        record = evidence.get(name, {})
        if record.get("sourceFingerprint") != fingerprint or record.get("passed") is not True:
            blockers.append("Missing candidate-specific evidence: " + name)
            continue
        if qualification_profile == "hosted":
            try:
                require_recent_report(record, "checkedAt", label=name)
                expected = "simulator" if name.startswith("ios") else "emulator"
                require(record.get("deviceClass") == expected, "Wrong hosted device class")
                if name == "android16kEmulatorSmoke":
                    require(record.get("pageSizeBytes") == 16384, "Missing actual 16 KB pages")
                    require(
                        record.get("releaseAppRedactionPassed") is True
                        and record.get("handleCleanupCompleted") is True
                        and record.get("appLogInspectionCompleted") is True
                        and record.get("appLogSyntheticMarkerHits") == 0,
                        "Android hosted smoke did not complete",
                    )
                if name == "iosSimulatorSmoke":
                    require(
                        record.get("cleanupPassed") is True
                        and record.get("artifactAndInputRecheckPassed") is True,
                        "iOS hosted smoke did not complete",
                    )
                if name.endswith("HostPrivacy"):
                    require(
                        record.get("positiveControlPassed") is True
                        and record.get("logInspectionCompleted") is True
                        and record.get("cleanupPassed") is True
                        and record.get("syntheticMarkerHits") == 0
                        and record.get("observedOutboundAttempts") == 0,
                        "Hosted privacy controls/log inspection did not pass",
                    )
            except ValueError:
                blockers.append("Invalid or stale hosted evidence: " + name)
    for name in PUBLISHER_EVIDENCE:
        if evidence.get(name, {}).get("passed") is not True:
            blockers.append("Publisher authority has not been verified: " + name)
    for name in REMOTE_EVIDENCE:
        if not remote_checks or remote_checks.get(name, {}).get("passed") is not True:
            blockers.append("Remote release check has not passed: " + name)
    return blockers
