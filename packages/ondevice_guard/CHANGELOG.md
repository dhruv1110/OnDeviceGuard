## 0.2.0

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

- Add offline English Lite v2 and benchmark its accuracy, latency and memory (#24) (91dc32d)
- Add opt-in English Lite profanity detection and prepare 0.2.0 (#23) (8c83cb2)
- Add privacy workflows, moderation packs, English phone v2 and local impact metrics (#22) (2a8649f)
- Guard whole-form submissions, improve stream handling and expand local AI evaluation (#21) (1b38ebe)
- Add opt-in compact prompt injection classification and regression benchmarks (#20) (cfd4aef)
- docs(site): redesign website for first-time clarity with profanity, wordlist, streaming & local LLM demos (#19) (19390a0)
- feat(tier0): Aho-Corasick sensitive-word & prompt-injection lexicon engine + diagnostics bundle export (#18) (84f4cbc)
- feat(test-apps): add Flutter, iOS, and Android manual test apps (#17) (a5a4a40)
- feat(sdk): expose streaming holdback and local LLM escalation across UniFFI, Pigeon, Swift, Kotlin, and Flutter (#16) (5f0ee3b)
- feat(engine): add fail-closed two-phase local LLM semantic escalation (#14) (3c7cc10)
- ci: migrate Apple jobs from macos-15 to macos-26 (98e7b64)
- ci: fetch pinned Maven POMs via GCS mirror first in compliance.py (7eb1f27)
- ci: add Gradle init.d mirror for included Flutter builds (38ba8a4)
- fix(ci,android): add Google Maven Central mirror and bound Gradle retries (5b57917)
- fix(cd): copy example/pubspec.lock for --enforce-lockfile pub validation (28e6dcb)
- fix(apple): read raw NSString UTF-16 units to reject unpaired surrogates (cc5b87d)
- fix(ci,apple): hand off guard-runtime.json and disambiguate Swift Limits.init (c075dad)
- fix(android): pass queueWaitMicros in OwnedEvaluationTest (fd15a0b)
- fix(ci): format tools, handle TSan streaming deadline and Maven 429 retries (04490bd)
- ci: simplify and harden one-click parallel CI/CD pipeline (b890e6f)
- Fix Flutter analyzer findings and dart format in ondevice_guard (70d3d80)
- Simplify GuardScope.forTesting and _isConfirmableWarn formatting (7923f53)
- Extract _buildField method and default message constants for dart format (c0e8129)
- Match Dart 3.12 tall-style formatting in forms.dart (0b80c7c)
- Fix diagnostics race in contract test and forms.dart formatting (0249d67)
- style(flutter): fix remaining dart format checks in forms.dart (dfea88b)
- style: fix ruff and dart format checks for CI (f796965)
- feat(sdk): improve DX, end-user UX, observability, testability, and @v1 pack IDs (f3c1651)
- feat(site): add zero-dependency syntax highlighting across all code blocks (b2d715b)
- fix(ci): pin verified commit SHA for actions/configure-pages v5 (5d135f4)
- feat(site): add AI-first SEO GitHub Pages website and deployment workflow (5371e62)
- feat(engine): add dynamic prefix-automaton streaming holdback session (b9c9087)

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
