#!/usr/bin/env python3
"""Export checked cross-ecosystem provenance, licenses, covered sources and SBOM."""

import argparse

from compliance import collect

if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--record-pins",
        action="store_true",
        help="Record reviewed new upstream notice URLs; existing hash changes still fail.",
    )
    args = parser.parse_args()
    collect(args.record_pins)
