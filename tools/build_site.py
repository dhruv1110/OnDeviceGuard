#!/usr/bin/env python3
"""Build and validate the OnDeviceGuard public GitHub Pages website."""

from __future__ import annotations

import argparse
import datetime as dt
import html
import json
import pathlib
import posixpath
import re
import shutil
import subprocess
import tempfile
import urllib.parse
import xml.etree.ElementTree as ET
from html.parser import HTMLParser

try:
    import tomllib
except ModuleNotFoundError:  # Python < 3.11 fallback (e.g. macOS system python3)
    tomllib = None

ROOT = pathlib.Path(__file__).resolve().parents[1]
DEFAULT_BASE_URL = "https://dhruv1110.github.io/OnDeviceGuard"
DEFAULT_OUTPUT = ROOT / "artifacts/site"
PLACEHOLDER_RE = re.compile(r"\{\{[A-Z0-9_]+\}\}")
CODE_BLOCK_RE = re.compile(
    r'<code([^>]*?)data-lang="([a-z0-9_-]+)"([^>]*)>(.*?)</code>',
    re.DOTALL,
)

_LANG_SPECS: dict[str, re.Pattern[str]] = {
    "dart": re.compile(
        r"(?P<comment>//[^\n]*)"
        r"|(?P<string>'(?:\\.|[^'\\])*'|\"(?:\\.|[^\"\\])*\")"
        r"|(?P<annotation>@[A-Za-z_][A-Za-z0-9_]*)"
        r"|\b(?P<keyword>import|final|const|return|async|await|if|else|try|finally"
        r"|void|null|true|false|class|static|new)\b"
        r"|(?P<property>[a-zA-Z_][a-zA-Z0-9_]*)(?=\s*:(?!:))"
        r"|\b(?P<type>[A-Z][A-Za-z0-9_]*)\b"
        r"|\b(?P<function>[a-z_][A-Za-z0-9_]*)(?=\s*\()"
        r"|\b(?P<number>\d+(?:\.\d+)?)\b"
    ),
    "swift": re.compile(
        r"(?P<comment>//[^\n]*)"
        r"|(?P<string>\"(?:\\.|[^\"\\])*\")"
        r"|(?P<annotation>@[A-Za-z_][A-Za-z0-9_]*)"
        r"|\b(?P<keyword>import|func|let|var|async|throws|try|await|defer|return"
        r"|true|false|nil|public|enum|struct|class)\b"
        r"|(?P<property>[a-zA-Z_][a-zA-Z0-9_]*)(?=\s*:(?!:))"
        r"|\b(?P<type>[A-Z][A-Za-z0-9_]*)\b"
        r"|\b(?P<function>[a-z_][A-Za-z0-9_]*)(?=\s*\()"
        r"|\b(?P<number>\d+(?:\.\d+)?)\b"
    ),
    "kotlin": re.compile(
        r"(?P<comment>//[^\n]*)"
        r"|(?P<string>\"(?:\\.|[^\"\\])*\")"
        r"|(?P<annotation>@[A-Za-z_][A-Za-z0-9_]*)"
        r"|\b(?P<keyword>import|suspend|fun|val|var|return|true|false|null|object|class)\b"
        r"|\b(?P<type>[A-Z][A-Za-z0-9_]*)\b"
        r"|\b(?P<function>[a-z_][A-Za-z0-9_]*)(?=\s*(?:\(|\{))"
        r"|\b(?P<property>minSdk|abiFilters)\b"
        r"|\b(?P<number>\d+(?:\.\d+)?)\b"
    ),
    "rust": re.compile(
        r"(?P<comment>//[^\n]*)"
        r"|(?P<string>\"(?:\\.|[^\"\\])*\")"
        r"|\b(?P<keyword>use|async|fn|let|mut|impl|return|await|pub|const|mod|struct|enum)\b"
        r"|\b(?P<type>[A-Z][A-Za-z0-9_]*)\b"
        r"|\b(?P<function>[a-z_][A-Za-z0-9_]*)(?=\s*\()"
        r"|\b(?P<number>\d+(?:\.\d+)?)\b"
        r"|(?P<operator>->|::|\?)"
    ),
    "toml": re.compile(
        r"(?P<comment>#[^\n]*)"
        r"|(?P<type>\[[^\n\]]+\])"
        r"|(?P<string>\"(?:\\.|[^\"\\])*\"|'(?:\\.|[^'\\])*')"
        r"|(?P<property>[A-Za-z0-9_.-]+)(?=\s*=)"
        r"|\b(?P<keyword>true|false)\b"
        r"|\b(?P<number>\d+(?:\.\d+)?)\b"
    ),
    "bash": re.compile(
        r"(?P<comment>#[^\n]*)"
        r"|(?P<string>\"(?:\\.|[^\"\\])*\"|'(?:\\.|[^'\\])*')"
        r"|^(?P<function>flutter|dart|cargo|python3|git|curl)\b"
        r"|\b(?P<keyword>pub|add|get|run|test|analyze|build|install)\b"
        r"|(?P<property>--?[A-Za-z0-9-]+)"
        r"|(?P<type>[a-z0-9_]+:[0-9][^\s]*)",
        re.MULTILINE,
    ),
    "json": re.compile(
        r"(?P<property>\"(?:\\.|[^\"\\])*\")(?=\s*:)"
        r"|(?P<string>\"(?:\\.|[^\"\\])*\")"
        r"|\b(?P<keyword>true|false|null)\b"
        r"|\b(?P<number>\d+(?:\.\d+)?)\b"
        r"|(?P<operator>[{}\[\],:])"
    ),
    "markdown": re.compile(
        r"^(?P<keyword>#{1,6}[^\n]*)"
        r"|(?P<string>`[^`\n]+`)"
        r"|(?P<type>https?://[^\s)]+)"
        r"|^(?P<operator>-\s)",
        re.MULTILINE,
    ),
}


def highlight_code(source: str, lang: str) -> str:
    spec = _LANG_SPECS.get(lang)
    if spec is None or not source:
        return html.escape(source)
    parts: list[str] = []
    last = 0
    for match in spec.finditer(source):
        if match.start() > last:
            parts.append(html.escape(source[last : match.start()]))
        kind = match.lastgroup
        token = match.group(0)
        parts.append(f'<span class="tok-{kind}">{html.escape(token)}</span>')
        last = match.end()
    if last < len(source):
        parts.append(html.escape(source[last:]))
    return "".join(parts)


