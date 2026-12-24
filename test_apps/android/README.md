# OnDeviceGuard Native Android (Kotlin) Manual Test App

Decluttered **2-tab (`Playground` + `Suites`)** Kotlin Android app exercising the direct
Android AAR (`io.github.dhruv1110:ondevice-guard`) on API 24+ (`arm64-v8a` / `x86_64`).

## Prerequisites

1. Java **17+** (producer staging uses Java 21 / 17+) and Android SDK (`ANDROID_HOME` with API 36).
2. To test **local Rust/Kotlin changes**, build and stage the local Maven AAR from the repo root:
   ```sh
   python3 tools/third_party.py
   python3 tools/build_native.py android
   python3 tools/stage_maven.py
   ```
   `settings.gradle.kts` auto-detects `native/android/build/maven` (or `ONDEVICE_GUARD_MAVEN_REPOSITORY`),
   and `app/build.gradle.kts` reads the current SDK version automatically from
   `native/android/guard/build.gradle.kts`.

## How to load on mobile

### Option A: Terminal (`./gradlew` + `adb`)

1. Start an API 24+ **`arm64-v8a` or `x86_64`** Android Emulator, or connect a physical
   Android phone with **USB Debugging** enabled.
2. Confirm `adb devices`, then install & launch:
   ```sh
   cd test_apps/android
   ./gradlew installDebug --no-daemon
   adb shell am start -n io.github.dhruv1110.ondeviceguardtest/.MainActivity
   ```

### Option B: Android Studio

Open `test_apps/android`, let Gradle sync finish, pick an `arm64-v8a`/`x86_64` device, and click **Run** (▶).

## Manual testing checklist

| Location | What to do | Expected result |
| --- | --- | --- |
| **Playground** | Tap sample chips (**Card + Emoji**, **India PAN + Aadhaar**, **Custom Regex**, **Clean**) → tap **Redact**, **Evaluate**, **Submit**. | Shows verdict pill, exact API called, Scan Time / Queue Wait / Rules & Hits strip, per-match detection method/algorithm cards, UTF-16/UTF-8 spans, and collapsible coverage. |
| **Playground → ⚙ Policy** | Tap **⚙ Policy**, toggle presets, exclusions, overrides, or add allowlist term (`DEMO-1234`). | Policy dialog updates the active bar and changes decisions immediately. |
| **Suites → v1, Limits & Stress** | Tap **Error Battery**, **Queue Burst**, and **v1 Baseline**. | All fail-closed error checks show green ✓ cards with latency; Queue Burst shows bounded `GuardException.Busy` rejections. |
| **Suites → Catalog & Notices** | Filter detectors/algorithms, tap **Describe Plan**, **Normalize Term**, and **Notices Asset**. | Lists all 38 detectors + methods, outputs compiled plan JSON, normalizes `de\u200B89 3704` → `DE89 3704`, and reads AAR-bundled `THIRD_PARTY_NOTICES.txt`. |

## Adding future features
Create a new screen object under `app/src/main/kotlin/io/github/dhruv1110/ondeviceguardtest/`
and append one `FeatureSuite` entry in
[`SuitesScreen.kt`](app/src/main/kotlin/io/github/dhruv1110/ondeviceguardtest/SuitesScreen.kt).
