"""Evaluate a frozen local holdout against explicit error and coverage budgets."""

import argparse
import hashlib
import json
import subprocess
import unicodedata
from pathlib import Path

if __package__:
    from .receipt import RUNNER, validate
else:
    from receipt import RUNNER, validate

MAX_LINE = 65536
MAX_BYTES = 32 * 1024 * 1024


def unique_object(pairs):
    obj = dict(pairs)
    if len(obj) != len(pairs):
        raise ValueError
    return obj


def fingerprint(text):
    normalized = " ".join(unicodedata.normalize("NFKC", text).casefold().split())
    if not normalized:
        raise ValueError
    return hashlib.sha256(normalized.encode()).digest()


def rows(path):
    total = 0
    count = 0
    with path.open("rb") as stream:
        while line := stream.readline(MAX_LINE + 1):
            total += len(line)
            count += 1
            if len(line) > MAX_LINE or total > MAX_BYTES or count > 100000:
                raise ValueError
            case = json.loads(line.decode("utf-8"), object_pairs_hook=unique_object)
            if type(case) is not dict or case.keys() != {"text", "flagged"}:
                raise ValueError
            text, label = case["text"], case["flagged"]
            if type(text) is not str or type(label) is not bool or len(text.encode()) > 8192:
                raise ValueError
            yield fingerprint(text), label, line
    if not count:
        raise ValueError


def prepare(holdout, excluded, minimum):
    # Send only the bytes we inspected. Keep fingerprints in memory, never in reports.
    if not 1 <= minimum <= 50000:
        raise ValueError
    seen = set()
    counts = [0, 0]
    samples = bytearray()
    for key, label, line in rows(holdout):
        if key in seen:
            raise ValueError
        seen.add(key)
        counts[label] += 1
        samples.extend(line)
    if min(counts) < minimum:
        raise ValueError
    for path in excluded:
        if any(key in seen for key, _, _ in rows(path)):
            raise ValueError
    return bytes(samples), counts


def assess(metrics, counts, *, max_fp, max_fn, max_incomplete):
    validate(metrics)
    if not metrics["tier1"] or not metrics["preRedact"] or metrics["count"] != sum(counts):
        raise ValueError
    benign, positive = counts
    held_benign = benign - metrics["tn"] - metrics["fp"]
    held_positive = positive - metrics["tp"] - metrics["fn"]
    if min(held_benign, held_positive) < 0 or min(max_fp, max_fn, max_incomplete) < 0:
        raise ValueError
    passed = (
        metrics["tn"] > 0
        and metrics["tp"] > 0
        and metrics["fp"] <= max_fp
        and metrics["fn"] <= max_fn
        and metrics["incomplete"] <= max_incomplete
    )
    return dict(
        schemaVersion=1,
        scope="localHoldout",
        passed=passed,
        benign=benign,
        positive=positive,
        heldBenign=held_benign,
        heldPositive=held_positive,
        limits=dict(falsePositives=max_fp, misses=max_fn, incomplete=max_incomplete),
        metrics=metrics,
    )


def evaluate(model, samples, counts, args):
    result = subprocess.run(
        [RUNNER, model, args.gguf or "-", "cpu", "true"],
        input=samples,
        capture_output=True,
        timeout=3600,
        check=True,
    )
    metrics = json.loads(result.stdout, object_pairs_hook=unique_object)
    if metrics["requestedLlm"] != ("cpu" if args.gguf else "disabled"):
        raise ValueError
    return assess(
        metrics,
        counts,
        max_fp=args.max_fp,
        max_fn=args.max_fn,
        max_incomplete=args.max_incomplete,
    )


def compare(baseline, candidate):
    """Keep the original absolute budgets even when a baseline performs poorly."""
    old, new = baseline["metrics"], candidate["metrics"]
    if (baseline["benign"], baseline["positive"], old["requestedLlm"]) != (
        candidate["benign"],
        candidate["positive"],
        new["requestedLlm"],
    ):
        raise ValueError
    improved = (
        new["tp"] > old["tp"]
        and new["fn"] <= old["fn"]
        and new["fp"] <= old["fp"]
        and candidate["heldBenign"] <= baseline["heldBenign"]
        and candidate["heldPositive"] <= baseline["heldPositive"]
    )
    return dict(
        candidate,
        baseline=old,
        recallImprovedWithoutRegression=improved,
        passed=candidate["passed"] and improved,
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("model", type=Path)
    parser.add_argument("holdout", type=Path)
    parser.add_argument("--training", type=Path, required=True)
    parser.add_argument("--calibration", type=Path, required=True)
    parser.add_argument("--development", type=Path, action="append", required=True)
    parser.add_argument("--gguf", type=Path)
    parser.add_argument(
        "--baseline",
        type=Path,
        help="Require higher recall without extra false positives or holds per class",
    )
    parser.add_argument("--min-per-class", type=int, required=True)
    parser.add_argument("--max-fp", type=int, required=True)
    parser.add_argument("--max-fn", type=int, required=True)
    parser.add_argument("--max-incomplete", type=int, required=True)
    args = parser.parse_args()
    try:
        if min(args.max_fp, args.max_fn, args.max_incomplete) < 0:
            raise ValueError
        samples, counts = prepare(
            args.holdout,
            [args.training, args.calibration, *args.development],
            args.min_per_class,
        )
        report = evaluate(args.model, samples, counts, args)
        if args.baseline:
            baseline = evaluate(args.baseline, samples, counts, args)
            report = compare(baseline, report)
    except (OSError, ValueError, KeyError, TypeError, RecursionError, subprocess.SubprocessError):
        raise SystemExit(
            "Invalid or overlapping inputs, insufficient examples, or benchmark failure"
        ) from None
    print(json.dumps(report, sort_keys=True))
    if not report["passed"]:
        raise SystemExit(1)


if __name__ == "__main__":
    main()
