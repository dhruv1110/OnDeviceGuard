# ADR-002: Fail-Closed `LocalLlmEscalator` Contract, Thin Harness Recipes & Conformal Cascade Path

- **Status:** Phase 1 implemented. Experimental CPU cascade and local evaluation available. Mobile delegate qualification remains open.
- **Date:** 2026-12-13
- **Target Release:** `0.2.0` (Rust two-phase escalation contract + zero-dep `GuardEscalator` callback in core packages + harness recipes + `llama.cpp` reference harness); `0.3.0` (Tier-1 compact classifier + Per-Delegate Split Conformal Risk Control + `GuardBench-Mobile` on cloud real silicon — integrated in the 6-month plan)
- **Owning Boundary:** `crates/engine` (policy, pre-redaction, pull-time privacy gate, non-blocking deadline sweeper, strict verdict validation, coverage/precedence); host callbacks / recipes (local LLM invocation only)

---

## 1. Context and Problem Statement

OnDeviceGuard's deterministic Rust core (`Tier 0` + v2 pinned policy packs) detects
structured PII, financial identifiers, and service credentials in `<2 ms` with zero
downloads, and [ADR-001](0001-streaming-holdback-engine.md) extends it to streaming LLM
outputs. However, deterministic rules cannot detect **semantic** harms such as prompt
injection, subtle harassment, or self-harm ideation.

Mobile hosts increasingly have access to local LLM harnesses:
- **Apple Foundation Models** (iOS 26+ / macOS 26+, OS-bundled, `@Generable` output).
- **Android ML Kit GenAI / AICore (Gemini Nano)** (OS-managed on supported Android
  devices).
- **LiteRT-LM** and **`llama.cpp`** (open-weight GGUF / LiteRT runtimes for guard
  checkpoints such as ShieldGemma 2, Llama Guard 3 1B, or `LiquidAI/d1-omni-600M`).

Three hard constraints shape how OnDeviceGuard integrates these harnesses:
1. **Zero LLM Runtime Bloat in Core (PRD NG-2):** Core SDKs (`crates/engine`,
   `OnDeviceGuard`, `io.github.dhruv1110:ondevice-guard`, `packages/ondevice_guard`)
   must stay `<2 MB` with zero LLM/C++/GPU runtime dependencies or model weights.
2. **CD & Platform Realism:** Maintaining 5 separate vendor-SDK adapter packages in
   `0.2.0` would fracture this repository's strict 4-channel CD pipeline
   (`docs/RELEASING.md`) on SDKs that cannot even execute on hosted CI simulators
   (Xcode 26 Apple FM, Android AICore).
3. **OS-Model & Security Realities:** Apple FM and Gemini Nano run mandatory OS safety
   filters that can refuse toxic classification inputs, neither exposes raw token
   logprobs, and constrained JSON/GBNF decoding enforces **syntax only—never semantic
   immunity to prompt injection**.

This ADR specifies a **hardened, fail-closed two-phase Rust escalation contract**
exposed via a 3-line zero-dependency `GuardEscalator` callback across all 4 core SDKs,
copy-pasteable harness recipes, and a concrete bridge to **Cross-Delegate Split
Conformal Risk Control (CD-CRC)** and real-silicon **`GuardBench-Mobile`** evaluation.

---

## 2. Non-Negotiable Security & Privacy Invariants

1. **Zero LLM Runtime Dependencies in Core:**
   Core packages ship only the small `GuardEscalator` protocol/callback and Rust
   validation state machine—0 KB of `llama.cpp`, LiteRT-LM, ML Kit GenAI, or
   `FoundationModels` dependencies.
2. **Pull-Time Privacy Gate (No TOCTOU Exfiltration):**
   Adapters declare `AdapterProfile::{StrictLocal, ManagedServices}` **when pulling**
   the escalation (`await_escalation(adapter_profile)`). If a policy requires
   `StrictLocal` and the adapter declares `ManagedServices`, Rust **never constructs or
   releases `input_text`**—immediately resolving the rule as `CoverageState::Failed`
   (`"adapterPolicyMismatch"`).
   *(Honest trust boundary for `SECURITY.md`: `AdapterProfile` is an
   accidental-misconfiguration guardrail, not cryptographic network isolation against a
   malicious host or adapter.)*