def highlight_html_code_blocks(rendered_html: str) -> str:
    def _replace(match: re.Match[str]) -> str:
        before, lang, after, inner = match.groups()
        if not inner.strip():
            return match.group(0)
        highlighted = highlight_code(html.unescape(inner), lang)
        return f'<code{before}data-lang="{lang}"{after}>{highlighted}</code>'

    return CODE_BLOCK_RE.sub(_replace, rendered_html)


def sdk_version(root: pathlib.Path = ROOT) -> str:
    text = (root / "Cargo.toml").read_text(encoding="utf-8")
    if tomllib is not None:
        return tomllib.loads(text)["workspace"]["package"]["version"]
    match = re.search(
        r'(?ms)^\[workspace\.package\]\n(?:(?!^\[).)*?^version = "([^"\r\n]+)"$',
        text,
    )
    if not match:
        raise ValueError("Unable to read workspace.package.version from Cargo.toml")
    return match.group(1)


def load_capabilities(root: pathlib.Path = ROOT) -> dict:
    return json.loads((root / "docs/agents/capabilities.json").read_text(encoding="utf-8"))


def lastmod_iso(root: pathlib.Path = ROOT) -> str:
    try:
        out = subprocess.check_output(
            ["git", "log", "-1", "--format=%cs"],
            cwd=root,
            text=True,
            stderr=subprocess.DEVNULL,
        ).strip()
        if re.fullmatch(r"\d{4}-\d{2}-\d{2}", out):
            return out
    except Exception:
        pass
    return dt.datetime.now(dt.timezone.utc).date().isoformat()


def dart_pack_const(pack_id: str) -> str:
    name, version = pack_id.split("@")
    group, member = name.split(".")
    return f"GuardPacks.{group}.{member}.{version}"


def registry_version(version: str) -> str:
    # The beta.3 GitHub release exists, but the three registry indexes list beta.2.
    return "0.1.0-beta.2" if version == "0.1.0-beta.3" else version


def source_notice(version: str) -> str:
    if version != "0.1.0-beta.3":
        return ""
    return (
        "Registry beta.2 checks text. GitHub beta.3 adds forms and packs. "
        "Streaming, moderation and local LLM adapters require a source build."
    )


def build_prompts(base_url: str, version: str) -> dict[str, str]:
    universal = "\n".join(
        [
            f"Integrate OnDeviceGuard (v{version}) into this repository.",
            "",
            "1. Read the canonical AI docs first:",
            f"   - {base_url}/llms.txt",
            f"   - {base_url}/agents.txt",
            f"   - {base_url}/capabilities.json",
            "",
            "2. Before editing any code, inspect this codebase for user-facing text inputs,",
            "   forms, AI prompt composers, exports, retries, shortcuts, and background",
            "   save/send paths. Present the 5-question OnDeviceGuard configuration",
            "   questionnaire prefilled with what you found, and wait for my confirmation",
            "   on the field-to-profile matrix.",
            "",
            "3. Enforce these non-negotiable guardrails:",
            "   - Keep every check local and deterministic; never add network calls,",
            "     telemetry, remote validation, or model downloads.",
            "   - Fail closed: incomplete, canceled, busy, or errored checks must NEVER",
            "     approve or send original text or expose a redacted artifact.",
            "   - Never log raw inputs, matched substrings, policies, reports, or native",
            "     exception text.",
            "   - Use pinned exact pack IDs from capabilities.json; never silently drop",
            "     a rule or weaken mandatory packs.",
            "   - Release handles and await engine shutdown on every exit path.",
            "",
            "4. Verify using synthetic inputs only (clean text, one hit per selected pack,",
            "   a nearby negative, stale edit, failed/incomplete hold with zero side effects)",
            "   and report exactly which checks ran and what remains unverified.",
        ]
    )

    flutter = "\n".join(
        [
            "Add OnDeviceGuard to this Flutter app.",
            "",
            f"Read {base_url}/agents.txt, {base_url}/docs/packs.md, "
            f"and {base_url}/capabilities.json.",
            "Ask the 5-question configuration interview first and wait for confirmation.",
            "",
            "Implementation requirements:",
            "- Use the source package and matching locally built native artifacts."
            if source_notice(version)
            else f"- Add `ondevice_guard: {version}` to pubspec.yaml.",
            "- Set iOS deployment target >= 15.0 and Android minSdk >= 24 with",
            '  `ndk { abiFilters += listOf("arm64-v8a", "x86_64") }` in build.gradle.kts',
            "  plus `disable-abi-filtering=true` in android/gradle.properties.",
            "- Place one stable `GuardConfig` inside `GuardScope` with mandatory root packs",
            "  and named profiles. Wrap forms with `GuardForm(expectedFields: ...)` and",
            "  protect fields via `GuardedTextFormField` or `.guarded(name: ...)`.",
            "- Guard non-UI save/send/export paths with `GuardService.protect` or",
            "  `GuardService.submitFields`, passing only the callback-checked values.",
            "- Add synthetic widget/unit tests proving held attempts perform zero writes.",
        ]
    )

    native = "\n".join(
        [
            f"Integrate OnDeviceGuard v{version} into this Swift / Kotlin codebase.",
            "",
            f"Read {base_url}/agents.txt, {base_url}/docs/packs.md, "
            f"and {base_url}/capabilities.json.",
            "Confirm the 5-question configuration matrix before editing.",
            "",
            "Implementation requirements:",
            "- Swift (iOS 15+): add SPM dependency `https://github.com/dhruv1110/OnDeviceGuard`",
            f'  at exact version "{version}". Use `engine.textSession(packs:)` or',
            "  `textSession(document:)`, close sessions, and `await engine.shutdown()`.",
            "- Kotlin (Android API 24+): stage matching Maven artifacts locally"
            if source_notice(version)
            else f"- Kotlin (Android API 24+): add `io.github.dhruv1110:ondevice-guard:{version}`",
            "  with arm64-v8a / x86_64 ABI filters. Call suspending",
            "  `engine.shutdown()` and then `engine.destroy()` in nested finally blocks.",
            "- Call `cancel()` explicitly when abandoning pending jobs; fail closed on",
            "  incomplete, canceled, or thrown results. Test with synthetic inputs only.",
        ]
    )

    custom_pack = "\n".join(
        [
            f"Author and verify a custom OnDeviceGuard v{version} policy pack in this repo.",
            "",
            f"Read {base_url}/capabilities.json and {base_url}/docs/packs.md.",
            "",
            "Requirements:",
            "- Confirm domain patterns using synthetic examples only (never real secrets/PII).",
            "- Use a reverse-domain pack ID (e.g. `com.example.support@v1`) and pinned",
            "  built-in references. Remember Rust regex has no backreferences or lookaround",
            "  and rejects empty-matching patterns.",
            "- Do not weaken root mandatory packs. Inspect effective rules with",
            "  `packCatalog()`, `describePolicy()`, and `comparePolicies()`.",
            "- Add synthetic positive, negative, allowlist, and boundary regression tests.",
        ]
    )

    return {
        "universal": (source_notice(version) + "\n\n" + universal).strip(),
        "flutter": (source_notice(version) + "\n\n" + flutter).strip(),
        "native": (source_notice(version) + "\n\n" + native).strip(),
        "custom_pack": (source_notice(version) + "\n\n" + custom_pack).strip(),
    }


