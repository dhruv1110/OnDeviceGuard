use crate::detectors::{IBAN_LENGTHS, ScanFailure};
use crate::escalation::{
    AdapterFailureReason, AdapterProfile, DEFAULT_MAX_PENDING_ESCALATIONS, EscalationCancelToken,
    EscalationRequest, EscalationVerdict, MAX_PENDING_ESCALATIONS_LIMIT, SemanticEscalationRule,
    SubmitAck, parse_verdict_json, unavailable_to_action, validate_verdict,
};
use crate::normalize::{OriginalSpans, TextView};
use crate::*;
use serde::Serialize;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak, mpsc};
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

pub(crate) fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
pub(crate) fn random_id() -> Result<String, Error> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|_| Error::InternalFailure)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

struct Allocation {
    bytes: usize,
    text: Zeroizing<String>,
    owner: Weak<Shared>,
}
impl Drop for Allocation {
    fn drop(&mut self) {
        if let Some(owner) = self.owner.upgrade() {
            let mut quota = lock(&owner.quota);
            quota.bytes = quota.bytes.saturating_sub(self.bytes);
            quota.snapshots = quota.snapshots.saturating_sub(1);
        }
    }
}

/// An immutable engine-owned copy of captured text, identified independently of content.
/// Releasing this reference does not revoke a job's already admitted input allocation.
pub struct TextSnapshot {
    id: String,
    owner_id: String,
    data: Mutex<Option<Arc<Allocation>>>,
}
impl TextSnapshot {
    /// Returns this snapshot's random, content-independent identifier.
    pub fn id(&self) -> &str {
        &self.id
    }
    /// Idempotently prevents future admission with this snapshot. Its original
    /// allocation is zeroized best effort when all admitted jobs also release it.
    pub fn release(&self) {
        lock(&self.data).take();
    }
}

#[derive(Default)]
pub(crate) struct Quota {
    pub(crate) bytes: usize,
    pub(crate) snapshots: usize,
}

struct Artifact {
    text: Zeroizing<String>,
    unread_spans: usize,
}

impl Artifact {
    // Both read paths hold the completion lock. Retries cannot inflate counts.
    fn copy(&mut self, owner: &Shared) -> String {
        let text = self.text.to_string();
        if self.unread_spans > 0 {
            let mut m = lock(&owner.impact);
            impact::add(&mut m.texts_redacted, 1);
            impact::add(&mut m.redactions_performed, self.unread_spans);
            self.unread_spans = 0;
        }
        text
    }
}

struct Completed {
    result: EvaluationResult<String>,
    artifact: Option<Artifact>,
}

#[derive(Default)]
struct Waiter(Mutex<Option<Waker>>);

fn register_waiter(
    waiters: &mut Vec<Weak<Waiter>>,
    waiter: &Arc<Waiter>,
    cx: &Context<'_>,
    limit: Option<usize>,
) -> Result<(), Error> {
    waiters.retain(|w| w.strong_count() > 0);
    let weak = Arc::downgrade(waiter);
    if !waiters.iter().any(|w| w.ptr_eq(&weak)) {
        if limit.is_some_and(|limit| waiters.len() >= limit) {
            return Err(Error::ResourceLimit);
        }
        waiters.push(weak);
    }
    *lock(&waiter.0) = Some(cx.waker().clone());
    Ok(())
}