3. **Zero Silent Truncation (Fail-Closed Semantic Context Cap):**
   If `pre_redacted.len() > max_semantic_input_bytes` (configurable, default `8_192`B,
   max `32_768`B), Rust MUST NOT truncate and return `Complete / Allow`. It immediately
   resolves the semantic rule as `CoverageState::LimitExceeded` (`"semanticInputLimit"`)
   and applies `on_unavailable` (`NeedsReview` or `Block` for required rules).
4. **Leak-Free `pre_redact_tier0` (Default `true`):**
   - When constructing `EscalationRequest.input_text`, Rust redacts **ALL** Tier-0
     findings regardless of rule action (including `Action::Warn`, not only
     `Action::Redact`) so no matched secret/PII leaks into the local LLM's prompt or
     KV cache.
   - If `pre_redact_tier0 == true` and **any** required Tier-0 rule did not complete
     (`Status != Complete`, e.g., `UnterminatedPrivateKey`, `InvalidCandidate`,
     `NormalizationLimit`, `FindingLimit`), Rust **skips semantic escalation**
     (`CoverageState::Skipped`, `"tier0Incomplete"`) so unredacted raw keys or overlong
     credentials are never handed to the LLM.
5. **Rust-Owned Deadlines, Bounded Concurrency & Snapshot Release:**
   - Immediately after Phase 1, Rust drops `JobData.text` (releasing the `max_snapshots`
     slot so slow/hung LLM calls cannot starve `capture_text()`), retaining only any
     precomputed Tier-0 `Action::Redact` copy internally in `Zeroizing<String>` (gated
     strictly behind terminal `Complete && Redact` and zeroized on cancel/close/upgrade).
   - `Limits::max_pending_escalations` (1..=8, default `2`) bounds concurrent in-flight
     escalations (`Error::Busy` when full).
   - Escalation timeouts (`rule.timeout_ms`, 100..=15,000 ms, default `3_000` ms,
     separate from Tier-0 `Limits::deadline_ms`) are enforced **inside Rust** using
     `rx.recv_timeout(next_deadline)` on the **existing single worker thread** (zero new
     threads, zero async runtime dependencies). A hung or dropped host adapter can never
     hang `report().await` or leak engine quotas.
6. **Mandatory Tier-0 Non-Weakening & Content-Free Diagnostics:**
   Semantic verdicts can only escalate decisions (`block > needsReview > redact > warn > allow`),
   never weaken Tier-0 or mandatory packs. Raw prompts, raw LLM completions, and
   provider exception strings are excluded from `GuardError`, `Coverage.reason`, and
   `Diagnostics`.

---

## 3. Hardened Two-Phase Escalation Protocol

### 3.1 Policy & Schema Integration (`schemaVersion: 3`)
- Extend the compiled plan schema (`schemaVersion: 3`, keeping v1 and v2 plans fully
  backward-compatible) with an optional `semanticEscalation` block (**at most 1**
  semantic escalation rule per `ExecutionPlan` in `0.2.0` to eliminate conflicting
  `pre_redact_tier0` / `privacy_profile` / `timeout_ms` combinations):
  - `id`: caller rule ID (1..=128 bytes)
  - `categories`: nonempty closed set from `{promptInjection, harassment, hateSpeech, selfHarm, sexualExplicit, clinicalContext, profanity}`
  - `required: bool`
  - `onMatch`: `warn` | `needsReview` | `block` (update `crates/engine/src/packs/compiler.rs`
    to permit `Action::NeedsReview` for semantic rules while keeping deterministic rules
    unchanged)
  - `onUnavailable`: `needsReview` | `block` (when `required == true`; `recordWarning`
    permitted only when `required == false`)
  - `onSafetyRefusal`: `needsReview` (default) | `block` | `useOnUnavailable` — explicit
    handling when an OS harness (Apple FM / Gemini Nano) triggers its own vendor safety
    refusal on toxic/injection input
  - `threshold: f64` (finite, strictly in `(0.0, 1.0)`, applied to `Scored` verdicts)
  - `trigger`: `AlwaysAfterDeterministic` (`0.2.0`) | `OnAmbiguityCorridor { alpha, low, high }` (`0.3.0`)
  - `preRedactTier0: bool` (default `true`)
  - `maxInputBytes: u32` (default `8_192`, max `32_768`)
  - `timeoutMs: u32` (default `3_000`, range `100..=15_000`)
  - `privacyProfile`: `strictLocal` (default) | `managedServices`