def render_detector_rows(capabilities: dict) -> str:
    rows = []
    for det in capabilities["detectors"]:
        det_id = det["id"]
        category = det["category"]
        label = det["label"]
        view = det["view"]
        coverage = det["coverage"]
        search = f"{det_id} {category} {label} {view} {coverage}"
        cat_esc = html.escape(category)
        rows.append(
            f'<tr data-detector-row data-category="{cat_esc}" '
            f'data-search="{html.escape(search)}">'
            f"<td><code>{html.escape(det_id)}</code></td>"
            f'<td><span class="badge badge-{cat_esc}">{cat_esc}</span></td>'
            f"<td><code>[REDACTED_{html.escape(label)}]</code></td>"
            f"<td><code>{html.escape(view)}</code></td>"
            f"<td>{html.escape(coverage)}</td>"
            f"</tr>"
        )
    return "\n              ".join(rows)


def render_pack_rows(capabilities: dict) -> str:
    rows = []
    for pack in capabilities["packs"]:
        pack_id = pack["id"]
        detectors = pack.get("detectors", [])
        includes = pack.get("includes", [])
        det_html = (
            " ".join(f"<code>{html.escape(d)}</code>" for d in detectors)
            if detectors
            else '<span style="color: var(--text-muted);">—</span>'
        )
        inc_html = (
            " ".join(f"<code>{html.escape(p)}</code>" for p in includes)
            if includes
            else '<span style="color: var(--text-muted);">—</span>'
        )
        dart_const = dart_pack_const(pack_id)
        search = f"{pack_id} {' '.join(detectors)} {' '.join(includes)} {dart_const}"
        pid_esc = html.escape(pack_id)
        rows.append(
            f'<tr data-pack-row data-search="{html.escape(search)}">'
            f"<td><code>{pid_esc}</code></td>"
            f"<td>{det_html}</td>"
            f"<td>{inc_html}</td>"
            f"<td><code>{html.escape(dart_const)}</code></td>"
            f'<td><button class="btn btn-ghost btn-sm" type="button" '
            f'data-copy-text="{pid_esc}"><span data-copy-label>Copy</span></button></td>'
            f"</tr>"
        )
    return "\n              ".join(rows)


def json_ld_script(objects: list[dict]) -> str:
    blocks = []
    for obj in objects:
        encoded = json.dumps(obj, indent=2, ensure_ascii=False).replace("</", "<\\/")
        blocks.append(f'<script type="application/ld+json">\n{encoded}\n  </script>')
    return "\n  ".join(blocks)


def render_template(template: str, replacements: dict[str, str]) -> str:
    result = template
    for key, value in replacements.items():
        result = result.replace("{{" + key + "}}", value)
    return result


def build_llms_txt(base_url: str, version: str, capabilities: dict) -> str:
    det_count = len(capabilities["detectors"])
    pack_count = len(capabilities["packs"])
    return (
        "# OnDeviceGuard\n\n"
        f"{source_notice(version)}\n\n"
        "> On-device text safety for Flutter, Swift, Kotlin, and Rust "
        f"(SDK v{version}). The source checkout supplies {det_count} "
        f"deterministic detectors across {pack_count} pinned packs covering PII, "
        "API credentials, obfuscated profanity, prompt injection, and custom "
        "multilingual wordlists, plus live AI streaming holdback and optional "
        "fail-closed local LLM escalation—with zero cloud calls or bundled weights.\n\n"
        "Always present the 5-question configuration questionnaire in `docs/integration.md` "
        "and wait for developer confirmation before editing an integrating application. "
        "Use synthetic examples only.\n\n"
        "## Agent Entry Points\n\n"
        f"- [Autonomous Agent Integration Manifest]({base_url}/agents.txt): Preflight rules, "
        "package pins, 5-question scoping interview, and acceptance checklist.\n"
        f"- [Complete Single-Fetch Handbook]({base_url}/llms-full.txt): Full Markdown docs "
        f"and all {det_count} detectors and {pack_count} packs in one file.\n"
        f"- [Machine-Readable Capabilities Schema v2]({base_url}/capabilities.json): Canonical "
        "JSON inventory of every detector and pinned pack ID.\n"
        f"- [Installable Agent Skill]({base_url}/skill.md): Reusable skill instructions for "
        "coding agents.\n\n"
        "## Core Documentation (Markdown)\n\n"
        f"- [Coding Agent Integration Guide]({base_url}/docs/integration.md): Questionnaire, "
        "guardrails, and troubleshooting.\n"
        f"- [Guarded Forms, Sessions & Policy Packs]({base_url}/docs/packs.md): Flutter "
        "`GuardForm`, Swift/Kotlin/Rust sessions, and v2/v3 Policy JSON.\n"
        f"- [Local moderation and model setup]({base_url}/docs/local-ai.md)\n"
        f"- [Detector Coverage, Decisions & Limits]({base_url}/docs/coverage.md): Exact "
        "detector scopes, normalization, streaming holdback, and resource budgets.\n"
        f"- [Security & Privacy Boundaries]({base_url}/docs/security.md): Threat model, "
        "zero-egress invariants, and private vulnerability reporting.\n"
        f"- [Architecture & Source Ownership]({base_url}/docs/architecture.md): Shared Rust "
        "engine, UniFFI/Pigeon layers, and handle lifetimes.\n\n"
        "## Website Pages\n\n"
        f"- [Overview & Interactive Demo]({base_url}/)\n"
        f"- [Developer Guide]({base_url}/docs/)\n"
        f"- [Detector & Pack Catalog]({base_url}/catalog/)\n"
        f"- [Ready-to-Use AI Agent Prompts]({base_url}/prompts/)\n"
    )


