//! Local, explicitly versioned detector and policy packs.
//! Pack definitions are data. All executable scanners are compiled into the SDK.
mod compiler;
pub mod ids;
mod lexicon;
mod profanity;
mod profanity_tables;
#[cfg(test)]
mod profanity_weights;
mod regional;
mod scan;
pub(crate) use compiler::CompiledRule;
pub use compiler::{ExecutionPlan, Pack, PackPolicy, PackRule, RuleOverride, ValidatedPolicy};
pub(crate) use lexicon::{
    CompiledLexicon, PROFANITY_EN_LEXICON, PROFANITY_EN_V2_LEXICON, PROMPT_INJECTION_LEXICON,
};
pub use lexicon::{
    LexiconMatchMode, MAX_LEXICON_TERM_BYTES, MAX_LEXICON_TERMS_PER_RULE, MAX_POLICY_LEXICON_BYTES,
};
pub(crate) use regional::{ADDITIONAL_IBAN, PHONE_CONTEXT};
pub(crate) use scan::{ScanViews, StreamScanMode, scan, scan_with_mode, trailing_prefix_len};

use crate::{Detector, Error};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::{LazyLock, OnceLock};

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Descriptor {
    pub id: String,
    pub category: String,
    pub label: String,
    pub view: InputView,
    pub coverage: String,
    pub evidence: String,
    pub algorithm: Algorithm,
    #[serde(skip_serializing)]
    pattern: Option<String>,
    #[serde(default, skip_serializing)]
    words: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    default_action: Option<crate::Action>,
    #[serde(skip)]
    regex: OnceLock<Result<Regex, Error>>,
}

#[derive(Deserialize, Serialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) enum InputView {
    Original,
    Identifier,
    Lexicon,
}

#[derive(Deserialize, Serialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Algorithm {
    Card,
    Iban,
    IbanExtended,
    Ssn,
    PrivateKey,
    Custom,
    Pattern,
    Credential,
    Aadhaar,
    Sin,
    Nino,
    Routing,
    Phone,
    Email,
    Assignment,
    Lexicon,
    PromptInjectionMarkers,
    ProfanityEn,
    PhoneV2,
    EmailV2,
    PhoneNumber,
    PhoneNumberV2,
    ProfanityEnV2,
    WordList,
    ProfanityVariantEn,
    ProfanityVariantEnV2,
}

impl Descriptor {
    pub(crate) fn pattern_str(&self) -> Option<&str> {
        self.pattern.as_deref()
    }

    fn expression(&self) -> Result<Option<&Regex>, Error> {
        let Some(pattern) = &self.pattern else {
            return Ok(None);
        };
        self.regex
            .get_or_init(|| {
                if self.algorithm == Algorithm::PhoneNumberV2 {
                    return regional::phone_search_pattern(pattern);
                }
                Regex::new(pattern).map_err(|_| Error::InvalidConfiguration)
            })
            .as_ref()
            .map(Some)
            .map_err(|e| *e)
    }
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Catalog {
    schema_version: u32,
    detectors: Vec<Descriptor>,
    packs: Vec<OfficialPack>,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct OfficialPack {
    id: String,
    detectors: Vec<String>,
    includes: Vec<String>,
}

static CATALOG: LazyLock<Result<Catalog, Error>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("catalog.json")).map_err(|_| Error::InvalidConfiguration)
});

fn catalog() -> Result<&'static Catalog, Error> {
    CATALOG.as_ref().map_err(|e| *e)
}

pub(crate) fn lookup(id: &str) -> Result<&'static Descriptor, Error> {
    catalog()?
        .detectors
        .iter()
        .find(|d| d.id == id)
        .ok_or(Error::UnsupportedCapability)
}

/// Discover official pack membership and detector coverage. Contains no application configuration.
pub fn catalog_json() -> Result<String, Error> {
    serde_json::to_string(catalog()?).map_err(|_| Error::InternalFailure)
}

pub(crate) const LEGACY: [Detector; 6] = [
    Detector::PaymentCard,
    Detector::Iban,
    Detector::UsSsn,
    Detector::GithubPat,
    Detector::PrivateKey,
    Detector::CustomRegex,
];
pub(crate) fn legacy_id(id: &str) -> Result<Detector, Error> {
    let name = id.strip_suffix("@v1").ok_or(Error::UnsupportedCapability)?;
    LEGACY
        .into_iter()
        .find(|d| d.id() == name)
        .ok_or(Error::UnsupportedCapability)
}

/// An engine-borrowing session. Dropping the session releases its policy reference.
pub struct TextSession<'a> {
    engine: &'a crate::GuardEngine,
    plan: std::sync::Arc<ExecutionPlan>,
}

