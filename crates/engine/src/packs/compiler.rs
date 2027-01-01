use super::{
    Algorithm, CompiledLexicon, Descriptor, InputView, LexiconMatchMode, PROFANITY_EN_LEXICON,
    PROFANITY_EN_V2_LEXICON, PROMPT_INJECTION_LEXICON, catalog, lookup,
};
use crate::escalation::SemanticEscalationRule;
use crate::{Action, DetailedError, Error, Policy, Unavailable};
use regex::{Regex, RegexBuilder, RegexSet, RegexSetBuilder};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// A versioned detector invocation. Only customRegex@v1 accepts a pattern.
#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct PackRule {
    /// Policy-local rule key.
    pub id: String,
    /// Exact detector ID including the version.
    pub detector: String,
    /// Missing coverage holds the result.
    pub required: bool,
    /// Warn, redact or block. Granular word lists also support review.
    pub on_match: Action,
    /// Required rules cannot record only a warning.
    pub on_unavailable: Unavailable,
    /// Bounded Rust regex on the original text (`customRegex@v1` only).
    #[serde(default)]
    pub pattern: Option<String>,
    /// Bounded word/phrase list (`termList@v1` only; 1..=2,048 terms).
    #[serde(default)]
    pub terms: Vec<String>,
    /// Boundary matching mode for `termList@v1` (`wholeWord` default, or `substring`).
    #[serde(default)]
    pub match_mode: Option<LexiconMatchMode>,
    /// Whether to fold homoglyphs, diacritics, and leetspeak for `termList@v1` (default `true`).
    #[serde(default)]
    pub fold_obfuscation: Option<bool>,
    /// Exact detector-view exclusions, scoped to this rule.
    #[serde(default)]
    pub allowlist: Vec<String>,
}

/// Application pack. Its ID must use a reverse-domain namespace and a positive @version.
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Pack {
    /// Example: com.example.internal@v1.
    pub id: String,
    /// Explicitly pinned dependencies.
    #[serde(default)]
    pub includes: Vec<String>,
    /// Local rules.
    #[serde(default)]
    pub rules: Vec<PackRule>,
}

/// A single unambiguous change to all uses of a detector in this profile.
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct RuleOverride {
    /// Exact detector ID.
    pub detector: String,
    /// Replacement match action.
    pub on_match: Option<Action>,
    /// Replacement failure action.
    pub on_unavailable: Option<Unavailable>,
}

/// Versioned policy document. Unrecognized fields fail validation.
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct PackPolicy {
    /// Supported schemas: `2` (deterministic packs) and `3` (adds optional `semanticEscalation`).
    pub schema_version: u32,
    /// Local policy identifier.
    pub id: String,
    /// Caller-selected revision.
    pub version: String,
    /// Ordered exact pack references.
    pub packs: Vec<String>,
    /// Application-wide packs whose rules may not be weakened.
    #[serde(default)]
    pub mandatory: Vec<String>,
    /// Local pack definitions.
    #[serde(default)]
    pub definitions: Vec<Pack>,
    /// Detector IDs explicitly removed from the effective policy.
    #[serde(default)]
    pub exclude: Vec<String>,
    /// Explicit detector adjustments.
    #[serde(default)]
    pub overrides: Vec<RuleOverride>,
    /// Optional single semantic escalation rule (`schemaVersion: 3` only).
    #[serde(default)]
    pub semantic_escalation: Option<SemanticEscalationRule>,
}

pub(crate) struct CompiledRule {
    pub rule: PackRule,
    pub descriptor: &'static Descriptor,
    pub regex: Option<Regex>,
    pub lexicon: Option<CompiledLexicon>,
    pub max_match_len: Option<usize>,
    pub reuse: Option<usize>,
    pub pattern_index: Option<usize>,
}

impl CompiledRule {
    pub(crate) fn lexicon_matcher(&self) -> Option<&CompiledLexicon> {
        match self.descriptor.algorithm {
            Algorithm::Lexicon | Algorithm::WordList => self.lexicon.as_ref(),
            Algorithm::PromptInjectionMarkers => Some(&PROMPT_INJECTION_LEXICON),
            Algorithm::ProfanityEn => Some(&PROFANITY_EN_LEXICON),
            Algorithm::ProfanityEnV2
            | Algorithm::ProfanityVariantEn
            | Algorithm::ProfanityVariantEnV2 => Some(&PROFANITY_EN_V2_LEXICON),
            _ => None,
        }
    }
}

