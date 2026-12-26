"""Fit a compact CPU head and calibrate after quantization on a disjoint split."""

import argparse
import json
import math
import random
import struct
from pathlib import Path


def features(text, width):
    raw = text.encode().lower()
    active = set()
    for i in range(len(raw) - 2):
        h = 2166136261
        for byte in raw[i : i + 3]:
            h = ((h ^ byte) * 16777619) & 0xFFFFFFFF
        active.add(h & (width - 1))
    return sorted(active)


def probability(weights, bias, indices):
    score = bias
    for index in indices:
        score += weights[index]
    return 1 / (1 + math.exp(-max(-40, min(40, score))))


def rows(path, seen, width):
    result = []
    with path.open("rb") as file:
        for line in file:
            if len(line) > 65536 or len(result) >= 100000:
                raise ValueError
            case = json.loads(line)
            if set(case) != {"text", "flagged"} or type(case["flagged"]) is not bool:
                raise ValueError
            text = case["text"]
            if not isinstance(text, str) or not 3 <= len(text.encode()) <= 8192 or text in seen:
                raise ValueError
            seen.add(text)
            result.append((features(text, width), case["flagged"]))
    if {label for _, label in result} != {True, False}:
        raise ValueError
    return result


def train(train_file, calibration_file, precision, width, alpha):
    if (
        precision not in ("int8", "fp16")
        or not 0 < alpha < 1
        or not 64 <= width <= 4096
        or width & (width - 1)
    ):
        raise ValueError
    seen = set()
    training = rows(train_file, seen, width)
    calibration = rows(calibration_file, seen, width)
    weights = [0.0] * width
    bias = 0.0
    rng = random.Random(42)
    for epoch in range(12):
        rng.shuffle(training)
        for active, label in training:
            delta = (label - probability(weights, bias, active)) * 0.2 / math.sqrt(epoch + 1)
            bias += delta
            for j in active:
                weights[j] += delta
    if precision == "int8":
        scale = max(max(map(abs, weights)) / 127, 1e-12)
        codes = [round(x / scale) for x in weights]
        encoded = dict(format=precision, values=codes, scale=scale)
        weights = [x * scale for x in codes]
    else:
        halves = [struct.pack(">e", x) for x in weights]
        encoded = dict(format=precision, bits=[int.from_bytes(x, "big") for x in halves])
        weights = [struct.unpack(">e", x)[0] for x in halves]
    head = dict(category="promptInjection", weights=encoded, bias=bias, safe=[], flagged=[])
    for active, label in calibration:
        p = probability(weights, bias, active)
        head["flagged" if label else "safe"].append(1 - p if label else p)
    for key in ("safe", "flagged"):
        head[key].sort()
        if len(head[key]) > 4096 or (len(head[key]) + 1) * alpha < 1:
            raise ValueError
    output = json.dumps(
        dict(version=1, delegate="rustCpu", alpha=alpha, width=width, heads=[head]),
        separators=(",", ":"),
        allow_nan=False,
    )
    if len(output) > 262144:
        raise ValueError
    return output


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("training", type=Path)
    parser.add_argument("calibration", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--precision", choices=["int8", "fp16"], default="int8")
    parser.add_argument("--width", type=int, default=1024)
    parser.add_argument("--alpha", type=float, default=0.1)
    args = parser.parse_args()
    try:
        data = train(args.training, args.calibration, args.precision, args.width, args.alpha)
        with args.output.open("x") as file:
            file.write(data)
    except (OSError, ValueError, TypeError, OverflowError, RecursionError):
        raise SystemExit("Training failed. Check split sizes, labels and output path.") from None


if __name__ == "__main__":
    main()
