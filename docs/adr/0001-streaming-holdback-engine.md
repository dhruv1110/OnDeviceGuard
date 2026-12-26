# ADR-001: Sound Dynamic Prefix-Automaton Streaming Holdback Engine (`GuardrailStreamSession`)

- **Status:** Streaming implemented. Comparative verification continues.
- **Date:** 2026-12-13
- **Target Release:** `0.2.0`
- **Owning Boundary:** `crates/engine` (incremental normalization, prefix-automaton holdback, latch state machine, decisions, zeroization); `crates/bindings` + native/Flutter adapters (transport, micro-batching, and idiomatic stream wrappers only)

---

## 1. Context and Problem Statement

Mobile applications increasingly stream text token-by-token from on-device LLMs
(Apple Foundation Models, Android ML Kit GenAI / Gemini Nano, LiteRT-LM, `llama.cpp`)
or cloud AI APIs directly into chat bubbles, editors, or persistence layers.

Existing single-shot evaluation (`TextSnapshot` + `start_text` / `start_plan`) requires
the complete text before returning a decision. Naive streaming approaches fail in four
distinct ways:

1. **Per-token scanning leaks split matches:** BPE/SentencePiece tokenizers routinely
   split payment cards, SSNs, IBANs, API keys, JWTs, and PEM blocks across multiple
   tokens—emitting raw secrets before any single token looks suspicious.
2. **Fixed raw-byte sliding windows are both unsound and slow:**
   - *Unsound:* `InputView::Identifier` strips invisible/bidi characters
     (`U+200B..U+200F`, `U+202A..U+202E`, `U+2066..U+2069`, `U+FEFF` in
     `crates/engine/src/normalize.rs`) and NFKC-folds 4-byte Mathematical Bold digits
     to 1 ASCII byte. Padding a card with zero-width spaces or 4-byte NFKC digits
     defeats any fixed raw-byte window. Furthermore, 10 built-in/official pack
     detectors contain unbounded whitespace or segment quantifiers (`\s*`, `[ \t]*`,
     `jwt@v1`, `databasePassword@v1`, `authorization@v1`, `labeledSecret@v1`).
   - *Slow:* Unconditionally holding `max_r H(r)` (256–1,060+ bytes ≈ 65–250 tokens)
     on clean prose introduces 3–8+ seconds of blank Time-To-First-Token (TTFT) on
     mobile LLMs, degenerating into full-response buffering on short answers.
3. **Rescanning large latches on every token causes $O(N^2)$ CPU DoS:** Re-running
   full normalization and `packs::scan` over a held 64 KiB PEM block on every 4-byte
   token scans ~512 MB on a mobile CPU.
4. **Calling single-shot `packs::scan` directly breaks valid streams and tail boundaries:**
   Partial PEM headers immediately raise `UnterminatedPrivateKey`, open quoted
   assignments raise `InvalidCandidate`, and tentative tail matches can be falsified
   by later bytes (e.g., 16-digit prefix of a 20-digit non-card, partial allowlist
   string, or `"change"` + `"me"` placeholder).

This ADR specifies a **dynamic prefix-automaton, normalization-aware streaming engine**
(`GuardrailStreamSession`) in `crates/engine` that preserves zero split-boundary
leakage while maintaining near-zero steady-state TTFT overhead on clean prose.

---

## 2. Non-Negotiable Invariants & Formal Trust Models

### 2.1 Core Safety Invariants
1. **Rust Owns All Streaming State & Decisions:**
   Holdback calculation, incremental normalization, latch state, grapheme alignment,
   decision precedence (`block > needsReview > redact > warn > allow`), and redaction
   live strictly in `crates/engine`. Swift, Kotlin, and Dart adapters never duplicate
   buffering or policy logic.