/// Immutable plan shared by evaluations. No input or process-wide mutable policy registry.
pub struct ExecutionPlan {
    pub(crate) id: String,
    pub(crate) version: String,
    pub(crate) rules: Vec<CompiledRule>,
    pub(crate) semantic_escalation: Option<SemanticEscalationRule>,
    pub(crate) classifier: Option<crate::cascade::Classifier>,
    pub(crate) needs_view: bool,
    pub(crate) needs_lexicon_folded: bool,
    pub(crate) needs_lexicon_plain: bool,
    pub(crate) prefilter: Option<RegexSet>,
    pub(crate) legacy: bool,
    packs: Vec<String>,
}

/// Backwards-compatible validated v1 policy backed by the shared execution plan.
pub struct ValidatedPolicy {
    policy: Policy,
    pub(crate) plan: Arc<ExecutionPlan>,
}

impl ValidatedPolicy {
    /// Validate rule identities, actions, allowlists, regex syntax and aggregate budgets.
    pub fn new(policy: Policy) -> Result<Self, Error> {
        Self::new_detailed(policy).map_err(Into::into)
    }

    /// Validate a v1 policy, returning a fixed content-free structural reason token on failure.
    pub fn new_detailed(policy: Policy) -> Result<Self, DetailedError> {
        let rules = policy
            .rules
            .iter()
            .map(|r| PackRule {
                id: r.id.clone(),
                detector: format!("{}@v1", r.detector.id()),
                required: r.required,
                on_match: r.on_match,
                on_unavailable: r.on_unavailable,
                pattern: r.pattern.clone(),
                terms: Vec::new(),
                match_mode: None,
                fold_obfuscation: None,
                allowlist: r.allowlist.clone(),
            })
            .collect();
        let plan = ExecutionPlan::build(
            policy.id.clone(),
            policy.version.clone(),
            rules,
            None,
            vec![],
            true,
        )?;
        Ok(Self {
            policy,
            plan: Arc::new(plan),
        })
    }
    /// The original policy may contain caller-sensitive labels and patterns.
    pub fn specification(&self) -> &Policy {
        &self.policy
    }
    /// Use the same plan and lifetime machinery as versioned policies.
    pub fn execution_plan(&self) -> Arc<ExecutionPlan> {
        self.plan.clone()
    }
}

fn valid_id(id: &str) -> bool {
    let Some((path, version)) = id.split_once("@v") else {
        return false;
    };
    id.len() <= 128
        && version
            .parse::<u32>()
            .is_ok_and(|v| v > 0 && v.to_string() == version)
        && path.split('.').count() >= 3
        && path.split('.').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        })
}

#[derive(Default)]
struct Resolver<'a> {
    definitions: HashMap<&'a str, &'a Pack>,
    visiting: HashSet<String>,
    resolved: Vec<String>,
    rules: Vec<PackRule>,
}
impl Resolver<'_> {
    fn insert(&mut self, rule: PackRule) -> Result<(), DetailedError> {
        if let Some(old) = self.rules.iter().find(|r| r.id == rule.id) {
            return if *old == rule {
                Ok(())
            } else {
                Err(Error::InvalidPolicy.with_reason("duplicateOrConflictingRuleId"))
            };
        }
        if self.rules.len() >= 64 {
            return Err(Error::ResourceLimit.with_reason("policyRuleCountQuota"));
        }
        self.rules.push(rule);
        Ok(())
    }
    fn add(&mut self, id: &str) -> Result<(), DetailedError> {
        if self.resolved.iter().any(|p| p == id) {
            return Ok(());
        }
        if self.visiting.len() >= 16 || !self.visiting.insert(id.to_owned()) {
            return Err(Error::InvalidPolicy.with_reason("packCycleOrDepthExceeded"));
        }
        if let Some(pack) = catalog()?.packs.iter().find(|p| p.id == id) {
            for dep in &pack.includes {
                self.add(dep)?;
            }
            for name in &pack.detectors {
                self.insert(PackRule {
                    id: name.clone(),
                    detector: name.clone(),
                    required: true,
                    on_match: lookup(name)?.default_action.unwrap_or(Action::Redact),
                    on_unavailable: Unavailable::NeedsReview,
                    pattern: None,
                    terms: vec![],
                    match_mode: None,
                    fold_obfuscation: None,
                    allowlist: vec![],
                })?;
            }
        } else {
            let pack = *self.definitions.get(id).ok_or_else(|| {
                Error::UnsupportedCapability.with_reason("unknownPackOrDetectorId")
            })?;
            for dep in &pack.includes {
                self.add(dep)?;
            }
            for rule in &pack.rules {
                self.insert(rule.clone())?;
            }
        }
        self.visiting.remove(id);
        if self.resolved.len() >= 128 {
            return Err(Error::ResourceLimit.with_reason("policyPackCountQuota"));
        }
        self.resolved.push(id.to_owned());
        Ok(())
    }
}

