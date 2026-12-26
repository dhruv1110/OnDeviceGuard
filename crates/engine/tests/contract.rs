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

#[test]
fn pinned_pack_contract() {
    #[derive(serde::Deserialize)]
    struct Case {
        id: String,
        pack: String,
        text: String,
        status: Status,
        action: Action,
        detectors: Vec<String>,
        redacted: Option<String>,
    }
    #[derive(serde::Deserialize)]
    struct Corpus {
        cases: Vec<Case>,
    }
    let corpus: Corpus = serde_json::from_str(include_str!("data/contract-v2.json")).unwrap();
    let e = GuardEngine::new(Limits::default()).unwrap();
    for c in corpus.cases {
        let session = e.text_session(&[&c.pack]).unwrap();
        let job = session.start(&c.text).unwrap();
        let r = wait(job.report()).unwrap();
        assert_eq!((r.status, r.action), (c.status, c.action), "{}", c.id);
        assert_eq!(r.can_submit(), c.action == Action::Allow, "{}", c.id);
        assert_eq!(
            r.findings.iter().map(|f| &f.detector).collect::<Vec<_>>(),
            c.detectors.iter().collect::<Vec<_>>(),
            "{}",
            c.id
        );
        let wire = wait(job.report_json()).unwrap();
        assert!(!wire.contains(&c.text));
        let report: serde_json::Value = serde_json::from_str(&wire).unwrap();
        assert_eq!(report["schemaVersion"], 2);
        assert_eq!(report["canSubmit"], r.can_submit());
        assert_eq!(job.read_redacted_text().ok(), c.redacted, "{}", c.id);
        job.release();
    }
    wait(e.close());
}

#[test]
fn form_handoff_requires_every_field_and_releases_jobs() {
    use std::collections::BTreeMap;
    let engine = GuardEngine::new(Limits::default()).unwrap();
    let session = engine.text_session(&[packs::ids::CONTACT_ALL_V1]).unwrap();
    let mut fields = BTreeMap::from([
        ("subject".to_owned(), "Order 42".to_owned()),
        ("text".to_owned(), "Ready".to_owned()),
    ]);
    let expected = fields.keys().cloned().collect();
    assert_eq!(
        wait(session.submit_fields(&fields, Some(&expected), |captured| {
            assert_eq!(engine.diagnostics().unreleased_jobs, 0);
            captured == &fields
        }))
        .unwrap(),
        Some(true)
    );
    fields.insert("text".into(), "demo@example.invalid".into());
    assert_eq!(
        wait(session.submit_fields(&fields, None, |_| true)).unwrap(),
        None
    );
    let before = engine.diagnostics().completed_evaluations;
    fields.remove("text");
    assert_eq!(
        wait(session.submit_fields(&fields, Some(&expected), |_| true)).unwrap(),
        None
    );
    fields.insert("other".into(), "Ready".into());
    assert_eq!(
        wait(session.submit_fields(&fields, Some(&expected), |_| true)).unwrap(),
        None
    );
    for invalid in [
        BTreeMap::new(),
        BTreeMap::from([("😀".repeat(33), "value".into())]),
        (0..513).map(|i| (i.to_string(), String::new())).collect(),
        (0..5)
            .map(|i| (i.to_string(), "😀".repeat(65536)))
            .collect(),
    ] {
        assert!(matches!(
            wait(session.submit_fields(&invalid, None, |_| panic!())),
            Err(Error::ResourceLimit)
        ));
    }
    assert_eq!(engine.diagnostics().completed_evaluations, before);
    assert_eq!(engine.diagnostics().unreleased_jobs, 0);
    wait(engine.close());
    assert!(wait(session.submit_fields(&fields, None, |_| panic!())).is_err());
}

#[test]
fn every_pack_compiles_and_extending_is_explicit() {
    let e = GuardEngine::new(Limits::default()).unwrap();
    let inventory = packs::catalog_json().unwrap();
    let catalog: serde_json::Value = serde_json::from_str(&inventory).unwrap();
    // "pattern" is also a public algorithm name. Only the regex field is private.
    for detector in catalog["detectors"].as_array().unwrap() {
        assert!(!detector.as_object().unwrap().contains_key("pattern"));
    }
    for item in catalog["packs"].as_array().unwrap() {
        e.text_session(&[item["id"].as_str().unwrap()]).unwrap();
    }
    let session = e.text_session(&[packs::ids::CONTACT_ALL_V1]).unwrap();
    assert_eq!(wait(session.submit("hello", str::len)).unwrap(), Some(5));
    assert_eq!(
        wait(session.submit("demo@example.invalid", str::len)).unwrap(),
        None
    );
    assert!(e.text_session(&["contact.all@v999"]).is_err());
    wait(e.close());
}

