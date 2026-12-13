# OnDeviceGuard example

## Try both workflows

The example app uses synthetic values. It sends and saves nothing.

| Screen | Try this | Expected result |
| --- | --- | --- |
| Local text check | Tap **Check text** with the prefilled card number. | The result includes `[REDACTED_PAYMENT_CARD]`. |
| Guarded support request | Open **Try guarded form** using the edit icon. Tap **Check request** with the prefilled email. | The message stays editable and submission is held. |
| Guarded support request | Replace the message with `Please check my order` and retry. | A confirmation appears. Nothing is transmitted. |

The [first screen](lib/main.dart) uses the low-level baseline. The
[second screen](lib/guarded_form.dart) shares one policy across the subject
and message, adds a labeled-secret rule to the message and uses different
feedback triggers. See the [cookbook](../doc/PACKS.md) and [coverage](../doc/COVERAGE.md).

## Widget tests without native builds

Use Flutter **3.44.6** / Dart **3.12.2**. From the repository root:

```sh
python3 tools/prepare_flutter_source_tests.py
cd packages/ondevice_guard/example
flutter pub get --enforce-lockfile
flutter analyze
flutter test
```

These tests mock the native transport. The helper stages the tracked notice asset only;
it does not prepare compliant release artifacts. See [CONTRIBUTING.md](../../../CONTRIBUTING.md)
for package tests, formatting and Pigeon generation checks.

## Run the native demo and integration tests

First complete the [producer recipe](../../../CONTRIBUTING.md#producer-build-and-verify).
It requires macOS, Xcode, Java 21, the pinned Android SDK/NDK and Rust targets. The producer
must build the iOS XCFramework and generated Swift source and stage the Android Maven
artifact for the version in this checkout. Published SDK consumers use matching
prebuilt release artifacts; this path exercises your local source changes.

From the repository root, point Android at the locally staged Maven repository before
entering the example. iOS uses the locally included XCFramework.

```sh
export ONDEVICE_GUARD_MAVEN_REPOSITORY="$PWD/native/android/build/maven"
cd packages/ondevice_guard/example
flutter pub get --enforce-lockfile
flutter devices
flutter run -d <device-id>
```

Choose an iOS device/simulator or an Android API 24+ device/emulator using **arm64-v8a** or
**x86_64**. The example already restricts Android ABIs and preserves those filters for the
pinned Flutter toolchain. To run the shared synthetic contract corpus through the actual
Flutter/native stack, use the same prepared artifacts and device:

```sh
flutter test integration_test/plugin_integration_test.dart -d <device-id>
```

For the **9 Android bridge/converter JVM tests**, use producer Java **21**, the Android SDK,
resolved example Flutter dependencies and the staged Maven artifact. From the repository root:

```sh
export ONDEVICE_GUARD_MAVEN_REPOSITORY="$PWD/native/android/build/maven"
cd packages/ondevice_guard/example/android
./gradlew :ondevice_guard:testDebugUnitTest --no-daemon
```

The Maven override is absolute. These tests exercise the authored Flutter bridge and enum
conversions; the **5 independent lease tests** run in the repository's `:jvm-test:test` task
alongside direct generated-Kotlin consumer tests. They do not require an attached device.

The integration test covers corpus decisions, redaction, original spans and cancellation.
Passing on an emulator/simulator does not establish physical-device or 16 KB Android
qualification. Final APK alignment checks and candidate-specific device/egress evidence
remain part of the publication gates.