impl PackPolicy {
    /// Resolve dependencies before admitting work. Mandatory rules are resolved first.
    pub fn compile(self) -> Result<ExecutionPlan, Error> {
        self.compile_detailed().map_err(Into::into)
    }

    /// Resolve dependencies, returning a fixed content-free structural reason token on failure.
    pub fn compile_detailed(self) -> Result<ExecutionPlan, DetailedError> {
        if self.schema_version != 2 && self.schema_version != 3 {
            return Err(Error::UnsupportedCapability.with_reason("unsupportedSchemaVersion"));
        }
        if self.schema_version == 2 && self.semantic_escalation.is_some() {
            return Err(
                Error::UnsupportedCapability.with_reason("semanticEscalationRequiresSchemaV3")
            );
        }
        if self.definitions.len() > 64
            || self.packs.len() + self.mandatory.len() > 128
            || self.overrides.len() > 64
            || self.exclude.len() > 64
        {
            return Err(Error::ResourceLimit.with_reason("policyPackCountQuota"));
        }
        let mut resolver = Resolver::default();
        for p in &self.definitions {
            if !valid_id(&p.id) {
                return Err(Error::InvalidPolicy.with_reason("invalidPackIdFormat"));
            }
            if p.includes.len() + p.rules.len() > 64 {
                return Err(Error::InvalidPolicy.with_reason("policyRuleCountQuota"));
            }
            if p.includes.is_empty() && p.rules.is_empty() {
                return Err(Error::InvalidPolicy.with_reason("emptyPackDefinition"));
            }
            if catalog()?.packs.iter().any(|old| old.id == p.id) {
                return Err(Error::InvalidPolicy.with_reason("shadowsOfficialPack"));
            }
            if resolver.definitions.insert(&p.id, p).is_some() {
                return Err(Error::InvalidPolicy.with_reason("duplicatePackDefinition"));
            }
        }
        for id in &self.mandatory {
            resolver.add(id)?;
        }
        let mandatory = resolver.rules.len();
        if resolver.rules.iter().any(|r| !r.required) {
            return Err(Error::InvalidPolicy.with_reason("mandatoryRuleCannotBeWeakened"));
        }
        for id in &self.packs {
            resolver.add(id)?;
        }
        if resolver
            .definitions
            .keys()
            .any(|id| !resolver.resolved.iter().any(|s| s == *id))
        {
            return Err(Error::InvalidPolicy.with_reason("unusedPackDefinition"));
        }
        let mut changed = HashSet::new();
        for change in self.overrides {
            if !changed.insert(change.detector.clone()) {
                return Err(Error::InvalidPolicy.with_reason("duplicateOverrideOrExclusion"));
            }
            if change.on_match.is_none() && change.on_unavailable.is_none() {
                return Err(Error::InvalidPolicy.with_reason("invalidRuleAction"));
            }
            let mut found = false;
            for (i, r) in resolver
                .rules
                .iter_mut()
                .enumerate()
                .filter(|(_, r)| r.detector == change.detector)
            {
                found = true;
                if let Some(action) = change.on_match {
                    if i < mandatory && action.priority() < r.on_match.priority() {
                        return Err(
                            Error::InvalidPolicy.with_reason("mandatoryRuleCannotBeWeakened")
                        );
                    }
                    r.on_match = action;
                }
                if let Some(fallback) = change.on_unavailable {
                    if i < mandatory
                        && fallback != r.on_unavailable
                        && fallback != Unavailable::Block
                    {
                        return Err(
                            Error::InvalidPolicy.with_reason("mandatoryRuleCannotBeWeakened")
                        );
                    }
                    r.on_unavailable = fallback;
                }
            }
            if !found {
                return Err(Error::InvalidPolicy.with_reason("overrideTargetNotSelected"));
            }
        }
        for id in self.exclude {
            if !changed.insert(id.clone()) {
                return Err(Error::InvalidPolicy.with_reason("duplicateOverrideOrExclusion"));
            }
            if resolver.rules[..mandatory].iter().any(|r| r.detector == id) {
                return Err(Error::InvalidPolicy.with_reason("mandatoryRuleCannotBeExcluded"));
            }
            if !resolver.rules.iter().any(|r| r.detector == id) {
                return Err(Error::InvalidPolicy.with_reason("overrideTargetNotSelected"));
            }
            resolver.rules.retain(|r| r.detector != id);
        }
        Self::finish(self.id, self.version, resolver, self.semantic_escalation)
    }
    fn finish(
        id: String,
        version: String,
        r: Resolver<'_>,
        semantic_escalation: Option<SemanticEscalationRule>,
    ) -> Result<ExecutionPlan, DetailedError> {
        ExecutionPlan::build(id, version, r.rules, semantic_escalation, r.resolved, false)
    }
}

