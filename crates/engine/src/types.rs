use serde::{Deserialize, Serialize};
use std::fmt;

/// A policy decision, combined by precedence: block, needsReview, redact, warn, allow.
/// A decision is not approval to transmit input; callers must handle status and coverage too.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Action {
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

impl Action {
    /// Returns the stable decision precedence from allow (0) to block (4).
    pub fn priority(self) -> u8 {
        match self {
            Self::Allow => 0,
            Self::Warn => 1,
            Self::Redact => 2,
            Self::NeedsReview => 3,
            Self::Block => 4,
        }
    }
    /// Returns the stronger of two decisions.
    pub fn combine(self, other: Self) -> Self {
        if self.priority() >= other.priority() {
            self
        } else {
            other
        }
    }
}

/// Terminal evaluation state. Complete describes required rule coverage, not the
/// absence of all sensitive information or credential validity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    /// Every required rule completed; optional rules may still have warnings.
    Complete,
    /// At least one required rule or final deadline check was unavailable.
    Incomplete,
    /// Explicit cancellation won the terminal-result race.
    Canceled,
    /// An internal failure prevented evaluation.
    Failed,
}

/// Supported deterministic candidate checks; none verifies issuance or account existence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Detector {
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

impl Detector {
    /// Returns the stable camelCase detector identifier.
    pub fn id(self) -> &'static str {
        match self {
            Self::PaymentCard => "paymentCard",
            Self::Iban => "iban",
            Self::UsSsn => "usSsn",
            Self::GithubPat => "githubPat",
            Self::PrivateKey => "privateKey",
            Self::CustomRegex => "customRegex",
        }
    }
    /// Returns a fixed candidate category, independent of matched content.
    pub fn category(self) -> &'static str {
        match self {
            Self::PaymentCard | Self::Iban => "piiFinancial",
            Self::UsSsn => "piiIdentity",
            Self::GithubPat | Self::PrivateKey => "secretCredential",
            Self::CustomRegex => "custom",
        }
    }
    /// Returns the fixed suffix used in redaction placeholders.
    pub fn label(self) -> &'static str {
        match self {
            Self::PaymentCard => "PAYMENT_CARD",
            Self::Iban => "IBAN",
            Self::UsSsn => "US_SSN",
            Self::GithubPat => "GITHUB_PAT",
            Self::PrivateKey => "PRIVATE_KEY",
            Self::CustomRegex => "CUSTOM",
        }
    }
}

/// Policy fallback when a rule cannot complete; required rules cannot record only a warning.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Unavailable {
    /// Escalates to warn for an optional unavailable rule.
    RecordWarning,
    /// Escalates to needsReview when this rule is unavailable.
    NeedsReview,
    /// Escalates to block when this rule is unavailable.
    Block,
}

/// One rule specification. Validation rejects incompatible fields and unsafe fallbacks.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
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
    #[serde(default)]
    pub pattern: Option<String>,
    /// Exact, case-sensitive detector-view matches scoped to this rule. Identifier terms must
    /// already be normalized; separators remain significant. Each term is 1–4,096
    /// UTF-8 bytes, with at most 64 terms per rule and 256 KiB total per policy.
    #[serde(default)]
    pub allowlist: Vec<String>,
}

/// Ordered rule specification with caller-defined identifiers; validate before admission.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Policy {
    /// Caller-supplied identifier: 1–128 UTF-8 bytes; echoed unchanged in results.
    pub id: String,
    /// Caller-supplied version: 1–64 UTF-8 bytes; echoed unchanged in results.
    pub version: String,
    /// Rules in evaluation order; an earlier blocking match skips later scans.
    pub rules: Vec<Rule>,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            id: "supportedPiiAndSecrets".into(),
            version: "1".into(),
            rules: [
                Detector::PaymentCard,
                Detector::Iban,
                Detector::UsSsn,
                Detector::GithubPat,
                Detector::PrivateKey,
            ]
            .into_iter()
            .map(|detector| Rule {
                id: detector.id().into(),
                detector,
                required: true,
                on_match: Action::Redact,
                on_unavailable: Unavailable::NeedsReview,
                pattern: None,
                allowlist: vec![],
            })
            .collect(),
        }
    }
}

/// Per-engine resource budgets. These bound admission and cooperative work, not
/// total process memory, FFI/caller copies, or hard real-time execution.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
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

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_input_bytes: 262_144,
            max_normalized_bytes: 1_048_576,
            max_findings: 4096,
            max_snapshots: 8,
            max_retained_bytes: 1_048_576,
            max_queued_jobs: 4,
            deadline_ms: 1000,
        }
    }
}

