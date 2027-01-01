#![warn(missing_docs)]
//! Authored UniFFI conversion boundary; detection, policy decisions, bounds, and
//! lifecycle state live in the Rust core. Regenerate language wrappers after edits.
//! Errors and diagnostics do not expose input. Result policy/rule labels are
//! caller-controlled and must not be treated as content-free diagnostics.
use ondevice_guard_core as core;
use std::sync::Arc;
uniffi::setup_scaffolding!();

macro_rules! mapped_enum {
    ($(#[$enum_doc:meta])* $name:ident { $($(#[$variant_doc:meta])* $variant:ident),+ $(,)? }) => {
        $(#[$enum_doc])*
        #[derive(Debug, Clone, Copy, uniffi::Enum)]
        pub enum $name {
            $($(#[$variant_doc])* $variant),+
        }

        impl From<core::$name> for $name {
            fn from(value: core::$name) -> Self {
                match value {
                    $(core::$name::$variant => Self::$variant),+
                }
            }
        }

        impl From<$name> for core::$name {
            fn from(value: $name) -> Self {
                match value {
                    $($name::$variant => Self::$variant),+
                }
            }
        }
    }
}
mapped_enum!(
    /// A policy decision, combined by precedence: block, needsReview, redact, warn, allow.
    /// A decision is not approval to transmit input; callers must handle status and coverage too.
    Action {
        /// No configured rule requested a stronger decision.
        Allow,
        /// A configured match or optional unavailability requested warning handling.
        Warn,
        /// A transformed copy is available only when status is also complete.
        Redact,
        /// Automated release is withheld pending application review.
        NeedsReview,
        /// A rule requires the application to block the content.
        Block,
    }
);
mapped_enum!(
    /// Terminal evaluation state. Complete describes required rule coverage, not the
    /// absence of all sensitive information or credential validity.
    Status {
        /// Every required rule completed; optional rules may still have warnings.
        Complete,
        /// At least one required rule or final deadline check was unavailable.
        Incomplete,
        /// Explicit cancellation won the terminal-result race.
        Canceled,
        /// An internal failure prevented evaluation.
        Failed,
    }
);
mapped_enum!(
    /// Supported deterministic candidate checks; none verifies issuance or account existence.
    Detector {
        /// Nonzero normalized 13–19 digit candidates passing the Luhn checksum.
        PaymentCard,
        /// Normalized IBAN length/checksum checks for the declared country subset.
        Iban,
        /// Normalized formatted or explicitly labeled US SSN structures.
        UsSsn,
        /// Selected case-sensitive GitHub PAT shapes in original text.
        GithubPat,
        /// Supported PEM private-key headers, matching footers, and base64-shaped bodies.
        PrivateKey,
        /// A bounded Rust regex scanning original text without normalization.
        CustomRegex,
    }
);
mapped_enum!(
    /// Policy fallback when a rule cannot complete; required rules cannot record only a warning.
    Unavailable {
        /// Escalates to warn for an optional unavailable rule.
        RecordWarning,
        /// Escalates to needsReview when this rule is unavailable.
        NeedsReview,
        /// Escalates to block when this rule is unavailable.
        Block,
    }
);
mapped_enum!(
    /// Whether a selected rule completed or why its coverage is unavailable.
    CoverageState {
        /// The rule scanned the full input within its configured bounds.
        Completed,
        /// An earlier blocking match short-circuited this rule.
        Skipped,
        /// A resource budget, interruption, or deadline prevented completion.
        LimitExceeded,
        /// The supported private-key structure was malformed or unterminated.
        Failed,
        /// The evaluation was canceled before this rule completed.
        Canceled,
    }
);
mapped_enum!(
    /// Outcome of competing with terminal publication. Repeated cancellation is safe.
    CancelAck {
        /// Cancellation published the terminal canceled result.
        Requested,
        /// A terminal result or explicit release already won.
        AlreadyTerminal,
    }
);

/// Content-free admission, reference, and artifact errors. Errors never include input or compiler text.
#[derive(Debug, uniffi::Error)]
pub enum GuardError {
    /// Engine limits violate a supported bound or cross-field constraint.
    InvalidConfiguration {
        /// Optional fixed content-free camelCase structural reason token.
        reason: Option<String>,
    },
    /// Policy structure, labels, allowlists, or fallback combinations are invalid.
    InvalidPolicy {
        /// Optional fixed content-free camelCase structural reason token.
        reason: Option<String>,
    },
    /// Custom regex syntax, width, or compilation budgets are unsupported.
    InvalidRegex {
        /// Optional fixed content-free camelCase structural reason token.
        reason: Option<String>,
    },
    /// The requested capability is not supported.
    UnsupportedCapability {
        /// Optional fixed content-free camelCase structural reason token.
        reason: Option<String>,
    },
    /// Input is malformed UTF-8 or contains unpaired UTF-16 surrogates.
    InvalidEncoding,
    /// Input exceeds the configured capture byte budget.
    InputTooLarge,
    /// Retained input, snapshot, handle, or live result-waiter quota is exhausted.
    ResourceLimit {
        /// Optional fixed content-free camelCase structural reason token.
        reason: Option<String>,
    },
    /// The bounded worker queue is full; no evaluation was admitted.
    Busy,
    /// Engine shutdown has started or its owner no longer exists.
    Closed,
    /// The snapshot belongs to a different engine.
    InvalidReference,
    /// The referenced snapshot or evaluation was explicitly released.
    ReleasedReference,
    /// No complete/redact artifact exists yet or for this terminal decision.
    ArtifactUnavailable,
    /// Engine initialization could not complete.
    InternalFailure,
}
impl std::fmt::Display for GuardError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for GuardError {}
impl From<core::DetailedError> for GuardError {
    fn from(e: core::DetailedError) -> Self {
        let reason = e.reason.map(str::to_owned);
        match e.kind {
            core::Error::InvalidConfiguration => Self::InvalidConfiguration { reason },
            core::Error::InvalidPolicy => Self::InvalidPolicy { reason },
            core::Error::InvalidRegex => Self::InvalidRegex { reason },
            core::Error::UnsupportedCapability => Self::UnsupportedCapability { reason },
            core::Error::InvalidEncoding => Self::InvalidEncoding,
            core::Error::InputTooLarge => Self::InputTooLarge,
            core::Error::ResourceLimit => Self::ResourceLimit { reason },
            core::Error::Busy => Self::Busy,
            core::Error::Closed => Self::Closed,
            core::Error::InvalidReference => Self::InvalidReference,
            core::Error::ReleasedReference => Self::ReleasedReference,
            core::Error::ArtifactUnavailable => Self::ArtifactUnavailable,
            core::Error::InternalFailure => Self::InternalFailure,
        }
    }
}
impl From<core::Error> for GuardError {
    fn from(e: core::Error) -> Self {
        core::DetailedError::from(e).into()
    }
}

/// Per-engine resource budgets. These bound admission and cooperative work, not
/// total process memory, FFI/caller copies, or hard real-time execution.
#[derive(Clone, uniffi::Record)]
pub struct Limits {
    /// Maximum captured UTF-8 bytes: 1–1,048,576; default 262,144.
    pub max_input_bytes: u32,
    /// Normalized UTF-8 bytes: at least max_input_bytes, at most 4,194,304; default 1,048,576.
    pub max_normalized_bytes: u32,
    /// Total findings per evaluation: 1–16,384; default 4,096.
    pub max_findings: u32,
    /// Retained original allocations, including job-held snapshots: 1–64; default 8.
    pub max_snapshots: u32,
    /// Retained original UTF-8 bytes: at least max_input_bytes, at most 16,777,216; default 1,048,576.
    pub max_retained_bytes: u32,
    /// Waiting jobs in addition to one active worker job: 1–32; default 4.
    pub max_queued_jobs: u32,
    /// Cooperative deadline including queue wait: 1–60,000 milliseconds; default 1,000.
    pub deadline_ms: u32,
}
impl From<Limits> for core::Limits {
    fn from(x: Limits) -> Self {
        Self {
            max_input_bytes: x.max_input_bytes,
            max_normalized_bytes: x.max_normalized_bytes,
            max_findings: x.max_findings,
            max_snapshots: x.max_snapshots,
            max_retained_bytes: x.max_retained_bytes,
            max_queued_jobs: x.max_queued_jobs,
            deadline_ms: x.deadline_ms,
        }
    }
}
/// One rule specification. Validation rejects incompatible fields and unsafe fallbacks.
#[derive(Clone, uniffi::Record)]
pub struct Rule {
    /// Caller-supplied identifier: 1–128 UTF-8 bytes; echoed unchanged in results.
    pub id: String,
    /// Selected detector kind.
    pub detector: Detector,
    /// Whether unavailability must make overall required coverage incomplete.
    pub required: bool,
    /// Match decision; validation accepts warn, redact, or block.
    pub on_match: Action,
    /// Explicit fallback when the selected scan cannot complete.
    pub on_unavailable: Unavailable,
    /// Required only for customRegex; scans original text and must have positive minimum width.
    pub pattern: Option<String>,
    /// Exact, case-sensitive detector-view matches scoped to this rule. Identifier terms must
    /// already be normalized; separators remain significant. Each term is 1–4,096
    /// UTF-8 bytes, with at most 64 terms per rule and 256 KiB total per policy.
    pub allowlist: Vec<String>,
}
impl From<Rule> for core::Rule {
    fn from(x: Rule) -> Self {
        Self {
            id: x.id,
            detector: x.detector.into(),
            required: x.required,
            on_match: x.on_match.into(),
            on_unavailable: x.on_unavailable.into(),
            pattern: x.pattern,
            allowlist: x.allowlist,
        }
    }
}
impl From<core::Rule> for Rule {
    fn from(x: core::Rule) -> Self {
        Self {
            id: x.id,
            detector: x.detector.into(),
            required: x.required,
            on_match: x.on_match.into(),
            on_unavailable: x.on_unavailable.into(),
            pattern: x.pattern,
            allowlist: x.allowlist,
        }
    }
}
/// Ordered rule specification with caller-defined identifiers; validate before admission.
#[derive(Clone, uniffi::Record)]
pub struct Policy {
    /// Caller-supplied identifier: 1–128 UTF-8 bytes; echoed unchanged in results.
    pub id: String,
    /// Caller-supplied version: 1–64 UTF-8 bytes; echoed unchanged in results.
    pub version: String,
    /// Rules in evaluation order; an earlier blocking match skips later scans.
    pub rules: Vec<Rule>,
}
impl From<Policy> for core::Policy {
    fn from(x: Policy) -> Self {
        Self {
            id: x.id,
            version: x.version,
            rules: x.rules.into_iter().map(Into::into).collect(),
        }
    }
}
/// Returns default per-engine resource budgets so callers can override individual fields cleanly.
#[uniffi::export]
pub fn default_limits() -> Limits {
    let x = core::Limits::default();
    Limits {
        max_input_bytes: x.max_input_bytes,
        max_normalized_bytes: x.max_normalized_bytes,
        max_findings: x.max_findings,
        max_snapshots: x.max_snapshots,
        max_retained_bytes: x.max_retained_bytes,
        max_queued_jobs: x.max_queued_jobs,
        deadline_ms: x.deadline_ms,
    }
}

/// Normalizes an identifier-view allowlist term using the engine's exact NFKC,
/// ASCII uppercase, and invisible-character stripping pipeline.
#[uniffi::export]
pub fn normalize_allowlist_term(term: String) -> Result<String, GuardError> {
    Ok(core::normalize_allowlist_term(&term)?)
}

/// Normalizes a lexicon term or allowlist entry using the engine's exact lexicon pipeline:
/// NFKC, invisible stripping, Unicode lowercase, and optional homoglyph/diacritic/leetspeak folding.
#[uniffi::export]
pub fn normalize_lexicon_term(term: String, fold_obfuscation: bool) -> Result<String, GuardError> {
    Ok(core::normalize_lexicon_term(&term, fold_obfuscation)?)
}

/// Returns the five required built-in rules with redact-on-match and
/// needsReview-on-unavailability. Custom regexes are opt-in.
#[uniffi::export]
pub fn default_policy() -> Policy {
    let p = core::Policy::default();
    Policy {
        id: p.id,
        version: p.version,
        rules: p.rules.into_iter().map(Into::into).collect(),
    }
}

/// Fixed, content-free developer notice, claimed once across native adapters.
/// The host adapter must pass false outside debug builds. This never prints or
/// opens a link; generated constructor hooks choose the host's logging sink.
#[uniffi::export]
pub fn take_developer_notice(debug_enabled: bool) -> Option<String> {
    core::take_developer_notice(debug_enabled).map(str::to_owned)
}

/// A candidate span in the immutable original input. Ranges are half-open and
/// conservatively expanded to extended grapheme boundaries. No matched text is copied.
#[derive(Clone, uniffi::Record)]
pub struct Finding {
    /// Inclusive original UTF-8 byte offset.
    pub start_utf8: u32,
    /// Exclusive original UTF-8 byte offset.
    pub end_utf8: u32,
    /// Inclusive original UTF-16 code-unit offset.
    pub start_utf16: u32,
    /// Exclusive original UTF-16 code-unit offset.
    pub end_utf16: u32,
    /// Selected detector kind.
    pub detector: Detector,
    /// Caller-supplied rule identifier, echoed unchanged.
    pub rule_id: String,
    /// Fixed detector category; does not contain matched text.
    pub category: String,
    /// Fixed evidence label, currently deterministicPattern.
    pub evidence: String,
}
impl From<core::Finding> for Finding {
    fn from(x: core::Finding) -> Self {
        Self {
            start_utf8: x.start_utf8,
            end_utf8: x.end_utf8,
            start_utf16: x.start_utf16,
            end_utf16: x.end_utf16,
            detector: x.detector.into(),
            rule_id: x.rule_id,
            category: x.category,
            evidence: x.evidence,
        }
    }
}
/// Coverage for one selected rule, including content-free unavailability reasons.
#[derive(Clone, uniffi::Record)]
pub struct Coverage {
    /// Caller-supplied rule identifier, echoed unchanged.
    pub rule_id: String,
    /// Selected detector kind.
    pub detector: Detector,
    /// Whether unavailability must make overall required coverage incomplete.
    pub required: bool,
    /// Completion state of this rule.
    pub state: CoverageState,
    /// Original bytes processed; zero when complete coverage is unavailable.
    pub processed_utf8_bytes: u32,
    /// Fixed content-free reason token when unavailable; otherwise None.
    pub reason: Option<String>,
}
impl From<core::Coverage> for Coverage {
    fn from(x: core::Coverage) -> Self {
        Self {
            rule_id: x.rule_id,
            detector: x.detector.into(),
            required: x.required,
            state: x.state.into(),
            processed_utf8_bytes: x.processed_utf8_bytes,
            reason: x.reason,
        }
    }
}
/// Shared terminal metadata. Policy/rule labels are caller-controlled and can
/// contain caller data; this record is not the aggregate-only diagnostics API.
#[derive(Clone, uniffi::Record)]
pub struct EvaluationResult {
    /// Random content-independent evaluation identifier.
    pub evaluation_id: String,
    /// Random identifier binding this result to the captured immutable input.
    pub snapshot_id: String,
    /// Caller-supplied policy identifier.
    pub policy_id: String,
    /// Caller-supplied policy version.
    pub policy_version: String,
    /// Terminal required-coverage state.
    pub status: Status,
    /// Strongest decision after match and unavailability fallbacks.
    pub action: Action,
    /// Candidate metadata sorted by original byte range and rule identifier.
    pub findings: Vec<Finding>,
    /// One entry per selected rule, in policy order.
    pub coverage: Vec<Coverage>,
    /// Fixed content-free reason tokens; may repeat across rules.
    pub warnings: Vec<String>,
    /// Worker execution microseconds, excluding queue wait; zero for immediate cancellation/failure.
    pub elapsed_micros: u64,
    /// Microseconds spent waiting in the bounded queue before worker execution.
    pub queue_wait_micros: u64,
}
impl From<core::EvaluationResult> for EvaluationResult {
    fn from(x: core::EvaluationResult) -> Self {
        Self {
            evaluation_id: x.evaluation_id,
            snapshot_id: x.snapshot_id,
            policy_id: x.policy_id,
            policy_version: x.policy_version,
            status: x.status.into(),
            action: x.action.into(),
            findings: x.findings.into_iter().map(Into::into).collect(),
            coverage: x.coverage.into_iter().map(Into::into).collect(),
            warnings: x.warnings,
            elapsed_micros: x.elapsed_micros,
            queue_wait_micros: x.queue_wait_micros,
        }
    }
}

/// Atomic v2 redaction response. Never log `report_json` or `redacted_text`.
#[derive(Clone, uniffi::Record)]
pub struct PackRedaction {
    /// Local v2 report JSON with pinned detector IDs and coverage.
    pub report_json: String,
    /// Transformed copy strictly for `complete/redact`; None for all other outcomes.
    pub redacted_text: Option<String>,
}
/// Fixed capability declaration for this implementation; not an accuracy claim.
#[derive(Clone, uniffi::Record)]
pub struct Capabilities {
    /// Metadata schema version, currently 1.
    pub schema_version: u32,
    /// Version of the compiled Rust core.
    pub core_version: String,
    /// Fixed execution profile, currently strictLocal.
    pub profile: String,
    /// Supported detector kinds; custom rules require their own patterns.
    pub detectors: Vec<Detector>,
    /// Declared IBAN country subset.
    pub iban_countries: Vec<String>,
    /// Whether local LLM semantic escalation is implemented (true).
    pub models: bool,
    /// Whether OCR is implemented (false).
    pub ocr: bool,
    /// Whether image inputs are implemented (false).
    pub images: bool,
    /// Whether streaming holdback evaluation is implemented (true).
    pub streaming: bool,
}
impl From<core::Capabilities> for Capabilities {
    fn from(x: core::Capabilities) -> Self {
        Self {
            schema_version: x.schema_version,
            core_version: x.core_version,
            profile: x.profile,
            detectors: x.detectors.into_iter().map(Into::into).collect(),
            iban_countries: x.iban_countries,
            models: x.models,
            ocr: x.ocr,
            images: x.images,
            streaming: x.streaming,
        }
    }
}
/// Local per-engine activity. No content or identifiers are retained.
#[derive(Clone, uniffi::Record)]
pub struct ImpactMetrics {
    /// Text evaluations with complete status, including clean results.
    pub texts_evaluated: u64,
    /// Complete evaluations with at least one finding or a non-allow decision.
    pub texts_flagged: u64,
    /// Individual findings in complete evaluations, including overlapping rules.
    pub findings: u64,
    /// Complete evaluations whose final action was warn.
    pub warnings_issued: u64,
    /// Complete evaluations whose final action was redact, even if unread.
    pub redact_decisions: u64,
    /// Complete evaluations whose final action was block.
    pub block_decisions: u64,
    /// Complete evaluations whose final action was needs review.
    pub review_decisions: u64,
    /// Evaluations whose transformed copy was read successfully at least once.
    pub texts_redacted: u64,
    /// Merged spans replaced in those copies, counted once per evaluation.
    pub redactions_performed: u64,
    /// Terminal text checks with incomplete coverage or an expired deadline.
    pub incomplete_evaluations: u64,
    /// Text checks where cancellation won before a terminal result.
    pub canceled_evaluations: u64,
    /// Text checks ending in internal failure.
    pub failed_evaluations: u64,
    /// Streams that finished without a hold, counted once per stream.
    pub streams_finished: u64,
    /// Streams that terminated on a hold, excluding explicit cancellation.
    pub streams_held: u64,
    /// Merged spans replaced in emitted chunks, even before a later hold.
    pub stream_redactions: u64,
    /// Successful JSON protection calls, including unchanged documents.
    pub json_documents_checked: u64,
    /// Successful JSON calls that replaced at least one value.
    pub json_documents_redacted: u64,
    /// JSON values replaced across successful document transformations.
    pub json_values_redacted: u64,
    /// Successful alias transformations that replaced at least one span.
    pub texts_pseudonymized: u64,
}

/// Aggregate diagnostics without input, input hashes, snapshot IDs, policy labels,
/// patterns, or matched values. Counters are sampled and need not form one atomic snapshot.
#[derive(Clone, uniffi::Record)]
pub struct Diagnostics {
    /// Diagnostics schema version, currently 2.
    pub schema_version: u32,
    /// Version of the compiled core.
    pub core_version: String,
    /// Fixed execution profile, currently strictLocal.
    pub profile: String,
    /// Worker-dequeued evaluations, including canceled/released jobs.
    pub completed_evaluations: u64,
    /// Aggregate measured execution microseconds, excluding queue wait.
    pub total_execution_micros: u64,
    /// Aggregate queue-wait microseconds before worker execution started.
    pub total_queue_wait_micros: u64,
    /// Evaluations that finished with `Status::Incomplete`.
    pub incomplete_evaluations: u64,
    /// Evaluations observed canceled before completion.
    pub canceled_evaluations: u64,
    /// Admission attempts rejected with `Busy` due to a full queue.
    pub rejected_busy: u64,
    /// Approximate jobs currently waiting in the bounded queue.
    pub queued_jobs: u64,
    /// Live unreleased evaluation handles tracked by this engine.
    pub unreleased_jobs: u64,
    /// Bytes in retained original allocations, including job-held captures.
    pub retained_input_bytes: u64,
    /// Retained original allocations, including job-held captures.
    pub retained_snapshots: u64,
    /// Whether admission is closed; does not by itself imply worker exit.
    pub closing: bool,
}

/// Immutable engine-owned captured text. Explicit release prevents new jobs;
/// already-admitted jobs retain their own input reference until worker cleanup.
#[derive(uniffi::Object)]
pub struct TextSnapshot {
    inner: Arc<core::TextSnapshot>,
}
#[uniffi::export]
impl TextSnapshot {
    /// Random content-independent reference identifier.
    pub fn id(&self) -> String {
        self.inner.id().into()
    }
    /// Idempotently invalidates this snapshot for new jobs. Admitted jobs can
    /// retain its original allocation until their cooperative worker cleanup.
    pub fn release(&self) {
        self.inner.release();
    }
}
/// Shareable immutable policy validated and compiled by the core.
/// It owns no snapshot text; dispose its language wrapper when no longer needed.
#[derive(uniffi::Object)]
pub struct ValidatedPolicy {
    inner: Arc<core::ExecutionPlan>,
}
mapped_enum!(
    /// Controls how confirmed matches affect streaming output emission.
    StreamEmitMode {
        /// Optimistic prefix-finalized redaction; holds on Block/NeedsReview/Incomplete.
        RedactInStream,
        /// Strict atomic policy release; holds on first confirmed Redact/NeedsReview/Block.
        HoldOnMatch,
    }
);
mapped_enum!(
    /// Controls streaming admission for unbounded customRegex@v1 rules.
    UnboundedCustomMode {
        /// Reject unbounded custom regexes at start_stream with InvalidConfiguration.
        Reject,
        /// Admit unbounded custom regexes by holding all output until finish().
        BufferUntilFinish,
    }
);
mapped_enum!(
    /// Declared operational privacy profile of a host local LLM harness adapter.
    AdapterProfile {
        /// Strictly local on-device harness with zero SDK/service network requests.
        StrictLocal,
        /// OS-managed local runtime (e.g. Android ML Kit GenAI / AICore).
        ManagedServices,
    }
);
mapped_enum!(
    /// Closed, content-free failure vocabulary reported by host local LLM adapters.
    AdapterFailureReason {
        /// OS or local model runtime is unavailable on this device/OS version.
        AdapterUnavailable,
        /// OS/local model triggered its own built-in safety refusal on the input.
        AdapterSafetyRefusal,
        /// Host adapter exceeded its execution timeout.
        AdapterTimeout,
        /// Host adapter observed cancellation before producing a verdict.
        AdapterCanceled,
        /// Local LLM runtime is busy and rejected admission.
        AdapterBusy,
        /// Device memory ceiling prevented loading or running the local model.
        AdapterMemoryLimit,
        /// Adapter privacy profile did not satisfy the policy privacyProfile.
        AdapterPolicyMismatch,
        /// Unspecified local runtime or parsing failure.
        AdapterError,
    }
);
mapped_enum!(
    /// Outcome of submitting or failing a pending Phase-2 semantic escalation.
    SubmitAck {
        /// Submission won the race and published the terminal evaluation result.
        Accepted,
        /// A terminal result already won (timeout, cancel, shutdown, or duplicate submit).
        AlreadyTerminal,
    }
);

/// Configuration for a bounded streaming evaluation session.
#[derive(Clone, uniffi::Record)]
pub struct StreamConfig {
    /// Emission trust model (`RedactInStream` or `HoldOnMatch`).
    pub emit_mode: StreamEmitMode,
    /// Per-push cooperative scan deadline in milliseconds (1..=60,000; default 1,000).
    pub per_push_deadline_ms: u32,
    /// Maximum total UTF-8 bytes accepted across the stream.
    pub max_session_bytes: u32,
    /// Maximum retained unemitted holdback bytes.
    pub max_holdback_bytes: u32,
    /// Maximum consecutive stripped invisible/bidi bytes in identifier view.
    pub max_invisible_run_bytes: u32,
    /// Maximum UTF-8 bytes in a single extended grapheme cluster.
    pub max_grapheme_bytes: u32,
    /// Admission behavior for custom regexes without a bounded match length.
    pub unbounded_custom_mode: UnboundedCustomMode,
}
impl From<StreamConfig> for core::StreamConfig {
    fn from(x: StreamConfig) -> Self {
        Self {
            emit_mode: x.emit_mode.into(),
            per_push_deadline_ms: x.per_push_deadline_ms,
            max_session_bytes: x.max_session_bytes,
            max_holdback_bytes: x.max_holdback_bytes,
            max_invisible_run_bytes: x.max_invisible_run_bytes,
            max_grapheme_bytes: x.max_grapheme_bytes,
            unbounded_custom_mode: x.unbounded_custom_mode.into(),
        }
    }
}

/// Incremental outcome returned by `StreamSession.push_utf8` or `push_text`.
/// Never log `text` or `report_json`.
#[derive(Clone, uniffi::Record)]
pub struct StreamStepResult {
    /// True when the session latched a terminal hold; no further text will emit.
    pub held: bool,
    /// Newly confirmed safe or inline-redacted text prefix (empty when held).
    pub text: String,
    /// Unemitted bytes currently held back inside the session window.
    pub withheld_utf8: u32,
    /// Cumulative original UTF-8 bytes accounted as emitted so far.
    pub emitted_utf8: u32,
    /// Cumulative finalized findings recorded so far.
    pub findings_count: u32,
    /// True if any earlier step emitted nonempty prefix text before holding.
    pub had_partial_output: bool,
    /// Terminal local report JSON when `held == true`; None while streaming.
    pub report_json: Option<String>,
}

/// Terminal outcome returned by `StreamSession.finish`. Never log `emitted_text` or `report_json`.
#[derive(Clone, uniffi::Record)]
pub struct StreamFinalResult {
    /// Final flushed prefix/tail text (empty if held or already finished).
    pub emitted_text: String,
    /// Whether the session terminated in a held state.
    pub held: bool,
    /// True if any nonempty text was emitted prior to terminal completion or hold.
    pub had_partial_output: bool,
    /// Complete terminal local report JSON across the full logical stream.
    pub report_json: String,
}

/// Immutable, nonce-bound escalation request pulled by a host local LLM adapter.
/// Treat `input_text` as private; never log it.
#[derive(Clone, uniffi::Record)]
pub struct EscalationRequest {
    /// Escalation request schema version, currently 1.
    pub schema_version: u32,
    /// Content-independent evaluation identifier.
    pub evaluation_id: String,
    /// Content-independent snapshot identifier.
    pub snapshot_id: String,
    /// Random 128-bit hex nonce binding the verdict to this escalation.
    pub request_nonce: String,
    /// Caller-configured semantic escalation rule identifier.
    pub rule_id: String,
    /// Bounded, optionally Tier-0 pre-redacted input text for local LLM evaluation.
    pub input_text: String,
    /// Closed camelCase list of semantic categories the verdict must judge.
    pub requested_categories: Vec<String>,
    /// Remaining timeout budget in milliseconds when pulled.
    pub deadline_remaining_ms: u32,
    /// Privacy profile required by the policy.
    pub required_privacy_profile: AdapterProfile,
}

/// Bounded Rust-owned streaming evaluation session with dynamic prefix-automaton holdback.
#[derive(uniffi::Object)]
pub struct StreamSession {
    inner: Arc<core::StreamSession>,
}
#[uniffi::export]
impl StreamSession {
    /// Random content-independent reference identifier.
    pub fn id(&self) -> String {
        self.inner.id().into()
    }
    /// Configured emission trust model.
    pub fn emit_mode(&self) -> StreamEmitMode {
        self.inner.emit_mode().into()
    }
    /// Pushes arbitrary UTF-8 bytes, buffering 1–3 incomplete trailing UTF-8 sequence bytes
    /// across BPE token boundaries.
    pub fn push_utf8(&self, bytes: Vec<u8>) -> Result<StreamStepResult, GuardError> {
        self.map_step(self.inner.push_utf8(&bytes)?)
    }
    /// Pushes a valid UTF-8 text chunk.
    pub fn push_text(&self, chunk: String) -> Result<StreamStepResult, GuardError> {
        self.map_step(self.inner.push_text(&chunk)?)
    }
    /// Finalizes the stream, flushing any remaining held tail and returning terminal metadata.
    pub fn finish(&self) -> Result<StreamFinalResult, GuardError> {
        let fin = self.inner.finish()?;
        let report_json = self.inner.encode_report_json(&fin.report)?;
        Ok(StreamFinalResult {
            emitted_text: fin.emitted_text,
            held: fin.held,
            had_partial_output: fin.had_partial_output,
            report_json,
        })
    }
    /// Competes with terminal completion, latching a canceled hold and zeroizing buffers.
    pub fn cancel(&self) -> CancelAck {
        self.inner.cancel().into()
    }
    /// Idempotently invalidates future operations and zeroizes retained buffers.
    pub fn release(&self) {
        self.inner.release();
    }
}
impl StreamSession {
    fn map_step(&self, step: core::StreamStep) -> Result<StreamStepResult, GuardError> {
        match step {
            core::StreamStep::Emit {
                text,
                withheld_utf8,
                emitted_utf8,
                findings_count,
            } => Ok(StreamStepResult {
                held: false,
                text,
                withheld_utf8,
                emitted_utf8,
                findings_count,
                had_partial_output: false,
                report_json: None,
            }),
            core::StreamStep::Held {
                report,
                had_partial_output,
            } => {
                let report_json = self.inner.encode_report_json(&report)?;
                Ok(StreamStepResult {
                    held: true,
                    text: String::new(),
                    withheld_utf8: 0,
                    emitted_utf8: 0,
                    findings_count: report.findings.len() as u32,
                    had_partial_output,
                    report_json: Some(report_json),
                })
            }
        }
    }
}

/// Admitted evaluation. Dropping a language task does not guarantee cancellation;
/// cancel explicitly, await terminal metadata, then release retained resources.
#[derive(uniffi::Object)]
pub struct EvaluationHandle {
    inner: Arc<core::EvaluationHandle>,
}
#[uniffi::export]
impl EvaluationHandle {
    /// Random content-independent reference identifier.
    pub fn id(&self) -> String {
        self.inner.id().into()
    }
    /// Competes with terminal publication. Requested publishes canceled metadata
    /// immediately; worker interruption is cooperative. Repeated calls are safe.
    pub fn cancel(&self) -> CancelAck {
        self.inner.cancel().into()
    }
    /// Idempotently invalidates future result/artifact reads, cancels unfinished
    /// work, and drops retained metadata/artifacts. Host-owned copies remain.
    pub fn release(&self) {
        self.inner.release();
    }
    /// Awaits shared terminal metadata. Repeated reads return the same result
    /// until release; at most 64 live pending waits are registered per job.
    /// Task disposal is not cancellation; explicit release yields ReleasedReference.
    pub async fn result(&self) -> Result<EvaluationResult, GuardError> {
        Ok(self.inner.completion().await?.into())
    }
    /// A local v2 result with pinned IDs and per-rule provenance. Never log this string.
    pub async fn pack_report(&self) -> Result<String, GuardError> {
        Ok(self.inner.report_json().await?)
    }
    /// Atomically awaits completion and returns the local v2 report JSON plus a transformed
    /// copy strictly when `complete/redact`. Never log either field.
    pub async fn pack_redaction(&self) -> Result<PackRedaction, GuardError> {
        let (report_json, redacted_text) = self.inner.pack_redaction_json().await?;
        Ok(PackRedaction {
            report_json,
            redacted_text,
        })
    }
    /// Correction-first handoff. Does not read or modify the artifact.
    pub async fn can_submit(&self) -> Result<bool, GuardError> {
        Ok(self.inner.report().await?.can_submit())
    }
    /// Copies the artifact only for complete/redact. Returns ArtifactUnavailable
    /// otherwise, ReleasedReference after release, or Closed after shutdown starts.
    /// The returned host string is outside SDK zeroization and lifetime control.
    pub fn read_redacted_text(&self) -> Result<String, GuardError> {
        Ok(self.inner.read_redacted_text()?)
    }
    /// Awaits a Phase-2 semantic escalation request, enforcing `adapter_profile` on pull
    /// before releasing `input_text`. Returns None if no escalation is needed or rejected.
    pub async fn await_escalation(
        &self,
        adapter_profile: AdapterProfile,
    ) -> Result<Option<EscalationRequest>, GuardError> {
        let req = self.inner.await_escalation(adapter_profile.into()).await?;
        Ok(req.map(|r| EscalationRequest {
            schema_version: r.schema_version,
            evaluation_id: r.evaluation_id,
            snapshot_id: r.snapshot_id,
            request_nonce: r.request_nonce,
            rule_id: r.rule_id,
            input_text: r.input_text,
            requested_categories: r
                .requested_categories
                .into_iter()
                .map(|c| c.id().to_owned())
                .collect(),
            deadline_remaining_ms: r.deadline_remaining_ms,
            required_privacy_profile: r.required_privacy_profile.into(),
        }))
    }
    /// Validates (max 8 KiB, strict schema) and submits a JSON semantic verdict.
    pub fn submit_escalation_verdict_json(&self, json: String) -> Result<SubmitAck, GuardError> {
        Ok(self.inner.submit_escalation_verdict_json(&json)?.into())
    }
    /// Reports a content-free adapter failure for a pending Phase-2 escalation.
    pub fn fail_escalation(
        &self,
        request_nonce: String,
        reason: AdapterFailureReason,
    ) -> Result<SubmitAck, GuardError> {
        Ok(self
            .inner
            .fail_escalation(&request_nonce, reason.into())?
            .into())
    }
}
/// Bounded local engine with one worker. Await shutdown for worker exit;
/// disposing a language wrapper alone is not a wait for shutdown.
#[derive(uniffi::Object)]
pub struct GuardEngine {
    inner: Arc<core::GuardEngine>,
}
#[uniffi::export]
impl GuardEngine {
    /// Configured capture UTF-8 byte budget; remains readable after shutdown.
    pub fn max_input_bytes(&self) -> u32 {
        self.inner.max_input_bytes()
    }
    /// Starts one worker with validated limits; None selects core defaults.
    /// Invalid bounds yield InvalidConfiguration; startup can yield InternalFailure.
    #[uniffi::constructor]
    pub fn new(limits: Option<Limits>) -> Result<Self, GuardError> {
        Ok(Self {
            inner: Arc::new(core::GuardEngine::new_without_developer_notice_detailed(
                limits.map(Into::into).unwrap_or_default(),
            )?),
        })
    }
    /// Fixed supported checks and explicit IBAN subset; readable after shutdown.
    pub fn capabilities(&self) -> Capabilities {
        self.inner.capabilities().into()
    }
    /// Validates 1–64 rules and shared custom-regex budgets. Invalid configuration
    /// yields InvalidPolicy/InvalidRegex; observing shutdown first yields Closed.
    /// Labels/patterns/allowlists are caller data and are not diagnostic-safe.
    pub fn validate_policy(&self, policy: Policy) -> Result<Arc<ValidatedPolicy>, GuardError> {
        Ok(Arc::new(ValidatedPolicy {
            inner: self
                .inner
                .validate_policy_detailed(policy.into())?
                .execution_plan(),
        }))
    }
    /// Compile a versioned, bounded local policy. No network or filesystem resolution.
    pub fn compile_plan(&self, document: String) -> Result<Arc<ValidatedPolicy>, GuardError> {
        Ok(Arc::new(ValidatedPolicy {
            inner: self.inner.compile_plan_detailed(&document)?,
        }))
    }
    /// Open a bounded deterministic scope. Release before discarding a wrapper.
    pub fn open_workflow(
        &self,
        policy: Arc<ValidatedPolicy>,
        candidate: Option<Arc<ValidatedPolicy>>,
        ttl_seconds: u32,
    ) -> Result<Arc<GuardWorkflow>, GuardError> {
        Ok(Arc::new(GuardWorkflow {
            inner: self.inner.open_workflow(
                policy.inner.clone(),
                candidate.map(|c| c.inner.clone()),
                ttl_seconds,
            )?,
        }))
    }
    /// Immutable public catalogue for this exact binary.
    pub fn pack_catalog(&self) -> Result<String, GuardError> {
        Ok(core::packs::catalog_json()?)
    }
    /// Checks UTF-8 encoding and the input byte budget, then captures a copy.
    /// Preflight InvalidEncoding/InputTooLarge can precede the Closed check.
    /// ResourceLimit covers retained original allocation and byte quotas.
    pub fn capture_utf8(&self, input: Vec<u8>) -> Result<Arc<TextSnapshot>, GuardError> {
        Ok(Arc::new(TextSnapshot {
            inner: self.inner.capture_utf8(&input)?,
        }))
    }
    /// Converts well-formed UTF-16 and captures a UTF-8 copy within the byte budget.
    /// Too many code units or converted bytes yield InputTooLarge; unpaired
    /// surrogates yield InvalidEncoding. Host adapters should bound before FFI conversion.
    pub fn capture_utf16(&self, input: Vec<u16>) -> Result<Arc<TextSnapshot>, GuardError> {
        Ok(Arc::new(TextSnapshot {
            inner: self.inner.capture_utf16(&input)?,
        }))
    }
    /// Admits a job before completion; deadline includes queue wait. Snapshots
    /// must belong to this engine and be unreleased. Policies may be shared.
    /// Busy means a full queue; ResourceLimit means 64 unreleased jobs. Closed,
    /// InvalidReference, and ReleasedReference reject unusable captures.
    pub fn start_text(
        &self,
        snapshot: Arc<TextSnapshot>,
        policy: Arc<ValidatedPolicy>,
    ) -> Result<Arc<EvaluationHandle>, GuardError> {
        Ok(Arc::new(EvaluationHandle {
            inner: self
                .inner
                .start_plan(&snapshot.inner, policy.inner.clone())?,
        }))
    }
    /// Admit a UI preview excluded from the engine's impact counts.
    pub fn start_preview(
        &self,
        snapshot: Arc<TextSnapshot>,
        policy: Arc<ValidatedPolicy>,
    ) -> Result<Arc<EvaluationHandle>, GuardError> {
        Ok(Arc::new(EvaluationHandle {
            inner: self
                .inner
                .start_preview(&snapshot.inner, policy.inner.clone())?,
        }))
    }

    /// Starts a bounded streaming evaluation session for a validated policy or compiled plan.
    /// Passing `None` uses `StreamConfig::default_for_plan` (72 KiB holdback if PrivateKey is active).
    pub fn start_stream(
        &self,
        policy: Arc<ValidatedPolicy>,
        config: Option<StreamConfig>,
    ) -> Result<Arc<StreamSession>, GuardError> {
        let cfg = config
            .map(Into::into)
            .unwrap_or_else(|| core::StreamConfig::default_for_plan(&policy.inner));
        Ok(Arc::new(StreamSession {
            inner: self.inner.start_stream(policy.inner.clone(), cfg)?,
        }))
    }
    /// Configures maximum concurrent in-flight semantic escalations (1..=8; default 2).
    pub fn set_max_pending_escalations(&self, max: u32) -> Result<(), GuardError> {
        Ok(self.inner.set_max_pending_escalations(max)?)
    }
    /// Once polled, closes admission, cancels unfinished work, revokes artifact
    /// reads, and awaits worker exit. Idempotent; existing completed metadata is
    /// retained until job release. Host-owned copies are outside SDK control.
    pub async fn shutdown(&self) {
        self.inner.close().await;
    }
    /// Samples aggregate counters and fixed identifiers, including after shutdown.
    /// No input, hashes, snapshot IDs, policy/rule labels, or patterns are included.
    pub fn diagnostics(&self) -> Diagnostics {
        let x = self.inner.diagnostics();
        Diagnostics {
            schema_version: x.schema_version,
            core_version: x.core_version,
            profile: x.profile,
            completed_evaluations: x.completed_evaluations,
            total_execution_micros: x.total_execution_micros,
            total_queue_wait_micros: x.total_queue_wait_micros,
            incomplete_evaluations: x.incomplete_evaluations,
            canceled_evaluations: x.canceled_evaluations,
            rejected_busy: x.rejected_busy,
            queued_jobs: x.queued_jobs,
            unreleased_jobs: x.unreleased_jobs,
            retained_input_bytes: x.retained_input_bytes,
            retained_snapshots: x.retained_snapshots,
            closing: x.closing,
        }
    }
    /// Read a coherent snapshot of in-memory impact counters.
    pub fn impact_metrics(&self) -> ImpactMetrics {
        let m = self.inner.impact_metrics();
        ImpactMetrics {
            texts_evaluated: m.texts_evaluated,
            texts_flagged: m.texts_flagged,
            findings: m.findings,
            warnings_issued: m.warnings_issued,
            redact_decisions: m.redact_decisions,
            block_decisions: m.block_decisions,
            review_decisions: m.review_decisions,
            texts_redacted: m.texts_redacted,
            redactions_performed: m.redactions_performed,
            incomplete_evaluations: m.incomplete_evaluations,
            canceled_evaluations: m.canceled_evaluations,
            failed_evaluations: m.failed_evaluations,
            streams_finished: m.streams_finished,
            streams_held: m.streams_held,
            stream_redactions: m.stream_redactions,
            json_documents_checked: m.json_documents_checked,
            json_documents_redacted: m.json_documents_redacted,
            json_values_redacted: m.json_values_redacted,
            texts_pseudonymized: m.texts_pseudonymized,
        }
    }

    /// Return an in-memory versioned impact snapshot. No network or disk I/O.
    pub fn export_impact_metrics(&self) -> Result<String, GuardError> {
        Ok(self.inner.export_impact_metrics_json()?)
    }

    /// Exports an allowlisted, strictly content-free JSON diagnostics bundle (PRD FR-6).
    /// Excludes all user text, content hashes, policy/rule labels, paths, URLs, and exceptions.
    pub fn export_diagnostics_bundle(&self) -> Result<String, GuardError> {
        Ok(self.inner.export_diagnostics_bundle_json()?)
    }
}

#[uniffi::export]
impl ValidatedPolicy {
    /// Includes caller-controlled rule and policy IDs. Not a diagnostic export.
    pub fn describe_plan(&self) -> String {
        self.inner.describe()
    }
}

/// Single-flight, explicitly revocable workflow scope.
#[derive(uniffi::Object)]
pub struct GuardWorkflow {
    inner: Arc<core::Workflow>,
}
#[uniffi::export]
impl GuardWorkflow {
    /// Atomically protect one JSON object or array.
    pub async fn protect_json(&self, input: String) -> Result<String, GuardError> {
        Ok(self.inner.protect_json(&input).await?)
    }
    /// Substitute stable aliases for matched spans.
    pub async fn pseudonymize(&self, input: String) -> Result<String, GuardError> {
        Ok(self.inner.pseudonymize(&input).await?)
    }
    /// Restore authorized aliases once, only for private local display.
    pub fn restore_local(&self, reply: String) -> Result<String, GuardError> {
        Ok(self.inner.restore_local(&reply)?)
    }
    /// Aggregate paired decisions without exposing samples.
    pub async fn compare(&self, samples: Vec<String>) -> Result<String, GuardError> {
        let result = self.inner.compare(&samples).await?;
        Ok(result.to_json()?)
    }
    /// Cancel pending work and clear all mappings.
    pub fn release(&self) {
        self.inner.release()
    }
}
