# OnDeviceGuard

**Check and redact selected sensitive text before your app shares it.**

OnDeviceGuard is an on-device SDK for Flutter, Swift, Kotlin and Rust. Add it to a
support form, an AI prompt composer or a text export flow to check for supported
payment identifiers and credentials, then let your app allow, warn, redact, block
or request review. One Rust engine supplies the detection and policy behavior
across languages. Runtime checks need no server, account or model download.

For example, the default policy transforms this synthetic input:

```text
Input:    Card 4111 1111 1111 1111.
Output:   Card [REDACTED_PAYMENT_CARD].
Decision: complete / redact
```

Your app calls the SDK before sending or saving text and uses the evaluated copy.
OnDeviceGuard does not intercept your app's networking or storage.

**[0.2.0 release guide](docs/NEXT_RELEASE.md)** · [GitHub releases](https://github.com/dhruv1110/OnDeviceGuard/releases)
· [Qualification](docs/QUALIFICATION.md)

[Website](https://dhruv1110.github.io/OnDeviceGuard/) · [What it offers](#what-it-offers) · [Adopt the SDK](#adopt-the-sdk) ·
[Run locally](#run-locally) · [Contribute](#contributing) · [Docs](#documentation)

## Release and source availability

We’re preparing 0.2.0 as the first stable release for deterministic text checks, redaction,
whole-form submission, streaming, workflows and local impact metrics.
Check [published releases](https://github.com/dhruv1110/OnDeviceGuard/releases) before installing. Use matching Flutter, Swift, Kotlin and Rust artifacts.

| Capability | Status | Start here |
| --- | --- | --- |
| Check or redact text, hold a form, protect JSON | Stable | [Integration](#choose-your-integration) |
| English phone v2 and multilingual moderation | Opt-in preview | [Coverage and tradeoffs](docs/NEXT_RELEASE.md#feature-status) |
| Flag English spelling variants beyond keyword matches | Experimental English Lite v2, built-in INT8 spelling model | [English Lite pack](docs/MODERATION.md#english-lite) |
| Add context beyond profanity keywords | Experimental, app-supplied local model | [Local AI](docs/LOCAL_AI.md#add-context-to-keyword-checks) |

## English Lite v2 benchmarks

Catch spellings that a word list misses, even offline. The experimental
[English Lite v2 pack](docs/MODERATION.md#english-lite) flagged all 40 original
spelling variants, including the 19 that v1 missed. Extra matches request
review. Existing keyword actions stay in effect.

| 208 synthetic messages | Keywords only | Lite v1 | Lite v2 |
| --- | ---: | ---: | ---: |
| Profane messages caught, out of 88 | 16 | 51 | **78** |
| Benign messages flagged, out of 120 | 8 | 17 | **8** |

The [trainer](tools/train_lite.py) draws from 424,440 synthetic word forms.
Both models together use **12,567 bytes of static tables**, down from
19,683 bytes for v1 alone. No model download or telemetry is required.

We also tested 2,097,152 generated spellings across 512 word families.
These tests measure spelling coverage. They cannot predict accuracy on
your community’s conversations. [Reproduce the tests and compare latency, memory and misses](docs/BENCHMARKS.md#english-lite-classifier).

## Choose your integration

For your first check, follow the installation and example for
[Flutter](#flutter), [Swift](#swift), [Kotlin](#kotlin--android) or [Rust](#rust).
Each example uses the same synthetic card and a clean control. Decide whether
your app should offer a redacted copy or ask the user to edit a match.

| Next task | Guide |
| --- | --- |
| Count checks, flags and redacted copies on device | [Local impact metrics](docs/WORKFLOWS.md#local-impact-metrics) |
| Protect a JSON payload or use short-lived aliases | [Workflows and eight policy presets](docs/WORKFLOWS.md) |
| Compare two policies before deploying | [Approval, coverage and span changes](docs/WORKFLOWS.md#compare-stage-and-roll-back) |
| Choose separate actions for harassment, threats and slurs | [Granular and multilingual moderation](docs/MODERATION.md#granular-moderation) |
| Hold a form until every field passes | [Flutter form](docs/PACKS.md#flutter-quick-start) · [Whole-form submission](docs/PACKS.md#submit-multiple-fields) |
| Check email addresses and labeled phone numbers | [Choose contact checks](docs/PACKS.md#choose-contact-checks) |
| Filter profanity or flag prompt injection without downloading a model | [Start with word lists](docs/LOCAL_AI.md#try-the-built-in-checks); [expanded 60-term English v2 pack](docs/MODERATION.md) |
| Use local AI to judge context | [Model setup and downloads](docs/LOCAL_AI.md#get-a-model) · [Flutter](docs/LOCAL_AI.md#flutter) · [Swift](docs/LOCAL_AI.md#swift) · [Kotlin](docs/LOCAL_AI.md#kotlin) · [Rust](docs/LOCAL_AI.md#rust) |
| Redact a streamed reply or stop on a match | [Streaming modes](docs/COVERAGE.md#streaming-holdback-modes) |
| Set up a coding assistant | [Integration questions and examples](docs/agents/INTEGRATION.md) |

Use `contact.phone@v2` or `contact.all@v3` for `Call us at (202) 555-0104 ext. 12`.
The entire number and extension redact together. [Compare English accuracy and false positives](docs/BENCHMARKS.md#english-phone-comparison)
before switching. Existing presets keep their pinned checks.

For example, select `contact.all@v2` to redact `Phone: 202-555-0104x12`
to `Phone: [REDACTED_PHONE_NUMBER]`. Use `contact.internationalPhone@v2`
for plus-prefixed numbers only.

## What it offers

The Rust engine checks text locally. Your app chooses the rules, handles the
decision and controls every save or send. It can highlight matches using
the original UTF-8 and UTF-16 offsets. See [coverage and limits](docs/COVERAGE.md)
for the exact formats and [production readiness](docs/PRODUCTION_READINESS.md)
for known misses and false alarms.

The default policy checks five types of candidates.

- **Payment-card candidates:** 13–19 digits with a Luhn checksum.
- **IBAN candidates:** length and checksum checks for 17 declared countries.
- **US SSN candidates:** selected formatted or context-prefixed structures.
- **GitHub personal access tokens:** selected classic and fine-grained formats.
- **PEM private-key blocks:** supported headers, matching footers and body shape.

A match indicates a supported pattern. The SDK cannot verify who issued a
card or whether a credential works. Default checks omit names, emails,
phones, addresses, arbitrary passwords and medical facts. Version 0.2.0
adds optional contact, regional ID, credential and moderation rules. Only
text inputs are supported.

A `complete` result means the required checks finished. They can still miss
sensitive data. The default engine accepts up to 256 KiB of UTF-8 text, runs
one job, queues four more and includes queue time in its one-second deadline.

## Adopt the SDK

These examples target **0.2.0**. Check the [GitHub release](https://github.com/dhruv1110/OnDeviceGuard/releases)
for completed publication before installing. If the version is unavailable,
[build locally](#run-locally). Earlier beta packages have a smaller API.
See the [upgrade guide](docs/NEXT_RELEASE.md#upgrading-from-the-previous-betas).

Mobile targets are **iOS 15+** and **Android API 24+**, with Android limited to
**arm64-v8a / x86_64**. Flutter web and desktop plugins are not provided; the
macOS arm64 native slice is used for tests. The validated producer uses Flutter
**3.44.6** / Dart **3.12.2** and Java **21**; older toolchains need separate validation.

### Flutter

From your Flutter app:

```sh
flutter pub add ondevice_guard:0.2.0
```

In `android/app/build.gradle.kts`, merge these settings into the existing block:

```kotlin
android {
    defaultConfig {
        minSdk = 24 // Or your application's higher minimum.
        ndk { abiFilters += listOf("arm64-v8a", "x86_64") }
    }
}
```

With Flutter 3.44.6, also add `disable-abi-filtering=true` to
`android/gradle.properties` to preserve that explicit ABI selection. Set the iOS
deployment target to 15.0 or higher. The package includes the iOS XCFramework for
SPM and CocoaPods; Android resolves the matching artifact from Maven Central.

The following low-level example returns a copy for review on `complete/redact`
and the original on `complete/allow`. It returns `null` for other outcomes.
For correction before submission, use the [managed workflow](docs/PACKS.md).

```dart
import 'package:ondevice_guard/ondevice_guard.dart';

Future<String?> prepareTextForSubmission(String input) async {
  final guard = await OnDeviceGuard.create();
  GuardValidatedPolicy? policy;
  GuardTextSnapshot? snapshot;
  GuardEvaluation? job;
  try {
    policy = await guard.validatePolicy(supportedPiiAndSecretsPolicy());
    snapshot = await guard.captureText(input);
    job = await guard.startText(snapshot, policy); // Admitted, still pending.
    final result = await job.result;
    if (result.status != GuardStatus.complete) return null;
    if (result.action == GuardAction.redact) {
      return await job.readRedactedText();
    }
    if (result.action == GuardAction.allow) return input;
    return null; // Hold warnings, review and block decisions.
  } finally {
    try {
      await job?.release();
      await snapshot?.release();
      await policy?.release();
    } finally {
      await guard.close(); // Also runs if setup or a release fails.
    }
  }
}
```

**Check the integration.** Call `await prepareTextForSubmission('Card 4111 1111 1111 1111.')`
from a button on an iOS or Android device. Expect `Card [REDACTED_PAYMENT_CARD].`
Try `Order ready` and expect the original text. In a test, close the engine before
a check and confirm your save callback never runs. Keep inputs and results out of logs.

Submit only the returned value after your application's own checks. A `null`
result or an exception must hold the submission; never fall back to sending the
original input. If the user edits the text, evaluate a new snapshot. Only
`complete/redact` exposes a transformed artifact. Call `job.cancel()` explicitly
when abandoning pending work, then await its terminal result; dropping a future
does not guarantee cancellation.

For a working UI and native integration tests, see the
[example app](packages/ondevice_guard/example/README.md). A long-lived host can
reuse its engine and validated policy, releasing each job/snapshot and closing
the engine when finished. See the [package guide](packages/ondevice_guard/README.md)
and [lifetime contract](docs/COVERAGE.md#decisions-and-artifacts).

### Swift

In Xcode, add `https://github.com/dhruv1110/OnDeviceGuard` as a package dependency,
select the exact SDK version listed above, and link the `OnDeviceGuard` product.
For a `Package.swift` dependency:

```swift
.package(url: "https://github.com/dhruv1110/OnDeviceGuard", exact: "0.2.0")
```

This example holds a matching message for edits. Create the engine with
`try GuardEngine(limits: nil)`. Pass your send function as the callback.
Only that callback may send the checked text.

```swift
import OnDeviceGuard

func submitChat(
    engine: GuardEngine, text: String, send: @Sendable (String) -> Void
) async throws -> Bool {
    let session = try engine.textSession(packs: [
        GuardPacks.financialPaymentCardsV1,
        GuardPacks.credentialsAllV1
    ])
    do {
        let approved = try await session.submit(text, onReady: send)
        await session.close()
        return approved
    } catch {
        await session.close()
        throw error
    }
}
// Owner awaits engine.shutdown() on all exit paths.
```

Try `Card 4111 1111 1111 1111.` and expect `false` with no callback. For
`Order ready`, expect `true` and one callback with the original text. Hold on
error. The engine owner must await shutdown even if the check throws.
See the [Swift consumer tests](native/apple/Tests/ContractTests.swift).

### Kotlin / Android

Enable `mavenCentral()` and apply the [Android settings](#flutter). Target JVM
17 for both Java and Kotlin so the inline `use` calls compile. Add the
dependency to the app module.

```kotlin
dependencies {
    implementation("io.github.dhruv1110:ondevice-guard:0.2.0")
}
```

Pass a `GuardEngine(null)` to this suspending function. It checks the input
size before strict UTF-8 conversion. The engine enforces the byte limit.

```kotlin
import io.github.dhruv1110.ondeviceguard.*

// The caller owns the engine. Hold on null or exception.
suspend fun prepareText(
    engine: GuardEngine, text: String
): String? = engine.validatePolicy(defaultPolicy()).use { policy ->
    if (text.length > engine.maxInputBytes().toInt()) return null
    val bytes = text.encodeToByteArray(throwOnInvalidSequence = true)
    engine.captureUtf8(bytes).use { snapshot ->
        try {
            engine.startText(snapshot, policy).use { job ->
                try {
                    val result = job.result()
                    when {
                        result.status != Status.COMPLETE -> null
                        result.action == Action.REDACT -> job.readRedactedText()
                        result.action == Action.ALLOW -> text
                        else -> null
                    }
                } finally { job.release() }
            }
        } finally { snapshot.release() }
    }
}
// Owner calls engine.shutdown() then engine.destroy() in nested finally blocks.
```

Try `Card 4111 1111 1111 1111.` and expect `Card [REDACTED_PAYMENT_CARD].`
Try `Order ready` and expect the same text back. Save only the reviewed
return value. Hold on null, exception or an intervening edit. The engine
owner awaits shutdown before destroying the wrapper. See the
[Kotlin consumer tests](native/android/jvm-test/src/test/kotlin/ContractTest.kt).

### Rust

Pin the platform-independent core in your application's `Cargo.toml`.

```toml
[dependencies]
ondevice-guard-core = "=0.2.0"
```

Use Rust **1.100.1** with an async executor. Create an engine with
`GuardEngine::new(Limits::default())?` using `ondevice_guard_core::Limits`.
As in Swift, a match holds the submission for edits.

```rust
use ondevice_guard_core::{Error, GuardEngine, packs::ids};

async fn submit_chat(
    engine: &GuardEngine, text: &str, send: impl FnOnce(&str),
) -> Result<bool, Error> {
    let session = engine.text_session(&[
        ids::FINANCIAL_PAYMENT_CARDS_V1, ids::CREDENTIALS_ALL_V1,
    ])?;
    Ok(session.submit(text, send).await?.is_some())
}
// Owner calls engine.close().await on all exit paths.
```

Try `Card 4111 1111 1111 1111.` and expect `Ok(false)` without a callback.
For `Order ready`, expect `Ok(true)` and one callback. Hold on `Err` and
close the engine on every exit path. See the [core guide](crates/engine/README.md)
for the full lifecycle.

### Troubleshoot a first check

| Symptom | What to check |
| --- | --- |
| A class, method or native symbol is missing | Compare the package version with the linked artifact. Source-only APIs need binaries built from the same commit. |
| Android cannot load the library | Check API 24+, the [ABI filters](#flutter) and the selected device architecture. |
| A check is busy, incomplete or canceled | Hold the send. Combine rapid previews, release finished handles and retry the latest snapshot when capacity returns. |
| A model callback never runs | Check [adapter availability, policy and input limits](docs/LOCAL_AI.md#test-the-integration). |

Use synthetic examples to debug. Never log text, findings, policies or native
exception messages.

## Run locally

Choose the smallest setup for the code you want to work on.

### Start with the Rust engine

Prerequisites: Git, Python **3.11+** and Rust **1.100.1** with `rustfmt`/`clippy`.
No mobile SDK or Python third-party packages are needed. With Rustup installed:

```sh
git clone https://github.com/dhruv1110/OnDeviceGuard.git
cd OnDeviceGuard
rustup toolchain install 1.100.1 --profile minimal --component rustfmt --component clippy
python3 tools/check_sources.py
tools/cargo.sh test --workspace --locked
```

This runs engine/bindings tests and the shared synthetic corpus. Cargo may fetch
locked dependencies on the first run. `tools/cargo.sh` selects a workspace-local
Rust installation when present, otherwise installed Cargo. Public API docs:

```sh
tools/cargo.sh doc --workspace --no-deps --locked --open
```

### Work on Flutter without native builds

Install Flutter **3.44.6** / Dart **3.12.2**, then from the repository root:

```sh
python3 tools/prepare_flutter_source_tests.py
cd packages/ondevice_guard
flutter pub get --enforce-lockfile
flutter analyze
flutter test
cd example
flutter pub get --enforce-lockfile
flutter analyze
flutter test
```

These tests mock native transport and exercise the Dart API and demo UI. The
helper stages the tracked notice asset only; it does not build native binaries
or prepare release compliance evidence.

### Run the app on a device or simulator

First [build and stage native artifacts](CONTRIBUTING.md#producer-build-and-verify)
on macOS with Xcode and the pinned Android producer tools. Then, from the root:

```sh
export ONDEVICE_GUARD_MAVEN_REPOSITORY="$PWD/native/android/build/maven"
cd packages/ondevice_guard/example
flutter pub get --enforce-lockfile
flutter devices
flutter run -d <device-id>
```

Choose an iOS device/simulator or a supported Android device/emulator. The demo
uses synthetic text, needs no credentials and submits nothing. See the
[example guide](packages/ondevice_guard/example/README.md) for integration tests.
The Maven override must be an absolute path; it selects this checkout's staged
artifact instead of a public registry version. iOS uses the locally built XCFramework.

## Contributing

Contributions can improve detector regressions, custom-policy examples, Unicode
span handling, adapter lifetimes, documentation and setup instructions. Use
synthetic inputs when reporting a bug, with expected/actual behavior and platform
details. Report vulnerabilities through the [private security channel](SECURITY.md).

- **Detection, policy, normalization and spans:** start in [`crates/engine`](crates/engine).
- **Flutter API and transport:** start in [`packages/ondevice_guard`](packages/ondevice_guard).
- **Swift/Kotlin exposure:** start in [`crates/bindings`](crates/bindings) and
  the authored native adapters listed in the [source map](docs/ARCHITECTURE.md#find-the-owning-source).
- **Builds, packaging and release verification:** start in [`tools`](tools).

Read [CONTRIBUTING.md](CONTRIBUTING.md) for the full formatting, lint and test
lane for your change. Keep policy behavior in Rust, regenerate bindings with the
pinned commands, and preserve fail-closed decisions and content-free diagnostics.
In your pull request, explain the behavior, checks run and qualification still
pending. Source tests alone do not qualify a shipped artifact.

## Producer build and verify

The full [producer recipe](CONTRIBUTING.md#producer-build-and-verify) covers
toolchain installation, license/security evidence, native builds and local Maven
staging. This is needed for native development and artifact production.
Published SDK consumers use the prebuilt binaries described above.
For signing, publication gates and the manual Actions entry point, use the
[release guide](docs/RELEASING.md). Preparation tools never upload.
Maintainers launch **Release SDK** from `main`. The default dry run qualifies
a temporary candidate and stops before tagging. A live run also publishes all
four SDK channels and checks fresh consumers. Publication completes before
the separate metadata-sync PR is merged.

## Documentation

See the [developer experience review](docs/DEVELOPER_EXPERIENCE.md) for first-run checks and integration gaps.

- [Forms, save and send callbacks, and custom packs](docs/PACKS.md)
- [Agent integration guide](docs/agents/INTEGRATION.md) and [machine-readable inventory](docs/agents/capabilities.json)
- [Local moderation, model setup and platform adapters](docs/LOCAL_AI.md)
- [Coverage, policy, limits and lifetime](docs/COVERAGE.md)
- [Security and privacy boundaries; vulnerability reporting](SECURITY.md)
- [Contributor checks and native build recipe](CONTRIBUTING.md)
- [Architecture, source ownership and binding generation](docs/ARCHITECTURE.md)
- [Demo and integration tests](packages/ondevice_guard/example/README.md)
- [Third-party provenance](docs/THIRD_PARTY.md)
- [Runtime qualification and release evidence](docs/QUALIFICATION.md)
- [GitHub Actions CD and release setup](docs/RELEASING.md)

## License

Project-authored source is [MIT](LICENSE-MIT) OR [Apache-2.0](LICENSE-APACHE).
Dependencies retain their licenses, including UniFFI MPL-2.0. Distributions must
include the required third-party notices and corresponding-source access.
Local processing does not establish legal or store compliance; see [SECURITY.md](SECURITY.md).
