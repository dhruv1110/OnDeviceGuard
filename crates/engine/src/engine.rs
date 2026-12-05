use crate::detectors::{self, IBAN_LENGTHS, ValidatedPolicy};
use crate::normalize::TextView;
use crate::*;
use serde::Serialize;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak, mpsc};
use std::task::{Context, Poll, Waker};
use std::time::Instant;
use zeroize::Zeroizing;

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
fn random_id() -> Result<String, Error> {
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

pub struct TextSnapshot {
    id: String,
    owner_id: String,
    data: Mutex<Option<Arc<Allocation>>>,
}
impl TextSnapshot {
    pub fn id(&self) -> &str {
        &self.id
    }
    pub fn release(&self) {
        lock(&self.data).take();
    }
}

#[derive(Default)]
struct Quota {
    bytes: usize,
    snapshots: usize,
}

struct Completed {
    result: EvaluationResult,
    artifact: Option<Zeroizing<String>>,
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

#[derive(Default)]
struct Completion {
    value: Option<Completed>,
    waiters: Vec<Weak<Waiter>>,
}
struct JobData {
    id: String,
    snapshot_id: String,
    owner: Weak<Shared>,
    policy: Arc<ValidatedPolicy>,
    text: Mutex<Option<Arc<Allocation>>>,
    created: Instant,
    canceled: AtomicBool,
    released: AtomicBool,
    completion: Mutex<Completion>,
}

impl JobData {
    fn base_result(&self, status: Status, action: Action, reason: &str) -> EvaluationResult {
        EvaluationResult {
            evaluation_id: self.id.clone(),
            snapshot_id: self.snapshot_id.clone(),
            policy_id: self.policy.policy.id.clone(),
            policy_version: self.policy.policy.version.clone(),
            status,
            action,
            findings: vec![],
            coverage: self
                .policy
                .rules
                .iter()
                .map(|r| Coverage {
                    rule_id: r.rule.id.clone(),
                    detector: r.rule.detector,
                    required: r.rule.required,
                    state: if status == Status::Canceled {
                        CoverageState::Canceled
                    } else {
                        CoverageState::Failed
                    },
                    processed_utf8_bytes: 0,
                    reason: Some(reason.into()),
                })
                .collect(),
            warnings: vec![reason.into()],
            elapsed_micros: 0,
        }
    }
    fn publish(&self, completed: Completed) -> bool {
        let waiters = {
            let mut c = lock(&self.completion);
            if c.value.is_some() || self.released.load(Ordering::Acquire) {
                return false;
            }
            c.value = Some(completed);
            std::mem::take(&mut c.waiters)
        };
        wake_waiters(waiters);
        true
    }
    fn cancel(&self) -> CancelAck {
        let waiters = {
            let mut c = lock(&self.completion);
            if c.value.is_some() {
                return CancelAck::AlreadyTerminal;
            }
            self.canceled.store(true, Ordering::Release);
            c.value = Some(Completed {
                result: self.base_result(Status::Canceled, Action::NeedsReview, "canceled"),
                artifact: None,
            });
            std::mem::take(&mut c.waiters)
        };
        wake_waiters(waiters);
        CancelAck::Requested
    }
    fn interrupted(&self, limits: &Limits) -> bool {
        self.canceled.load(Ordering::Acquire)
            || self.created.elapsed().as_millis() >= limits.deadline_ms as u128
    }
}

pub struct EvaluationHandle {
    data: Arc<JobData>,
}
impl EvaluationHandle {
    pub fn id(&self) -> &str {
        &self.data.id
    }
    pub fn cancel(&self) -> CancelAck {
        if self.data.released.load(Ordering::Acquire) {
            CancelAck::AlreadyTerminal
        } else {
            self.data.cancel()
        }
    }
    pub fn release(&self) {
        self.data.released.store(true, Ordering::Release);
        self.data.cancel();
        lock(&self.data.completion).value.take();
        lock(&self.data.text).take();
    }
    pub fn completion(&self) -> ResultFuture {
        ResultFuture {
            data: self.data.clone(),
            waiter: Arc::new(Waiter::default()),
        }
    }
    pub fn read_redacted_text(&self) -> Result<String, Error> {
        let owner = self.data.owner.upgrade().ok_or(Error::Closed)?;
        let _admission = lock(&owner.admission);
        if !owner.open.load(Ordering::Acquire) {
            return Err(Error::Closed);
        }
        if self.data.released.load(Ordering::Acquire) {
            return Err(Error::ReleasedReference);
        }
        let c = lock(&self.data.completion);
        let value = c.value.as_ref().ok_or(Error::ArtifactUnavailable)?;
        if value.result.status != Status::Complete || value.result.action != Action::Redact {
            return Err(Error::ArtifactUnavailable);
        }
        value
            .artifact
            .as_ref()
            .map(|s| s.to_string())
            .ok_or(Error::ArtifactUnavailable)
    }
}

pub struct ResultFuture {
    data: Arc<JobData>,
    waiter: Arc<Waiter>,
}
impl Future for ResultFuture {
    type Output = Result<EvaluationResult, Error>;
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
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

struct Shared {
    id: String,
    limits: Limits,
    open: AtomicBool,
    closed: AtomicBool,
    admission: Mutex<()>,
    quota: Mutex<Quota>,
    sender: Mutex<Option<mpsc::SyncSender<Arc<JobData>>>>,
    snapshots: Mutex<Vec<Weak<TextSnapshot>>>,
    jobs: Mutex<Vec<Weak<JobData>>>,
    close_waiters: Mutex<Vec<Weak<Waiter>>>,
    completed: AtomicU64,
    total_micros: AtomicU64,
}

impl Drop for Shared {
    fn drop(&mut self) {
        for job in lock(&self.jobs).iter().filter_map(Weak::upgrade) {
            job.cancel();
        }
        lock(&self.sender).take();
    }
}

pub struct GuardEngine {
    shared: Arc<Shared>,
}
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

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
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

impl GuardEngine {
    pub fn new(limits: Limits) -> Result<Self, Error> {
        limits.validate()?;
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
            close_waiters: Mutex::new(vec![]),
            completed: AtomicU64::new(0),
            total_micros: AtomicU64::new(0),
        });
        let weak = Arc::downgrade(&shared);
        std::thread::Builder::new()
            .name("ondevice-guard".into())
            .spawn(move || {
                for job in rx {
                    if let Some(owner) = weak.upgrade() {
                        if !job.canceled.load(Ordering::Acquire)
                            && !job.released.load(Ordering::Acquire)
                        {
                            let result =
                                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                    evaluate(&job, &owner.limits)
                                }));
                            match result {
                                Ok(Some(completed)) => {
                                    owner.total_micros.fetch_add(
                                        completed.result.elapsed_micros,
                                        Ordering::Relaxed,
                                    );
                                    job.publish(completed);
                                }
                                Ok(None) => {}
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
                        }
                        owner.completed.fetch_add(1, Ordering::Relaxed);
                        lock(&job.text).take();
                    } else {
                        job.cancel();
                    }
                }
                if let Some(owner) = weak.upgrade() {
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

    pub fn capabilities(&self) -> Capabilities {
        Capabilities {
            schema_version: 1,
            core_version: env!("CARGO_PKG_VERSION").into(),
            profile: "strictLocal".into(),
            detectors: vec![
                Detector::PaymentCard,
                Detector::Iban,
                Detector::UsSsn,
                Detector::GithubPat,
                Detector::PrivateKey,
                Detector::CustomRegex,
            ],
            iban_countries: IBAN_LENGTHS.iter().map(|(c, _)| c.to_string()).collect(),
            models: false,
            ocr: false,
            images: false,
            streaming: false,
        }
    }

    pub fn max_input_bytes(&self) -> u32 {
        self.shared.limits.max_input_bytes
    }

    pub fn validate_policy(&self, policy: Policy) -> Result<Arc<ValidatedPolicy>, Error> {
        if !self.shared.open.load(Ordering::Acquire) {
            return Err(Error::Closed);
        }
        Ok(Arc::new(ValidatedPolicy::new(policy)?))
    }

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

    pub fn capture_utf8(&self, input: &[u8]) -> Result<Arc<TextSnapshot>, Error> {
        if input.len() > self.shared.limits.max_input_bytes as usize {
            return Err(Error::InputTooLarge);
        }
        self.capture_text(std::str::from_utf8(input).map_err(|_| Error::InvalidEncoding)?)
    }

    pub fn capture_utf16(&self, input: &[u16]) -> Result<Arc<TextSnapshot>, Error> {
        if input.len() > self.shared.limits.max_input_bytes as usize {
            return Err(Error::InputTooLarge);
        }
        let text = Zeroizing::new(String::from_utf16(input).map_err(|_| Error::InvalidEncoding)?);
        self.capture_text(&text)
    }

    pub fn start_text(
        &self,
        snapshot: &Arc<TextSnapshot>,
        policy: Arc<ValidatedPolicy>,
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
            canceled: AtomicBool::new(false),
            released: AtomicBool::new(false),
            completion: Mutex::new(Completion::default()),
        });
        let sender = lock(&self.shared.sender);
        sender
            .as_ref()
            .ok_or(Error::Closed)?
            .try_send(data.clone())
            .map_err(|e| match e {
                mpsc::TrySendError::Full(_) => Error::Busy,
                mpsc::TrySendError::Disconnected(_) => Error::Closed,
            })?;
        let mut jobs = lock(&self.shared.jobs);
        jobs.retain(|j| j.strong_count() > 0);
        jobs.push(Arc::downgrade(&data));
        Ok(Arc::new(EvaluationHandle { data }))
    }

    pub fn close(&self) -> CloseFuture {
        let _admission = lock(&self.shared.admission);
        if self.shared.open.swap(false, Ordering::AcqRel) {
            for job in lock(&self.shared.jobs).iter().filter_map(Weak::upgrade) {
                job.cancel();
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
            lock(&self.shared.sender).take();
        }
        CloseFuture {
            shared: self.shared.clone(),
            waiter: Arc::new(Waiter::default()),
        }
    }

    pub fn diagnostics(&self) -> Diagnostics {
        let quota = lock(&self.shared.quota);
        Diagnostics {
            schema_version: 1,
            core_version: env!("CARGO_PKG_VERSION").into(),
            profile: "strictLocal".into(),
            completed_evaluations: self.shared.completed.load(Ordering::Relaxed),
            total_execution_micros: self.shared.total_micros.load(Ordering::Relaxed),
            retained_input_bytes: quota.bytes as u64,
            retained_snapshots: quota.snapshots as u64,
            closing: !self.shared.open.load(Ordering::Acquire),
        }
    }
}

impl Drop for GuardEngine {
    fn drop(&mut self) {
        drop(self.close());
    }
}

fn evaluate(job: &JobData, limits: &Limits) -> Option<Completed> {
    let execution_started = Instant::now();
    let text = lock(&job.text).clone()?;
    let original: &str = &text.text;
    let needs_view = job.policy.rules.iter().any(|r| {
        matches!(
            r.rule.detector,
            Detector::PaymentCard | Detector::Iban | Detector::UsSsn
        )
    });
    let view = if needs_view {
        TextView::new(original, limits.max_normalized_bytes as usize, || {
            job.interrupted(limits)
        })
    } else {
        Ok(TextView::empty())
    };
    let mut result = job.base_result(Status::Complete, Action::Allow, "");
    result.coverage.clear();
    result.warnings.clear();
    let mut redact = Vec::new();
    let mut stopped = false;
    for rule in &job.policy.rules {
        if job.canceled.load(Ordering::Acquire) {
            return None;
        }
        let scan_result = if stopped {
            Err("shortCircuit")
        } else if job.interrupted(limits) {
            Err("deadlineExceeded")
        } else if let Ok(view) = &view {
            detectors::scan(
                rule,
                original,
                view,
                (limits.max_findings as usize).saturating_sub(result.findings.len()),
                || job.interrupted(limits),
            )
        } else {
            Err("normalizationLimit")
        };
        let mut coverage = Coverage {
            rule_id: rule.rule.id.clone(),
            detector: rule.rule.detector,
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
            Err(reason) => {
                coverage.state = if reason == "shortCircuit" {
                    CoverageState::Skipped
                } else if reason == "unterminatedPrivateKey" || reason == "malformedPrivateKey" {
                    CoverageState::Failed
                } else {
                    CoverageState::LimitExceeded
                };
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
        Some(Zeroizing::new(redact_text(original, redact)))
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

fn redact_text(original: &str, mut findings: Vec<Finding>) -> String {
    findings.sort_by_key(|f| (f.start_utf8, f.end_utf8));
    let mut merged: Vec<(usize, usize, Detector)> = Vec::new();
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
    for (start, end, detector) in merged {
        output.push_str(&original[cursor..start]);
        output.push_str("[REDACTED_");
        output.push_str(detector.label());
        output.push(']');
        cursor = end;
    }
    output.push_str(&original[cursor..]);
    output
}

#[cfg(test)]
mod tests {
    use super::*;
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
            policy: Arc::new(ValidatedPolicy::new(Policy::default()).unwrap()),
            text: Mutex::new(Some(Arc::new(Allocation {
                bytes: 16,
                text: Zeroizing::new("4111111111111111".into()),
                owner: Weak::new(),
            }))),
            created: Instant::now() - std::time::Duration::from_secs(5),
            canceled: AtomicBool::new(false),
            released: AtomicBool::new(false),
            completion: Mutex::new(Completion::default()),
        };
        let result = evaluate(&job, &Limits::default()).unwrap();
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
