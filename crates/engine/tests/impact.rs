#[path = "../examples/common/mod.rs"]
#[allow(dead_code)]
mod common;
use common::wait;
use ondevice_guard_core::*;
use serde_json::{Value, json};
use std::sync::Arc;

#[test]
fn decisions_are_terminal_and_repeated_reads_count_merged_spans_once() {
    let engine = GuardEngine::new(Limits::default()).unwrap();
    let mut policy = Policy {
        id: "private-policy".into(),
        ..Policy::default()
    };
    let mut duplicate = policy.rules[0].clone();
    duplicate.id = "private-rule".into();
    policy.rules.push(duplicate);
    let policy = engine.validate_policy(policy).unwrap();
    let snapshot = engine
        .capture_text("4111111111111111 and 4111111111111111")
        .unwrap();
    let job = engine.start_text(&snapshot, policy.clone()).unwrap();
    let unread = engine.start_text(&snapshot, policy).unwrap();
    snapshot.release();
    assert_eq!(wait(job.report()).unwrap().findings.len(), 4);
    assert_eq!(wait(unread.report()).unwrap().action, Action::Redact);
    unread.release();
    unread.release();
    let before = engine.impact_metrics();
    assert_eq!(
        before,
        ImpactMetrics {
            texts_evaluated: 2,
            texts_flagged: 2,
            redact_decisions: 2,
            findings: 8,
            ..Default::default()
        }
    );
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| assert!(job.read_redacted_text().is_ok()));
        }
    });
    assert!(wait(job.pack_redaction()).unwrap().redacted_text.is_some());
    job.release();
    assert!(job.read_redacted_text().is_err());
    wait(engine.close());
    let metrics = engine.impact_metrics();
    assert_eq!(
        metrics,
        ImpactMetrics {
            texts_redacted: 1,
            redactions_performed: 2,
            ..before
        }
    );
    let exported: Value =
        serde_json::from_str(&engine.export_impact_metrics_json().unwrap()).unwrap();
    assert_eq!(exported, json!({"schemaVersion":1,"metrics":metrics}));
    let counts = exported["metrics"].as_object().unwrap();
    let keys = [
        "textsEvaluated",
        "textsFlagged",
        "findings",
        "warningsIssued",
        "redactDecisions",
        "blockDecisions",
        "reviewDecisions",
        "textsRedacted",
        "redactionsPerformed",
        "incompleteEvaluations",
        "canceledEvaluations",
        "failedEvaluations",
        "streamsFinished",
        "streamsHeld",
        "streamRedactions",
        "jsonDocumentsChecked",
        "jsonDocumentsRedacted",
        "jsonValuesRedacted",
        "textsPseudonymized",
    ];
    assert_eq!(counts.len(), keys.len());
    assert!(keys.into_iter().all(|k| counts[k].is_u64()));
    assert!(
        !engine
            .export_diagnostics_bundle_json()
            .unwrap()
            .contains("textsFlagged")
    );
    let fresh = GuardEngine::new(Limits::default()).unwrap();
    assert_eq!(fresh.impact_metrics(), ImpactMetrics::default());
    wait(fresh.close());
}

#[test]
fn actions_incomplete_and_rejected_work_are_distinct() {
    let engine = GuardEngine::new(Limits::default()).unwrap();
    let chat = engine.text_session(&["moderation.granularEn@v1"]).unwrap();
    for (text, action) in [
        ("hello", Action::Allow),
        ("damn", Action::Warn),
        ("kys", Action::Block),
        ("i will hurt you", Action::NeedsReview),
    ] {
        let r = wait(chat.evaluate(text)).unwrap();
        assert_eq!(r.action, action);
    }
    let baseline = engine
        .text_session(&["baseline.supportedPiiAndSecrets@v1"])
        .unwrap();
    assert_eq!(
        wait(baseline.evaluate("-----BEGIN PRIVATE KEY-----\ntruncated"))
            .unwrap()
            .status,
        Status::Incomplete
    );
    assert!(engine.capture_text(&"x".repeat(262145)).is_err());
    let m = engine.impact_metrics();
    assert_eq!(
        (
            m.texts_evaluated,
            m.texts_flagged,
            m.warnings_issued,
            m.block_decisions,
            m.review_decisions,
            m.incomplete_evaluations
        ),
        (4, 3, 1, 1, 1, 1)
    );
    wait(engine.close());
}