2. **Grapheme & Encoding Safety:**
   Every emitted prefix boundary MUST fall on an extended grapheme cluster boundary
   (valid UTF-8 scalar and UTF-16 code-unit boundary, preserving Regional Indicator
   pair parity across trims). `push_utf8(&[u8])` buffers 1–3 incomplete trailing UTF-8
   bytes split across BPE tokens and rejects leftover incomplete bytes on `finish()`
   with `Error::InvalidEncoding`. Malformed UTF-8 or unpaired UTF-16 fails closed
   immediately.
3. **Finalized-Match Rule (Single-Shot Equivalence):**
   No rule action (`HoldOnMatch`, `Block`, `NeedsReview`, or `RedactInStream`) fires
   on a tentative finding touching the unfinalized tail until the safe emit frontier
   advances strictly past `finding.end_utf8 + boundary_margin` (and all latches
   covering it close) OR `finish()` runs. Until finalized, the engine only clamps the
   emit cut backward to `<= finding.start_utf8`.
4. **Bounded Memory, Deadlines & Explicit Lifetime:**
   Sessions enforce explicit per-push deadlines, total session bytes, holdback caps,
   invisible-run caps, and concurrent-session quotas charged against `Shared::quota`,
   with `Zeroizing<String>` scrubbing on close/release/drop and engine `close().await`
   draining every active stream.
5. **Content-Free Diagnostics:**
   Errors, coverage reasons, and diagnostics never include chunk text, held tails,
   matches, or caller labels.

### 2.2 Explicit Streaming Trust Models (Reconciled With `COVERAGE.md`)

Because single-shot `docs/COVERAGE.md` mandates that incomplete or blocked evaluations
never expose redacted text, streaming defines **two explicitly distinct trust models**
(to be documented in `docs/COVERAGE.md` alongside implementation):

- **Model A — `StreamEmitMode::RedactInStream` (Optimistic Prefix-Finalized Redaction — recommended default for AI chat):**
  - *Theorem (Zero Unredacted Secret Emission):* For every stream-eligible plan and
    arbitrary chunk partition $S = c_1 \parallel \dots \parallel c_k$, no byte
    belonging to any span matched by single-shot `evaluate(S)` is ever emitted
    unredacted.
  - Confirmed `Redact` spans strictly before the safe emit frontier are replaced inline
    with `[REDACTED_<LABEL>]` so live chat continues smoothly.
  - Any finalized `Block`, `NeedsReview`, or required-rule unavailability immediately
    latches `HeldTerminal`, zeroizes the unreleased buffer, cancels the upstream LLM
    stream in managed wrappers, and emits `GuardStreamEvent::Held { report, hadPartialOutput }`.
  - *Explicit trade-off:* Already-emitted prefix text cannot be un-sent if a later
    chunk fails or blocks; callers displaying partial output MUST handle
    `hadPartialOutput == true` (e.g., tombstone/replace the bubble).
- **Model B — `StreamEmitMode::HoldOnMatch` (Strict Atomic Policy Release):**
  - Emits clean prefix text only while no confirmed match has occurred; the first
    finalized `Redact`, `NeedsReview`, or `Block` match latches `HeldTerminal`
    immediately without emitting any redacted artifact. Required for high-assurance
    sinks that forbid partial redaction before whole-document completion.

---

## 3. Sound Dynamic Holdback & Incremental Scanning Design

### 3.1 Three Exhaustive Detector Classes

Every rule $r$ in an `ExecutionPlan` is statically classified at plan-compilation time
(zero hand-maintained byte tables that can drift from `catalog.json`):

1. **Class 1 — Finite-Width Rules (Auto-Derived):**
   - For `InputView::Original` finite patterns (`Pattern`, `Credential` with finite
     length, e.g. `githubPat@v1`, `pypiToken@v1` = 533B): exact upper bound is derived
     automatically via `regex_syntax::hir::Properties::maximum_len() + boundary_margin`
     (using the already-locked `regex-syntax` crate).
   - For `InputView::Identifier` fixed-structure rules (`Card` = 38, `Iban`/`IbanExtended`
     = 101, `IndiaPan` = 11, `IndiaAadhaar` = 15, `UkNino` = 14): horizons are measured
     strictly in **normalized UTF-8 bytes** (never raw original bytes).
