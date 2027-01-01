//! Sound dynamic prefix-automaton streaming holdback engine (`StreamSession`).
//!
//! See `docs/adr/0001-streaming-holdback-engine.md` for formal trust models,
//! holdback invariants, and single-shot equivalence semantics.

use crate::detectors::{IBAN_LENGTHS, IBAN_START, PRIVATE, ScanFailure};
use crate::engine::{Shared, lock, random_id, redact_text};
use crate::normalize::{
    OriginalSpans, TextView, is_stripped_identifier_char, is_stripped_lexicon_char,
};
use crate::packs::{
    self, Algorithm, ExecutionPlan, InputView, ScanViews, StreamScanMode, ValidatedPolicy,
    trailing_prefix_len,
};
use crate::{
    Action, CancelAck, Coverage, CoverageState, Error, EvaluationResult, Finding, Status,
    Unavailable,
};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Instant;
use unicode_segmentation::UnicodeSegmentation;
use zeroize::Zeroizing;

/// Controls how confirmed matches affect streaming output emission.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamEmitMode {
    /// Optimistic prefix-finalized redaction (default for live LLM chat).
    /// Confirmed `Redact` spans before the safe frontier emit deterministic
    /// `[REDACTED_<LABEL>]` placeholders inline. Any finalized `Block`,
    /// `NeedsReview`, or required-rule unavailability latches a terminal hold
    /// immediately and reports `had_partial_output`.
    RedactInStream,
    /// Strict atomic policy release. Emits clean prefixes only while the
    /// accumulated decision remains `Allow` or `Warn`; the first finalized
    /// `Redact`, `NeedsReview`, or `Block` match latches a terminal hold
    /// without emitting any redacted copy.
    HoldOnMatch,
}

/// Controls streaming admission for `customRegex@v1` rules without a statically
/// finite `hir.properties().maximum_len() <= 4_096`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnboundedCustomMode {
    /// Reject unbounded custom regexes at `start_stream` with `Error::InvalidConfiguration`.
    Reject,
    /// Admit unbounded custom regexes by holding all output until `finish()`.
    BufferUntilFinish,
}

/// Configuration for a bounded [`StreamSession`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamConfig {
    /// Emission trust model (`RedactInStream` or `HoldOnMatch`).
    pub emit_mode: StreamEmitMode,
    /// Per-push cooperative scan deadline in milliseconds (1..=60,000; default 1,000).
    pub per_push_deadline_ms: u32,
    /// Maximum total UTF-8 bytes accepted across the stream (1..=`Limits::max_input_bytes`).
    pub max_session_bytes: u32,
    /// Maximum retained unemitted holdback bytes (256..=`Limits::max_retained_bytes`).
    pub max_holdback_bytes: u32,
    /// Maximum consecutive stripped invisible/bidi bytes in identifier view (1..=4,096; default 256).
    pub max_invisible_run_bytes: u32,
    /// Maximum UTF-8 bytes in a single extended grapheme cluster (4..=4,096; default 256).
    pub max_grapheme_bytes: u32,
    /// Admission behavior for custom regexes without a bounded match length.
    pub unbounded_custom_mode: UnboundedCustomMode,
}

impl Default for StreamConfig {
    fn default() -> Self {
        Self {
            emit_mode: StreamEmitMode::RedactInStream,
            per_push_deadline_ms: 1_000,
            max_session_bytes: 262_144,
            max_holdback_bytes: 8_192,
            max_invisible_run_bytes: 256,
            max_grapheme_bytes: 256,
            unbounded_custom_mode: UnboundedCustomMode::Reject,
        }
    }
}

impl StreamConfig {
    /// Returns defaults sized for `plan` (72,768B holdback when `privateKey@v1`
    /// is present, otherwise 8,192B).
    pub fn default_for_plan(plan: &ExecutionPlan) -> Self {
        let mut cfg = Self::default();
        if plan.has_private_key() {
            cfg.max_holdback_bytes = 72_768;
        }
        cfg
    }

    pub(crate) fn validate(&self, limits: &crate::Limits) -> Result<(), Error> {
        if self.per_push_deadline_ms == 0
            || self.per_push_deadline_ms > 60_000
            || self.max_session_bytes == 0
            || self.max_session_bytes > limits.max_input_bytes
            || self.max_holdback_bytes < 256
            || self.max_holdback_bytes > limits.max_retained_bytes
            || self.max_invisible_run_bytes == 0
            || self.max_invisible_run_bytes > 4_096
            || self.max_grapheme_bytes < 4
            || self.max_grapheme_bytes > 4_096
        {
            return Err(Error::InvalidConfiguration);
        }
        Ok(())
    }
}

/// Incremental outcome returned by [`StreamSession::push_text`] or [`StreamSession::push_utf8`].
#[derive(Debug, Clone)]
pub enum StreamStep {
    /// Zero or more confirmed safe (or inline-redacted) bytes ready to emit.
    Emit {
        /// Confirmed text prefix safe to emit downstream.
        text: String,
        /// Unemitted bytes currently held back inside the session window.
        withheld_utf8: u32,
        /// Cumulative original UTF-8 bytes accounted as emitted so far.
        emitted_utf8: u32,
        /// Cumulative finalized findings recorded so far.
        findings_count: u32,
    },
    /// Terminal hold latched due to `Block`, `NeedsReview`, `HoldOnMatch` match,
    /// cancellation, or required-rule unavailability. No further text will be emitted.
    Held {
        /// Terminal evaluation metadata and per-rule coverage ledger.
        report: EvaluationResult<String>,
        /// True if any earlier `Emit` step released nonempty prefix text.
        had_partial_output: bool,
    },
}

/// Terminal outcome returned by [`StreamSession::finish`].
#[derive(Debug, Clone)]
pub struct StreamFinal {
    /// Final flushed prefix/tail text (empty if held or already finished).
    pub emitted_text: String,
    /// Whether the session terminated in a held state.
    pub held: bool,
    /// True if any nonempty text was emitted prior to terminal hold (or completion).
    pub had_partial_output: bool,
    /// Complete terminal evaluation metadata across the full logical stream.
    pub report: EvaluationResult<String>,
}

const MAX_STREAM_SESSIONS: usize = 8;
const MAX_CUSTOM_STREAM_WIDTH: usize = 4_096;

#[derive(Clone)]
struct ActivePemLatch {
    header_start: usize,
    header_end: usize,
    footer: String,
    scanned_to: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SessionPhase {
    Open,
    HeldTerminal,
    Finished,
}

struct StreamState {
    phase: SessionPhase,
    buffer: Zeroizing<String>,
    pending_utf8: [u8; 4],
    pending_utf8_len: usize,
    /// Retained bytes accounted against `Shared::quota.bytes`.
    accounted_bytes: usize,
    /// Prefix of `buffer` retained solely as left-boundary lookbehind (already emitted).
    left_ctx_len: usize,
    /// Logical stream UTF-8 offset of `buffer[0]`.
    buf_base_utf8: u32,
    /// Logical stream UTF-16 offset of `buffer[0]`.
    buf_base_utf16: u32,
    /// Total original UTF-8 bytes received (excluding uncompleted `pending_utf8`).
    total_received_utf8: u32,
    /// Total original UTF-8 bytes released across `Emit` / `finish`.
    emitted_orig_utf8: u32,
    had_partial_output: bool,
    action: Action,
    status: Status,
    findings: Vec<Finding<String>>,
    seen_findings: HashSet<(String, u32, u32)>,
    rule_states: Vec<RuleAccum>,
    warnings: Vec<String>,
    elapsed_micros: u64,
    active_pem_latch: Option<ActivePemLatch>,
    terminal_report: Option<EvaluationResult<String>>,
}

#[derive(Clone)]
struct RuleAccum {
    state: CoverageState,
    reason: Option<String>,
}

impl StreamState {
    fn new(plan: &ExecutionPlan) -> Self {
        Self {
            phase: SessionPhase::Open,
            buffer: Zeroizing::new(String::new()),
            pending_utf8: [0; 4],
            pending_utf8_len: 0,
            accounted_bytes: 0,
            left_ctx_len: 0,
            buf_base_utf8: 0,
            buf_base_utf16: 0,
            total_received_utf8: 0,
            emitted_orig_utf8: 0,
            had_partial_output: false,
            action: Action::Allow,
            status: Status::Complete,
            findings: Vec::new(),
            seen_findings: HashSet::new(),
            rule_states: vec![
                RuleAccum {
                    state: CoverageState::Completed,
                    reason: None,
                };
                plan.rules.len()
            ],
            warnings: Vec::new(),
            elapsed_micros: 0,
            active_pem_latch: None,
            terminal_report: None,
        }
    }

    fn zeroize_buffers(&mut self, owner: Option<&Arc<Shared>>) {
        self.buffer.clear();
        self.pending_utf8 = [0; 4];
        self.pending_utf8_len = 0;
        self.left_ctx_len = 0;
        self.active_pem_latch = None;
        if let Some(shared) = owner
            && self.accounted_bytes > 0
        {
            let mut quota = lock(&shared.quota);
            quota.bytes = quota.bytes.saturating_sub(self.accounted_bytes);
            self.accounted_bytes = 0;
        }
    }

