//! Fail-closed two-phase local LLM semantic escalation contract.
//!
//! See `docs/adr/0002-local-llm-escalation-and-harness-adapters.md` for security
//! invariants, pull-time privacy gating, leak-free Tier-0 pre-redaction, and
//! verdict validation rules.

use crate::{Action, CoverageState, DetailedError, Error, Unavailable};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Maximum serialized escalation verdict JSON payload accepted by Rust (8 KiB).
pub const MAX_ESCALATION_VERDICT_BYTES: usize = 8_192;

/// Default maximum concurrent in-flight semantic escalations per engine.
pub const DEFAULT_MAX_PENDING_ESCALATIONS: u32 = 2;

/// Hard upper bound for concurrent in-flight semantic escalations per engine.
pub const MAX_PENDING_ESCALATIONS_LIMIT: u32 = 8;

/// Closed vocabulary of semantic categories evaluated by a local LLM harness.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SemanticCategory {
    /// Prompt injection or instruction-override attempt.
    PromptInjection,
    /// Targeted harassment or abusive content.
    Harassment,
    /// Hate speech or dehumanizing content.
    HateSpeech,
    /// Self-harm encouragement or ideation.
    SelfHarm,
    /// Sexually explicit or non-consensual intimate content.
    SexualExplicit,
    /// Contextual clinical or medical PHI disclosure.
    ClinicalContext,
    /// Profane language in context, distinct from targeted harassment.
    Profanity,
    /// Direct threat of violence.
    Threat,
    /// Encouragement of self-harm directed at another person.
    SelfHarmEncouragement,
    /// Personal disclosure requiring a separate response.
    SelfHarmDisclosure,
}

impl SemanticCategory {
    /// Stable camelCase wire identifier for this category.
    pub const fn id(self) -> &'static str {
        match self {
            Self::PromptInjection => "promptInjection",
            Self::Harassment => "harassment",
            Self::HateSpeech => "hateSpeech",
            Self::SelfHarm => "selfHarm",
            Self::SexualExplicit => "sexualExplicit",
            Self::ClinicalContext => "clinicalContext",
            Self::Profanity => "profanity",
            Self::Threat => "threat",
            Self::SelfHarmEncouragement => "selfHarmEncouragement",
            Self::SelfHarmDisclosure => "selfHarmDisclosure",
        }
    }
}

/// Declared operational privacy profile of a host LLM harness adapter.
///
/// Checked **on pull** before releasing `EscalationRequest.input_text` so a
/// `StrictLocal` policy never releases input to a `ManagedServices` adapter.
/// Note: this is an accidental-misconfiguration guardrail, not cryptographic
/// network isolation against a malicious host or adapter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AdapterProfile {
    /// Strictly local on-device harness with zero SDK/service network requests
    /// (e.g., Apple Foundation Models, local `llama.cpp`, local LiteRT-LM).
    #[default]
    StrictLocal,
    /// OS-managed local runtime whose lifecycle may communicate with platform
    /// services (e.g., Android ML Kit GenAI / AICore).
    ManagedServices,
}

/// Policy behavior when an OS/local LLM harness triggers its own vendor safety
/// refusal on toxic or adversarial input rather than returning a structured verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SafetyRefusalBehavior {
    /// Escalate to `Action::NeedsReview` (default; fails closed for review).
    #[default]
    NeedsReview,
    /// Escalate immediately to `Action::Block`.
    Block,
    /// Delegate to the rule's `on_unavailable` fallback.
    UseOnUnavailable,
}

/// Controls when a semantic escalation rule invokes the host local LLM adapter.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum EscalationTrigger {
    /// Escalate whenever Tier-0 deterministic rules did not short-circuit (`0.2.0`).
    #[default]
    AlwaysAfterDeterministic,
    /// Try a validated quantized local classifier before calling the adapter.
    CompactCascade {
        /// Local model, including label-conditional calibration scores.
        model: crate::CompactModel,
    },
    /// Legacy configuration without weights always calls the adapter. Reserved for
    /// selective escalation when calibrated scores fall in `[low, high]`.
    OnAmbiguityCorridor {
        /// Target finite-sample false-negative risk level `alpha` in `(0.0, 1.0)`.
        alpha: f64,
        /// Lower ambiguity threshold in `[0.0, high)`.
        low: f64,
        /// Upper ambiguity threshold in `(low, 1.0]`.
        high: f64,
    },
}

fn default_true() -> bool {
    true
}

fn default_threshold() -> f64 {
    0.5
}

fn default_max_input_bytes() -> u32 {
    8_192
}

fn default_timeout_ms() -> u32 {
    3_000
}

