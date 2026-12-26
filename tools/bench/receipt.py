"""Produce detached, signed aggregate GuardBench host measurements. No SDK release authority."""

import argparse
import datetime as dt
import hashlib
import json
import platform
import resource
import subprocess
import sys
from pathlib import Path

COUNTS = {"count", "tp", "tn", "fp", "fn", "incomplete", "escalations", "p50Us", "p95Us"}
RUNNER = Path("target/release/examples/guardbench")
ADAPTER = Path(".local/bench/llama_score")


def validate(metrics):
    if set(metrics) != COUNTS | {
        "schemaVersion",
        "arch",
        "platform",
        "preRedact",
        "tier1",
        "requestedLlm",
    }:
        raise ValueError
    if any(type(metrics[key]) is not int or metrics[key] < 0 for key in COUNTS):
        raise ValueError
    if (
        type(metrics["schemaVersion"]) is not int
        or metrics["schemaVersion"] != 1
        or metrics["platform"] not in {"macos", "linux"}
        or metrics["arch"] not in {"aarch64", "x86_64"}
        or type(metrics["preRedact"]) is not bool
        or type(metrics["tier1"]) is not bool
        or metrics["requestedLlm"] not in {"cpu", "gpu", "disabled"}
        or not 0 < metrics["count"] <= 100000
        or metrics["escalations"] > metrics["count"]
        or metrics["p50Us"] > metrics["p95Us"]
        or sum(metrics[key] for key in ("tp", "tn", "fp", "fn", "incomplete")) != metrics["count"]
    ):
        raise ValueError


def digest(path):
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def execute(args):
    files = {"runner": RUNNER}
    if args.model:
        files["classifier"] = args.model
    if args.gguf:
        files.update(adapter=ADAPTER, gguf=args.gguf)
    before = {k: digest(v) for k, v in files.items()}
    cmd = [
        RUNNER,
        args.model or "-",
        args.gguf or "-",
        args.device,
        "false" if args.raw else "true",
    ]
    with args.dataset.open("rb") as data:
        result = subprocess.run(cmd, stdin=data, capture_output=True, timeout=3600, check=True)
    metrics = json.loads(result.stdout)
    validate(metrics)
    if (
        metrics["platform"] != {"Darwin": "macos", "Linux": "linux"}[platform.system()]
        or metrics["arch"]
        != {"arm64": "aarch64", "aarch64": "aarch64", "x86_64": "x86_64"}[platform.machine()]
        or metrics["tier1"] != bool(args.model)
        or metrics["preRedact"] == args.raw
        or metrics["requestedLlm"] != (args.device if args.gguf else "disabled")
        or before != {k: digest(v) for k, v in files.items()}
    ):
        raise ValueError
    rss = resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss
    receipt = dict(
        schemaVersion=1,
        scope="hostBenchmark",
        checkedAt=dt.datetime.now(dt.timezone.utc).isoformat(),
        binaries=before,
        childMaxRssBytes=rss if sys.platform == "darwin" else rss * 1024,
        metrics=metrics,
    )
    return (json.dumps(receipt, sort_keys=True, separators=(",", ":")) + "\n").encode()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("dataset", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--model", type=Path)
    parser.add_argument("--gguf", type=Path)
    parser.add_argument("--device", choices=["cpu", "gpu"], default="cpu")
    parser.add_argument(
        "--raw", action="store_true", help="Disable pre-redaction for approved synthetic ablations"
    )
    parser.add_argument(
        "--sign-key", type=Path, help="Dedicated benchmark key, never a release key"
    )
    args = parser.parse_args()
    try:
        payload = execute(args)
        if args.sign_key:
            signature = subprocess.run(
                ["openssl", "dgst", "-sha256", "-sign", args.sign_key],
                input=payload,
                check=True,
                capture_output=True,
            ).stdout
        with args.output.open("xb") as out:
            out.write(payload)
        if args.sign_key:
            with Path(str(args.output) + ".sig").open("xb") as out:
                out.write(signature)
    except (OSError, subprocess.SubprocessError, ValueError, KeyError, TypeError):
        raise SystemExit("Benchmark receipt failed") from None


if __name__ == "__main__":
    main()
