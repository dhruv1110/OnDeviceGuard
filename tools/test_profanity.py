"""Reproduce the fixed English spelling model without reading any user data."""

import hashlib
import json
import re
import unittest
from pathlib import Path

import train_lite
import train_profanity as model


class SpellingModelTests(unittest.TestCase):
    def test_pinned_weights_and_boundary_features(self):
        weights = model.OUTPUT.read_bytes()
        self.assertEqual(
            hashlib.sha256(weights).hexdigest(),
            "b386e07cf4a01337f11ec65e4a3da655129c768550e24adccd689a970c1d546e",
        )
        self.assertEqual(model.features("aaaa"), [28, 756, 757])
        self.assertEqual(model.features("zzzz"), [728, 19656, 19682])

    def test_synthetic_variant_slice_excludes_positive_training_words(self):
        path = Path(__file__).parent / "bench/profanity_eval.json"
        cases = json.loads(path.read_text())
        sentences = [s.casefold() for group in cases.values() for s in group]
        self.assertEqual(len(set(sentences)), 128)
        positive, negative = model.words()
        self.assertTrue(positive.isdisjoint(negative))
        self.assertEqual((len(positive), len(negative)), (1064, 3074))
        self.assertTrue(all(re.fullmatch("[a-z]+", w) for w in positive | negative))
        for text in cases["variant"]:
            self.assertTrue(positive.isdisjoint(re.findall("[a-z]+", text.lower())))

    def test_frozen_lite_v2_tables(self):
        self.assertEqual(
            hashlib.sha256(train_lite.OUT.read_bytes()).hexdigest(),
            "627dc336fd464a1c8da53dccc2c466bd0b812e6db1a1074bb395cc230d352a82",
        )
        self.assertEqual(train_lite.collapse("abbbccca"), "abca")
        self.assertEqual(train_lite.grams("abc"), [29, 786, 1539])
        self.assertEqual(train_lite.prefix_key("fuckmuppet"), train_lite.prefix_key("fuck"))
        self.assertNotEqual(train_lite.prefix_key("jackson"), train_lite.prefix_key("jackass"))

    def test_stress_families_are_unique_and_excluded_from_fitting(self):
        positive, negative = train_lite.dataset()
        self.assertTrue(positive.isdisjoint(negative))
        self.assertEqual((len(positive), len(negative)), (8607, 415833))
        path = Path(__file__).parent / "bench/lite_stress.json"
        data = json.loads(path.read_text())
        seen = set()
        for k in ("positive", "negative"):
            for root in data[k]:
                for suffix in data["suffix"]:
                    w = train_lite.collapse(root + suffix)
                    self.assertNotIn(w, seen)
                    self.assertNotIn(w, positive)
                    self.assertNotIn(w, negative)
                    seen.add(w)
        self.assertEqual(len(seen), 512)
