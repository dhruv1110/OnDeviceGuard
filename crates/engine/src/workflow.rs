//! Bounded deterministic operations over existing Rust jobs. One active call per scope.
use crate::engine::{lock, random_id};
use crate::{
    Action, CoverageState, Error, EvaluationHandle, EvaluationResult, ExecutionPlan, GuardEngine,
    Status,
};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::sync::{
    Arc, Mutex, Weak,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

const MAX_ITEMS: usize = 512;
const MAX_DEPTH: usize = 16;
const MAX_ALIASES: usize = 256;
const MAX_ALIAS_BYTES: usize = 65_536;
const PREFIX: &str = "[ODG_";

/// Single-flight deterministic scope. Release after use to erase alias mappings
/// and cancel any pending evaluation. Engine shutdown also revokes the scope.
pub struct Workflow {
    engine: Arc<GuardEngine>,
    plan: Arc<ExecutionPlan>,
    candidate: Option<Arc<ExecutionPlan>>,
    expires: Instant,
    busy: AtomicBool,
    closed: AtomicBool,
    job: Mutex<Weak<EvaluationHandle>>,
    aliases: Mutex<Aliases>,
}

#[derive(Default)]
struct Aliases {
    // Map opaque random tokens to private originals. Only the most recent
    // successful transformation authorizes a single explicit local restore.
    values: HashMap<String, Zeroizing<String>>,
    allowed: HashMap<String, usize>,
    bytes: usize,
}

struct Call<'a>(&'a Workflow, Instant);
impl Drop for Call<'_> {
    fn drop(&mut self) {
        self.0.busy.store(false, Ordering::Release);
    }
}

struct Managed(Arc<EvaluationHandle>);
impl Drop for Managed {
    fn drop(&mut self) {
        self.0.release();
    }
}

impl GuardEngine {
    /// Open one of at most eight scopes. Both plans must be deterministic.
    /// TTL is a hard access limit of 1–3600 seconds, measured from creation.
    pub fn open_workflow(
        self: &Arc<Self>,
        plan: Arc<ExecutionPlan>,
        candidate: Option<Arc<ExecutionPlan>>,
        ttl_seconds: u32,
    ) -> Result<Arc<Workflow>, Error> {
        if !(1..=3600).contains(&ttl_seconds)
            || plan.semantic_escalation.is_some()
            || candidate
                .as_ref()
                .is_some_and(|c| c.semantic_escalation.is_some())
        {
            return Err(Error::InvalidConfiguration);
        }
        let _guard = lock(&self.shared.admission);
        if !self.shared.open.load(Ordering::Acquire) {
            return Err(Error::Closed);
        }
        let mut scopes = lock(&self.shared.workflows);
        scopes.retain(|w| {
            w.upgrade()
                .is_some_and(|s| s.check().is_ok() || s.busy.load(Ordering::Acquire))
        });
        if scopes.len() >= 8 {
            return Err(Error::ResourceLimit);
        }
        let scope = Arc::new(Workflow {
            engine: self.clone(),
            plan,
            candidate,
            expires: Instant::now() + Duration::from_secs(ttl_seconds.into()),
            busy: AtomicBool::new(false),
            closed: AtomicBool::new(false),
            job: Mutex::new(Weak::new()),
            aliases: Mutex::default(),
        });
        scopes.push(Arc::downgrade(&scope));
        Ok(scope)
    }
}

