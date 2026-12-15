#!/usr/bin/env python3
"""Build an offline HTML reference from the exact public Kotlin declarations."""

import argparse
import html
import pathlib
import re
import tomllib

ROOT = pathlib.Path(__file__).resolve().parents[1]


def render(destination):
    version = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["package"]["version"]
    source = (ROOT / "generated/io/github/dhruv1110/ondeviceguard/ondevice_guard.kt").read_text()
    declarations = []
    patterns = [
        r"public interface (?:GuardEngine|EvaluationHandle|TextSnapshot|ValidatedPolicy)Interface\s*\{.*?companion object",
        r"data class \w+\s*\(.*?\)\s*\{",
        r"enum class \w+\s*\{.*?companion object",
    ]
    for pattern in patterns:
        declarations.extend(
            re.sub(r"\s*companion object$", "\n}", match)
            for match in re.findall(pattern, source, re.S)
        )
    if not declarations:
        raise ValueError("Generated public Kotlin declarations were not found")
    sections = [
        "<!doctype html><html lang='en'><meta charset='utf-8'><title>OnDeviceGuard Kotlin reference</title><body>",
        f"<h1>OnDeviceGuard Kotlin reference</h1><p>Version {html.escape(version)}. Generated from the same Kotlin source shipped in the sources JAR.</p>",
        "<h2>Lifecycle</h2><pre>val engine = GuardEngine(null)\n// Managed v2 session:\nengine.textSession(GuardPacks.CONTACT_ALL_V1, GuardPacks.CREDENTIALS_ALL_V1).use { session -&gt;\n    val accepted = session.submit(text) { checked -&gt; sendSuspending(checked) }\n    val outcome = session.redact(text) // redactedText is non-null only on COMPLETE / REDACT\n}\n// Low-level v1 flow:\nval policy = engine.validatePolicy(defaultPolicy())\nval snapshot = engine.captureText(text)\nval job = engine.startText(snapshot, policy)\nval result = job.result() // suspend\n// Read job.readRedactedText() only for COMPLETE / REDACT.\njob.release(); snapshot.release(); engine.shutdown()\njob.destroy(); snapshot.destroy(); policy.destroy(); engine.destroy()</pre>",
        "<p>shutdown() suspends until worker quiescence; generated AutoCloseable.close() only disposes a wrapper. Call cancel() explicitly when needed.</p>",
        "<h2>API declarations</h2><pre>" + html.escape("\n\n".join(declarations)) + "</pre>",
        "<h2>Coverage and resource contract</h2><pre>"
        + html.escape((ROOT / "docs/COVERAGE.md").read_text())
        + "</pre>",
        "<p>Project source: MIT OR Apache-2.0. Third-party notices and covered source are supplied in the third-party classifier archive.</p></body></html>",
    ]
    output = pathlib.Path(destination)
    output.mkdir(parents=True, exist_ok=True)
    (output / "index.html").write_text("\n".join(sections))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("destination")
    render(parser.parse_args().destination)