impl ExecutionPlan {
    /// Ordered resolved pack revisions, including dependencies.
    pub fn pack_ids(&self) -> &[String] {
        &self.packs
    }

    /// Returns true if this compiled plan configures a local LLM semantic escalation rule.
    pub fn has_semantic_escalation(&self) -> bool {
        self.semantic_escalation.is_some()
    }

    pub(crate) fn has_private_key(&self) -> bool {
        self.rules
            .iter()
            .any(|r| r.descriptor.algorithm == Algorithm::PrivateKey)
    }

    /// Compile an in-memory UTF-8 document. No URLs, paths or dynamic code are resolved.
    pub fn from_json(document: &str) -> Result<Self, Error> {
        Self::from_json_detailed(document).map_err(Into::into)
    }

    /// Compile an in-memory UTF-8 document, returning a fixed content-free reason token on failure.
    pub fn from_json_detailed(document: &str) -> Result<Self, DetailedError> {
        if document.len() > 524288 {
            return Err(Error::ResourceLimit.with_reason("policyDocumentTooLarge"));
        }
        serde_json::from_str::<PackPolicy>(document)
            .map_err(|_| Error::InvalidPolicy.with_reason("invalidJsonSyntax"))?
            .compile_detailed()
    }

    /// Effective rule and pack identities. Caller labels are private, do not log this.
    pub fn describe(&self) -> String {
        let rules: Vec<_> = self
            .rules
            .iter()
            .map(|r| {
                serde_json::json!({
                    "id":r.rule.id,"detector":r.rule.detector,"required":r.rule.required,
                    "onMatch":r.rule.on_match,"onUnavailable":r.rule.on_unavailable
                })
            })
            .collect();
        let schema_version = if self.semantic_escalation.is_some() {
            3
        } else {
            2
        };
        let mut obj = serde_json::json!({
            "schemaVersion": schema_version,
            "id": self.id,
            "version": self.version,
            "packs": self.packs,
            "rules": rules
        });
        if let Some(sem) = &self.semantic_escalation {
            obj["semanticEscalation"] = serde_json::json!({
                "id": sem.id,
                "categories": sem.categories,
                "categoryPolicies": sem.category_policies,
                "threshold": sem.threshold,
                "required": sem.required,
                "onMatch": sem.on_match,
                "onUnavailable": sem.on_unavailable,
                "onSafetyRefusal": sem.on_safety_refusal,
                "privacyProfile": sem.privacy_profile,
                "preRedactTier0": sem.pre_redact_tier0,
                "maxInputBytes": sem.max_input_bytes,
                "timeoutMs": sem.timeout_ms,
            });
        }
        obj.to_string()
    }