impl Workflow {
    pub(crate) fn revoke(&self) {
        self.closed.store(true, Ordering::Release);
        *lock(&self.aliases) = Aliases::default();
    }
    /// Idempotently revoke this scope and request cancellation of its active job.
    pub fn release(&self) {
        self.revoke();
        let pending = lock(&self.job).upgrade();
        if let Some(job) = pending {
            job.cancel();
        }
    }
    fn check(&self) -> Result<(), Error> {
        if !self.engine.shared.open.load(Ordering::Acquire) {
            return Err(Error::Closed);
        }
        if Instant::now() >= self.expires {
            self.revoke();
        }
        if self.closed.load(Ordering::Acquire) {
            return Err(Error::ReleasedReference);
        }
        Ok(())
    }
    fn enter(&self, bytes: usize) -> Result<Call<'_>, Error> {
        self.check()?;
        if bytes > self.engine.max_input_bytes() as usize {
            return Err(Error::InputTooLarge);
        }
        if self.busy.swap(true, Ordering::AcqRel) {
            return Err(Error::Busy);
        }
        Ok(Call(self, Instant::now()))
    }
    /// Check every decoded scalar and key of one JSON object or array. Preserve
    /// untouched source bytes. A matching key or non-string scalar holds the
    /// entire document. No transformed bytes are returned on any failed check.
    pub async fn protect_json(&self, input: &str) -> Result<String, Error> {
        let call = self.enter(input.len())?;
        let parts = json_parts(input)?;
        let mut output = Zeroizing::new(String::with_capacity(input.len()));
        let mut cursor = 0;
        let mut replaced = 0;
        for part in parts {
            let report = call.evaluate(&self.plan, &part.value).await?;
            let mut replacement = checked_copy(&self.plan, &report, &part.value)?;
            if let Some(key) = part.key {
                // Preserve label context for e.g. a password in a JSON member.
                let labeled = Zeroizing::new(format!("{}: {}", key, part.value.as_str()));
                let contextual = call.evaluate(&self.plan, &labeled).await?;
                ensure_transformable(&self.plan, &contextual)?;
                if contextual.findings.iter().any(|f| {
                    !report.findings.iter().any(|v| {
                        v.detector == f.detector
                            && v.start_utf8 as usize + key.len() + 2 == f.start_utf8 as usize
                            && v.end_utf8 as usize + key.len() + 2 == f.end_utf8 as usize
                    })
                }) {
                    // Do not translate synthesized offsets back into JSON.
                    replacement = Some("[REDACTED_VALUE]".into());
                }
            }
            if let Some(text) = replacement {
                if !part.replaceable {
                    return Err(Error::ArtifactUnavailable);
                }
                output.push_str(&input[cursor..part.start]);
                output.push_str(&serde_json::to_string(&text).map_err(|_| Error::InternalFailure)?);
                replaced += 1;
                cursor = part.end;
                call.limit(output.len())?;
            }
        }
        output.push_str(&input[cursor..]);
        call.limit(output.len())?;
        let mut m = lock(&self.engine.shared.impact);
        crate::impact::add(&mut m.json_documents_checked, 1);
        if replaced > 0 {
            crate::impact::add(&mut m.json_documents_redacted, 1);
            crate::impact::add(&mut m.json_values_redacted, replaced);
        }
        Ok(std::mem::take(&mut output))
    }

    /// Replace exact repeated matched spans with stable random aliases for
    /// this scope. A new request revokes the previous restoration permission.
    pub async fn pseudonymize(&self, input: &str) -> Result<String, Error> {
        let call = self.enter(input.len())?;
        lock(&self.aliases).allowed.clear();
        if input.contains(PREFIX) {
            return Err(Error::InvalidEncoding);
        }
        let report = call.evaluate(&self.plan, input).await?;
        ensure_transformable(&self.plan, &report)?;
        let mut spans = report
            .findings
            .iter()
            .map(|f| (f.start_utf8 as usize, f.end_utf8 as usize))
            .collect::<Vec<_>>();
        spans.sort_unstable();
        let mut merged: Vec<(usize, usize)> = vec![];
        for (start, end) in spans {
            if let Some(last) = merged.last_mut()
                && start < last.1
            {
                last.1 = last.1.max(end);
            } else {
                merged.push((start, end));
            }
        }
        let mut aliases = lock(&self.aliases);
        let mut staged = Aliases::default();
        let mut output = Zeroizing::new(String::new());
        let mut cursor = 0;
        for (start, end) in merged {
            let original = input
                .get(start..end)
                .filter(|s| !s.is_empty())
                .ok_or(Error::ArtifactUnavailable)?;
            let existing = aliases
                .values
                .iter()
                .chain(&staged.values)
                .find(|(_, v)| v.as_str() == original)
                .map(|(k, _)| k.clone());
            let token = if let Some(token) = existing {
                token
            } else {
                staged.bytes += original.len();
                if aliases.bytes + staged.bytes > MAX_ALIAS_BYTES
                    || aliases.values.len() + staged.values.len() >= MAX_ALIASES
                {
                    return Err(Error::ResourceLimit);
                }
                let token = format!("{PREFIX}{}]", random_id()?);
                if aliases.values.contains_key(&token) || staged.values.contains_key(&token) {
                    return Err(Error::InternalFailure);
                }
                staged
                    .values
                    .insert(token.clone(), Zeroizing::new(original.to_owned()));
                token
            };
            output.push_str(&input[cursor..start]);
            output.push_str(&token);
            *staged.allowed.entry(token).or_default() += 1;
            cursor = end;
        }
        output.push_str(&input[cursor..]);
        call.limit_locked(output.len())?;
        aliases.values.extend(staged.values);
        aliases.bytes += staged.bytes;
        aliases.allowed = staged.allowed;
        if !aliases.allowed.is_empty() {
            crate::impact::add(&mut lock(&self.engine.shared.impact).texts_pseudonymized, 1);
        }
        Ok(std::mem::take(&mut output))
    }

    /// Explicitly restore only aliases from the last successful request once,
    /// for local display. An unknown, duplicated or malformed token fails atomically.
    /// Restored text is sensitive and has no approval to be sent.
    pub fn restore_local(&self, reply: &str) -> Result<String, Error> {
        let call = self.enter(reply.len())?;
        let mut store = lock(&self.aliases);
        let mut allowed = std::mem::take(&mut store.allowed);
        let mut output = Zeroizing::new(String::new());
        let mut rest = reply;
        let mut found = false;
        while let Some(i) = rest.find(PREFIX) {
            output.push_str(&rest[..i]);
            rest = &rest[i..];
            let token = rest
                .get(..PREFIX.len() + 33)
                .ok_or(Error::InvalidReference)?;
            let count = allowed
                .get_mut(token)
                .filter(|n| **n > 0)
                .ok_or(Error::InvalidReference)?;
            *count -= 1;
            let original = store.values.get(token).ok_or(Error::InvalidReference)?;
            call.limit_locked(output.len() + original.len())?;
            output.push_str(original);
            rest = &rest[token.len()..];
            found = true;
        }
        if !found {
            return Err(Error::InvalidReference);
        }
        output.push_str(rest);
        call.limit_locked(output.len())?;
        Ok(std::mem::take(&mut output))
    }

    /// Compare effective decisions over a bounded local sample. No sample,
    /// private rule name, policy content or redacted copy enters the summary.
    pub async fn compare(&self, samples: &[String]) -> Result<Comparison, Error> {
        let candidate = self.candidate.as_ref().ok_or(Error::InvalidConfiguration)?;
        if !(1..=MAX_ITEMS).contains(&samples.len()) {
            return Err(Error::ResourceLimit);
        }
        let call = self.enter(samples.iter().map(String::len).sum())?;
        let mut result = Comparison::default();
        let mut timings = [vec![], vec![]];
        for text in samples {
            let before = call.evaluate(&self.plan, text).await?;
            let after = call.evaluate(candidate, text).await?;
            for (i, r) in [&before, &after].into_iter().enumerate() {
                timings[i].push(r.elapsed_micros);
                result.incomplete[i] += usize::from(r.status != Status::Complete);
                result.held[i] += usize::from(!r.can_submit());
                result.matches[i] += usize::from(!r.findings.is_empty());
            }
            result.samples += 1;
            result.action_changes += usize::from(before.action != after.action);
            result.new_holds += usize::from(before.can_submit() && !after.can_submit());
            result.new_approvals += usize::from(!before.can_submit() && after.can_submit());
            result.lost_required_coverage += usize::from(before.coverage.iter().any(|x| {
                x.required
                    && x.state == CoverageState::Completed
                    && !after.coverage.iter().any(|y| {
                        y.required
                            && x.rule_id == y.rule_id
                            && x.detector == y.detector
                            && y.state == CoverageState::Completed
                    })
            }));
            result.changed_spans += usize::from(
                before
                    .findings
                    .iter()
                    .map(|f| (f.start_utf8, f.end_utf8))
                    .ne(after.findings.iter().map(|f| (f.start_utf8, f.end_utf8))),
            );
        }
        for (i, t) in timings.iter_mut().enumerate() {
            t.sort_unstable();
            result.p95_micros[i] = t[(t.len() * 95).div_ceil(100) - 1];
        }
        call.limit(0)?;
        Ok(result)
    }
}