def build_agents_txt(base_url: str, version: str, capabilities: dict, root: pathlib.Path) -> str:
    integration_md = (root / "docs/agents/INTEGRATION.md").read_text(encoding="utf-8").strip()
    det_count = len(capabilities["detectors"])
    pack_count = len(capabilities["packs"])
    swift_pkg = f'.package(url: "https://github.com/dhruv1110/OnDeviceGuard", exact: "{version}")'
    return (
        "# OnDeviceGuard - Autonomous Coding Agent Integration Manifest\n\n"
        f"SDK-Version: {version}\n"
        f"{source_notice(version)}\n"
        f"Canonical-Site: {base_url}/\n"
        f"Capabilities-JSON: {base_url}/capabilities.json\n"
        f"Full-Context-Markdown: {base_url}/llms-full.txt\n"
        f"Skill-File: {base_url}/skill.md\n"
        f"Catalog-Size: {det_count} detectors, {pack_count} pinned packs (schema v2)\n\n"
        "## Package Coordinates\n\n"
        f"- Flutter (pub.dev): `ondevice_guard: {registry_version(version)}` (iOS 15+, Android API 24+ "
        "arm64-v8a/x86_64, `disable-abi-filtering=true` in android/gradle.properties for "
        "Flutter 3.44.6+)\n"
        f"- Swift (SPM): `{swift_pkg}`\n"
        f"- Kotlin / Android (Maven Central): `io.github.dhruv1110:ondevice-guard:{registry_version(version)}`\n"
        "- Rust Core: `ondevice-guard-core` (`crates/engine`, pinned Rust 1.100.1)\n\n"
        "## Non-Negotiable Integration Invariants\n\n"
        "1. Ask the 5-question configuration questionnaire below before writing app code.\n"
        "2. Validate every pack and detector ID against capabilities.json; pin exact "
        "revisions (`@v1`).\n"
        "3. Fail closed: incomplete, canceled, busy, or errored checks must NEVER approve "
        "or send text.\n"
        "4. Only `complete / redact` exposes a redacted artifact; managed `submit` holds "
        "matches for edit.\n"
        "5. Never log raw text, matched substrings, policy configs, reports, or native "
        "exception text.\n"
        "6. Never add runtime network calls, model downloads, telemetry, or unguarded "
        "fallbacks.\n"
        "7. Explicitly call `cancel()` when abandoning work, release handles, and await "
        "engine shutdown (plus `destroy()` on Kotlin/JVM wrappers).\n"
        "8. Use strictly synthetic inputs in all tests and examples.\n\n"
        "---\n\n"
        f"{integration_md}\n"
    )


def build_llms_full_txt(base_url: str, version: str, capabilities: dict, root: pathlib.Path) -> str:
    sections = [
        f"# OnDeviceGuard Complete Reference (SDK v{version})\n\n"
        f"{source_notice(version)}\n\n"
        f"Canonical website: {base_url}/\n"
        "Repository: https://github.com/dhruv1110/OnDeviceGuard\n"
        "License: MIT OR Apache-2.0\n",
    ]

    for heading, rel_path in [
        ("Coding Agent Integration Guide", "docs/agents/INTEGRATION.md"),
        ("Guarded Forms, Sessions & Policy Packs", "docs/PACKS.md"),
        ("Local moderation and model setup", "docs/LOCAL_AI.md"),
        ("Detector Coverage, Decisions & Resource Budgets", "docs/COVERAGE.md"),
        ("Security & Privacy Boundaries", "SECURITY.md"),
        ("Architecture & Source Ownership", "docs/ARCHITECTURE.md"),
    ]:
        body = (root / rel_path).read_text(encoding="utf-8").strip()
        body = rewrite_md_links(body, base_url, rel_path)
        sections.append(f"---\n\n## Source: {heading} ({rel_path})\n\n{body}\n")

    det_lines = [
        "---\n\n## Complete Detector Inventory (capabilities.json)\n",
        "| Detector ID | Category | Label | View | Coverage |",
        "| --- | --- | --- | --- | --- |",
    ]
    for det in capabilities["detectors"]:
        det_lines.append(
            f"| `{det['id']}` | `{det['category']}` | `REDACTED_{det['label']}` | "
            f"`{det['view']}` | {det['coverage']} |"
        )
    sections.append("\n".join(det_lines) + "\n")

    pack_lines = [
        "---\n\n## Complete Pinned Pack Inventory (capabilities.json)\n",
        "| Pack ID | Direct Detectors | Included Packs | Dart Constant |",
        "| --- | --- | --- | --- |",
    ]
    for pack in capabilities["packs"]:
        dets = ", ".join(f"`{d}`" for d in pack.get("detectors", [])) or "—"
        incs = ", ".join(f"`{p}`" for p in pack.get("includes", [])) or "—"
        pack_lines.append(f"| `{pack['id']}` | {dets} | {incs} | `{dart_pack_const(pack['id'])}` |")
    sections.append("\n".join(pack_lines) + "\n")

    return "\n".join(sections)


MD_MIRRORS = {
    "docs/agents/INTEGRATION.md": "docs/integration.md",
    "docs/PACKS.md": "docs/packs.md",
    "docs/LOCAL_AI.md": "docs/local-ai.md",
    "docs/COVERAGE.md": "docs/coverage.md",
    "SECURITY.md": "docs/security.md",
    "docs/ARCHITECTURE.md": "docs/architecture.md",
    "docs/agents/SKILL.md": "skill.md",
}


