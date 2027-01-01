import json
import tempfile
import unittest
from pathlib import Path

from check_dartdoc import check, coverage


def item(name, doc="description", parent=None):
    entry = dict(name=name, href=name + "/", qualifiedName=name, desc=doc)
    if parent:
        entry["enclosedBy"] = {"href": parent + "/"}
    return entry


class DartdocTests(unittest.TestCase):
    def test_counts_exported_members_and_omits_common_object_members(self):
        entries = [
            item("Guard"),
            item("Guard", "", "Guard"),
            item("toString", "", "Guard"),
            item("encode", "", "Guard"),
            item("other"),
            item("other", ""),
        ]
        self.assertEqual(coverage(entries), (2, ["Guard.encode"]))

    def test_threshold_and_invalid_indexes(self):
        with tempfile.TemporaryDirectory() as folder:
            index = Path(folder) / "index.json"
            entries = [
                item("ondevice_guard"),
                item("testing"),
                *(item(str(n)) for n in range(7)),
                item("missing", ""),
            ]
            index.write_text(json.dumps(entries))
            self.assertEqual(check(index), 0)
            index.write_text(json.dumps(entries + [item("extra", "")]))
            self.assertEqual(check(index), 1)
            for invalid in [[], {}, [{}], [item("testing")]]:
                index.write_text(json.dumps(invalid))
                with self.assertRaises(ValueError):
                    check(index)
