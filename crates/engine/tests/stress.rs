//! Synthetic load and shutdown regression. No payloads or findings in diagnostics.
#[path = "../examples/common/mod.rs"]
mod common;

use common::{percentile, wait};
use ondevice_guard_core::*;
use std::sync::{Barrier, mpsc};
use std::time::{Duration, Instant};

const PRIVATE: &str = "lab@example.invalid";
const SAFE: &str = "[REDACTED_EMAIL_ADDRESS]";
const PLAN: &str = r#"{"schemaVersion":2,"id":"test","version":"1","packs":["contact.email@v1"]}"#;

fn assert_drained(engine: &GuardEngine) {
    let d = engine.diagnostics();
    assert_eq!(d.queued_jobs, 0);
    assert_eq!(d.unreleased_jobs, 0);
    assert_eq!(d.retained_input_bytes, 0);
    assert_eq!(d.retained_snapshots, 0);
}

// Only retry refused admissions, never an admitted operation or callback.
// Rapid cancellation can leave a full queue until the worker dequeues it.
fn admit<T>(mut attempt: impl FnMut() -> Result<T, Error>) -> T {
    let start = Instant::now();
    loop {
        match attempt() {
            Ok(value) => return value,
            Err(Error::Busy) if start.elapsed() < Duration::from_secs(5) => {
                std::thread::sleep(Duration::from_micros(100))
            }
            Err(error) => panic!("admission failed: {error:?}"),
        }
    }
}

fn exercise(rounds: usize) {
    let limits = Limits {
        max_retained_bytes: 262144,
        deadline_ms: 10000,
        ..Limits::default()
    };
    let engine = GuardEngine::new(limits).unwrap();
    let full = engine.capture_text(&"x".repeat(262144)).unwrap();
    assert!(matches!(
        engine.capture_text("x"),
        Err(Error::ResourceLimit)
    ));
    full.release();
    assert_drained(&engine);
    let plan = engine.compile_plan(PLAN).unwrap();
    let config = StreamConfig::default_for_plan(&plan);
    let streams: Vec<_> = (0..8)
        .map(|_| engine.start_stream(plan.clone(), config).unwrap())
        .collect();
    assert!(engine.start_stream(plan.clone(), config).is_err());
    for stream in streams {
        stream.release();
    }
    let start = Barrier::new(5);
    let mut samples = Vec::with_capacity(rounds);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let session = engine.text_session_from_json(PLAN).unwrap();
            start.wait();
            for _ in 0..rounds {
                let began = Instant::now();
                let redaction = admit(|| wait(session.redact(PRIVATE)));
                assert!(redaction.redacted_text.as_deref() == Some(SAFE));
                assert!(!redaction.report.can_submit());
                samples.push(began.elapsed().as_micros());
            }
        });
        scope.spawn(|| {
            let session = engine.text_session_from_json(PLAN).unwrap();
            start.wait();
            for _ in 0..rounds {
                assert!(
                    admit(|| wait(session.submit(PRIVATE, |_| panic!("unexpected callback"))))
                        .is_none()
                );
                assert!(admit(|| wait(session.submit("ready", |_| ()))).is_some());
            }
        });
        scope.spawn(|| {
            start.wait();
            for i in 0..rounds {
                let stream = engine.start_stream(plan.clone(), config).unwrap();
                let mut output = String::new();
                for part in PRIVATE.as_bytes().chunks(i % 8 + 1) {
                    let StreamStep::Emit { text, .. } = stream.push_utf8(part).unwrap() else {
                        panic!("unexpected stream hold")
                    };
                    output.push_str(&text);
                }
                let end = stream.finish().unwrap();
                output.push_str(&end.emitted_text);
                assert!(!end.held && output == SAFE);
                stream.release();
            }
        });
        scope.spawn(|| {
            let session = engine.text_session_from_json(PLAN).unwrap();
            start.wait();
            for _ in 0..rounds {
                let job = admit(|| session.start(PRIVATE));
                let won = job.cancel() == CancelAck::Requested;
                let result = wait(job.report()).unwrap();
                assert!(!result.can_submit());
                if won {
                    assert_eq!(result.status, Status::Canceled);
                    assert!(job.read_redacted_text().is_err());
                }
                job.release();
            }
        });
        start.wait();
        for _ in 0..rounds {
            let d = engine.diagnostics();
            assert!(d.unreleased_jobs <= 64 && d.retained_input_bytes <= 262144);
            std::thread::yield_now();
        }
    });
    // An acknowledged cancellation can precede worker dequeue. A final
    // completed job establishes a FIFO drain point before sampling counters.
    let session = engine.text_session_from_json(PLAN).unwrap();
    assert!(admit(|| wait(session.evaluate("done"))).can_submit());
    assert_drained(&engine);
    let active = engine.start_stream(plan, config).unwrap();
    let job = admit(|| session.start(PRIVATE));
    std::thread::scope(|scope| {
        scope.spawn(|| wait(engine.close()));
        wait(engine.close());
    });
    assert!(!wait(job.report()).unwrap().can_submit());
    assert!(job.read_redacted_text().is_err());
    assert!(session.start("closed").is_err());
    assert!(matches!(
        active.push_text("closed"),
        Err(_) | Ok(StreamStep::Held { .. })
    ));
    active.release();
    job.release();
    assert_drained(&engine);
    println!(
        "rounds={rounds} redact_p95_us={}",
        percentile(&mut samples, 95)
    );
}