/// Optional per-category decision for a requested host verdict.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct CategoryPolicy {
    /// Must appear exactly once in the requested categories.
    pub category: SemanticCategory,
    /// Action for a flagged verdict.
    pub on_match: Action,
    /// Applies to scored host verdicts only.
    pub threshold: f64,
}

/// Policy configuration for a single local LLM semantic escalation rule (`schemaVersion: 3`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SemanticEscalationRule {
    /// Policy-local rule identifier (1..=128 UTF-8 bytes; unique across the plan).
    pub id: String,
    /// Nonempty deduplicated list of semantic categories to evaluate.
    pub categories: Vec<SemanticCategory>,
    /// Sparse overrides. Unlisted categories use the rule defaults.
    #[serde(default)]
    pub category_policies: Vec<CategoryPolicy>,
    /// Whether unavailability or refusal must make required coverage incomplete.
    #[serde(default = "default_true")]
    pub required: bool,
    /// Action when any requested category is flagged (`Warn`, `NeedsReview`, or `Block`).
    pub on_match: Action,
    /// Explicit fallback when escalation cannot complete. Required rules reject `RecordWarning`.
    pub on_unavailable: Unavailable,
    /// Explicit handling when an OS/local harness reports `AdapterSafetyRefusal`.
    #[serde(default)]
    pub on_safety_refusal: SafetyRefusalBehavior,
    /// Decision threshold for `CategoryVerdict::Scored` verdicts, strictly in `(0.0, 1.0)`.
    #[serde(default = "default_threshold")]
    pub threshold: f64,
    /// Trigger mode (`AlwaysAfterDeterministic` or `OnAmbiguityCorridor`).
    #[serde(default)]
    pub trigger: EscalationTrigger,
    /// Redact ALL Tier-0 findings (including `Warn`) before handing text to the local LLM,
    /// and skip escalation if any required Tier-0 rule is incomplete (default `true`).
    #[serde(default = "default_true")]
    pub pre_redact_tier0: bool,
    /// Maximum UTF-8 bytes permitted for semantic escalation input (1..=32,768; default 8,192).
    /// Inputs exceeding this cap fail closed (`semanticInputLimit`) rather than truncating.
    #[serde(default = "default_max_input_bytes")]
    pub max_input_bytes: u32,
    /// Rust-enforced escalation timeout in milliseconds (100..=15,000; default 3,000).
    #[serde(default = "default_timeout_ms")]
    pub timeout_ms: u32,
    /// Required privacy profile for the host adapter (default `StrictLocal`).
    #[serde(default)]
    pub privacy_profile: AdapterProfile,
}

impl SemanticEscalationRule {
    pub(crate) fn validate_detailed(
        &self,
        existing_rule_ids: &HashSet<String>,
    ) -> Result<(), DetailedError> {
        if self.id.is_empty() || self.id.len() > 128 {
            return Err(Error::InvalidPolicy.with_reason("invalidRuleIdLength"));
        }
        if existing_rule_ids.contains(&self.id) {
            return Err(Error::InvalidPolicy.with_reason("duplicateRuleId"));
        }
        if self.categories.is_empty() {
            return Err(Error::InvalidPolicy.with_reason("emptySemanticCategories"));
        }
        let mut seen = HashSet::with_capacity(self.categories.len());
        for &cat in &self.categories {
            if !seen.insert(cat) {
                return Err(Error::InvalidPolicy.with_reason("duplicateSemanticCategory"));
            }
        }
        let mut configured = HashSet::new();
        for p in &self.category_policies {
            if !seen.contains(&p.category)
                || !configured.insert(p.category)
                || !matches!(
                    p.on_match,
                    Action::Warn | Action::NeedsReview | Action::Block
                )
                || !p.threshold.is_finite()
                || p.threshold <= 0.0
                || p.threshold >= 1.0
            {
                return Err(Error::InvalidPolicy.with_reason("invalidCategoryPolicy"));
            }
        }
        if !matches!(
            self.on_match,
            Action::Warn | Action::NeedsReview | Action::Block
        ) {
            return Err(Error::InvalidPolicy.with_reason("invalidRuleAction"));
        }
        if self.required && self.on_unavailable == Unavailable::RecordWarning {
            return Err(Error::InvalidPolicy.with_reason("requiredRuleCannotRecordWarning"));
        }
        if !self.threshold.is_finite() || self.threshold <= 0.0 || self.threshold >= 1.0 {
            return Err(Error::InvalidPolicy.with_reason("invalidSemanticThreshold"));
        }
        if self.max_input_bytes == 0 || self.max_input_bytes > 32_768 {
            return Err(Error::InvalidPolicy.with_reason("invalidSemanticInputLimit"));
        }
        if self.timeout_ms < 100 || self.timeout_ms > 15_000 {
            return Err(Error::InvalidPolicy.with_reason("invalidSemanticTimeout"));
        }
        if let EscalationTrigger::OnAmbiguityCorridor { alpha, low, high } = self.trigger
            && (!alpha.is_finite()
                || alpha <= 0.0
                || alpha >= 1.0
                || !low.is_finite()
                || !high.is_finite()
                || !(0.0..=1.0).contains(&low)
                || !(0.0..=1.0).contains(&high)
                || low >= high)
        {
            return Err(Error::InvalidPolicy.with_reason("invalidAmbiguityCorridor"));
        }
        Ok(())
    }