impl Limits {
    /// Checks every budget and cross-field constraint; returns InvalidConfiguration on failure.
    pub fn validate(&self) -> Result<(), Error> {
        self.validate_detailed().map_err(Into::into)
    }

    /// Checks every budget and cross-field constraint, returning a fixed content-free reason token on failure.
    pub fn validate_detailed(&self) -> Result<(), DetailedError> {
        if self.max_input_bytes == 0 || self.max_input_bytes > 1_048_576 {
            return Err(Error::InvalidConfiguration.with_reason("maxInputBytesOutOfRange"));
        }
        if self.max_normalized_bytes < self.max_input_bytes || self.max_normalized_bytes > 4_194_304
        {
            return Err(Error::InvalidConfiguration.with_reason("maxNormalizedBytesOutOfRange"));
        }
        if self.max_findings == 0 || self.max_findings > 16_384 {
            return Err(Error::InvalidConfiguration.with_reason("maxFindingsOutOfRange"));
        }
        if self.max_snapshots == 0 || self.max_snapshots > 64 {
            return Err(Error::InvalidConfiguration.with_reason("maxSnapshotsOutOfRange"));
        }
        if self.max_retained_bytes < self.max_input_bytes || self.max_retained_bytes > 16_777_216 {
            return Err(Error::InvalidConfiguration.with_reason("maxRetainedBytesOutOfRange"));
        }
        if self.max_queued_jobs == 0 || self.max_queued_jobs > 32 {
            return Err(Error::InvalidConfiguration.with_reason("maxQueuedJobsOutOfRange"));
        }
        if self.deadline_ms == 0 || self.deadline_ms > 60_000 {
            return Err(Error::InvalidConfiguration.with_reason("deadlineMsOutOfRange"));
        }
        Ok(())
    }
}

/// Optional engine startup settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EngineOptions {
    /// Whether debug builds may emit the fixed one-time developer notice.
    /// Release builds are always silent regardless of this flag.
    pub show_developer_notice: bool,
}

impl Default for EngineOptions {
    fn default() -> Self {
        Self {
            show_developer_notice: true,
        }
    }
}

/// A candidate span in the immutable original input. Ranges are half-open and
/// conservatively expanded to extended grapheme boundaries. No matched text is copied.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Finding<D = Detector> {
    /// Inclusive original UTF-8 byte offset.
    pub start_utf8: u32,
    /// Exclusive original UTF-8 byte offset.
    pub end_utf8: u32,
    /// Inclusive original UTF-16 code-unit offset.
    pub start_utf16: u32,
    /// Exclusive original UTF-16 code-unit offset.
    pub end_utf16: u32,
    /// Selected detector kind.
    pub detector: D,
    /// Caller-supplied rule identifier, echoed unchanged.
    pub rule_id: String,
    /// Fixed detector category; does not contain matched text.
    pub category: String,
    /// Fixed evidence label, currently deterministicPattern.
    pub evidence: String,
}

/// Whether a selected rule completed or why its coverage is unavailable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CoverageState {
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

/// Coverage for one selected rule, including content-free unavailability reasons.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Coverage<D = Detector> {
    /// Caller-supplied rule identifier, echoed unchanged.
    pub rule_id: String,
    /// Selected detector kind.
    pub detector: D,
    /// Whether unavailability must make overall required coverage incomplete.
    pub required: bool,
    /// Completion state of this rule.
    pub state: CoverageState,
    /// Original bytes processed; zero when complete coverage is unavailable.
    pub processed_utf8_bytes: u32,
    /// Fixed content-free reason token when unavailable; otherwise None.
    pub reason: Option<String>,
}

/// Shared terminal metadata. Policy/rule labels are caller-controlled and can
/// contain caller data; this record is not the aggregate-only diagnostics API.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EvaluationResult<D = Detector> {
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
    pub findings: Vec<Finding<D>>,
    /// One entry per selected rule, in policy order.
    pub coverage: Vec<Coverage<D>>,
    /// Fixed content-free reason tokens; may repeat across rules.
    pub warnings: Vec<String>,
    /// Worker execution microseconds, excluding queue wait; zero for immediate cancellation/failure.
    pub elapsed_micros: u64,
    /// Microseconds spent waiting in the bounded queue before worker execution; zero for streaming or immediate cancellation/failure.
    #[serde(default)]
    pub queue_wait_micros: u64,
    /// Microseconds spent awaiting an external local LLM semantic escalation; zero when no escalation ran.
    #[serde(default)]
    pub escalation_micros: u64,
}