fn wake_waiters(waiters: Vec<Weak<Waiter>>) {
    for waiter in waiters.into_iter().filter_map(|w| w.upgrade()) {
        let waker = lock(&waiter.0).take();
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

struct PendingEscalation {
    request_nonce: String,
    input_text: Option<Zeroizing<String>>,
    partial_result: EvaluationResult<String>,
    precomputed_artifact: Option<Artifact>,
    deadline: Instant,
    started: Instant,
    pulled: bool,
}

#[derive(Default)]
struct EscalationSlot {
    pending: Option<PendingEscalation>,
    waiters: Vec<Weak<Waiter>>,
}

#[derive(Default)]
struct Completion {
    impact: Option<Arc<Mutex<ImpactMetrics>>>,
    value: Option<Completed>,
    waiters: Vec<Weak<Waiter>>,
}

impl Completion {
    // The winner of the terminal race consumes the counter reference exactly
    // once, even if release later clears the result and cancellation repeats.
    fn publish(&mut self, mut completed: Completed) {
        if let Some(impact) = self.impact.take() {
            lock(&impact).record(&completed.result);
        } else if let Some(artifact) = &mut completed.artifact {
            artifact.unread_spans = 0;
        }
        self.value = Some(completed);
    }
}

struct JobData {
    id: String,
    snapshot_id: String,
    owner: Weak<Shared>,
    policy: Arc<ExecutionPlan>,
    text: Mutex<Option<Arc<Allocation>>>,
    created: Instant,
    canceled: Arc<AtomicBool>,
    released: AtomicBool,
    escalation: Mutex<EscalationSlot>,
    completion: Mutex<Completion>,
}

impl JobData {
    fn base_result(
        &self,
        status: Status,
        action: Action,
        reason: &str,
    ) -> EvaluationResult<String> {
        let mut coverage: Vec<Coverage<String>> = self
            .policy
            .rules
            .iter()
            .map(|r| Coverage {
                rule_id: r.rule.id.clone(),
                detector: r.rule.detector.clone(),
                required: r.rule.required,
                state: if status == Status::Canceled {
                    CoverageState::Canceled
                } else {
                    CoverageState::Failed
                },
                processed_utf8_bytes: 0,
                reason: Some(reason.into()),
            })
            .collect();
        if let Some(sem) = &self.policy.semantic_escalation {
            coverage.push(Coverage {
                rule_id: sem.id.clone(),
                detector: "semanticEscalation@v1".into(),
                required: sem.required,
                state: if status == Status::Canceled {
                    CoverageState::Canceled
                } else {
                    CoverageState::Failed
                },
                processed_utf8_bytes: 0,
                reason: Some(reason.into()),
            });
        }
        EvaluationResult {
            evaluation_id: self.id.clone(),
            snapshot_id: self.snapshot_id.clone(),
            policy_id: self.policy.id.clone(),
            policy_version: self.policy.version.clone(),
            status,
            action,
            findings: vec![],
            coverage,
            warnings: vec![reason.into()],
            elapsed_micros: 0,
            queue_wait_micros: 0,
            escalation_micros: 0,
        }
    }
    fn publish(&self, completed: Completed) -> bool {
        let (waiters, esc_waiters) = {
            let mut c = lock(&self.completion);
            if c.value.is_some() || self.released.load(Ordering::Acquire) {
                return false;
            }
            c.publish(completed);
            let w = std::mem::take(&mut c.waiters);
            drop(c);
            let mut esc = lock(&self.escalation);
            esc.pending = None;
            let ew = std::mem::take(&mut esc.waiters);
            (w, ew)
        };
        wake_waiters(waiters);
        wake_waiters(esc_waiters);
        true
    }
    fn cancel(&self) -> CancelAck {
        let (ack, waiters) = self.cancel_deferred();
        wake_waiters(waiters);
        ack
    }

    // Callers holding engine locks must defer waking until all guards are gone:
    // a valid executor's Waker can synchronously reenter public engine methods.
    fn cancel_deferred(&self) -> (CancelAck, Vec<Weak<Waiter>>) {
        let mut all_waiters = Vec::new();
        {
            let mut c = lock(&self.completion);
            if c.value.is_some() {
                return (CancelAck::AlreadyTerminal, Vec::new());
            }
            self.canceled.store(true, Ordering::Release);
            c.publish(Completed {
                result: self.base_result(Status::Canceled, Action::NeedsReview, "canceled"),
                artifact: None,
            });
            all_waiters.extend(std::mem::take(&mut c.waiters));
        }
        {
            let mut esc = lock(&self.escalation);
            esc.pending = None;
            all_waiters.extend(std::mem::take(&mut esc.waiters));
        }
        (CancelAck::Requested, all_waiters)
    }
    fn interrupted(&self, limits: &Limits) -> bool {
        self.canceled.load(Ordering::Acquire)
            || self.created.elapsed().as_millis() >= limits.deadline_ms as u128
    }

    fn resolve_escalation_with<F>(&self, apply: F) -> SubmitAck
    where
        F: FnOnce(&SemanticEscalationRule, &mut PendingEscalation),
    {
        let Some(sem) = self.policy.semantic_escalation.as_ref() else {
            return SubmitAck::AlreadyTerminal;
        };
        let waiters = {
            let mut esc = lock(&self.escalation);
            let mut c = lock(&self.completion);
            if c.value.is_some() || self.released.load(Ordering::Acquire) {
                esc.pending = None;
                return SubmitAck::AlreadyTerminal;
            }
            let Some(mut pending) = esc.pending.take() else {
                return SubmitAck::AlreadyTerminal;
            };
            pending.input_text = None;
            apply(sem, &mut pending);
            pending.partial_result.escalation_micros =
                pending.started.elapsed().as_micros().min(u64::MAX as u128) as u64;
            if pending.partial_result.status != Status::Complete {
                pending.partial_result.action =
                    pending.partial_result.action.combine(Action::NeedsReview);
            }
            let artifact = if pending.partial_result.status == Status::Complete
                && pending.partial_result.action == Action::Redact
            {
                pending.precomputed_artifact.take()
            } else {
                None
            };
            if let Some(owner) = self.owner.upgrade() {
                if pending.partial_result.status == Status::Incomplete {
                    owner.incomplete.fetch_add(1, Ordering::Relaxed);
                } else if pending.partial_result.status == Status::Canceled {
                    owner.canceled.fetch_add(1, Ordering::Relaxed);
                }
            }
            c.publish(Completed {
                result: pending.partial_result,
                artifact,
            });
            let mut w = std::mem::take(&mut c.waiters);
            w.extend(std::mem::take(&mut esc.waiters));
            w
        };
        wake_waiters(waiters);
        SubmitAck::Accepted
    }
}

/// An admitted evaluation with shared terminal metadata and an optional artifact.
/// Dropping a handle or completion future does not guarantee cancellation; call
/// [`Self::cancel`] explicitly. At most 64 unreleased jobs are admitted per engine.
pub struct EvaluationHandle {
    data: Arc<JobData>,
}
impl EvaluationHandle {
    /// Returns this evaluation's random, content-independent identifier.
    pub fn id(&self) -> &str {
        &self.data.id
    }
    /// Competes with result publication. Requested means the shared result is now
    /// canceled and cannot expose an artifact; worker interruption is cooperative.
    pub fn cancel(&self) -> CancelAck {
        if self.data.released.load(Ordering::Acquire) {
            CancelAck::AlreadyTerminal
        } else {
            self.data.cancel()
        }
    }
    /// Idempotently invalidates future result/artifact reads, cancels unfinished
    /// work, and drops retained metadata/artifacts. Caller-owned copies remain.
    pub fn release(&self) {
        self.data.released.store(true, Ordering::Release);
        self.data.cancel();
        lock(&self.data.completion).value.take();
        lock(&self.data.escalation).pending = None;
        lock(&self.data.text).take();
    }

    /// Awaits a Phase-2 semantic escalation request for this job.
    ///
    /// Enforces `adapter_profile` **on pull** before releasing `input_text`:
    /// if the policy requires `StrictLocal` and `adapter_profile` is `ManagedServices`,
    /// the semantic rule fails closed immediately (`adapterPolicyMismatch`) without
    /// releasing input text, returning `Ok(None)`.
    ///
    /// Returns `Ok(None)` when Phase 1 already completed terminally (no escalation needed).
    pub fn await_escalation(&self, adapter_profile: AdapterProfile) -> EscalationFuture {
        EscalationFuture {
            data: self.data.clone(),
            adapter_profile,
            waiter: Arc::new(Waiter::default()),
        }
    }

    /// Submits a structured semantic verdict for a pending Phase-2 escalation.
    ///
    /// Strictly validates IDs, nonce, category coverage, and finite scores in `[0.0, 1.0]`.
    /// Any validation violation fails closed (`invalidEscalationVerdict`) and triggers the
    /// rule's `on_unavailable` fallback without weakening mandatory Tier-0 findings.
    pub fn submit_escalation_verdict(
        &self,
        verdict: EscalationVerdict,
    ) -> Result<SubmitAck, Error> {
        if self.data.released.load(Ordering::Acquire) {
            return Err(Error::ReleasedReference);
        }
        let ack = self.data.resolve_escalation_with(|sem, pending| {
            match validate_verdict(
                &verdict,
                &self.data.id,
                &self.data.snapshot_id,
                &pending.request_nonce,
                sem,
            ) {
                Ok(flagged) => {
                    apply_semantic_success(
                        sem,
                        &mut pending.partial_result,
                        flagged,
                        "semanticEscalation",
                    );
                }
                Err(()) => {
                    apply_semantic_failure(
                        sem,
                        &mut pending.partial_result,
                        CoverageState::Failed,
                        "invalidEscalationVerdict",
                        unavailable_to_action(sem.on_unavailable),
                    );
                }
            }
        });
        Ok(ack)
    }

    /// Parses (max 8 KiB, `deny_unknown_fields`) and submits a JSON semantic verdict.
    /// Malformed or oversized JSON fails closed (`invalidEscalationVerdict`).
    pub fn submit_escalation_verdict_json(&self, json: &str) -> Result<SubmitAck, Error> {
        if self.data.released.load(Ordering::Acquire) {
            return Err(Error::ReleasedReference);
        }
        match parse_verdict_json(json) {
            Ok(verdict) => self.submit_escalation_verdict(verdict),
            Err(()) => Ok(self.data.resolve_escalation_with(|sem, pending| {
                apply_semantic_failure(
                    sem,
                    &mut pending.partial_result,
                    CoverageState::Failed,
                    "invalidEscalationVerdict",
                    unavailable_to_action(sem.on_unavailable),
                );
            })),
        }
    }

    /// Reports a content-free adapter failure for a pending Phase-2 escalation.
    pub fn fail_escalation(
        &self,
        request_nonce: &str,
        reason: AdapterFailureReason,
    ) -> Result<SubmitAck, Error> {
        if self.data.released.load(Ordering::Acquire) {
            return Err(Error::ReleasedReference);
        }
        let ack = self.data.resolve_escalation_with(|sem, pending| {
            if pending.request_nonce != request_nonce {
                apply_semantic_failure(
                    sem,
                    &mut pending.partial_result,
                    CoverageState::Failed,
                    "invalidEscalationVerdict",
                    unavailable_to_action(sem.on_unavailable),
                );
                return;
            }
            let action = if reason == AdapterFailureReason::AdapterSafetyRefusal {
                sem.safety_refusal_action()
            } else {
                unavailable_to_action(sem.on_unavailable)
            };
            apply_semantic_failure(
                sem,
                &mut pending.partial_result,
                reason.coverage_state(),
                reason.token(),
                action,
            );
        });
        Ok(ack)
    }
    /// Creates a future for shared terminal metadata. Repeated reads return the
    /// same result until release; at most 64 live pending waits are registered.
    /// Dropping a wait unregisters its waker without canceling the evaluation.
    pub fn completion(&self) -> ResultFuture {
        ResultFuture {
            data: self.data.clone(),
            waiter: Arc::new(Waiter::default()),
        }
    }
    /// Terminal metadata with versioned detector IDs for every rule.
    pub async fn report(&self) -> Result<EvaluationResult<String>, Error> {
        let wait = self.completion();
        std::future::poll_fn(|cx| wait.poll_report(cx)).await
    }

    fn encode_report_json(&self, report: &EvaluationResult<String>) -> Result<String, Error> {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Wire<'a> {
            schema_version: u32,
            packs: &'a [String],
            can_submit: bool,
            #[serde(flatten)]
            report: &'a EvaluationResult<String>,
        }
        serde_json::to_string(&Wire {
            schema_version: 2,
            packs: self.data.policy.pack_ids(),
            can_submit: report.can_submit(),
            report,
        })
        .map_err(|_| Error::InternalFailure)
    }

    /// Versioned local report for native consumers. Includes caller labels, never log it.
    pub async fn report_json(&self) -> Result<String, Error> {
        let report = self.report().await?;
        self.encode_report_json(&report)
    }

    /// Atomically awaits terminal completion and reads the transformed artifact
    /// strictly when `status == Status::Complete && action == Action::Redact`.
    ///
    /// Returns `ReleasedReference` after release or `Closed` once engine shutdown
    /// starts. For all non-`Complete/Redact` outcomes, `redacted_text` is `None`.
    pub async fn pack_redaction(&self) -> Result<PackRedaction, Error> {
        let _ = self.report().await?;
        let owner = self.data.owner.upgrade().ok_or(Error::Closed)?;
        let _admission = lock(&owner.admission);
        if !owner.open.load(Ordering::Acquire) {
            return Err(Error::Closed);
        }
        if self.data.released.load(Ordering::Acquire) {
            return Err(Error::ReleasedReference);
        }
        let mut c = lock(&self.data.completion);
        let value = c.value.as_mut().ok_or(Error::ReleasedReference)?;
        let redacted_text =
            if value.result.status == Status::Complete && value.result.action == Action::Redact {
                Some(
                    value
                        .artifact
                        .as_mut()
                        .ok_or(Error::ArtifactUnavailable)?
                        .copy(&owner),
                )
            } else {
                None
            };
        Ok(PackRedaction {
            report: value.result.clone(),
            redacted_text,
        })
    }

    /// Atomic v2 local report JSON and optional redacted text for native adapters.
    /// Includes caller labels; never log either returned string.
    pub async fn pack_redaction_json(&self) -> Result<(String, Option<String>), Error> {
        let outcome = self.pack_redaction().await?;
        let json = self.encode_report_json(&outcome.report)?;
        Ok((json, outcome.redacted_text))
    }

    /// Copies the transformed artifact only for complete/redact results.
    ///
    /// Returns ArtifactUnavailable before completion or for any other decision,
    /// ReleasedReference after release, or Closed once engine shutdown starts.
    /// The returned String belongs to the caller and is outside SDK zeroization.
    pub fn read_redacted_text(&self) -> Result<String, Error> {
        let owner = self.data.owner.upgrade().ok_or(Error::Closed)?;
        let _admission = lock(&owner.admission);
        if !owner.open.load(Ordering::Acquire) {
            return Err(Error::Closed);
        }
        if self.data.released.load(Ordering::Acquire) {
            return Err(Error::ReleasedReference);
        }
        let mut c = lock(&self.data.completion);
        let value = c.value.as_mut().ok_or(Error::ArtifactUnavailable)?;
        if value.result.status != Status::Complete || value.result.action != Action::Redact {
            return Err(Error::ArtifactUnavailable);
        }
        value
            .artifact
            .as_mut()
            .map(|s| s.copy(&owner))
            .ok_or(Error::ArtifactUnavailable)
    }
}

/// A caller-owned wait for terminal evaluation metadata. Dropping it releases its
/// waker; it does not cancel work. Resolves to ReleasedReference after handle release.
#[must_use = "poll or await completion; dropping a wait does not cancel work"]
pub struct ResultFuture {
    data: Arc<JobData>,
    waiter: Arc<Waiter>,
}
impl Future for ResultFuture {
    type Output = Result<EvaluationResult, Error>;
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        if !self.data.policy.legacy {
            return Poll::Ready(Err(Error::UnsupportedCapability));
        }
        self.poll_report(cx)
            .map(|r| r.and_then(EvaluationResult::legacy))
    }
}
impl ResultFuture {
    fn poll_report(&self, cx: &mut Context<'_>) -> Poll<Result<EvaluationResult<String>, Error>> {
        if self.data.released.load(Ordering::Acquire) {
            return Poll::Ready(Err(Error::ReleasedReference));
        }
        let mut c = lock(&self.data.completion);
        if self.data.released.load(Ordering::Acquire) {
            return Poll::Ready(Err(Error::ReleasedReference));
        }
        if let Some(value) = &c.value {
            return Poll::Ready(Ok(value.result.clone()));
        }
        if let Err(error) = register_waiter(&mut c.waiters, &self.waiter, cx, Some(64)) {
            return Poll::Ready(Err(error));
        }
        Poll::Pending
    }
}

