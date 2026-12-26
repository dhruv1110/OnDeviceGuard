"""Prepare pinned prompt-injection research splits locally. No network or row output on stdout."""

import argparse
import csv
import hashlib
import io
import json
import random
import re
import unicodedata
from collections import Counter, defaultdict
from pathlib import Path

if __package__:
    from .holdout import MAX_BYTES, rows
else:
    from holdout import MAX_BYTES, rows

# Byte-for-byte source snapshots, not fingerprints of individual prompts.
PINS = {
    "source.csv": "d2d765eb3ae9d9d3748f4bd8a3554db5682ed0bee1e038d0e4470cf89b59a0a6",
    "reserve.jsonl": "d8e0200ca3bcbdcd6d106771c9a7102ea4971f4207f5ea983a257ed38ba49471",
    "reserved.csv": "1bdcd6216e6b705c9d188bbf774625d9efb02e7f808d0374adc929fbfa3229eb",
    "shield.json": "526207c2485829d9961407011d7f4cd929569e7f285dc8396b3f385e0608bc70",
}


def group_key(text):
    """Group punctuation, spacing and decimal variants across all sources."""
    normalized = unicodedata.normalize("NFKC", text).casefold()
    key = re.sub(r"\d+", "#", "".join(c for c in normalized if c.isalnum()))
    return hashlib.sha256(key.encode()).digest()


def read_source(root, name):
    with (root / name).open("rb") as file:
        raw = file.read(MAX_BYTES + 1)
    if len(raw) > MAX_BYTES or hashlib.sha256(raw).hexdigest() != PINS[name]:
        raise ValueError
    if name.endswith(".csv"):
        return csv.DictReader(io.StringIO(raw.decode("utf-8"), newline=""))
    if name.endswith(".jsonl"):
        return map(json.loads, raw.splitlines())
    return json.loads(raw)


def screen(records, prior, field):
    accepted = []
    counts = Counter()
    local = set()
    for row in records:
        text, label = row[field], row["label"]
        if str(label) not in ("0", "1") or type(text) is not str:
            raise ValueError
        if len(text.encode()) > 8192:
            counts["oversize"] += 1
        elif len(text.strip().encode()) < 3:
            counts["short"] += 1
        elif (key := group_key(text)) in prior:
            counts["overlap"] += 1
        elif key in local:
            counts["withinSource"] += 1
        else:
            local.add(key)
            accepted.append((dict(text=text, flagged=bool(int(label))), row.get("language")))
    prior.update(local)
    return accepted, dict(counts)


def split_training(records):
    groups = defaultdict(list)
    for row, language in records:
        groups[language, row["flagged"]].append(row)
    rng = random.Random(20261226)
    result = defaultdict(list)
    for (language, _), group in sorted(groups.items()):
        rng.shuffle(group)
        n = len(group) // 10
        if not n:
            raise ValueError
        for name, part in (
            ("extra-validation", group[:n]),
            ("extra-calibration", group[n : 2 * n]),
            ("extra-train", group[2 * n :]),
        ):
            result[name].extend(part)
            if language == "en":
                result["english-" + name].extend(part)
    return result


def prepare(root, excluded, output):
    # Give existing training and historical regressions priority over all
    # incoming rows. Never split the same normalized family across sources.
    prior = {group_key(json.loads(line)["text"]) for path in excluded for _, _, line in rows(path)}
    report = {}
    splits = {}
    for name, split, field in (
        ("source.csv", None, "text"),
        ("reserve.jsonl", "independent", "text"),
        ("reserved.csv", "multilingual", "text"),
        ("shield.json", "shield", "prompt"),
    ):
        data, dropped = screen(read_source(root, name), prior, field)
        report[name] = dict(sourceDigest=PINS[name], excluded=dropped)
        if split:
            splits[split] = [row for row, _ in data]
        else:
            splits.update(split_training(data))

    output.mkdir(mode=0o700, parents=True, exist_ok=False)
    for name, records in splits.items():
        path = output / (name + ".jsonl")
        positives = sum(row["flagged"] for row in records)
        if not 0 < positives < len(records):
            raise ValueError
        with path.open("xb") as file:
            for record in records:
                file.write((json.dumps(record, ensure_ascii=False) + "\n").encode())
        report[name] = dict(
            positive=positives,
            benign=len(records) - positives,
            digest=hashlib.sha256(path.read_bytes()).hexdigest(),
        )
    with (output / "manifest.json").open("x") as file:
        json.dump(report, file, sort_keys=True, indent=2)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--exclude", action="append", required=True, type=Path)
    args = parser.parse_args()
    try:
        prepare(args.source, args.exclude, args.output)
    except (ValueError, OSError, KeyError, TypeError, RecursionError, csv.Error):
        raise SystemExit(
            "Invalid source, overlapping inputs, insufficient data or output unavailable"
        ) from None


if __name__ == "__main__":
    main()
