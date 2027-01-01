"""Reproduce the fixed English spelling model without reading any user data."""

import hashlib
import json
import re
import unittest
from pathlib import Path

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
