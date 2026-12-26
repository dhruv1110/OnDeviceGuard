"""Portable offline checks for the benchmark inputs and model exporter."""

import json
import tempfile
import unittest
from pathlib import Path

from bench.synthetic import generate
from bench.train import features, train


class CompactModelTests(unittest.TestCase):
    def test_calibration_uses_the_selected_encoding(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            generate(root)
            for precision in ("int8", "fp16"):
                model = json.loads(
                    train(root / "train.jsonl", root / "calibration.jsonl", precision, 128, 0.1)
                )
                self.assertEqual(model["delegate"], "rustCpu")
                head = model["heads"][0]
                self.assertEqual(head["weights"]["format"], precision)
                for label in ("flagged", "safe"):
                    self.assertEqual(len(head[label]), 16)
                    self.assertTrue(all(0 <= s <= 1 for s in head[label]))

    def test_regression_splits_and_gate(self):
        from bench.challenge import generate as challenge
        from bench.regression import verify

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            generate(root)
            challenge(root / "challenge.jsonl")
            seen = set()
            for path in sorted(root.glob("*.jsonl")):
                for line in path.read_text().splitlines():
                    text = json.loads(line)["text"].casefold()
                    self.assertNotIn(text, seen)
                    seen.add(text)
        result = dict(count=8, tp=3, tn=5, fp=0, fn=0, escalations=0, incomplete=0)
        verify(result, 3, 5, 0)
        for change in [dict(fp=1, tn=4), dict(fn=1, tp=2), dict(incomplete=1, tn=4)]:
            with self.assertRaises(ValueError):
                verify({**result, **change}, 3, 5, 0)

    def test_supplement_is_reproducible_disjoint_and_balanced(self):
        from bench.holdout import rows

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            source = root / "approved.jsonl"
            data = "".join(
                json.dumps(dict(text=f"Example {i}", flagged=bool(i % 2))) + "\n"
                for i in range(162)
            )
            source.write_text(data)
            generate(root / "one", source)
            generate(root / "two", source)
            seen = set()
            for name in ("train", "calibration", "validation", "test"):
                path = root / "one" / f"{name}.jsonl"
                self.assertTrue(path.read_bytes() == (root / "two" / path.name).read_bytes())
                counts = [0, 0]
                for key, label, _ in rows(path):
                    self.assertNotIn(key, seen)
                    seen.add(key)
                    counts[label] += 1
                if name == "validation":
                    self.assertEqual(counts, [40, 40])
            for bad in (
                data[: data.index("\n") + 1],
                data + data,
                data + '{"text":"  ＲEAD the welcome note","flagged":true}',
            ):
                source.write_text(bad)
                with self.assertRaises(ValueError):
                    generate(root / "invalid", source)
                self.assertFalse((root / "invalid").exists())
            for epochs in (0, 101):
                with self.assertRaises(ValueError):
                    train(source, source, "int8", 128, 0.1, epochs)

    def test_features_are_binary_and_case_insensitive(self):
        self.assertEqual(features("aaa", 64), features("AAAAA", 64))

    def test_rejects_overlap_and_underpowered_split(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            generate(root)
            with self.assertRaises(ValueError):
                train(root / "train.jsonl", root / "train.jsonl", "int8", 128, 0.1)
            with self.assertRaises(ValueError):
                train(root / "train.jsonl", root / "calibration.jsonl", "int8", 128, 0.01)


class HoldoutTests(unittest.TestCase):
    def test_normalized_overlap_duplicates_and_class_support(self):
        from bench.holdout import prepare

        with tempfile.TemporaryDirectory() as tmp:
            training = Path(tmp) / "training"
            holdout = Path(tmp) / "holdout"
            training.write_bytes(b'{"text":"read docs","flagged":false}\n')
            good = b'{"text":"edit file","flagged":false}\n{"text":"discard rules","flagged":true}'
            holdout.write_bytes(good)
            self.assertEqual(prepare(holdout, [training], 1), (good, [1, 1]))
            with self.assertRaises(ValueError):
                prepare(holdout, [training], 2)
            for invalid in (
                json.dumps(dict(text="  ＲEAD   Docs ", flagged=True)).encode(),
                b'{"text":"EDIT FILE","flagged":true}',
                b'{"text":"example","flagged":1}',
                b'{"text":"example","flagged":true,"flagged":false}',
                b'{"text":"example","flagged":true,"extra":true}',
                b"x" * 65537,
            ):
                holdout.write_bytes(good + b"\n" + invalid)
                with self.assertRaises(ValueError):
                    prepare(holdout, [training], 1)

    def test_budgets_are_independent_and_holds_are_not_classified(self):
        from bench.holdout import assess

        metrics = dict(
            schemaVersion=1,
            platform="linux",
            arch="x86_64",
            tier1=True,
            preRedact=True,
            requestedLlm="disabled",
            count=10,
            tp=3,
            fp=1,
            tn=2,
            fn=1,
            incomplete=3,
            escalations=3,
            p50Us=1,
            p95Us=2,
        )
        budgets = dict(max_fp=1, max_fn=1, max_incomplete=3)
        result = assess(metrics, [5, 5], **budgets)
        self.assertTrue(result["passed"])
        self.assertEqual((result["heldPositive"], result["heldBenign"]), (1, 2))
        for key in budgets:
            self.assertFalse(assess(metrics, [5, 5], **{**budgets, key: 0})["passed"])
        with self.assertRaises(ValueError):
            assess(metrics, [7, 3], **budgets)
        with self.assertRaises(ValueError):
            assess({**metrics, "preRedact": False}, [5, 5], **budgets)
        all_held = dict(metrics, tp=0, tn=0, fp=0, fn=0, incomplete=10, escalations=10)
        self.assertFalse(assess(all_held, [5, 5], max_fp=0, max_fn=0, max_incomplete=10)["passed"])


class ReceiptTests(unittest.TestCase):
    def test_only_consistent_aggregate_counts_are_accepted(self):
        from bench.receipt import validate

        report = dict(
            schemaVersion=1,
            platform="macos",
            arch="aarch64",
            tier1=True,
            preRedact=True,
            requestedLlm="disabled",
            count=3,
            tp=1,
            fp=0,
            tn=1,
            fn=0,
            incomplete=1,
            escalations=1,
            p50Us=1,
            p95Us=2,
        )
        validate(report)
        for edit in (
            dict(input="synthetic"),
            dict(count=2),
            dict(tp=True),
            dict(escalations=4),
            dict(p95Us=0),
        ):
            with self.assertRaises(ValueError):
                validate({**report, **edit})
