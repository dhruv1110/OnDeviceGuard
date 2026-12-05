#!/usr/bin/env python3
"""Stage the tracked notice asset for Flutter source tests, without release inputs."""

import argparse
import pathlib
import shutil

ROOT = pathlib.Path(__file__).resolve().parents[1]


def prepare(root=ROOT):
    root = pathlib.Path(root).resolve()
    source = root / "generated/ThirdPartyNotices.txt"
    destination = root / "packages/ondevice_guard/THIRD_PARTY_NOTICES.txt"
    if not source.is_file() or source.resolve() != source:
        raise ValueError("The tracked third-party notice file is missing or unsafe")
    if destination.resolve() != destination:
        raise ValueError("The Flutter source-test asset destination is unsafe")
    destination.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(source, destination)
    print("Staged the notice asset for Flutter source tests; no release inputs prepared.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.parse_args()
    prepare()


if __name__ == "__main__":
    main()
