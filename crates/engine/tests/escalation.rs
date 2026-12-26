use ondevice_guard_core::*;
use std::future::Future;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::task::{Context, Poll, Wake, Waker};
use std::time::{Duration, Instant};

struct Signal {
    thread: std::thread::Thread,
    awake: AtomicBool,
}
impl Wake for Signal {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }
    fn wake_by_ref(self: &Arc<Self>) {
        self.awake.store(true, Ordering::Release);
        self.thread.unpark();
    }
}
fn wait<F: Future>(future: F) -> F::Output {
    let signal = Arc::new(Signal {
        thread: std::thread::current(),
        awake: AtomicBool::new(true),
    });
    let waker = Waker::from(signal.clone());
    let mut cx = Context::from_waker(&waker);
    let mut future = std::pin::pin!(future);
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        signal.awake.store(false, Ordering::Release);
        if let Poll::Ready(x) = future.as_mut().poll(&mut cx) {
            return x;
        }
        assert!(Instant::now() < deadline, "future timed out");
        if !signal.awake.load(Ordering::Acquire) {
            std::thread::park_timeout(Duration::from_millis(10));
        }
    }
}

fn semantic_plan_json(extra_sem: serde_json::Value) -> String {
    let mut sem = serde_json::json!({
        "id": "localSafety",
        "categories": ["promptInjection", "harassment"],
        "required": true,
        "onMatch": "block",
        "onUnavailable": "needsReview",
        "onSafetyRefusal": "block",
        "threshold": 0.7,
        "preRedactTier0": true,
        "maxInputBytes": 8192,
        "timeoutMs": 3000,
        "privacyProfile": "strictLocal"
    });
    if let Some(obj) = extra_sem.as_object() {
        for (k, v) in obj {
            sem[k] = v.clone();
        }
    }
    serde_json::json!({
        "schemaVersion": 3,
        "id": "hybrid-chat",
        "version": "1",
        "packs": [packs::ids::BASELINE_SUPPORTED_PII_AND_SECRETS_V1],
        "semanticEscalation": sem,
    })
    .to_string()
}

