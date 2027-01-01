# ondevice_guard

Local deterministic text checks and redaction from a shared Rust engine.
Version 0.2.0 is the first stable release. Runtime use requires no account,
model download or analytics. Published packages include prebuilt native artifacts;
consumer builds do not require Rust.

See the [guarded form and pack cookbook](doc/PACKS.md),
[agent questionnaire](doc/agents/INTEGRATION.md) and [pinned inventory](doc/capabilities.json).
Keep package and native artifact versions aligned. The example app includes a guarded
support form under the edit icon.

Publisher: [dhruv.dev](https://pub.dev/publishers/dhruv.dev/packages).

## Workflows in 0.2.0

Read `await guard.impactMetrics()` on an open engine or service. Compare
`textsFlagged` and `redactDecisions` with `textsRedacted`, which counts only
the first native read of a transformed copy. `await guard.exportImpactMetrics()`
returns a JSON object in memory. There is no background collection, persistence
or upload. Each engine starts at zero. Managed previews are excluded.

Try `GuardPolicies.safeLogging()` or `GuardPolicies.chatSafety()`. Use
`guard.openWorkflow` with a deterministic plan to protect JSON, pseudonymize
repeated spans or compare a proposed policy. Always close the scope in
`finally`. See the [workflow examples and limits](https://github.com/dhruv1110/OnDeviceGuard/blob/main/docs/WORKFLOWS.md).

[Configure local AI in Flutter](https://github.com/dhruv1110/OnDeviceGuard/blob/main/docs/LOCAL_AI.md#flutter)
for profanity and prompt injection. Start with built-in word lists or
connect a model through your own on-device plugin. The two-category example
requires matching source bindings and native artifacts.

Use [session.submitFields](doc/PACKS.md#submit-multiple-fields) to check an
entire form under one plan. Supply `expectedFields` to hold missing or unexpected
fields and save only the values delivered to the callback.

Keep the Dart package and native artifacts on the same version. English phone
v2 and multilingual moderation are opt-in previews. Model callbacks and the
`compactModelJson` classifier are experimental. For English spelling variants, select
`GuardPacks.moderation.profanityLiteEn.v2` in a text session. This experimental
pack combines v2 keywords with a built-in offline classifier. Model-only hits
request review. Use full snapshots and keep this pack out of streams.
An app-supplied semantic adapter is still needed to assess context.
See [classifier limits and behavior](doc/COVERAGE.md#experimental-compact-classifier).

On 208 synthetic English messages, Lite v2 caught 78 of 88 positives
and flagged 8 of 120 benign examples. Lite v1 caught 51 and flagged 17.
[See the benchmark, training data and limitations](https://github.com/dhruv1110/OnDeviceGuard/blob/main/docs/BENCHMARKS.md#english-lite-classifier)
before evaluating the pack on your own messages.

## Choose a workflow

| Goal | Guide |
| --- | --- |
| Protect a form and ask the user to fix matches | [Managed form](doc/PACKS.md#flutter-quick-start) |
| Reuse a named policy without a widget | [Save and send callbacks](doc/PACKS.md#guard-other-save-and-send-paths) |
| Inspect a transformed copy | [Low-level example](#review-a-redacted-copy) |
| Understand coverage and false positives | [Detector reference](doc/COVERAGE.md) |

## Review a redacted copy

The low-level API below uses the five baseline checks directly. The function returns
a transformed copy only when redaction succeeds. A null return or an exception
never authorizes sending the original. For v2 packs, use `GuardService.redact` or `GuardTextSession.redact`.

```dart
import 'package:ondevice_guard/ondevice_guard.dart';

Future<String?> redactedCopy(String inputText) async {
  final guard = await OnDeviceGuard.create();
  GuardValidatedPolicy? policy;
  GuardTextSnapshot? snapshot;
  GuardEvaluation? job;
  try {
    policy = await guard.validatePolicy(supportedPiiAndSecretsPolicy());
    snapshot = await guard.captureText(inputText);
    job = await guard.startText(snapshot, policy);
    final result = await job.result;
    if (result.status != GuardStatus.complete ||
        result.action != GuardAction.redact) {
      return null;
    }
    return await job.readRedactedText();
  } finally {
    try {
      await job?.release();
      await snapshot?.release();
      await policy?.release();
    } finally {
      await guard.close();
    }
  }
}
```

With `Card 4111 1111 1111 1111`, expect `Card [REDACTED_PAYMENT_CARD]`.
With `Hello`, expect `null` because no redacted copy exists.

Call `job.cancel()` while completion is pending. Handle incomplete, canceled,
failed, block, needsReview and warnings explicitly. Complete means the configured
rules ran, not that all sensitive data was found. Only complete/redact exposes a
transformed artifact. Existing caller-owned copies cannot be revoked.

## Default coverage and limits

The baseline covers Luhn card candidates, IBAN structures for AT/BE/CH/DE/DK/ES/FI/FR/GB/IE/IT/LU/NL/NO/PL/PT/SE;
US SSN structures; selected GitHub PAT shapes; base64-shaped PEM private-key
blocks. These are candidate checks, not issuance or credential validation.
Custom Rust regex rules are supported. Email, names, addresses, phones, medical
facts and arbitrary secrets are outside default coverage. The core ships without LLM weights, OCR or image processing.
Streaming requires a supported deterministic policy.

Results include per-rule coverage and half-open original UTF-8/UTF-16 ranges,
conservatively expanded to graphemes. Snapshots are immutable copies with random
content-independent IDs. Defaults: 256 KiB input, 1 MiB normalized text, 4096
findings, 8 snapshots/1 MiB retained original text, 1 active + 4 queued jobs and
a one-second cooperative deadline. Zeroization is best effort; runtime/caller
copies may persist. Hosts own policy, consent and networking/storage boundaries.

## Platform setup

Use iOS 15+ or Android API 24+, **arm64-v8a/x86_64 only**.
Set those two application `abiFilters` in Android `defaultConfig` so transitive
JNA binaries cannot make unsupported 32-bit installations appear usable.
For the pinned Flutter 3.44.6 toolchain, also set `disable-abi-filtering=true` in
the application's `android/gradle.properties`; this preserves the application's
explicit selection instead of Flutter adding its default ABIs. Verify the final APK.
SPM and CocoaPods consume the included XCFramework. Android uses the pinned
Maven artifact `io.github.dhruv1110:ondevice-guard` at the plugin version.
Local testing can set `ONDEVICE_GUARD_MAVEN_REPOSITORY` to a staged Maven repository.

For source contributions and tests that mock the native transport, follow the repository's
[contributor guide](https://github.com/dhruv1110/OnDeviceGuard/blob/main/CONTRIBUTING.md).
The [example guide](example/README.md) covers running the actual native integration tests
after preparing local artifacts. Source-only tests do not qualify release distributions.

Project source is MIT OR Apache-2.0. Dependencies retain their licenses, including
UniFFI MPL-2.0. Local tests do not establish production accuracy or compliance.
