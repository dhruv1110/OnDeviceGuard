use ondevice_guard_core::*;
use proptest::prelude::*;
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
        assert!(Instant::now() < deadline, "completion timed out");
        if !signal.awake.load(Ordering::Acquire) {
            std::thread::park_timeout(Duration::from_millis(10));
        }
    }
}

fn stream_bytes(
    engine: &GuardEngine,
    plan: Arc<ExecutionPlan>,
    config: StreamConfig,
    input: &str,
    chunk_bytes: usize,
) -> (String, StreamFinal) {
    let session = engine.start_stream(plan, config).unwrap();
    let mut emitted = String::new();
    let raw = input.as_bytes();
    let mut i = 0;
    while i < raw.len() {
        let end = (i + chunk_bytes).min(raw.len());
        match session.push_utf8(&raw[i..end]).unwrap() {
            StreamStep::Emit { text, .. } => emitted.push_str(&text),
            StreamStep::Held { .. } => break,
        }
        i = end;
    }
    let fin = session.finish().unwrap();
    emitted.push_str(&fin.emitted_text);
    session.release();
    (emitted, fin)
}

fn single_shot_plan(
    engine: &GuardEngine,
    plan: Arc<ExecutionPlan>,
    input: &str,
) -> (EvaluationResult<String>, Option<String>) {
    let snap = engine.capture_text(input).unwrap();
    let job = engine.start_plan(&snap, plan).unwrap();
    let report = wait(job.report()).unwrap();
    let redacted = job.read_redacted_text().ok();
    job.release();
    snap.release();
    (report, redacted)
}

#[derive(serde::Deserialize)]
struct V1Corpus {
    cases: Vec<V1Case>,
}
#[derive(serde::Deserialize)]
struct V1Case {
    id: String,
    text: String,
    status: Status,
    action: Action,
    detectors: Vec<Detector>,
    redacted: Option<String>,
}

#[test]
fn contract_v1_streaming_equivalence_across_byte_and_token_splits() {
    let corpus: V1Corpus = serde_json::from_str(include_str!("data/contract-v1.json")).unwrap();
    let engine = GuardEngine::new(Limits {
        deadline_ms: 60_000,
        ..Limits::default()
    })
    .unwrap();
    let plan = engine
        .validate_policy(Policy::default())
        .unwrap()
        .execution_plan();

    for case in corpus.cases {
        for chunk_bytes in [1usize, 2, 3, 5, 13, 64] {
            // Model A: RedactInStream
            let cfg = StreamConfig {
                per_push_deadline_ms: 60_000,
                ..StreamConfig::default_for_plan(&plan)
            };
            let (emitted, fin) = stream_bytes(&engine, plan.clone(), cfg, &case.text, chunk_bytes);
            assert_eq!(
                (fin.report.status, fin.report.action),
                (case.status, case.action),
                "v1 RedactInStream case={} chunk={}",
                case.id,
                chunk_bytes
            );
            let mut actual: Vec<_> = fin
                .report
                .findings
                .iter()
                .map(|f| f.detector.strip_suffix("@v1").unwrap_or(&f.detector))
                .collect();
            actual.sort();
            let mut expected: Vec<_> = case.detectors.iter().map(|d| d.id()).collect();
            expected.sort();
            assert_eq!(actual, expected, "v1 detectors case={}", case.id);
            if case.status == Status::Complete && case.action == Action::Redact {
                assert!(!fin.held, "case={}", case.id);
                assert_eq!(
                    emitted,
                    case.redacted.as_deref().unwrap(),
                    "v1 redacted case={} chunk={}",
                    case.id,
                    chunk_bytes
                );
            } else if case.status == Status::Complete && case.action == Action::Allow {
                assert!(!fin.held, "case={}", case.id);
                assert_eq!(emitted, case.text, "v1 allow case={}", case.id);
            } else {
                assert!(fin.held, "v1 must hold case={}", case.id);
            }

            // Model B: HoldOnMatch
            let hold_cfg = StreamConfig {
                emit_mode: StreamEmitMode::HoldOnMatch,
                per_push_deadline_ms: 60_000,
                ..StreamConfig::default_for_plan(&plan)
            };
            let (hold_emitted, hold_fin) =
                stream_bytes(&engine, plan.clone(), hold_cfg, &case.text, chunk_bytes);
            if case.status == Status::Complete && case.action == Action::Allow {
                assert!(!hold_fin.held, "HoldOnMatch allow case={}", case.id);
                assert_eq!(hold_emitted, case.text);
            } else {
                assert!(hold_fin.held, "HoldOnMatch must hold case={}", case.id);
                assert!(
                    !hold_emitted.contains("[REDACTED_"),
                    "HoldOnMatch must never emit redacted placeholder case={}",
                    case.id
                );
            }
        }
    }
    assert_eq!(engine.diagnostics().retained_input_bytes, 0);
    wait(engine.close());
}