#[test]
fn concurrent_operations_and_shutdown_drain() {
    let rounds = std::env::var("GUARD_STRESS_ROUNDS").map_or(100, |s| s.parse::<usize>().unwrap());
    assert!((1..=100_000).contains(&rounds));
    let (done, result) = mpsc::sync_channel(1);
    let worker = std::thread::spawn(move || {
        exercise(rounds);
        done.send(()).unwrap();
    });
    result
        .recv_timeout(Duration::from_secs(90))
        .expect("stress failed or stalled");
    worker.join().unwrap();
}

#[test]
fn workflow_quality_checks_original_spans_and_benign_controls() {
    let engine = GuardEngine::new(Limits::default()).unwrap();
    // Fixed synthetic expectations are independent of the scanner. The
    // non-BMP and decomposed prefixes distinguish byte and UTF-16 offsets.
    for (workflow, pack, detector, positive, negative) in [
        (
            "support",
            "contact.email@v1",
            "emailAddress@v1",
            "lab@example.invalid",
            "lab at example",
        ),
        (
            "payment",
            "financial.paymentCards@v1",
            "paymentCard@v1",
            "４１１１ １１１１ １１１１ １１１１",
            "4111 1111 1111 1112",
        ),
        (
            "transfer-de",
            "financial.iban@v1",
            "iban@v1",
            "DE89 3704 0044 0532 0130 00",
            "DE89 3704 0044 0532 0130 01",
        ),
        (
            "identity-in",
            "identity.india@v1",
            "indiaPan@v1",
            "ABCPD1234E",
            "ABCXD1234E",
        ),
        (
            "identity-us",
            "identity.unitedStates@v1",
            "usSsn@v1",
            "123-45-6789",
            "000-45-6789",
        ),
        (
            "identity-ca",
            "identity.canada@v1",
            "canadaSin@v1",
            "123 456 782",
            "000 000 000",
        ),
        (
            "identity-uk",
            "identity.unitedKingdom@v1",
            "ukNino@v1",
            "AB 12 34 56 C",
            "AB 12 34 56 Z",
        ),
        (
            "source",
            "credentials.github@v1",
            "githubPat@v1",
            "ghp_012345678901234567890123456789012345",
            "ghp_example",
        ),
    ] {
        let session = engine.text_session(&[pack]).unwrap();
        for prefix in ["", "😀 ", "re\u{301}sume\u{301} – ", "注文 ", "विवरण "] {
            let control = wait(session.evaluate(&format!("{prefix}{negative} end"))).unwrap();
            assert!(control.can_submit(), "benign {workflow}");
            let hit = wait(session.redact(&format!("{prefix}{positive} end"))).unwrap();
            assert!(
                hit.report.status == Status::Complete && hit.report.action == Action::Redact,
                "missed {workflow}"
            );
            assert_eq!(hit.report.findings.len(), 1, "ambiguous {workflow}");
            let f = &hit.report.findings[0];
            assert!(f.detector == detector, "wrong detector {workflow}");
            assert_eq!(f.start_utf8 as usize, prefix.len());
            assert_eq!(f.end_utf8 as usize, prefix.len() + positive.len());
            assert_eq!(f.start_utf16 as usize, prefix.encode_utf16().count());
            assert_eq!(
                f.end_utf16 as usize,
                prefix.encode_utf16().count() + positive.encode_utf16().count()
            );
            let output = hit.redacted_text.unwrap();
            assert!(
                output.starts_with(prefix)
                    && output.ends_with(" end")
                    && !output.contains(positive)
            );
        }
    }
    wait(engine.close());
    assert_drained(&engine);
}
