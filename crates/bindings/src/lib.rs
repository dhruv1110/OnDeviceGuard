// Typed native facade follows in the next implementation step.
//! Conversion boundary only. Detection and policy logic lives in the core.
use ondevice_guard_core as core;
use std::sync::Arc;
uniffi::setup_scaffolding!();

macro_rules! mapped_enum {
    ($name:ident {$($variant:ident),+}) => {
        #[derive(Debug,Clone,Copy,uniffi::Enum)] pub enum $name {$($variant),+}
        impl From<core::$name> for $name {fn from(v:core::$name)->Self{match v{$(core::$name::$variant=>Self::$variant),+}}}
        impl From<$name> for core::$name {fn from(v:$name)->Self{match v{$($name::$variant=>Self::$variant),+}}}
    }
}
mapped_enum!(Action {
    Allow,
    Warn,
    Redact,
    NeedsReview,
    Block
});
mapped_enum!(Status {
    Complete,
    Incomplete,
    Canceled,
    Failed
});
mapped_enum!(Detector {
    PaymentCard,
    Iban,
    UsSsn,
    GithubPat,
    PrivateKey,
    CustomRegex
});
mapped_enum!(Unavailable {
    RecordWarning,
    NeedsReview,
    Block
});
mapped_enum!(CoverageState {
    Completed,
    Skipped,
    LimitExceeded,
    Failed,
    Canceled
});
mapped_enum!(CancelAck {
    Requested,
    AlreadyTerminal
});

#[derive(Debug, uniffi::Error)]
pub enum GuardError {
    InvalidConfiguration,
    InvalidPolicy,
    InvalidRegex,
    UnsupportedCapability,
    InvalidEncoding,
    InputTooLarge,
    ResourceLimit,
    Busy,
    Closed,
    InvalidReference,
    ReleasedReference,
    ArtifactUnavailable,
    InternalFailure,
}
impl std::fmt::Display for GuardError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for GuardError {}
impl From<core::Error> for GuardError {
    fn from(e: core::Error) -> Self {
        match e {
            core::Error::InvalidConfiguration => Self::InvalidConfiguration,
            core::Error::InvalidPolicy => Self::InvalidPolicy,
            core::Error::InvalidRegex => Self::InvalidRegex,
            core::Error::UnsupportedCapability => Self::UnsupportedCapability,
            core::Error::InvalidEncoding => Self::InvalidEncoding,
            core::Error::InputTooLarge => Self::InputTooLarge,
            core::Error::ResourceLimit => Self::ResourceLimit,
            core::Error::Busy => Self::Busy,
            core::Error::Closed => Self::Closed,
            core::Error::InvalidReference => Self::InvalidReference,
            core::Error::ReleasedReference => Self::ReleasedReference,
            core::Error::ArtifactUnavailable => Self::ArtifactUnavailable,
            core::Error::InternalFailure => Self::InternalFailure,
        }
    }
}