/// A caller-owned wait for a Phase-2 semantic escalation request.
#[must_use = "poll or await escalation; dropping a wait does not cancel work"]
pub struct EscalationFuture {
    data: Arc<JobData>,
    adapter_profile: AdapterProfile,
    waiter: Arc<Waiter>,
}

impl Future for EscalationFuture {
    type Output = Result<Option<EscalationRequest>, Error>;
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        if self.data.released.load(Ordering::Acquire) {
            return Poll::Ready(Err(Error::ReleasedReference));
        }
        let mut policy_mismatch = false;
        let ready = {
            let mut esc = lock(&self.data.escalation);
            let c = lock(&self.data.completion);
            if self.data.released.load(Ordering::Acquire) {
                return Poll::Ready(Err(Error::ReleasedReference));
            }
            if c.value.is_some() {
                return Poll::Ready(Ok(None));
            }
            if let Some(pending) = esc.pending.as_mut() {
                if pending.pulled {
                    return Poll::Ready(Ok(None));
                }
                pending.pulled = true;
                let sem = self
                    .data
                    .policy
                    .semantic_escalation
                    .as_ref()
                    .expect("pending escalation requires semantic rule");
                // Pull-time privacy gate: reject BEFORE releasing input_text.
                if sem.privacy_profile == AdapterProfile::StrictLocal
                    && self.adapter_profile != AdapterProfile::StrictLocal
                {
                    pending.input_text = None;
                    policy_mismatch = true;
                    None
                } else {
                    let text = pending
                        .input_text
                        .take()
                        .map(|z| z.to_string())
                        .unwrap_or_default();
                    let remaining = pending
                        .deadline
                        .saturating_duration_since(Instant::now())
                        .as_millis()
                        .min(u32::MAX as u128) as u32;
                    Some(EscalationRequest {
                        schema_version: 1,
                        evaluation_id: self.data.id.clone(),
                        snapshot_id: self.data.snapshot_id.clone(),
                        request_nonce: pending.request_nonce.clone(),
                        rule_id: sem.id.clone(),
                        input_text: text,
                        requested_categories: sem.categories.clone(),
                        deadline_remaining_ms: remaining,
                        required_privacy_profile: sem.privacy_profile,
                        cancel_token: EscalationCancelToken {
                            canceled: self.data.canceled.clone(),
                        },
                    })
                }
            } else {
                drop(c);
                if let Err(err) = register_waiter(&mut esc.waiters, &self.waiter, cx, Some(64)) {
                    return Poll::Ready(Err(err));
                }
                return Poll::Pending;
            }
        };
        if policy_mismatch {
            let _ = self.data.resolve_escalation_with(|sem, pending| {
                apply_semantic_failure(
                    sem,
                    &mut pending.partial_result,
                    CoverageState::Failed,
                    AdapterFailureReason::AdapterPolicyMismatch.token(),
                    unavailable_to_action(sem.on_unavailable),
                );
            });
            return Poll::Ready(Ok(None));
        }
        Poll::Ready(Ok(ready))
    }
}

pub(crate) struct Shared {
    id: String,
    pub(crate) limits: Limits,
    pub(crate) open: AtomicBool,
    closed: AtomicBool,
    pub(crate) admission: Mutex<()>,
    pub(crate) quota: Mutex<Quota>,
    sender: Mutex<Option<mpsc::SyncSender<Arc<JobData>>>>,
    snapshots: Mutex<Vec<Weak<TextSnapshot>>>,
    jobs: Mutex<Vec<Weak<JobData>>>,
    pending_escalations: Mutex<Vec<Weak<JobData>>>,
    max_pending_escalations: AtomicUsize,
    pub(crate) workflows: Mutex<Vec<Weak<crate::Workflow>>>,
    pub(crate) streams: Mutex<Vec<Weak<crate::stream::StreamSession>>>,
    pub(crate) active_stream_ops: Mutex<usize>,
    pub(crate) stream_idle: std::sync::Condvar,
    close_waiters: Mutex<Vec<Weak<Waiter>>>,
    pub(crate) impact: Arc<Mutex<ImpactMetrics>>,
    completed: AtomicU64,
    total_micros: AtomicU64,
    total_queue_wait_micros: AtomicU64,
    incomplete: AtomicU64,
    canceled: AtomicU64,
    rejected_busy: AtomicU64,
    queued: AtomicU64,
}

impl Drop for Shared {
    fn drop(&mut self) {
        let jobs: Vec<_> = lock(&self.jobs).iter().filter_map(Weak::upgrade).collect();
        for job in jobs {
            job.cancel();
        }
        let streams: Vec<_> = lock(&self.streams)
            .iter()
            .filter_map(Weak::upgrade)
            .collect();
        for stream in streams {
            let _ = stream.cancel_internal();
        }
        lock(&self.sender).take();
    }
}

/// A bounded, single-worker local engine. Captures belong to this engine, while
/// validated policies can be shared. Explicitly close and await worker exit when
/// lifecycle completion matters; Drop starts shutdown without waiting for exit.
pub struct GuardEngine {
    pub(crate) shared: Arc<Shared>,
}
/// A wait for worker exit after shutdown has already begun. Dropping this future
/// stops waiting without reopening the engine or undoing shutdown.
#[must_use = "await worker exit, or explicitly drop this future to stop waiting"]
pub struct CloseFuture {
    shared: Arc<Shared>,
    waiter: Arc<Waiter>,
}
impl Future for CloseFuture {
    type Output = ();
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        let mut waiters = lock(&self.shared.close_waiters);
        if self.shared.closed.load(Ordering::Acquire) {
            return Poll::Ready(());
        }
        // Shutdown futures are caller-owned; dropped futures release their waker
        // immediately. Re-polling replaces the same registration.
        let _ = register_waiter(&mut waiters, &self.waiter, cx, None);
        Poll::Pending
    }
}

