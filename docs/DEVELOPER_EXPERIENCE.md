# Developer experience review

**December 26, 2026.** A Flutter developer can get from the published package
to a working single-field redaction with the documented Gradle settings. The
biggest remaining obstacle is choosing a build. Developers who need complete
form submission, wordlists or streaming must build matching native artifacts
from source. That adds Rust and mobile build tools before the first check.

This is a task walkthrough and a review of published research. We have no
observed user completion times, satisfaction scores or adoption rates.

## What we tested

| Developer task | Evidence | Remaining friction |
| --- | --- | --- |
| Install Flutter and check a support message | Created a fresh Android app, pinned pub.dev 0.1.0-beta.2, applied minSdk and ABI settings, built it and ran the README function on a 16 KB emulator. A synthetic card was redacted and clean text passed unchanged. | The host still manages multiple handles. The published package needs a simple, reusable single-check path with cancellation and cleanup. |
| Copy the native quick start | Compiled Kotlin against the Maven beta.2 dependency. Type-checked Swift against the beta.3 tag’s generated API, session and pack sources. Checked the Rust snippet against the local crate. | Full SwiftPM installation, native-only runtime onboarding and version upgrades need separate clean consumers. |
| Protect several fields | Analyzed the source form example and exercised edit, submit, interruption and close paths with the real plugin on Android and iOS simulators. | Every alternate submission path must use the same policy. Include expected field names. Avoid sending a newly edited value after an earlier approval. |
| Choose a feature on a narrow screen | Reviewed the rendered site at 360, 390, 768 and 1280 CSS pixels. Verified page widths, copy target IDs and arrow-key navigation across platform tabs. | Physical screen readers, focus order throughout the site, enlarged fonts and actual clipboard permissions need independent checks. |

A clean consumer uncovered a Kotlin example that relied on a helper available
in a source tag but unresolved in the tested Android build. The published
quick start now uses strict UTF-8 conversion and a bounded input check.
The Flutter install command previously led straight into a source-only
wordlist example. The home page and developer guide now use the same
standalone function as the README. The guide keeps wide examples and tables
scrollable inside their own containers on phones.

## Follow-up checks

The [README](../README.md#adopt-the-sdk) and site now share one example per
platform. The Kotlin beta.2 example compiled with JVM target 17. Targeting
1.8 failed because the example uses inline calls compiled for 17. The Swift
example type-checked against the beta.3 generated module. Dart analysis
passed for the pub.dev helper, source form, policy builder and
[model-free moderation example](LOCAL_AI.md#try-the-built-in-checks).
A local Rust consumer confirmed the expected card, clean and moderation
results and loaded the builder's default JSON.

The guide now links directly to each platform and includes troubleshooting.
The browser checks covered widths from 320 to 1,280 CSS pixels. They verified
that the guide links reach the right headings, code targets contain text,
and keyboard navigation switches platform tabs. The browser illustrations
use simulated decisions. They provide no model accuracy or latency evidence.

## How the research informed the changes

- Developers can struggle to identify why an API exists and how calls fit
  together. Start with a concrete save operation, then show how to interpret
  its result and handle failure. [Robillard and DeLine, A field study of API learning obstacles](https://www.microsoft.com/en-us/research/publication/field-study-api-learning-obstacles/)
- Some readers start with examples and others look for a model of how the
  API works. The version table leads to a working snippet and the coverage
  guide explains what a complete decision means. [Meng, Steinhardt and Schubert, Application Programming Interface Documentation](https://journals.sagepub.com/doi/full/10.1177/0047281617721853)
- State the action, its context and its expected outcome. The first test now
  gives a specific input, exact result and clean control.
  [Google developer documentation guide on procedures](https://developers.google.com/style/procedures)

## Priorities for adoption

1. Publish a consistent, qualified set of registry and native packages.
   Show the first supported version for each feature. Until then, keep
   [install instructions](../README.md#adopt-the-sdk) separate from
   [source-only workflows](PACKS.md).
2. Run clean consumer checks for every quick start during release
   qualification. Pin the dependency, compile the pasted code, test a match
   and a clean control, reject a failed check and close the engine.
3. Check whether the [troubleshooting guide](../README.md#troubleshoot-a-first-check)
   resolves common failures. When busy, keep the action
   held and coalesce previews. After an edit, discard the stale result.
   On a missing native symbol, compare package and binary versions before
   rebuilding. On incomplete coverage, inspect rule availability and
   limits without logging input or a report.
4. Observe first-time developers using their own platform. Ask them to pick
   a build, check a field, handle cancellation, protect a second save path
   and explain the limits of the result. Record time to first correct check,
   wrong-version attempts, requests for help and unsafe saves. Use synthetic
   inputs only. A successful build alone does not establish usability.