impl Call<'_> {
    fn limit_locked(&self, n: usize) -> Result<(), Error> {
        if self.0.closed.load(Ordering::Acquire)
            || !self.0.engine.shared.open.load(Ordering::Acquire)
            || Instant::now() >= self.0.expires
        {
            return Err(Error::ReleasedReference);
        }
        if n > self.0.engine.max_input_bytes() as usize
            || self.1.elapsed()
                >= Duration::from_millis(self.0.engine.shared.limits.deadline_ms.into())
        {
            return Err(Error::ResourceLimit);
        }
        Ok(())
    }
    fn limit(&self, n: usize) -> Result<(), Error> {
        self.0.check()?;
        self.limit_locked(n)
    }
    async fn evaluate(
        &self,
        plan: &Arc<ExecutionPlan>,
        text: &str,
    ) -> Result<EvaluationResult<String>, Error> {
        self.limit(text.len())?;
        let engine = &self.0.engine;
        let snapshot = engine.capture_text(text)?;
        let started = engine.start_preview(&snapshot, plan.clone());
        snapshot.release();
        let job = Managed(started?);
        *lock(&self.0.job) = Arc::downgrade(&job.0);
        self.limit(0)?;
        let report = job.0.report().await?;
        self.limit(0)?;
        Ok(report)
    }
}

