# Integrating OnDeviceGuard with a coding agent

## Ask first

**Always present this short questionnaire before coding an app integration.** Prefill known answers from the request and repository. Ask the developer to confirm the choices together. Wait for the answers. Ask for categories and synthetic examples only.

1. Which SDK versions, screens, fields and save/send paths are in scope, including retries, shortcuts and background work?
2. Which packs must apply everywhere? Which default and named profiles should each flow inherit? Which inputs need additions, replacements or explicit exemptions?
3. Which regions and formats matter? Should we include international phone numbers, service credentials, labeled secrets, or private patterns? Provide synthetic examples only.
4. When should feedback appear during editing, on focus loss, on demand or only on submit? What wording, accessibility, localization and debounce are appropriate?
5. Where should checked originals go? The standard helper holds matches for correction. Who owns the engine, what limits apply and which synthetic checks should demonstrate acceptance?

## Example handoff for confirmation

A support form might use the following choices. Replace them with the developer's
answers. A profile replaces the form selection. Mandatory checks always apply.

| Input or path | Selection | Trigger or handoff |
| --- | --- | --- |
| Every input | Mandatory `credentials.all@1` | Recheck on submit |
| Message | Inherit `support` and add `contextual.labeledSecrets@1` | Live after 400 ms |
| Reference | Replace `support` with `financial.all@1` | Submit only |
| Send button and keyboard shortcut | Same `form.submit` callback | Pass only the checked map |
| Background save | `submitFields` with the same effective checks | Hold failures and report them without content |

In this example, `support` combines `identity.all@1`, `financial.all@1` and
`contact.all@1`. Give background saves an explicit message profile that adds
labeled secrets. An override on a widget does not travel with a raw string.

## Implement the agreed selection

- Inspect the locked dependency and matching native artifacts. Confirm support using [capabilities](../capabilities.json) and the installed SDK. Never silently substitute a smaller selection. The published beta.2 lacks these pack APIs.
- Map every input to its final side effects. Put reusable profiles in one stable configuration. Keep mandatory checks at the root. Pin exact versions, including nested packs. Do not infer regions from device locale.
- Use the [cookbook](../PACKS.md) for working examples. Choose one declaration per field. Use stable names and expected fields for complete forms. Guard business-layer boundaries even when the UI also gives feedback. Avoid duplicate checks of the same immutable value inside one submit.
- Keep checks local. Never add downloads, model inference, remote credential validation, telemetry, reflection, code generation or an unguarded fallback. Do not log input, findings, policy data, reports or exceptions. Never collect real credentials or IDs for examples.
- Use only the value received inside the successful callback. Reject stale edits, duplicate taps, cancellation, unknown policies, unavailability and all non-clean decisions. Do not overwrite the editor, auto-submit a transformed copy or convert an exception to approval. Close resources in reverse acquisition order.

## Review before handoff

Show the developer a field-to-profile table, explicit exceptions and uncovered paths. Verify synthetic clean input, a hit per selected category, a nearby negative, stale edits, a failed check, disposal and a duplicate tap. Confirm that a held attempt causes zero writes and that the successful payload is the checked copy. Report exactly which checks ran and which native artifacts remain unverified.

## Troubleshooting

| Symptom | Check |
| --- | --- |
| Missing API or pack | Compare the installed SDK, native binaries and exact pack revision. |
| Policy rejected | Look for unsupported regex syntax, unknown IDs or attempts to weaken mandatory rules. |
| Unexpected hold | Inspect status and coverage locally. Check input size and finish text composition. |
| Missing controls in a lazy form | Register persistent external controllers and declare expected fields. |
| Busy responses | Reduce concurrent work and debounce feedback. |

Never resolve a failure by silently dropping a rule.