    fn update_quota(&mut self, shared: &Arc<Shared>) -> Result<(), Error> {
        let desired = self.buffer.len() + self.pending_utf8_len;
        let mut quota = lock(&shared.quota);
        if desired > self.accounted_bytes {
            let delta = desired - self.accounted_bytes;
            if quota.bytes + delta > shared.limits.max_retained_bytes as usize {
                return Err(Error::ResourceLimit);
            }
            quota.bytes += delta;
        } else {
            let delta = self.accounted_bytes - desired;
            quota.bytes = quota.bytes.saturating_sub(delta);
        }
        self.accounted_bytes = desired;
        Ok(())
    }

    fn build_report(&self, id: &str, plan: &ExecutionPlan) -> EvaluationResult<String> {
        let mut findings = self.findings.clone();
        findings.sort_by_key(|f| (f.start_utf8, f.end_utf8, f.rule_id.clone()));
        let coverage = plan
            .rules
            .iter()
            .zip(self.rule_states.iter())
            .map(|(compiled, acc)| Coverage {
                rule_id: compiled.rule.id.clone(),
                detector: compiled.rule.detector.clone(),
                required: compiled.rule.required,
                state: acc.state,
                processed_utf8_bytes: if acc.state == CoverageState::Completed {
                    self.total_received_utf8
                } else {
                    0
                },
                reason: acc.reason.clone(),
            })
            .collect();
        EvaluationResult {
            evaluation_id: id.to_owned(),
            snapshot_id: id.to_owned(),
            policy_id: plan.id.clone(),
            policy_version: plan.version.clone(),
            status: self.status,
            action: self.action,
            findings,
            coverage,
            warnings: self.warnings.clone(),
            elapsed_micros: self.elapsed_micros,
            queue_wait_micros: 0,
            escalation_micros: 0,
        }
    }
}

/// A bounded, Rust-owned streaming evaluation session with dynamic prefix-automaton
/// holdback. Drop or call [`Self::release`] to free buffers; engine shutdown cancels
/// live sessions and waits for any active push/finish operation to exit.
pub struct StreamSession {
    id: String,
    owner: Weak<Shared>,
    plan: Arc<ExecutionPlan>,
    config: StreamConfig,
    buffer_until_finish: bool,
    canceled: AtomicBool,
    released: AtomicBool,
    state: Mutex<StreamState>,
}

impl Drop for StreamSession {
    fn drop(&mut self) {
        let owner = self.owner.upgrade();
        lock(&self.state).zeroize_buffers(owner.as_ref());
    }
}

struct ActiveOpGuard {
    owner: Arc<Shared>,
}

impl ActiveOpGuard {
    fn enter(owner: Arc<Shared>) -> Result<Self, Error> {
        {
            let mut active = lock(&owner.active_stream_ops);
            if !owner.open.load(Ordering::Acquire) {
                return Err(Error::Closed);
            }
            *active += 1;
        }
        Ok(Self { owner })
    }
}

impl Drop for ActiveOpGuard {
    fn drop(&mut self) {
        let mut active = lock(&self.owner.active_stream_ops);
        *active = active.saturating_sub(1);
        if *active == 0 {
            self.owner.stream_idle.notify_all();
        }
    }
}

impl StreamSession {
    /// Returns this stream session's random, content-independent identifier.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Returns the compiled plan backing this stream session.
    pub fn plan(&self) -> &ExecutionPlan {
        &self.plan
    }

    /// Encodes a streaming report in the local wire JSON format. Never log this string.
    pub fn encode_report_json(&self, report: &EvaluationResult<String>) -> Result<String, Error> {
        #[derive(serde::Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Wire<'a> {
            schema_version: u32,
            packs: &'a [String],
            can_submit: bool,
            #[serde(flatten)]
            report: &'a EvaluationResult<String>,
        }
        serde_json::to_string(&Wire {
            schema_version: if self.plan.has_semantic_escalation() {
                3
            } else {
                2
            },
            packs: self.plan.pack_ids(),
            can_submit: report.can_submit(),
            report,
        })
        .map_err(|_| Error::InternalFailure)
    }

    /// Returns the configured emission trust model.
    pub fn emit_mode(&self) -> StreamEmitMode {
        self.config.emit_mode
    }

    /// Competes with terminal completion. Canceling latches a terminal canceled
    /// hold immediately and zeroizes retained buffers.
    pub fn cancel(&self) -> CancelAck {
        if self.released.load(Ordering::Acquire) {
            return CancelAck::AlreadyTerminal;
        }
        self.cancel_internal()
    }

    pub(crate) fn cancel_internal(&self) -> CancelAck {
        let owner = self.owner.upgrade();
        let mut st = lock(&self.state);
        if st.phase != SessionPhase::Open {
            return CancelAck::AlreadyTerminal;
        }
        self.canceled.store(true, Ordering::Release);
        st.phase = SessionPhase::HeldTerminal;
        st.status = Status::Canceled;
        st.action = Action::NeedsReview;
        for rs in &mut st.rule_states {
            if rs.state == CoverageState::Completed {
                rs.state = CoverageState::Canceled;
                rs.reason = Some("canceled".into());
            }
        }
        if !st.warnings.iter().any(|w| w == "canceled") {
            st.warnings.push("canceled".into());
        }
        st.zeroize_buffers(owner.as_ref());
        st.terminal_report = Some(st.build_report(&self.id, &self.plan));
        CancelAck::Requested
    }

    /// Idempotently invalidates future operations, cancels unfinished work,
    /// and zeroizes retained buffers.
    pub fn release(&self) {
        self.released.store(true, Ordering::Release);
        let _ = self.cancel_internal();
        let owner = self.owner.upgrade();
        let mut st = lock(&self.state);
        st.zeroize_buffers(owner.as_ref());
        st.terminal_report = None;
    }

    /// Pushes arbitrary UTF-8 bytes, buffering 1–3 trailing incomplete UTF-8
    /// sequence bytes across BPE token boundaries and rejecting malformed UTF-8
    /// immediately with [`Error::InvalidEncoding`].
    pub fn push_utf8(&self, bytes: &[u8]) -> Result<StreamStep, Error> {
        let owner = self.owner.upgrade().ok_or(Error::Closed)?;
        let _guard = ActiveOpGuard::enter(owner.clone())?;
        if self.released.load(Ordering::Acquire) {
            return Err(Error::ReleasedReference);
        }
        let mut st = lock(&self.state);
        if self.released.load(Ordering::Acquire) {
            return Err(Error::ReleasedReference);
        }
        match st.phase {
            SessionPhase::HeldTerminal => {
                let report = st
                    .terminal_report
                    .clone()
                    .unwrap_or_else(|| st.build_report(&self.id, &self.plan));
                return Ok(StreamStep::Held {
                    report,
                    had_partial_output: st.had_partial_output,
                });
            }
            SessionPhase::Finished => return Err(Error::InvalidReference),
            SessionPhase::Open => {}
        }
        if self.canceled.load(Ordering::Acquire) || !owner.open.load(Ordering::Acquire) {
            return Err(Error::Closed);
        }
        if bytes.is_empty() {
            return Ok(StreamStep::Emit {
                text: String::new(),
                withheld_utf8: st.buffer.len().saturating_sub(st.left_ctx_len) as u32,
                emitted_utf8: st.emitted_orig_utf8,
                findings_count: st.findings.len() as u32,
            });
        }

        let mut combined = Zeroizing::new(Vec::with_capacity(st.pending_utf8_len + bytes.len()));
        combined.extend_from_slice(&st.pending_utf8[..st.pending_utf8_len]);
        combined.extend_from_slice(bytes);

        let valid_prefix_len = match std::str::from_utf8(&combined) {
            Ok(_) => combined.len(),
            Err(err) => {
                if err.error_len().is_some() {
                    return Err(Error::InvalidEncoding);
                }
                err.valid_up_to()
            }
        };
        let trailing = &combined[valid_prefix_len..];
        if trailing.len() > 3 {
            return Err(Error::InvalidEncoding);
        }
        let chunk = std::str::from_utf8(&combined[..valid_prefix_len])
            .map_err(|_| Error::InvalidEncoding)?;

        // Check total byte budget including incomplete trailing bytes before mutating.
        let projected_total = (st.total_received_utf8 as usize)
            .saturating_add(chunk.len())
            .saturating_add(trailing.len());
        if projected_total > self.config.max_session_bytes as usize {
            return Err(Error::InputTooLarge);
        }

        st.pending_utf8 = [0; 4];
        st.pending_utf8[..trailing.len()].copy_from_slice(trailing);
        st.pending_utf8_len = trailing.len();

        if chunk.is_empty() {
            st.update_quota(&owner)?;
            return Ok(StreamStep::Emit {
                text: String::new(),
                withheld_utf8: st.buffer.len().saturating_sub(st.left_ctx_len) as u32,
                emitted_utf8: st.emitted_orig_utf8,
                findings_count: st.findings.len() as u32,
            });
        }
        self.push_locked(&owner, &mut st, chunk)
    }