/// Atomic v2 redaction outcome. `redacted_text` is `Some` strictly when
/// `report.status == Status::Complete && report.action == Action::Redact`.
#[derive(Debug, Clone)]
pub struct PackRedaction {
    /// Terminal evaluation metadata with versioned detector IDs.
    pub report: EvaluationResult<String>,
    /// Transformed text strictly for `Complete` + `Redact`; `None` for all other outcomes.
    pub redacted_text: Option<String>,
}

/// Fixed capability declaration for this implementation; not an accuracy claim.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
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
    /// Whether model-based detection is implemented (false).
    pub models: bool,
    /// Whether OCR is implemented (false).
    pub ocr: bool,
    /// Whether image inputs are implemented (false).
    pub images: bool,
    /// Whether streaming inputs are implemented (false).
    pub streaming: bool,
}

/// Content-free admission, reference, and artifact errors. Errors never include input or compiler text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// Engine limits violate a supported bound or cross-field constraint.
    InvalidConfiguration,
    /// Policy structure, labels, allowlists, or fallback combinations are invalid.
    InvalidPolicy,
    /// Custom regex syntax, width, or compilation budgets are unsupported.
    InvalidRegex,
    /// The requested capability is not supported.
    UnsupportedCapability,
    /// Input is malformed UTF-8 or contains unpaired UTF-16 surrogates.
    InvalidEncoding,
    /// Input exceeds the configured capture byte budget.
    InputTooLarge,
    /// Retained input, snapshot, handle, or live result-waiter quota is exhausted.
    ResourceLimit,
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

impl Error {
    /// Attaches a fixed, content-free camelCase structural reason token.
    pub const fn with_reason(self, reason: &'static str) -> DetailedError {
        DetailedError {
            kind: self,
            reason: Some(reason),
        }
    }
}

/// Content-free SDK error paired with an optional fixed camelCase structural reason token.
/// Neither `kind` nor `reason` ever contains user text, regex source, allowlist entries, or caller labels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DetailedError {
    /// Coarse error category.
    pub kind: Error,
    /// Fixed content-free camelCase structural reason when available.
    pub reason: Option<&'static str>,
}

impl From<Error> for DetailedError {
    fn from(kind: Error) -> Self {
        Self { kind, reason: None }
    }
}

impl From<DetailedError> for Error {
    fn from(value: DetailedError) -> Self {
        value.kind
    }
}

impl fmt::Display for DetailedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.reason {
            Some(reason) => write!(f, "{:?} ({reason})", self.kind),
            None => write!(f, "{:?}", self.kind),
        }
    }
}

impl std::error::Error for DetailedError {}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for Error {}

/// Outcome of competing with terminal publication. Repeated cancellation is safe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CancelAck {
    /// Cancellation published the terminal canceled result.
    Requested,
    /// A terminal result or explicit release already won.
    AlreadyTerminal,
}

impl<D> EvaluationResult<D> {
    /// The correction-first submission helper accepts only completed, clean checks.
    pub fn can_submit(&self) -> bool {
        self.status == Status::Complete
            && self.action == Action::Allow
            && self.warnings.is_empty()
            && self.findings.is_empty()
            && !self.coverage.is_empty()
            && self
                .coverage
                .iter()
                .all(|row| row.state == CoverageState::Completed)
    }
}

impl EvaluationResult<String> {
    pub(crate) fn legacy(self) -> Result<EvaluationResult, Error> {
        use crate::packs::legacy_id;
        Ok(EvaluationResult {
            evaluation_id: self.evaluation_id,
            snapshot_id: self.snapshot_id,
            policy_id: self.policy_id,
            policy_version: self.policy_version,
            status: self.status,
            action: self.action,
            warnings: self.warnings,
            elapsed_micros: self.elapsed_micros,
            queue_wait_micros: self.queue_wait_micros,
            escalation_micros: self.escalation_micros,
            findings: self
                .findings
                .into_iter()
                .map(|f| {
                    Ok(Finding {
                        start_utf8: f.start_utf8,
                        end_utf8: f.end_utf8,
                        start_utf16: f.start_utf16,
                        end_utf16: f.end_utf16,
                        detector: legacy_id(&f.detector)?,
                        rule_id: f.rule_id,
                        category: f.category,
                        evidence: f.evidence,
                    })
                })
                .collect::<Result<_, Error>>()?,
            coverage: self
                .coverage
                .into_iter()
                .map(|c| {
                    Ok(Coverage {
                        detector: legacy_id(&c.detector)?,
                        rule_id: c.rule_id,
                        required: c.required,
                        state: c.state,
                        processed_utf8_bytes: c.processed_utf8_bytes,
                        reason: c.reason,
                    })
                })
                .collect::<Result<_, Error>>()?,
        })
    }
}
