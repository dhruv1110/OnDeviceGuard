# Protect payloads and review policy changes locally

Use matching source builds of all SDKs. The following policies and the workflow
API are opt-in. Callers own the decision to store or send a transformed copy.
Keep the original held on failure. Keep inputs, policies, aliases, replies and
exceptions out of logs and analytics.

## Start from a pinned policy

Use the exact ID `preset.NAME@v1` in a shared schema 2 policy, replacing NAME
with a row below. The [inventory](agents/capabilities.json) lists every included
pack. Inspect the resolved plan before deployment.

| Name | Intended use and boundaries |
| --- | --- |
| chatSafety | English lexical actions by severity. Quoted words can match. |
| childSafety | Granular English plus Hindi, Hinglish and Spanish starter words and contact checks. Additional age-appropriate moderation is needed. |
| enterprisePrivacy | Baseline, identity, financial, contact, credential and labeled-secret rules. Organization-specific labels need explicit rules. |
| healthcarePrivacy | Baseline, identity and contact patterns. No clinical record understanding or compliance guarantee. |
| aiPromptProtection | Enterprise checks plus selected instruction override markers. Never rely on this for tool authorization. |
| developerSecrets | Credential shapes and labeled secrets. Arbitrary high-entropy strings can pass. |
| safeLogging | Baseline, contacts and developer secrets. Keep sensitive fields out of logs by design. |
| financialPrivacy | Financial and identity patterns with supported formats and validation. |

Use `GuardPolicies.safeLogging()` in Flutter. Swift uses
`GuardPacks.presetSafeLoggingV1`, Kotlin uses `GuardPacks.PRESET_SAFE_LOGGING_V1`
and Rust uses `packs::ids::PRESET_SAFE_LOGGING_V1`. The other seven names follow
the same convention. Use the ordinary text session API for a single message.
For example, a managed submit with `chatSafety` holds even a warning.

## Flutter example

The app supplies an open engine and keeps the returned string private.
Hold the operation if any call fails, including close.

```dart
Future<String> checkedCopy(OnDeviceGuard guard, String document) async {
  final scope = await guard.openWorkflow(
    GuardPolicies.safeLogging(),
    candidate: GuardPolicies.enterprisePrivacy(),
    ttlSeconds: 120,
  );
  try {
    return await scope.protectJson(document);
  } finally {
    await scope.close();
  }
}
```

For example, the decoded email in `{"nested":["user@example.invalid"]}`
becomes `{"nested":["[REDACTED_EMAIL_ADDRESS]"]}`. Clean bytes, including large
numbers, whitespace and key order, stay unchanged. Only replaced strings are
re-encoded. Keys and scalar values are checked individually. A direct member
also receives a check in the form `key: value` for label-dependent rules.
Additional contextual matches replace the entire string value. A matched
key, sensitive non-string value, warning, review, block, incomplete rule or
invalid document holds the entire request. No partial output is returned.

Only a JSON object or array is accepted. Limits are 16 levels, 512 containers
and 512 keys and scalar values combined. Duplicate decoded keys in an object
are rejected. Check your schema separately. Splitting one identifier across
values, encoding it or hiding it in an embedded document can evade these checks.

## Local aliases

Use a separate scope per user, conversation and trust boundary. To preserve
references, call `await scope.pseudonymize(text)` and keep the scope alive.
For local display only, explicitly call `await scope.restoreLocal(reply)`
once. Authorize the viewer and verify the reply belongs to that request
before restoring. A reply can reorder or quote aliases and contain other
untrusted text. Treat every restored byte as sensitive. Never restore before
logging, forwarding or invoking tools.

Exact repeats within one scope use the same random 128-bit token. Overlapping
ranges are merged. Only aliases and occurrence counts from the latest successful
pseudonymization may be restored. An admitted new pseudonymization clears the
previous grant before checking. An admitted restore consumes its grant even on
an invalid token. A reused token alone cannot authenticate a reply. Input
containing the reserved `[ODG_` prefix is rejected for pseudonymization.
This is reversible and linkable, with up to 256 distinct values and 64 KiB
of retained originals per scope. There is no persistence or remote lookup.
Release promptly. Expiry denies access, with lazy memory cleanup on subsequent
access, admission, release or engine shutdown. Host strings can outlive the scope.

## Compare, stage and roll back

Open with both plans. Run `await scope.compare(samples)` on 1–512 representative
local strings. Each pair sees the same original text. `held`, `matches`,
`incomplete` and `p95Micros` use current, candidate order. The report also counts
`newHolds`, `newApprovals`, `actionChanges`, `changedSpans` and
`lostRequiredCoverage`. The last counts documents on which a completed required
rule and detector identity was no longer completed as required. Renames, upgrades
and early blocking can contribute. Timings measure engine evaluations.