#[derive(serde::Deserialize)]
struct V2Corpus {
    cases: Vec<V2Case>,
}
#[derive(serde::Deserialize)]
struct V2Case {
    id: String,
    pack: String,
    text: String,
    status: Status,
    action: Action,
    detectors: Vec<String>,
    redacted: Option<String>,
}

#[test]
fn contract_v2_streaming_equivalence_across_all_packs() {
    let corpus: V2Corpus = serde_json::from_str(include_str!("data/contract-v2.json")).unwrap();
    let engine = GuardEngine::new(Limits {
        deadline_ms: 60_000,
        ..Limits::default()
    })
    .unwrap();

    for case in corpus.cases {
        let doc = serde_json::json!({
            "schemaVersion": 2,
            "id": "stream-v2",
            "version": "1",
            "packs": [case.pack],
        })
        .to_string();
        let plan = engine.compile_plan(&doc).unwrap();
        for chunk_bytes in [1usize, 3, 7, 19] {
            let cfg = StreamConfig {
                per_push_deadline_ms: 60_000,
                ..StreamConfig::default_for_plan(&plan)
            };
            let (emitted, fin) = stream_bytes(&engine, plan.clone(), cfg, &case.text, chunk_bytes);
            assert_eq!(
                (fin.report.status, fin.report.action),
                (case.status, case.action),
                "v2 case={} chunk={}",
                case.id,
                chunk_bytes
            );
            let actual: Vec<_> = fin.report.findings.iter().map(|f| &f.detector).collect();
            let expected: Vec<_> = case.detectors.iter().collect();
            assert_eq!(
                actual, expected,
                "v2 detectors case={} chunk={}",
                case.id, chunk_bytes
            );
            if let Some(expected_redacted) = &case.redacted {
                assert!(!fin.held, "v2 case={}", case.id);
                assert_eq!(
                    &emitted, expected_redacted,
                    "v2 redacted case={} chunk={}",
                    case.id, chunk_bytes
                );
            } else if case.status == Status::Complete && case.action == Action::Allow {
                assert!(!fin.held);
                assert_eq!(emitted, case.text);
            } else {
                assert!(fin.held, "v2 must hold case={}", case.id);
            }
        }
    }
    assert_eq!(engine.diagnostics().retained_input_bytes, 0);
    wait(engine.close());
}

#[test]
fn adversarial_invisible_padding_nfkc_and_long_whitespace_never_leak() {
    let engine = GuardEngine::new(Limits {
        deadline_ms: 60_000,
        ..Limits::default()
    })
    .unwrap();

    // 1. 50 zero-width spaces inside a payment card (166 original bytes -> 16 norm bytes)
    let baseline = engine
        .compile_plan(
            &serde_json::json!({
                "schemaVersion": 2,
                "id": "adv",
                "version": "1",
                "packs": [
                    packs::ids::PRIVACY_EXTENDED_V1,
                    packs::ids::CONTEXTUAL_LABELED_SECRETS_V1
                ]
            })
            .to_string(),
        )
        .unwrap();

    let zwsp_card = format!("Card 4111{}111111111111 end", "\u{200B}".repeat(50));
    let bold_card = "Card 𝟒𝟏𝟏𝟏 𝟏𝟏𝟏𝟏 𝟏𝟏𝟏𝟏 𝟏𝟏𝟏𝟏 end".to_string();
    let long_ws_ssn = format!("SSN{}123456789 end", " ".repeat(200));
    let long_ws_assign = format!("password{}= topsecretval end", " ".repeat(200));
    let long_ws_auth = format!(
        "Authorization:{}Bearer{}tok_demo_secret_12345 end",
        " ".repeat(120),
        " ".repeat(120)
    );
    let long_jwt = format!(
        "tok eyJ{}.{}.{} end",
        "A".repeat(400),
        "B".repeat(500),
        "C".repeat(400)
    );
    let long_db_uri = format!(
        "postgres://{}:{}@db.example.invalid/app end",
        "u".repeat(300),
        "p".repeat(300)
    );
    let long_pypi = format!("pypi-AgEIcHlwaS5vcmc{} end", "A".repeat(512));

    for (label, input, secret_needle) in [
        ("zwsp_card", zwsp_card, "4111"),
        ("bold_card", bold_card, "𝟒𝟏𝟏𝟏"),
        ("long_ws_ssn", long_ws_ssn, "123456789"),
        ("long_ws_assign", long_ws_assign, "topsecretval"),
        ("long_ws_auth", long_ws_auth, "tok_demo_secret_12345"),
        ("long_jwt", long_jwt, "eyJ"),
        ("long_db_uri", long_db_uri, &"p".repeat(50)),
        ("long_pypi", long_pypi, "pypi-AgEIcHlwaS5vcmc"),
    ] {
        let (single_rep, single_red) = single_shot_plan(&engine, baseline.clone(), &input);
        assert_eq!(single_rep.status, Status::Complete, "{label}");
        assert_eq!(single_rep.action, Action::Redact, "{label}");

        let cfg = StreamConfig {
            per_push_deadline_ms: 60_000,
            ..StreamConfig::default_for_plan(&baseline)
        };
        for chunk_bytes in [1usize, 4, 17] {
            let (emitted, fin) = stream_bytes(&engine, baseline.clone(), cfg, &input, chunk_bytes);
            assert_eq!(
                fin.report.status,
                Status::Complete,
                "{label} chunk={chunk_bytes}"
            );
            assert_eq!(
                fin.report.action,
                Action::Redact,
                "{label} chunk={chunk_bytes}"
            );
            assert!(
                !emitted.contains(secret_needle),
                "LEAKED {label} chunk={chunk_bytes}"
            );
            assert_eq!(
                Some(emitted),
                single_red,
                "mismatch vs single-shot {label} chunk={chunk_bytes}"
            );
        }
    }

    // Excessive invisible run (> max_invisible_run_bytes = 256) must fail closed.
    let too_many_zwsp = format!("4111{}111111111111", "\u{200B}".repeat(100)); // 300B > 256B
    let (_, fin) = stream_bytes(
        &engine,
        baseline.clone(),
        StreamConfig::default_for_plan(&baseline),
        &too_many_zwsp,
        7,
    );
    assert!(fin.held);
    assert_eq!(fin.report.status, Status::Incomplete);
    assert_eq!(fin.report.action, Action::NeedsReview);

    wait(engine.close());
}