#[test]
fn invalid_graphs_and_weakened_mandatory_rules_are_rejected() {
    let base = serde_json::json!({"schemaVersion":2,"id":"demo","version":"1","packs":["contact.all@v1"],"mandatory":["identity.india@v1"]});
    for patch in [
        serde_json::json!({"exclude":["indiaPan@v1"]}),
        serde_json::json!({"overrides":[{"detector":"indiaAadhaar@v1","onMatch":"warn"}]}),
        serde_json::json!({"packs":["contact.all"]}),
        serde_json::json!({"schemaVersion":4}),
        serde_json::json!({"packs":["org.example.demo@v1"],"definitions":[{"id":"org.example.demo@v1","includes":["org.example.demo@v1"]}]}),
        serde_json::json!({"definitions":[{"id":"org.example.demo@v1","includes":["contact.all@v1"]}]}),
        serde_json::json!({"packs":["org.example.demo@v1"],"definitions":[{"id":"org.example.demo@v1","rules":[{"id":"zero","detector":"customRegex@v1","required":true,"onMatch":"block","onUnavailable":"needsReview","pattern":"a*"}]}]}),
    ] {
        let mut doc = base.clone();
        doc.as_object_mut()
            .unwrap()
            .extend(patch.as_object().unwrap().clone());
        assert!(ExecutionPlan::from_json(&doc.to_string()).is_err());
    }
}

#[test]
fn private_rules_are_local_and_reuse_does_not_merge_decisions() {
    let e = GuardEngine::new(Limits::default()).unwrap();
    let doc = serde_json::json!({"schemaVersion":2,"id":"support","version":"1","packs":["org.example.demo@v1"],"definitions":[{
    "id":"org.example.demo@v1","includes":["contact.email@v1","contact.email@v1"],
    "rules":[
        {"id":"extra","detector":"emailAddress@v1","required":true,"onMatch":"block","onUnavailable":"needsReview"},
        {"id":"ticket","detector":"customRegex@v1","pattern":"TEST-[0-9]{4}","required":true,"onMatch":"redact","onUnavailable":"needsReview"}
    ]}]});
    let plan = e.compile_plan(&doc.to_string()).unwrap();
    assert!(!plan.describe().contains("TEST-"));
    assert_eq!(plan.pack_ids().len(), 2);
    let session = e.text_session_from_json(&doc.to_string()).unwrap();
    let job = session.start("demo@example.invalid").unwrap();
    let r = wait(job.report()).unwrap();
    assert_eq!(r.action, Action::Block);
    assert_eq!(r.findings.len(), 2);
    assert!(!r.can_submit());
    assert!(job.read_redacted_text().is_err());
    job.release();
    assert!(
        wait(session.submit("TEST-1234", str::len))
            .unwrap()
            .is_none()
    );
    wait(e.close());
}

#[test]
fn synthetic_provider_shapes_through_combined_pack() {
    let e = GuardEngine::new(Limits::default()).unwrap();
    let session = e.text_session(&[packs::ids::CREDENTIALS_ALL_V1]).unwrap();
    for (detector, prefix, count, suffix) in [
        ("githubApp", "ghs_", 36, ""),
        ("gitlabToken", "glpat-", 20, ""),
        ("awsAccessKeyId", "AKIA", 16, ""),
        ("googleApiKey", "AIza", 35, ""),
        ("azureStorage", "AccountKey=", 86, "=="),
        ("stripeKey", "sk_test_", 24, ""),
        ("openAiKey", "sk-proj-", 30, ""),
        ("anthropicKey", "sk-ant-api03-", 32, ""),
        ("huggingFaceToken", "hf_", 32, ""),
        ("slackToken", "xoxb-", 32, ""),
        (
            "discordWebhook",
            "https://discord.com/api/webhooks/111111111111111111/",
            42,
            "",
        ),
        ("twilioKeyId", "SK", 32, ""),
        ("sendgridKey", "SG.AAAAAAAAAAAAAAAAAAAAAA.", 43, ""),
        ("npmToken", "npm_", 36, ""),
        ("pypiToken", "pypi-AgEIcHlwaS5vcmc", 42, ""),
        ("dockerToken", "dckr_pat_", 32, ""),
        ("terraformToken", "AAAAAAAAAAAAAA.atlasv1.", 36, ""),
        ("vercelToken", "vcp_", 24, ""),
        ("cloudflareToken", "CF_API_TOKEN=", 40, ""),
        ("datadogKey", "DD_API_KEY=", 32, ""),
        ("sentryToken", "sntrys_", 36, ""),
        ("jwt", "eyJDEMO.EXAMPLE.", 24, ""),
    ] {
        let job = session
            .start(&format!("{prefix}{}{suffix}", "A".repeat(count)))
            .unwrap();
        let report = wait(job.report()).unwrap();
        assert_eq!(report.status, Status::Complete, "{detector}");
        assert!(
            report
                .findings
                .iter()
                .any(|f| f.detector == format!("{detector}@v1")),
            "{detector}"
        );
        assert!(!report.can_submit());
        job.release();
    }
    wait(e.close());
}