Review every new approval, lost coverage and incomplete result before rollout.
Check per-locale quality on a separate labeled set. A zero delta only describes
the chosen sample. Comparison never switches live policy. Keep the last reviewed
pinned plan and route new requests back to it for rollback. Close both scopes
and avoid sending output from the superseded plan.

## API and lifetime

| SDK | Create with compiled deterministic plans | Operations | End scope |
| --- | --- | --- | --- |
| Rust | `engine.open_workflow(current, Some(next), 120)?` on `Arc<GuardEngine>` | await `protect_json`, `pseudonymize`, `compare` and call `restore_local` synchronously | `scope.release()` |
| Swift | `try engine.openWorkflow(policy: current, candidate: next, ttlSeconds: 120)` | async `protectJson(input:)`, `pseudonymize(input:)`, `compare(samples:)` and sync `restoreLocal(reply:)` | `defer { scope.release() }` |
| Kotlin | `engine.openWorkflow(current, next, 120u)` | suspending `protectJson`, `pseudonymize`, `compare` and synchronous `restoreLocal` | `use` with `release()` in `finally` |
| Flutter | `await guard.openWorkflow(current, candidate: next)` using GuardPlan values | all asynchronous, including `restoreLocal` | `await scope.close()` in `finally` |

Swift and Kotlin return comparison JSON. Flutter decodes it into a map.
A candidate is optional except for comparison. Use one operation at a time,
up to eight live scopes per engine. Choose a lifetime of 1–3,600 seconds.
Input bytes, transformed output and aggregate batch input are bounded by
the engine input limit. An operation shares one deadline across its checks.
Releasing cancels pending work. Always await engine shutdown at the owning
boundary. Semantic plans are rejected. For context-aware decisions, run a
separate [semantic evaluation](MODERATION.md) with its own fail-closed gate.

## Local impact metrics

Each engine starts with zeroed counters. Sessions on the same engine share
one in-memory snapshot. No automatic reporting, persistent storage, network
request, user or device ID, text, policy label or event history is involved.
The SDK never sends these counts. Read them locally before closing the engine.

| SDK | Typed snapshot | Versioned JSON in memory |
| --- | --- | --- |
| Rust | `engine.impact_metrics()` | `engine.export_impact_metrics_json()?` |
| Swift | `engine.impactMetrics()` | `try engine.exportImpactMetrics()` |
| Kotlin | `engine.impactMetrics()` | `engine.exportImpactMetrics()` |
| Flutter | `await guard.impactMetrics()` | `await guard.exportImpactMetrics()` |

The Flutter API accepts an open `OnDeviceGuard` or real `GuardService`.
It returns a map for export. The other SDKs return JSON strings. Schema 1
has only `schemaVersion` and `metrics`. Every counter is a nonnegative integer
that saturates at the signed 64-bit maximum. Rust fields use snake case.

```dart
final totals = await guard.impactMetrics();
final flagged = totals.textsFlagged;
final decisions = totals.redactDecisions;
final copies = totals.textsRedacted;
```

- `textsEvaluated` counts completed text jobs, one per field actually checked.
  Explicit rechecks count again. Managed Flutter previews, explicit preview
  jobs, rejected admissions and internal workflow checks are excluded.
  `incompleteEvaluations`, `canceledEvaluations` and `failedEvaluations`
  are separate terminal counts. Pending semantic requests count only on resolution.
- `textsFlagged` counts complete results with findings or a non-allow decision.
  `findings` counts all matching rule ranges, including overlaps. The strongest
  final action contributes to at most one of `warningsIssued`, `redactDecisions`,
  `blockDecisions` and `reviewDecisions`. A warning can reflect an unavailable
  optional rule. These totals cannot establish how many users sent or blocked text.
- `textsRedacted` increments only on the first successful read of the transformed
  text from Rust. `redactionsPerformed` counts the resulting merged replacements.
  Multiple callers reading one handle count once. Later transport errors,
  discarded copies and failed sends do not reverse that native read.
- `streamsFinished` and `streamsHeld` count terminal finishes and holds once.
  Explicit cancellation contributes to neither. `streamRedactions` counts
  replacements in emitted chunks even if a later chunk causes a hold.
- `jsonDocumentsChecked` counts successful JSON operations, including clean
  documents. `jsonDocumentsRedacted` counts changed documents and
  `jsonValuesRedacted` counts replaced values. `textsPseudonymized` counts
  successful inputs with aliases. Comparisons and restorations do not count.

Use these counters for local visibility only. Always use the individual report
and the evaluated snapshot for authorization. The separate diagnostics export
continues to describe resource utilization.