2. **Class 2 — Prefix-Latched / Delimited Rules (Incremental $O(N)$):**
   Every built-in or official pack rule with unbounded whitespace, unbounded segments,
   or open delimiters belongs here:
   - `PrivateKey`: triggers on any trailing prefix of `-----BEGIN `; holds up to
     64 KiB body cap until matching `-----END ...-----` or `Final`.
   - `Assignment` (`labeledSecret@v1`): triggers on known assignment label token
     (`password`, `api_key`, etc.) across `[ \t]*`; holds until newline, closing quote,
     or 4,096B candidate cap.
   - Whitespace-prefixed & multi-segment rules: `usSsn@v1` (`SSN` / `SOCIAL`),
     `canadaSin@v1` (`SIN`), `usRoutingNumber@v1` (`ABA` / `ROUTING`),
     `cloudflareToken@v1`, `datadogKey@v1`, `authorization@v1` (`authorization:` /
     `bearer` / `basic` up to 1,060B+whitespace), `databasePassword@v1` (supported URI
     schemes `postgres://`..`redis://` until `@`/whitespace), `jwt@v1` (`eyJ` until
     non-base64url/dot delimiter), and `emailAddress@v1` (active local-part/domain token
     up to 262B + boundary check).
   - All latches are bounded by `StreamConfig::max_holdback_bytes` (default `8_192`B,
     or `72_768`B when `PrivateKey` is in the plan). Exceeding the latch cap fails
     closed with `CoverageState::LimitExceeded` (`"holdbackLimit"`).
3. **Class 3 — `CustomRegex`:**
   - At `start_stream`, inspect `hir.properties().maximum_len()` (already parsed by
     `compiler.rs`):
     - If `Some(n)` with `n <= 4_096`: auto-admitted as Class 1 with exact bound `n`.
     - Otherwise (unbounded or `> 4_096`): rejected with `Error::InvalidConfiguration`
       unless `StreamConfig::unbounded_custom_mode == BufferUntilFinish` (which
       explicitly buffers all output until `finish()` and surfaces that in stream
       metadata). No unverified caller-guessed `max_match_bytes`.

### 3.2 Dynamic Prefix-Automaton Safe-Emit Frontier (Near-Zero TTFT)

Instead of holding $\max_r H(r)$ unconditionally on clean prose:

1. **Incremental Normalization (`StreamingTextView`):**
   - Appends newly received complete extended graphemes to the normalized buffer and
     segment table (`original_start_utf8`, `original_end_utf8`, `norm_start`, `norm_end`).
   - Enforces `max_invisible_run_bytes` (default `256`B consecutive stripped
     invisible/bidi chars) and `max_grapheme_bytes` (default `256`B per single
     extended grapheme cluster). Pathological padding fails closed with
     `NormalizationLimit` before any window overflow can occur.
2. **Prefix-Automaton Tail Probe:**
   - Maintain a compact prefix recognizer across active rules in the plan (original
     view + normalized identifier view):
     - On plain prose with **no** live candidate prefix at the tail (no digit run, no
       `+`, no label keyword, no token prefix `ghp_`/`sk-`/`eyJ`/`-----BEGIN`, no URI
       scheme, no email local-part/at-sign, and no active Class 2 latch), the active
       tail holdback shrinks to just the **minimal boundary/token margin (~1–16 bytes)**
       plus 1 trailing extended grapheme (and RI-pair parity byte if ending in an odd
       Regional Indicator run).
     - The instant a candidate prefix appears at the tail, the safe emit frontier pins
       at the candidate's `original_start_utf8` (mapped back from `StreamingTextView`
       for identifier rules, defeating both invisible-char padding and 4-byte NFKC
       expansion).
     - As soon as subsequent characters refute the prefix (e.g., `"4111"` followed by
       `" apples"`), the frontier snaps immediately forward to the new tail margin.
