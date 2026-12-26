#!/usr/bin/env python3
"""Select and synchronize one SDK version without updating dependency pins."""

from __future__ import annotations

import argparse
import functools
import pathlib
import re
import subprocess
import tomllib
from dataclasses import dataclass

from release_common import ROOT
from release_validation import require

VERSION = re.compile(r"(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(?:-beta\.([1-9][0-9]*))?")
VERSION_FILES = (
    "Cargo.toml",
    "Cargo.lock",
    "fuzz/Cargo.lock",
    "Package.swift",
    "packages/ondevice_guard/pubspec.yaml",
    "packages/ondevice_guard/example/pubspec.lock",
    "packages/ondevice_guard/ios/ondevice_guard.podspec",
    "native/android/guard/build.gradle.kts",
    "packages/ondevice_guard/android/build.gradle.kts",
)
MAVEN_VERSION = r"io\.github\.dhruv1110:ondevice-guard:([^`\s\"')]+)"
VERSION_SLOTS = {
    "fuzz/Cargo.lock": (r'(?m)^name = "ondevice-guard-core"\nversion = "([^"\r\n]+)"$',),
    "Cargo.toml": (r'(?ms)^\[workspace\.package\]\n(?:(?!^\[).)*?^version = "([^"\r\n]+)"$',),
    "Package.swift": (r'(?m)^let releaseVersion = "([^"\r\n]+)"$',),
    "packages/ondevice_guard/pubspec.yaml": (r"(?m)^version: ([^\r\n]+)$",),
    "packages/ondevice_guard/example/pubspec.lock": (
        r'(?m)^  ondevice_guard:\n(?: {4,}[^\n]*\n)*?    version: "([^"\r\n]+)"$',
    ),
    "packages/ondevice_guard/ios/ondevice_guard.podspec": (r"s\.version\s*=\s*'([^']+)'",),
    "native/android/guard/build.gradle.kts": (r'(?m)^version = "([^"\r\n]+)"$',),
    "packages/ondevice_guard/android/build.gradle.kts": (MAVEN_VERSION,),
}


@functools.total_ordering
@dataclass(frozen=True)
class Version:
    major: int
    minor: int
    patch: int
    beta: int | None = None

    @classmethod
    def parse(cls, text: str) -> Version:
        require(len(text) <= 64, "Version is too long")
        match = VERSION.fullmatch(text)
        require(match, "Use X.Y.Z or X.Y.Z-beta.N (no build metadata)")
        return cls(*(int(x) if x is not None else None for x in match.groups()))

    def __str__(self):
        return f"{self.major}.{self.minor}.{self.patch}" + (
            f"-beta.{self.beta}" if self.beta is not None else ""
        )

    def __lt__(self, other):
        if not isinstance(other, Version):
            return NotImplemented
        return self.key() < other.key()

    def key(self):
        return self.major, self.minor, self.patch, self.beta is None, self.beta or 0


def current(root=ROOT):
    return tomllib.loads((root / "Cargo.toml").read_text())["workspace"]["package"]["version"]


def select(base: str, release_type: str, exact: str = "") -> str:
    old = Version.parse(base)
    require(not exact or release_type == "exact", "Exact version requires release_type=exact")
    if release_type == "next-beta":
        result = (
            Version(old.major, old.minor, old.patch, old.beta + 1)
            if old.beta
            else Version(old.major, old.minor, old.patch + 1, 1)
        )
    elif release_type == "stable":
        require(old.beta is not None, "The current version is already stable")
        result = Version(old.major, old.minor, old.patch)
    elif release_type == "patch":
        result = Version(old.major, old.minor, old.patch + 1)
    elif release_type == "minor":
        result = Version(old.major, old.minor + 1, 0)
    elif release_type == "major":
        result = Version(old.major + 1, 0, 0)
    elif release_type == "exact":
        result = Version.parse(exact)
    else:
        raise ValueError("Unknown release type")
    require(result > old, "Release version must increase")
    return str(result)


def newest(root=ROOT):
    versions = [Version.parse(current(root))]
    tags = subprocess.check_output(["git", "tag", "--list", "v*"], cwd=root, text=True)
    for tag in tags.splitlines():
        if VERSION.fullmatch(tag[1:]):
            versions.append(Version.parse(tag[1:]))
    return str(max(versions))


def synchronize(version: str, root: pathlib.Path = ROOT, *, notes=None):
    Version.parse(version)
    old = current(root)
    require(Version.parse(version) > Version.parse(old), "Release version must increase")
    replacements = {}
    changelog = root / "packages/ondevice_guard/CHANGELOG.md"
    require(f"## {version}\n" not in changelog.read_text(), "Changelog version already exists")
    for name in VERSION_FILES:
        path = root / name
        text = path.read_text()
        if name == "Cargo.lock":
            for package in ("ondevice-guard-core", "ondevice-guard-bindings"):
                text, count = re.subn(
                    rf'(?m)(^name = "{package}"\nversion = "){re.escape(old)}("$)',
                    lambda m: m[1] + version + m[2],
                    text,
                )
                require(count == 1, "Workspace lock version is missing or inconsistent")
        else:
            for pattern in VERSION_SLOTS[name]:
                matches = list(re.finditer(pattern, text))
                require(
                    matches and all(m[1] == old for m in matches),
                    "Version slot is missing/inconsistent: " + name,
                )
                for match in reversed(matches):
                    text = text[: match.start(1)] + version + text[match.end(1) :]
        replacements[path] = text
    # Validate everything before making the first edit.
    for path, text in replacements.items():
        path.write_text(text)
    history = changelog.read_text()
    authored = re.match(r"(?s)## Unreleased\n\n(.*?)(?=\n## |\Z)", history)
    if authored:
        history = history[authored.end() :].lstrip()
    changelog.write_text(
        f"## {version}\n\n"
        + (authored[1].strip() + "\n\n" if authored else "")
        + (
            notes
            or f"- See [release notes](https://github.com/dhruv1110/OnDeviceGuard/releases/tag/v{version}) for changes and qualification scope."
        )
        + "\n\n"
        + history
    )


def changelog_notes(version: str, root=ROOT) -> str:
    """Extract the authored changelog section for a single release version."""
    Version.parse(version)
    text = (root / "packages/ondevice_guard/CHANGELOG.md").read_text()
    match = re.search(
        rf"(?ms)^## {re.escape(version)}\n\n(.*?)(?=\n## |\Z)",
        text,
    )
    require(match and match[1].strip(), f"Changelog section missing for {version}")
    return match[1].strip()


def check(version: str, root=ROOT):
    Version.parse(version)
    for name, patterns in VERSION_SLOTS.items():
        for pattern in patterns:
            values = re.findall(pattern, (root / name).read_text())
            require(
                values and all(value == version for value in values),
                "Inconsistent SDK version slot: " + name,
            )
    lock = tomllib.loads((root / "Cargo.lock").read_text())
    for name in ("ondevice-guard-core", "ondevice-guard-bindings"):
        matches = [x for x in lock["package"] if x["name"] == name]
        require(len(matches) == 1 and matches[0]["version"] == version, "Stale workspace lock")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    choose = sub.add_parser("select")
    choose.add_argument("--type", default="next-beta")
    choose.add_argument("--version", default="")
    for name in ("apply", "check"):
        sub.add_parser(name).add_argument("--version", required=True)
    args = parser.parse_args()
    if args.command == "select":
        print(select(newest(), args.type, args.version))
    elif args.command == "apply":
        synchronize(args.version)
    else:
        check(args.version)
