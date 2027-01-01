# Manual Test Apps (`test_apps/`)

Internal, decluttered mobile apps for manually verifying **all** OnDeviceGuard SDK features
against your local repository changes—without bloating the public
[Flutter example](../packages/ondevice_guard/example/README.md) or altering release
qualification artifacts.

All three apps share the same **2-tab hybrid layout**:
1. **Playground** — Instant sandbox with guided synthetic sample chips, a collapsible
   **Policy** sheet (presets, pack toggles, mandatory rules, exclusions, overrides, custom
   regex & allowlists), and a structured result dashboard showing **verdict, exact scan time,
   queue wait, detection method/algorithm, evidence, view, UTF-16/UTF-8 spans, and rule coverage**.
2. **Suites** — Extensible list of dedicated guided labs (Forms, Service, v1/Limits/Stress,
   **Streaming Holdback**, **Lexicon & Local LLM Escalation**, and Catalog/Diff/Notices).
   Adding a future SDK feature is a single new screen + one registry entry without changing navigation.

In **Lexicon & Local LLM Escalation**, the English Lite v2 case runs the actual
built-in model. A spelling variant must request review with no redacted copy.
The clean control includes a quoted spelling example and must allow submission. Other semantic callbacks are simulated.

All apps use **strictly synthetic inputs**, transmit nothing over the network, and never
log user input, matches, policies, or native exceptions.

| App | Platform & API Tested | Guide |
| --- | --- | --- |
| [`flutter/`](flutter/) | Flutter Dart API + Pigeon + Swift/Kotlin bridges + Rust core (iOS & Android) | [Flutter setup & test checklist](flutter/README.md) |
| [`ios/`](ios/) | Direct Swift / SwiftPM `OnDeviceGuard` API (iOS 15+) | [iOS setup & test checklist](ios/README.md) |
| [`android/`](android/) | Direct Kotlin / Android AAR `io.github.dhruv1110:ondevice-guard` API (API 24+) | [Android setup & test checklist](android/README.md) |

### Local impact metrics

