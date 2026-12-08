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
checks Pigeon reproducibility on pushes and pull requests.

If the Pigeon schema changes, regenerate all three outputs and review their diffs with the
authored adapters. See [generation ownership](docs/ARCHITECTURE.md#generated-and-copied-files).
Keep the generated enum order and adapter conversions synchronized; format only the Dart
output with the pinned Dart formatter.

## Native adapters and distributions

Native bridge/FFI changes require consumer tests against rebuilt native artifacts. Follow
the [producer recipe](README.md#producer-build-and-verify), then run `swift test` and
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

On `main` pushes and manual dispatch, the `native` CI job installs the pinned macOS/Android producer stack,
collects dependency licenses, runs advisory checks, rebuilds bindings/binaries, checks native
consumers and final APK packaging, and assembles inspectable distributions. Preserve this
qualification when changing dependencies, generators or packaging. Changing an FFI backend or
exported native types also requires the JNA first-use review described in
[third-party provenance](docs/THIRD_PARTY.md).

Prepared distribution inputs remain unpublished. Publication requires signing, reporting,
publisher authority, source/tag/asset and candidate-specific runtime/privacy evidence.
CD explicitly selects hosted qualification for beta and stable releases; physical-device
qualification is not implied. Preparation tools never upload; the explicit CD publisher
is a separate boundary. See [releasing](docs/RELEASING.md) for setup and recovery. For
workflow/tooling changes also run `python3 tools/check_workflows.py`. Passing a source
lane does not waive distribution qualification.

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