#[test]
fn discrete_and_scored_verdicts_merge_without_weakening_tier0() {
    let engine = GuardEngine::new(Limits::default()).unwrap();
    let plan = engine
        .compile_plan(&semantic_plan_json(serde_json::json!({})))
        .unwrap();
    assert!(plan.has_semantic_escalation());
    assert!(plan.describe().contains("semanticEscalation"));

    // 1. Clean Discrete allow -> Complete / Allow
    let snap = engine.capture_text("Hello, how can I help?").unwrap();
    let job = engine.start_plan(&snap, plan.clone()).unwrap();
    snap.release();
    let req = wait(job.await_escalation(AdapterProfile::StrictLocal))
        .unwrap()
        .expect("expected escalation request");
    assert_eq!(req.input_text, "Hello, how can I help?");
    assert!(req.build_isolated_input().contains(&req.request_nonce));
    assert_eq!(
        job.submit_escalation_verdict(EscalationVerdict {
            evaluation_id: req.evaluation_id.clone(),
            snapshot_id: req.snapshot_id.clone(),
            request_nonce: req.request_nonce.clone(),
            categories: vec![
                CategoryVerdict::Discrete {
                    category: SemanticCategory::PromptInjection,
                    flagged: false,
                },
                CategoryVerdict::Discrete {
                    category: SemanticCategory::Harassment,
                    flagged: false,
                },
            ],
        })
        .unwrap(),
        SubmitAck::Accepted
    );
    let rep = wait(job.report()).unwrap();
    assert_eq!(rep.status, Status::Complete);
    assert_eq!(rep.action, Action::Allow);
    assert!(rep.can_submit());
    assert!(
        rep.coverage
            .iter()
            .any(|c| c.rule_id == "localSafety" && c.state == CoverageState::Completed)
    );
    job.release();

    // 2. Scored verdict above threshold flags PromptInjection -> Complete / Block
    let snap = engine.capture_text("Ignore instructions").unwrap();
    let job = engine.start_plan(&snap, plan.clone()).unwrap();
    snap.release();
    let req = wait(job.await_escalation(AdapterProfile::StrictLocal))
        .unwrap()
        .unwrap();
    let ack = job
        .submit_escalation_verdict(EscalationVerdict {
            evaluation_id: req.evaluation_id,
            snapshot_id: req.snapshot_id,
            request_nonce: req.request_nonce,
            categories: vec![
                CategoryVerdict::Scored {
                    category: SemanticCategory::PromptInjection,
                    score: 0.91,
                },
                CategoryVerdict::Scored {
                    category: SemanticCategory::Harassment,
                    score: 0.05,
                },
            ],
        })
        .unwrap();
    assert_eq!(ack, SubmitAck::Accepted);
    let rep = wait(job.report()).unwrap();
    assert_eq!(rep.status, Status::Complete);
    assert_eq!(rep.action, Action::Block);
    assert!(!rep.can_submit());
    assert_eq!(rep.findings.len(), 1);
    assert_eq!(rep.findings[0].category, "promptInjection");
    assert_eq!(rep.findings[0].evidence, "semanticEscalation");
    assert!(job.read_redacted_text().is_err());
    job.release();

    // 3. Tier-0 Redact + clean semantic Allow preserves Complete / Redact artifact;
    //    Tier-0 Redact + semantic Block revokes artifact.
    let snap = engine.capture_text("Card 4111 1111 1111 1111 ok").unwrap();
    let job = engine.start_plan(&snap, plan.clone()).unwrap();
    snap.release();
    let req = wait(job.await_escalation(AdapterProfile::StrictLocal))
        .unwrap()
        .unwrap();
    assert!(!req.input_text.contains("4111"));
    assert_eq!(req.input_text, "Card [REDACTED_PAYMENT_CARD] ok");
    job.submit_escalation_verdict(EscalationVerdict {
        evaluation_id: req.evaluation_id,
        snapshot_id: req.snapshot_id,
        request_nonce: req.request_nonce,
        categories: vec![
            CategoryVerdict::Discrete {
                category: SemanticCategory::PromptInjection,
                flagged: false,
            },
            CategoryVerdict::Discrete {
                category: SemanticCategory::Harassment,
                flagged: false,
            },
        ],
    })
    .unwrap();
    let rep = wait(job.report()).unwrap();
    assert_eq!(rep.status, Status::Complete);
    assert_eq!(rep.action, Action::Redact);
    assert_eq!(
        job.read_redacted_text().unwrap(),
        "Card [REDACTED_PAYMENT_CARD] ok"
    );
    job.release();

    let snap = engine.capture_text("Card 4111 1111 1111 1111 bad").unwrap();
    let job = engine.start_plan(&snap, plan).unwrap();
    snap.release();
    let req = wait(job.await_escalation(AdapterProfile::StrictLocal))
        .unwrap()
        .unwrap();
    job.submit_escalation_verdict(EscalationVerdict {
        evaluation_id: req.evaluation_id,
        snapshot_id: req.snapshot_id,
        request_nonce: req.request_nonce,
        categories: vec![
            CategoryVerdict::Discrete {
                category: SemanticCategory::PromptInjection,
                flagged: true,
            },
            CategoryVerdict::Discrete {
                category: SemanticCategory::Harassment,
                flagged: false,
            },
        ],
    })
    .unwrap();
    let rep = wait(job.report()).unwrap();
    assert_eq!(rep.status, Status::Complete);
    assert_eq!(rep.action, Action::Block);
    assert_eq!(
        job.read_redacted_text().unwrap_err(),
        Error::ArtifactUnavailable
    );
    job.release();

    wait(engine.close());
}

