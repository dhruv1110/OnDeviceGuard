# Third-party provenance

Project-authored source is MIT OR Apache-2.0. Dependencies keep their own terms. UniFFI is MPL-2.0; JNA is distributed under its Apache-2.0 alternative, with its embedded libffi notices retained. No Gitleaks rules or model weights are vendored.

The adapted Flutter qualification patch is separately BSD-3-Clause licensed. Its exact
[Flutter license](https://github.com/dhruv1110/OnDeviceGuard/blob/main/tools/patches/FLUTTER_LICENSE)
and [source/hash provenance](https://github.com/dhruv1110/OnDeviceGuard/tree/main/tools/patches)
are retained alongside it. It modifies only the producer CLI's simulator startup handling
in an ignored SDK clone; the patch/helper are absent from SDK payloads and do not change
the Flutter engine or resolved package graph.

`tools/third_party.py` collects the locked Cargo graph (including generators and tests), the resolved Android Maven runtime closure, and Flutter's resolved Pub graph. It produces `artifacts/compliance/inventory.json`, a CycloneDX 1.6 component inventory, complete notice files, and the original MPL-covered `.crate` source archives verified against Cargo.lock. Runtime and producer dependencies are distinguished. The inventory also preserves Rust standard-library notices, the JNA-embedded libffi provenance and conservative composite Android NDK producer/support notices. Host-provided Flutter engine notices are marked separately. This is a component inventory, not a complete native link-map SBOM.

The producer verifies downloaded upstream notice hashes against `third_party/upstream-notices.json` and rejects unreviewed license expressions or missing license texts. `--record-pins` is an explicit maintainer review operation; existing hashes must still match. Maven runtime artifacts are hashed. Notice collection does not establish the absence of vulnerabilities or settle every legal interpretation.

Every SDK carries offline third-party notices. Swift exposes `thirdPartyNotices()`, Flutter exposes `OnDeviceGuard.thirdPartyNotices()`, and Android carries `assets/ondevice_guard/THIRD_PARTY_NOTICES.txt`. Full notice/source bundles accompany the Swift XCFramework, Flutter package and Maven `third-party` classifier. Preserve these bundles when redistributing the SDK. Flutter hosts remain responsible for their own engine notices.

`tools/security_scan.py` queries OSV using resolved public package coordinates only. `tools/rustsec_audit.py` also records the RustSec database revision and lockfile hash. SDKs and vendored/implicit native components are explicitly excluded from hosted package queries and require separate review. The only maintenance review currently permits an expiring producer-only `basic-toml` warning; it does not exempt runtime vulnerabilities.

JNA's [first-use by-value structure issue](https://github.com/java-native-access/jna/issues/1752) was reviewed against pinned JNA 5.19.1 and UniFFI 0.33.0. This generator uses direct mapping: JVM class initialization serializes `Native.register`, which prepares native call interfaces before exposing them. A fresh-JVM concurrent first-use test checks that the exported native by-value types are initialized. This assessment is specific to these generated bindings; it is not a claim that all JNA users or callback patterns are unaffected. Repeat the review when changing the generator/backend or exported FFI types.

Primary references:

- [MPL 2.0 text](https://www.mozilla.org/en-US/MPL/2.0/) and [Mozilla's distribution FAQ](https://www.mozilla.org/en-US/MPL/2.0/FAQ/).
- [UniFFI 0.33.0 source](https://github.com/mozilla/uniffi-rs/tree/v0.33.0), [Kotlin/JNA integration](https://mozilla.github.io/uniffi-rs/latest/kotlin/gradle.html).
- [JNA 5.19.1 license](https://github.com/java-native-access/jna/blob/5.19.1/LICENSE), [native registration implementation](https://github.com/java-native-access/jna/blob/5.19.1/native/dispatch.c), [embedded libffi license](https://github.com/java-native-access/jna/blob/5.19.1/native/libffi/LICENSE).
- [Pigeon](https://pub.dev/packages/pigeon), [Flutter licenses](https://github.com/flutter/flutter/blob/master/LICENSE), [Kotlin coroutines](https://github.com/Kotlin/kotlinx.coroutines).
- [OSV batch API](https://google.github.io/osv.dev/post-v1-querybatch/), [RustSec advisory database](https://github.com/RustSec/advisory-db).
- [Maven Central publication requirements](https://central.sonatype.org/publish/requirements/), [Android 16 KB validation](https://developer.android.com/guide/practices/page-sizes).

The pack compiler uses the already locked `serde_json` as a runtime dependency.
Regenerate the runtime inventory and repeat the producer audit before release. The new
UniFFI methods reuse handles, RustBuffer, RustCallStatus and primitive return values.
The generated direct-mapping registration remains in place. Repeat cold-start and
mobile qualification with the matching binaries.
