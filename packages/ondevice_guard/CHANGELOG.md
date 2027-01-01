## Unreleased

First stable release of the deterministic SDK for Flutter, Swift, Kotlin and Rust.
See the [migration guide](https://github.com/dhruv1110/OnDeviceGuard/blob/main/docs/NEXT_RELEASE.md).

### Stable workflows

- Check a whole form in one session and optionally require exact field names.
- Bound service redactions alongside other checks and drain native reads during close.
- Stream with holdback, inline redaction and upstream cancellation.
- Use eight pinned policies and bounded workflows for JSON, local aliases and policy comparison.
- Read engine-local counts for evaluated and flagged texts, redaction decisions and copies read. Export a versioned JSON snapshot with zero telemetry.
- Configure English moderation packs, custom term lists, category-specific actions and thresholds. Highlight matches and export content-free diagnostics.
- Document public Flutter APIs and enforce at least 90% Dart API documentation coverage in CI.

### Opt-in previews and experimental features

- Select `moderation.profanityLiteEn@v2` for a built-in INT8 classifier, repeated-letter and mask handling, and fewer alerts on quoted examples. The v1 model remains pinned. Both keep English v2 keyword checks, request review on additional matches and reject streams.
- Preview `contact.phone@v2` and `contact.all@v3` for English call cues, standalone formats and spaced extensions. Existing pinned selections keep their behavior.
- Preview Hindi, Hinglish and Spanish moderation lists. Review false positives for your users and language.
- Add experimental local model callbacks for contextual profanity and prompt injection. Apps supply their own semantic model. The optional quantized CPU classifier accepts calibrated heads. The compact adapter trainer targets prompt injection only.

### Migration

- Rebuild both sides of the Flutter bridge and keep all native binaries aligned.
- Review exhaustive category switches for profanity, threats, self-harm disclosure and self-harm encouragement. Rust callers must handle `EscalationTrigger::CompactCascade` and clone owned triggers.
- Use a deterministic plan for streams. A document-level semantic policy requires a separate full snapshot.

## 0.1.0-beta.3

- docs: add ADR-001 streaming holdback and ADR-002 local LLM escalation specs (f682463)
- Bound iOS privacy probe waits and report the failing stage (e6716c7)
- Update Serde, serde_core and serde_derive to 1.0.230 (21b7db8)
- Add pinned policy packs, managed text sessions and guarded Flutter forms (a8a71d7)
- Clarify qualification attempt checks and the bootstrap stop (efeb2c2)
- docs: clarify SDK adoption and local development (bee7b8d)
- Separate Swift consumer compilation from runtime verification (eebee47)
- Initialize Flutter before reading machine version metadata (52b34e0)
- Isolate published Rust consumers from the producer workspace (d682fd4)
- Recover beta.2 Flutter bootstrap verification with explicit evidence (1219020)

## 0.1.0-beta.2

- Stage Flutter publication outside ignored Git checkout paths (31e2d81)
- Keep CD validation independent of the candidate version (1007e09)
- Resolve draft releases explicitly and reject conflicting publication state (3210b49)
- Anchor published packages to immutable qualified tag metadata (2d63cd3)
- Harden synchronized versioning and hosted publication evidence (a2cb346)
- Pin candidate CI verification and patch serde_json security advisories (c691869)
- Add hosted SDK release and publication workflows (4492bc3)
- Prevent Android qualification app kills during emulator cold start (ea6d2dd)

## 0.1.0-beta.1

* Shared Rust engine with generated Swift/Kotlin bindings.
* Typed immutable-snapshot, policy, cancellable evaluation and coverage APIs.
* Complete-only redaction artifacts and explicit lifetime cleanup.
* Initial iOS 15+ and Android arm64-v8a/x86_64 support; physical qualification pending.
