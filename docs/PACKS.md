# Guard many text inputs with one configuration

For local AI, see [configure profanity and prompt injection by platform](https://github.com/dhruv1110/OnDeviceGuard/blob/main/docs/LOCAL_AI.md).

These examples target **0.2.0**. Use the same SDK and native artifact version.
Older betas have a smaller API. Follow the
[installation guide](https://github.com/dhruv1110/OnDeviceGuard#adopt-the-sdk)
or [build matching artifacts](https://github.com/dhruv1110/OnDeviceGuard/blob/main/CONTRIBUTING.md#producer-build-and-verify).
Consuming apps need no code generation.

| I want to… | Start here |
| --- | --- |
| Protect a screen with several inputs | [Flutter quick start](#flutter-quick-start) |
| Add checks to an existing field | [Field declarations](#choose-one-registration-per-field) |
| Guard a background save or send | [Service callbacks](#guard-other-save-and-send-paths) |
| Add a local rule or change an action | [Policy composition](#compose-pinned-policies) |
| Integrate Swift, Kotlin or Rust | [Native sessions](#native-sessions) |
| Share a policy between SDKs | [JSON format](#shared-local-policy-format) |

**The submit rule** is the same across SDKs. A successful check passes the exact
original text to your callback. A match holds the submission so the user can edit
the original. A failed, canceled or incomplete check also holds it. Never send the
original from an error handler.

## Opt-in workflows

The checkout includes eight pinned policies in the `preset` namespace.
Use `GuardPolicies.safeLogging()` in Dart, `GuardPacks.presetSafeLoggingV1` in Swift,
`GuardPacks.PRESET_SAFE_LOGGING_V1` in Kotlin or `packs::ids::PRESET_SAFE_LOGGING_V1`
in Rust. All resolve to `preset.safeLogging@v1`. The
[workflow guide](https://github.com/dhruv1110/OnDeviceGuard/blob/main/docs/WORKFLOWS.md)
covers JSON, pseudonyms and comparing a proposed policy before switching.

## Flutter quick start

Create one stable configuration, declare your inputs and put the write inside
`onReady`. This example assumes a Material screen and a `send` function supplied
by your app. The form owns both controllers.

```dart
import 'package:flutter/material.dart';
import 'package:ondevice_guard/ondevice_guard.dart';

final config = GuardConfig(
  mandatoryPacks: [GuardPacks.credentials.all.v1],
  profiles: {
    'support': GuardPlan.compose([
      GuardPacks.identity.all.v1,
      GuardPacks.financial.all.v1,
      GuardPacks.contact.all.v1,
    ]),
    'reference': GuardPlan.compose([GuardPacks.financial.all.v1]),
  },
);

Widget supportForm(Future<void> Function(Map<String, String>) send) =>
    GuardScope(
      config: config,
      child: GuardForm(
        defaultProfile: 'support',
        expectedFields: const {'reference', 'message'},
        builder: (context, form) => Column(children: [
          const GuardedTextFormField(
            name: 'reference',
            profile: 'reference',
            decoration: InputDecoration(labelText: 'Reference'),
          ),
          GuardedTextFormField(
            name: 'message',
            decoration: const InputDecoration(labelText: 'Message'),
            trigger: GuardTrigger.live,
            add: [GuardPacks.contextual.labeledSecrets.v1],
          ),
          FilledButton(
            onPressed: form.submitting ? null : () => form.submit(onReady: send),
            child: const Text('Send'),
          ),
        ]),
      ),
    );
```

### Try the example

1. Enter `demo@example.invalid` in **message**. After a short pause the field
   asks for a correction. Tap **Send** and confirm that `send` was never called.
2. Replace the message with `Please check my order`. Enter `Order 42` in **reference**.
3. Tap **Send**. The callback receives both unchanged values in an immutable map.

| Field | Selected checks | Feedback |
| --- | --- | --- |
| `message` | Inherits identity, financial and contact checks. Adds labeled secrets. | While typing and on submit |
| `reference` | Replaces the form selection with financial checks. | On submit |
| Both | Always include the mandatory service credentials pack. | Every guarded submit |

Move `GuardScope` above the routes to share one service across screens. `GuardForm`
includes a Flutter `Form` and runs its synchronous validators. Supply `formKey` if
needed. Handle network errors in your own callback.

### Choose one registration per field

| Existing UI | Declaration |
| --- | --- |
| Controller-backed field | `TextField(controller: title).guarded(name: 'title')` |
| Additional pack | `TextField(controller: notes).guarded(name: 'notes', add: [GuardPacks.identity.india.v1])` |
| Design-system widget | `MyEditor(controller: body).guarded(name: 'body', controller: body)` |
| Form owns controller | `TextField(controller: form.controller('title'))` |
| Register outside the widget | `GuardForm(fields: {'title': GuardField(title)}, builder: ...)` |
| Explicit exception | `GuardedTextFormField(name: 'alias', exempt: true)` |

- Give each input a unique, stable name and controller. Use stable widget keys for dynamic rows.
- For controller-only declarations, pass the attached focus node for blur feedback and render `form.errorFor(name)`.
- Dispose external controllers yourself. Call `form.remove(name)` when retiring a form-owned controller.
- Decorators unregister on disposal. For lazy lists and multi-step forms, keep controllers in `fields` and use `expectedFields` to require the entire set.
- A plain, undeclared input is invisible to the guard. Keep every write inside a checked callback.

### Resolve field policies

1. Begin with the app default. A form profile replaces that selection. A field profile takes precedence over both.
2. Include any packs in the field's `add` list.
3. Enforce the app's mandatory packs in every case. The compiler rejects attempts to exclude or weaken their rules.

**Review exemptions carefully.** An exempt field skips discretionary checks and
still appears in the callback. With no mandatory packs its value is unchecked.
Do not combine `exempt: true` with a profile or additions.

### Pick feedback separately from enforcement

| `GuardTrigger` | Feedback before submit |
| --- | --- |
| `onSubmit` (default) | None |
| `live` | After a 400 ms pause by default. Waits for input method composition to finish. |
| `onBlur` or `onBlurAndSubmit` | When focus leaves the field |
| `manual` | On demand through `await form.check('message')` |

Set the trigger at app, form or field level. The closest setting wins.
For custom screens, `GuardReview(report: report, onEdit: edit, onRetry: retry)`
shows feedback without displaying sensitive text. Discard reports after edits.

A guarded submit always runs fresh checks. It rejects duplicate taps, edits made
during a check, ongoing composition and missing expected fields. Only complete
allow with full coverage, no warnings and no findings reaches the callback.
The helper never replaces controller contents or sends a redacted preview.

## Guard other save and send paths

Use a shared `GuardService` when there is no form. The following functions use
the profiles from the quick start. Each protects one independent operation.

### Send a single value

```dart
Future<bool> sendPost(
  GuardService guard,
  String draft,
  Future<void> Function(String) sendText,
) {
  final send = guard.protect(sendText, profile: 'support');
  return send(draft);
}
```

### Save several values together

```dart
Future<bool> saveRequest(
  GuardService guard,
  Map<String, String> fields,
  Future<void> Function(Map<String, String>) save,
) => guard.submitFields(
  values: fields,
  defaultProfile: 'support',
  overrides: const {'reference': 'reference'},
  onReady: save,
);
```

Pass a map containing both `reference` and `message`. Validate required keys in
the app first. Only supplied fields are checked. Use the callback argument
instead of rereading a mutable editor or map.

### Own the service once

In a widget under `GuardScope`, obtain the service future with
`GuardScope.of(context)` during build. The scope closes it. Outside Flutter UI,
create the service for the lifetime of a workflow and close it on every exit.

```dart
Future<void> withGuard(Future<void> Function(GuardService) run) async {
  final guard = await GuardService.create(config: config);
  try {
    await run(guard);
  } finally {
    await guard.close();
  }
}
```

A held submission returns `false`. Configuration, transport, admission and
callback errors can throw. Show a generic retry state. In custom editors,
compare a revision before writing and prevent repeated taps. Check keyboard
shortcuts, retries, autosave, queue insertion, background tasks and exports.

The service caches up to 16 compiled sessions per instance. It checks a batch serially, prioritizes submissions over queued feedback and bounds waiting checks to 32. A form or map may contain 1–512 fields subject to a total UTF-8 byte budget (1 MiB by default) and the engine per-input limit. If a limit is exceeded, reduce the input size or review the configured limits. Never truncate text or drop required checks to obtain approval.

## Choose contact checks

Version 0.2.0 adds these opt-in revisions. Choose one row per workflow.
Earlier selections, including `privacy.extended@v1`, keep their original rules.

| Selection | What it checks |
| --- | --- |
| `contact.all@v1` | ASCII email and numbers with an explicit international calling code |
| `contact.email@v2` | Also recognizes an escaped underscore in the mailbox and Unicode letters in domain labels before the ASCII suffix |
| `contact.internationalPhone@v2` | Adds a parenthesized trunk zero after +31, +33, +44 or +49 and attached x extensions |
| `contact.phone@v1` | Also checks phone-labeled local numbers, including `Phone: 202-555-0104` |
| `contact.all@v2` | Combines `contact.email@v2` with `contact.phone@v1` |
| `contact.phone@v2` | English contact and call cues, selected standalone formats, wrapped calling codes and spaced extensions |
| `contact.all@v3` | Combines `contact.email@v2` with `contact.phone@v2` |

For the new phone revision use `GuardPacks.contact.phone.v2` in Flutter,
`GuardPacks.contactPhoneV2` in Swift, `GuardPacks.CONTACT_PHONE_V2` in Kotlin
or `packs::ids::CONTACT_PHONE_V2` in Rust. The combined equivalents are
`GuardPacks.contact.all.v3`, `GuardPacks.contactAllV3`, `GuardPacks.CONTACT_ALL_V3`
and `packs::ids::CONTACT_ALL_V3`. Try `Call us at (202) 555-0104 ext. 12`.
Expect `Call us at [REDACTED_PHONE_NUMBER]`. Test `Order ID: 202.555.0104`
as a negative control. The detector key for overrides is `phoneNumber@v2`.
Replace the old selection to avoid duplicate findings. Existing presets
retain their original pinned contact packs. Check the
[measured tradeoffs](https://github.com/dhruv1110/OnDeviceGuard/blob/main/docs/BENCHMARKS.md#english-phone-comparison)
before deploying. The broader rule increased false positives on the external screen.

For example, select `GuardPacks.contact.all.v2` in Flutter,
`GuardPacks.contactAllV2` in Swift, `GuardPacks.CONTACT_ALL_V2` in Kotlin or
`packs::ids::CONTACT_ALL_V2` in Rust. Submit `Phone: 202-555-0104x12` and
expect a hold for correction. A redaction request should return
`Phone: [REDACTED_PHONE_NUMBER]`. The same number without a label or a
leading plus sign is outside this check. Test your own field labels and
negative controls before adopting it.

Replace the earlier contact selection when upgrading. Review any detector
overrides and exclusions. The new detector IDs are `emailAddress@v2`,
`internationalPhone@v2` and `phoneNumber@v1`. In particular,
`internationalPhone@v1` overrides do not apply to `phoneNumber@v1`.

## Choose English profanity checks

For full snapshots, `GuardPacks.moderation.profanityLiteEn.v2` adds a
built-in English spelling classifier to v2. Extra matches request review.
Lite v2 folds repeated letters and treats some quoted reports as examples.
Lite v1 remains pinned. Both can flag quotations and reject streams.
See the [cross-SDK guide](https://github.com/dhruv1110/OnDeviceGuard/blob/main/docs/MODERATION.md#english-lite).

Select `moderation.profanityEn@v2` for the expanded 60-term vocabulary, or
`moderation.all@v2` to also include prompt-injection markers. The original
`v1` selections keep their 25-term vocabulary. Use
`GuardPacks.moderation.profanityEn.v2` in Flutter,
`GuardPacks.moderationProfanityEnV2` in Swift,
`GuardPacks.MODERATION_PROFANITY_EN_V2` in Kotlin or
`packs::ids::MODERATION_PROFANITY_EN_V2` in Rust. Replace the earlier selection
and migrate detector overrides/exclusions to `profanityEn@v2`.

Whole-word matching and obfuscation folding remain in Rust. Quotes and benign
uses of listed words can still match. Read the [selection criteria, context
limits and references](https://github.com/dhruv1110/OnDeviceGuard/blob/main/docs/MODERATION.md)
before adopting the new source build.

## Compose pinned policies

| Requirement | Selection |
| --- | --- |
| Original five checks | `GuardPolicies.baselineV1()` |
| Regional IDs, finance, contacts and service credentials together | `GuardPolicies.extendedPrivacyV1()` |
| India PAN and Aadhaar only | `GuardPlan.compose([GuardPacks.identity.india.v1])` |
| Labeled passwords or generic keys | `.include(GuardPacks.contextual.labeledSecrets.v1)` |

Labeled secrets are a separate opt-in even with the extended profile.
Check [supported formats](COVERAGE.md#opt-in-pack-contract) and the
[versioned inventory](agents/capabilities.json) before picking a pack.

The policy below adds a private ticket format and Indian identifiers to the
baseline, includes contacts, then excludes email. It blocks PAN and tickets.

```dart
final tickets = GuardPack.define(
  id: 'com.example.support',
  version: 1,
  includes: [GuardPacks.identity.india.v1],
  rules: [
    GuardPackRule.customRegex(
      id: 'ticket',
      pattern: r'\bDEMO-[0-9]{4}\b',
      onMatch: GuardAction.block,
    ),
  ],
);
final selected = GuardPolicies.baselineV1()
    .include(tickets)
    .include(GuardPacks.contact.all.v1)
    .exclude(GuardDetectors.emailAddressV1)
    .configure(GuardDetectors.indiaPanV1, onMatch: GuardAction.block);
```

Use `GuardPackRule` with a pinned `GuardDetectors` constant to reuse a built-in check with a distinct rule ID. Rule allowlists use exact matches in the detector's input view. Keep app definitions local and immutable. For app packs use a reverse-domain name with at least three parts and a positive version. Increment the version when the definition changes. Only the embedded SDK can introduce executable scanners.

### Upgrade a pack deliberately

1. Check shipped IDs with `await guard.packCatalog()`.
2. Inspect effective rules with `await guard.describePolicy(selected)`.
3. Use `await guard.comparePolicies(current, proposed)` to compare rule IDs, detectors, actions and required flags.
4. Review ordering, versions, patterns and allowlists separately. The helpers omit private pattern and allowlist data.
5. Exercise synthetic cases before changing pinned references. Restore the previous references to roll back.

## Submit multiple fields

The source SDK adds `submitFields` to Swift, Kotlin and Flutter text sessions
and `submit_fields` to Rust. Use one compiled deterministic plan for all fields.
Set `expectedFields` independently of the incoming map to catch missing, extra or
renamed fields. Without this argument only supplied values are checked.

```dart
Future<bool> sendForm(
  GuardTextSession session,
  Map<String, String> draft,
  Future<void> Function(Map<String, String>) send,
) => session.submitFields(
  values: draft,
  expectedFields: const {'subject', 'body'},
  onReady: send,
);
```

| Session | Call with a fixed field set |
| --- | --- |
| Swift | `try await session.submitFields(values, expectedFields: ["subject", "body"]) { checked in try await send(checked) }` |
| Kotlin | `session.submitFields(values, setOf("subject", "body")) { checked -> send(checked) }` |
| Rust | `session.submit_fields(&values, Some(&expected), send).await?` with a `BTreeMap<String, String>`, a `BTreeSet<String>` and a synchronous callback |

Each session call accepts 1–512 fields. Each name occupies 1–128 UTF-8 bytes.
Values share a 1 MiB budget and must each fit the engine input limit. Names
are trusted application metadata and are never scanned. Values are checked
independently, one job at a time. Check the assembled text separately if
concatenation can create a sensitive value across boundaries.

Only a clean result for every field reaches the callback. A hold returns
`false` (`None` in Rust). Treat errors and cancellation as a hold too. Send
only the snapshot passed into the callback. Later edits require a new check.
The SDK cannot undo a write once the callback starts.

For per-field profiles, use Flutter's `GuardService.submitFields`, which also
accepts `expectedFields`, checks for edits before handoff and keeps its configured
batch budget. Service redactions share the 32-entry waiting queue and byte
budget with other checks. A busy response holds the operation. Retry only
while the draft is still current.

## Native sessions

Use one session per named workflow. These examples assume a caller-owned
engine. Each example shows a single submission including session cleanup. For repeated calls, move session creation and cleanup to the workflow owner. A false
result or error holds the handoff. The owner must await engine shutdown on all
exit paths.

### Swift

```swift
import OnDeviceGuard

func submitSupport(
    engine: GuardEngine, text: String, enqueue: @Sendable (String) -> Void
) async throws -> Bool {
    let support = try engine.textSession(packs: [
        GuardPacks.contactAllV1, GuardPacks.credentialsAllV1
    ])
    do {
        let accepted = try await support.submit(text, onReady: enqueue)
        await support.close()
        return accepted
    } catch {
        await support.close()
        throw error
    }
}
```

The engine owner calls `await engine.shutdown()`. The callback runs on the
session actor. Use the appropriate actor for UI updates.

### Kotlin

```kotlin
import io.github.dhruv1110.ondeviceguard.*

suspend fun submitSupport(
    engine: GuardEngine, text: String, enqueue: (String) -> Unit
): Boolean = engine.textSession(
    GuardPacks.CONTACT_ALL_V1, GuardPacks.CREDENTIALS_ALL_V1
).use { support ->
    support.submit(text, enqueue)
}
```

The engine owner calls `engine.shutdown()` and then `engine.destroy()` in
nested `finally` blocks.

### Rust

```rust
use ondevice_guard_core::{GuardEngine, Error, packs::ids};

async fn submit_support(
    engine: &GuardEngine, text: &str, enqueue: impl FnOnce(&str)
) -> Result<bool, Error> {
    let support = engine.text_session(&[ids::CONTACT_ALL_V1, ids::CREDENTIALS_ALL_V1])?;
    Ok(support.submit(text, enqueue).await?.is_some())
}
```

The engine owner calls `engine.close().await`.

### Reports and cancellation

For managed checks without a callback, use Rust or Flutter `session.evaluate(text)` for a report, or Swift and Kotlin `session.evaluate(text)` for local report JSON. Managed calls release their jobs. Closing a native session requests cancellation of outstanding managed work.

For explicit cancellation use `session.start`, retain the handle, call `cancel` when superseded and read the terminal report before release. Use Swift/Kotlin `packReport()`, Rust `report().await`, or Flutter `(await session.start(text)).result`. Kotlin also destroys the handle. In Flutter create the session with `await engine.createTextSession(selected)`, await `session.close()` and then `engine.close()`. Flutter managed jobs release automatically after reading the report. Native session closure stops new admission. The caller owns manually started jobs.

### Shared local policy format

Use Swift `engine.textSession(document: json)`, Kotlin `engine.textSessionFromJson(json)`, Rust `engine.text_session_from_json(json)` or Flutter `selected.document()` for the common schema. JSON is application-owned data. Do not fetch it at runtime.

```json
{
  "schemaVersion": 2, "id": "support", "version": "1",
  "mandatory": ["credentials.all@v1"],
  "packs": ["com.example.support@v1"],
  "definitions": [{
    "id": "com.example.support@v1",
    "includes": ["contact.all@v1", "identity.india@v1"],
    "rules": [{
      "id": "ticket", "detector": "customRegex@v1",
      "pattern": "DEMO-[0-9]{4}", "required": true,
      "onMatch": "block", "onUnavailable": "needsReview"
    }]
  }],
  "exclude": ["emailAddress@v1"],
  "overrides": [{"detector": "indiaPan@v1", "onMatch": "block"}]
}
```

Rust rejects unknown versions, cycles, unreachable definitions, conflicting rule IDs, empty effective selections, invalid patterns, invalid actions and attempts to weaken mandatory rules. Detector exclusions and overrides affect every selected use of that detector. Limits include 512 KiB of JSON, 64 app definitions, 16 levels, 128 resolved packs, 64 effective rules, 4 KiB per pattern and 64 KiB of total patterns. Unknown fields fail closed.

Keep documents, raw reports, inputs and artifacts out of logs, analytics and exception messages. Use synthetic data for development. The engine checks selected text patterns only. App storage, networking, consent and handling of copies remain your responsibility.