/// Aggregate diagnostics without input, input hashes, snapshot IDs, policy labels,
/// patterns, or matched values. Counters are sampled and need not form one atomic snapshot.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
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
    /// Admission attempts rejected with `Error::Busy` due to a full queue.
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

impl GuardEngine {
    /// Validates limits and starts one worker with a bounded nonblocking queue.
    /// Returns InvalidConfiguration for unsupported limits or InternalFailure
    /// if random-ID generation or worker startup fails.
    /// Debug builds print the fixed developer notice once per process.
    pub fn new(limits: Limits) -> Result<Self, Error> {
        Self::new_with_options(limits, EngineOptions::default())
    }

    /// Validates limits and starts one worker with explicit startup options.
    /// Debug builds print the fixed developer notice once per process only when
    /// `options.show_developer_notice` is `true`. Release builds are always silent.
    pub fn new_with_options(limits: Limits, options: EngineOptions) -> Result<Self, Error> {
        Self::new_detailed(limits, options).map_err(Into::into)
    }

    /// Starts an engine and returns a fixed content-free reason token on validation failure.
    pub fn new_detailed(limits: Limits, options: EngineOptions) -> Result<Self, DetailedError> {
        let engine = Self::new_without_developer_notice_detailed(limits)?;
        #[cfg(debug_assertions)]
        if options.show_developer_notice {
            crate::developer_notice::print_once();
        }
        #[cfg(not(debug_assertions))]
        let _ = options;
        Ok(engine)
    }

    /// Creates an engine for adapters that handle the developer notice themselves.
    ///
    /// Prebuilt native binaries cannot infer the consuming application's build
    /// mode. Adapters use this constructor and call [`crate::take_developer_notice`]
    /// only after checking their host's debug mode.
    #[doc(hidden)]
    pub fn new_without_developer_notice(limits: Limits) -> Result<Self, Error> {
        Self::new_without_developer_notice_detailed(limits).map_err(Into::into)
    }