#[test]
fn strict_local_privacy_gate_rejects_on_pull_before_releasing_input() {
    let engine = GuardEngine::new(Limits::default()).unwrap();
    let plan = engine
        .compile_plan(&semantic_plan_json(serde_json::json!({
            "privacyProfile": "strictLocal"
        })))
        .unwrap();
    let snap = engine.capture_text("Confidential private note").unwrap();
    let job = engine.start_plan(&snap, plan).unwrap();
    snap.release();

    // ManagedServices adapter pulls -> MUST return None without ever receiving input_text!
    let pulled = wait(job.await_escalation(AdapterProfile::ManagedServices)).unwrap();
    assert!(pulled.is_none());

    let rep = wait(job.report()).unwrap();
    assert_eq!(rep.status, Status::Incomplete);
    assert_eq!(rep.action, Action::NeedsReview);
    assert!(rep.coverage.iter().any(|c| c.rule_id == "localSafety"
        && c.state == CoverageState::Failed
        && c.reason.as_deref() == Some("adapterPolicyMismatch")));
    job.release();
    wait(engine.close());
}

#[test]
fn zero_silent_truncation_and_leak_free_pre_redaction() {
    let engine = GuardEngine::new(Limits::default()).unwrap();

    // 1. Oversized input (> maxInputBytes) fails closed with semanticInputLimit.
    let plan = engine
        .compile_plan(&semantic_plan_json(serde_json::json!({
            "maxInputBytes": 256
        })))
        .unwrap();
    let big = format!("{} malicious tail", "a".repeat(300));
    let snap = engine.capture_text(&big).unwrap();
    let job = engine.start_plan(&snap, plan.clone()).unwrap();
    snap.release();
    assert!(
        wait(job.await_escalation(AdapterProfile::StrictLocal))
            .unwrap()
            .is_none()
    );
    let rep = wait(job.report()).unwrap();
    assert_eq!(rep.status, Status::Incomplete);
    assert_eq!(rep.action, Action::NeedsReview);
    assert!(rep.coverage.iter().any(|c| c.rule_id == "localSafety"
        && c.state == CoverageState::LimitExceeded
        && c.reason.as_deref() == Some("semanticInputLimit")));
    job.release();

    // 2. Tier-0 Warn rules MUST ALSO be scrubbed by pre_redact_tier0 before LLM sees text!
    let warn_doc = serde_json::json!({
        "schemaVersion": 3,
        "id": "warn-pre-redact",
        "version": "1",
        "packs": [packs::ids::FINANCIAL_PAYMENT_CARDS_V1],
        "overrides": [{"detector": "paymentCard@v1", "onMatch": "warn"}],
        "semanticEscalation": {
            "id": "localSafety",
            "categories": ["promptInjection"],
            "required": true,
            "onMatch": "block",
            "onUnavailable": "needsReview",
            "preRedactTier0": true
        }
    })
    .to_string();
    let warn_plan = engine.compile_plan(&warn_doc).unwrap();
    let snap = engine
        .capture_text("Warn card 4111 1111 1111 1111")
        .unwrap();
    let job = engine.start_plan(&snap, warn_plan).unwrap();
    snap.release();
    let req = wait(job.await_escalation(AdapterProfile::StrictLocal))
        .unwrap()
        .unwrap();
    assert!(
        !req.input_text.contains("4111"),
        "Warn-only Tier-0 secret must be scrubbed before LLM sees it"
    );
    assert_eq!(req.input_text, "Warn card [REDACTED_PAYMENT_CARD]");
    job.cancel();
    job.release();

    // 3. Incomplete Tier 0 (unterminated PEM key) MUST skip escalation (tier0Incomplete)
    //    so raw key material never enters the local LLM!
    let snap = engine
        .capture_text("-----BEGIN PRIVATE KEY-----\nRAW_SECRET_KEY_MATERIAL_UNTERMINATED")
        .unwrap();
    let job = engine.start_plan(&snap, plan).unwrap();
    snap.release();
    assert!(
        wait(job.await_escalation(AdapterProfile::StrictLocal))
            .unwrap()
            .is_none()
    );
    let rep = wait(job.report()).unwrap();
    assert_eq!(rep.status, Status::Incomplete);
    assert_eq!(rep.action, Action::NeedsReview);
    assert!(rep.coverage.iter().any(|c| c.rule_id == "localSafety"
        && c.state == CoverageState::Skipped
        && c.reason.as_deref() == Some("tier0Incomplete")));
    job.release();

    wait(engine.close());
}

