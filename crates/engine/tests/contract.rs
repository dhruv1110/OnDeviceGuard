use ondevice_guard_core::*;
use std::future::Future;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::task::{Context, Poll, Wake, Waker};
use std::time::Duration;

#[test]
fn zero_width_custom_rules_are_rejected_before_evaluation() {
    let engine = GuardEngine::new(Limits::default()).unwrap();
    for pattern in [r"\b", r"^", r"a*", r"(?m)$", r"a|\b"] {
        let policy = Policy {
            id: "invalid".into(),
            version: "1".into(),
            rules: vec![Rule {
                id: "custom".into(),
                detector: Detector::CustomRegex,
                required: true,
                on_match: Action::Redact,
                on_unavailable: Unavailable::NeedsReview,
                pattern: Some(pattern.into()),
                allowlist: vec![],
            }],
        };
        assert!(
            matches!(engine.validate_policy(policy), Err(Error::InvalidRegex)),
            "{pattern}"
        );
    }
    wait(engine.close());
}

#[derive(serde::Deserialize)]
struct Corpus {
    cases: Vec<CorpusCase>,
}
#[derive(serde::Deserialize)]
struct CorpusCase {
    id: String,
    text: String,
    status: Status,
    action: Action,
    detectors: Vec<Detector>,
    redacted: Option<String>,
}
#[test]
fn shared_contract_corpus() {
    let corpus: Corpus = serde_json::from_str(include_str!("data/contract-v1.json")).unwrap();
    for case in corpus.cases {
        let (e, _s, j, r) = run(&case.text);
        assert_eq!(r.status, case.status, "{}", case.id);
        assert_eq!(r.action, case.action, "{}", case.id);
        let mut actual = r
            .findings
            .iter()
            .map(|f| f.detector.id())
            .collect::<Vec<_>>();
        actual.sort();
        let mut expected = case.detectors.iter().map(|d| d.id()).collect::<Vec<_>>();
        expected.sort();
        assert_eq!(actual, expected, "{}", case.id);
        if let Some(expected) = case.redacted {
            assert_eq!(j.read_redacted_text().unwrap(), expected, "{}", case.id);
        } else {
            assert!(j.read_redacted_text().is_err(), "{}", case.id);
        }
        wait(e.close());
    }
}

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
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        signal.awake.store(false, Ordering::Release);
        if let Poll::Ready(x) = future.as_mut().poll(&mut cx) {
            return x;
        }
        assert!(std::time::Instant::now() < deadline, "completion timed out");
        if !signal.awake.load(Ordering::Acquire) {
            std::thread::park_timeout(Duration::from_millis(10));
        }
    }
}
fn run(
    text: &str,
) -> (
    GuardEngine,
    Arc<TextSnapshot>,
    Arc<EvaluationHandle>,
    EvaluationResult,
) {
    // These assertions qualify text semantics, not latency. Instrumented builds
    // on a busy host can legitimately exhaust the SDK's one-second default;
    // deadline enforcement has its own dedicated regression in engine.rs.
    let engine = GuardEngine::new(Limits {
        deadline_ms: 60_000,
        ..Limits::default()
    })
    .unwrap();
    let snapshot = engine.capture_text(text).unwrap();
    let policy = engine.validate_policy(Policy::default()).unwrap();
    let job = engine.start_text(&snapshot, policy).unwrap();
    let result = wait(job.completion()).unwrap();
    (engine, snapshot, job, result)
}
#[test]
fn validators_are_candidates_not_issuance_checks() {
    assert!(luhn("4111111111111111"));
    assert!(!luhn("0000000000000000"));
    assert!(!luhn("4111111111111112"));
    assert!(valid_iban("GB82 WEST 1234 5698 7654 32"));
    assert!(!valid_iban("GB82!WEST12345698765432"));
    assert!(!valid_iban("GB83 WEST 1234 5698 7654 32"));
    assert!(!valid_iban("ZZ82 WEST 1234 5698 7654 32"));
    assert!(valid_ssn("123456789"));
    assert!(!valid_ssn("000456789"));
    assert!(!valid_ssn("666456789"));
    assert!(!valid_ssn("123006789"));
}
#[test]
fn full_baseline_redacts_and_caches_completion() {
    let pat = format!("ghp_{}", "A".repeat(36));
    let input = format!(
        "Card 4111 1111 1111 1111; IBAN GB82 WEST 1234 5698 7654 32; SSN 123-45-6789; {pat}\n-----BEGIN PRIVATE KEY-----\nQUJDREVGR0hJSktMTU5PUA==\n-----END PRIVATE KEY-----\n"
    );
    let (e, s, j, r) = run(&input);
    assert_eq!(r.status, Status::Complete);
    assert_eq!(r.action, Action::Redact);
    assert_eq!(r.findings.len(), 5);
    assert_eq!(r.coverage.len(), 5);
    let redacted = j.read_redacted_text().unwrap();
    assert!(!redacted.contains("4111"));
    assert!(!redacted.contains(&pat));
    assert!(!redacted.contains("QUJD"));
    assert_eq!(wait(j.completion()).unwrap().evaluation_id, r.evaluation_id);
    assert_eq!(j.cancel(), CancelAck::AlreadyTerminal);
    s.release();
    j.release();
    assert_eq!(wait(j.completion()).unwrap_err(), Error::ReleasedReference);
    wait(e.close());
}
#[test]
fn unicode_offsets_preserve_original_and_expand_clusters() {
    let input = "😀 e\u{301}: ４１１１\u{200b}１１１１１１１１１１１１ fin";
    let (_e, _s, j, r) = run(input);
    assert_eq!(r.status, Status::Complete, "{:?}", r.warnings);
    let f = &r.findings[0];
    let slice = &input[f.start_utf8 as usize..f.end_utf8 as usize];
    assert!(slice.starts_with('４'));
    assert_eq!(
        f.start_utf16 as usize,
        input[..f.start_utf8 as usize].encode_utf16().count()
    );
    assert_eq!(
        f.end_utf16 as usize,
        input[..f.end_utf8 as usize].encode_utf16().count()
    );
    assert_eq!(
        j.read_redacted_text().unwrap(),
        "😀 e\u{301}: [REDACTED_PAYMENT_CARD] fin"
    );
}
#[test]
fn invalid_encodings_limits_and_ownership_are_rejected() {
    let e = GuardEngine::new(Limits::default()).unwrap();
    assert!(matches!(
        e.capture_utf8(&[0xff]),
        Err(Error::InvalidEncoding)
    ));
    assert!(matches!(
        e.capture_utf16(&[0xd800]),
        Err(Error::InvalidEncoding)
    ));
    let snapshots = (0..8)
        .map(|_| e.capture_text("x").unwrap())
        .collect::<Vec<_>>();
    assert!(matches!(e.capture_text("x"), Err(Error::ResourceLimit)));
    snapshots[0].release();
    let s = e.capture_text("safe").unwrap();
    let other = GuardEngine::new(Limits::default()).unwrap();
    assert!(matches!(
        other.start_text(&s, other.validate_policy(Policy::default()).unwrap()),
        Err(Error::InvalidReference)
    ));
    s.release();
    assert!(matches!(
        e.start_text(&s, e.validate_policy(Policy::default()).unwrap()),
        Err(Error::ReleasedReference)
    ));
    wait(e.close());
    wait(other.close());
}
#[test]
fn incomplete_scan_never_releases_artifact() {
    let (_e, _s, j, r) = run("4111111111111111\n-----BEGIN PRIVATE KEY-----\ntruncated");
    assert_eq!(r.status, Status::Incomplete);
    assert_eq!(r.action, Action::NeedsReview);
    assert_eq!(
        j.read_redacted_text().unwrap_err(),
        Error::ArtifactUnavailable
    );
    assert!(
        r.coverage
            .iter()
            .any(|c| c.reason.as_deref() == Some("unterminatedPrivateKey"))
    );
}
#[test]
fn policy_validation_and_scoped_allowlists() {
    let e = GuardEngine::new(Limits::default()).unwrap();
    let mut p = Policy::default();
    p.rules[0].on_unavailable = Unavailable::RecordWarning;
    assert!(matches!(e.validate_policy(p), Err(Error::InvalidPolicy)));
    let mut p = Policy::default();
    p.rules[0].allowlist = vec!["4111111111111111".into()];
    p.rules.push(Rule {
        id: "custom".into(),
        detector: Detector::CustomRegex,
        required: true,
        on_match: Action::Block,
        on_unavailable: Unavailable::Block,
        pattern: Some("4111111111111111".into()),
        allowlist: vec![],
    });
    let s = e.capture_text("4111111111111111").unwrap();
    let j = e.start_text(&s, e.validate_policy(p).unwrap()).unwrap();
    let r = wait(j.completion()).unwrap();
    assert_eq!(r.action, Action::Block);
    assert_eq!(r.findings.len(), 1);
    assert_eq!(r.findings[0].rule_id, "custom");
    assert!(j.read_redacted_text().is_err());
    wait(e.close());
}
#[test]
fn snapshot_is_immutable_and_diagnostics_are_content_free() {
    let e = GuardEngine::new(Limits::default()).unwrap();
    let mut input = String::from("4111111111111111");
    let s = e.capture_text(&input).unwrap();
    input.clear();
    let mut policy = Policy {
        id: "synthetic-policy-label".into(),
        version: "synthetic-version-label".into(),
        ..Policy::default()
    };
    policy.rules[0].id = "synthetic-rule-label".into();
    let j = e
        .start_text(&s, e.validate_policy(policy).unwrap())
        .unwrap();
    let result = wait(j.completion()).unwrap();
    assert_eq!(result.findings.len(), 1);
    // Results deliberately echo caller labels; diagnostics must not copy them.
    assert_eq!(result.policy_id, "synthetic-policy-label");
    assert_eq!(result.policy_version, "synthetic-version-label");
    assert_eq!(result.findings[0].rule_id, "synthetic-rule-label");
    let json = serde_json::to_string(&e.diagnostics()).unwrap();
    assert!(!json.contains("4111"));
    assert!(!json.contains(s.id()));
    assert!(!json.contains("synthetic-"));
    wait(e.close());
    assert_eq!(j.read_redacted_text().unwrap_err(), Error::Closed);
    assert!(matches!(e.capture_text("x"), Err(Error::Closed)));
}
#[test]
fn cancel_and_close_races_have_one_terminal_result() {
    for _ in 0..20 {
        let e = GuardEngine::new(Limits::default()).unwrap();
        let s = e.capture_text(&"x".repeat(250_000)).unwrap();
        let j = e
            .start_text(&s, e.validate_policy(Policy::default()).unwrap())
            .unwrap();
        let ack = j.cancel();
        let r = wait(j.completion()).unwrap();
        if ack == CancelAck::Requested {
            assert_eq!(r.status, Status::Canceled);
            assert!(j.read_redacted_text().is_err());
        }
        assert_eq!(wait(j.completion()).unwrap().status, r.status);
        wait(e.close());
    }
}
#[test]
fn finding_limit_holds_artifact() {
    let e = GuardEngine::new(Limits {
        max_findings: 1,
        ..Limits::default()
    })
    .unwrap();
    let s = e
        .capture_text("4111111111111111 and 4111111111111111")
        .unwrap();
    let j = e
        .start_text(&s, e.validate_policy(Policy::default()).unwrap())
        .unwrap();
    assert_eq!(wait(j.completion()).unwrap().status, Status::Incomplete);
    assert!(j.read_redacted_text().is_err());
    wait(e.close());
}
proptest::proptest! {
    #[test] fn untouched_unicode_is_preserved(prefix in "[a-z😀é]{0,40}",suffix in "[a-z😀é]{0,40}"){
        let text=format!("{prefix} 4111111111111111 {suffix}");let (_e,_s,j,r)=run(&text);
        proptest::prop_assert_eq!(r.status,Status::Complete);proptest::prop_assert_eq!(j.read_redacted_text().unwrap(),format!("{prefix} [REDACTED_PAYMENT_CARD] {suffix}"));
    }
}