    fn build(
        id: String,
        version: String,
        rules: Vec<PackRule>,
        mut semantic_escalation: Option<SemanticEscalationRule>,
        packs: Vec<String>,
        legacy: bool,
    ) -> Result<Self, DetailedError> {
        if id.is_empty() || id.len() > 128 || version.is_empty() || version.len() > 64 {
            return Err(Error::InvalidPolicy.with_reason("invalidPolicyMetadata"));
        }
        if rules.is_empty() {
            return Err(Error::InvalidPolicy.with_reason("emptyRuleSet"));
        }
        if rules.len() > 64 {
            return Err(Error::InvalidPolicy.with_reason("policyRuleCountQuota"));
        }
        let mut ids = HashSet::new();
        let custom_count = rules.iter().filter(|r| r.pattern.is_some()).count().max(1);
        let (mut pattern_bytes, mut allowlist_bytes, mut lexicon_bytes) = (0, 0, 0);
        let mut compiled: Vec<CompiledRule> = vec![];
        let mut prefilter = vec![];
        let mut needs_view = false;
        let mut needs_lexicon_folded = false;
        let mut needs_lexicon_plain = false;
        for rule in rules {
            let descriptor =
                lookup(&rule.detector).map_err(|e| e.with_reason("unknownPackOrDetectorId"))?;
            needs_view |= descriptor.view == InputView::Identifier;
            if rule.id.is_empty() || rule.id.len() > 128 {
                return Err(Error::InvalidPolicy.with_reason("invalidPolicyMetadata"));
            }
            if !ids.insert(rule.id.clone()) {
                return Err(Error::InvalidPolicy.with_reason("duplicateOrConflictingRuleId"));
            }
            if !matches!(rule.on_match, Action::Warn | Action::Redact | Action::Block)
                && !(matches!(
                    descriptor.algorithm,
                    Algorithm::WordList
                        | Algorithm::ProfanityVariantEn
                        | Algorithm::ProfanityVariantEnV2
                ) && rule.on_match == Action::NeedsReview)
            {
                return Err(Error::InvalidPolicy.with_reason("invalidRuleAction"));
            }
            if rule.required && rule.on_unavailable == Unavailable::RecordWarning {
                return Err(Error::InvalidPolicy.with_reason("requiredRuleCannotWarnOnUnavailable"));
            }
            if rule.allowlist.len() > 64 {
                return Err(Error::InvalidPolicy.with_reason("allowlistBudgetExceeded"));
            }
            if rule
                .allowlist
                .iter()
                .any(|s| s.is_empty() || s.len() > 4096)
            {
                return Err(Error::InvalidPolicy.with_reason("invalidAllowlistEntry"));
            }
            allowlist_bytes += rule.allowlist.iter().map(String::len).sum::<usize>();
            if allowlist_bytes > 262144 {
                return Err(Error::InvalidPolicy.with_reason("allowlistBudgetExceeded"));
            }
            let has_lexicon_fields = !rule.terms.is_empty()
                || rule.match_mode.is_some()
                || rule.fold_obfuscation.is_some();
            if descriptor.algorithm != Algorithm::Lexicon && has_lexicon_fields {
                return Err(Error::InvalidPolicy.with_reason("lexiconFieldsNotAllowedForDetector"));
            }
            let (regex, lexicon, max_match_len) = if descriptor.algorithm == Algorithm::Custom {
                let pattern = rule
                    .pattern
                    .as_ref()
                    .ok_or_else(|| Error::InvalidPolicy.with_reason("missingCustomRegexPattern"))?;
                pattern_bytes += pattern.len();
                if pattern.is_empty() || pattern.len() > 4096 {
                    return Err(Error::InvalidRegex.with_reason("regexEmptyOrTooLong"));
                }
                if pattern_bytes > 65536 {
                    return Err(Error::InvalidRegex.with_reason("totalRegexBudgetExceeded"));
                }
                let hir = regex_syntax::Parser::new()
                    .parse(pattern)
                    .map_err(|_| Error::InvalidRegex.with_reason("regexSyntaxUnsupported"))?;
                if !hir.properties().minimum_len().is_some_and(|n| n > 0) {
                    return Err(Error::InvalidRegex.with_reason("regexMatchesEmptyString"));
                }
                let max_len = hir.properties().maximum_len();
                let compiled_re = RegexBuilder::new(pattern)
                    .size_limit(1048576 / custom_count)
                    .dfa_size_limit(131072 / custom_count)
                    .build()
                    .map_err(|_| Error::InvalidRegex.with_reason("regexCompiledBudgetExceeded"))?;
                (Some(compiled_re), None, max_len)
            } else if descriptor.algorithm == Algorithm::WordList {
                if rule.pattern.is_some() {
                    return Err(Error::InvalidPolicy.with_reason("patternNotAllowedForDetector"));
                }
                let built = CompiledLexicon::build(
                    &descriptor.words,
                    LexiconMatchMode::WholeWord,
                    true,
                    &mut 0,
                )?;
                needs_lexicon_folded = true;
                let max_len = Some(built.max_term_bytes);
                (None, Some(built), max_len)
            } else if descriptor.algorithm == Algorithm::Lexicon {
                if rule.pattern.is_some() {
                    return Err(Error::InvalidPolicy.with_reason("patternNotAllowedForDetector"));
                }
                let match_mode = rule.match_mode.unwrap_or_default();
                let fold = rule.fold_obfuscation.unwrap_or(true);
                let built =
                    CompiledLexicon::build(&rule.terms, match_mode, fold, &mut lexicon_bytes)?;
                if fold {
                    needs_lexicon_folded = true;
                } else {
                    needs_lexicon_plain = true;
                }
                let max_len = Some(built.max_term_bytes);
                (None, Some(built), max_len)
            } else if matches!(
                descriptor.algorithm,
                Algorithm::PromptInjectionMarkers
                    | Algorithm::ProfanityEn
                    | Algorithm::ProfanityEnV2
                    | Algorithm::ProfanityVariantEn
                    | Algorithm::ProfanityVariantEnV2
            ) {
                if rule.pattern.is_some() {
                    return Err(Error::InvalidPolicy.with_reason("patternNotAllowedForDetector"));
                }
                needs_lexicon_folded = true;
                let max_len = match descriptor.algorithm {
                    Algorithm::PromptInjectionMarkers => {
                        Some(PROMPT_INJECTION_LEXICON.max_term_bytes)
                    }
                    Algorithm::ProfanityEn => Some(PROFANITY_EN_LEXICON.max_term_bytes),
                    Algorithm::ProfanityEnV2 => Some(PROFANITY_EN_V2_LEXICON.max_term_bytes),
                    _ => None,
                };
                (None, None, max_len)
            } else {
                if rule.pattern.is_some() {
                    return Err(Error::InvalidPolicy.with_reason("patternNotAllowedForDetector"));
                }
                descriptor.expression()?;
                let max_len = descriptor.pattern_str().and_then(|pat| {
                    regex_syntax::Parser::new()
                        .parse(pat)
                        .ok()
                        .and_then(|hir| hir.properties().maximum_len())
                });
                (None, None, max_len)
            };
            let reuse = compiled.iter().position(|old| {
                old.rule.detector == rule.detector
                    && old.rule.pattern == rule.pattern
                    && old.rule.terms == rule.terms
                    && old.rule.match_mode == rule.match_mode
                    && old.rule.fold_obfuscation == rule.fold_obfuscation
                    && old.rule.allowlist == rule.allowlist
            });
            let pattern_index = if matches!(
                descriptor.algorithm,
                Algorithm::Pattern | Algorithm::Credential
            ) && descriptor.view == InputView::Original
                && !legacy
            {
                let index = prefilter.len();
                prefilter.push(
                    descriptor
                        .pattern
                        .as_ref()
                        .ok_or(Error::InvalidConfiguration)?
                        .as_str(),
                );
                Some(index)
            } else {
                None
            };
            compiled.push(CompiledRule {
                rule,
                descriptor,
                regex,
                lexicon,
                max_match_len,
                reuse,
                pattern_index,
            });
        }
        let mut classifier = None;
        if let Some(sem) = &mut semantic_escalation {
            sem.validate_detailed(&ids)?;
            // The compiled classifier owns the trigger's behavior. Retain only
            // fallback settings, never a second serialized copy of its weights.
            if let crate::EscalationTrigger::CompactCascade { model } = &mut sem.trigger {
                classifier = Some(
                    model
                        .compile_and_clear(&sem.categories)
                        .ok_or_else(|| Error::InvalidPolicy.with_reason("invalidCompactModel"))?,
                );
            }
        }
        let prefilter = if prefilter.len() > 1 {
            // The set only eliminates impossible matches. If it exceeds its budget,
            // execute every individually validated scanner in policy order.
            RegexSetBuilder::new(prefilter)
                .size_limit(4 << 20)
                .dfa_size_limit(256 << 10)
                .build()
                .ok()
        } else {
            None
        };
        Ok(Self {
            id,
            version,
            rules: compiled,
            classifier,
            semantic_escalation,
            packs,
            needs_view,
            needs_lexicon_folded,
            needs_lexicon_plain,
            prefilter,
            legacy,
        })
    }
}