def rewrite_md_links(text: str, base_url: str, source: str) -> str:
    """Resolve links relative to the source file before moving or combining guides."""

    def replace(match: re.Match) -> str:
        ref = urllib.parse.urlsplit(match[1])
        if ref.scheme or ref.netloc or ref.path.startswith("/"):
            return match[0]
        path = (
            posixpath.normpath(posixpath.join(posixpath.dirname(source), ref.path))
            if ref.path
            else source
        )
        if path == "docs/agents/capabilities.json":
            url = f"{base_url}/capabilities.json"
        elif path in MD_MIRRORS:
            url = f"{base_url}/{MD_MIRRORS[path]}"
        else:
            url = f"https://github.com/dhruv1110/OnDeviceGuard/blob/main/{path}"
        return f"]({urllib.parse.urlunsplit(('', '', url, ref.query, ref.fragment))})"

    return re.sub(r"\]\(([^)\s]+)\)", replace, text)


def example(markdown: str, language: str, marker: str) -> str:
    """Use the same copyable example on GitHub and the site."""
    blocks = re.findall(rf"^```{language}\n(.*?)\n```$", markdown, re.M | re.S)
    matches = [block for block in blocks if marker in block]
    if len(matches) != 1:
        raise ValueError(f"Expected one {language} example containing {marker}")
    return html.escape(matches[0], quote=False)