    /// Detailed variant of [`Self::new_without_developer_notice`] for native bindings.
    #[doc(hidden)]
    pub fn new_without_developer_notice_detailed(limits: Limits) -> Result<Self, DetailedError> {
        limits.validate_detailed()?;
        let (tx, rx) = mpsc::sync_channel(limits.max_queued_jobs as usize);
        let shared = Arc::new(Shared {
            id: random_id()?,
            limits,
            open: AtomicBool::new(true),
            closed: AtomicBool::new(false),
            admission: Mutex::new(()),
            quota: Mutex::new(Quota::default()),
            sender: Mutex::new(Some(tx)),
            snapshots: Mutex::new(vec![]),
            jobs: Mutex::new(vec![]),
            pending_escalations: Mutex::new(vec![]),
            max_pending_escalations: AtomicUsize::new(DEFAULT_MAX_PENDING_ESCALATIONS as usize),
            workflows: Mutex::new(vec![]),
            streams: Mutex::new(vec![]),
            active_stream_ops: Mutex::new(0),
            stream_idle: std::sync::Condvar::new(),
            close_waiters: Mutex::new(vec![]),
            impact: Arc::default(),
            completed: AtomicU64::new(0),
            total_micros: AtomicU64::new(0),
            total_queue_wait_micros: AtomicU64::new(0),
            incomplete: AtomicU64::new(0),
            canceled: AtomicU64::new(0),
            rejected_busy: AtomicU64::new(0),
            queued: AtomicU64::new(0),
        });
        let weak = Arc::downgrade(&shared);
        std::thread::Builder::new()
            .name("ondevice-guard".into())
            .spawn(move || {
                loop {
                    sweep_expired_escalations(&weak);
                    let wait_for = next_escalation_wait(&weak);
                    let recv = match wait_for {
                        Some(dur) => rx.recv_timeout(dur),
                        None => rx.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected),
                    };
                    let job = match recv {
                        Ok(job) => job,
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            sweep_expired_escalations(&weak);
                            continue;
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    };
                    if let Some(owner) = weak.upgrade() {
                        let _ =
                            owner
                                .queued
                                .try_update(Ordering::Relaxed, Ordering::Relaxed, |v| {
                                    Some(v.saturating_sub(1))
                                });
                        // This counter tracks dequeues. A completion or escalation
                        // waiter can synchronously read diagnostics when woken.
                        owner.completed.fetch_add(1, Ordering::Relaxed);
                        if !job.canceled.load(Ordering::Acquire)
                            && !job.released.load(Ordering::Acquire)
                        {
                            let queue_wait_micros =
                                job.created.elapsed().as_micros().min(u64::MAX as u128) as u64;
                            owner
                                .total_queue_wait_micros
                                .fetch_add(queue_wait_micros, Ordering::Relaxed);
                            let result =
                                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                    evaluate_phase1(&job, &owner, queue_wait_micros)
                                }));
                            match result {
                                Ok(Phase1Outcome::Completed(completed)) => {
                                    let completed = *completed;
                                    owner.total_micros.fetch_add(
                                        completed.result.elapsed_micros,
                                        Ordering::Relaxed,
                                    );
                                    if completed.result.status == Status::Incomplete {
                                        owner.incomplete.fetch_add(1, Ordering::Relaxed);
                                    } else if completed.result.status == Status::Canceled {
                                        owner.canceled.fetch_add(1, Ordering::Relaxed);
                                    }
                                    job.publish(completed);
                                }
                                Ok(Phase1Outcome::AwaitingEscalation(elapsed_micros)) => {
                                    owner
                                        .total_micros
                                        .fetch_add(elapsed_micros, Ordering::Relaxed);
                                }
                                Ok(Phase1Outcome::Canceled) => {
                                    owner.canceled.fetch_add(1, Ordering::Relaxed);
                                }
                                Err(_) => {
                                    job.publish(Completed {
                                        result: job.base_result(
                                            Status::Failed,
                                            Action::NeedsReview,
                                            "internalFailure",
                                        ),
                                        artifact: None,
                                    });
                                }
                            }
                        } else if job.canceled.load(Ordering::Acquire) {
                            owner.canceled.fetch_add(1, Ordering::Relaxed);
                        }
                        lock(&job.text).take();
                    } else {
                        job.cancel();
                    }
                }
                if let Some(owner) = weak.upgrade() {
                    owner.queued.store(0, Ordering::Relaxed);
                    let mut active = lock(&owner.active_stream_ops);
                    while *active > 0 {
                        active = owner
                            .stream_idle
                            .wait(active)
                            .unwrap_or_else(|e| e.into_inner());
                    }
                    drop(active);
                    let waiters = {
                        let mut w = lock(&owner.close_waiters);
                        owner.closed.store(true, Ordering::Release);
                        std::mem::take(&mut *w)
                    };
                    wake_waiters(waiters);
                }
            })
            .map_err(|_| Error::InternalFailure)?;
        Ok(Self { shared })
    }

    /// Returns supported candidate checks and the explicit IBAN country subset.
    /// Capabilities remain readable after close and do not certify detection accuracy.
    pub fn capabilities(&self) -> Capabilities {
        Capabilities {
            schema_version: 1,
            core_version: env!("CARGO_PKG_VERSION").into(),
            profile: "strictLocal".into(),
            detectors: packs::LEGACY.to_vec(),
            iban_countries: IBAN_LENGTHS.iter().map(|(c, _)| c.to_string()).collect(),
            models: true,
            ocr: false,
            images: false,
            streaming: true,
        }
    }

    /// Configures maximum concurrent in-flight semantic escalations (1..=8; default 2).
    pub fn set_max_pending_escalations(&self, max: u32) -> Result<(), Error> {
        if max == 0 || max > MAX_PENDING_ESCALATIONS_LIMIT {
            return Err(Error::InvalidConfiguration);
        }
        self.shared
            .max_pending_escalations
            .store(max as usize, Ordering::Release);
        Ok(())
    }

    /// Returns the configured capture UTF-8 byte budget, including after close.
    pub fn max_input_bytes(&self) -> u32 {
        self.shared.limits.max_input_bytes
    }

    /// Checks engine admission, then validates and compiles a shareable policy.
    /// See [`ValidatedPolicy::new`] for policy bounds and errors. Returns Closed
    /// if shutdown was observed before validation; validation does not admit work.
    pub fn validate_policy(&self, policy: Policy) -> Result<Arc<ValidatedPolicy>, Error> {
        self.validate_policy_detailed(policy).map_err(Into::into)
    }

    /// Detailed variant of [`Self::validate_policy`] returning a fixed content-free reason token on failure.
    pub fn validate_policy_detailed(
        &self,
        policy: Policy,
    ) -> Result<Arc<ValidatedPolicy>, DetailedError> {
        if !self.shared.open.load(Ordering::Acquire) {
            return Err(Error::Closed.into());
        }
        Ok(Arc::new(ValidatedPolicy::new_detailed(policy)?))
    }

    /// Copies valid UTF-8 into an immutable, engine-owned snapshot.
    /// Returns Closed after shutdown, InputTooLarge above the input byte budget,
    /// ResourceLimit for retained allocation/byte quotas, or InternalFailure for ID generation.
    pub fn capture_text(&self, text: &str) -> Result<Arc<TextSnapshot>, Error> {
        let _admission = lock(&self.shared.admission);
        if !self.shared.open.load(Ordering::Acquire) {
            return Err(Error::Closed);
        }
        if text.len() > self.shared.limits.max_input_bytes as usize {
            return Err(Error::InputTooLarge);
        }
        let id = random_id()?;
        {
            let mut quota = lock(&self.shared.quota);
            if quota.snapshots >= self.shared.limits.max_snapshots as usize
                || quota.bytes + text.len() > self.shared.limits.max_retained_bytes as usize
            {
                return Err(Error::ResourceLimit);
            }
            quota.snapshots += 1;
            quota.bytes += text.len();
        }
        let snapshot = Arc::new(TextSnapshot {
            id,
            owner_id: self.shared.id.clone(),
            data: Mutex::new(Some(Arc::new(Allocation {
                bytes: text.len(),
                text: Zeroizing::new(text.to_owned()),
                owner: Arc::downgrade(&self.shared),
            }))),
        });
        let mut registry = lock(&self.shared.snapshots);
        registry.retain(|s| s.strong_count() > 0);
        registry.push(Arc::downgrade(&snapshot));
        Ok(snapshot)
    }

    /// Checks the byte budget and UTF-8 encoding, then captures a copy.
    /// Invalid byte sequences return InvalidEncoding. Oversize/encoding checks
    /// precede engine admission, so those errors can also occur after close.
    pub fn capture_utf8(&self, input: &[u8]) -> Result<Arc<TextSnapshot>, Error> {
        if input.len() > self.shared.limits.max_input_bytes as usize {
            return Err(Error::InputTooLarge);
        }
        self.capture_text(std::str::from_utf8(input).map_err(|_| Error::InvalidEncoding)?)
    }

    /// Converts UTF-16 and captures a UTF-8 copy within the input byte budget.
    /// Rejects more code units than max_input_bytes before conversion; converted
    /// UTF-8 must also fit. Unpaired surrogates return InvalidEncoding. Preflight
    /// errors precede the Closed check performed by capture_text.
    pub fn capture_utf16(&self, input: &[u16]) -> Result<Arc<TextSnapshot>, Error> {
        if input.len() > self.shared.limits.max_input_bytes as usize {
            return Err(Error::InputTooLarge);
        }
        let text = Zeroizing::new(String::from_utf16(input).map_err(|_| Error::InvalidEncoding)?);
        self.capture_text(&text)
    }

    /// Admits evaluation without waiting for completion. A snapshot must belong
    /// to this engine and be unreleased; policies may be shared across engines.
    ///
    /// Returns Busy for a full queue, ResourceLimit above 64 unreleased jobs,
    /// InvalidReference for another engine's snapshot, ReleasedReference for a
    /// released snapshot, or Closed after shutdown. Deadline includes queue wait.
    pub fn start_text(
        &self,
        snapshot: &Arc<TextSnapshot>,
        policy: Arc<ValidatedPolicy>,
    ) -> Result<Arc<EvaluationHandle>, Error> {
        self.start_plan(snapshot, policy.execution_plan())
    }

    /// Validate and compile a pinned pack policy for reuse across many fields.
    pub fn compile_plan(&self, document: &str) -> Result<Arc<ExecutionPlan>, Error> {
        self.compile_plan_detailed(document).map_err(Into::into)
    }

    /// Detailed variant of [`Self::compile_plan`] returning a fixed content-free reason token on failure.
    pub fn compile_plan_detailed(
        &self,
        document: &str,
    ) -> Result<Arc<ExecutionPlan>, DetailedError> {
        if !self.shared.open.load(Ordering::Acquire) {
            return Err(Error::Closed.into());
        }
        Ok(Arc::new(ExecutionPlan::from_json_detailed(document)?))
    }

    /// Admit a compiled plan, retaining its immutable input until work finishes.
    /// Await [EvaluationHandle::report] for versioned detector IDs.
    pub fn start_plan(
        &self,
        snapshot: &Arc<TextSnapshot>,
        policy: Arc<ExecutionPlan>,
    ) -> Result<Arc<EvaluationHandle>, Error> {
        self.admit_plan(snapshot, policy, true)
    }

    /// Run a preview with the same policy and quotas, excluded from impact counts.
    pub fn start_preview(
        &self,
        snapshot: &Arc<TextSnapshot>,
        policy: Arc<ExecutionPlan>,
    ) -> Result<Arc<EvaluationHandle>, Error> {
        self.admit_plan(snapshot, policy, false)
    }

    fn admit_plan(
        &self,
        snapshot: &Arc<TextSnapshot>,
        policy: Arc<ExecutionPlan>,
        count: bool,
    ) -> Result<Arc<EvaluationHandle>, Error> {
        let _admission = lock(&self.shared.admission);
        if !self.shared.open.load(Ordering::Acquire) {
            return Err(Error::Closed);
        }
        if snapshot.owner_id != self.shared.id {
            return Err(Error::InvalidReference);
        }
        {
            let mut jobs = lock(&self.shared.jobs);
            jobs.retain(|j| {
                j.upgrade()
                    .is_some_and(|j| !j.released.load(Ordering::Acquire))
            });
            if jobs.len() >= 64 {
                return Err(Error::ResourceLimit);
            }
            if policy.has_semantic_escalation() {
                let in_flight_escalations = jobs
                    .iter()
                    .filter_map(Weak::upgrade)
                    .filter(|j| {
                        j.policy.has_semantic_escalation()
                            && lock(&j.completion).value.is_none()
                            && !j.canceled.load(Ordering::Acquire)
                            && !j.released.load(Ordering::Acquire)
                    })
                    .count();
                if in_flight_escalations
                    >= self.shared.max_pending_escalations.load(Ordering::Acquire)
                {
                    self.shared.rejected_busy.fetch_add(1, Ordering::Relaxed);
                    return Err(Error::Busy);
                }
            }
        }
        let text = lock(&snapshot.data)
            .clone()
            .ok_or(Error::ReleasedReference)?;
        let data = Arc::new(JobData {
            id: random_id()?,
            snapshot_id: snapshot.id.clone(),
            owner: Arc::downgrade(&self.shared),
            policy,
            text: Mutex::new(Some(text)),
            created: Instant::now(),
            canceled: Arc::new(AtomicBool::new(false)),
            released: AtomicBool::new(false),
            escalation: Mutex::new(EscalationSlot::default()),
            completion: Mutex::new(Completion {
                impact: count.then(|| self.shared.impact.clone()),
                ..Completion::default()
            }),
        });
        let sender = lock(&self.shared.sender);
        let sender = sender.as_ref().ok_or(Error::Closed)?;
        // Reserve the count before publishing the job. The worker may receive
        // and finish it before try_send returns. Admission excludes close here.
        self.shared.queued.fetch_add(1, Ordering::Relaxed);
        if let Err(error) = sender.try_send(data.clone()) {
            self.shared.queued.fetch_sub(1, Ordering::Relaxed);
            return Err(match error {
                mpsc::TrySendError::Full(_) => {
                    self.shared.rejected_busy.fetch_add(1, Ordering::Relaxed);
                    Error::Busy
                }
                mpsc::TrySendError::Disconnected(_) => Error::Closed,
            });
        }
        let mut jobs = lock(&self.shared.jobs);
        jobs.retain(|j| j.strong_count() > 0);
        jobs.push(Arc::downgrade(&data));
        Ok(Arc::new(EvaluationHandle { data }))
    }

    /// Immediately and idempotently closes admission, cancels unfinished jobs,
    /// releases retained snapshots, and revokes artifact reads. Await the returned
    /// future to confirm worker exit. Existing completed metadata remains readable
    /// until handle release. Caller-owned copies remain outside SDK control;
    /// SDK zeroization is best effort.
    pub fn close(&self) -> CloseFuture {
        let mut notifications = Vec::new();
        {
            let _admission = lock(&self.shared.admission);
            if self.shared.open.swap(false, Ordering::AcqRel) {
                for scope in lock(&self.shared.workflows)
                    .iter()
                    .filter_map(Weak::upgrade)
                {
                    scope.revoke();
                }
                let jobs: Vec<_> = lock(&self.shared.jobs)
                    .iter()
                    .filter_map(Weak::upgrade)
                    .collect();
                for job in jobs {
                    let (_, waiters) = job.cancel_deferred();
                    notifications.extend(waiters);
                    lock(&job.text).take();
                    if let Some(value) = &mut lock(&job.completion).value {
                        value.artifact.take();
                    }
                }
                for snapshot in lock(&self.shared.snapshots)
                    .iter()
                    .filter_map(Weak::upgrade)
                {
                    snapshot.release();
                }
                let streams: Vec<_> = lock(&self.shared.streams)
                    .iter()
                    .filter_map(Weak::upgrade)
                    .collect();
                for stream in streams {
                    let _ = stream.cancel_internal();
                }
                lock(&self.shared.sender).take();
                self.shared.queued.store(0, Ordering::Relaxed);
            }
        }
        wake_waiters(notifications);
        CloseFuture {
            shared: self.shared.clone(),
            waiter: Arc::new(Waiter::default()),
        }
    }

    /// Copy the coherent engine-lifetime counters, also available after close.
    pub fn impact_metrics(&self) -> ImpactMetrics {
        *lock(&self.shared.impact)
    }

    /// Return a versioned JSON snapshot in memory. Never writes or transmits it.
    pub fn export_impact_metrics_json(&self) -> Result<String, Error> {
        serde_json::to_string(
            &serde_json::json!({"schemaVersion": 1, "metrics": self.impact_metrics()}),
        )
        .map_err(|_| Error::InternalFailure)
    }

    /// Samples aggregate content-free counters; remains available after close.
    /// Evaluation results and policy specifications have caller-controlled labels
    /// and should not be treated as equivalent diagnostics.
    pub fn diagnostics(&self) -> Diagnostics {
        // Dropping the final job reference can return its allocation to
        // quota. Never hold the quota lock while upgrading weak job handles.
        let unreleased_jobs = {
            let jobs = lock(&self.shared.jobs);
            jobs.iter()
                .filter(|j| {
                    j.upgrade()
                        .is_some_and(|j| !j.released.load(Ordering::Acquire))
                })
                .count() as u64
        };
        let quota = lock(&self.shared.quota);
        Diagnostics {
            schema_version: 2,
            core_version: env!("CARGO_PKG_VERSION").into(),
            profile: "strictLocal".into(),
            completed_evaluations: self.shared.completed.load(Ordering::Relaxed),
            total_execution_micros: self.shared.total_micros.load(Ordering::Relaxed),
            total_queue_wait_micros: self.shared.total_queue_wait_micros.load(Ordering::Relaxed),
            incomplete_evaluations: self.shared.incomplete.load(Ordering::Relaxed),
            canceled_evaluations: self.shared.canceled.load(Ordering::Relaxed),
            rejected_busy: self.shared.rejected_busy.load(Ordering::Relaxed),
            queued_jobs: self.shared.queued.load(Ordering::Relaxed),
            unreleased_jobs,
            retained_input_bytes: quota.bytes as u64,
            retained_snapshots: quota.snapshots as u64,
            closing: !self.shared.open.load(Ordering::Acquire),
        }
    }

    /// Exports an allowlisted, strictly content-free JSON diagnostics bundle (PRD FR-6).
    /// Contains only fixed schema/core identifiers, capabilities, and aggregate counters—
    /// never user text, content hashes, policy/rule labels, paths, URLs, or exception text.
    pub fn export_diagnostics_bundle_json(&self) -> Result<String, Error> {
        let diag = self.diagnostics();
        let caps = self.capabilities();
        let bundle = serde_json::json!({
            "schemaVersion": 1,
            "coreVersion": diag.core_version,
            "profile": diag.profile,
            "capabilities": {
                "schemaVersion": caps.schema_version,
                "models": caps.models,
                "ocr": caps.ocr,
                "images": caps.images,
                "streaming": caps.streaming,
            },
            "diagnostics": {
                "schemaVersion": diag.schema_version,
                "completedEvaluations": diag.completed_evaluations,
                "totalExecutionMicros": diag.total_execution_micros,
                "totalQueueWaitMicros": diag.total_queue_wait_micros,
                "incompleteEvaluations": diag.incomplete_evaluations,
                "canceledEvaluations": diag.canceled_evaluations,
                "rejectedBusy": diag.rejected_busy,
                "queuedJobs": diag.queued_jobs,
                "unreleasedJobs": diag.unreleased_jobs,
                "retainedInputBytes": diag.retained_input_bytes,
                "retainedSnapshots": diag.retained_snapshots,
                "closing": diag.closing,
            }
        });
        serde_json::to_string(&bundle).map_err(|_| Error::InternalFailure)
    }
}