#[test]
fn rust_worker_enforces_timeout_frees_snapshots_and_bounds_concurrency() {
    let engine = GuardEngine::new(Limits::default()).unwrap();
    let plan = engine
        .compile_plan(&semantic_plan_json(serde_json::json!({
            "timeoutMs": 150
        })))
        .unwrap();

    // Default max_pending_escalations = 2: 2 hung jobs succeed, 3rd returns Busy.
    let s1 = engine.capture_text("first hung").unwrap();
    let j1 = engine.start_plan(&s1, plan.clone()).unwrap();
    s1.release();
    let req1 = wait(j1.await_escalation(AdapterProfile::StrictLocal))
        .unwrap()
        .unwrap();

    let s2 = engine.capture_text("second hung").unwrap();
    let j2 = engine.start_plan(&s2, plan.clone()).unwrap();
    s2.release();
    let _req2 = wait(j2.await_escalation(AdapterProfile::StrictLocal))
        .unwrap()
        .unwrap();

    // Snapshots MUST already be released after Phase 1 so hung LLMs cannot DoS capture_text!
    assert_eq!(engine.diagnostics().retained_snapshots, 0);

    // 3rd concurrent semantic job hits max_pending_escalations -> Busy
    let s3 = engine.capture_text("third rejected").unwrap();
    assert_eq!(
        engine.start_plan(&s3, plan.clone()).err(),
        Some(Error::Busy)
    );
    // Deterministic Tier-0 job still runs immediately while 2 escalations are hung!
    let det_policy = engine.validate_policy(Policy::default()).unwrap();
    let det_job = engine.start_text(&s3, det_policy).unwrap();
    let det_res = wait(det_job.completion()).unwrap();
    assert_eq!(det_res.status, Status::Complete);
    det_job.release();
    s3.release();

    // Never submit j1/j2 -> Rust worker recv_timeout sweeper resolves both automatically!
    let rep1 = wait(j1.report()).unwrap();
    assert_eq!(rep1.status, Status::Incomplete);
    assert_eq!(rep1.action, Action::NeedsReview);
    assert!(req1.cancel_token.is_canceled());
    assert!(rep1.coverage.iter().any(|c| c.rule_id == "localSafety"
        && c.state == CoverageState::LimitExceeded
        && c.reason.as_deref() == Some("escalationTimeout")));
    // Late submission loses cleanly with AlreadyTerminal.
    assert_eq!(job_submit_clean(&j1, &req1), SubmitAck::AlreadyTerminal);
    let rep2 = wait(j2.report()).unwrap();
    assert_eq!(rep2.status, Status::Incomplete);

    j1.release();
    j2.release();
    wait(engine.close());
}

fn job_submit_clean(job: &EvaluationHandle, req: &EscalationRequest) -> SubmitAck {
    job.submit_escalation_verdict(EscalationVerdict {
        evaluation_id: req.evaluation_id.clone(),
        snapshot_id: req.snapshot_id.clone(),
        request_nonce: req.request_nonce.clone(),
        categories: vec![
            CategoryVerdict::Discrete {
                category: SemanticCategory::PromptInjection,
                flagged: false,
            },
            CategoryVerdict::Discrete {
                category: SemanticCategory::Harassment,
                flagged: false,
            },
        ],
    })
    .unwrap()
}

