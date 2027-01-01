# OnDeviceGuard 0.2.0

**First stable release of the deterministic SDK.** Flutter, Swift, Kotlin
and Rust share one version and one policy engine. The stable APIs cover
text checks, redacted copies, whole-form submission, streaming, JSON
protection, scoped aliases, policy comparison and in-memory impact metrics.

## Feature status

- **Stable** workflows require a complete result before releasing protected
  output. Review the [coverage contract](COVERAGE.md) and test the exact
  fields, languages and device workloads you support.
- **Preview** packs include English phone v2 and multilingual moderation.
  They are opt-in. Broader matching can introduce false alarms.
- **Experimental** [English Lite](MODERATION.md#english-lite) adds a built-in
  spelling classifier to the English v2 list. Pin Lite v2 for repeated letters,
  masked spellings and narrow quoted-example handling. Model-only matches request
  review. [Compare v1 and v2 on synthetic messages](BENCHMARKS.md#english-lite-classifier). Contextual classification still requires an app-provided adapter. See [adding context to keyword checks](LOCAL_AI.md#add-context-to-keyword-checks).

## Installation

Check the [GitHub release](https://github.com/dhruv1110/OnDeviceGuard/releases)
for completed publication before using the registry pins. Until then, use
[matching local artifacts](../CONTRIBUTING.md#producer-build-and-verify).
The hosted qualification profile covers simulators and emulators. Test on
your target devices before deployment.

| SDK | Exact pin after publication | Upgrade check |
| --- | --- | --- |
| Flutter | `ondevice_guard: 0.2.0` | Rebuild the app with both native plugins. Check the preview flag and metrics endpoint. |
| Kotlin / Android | `io.github.dhruv1110:ondevice-guard:0.2.0` | Resolve the new AAR and its native libraries together. Check API 24+ and the supported ABIs. |
| Swift / Apple | `OnDeviceGuard` at `exact: "0.2.0"` | Verify tag `v0.2.0` and the XCFramework checksum in its SwiftPM manifest. |
| Rust | `ondevice-guard-core = "=0.2.0"` | Refresh the application lockfile and review exhaustive matches and result literals. |

## Upgrading from the previous betas

The [0.1.0-beta.3 GitHub release](https://github.com/dhruv1110/OnDeviceGuard/releases/tag/v0.1.0-beta.3)
contains Swift assets. Its [publication run](https://github.com/dhruv1110/OnDeviceGuard/actions/runs/49215659364)
stopped at Maven Central with HTTP 429. During preparation, [pub.dev](https://pub.dev/packages/ondevice_guard/versions),
[Maven Central](https://repo.maven.apache.org/maven2/io/github/dhruv1110/ondevice-guard/maven-metadata.xml)
and [crates.io](https://crates.io/crates/ondevice-guard-core/versions) each listed only `0.1.0-beta.2`.

- If you use **beta.2**, review the [beta.3 changes](../packages/ondevice_guard/CHANGELOG.md#010-beta3)
  as well. These include pinned policy packs, managed text sessions and guarded
  Flutter forms. Start with the [pack guide](PACKS.md) before adopting the new workflows.
- If you use **beta.3**, keep existing pack revisions pinned while testing the changes
  below. Use [policy comparison](WORKFLOWS.md#compare-stage-and-roll-back) to
  review changed findings and decisions before switching plans.

## Changes since beta.3

- Read [engine-local counts](WORKFLOWS.md#local-impact-metrics) for terminal text
  decisions, copies read, JSON operations and streams. Rebuild both sides of
  the Flutter bridge together for the preview flag and new metrics endpoint.
  A redaction decision and the first native read of a redacted copy count
  separately. Each engine starts at zero and keeps its counts in memory.
  The SDK never sends them.
  See [snapshot and export timings](BENCHMARKS.md#local-impact-metrics).
- Open a [bounded workflow](WORKFLOWS.md) for JSON, scoped pseudonyms or a
  paired comparison. Select one of eight preset policies or supply your own.
- [Check all submitted fields](PACKS.md#submit-multiple-fields) under one plan.
  Pass the expected names to hold missing or unexpected fields. Save only the
  checked values delivered to the submission callback.
- Separate English moderation actions or enable Hindi, Hinglish and Spanish
  starter lists. Review exhaustive switches for `threat`, `selfHarmDisclosure`
  and `selfHarmEncouragement`. Schema 3 accepts per-category thresholds and actions.
- Stream token output through dynamic holdback. Choose inline redaction or hold
  on the first match. Hosts must handle partial output and terminal holds.
- Request [contextual profanity and prompt-injection checks](LOCAL_AI.md)
  in one local callback. Update exhaustive switches for the new `profanity`
  category and ensure the adapter returns both verdicts.
- Train optional [sparse classifier heads](BENCHMARKS.md#train-a-sparse-head).
  The engine stores only nonzero weights when that saves space.
- Configure a local semantic callback. Rust enforces input size, privacy profile,
  pre-redaction, deadlines, nonce binding and final action precedence.
- Use the opt-in moderation packs or an app-owned term list. The source catalog
  contains 58 detector definitions and 62 pinned packs, counting revisions.
- Select [contact checks](PACKS.md#choose-contact-checks) for Unicode domains,
  escaped underscores, labeled phone numbers and attached extensions. Older
  pinned selections retain their previous rules. For English call cues and spaced
  extensions try `contact.phone@v2` or `contact.all@v3`. Replace the previous
  selection to avoid duplicates. [Held-out tests](BENCHMARKS.md#english-phone-comparison)
  found more exact matches and more false positives. Misses and span errors remain.
- Streamed number groups now stay together across chunk boundaries. A match
  crossing emitted text holds the stream.
- The [experimental recall trainer](BENCHMARKS.md#compare-recall-with-a-baseline)
  exports a single calibrated head and compares it against a baseline.
- Export content-free diagnostic bundles and test the shipped APIs from the
  Flutter, iOS and Android labs. Queue wait and worker time are reported separately.
- The Flutter CI job now requires 90% public API documentation coverage.
  [PR #22](https://github.com/dhruv1110/OnDeviceGuard/pull/22) reached
  603 of 639 elements (94.37%) on the generated Dartdoc index.
- Experiment with a local compact classifier for selective escalation. Supply your own
  calibrated semantic model. See [evaluation and limitations](BENCHMARKS.md).

## Migration

Rebuild all native artifacts together. Keep Flutter, Swift, Kotlin and the Rust
core on the same revision. Existing v1 and v2 snapshots retain their behavior.
Use a deterministic plan for streaming and a separate snapshot for full-document
semantic checks. Passing a semantic plan to a stream now returns
`InvalidConfiguration`. Rust callers exhaustively matching `EscalationTrigger`
must handle `CompactCascade`. The enum now owns model data and uses `Clone`
instead of `Copy`. Include `queue_wait_micros` when constructing Rust
`EvaluationResult` values in fixtures. Check generated result constructors
in mobile test doubles too. Re-run cancellation, incomplete coverage and
closed-engine tests. These outcomes must always hold the submission.

## Verification

The [release workflow](RELEASING.md#launch) generates the nine version files,
Swift checksum and versioned [changelog](../packages/ondevice_guard/CHANGELOG.md)
together. Every release candidate requires both source jobs and
[all six qualification jobs](QUALIFICATION.md#hosted-checks) on one attempt.
The earlier beta rehearsal does not qualify 0.2.0.

Publication completes after fresh consumers pass on all four channels and the
GitHub release contains `publication-complete.json`. Check that receipt before
adopting the packages. See [production readiness](PRODUCTION_READINESS.md)
for the separate accuracy, stress and device checks.
