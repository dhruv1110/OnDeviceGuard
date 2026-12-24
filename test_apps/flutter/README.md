# OnDeviceGuard Flutter Manual Test App

Decluttered **2-tab (`Playground` + `Suites`)** Flutter app exercising the full Dart +
Pigeon + iOS/Android bridge + Rust core stack.

## Prerequisites

1. Flutter **3.44.6** / Dart **3.12.2** on your `PATH`.
2. Local native artifacts built from the repository root (when testing local Rust/native changes):
   ```sh
   python3 tools/third_party.py
   python3 tools/build_native.py all
   python3 tools/stage_maven.py
   ```

## How to load on mobile

### 1. Fetch dependencies

```sh
cd test_apps/flutter
flutter pub get
```

### 2. Run on iOS Simulator or physical iPhone

- **iOS Simulator:**
  ```sh
  open -a Simulator
  flutter devices
  flutter run -d <ios-simulator-id>
  ```
- **Physical iPhone (no committed Team ID):**
  1. Create your git-ignored signing file once from the repo root:
     ```sh
     cp test_apps/ios_signing.local.xcconfig.example test_apps/ios_signing.local.xcconfig
     ```
     Set `DEVELOPMENT_TEAM = <YOUR_TEAM_ID>` (and optionally `APP_BUNDLE_ID_SUFFIX = .yourname`)
     inside `test_apps/ios_signing.local.xcconfig`. Do **not** set Team ID in `project.pbxproj`.
  2. Enable **Developer Mode** on your iPhone (`Settings → Privacy & Security → Developer Mode`).
  3. Launch in `--release` (or `--profile` for console logs) so iOS runs AOT cleanly without
     needing a live LLDB session attached (Debug JIT builds freeze on a white screen if LLDB
     detaches or stalls wirelessly):
     ```sh
     cd test_apps/flutter
     flutter devices
     flutter run --release -d <iphone-device-id>
     ```
  4. On first install with a personal Apple ID, trust your developer certificate under
     `Settings → General → VPN & Device Management`.

### 3. Run on Android Emulator or physical Android device

Supported ABIs are **`arm64-v8a`** and **`x86_64`** (API 24+).

```sh
cd test_apps/flutter
flutter devices
flutter run -d <emulator-or-android-device-id>
```

*(For physical Android phones, enable Developer Options → USB Debugging and confirm `adb devices`.)*

### 4. Widget smoke test (no device required)

```sh
cd test_apps/flutter
flutter analyze
flutter test
```

## Manual testing checklist

| Location | What to do | Expected result |
| --- | --- | --- |
| **Playground** | Tap **Card + Emoji** chip → tap **Redact**, then **Evaluate**, then **Submit**. | Wavy highlight aligns after emoji; Metrics Strip shows Scan Time (`ms`/`µs`), Queue Wait, and Rules/Hits; Match Card shows `paymentCard@v1`, algorithm, evidence, view, and UTF-16/UTF-8 spans; Redacted Output shows `😀 Synthetic card: [REDACTED_PAYMENT_CARD].`. |
| **Playground → ⚙ Policy** | Tap **Policy**, enter `DEMO-1234` in the allowlist field, close sheet, tap **Custom Regex** → **Submit**. | Allowlist exempts `DEMO-1234` and verdict turns **ALLOWED · Safe to Submit**. |
| **Playground → ⚙ Policy** | Switch preset (`Extended` vs `Baseline`), toggle **Exclude emailAddress@v1** or **Override paymentCard@v1 action**. | Active Policy bar updates immediately; Match Cards & verdict reflect the new policy. |
| **Suites → Guarded Forms** | Follow the on-screen 3-step guide: Submit (held) → Auto-Redact Field 1 → Fill clean → Submit (warn-confirm dialog on Field 4) → test GitHub PAT in Field 5 (exempt). | Every trigger (`live`, `onBlur`, `manual`, `onBlurAndSubmit`, `exempt` + mandatory credentials) behaves fail-closed. |
| **Suites → GuardService** | Tap **protect()**, **redact()**, **Run submitFields()**, and **Diag**. | Shows held vs. passed callbacks and appends live `GuardEvaluationMetrics` timings. |
| **Suites → v1, Limits & Stress** | Tap **Error Battery**, **Queue Burst**, and **Run Low-Level v1 Baseline**. | All 5 fail-closed checks show green ✓ rows with exact error codes & latencies; Queue Burst reports bounded `busy` rejections. |
| **Suites → Catalog, Diff & Notices** | Search detectors (e.g., `checksum`, `india`), tap **Compare & Describe Plans** and **Notices**. | Lists all 38 embedded detectors with algorithms, displays added/removed/changed rules, and loads `THIRD_PARTY_NOTICES.txt`. |

## Adding future features
Create a new suite screen under `lib/screens/suites/` and append one `FeatureSuite` entry in
[`lib/models/feature_registry.dart`](lib/models/feature_registry.dart). Navigation updates automatically.
