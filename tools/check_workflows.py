#!/usr/bin/env python3
"""Validate workflows using checksum-pinned actionlint 1.7.12 (MIT, producer-only)."""

import hashlib
import io
import platform
import re
import subprocess
import tarfile

from cd_common import http
from release_common import ROOT
from release_validation import require

VERSION = "1.7.12"
PINS = {
    ("Linux", "x86_64"): (
        "linux_amd64",
        "8aca8db96f1b94770f1b0d72b6dddcb1ebb8123cb3712530b08cc387b349a3d8",
    ),
    ("Linux", "aarch64"): (
        "linux_arm64",
        "325e971b6ba9bfa504672e29be93c24981eeb1c07576d730e9f7c8805afff0c6",
    ),
    ("Darwin", "arm64"): (
        "darwin_arm64",
        "aba9ced2dee8d27fecca3dc7feb1a7f9a52caefa1eb46f3271ea66b6e0e6953f",
    ),
    ("Darwin", "x86_64"): (
        "darwin_amd64",
        "5b44c3bc2255115c9b69e30efc0fecdf498fdb63c5d58e17084fd5f16324c644",
    ),
}


def main():
    for path in (ROOT / ".github").rglob("*.yml"):
        for action in re.findall(r"(?m)^\s*-?\s*uses:\s*([^\s#]+)", path.read_text()):
            require(
                action.startswith("./") or re.fullmatch(r"[\w.-]+/[\w./-]+@[0-9a-f]{40}", action),
                "Pin every external Action to a full commit SHA: " + str(path.relative_to(ROOT)),
            )
    name, expected = PINS[(platform.system(), platform.machine())]
    folder = ROOT / ".tools/actionlint"
    folder.mkdir(parents=True, exist_ok=True)
    archive = folder / f"actionlint_{VERSION}_{name}.tar.gz"
    if not archive.exists():
        archive.write_bytes(
            http(
                f"https://github.com/rhysd/actionlint/releases/download/v{VERSION}/{archive.name}",
                limit=10_000_000,
            )
        )
    data = archive.read_bytes()
    require(hashlib.sha256(data).hexdigest() == expected, "actionlint archive checksum mismatch")
    with tarfile.open(fileobj=io.BytesIO(data), mode="r:gz") as package:
        entry = package.getmember("actionlint")
        require(entry.isfile() and entry.size <= 20_000_000, "Invalid actionlint binary")
        binary = folder / "actionlint"
        binary.write_bytes(package.extractfile(entry).read())
    binary.chmod(0o755)
    subprocess.run(
        [
            str(binary),
            "-oneline",
            "-shellcheck=",
            *map(str, sorted((ROOT / ".github/workflows").glob("*.yml"))),
        ],
        cwd=ROOT,
        check=True,
    )
    print("Workflow syntax, expressions, action inputs and immutable pins passed.")


if __name__ == "__main__":
    main()