#[test]
fn tentative_tail_matches_do_not_falsify_boundaries_allowlists_or_placeholders() {
    let engine = GuardEngine::new(Limits {
        deadline_ms: 60_000,
        ..Limits::default()
    })
    .unwrap();

    // 1. 20-digit number split after 16 Luhn-valid digits must remain Allow (not Held!).
    let base = engine
        .validate_policy(Policy::default())
        .unwrap()
        .execution_plan();
    let cfg = StreamConfig {
        emit_mode: StreamEmitMode::HoldOnMatch,
        ..StreamConfig::default_for_plan(&base)
    };
    let session = engine.start_stream(base.clone(), cfg).unwrap();
    let mut out = String::new();
    for chunk in ["Ref ", "4111111111111111", "9999", " ok"] {
        match session.push_text(chunk).unwrap() {
            StreamStep::Emit { text, .. } => out.push_str(&text),
            StreamStep::Held { .. } => panic!("false hold on 20-digit non-card"),
        }
    }
    let fin = session.finish().unwrap();
    out.push_str(&fin.emitted_text);
    assert!(!fin.held);
    assert_eq!(fin.report.action, Action::Allow);
    assert_eq!(out, "Ref 41111111111111119999 ok");
    session.release();

    // 2. Allowlisted OpenAI key split mid-token must remain Allow.
    let full_key = "sk-proj-testkey12345678901234567890";
    let allow_doc = serde_json::json!({
        "schemaVersion": 2,
        "id": "allow",
        "version": "1",
        "packs": ["org.example.allow@v1"],
        "definitions": [{
            "id": "org.example.allow@v1",
            "rules": [{
                "id": "openai",
                "detector": "openAiKey@v1",
                "required": true,
                "onMatch": "block",
                "onUnavailable": "needsReview",
                "allowlist": [full_key]
            }]
        }]
    })
    .to_string();
    let allow_plan = engine.compile_plan(&allow_doc).unwrap();
    let (out, fin) = stream_bytes(
        &engine,
        allow_plan,
        StreamConfig::default(),
        &format!("Key {full_key} ok"),
        10,
    );
    assert!(!fin.held);
    assert_eq!(fin.report.action, Action::Allow);
    assert_eq!(out, format!("Key {full_key} ok"));

    // 3. Labeled placeholder "changeme" split as "password=change" + "me " must remain Allow.
    let assign_plan = engine
        .compile_plan(
            &serde_json::json!({
                "schemaVersion": 2,
                "id": "assign",
                "version": "1",
                "packs": [packs::ids::CONTEXTUAL_LABELED_SECRETS_V1]
            })
            .to_string(),
        )
        .unwrap();
    let session = engine
        .start_stream(
            assign_plan,
            StreamConfig {
                emit_mode: StreamEmitMode::HoldOnMatch,
                ..StreamConfig::default()
            },
        )
        .unwrap();
    let mut out = String::new();
    for chunk in ["password=change", "me", " done"] {
        match session.push_text(chunk).unwrap() {
            StreamStep::Emit { text, .. } => out.push_str(&text),
            StreamStep::Held { .. } => panic!("false hold on placeholder"),
        }
    }
    let fin = session.finish().unwrap();
    out.push_str(&fin.emitted_text);
    assert!(!fin.held);
    assert_eq!(fin.report.action, Action::Allow);
    assert_eq!(out, "password=changeme done");
    session.release();

    // 4. Overlong invalid email (>254B) must not spuriously match a 254B prefix.
    let email_plan = engine
        .compile_plan(
            &serde_json::json!({
                "schemaVersion": 2,
                "id": "email",
                "version": "1",
                "packs": [packs::ids::CONTACT_EMAIL_V1]
            })
            .to_string(),
        )
        .unwrap();
    let overlong_email = format!("{}@{}.com ok", "a".repeat(60), "b".repeat(220));
    let (out, fin) = stream_bytes(
        &engine,
        email_plan,
        StreamConfig::default(),
        &overlong_email,
        7,
    );
    assert!(!fin.held);
    assert_eq!(fin.report.action, Action::Allow);
    assert_eq!(out, overlong_email);

    wait(engine.close());
}