    /// Pushes a valid UTF-8 text chunk into the session, returning either newly
    /// confirmed safe/redacted text or a terminal hold.
    pub fn push_text(&self, chunk: &str) -> Result<StreamStep, Error> {
        let owner = self.owner.upgrade().ok_or(Error::Closed)?;
        let _guard = ActiveOpGuard::enter(owner.clone())?;
        if self.released.load(Ordering::Acquire) {
            return Err(Error::ReleasedReference);
        }
        let mut st = lock(&self.state);
        if self.released.load(Ordering::Acquire) {
            return Err(Error::ReleasedReference);
        }
        match st.phase {
            SessionPhase::HeldTerminal => {
                let report = st
                    .terminal_report
                    .clone()
                    .unwrap_or_else(|| st.build_report(&self.id, &self.plan));
                return Ok(StreamStep::Held {
                    report,
                    had_partial_output: st.had_partial_output,
                });
            }
            SessionPhase::Finished => return Err(Error::InvalidReference),
            SessionPhase::Open => {}
        }
        if st.pending_utf8_len > 0 {
            // Caller mixed incomplete push_utf8 bytes with push_text.
            return Err(Error::InvalidEncoding);
        }
        if self.canceled.load(Ordering::Acquire) || !owner.open.load(Ordering::Acquire) {
            return Err(Error::Closed);
        }
        if chunk.is_empty() {
            return Ok(StreamStep::Emit {
                text: String::new(),
                withheld_utf8: st.buffer.len().saturating_sub(st.left_ctx_len) as u32,
                emitted_utf8: st.emitted_orig_utf8,
                findings_count: st.findings.len() as u32,
            });
        }
        if (st.total_received_utf8 as usize).saturating_add(chunk.len())
            > self.config.max_session_bytes as usize
        {
            return Err(Error::InputTooLarge);
        }
        self.push_locked(&owner, &mut st, chunk)
    }

    /// Finalizes the stream, flushing any remaining held tail with zero holdback
    /// and returning the complete terminal report. Repeated calls after completion
    /// return the cached terminal metadata with empty `emitted_text`.
    pub fn finish(&self) -> Result<StreamFinal, Error> {
        let owner = self.owner.upgrade().ok_or(Error::Closed)?;
        let _guard = ActiveOpGuard::enter(owner.clone())?;
        if self.released.load(Ordering::Acquire) {
            return Err(Error::ReleasedReference);
        }
        let mut st = lock(&self.state);
        if self.released.load(Ordering::Acquire) {
            return Err(Error::ReleasedReference);
        }
        if st.phase == SessionPhase::HeldTerminal || st.phase == SessionPhase::Finished {
            let report = st
                .terminal_report
                .clone()
                .unwrap_or_else(|| st.build_report(&self.id, &self.plan));
            return Ok(StreamFinal {
                emitted_text: String::new(),
                held: st.phase == SessionPhase::HeldTerminal,
                had_partial_output: st.had_partial_output,
                report,
            });
        }
        if st.pending_utf8_len > 0 {
            st.zeroize_buffers(Some(&owner));
            return Err(Error::InvalidEncoding);
        }
        let started = Instant::now();
        let deadline_ms = self.config.per_push_deadline_ms as u128;
        let interrupted = || {
            self.canceled.load(Ordering::Acquire)
                || !owner.open.load(Ordering::Acquire)
                || started.elapsed().as_millis() >= deadline_ms
        };
        st.active_pem_latch = None;
        let outcome = self.scan_and_advance(&owner, &mut st, true, interrupted);
        st.elapsed_micros = st
            .elapsed_micros
            .saturating_add(started.elapsed().as_micros().min(u64::MAX as u128) as u64);
        match outcome {
            AdvanceOutcome::Emit(text) => {
                if !text.is_empty() {
                    st.had_partial_output = true;
                }
                crate::impact::add(&mut lock(&owner.impact).streams_finished, 1);
                st.phase = SessionPhase::Finished;
                st.zeroize_buffers(Some(&owner));
                let report = st.build_report(&self.id, &self.plan);
                st.terminal_report = Some(report.clone());
                Ok(StreamFinal {
                    emitted_text: text,
                    held: false,
                    had_partial_output: st.had_partial_output,
                    report,
                })
            }
            AdvanceOutcome::Held => {
                crate::impact::add(&mut lock(&owner.impact).streams_held, 1);
                st.phase = SessionPhase::HeldTerminal;
                st.zeroize_buffers(Some(&owner));
                let report = st.build_report(&self.id, &self.plan);
                st.terminal_report = Some(report.clone());
                Ok(StreamFinal {
                    emitted_text: String::new(),
                    held: true,
                    had_partial_output: st.had_partial_output,
                    report,
                })
            }
        }
    }

    fn push_locked(
        &self,
        owner: &Arc<Shared>,
        st: &mut StreamState,
        chunk: &str,
    ) -> Result<StreamStep, Error> {
        let started = Instant::now();
        let prev_len = st.buffer.len();
        st.buffer.push_str(chunk);
        if let Err(err) = st.update_quota(owner) {
            st.buffer.truncate(prev_len);
            let _ = st.update_quota(owner);
            return Err(err);
        }
        st.total_received_utf8 = st.total_received_utf8.saturating_add(chunk.len() as u32);

        let unemitted_len = st.buffer.len().saturating_sub(st.left_ctx_len);
        if unemitted_len > self.config.max_holdback_bytes as usize && !self.buffer_until_finish {
            self.latch_failure(st, ScanFailure::HoldbackLimit);
            st.elapsed_micros = st
                .elapsed_micros
                .saturating_add(started.elapsed().as_micros().min(u64::MAX as u128) as u64);
            crate::impact::add(&mut lock(&owner.impact).streams_held, 1);
            st.phase = SessionPhase::HeldTerminal;
            st.zeroize_buffers(Some(owner));
            let report = st.build_report(&self.id, &self.plan);
            st.terminal_report = Some(report.clone());
            return Ok(StreamStep::Held {
                report,
                had_partial_output: st.had_partial_output,
            });
        }

        // O(N) incremental fast path when a PEM PrivateKey latch is already open.
        if let Some(mut latch) = st.active_pem_latch.take() {
            let body_len = st.buffer.len().saturating_sub(latch.header_end);
            let search_from = latch
                .scanned_to
                .saturating_sub(latch.footer.len())
                .max(latch.header_end);
            if st.buffer[search_from..].contains(&latch.footer) {
                // Footer arrived: fall through to full window scan to finalize.
            } else if body_len > 65_536 {
                // Exceeds PEM body limit: fall through to scan_and_advance so rule
                // precedence and coverage match single-shot semantics.
            } else {
                let tail = &st.buffer[latch.header_end..];
                let prefix_len = trailing_prefix_len(tail, &latch.footer);
                let check_end = st.buffer.len().saturating_sub(prefix_len);
                let check_start = latch
                    .scanned_to
                    .saturating_sub(latch.footer.len())
                    .max(latch.header_end)
                    .min(check_end);
                let valid_so_far = st.buffer[check_start..check_end]
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"+/=\r\n\t ".contains(&b));
                if valid_so_far {
                    latch.scanned_to = st.buffer.len();
                    st.active_pem_latch = Some(latch);
                    st.elapsed_micros = st
                        .elapsed_micros
                        .saturating_add(started.elapsed().as_micros().min(u64::MAX as u128) as u64);
                    return Ok(StreamStep::Emit {
                        text: String::new(),
                        withheld_utf8: st.buffer.len().saturating_sub(st.left_ctx_len) as u32,
                        emitted_utf8: st.emitted_orig_utf8,
                        findings_count: st.findings.len() as u32,
                    });
                }
                // Invalid byte observed: fall through to full scan so exact rule failure runs.
            }
        }

        if self.buffer_until_finish {
            st.elapsed_micros = st
                .elapsed_micros
                .saturating_add(started.elapsed().as_micros().min(u64::MAX as u128) as u64);
            return Ok(StreamStep::Emit {
                text: String::new(),
                withheld_utf8: st.buffer.len().saturating_sub(st.left_ctx_len) as u32,
                emitted_utf8: st.emitted_orig_utf8,
                findings_count: st.findings.len() as u32,
            });
        }

        let deadline_ms = self.config.per_push_deadline_ms as u128;
        let interrupted = || {
            self.canceled.load(Ordering::Acquire)
                || !owner.open.load(Ordering::Acquire)
                || started.elapsed().as_millis() >= deadline_ms
        };
        let outcome = self.scan_and_advance(owner, st, false, interrupted);
        st.elapsed_micros = st
            .elapsed_micros
            .saturating_add(started.elapsed().as_micros().min(u64::MAX as u128) as u64);