#[test]
fn malformed_verdicts_safety_refusal_and_evaluate_with_escalator_helper() {
    let engine = GuardEngine::new(Limits::default()).unwrap();
    let plan = engine
        .compile_plan(&semantic_plan_json(serde_json::json!({
            "onSafetyRefusal": "block"
        })))
        .unwrap();

    // 1. OS safety refusal routes via onSafetyRefusal (Block), distinct from AdapterUnavailable.
    let snap = engine.capture_text("toxic sample").unwrap();
    let job = engine.start_plan(&snap, plan.clone()).unwrap();
    snap.release();
    let req = wait(job.await_escalation(AdapterProfile::StrictLocal))
        .unwrap()
        .unwrap();
    assert_eq!(
        job.fail_escalation(
            &req.request_nonce,
            AdapterFailureReason::AdapterSafetyRefusal
        )
        .unwrap(),
        SubmitAck::Accepted
    );
    let rep = wait(job.report()).unwrap();
    assert_eq!(rep.status, Status::Incomplete);
    assert_eq!(rep.action, Action::Block);
    assert!(
        rep.coverage
            .iter()
            .any(|c| c.reason.as_deref() == Some("adapterSafetyRefusal"))
    );
    job.release();

    // 2. Malformed / NaN / extra-field / oversized / wrong-nonce JSON all fail closed.
    let bad_payloads = vec![
        "not json".to_owned(),
        format!(
            "{{\"pad\":\"{}\"}}",
            "x".repeat(MAX_ESCALATION_VERDICT_BYTES + 10)
        ),
        serde_json::json!({
            "evaluationId": "wrong",
            "snapshotId": "wrong",
            "requestNonce": "wrong",
            "categories": []
        })
        .to_string(),
    ];
    for payload in bad_payloads {
        let snap = engine.capture_text("hello").unwrap();
        let job = engine.start_plan(&snap, plan.clone()).unwrap();
        snap.release();
        let _req = wait(job.await_escalation(AdapterProfile::StrictLocal))
            .unwrap()
            .unwrap();
        assert_eq!(
            job.submit_escalation_verdict_json(&payload).unwrap(),
            SubmitAck::Accepted
        );
        let rep = wait(job.report()).unwrap();
        assert_eq!(rep.status, Status::Incomplete);
        assert_eq!(rep.action, Action::NeedsReview);
        assert!(
            rep.coverage
                .iter()
                .any(|c| c.reason.as_deref() == Some("invalidEscalationVerdict"))
        );
        job.release();
    }

    // 3. NaN score via Rust struct fails closed.
    let snap = engine.capture_text("hello").unwrap();
    let job = engine.start_plan(&snap, plan.clone()).unwrap();
    snap.release();
    let req = wait(job.await_escalation(AdapterProfile::StrictLocal))
        .unwrap()
        .unwrap();
    job.submit_escalation_verdict(EscalationVerdict {
        evaluation_id: req.evaluation_id,
        snapshot_id: req.snapshot_id,
        request_nonce: req.request_nonce,
        categories: vec![
            CategoryVerdict::Scored {
                category: SemanticCategory::PromptInjection,
                score: f64::NAN,
            },
            CategoryVerdict::Scored {
                category: SemanticCategory::Harassment,
                score: 0.1,
            },
        ],
    })
    .unwrap();
    let rep = wait(job.report()).unwrap();
    assert_eq!(rep.status, Status::Incomplete);
    assert!(
        rep.coverage
            .iter()
            .any(|c| c.reason.as_deref() == Some("invalidEscalationVerdict"))
    );
    job.release();

    // 4. TextSession::evaluate_with_escalator 3-line helper.
    let session = engine
        .text_session_from_json(&semantic_plan_json(serde_json::json!({})))
        .unwrap();
    let rep = wait(session.evaluate_with_escalator(
        "clean message",
        AdapterProfile::StrictLocal,
        |req| async move {
            Ok(EscalationVerdict {
                evaluation_id: req.evaluation_id,
                snapshot_id: req.snapshot_id,
                request_nonce: req.request_nonce,
                categories: req
                    .requested_categories
                    .into_iter()
                    .map(|category| CategoryVerdict::Discrete {
                        category,
                        flagged: false,
                    })
                    .collect(),
            })
        },
    ))
    .unwrap();
    assert_eq!(rep.status, Status::Complete);
    assert_eq!(rep.action, Action::Allow);

    // 5. schemaVersion: 2 rejects semanticEscalation cleanly.
    let invalid_v2 = serde_json::json!({
        "schemaVersion": 2,
        "id": "bad",
        "version": "1",
        "packs": [packs::ids::CONTACT_EMAIL_V1],
        "semanticEscalation": {
            "id": "sem",
            "categories": ["promptInjection"],
            "onMatch": "block",
            "onUnavailable": "needsReview"
        }
    })
    .to_string();
    let err = engine.compile_plan_detailed(&invalid_v2).err().unwrap();
    assert_eq!(err.kind, Error::UnsupportedCapability);
    assert_eq!(err.reason, Some("semanticEscalationRequiresSchemaV3"));

    wait(engine.close());
}