#[test]
fn streaming_pem_60kb_runs_in_linear_time_without_leakage() {
    let under_sanitizer =
        std::env::var_os("TSAN_OPTIONS").is_some() || std::env::var_os("ASAN_OPTIONS").is_some();
    let engine = GuardEngine::new(Limits::default()).unwrap();
    let plan = engine
        .validate_policy(Policy::default())
        .unwrap()
        .execution_plan();
    let mut cfg = StreamConfig::default_for_plan(&plan);
    if under_sanitizer {
        cfg.per_push_deadline_ms = 60_000;
    }
    let body = "QUJDREVGR0hJSktMTU5PUFFSU1RVVldYWVowMTIzNDU2Nzg5+/==\n".repeat(1_100); // ~58 KiB
    let input =
        format!("prefix\n-----BEGIN PRIVATE KEY-----\n{body}-----END PRIVATE KEY-----\nsuffix");
    let started = Instant::now();
    let (emitted, fin) = stream_bytes(&engine, plan.clone(), cfg, &input, 16);
    let elapsed = started.elapsed();
    assert!(!fin.held);
    assert_eq!(fin.report.status, Status::Complete);
    assert_eq!(fin.report.action, Action::Redact);
    assert_eq!(emitted, "prefix\n[REDACTED_PRIVATE_KEY]\nsuffix");
    let max_duration = if under_sanitizer {
        Duration::from_secs(30)
    } else {
        Duration::from_secs(2)
    };
    assert!(
        elapsed < max_duration,
        "60 KiB streamed PEM took too long: {elapsed:?}"
    );
    wait(engine.close());
}

#[test]
fn dynamic_holdback_keeps_ttft_tiny_on_clean_prose_with_all_packs() {
    let engine = GuardEngine::new(Limits::default()).unwrap();
    let plan = engine
        .compile_plan(
            &serde_json::json!({
                "schemaVersion": 2,
                "id": "all",
                "version": "1",
                "packs": [
                    packs::ids::PRIVACY_EXTENDED_V1,
                    packs::ids::CONTEXTUAL_LABELED_SECRETS_V1
                ]
            })
            .to_string(),
        )
        .unwrap();
    let session = engine
        .start_stream(plan.clone(), StreamConfig::default_for_plan(&plan))
        .unwrap();
    let prose =
        "Hello! Here is a clear summary of how your order works today. Everything looks great. ";
    let mut emitted = String::new();
    let mut max_withheld_after_space = 0u32;
    for chunk in prose.as_bytes().chunks(6) {
        let s = std::str::from_utf8(chunk).unwrap();
        match session.push_text(s).unwrap() {
            StreamStep::Emit {
                text,
                withheld_utf8,
                ..
            } => {
                emitted.push_str(&text);
                if s.ends_with(' ') {
                    max_withheld_after_space = max_withheld_after_space.max(withheld_utf8);
                }
            }
            StreamStep::Held { .. } => panic!("unexpected hold on clean prose"),
        }
    }
    let fin = session.finish().unwrap();
    emitted.push_str(&fin.emitted_text);
    assert_eq!(emitted, prose);
    assert!(
        max_withheld_after_space <= 16,
        "steady-state holdback on clean prose ending in space should be <=16B, got {max_withheld_after_space}B"
    );
    session.release();
    wait(engine.close());
}