        match outcome {
            AdvanceOutcome::Emit(text) => {
                if !text.is_empty() {
                    st.had_partial_output = true;
                }
                let _ = st.update_quota(owner);
                Ok(StreamStep::Emit {
                    text,
                    withheld_utf8: st.buffer.len().saturating_sub(st.left_ctx_len) as u32,
                    emitted_utf8: st.emitted_orig_utf8,
                    findings_count: st.findings.len() as u32,
                })
            }
            AdvanceOutcome::Held => {
                crate::impact::add(&mut lock(&owner.impact).streams_held, 1);
                st.phase = SessionPhase::HeldTerminal;
                st.zeroize_buffers(Some(owner));
                let report = st.build_report(&self.id, &self.plan);
                st.terminal_report = Some(report.clone());
                Ok(StreamStep::Held {
                    report,
                    had_partial_output: st.had_partial_output,
                })
            }
        }
    }

    fn latch_failure(&self, st: &mut StreamState, failure: ScanFailure) {
        let token = failure.token();
        let state = failure.coverage_state();
        for (rule, acc) in self.plan.rules.iter().zip(st.rule_states.iter_mut()) {
            if acc.state == CoverageState::Completed {
                acc.state = state;
                acc.reason = Some(token.into());
                if rule.rule.required {
                    st.status = Status::Incomplete;
                }
                st.action = st
                    .action
                    .combine(unavailable_action(rule.rule.on_unavailable));
            }
        }
        if st.status != Status::Complete {
            st.action = st.action.combine(Action::NeedsReview);
        }
        st.warnings.push(token.into());
    }

    fn scan_and_advance(
        &self,
        owner: &Arc<Shared>,
        st: &mut StreamState,
        is_final: bool,
        mut interrupted: impl FnMut() -> bool,
    ) -> AdvanceOutcome {
        if st.buffer.is_empty() {
            return AdvanceOutcome::Emit(String::new());
        }

        // Enforce grapheme byte bound even for original-only plans.
        let grapheme_too_large = st
            .buffer
            .grapheme_indices(true)
            .any(|(_, cluster)| cluster.len() > self.config.max_grapheme_bytes as usize);
        if grapheme_too_large {
            self.latch_failure(st, ScanFailure::NormalizationLimit);
            return AdvanceOutcome::Held;
        }

        let max_findings_budget = owner.limits.max_findings as usize;
        let remaining_findings = max_findings_budget.saturating_sub(st.findings.len());
        let left_ctx_len = st.left_ctx_len;

        let (per_rule_findings, safe_cut, keep_from, new_pem_latch, canceled_at) = {
            let buf = st.buffer.as_str();
            let mut original_spans = OriginalSpans::new(buf);
            let view = if self.plan.needs_view {
                TextView::new_bounded(
                    buf,
                    owner.limits.max_normalized_bytes as usize,
                    Some(self.config.max_invisible_run_bytes as usize),
                    Some(self.config.max_grapheme_bytes as usize),
                    &mut interrupted,
                )
                .ok()
            } else {
                None
            };
            let lex_folded = if self.plan.needs_lexicon_folded {
                TextView::new_lexicon(
                    buf,
                    owner.limits.max_normalized_bytes as usize,
                    true,
                    Some(self.config.max_invisible_run_bytes as usize),
                    Some(self.config.max_grapheme_bytes as usize),
                    &mut interrupted,
                )
                .ok()
            } else {
                None
            };
            let lex_plain = if self.plan.needs_lexicon_plain {
                TextView::new_lexicon(
                    buf,
                    owner.limits.max_normalized_bytes as usize,
                    false,
                    Some(self.config.max_invisible_run_bytes as usize),
                    Some(self.config.max_grapheme_bytes as usize),
                    &mut interrupted,
                )
                .ok()
            } else {
                None
            };
            let scan_views = ScanViews {
                identifier: view.as_ref(),
                lexicon_folded: lex_folded.as_ref(),
                lexicon_plain: lex_plain.as_ref(),
            };

            let mode = if is_final {
                StreamScanMode::Final
            } else {
                StreamScanMode::Streaming
            };

            type RuleScanResult = Result<(Vec<Finding<String>>, Vec<usize>), ScanFailure>;
            let mut per_rule_findings: Vec<RuleScanResult> =
                Vec::with_capacity(self.plan.rules.len());
            let mut latch_pin = buf.len();
            let mut saw_pem_latch = false;
            let mut canceled_at = None;

            for (idx, rule) in self.plan.rules.iter().enumerate() {
                if self.canceled.load(Ordering::Acquire) {
                    canceled_at = Some(idx);
                    break;
                }
                let scan_res = if interrupted() {
                    Err(ScanFailure::DeadlineExceeded)
                } else if self.plan.needs_view && view.is_none() {
                    Err(ScanFailure::NormalizationLimit)
                } else {
                    packs::scan_with_mode(
                        rule,
                        scan_views,
                        &mut original_spans,
                        remaining_findings.saturating_add(1),
                        mode,
                        &mut interrupted,
                    )
                    .map(|out| {
                        if let Some(pin) = out.pending_latch_start {
                            latch_pin = latch_pin.min(pin);
                            if rule.descriptor.algorithm == Algorithm::PrivateKey {
                                saw_pem_latch = true;
                            }
                        }
                        (out.findings, out.full_starts)
                    })
                };
                per_rule_findings.push(scan_res);
            }

            // Compute dynamic prefix-automaton frontier across all rules when streaming.
            let mut safe_cut = if is_final {
                buf.len()
            } else {
                let mut cut = latch_pin;
                for rule in &self.plan.rules {
                    let pin = dynamic_pin_for_rule(
                        rule,
                        buf,
                        scan_views,
                        left_ctx_len,
                        self.buffer_until_finish,
                    );
                    cut = cut.min(pin);
                }
                // Always hold back at least the final extended grapheme cluster (and RI parity)
                // so combining marks / regional indicators split across chunks stay intact.
                align_cut_for_streaming(buf, left_ctx_len, cut)
            };

            // Finalized-match fixed-point clamp: no finding touching [safe_cut..buf.len()]
            // may be finalized or split. Clamp safe_cut backward past the full context start
            // (`full_start`, preserving prefixes like `SSN` or `Authorization: Bearer`) of
            // any unfinalized finding until fixed point.
            if !is_final {
                loop {
                    let mut next_cut = safe_cut;
                    for (findings, full_starts) in per_rule_findings.iter().flatten() {
                        for (f, &full_start) in findings.iter().zip(full_starts.iter()) {
                            let f_end = f.end_utf8 as usize;
                            if f_end <= left_ctx_len {
                                continue;
                            }
                            if f_end > next_cut {
                                next_cut = next_cut.min(full_start);
                            }
                        }
                    }
                    next_cut = align_cut_for_streaming(buf, left_ctx_len, next_cut);
                    if next_cut == safe_cut {
                        break;
                    }
                    safe_cut = next_cut;
                }
            }

            let new_pem_latch = if !is_final && saw_pem_latch {
                PRIVATE.captures_iter(buf).find_map(|c| {
                    let header = c.get(0).unwrap();
                    let footer = format!("-----END {}-----", &c[1]);
                    (!buf[header.end()..].contains(&footer)).then(|| ActivePemLatch {
                        header_start: header.start(),
                        header_end: header.end(),
                        footer,
                        scanned_to: buf.len(),
                    })
                })
            } else {
                None
            };

            let keep_from = if !is_final && safe_cut > left_ctx_len {
                let context = if self
                    .plan
                    .rules
                    .iter()
                    .any(|rule| rule.descriptor.algorithm == Algorithm::PhoneNumberV2)
                {
                    packs::PHONE_CONTEXT
                } else {
                    1
                };
                choose_left_context_start(buf, scan_views, safe_cut, context)
            } else {
                0
            };

            (
                per_rule_findings,
                safe_cut,
                keep_from,
                new_pem_latch,
                canceled_at,
            )
        };

        if let Some(idx) = canceled_at {
            st.status = Status::Canceled;
            st.action = Action::NeedsReview;
            for rs in &mut st.rule_states[idx..] {
                rs.state = CoverageState::Canceled;
                rs.reason = Some("canceled".into());
            }
            st.warnings.push("canceled".into());
            return AdvanceOutcome::Held;
        }

        if let Some(latch) = new_pem_latch {
            st.active_pem_latch = Some(latch);
        }

        // Apply finalized findings and rule failures in exact policy order.
        let mut finalized_redacts: Vec<Finding<String>> = Vec::new();
        let mut stopped = false;

        for (idx, (rule, res)) in self.plan.rules.iter().zip(per_rule_findings).enumerate() {
            if stopped {
                st.rule_states[idx].state = CoverageState::Skipped;
                st.rule_states[idx].reason = Some(ScanFailure::ShortCircuit.token().into());
                if rule.rule.required {
                    st.status = Status::Incomplete;
                }
                st.action = st
                    .action
                    .combine(unavailable_action(rule.rule.on_unavailable));
                st.warnings.push(ScanFailure::ShortCircuit.token().into());
                continue;
            }
            match res {
                Ok((findings, _)) => {
                    let mut rule_matched = false;
                    for f in findings {
                        let f_start = f.start_utf8 as usize;
                        let f_end = f.end_utf8 as usize;
                        if f_end <= st.left_ctx_len || f_end > safe_cut {
                            continue;
                        }
                        // A result crossing already emitted context cannot be
                        // applied to this slice. Hold even for optional rules.
                        if f_start < st.left_ctx_len {
                            self.apply_rule_failure(st, idx, ScanFailure::InvalidCandidate);
                            st.status = Status::Incomplete;
                            st.action = st.action.combine(Action::NeedsReview);
                            return AdvanceOutcome::Held;
                        }
                        let global_start_utf8 = st.buf_base_utf8 + f.start_utf8;
                        let global_end_utf8 = st.buf_base_utf8 + f.end_utf8;
                        let key = (rule.rule.id.clone(), global_start_utf8, global_end_utf8);
                        if !st.seen_findings.insert(key) {
                            continue;
                        }
                        if st.findings.len() >= max_findings_budget {
                            self.apply_rule_failure(st, idx, ScanFailure::FindingLimit);
                            return AdvanceOutcome::Held;
                        }
                        rule_matched = true;
                        let mut global_f = f.clone();
                        global_f.start_utf8 = global_start_utf8;
                        global_f.end_utf8 = global_end_utf8;
                        global_f.start_utf16 = st.buf_base_utf16 + f.start_utf16;
                        global_f.end_utf16 = st.buf_base_utf16 + f.end_utf16;
                        st.findings.push(global_f);
                        if rule.rule.on_match == Action::Redact {
                            let mut local_f = f;
                            local_f.start_utf8 = (f_start - st.left_ctx_len) as u32;
                            local_f.end_utf8 = (f_end - st.left_ctx_len) as u32;
                            finalized_redacts.push(local_f);
                        }
                    }
                    if rule_matched {
                        st.action = st.action.combine(rule.rule.on_match);
                        if rule.rule.on_match == Action::Block {
                            stopped = true;
                        }
                    }
                }
                Err(failure) => {
                    self.apply_rule_failure(st, idx, failure);
                }
            }
        }

        if st.status != Status::Complete {
            st.action = st.action.combine(Action::NeedsReview);
        }

        // Decide whether to latch terminal hold or emit prefix.
        let must_hold = st.status != Status::Complete
            || matches!(st.action, Action::Block | Action::NeedsReview)
            || (self.config.emit_mode == StreamEmitMode::HoldOnMatch
                && st.action == Action::Redact);

        if must_hold {
            return AdvanceOutcome::Held;
        }

        if interrupted() {
            self.latch_failure(st, ScanFailure::DeadlineExceeded);
            return AdvanceOutcome::Held;
        }

        // Emit confirmed slice [left_ctx_len..safe_cut], applying RedactInStream if needed.
        let emit_len = safe_cut.saturating_sub(st.left_ctx_len);
        let emitted = {
            let emit_slice = &st.buffer[st.left_ctx_len..safe_cut];
            if finalized_redacts.is_empty() {
                emit_slice.to_owned()
            } else {
                match redact_text(emit_slice, finalized_redacts) {
                    Some((redacted, count)) => {
                        crate::impact::add(&mut lock(&owner.impact).stream_redactions, count);
                        redacted
                    }
                    None => {
                        st.status = Status::Failed;
                        st.action = Action::NeedsReview;
                        st.warnings.push("invalidCandidate".into());
                        return AdvanceOutcome::Held;
                    }
                }
            }
        };

        st.emitted_orig_utf8 = st.emitted_orig_utf8.saturating_add(emit_len as u32);

        // Trim buffer while keeping left-boundary lookbehind for \b and preceding-char checks.
        if !is_final && safe_cut > st.left_ctx_len {
            let (drop_utf8, drop_utf16) = {
                let dropped_prefix = &st.buffer[..keep_from];
                (
                    dropped_prefix.len() as u32,
                    dropped_prefix.encode_utf16().count() as u32,
                )
            };
            let new_left_ctx = safe_cut - keep_from;
            if keep_from > 0 {
                st.buffer.drain(..keep_from);
                st.buf_base_utf8 = st.buf_base_utf8.saturating_add(drop_utf8);
                st.buf_base_utf16 = st.buf_base_utf16.saturating_add(drop_utf16);
                if let Some(latch) = &mut st.active_pem_latch {
                    latch.header_start = latch.header_start.saturating_sub(keep_from);
                    latch.header_end = latch.header_end.saturating_sub(keep_from);
                    latch.scanned_to = latch.scanned_to.saturating_sub(keep_from);
                }
            }
            st.left_ctx_len = new_left_ctx;
        }

        AdvanceOutcome::Emit(emitted)
    }

    fn apply_rule_failure(&self, st: &mut StreamState, idx: usize, failure: ScanFailure) {
        let token = failure.token();
        st.rule_states[idx].state = failure.coverage_state();
        st.rule_states[idx].reason = Some(token.into());
        st.warnings.push(token.into());
        if self.plan.rules[idx].rule.required {
            st.status = Status::Incomplete;
        }
        st.action = st
            .action
            .combine(unavailable_action(self.plan.rules[idx].rule.on_unavailable));
    }
}

