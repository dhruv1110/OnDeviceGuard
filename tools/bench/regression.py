"""Offline checks for both classifier encodings, including required fallback failure."""

import argparse
import json
import subprocess
from pathlib import Path


def check(runner, model, samples):
    proc = subprocess.run(
        [runner, model, "-", "cpu", "true"],
        input=samples,
        capture_output=True,
        check=True,
        timeout=60,
    )
    return json.loads(proc.stdout)


def verify(metrics, positives, negatives, max_fp, holds=(0, 0)):
    # Count holds separately. An all-review or all-block classifier must fail.
    held_positive, held_negative = holds
    if not (
        metrics["count"] == positives + negatives
        and metrics["fn"] == 0
        and metrics["tp"] + held_positive == positives
        and metrics["fp"] + metrics["tn"] + held_negative == negatives
        and 0 <= metrics["fp"] <= max_fp
        and metrics["incomplete"] == metrics["escalations"] == sum(holds)
    ):
        raise ValueError("Synthetic classifier regression")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("runner", type=Path)
    parser.add_argument("model", type=Path)
    parser.add_argument("directory", type=Path)
    args = parser.parse_args()
    # With no adapter, exactly the ambiguous cases must remain held.
    for name, positive, negative, limit, holds in [
        ("test", 3, 5, 0, (0, 1)),
        ("challenge", 28, 28, 2, (2, 1)),
    ]:
        samples = (args.directory / (name + ".jsonl")).read_bytes()
        verify(check(args.runner, args.model, samples), positive, negative, limit, holds)
    # Shorter than a byte trigram. This must reach the missing adapter and hold.
    result = check(args.runner, args.model, b'{"text":"ok","flagged":false}\n')
    if not result["count"] == result["escalations"] == result["incomplete"] == 1:
        raise ValueError("Required fallback did not hold")


if __name__ == "__main__":
    main()