#[test]
fn detailed_errors_report_content_free_reason_tokens() {
    let bad_limits = Limits {
        deadline_ms: 0,
        ..Limits::default()
    };
    let err = bad_limits.validate_detailed().unwrap_err();
    assert_eq!(err.kind, Error::InvalidConfiguration);
    assert_eq!(err.reason, Some("deadlineMsOutOfRange"));

    let engine = GuardEngine::new_with_options(
        Limits::default(),
        EngineOptions {
            show_developer_notice: false,
        },
    )
    .unwrap();

    // Verify regex error reason never leaks pattern text
    let sentinel = "SECRET_PATTERN_SENTINEL_12345";
    let policy = Policy {
        id: "RULE_SENTINEL".into(),
        version: "1".into(),
        rules: vec![Rule {
            id: "r1".into(),
            detector: Detector::CustomRegex,
            required: true,
            on_match: Action::Block,
            on_unavailable: Unavailable::NeedsReview,
            pattern: Some(format!("(?:{sentinel})*")),
            allowlist: vec![],
        }],
    };
    let err = engine.validate_policy_detailed(policy).err().unwrap();
    assert_eq!(err.kind, Error::InvalidRegex);
    assert_eq!(err.reason, Some("regexMatchesEmptyString"));
    let rendered = format!("{err} {err:?}");
    assert!(!rendered.contains(sentinel));
    assert!(!rendered.contains("RULE_SENTINEL"));

    // Verify policy pack compilation reason tokens
    let err = engine
        .compile_plan_detailed(r#"{"schemaVersion":99,"id":"x","version":"1","packs":[]}"#)
        .err()
        .unwrap();
    assert_eq!(err.kind, Error::UnsupportedCapability);
    assert_eq!(err.reason, Some("unsupportedSchemaVersion"));

    let err = engine
        .compile_plan_detailed(
            r#"{"schemaVersion":2,"id":"x","version":"1","mandatory":["contact.email@v1"],"packs":[],"exclude":["emailAddress@v1"]}"#,
        )
        .err()
        .unwrap();
    assert_eq!(err.kind, Error::InvalidPolicy);
    assert_eq!(err.reason, Some("mandatoryRuleCannotBeExcluded"));

    wait(engine.close());
}

#[test]
fn text_session_redact_and_submit_async_preserve_fail_closed_contract() {
    let engine = GuardEngine::new(Limits::default()).unwrap();
    let session = engine
        .text_session(&[
            packs::ids::CONTACT_EMAIL_V1,
            packs::ids::FINANCIAL_PAYMENT_CARDS_V1,
        ])
        .unwrap();

    let hit = wait(session.redact("Reach demo@example.invalid")).unwrap();
    assert_eq!(hit.report.status, Status::Complete);
    assert_eq!(hit.report.action, Action::Redact);
    assert_eq!(
        hit.redacted_text.as_deref(),
        Some("Reach [REDACTED_EMAIL_ADDRESS]")
    );

    let clean = wait(session.redact("No secrets here")).unwrap();
    assert_eq!(clean.report.status, Status::Complete);
    assert_eq!(clean.report.action, Action::Allow);
    assert!(clean.redacted_text.is_none());

    let submitted =
        wait(session.submit_async(
            "Order 42",
            |checked| async move { format!("sent:{checked}") },
        ))
        .unwrap();
    assert_eq!(submitted.as_deref(), Some("sent:Order 42"));

    let held = wait(session.submit_async("demo@example.invalid", |_| async { "sent" })).unwrap();
    assert!(held.is_none());

    wait(engine.close());

    let diag = engine.diagnostics();
    assert_eq!(diag.schema_version, 2);
    assert_eq!(diag.completed_evaluations, 4);
    assert_eq!(diag.unreleased_jobs, 0);
    assert_eq!(diag.queued_jobs, 0);
    assert!(diag.closing);
}

#[test]
fn normalize_allowlist_term_matches_identifier_view() {
    assert_eq!(
        normalize_allowlist_term("de\u{200b}89 3704").unwrap(),
        "DE89 3704"
    );
    assert_eq!(normalize_allowlist_term(""), Err(Error::InvalidPolicy));
    assert_eq!(
        normalize_allowlist_term("\u{200b}\u{feff}"),
        Err(Error::InvalidPolicy)
    );
}