def build_site(
    output_dir: pathlib.Path = DEFAULT_OUTPUT,
    base_url: str = DEFAULT_BASE_URL,
    root: pathlib.Path = ROOT,
) -> pathlib.Path:
    base_url = base_url.rstrip("/")
    version = sdk_version(root)
    capabilities = load_capabilities(root)
    prompts = build_prompts(base_url, version)
    lastmod = lastmod_iso(root)
    det_count = str(len(capabilities["detectors"]))
    pack_count = str(len(capabilities["packs"]))

    if output_dir.exists():
        shutil.rmtree(output_dir)
    output_dir.mkdir(parents=True, exist_ok=True)

    # Copy static assets
    shutil.copytree(root / "site/assets", output_dir / "assets")
    (output_dir / ".nojekyll").write_text("", encoding="utf-8")

    # Shared layout template
    templates_dir = root / "site/templates"
    base_tpl = (templates_dir / "base.html").read_text(encoding="utf-8")

    readme = (root / "README.md").read_text(encoding="utf-8")
    local_ai = (root / "docs/LOCAL_AI.md").read_text(encoding="utf-8")
    shared_tokens = {
        "FLUTTER_FIRST_CHECK": example(readme, "dart", "Future<String?> prepareTextForSubmission("),
        "SWIFT_FIRST_CHECK": example(readme, "swift", "func submitChat("),
        "KOTLIN_FIRST_CHECK": example(readme, "kotlin", "suspend fun prepareText("),
        "RUST_FIRST_CHECK": example(readme, "rust", "async fn submit_chat("),
        "ANDROID_CONFIG": example(readme, "kotlin", "ndk { abiFilters"),
        "MODERATION_CHECK": example(local_ai, "dart", "Future<bool> maySendWithRules("),
        "BASE_URL": base_url,
        "SDK_VERSION": version,
        "REGISTRY_VERSION": registry_version(version),
        "SOURCE_NOTICE": html.escape(source_notice(version)),
        "DETECTOR_COUNT": det_count,
        "PACK_COUNT": pack_count,
        "UNIVERSAL_PROMPT": html.escape(prompts["universal"]),
        "FLUTTER_PROMPT": html.escape(prompts["flutter"]),
        "NATIVE_PROMPT": html.escape(prompts["native"]),
        "CUSTOM_PACK_PROMPT": html.escape(prompts["custom_pack"]),
        "DETECTOR_ROWS": render_detector_rows(capabilities),
        "PACK_ROWS": render_pack_rows(capabilities),
    }

    home_ld = [
        {
            "@context": "https://schema.org",
            "@type": "SoftwareSourceCode",
            "name": "OnDeviceGuard",
            "description": (
                "Check text before saving or sending it in Flutter, Swift, Kotlin or Rust. "
                "Redact supported payment identifiers and credentials on the device."
            ),
            "version": version,
            "url": f"{base_url}/",
            "codeRepository": "https://github.com/dhruv1110/OnDeviceGuard",
            "license": [
                "https://opensource.org/licenses/MIT",
                "https://www.apache.org/licenses/LICENSE-2.0",
            ],
            "programmingLanguage": ["Rust", "Dart", "Swift", "Kotlin"],
            "runtimePlatform": ["iOS 15+", "Android API 24+", "Rust"],
            "author": {"@type": "Person", "name": "dhruv1110"},
        },
        {
            "@context": "https://schema.org",
            "@type": "FAQPage",
            "mainEntity": [
                {
                    "@type": "Question",
                    "name": (
                        "Does OnDeviceGuard filter profanity, obfuscated slang, "
                        "and custom sensitive words?"
                    ),
                    "acceptedAnswer": {
                        "@type": "Answer",
                        "text": (
                            "In the source build, opt into moderation.profanityEn@v1, "
                            "moderation.promptInjection@v1, or pass your own multilingual "
                            "wordlists via termList@v1. Test both benign and disguised terms "
                            "before enabling broader matching."
                        ),
                    },
                },
                {
                    "@type": "Question",
                    "name": (
                        "Does OnDeviceGuard bundle a heavy AI model or require internet access?"
                    ),
                    "acceptedAnswer": {
                        "@type": "Answer",
                        "text": (
                            "The Rust engine runs locally and "
                            "contains zero networking, analytics, or bundled neural weights. "
                            "Apps that want nuanced semantic checks can optionally attach "
                            "their own on-device LLM via GuardEscalator in the source build."
                        ),
                    },
                },
                {
                    "@type": "Question",
                    "name": (
                        "What happens when a check times out, is canceled, or hits an input limit?"
                    ),
                    "acceptedAnswer": {
                        "@type": "Answer",
                        "text": (
                            "OnDeviceGuard fails closed. Incomplete, canceled, busy, or failed "
                            "evaluations never return allow or expose a redacted artifact."
                        ),
                    },
                },
                {
                    "@type": "Question",
                    "name": "Do Flutter, Swift, or Kotlin consumers need Rust installed?",
                    "acceptedAnswer": {
                        "@type": "Answer",
                        "text": (
                            "Released mobile packages include binaries. The source preview requires Rust. Supported Android ABIs are "
                            "arm64-v8a and x86_64."
                        ),
                    },
                },
            ],
        },
    ]

    def breadcrumb_ld(name: str, url: str) -> dict:
        return {
            "@context": "https://schema.org",
            "@type": "BreadcrumbList",
            "itemListElement": [
                {"@type": "ListItem", "position": 1, "name": "Home", "item": f"{base_url}/"},
                {"@type": "ListItem", "position": 2, "name": name, "item": url},
            ],
        }

    pages = [
        {
            "out": "index.html",
            "template": "home.html",
            "title": "OnDeviceGuard — On-Device PII, Profanity & AI Guardrails",
            "description": (
                "Check text on the device before saving or sending it. Try a payment card "
                "redaction in Flutter, Swift, Kotlin or Rust and see which SDK build you need."
            ),
            "canonical": f"{base_url}/",
            "asset_prefix": "./",
            "og_type": "website",
            "robots": "index, follow, max-snippet:-1, max-image-preview:large",
            "active": "home",
            "ld": home_ld,
            "in_sitemap": True,
            "priority": "1.0",
        },
        {
            "out": "docs/index.html",
            "template": "docs.html",
            "title": "Developer Guide & SDK Reference — OnDeviceGuard",
            "description": (
                "Integration guide for Flutter, Swift, Kotlin, and Rust: profanity & custom "
                "wordlists, PII redaction, streaming AI holdback, and local LLM escalation."
            ),
            "canonical": f"{base_url}/docs/",
            "asset_prefix": "../",
            "og_type": "article",
            "robots": "index, follow, max-snippet:-1, max-image-preview:large",
            "active": "docs",
            "ld": [
                {
                    "@context": "https://schema.org",
                    "@type": "TechArticle",
                    "headline": "OnDeviceGuard Developer Guide & SDK Reference",
                    "url": f"{base_url}/docs/",
                    "version": version,
                },
                breadcrumb_ld("Developer Guide", f"{base_url}/docs/"),
            ],
            "in_sitemap": True,
            "priority": "0.9",
        },
        {
            "out": "catalog/index.html",
            "template": "catalog.html",
            "title": f"{det_count} Detectors & {pack_count} Policy Packs — OnDeviceGuard",
            "description": (
                f"Search all {det_count} built-in PII, secret, profanity, prompt-injection & "
                f"wordlist detectors across {pack_count} pinned packs in OnDeviceGuard."
            ),
            "canonical": f"{base_url}/catalog/",
            "asset_prefix": "../",
            "og_type": "article",
            "robots": "index, follow, max-snippet:-1, max-image-preview:large",
            "active": "catalog",
            "ld": [
                {
                    "@context": "https://schema.org",
                    "@type": "TechArticle",
                    "headline": "OnDeviceGuard Detector & Pinned Pack Catalog",
                    "url": f"{base_url}/catalog/",
                    "version": version,
                },
                breadcrumb_ld("Catalog", f"{base_url}/catalog/"),
            ],
            "in_sitemap": True,
            "priority": "0.9",
        },
        {
            "out": "prompts/index.html",
            "template": "prompts.html",
            "title": "AI Coding Agent Prompts & llms.txt — OnDeviceGuard",
            "description": (
                "Ready-to-copy prompts for Cursor, Claude Code, Codex, and Antigravity to "
                "integrate OnDeviceGuard safely, plus llms.txt, llms-full.txt, and agents.txt."
            ),
            "canonical": f"{base_url}/prompts/",
            "asset_prefix": "../",
            "og_type": "article",
            "robots": "index, follow, max-snippet:-1, max-image-preview:large",
            "active": "prompts",
            "ld": [
                {
                    "@context": "https://schema.org",
                    "@type": "TechArticle",
                    "headline": "OnDeviceGuard AI Coding Agent Integration Prompts",
                    "url": f"{base_url}/prompts/",
                    "version": version,
                },
                breadcrumb_ld("AI Prompts", f"{base_url}/prompts/"),
            ],
            "in_sitemap": True,
            "priority": "0.9",
        },
        {
            "out": "404.html",
            "template": "404.html",
            "title": "Page Not Found — OnDeviceGuard",
            "description": (
                "The requested OnDeviceGuard documentation page could not be found. Browse the "
                "SDK overview, developer guide, detector catalog, or AI integration prompts."
            ),
            "canonical": f"{base_url}/404.html",
            "asset_prefix": f"{base_url}/",
            "og_type": "website",
            "robots": "noindex, follow",
            "active": "",
            "ld": [
                {
                    "@context": "https://schema.org",
                    "@type": "WebPage",
                    "name": "Page Not Found — OnDeviceGuard",
                    "url": f"{base_url}/404.html",
                }
            ],
            "in_sitemap": False,
            "priority": "0.0",
        },
    ]

    for page in pages:
        body_tpl = (templates_dir / page["template"]).read_text(encoding="utf-8")
        page_tokens = {
            **shared_tokens,
            "ASSET_PREFIX": page["asset_prefix"],
        }
        rendered_body = render_template(body_tpl, page_tokens)
        full_tokens = {
            **page_tokens,
            "TITLE": html.escape(page["title"]),
            "DESCRIPTION": html.escape(page["description"]),
            "CANONICAL_URL": page["canonical"],
            "OG_TYPE": page["og_type"],
            "ROBOTS": page["robots"],
            "JSON_LD": json_ld_script(page["ld"]),
            "NAV_HOME": ' aria-current="page"' if page["active"] == "home" else "",
            "NAV_DOCS": ' aria-current="page"' if page["active"] == "docs" else "",
            "NAV_CATALOG": ' aria-current="page"' if page["active"] == "catalog" else "",
            "NAV_PROMPTS": ' aria-current="page"' if page["active"] == "prompts" else "",
            "CONTENT": rendered_body,
        }
        out_path = output_dir / page["out"]
        out_path.parent.mkdir(parents=True, exist_ok=True)
        final_html = highlight_html_code_blocks(render_template(base_tpl, full_tokens))
        out_path.write_text(final_html, encoding="utf-8")

    # AI-first machine-readable endpoints
    (output_dir / "llms.txt").write_text(
        build_llms_txt(base_url, version, capabilities), encoding="utf-8"
    )
    (output_dir / "llms-full.txt").write_text(
        build_llms_full_txt(base_url, version, capabilities, root), encoding="utf-8"
    )
    (output_dir / "agents.txt").write_text(
        build_agents_txt(base_url, version, capabilities, root), encoding="utf-8"
    )
    shutil.copyfile(root / "docs/agents/capabilities.json", output_dir / "capabilities.json")
    for src_rel, dest_rel in MD_MIRRORS.items():
        dest = output_dir / dest_rel
        dest.parent.mkdir(parents=True, exist_ok=True)
        raw = (root / src_rel).read_text(encoding="utf-8")
        dest.write_text(rewrite_md_links(raw, base_url, src_rel), encoding="utf-8")

    # SEO: robots.txt & sitemap.xml
    (output_dir / "robots.txt").write_text(
        "User-agent: *\n"
        "Allow: /\n\n"
        f"Sitemap: {base_url}/sitemap.xml\n"
        f"# AI documentation index: {base_url}/llms.txt\n"
        f"# Agent manifest: {base_url}/agents.txt\n",
        encoding="utf-8",
    )

    urlset = ET.Element("urlset", xmlns="http://www.sitemaps.org/schemas/sitemap/0.9")
    for page in pages:
        if not page["in_sitemap"]:
            continue
        url_el = ET.SubElement(urlset, "url")
        ET.SubElement(url_el, "loc").text = page["canonical"]
        ET.SubElement(url_el, "lastmod").text = lastmod
        ET.SubElement(url_el, "changefreq").text = "weekly"
        ET.SubElement(url_el, "priority").text = page["priority"]
    ET.indent(urlset, space="  ")
    sitemap_bytes = ET.tostring(urlset, encoding="utf-8", xml_declaration=True) + b"\n"
    (output_dir / "sitemap.xml").write_bytes(sitemap_bytes)

    return output_dir


