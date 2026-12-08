# Architecture and source ownership

The Rust engine makes every detector and policy decision. UniFFI exposes that engine to
Swift and Kotlin; handwritten native adapters expose a typed Pigeon API to Flutter. Hosts
choose policy and decide how to use returned content. Read [COVERAGE.md](COVERAGE.md) for
the behavioral contract and [SECURITY.md](../SECURITY.md) for trust boundaries.

```mermaid
flowchart LR
    Flutter["Flutter app"] --> Dart["Authored Dart API"]
    Dart --> Pigeon["Generated Pigeon transport"]
    Pigeon --> Adapters["Authored Swift / Kotlin adapters"]
    SPM["Direct Swift / SPM consumer"] --> Swift["Generated UniFFI Swift"]
    Maven["Direct Kotlin / Maven consumer"] --> Kotlin["Generated UniFFI Kotlin"]
    Adapters --> Swift
    Adapters --> Kotlin
    Swift --> Facade["Authored Rust UniFFI facade"]
    Kotlin --> Facade
    Facade --> Engine["One Rust engine"]
```

Relative source links below assume a complete repository checkout. Distribution archives
contain a subset of those files; archive readers can use the
[canonical repository](https://github.com/dhruv1110/OnDeviceGuard) to follow source paths.

## Find the owning source

- [`crates/engine/src/engine.rs`](../crates/engine/src/engine.rs): bounded worker/queue,
  snapshots, evaluation handles, completion/cancellation, retained artifacts and shutdown.
- [`crates/engine/src/detectors.rs`](../crates/engine/src/detectors.rs): built-in candidate
  checks, custom regex validation and policy evaluation.
- [`crates/engine/src/normalize.rs`](../crates/engine/src/normalize.rs): normalized views
  and original UTF-8/UTF-16/grapheme span mapping.
- [`crates/engine/src/types.rs`](../crates/engine/src/types.rs): public policy, result,
  capability, coverage and error types. [`lib.rs`](../crates/engine/src/lib.rs) exports the API.
- [`crates/bindings/src/lib.rs`](../crates/bindings/src/lib.rs): authored UniFFI facade
  and conversions. [`uniffi.toml`](../crates/bindings/uniffi.toml) names generated modules.
- [`packages/ondevice_guard/pigeons/guard.dart`](../packages/ondevice_guard/pigeons/guard.dart):
  Flutter/native wire schema. [`lib/ondevice_guard.dart`](../packages/ondevice_guard/lib/ondevice_guard.dart)
  is the authored Dart API with engine ownership, reference checks and cached completion.
- [`OndeviceGuardPlugin.kt`](../packages/ondevice_guard/android/src/main/kotlin/io/github/dhruv1110/ondevice_guard/OndeviceGuardPlugin.kt)
  and [`OndeviceGuardPlugin.swift`](../packages/ondevice_guard/ios/ondevice_guard/Sources/ondevice_guard/OndeviceGuardPlugin.swift):
  authored Flutter transport, bounded sessions, conversions and content-free error codes.
  Their adjacent `GuardConversions.kt`/`GuardConversions.swift` files explicitly convert
  public enums/records; they do not make policy decisions. Android's
  [`lifecycle/OwnedEvaluation.kt`](../packages/ondevice_guard/android/src/main/kotlin/io/github/dhruv1110/ondevice_guard/lifecycle/OwnedEvaluation.kt)
  owns evaluation wrapper leases.
- [`native/android/shared/src/main/kotlin/TextAccess.kt`](../native/android/shared/src/main/kotlin/TextAccess.kt),
  [`generated/TextAccess.swift`](../generated/TextAccess.swift) and
  [`generated/NoticeAccess.swift`](../generated/NoticeAccess.swift): handwritten convenience
  APIs; their placement beside generated output does not make them generator-owned.
- [`tools/`](../tools): native builds, dependency provenance/audits, packaging and publication
  verification. [`release_common.py`](../tools/release_common.py) owns shared fingerprints,
  file hashing and deterministic archives; [`release_validation.py`](../tools/release_validation.py)
  holds pure attestation, freshness and publication-gate checks. [`third_party/`](../third_party) holds reviewed
  provenance pins, license material and advisory policy.
  The explicit CD boundary (`cd_release.py` / `publish_release.py`) orchestrates GitHub
  and registry mutations; preparation tools remain upload-free. See [releasing](RELEASING.md).
- [`Package.swift`](../Package.swift), [`native/android/`](../native/android), and the
  Flutter package's `android/`/`ios/` manifests define the consumer packaging boundaries.

## Lifetime across languages

Capture creates an immutable snapshot. A validated policy and snapshot admit an evaluation;
admission and terminal completion are separate operations. Only a complete/redact result
permits artifact reads. Repeated result reads share terminal metadata. Cancellation is an
explicit operation; abandoning a future or coroutine does not guarantee cancellation.

Adapters retain native wrappers while admitted asynchronous calls use them. On Android,
result readers take a lease before the session lock is released. Explicit job release
invalidates the Rust handle, then disposes its wrapper after existing leases drain. Engine
shutdown waits for worker exit and revokes artifact access; native wrapper disposal is a
separate step. Flutter closes the engine when the host is finished, including failed setup.
Android coalesces concurrent close calls. Swift uses its actor/ARC ownership model and
invokes idempotent Rust shutdown for each admitted close. Both bridges drain sessions on
detach and await worker shutdown. Caller-owned string copies remain outside this lifecycle.

## Generated and copied files

UniFFI **0.33.0** produces `generated/OnDeviceGuard.swift`, `OnDeviceGuardFFI.h`,
`OnDeviceGuardFFI.modulemap` and `generated/io/**/ondevice_guard.kt` from the compiled Rust
facade. On a macOS producer, regenerate without applying another formatter:

```sh
python3 tools/build_native.py bindings
git diff -- generated
```

This generates source bindings only. The `apple`, `android` and `all` build modes also copy
bindings into ignored native packaging locations and attest compiled artifacts. They require
the prerequisites and compliance bundle in the [producer recipe](../CONTRIBUTING.md#producer-build-and-verify).
The root Swift package deliberately includes the two handwritten Swift helpers listed above.

Pigeon **30.0.4** produces `lib/src/guard.g.dart`, Android `Guard.g.kt` and iOS `Guard.g.swift`
inside `packages/ondevice_guard`. From that package directory, using the pinned Flutter SDK:

```sh
flutter pub get --enforce-lockfile
dart run pigeon --input pigeons/guard.dart
dart format lib/src/guard.g.dart
git diff -- lib/src/guard.g.dart android/src/main/kotlin/io/github/dhruv1110/ondevice_guard/Guard.g.kt ios/ondevice_guard/Sources/ondevice_guard/Guard.g.swift
```

The generated files preserve generator formatting and enum order. Change the authored schema
and adapters together, regenerate, then inspect the outputs; a cosmetic reordering can change
wire meaning. `.gitattributes` identifies generated files for review.

Other copies have explicit owners:

- `fixtures/contract-v1.json` is the canonical synthetic contract corpus.
  `fixtures/contract-v1.sha256` locks it; the Rust test-data and Flutter example-asset copies
  must match. `tools/check_sources.py` checks the hash and copies. An intentional contract
  revision must review/version the corpus and update all three locations together.
- `generated/PrivacyInfo.xcprivacy` is the authored canonical privacy manifest. Keep the
  Flutter iOS source copy identical; `tools/check_sources.py` verifies it.
- Root `LICENSE-MIT`/`LICENSE-APACHE` are canonical for the Rust crate's matching copies.
- `tools/third_party.py` creates the compliance inventory, covered-source/notice bundle,
  `generated/ThirdPartyNotices.txt` and ignored consumer notice resources. Review upstream
  notice pins when dependency provenance changes; do not patch generated notice text.
  `tools/prepare_flutter_source_tests.py` only copies the tracked notice to the Flutter test
  asset location; it does not refresh compliance evidence.
- `tools/prepare_release.py` updates the root Swift release checksum when preparing the
  deterministic binary ZIP. That is a candidate change to review and commit before publication.

## Tests and qualification

[`crates/engine/tests/contract.rs`](../crates/engine/tests/contract.rs) tests the Rust contract
and shared corpus. [`native/apple/Tests`](../native/apple/Tests) and
[`native/android/jvm-test`](../native/android/jvm-test) exercise generated consumers.
The latter also runs **5 pure evaluation-lease tests** in
[`OwnedEvaluationTest.kt`](../native/android/jvm-test/src/test/kotlin/OwnedEvaluationTest.kt).
The Android plugin's separate **9 bridge/converter JVM tests** live in
[`GuardBridgeLifecycleTest.kt`](../packages/ondevice_guard/android/src/test/kotlin/io/github/dhruv1110/ondevice_guard/GuardBridgeLifecycleTest.kt)
and [`GuardConversionsTest.kt`](../packages/ondevice_guard/android/src/test/kotlin/io/github/dhruv1110/ondevice_guard/GuardConversionsTest.kt).
After staging Maven artifacts, use Java 21/the producer Android SDK and run from the root:

```sh
export ONDEVICE_GUARD_MAVEN_REPOSITORY="$PWD/native/android/build/maven"
cd packages/ondevice_guard/example/android
./gradlew :ondevice_guard:testDebugUnitTest --no-daemon
```

[`packages/ondevice_guard/test`](../packages/ondevice_guard/test) mocks Pigeon transport to
test the Dart API; example widget tests exercise UI lifecycle. The example's
[`integration_test`](../packages/ondevice_guard/example/integration_test) runs the shared
corpus through the actual Flutter/native stack on a device or simulator.

[`tools/test_release_checks.py`](../tools/test_release_checks.py) and
[`tools/test_release_validation.py`](../tools/test_release_validation.py) cover offline
release regressions. Source tests do not replace built-consumer tests, final APK ABI/alignment checks,
fresh compliance/security evidence, the scoped privacy probe or physical-device qualification.
Use [CONTRIBUTING.md](../CONTRIBUTING.md) for the appropriate commands and CI lanes.