enum AdvanceOutcome {
    Emit(String),
    Held,
}

fn unavailable_action(u: Unavailable) -> Action {
    match u {
        Unavailable::RecordWarning => Action::Warn,
        Unavailable::NeedsReview => Action::NeedsReview,
        Unavailable::Block => Action::Block,
    }
}

impl crate::GuardEngine {
    /// Starts a bounded streaming evaluation session for a compiled v2 [`ExecutionPlan`].
    ///
    /// Rejects plans with unbounded `customRegex@v1` rules unless
    /// [`UnboundedCustomMode::BufferUntilFinish`] is configured. Enforces concurrent
    /// stream quotas and charges retained holdback buffers against `Limits::max_retained_bytes`.
    pub fn start_stream(
        &self,
        plan: Arc<ExecutionPlan>,
        config: StreamConfig,
    ) -> Result<Arc<StreamSession>, Error> {
        let _admission = lock(&self.shared.admission);
        if !self.shared.open.load(Ordering::Acquire) {
            return Err(Error::Closed);
        }
        // Document-level decisions require a complete snapshot and a host pull.
        if plan.has_semantic_escalation() {
            return Err(Error::InvalidConfiguration);
        }
        config.validate(&self.shared.limits)?;
        let mut buffer_until_finish = false;
        for rule in &plan.rules {
            // The word classifier needs the complete token. Keyword-prefix
            // holdback alone cannot guarantee equivalence for unseen variants.
            if matches!(
                rule.descriptor.algorithm,
                Algorithm::ProfanityVariantEn | Algorithm::ProfanityVariantEnV2
            ) {
                return Err(Error::InvalidConfiguration);
            }
            if rule.descriptor.algorithm == Algorithm::Custom {
                let finite_ok = rule
                    .max_match_len
                    .is_some_and(|n| n <= MAX_CUSTOM_STREAM_WIDTH);
                if !finite_ok {
                    match config.unbounded_custom_mode {
                        UnboundedCustomMode::Reject => return Err(Error::InvalidConfiguration),
                        UnboundedCustomMode::BufferUntilFinish => buffer_until_finish = true,
                    }
                }
            }
        }
        {
            let mut streams = lock(&self.shared.streams);
            streams.retain(|s| {
                s.upgrade()
                    .is_some_and(|s| !s.released.load(Ordering::Acquire))
            });
            if streams.len() >= MAX_STREAM_SESSIONS {
                return Err(Error::ResourceLimit);
            }
            let session = Arc::new(StreamSession {
                id: random_id()?,
                owner: Arc::downgrade(&self.shared),
                plan: plan.clone(),
                config,
                buffer_until_finish,
                canceled: AtomicBool::new(false),
                released: AtomicBool::new(false),
                state: Mutex::new(StreamState::new(&plan)),
            });
            streams.push(Arc::downgrade(&session));
            Ok(session)
        }
    }

    /// Starts a bounded streaming evaluation session for a v1 [`ValidatedPolicy`].
    pub fn start_stream_v1(
        &self,
        policy: Arc<ValidatedPolicy>,
        config: StreamConfig,
    ) -> Result<Arc<StreamSession>, Error> {
        self.start_stream(policy.execution_plan(), config)
    }
}

// ---------------------------------------------------------------------------
// Grapheme, RI-pair parity, and left-context boundary helpers
// ---------------------------------------------------------------------------

fn is_regional_indicator(c: char) -> bool {
    ('\u{1F1E6}'..='\u{1F1FF}').contains(&c)
}

fn align_cut_for_streaming(buf: &str, left_ctx_len: usize, max_cut: usize) -> usize {
    if buf.len() <= left_ctx_len {
        return left_ctx_len;
    }
    // Always hold back at least the final extended grapheme cluster during streaming
    // so combining marks / ZWJ / regional indicators arriving in the next chunk cannot
    // split a cluster across an emit boundary.
    let mut last_grapheme_start = left_ctx_len;
    let mut chosen = left_ctx_len;
    let limit = max_cut.min(buf.len());
    for (offset, cluster) in buf.grapheme_indices(true) {
        let end = offset + cluster.len();
        if end == buf.len() {
            last_grapheme_start = offset;
            break;
        }
        if end <= limit && end >= left_ctx_len {
            chosen = end;
        }
    }
    chosen = chosen.min(last_grapheme_start).max(left_ctx_len);

    // Preserve Regional Indicator pair parity: never cut inside or right after an
    // RI cluster when more RIs may follow; back up to the start of any trailing RI run
    // ending at `chosen`.
    while chosen > left_ctx_len {
        let prev = buf[..chosen].chars().next_back();
        if prev.is_some_and(is_regional_indicator) {
            chosen -= prev.unwrap().len_utf8();
        } else {
            break;
        }
    }
    chosen.max(left_ctx_len)
}

