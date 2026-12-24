# OnDeviceGuard Native iOS (SwiftUI) Manual Test App

Decluttered **2-tab (`Playground` + `Suites`)** SwiftUI app exercising the direct Swift /
SwiftPM `OnDeviceGuard` SDK on iOS 15+.

## Prerequisites

1. macOS with Xcode installed.
2. To test **local Rust/Swift changes**, build the local XCFramework from the repository root:
   ```sh
   python3 tools/third_party.py
   python3 tools/build_native.py apple
   ```
   Root [`Package.swift`](../../Package.swift) automatically links
   `artifacts/apple/OnDeviceGuardFFI.xcframework` when present.

## How to load on mobile

### 1. iOS Simulator (zero signing setup)

```sh
open test_apps/ios/OnDeviceGuardTestApp.xcodeproj
```

Choose any **iOS 15+ Simulator** in Xcode's device picker and press **⌘R**.

### 2. Physical iPhone (no committed Team ID)

1. Create the git-ignored local signing file once from the repository root:
   ```sh
   cp test_apps/ios_signing.local.xcconfig.example test_apps/ios_signing.local.xcconfig
   ```
   Set `DEVELOPMENT_TEAM = <YOUR_TEAM_ID>` (and optionally `APP_BUNDLE_ID_SUFFIX = .yourname`)
   in `test_apps/ios_signing.local.xcconfig`. Never commit Team IDs into `project.pbxproj`.
2. Enable **Developer Mode** on your iPhone (`Settings → Privacy & Security → Developer Mode`).
3. Open `test_apps/ios/OnDeviceGuardTestApp.xcodeproj`, select your iPhone, and press **⌘R**.
4. On first install with a personal Apple ID, trust your developer certificate under
   `Settings → General → VPN & Device Management`.

## Manual testing checklist

| Location | What to do | Expected result |
| --- | --- | --- |
| **Playground** | Tap sample chips (**Card + Emoji**, **India PAN + Aadhaar**, **Custom Regex**, **Clean**) → tap **Redact**, **Evaluate**, **Submit**. | Shows verdict badge, exact API called, Scan Time / Queue Wait / Rules & Hits strip, per-match detection method/algorithm cards, UTF-16/UTF-8 spans, and expandable rule coverage. |
| **Playground → Policy** | Tap **Policy**, toggle preset, mandatory credentials, email exclusion, card action override, or allowlist term (`DEMO-1234`). | Policy sheet updates the active bar and changes decisions immediately. |
| **Suites → v1, Limits & Stress** | Tap **Error Battery**, **Queue Burst**, and **v1 Baseline**. | All fail-closed error checks (`InputTooLarge`, lone surrogate `InvalidEncoding`, `ReleasedReference`, `Closed`, explicit `cancel`) show ✓ rows with latency. |
| **Suites → Catalog & Notices** | Search detectors/algorithms, tap **Describe Plan**, **Normalize**, and **Notices**. | Lists all 38 detectors + methods, outputs compiled plan JSON, normalizes `de\u200B89 3704` → `DE89 3704`, and displays bundled `ThirdPartyNotices.txt`. |

## Adding future features
Add a new SwiftUI view under `Sources/` and append one `FeatureSuite` entry in
[`Sources/SuitesView.swift`](Sources/SuitesView.swift).