#[test]
fn grapheme_clusters_regional_indicators_and_bpe_utf8_splits_are_preserved() {
    let engine = GuardEngine::new(Limits::default()).unwrap();
    // 1. "e" + "\u{301}x" split right before combining acute accent.
    let policy = Policy {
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
    let plan = engine.validate_policy(policy).unwrap().execution_plan();
    let session = engine.start_stream(plan, StreamConfig::default()).unwrap();
    let mut out = String::new();
    match session.push_text("e").unwrap() {
        StreamStep::Emit { text, .. } => {
            assert!(
                text.is_empty(),
                "must hold trailing 'e' in case combining mark follows"
            );
            out.push_str(&text);
        }
        StreamStep::Held { .. } => panic!("unexpected hold"),
    }
    match session.push_text("\u{301}x").unwrap() {
        StreamStep::Emit { text, .. } => out.push_str(&text),
        StreamStep::Held { .. } => panic!("unexpected hold"),
    }
    let fin = session.finish().unwrap();
    out.push_str(&fin.emitted_text);
    assert_eq!(out, "[REDACTED_CUSTOM]x");
    assert_eq!(fin.report.findings[0].start_utf8, 0);
    assert_eq!(fin.report.findings[0].end_utf8, 3);
    session.release();

    // 2. Regional indicators + emoji split 1 byte at a time via push_utf8.
    let base = engine
        .validate_policy(Policy::default())
        .unwrap()
        .execution_plan();
    let input = "🇺🇸🇺🇸🇺🇸 😀 4111111111111111 🇺🇸";
    let (out, fin) = stream_bytes(
        &engine,
        base.clone(),
        StreamConfig::default_for_plan(&base),
        input,
        1,
    );
    assert_eq!(out, "🇺🇸🇺🇸🇺🇸 😀 [REDACTED_PAYMENT_CARD] 🇺🇸");
    assert_eq!(fin.report.status, Status::Complete);

    // 3. Incomplete UTF-8 byte sequence left at finish() fails closed with InvalidEncoding.
    let session = engine
        .start_stream(base.clone(), StreamConfig::default_for_plan(&base))
        .unwrap();
    assert!(matches!(
        session.push_utf8(&[0xF0, 0x9F]),
        Ok(StreamStep::Emit { .. })
    ));
    assert_eq!(session.finish().unwrap_err(), Error::InvalidEncoding);
    session.release();

    // 4. Invalid UTF-8 byte fails immediately.
    let session = engine
        .start_stream(base.clone(), StreamConfig::default_for_plan(&base))
        .unwrap();
    assert_eq!(
        session.push_utf8(&[0xFF]).unwrap_err(),
        Error::InvalidEncoding
    );
    session.release();

    wait(engine.close());
}

#[test]
fn custom_regex_admission_quotas_cancel_and_close_lifecycle() {
    let engine = GuardEngine::new(Limits::default()).unwrap();

    // Unbounded custom regex rejected by default, accepted with BufferUntilFinish.
    let unbounded = Policy {
        id: "unbounded".into(),
        version: "1".into(),
        rules: vec![Rule {
            id: "u".into(),
            detector: Detector::CustomRegex,
            required: true,
            on_match: Action::Redact,
            on_unavailable: Unavailable::NeedsReview,
            pattern: Some("secret.*end".into()),
            allowlist: vec![],
        }],
    };
    let plan = engine.validate_policy(unbounded).unwrap().execution_plan();
    assert_eq!(
        engine
            .start_stream(plan.clone(), StreamConfig::default())
            .err(),
        Some(Error::InvalidConfiguration)
    );
    let session = engine
        .start_stream(
            plan,
            StreamConfig {
                unbounded_custom_mode: UnboundedCustomMode::BufferUntilFinish,
                ..StreamConfig::default()
            },
        )
        .unwrap();
    match session.push_text("hello secret middle ").unwrap() {
        StreamStep::Emit { text, .. } => assert!(text.is_empty()),
        StreamStep::Held { .. } => panic!("should buffer until finish"),
    }
    match session.push_text("end world").unwrap() {
        StreamStep::Emit { text, .. } => assert!(text.is_empty()),
        StreamStep::Held { .. } => panic!("should buffer until finish"),
    }
    let fin = session.finish().unwrap();
    assert_eq!(fin.emitted_text, "hello [REDACTED_CUSTOM] world");
    session.release();

    // Bounded custom regex auto-admitted.
    let bounded = Policy {
        id: "bounded".into(),
        version: "1".into(),
        rules: vec![Rule {
            id: "b".into(),
            detector: Detector::CustomRegex,
            required: true,
            on_match: Action::Redact,
            on_unavailable: Unavailable::NeedsReview,
            pattern: Some("TEST-[0-9]{4}".into()),
            allowlist: vec![],
        }],
    };
    let bplan = engine.validate_policy(bounded).unwrap().execution_plan();
    let (out, fin) = stream_bytes(
        &engine,
        bplan,
        StreamConfig::default(),
        "Ticket TEST-1234 ok",
        3,
    );
    assert_eq!(out, "Ticket [REDACTED_CUSTOM] ok");
    assert_eq!(fin.report.status, Status::Complete);

    // Concurrent session cap (8) & cancel/release restore quota.
    let base = engine
        .validate_policy(Policy::default())
        .unwrap()
        .execution_plan();
    let cfg = StreamConfig::default_for_plan(&base);
    let sessions: Vec<_> = (0..8)
        .map(|_| engine.start_stream(base.clone(), cfg).unwrap())
        .collect();
    assert_eq!(
        engine.start_stream(base.clone(), cfg).err(),
        Some(Error::ResourceLimit)
    );
    assert_eq!(sessions[0].cancel(), CancelAck::Requested);
    assert_eq!(sessions[0].cancel(), CancelAck::AlreadyTerminal);
    sessions[0].release();
    assert_eq!(
        sessions[0].push_text("x").unwrap_err(),
        Error::ReleasedReference
    );
    let replacement = engine.start_stream(base.clone(), cfg).unwrap();
    let _ = replacement.push_text("4111").unwrap();
    assert!(engine.diagnostics().retained_input_bytes > 0);
    wait(engine.close());
    assert_eq!(engine.diagnostics().retained_input_bytes, 0);
    assert_eq!(replacement.push_text("1111").unwrap_err(), Error::Closed);
}

proptest! {
    #[test]
    fn randomized_split_partitions_match_single_shot_with_zero_leakage(
        prefix in "[a-z ]{0,25}",
        suffix in "[a-z ]{0,25}",
        kind in 0usize..6,
        cuts in prop::collection::vec(1usize..12, 1..40),
    ) {
        let secret = match kind {
            0 => "4111 1111 1111 1111",
            1 => "GB82 WEST 1234 5698 7654 32",
            2 => "123-45-6789",
            3 => "ghp_AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
            4 => "demo@example.invalid",
            _ => "eyJDEMO.EXAMPLE.AAAAAAAAAAAAAAAAAAAAAAAA",
        };
        let input = format!("{prefix} {secret} {suffix}");
        let engine = GuardEngine::new(Limits {
            deadline_ms: 60_000,
            ..Limits::default()
        }).unwrap();
        let plan = engine.compile_plan(
            &serde_json::json!({
                "schemaVersion": 2,
                "id": "prop",
                "version": "1",
                "packs": [packs::ids::PRIVACY_EXTENDED_V1]
            }).to_string()
        ).unwrap();
        let (single_rep, single_red) = single_shot_plan(&engine, plan.clone(), &input);
        prop_assert_eq!(single_rep.status, Status::Complete);
        prop_assert_eq!(single_rep.action, Action::Redact);

        let cfg = StreamConfig {
            per_push_deadline_ms: 60_000,
            ..StreamConfig::default_for_plan(&plan)
        };
        let session = engine.start_stream(plan, cfg).unwrap();
        let bytes = input.as_bytes();
        let mut pos = 0usize;
        let mut idx = 0usize;
        let mut emitted = String::new();
        while pos < bytes.len() {
            let step = cuts[idx % cuts.len()];
            idx += 1;
            let end = (pos + step).min(bytes.len());
            match session.push_utf8(&bytes[pos..end]).unwrap() {
                StreamStep::Emit { text, .. } => emitted.push_str(&text),
                StreamStep::Held { .. } => prop_assert!(false, "unexpected hold"),
            }
            pos = end;
        }
        let fin = session.finish().unwrap();
        emitted.push_str(&fin.emitted_text);
        session.release();
        wait(engine.close());

        prop_assert!(!fin.held);
        prop_assert_eq!(fin.report.status, Status::Complete);
        prop_assert_eq!(fin.report.action, Action::Redact);
        prop_assert!(!emitted.contains(secret));
        prop_assert_eq!(Some(emitted), single_red);
    }
}

#[test]
fn contact_revisions_preserve_exact_spans_and_stream_boundaries() {
    let engine = GuardEngine::new(Limits::default()).unwrap();
    let prefix = format!("😀 {} ", "safe ".repeat(35));
    let suffix = format!(" end {}", "safe ".repeat(35));
    for (pack, label, marker, replacement) in [
        (
            "contact.email@v2",
            "",
            r"lab\_team@example.invalid",
            "EMAIL_ADDRESS",
        ),
        ("contact.all@v2", "", "lab@bücher.invalid", "EMAIL_ADDRESS"),
        (
            "contact.internationalPhone@v2",
            "",
            "+33 (0)1 23 45 67 89",
            "INTERNATIONAL_PHONE",
        ),
        (
            "contact.internationalPhone@v2",
            "",
            "+1 202-555-0104X123456",
            "INTERNATIONAL_PHONE",
        ),
        ("contact.all@v2", "", "+31(0)20 123 4567", "PHONE_NUMBER"),
        (
            "contact.phone@v1",
            "Téléphone : ",
            "(202) 555-0104",
            "PHONE_NUMBER",
        ),
        (
            "contact.phone@v1",
            "Mobile number: ",
            "202.555.0104x123",
            "PHONE_NUMBER",
        ),
        ("contact.phone@v1", "Teléfono: ", "555 0104", "PHONE_NUMBER"),
        (
            "contact.phone@v2",
            "Call us at ",
            "(202) 555-0104 x123",
            "PHONE_NUMBER",
        ),
        (
            "contact.phone@v2",
            "Contact number: ",
            "2025550104",
            "PHONE_NUMBER",
        ),
        (
            "contact.phone@v2",
            "Reach me on ",
            "0207 555 0104",
            "PHONE_NUMBER",
        ),
        (
            "contact.phone@v2",
            "Contact_phone>",
            "001-202-555-0104X12345",
            "PHONE_NUMBER",
        ),
        (
            "contact.phone@v2",
            "Phone number is ",
            "001-202-555-0104 x1234",
            "PHONE_NUMBER",
        ),
        ("contact.phone@v2", "Tél: ", "555 0104", "PHONE_NUMBER"),
        ("contact.phone@v2", "", "(202)555-0104", "PHONE_NUMBER"),
        ("contact.phone@v2", "", "1-202-555-0104", "PHONE_NUMBER"),
        ("contact.phone@v2", "", "0207-555-0104", "PHONE_NUMBER"),
        ("contact.phone@v2", "", "202.555.0104x123", "PHONE_NUMBER"),
        ("contact.phone@v2", "", "[+1]-202-555-0104", "PHONE_NUMBER"),
        ("contact.phone@v2", "", "(+44) 207-555-0104", "PHONE_NUMBER"),
        (
            "contact.phone@v2",
            "",
            "+44 (0)20 7555 0104 ext. 17",
            "PHONE_NUMBER",
        ),
        (
            "contact.all@v3",
            "Dial ",
            "202-555-0104 extension 12",
            "PHONE_NUMBER",
        ),
        ("contact.all@v3", "", "lab@bücher.invalid", "EMAIL_ADDRESS"),
    ] {
        let plan = engine
            .compile_plan(
                &serde_json::json!({
                    "schemaVersion":2,"id":"test","version":"1","packs":[pack]
                })
                .to_string(),
            )
            .unwrap();
        let before = format!("{prefix}{label}");
        let text = format!("{before}{marker}{suffix}");
        let expected = format!("{before}[REDACTED_{replacement}]{suffix}");
        let (report, redacted) = single_shot_plan(&engine, plan.clone(), &text);
        assert!(redacted.as_ref() == Some(&expected), "single shot {pack}");
        assert_eq!(report.findings.len(), 1);
        let hit = &report.findings[0];
        assert_eq!(hit.start_utf8 as usize, before.len());
        assert_eq!(hit.end_utf8 as usize, before.len() + marker.len());
        assert_eq!(hit.start_utf16 as usize, before.encode_utf16().count());
        assert_eq!(
            hit.end_utf16 as usize,
            before.encode_utf16().count() + marker.encode_utf16().count()
        );
        for width in [1, 3, 11, 73, 181] {
            let cfg = StreamConfig::default_for_plan(&plan);
            let (output, end) = stream_bytes(&engine, plan.clone(), cfg, &text, width);
            assert!(
                !end.held && output == expected,
                "stream {pack} width {width}"
            );
            assert_eq!(end.report.findings.len(), 1);
            assert_eq!(end.report.findings[0].start_utf8, hit.start_utf8);
            assert_eq!(end.report.findings[0].end_utf16, hit.end_utf16);
        }
    }
    let old = engine.text_session(&["contact.all@v1"]).unwrap();
    for value in [
        "phone: 202 555 0104",
        "+33 (0)1 23 45 67 89",
        "+1 202-555-0104x15",
    ] {
        assert!(wait(old.evaluate(value)).unwrap().can_submit());
    }
    let international = engine
        .text_session(&["contact.internationalPhone@v2"])
        .unwrap();
    assert!(
        wait(international.evaluate("Phone: 202 555 0104"))
            .unwrap()
            .can_submit()
    );
    let session = engine.text_session(&["contact.all@v2"]).unwrap();
    for value in [
        "202 555 0104",
        "Order: 2025550104",
        "headphone: 2025550104",
        "phone: 2026-12-26",
        "mobile: 00000000",
        "fax: 1234",
        "phone: 1234567890123456",
        "tel: (202 555 0104",
        "Phone: 1234567abc",
        "+1(0)2025550104",
        "+1 202-555-0104x1234567",
        "+33 (0)(0)123456789",
        "a@-bücher.invalid",
        "x..y@example.invalid",
    ] {
        assert!(
            wait(session.evaluate(value)).unwrap().can_submit(),
            "unexpected contact match"
        );
    }
    wait(engine.close());
}

#[test]
fn rescanning_separated_numbers_cannot_invent_a_card_in_emitted_context() {
    let engine = GuardEngine::new(Limits::default()).unwrap();
    let plan = engine
        .validate_policy(Policy::default())
        .unwrap()
        .execution_plan();
    let cfg = StreamConfig::default_for_plan(&plan);
    // Dropping the first digit would expose a Luhn-valid 13-digit suffix
    // at a false word boundary. Keep the full run until it is unambiguous.
    let text = "Reference 94222222222222-12345678901 end";
    let (report, _) = single_shot_plan(&engine, plan.clone(), text);
    assert!(report.can_submit());
    for width in 1..=text.len() {
        let (out, end) = stream_bytes(&engine, plan.clone(), cfg, text, width);
        assert!(
            end.report.can_submit() && !end.held && out == text,
            "width {width}"
        );
    }
    let config = StreamConfig {
        max_holdback_bytes: 256,
        ..cfg
    };
    let stream = engine.start_stream(plan, config).unwrap();
    assert!(matches!(
        stream.push_text(&"1-".repeat(130)).unwrap(),
        StreamStep::Held { .. }
    ));
    stream.release();
    wait(engine.close());
}

#[test]
fn phone_v2_holds_real_contacts_without_turning_ids_dates_or_network_addresses_into_phones() {
    let e = GuardEngine::new(Limits::default()).unwrap();
    let p = e
        .compile_plan(
            r#"{"schemaVersion":2,"id":"phone","version":"1","packs":["contact.phone@v2"]}"#,
        )
        .unwrap();
    let old = e.text_session(&["contact.phone@v1"]).unwrap();
    let new = e.text_session(&["contact.phone@v2"]).unwrap();
    for value in [
        "(202) 555-0104",
        "1-202-555-0104",
        "Contact: 2025550104",
        "202.555.0104",
        "Call me at 202-555-0104",
    ] {
        assert!(wait(old.evaluate(value)).unwrap().can_submit());
        assert!(!wait(new.evaluate(value)).unwrap().can_submit());
    }
    let corrected = [
        "Phone: 192.168.10.20",
        "Tel: 20260214",
        "Mobile: 2026 12 26",
        "Fax: 31 01 2026",
        "Phone: (202) 555-010",
    ];
    for value in corrected {
        assert!(!wait(old.evaluate(value)).unwrap().can_submit());
    }
    let negatives = [
        "Order: 2025550104",
        "Order ID: 202.555.0104",
        "Reference: (202) 555-0104",
        "invoice #1-202-555-0104",
        "Tracking: 0207 555 0104",
        "order-1-202-555-0104",
        "account number 0207-555-0104",
        "2025550104",
        "phone: 2026-12-26",
        "call: 0000000000",
        "tel: (202 555 0104",
        "phone: 1234567890123456",
        "phone: 5550104abc",
        "phone: 202.555.0104@invalid.test",
        "tel: +1(0)2025550104",
        "[+12]-025-550-104",
        "(+999) 202-555-0104",
        "202.555.0104.00",
        "9.202.555.0104",
        "1-202-555-0104-22",
        "ID_202.555.0104",
        "202.555.0104x1234567",
        "contact id: 1234567890",
        "headphone: 2025550104",
        "202-555-0104",
    ];
    for value in corrected.into_iter().chain(negatives) {
        let text = format!("😀 {} {value} {}", "safe ".repeat(35), "safe ".repeat(35));
        assert!(
            wait(new.evaluate(&text)).unwrap().can_submit(),
            "unexpected v2 match"
        );
        for width in [1, 13, 97] {
            let (emitted, end) = stream_bytes(
                &e,
                p.clone(),
                StreamConfig::default_for_plan(&p),
                &text,
                width,
            );
            assert!(end.report.can_submit() && emitted == text);
        }
    }
    for (input, expected) in [
        (
            "Call us at 0207 555 0104 (24/7)",
            "Call us at [REDACTED_PHONE_NUMBER] (24/7)",
        ),
        (
            "Reach me at 1 (202) 555-0104",
            "Reach me at [REDACTED_PHONE_NUMBER]",
        ),
        (
            "Can be reached at (0207) 5550104",
            "Can be reached at [REDACTED_PHONE_NUMBER]",
        ),
    ] {
        let r = wait(new.redact(input)).unwrap();
        assert!(r.redacted_text.as_deref() == Some(expected));
    }
    let input = "Call: (202) 555-0104 x45 or +1 202-555-0199 ext. 123.";
    let r = wait(new.redact(input)).unwrap();
    assert!(
        r.redacted_text.as_deref()
            == Some("Call: [REDACTED_PHONE_NUMBER] or [REDACTED_PHONE_NUMBER].")
    );
    assert_eq!(r.report.findings.len(), 2);
    wait(e.close());
}
