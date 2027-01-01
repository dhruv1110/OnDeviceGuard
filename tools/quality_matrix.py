"""Offline Gretel synthetic finance evaluation. Emits only aggregate metrics and digests."""

import argparse
import hashlib
import json
import pathlib
import statistics
import subprocess
from collections import Counter, defaultdict

ROOT = pathlib.Path(__file__).resolve().parents[1]
CHECKS = {
    "email": ("contact.email@v2", "emailAddress@v2"),
    "credit_card_number": ("financial.paymentCards@v1", "paymentCard@v1"),
    "iban": ("financial.iban@v1", "iban@v1"),
    "phone_number": ("contact.phone@v1", "phoneNumber@v1"),
}
LANGUAGES = {
    "English",
    "French",
    "Spanish",
    "German",
    "Italian",
    "Swedish",
    "Dutch",
    "Portuguese",
    "Japanese",
    "Hindi",
}


def prepare(paths, excluded):
    groups = defaultdict(list)
    skipped = Counter()
    digest = hashlib.sha256()
    seen = set()
    for path in paths:
        if path.stat().st_size > 32 * 1024 * 1024:
            raise ValueError("Oversized batch")
        raw = path.read_bytes()
        digest.update(hashlib.sha256(raw).digest())
        for row in json.loads(raw):
            text, language = row["generated_text"], row["language"]
            if language == "France":
                language = "French"
            if language not in LANGUAGES:
                raise ValueError("Unsupported language")
            normalized = " ".join(text.casefold().split())
            if not normalized or len(text.encode()) > 8192:
                skipped["size"] += 1
                continue
            if normalized in excluded or normalized in seen:
                skipped["duplicate"] += 1
                continue
            if len(seen) >= 50000:
                raise ValueError("Oversized split")
            seen.add(normalized)
            annotations = json.loads(row["pii_spans"])
            for label in CHECKS:
                spans = []
                for ref in annotations:
                    if ref["label"] != label:
                        continue
                    a, b = ref["start"], ref["end"]
                    if type(a) is not int or type(b) is not int or not 0 <= a < b <= len(text):
                        raise ValueError("Invalid reference")
                    spans.append([len(text[:i].encode()) for i in (a, b)])
                spans.sort()
                if any(a[1] > b[0] for a, b in zip(spans, spans[1:])):
                    skipped["overlappingLabels"] += 1
                    continue
                groups[label, language].append({"text": text, "spans": spans})
    return groups, seen, skipped, digest.hexdigest()


def screen(runner, check, minimum, payload, n, benign):
    run = subprocess.run(
        [runner, *check, str(minimum)],
        input=payload,
        text=True,
        capture_output=True,
        timeout=90,
        check=False,
    )
    data = json.loads(run.stdout)
    if (
        type(data["passed"]) is not bool
        or run.returncode != int(not data["passed"])
        or data["positive"] != n
        or data["benign"] != benign
    ):
        raise ValueError("Invalid result")
    return data


class AccuracyChanged(ValueError):
    """The paired results differ on at least one non-timing metric."""


def compare_phone(rows, check, minimum, baseline, runner):
    """Alternate two builds on identical English rows. Keep accuracy failures visible."""
    n = sum(bool(row["spans"]) for row in rows)
    if min(n, len(rows) - n) < minimum:
        raise ValueError("Insufficient phone samples")
    payload = "".join(json.dumps(row) + "\n" for row in rows)
    runs = {"before": [], "after": []}
    metrics = None
    builds = [("before", baseline), ("after", runner)]
    for _ in range(10):
        for key, binary in builds:
            result = screen(binary, check, minimum, payload, n, len(rows) - n)
            latency = result.pop("p95Us")
            if type(latency) is not int or latency < 0 or result["incomplete"] != 0:
                raise ValueError("Invalid timing or incomplete screen")
            if metrics is not None and metrics != result:
                raise AccuracyChanged
            metrics = result
            runs[key].append(latency)
        builds.reverse()
    return {
        **metrics,
        "p95RunsUs": runs,
        "medianP95Us": {key: statistics.median(values) for key, values in runs.items()},
    }


def evaluate(paths, development, minimum, runner, *, phone_version="v1", phone_baseline=None):
    if phone_version not in ("v1", "v2"):
        raise ValueError("Unknown phone revision")
    checks = {
        **CHECKS,
        "phone_number": (f"contact.phone@{phone_version}", f"phoneNumber@{phone_version}"),
    }
    _, excluded, _, dev_digest = prepare(development, set())
    groups, seen, skipped, digest = prepare(paths, excluded)
    results = {}
    if phone_baseline is not None:
        label = "phone_number"
        data = compare_phone(
            groups[label, "English"], checks[label], minimum, phone_baseline, runner
        )
        return {
            "phoneVersion": phone_version,
            "evaluationDigest": digest,
            "developmentDigest": dev_digest,
            "englishPhone": data,
            "passed": data["passed"],
        }
    for (label, language), rows in sorted(groups.items()):
        n = sum(bool(row["spans"]) for row in rows)
        key = label + "-" + language
        if min(n, len(rows) - n) < minimum:
            results[key] = {"underpowered": True, "positive": n, "benign": len(rows) - n}
            continue
        payload = "".join(json.dumps(row) + "\n" for row in rows)
        data = screen(runner, checks[label], minimum, payload, n, len(rows) - n)
        results[key] = data
    return {
        "phoneVersion": phone_version,
        "evaluationDigest": digest,
        "developmentDigest": dev_digest,
        "documents": len(seen),
        "exclusions": dict(skipped),
        "groups": results,
        "passed": bool(results) and all(r.get("passed") for r in results.values()),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("evaluation", type=pathlib.Path)
    parser.add_argument("--development", type=pathlib.Path, action="append", required=True)
    parser.add_argument("--phone-version", choices=["v1", "v2"], default="v1")
    parser.add_argument("--minimum", type=int, default=10)
    parser.add_argument(
        "--english-phone-baseline",
        type=pathlib.Path,
        help="Compare only English phones against a trusted local detector_quality build (10 runs each)",
    )
    args = parser.parse_args()
    try:
        paths = sorted(args.evaluation.glob("*.json"))
        dev = []
        for folder in args.development:
            batches = sorted(folder.glob("*.json"))
            if not batches:
                raise ValueError
            dev.extend(batches)
        if not paths or not dev or args.minimum < 1:
            raise ValueError
        report = evaluate(
            paths,
            dev,
            args.minimum,
            ROOT / "target/release/examples/detector_quality",
            phone_version=args.phone_version,
            phone_baseline=(
                args.english_phone_baseline.resolve(strict=True)
                if args.english_phone_baseline
                else None
            ),
        )
    except AccuracyChanged:
        raise SystemExit("Phone accuracy metrics differ between runs") from None
    except (OSError, ValueError, KeyError, TypeError, subprocess.SubprocessError):
        raise SystemExit("Invalid split or failed evaluation") from None
    print(json.dumps(report, sort_keys=True))
    return 0 if report["passed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