impl Drop for GuardEngine {
    fn drop(&mut self) {
        drop(self.close());
    }
}

enum Phase1Outcome {
    Completed(Box<Completed>),
    AwaitingEscalation(u64),
    Canceled,
}

fn apply_semantic_success(
    sem: &SemanticEscalationRule,
    result: &mut EvaluationResult<String>,
    flagged: Vec<SemanticCategory>,
    evidence: &str,
) {
    let processed = result
        .coverage
        .first()
        .map(|c| c.processed_utf8_bytes)
        .unwrap_or(0);
    if !flagged.is_empty() {
        for cat in flagged {
            let action = sem
                .category_policies
                .iter()
                .find(|p| p.category == cat)
                .map_or(sem.on_match, |p| p.on_match);
            result.action = result.action.combine(action);
            result.findings.push(Finding {
                start_utf8: 0,
                end_utf8: 0,
                start_utf16: 0,
                end_utf16: 0,
                detector: "semanticEscalation@v1".into(),
                rule_id: sem.id.clone(),
                category: cat.id().into(),
                evidence: evidence.into(),
            });
        }
    }
    result.coverage.push(Coverage {
        rule_id: sem.id.clone(),
        detector: "semanticEscalation@v1".into(),
        required: sem.required,
        state: CoverageState::Completed,
        processed_utf8_bytes: processed,
        reason: None,
    });
}

fn apply_semantic_failure(
    sem: &SemanticEscalationRule,
    result: &mut EvaluationResult<String>,
    state: CoverageState,
    reason: &str,
    action: Action,
) {
    result.coverage.push(Coverage {
        rule_id: sem.id.clone(),
        detector: "semanticEscalation@v1".into(),
        required: sem.required,
        state,
        processed_utf8_bytes: 0,
        reason: Some(reason.into()),
    });
    result.warnings.push(reason.into());
    if sem.required {
        result.status = Status::Incomplete;
    }
    result.action = result.action.combine(action);
}

fn sweep_expired_escalations(weak: &Weak<Shared>) {
    let Some(owner) = weak.upgrade() else {
        return;
    };
    let now = Instant::now();
    let expired: Vec<Arc<JobData>> = {
        let mut list = lock(&owner.pending_escalations);
        list.retain(|w| {
            w.upgrade()
                .is_some_and(|j| lock(&j.escalation).pending.is_some())
        });
        list.iter()
            .filter_map(Weak::upgrade)
            .filter(|j| {
                lock(&j.escalation)
                    .pending
                    .as_ref()
                    .is_some_and(|p| p.deadline <= now)
            })
            .collect()
    };
    for job in expired {
        job.canceled.store(true, Ordering::Release);
        let _ = job.resolve_escalation_with(|sem, pending| {
            apply_semantic_failure(
                sem,
                &mut pending.partial_result,
                CoverageState::LimitExceeded,
                "escalationTimeout",
                unavailable_to_action(sem.on_unavailable),
            );
        });
    }
}

fn next_escalation_wait(weak: &Weak<Shared>) -> Option<Duration> {
    let owner = weak.upgrade()?;
    let now = Instant::now();
    let mut list = lock(&owner.pending_escalations);
    let mut earliest: Option<Instant> = None;
    list.retain(|w| {
        if let Some(job) = w.upgrade()
            && let Some(pending) = lock(&job.escalation).pending.as_ref()
        {
            earliest = Some(match earliest {
                Some(cur) => cur.min(pending.deadline),
                None => pending.deadline,
            });
            return true;
        }
        false
    });
    earliest.map(|d| d.saturating_duration_since(now))
}

