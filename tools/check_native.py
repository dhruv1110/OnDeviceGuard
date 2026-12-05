#!/usr/bin/env python3
"""Reject unsupported ABIs, unaligned 64-bit ELF LOAD segments and stored APK libs.
Runs on final APK/AAR files, including transitive native dependencies such as JNA.
"""

import argparse
import hashlib
import json
import pathlib
import struct
import zipfile


def check(path):
    entries = []
    errors = []
    with zipfile.ZipFile(path) as z:
        for info in z.infolist():
            if not info.filename.endswith(".so"):
                continue
            data = z.read(info)
            abi = info.filename.split("/")[-2]
            if abi not in ["arm64-v8a", "x86_64"]:
                errors.append(info.filename + ": unsupported ABI")
            if data[:5] != b"\x7fELF\x02":
                errors.append(info.filename + ": expected 64-bit ELF")
                continue
            if data[5] != 1:
                errors.append(info.filename + ": expected little-endian ELF")
                continue
            phoff = struct.unpack_from("<Q", data, 32)[0]
            phentsize, phnum = struct.unpack_from("<HH", data, 54)
            alignments = []
            for i in range(phnum):
                kind, flags, offset, vaddr, paddr, filesz, memsz, align = struct.unpack_from(
                    "<IIQQQQQQ", data, phoff + i * phentsize
                )
                if kind == 1:
                    alignments.append(align)
                    if align < 16384 or (offset - vaddr) % 16384:
                        errors.append(info.filename + ": LOAD alignment <16 KB or incongruent")
            if not alignments:
                errors.append(info.filename + ": no LOAD segments")
            stored = info.compress_type == zipfile.ZIP_STORED
            zip_offset = None
            if str(path).endswith(".apk") and stored:
                with open(path, "rb") as f:
                    f.seek(info.header_offset + 26)
                    name, extra = struct.unpack("<HH", f.read(4))
                zip_offset = info.header_offset + 30 + name + extra
                if zip_offset % 16384:
                    errors.append(info.filename + ": APK ZIP offset not 16 KB aligned")
            entries.append(
                dict(
                    name=info.filename,
                    bytes=len(data),
                    loadAlignments=alignments,
                    stored=stored,
                    zipOffset=zip_offset,
                )
            )
    if not entries:
        errors.append("No native libraries found")
    return dict(
        artifact=pathlib.Path(path).name,
        sha256=hashlib.sha256(pathlib.Path(path).read_bytes()).hexdigest(),
        nativeLibraries=entries,
        errors=errors,
        passed=not errors,
    )


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("artifact")
    p.add_argument("--output")
    a = p.parse_args()
    report = check(a.artifact)
    result = json.dumps(report, indent=2) + "\n"
    if a.output:
        pathlib.Path(a.output).write_text(result)
    print(result, end="")
    raise SystemExit(0 if report["passed"] else 1)
