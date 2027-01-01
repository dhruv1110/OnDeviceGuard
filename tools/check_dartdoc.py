"""Enforce 90% public Flutter API documentation on the generated dartdoc index."""

import json
import sys
from pathlib import Path


def coverage(entries):
    # Match Pana 0.23.20 lib/src/dartdoc/index_to_pubdata.dart. Includes the
    # public Pigeon and generated pack APIs, unlike a lint on authored files.
    if not isinstance(entries, list) or not entries:
        raise ValueError("Empty dartdoc index")
    ignored = {"toString", "noSuchMethod", "hashCode", "runtimeType"}
    parents = {}
    for entry in entries:
        if not isinstance(entry, dict) or not all(
            isinstance(entry.get(k), str) and entry[k] for k in ("name", "href", "qualifiedName")
        ):
            raise ValueError("Malformed dartdoc entry")
        if entry["name"] not in ignored:
            parents[entry["href"]] = entry["qualifiedName"]
    documented = set()
    pending = []
    for entry in entries:
        name = entry["name"]
        if name in ignored:
            continue
        parent = parents.get(entry.get("enclosedBy", {}).get("href"))
        symbol = f"{parent}.{name}" if parent else name
        description = entry.get("desc") or ""
        if not isinstance(description, str):
            raise ValueError("Malformed dartdoc description")
        if description.strip():
            documented.add(symbol)
        else:
            pending.append((symbol, parent, name))
    missing = [
        symbol
        for symbol, parent, name in pending
        if symbol not in documented and not (parent in documented and parent.split(".")[-1] == name)
    ]
    return len(documented), missing


def check(path):
    entries = json.loads(path.read_text())
    count, missing = coverage(entries)
    libraries = {e["qualifiedName"] for e in entries if "enclosedBy" not in e}
    if not {"ondevice_guard", "testing"} <= libraries:
        raise ValueError("Missing public Flutter library")
    total = count + len(missing)
    print(f"Dart API documentation: {count}/{total} ({count / total:.2%}), minimum 90%")
    if 10 * count < 9 * total:
        print("Missing documentation:", ", ".join(missing[:15]))
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(check(Path(sys.argv[1])))
