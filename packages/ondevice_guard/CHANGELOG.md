## Unreleased

- Read engine-local impact counts and export a versioned JSON snapshot with no telemetry.
- Document public Flutter APIs and enforce 90% Dart documentation coverage in CI.

- Add opt-in phone v2 and contact v3 packs for English call cues, standalone formats and spaced extensions.

- Add eight pinned policies and a bounded workflow for JSON, local aliases and policy comparison.
- Add granular English moderation, an expanded English v2 pack and opt-in Hindi, Hinglish and Spanish starter lists.
- Add category-specific actions and thresholds. Update exhaustive category switches for threat, self-harm disclosure and self-harm encouragement.

- Add session-level multi-field submission and optional exact field checks.
- Bound service redactions alongside other checks and drain native reads during close.
- Add streaming holdback, inline redaction, upstream cancellation and local LLM callbacks.
- Add opt-in moderation packs, custom term lists, highlighting and diagnostics export.
- Support experimental quantized CPU classification with a caller-supplied calibrated model.
- Reject document-level semantic policies on incremental streams. Use a snapshot for a full document decision.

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
