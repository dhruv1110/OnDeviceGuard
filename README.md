# OnDeviceGuard

Local deterministic text checks and redaction, implemented once in Rust and exposed through generated Swift/Kotlin bindings and a typed Flutter bridge. Initial version: **0.1.0-beta.1**. This beta is intended for integration evaluation; production accuracy and physical-device qualification require separate evidence. See [qualification](docs/QUALIFICATION.md) for the scope of the checks.

The baseline detects payment-card candidates with Luhn checks, IBAN candidates for 17 declared countries, US SSN structures, selected GitHub PAT formats, PEM private-key blocks, and bounded custom Rust regex rules. It reports explicit per-rule coverage and original UTF-8/UTF-16 spans. It contains no model, OCR, image, streaming, analytics, account, or runtime download dependency. See [coverage and limits](docs/COVERAGE.md) before integrating. A complete scan describes the configured rules, not a guarantee that text contains no sensitive data.

## Flutter

The Flutter package is `ondevice_guard`, with [dhruv.dev](https://pub.dev/publishers/dhruv.dev/packages) as its selected publisher. Published versions include prebuilt native artifacts. For an unpublished candidate, use the checkout with locally built native artifacts (commands below), or the assembled local distribution. Package source lives in `packages/ondevice_guard`.

```dart
final guard = await OnDeviceGuard.create();
GuardValidatedPolicy? policy;
GuardTextSnapshot? snapshot;
GuardEvaluation? job;
try {
  policy = await guard.validatePolicy(supportedPiiAndSecretsPolicy());
  snapshot = await guard.captureText(inputText);
  job = await guard.startText(snapshot, policy); // admission, not completion
  final result = await job.result; // shared/cached Future
  if (result.status == GuardStatus.complete &&
      result.action == GuardAction.redact) {
    final redacted = await job.readRedactedText();
    // Hand off this returned copy according to your application's policy.
  }
  // Other decisions require explicit application handling. Never treat a
  // timeout, cancellation, error or incomplete result as an approval.
} finally {
  try {
    await job?.release();
    await snapshot?.release();
    await policy?.release();
  } finally {
    await guard.close(); // also runs if setup or individual release fails
  }
}
// UI code holding the job can call cancel() while result is pending.
```

Swift uses `GuardEngine(limits: nil)`, `defaultPolicy()`, `captureText(_:)` (bounded before conversion), `startText(snapshot:policy:)`, `await job.result()`, `job.readRedactedText()`, and `await engine.shutdown()`. Kotlin supplies a bounded `captureText(String)` extension and equivalent methods, suspending `result()`/`shutdown()`, and explicit `destroy()` for native wrapper cleanup. `shutdown()` waits for worker exit; Kotlin's generated `AutoCloseable.close()` only disposes the wrapper. See [native tests](native) for runnable consumers.

## Contributing

Rust and source checks run with Python 3.11+ and the pinned Rust toolchain, without a mobile SDK:

```sh
python3 tools/check_sources.py
tools/cargo.sh test --workspace --locked
```

See [CONTRIBUTING.md](CONTRIBUTING.md) for formatting/lint checks, the Flutter source-test
lane and native qualification. The [architecture guide](docs/ARCHITECTURE.md) identifies
authored sources, generated outputs and their regeneration commands.

## Producer build and verify

Artifact production currently requires macOS, Xcode and Android NDK **28.2.13676358**. The Rust crate itself is platform independent. Producer pins: Rust **1.100.1**, UniFFI **0.33.0**, Flutter **3.44.6** / Dart **3.12.2**, Pigeon **30.0.4**, Java **21**, Gradle **9.1.0**, AGP **9.0.1**, Kotlin **2.3.20**, JNA **5.19.1**, coroutines **1.10.2**. Rust and Dart dependency lockfiles are committed. Consumer minimums have only been validated on these toolchains; older versions need separate validation.

```sh
# Prepare an isolated producer CLI with the reviewed simulator startup fix.
git clone --depth 1 --branch 3.44.6 https://github.com/flutter/flutter.git .tools/flutter
python3 tools/prepare_flutter_qualification.py --sdk .tools/flutter
export PATH="$PWD/.tools/flutter/bin:$PATH"
# Resolve producer dependencies and record their graphs first.
mkdir -p artifacts
cd packages/ondevice_guard
flutter pub get
flutter pub deps --json > ../../artifacts/pub-dependencies.json
cd ../..
native/android/gradlew -p native/android :guard:exportRuntimeInventory
python3 tools/third_party.py
python3 tools/security_scan.py
# Install cargo-audit 0.23.0 --locked under .tools/security first.
python3 tools/rustsec_audit.py
tools/cargo.sh test --workspace --locked
tools/cargo.sh clippy --workspace --all-targets --locked -- -D warnings
python3 tools/build_native.py all
swift test
native/android/gradlew -p native/android :jvm-test:test
python3 tools/stage_maven.py
python3 tools/run_privacy_probe.py
python3 tools/assemble_distribution.py --online
```

The Android build requires `ANDROID_HOME` and Java 21. Install the pinned Rust `rust-docs` component for standard-library notice collection, even when using a minimal producer toolchain profile. Install Rust targets `aarch64-apple-ios`, `aarch64-apple-ios-sim`, `x86_64-apple-ios`, `aarch64-linux-android`, `x86_64-linux-android` first. `tools/cargo.sh` uses a workspace-local Rust installation when present, otherwise the installed Cargo. No consumer build invokes Rust. Supported artifact slices: iOS 15+ arm64 and arm64/x86_64 simulator; macOS 12+ arm64 for tests; Android API 24+ arm64-v8a/x86_64. Android consumers must restrict their application's `ndk.abiFilters` to the supported set. With pinned Flutter 3.44.6, also set `disable-abi-filtering=true` in the application's Android Gradle properties to preserve that explicit selection. Check the final APK for transitive ABIs.

For Flutter local Android builds set `ONDEVICE_GUARD_MAVEN_REPOSITORY` to the absolute `native/android/build/maven` directory. This optional override is intended for local artifact validation; published consumers resolve the pinned coordinate `io.github.dhruv1110:ondevice-guard:0.1.0-beta.1` from Maven Central after it exists. The prepared Flutter package includes the iOS XCFramework for SPM and CocoaPods. A producer checkout must build it first. Then run `flutter analyze`, `flutter test`, and the example integration test on an attached device/simulator. The example requires no credentials and submits nothing.

`python3 tools/check_native.py <final.apk>` inspects **all** packaged native libraries, including JNA, for supported ABIs, 16 KB ELF alignment and stored APK alignment. Passing static checks does not replace execution on a 16 KB Android device.

## Documentation

- [Coverage, policy and lifetime contract](docs/COVERAGE.md)
- [Security and privacy boundaries](SECURITY.md)
- [Third-party provenance](docs/THIRD_PARTY.md)
- [Runtime qualification and release evidence](docs/QUALIFICATION.md)
- [GitHub Actions CD and release setup](docs/RELEASING.md)
- [Architecture and source ownership](docs/ARCHITECTURE.md)
- [Contributor checks](CONTRIBUTING.md)

Project-authored source is MIT OR Apache-2.0. Dependencies retain their licenses,
including UniFFI MPL-2.0. Distribution requires complete third-party notices and
corresponding-source access as required by their licenses.

The distribution manifest records artifact checksums and outstanding publication gates. `tools/prepare_release.py --verify-publication --online --pgp-public-key <public-key>` defaults to the strict physical-device profile and never uploads. CD explicitly selects hosted qualification for beta and stable releases and verifies candidate-bound simulator/emulator, host privacy, signing, reporting, publisher, source/tag/asset and advisory evidence. See the [release guide](docs/RELEASING.md) for setup and the manual Actions entry point. Until the source tag and matching GitHub binary asset exist, use the self-contained local SPM archive for review. Prepared inputs alone are not published releases.