- `GuardCapabilities::models` flips to `true` when escalation support is enabled;
  `EvaluationResult` reports `escalationMicros` separately from deterministic worker
  `elapsedMicros` (preserving `Diagnostics.total_execution_micros` meaning).

### 3.2 Explicit Pull / Submit / Cancel / Shutdown API
1. **Phase 1 (Worker Thread — Deterministic `<2 ms`):**
   - Runs Tier 0 rules as today.
   - If Tier 0 already produced `Action::Block`, or if `preRedactTier0 == true` and any
     required Tier-0 rule is incomplete, skips escalation (`CoverageState::Skipped`) and
     publishes the terminal result immediately.
   - If `pre_redacted.len() > maxInputBytes`, resolves the semantic rule immediately as
     `CoverageState::LimitExceeded` (`"semanticInputLimit"`) and publishes terminal result.
   - Otherwise, transitions the job to `AwaitingEscalation`, drops `JobData.text`,
     records `escalation_deadline = Instant::now() + timeout_ms`, wakes any pull waiter,
     and frees the worker thread immediately.
2. **Pull (`handle.await_escalation(adapter_profile)`):**
   - Async future returning `Result<Option<EscalationRequest>, Error>`:
     - `Ok(None)` if Phase 1 already reached a terminal state (caller proceeds directly
       to `handle.report().await`—zero deadlock risk).
     - `Ok(Some(EscalationRequest))` once (single-consumer pull) when `AwaitingEscalation`
       and `adapter_profile` satisfies `policy.privacyProfile`. Contains `evaluation_id`,
       `snapshot_id`, 128-bit random `request_nonce`, `input_text` (pre-redacted if
       configured), `requested_categories`, `deadline_remaining_ms`, and an
       `is_canceled()` probe handle.
     - If `adapter_profile` violates `StrictLocal`, immediately resolves the rule to
       `CoverageState::Failed` (`"adapterPolicyMismatch"`) without releasing
       `input_text` and returns `Ok(None)`.
3. **Submit / Fail (`submit_escalation_verdict` / `fail_escalation`):**
   - Both return `Result<SubmitAck, Error>` (`SubmitAck::{Accepted, AlreadyTerminal}`)
     so races against `cancel()`, timeout, `release()`, or duplicate submits are explicit
     and deterministic.
   - Strictly preserve the reentrant-`Waker` lock-ordering invariant
     (`crates/engine/src/engine.rs:168-170`): drop all mutex guards before `wake_waiters`.
   - `fail_escalation(nonce, AdapterFailureReason)` accepts only the closed, content-free
     enum:
     `AdapterUnavailable`, `AdapterSafetyRefusal`, `AdapterTimeout`, `AdapterCanceled`,
     `AdapterBusy`, `AdapterMemoryLimit`, `AdapterPolicyMismatch`, `AdapterError`.
   - `GuardEngine::close().await` cancels all pending escalations immediately, revokes
     future submissions (`AlreadyTerminal`/`Closed`), zeroizes retained artifacts, and
     awaits Rust worker exit (honestly documenting that hung foreign OS/C++ tasks cannot
     be preemptively killed by Rust).

### 3.3 Verdict Schema & Prompt-Injection Defense
- **Tagged Verdict Union (Eliminates Fake Floats & Label Contradictions):**
  Verdict payloads are capped at **8 KiB**, deserialized with `#[serde(deny_unknown_fields)]`,
  must match `(evaluation_id, snapshot_id, request_nonce)`, must cover every requested
  category **exactly once** (no duplicates, no unknown categories), and each category
  uses a mutually exclusive tagged enum:
  - `Discrete { category, flagged: bool }` — for OS/binary harnesses without calibrated
    logprobs (Apple FM `@Generable`, Android ML Kit GenAI).
  - `Scored { category, score: f64 }` — strictly validated `score.is_finite() && (0.0..=1.0).contains(&score)`, flagged when `score >= rule.threshold` (for calibrated
    Tier-1 encoders or logprob-capable `llama.cpp` harnesses).
- **Document-Level Findings & Wire Tokens:**
  - Semantic findings carry optional span (`span: Option<TextSpan>`, `None` for
    document-level findings, never passed to `redact_text`) and `camelCase` tokens
    (`"semanticEscalation"`, `"invalidEscalationVerdict"`, `"adapterPolicyMismatch"`,
    `"adapterSafetyRefusal"`, `"semanticInputLimit"`, `"tier0Incomplete"`,
    `"escalationTimeout"`).