#[derive(Clone, uniffi::Record)]
pub struct Limits {
    pub max_input_bytes: u32,
    pub max_normalized_bytes: u32,
    pub max_findings: u32,
    pub max_snapshots: u32,
    pub max_retained_bytes: u32,
    pub max_queued_jobs: u32,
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
#[derive(Clone, uniffi::Record)]
pub struct Rule {
    pub id: String,
    pub detector: Detector,
    pub required: bool,
    pub on_match: Action,
    pub on_unavailable: Unavailable,
    pub pattern: Option<String>,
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
#[derive(Clone, uniffi::Record)]
pub struct Policy {
    pub id: String,
    pub version: String,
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
#[uniffi::export]
pub fn default_policy() -> Policy {
    let p = core::Policy::default();
    Policy {
        id: p.id,
        version: p.version,
        rules: p.rules.into_iter().map(Into::into).collect(),
    }
}

#[derive(Clone, uniffi::Record)]
pub struct Finding {
    pub start_utf8: u32,
    pub end_utf8: u32,
    pub start_utf16: u32,
    pub end_utf16: u32,
    pub detector: Detector,
    pub rule_id: String,
    pub category: String,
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
#[derive(Clone, uniffi::Record)]
pub struct Coverage {
    pub rule_id: String,
    pub detector: Detector,
    pub required: bool,
    pub state: CoverageState,
    pub processed_utf8_bytes: u32,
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
#[derive(Clone, uniffi::Record)]
pub struct EvaluationResult {
    pub evaluation_id: String,
    pub snapshot_id: String,
    pub policy_id: String,
    pub policy_version: String,
    pub status: Status,
    pub action: Action,
    pub findings: Vec<Finding>,
    pub coverage: Vec<Coverage>,
    pub warnings: Vec<String>,
    pub elapsed_micros: u64,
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
        }
    }
}
#[derive(Clone, uniffi::Record)]
pub struct Capabilities {
    pub schema_version: u32,
    pub core_version: String,
    pub profile: String,
    pub detectors: Vec<Detector>,
    pub iban_countries: Vec<String>,
    pub models: bool,
    pub ocr: bool,
    pub images: bool,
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
#[derive(Clone, uniffi::Record)]
pub struct Diagnostics {
    pub schema_version: u32,
    pub core_version: String,
    pub profile: String,
    pub completed_evaluations: u64,
    pub total_execution_micros: u64,
    pub retained_input_bytes: u64,
    pub retained_snapshots: u64,
    pub closing: bool,
}

#[derive(uniffi::Object)]
pub struct TextSnapshot {
    inner: Arc<core::TextSnapshot>,
}
#[uniffi::export]
impl TextSnapshot {
    pub fn id(&self) -> String {
        self.inner.id().into()
    }
    pub fn release(&self) {
        self.inner.release();
    }
}
#[derive(uniffi::Object)]
pub struct ValidatedPolicy {
    inner: Arc<core::ValidatedPolicy>,
}
#[derive(uniffi::Object)]
pub struct EvaluationHandle {
    inner: Arc<core::EvaluationHandle>,
}
#[uniffi::export]
impl EvaluationHandle {
    pub fn id(&self) -> String {
        self.inner.id().into()
    }
    pub fn cancel(&self) -> CancelAck {
        self.inner.cancel().into()
    }
    pub fn release(&self) {
        self.inner.release();
    }
    pub async fn result(&self) -> Result<EvaluationResult, GuardError> {
        Ok(self.inner.completion().await?.into())
    }
    pub fn read_redacted_text(&self) -> Result<String, GuardError> {
        Ok(self.inner.read_redacted_text()?)
    }
}
#[derive(uniffi::Object)]
pub struct GuardEngine {
    inner: core::GuardEngine,
}
#[uniffi::export]
impl GuardEngine {
    pub fn max_input_bytes(&self) -> u32 {
        self.inner.max_input_bytes()
    }
    #[uniffi::constructor]
    pub fn new(limits: Option<Limits>) -> Result<Self, GuardError> {
        Ok(Self {
            inner: core::GuardEngine::new(limits.map(Into::into).unwrap_or_default())?,
        })
    }
    pub fn capabilities(&self) -> Capabilities {
        self.inner.capabilities().into()
    }
    pub fn validate_policy(&self, policy: Policy) -> Result<Arc<ValidatedPolicy>, GuardError> {
        Ok(Arc::new(ValidatedPolicy {
            inner: self.inner.validate_policy(policy.into())?,
        }))
    }
    pub fn capture_utf8(&self, input: Vec<u8>) -> Result<Arc<TextSnapshot>, GuardError> {
        Ok(Arc::new(TextSnapshot {
            inner: self.inner.capture_utf8(&input)?,
        }))
    }
    pub fn capture_utf16(&self, input: Vec<u16>) -> Result<Arc<TextSnapshot>, GuardError> {
        Ok(Arc::new(TextSnapshot {
            inner: self.inner.capture_utf16(&input)?,
        }))
    }
    pub fn start_text(
        &self,
        snapshot: Arc<TextSnapshot>,
        policy: Arc<ValidatedPolicy>,
    ) -> Result<Arc<EvaluationHandle>, GuardError> {
        Ok(Arc::new(EvaluationHandle {
            inner: self
                .inner
                .start_text(&snapshot.inner, policy.inner.clone())?,
        }))
    }
    pub async fn shutdown(&self) {
        self.inner.close().await;
    }
    pub fn diagnostics(&self) -> Diagnostics {
        let x = self.inner.diagnostics();
        Diagnostics {
            schema_version: x.schema_version,
            core_version: x.core_version,
            profile: x.profile,
            completed_evaluations: x.completed_evaluations,
            total_execution_micros: x.total_execution_micros,
            retained_input_bytes: x.retained_input_bytes,
            retained_snapshots: x.retained_snapshots,
            closing: x.closing,
        }
    }
}