fn evaluate_phase1(
    job: &Arc<JobData>,
    owner: &Arc<Shared>,
    queue_wait_micros: u64,
) -> Phase1Outcome {
    let Some(mut completed) = evaluate(job, &owner.limits, queue_wait_micros) else {
        return Phase1Outcome::Canceled;
    };
    let Some(sem) = job.policy.semantic_escalation.as_ref() else {
        return Phase1Outcome::Completed(Box::new(completed));
    };

    // Case A: Tier 0 already short-circuited via Block -> skip escalation.
    if completed.result.action == Action::Block {
        completed.result.coverage.push(Coverage {
            rule_id: sem.id.clone(),
            detector: "semanticEscalation@v1".into(),
            required: sem.required,
            state: CoverageState::Skipped,
            processed_utf8_bytes: 0,
            reason: Some(ScanFailure::ShortCircuit.token().into()),
        });
        completed
            .result
            .warnings
            .push(ScanFailure::ShortCircuit.token().into());
        if sem.required {
            completed.result.status = Status::Incomplete;
        }
        return Phase1Outcome::Completed(Box::new(completed));
    }

    // Case B: pre_redact_tier0 == true and any required Tier-0 rule was incomplete ->
    // skip escalation so unredacted raw keys/secrets never enter the local LLM.
    if sem.pre_redact_tier0 && completed.result.status != Status::Complete {
        completed.result.coverage.push(Coverage {
            rule_id: sem.id.clone(),
            detector: "semanticEscalation@v1".into(),
            required: sem.required,
            state: CoverageState::Skipped,
            processed_utf8_bytes: 0,
            reason: Some("tier0Incomplete".into()),
        });
        completed.result.warnings.push("tier0Incomplete".into());
        completed.artifact = None;
        return Phase1Outcome::Completed(Box::new(completed));
    }

    // Case C: Build escalation input (scrubbing ALL Tier-0 findings, including Warn).
    let text = match lock(&job.text).clone() {
        Some(t) => t,
        None => return Phase1Outcome::Canceled,
    };
    let scrubbed = if sem.pre_redact_tier0 && !completed.result.findings.is_empty() {
        match redact_text(&text.text, completed.result.findings.clone()) {
            Some((redacted, _)) => Some(Zeroizing::new(redacted)),
            None => {
                apply_semantic_failure(
                    sem,
                    &mut completed.result,
                    CoverageState::Failed,
                    "invalidCandidate",
                    unavailable_to_action(sem.on_unavailable),
                );
                completed.result.action = completed.result.action.combine(Action::NeedsReview);
                completed.artifact = None;
                return Phase1Outcome::Completed(Box::new(completed));
            }
        }
    } else {
        None
    };
    // Borrow the captured bytes through size validation and local classification.
    // Only an actual fallback needs to own an independent copy.
    let escalation_input = scrubbed.as_deref().unwrap_or(&text.text);

    // Case D: Zero silent truncation -> fail closed if over max_input_bytes.
    if escalation_input.len() > sem.max_input_bytes as usize {
        apply_semantic_failure(
            sem,
            &mut completed.result,
            CoverageState::LimitExceeded,
            "semanticInputLimit",
            unavailable_to_action(sem.on_unavailable),
        );
        if completed.result.status != Status::Complete {
            completed.result.action = completed.result.action.combine(Action::NeedsReview);
            completed.artifact = None;
        }
        return Phase1Outcome::Completed(Box::new(completed));
    }

    if let Some(classifier) = &job.policy.classifier {
        let started = Instant::now();
        let decision = classifier.classify(escalation_input);
        completed.result.elapsed_micros = completed
            .result
            .elapsed_micros
            .saturating_add(started.elapsed().as_micros() as u64);
        if job.canceled.load(Ordering::Acquire) {
            return Phase1Outcome::Canceled;
        }
        if job.interrupted(&owner.limits) {
            apply_semantic_failure(
                sem,
                &mut completed.result,
                CoverageState::LimitExceeded,
                "deadlineExceeded",
                unavailable_to_action(sem.on_unavailable),
            );
            completed.result.status = Status::Incomplete;
            completed.result.action = completed.result.action.combine(Action::NeedsReview);
            completed.artifact = None;
            return Phase1Outcome::Completed(Box::new(completed));
        }
        if let Some(flagged) = decision {
            apply_semantic_success(sem, &mut completed.result, flagged, "compactClassifier");
            if completed.result.status != Status::Complete
                || completed.result.action != Action::Redact
            {
                completed.artifact = None;
            }
            return Phase1Outcome::Completed(Box::new(completed));
        }
    }

    // Case E: Enter AwaitingEscalation, release JobData.text snapshot immediately,
    // and wake pull waiters.
    let nonce = match random_id() {
        Ok(n) => n,
        Err(_) => {
            apply_semantic_failure(
                sem,
                &mut completed.result,
                CoverageState::Failed,
                "internalFailure",
                unavailable_to_action(sem.on_unavailable),
            );
            completed.result.action = completed.result.action.combine(Action::NeedsReview);
            completed.artifact = None;
            return Phase1Outcome::Completed(Box::new(completed));
        }
    };
    let escalation_input = scrubbed.unwrap_or_else(|| Zeroizing::new(text.text.to_string()));
    drop(text);
    let elapsed_micros = completed.result.elapsed_micros;
    let now = Instant::now();
    let deadline = now + Duration::from_millis(sem.timeout_ms as u64);
    let esc_waiters = {
        let mut esc = lock(&job.escalation);
        let c = lock(&job.completion);
        if c.value.is_some()
            || job.canceled.load(Ordering::Acquire)
            || job.released.load(Ordering::Acquire)
        {
            return Phase1Outcome::Canceled;
        }
        esc.pending = Some(PendingEscalation {
            request_nonce: nonce,
            input_text: Some(escalation_input),
            partial_result: completed.result,
            precomputed_artifact: completed.artifact,
            deadline,
            started: now,
            pulled: false,
        });
        std::mem::take(&mut esc.waiters)
    };
    // Release captured snapshot allocation immediately so slow/hung LLMs never exhaust max_snapshots.
    lock(&job.text).take();
    {
        let mut list = lock(&owner.pending_escalations);
        list.retain(|w| w.strong_count() > 0);
        list.push(Arc::downgrade(job));
    }
    wake_waiters(esc_waiters);
    Phase1Outcome::AwaitingEscalation(elapsed_micros)
}