#[test]
fn custom_ranges_expand_to_original_graphemes() {
    let e = GuardEngine::new(Limits::default()).unwrap();
    let p = Policy {
        id: "grapheme".into(),
        version: "1".into(),
        rules: vec![Rule {
            id: "custom".into(),
            detector: Detector::CustomRegex,
            required: true,
            on_match: Action::Redact,
            on_unavailable: Unavailable::NeedsReview,
            pattern: Some("e".into()),
            allowlist: vec![],
        }],
    };
    let s = e.capture_text("e\u{301}x").unwrap();
    let j = e.start_text(&s, e.validate_policy(p).unwrap()).unwrap();
    let r = wait(j.completion()).unwrap();
    assert_eq!(r.findings[0].end_utf8, 3);
    assert_eq!(r.findings[0].end_utf16, 2);
    assert_eq!(j.read_redacted_text().unwrap(), "[REDACTED_CUSTOM]x");
    wait(e.close());
}
#[test]
fn retained_jobs_are_bounded_and_release_restores_admission() {
    let e = GuardEngine::new(Limits::default()).unwrap();
    let p = e.validate_policy(Policy::default()).unwrap();
    let s = e.capture_text("ordinary").unwrap();
    let mut jobs = Vec::new();
    for _ in 0..64 {
        let j = e.start_text(&s, p.clone()).unwrap();
        wait(j.completion()).unwrap();
        jobs.push(j);
    }
    assert!(matches!(
        e.start_text(&s, p.clone()),
        Err(Error::ResourceLimit)
    ));
    jobs[0].release();
    let j = e.start_text(&s, p).unwrap();
    assert_eq!(wait(j.completion()).unwrap().status, Status::Complete);
    wait(e.close());
}

