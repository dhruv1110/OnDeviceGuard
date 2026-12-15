#!/usr/bin/env python3
"""Check resolved public dependency coordinates. Never uploads source or SDK inputs."""

import datetime as dt
import hashlib
import json
import pathlib
import urllib.parse
import urllib.request

ROOT = pathlib.Path(__file__).resolve().parents[1]


MAX_RESPONSE = 16 * 1024 * 1024


class _HttpsRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        if urllib.parse.urlsplit(newurl).scheme != "https":
            raise ValueError("Unsafe OSV redirect")
        return super().redirect_request(req, fp, code, msg, headers, newurl)


def request(url, payload=None):
    if urllib.parse.urlsplit(url).scheme != "https":
        raise ValueError("HTTPS is required for OSV queries")
    data = None if payload is None else json.dumps(payload).encode()
    req = urllib.request.Request(
        url,
        data=data,
        headers={
            "Content-Type": "application/json",
            "User-Agent": "OnDeviceGuard-dependency-audit",
        },
    )
    opener = urllib.request.build_opener(_HttpsRedirect())
    with opener.open(req, timeout=60) as response:
        if urllib.parse.urlsplit(response.geturl()).scheme != "https":
            raise ValueError("Unsafe OSV redirect")
        raw = response.read(MAX_RESPONSE + 1)
        if len(raw) > MAX_RESPONSE:
            raise ValueError("OSV response exceeded its bound")
        return json.loads(raw)


def disposition(advisory, component, policy, today):
    for entry in policy["reviewedInformationalAdvisories"]:
        if entry["id"] != advisory["id"] or entry["purl"] != component["purl"]:
            continue
        affected = [
            a
            for a in advisory.get("affected", [])
            if a.get("package", {}).get("purl") == component["purl"].split("@")[0]
        ]
        informational_only = affected and all(
            a.get("database_specific", {}).get("informational") == entry["kind"]
            and not a.get("database_specific", {}).get("cvss")
            for a in affected
        )
        if (
            not informational_only
            or advisory.get("severity")
            or dt.date.fromisoformat(entry["expires"]) < today
        ):
            break
        if component["runtime"] and not entry["runtimeAllowed"]:
            break
        return "reviewed-producer-maintenance", entry["reason"]
    return "blocking", "No applicable, unexpired informational-only review."


def scan():
    inventory_path = ROOT / "artifacts/compliance/inventory.json"
    inventory = json.loads(inventory_path.read_text())
    policy = json.loads((ROOT / "third_party/security-policy.json").read_text())
    components, queries, excluded = [], [], []
    ecosystems = {"cargo": "crates.io", "maven": "Maven", "pub": "Pub"}
    for component in inventory["components"]:
        if component["ecosystem"] not in ecosystems:
            excluded.append(
                dict(
                    purl=component["purl"],
                    reason="SDK/implicit/vendored native component; not representable by a hosted package-version query",
                )
            )
            continue
        components.append(component)
        queries.append(
            dict(
                package=dict(
                    ecosystem=ecosystems[component["ecosystem"]],
                    name=component["name"].replace("/", ":")
                    if component["ecosystem"] == "maven"
                    else component["name"],
                ),
                version=component["version"],
            )
        )
    results = []
    # Retain pagination; an incomplete response must never look clean.
    for offset in range(0, len(queries), 100):
        batch = queries[offset : offset + 100]
        response = request("https://api.osv.dev/v1/querybatch", {"queries": batch})
        if len(response.get("results", [])) != len(batch):
            raise ValueError("Incomplete OSV response")
        for query, result in zip(batch, response["results"]):
            vulns = result.get("vulns", [])
            while result.get("next_page_token"):
                result = request(
                    "https://api.osv.dev/v1/querybatch",
                    {"queries": [{**query, "page_token": result["next_page_token"]}]},
                )["results"][0]
                vulns += result.get("vulns", [])
            results.append(vulns)
    findings = []
    today = dt.datetime.now(dt.timezone.utc).date()
    for component, matches in zip(components, results):
        for match in matches:
            advisory = request(
                "https://api.osv.dev/v1/vulns/" + urllib.parse.quote(match["id"], safe="")
            )
            if advisory.get("withdrawn"):
                continue
            status, reason = disposition(advisory, component, policy, today)
            findings.append(
                dict(
                    id=advisory["id"],
                    purl=component["purl"],
                    runtime=component["runtime"],
                    disposition=status,
                    reason=reason,
                    summary=advisory.get("summary"),
                    modified=advisory.get("modified"),
                    url="https://osv.dev/vulnerability/" + advisory["id"],
                )
            )
    report = dict(
        schemaVersion=1,
        queriedAt=dt.datetime.now(dt.timezone.utc).isoformat(),
        inventorySha256=hashlib.sha256(inventory_path.read_bytes()).hexdigest(),
        queriedPackageCount=len(queries),
        findings=findings,
        excludedFromPackageQuery=excluded,
        passed=not any(f["disposition"] == "blocking" for f in findings),
        scope="Known advisories for resolved hosted Cargo/Maven/Pub packages. No source/input upload. Excluded SDK/native components and unknown vulnerabilities require separate review.",
    )
    output = ROOT / ".local/security/osv-report.json"
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_text(json.dumps(report, indent=2) + "\n")
    print(
        json.dumps(
            {key: report[key] for key in ["queriedPackageCount", "findings", "passed"]}, indent=2
        )
    )
    return report["passed"]


if __name__ == "__main__":
    raise SystemExit(0 if scan() else 1)
