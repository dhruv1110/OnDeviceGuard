# Contributing

OnDeviceGuard is a beta. Start with the [coverage/lifetime contract](docs/COVERAGE.md),
[security boundaries](SECURITY.md) and [architecture/source map](docs/ARCHITECTURE.md).
Use synthetic examples; report vulnerabilities through the private channel in `SECURITY.md`.
This root guide is the contribution entry point [surfaced by GitHub](https://docs.github.com/en/communities/setting-up-your-project-for-healthy-contributions/setting-guidelines-for-repository-contributors).

## Rust and source checks

Run these from the repository root with Python **3.11+** and the pinned Rust **1.100.1**
toolchain (`rustfmt` and `clippy` components). No Flutter, Xcode, Android SDK or Python
third-party packages are required for this lane. `tools/cargo.sh` selects the workspace-local
Rust installation when present and otherwise uses installed Cargo; `rust-toolchain.toml`
selects the pinned toolchain.

```sh
python3 tools/check_sources.py
tools/cargo.sh fmt --all -- --check
tools/cargo.sh clippy --workspace --all-targets --locked -- -D warnings
tools/cargo.sh test --workspace --locked
tools/cargo.sh test --release -p ondevice-guard-core --test developer_notice --locked
python3 -m unittest discover -s tools -p 'test_*.py'
```

Cargo may fetch locked dependencies on the first run. Use `--offline` when the locked graph
is already cached. For public Rust API changes, also build the local reference:

```sh
RUSTDOCFLAGS="-D warnings" tools/cargo.sh doc --workspace --no-deps --locked
```

Document public API behavior, ownership and limitations with runnable examples; the
[rustdoc writing guide](https://doc.rust-lang.org/rustdoc/how-to-write-documentation.html)
explains the crate/item documentation conventions.

For changes to `tools/`, install Ruff **0.17.6** from `requirements-dev.txt` and check the
authored Python. This is an additional tooling lane, not a prerequisite for Rust-only
contributions. For example, create an ignored local environment:

```sh
python3 -m venv .tools/python-quality
. .tools/python-quality/bin/activate
python3 -m pip install -r requirements-dev.txt
python3 -m ruff check tools
python3 -m ruff format --check tools
python3 -m unittest discover -s tools -p 'test_*.py'
```

The rules live in `pyproject.toml`; see [Ruff configuration](https://docs.astral.sh/ruff/configuration/)
when changing the selected checks or their scope.

## Flutter source checks

Use Flutter **3.44.6** / Dart **3.12.2**. Pigeon **30.0.4** and the dependency graph are pinned
in the package manifests/lockfiles. These tests mock the native transport and do not need
built native artifacts or an attached device.

From the repository root, stage the tracked notice text into the ignored asset location:

```sh
python3 tools/prepare_flutter_source_tests.py
cd packages/ondevice_guard
flutter pub get --enforce-lockfile
dart format --output=none --set-exit-if-changed lib test pigeons
flutter analyze
dart doc --output=../../.local/guard-api
python3 ../../tools/check_dartdoc.py ../../.local/guard-api/index.json
flutter test
cd example
flutter pub get --enforce-lockfile
dart format --output=none --set-exit-if-changed lib test integration_test
flutter analyze
flutter test
```

The helper copies only `generated/ThirdPartyNotices.txt`. It does not resolve a license
inventory, refresh notices or build compliant release artifacts. Do not use it in place
of `tools/third_party.py` for distribution. The `flutter-source` CI job runs this lane and
checks Pigeon reproducibility on pushes and pull requests. It also requires at
least 90% public API documentation in the generated Dartdoc index, including
exported generated types. Maintain model and field comments in the Pigeon schema
and pack documentation in the catalog generator. The gate uses the symbol
counting rules from Pana 0.23.20 and checks both public Dart libraries.

If the Pigeon schema changes, regenerate all three outputs and review their diffs with the
authored adapters. See [generation ownership](docs/ARCHITECTURE.md#generated-and-copied-files).
Keep the generated enum order and adapter conversions synchronized; format only the Dart
output with the pinned Dart formatter.

## Native adapters and distributions

Native bridge/FFI changes require consumer tests against rebuilt native artifacts. Follow
the [producer recipe](#producer-build-and-verify), then run `swift test` and
`native/android/gradlew -p native/android :jvm-test:test`. The
[example guide](packages/ondevice_guard/example/README.md) covers attached-device Flutter
integration tests. These are separate from the mocked Flutter source tests.

The Android plugin's **9 bridge/converter JVM tests** exercise the authored Flutter bridge
and enum conversions. With producer Java **21**, the Android SDK, resolved example Flutter
dependencies and the locally staged Maven artifact, run from the repository root:

```sh
export ONDEVICE_GUARD_MAVEN_REPOSITORY="$PWD/native/android/build/maven"
cd packages/ondevice_guard/example/android
./gradlew :ondevice_guard:testDebugUnitTest --no-daemon
```

The staging override must be an absolute path. These plugin tests differ from the **5 pure
lease tests** in `native/android/jvm-test/src/test/kotlin/OwnedEvaluationTest.kt`; the latter
run with `:jvm-test:test` alongside the direct generated-Kotlin consumer suites.

On `main` pushes (touching SDK/tooling paths), pull requests modifying CI/release tooling,
and manual dispatch, `ci.yml` runs the parallel hosted qualification lanes (`compliance`,
`apple`, `android-build`, `android-runtime`, `core-sanitizers`, and `assemble`) to collect
dependency licenses, run advisory checks, rebuild bindings/binaries, check native consumers
and final APK packaging, and assemble inspectable distributions. Preserve this qualification
when changing dependencies, generators or packaging. Changing an FFI backend or exported
native types also requires the JNA first-use review described in
[third-party provenance](docs/THIRD_PARTY.md).

Prepared distribution inputs remain unpublished. Publication requires signing, reporting,
publisher authority, source/tag/asset and candidate-specific runtime/privacy evidence.
CD explicitly selects hosted qualification for beta and stable releases; physical-device
qualification is not implied. Preparation tools never upload; the explicit CD publisher
is a separate boundary. See [releasing](docs/RELEASING.md) for setup and recovery. For
workflow/tooling changes also run `python3 tools/check_workflows.py`. Passing a source
lane does not waive distribution qualification.

## Producer build and verify

Use this lane to build native artifacts from this checkout and run the real
Swift/Kotlin/Flutter consumers. Published SDK consumers use prebuilt binaries;
the Rust and mocked Flutter source lanes above do not need this setup.

### Prerequisites

Artifact production currently requires **macOS**, Xcode with its command-line
tools selected, Python **3.11+**, Java **21** and an Android SDK with
`ANDROID_HOME` set to its absolute location. Put `sdkmanager` on your path and
accept the required Android SDK licenses. The build scripts use the macOS NDK
layout. The Rust core itself is platform independent.

Producer pins are Rust **1.100.1**, UniFFI **0.33.0**, Flutter **3.44.6** / Dart
**3.12.2**, Pigeon **30.0.4**, NDK **28.2.13676358**, Java **21**, Gradle **9.1.0**,
AGP **9.0.1**, Kotlin **2.3.20**, JNA **5.19.1** and coroutines **1.10.2**.
Rust and Dart lockfiles are committed. Consumer minimums have only been
validated on these toolchains; older versions need separate validation.

From the repository root, with Rustup installed:

```sh
rustup toolchain install 1.100.1 --profile minimal --component rustfmt --component clippy --component rust-docs
rustup target add --toolchain 1.100.1 aarch64-apple-ios aarch64-apple-ios-sim x86_64-apple-ios aarch64-linux-android x86_64-linux-android
sdkmanager 'ndk;28.2.13676358' 'platforms;android-36' 'build-tools;36.0.0'
```

The `rust-docs` component is required for standard-library notice collection.
If using the workspace-local Rust installation selected by `tools/cargo.sh`,
install these components and targets into that installation.

Prepare an isolated Flutter CLI with the reviewed simulator startup fix. Clone
once; on later runs reuse the owned `.tools/flutter` checkout. The helper rejects
global/FVM SDKs and checks the pinned revision and patch hashes.

```sh
git clone --depth 1 --branch 3.44.6 https://github.com/flutter/flutter.git .tools/flutter
python3 tools/prepare_flutter_qualification.py --sdk .tools/flutter
export PATH="$PWD/.tools/flutter/bin:$PATH"
```

### Resolve dependencies and compliance evidence

From the root, using the prepared Flutter CLI, Java 21 and Android SDK:

```sh
mkdir -p artifacts
cd packages/ondevice_guard
flutter pub get --enforce-lockfile
flutter pub deps --json > ../../artifacts/pub-dependencies.json
cd ../..
native/android/gradlew -p native/android :guard:exportRuntimeInventory --no-daemon
python3 tools/third_party.py
python3 tools/security_scan.py
tools/cargo.sh install cargo-audit --version 0.23.0 --locked --root .tools/security
python3 tools/rustsec_audit.py
```

This records resolved dependency graphs, notices, corresponding sources and
advisory evidence. The source-test notice helper is not a substitute for this step.

### Build and stage local SDKs

```sh
tools/cargo.sh test --workspace --locked
tools/cargo.sh clippy --workspace --all-targets --locked -- -D warnings
python3 tools/build_native.py all
swift test
swift test -c release
native/android/gradlew -p native/android :jvm-test:test --no-daemon
python3 tools/stage_maven.py
python3 tools/check_sources.py --artifacts
```

The build regenerates UniFFI bindings and produces the iOS XCFramework, macOS
test slice and Android libraries. It copies native inputs into the ignored
consumer locations; Maven staging writes `native/android/build/maven`.
Review regenerated diffs using the [architecture guide](docs/ARCHITECTURE.md#generated-and-copied-files).
Do not reformat generated bindings.

Supported slices are iOS **15+ arm64**, arm64/x86_64 iOS simulator, macOS **12+
arm64** for tests, and Android **API 24+ arm64-v8a/x86_64**. Android applications
must restrict `ndk.abiFilters` to those two ABIs. With Flutter 3.44.6, also set
`disable-abi-filtering=true` in the application's Android Gradle properties.
Check the final APK for transitive ABIs, including JNA.

You can now [run the example](packages/ondevice_guard/example/README.md#run-the-native-demo-and-integration-tests).
For local Android Flutter builds, export `ONDEVICE_GUARD_MAVEN_REPOSITORY` as the
absolute path to `native/android/build/maven` before invoking Flutter/Gradle.
The prepared Flutter iOS package uses its included XCFramework for SPM/CocoaPods.

### Inspect distributions and qualification

```sh
python3 tools/run_privacy_probe.py
python3 tools/assemble_distribution.py --online
```

Assembly prepares inspectable local distributions and a manifest recording
checksums and outstanding publication gates. It never uploads. It can update
the root Swift release checksum; review that candidate change before publication.
Use the self-contained local SPM archive when a matching source tag/binary asset
is unavailable. Registry publication, source/tag/asset matching, signing, publisher
authority and candidate-specific runtime/privacy evidence are separate gates;
see [releasing](docs/RELEASING.md).

`python3 tools/check_native.py <final.apk>` checks **all** packaged native
libraries for supported ABIs, 16 KB ELF alignment and stored APK alignment.
Passing static checks does not replace execution on a 16 KB Android device.
The standalone publication verifier defaults to physical-device qualification;
CD explicitly selects the hosted profile. Neither source tests nor preparation
commands establish physical-device qualification.

## Adding an official pack

For a composition of existing checks, run a command such as
`python3 tools/create_pack.py support.contact@1 --include contact.all@1 --detector indiaPan@1`.
For a new pattern, add its pinned descriptor and membership to
`crates/engine/src/packs/catalog.json`. New validation algorithms belong in the Rust
scanner modules. Leave the scheduler, v1 enums and platform bindings unchanged for
catalogue-only additions. App packs need no SDK tooling.

Review limits, coverage, original offsets and positive and negative synthetic cases.
Keep every published ID unchanged. Give changed detectors and all updated containing
packs new revisions. After review, run `python3 tools/pack_catalog.py --record-new`
and `python3 tools/pack_catalog.py --check`. The first command appends new revision
hashes and regenerates inventory, constants and packaged guides. Never rewrite older
hashes to make a check pass. Verify both contract versions through the relevant lanes.

## Changes and review

Keep detector/policy changes in Rust and transport/lifetime changes in the adapters. Add a
regression for changed behavior at its owning boundary, and use the shared corpus when the
behavior must agree across languages. Do not edit output bindings by hand. The canonical
corpus and its hash/copies must change together only after an intentional contract review.

Keep patches focused. Explain the observable behavior, the relevant checks run and any
device or release qualification still pending. Preserve the committed dependency lockfiles
and pinned toolchains; generator/dependency updates include regenerated outputs and renewed
license/security evidence. Public documentation belongs in the tracked guides; private
working notes and local evidence stay in ignored `.local/`.

For hosted native/runtime and sanitizer checks, see [qualification](docs/QUALIFICATION.md). No physical device is needed for these automated lanes.
