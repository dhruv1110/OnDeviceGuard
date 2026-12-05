"""Producer-only dependency provenance. No source upload or SDK runtime dependency."""

from __future__ import annotations

import hashlib
import json
import os
import pathlib
import re
import shutil
import subprocess
import tomllib
import urllib.parse
import urllib.request
import xml.etree.ElementTree as ET

ROOT = pathlib.Path(__file__).resolve().parents[1]
TARGETS = [
    "aarch64-apple-ios",
    "aarch64-apple-ios-sim",
    "x86_64-apple-ios",
    "aarch64-linux-android",
    "x86_64-linux-android",
]
OUT = ROOT / "artifacts/compliance"
PINS = ROOT / "third_party/upstream-notices.json"


def sha(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def read_json(path):
    return json.loads(pathlib.Path(path).read_text())


def command(*args):
    return subprocess.check_output(args, cwd=ROOT, text=True)


def purl(ecosystem, name, version):
    return f"pkg:{ecosystem}/{urllib.parse.quote(name, safe='/.-_')}@{urllib.parse.quote(version, safe='.-_+')}"


def normalize_license(value):
    value = (value or "").strip()
    return {"Apache-2.0 / MIT": "Apache-2.0 OR MIT", "MIT/Apache-2.0": "MIT OR Apache-2.0"}.get(
        value, value
    )


def selected_license(value):
    value = normalize_license(value)
    # Explicit choices for the actual resolved expressions. New licenses fail closed.
    choices = {
        "(MIT OR Apache-2.0) AND Unicode-3.0": "MIT AND Unicode-3.0",
        "Apache-2.0 OR MIT": "MIT",
        "MIT OR Apache-2.0": "MIT",
        "MIT OR Apache-2.0 OR LGPL-2.1-or-later": "MIT",
        "Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT": "MIT",
        "Unlicense OR MIT": "MIT",
        "Zlib OR Apache-2.0 OR MIT": "MIT",
        "Apache-2.0 OR LGPL-2.1-or-later": "Apache-2.0",
    }
    allowed = {
        "MIT",
        "Apache-2.0",
        "BSD-2-Clause",
        "BSD-3-Clause",
        "MPL-2.0",
        "Apache-2.0 WITH LLVM-exception",
    }
    result = choices.get(value, value)
    if result not in allowed and result != "MIT AND Unicode-3.0":
        raise ValueError(f"Unreviewed license expression: {value!r}")
    return result


class Collector:
    def __init__(self, record_pins=False):
        self.pins = read_json(PINS) if PINS.exists() else {}
        self.record_pins = record_pins
        self.components = {}
        self.input_hashes = {}
        self.output = ROOT / "artifacts/compliance.new"
        if self.output.exists():
            shutil.rmtree(self.output)
        self.output.mkdir(parents=True)

    def fetch(self, url):
        parsed = urllib.parse.urlsplit(url)
        if parsed.scheme != "https" or parsed.hostname not in {
            "repo.maven.apache.org",
            "raw.githubusercontent.com",
            "downloads.gradle.org",
        }:
            raise ValueError("Unapproved notice/provenance endpoint")
        cache = ROOT / ".tools/compliance-downloads" / sha(url.encode())
        if cache.exists():
            data = cache.read_bytes()
        else:
            request = urllib.request.Request(
                url, headers={"User-Agent": "OnDeviceGuard-license-audit"}
            )
            with urllib.request.urlopen(request, timeout=40) as response:
                data = response.read(16_777_217)
            if len(data) > 16_777_216:
                raise ValueError("Notice download exceeded its bound")
            cache.parent.mkdir(parents=True, exist_ok=True)
            cache.write_bytes(data)
        digest = sha(data)
        if url not in self.pins:
            if not self.record_pins:
                raise ValueError(f"Unpinned upstream notice: {url}; review with --record-pins")
            self.pins[url] = digest
        if self.pins[url] != digest:
            raise ValueError(f"Upstream notice changed: {url}")
        return data

    def add(self, ecosystem, name, version, declared, runtime=False, source=None, **extra):
        ref = purl(ecosystem, name, version)
        component = self.components.setdefault(
            ref,
            dict(
                purl=ref,
                ecosystem=ecosystem,
                name=name,
                version=version,
                declaredLicense=normalize_license(declared),
                selectedLicense=(
                    declared if extra.get("compositeLicenseNotices") else selected_license(declared)
                ),
                runtime=runtime,
                licenseTexts=[],
                sourceArchives=[],
                provenance=[],
                **extra,
            ),
        )
        component["runtime"] |= runtime
        if source:
            component["source"] = source
        return component

    def notice(self, component, name, data, provenance):
        name = pathlib.PurePosixPath(name).name
        if name in {"", ".", ".."}:
            raise ValueError("Invalid notice filename")
        path = pathlib.Path("licenses") / sha(component["purl"].encode())[:16] / name
        target = self.output / path
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(data)
        record = dict(path=path.as_posix(), sha256=sha(data), provenance=provenance)
        if record not in component["licenseTexts"]:
            component["licenseTexts"].append(record)

    def notices_from(self, component, folder):
        folder = pathlib.Path(folder).resolve()
        for path in sorted(folder.rglob("*")):
            relative = path.relative_to(folder)
            if len(relative.parts) > 4 or not path.is_file():
                continue
            if not path.name.upper().startswith(
                ("LICENSE", "COPYING", "NOTICE", "AUTHORS", "COPYRIGHT")
            ):
                continue
            if path.is_symlink() or not path.resolve().is_relative_to(folder):
                raise ValueError("Notice source escapes its package")
            self.notice(
                component, "__".join(relative.parts), path.read_bytes(), "resolved package source"
            )

    def cargo(self):
        metadata = json.loads(
            command(
                str(ROOT / "tools/cargo.sh"),
                "metadata",
                "--locked",
                "--all-features",
                "--format-version",
                "1",
            )
        )
        packages = {p["id"]: p for p in metadata["packages"]}
        runtime = set()
        target_membership = {}
        for target in TARGETS:
            resolved = json.loads(
                command(
                    str(ROOT / "tools/cargo.sh"),
                    "metadata",
                    "--locked",
                    "--format-version",
                    "1",
                    "--filter-platform",
                    target,
                )
            )
            nodes = {n["id"]: n for n in resolved["resolve"]["nodes"]}
            start = next(
                p["id"] for p in resolved["packages"] if p["name"] == "ondevice-guard-bindings"
            )
            seen, pending = set(), [start]
            while pending:
                key = pending.pop()
                if key in seen:
                    continue
                seen.add(key)
                runtime.add(key)
                target_membership.setdefault(key, []).append(target)
                for dependency in nodes[key]["deps"]:
                    package = packages[dependency["pkg"]]
                    if any(t["kind"] == ["proc-macro"] for t in package["targets"]):
                        continue
                    if any(d["kind"] is None for d in dependency["dep_kinds"]):
                        pending.append(dependency["pkg"])
        for package in sorted(packages.values(), key=lambda p: (p["name"], p["version"])):
            if not package["source"]:
                continue
            component = self.add(
                "cargo",
                package["name"],
                package["version"],
                package["license"],
                package["id"] in runtime,
                source=package["repository"],
                runtimeTargets=target_membership.get(package["id"], []),
            )
            folder = pathlib.Path(package["manifest_path"]).parent
            self.notices_from(component, folder)
            if package["license"] == "MPL-2.0":
                self.notice(
                    component,
                    "MPL-2.0.txt",
                    (ROOT / "third_party/licenses/MPL-2.0.txt").read_bytes(),
                    "UniFFI v0.33.0 upstream LICENSE",
                )
                cache = (
                    folder.parent.parent.parent
                    / "cache"
                    / folder.parent.name
                    / f"{package['name']}-{package['version']}.crate"
                )
                data = cache.read_bytes()
                lock = tomllib.loads((ROOT / "Cargo.lock").read_text())
                expected = next(
                    p["checksum"]
                    for p in lock["package"]
                    if p["name"] == package["name"] and p["version"] == package["version"]
                )
                if sha(data) != expected:
                    raise ValueError("Covered source archive failed Cargo.lock checksum")
                path = pathlib.Path("sources") / cache.name
                (self.output / path).parent.mkdir(exist_ok=True)
                (self.output / path).write_bytes(data)
                component["sourceArchives"].append(
                    dict(
                        path=path.as_posix(),
                        sha256=sha(data),
                        url=f"https://crates.io/api/v1/crates/{package['name']}/{package['version']}/download",
                    )
                )
        # Record the default producer-host implicit standard library, including its notices.
        version = command(str(ROOT / "tools/cargo.sh"), "-vV")
        rust_version = re.search(r"^release: (.+)$", version, re.M)[1]
        rustup = pathlib.Path(os.environ.get("RUSTUP_HOME", str(ROOT / ".tools/rustup")))
        candidates = list(rustup.glob(f"toolchains/{rust_version}-*/share/doc/rust"))
        if not candidates:
            rustup = pathlib.Path.home() / ".rustup"
            candidates = list(rustup.glob(f"toolchains/{rust_version}-*/share/doc/rust"))
        if not candidates:
            raise ValueError("Rust standard-library notice bundle is missing")
        component = self.add(
            "generic",
            "rust-standard-library",
            rust_version,
            "MIT OR Apache-2.0",
            True,
            source=f"https://github.com/rust-lang/rust/tree/{rust_version}/library",
            additionalTerms="COPYRIGHT-library.html and its license texts govern included portions",
        )
        self.notice(
            component,
            "COPYRIGHT-library.html",
            (candidates[0] / "COPYRIGHT-library.html").read_bytes(),
            "pinned rustup toolchain",
        )
        for path in sorted((candidates[0] / "licenses").glob("*.txt")):
            self.notice(
                component,
                path.name,
                path.read_bytes(),
                "pinned rustup toolchain supporting license text",
            )
        # Preserve the producer's composite NDK/support notices conservatively.
        # This is not a claim that producer-only tools are shipped or GPL-linked.
        ndk = (
            pathlib.Path(
                os.environ.get("ANDROID_HOME", str(pathlib.Path.home() / "Library/Android/sdk"))
            )
            / "ndk/28.2.13676358"
        )
        component = self.add(
            "generic",
            "android-ndk-producer",
            "28.2.13676358",
            "Android NDK composite notices",
            False,
            source="https://android.googlesource.com/platform/ndk/",
            compositeLicenseNotices=True,
            additionalTerms="Conservative producer/support notice set; not a declaration that toolchain executables are distributed in the SDK",
        )
        for name in [
            "NOTICE",
            "NOTICE.toolchain",
            "toolchains/llvm/prebuilt/darwin-x86_64/sysroot/NOTICE",
        ]:
            self.notice(
                component,
                name.replace("/", "__"),
                (ndk / name).read_bytes(),
                "pinned Android NDK installation",
            )

    def maven(self):
        report = read_json(ROOT / "native/android/build/reports/guard-runtime.json")
        required = {
            "native/android/build.gradle.kts",
            "native/android/settings.gradle.kts",
            "native/android/guard/build.gradle.kts",
        }
        if not required.issubset(report.get("producerInputHashes", {})):
            raise ValueError("Export the current Gradle runtime graph first")
        for name, digest in report["producerInputHashes"].items():
            if sha((ROOT / name).read_bytes()) != digest:
                raise ValueError("Stale Gradle runtime graph; rerun :guard:exportRuntimeInventory")
            self.input_hashes[name] = digest
        self.input_hashes["native/android/build/reports/guard-runtime.json"] = sha(
            (ROOT / "native/android/build/reports/guard-runtime.json").read_bytes()
        )
        namespace = {"m": "http://maven.apache.org/POM/4.0.0"}
        for package in report["components"]:
            group, name, version = package["group"], package["name"], package["version"]
            coordinate = group + "/" + name
            url = f"https://repo.maven.apache.org/maven2/{group.replace('.', '/')}/{name}/{version}/{name}-{version}.pom"
            data = self.fetch(url)
            pom = ET.fromstring(data)
            licenses = [
                n.findtext("m:name", namespaces=namespace)
                for n in pom.findall("m:licenses/m:license", namespace)
            ]
            normalized = [
                "Apache-2.0" if n == "The Apache Software License, Version 2.0" else n
                for n in licenses
            ]
            if "Apache-2.0" not in normalized:
                raise ValueError(f"Unreviewed Maven license: {coordinate} {normalized}")
            declared = (
                "Apache-2.0 OR LGPL-2.1-or-later" if group == "net.java.dev.jna" else "Apache-2.0"
            )
            component = self.add("maven", coordinate, version, declared, True)
            component["provenance"].append(dict(url=url, sha256=sha(data)))
            self.notice(
                component,
                "Apache-2.0.txt",
                (ROOT / "LICENSE-APACHE").read_bytes(),
                "canonical Apache-2.0 license text",
            )
            if group == "net.java.dev.jna":
                urls = [
                    f"https://raw.githubusercontent.com/java-native-access/jna/{version}/LICENSE",
                    f"https://raw.githubusercontent.com/java-native-access/jna/{version}/native/libffi/LICENSE",
                ]
            elif group == "org.jetbrains.kotlinx":
                urls = [
                    f"https://raw.githubusercontent.com/Kotlin/kotlinx.coroutines/{version}/LICENSE.txt",
                    f"https://raw.githubusercontent.com/Kotlin/kotlinx.coroutines/{version}/license/NOTICE.txt",
                ]
            elif group == "org.jetbrains.kotlin":
                urls = [
                    f"https://raw.githubusercontent.com/JetBrains/kotlin/v{version}/license/NOTICE.txt"
                ]
            elif group == "org.jetbrains" and name == "annotations":
                urls = [
                    f"https://raw.githubusercontent.com/JetBrains/java-annotations/{version}/LICENSE.txt"
                ]
            else:
                raise ValueError("Unreviewed Maven component")
            for index, source in enumerate(urls):
                self.notice(
                    component,
                    f"upstream-{index}-{source.rsplit('/', 1)[1]}",
                    self.fetch(source),
                    source,
                )
            if group == "net.java.dev.jna":
                source = f"https://raw.githubusercontent.com/java-native-access/jna/{version}/native/libffi/configure.ac"
                data = self.fetch(source)
                libffi_version = re.search(rb"AC_INIT\(\[libffi\],\s*\[([^]]+)\]", data)[1].decode()
                libffi = self.add(
                    "generic",
                    "libffi",
                    libffi_version,
                    "MIT",
                    True,
                    source=f"https://github.com/java-native-access/jna/tree/{version}/native/libffi",
                    bundledBy=component["purl"],
                )
                self.notice(libffi, "LICENSE", self.fetch(urls[1]), urls[1])
                libffi["provenance"].append(dict(url=source, sha256=sha(data)))
            for artifact in report["artifacts"]:
                if (artifact["group"], artifact["name"], artifact["version"]) == (
                    group,
                    name,
                    version,
                ):
                    component.setdefault("hashes", []).append(
                        dict(
                            alg="SHA-256", content=sha(pathlib.Path(artifact["file"]).read_bytes())
                        )
                    )

    def pub(self):
        graph = read_json(ROOT / "artifacts/pub-dependencies.json")
        packages = {p["name"]: p for p in graph["packages"]}
        root = packages[graph["root"]]
        runtime, pending = set(), list(root["directDependencies"])
        while pending:
            name = pending.pop()
            if name in runtime:
                continue
            runtime.add(name)
            pending.extend(packages[name]["dependencies"])
        config_path = ROOT / "packages/ondevice_guard/.dart_tool/package_config.json"
        locations = {
            p["name"]: pathlib.Path(
                urllib.parse.unquote(
                    urllib.parse.urlsplit(
                        urllib.parse.urljoin(config_path.as_uri(), p["rootUri"])
                    ).path
                )
            )
            for p in read_json(config_path)["packages"]
        }
        flutter_root = locations["flutter"].parent.parent
        flutter_version = read_json(flutter_root / "bin/cache/flutter.version.json")
        for package in graph["packages"]:
            if package["source"] == "root":
                continue
            folder = locations[package["name"]]
            license_path = folder / "LICENSE"
            sdk = package["source"] == "sdk"
            if not license_path.exists() and sdk:
                license_path = flutter_root / "LICENSE"
            if not license_path.exists():
                raise ValueError(f"Pub license missing: {package['name']}")
            text = license_path.read_text()
            if "Apache License" in text or "Apache-2.0" in text:
                declared = "Apache-2.0"
            elif "Permission is hereby granted, free of charge" in text:
                declared = "MIT"
            elif "Redistribution and use in source and binary forms" in text:
                declared = (
                    "BSD-3-Clause"
                    if "Neither the name" in text or "Neither the names" in text
                    else "BSD-2-Clause"
                )
            else:
                raise ValueError(f"Pub license requires review: {package['name']}")
            resolved_version = (
                flutter_version["engineRevision"]
                if package["name"] == "sky_engine"
                else flutter_version["frameworkVersion"]
                if sdk
                else package["version"]
            )
            component = self.add(
                "generic" if sdk else "pub",
                package["name"],
                resolved_version,
                declared,
                package["name"] in runtime,
                source="https://github.com/flutter/flutter"
                if sdk
                else f"https://pub.dev/packages/{package['name']}/versions/{package['version']}",
                hostProvided=sdk,
            )
            self.notices_from(component, folder)
            if sdk:
                if package["name"] == "sky_engine":
                    component["compositeLicenseNotices"] = True
                    component["selectedLicense"] = "See composite host-engine notices"
                component["sdkRevision"] = (
                    flutter_version["engineRevision"]
                    if package["name"] == "sky_engine"
                    else flutter_version["frameworkRevision"]
                )
                self.notice(
                    component,
                    "SDK-LICENSE",
                    license_path.read_bytes(),
                    "pinned Flutter SDK license",
                )

    def finish(self):
        components = sorted(self.components.values(), key=lambda p: p["purl"])
        missing = [c["purl"] for c in components if not c["licenseTexts"]]
        if missing:
            raise ValueError(f"Missing notice coverage: {missing}")
        inventory = dict(
            schemaVersion=2,
            scope="resolved Cargo including producer/development dependencies, Android Maven runtime closure, Flutter Pub runtime/development closure, and implicit Rust standard-library notices; SDK-host packages marked separately",
            lockHashes={
                **self.input_hashes,
                **{
                    name: sha((ROOT / name).read_bytes())
                    for name in [
                        "Cargo.lock",
                        "packages/ondevice_guard/pubspec.lock",
                        "packages/ondevice_guard/pubspec.yaml",
                    ]
                },
            },
            components=components,
            missingLicenseTexts=missing,
        )
        (self.output / "inventory.json").write_text(json.dumps(inventory, indent=2) + "\n")
        bom = {"bomFormat": "CycloneDX", "specVersion": "1.6", "version": 1, "components": []}
        for component in components:
            item = dict(
                type="library",
                name=component["name"],
                version=component["version"],
                purl=component["purl"],
                scope="required" if component["runtime"] else "excluded",
                licenses=[{"expression": component["selectedLicense"]}],
                properties=[
                    {"name": "ondeviceguard:runtime", "value": str(component["runtime"]).lower()}
                ],
            )
            item["bom-ref"] = component["purl"]
            if component.get("compositeLicenseNotices"):
                item["licenses"] = [{"license": {"name": component["selectedLicense"]}}]
            if component.get("hashes"):
                item["hashes"] = component["hashes"]
            bom["components"].append(item)
        (self.output / "sbom.cdx.json").write_text(json.dumps(bom, indent=2) + "\n")
        notices = [
            "OnDeviceGuard third-party notices",
            "Project-authored source is MIT OR Apache-2.0. Dependencies retain the terms below.",
            "The resolved inventory distinguishes runtime, host-provided and producer/development components. Notices are retained conservatively, including generators.",
            "MPL-covered UniFFI source archives are supplied in this SDK distribution under ThirdParty/sources and are also available at the recorded crates.io URLs. No upstream covered source is modified.",
            "",
        ]
        seen = set()
        for component in components:
            # Host SDK notices remain in the full inventory/notice directory. A
            # consuming Flutter application supplies that engine and its notices.
            if component.get("hostProvided"):
                continue
            notices.extend(
                [
                    "=" * 72,
                    f"{component['name']} {component['version']}",
                    f"Declared: {component['declaredLicense']}; distribution choice: {component['selectedLicense']}",
                    component.get("source", "") or "",
                ]
            )
            for archive in component["sourceArchives"]:
                notices.append(
                    "Covered source: "
                    + archive["url"]
                    + " (bundled: ThirdParty/"
                    + archive["path"]
                    + ")"
                )
            for notice in component["licenseTexts"]:
                if notice["sha256"] in seen:
                    notices.append(
                        "License/notice text retained above (SHA-256 " + notice["sha256"] + ")."
                    )
                    continue
                seen.add(notice["sha256"])
                text = (self.output / notice["path"]).read_text(errors="strict")
                if notice["path"].endswith(".html"):
                    import html

                    text = html.unescape(re.sub(r"<[^>]*>", "", text))
                notices.extend(["Notice source: " + notice["provenance"], text, ""])
        (self.output / "THIRD_PARTY_NOTICES.txt").write_text("\n".join(notices))
        if OUT.exists():
            shutil.rmtree(OUT)
        self.output.rename(OUT)
        if self.record_pins:
            PINS.write_text(json.dumps(dict(sorted(self.pins.items())), indent=2) + "\n")
        # Staged SDK resources are generated from the checked, complete bundle.
        notices = OUT / "THIRD_PARTY_NOTICES.txt"
        for relative in [
            "generated/ThirdPartyNotices.txt",
            "packages/ondevice_guard/THIRD_PARTY_NOTICES.txt",
            "packages/ondevice_guard/ios/ondevice_guard/Sources/ondevice_guard/ThirdPartyNotices.txt",
        ]:
            target = ROOT / relative
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy(notices, target)
        pub_bundle = ROOT / "packages/ondevice_guard/ThirdParty"
        if pub_bundle.exists():
            shutil.rmtree(pub_bundle)
        shutil.copytree(OUT, pub_bundle)
        print(
            f"Collected {len(components)} components, {sum(c['runtime'] for c in components)} runtime/host dependencies; missing notice coverage: 0."
        )


def collect(record_pins=False):
    collector = Collector(record_pins)
    collector.cargo()
    collector.maven()
    collector.pub()
    collector.finish()
