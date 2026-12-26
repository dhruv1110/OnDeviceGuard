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

**GitHub release [0.1.0-beta.3](https://github.com/dhruv1110/OnDeviceGuard/releases/tag/v0.1.0-beta.3).**
Use it for integration evaluation; production accuracy and physical-device
qualification require separate evidence. See [qualification](docs/QUALIFICATION.md).

[Website](https://dhruv1110.github.io/OnDeviceGuard/) · [What it offers](#what-it-offers) · [Adopt the SDK](#adopt-the-sdk) ·
[Run locally](#run-locally) · [Contribute](#contributing) · [Docs](#documentation)

## Release and source availability

**Start with one field.** Pick the build that supports your workflow. Keep
the language package and its native binaries on the same version.

| Goal | Build | First step |
| --- | --- | --- |
| Redact a card before a support ticket leaves the app | Registry 0.1.0-beta.2 | [Flutter](#flutter), [Kotlin](#kotlin--android) or [Rust](https://docs.rs/ondevice-guard-core/0.1.0-beta.2/) |
| Reuse a policy or hold a form for edits | GitHub 0.1.0-beta.3 | [SwiftPM](#swift) or the [tagged form guide](https://github.com/dhruv1110/OnDeviceGuard/blob/v0.1.0-beta.3/docs/PACKS.md) |
| Check multiple fields together, guard streams, moderate terms or add a local classifier | Current source checkout | [Build matching artifacts](#run-locally) and review [preview features](docs/NEXT_RELEASE.md) |

## Choose your integration

For a phone field in the current source checkout, use
[`contact.all@v2`](docs/PACKS.md#choose-contact-checks) to check Unicode
domain labels and numbers explicitly labeled as phones. For example,
`Phone: 202-555-0104x12` redacts to `Phone: [REDACTED_PHONE_NUMBER]`.
Use `contact.internationalPhone@v2` for plus-prefixed numbers only.
Existing v1 selections retain their coverage.

**[Use local AI for profanity and prompt injection](docs/LOCAL_AI.md)** ·
[Flutter](docs/LOCAL_AI.md#flutter) · [Swift](docs/LOCAL_AI.md#swift) ·
[Kotlin](docs/LOCAL_AI.md#kotlin) · [Rust](docs/LOCAL_AI.md#rust)

Start with `moderation.all@v1` for an offline check without downloads.
For context, the source SDK can ask your app’s model about `profanity`
and `promptInjection` in one request. See [model selection and installation](docs/LOCAL_AI.md#get-a-model).

The following examples target the **source checkout**. For a registry install, skip to [Adopt the SDK](#adopt-the-sdk).

The source SDK can [check a whole form](docs/PACKS.md#submit-multiple-fields)
before a single save in Flutter, Swift, Kotlin or Rust. Specify the expected
field names to catch omitted inputs. See the [production readiness plan](docs/PRODUCTION_READINESS.md)
for outstanding work and acceptance criteria.

| Using | Start here | What happens on a match |
| --- | --- | --- |
| Guarded forms and policy packs | [Guarded forms and policy packs](docs/PACKS.md) | Managed submit holds for user edits; managed `redact` returns a redacted copy only on `complete/redact`. |
| Streaming LLM guardrails | [Coverage: Streaming holdback modes](docs/COVERAGE.md#streaming-holdback-modes) | Dynamic Rust holdback redacts inline (`RedactInStream`) or holds and cancels upstream streams (`HoldOnMatch`). |
| Local LLM semantic escalation | [Local LLM harness recipes](docs/recipes/README.md) | Tier-0 blocks short-circuit; clean/pre-redacted text escalates fail-closed via `GuardEscalator` (0 KB bundled weights). |
| Low-level snapshot & redaction API | [Install and check text](#adopt-the-sdk) | Explicit handle lifecycle returning a redacted copy on `complete/redact`. |
| A coding agent | [Configuration questions and examples](docs/agents/INTEGRATION.md) | Confirm the integration requirements before coding. |

An existing controller-backed field inside a `GuardForm` can inherit the form policy with one line.

```dart
TextField(controller: title).guarded(name: 'title')
```

Declare every input you intend to protect and write only inside the guarded
callback. [See a complete form](docs/PACKS.md#flutter-quick-start) or
[try the demo](packages/ondevice_guard/example/README.md).

## What it offers

- **Local, deterministic Tier-0 checks.** Built-in candidate rules, opt-in regional/credential/moderation packs (`moderation.promptInjection@v1`, `moderation.profanityEn@v1`), bounded multilingual Aho-Corasick lexicons (`termList@v1` with optional homoglyph/leetspeak folding), and bounded custom Rust regex rules—with zero bundled model weights, analytics, or runtime downloads.
- **Real-time streaming holdback.** Wrap live LLM token streams (`guardStream` / `guardLlmCall`) with dynamic prefix-automaton holdback and automatic upstream cancellation.
- **Fail-closed local LLM escalation (`schemaVersion: 3`).** Connect Apple Foundation Models, Android ML Kit GenAI / AICore, LiteRT-LM, or `llama.cpp` via the zero-dependency `GuardEscalator` callback and `fallback([...])` combinator, with pull-time `StrictLocal` privacy gating, `preRedactTier0` scrubbing, and Rust-enforced timeouts.
- **Decisions, offsets & content-free diagnostics.** Results report per-rule coverage, original UTF-8/UTF-16 spans, safe log maps (`toSafeLogMap()`), and allowlisted diagnostics bundles (`exportDiagnosticsBundle()`).
- **Explicit resource ownership.** Immutable input snapshots, bounded admission, cancellation, releasable handles, and shutdown that waits for the worker.

The default policy checks five types of candidates.

- **Payment-card candidates:** 13–19 digits with a Luhn checksum.
- **IBAN candidates:** length and checksum checks for 17 declared countries.
- **US SSN candidates:** selected formatted or context-prefixed structures.
- **GitHub personal access tokens:** selected classic and fine-grained formats.
- **PEM private-key blocks:** supported headers, matching footers and body shape.

These checks identify candidates; they do not verify issuance or credential
validity. **Names, email addresses, phone numbers, postal addresses, arbitrary
passwords and medical facts are outside default coverage** (opt-in packs add
email, phone, regional IDs, 25+ credentials, prompt-injection markers, and
custom multilingual wordlists; optional `GuardEscalator` hooks add semantic
moderation via caller-supplied local LLMs). OCR and image inputs are outside the
current SDK. Read the exact
[coverage and limits](docs/COVERAGE.md) before choosing it for your use case.

A `complete` result means the required rules finished, not that all sensitive
data was found. Defaults include a 256 KiB UTF-8 input limit, one active job, four
queued jobs and a one-second cooperative deadline including queue wait.

## Adopt the SDK

The latest verified GitHub tag is **0.1.0-beta.3**. The [pub.dev](https://pub.dev/packages/ondevice_guard),
[Maven Central](https://repo.maven.apache.org/maven2/io/github/dhruv1110/ondevice-guard/maven-metadata.xml)
and [Rust](https://index.crates.io/on/de/ondevice-guard-core) indexes returned
**0.1.0-beta.2** at the last check. Check availability before pinning. The registry
examples below target the low-level API. Use the [local build path](#run-locally)
for the full source catalog and managed forms. Keep package and native artifact
versions aligned.

Mobile targets are **iOS 15+** and **Android API 24+**, with Android limited to
**arm64-v8a / x86_64**. Flutter web and desktop plugins are not provided; the
macOS arm64 native slice is used for tests. The validated producer uses Flutter
**3.44.6** / Dart **3.12.2** and Java **21**; older toolchains need separate validation.

### Flutter

From your Flutter app:

```sh
flutter pub add ondevice_guard:0.1.0-beta.2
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
.package(url: "https://github.com/dhruv1110/OnDeviceGuard", exact: "0.1.0-beta.3")
```

Import `OnDeviceGuard`. The flow is `GuardEngine(limits: nil)` →
`validatePolicy(policy: defaultPolicy())` → `captureText(_:)` →
`startText(snapshot:policy:)` → `await job.result()`.
Read a redacted copy only for `complete/redact`, release handles and
`await engine.shutdown()`. See the [Swift consumer tests](native/apple/Tests/ContractTests.swift)
for concrete calls, offsets and cancellation.

### Kotlin / Android

Use `mavenCentral()` in your dependency repositories, apply the Android minimum
and ABI settings above, and add:

```kotlin
dependencies {
    implementation("io.github.dhruv1110:ondevice-guard:0.1.0-beta.2")
}
```

Import `io.github.dhruv1110.ondeviceguard.*`. Use `GuardEngine(null)`,
`defaultPolicy()`, `captureUtf8(bytes)` and `startText(snapshot, policy)`.
Bound input length before encoding and use `text.encodeToByteArray(throwOnInvalidSequence = true)`.
See the [Kotlin example](https://dhruv1110.github.io/OnDeviceGuard/#quick-start).
Both
`job.result()` and `engine.shutdown()` are suspending calls. Release handles,
await shutdown and explicitly `destroy()` native wrappers. The generated
`AutoCloseable.close()` only disposes a wrapper; it does not wait for worker exit.
See the [Kotlin consumer tests](native/android/jvm-test/src/test/kotlin/ContractTest.kt).

### Rust

The platform-independent core can be used directly from a checkout. In your
application's `Cargo.toml`, replace the path with your checkout location:

```toml
[dependencies]
ondevice-guard-core = { path = "../OnDeviceGuard/crates/engine" }
```

Use the pinned Rust **1.100.1** toolchain. The
[core guide](crates/engine/README.md) has a full async lifecycle example; the
engine works with a compatible future executor and requires no mobile SDK.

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
Maintainers launch **Release SDK** from `main`; it qualifies a frozen candidate,
then a tag-triggered workflow publishes all four SDK channels and checks fresh
consumers. Publication completes before the separate metadata-sync PR is merged.

## Documentation

See the [developer experience review](docs/DEVELOPER_EXPERIENCE.md) for first-run checks and integration gaps.

- [Forms, save and send callbacks, and custom packs](docs/PACKS.md)
- [Agent integration guide](docs/agents/INTEGRATION.md) and [machine-readable inventory](docs/agents/capabilities.json)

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