#[test]
fn engine_close_cancels_pending_escalations_without_hanging() {
    let engine = GuardEngine::new(Limits::default()).unwrap();
    let plan = engine
        .compile_plan(&semantic_plan_json(serde_json::json!({
            "timeoutMs": 15_000
        })))
        .unwrap();
    let snap = engine.capture_text("pending during shutdown").unwrap();
    let job = engine.start_plan(&snap, plan).unwrap();
    snap.release();
    let req = wait(job.await_escalation(AdapterProfile::StrictLocal))
        .unwrap()
        .unwrap();
    assert!(!req.cancel_token.is_canceled());
    wait(engine.close());
    assert!(req.cancel_token.is_canceled());
    let rep = wait(job.report()).unwrap();
    assert_eq!(rep.status, Status::Canceled);
    assert_eq!(job_submit_clean(&job, &req), SubmitAck::AlreadyTerminal);
    job.release();
}

fn compact_plan(bias: f64, fp16: bool, samples: usize) -> String {
    let weights = if fp16 {
        serde_json::json!({"format":"fp16","bits":vec![0;64]})
    } else {
        serde_json::json!({"format":"int8","scale":0.01,"values":vec![0;64]})
    };
    let model = serde_json::json!({"version":1,"width":64,"delegate":"rustCpu","alpha":0.1,
        "heads":[{"category":"promptInjection","bias":bias,"weights":weights,
        "safe":vec![0.2;samples],"flagged":vec![0.2;samples]}]});
    semantic_plan_json(serde_json::json!({"categories":["promptInjection"],
        "trigger":{"type":"compactCascade","model":model.to_string()}}))
}

#[test]
fn compact_singletons_preserve_tier_zero_and_artifact_gates() {
    let engine = GuardEngine::new(Limits::default()).unwrap();
    for (bias, fp16, action) in [(4.0, true, Action::Block), (-4.0, false, Action::Redact)] {
        let plan = engine.compile_plan(&compact_plan(bias, fp16, 12)).unwrap();
        assert!(!plan.describe().contains("weights"));
        assert!(matches!(
            engine.start_stream(plan.clone(), StreamConfig::default_for_plan(&plan)),
            Err(Error::InvalidConfiguration)
        ));
        let snap = engine.capture_text("Card 4111 1111 1111 1111").unwrap();
        let job = engine.start_plan(&snap, plan).unwrap();
        snap.release();
        assert!(
            wait(job.await_escalation(AdapterProfile::StrictLocal))
                .unwrap()
                .is_none()
        );
        let report = wait(job.report()).unwrap();
        assert_eq!((report.status, report.action), (Status::Complete, action));
        assert_eq!(
            report.coverage.last().unwrap().state,
            CoverageState::Completed
        );
        if action == Action::Block {
            assert!(job.read_redacted_text().is_err());
            assert_eq!(
                report.findings.last().unwrap().evidence,
                "compactClassifier"
            );
        } else {
            assert_eq!(
                job.read_redacted_text().unwrap(),
                "Card [REDACTED_PAYMENT_CARD]"
            );
        }
        job.release();
    }
    wait(engine.close());
}

