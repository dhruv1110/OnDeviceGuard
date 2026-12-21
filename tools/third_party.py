#!/usr/bin/env python3
"""Export checked cross-ecosystem provenance, licenses, covered sources and SBOM."""

import argparse

from compliance import collect, verify_compliance_manifest

if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--record-pins",
        action="store_true",
        help="Record reviewed new upstream notice URLs; existing hash changes still fail.",
    )
    parser.add_argument(
        "--write-manifest",
        action="store_true",
        help="Write cross-job compliance-manifest.json outside artifacts/compliance.",
    )
    parser.add_argument(
        "--verify-manifest",
        action="store_true",
        help="Verify a downloaded compliance bundle against compliance-manifest.json and stage notices.",
    )
    parser.add_argument(
        "--no-check-attempt",
        action="store_true",
        help="Skip CI run-attempt matching when verifying a compliance bundle across workflows.",
    )
    args = parser.parse_args()
    if args.verify_manifest:
        verify_compliance_manifest(check_attempt=not args.no_check_attempt, stage=True)
        print("Compliance bundle manifest verified and notices staged.")
    else:
        collect(args.record_pins, write_manifest=args.write_manifest)