class _SEOParser(HTMLParser):
    def __init__(self) -> None:
        super().__init__()
        self.h1_count = 0
        self.in_title = False
        self.title = ""
        self.metas: dict[str, str] = {}
        self.links: list[tuple[str, str, str]] = []
        self.refs: list[str] = []
        self.ids: set[str] = set()
        self.in_ld = False
        self.ld_buf = ""
        self.ld_blocks: list[str] = []

    def handle_starttag(self, tag: str, attrs: list[tuple[str, str | None]]) -> None:
        attr_map = {k.lower(): (v or "") for k, v in attrs}
        t = tag.lower()
        if element_id := attr_map.get("id"):
            _require(element_id not in self.ids, f"Duplicate element ID {element_id}")
            self.ids.add(element_id)
        if copy_target := attr_map.get("data-copy-target"):
            self.refs.append("#" + copy_target)
        if t == "h1":
            self.h1_count += 1
        elif t == "title":
            self.in_title = True
        elif t == "meta":
            key = attr_map.get("name") or attr_map.get("property")
            if key:
                self.metas[key.lower()] = attr_map.get("content", "")
        elif t == "link":
            self.links.append(
                (
                    attr_map.get("rel", "").lower(),
                    attr_map.get("href", ""),
                    attr_map.get("type", "").lower(),
                )
            )
            if attr_map.get("href"):
                self.refs.append(attr_map["href"])
        elif t == "a" and attr_map.get("href"):
            self.refs.append(attr_map["href"])
        elif t in ("script", "img") and attr_map.get("src"):
            self.refs.append(attr_map["src"])
        if t == "script" and attr_map.get("type", "").lower() == "application/ld+json":
            self.in_ld = True
            self.ld_buf = ""

    def handle_endtag(self, tag: str) -> None:
        t = tag.lower()
        if t == "title":
            self.in_title = False
        elif t == "script" and self.in_ld:
            self.in_ld = False
            self.ld_blocks.append(self.ld_buf.strip())

    def handle_data(self, data: str) -> None:
        if self.in_title:
            self.title += data
        if self.in_ld:
            self.ld_buf += data


def _require(condition: bool, message: str) -> None:
    if not condition:
        raise ValueError(message)


def _check_internal_ref(
    ref: str,
    page_path: pathlib.Path,
    output_dir: pathlib.Path,
    base_url: str,
    anchors: dict[pathlib.Path, set[str]],
) -> None:
    if not ref or ref.startswith(("mailto:", "tel:")):
        return
    parsed = urllib.parse.urlsplit(ref)
    if parsed.scheme or parsed.netloc:
        url = parsed._replace(query="", fragment="").geturl()
        if url != base_url and not url.startswith(base_url + "/"):
            return
        target = output_dir / url[len(base_url) :].lstrip("/")
    elif not parsed.path:
        target = page_path
    elif parsed.path.startswith("/"):
        target = output_dir / parsed.path.lstrip("/")
    else:
        target = (page_path.parent / parsed.path).resolve()

    if target.is_dir():
        target = target / "index.html"
    _require(
        target.is_file(),
        f"Broken internal reference '{ref}' in {page_path.relative_to(output_dir)}",
    )
    if parsed.fragment and target.suffix == ".html":
        _require(
            urllib.parse.unquote(parsed.fragment) in anchors.get(target.resolve(), set()),
            f"Missing anchor '{ref}' in {page_path.relative_to(output_dir)}",
        )


