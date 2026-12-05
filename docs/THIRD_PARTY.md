# Third-party provenance

`Cargo.lock` and the Flutter lockfiles pin resolved dependencies. UniFFI is exactly 0.33.0; Pigeon is exactly 30.0.4. Kotlin's native bridge uses JNA 5.19.1 and coroutines 1.10.2. Stable UniFFI/JNA is intentional; experimental kotlin-jni is not used. The regex rules in this repository are original implementations and no Gitleaks rules or model weights are vendored.

Run `python3 tools/third_party.py` to export a Cargo resolution inventory and available license texts under `artifacts/compliance`. The inventory includes development/build dependencies and explicitly says so; it is not a complete runtime-only mobile SBOM. Maven/Flutter transitive dependencies and license notices require separate final-distribution review before publication. No clean-license/security assertion is made merely because an inventory exists.

Primary upstream sources:

- [UniFFI source and MPL-2.0 license](https://github.com/mozilla/uniffi-rs), [async semantics](https://mozilla.github.io/uniffi-rs/latest/futures.html), [Kotlin/JNA setup](https://mozilla.github.io/uniffi-rs/latest/kotlin/gradle.html).
- [Pigeon package and generator](https://pub.dev/packages/pigeon), [Flutter source and licenses](https://github.com/flutter/flutter).
- [JNA source/licenses](https://github.com/java-native-access/jna), [pinned Maven artifact](https://repo.maven.apache.org/maven2/net/java/dev/jna/jna/5.19.1/).
- [JNA Android shrinker guidance](https://github.com/java-native-access/jna/blob/master/www/FrequentlyAskedQuestions.md#jna-on-android): the consumer rules preserve reflected bridge types and suppress only optional desktop AWT references absent on Android.
- [Kotlin coroutines source/license](https://github.com/Kotlin/kotlinx.coroutines), [Kotlin source/license](https://github.com/JetBrains/kotlin).
- [Android 16 KB requirements and validation](https://developer.android.com/guide/practices/page-sizes).

Preserve upstream copyright/license notices. Do not relabel dependency code as project-authored MIT/Apache code. MPL-covered corresponding source must remain available under MPL when distributing covered artifacts. Release owners must review the exact dependency versions, generated-code obligations and any optional license choices before public distribution.
