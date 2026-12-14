"""Scaffold a new official composition of existing pinned detectors and packs."""

import argparse
import json
import re

from pack_catalog import SOURCE


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("id", help="New group.member@v<revision>")
    parser.add_argument("--detector", action="append", default=[])
    parser.add_argument("--include", action="append", default=[])
    args = parser.parse_args()
    catalog = json.loads(SOURCE.read_text())
    packs = {row["id"] for row in catalog["packs"]}
    detectors = {row["id"] for row in catalog["detectors"] if row["algorithm"] != "custom"}
    if not re.fullmatch(r"[a-z][A-Za-z0-9]*\.[a-z][A-Za-z0-9]*@v[1-9][0-9]*", args.id):
        parser.error("Use group.member@v<revision> with a positive revision.")
    if args.id in packs or not (args.detector or args.include):
        parser.error("Select an unused revision and at least one member.")
    if set(args.detector) - detectors or set(args.include) - packs:
        parser.error("Use exact registered pack and detector IDs.")
    catalog["packs"].append(
        {
            "id": args.id,
            "detectors": list(dict.fromkeys(args.detector)),
            "includes": list(dict.fromkeys(args.include)),
        }
    )
    SOURCE.write_text(json.dumps(catalog, indent=2, ensure_ascii=False) + "\n")
    print("Review the catalogue addition and add synthetic cases before recording its revision.")


if __name__ == "__main__":
    main()