3. **Amortized $O(N)$ Latched Scanning & `StreamScanMode`:**
   - Extend `packs::scan` with `StreamScanMode::{Streaming, Final}`:
     - While `Streaming`, an open `PrivateKey` or quoted `Assignment` returns a
       `PendingLatch` state instead of `Err(UnterminatedPrivateKey)` or
       `Err(InvalidCandidate)`.
     - While a `PrivateKey` or `Assignment` latch is open, `push()` incrementally scans
       only newly appended bytes for the closing footer/quote/newline/cap instead of
       re-scanning the full held buffer, running full validation once closed or on
       `Final`.
4. **Finalized-Match Evaluation & Trim:**
   - Compute `tentative_cut` from the prefix-automaton frontier, clamped backward to
     the earliest `original_start_utf8` of any open latch or unfinalized finding and to
     the nearest preceding extended grapheme boundary (preserving RI-pair parity).
   - Only findings whose `end_utf8 + boundary_margin <= tentative_cut` (or all findings
     on `finish()`) are finalized and acted upon.
   - After emitting `[0..emit_cut]`, trim the released prefix while preserving the
     1-grapheme left-boundary lookbehind needed for `\b`/preceding-char checks,
     deduplicating findings by `(rule_id, cumulative_start_utf8, cumulative_end_utf8)`
     and enforcing `Limits::max_findings` across the full stream.

---

## 4. Quotas, Deadlines, Concurrency & Cross-Language API

### 4.1 Bounded Resources & Non-Blocking Worker Lifecycle
- **`StreamConfig`:**
  - `emit_mode`: `RedactInStream` (default) | `HoldOnMatch`
  - `per_push_deadline_ms`: `u32` (1..=60,000; default `1_000`) — explicitly decoupled
    from total LLM generation duration (which routinely spans 10–60s).
  - `max_session_bytes`: `u32` (1..=`Limits::max_input_bytes`, default `262_144`;
    fits within `u32` offsets matching `Finding::start_utf8`).
  - `max_holdback_bytes`: `u32` (default `8_192`, or `72_768` if `PrivateKey` is in
    plan; capped at `max_retained_bytes`).
  - `max_invisible_run_bytes`: `u32` (default `256`).
  - `unbounded_custom_mode`: `Reject` (default) | `BufferUntilFinish`.
- **Engine Quotas (`Limits`):**
  - Add `max_stream_sessions: u32` (1..=32, default `8`).
  - Retained stream buffers are charged against `Shared::quota.bytes`.
  - Stream `push`/`finish` execute asynchronously via the engine's bounded work path
    (or an engine-tracked active-call gate) so `GuardEngine::close().await` cancels all
    live streams, awaits in-flight pushes, and zeroizes all buffers before returning.
  - Flips `Capabilities::streaming` from `false` → `true` once qualified.

### 4.2 Unified Typed API Across Rust, Swift, Kotlin & Flutter
- **Rust (`crates/engine`):**
  - `GuardEngine::start_stream(&self, plan: Arc<ExecutionPlan>, config: StreamConfig) -> Result<Arc<StreamSession>, Error>`
  - `StreamSession::push_text(&self, chunk: &str) -> Result<StreamStep, Error>`
  - `StreamSession::push_utf8(&self, bytes: &[u8]) -> Result<StreamStep, Error>`
  - `StreamSession::finish(&self) -> Result<StreamFinal, Error>`
  - `StreamSession::cancel(&self) -> CancelAck` / `release(&self)`
- **Unified `GuardStreamEvent` across Swift, Kotlin, and Dart:**
  - `Chunk(text)` — confirmed safe or inline-redacted text ready to render.
  - `Held(report, hadPartialOutput)` — terminal hold/block/incomplete; upstream LLM
    stream is automatically canceled by the managed wrapper.
  - `Completed(report)` — clean/redacted stream completion with full `Coverage`.
