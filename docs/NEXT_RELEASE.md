# OnDeviceGuard 0.2.0-beta.1 release candidate

**Unpublished beta for integration testing.** This release adds local impact
counts, whole-form submission, streaming and moderation to the shared Rust
engine and the Flutter, Swift and Kotlin SDKs. All four use one version.
Use [matching local artifacts](../CONTRIBUTING.md#producer-build-and-verify)
until the corresponding public packages have been verified.

## Target versions

| SDK | Exact pin after publication | Upgrade check |
| --- | --- | --- |
| Flutter | `ondevice_guard: 0.2.0-beta.1` | Rebuild the app with both native plugins. Check the preview flag and metrics endpoint. |
| Kotlin / Android | `io.github.dhruv1110:ondevice-guard:0.2.0-beta.1` | Resolve the new AAR and its native libraries together. Check API 24+ and the supported ABIs. |
| Swift / Apple | `OnDeviceGuard` at `exact: "0.2.0-beta.1"` | Verify tag `v0.2.0-beta.1` and the XCFramework checksum in its SwiftPM manifest. |
| Rust | `ondevice-guard-core = "=0.2.0-beta.1"` | Refresh the application lockfile and review exhaustive matches and result literals. |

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
  contains 56 detector definitions and 60 pinned packs, counting revisions.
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
- Experiment with a local compact classifier for selective escalation. The SDK
  ships without learned weights. See [evaluation and limitations](BENCHMARKS.md).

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

## Hosted dry run

[Release SDK](https://github.com/dhruv1110/OnDeviceGuard/actions/runs/53093506044)
prepared candidate `e91eb9e` from [merged PR #22](https://github.com/dhruv1110/OnDeviceGuard/commit/2a8649f961921a9297c11649b2bcb22d561bb8e3).
All nine [validation jobs](https://github.com/dhruv1110/OnDeviceGuard/actions/runs/53094340375/attempts/2)
passed together on attempt 2. On the first attempt, the Android privacy job
failed before its positive controls passed. The rerun on the 16 KB emulator
passed the controls and log inspection and observed zero outbound attempts.
[Dry-run verification and cleanup](https://github.com/dhruv1110/OnDeviceGuard/actions/runs/53099141125)
succeeded. No release tag was created.

## Release checklist

1. Recheck version availability and publisher access. For an approved live
   launch, follow [the release procedure](RELEASING.md#launch) with
   `release_type=exact` and `version=0.2.0-beta.1`. A dry run never reserves
   a version or publishes a package.
2. Verify both source jobs and [all six qualification jobs](QUALIFICATION.md#hosted-checks)
   on the same live candidate and attempt. Keep simulator, emulator and host
   privacy evidence separate from physical-device testing and independent
   accuracy review.
3. Verify fresh consumers on all four channels and the `publication-complete.json`
   receipt before updating public installation examples. Review the metadata
   sync PR against the published tag.