#[test]
fn previews_workflow_subchecks_and_stream_replays_never_inflate_text_counts() {
    let e = Arc::new(GuardEngine::new(Limits::default()).unwrap());
    let plan = e
        .compile_plan(
            r#"{"schemaVersion":2,"id":"test","version":"1","packs":["contact.email@v2"]}"#,
        )
        .unwrap();
    let snapshot = e.capture_text("a@b.invalid").unwrap();
    let preview = e.start_preview(&snapshot, plan.clone()).unwrap();
    snapshot.release();
    assert!(
        wait(preview.pack_redaction())
            .unwrap()
            .redacted_text
            .is_some()
    );
    preview.release();
    let w = e
        .open_workflow(plan.clone(), Some(plan.clone()), 60)
        .unwrap();
    wait(w.compare(&["a@b.invalid".into()])).unwrap();
    assert!(wait(w.protect_json(r#"["a@b.invalid",{"duplicate":1,"duplicate":2}]"#)).is_err());
    wait(w.protect_json(r#"{"items":["a@b.invalid","b@c.invalid"]}"#)).unwrap();
    wait(w.protect_json("{}")).unwrap();
    wait(w.pseudonymize("a@b.invalid")).unwrap();
    wait(w.pseudonymize("hello")).unwrap();
    w.release();
    for mode in [StreamEmitMode::RedactInStream, StreamEmitMode::HoldOnMatch] {
        let cfg = StreamConfig {
            emit_mode: mode,
            ..StreamConfig::default_for_plan(&plan)
        };
        let s = e.start_stream(plan.clone(), cfg).unwrap();
        s.push_text("a@b.invalid").unwrap();
        let end = s.finish().unwrap();
        assert_eq!(end.held, mode == StreamEmitMode::HoldOnMatch);
        assert!(s.finish().unwrap().emitted_text.is_empty());
        s.release();
    }
    wait(e.close());
    assert_eq!(
        e.impact_metrics(),
        ImpactMetrics {
            json_documents_checked: 2,
            json_documents_redacted: 1,
            json_values_redacted: 2,
            texts_pseudonymized: 1,
            streams_finished: 1,
            streams_held: 1,
            stream_redactions: 1,
            ..Default::default()
        }
    );
}

#[test]
fn pending_escalation_does_not_count_until_canceled_or_resolved() {
    let e = GuardEngine::new(Limits::default()).unwrap();
    let doc = json!({"schemaVersion":3,"id":"test","version":"1","packs":["contact.email@v2"],
      "semanticEscalation":{"id":"review","categories":["harassment"],"onMatch":"block","onUnavailable":"needsReview"}});
    let session = e.text_session_from_json(&doc.to_string()).unwrap();
    for cancel in [true, false] {
        let job = session.start("a@b.invalid").unwrap();
        let req = wait(job.await_escalation(AdapterProfile::StrictLocal))
            .unwrap()
            .unwrap();
        assert_eq!(e.impact_metrics().texts_evaluated, 0);
        if cancel {
            job.cancel();
            job.cancel();
        } else {
            job.submit_escalation_verdict(EscalationVerdict {
                evaluation_id: req.evaluation_id,
                snapshot_id: req.snapshot_id,
                request_nonce: req.request_nonce,
                categories: vec![CategoryVerdict::Discrete {
                    category: SemanticCategory::Harassment,
                    flagged: true,
                }],
            })
            .unwrap();
            assert_eq!(wait(job.report()).unwrap().action, Action::Block);
        }
        assert!(job.read_redacted_text().is_err());
        job.release();
        job.release();
    }
    wait(e.close());
    let m = e.impact_metrics();
    assert_eq!(
        (
            m.texts_evaluated,
            m.canceled_evaluations,
            m.block_decisions,
            m.texts_redacted,
            m.redact_decisions
        ),
        (1, 1, 1, 0, 0)
    );
}
