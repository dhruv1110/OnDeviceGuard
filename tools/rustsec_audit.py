#!/usr/bin/env python3
"""Capture a fresh, lock-bound RustSec audit without advisory ignores."""

import datetime as dt
import json
import shutil
import subprocess

from release_common import ROOT, sha256
from security_scan import disposition


def audit():
    executable = ROOT / ".tools/security/bin/cargo-audit"
    if not executable.exists():
        executable = shutil.which("cargo-audit")
    if not executable:
        raise SystemExit("Install cargo-audit 0.23.0 with --locked first")
    version = subprocess.check_output([str(executable), "--version"], text=True).strip()
    if version != "cargo-audit 0.23.0":
        raise ValueError("Unexpected cargo-audit version")
    result = subprocess.run(
        [
            str(executable),
            "audit",
            "--json",
            "--db",
            str(ROOT / ".tools/security/advisory-db"),
            "--file",
            str(ROOT / "Cargo.lock"),
        ],
        cwd=ROOT,
        capture_output=True,
        text=True,
    )
    report = json.loads(result.stdout)
    output = ROOT / ".local/security"
    output.mkdir(parents=True, exist_ok=True)
    (output / "rustsec-report.json").write_text(json.dumps(report, indent=2) + "\n")
    inventory = json.loads((ROOT / "artifacts/compliance/inventory.json").read_text())
    components = {c["purl"]: c for c in inventory["components"]}
    policy = json.loads((ROOT / "third_party/security-policy.json").read_text())
    warnings = []
    for records in report["warnings"].values():
        for warning in records:
            advisory = warning["advisory"]
            package = warning["package"]
            ref = f"pkg:cargo/{package['name']}@{package['version']}"
            component = components.get(ref)
            if not component:
                raise ValueError("RustSec package absent from resolved inventory")
            adapted = dict(
                id=advisory["id"],
                severity=[advisory["cvss"]] if advisory.get("cvss") else [],
                affected=[
                    dict(
                        package=dict(purl=ref.split("@")[0]),
                        database_specific=dict(
                            informational=advisory.get("informational"), cvss=advisory.get("cvss")
                        ),
                    )
                ],
            )
            status, _ = disposition(
                adapted, component, policy, dt.datetime.now(dt.timezone.utc).date()
            )
            warnings.append(dict(id=advisory["id"], purl=ref, disposition=status))
    passed = (
        result.returncode == 0
        and not report["vulnerabilities"]["found"]
        and all(w["disposition"] != "blocking" for w in warnings)
    )
    evidence = dict(
        checkedAt=dt.datetime.now(dt.timezone.utc).isoformat(),
        passed=passed,
        lockSha256=sha256(ROOT / "Cargo.lock"),
        reportSha256=sha256(output / "rustsec-report.json"),
        tool=version,
        database=report["database"],
        warnings=warnings,
    )
    (output / "rustsec-evidence.json").write_text(json.dumps(evidence, indent=2) + "\n")
    print(json.dumps(evidence, indent=2))
    return passed


if __name__ == "__main__":
    raise SystemExit(0 if audit() else 1)