fn ensure_transformable(
    plan: &ExecutionPlan,
    report: &EvaluationResult<String>,
) -> Result<(), Error> {
    if report.can_submit()
        || (report.status == Status::Complete
            && report.action == Action::Redact
            && report.warnings.is_empty()
            && !report.findings.is_empty()
            && report.findings.iter().all(|finding| {
                plan.rules
                    .iter()
                    .any(|r| r.rule.id == finding.rule_id && r.rule.on_match == Action::Redact)
            })
            && report
                .coverage
                .iter()
                .all(|r| r.state == CoverageState::Completed))
    {
        Ok(())
    } else {
        Err(Error::ArtifactUnavailable)
    }
}

fn checked_copy(
    plan: &ExecutionPlan,
    report: &EvaluationResult<String>,
    text: &str,
) -> Result<Option<String>, Error> {
    ensure_transformable(plan, report)?;
    if report.can_submit() {
        return Ok(None);
    }
    crate::engine::redact_text(text, report.findings.clone())
        .map(|(text, _)| Some(text))
        .ok_or(Error::ArtifactUnavailable)
}

/// Counts of decision changes. Paired counters use [current, proposed] order.
#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Comparison {
    /// Number of pairs evaluated.
    pub samples: usize,
    /// Documents with findings.
    pub matches: [usize; 2],
    /// Documents ineligible for submission.
    pub held: [usize; 2],
    /// Documents without complete required coverage.
    pub incomplete: [usize; 2],
    /// Matching action changed.
    pub action_changes: usize,
    /// Previously approved documents now held.
    pub new_holds: usize,
    /// Previously held documents now approved.
    pub new_approvals: usize,
    /// Documents losing at least one completed required rule and detector identity.
    pub lost_required_coverage: usize,
    /// Documents with a different sequence of original ranges.
    pub changed_spans: usize,
    /// 95th percentile worker execution time, in microseconds.
    pub p95_micros: [u64; 2],
}

impl Comparison {
    /// Aggregate JSON representation for native consumers.
    pub fn to_json(&self) -> Result<String, Error> {
        serde_json::to_string(self).map_err(|_| Error::InternalFailure)
    }
}

struct Part {
    value: Zeroizing<String>,
    key: Option<String>,
    replaceable: bool,
    start: usize,
    end: usize,
}

// Validate the complete grammar first. Walk original token offsets to avoid
// reordering, rounding numbers, or silently collapsing duplicate object keys.
fn json_parts(input: &str) -> Result<Vec<Part>, Error> {
    if !input.trim_start().starts_with(['{', '[']) {
        return Err(Error::InvalidEncoding);
    }
    serde_json::from_str::<serde::de::IgnoredAny>(input).map_err(|_| Error::InvalidEncoding)?;
    let mut stack: Vec<HashSet<String>> = vec![];
    let mut parts = Vec::new();
    let mut key = None;
    let mut pos = 0;
    let bytes = input.as_bytes();
    let mut nodes = 0;
    while pos < bytes.len() {
        let start = pos;
        let ch = bytes[pos];
        match ch {
            b'{' | b'[' => {
                nodes += 1;
                if stack.len() >= MAX_DEPTH || nodes > MAX_ITEMS {
                    return Err(Error::ResourceLimit);
                }
                stack.push(HashSet::new());
                key = None;
                pos += 1;
                continue;
            }
            b'}' | b']' => {
                stack.pop();
                pos += 1;
                continue;
            }
            b' ' | b'\n' | b'\r' | b'\t' | b':' | b',' => {
                pos += 1;
                continue;
            }
            _ => {}
        }
        if parts.len() >= MAX_ITEMS {
            return Err(Error::ResourceLimit);
        }
        let value = if ch == b'"' {
            let mut tokens =
                serde_json::Deserializer::from_str(&input[pos..]).into_iter::<String>();
            let value = tokens
                .next()
                .and_then(Result::ok)
                .ok_or(Error::InvalidEncoding)?;
            pos += tokens.byte_offset();
            value
        } else {
            while pos < bytes.len() && !b" \n\r\t,]}".contains(&bytes[pos]) {
                pos += 1;
            }
            input[start..pos].to_owned()
        };
        let is_key = input[pos..].trim_start().starts_with(':');
        let parent = key.take();
        if is_key {
            if !stack
                .last_mut()
                .ok_or(Error::InvalidEncoding)?
                .insert(value.clone())
            {
                return Err(Error::InvalidEncoding);
            }
            key = Some(value.clone());
        }
        parts.push(Part {
            value: Zeroizing::new(value),
            key: parent,
            replaceable: !is_key && ch == b'"',
            start,
            end: pos,
        });
    }
    Ok(parts)
}