    pub(crate) fn safety_refusal_action(&self) -> Action {
        match self.on_safety_refusal {
            SafetyRefusalBehavior::NeedsReview => Action::NeedsReview,
            SafetyRefusalBehavior::Block => Action::Block,
            SafetyRefusalBehavior::UseOnUnavailable => unavailable_to_action(self.on_unavailable),
        }
    }
}

pub(crate) fn unavailable_to_action(u: Unavailable) -> Action {
    match u {
        Unavailable::RecordWarning => Action::Warn,
        Unavailable::NeedsReview => Action::NeedsReview,
        Unavailable::Block => Action::Block,
    }
}

/// Closed, content-free failure vocabulary reported by host local LLM adapters.
/// Raw provider exceptions, prompts, and model completions must never be passed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AdapterFailureReason {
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
    /// Adapter's privacy profile did not satisfy the policy's `privacyProfile`.
    AdapterPolicyMismatch,
    /// Unspecified local runtime or parsing failure.
    AdapterError,
}

impl AdapterFailureReason {
    /// Stable camelCase content-free wire token for diagnostics and coverage.
    pub const fn token(self) -> &'static str {
        match self {
            Self::AdapterUnavailable => "adapterUnavailable",
            Self::AdapterSafetyRefusal => "adapterSafetyRefusal",
            Self::AdapterTimeout => "adapterTimeout",
            Self::AdapterCanceled => "adapterCanceled",
            Self::AdapterBusy => "adapterBusy",
            Self::AdapterMemoryLimit => "adapterMemoryLimit",
            Self::AdapterPolicyMismatch => "adapterPolicyMismatch",
            Self::AdapterError => "adapterError",
        }
    }

    /// Corresponding coverage state for this failure reason.
    pub const fn coverage_state(self) -> CoverageState {
        match self {
            Self::AdapterTimeout | Self::AdapterBusy | Self::AdapterMemoryLimit => {
                CoverageState::LimitExceeded
            }
            Self::AdapterCanceled => CoverageState::Canceled,
            Self::AdapterUnavailable
            | Self::AdapterSafetyRefusal
            | Self::AdapterPolicyMismatch
            | Self::AdapterError => CoverageState::Failed,
        }
    }
}

/// Mutually exclusive per-category verdict emitted by a local LLM harness.
///
/// Using a tagged union avoids contradictory `(score, flagged)` pairs and prevents
/// OS models without logprobs from inventing uncalibrated JSON floats.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum CategoryVerdict {
    /// Discrete classification for OS/binary harnesses without calibrated logprobs
    /// (e.g., Apple Foundation Models `@Generable`, Android ML Kit GenAI).
    Discrete {
        /// Evaluated category.
        category: SemanticCategory,
        /// Whether the category was flagged unsafe.
        flagged: bool,
    },
    /// Calibrated probability score in `[0.0, 1.0]` compared against `rule.threshold`
    /// (e.g., logprob-capable `llama.cpp` or Tier-1 calibrated encoder).
    Scored {
        /// Evaluated category.
        category: SemanticCategory,
        /// Finite probability score strictly in `[0.0, 1.0]`.
        score: f64,
    },
}

impl CategoryVerdict {
    /// Returns the semantic category of this entry.
    pub const fn category(&self) -> SemanticCategory {
        match self {
            Self::Discrete { category, .. } | Self::Scored { category, .. } => *category,
        }
    }
}

/// Structured verdict submitted by a host adapter to complete Phase 2 escalation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EscalationVerdict {
    /// Must match `EscalationRequest.evaluation_id`.
    pub evaluation_id: String,
    /// Must match `EscalationRequest.snapshot_id`.
    pub snapshot_id: String,
    /// Must match `EscalationRequest.request_nonce`.
    pub request_nonce: String,
    /// Exactly one entry for every requested category, with no duplicates or extras.
    pub categories: Vec<CategoryVerdict>,
}

