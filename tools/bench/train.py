"""Fit a compact CPU head and calibrate after quantization on a disjoint split."""

import argparse
import json
import math
import random
import struct
from array import array
from pathlib import Path

if __package__:
    from .holdout import rows as checked_rows
else:
    from holdout import rows as checked_rows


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
    for key, label, line in checked_rows(path):
        text = json.loads(line)["text"]
        if len(text.encode()) < 3 or key in seen:
            raise ValueError
        seen.add(key)
        # All supported feature indices fit in 12 bits.
        result.append((array("H", features(text, width)), label))
    if {label for _, label in result} != {True, False}:
        raise ValueError
    return result


def fit(training, width, epochs, seed, recall):
    weights = [0.0] * width
    bias = 0.0
    rng = random.Random(seed)
    totals = [0.0] * width
    total_bias = 0.0
    for epoch in range(epochs):
        rng.shuffle(training)
        for active, label in training:
            delta = (label - probability(weights, bias, active)) * 0.2 / math.sqrt(epoch + 1)
            if recall:
                # Cap the influence of long messages without changing the deployed features.
                delta *= min(1.0, math.sqrt(40 / len(active)))
                if label:
                    delta *= 3
            bias += delta
            for j in active:
                weights[j] += delta
        if recall and epoch >= epochs // 2:
            for i, value in enumerate(weights):
                totals[i] += value
            total_bias += bias
    if recall:
        count = epochs - epochs // 2
        return [value / count for value in totals], total_bias / count
    return weights, bias


def adapt(weights, bias, supplement):
    """Fine-tune an existing fit without replacing the original feature prior."""
    # Fit three replicas starting at the same reference. Average the last
    # two epochs in each and retain 20% of the mean change. The multiplier
    # and update schedule are fixed before any blind evaluation.
    totals = [0.0] * len(weights)
    intercept = 0.0
    for seed in (42, 43, 44):
        rng = random.Random(seed)
        ordered = supplement.copy()
        current = weights.copy()
        offset = bias
        for epoch in range(3):
            rng.shuffle(ordered)
            for active, label in ordered:
                delta = (label - probability(current, offset, active)) * 0.01
                delta *= 1.0 if label else 0.5
                delta *= min(1.0, math.sqrt(40 / len(active)))
                offset += delta
                for i in active:
                    current[i] += delta
            if epoch >= 1:
                for i, value in enumerate(current):
                    totals[i] += value
                intercept += offset
    return (
        [w + (total / 6 - w) * 0.2 for w, total in zip(weights, totals)],
        bias + (intercept / 6 - bias) * 0.2,
    )


def sparse_weights(weights, training):
    # Favor trigrams supported by multiple training documents. Each feature
    # appears at most once per row. Never use calibration rows for selection.
    counts = [0] * len(weights)
    for active, _ in training:
        for index in active:
            counts[index] += 1
    adjusted = [w * ((n + 1) / 10) ** 0.25 for w, n in zip(weights, counts)]
    cutoff = sorted(map(abs, adjusted))[4 * len(weights) // 5]
    scale = max(max(map(abs, adjusted)) / 31, 1e-12)
    # Keep the strongest fifth, including ties. Round both encodings to
    # the same symmetric grid before the final format-specific calibration.
    return [round(x / scale) * scale if abs(x) >= cutoff else 0.0 for x in adjusted]


def train(
    train_file,
    calibration_file,
    precision,
    width,
    alpha,
    epochs=12,
    *,
    recall=False,
    sparse=False,
    adapt_file=None,
):
    if (
        precision not in ("int8", "fp16")
        or not 1 <= epochs <= 100
        or not 0 < alpha < 1
        or not 64 <= width <= 4096
        or width & (width - 1)
    ):
        raise ValueError
    seen = set()
    training = rows(train_file, seen, width)
    calibration = rows(calibration_file, seen, width)
    if adapt_file is not None and not sparse:
        raise ValueError
    supplement = rows(adapt_file, seen, width) if adapt_file is not None else None
    if recall or sparse:
        # Average logits, not probabilities. Export just one head, then quantize
        # and calibrate that exact head using the unchanged disjoint split.
        weights = [0.0] * width
        bias = 0.0
        for seed in (42, 43, 44):
            fitted, intercept = fit(training.copy(), width, epochs, seed, True)
            for i, value in enumerate(fitted):
                weights[i] += value
            bias += intercept
        weights = [value / 3 for value in weights]
        bias /= 3
    else:
        weights, bias = fit(training, width, epochs, 42, False)
    if supplement is not None:
        weights, bias = adapt(weights, bias, supplement)
    if sparse:
        # Keep document frequencies tied to the original training domain.
        weights = sparse_weights(weights, training)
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
    parser.add_argument("--epochs", type=int, default=12)
    parser.add_argument(
        "--recall",
        action="store_true",
        help="Average three positive-weighted fits before quantization",
    )
    parser.add_argument(
        "--sparse",
        action="store_true",
        help="Use recall training with frequency weighting and magnitude pruning",
    )
    parser.add_argument(
        "--adapt",
        type=Path,
        help="Additional disjoint training JSONL for conservative adaptation (requires --sparse)",
    )
    args = parser.parse_args()
    try:
        data = train(
            args.training,
            args.calibration,
            args.precision,
            args.width,
            args.alpha,
            args.epochs,
            recall=args.recall,
            sparse=args.sparse,
            adapt_file=args.adapt,
        )
        with args.output.open("x") as file:
            file.write(data)
    except (OSError, ValueError, TypeError, OverflowError, RecursionError):
        raise SystemExit("Training failed. Check split sizes, labels and output path.") from None


if __name__ == "__main__":
    main()