fn choose_left_context_start(
    buf: &str,
    views: ScanViews<'_>,
    safe_cut: usize,
    context: usize,
) -> usize {
    if safe_cut == 0 {
        return 0;
    }
    // Keep at least the last extended grapheme before safe_cut, and if a normalized view
    // is active, walk back to the last visible (non-stripped) grapheme so invisible
    // characters right before safe_cut cannot create a spurious \b boundary.
    let mut start = 0;
    for (offset, _) in buf[..safe_cut].grapheme_indices(true) {
        if offset > safe_cut.saturating_sub(context) {
            break;
        }
        start = offset;
    }
    for v in [views.identifier, views.lexicon_folded, views.lexicon_plain]
        .into_iter()
        .flatten()
    {
        start = start.min(v.last_visible_start_before(safe_cut));
    }
    start
}

// ---------------------------------------------------------------------------
// Dynamic prefix-automaton safe-emit frontier per rule
// ---------------------------------------------------------------------------

fn dynamic_pin_for_rule(
    rule: &crate::packs::CompiledRule,
    buf: &str,
    views: ScanViews<'_>,
    left_ctx_len: usize,
    buffer_until_finish: bool,
) -> usize {
    if buffer_until_finish {
        return left_ctx_len;
    }
    let desc = rule.descriptor;
    if desc.view == InputView::Identifier {
        let Some(v) = views.identifier else {
            return left_ctx_len;
        };
        let norm_pin = identifier_norm_pin(desc.algorithm, &v.text);
        let mut orig_pin = v.original_start_for_norm(norm_pin, buf.len());
        // If buf ends with stripped invisible characters after the last visible segment,
        // hold from the last visible segment's end (or start if pinned earlier) so an
        // invisible run cannot detach from a following identifier character.
        if let Some(last_stripped_start) = trailing_stripped_start(buf) {
            orig_pin = orig_pin.min(last_stripped_start);
        }
        return orig_pin.max(left_ctx_len);
    }

    if desc.view == InputView::Lexicon {
        let Some(lex) = rule.lexicon_matcher() else {
            return left_ctx_len;
        };
        let selected = if lex.fold_obfuscation {
            views.lexicon_folded
        } else {
            views.lexicon_plain
        };
        let Some(v) = selected else {
            return left_ctx_len;
        };
        let norm_pin = lex.pin_normalized_tail(&v.text);
        let mut orig_pin = v.original_start_for_norm(norm_pin, buf.len());
        if let Some(last_stripped_start) =
            trailing_stripped_lexicon_start(buf, lex.fold_obfuscation)
        {
            orig_pin = orig_pin.min(last_stripped_start);
        }
        return orig_pin.max(left_ctx_len);
    }

    let orig_pin = match desc.algorithm {
        Algorithm::PrivateKey => pin_private_key(buf),
        Algorithm::Assignment => pin_assignment(buf),
        Algorithm::Phone | Algorithm::PhoneV2 => {
            pin_phone(buf, desc.algorithm == Algorithm::PhoneV2)
        }
        // The bounded multilingual label, separators, base number and
        // extension fit in 160 bytes, including Unicode case equivalents.
        Algorithm::PhoneNumber => buf.len().saturating_sub(160),
        // Include the complete label, extension and right-hand boundary.
        Algorithm::PhoneNumberV2 => buf
            .len()
            .saturating_sub(rule.max_match_len.unwrap_or(usize::MAX).saturating_add(8)),
        Algorithm::Email => pin_email(buf),
        Algorithm::EmailV2 => pin_email_v2(buf),
        Algorithm::Custom => {
            let max_len = rule.max_match_len.unwrap_or(MAX_CUSTOM_STREAM_WIDTH);
            buf.len().saturating_sub(max_len.saturating_add(8))
        }
        Algorithm::Pattern | Algorithm::Credential => pin_original_pattern(desc.id.as_str(), buf),
        _ => left_ctx_len,
    };
    orig_pin.max(left_ctx_len)
}

fn trailing_stripped_start(buf: &str) -> Option<usize> {
    let mut start = None;
    for (offset, cluster) in buf.grapheme_indices(true).rev() {
        let all_stripped = cluster.chars().all(is_stripped_identifier_char);
        if all_stripped {
            start = Some(offset);
        } else {
            break;
        }
    }
    start
}

fn trailing_stripped_lexicon_start(buf: &str, fold_obfuscation: bool) -> Option<usize> {
    let mut start = None;
    for (offset, cluster) in buf.grapheme_indices(true).rev() {
        let all_stripped = cluster
            .chars()
            .all(|c| is_stripped_lexicon_char(c, fold_obfuscation));
        if all_stripped {
            start = Some(offset);
        } else {
            break;
        }
    }
    start
}

fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn has_word_boundary_before(s: &str, pos: usize) -> bool {
    if pos == 0 {
        return true;
    }
    if !s.is_char_boundary(pos) {
        return false;
    }
    s[..pos]
        .chars()
        .next_back()
        .is_none_or(|c| !c.is_alphanumeric() && c != '_')
}

fn identifier_norm_pin(alg: Algorithm, nt: &str) -> usize {
    match alg {
        Algorithm::Card => pin_norm_card(nt),
        Algorithm::Iban => pin_norm_iban(nt, IBAN_LENGTHS),
        Algorithm::IbanExtended => pin_norm_iban(nt, crate::packs::ADDITIONAL_IBAN),
        Algorithm::Ssn => pin_norm_ssn(nt),
        Algorithm::Pattern => pin_norm_pan(nt),
        Algorithm::Aadhaar => pin_norm_aadhaar(nt),
        Algorithm::Nino => pin_norm_nino(nt),
        Algorithm::Sin => pin_norm_sin(nt),
        Algorithm::Routing => pin_norm_routing(nt),
        _ => 0,
    }
}

fn pin_norm_card(nt: &str) -> usize {
    let b = nt.as_bytes();
    if b.is_empty() {
        return 0;
    }
    let last = b[b.len() - 1];
    if !last.is_ascii_digit() && last != b' ' && last != b'-' {
        return nt.len();
    }
    // Keep a connected sequence of digit groups intact. Cutting after
    // 20 total digits can turn a discarded prefix into a new word boundary
    // when the left context is rescanned. Only 20 *consecutive* digits
    // prove that no valid 13–19 digit card can cross that group. Longer
    // ambiguous chains remain subject to the session holdback budget.
    let mut prev_sep = false;
    let mut consecutive = 0;
    let mut earliest_digit = None;
    for (i, &c) in b.iter().enumerate().rev() {
        if c.is_ascii_digit() {
            prev_sep = false;
            earliest_digit = Some(i);
            consecutive += 1;
            if consecutive == 20 {
                break;
            }
        } else if matches!(c, b' ' | b'-') && !prev_sep {
            prev_sep = true;
            consecutive = 0;
        } else {
            break;
        }
    }
    earliest_digit.unwrap_or(nt.len())
}

fn pin_norm_iban(nt: &str, lengths: &[(&str, usize)]) -> usize {
    let mut pin = nt.len();
    let window_start = floor_char_boundary(nt, nt.len().saturating_sub(104));
    let tail = &nt[window_start..];
    for m in IBAN_START.find_iter(tail) {
        let abs = window_start + m.start();
        let country = &m.as_str()[..2];
        let Some(&(_, expected)) = lengths.iter().find(|(c, _)| *c == country) else {
            continue;
        };
        let rest = &nt[abs..];
        let mut compact = 0usize;
        let mut all_valid = true;
        for c in rest.chars() {
            if c == ' ' {
                continue;
            }
            if c.is_ascii_alphanumeric() {
                compact += 1;
                if compact > expected {
                    all_valid = false;
                    break;
                }
            } else {
                all_valid = false;
                break;
            }
        }
        if all_valid && rest.chars().count() <= 100 {
            pin = pin.min(abs);
            break;
        }
    }
    // Check 1–3 char trailing header prefix \b[A-Z]{1,2}[0-9]?
    let b = nt.as_bytes();
    for len in 1..=3.min(b.len()) {
        let pos = b.len() - len;
        if !has_word_boundary_before(nt, pos) {
            continue;
        }
        let s = &b[pos..];
        let is_prefix = match len {
            1 => s[0].is_ascii_uppercase(),
            2 => s[0].is_ascii_uppercase() && s[1].is_ascii_uppercase(),
            3 => s[0].is_ascii_uppercase() && s[1].is_ascii_uppercase() && s[2].is_ascii_digit(),
            _ => false,
        };
        if is_prefix {
            pin = pin.min(pos);
        }
    }
    pin
}

fn pin_norm_ssn(nt: &str) -> usize {
    let mut pin = nt.len();
    // 1. Formatted AAA-GG-SSSS trailing prefix (<= 11 chars of [0-9-])
    pin = pin.min(pin_trailing_digit_sep(nt, 12, b"-"));
    // 2. Context latch: \b(?:SSN|SOCIAL SECURITY(?: NUMBER)?)\s*[:#=]?\s*[0-9]{0,9}
    pin = pin.min(pin_labeled_digits(
        nt,
        &["SSN", "SOCIAL SECURITY NUMBER", "SOCIAL SECURITY"],
        true,
    ));
    pin
}

fn pin_norm_sin(nt: &str) -> usize {
    let mut pin = nt.len();
    pin = pin.min(pin_trailing_digit_sep(nt, 12, b" -"));
    pin = pin.min(pin_labeled_digits(
        nt,
        &["SIN", "SOCIAL INSURANCE NUMBER"],
        false,
    ));
    pin
}