- **Honest Prompt-Injection Threat Model:**
  - Constrained decoding (`@Generable` / GBNF) enforces **syntactic validity only**,
    not immunity to semantic prompt injection.
  - Recipes and the reference harness wrap untrusted `input_text` inside per-request
    random-nonce delimiters (`<UNTRUSTED_INPUT nonce="...">...</UNTRUSTED_INPUT>`) with
    strict system/user role separation, and `SECURITY.md` explicitly states that
    adaptive prompt injection against small local models remains a residual risk tested
    in `GuardBench-Mobile`.

---

## 4. Ergonomic `0.2.0` Delivery: Core Callback + Recipes (Zero New Packages)

To preserve this repository's 4-channel CD quality bar and deliver a 3-line developer
experience in `0.2.0`:

1. **Zero-Dependency `GuardEscalator` Built Into Existing Core Packages:**
   - `crates/engine`, `OnDeviceGuard` (SwiftPM), `io.github.dhruv1110:ondevice-guard`
     (Maven), and `packages/ondevice_guard` (pub.dev) ship the thin `GuardEscalator`
     callback interface, built-in `GuardService` / `TextSession` orchestrator (driving
     pull → timeout/cancel race → submit automatically), and a
     **`GuardEscalator.fallback([primary, secondary])`** combinator so apps can degrade
     gracefully across device tiers (e.g., Apple FM on iOS 26+ → local GGUF or
     deterministic-only on iOS 15–25).
   - `GuardForm` disallows `semanticEscalation` rules on `GuardTrigger.live` by default
     (submit / explicit check only unless explicitly opted in), preventing 3-second LLM
     invocations on every 400 ms keystroke pause.
   - Example 3-line integration (Swift / Dart / Kotlin equivalent):
     ```swift
     let session = try engine.textSession(document: policy, escalator: .strictLocal { req in
         try await myLocalHarness.classify(req)
     })
     ```
2. **Copy-Pasteable Harness Recipes (`docs/recipes/`) Instead of 5 New Packages:**
   - `docs/recipes/apple-foundation-models.md`: ~40-line Swift `@Generable` recipe with
     `SystemLanguageModel.default.availability` check and `guardrailViolation` →
     `AdapterSafetyRefusal` mapping.
   - `docs/recipes/android-mlkit-genai.md`: Kotlin ML Kit GenAI / AICore recipe
     declared as `AdapterProfile.ManagedServices` with `FeatureStatus` checks.
   - `docs/recipes/litert-lm.md` & `docs/recipes/llamacpp-gbnf.md`: Cross-platform
     recipes with checked GBNF grammar + raw logprob extraction (supporting ShieldGemma
     2, Llama Guard 3 1B, `LiquidAI/d1-omni-600M`) and RAM-tier guard (`<=650 MB` on
     `>=8 GB` devices).
3. **One Reproducible Open-Weight Reference Harness (`tools/bench/`):**
   - Maintained strictly for reproducible `GuardBench-Mobile` evaluation (`llama.cpp`
     with GBNF + raw token logprobs) — never bundled into SDK distributions.

---

## 5. Integrated 6-Month Path: Tier-1 + Cross-Delegate Conformal Risk Control (CD-CRC)

Rather than leaving selective escalation as an open-ended future note, `0.3.0` plugs
directly into this exact two-phase contract within the 6-month roadmap:

1. **Tier-1 Compact Quantized Classifier:** Runs a compact encoder (e.g., MiniLM /
   DeBERTa-v3-xsmall / ModernBERT-tiny, INT8/FP16) exposing **real logits** per
   hardware delegate (CPU XNNPACK, Apple CoreML/ANE, Qualcomm Hexagon/Adreno GPU).
2. **Per-Delegate Calibration + Split Conformal Risk Control (CD-CRC):**
   - Computes per-delegate calibrated nonconformity scores and conformal prediction
     sets $\mathcal{C}_\alpha(x) \subseteq \{\text{safe}, \text{unsafe}\}$ providing
     finite-sample upper bounds on severe-harm false-negative rate ($\mathbb{E}[\text{FNR}] \le \alpha$)
     despite hardware quantization drift.
   - Singleton sets complete locally in `<60 ms` with zero Tier-3 invocation; **only**
     ambiguous sets $\mathcal{C}_\alpha(x) = \{\text{safe}, \text{unsafe}\}$ trigger
     `AwaitingEscalation` → `LocalLlmEscalator`.