impl crate::GuardEngine {
    /// Reuse a pinned selection of official packs across text inputs.
    pub fn text_session(&self, packs: &[&str]) -> Result<TextSession<'_>, Error> {
        if packs.len() > 128 || packs.iter().any(|p| p.len() > 128) {
            return Err(Error::ResourceLimit);
        }
        let document =
            serde_json::json!({"schemaVersion":2,"id":"session","version":"1","packs":packs});
        self.text_session_from_json(&document.to_string())
    }

    /// Reuse a local policy including application-defined packs.
    pub fn text_session_from_json(&self, document: &str) -> Result<TextSession<'_>, Error> {
        Ok(TextSession {
            engine: self,
            plan: self.compile_plan(document)?,
        })
    }
}

// A dropped managed future must release its work just like a completed one.
struct ManagedJob(std::sync::Arc<crate::EvaluationHandle>);

impl Drop for ManagedJob {
    fn drop(&mut self) {
        self.0.release();
    }
}

impl TextSession<'_> {
    /// Admit a job with independent completion, release and cancellation.
    pub fn start(&self, text: &str) -> Result<std::sync::Arc<crate::EvaluationHandle>, Error> {
        let snapshot = self.engine.capture_text(text)?;
        let job = self.engine.start_plan(&snapshot, self.plan.clone());
        snapshot.release();
        job
    }
    /// Return local coverage and release the job on every exit path.
    pub async fn evaluate(&self, text: &str) -> Result<crate::EvaluationResult<String>, Error> {
        let job = ManagedJob(self.start(text)?);
        job.0.report().await
    }

    /// Atomically return local coverage and a redacted copy strictly on `Complete` + `Redact`,
    /// releasing the underlying job on every exit path.
    pub async fn redact(&self, text: &str) -> Result<crate::PackRedaction, Error> {
        let job = ManagedJob(self.start(text)?);
        job.0.pack_redaction().await
    }

    /// Evaluates text using an optional host local LLM escalation callback, automatically
    /// driving the two-phase pull/submit protocol and releasing the job on every exit path.
    pub async fn evaluate_with_escalator<F, Fut>(
        &self,
        text: &str,
        adapter_profile: crate::AdapterProfile,
        escalator: F,
    ) -> Result<crate::EvaluationResult<String>, Error>
    where
        F: FnOnce(crate::EscalationRequest) -> Fut,
        Fut: std::future::Future<
                Output = Result<crate::EscalationVerdict, crate::AdapterFailureReason>,
            >,
    {
        let job = ManagedJob(self.start(text)?);
        if let Some(req) = job.0.await_escalation(adapter_profile).await? {
            let nonce = req.request_nonce.clone();
            match escalator(req).await {
                Ok(verdict) => {
                    let _ = job.0.submit_escalation_verdict(verdict)?;
                }
                Err(reason) => {
                    let _ = job.0.fail_escalation(&nonce, reason)?;
                }
            }
        }
        job.0.report().await
    }

    /// Pass only the checked original on complete approval.
    pub async fn submit<T>(
        &self,
        text: &str,
        ready: impl FnOnce(&str) -> T,
    ) -> Result<Option<T>, Error> {
        let result = self.evaluate(text).await?;
        Ok((result.can_submit() && !self.engine.diagnostics().closing).then(|| ready(text)))
    }

    /// Submit a borrowed form once, only if every independent value passes this plan.
    /// Keys are trusted application metadata. Pass the exact expected set to hold
    /// omitted or unexpected fields. Check the final serialized text separately
    /// when joining values can create a new match. No job is held across the callback.
    pub async fn submit_fields<T>(
        &self,
        values: &std::collections::BTreeMap<String, String>,
        expected_fields: Option<&std::collections::BTreeSet<String>>,
        ready: impl FnOnce(&std::collections::BTreeMap<String, String>) -> T,
    ) -> Result<Option<T>, Error> {
        if !(1..=512).contains(&values.len()) {
            return Err(Error::ResourceLimit);
        }
        if expected_fields
            .is_some_and(|keys| keys.len() != values.len() || !keys.iter().eq(values.keys()))
        {
            return Ok(None);
        }
        let mut remaining = 1_048_576usize;
        for (name, text) in values {
            if !(1..=128).contains(&name.len()) {
                return Err(Error::ResourceLimit);
            }
            if text.len() > self.engine.max_input_bytes() as usize {
                return Err(Error::InputTooLarge);
            }
            remaining = remaining
                .checked_sub(text.len())
                .ok_or(Error::ResourceLimit)?;
        }
        for text in values.values() {
            if !self.evaluate(text).await?.can_submit() {
                return Ok(None);
            }
        }
        Ok((!self.engine.diagnostics().closing).then(|| ready(values)))
    }

    /// Async variant of [`Self::submit`]. Releases the evaluation handle before awaiting `ready`.
    pub async fn submit_async<'b, F, Fut, T>(
        &self,
        text: &'b str,
        ready: F,
    ) -> Result<Option<T>, Error>
    where
        F: FnOnce(&'b str) -> Fut,
        Fut: std::future::Future<Output = T>,
    {
        let result = self.evaluate(text).await?;
        if result.can_submit() && !self.engine.diagnostics().closing {
            Ok(Some(ready(text).await))
        } else {
            Ok(None)
        }
    }
}