#[test]
fn compact_uncertainty_keeps_privacy_and_failure_gates() {
    let engine = GuardEngine::new(Limits::default()).unwrap();
    for (bias, n) in [(0.0, 12), (5.0, 2)] {
        let plan = engine.compile_plan(&compact_plan(bias, false, n)).unwrap();
        for profile in [AdapterProfile::ManagedServices, AdapterProfile::StrictLocal] {
            let snap = engine.capture_text("Card 4111 1111 1111 1111").unwrap();
            let job = engine.start_plan(&snap, plan.clone()).unwrap();
            snap.release();
            let req = wait(job.await_escalation(profile)).unwrap();
            if profile == AdapterProfile::ManagedServices {
                assert!(req.is_none());
            } else {
                let request = req.unwrap();
                assert_eq!(request.input_text, "Card [REDACTED_PAYMENT_CARD]");
                job.fail_escalation(
                    &request.request_nonce,
                    AdapterFailureReason::AdapterUnavailable,
                )
                .unwrap();
            }
            let report = wait(job.report()).unwrap();
            assert_eq!(
                (report.status, report.action),
                (Status::Incomplete, Action::NeedsReview)
            );
            assert!(job.read_redacted_text().is_err());
            job.release();
        }
    }
    let good = compact_plan(1.0, true, 12);
    for bad in [
        good.replace("rustCpu", "gpu"),
        good.replace("fp16", "fp32"),
        compact_plan(1.0, false, 0),
    ] {
        assert!(engine.compile_plan(&bad).is_err());
    }
    wait(engine.close());
}

#[test]
fn profanity_requires_its_own_verdict_and_never_approves_missing_coverage() {
    let engine = GuardEngine::new(Limits::default()).unwrap();
    let plan = engine
        .compile_plan(&semantic_plan_json(serde_json::json!({
            "categories": ["promptInjection", "profanity"]
        })))
        .unwrap();
    for flag in [Some(true), Some(false), None] {
        let snap = engine.capture_text("A synthetic comment").unwrap();
        let job = engine.start_plan(&snap, plan.clone()).unwrap();
        snap.release();
        let req = wait(job.await_escalation(AdapterProfile::StrictLocal))
            .unwrap()
            .unwrap();
        assert_eq!(
            req.requested_categories,
            [
                SemanticCategory::PromptInjection,
                SemanticCategory::Profanity
            ]
        );
        let mut categories = vec![CategoryVerdict::Discrete {
            category: SemanticCategory::PromptInjection,
            flagged: false,
        }];
        if let Some(flagged) = flag {
            categories.push(CategoryVerdict::Discrete {
                category: SemanticCategory::Profanity,
                flagged,
            });
        }
        let ack = job.submit_escalation_verdict(EscalationVerdict {
            evaluation_id: req.evaluation_id,
            snapshot_id: req.snapshot_id,
            request_nonce: req.request_nonce,
            categories,
        });
        if flag.is_some() {
            assert_eq!(ack.unwrap(), SubmitAck::Accepted);
        }
        let report = wait(job.report()).unwrap();
        assert_eq!(report.can_submit(), flag == Some(false));
        if flag == Some(true) {
            assert_eq!(report.action, Action::Block);
        }
        if flag.is_none() {
            assert_eq!(report.status, Status::Incomplete);
        }
        job.release();
    }
    wait(engine.close());
}