fn pin_norm_routing(nt: &str) -> usize {
    pin_labeled_digits(
        nt,
        &[
            "ABA ROUTING NUMBER",
            "ABA ROUTING NO.",
            "ABA ROUTING NO",
            "ABA ROUTING",
            "ABA NUMBER",
            "ABA NO.",
            "ABA NO",
            "ABA",
            "ROUTING NUMBER",
            "ROUTING NO.",
            "ROUTING NO",
            "ROUTING",
        ],
        false,
    )
}

fn pin_norm_pan(nt: &str) -> usize {
    let b = nt.as_bytes();
    let mut i = b.len();
    while i > 0 && b[i - 1].is_ascii_alphanumeric() {
        i -= 1;
    }
    let tok = &b[i..];
    if tok.is_empty() || tok.len() > 10 || !has_word_boundary_before(nt, i) {
        return nt.len();
    }
    let valid_prefix = tok.iter().enumerate().all(|(idx, &c)| match idx {
        0..=2 => c.is_ascii_uppercase(),
        3 => b"ABCFGHLJPT".contains(&c),
        4 => c.is_ascii_uppercase(),
        5..=8 => c.is_ascii_digit(),
        9 => c.is_ascii_uppercase(),
        _ => false,
    });
    if valid_prefix { i } else { nt.len() }
}

fn pin_norm_aadhaar(nt: &str) -> usize {
    let pos = pin_trailing_digit_sep(nt, 15, b" -");
    if pos < nt.len() && (b'2'..=b'9').contains(&nt.as_bytes()[pos]) {
        pos
    } else {
        nt.len()
    }
}

fn pin_norm_nino(nt: &str) -> usize {
    let b = nt.as_bytes();
    if b.is_empty() {
        return 0;
    }
    let start_limit = b.len().saturating_sub(14);
    for pos in start_limit..b.len() {
        if !nt.is_char_boundary(pos) || !has_word_boundary_before(nt, pos) {
            continue;
        }
        let s = &b[pos..];
        if !matches!(s[0], b'A'..=b'C' | b'E' | b'G' | b'H' | b'J'..=b'P' | b'R'..=b'T' | b'W'..=b'Z')
        {
            continue;
        }
        if s.iter().all(|c| c.is_ascii_alphanumeric() || *c == b' ') {
            return pos;
        }
    }
    nt.len()
}

fn pin_trailing_digit_sep(nt: &str, max_len: usize, seps: &[u8]) -> usize {
    let b = nt.as_bytes();
    if b.is_empty() {
        return 0;
    }
    let last = b[b.len() - 1];
    if !last.is_ascii_digit() && !seps.contains(&last) {
        return nt.len();
    }
    let mut i = b.len();
    let mut earliest_digit = None;
    let limit = b.len().saturating_sub(max_len);
    while i > limit {
        let c = b[i - 1];
        if c.is_ascii_digit() {
            i -= 1;
            earliest_digit = Some(i);
        } else if seps.contains(&c) {
            i -= 1;
        } else {
            break;
        }
    }
    earliest_digit.unwrap_or(nt.len())
}

fn pin_labeled_digits(nt: &str, labels: &[&str], unicode_ws: bool) -> usize {
    let mut pin = nt.len();

    // Case 1: nt ends with a partial prefix of any label at a word boundary.
    let max_label = labels.iter().map(|l| l.len()).max().unwrap_or(0);
    let prefix_scan_start = floor_char_boundary(nt, nt.len().saturating_sub(max_label));
    for (rel, _) in nt[prefix_scan_start..].char_indices() {
        let pos = prefix_scan_start + rel;
        if !has_word_boundary_before(nt, pos) {
            continue;
        }
        let suffix = &nt[pos..];
        if labels.iter().any(|l| l.starts_with(suffix)) {
            pin = pin.min(pos);
            break;
        }
    }

    // Case 2: nt ends with [label] [ws*] [:#=]? [ws*] [0-9]{0,9}
    let mut i = nt.len();
    let mut digits = 0usize;
    while i > 0 && digits < 9 && nt.as_bytes()[i - 1].is_ascii_digit() {
        i -= 1;
        digits += 1;
    }
    let skip_ws = |mut idx: usize| -> usize {
        while idx > 0 {
            let c = nt[..idx].chars().next_back().unwrap();
            let is_ws = if unicode_ws {
                c.is_whitespace()
            } else {
                c == ' ' || c == '\t'
            };
            if is_ws {
                idx -= c.len_utf8();
            } else {
                break;
            }
        }
        idx
    };
    i = skip_ws(i);
    if i > 0 && matches!(nt.as_bytes()[i - 1], b':' | b'#' | b'=') {
        i -= 1;
        i = skip_ws(i);
    }
    let before = &nt[..i];
    for label in labels {
        if before.ends_with(label) {
            let start = i - label.len();
            if has_word_boundary_before(nt, start) {
                pin = pin.min(start);
            }
        }
    }
    pin
}

fn pin_private_key(buf: &str) -> usize {
    const HEADERS: &[&str] = &[
        "-----BEGIN PRIVATE KEY-----",
        "-----BEGIN RSA PRIVATE KEY-----",
        "-----BEGIN EC PRIVATE KEY-----",
        "-----BEGIN OPENSSH PRIVATE KEY-----",
        "-----BEGIN ENCRYPTED PRIVATE KEY-----",
    ];
    let mut pin = buf.len();
    for h in HEADERS {
        let l = trailing_prefix_len(buf, h);
        if l > 0 {
            pin = pin.min(buf.len() - l);
        }
    }
    pin
}

fn pin_assignment(buf: &str) -> usize {
    const KEYWORDS: &[&str] = &[
        "password",
        "passwd",
        "pwd",
        "token",
        "api_key",
        "api-key",
        "apikey",
        "x-api-key",
        "x_api_key",
        "x-api_key",
        "x_api-key",
        "x-apikey",
        "x_apikey",
        "secret",
        "client_secret",
        "client-secret",
        "secret_key",
        "secret-key",
        "access_token",
        "access-token",
        "refresh_token",
        "refresh-token",
        "auth_token",
        "auth-token",
        "database_password",
        "database-password",
        "private_key",
        "private-key",
        "connection_string",
        "connection-string",
        "aws_secret_access_key",
        "aws_session_token",
        "twilio_auth_token",
        "azure_client_secret",
    ];
    let mut pin = buf.len();

    // Case 1: trailing partial keyword prefix at \b
    let max_kw = 21;
    let scan_start = floor_char_boundary(buf, buf.len().saturating_sub(max_kw));
    for (rel, _) in buf[scan_start..].char_indices() {
        let pos = scan_start + rel;
        if !has_word_boundary_before(buf, pos) {
            continue;
        }
        let suffix = &buf[pos..];
        if suffix.is_ascii()
            && KEYWORDS.iter().any(|kw| {
                kw.len() >= suffix.len() && kw[..suffix.len()].eq_ignore_ascii_case(suffix)
            })
        {
            pin = pin.min(pos);
            break;
        }
    }

    // Case 2: keyword + ["']? + [ \t]* + [:|=]? + [ \t]*
    let b = buf.as_bytes();
    let mut i = b.len();
    while i > 0 && matches!(b[i - 1], b' ' | b'\t') {
        i -= 1;
    }
    if i > 0 && matches!(b[i - 1], b':' | b'=') {
        i -= 1;
        while i > 0 && matches!(b[i - 1], b' ' | b'\t') {
            i -= 1;
        }
    }
    if i > 0 && matches!(b[i - 1], b'"' | b'\'') {
        i -= 1;
    }
    for kw in KEYWORDS {
        if i >= kw.len() {
            let start = i - kw.len();
            if buf.is_char_boundary(start)
                && has_word_boundary_before(buf, start)
                && buf[start..i].eq_ignore_ascii_case(kw)
            {
                pin = pin.min(start);
            }
        }
    }
    pin
}

fn pin_phone(buf: &str, extension: bool) -> usize {
    let b = buf.as_bytes();
    if b.is_empty() {
        return 0;
    }
    // Plus, first digit, 14 groups of up to four bytes and an optional x + six digits.
    let limit = b.len().saturating_sub(if extension { 65 } else { 64 });
    let mut i = b.len();
    while i > limit {
        let c = b[i - 1];
        if c == b'+' {
            return i - 1;
        }
        if c.is_ascii_digit()
            || matches!(c, b' ' | b'(' | b')' | b'-')
            || (extension && matches!(c, b'x' | b'X'))
        {
            i -= 1;
        } else {
            break;
        }
    }
    buf.len()
}

fn pin_email_v2(buf: &str) -> usize {
    // Domain letters can occupy multiple bytes. Keep the mailbox pinned
    // through an incomplete Unicode domain and a split Markdown escape.
    let mut start = buf.len();
    let mut has_at = false;
    for (index, c) in buf.char_indices().rev() {
        if c == '@' {
            has_at = true;
        } else if !c.is_alphabetic() && !c.is_ascii_digit() && !r".!#$%&'*+/=?^_{}|~^-\".contains(c)
        {
            break;
        }
        start = index;
    }
    if !has_at {
        // The local part is ASCII and bounded, even when a long Unicode
        // word or a backslash precedes a new candidate.
        start = start.max(buf.floor_char_boundary(buf.len().saturating_sub(64)));
    }
    start
}