---

## 6. Rejected Alternatives

- **Checking `StrictLocal` only in Phase 2 (`submit_escalation_verdict`):** TOCTOU
  privacy bug—leaks `input_text` to a `ManagedServices` adapter before rejection.
- **Silent 8 KiB truncation of 256 KiB inputs:** Trivial padding-bypass returning
  `Complete / Allow` on unseen tail content.
- **Shipping 5 separate adapter packages in `0.2.0`:** Unsustainable CD/CI maintenance
  on vendor SDKs that cannot run on hosted simulators; replaced by zero-dep core
  callbacks + recipes + 1 reproducible benchmark harness.
- **Requiring self-reported JSON floats from Apple FM / Gemini Nano:** Produces
  uncalibrated hallucinated floats; replaced by a mutually exclusive `Discrete | Scored`
  verdict union.
- **Foreign-adapter-only timeout enforcement:** Allows hung adapters to exhaust
  `max_snapshots = 8` and hang `report().await` forever; replaced by Rust worker
  `recv_timeout` sweeping + immediate Phase-1 snapshot release.

---

## 7. Verification & Real-Silicon Benchmark Plan (`GuardBench-Mobile`)

1. **Rust Core Contract & Security Tests (`crates/engine/tests/`):**
   - Deterministic mock escalator covering: clean allow, `Discrete` and `Scored`
     verdicts, `StrictLocal` pull-time rejection proving `input_text` is never built or
     released, oversized input failing closed (`semanticInputLimit`), `pre_redact_tier0`
     scrubbing `Action::Warn` findings, Tier-0 incomplete (`UnterminatedPrivateKey` /
     `InvalidCandidate`) skipping escalation (`tier0Incomplete`), hung-adapter Rust
     worker timeout (`escalationTimeout`) + verifying `max_snapshots` is freed after
     Phase 1, `cancel()` / `close()` / duplicate-submit `SubmitAck` races, reentrant
     `Waker` stress tests, `AdapterSafetyRefusal` routing, malformed/NaN/duplicate/
     oversized (>8 KiB) verdict rejection, and mandatory Tier-0 non-weakening.
2. **Hosted Simulator / Emulator Qualification (`0.2.0`):**
   - Swift, Kotlin, and Flutter integration suites using deterministic fake escalators
     confirming zero binary bloat, content-free error mapping, and `close()` draining
     across all 5 hosted CI lanes (`core`, `flutter-source`, `native`,
     `core-sanitizers`, `android-runtime`).
3. **Clean-Room Empirical Benchmark & Cloud Real-Silicon Receipts (`GuardBench-Mobile`, `0.3.0`):**
   - Explicitly **never** claimed from simulators.
   - **Evaluation suites:** `WildGuardTest`, `ToxicChat`, `BIPIA` / `TensorTrust`,
     `XSTest` (benign over-refusal), plus an **adaptive white-box JSON-injection suite**
     specifically attempting to coerce `flagged: false` / `score: 0.0`.
   - **Required ablations:**
     - `pre_redact_tier0: true` vs `false` (F1 delta & leaked-PII-to-KV-cache rate).
     - OS safety-refusal interference rate (Apple FM / Gemini Nano vs open-weight guard
       models via `llama.cpp`).
     - Per-delegate quantization drift (x86 FP32 vs ARM CPU INT8 vs Qualcomm Hexagon NPU
       vs Apple ANE FP16) before and after **CD-CRC** at $\alpha \in \{0.01, 0.05, 0.10\}$
       (FNR vs escalation rate vs p50/p95 latency & RAM).
   - **Cloud real-device matrix (zero physical phone purchases required):**
     - Android real silicon: **Qualcomm AI Hub** (physical Snapdragon NPU/GPU/CPU
       delegates) + **Firebase Test Lab / AWS Device Farm**.
     - Apple real silicon: **AWS Device Farm** (physical iPhones across 6 GB / 8 GB RAM
       tiers) + macOS Apple Silicon (explicitly labeled desktop M-series).
   - Commit a public signed JSON hardware-receipt schema + Zenodo DOI targeting **JOSS**
     and a peer-reviewed security/mobile-ML workshop submission.