def validate_site(
    output_dir: pathlib.Path = DEFAULT_OUTPUT,
    base_url: str = DEFAULT_BASE_URL,
    root: pathlib.Path = ROOT,
) -> None:
    base_url = base_url.rstrip("/")
    version = sdk_version(root)
    capabilities = load_capabilities(root)

    required_files = [
        ".nojekyll",
        "index.html",
        "docs/index.html",
        "catalog/index.html",
        "prompts/index.html",
        "404.html",
        "assets/styles.css",
        "assets/app.js",
        "assets/favicon.svg",
        "assets/og-card.png",
        "assets/manifest.webmanifest",
        "robots.txt",
        "sitemap.xml",
        "llms.txt",
        "llms-full.txt",
        "agents.txt",
        "capabilities.json",
        "skill.md",
        "docs/integration.md",
        "docs/local-ai.md",
        "docs/packs.md",
        "docs/coverage.md",
        "docs/security.md",
        "docs/architecture.md",
    ]
    for rel in required_files:
        _require((output_dir / rel).is_file(), f"Missing built site file: {rel}")

    # Exact capabilities.json parity
    _require(
        (output_dir / "capabilities.json").read_bytes()
        == (root / "docs/agents/capabilities.json").read_bytes(),
        "Built capabilities.json drifted from docs/agents/capabilities.json",
    )

    # Collect all destinations before resolving cross-page fragments.
    anchors = {}
    references = {}
    for html_file in sorted(output_dir.rglob("*.html")):
        content = html_file.read_text(encoding="utf-8")
        _require(
            not PLACEHOLDER_RE.search(content),
            f"Unresolved template placeholder in {html_file.relative_to(output_dir)}",
        )
        parser = _SEOParser()
        parser.feed(content)

        rel_name = str(html_file.relative_to(output_dir))
        _require(parser.h1_count == 1, f"Expected exactly 1 <h1> in {rel_name}")
        _require(10 <= len(parser.title.strip()) <= 75, f"Title length out of bounds in {rel_name}")
        desc = parser.metas.get("description", "")
        _require(60 <= len(desc) <= 175, f"Meta description length out of bounds in {rel_name}")

        canonicals = [href for rel, href, _ in parser.links if rel == "canonical"]
        _require(
            len(canonicals) == 1 and canonicals[0].startswith(base_url),
            f"Missing or invalid canonical link in {rel_name}",
        )
        llms_links = [
            href for rel, href, mime in parser.links if rel == "alternate" and mime == "text/plain"
        ]
        _require(
            any(href == f"{base_url}/llms.txt" for href in llms_links),
            f"Missing llms.txt alternate link in {rel_name}",
        )

        for meta_key in (
            "og:type",
            "og:title",
            "og:description",
            "og:url",
            "og:image",
            "twitter:card",
            "twitter:title",
            "twitter:description",
            "twitter:image",
        ):
            _require(bool(parser.metas.get(meta_key)), f"Missing {meta_key} in {rel_name}")

        _require(len(parser.ld_blocks) >= 1, f"Missing JSON-LD structured data in {rel_name}")
        for raw_ld in parser.ld_blocks:
            parsed_ld = json.loads(raw_ld)
            _require(
                "@context" in parsed_ld and "@type" in parsed_ld,
                f"Invalid JSON-LD block in {rel_name}",
            )

        anchors[html_file.resolve()] = parser.ids
        references[html_file] = parser.refs

    for html_file, refs in references.items():
        for ref in refs:
            _check_internal_ref(ref, html_file, output_dir, base_url, anchors)

    # Validate sitemap.xml
    tree = ET.fromstring((output_dir / "sitemap.xml").read_text(encoding="utf-8"))
    ns = {"s": "http://www.sitemaps.org/schemas/sitemap/0.9"}
    locs = {el.text for el in tree.findall("s:url/s:loc", ns)}
    expected_locs = {
        f"{base_url}/",
        f"{base_url}/docs/",
        f"{base_url}/catalog/",
        f"{base_url}/prompts/",
    }
    _require(locs == expected_locs, f"Unexpected sitemap.xml URLs: {locs}")

    # Validate robots.txt
    robots = (output_dir / "robots.txt").read_text(encoding="utf-8")
    _require(f"Sitemap: {base_url}/sitemap.xml" in robots, "robots.txt missing Sitemap URL")
    _require(f"{base_url}/llms.txt" in robots, "robots.txt missing llms.txt pointer")

    # Validate AI-first text files and capability completeness
    catalog_html = (output_dir / "catalog/index.html").read_text(encoding="utf-8")
    llms_txt = (output_dir / "llms.txt").read_text(encoding="utf-8")
    llms_full = (output_dir / "llms-full.txt").read_text(encoding="utf-8")
    agents_txt = (output_dir / "agents.txt").read_text(encoding="utf-8")

    for name, text in (
        ("llms.txt", llms_txt),
        ("llms-full.txt", llms_full),
        ("agents.txt", agents_txt),
    ):
        _require(version in text, f"{name} missing SDK version {version}")
        _require(base_url in text, f"{name} missing base URL {base_url}")
        _require(not PLACEHOLDER_RE.search(text), f"Unresolved placeholder in {name}")

    for det in capabilities["detectors"]:
        det_id = det["id"]
        _require(det_id in catalog_html, f"Detector {det_id} missing from catalog/index.html")
        _require(det_id in llms_full, f"Detector {det_id} missing from llms-full.txt")

    for pack in capabilities["packs"]:
        pack_id = pack["id"]
        _require(pack_id in catalog_html, f"Pack {pack_id} missing from catalog/index.html")
        _require(pack_id in llms_full, f"Pack {pack_id} missing from llms-full.txt")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=pathlib.Path, default=DEFAULT_OUTPUT)
    parser.add_argument("--base-url", default=DEFAULT_BASE_URL)
    parser.add_argument(
        "--check",
        action="store_true",
        help="Build into a temporary directory and run all SEO, link, and AI-endpoint validations.",
    )
    args = parser.parse_args()

    if args.check:
        with tempfile.TemporaryDirectory(prefix="ondeviceguard-site-check-") as tmp:
            tmp_out = pathlib.Path(tmp) / "site"
            build_site(output_dir=tmp_out, base_url=args.base_url)
            validate_site(output_dir=tmp_out, base_url=args.base_url)
        print("Website build, SEO, link, and AI-first endpoint checks passed.")
        return 0

    out = build_site(output_dir=args.output, base_url=args.base_url)
    validate_site(output_dir=out, base_url=args.base_url)
    print(f"Built and validated OnDeviceGuard website at {out}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