Run the 100-round workflow lab in the Android or iOS test app or the Flutter
escalation suite. Each round checks that one JSON document was redacted and
one input was pseudonymized. The impact timing measures a local snapshot.
The Swift and Kotlin labs also time JSON export. The [Flutter benchmark](../docs/BENCHMARKS.md#local-impact-metrics)
checks the full service path through both native adapters.
A new engine starts at zero. No test uploads counts.

### Whole-form submission

In the Flutter Service suite, run the session with one policy. The initial
synthetic card should hold both fields. Replace it with `Ready` and check
that the callback fires once. The lab also submits an incomplete form as a
negative control. The Swift and Kotlin Limits suites exercise missing, matched
and clean fields in the Error Battery. No callback performs a real write.

## Step 1: Build local native artifacts (required after Rust/FFI changes)

From the repository root (see [CONTRIBUTING.md](../CONTRIBUTING.md#producer-build-and-verify)
for toolchain prerequisites):

```sh
python3 tools/third_party.py
python3 tools/build_native.py all
python3 tools/stage_maven.py
```

Each app picks up the locally built artifacts automatically:
- **iOS (`test_apps/ios/`):** Root [`Package.swift`](../Package.swift) auto-detects
  `artifacts/apple/OnDeviceGuardFFI.xcframework`.
- **Android (`test_apps/android/`):** Auto-detects `native/android/build/maven` (or
  `ONDEVICE_GUARD_MAVEN_REPOSITORY`) and reads the SDK version from
  `native/android/guard/build.gradle.kts`.
- **Flutter (`test_apps/flutter/`):** Depends on `../../packages/ondevice_guard` by path,
  uses the locally copied iOS XCFramework, and auto-detects `native/android/build/maven`.

## Step 2 (Physical iPhones only): Local git-ignored Xcode signing

Never commit an Apple Team ID or Developer ID into `project.pbxproj`. Both
`test_apps/flutter/ios/` and `test_apps/ios/` optionally include a single git-ignored file:

```sh
cp test_apps/ios_signing.local.xcconfig.example test_apps/ios_signing.local.xcconfig
# Edit test_apps/ios_signing.local.xcconfig and set DEVELOPMENT_TEAM (and optional APP_BUNDLE_ID_SUFFIX).
```

Simulator builds work out of the box without creating this file.

## Step 3: Load on a mobile device or simulator/emulator

- [Load & test the Flutter app](flutter/README.md)
- [Load & test the native iOS app](ios/README.md)
- [Load & test the native Android app](android/README.md)


The sixth check in the escalation lab uses a synthetic constant-output INT8 model.
It must block locally even when the adapter would fail. This tests the SDK wiring
and terminal decision only. It cannot measure classifier accuracy.


## Device stress checklist for Flutter, iOS and Android

Use a matching source build on each device. Record the OS, build, memory class,
timings and counts only. Never paste actual customer data into a lab.

1. Run the limits and cancellation suite. Check that exhausted capacity holds
   the operation and a new clean check succeeds after release.
2. In the form lab, edit a clean draft while a preview is pending. Replace it
   with a synthetic card sample and submit. Verify the stale check cannot save.
3. In the streaming lab, split a synthetic match across chunks. Background
   and resume the app during delivery. Check for early disclosure, duplicate
   completion or a late callback after leaving the screen.
4. Repeat with OS memory pressure. Check retained inputs, jobs and snapshots
   after the worker drains. Close and reopen the screen before a clean control.

The [automated runs](../docs/BENCHMARKS.md#stress-and-resource-checks) provide
a baseline. Simulated signals cannot establish OS suspension or recovery.

### Contact v3 streaming scenario

Choose **Contact v3** in the streaming suite on each platform. The chunks
split an area code and the extension marker. Inline mode should produce
`Call us at [REDACTED_PHONE_NUMBER]. Order ID: 202.555.0104`. Hold mode
must suppress the number and extension.

### Contact v2 streaming scenario

Open the streaming suite on Flutter, Android or iOS. Choose **Contact v2**.
The sample splits a labeled phone number, an extension and a Unicode domain
across tokens. In redaction mode expect
`Phone: [REDACTED_PHONE_NUMBER] and [REDACTED_EMAIL_ADDRESS]`.
In hold mode expect a terminal hold. The other scenarios keep the original
contact pack so you can compare buffering behavior.

## Try local moderation without a download

In each app open Suites and select the lexicon and escalation lab.
The first check uses `moderation.all@v2`: synthetic `w4nk3rs` and `d1psh1t`
must produce two profanity placeholders. A clean sentence about identity and
sexual health must remain allowed. Build matching native artifacts first;
the old `v1` selections still use their original vocabulary. See the
[v2 selection criteria](../docs/MODERATION.md).
An instruction override blocks before the simulated model runs. The fallback
then returns a negative prompt-injection verdict and a positive profanity
verdict on a synthetic message. Expect a block. A managed adapter offered
to a strict policy must receive no text. These are wiring tests with
simulated verdicts. [Connect a real model](../docs/LOCAL_AI.md) separately.

## Workflow measurements

Use the escalation and lexicon suite on each platform. A synthetic profanity
verdict now takes the category override and blocks despite a review default.
Flutter times 100 combined JSON, alias and three-sample comparison rounds.
In the native labs choose **Benchmark protection and policy changes**. These
also check a clean 10 KiB string and verify zero outstanding jobs, retained
original bytes and snapshots after shutdown. Record device, OS, thermal state
and build configuration separately.

For an automated run launch the iOS lab with `-guardBenchmark` or the
debug Android lab with `--ez guardBenchmark true`. Read only the new
`Documents/qualification.json` on iOS or `files/qualification.json` on Android.
Expect `passed` true and 100 rounds with p50 and p95 in microseconds. Verify
freshness after each launch. These private summaries never authorize promotion.