fn pin_email(buf: &str) -> usize {
    let b = buf.as_bytes();
    let mut i = b.len();
    let mut has_at = false;
    while i > 0 {
        let c = b[i - 1];
        if c == b'@' {
            has_at = true;
            i -= 1;
        } else if c.is_ascii_alphanumeric() || b".!#$%&'*+/=?^_{}|~^-".contains(&c) {
            i -= 1;
        } else {
            break;
        }
    }
    let tok_len = b.len() - i;
    if tok_len == 0 {
        return buf.len();
    }
    if has_at || tok_len <= 65 {
        i
    } else {
        buf.len()
    }
}

fn pin_original_pattern(detector_id: &str, buf: &str) -> usize {
    match detector_id {
        "cloudflareToken@v1" => {
            pin_ws_credential(buf, &["CLOUDFLARE_API_TOKEN", "CF_API_TOKEN"], true)
        }
        "datadogKey@v1" => pin_ws_credential(
            buf,
            &[
                "DD_API_KEY",
                "DD-API-KEY",
                "DD_API-KEY",
                "DD-API_KEY",
                "DATADOG_API_KEY",
                "DATADOG-API-KEY",
                "DATADOG_API-KEY",
                "DATADOG-API_KEY",
            ],
            false,
        ),
        "authorization@v1" => pin_authorization(buf),
        "terraformToken@v1" => {
            let b = buf.as_bytes();
            let mut i = b.len();
            while i > 0
                && (b[i - 1].is_ascii_alphanumeric() || matches!(b[i - 1], b'_' | b'-' | b'.'))
            {
                i -= 1;
            }
            let tok_len = b.len() - i;
            if tok_len == 0 || tok_len > 152 {
                buf.len()
            } else {
                i
            }
        }
        _ => {
            let prefixes: (&[&str], bool) = match detector_id {
                "githubPat@v1" => (&["ghp_", "github_pat_"], false),
                "githubApp@v1" => (&["gho_", "ghu_", "ghs_"], false),
                "gitlabToken@v1" => (&["glpat-"], false),
                "awsAccessKeyId@v1" => (&["AKIA", "ASIA"], false),
                "googleApiKey@v1" => (&["AIza"], false),
                "azureStorage@v1" => (&["AccountKey="], true),
                "stripeKey@v1" => (&["sk_", "rk_"], false),
                "openAiKey@v1" => (&["sk-proj-", "sk-svcacct-"], false),
                "anthropicKey@v1" => (&["sk-ant-api"], false),
                "huggingFaceToken@v1" => (&["hf_"], false),
                "slackToken@v1" => (&["xoxb-", "xoxa-", "xoxp-", "xoxr-", "xoxs-"], false),
                "discordWebhook@v1" => (
                    &[
                        "https://discord.com/api/webhooks/",
                        "https://discordapp.com/api/webhooks/",
                    ],
                    false,
                ),
                "twilioKeyId@v1" => (&["SK"], false),
                "sendgridKey@v1" => (&["SG."], false),
                "npmToken@v1" => (&["npm_"], false),
                "pypiToken@v1" => (&["pypi-AgEIcHlwaS5vcmc"], false),
                "dockerToken@v1" => (&["dckr_pat_"], false),
                "vercelToken@v1" => (&["vcp_"], false),
                "sentryToken@v1" => (&["sntrys_", "sntryu_", "sntryo_"], false),
                "jwt@v1" => (&["eyJ"], false),
                "databasePassword@v1" => (
                    &[
                        "postgres://",
                        "postgresql://",
                        "mysql://",
                        "mongodb://",
                        "mongodb+srv://",
                        "redis://",
                        "rediss://",
                    ],
                    true,
                ),
                _ => return 0,
            };
            pin_non_ws_prefixed(buf, prefixes.0, prefixes.1)
        }
    }
}

fn pin_non_ws_prefixed(buf: &str, prefixes: &[&str], case_insensitive: bool) -> usize {
    let b = buf.as_bytes();
    let mut ws = b.len();
    while ws > 0 && !matches!(b[ws - 1], b' ' | b'\t' | b'\r' | b'\n') {
        ws -= 1;
    }
    if ws == b.len() {
        return buf.len();
    }
    let token = &buf[ws..];
    for (rel, _) in token.char_indices() {
        let candidate = &token[rel..];
        let matched = prefixes.iter().any(|p| {
            let cmp_len = candidate.len().min(p.len());
            if !candidate.is_char_boundary(cmp_len) {
                return false;
            }
            if case_insensitive {
                candidate[..cmp_len].eq_ignore_ascii_case(&p[..cmp_len])
            } else {
                candidate[..cmp_len] == p[..cmp_len]
            }
        });
        if matched {
            return ws + rel;
        }
    }
    buf.len()
}

fn pin_ws_credential(buf: &str, keywords: &[&str], allow_dash_underscore: bool) -> usize {
    let mut pin = buf.len();
    let max_kw = keywords.iter().map(|k| k.len()).max().unwrap_or(0);
    let scan_start = floor_char_boundary(buf, buf.len().saturating_sub(max_kw));
    for (rel, _) in buf[scan_start..].char_indices() {
        let pos = scan_start + rel;
        if !has_word_boundary_before(buf, pos) {
            continue;
        }
        let suffix = &buf[pos..];
        if suffix.is_ascii()
            && keywords.iter().any(|kw| {
                kw.len() >= suffix.len() && kw[..suffix.len()].eq_ignore_ascii_case(suffix)
            })
        {
            pin = pin.min(pos);
            break;
        }
    }
    let b = buf.as_bytes();
    let mut i = b.len();
    while i > 0 {
        let c = b[i - 1];
        let is_val = if allow_dash_underscore {
            c.is_ascii_alphanumeric() || c == b'_' || c == b'-'
        } else {
            c.is_ascii_hexdigit()
        };
        if is_val {
            i -= 1;
        } else {
            break;
        }
    }
    if i > 0 && matches!(b[i - 1], b'"' | b'\'') {
        i -= 1;
    }
    while i > 0 && matches!(b[i - 1], b' ' | b'\t') {
        i -= 1;
    }
    if i > 0 && matches!(b[i - 1], b':' | b'=') {
        i -= 1;
        while i > 0 && matches!(b[i - 1], b' ' | b'\t') {
            i -= 1;
        }
    }
    for kw in keywords {
        if i >= kw.len() {
            let start = i - kw.len();
            if buf.is_char_boundary(start)
                && has_word_boundary_before(buf, start)
                && buf[start..i].eq_ignore_ascii_case(kw)
            {
                pin = pin.min(start);
            }
        }
    }
    pin
}

fn pin_authorization(buf: &str) -> usize {
    const AUTH: &str = "authorization";
    let mut pin = buf.len();
    let scan_start = floor_char_boundary(buf, buf.len().saturating_sub(AUTH.len()));
    for (rel, _) in buf[scan_start..].char_indices() {
        let pos = scan_start + rel;
        if !has_word_boundary_before(buf, pos) {
            continue;
        }
        let suffix = &buf[pos..];
        if suffix.is_ascii()
            && suffix.len() <= AUTH.len()
            && AUTH[..suffix.len()].eq_ignore_ascii_case(suffix)
        {
            pin = pin.min(pos);
            break;
        }
    }

    let b = buf.as_bytes();
    let mut i = b.len();
    // Skip trailing token value bytes.
    while i > 0
        && (b[i - 1].is_ascii_alphanumeric()
            || matches!(b[i - 1], b'+' | b'/' | b'_' | b'=' | b'~' | b'.' | b'-'))
    {
        i -= 1;
    }
    while i > 0 && matches!(b[i - 1], b' ' | b'\t') {
        i -= 1;
    }
    // Skip optional partial or full "basic" / "bearer"
    for scheme in ["bearer", "basic"] {
        for len in (1..=scheme.len()).rev() {
            if i >= len
                && buf.is_char_boundary(i - len)
                && buf[i - len..i].eq_ignore_ascii_case(&scheme[..len])
            {
                let before_scheme = i - len;
                if before_scheme == 0 || !is_word_byte(b[before_scheme - 1]) {
                    i = before_scheme;
                    break;
                }
            }
        }
    }
    while i > 0 && matches!(b[i - 1], b' ' | b'\t') {
        i -= 1;
    }
    if i > 0 && b[i - 1] == b':' {
        i -= 1;
        while i > 0 && matches!(b[i - 1], b' ' | b'\t') {
            i -= 1;
        }
    }
    if i >= AUTH.len() {
        let start = i - AUTH.len();
        if buf.is_char_boundary(start)
            && has_word_boundary_before(buf, start)
            && buf[start..i].eq_ignore_ascii_case(AUTH)
        {
            pin = pin.min(start);
        }
    }
    pin
}

fn floor_char_boundary(s: &str, mut index: usize) -> usize {
    if index >= s.len() {
        return s.len();
    }
    while index > 0 && !s.is_char_boundary(index) {
        index -= 1;
    }
    index
}
