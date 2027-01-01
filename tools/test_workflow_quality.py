"""Check the external evaluation boundary and staged SDK identity."""

import io
import json
import tempfile
import unittest
import xml.etree.ElementTree as ET
import zipfile
from pathlib import Path
from subprocess import CompletedProcess
from unittest.mock import patch

from prepare_release import verify_maven_identity
from quality_matrix import compare_phone, evaluate, prepare


class QualityTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)

    def dataset(self, text, refs=None):
        path = self.folder / "data.json"
        path.write_text(
            json.dumps(
                [
                    {
                        "language": "France",
                        "generated_text": text,
                        "pii_spans": json.dumps(refs or []),
                    }
                ]
            )
        )
        return [path]

    def test_offsets_and_overlap(self):
        paths = self.dataset("😀 a@b.co", [dict(start=2, end=8, label="email")])
        groups, seen, _, _ = prepare(paths, set())
        self.assertEqual(groups["email", "French"][0]["spans"], [[5, 11]])
        other = self.dataset("😀  A@B.CO ")
        groups, _, skipped, _ = prepare(other, seen)
        self.assertFalse(groups)
        self.assertEqual(skipped["duplicate"], 1)
        with self.assertRaises(ValueError):
            prepare(self.dataset("x", [dict(start=0, end=2, label="email")]), set())

    @patch("quality_matrix.subprocess.run")
    def test_small_or_reused_splits_cannot_pass_or_echo(self, run):
        paths = self.dataset("test-only")
        for excluded in [paths, []]:
            report = evaluate(paths, excluded, 1, "runner")
            self.assertFalse(report["passed"])
            self.assertNotIn("test-only", json.dumps(report))
        run.assert_not_called()

    @patch("quality_matrix.subprocess.run")
    def test_phone_comparison_uses_identical_rows_and_preserves_failures(self, run):
        paths = self.dataset("202.555.0104", [dict(start=0, end=12, label="phone_number")])
        path = paths[0]
        rows = json.loads(path.read_text())
        rows.append({**rows[0], "generated_text": "safe", "pii_spans": "[]"})
        path.write_text(json.dumps(rows))
        run.return_value.returncode = 1
        run.return_value.stdout = json.dumps(dict(positive=1, benign=1, passed=False))
        for revision in ("v1", "v2"):
            report = evaluate(paths, [], 1, "runner", phone_version=revision)
            self.assertFalse(report["passed"])
            self.assertEqual(
                run.call_args.args[0],
                ["runner", "contact.phone@" + revision, "phoneNumber@" + revision, "1"],
            )
        self.assertEqual(
            run.call_args_list[0].kwargs["input"], run.call_args_list[1].kwargs["input"]
        )

    @patch("quality_matrix.subprocess.run")
    def test_phone_latency_comparison_preserves_failed_gate_and_rejects_drift(self, run):
        rows = [{"text": "202.555.0104", "spans": [[0, 12]]}, {"text": "safe", "spans": []}]
        args = (rows, ("contact.phone@v2", "phoneNumber@v2"), 1, "old", "new")

        def result(latency, misses=1, incomplete=0):
            metrics = dict(
                positive=1,
                benign=1,
                misses=misses,
                incomplete=incomplete,
                passed=False,
                p95Us=latency,
            )
            return CompletedProcess([], 1, json.dumps(metrics))

        run.side_effect = [result(30), result(10), result(12), result(32)] * 5
        report = compare_phone(*args)
        self.assertEqual(report["medianP95Us"], {"before": 31, "after": 11})
        self.assertFalse(report["passed"])
        self.assertEqual(
            [c.args[0][0] for c in run.call_args_list], ["old", "new", "new", "old"] * 5
        )
        self.assertEqual(len({c.kwargs["input"] for c in run.call_args_list}), 1)
        self.assertNotIn("202.555", json.dumps(report))
        for bad in [result(0, misses=0), result(0, incomplete=1), result(-1)]:
            run.side_effect = [result(10), bad]
            with self.assertRaises(ValueError):
                compare_phone(*args)
        with self.assertRaises(ValueError):
            compare_phone(rows[:1], *args[1:])

    def test_maven_source_and_coordinate_drift(self):
        file = self.folder / "generated/io/github/dhruv1110/ondeviceguard/ondevice_guard.kt"
        file.parent.mkdir(parents=True)
        file.write_bytes(b"api")
        pom = ET.fromstring(
            '<project xmlns="http://maven.apache.org/POM/4.0.0"><groupId>io.github.dhruv1110</groupId><artifactId>ondevice-guard</artifactId><version>1.0.0</version></project>'
        )
        with zipfile.ZipFile(io.BytesIO(), "w") as jar:
            jar.writestr(file.name, b"api")
            verify_maven_identity(pom, "1.0.0", jar, self.folder)
            with self.assertRaises(ValueError):
                verify_maven_identity(pom, "1.0.1", jar, self.folder)
            file.write_bytes(b"new")
            with self.assertRaises(ValueError):
                verify_maven_identity(pom, "1.0.0", jar, self.folder)