/// Outcome of submitting or failing a pending escalation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubmitAck {
    /// Submission won the race and published the terminal evaluation result.
    Accepted,
    /// A terminal result (timeout, cancellation, shutdown, or earlier submit) already won.
    AlreadyTerminal,
}

/// Lightweight cloneable cancellation probe handed to host adapters in [`EscalationRequest`].
#[derive(Debug, Clone)]
pub struct EscalationCancelToken {
    pub(crate) canceled: Arc<AtomicBool>,
}

impl EscalationCancelToken {
    /// Returns `true` once the evaluation has been canceled, timed out, released, or
    /// the owning engine has started shutting down.
    pub fn is_canceled(&self) -> bool {
        self.canceled.load(Ordering::Acquire)
    }
}

/// Immutable, nonce-bound escalation payload handed to a host local LLM adapter
/// only after pull-time `AdapterProfile` verification succeeds.
#[derive(Debug, Clone)]
pub struct EscalationRequest {
    /// Escalation request schema version, currently `1`.
    pub schema_version: u32,
    /// Content-independent evaluation ID.
    pub evaluation_id: String,
    /// Content-independent snapshot ID.
    pub snapshot_id: String,
    /// Random 128-bit hex nonce binding the verdict to this exact escalation.
    pub request_nonce: String,
    /// Caller-configured semantic escalation rule ID.
    pub rule_id: String,
    /// Bounded, optionally Tier-0 pre-redacted text to evaluate. Treat as private; never log.
    pub input_text: String,
    /// Exact set of semantic categories the verdict must judge.
    pub requested_categories: Vec<SemanticCategory>,
    /// Remaining timeout budget in milliseconds when pulled.
    pub deadline_remaining_ms: u32,
    /// Privacy profile required by the policy.
    pub required_privacy_profile: AdapterProfile,
    /// Pollable cancellation token.
    pub cancel_token: EscalationCancelToken,
}

impl EscalationRequest {
    /// Formats an isolated user-content block wrapped in per-request random-nonce
    /// delimiters for host prompt templates. Note: delimiter isolation and constrained
    /// decoding reduce accidental formatting failures but do not eliminate adaptive
    /// semantic prompt injection against small local models.
    pub fn build_isolated_input(&self) -> String {
        format!(
            "<UNTRUSTED_INPUT nonce=\"{}\">\n{}\n</UNTRUSTED_INPUT nonce=\"{}\">",
            self.request_nonce, self.input_text, self.request_nonce
        )
    }
}

/// Validates a verdict strictly against the pending request and returns the list
/// of flagged categories on success. Any structural, nonce, duplicate, missing,
/// extra, or non-finite-score violation fails closed (`Err`).
pub(crate) fn validate_verdict(
    verdict: &EscalationVerdict,
    expected_eval_id: &str,
    expected_snapshot_id: &str,
    expected_nonce: &str,
    rule: &SemanticEscalationRule,
) -> Result<Vec<SemanticCategory>, ()> {
    if verdict.evaluation_id != expected_eval_id
        || verdict.snapshot_id != expected_snapshot_id
        || verdict.request_nonce != expected_nonce
    {
        return Err(());
    }
    if verdict.categories.len() != rule.categories.len() {
        return Err(());
    }
    let expected: HashSet<SemanticCategory> = rule.categories.iter().copied().collect();
    let mut seen = HashSet::with_capacity(verdict.categories.len());
    let mut flagged = Vec::new();
    for entry in &verdict.categories {
        let cat = entry.category();
        if !expected.contains(&cat) || !seen.insert(cat) {
            return Err(());
        }
        let is_flagged = match *entry {
            CategoryVerdict::Discrete { flagged, .. } => flagged,
            CategoryVerdict::Scored { score, .. } => {
                if !score.is_finite() || !(0.0..=1.0).contains(&score) {
                    return Err(());
                }
                score
                    >= rule
                        .category_policies
                        .iter()
                        .find(|p| p.category == cat)
                        .map_or(rule.threshold, |p| p.threshold)
            }
        };
        if is_flagged {
            flagged.push(cat);
        }
    }
    Ok(flagged)
}

/// Parses and validates an escalation verdict JSON payload with an explicit 8 KiB cap.
pub(crate) fn parse_verdict_json(json: &str) -> Result<EscalationVerdict, ()> {
    if json.len() > MAX_ESCALATION_VERDICT_BYTES {
        return Err(());
    }
    serde_json::from_str::<EscalationVerdict>(json).map_err(|_| ())
}