#[test]
fn many_original_findings_preserve_unicode_offsets_and_untouched_text() {
    let engine = GuardEngine::new(Limits {
        // The assertion concerns exact behavior, not producer-host scheduling.
        deadline_ms: 60_000,
        ..Limits::default()
    })
    .unwrap();
    let prefix = format!("😀{} ", "x".repeat(65_000));
    let count = 1024;
    let input = format!("{prefix}{}", "e\u{301} ".repeat(count));
    let snapshot = engine.capture_text(&input).unwrap();
    let policy = engine
        .validate_policy(Policy {
            id: "manyOriginalFindings".into(),
            version: "1".into(),
            rules: vec![Rule {
                id: "custom".into(),
                detector: Detector::CustomRegex,
                required: true,
                on_match: Action::Redact,
                on_unavailable: Unavailable::NeedsReview,
                pattern: Some("e".into()),
                allowlist: vec![],
            }],
        })
        .unwrap();
    let job = engine.start_text(&snapshot, policy).unwrap();
    let result = wait(job.completion()).unwrap();
    assert_eq!(result.status, Status::Complete);
    assert_eq!(result.findings.len(), count);
    for (index, finding) in result.findings.iter().enumerate() {
        assert_eq!(finding.start_utf8 as usize, prefix.len() + 4 * index);
        assert_eq!(finding.end_utf8 - finding.start_utf8, 3);
        assert_eq!(
            finding.start_utf16 as usize,
            prefix.encode_utf16().count() + 3 * index
        );
        assert_eq!(finding.end_utf16 - finding.start_utf16, 2);
    }
    assert_eq!(
        job.read_redacted_text().unwrap(),
        format!("{prefix}{}", "[REDACTED_CUSTOM] ".repeat(count))
    );
    job.release();
    snapshot.release();
    wait(engine.close());
}