fn evaluate(job: &JobData, limits: &Limits, queue_wait_micros: u64) -> Option<Completed> {
    let execution_started = Instant::now();
    let text = lock(&job.text).clone()?;
    let original: &str = &text.text;
    let mut original_spans = OriginalSpans::new(original);
    let view = if job.policy.needs_view {
        TextView::new(original, limits.max_normalized_bytes as usize, || {
            job.interrupted(limits)
        })
        .ok()
    } else {
        None
    };
    let lex_folded = if job.policy.needs_lexicon_folded {
        TextView::new_lexicon(
            original,
            limits.max_normalized_bytes as usize,
            true,
            None,
            None,
            || job.interrupted(limits),
        )
        .ok()
    } else {
        None
    };
    let lex_plain = if job.policy.needs_lexicon_plain {
        TextView::new_lexicon(
            original,
            limits.max_normalized_bytes as usize,
            false,
            None,
            None,
            || job.interrupted(limits),
        )
        .ok()
    } else {
        None
    };
    let scan_views = packs::ScanViews {
        identifier: view.as_ref(),
        lexicon_folded: lex_folded.as_ref(),
        lexicon_plain: lex_plain.as_ref(),
    };
    let candidates = job
        .policy
        .prefilter
        .as_ref()
        .filter(|_| !job.interrupted(limits))
        .map(|set| set.matches(original));
    // Reuse only successful scans with identical configuration and exclusions.
    // Ranges point into the unsorted finding ledger, never into mutable source text.
    let mut ranges: Vec<Option<std::ops::Range<usize>>> =
        Vec::with_capacity(job.policy.rules.len());
    let mut result = job.base_result(Status::Complete, Action::Allow, "");
    result.queue_wait_micros = queue_wait_micros;
    result.coverage.clear();
    result.warnings.clear();
    let mut redact = Vec::new();
    let mut stopped = false;
    for rule in &job.policy.rules {
        if job.canceled.load(Ordering::Acquire) {
            return None;
        }
        let scan_result = if stopped {
            Err(ScanFailure::ShortCircuit)
        } else if job.interrupted(limits) {
            Err(ScanFailure::DeadlineExceeded)
        } else if job.policy.legacy && job.policy.needs_view && view.is_none() {
            Err(ScanFailure::NormalizationLimit)
        } else if let Some(range) = rule.reuse.and_then(|i| ranges[i].clone()) {
            if result.findings.len() + range.len() > limits.max_findings as usize {
                Err(ScanFailure::FindingLimit)
            } else {
                let mut copy = result.findings[range].to_vec();
                for f in &mut copy {
                    f.rule_id.clone_from(&rule.rule.id);
                }
                Ok(copy)
            }
        } else if candidates
            .as_ref()
            .zip(rule.pattern_index)
            .is_some_and(|(set, i)| !set.matched(i))
        {
            Ok(vec![])
        } else {
            packs::scan(
                rule,
                scan_views,
                &mut original_spans,
                (limits.max_findings as usize).saturating_sub(result.findings.len()),
                || job.interrupted(limits),
            )
        };
        let start = result.findings.len();
        ranges.push(scan_result.as_ref().ok().map(|f| start..start + f.len()));
        let mut coverage = Coverage {
            rule_id: rule.rule.id.clone(),
            detector: rule.rule.detector.clone(),
            required: rule.rule.required,
            state: CoverageState::Completed,
            processed_utf8_bytes: original.len() as u32,
            reason: None,
        };
        match scan_result {
            Ok(findings) => {
                if !findings.is_empty() {
                    result.action = result.action.combine(rule.rule.on_match);
                    if rule.rule.on_match == Action::Redact {
                        redact.extend(findings.iter().cloned());
                    }
                    result.findings.extend(findings);
                    if rule.rule.on_match == Action::Block {
                        stopped = true;
                    }
                }
            }
            Err(failure) => {
                let reason = failure.token();
                coverage.state = failure.coverage_state();
                coverage.processed_utf8_bytes = 0;
                coverage.reason = Some(reason.into());
                result.warnings.push(reason.into());
                if rule.rule.required {
                    result.status = Status::Incomplete;
                }
                result.action = result.action.combine(match rule.rule.on_unavailable {
                    Unavailable::RecordWarning => Action::Warn,
                    Unavailable::NeedsReview => Action::NeedsReview,
                    Unavailable::Block => Action::Block,
                });
            }
        }
        result.coverage.push(coverage);
    }
    if result.status != Status::Complete {
        result.action = result.action.combine(Action::NeedsReview);
    }
    result
        .findings
        .sort_by_key(|f| (f.start_utf8, f.end_utf8, f.rule_id.clone()));
    let mut artifact = if result.status == Status::Complete && result.action == Action::Redact {
        let artifact = redact_text(original, redact).map(|(text, unread_spans)| Artifact {
            text: Zeroizing::new(text),
            unread_spans,
        });
        if artifact.is_none() {
            result.status = Status::Failed;
            result.action = Action::NeedsReview;
            result.warnings.push("invalidCandidate".into());
        }
        artifact
    } else {
        None
    };
    if job.interrupted(limits) {
        result.status = Status::Incomplete;
        result.action = result.action.combine(Action::NeedsReview);
        result.warnings.push("deadlineExceeded".into());
        artifact = None;
    }
    result.elapsed_micros = execution_started
        .elapsed()
        .as_micros()
        .min(u64::MAX as u128) as u64;
    Some(Completed { result, artifact })
}

pub(crate) fn redact_text(
    original: &str,
    mut findings: Vec<Finding<String>>,
) -> Option<(String, usize)> {
    findings.sort_by_key(|f| (f.start_utf8, f.end_utf8));
    let mut merged: Vec<(usize, usize, String)> = Vec::new();
    for f in findings {
        let (start, end) = (f.start_utf8 as usize, f.end_utf8 as usize);
        if let Some(last) = merged.last_mut()
            && start < last.1
        {
            last.1 = last.1.max(end);
        } else {
            merged.push((start, end, f.detector));
        }
    }
    let mut output = String::new();
    let mut cursor = 0;
    let replacements = merged.len();
    for (start, end, detector) in merged {
        output.push_str(original.get(cursor..start)?);
        output.push_str("[REDACTED_");
        output.push_str(&packs::lookup(&detector).ok()?.label);
        output.push(']');
        cursor = end;
    }
    output.push_str(original.get(cursor..)?);
    Some((output, replacements))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::task::Wake;

    #[test]
    fn shutdown_wakers_can_reenter_after_all_engine_guards_are_dropped() {
        struct ReentrantWake {
            engine: Arc<GuardEngine>,
            wakes: AtomicUsize,
        }
        impl Wake for ReentrantWake {
            fn wake(self: Arc<Self>) {
                self.wake_by_ref();
            }

            fn wake_by_ref(self: &Arc<Self>) {
                // Probe before reentry so a regression fails instead of hanging.
                drop(
                    self.engine
                        .shared
                        .admission
                        .try_lock()
                        .expect("admission held at wake"),
                );
                drop(
                    self.engine
                        .shared
                        .jobs
                        .try_lock()
                        .expect("jobs held at wake"),
                );
                drop(
                    self.engine
                        .shared
                        .snapshots
                        .try_lock()
                        .expect("snapshots held at wake"),
                );
                assert!(matches!(
                    self.engine.capture_text("synthetic"),
                    Err(Error::Closed)
                ));
                drop(self.engine.close());
                self.wakes.fetch_add(1, Ordering::Relaxed);
            }
        }

        let engine = Arc::new(GuardEngine::new(Limits::default()).unwrap());
        // Register an unscheduled job so worker timing cannot win publication.
        let data = Arc::new(JobData {
            id: "job".into(),
            snapshot_id: "snapshot".into(),
            owner: Arc::downgrade(&engine.shared),
            policy: ValidatedPolicy::new(Policy::default())
                .unwrap()
                .execution_plan(),
            text: Mutex::new(None),
            created: Instant::now(),
            canceled: Arc::new(AtomicBool::new(false)),
            released: AtomicBool::new(false),
            escalation: Mutex::new(EscalationSlot::default()),
            completion: Mutex::new(Completion::default()),
        });
        lock(&engine.shared.jobs).push(Arc::downgrade(&data));
        let handle = EvaluationHandle { data };
        let wake = Arc::new(ReentrantWake {
            engine: engine.clone(),
            wakes: AtomicUsize::new(0),
        });
        let waker = Waker::from(wake.clone());
        let mut future = std::pin::pin!(handle.completion());
        assert!(
            future
                .as_mut()
                .poll(&mut Context::from_waker(&waker))
                .is_pending()
        );
        drop(engine.close());
        assert_eq!(wake.wakes.load(Ordering::Relaxed), 1);
        let Poll::Ready(Ok(result)) = future.as_mut().poll(&mut Context::from_waker(&waker)) else {
            panic!("shutdown did not publish the canceled result");
        };
        assert_eq!(result.status, Status::Canceled);
        assert_eq!(handle.read_redacted_text().unwrap_err(), Error::Closed);
    }

    #[test]
    fn dropped_waits_release_wakers_and_repolls_replace_registration() {
        let mut registrations = Vec::new();
        for _ in 0..1000 {
            let waiter = Arc::new(Waiter::default());
            let context = Context::from_waker(Waker::noop());
            register_waiter(&mut registrations, &waiter, &context, Some(64)).unwrap();
            register_waiter(&mut registrations, &waiter, &context, Some(64)).unwrap();
            assert_eq!(registrations.len(), 1);
        }
        assert!(registrations[0].upgrade().is_none());
        let live = (0..64)
            .map(|_| Arc::new(Waiter::default()))
            .collect::<Vec<_>>();
        for waiter in &live {
            register_waiter(
                &mut registrations,
                waiter,
                &Context::from_waker(Waker::noop()),
                Some(64),
            )
            .unwrap();
        }
        assert_eq!(
            register_waiter(
                &mut registrations,
                &Arc::new(Waiter::default()),
                &Context::from_waker(Waker::noop()),
                Some(64)
            ),
            Err(Error::ResourceLimit)
        );
    }
    #[test]
    fn expired_job_never_produces_an_artifact() {
        let job = JobData {
            id: "job".into(),
            snapshot_id: "snapshot".into(),
            owner: Weak::new(),
            policy: ValidatedPolicy::new(Policy::default())
                .unwrap()
                .execution_plan(),
            text: Mutex::new(Some(Arc::new(Allocation {
                bytes: 16,
                text: Zeroizing::new("4111111111111111".into()),
                owner: Weak::new(),
            }))),
            created: Instant::now() - std::time::Duration::from_secs(5),
            canceled: Arc::new(AtomicBool::new(false)),
            released: AtomicBool::new(false),
            escalation: Mutex::new(EscalationSlot::default()),
            completion: Mutex::new(Completion::default()),
        };
        let result = evaluate(&job, &Limits::default(), 0).unwrap();
        assert_eq!(result.result.status, Status::Incomplete);
        assert_eq!(result.result.action, Action::NeedsReview);
        assert!(result.artifact.is_none());
        assert!(
            result
                .result
                .coverage
                .iter()
                .all(|c| c.reason.as_deref() == Some("deadlineExceeded"))
        );
    }
}