- **3-Line Direction B Middleware (Works With Any Local or Cloud LLM):**
  ```dart
  final events = guard.guardStream(
    prompt: userInput,
    promptMode: GuardPromptMode.redact, // or .block
    generate: (safePrompt) => myLlm.generateStream(safePrompt),
  );
  ```
  Equivalent helpers ship in `generated/StreamAccess.swift` (`AsyncThrowingStream<GuardStreamEvent, Error>`)
  and `native/android/shared/src/main/kotlin/StreamAccess.kt` (`Flow<GuardStreamEvent>`).
- **Flutter Pigeon Transport & Queue Isolation (`pigeons/guard.dart`):**
  - Pass stream chunks as UTF-8 `Uint8List` (not `List<int>` UTF-16 code units).
  - Micro-batch rapid LLM token bursts in Dart (coalescing over ~16–32 ms or flush on
    idle/done) so 80 tok/s becomes ~30 channel calls/sec with zero UI jank.
  - Run stream sessions outside `GuardService`'s form-check serial `_pump()` queue so
    an active 30-second LLM stream never starves `GuardForm` typing checks.

---

## 5. Rejected Alternatives

- **Static raw-byte $\max_r H(r)$ table:** Provably bypassed by zero-width/bidi padding,
  4-byte NFKC characters, and unbounded-whitespace detectors; causes 3–8s TTFT delay.
- **Per-token stateless scanning / fixed 32-char lookback:** Trivially leaks split
  secrets and identifiers across LLM token boundaries.
- **Unverified caller-declared `max_match_bytes` for `CustomRegex`:** Cannot be
  enforced soundly by Rust `regex`; replaced with static `hir.properties().maximum_len()`.
- **Returning raw `String` streams in Swift/Kotlin:** Hides `GuardReport`/`Coverage`
  and conflates policy holds with transport exceptions.

---

## 6. Verification, Bisimulation Proofs & `StreamLeakBench`

1. **Mechanized Bisimulation & Adversarial Fuzz Suite (`crates/engine/tests/`):**
   - Exhaustively partition every case in `fixtures/contract-v1.json` and
     `fixtures/contract-v2.json` across: 1-byte UTF-8 splits (`push_utf8`), 1-char,
     1-grapheme, real BPE tokenizers (Llama 3 / Gemma / Tiktoken), and adversarial
     inputs (50+ ZWSP padding, 4-byte Mathematical Bold digits, 200-space labeled
     SSNs, 4 KiB JWTs, 64 KiB PEM keys, Regional Indicator pairs, tentative tail
     allowlists & `\b` falsifiers).
   - Target gate: **0.00% Byte-Level Leakage Rate (BLR)** and **100% single-shot
     decision equivalence** across $\ge 100\text{k}$ randomized split partitions, plus
     `cargo-fuzz` targets.
2. **Clean-Room Streaming Ablation (`StreamLeakBench`):**
   - Publish reproducible synthetic benchmark comparing 5 strategies: *(i)* per-token
     scanning, *(ii)* fixed 32-char lookback, *(iii)* static $\max_r H(r)$ holdback,
     *(iv)* **dynamic prefix-automaton holdback**, and *(v)* full-response buffering.
   - Report: **BLR (%)**, **Equivalence (%)**, **TTFT Overhead (tokens & ms, p50/p95/p99)**,
     **Per-Token Latency ($\mu$s)**, **Peak Holdback RAM**, and **Worst-Case 64 KiB PEM
     / 10k-ZWSP DoS Latency**.
3. **Sanitizer & Multi-Language Qualification:**
   - ASan + TSan (`tools/sanitizers.py`) verifying zero races/leaks on concurrent
     streams, mid-latch `cancel()`, and `engine.close().await`.
   - Full Swift (`swift test`), Kotlin (`:jvm-test:test`), and Flutter mocked +
     simulator/emulator integration suites (including upstream LLM cancellation checks).
