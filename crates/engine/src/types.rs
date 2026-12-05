use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Action {
    Allow,
    Warn,
    Redact,
    NeedsReview,
    Block,
}

impl Action {
    pub fn priority(self) -> u8 {
        match self {
            Self::Allow => 0,
            Self::Warn => 1,
            Self::Redact => 2,
            Self::NeedsReview => 3,
            Self::Block => 4,
        }
    }
    pub fn combine(self, other: Self) -> Self {
        if self.priority() >= other.priority() {
            self
        } else {
            other
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    Complete,
    Incomplete,
    Canceled,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Detector {
    PaymentCard,
    Iban,
    UsSsn,
    GithubPat,
    PrivateKey,
    CustomRegex,
}

impl Detector {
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
    pub fn category(self) -> &'static str {
        match self {
            Self::PaymentCard | Self::Iban => "piiFinancial",
            Self::UsSsn => "piiIdentity",
            Self::GithubPat | Self::PrivateKey => "secretCredential",
            Self::CustomRegex => "custom",
        }
    }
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Unavailable {
    RecordWarning,
    NeedsReview,
    Block,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Rule {
    pub id: String,
    pub detector: Detector,
    pub required: bool,
    pub on_match: Action,
    pub on_unavailable: Unavailable,
    #[serde(default)]
    pub pattern: Option<String>,
    #[serde(default)]
    pub allowlist: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Policy {
    pub id: String,
    pub version: String,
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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Limits {
    pub max_input_bytes: u32,
    pub max_normalized_bytes: u32,
    pub max_findings: u32,
    pub max_snapshots: u32,
    pub max_retained_bytes: u32,
    pub max_queued_jobs: u32,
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
    pub fn validate(&self) -> Result<(), Error> {
        if self.max_input_bytes == 0
            || self.max_input_bytes > 1_048_576
            || self.max_normalized_bytes < self.max_input_bytes
            || self.max_normalized_bytes > 4_194_304
            || self.max_findings == 0
            || self.max_findings > 16_384
            || self.max_snapshots == 0
            || self.max_snapshots > 64
            || self.max_retained_bytes < self.max_input_bytes
            || self.max_retained_bytes > 16_777_216
            || self.max_queued_jobs == 0
            || self.max_queued_jobs > 32
            || self.deadline_ms == 0
            || self.deadline_ms > 60_000
        {
            return Err(Error::InvalidConfiguration);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CoverageState {
    Completed,
    Skipped,
    LimitExceeded,
    Failed,
    Canceled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Coverage {
    pub rule_id: String,
    pub detector: Detector,
    pub required: bool,
    pub state: CoverageState,
    pub processed_utf8_bytes: u32,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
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

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for Error {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CancelAck {
    Requested,
    AlreadyTerminal,
}
