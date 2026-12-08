# ondevice_guard

Local deterministic text checks and redaction from a shared Rust engine. This
beta is intended for integration evaluation. Runtime use requires no account,
model download or analytics. Published packages include prebuilt native artifacts;
consumer builds do not require Rust.

Publisher: [dhruv.dev](https://pub.dev/publishers/dhruv.dev/packages).

```dart
import 'package:ondevice_guard/ondevice_guard.dart';
final guard = await OnDeviceGuard.create();
GuardValidatedPolicy? policy;
GuardTextSnapshot? snapshot;
GuardEvaluation? job;
try {
  policy = await guard.validatePolicy(supportedPiiAndSecretsPolicy());
  snapshot = await guard.captureText(inputText);
  job = await guard.startText(snapshot, policy);
  final result = await job.result;
  if (result.status == GuardStatus.complete && result.action == GuardAction.redact) {
    final redacted = await job.readRedactedText();
    // Hand off this exact copy according to application policy.
  }
} finally {
  try {
    await job?.release();
    await snapshot?.release();
    await policy?.release();
  } finally {
    await guard.close(); // also runs if setup or individual release fails
  }
}
```

Call `job.cancel()` while completion is pending. Handle incomplete, canceled,
failed, block, needsReview and warnings explicitly. Complete means the configured
rules ran, not that all sensitive data was found. Only complete/redact exposes a
transformed artifact. Existing caller-owned copies cannot be revoked.

Built-ins: Luhn card candidates; IBAN structures for AT/BE/CH/DE/DK/ES/FI/FR/GB/IE/IT/LU/NL/NO/PL/PT/SE;
US SSN structures; selected GitHub PAT shapes; base64-shaped PEM private-key
blocks. These are candidate checks, not issuance or credential validation.
Custom Rust regex rules are supported. Email, names, addresses, phones, medical
facts and arbitrary secrets are outside default coverage. Models, OCR, images
and streaming are not included.

Results include per-rule coverage and half-open original UTF-8/UTF-16 ranges,
conservatively expanded to graphemes. Snapshots are immutable copies with random
content-independent IDs. Defaults: 256 KiB input, 1 MiB normalized text, 4096
findings, 8 snapshots/1 MiB retained original text, 1 active + 4 queued jobs and
a one-second cooperative deadline. Zeroization is best effort; runtime/caller
copies may persist. Hosts own policy, consent and networking/storage boundaries.

Initial platforms: iOS 15+; Android API 24+, **arm64-v8a/x86_64 only**.
Set those two application `abiFilters` in Android `defaultConfig` so transitive
JNA binaries cannot make unsupported 32-bit installations appear usable.
For the pinned Flutter 3.44.6 toolchain, also set `disable-abi-filtering=true` in
the application's `android/gradle.properties`; this preserves the application's
explicit selection instead of Flutter adding its default ABIs. Verify the final APK.
SPM and CocoaPods consume the included XCFramework. Android uses the pinned
Maven artifact `io.github.dhruv1110:ondevice-guard:0.1.0-beta.2`.
Local testing can set `ONDEVICE_GUARD_MAVEN_REPOSITORY` to a staged Maven repository.

For source contributions and tests that mock the native transport, follow the repository's
[contributor guide](https://github.com/dhruv1110/OnDeviceGuard/blob/main/CONTRIBUTING.md).
The [example guide](example/README.md) covers running the actual native integration tests
after preparing local artifacts. Source-only tests do not qualify release distributions.

Project source is MIT OR Apache-2.0. Dependencies retain their licenses, including
UniFFI MPL-2.0. Local tests do not establish production accuracy or compliance.
