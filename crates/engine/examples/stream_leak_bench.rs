//! Compare synthetic ASCII payment-card streams. Only aggregate metrics leave the process.
mod common;
use common::{percentile, wait};
use ondevice_guard_core::*;
use serde_json::json;
use std::sync::Arc;
use std::time::Instant;

const INPUT: &str = "A synthetic order with a payment card number: 4111111111111111. Please keep this test message in the local sandbox.";

fn scan(engine: &GuardEngine, plan: &Arc<ExecutionPlan>, text: &str) -> (String, Action) {
    let snap = engine.capture_text(text).unwrap();
    let job = engine.start_plan(&snap, plan.clone()).unwrap();
    let report = wait(job.report()).unwrap();
    assert!(report.status == Status::Complete);
    let output = match report.action {
        Action::Allow => text.to_owned(),
        Action::Redact => job.read_redacted_text().unwrap(),
        _ => panic!("unexpected benchmark decision"),
    };
    job.release();
    snap.release();
    (output, report.action)
}

fn main() {
    let engine = GuardEngine::new(Limits::default()).unwrap();
    let plan = engine
        .validate_policy(Policy::default())
        .unwrap()
        .execution_plan();
    let expected = scan(&engine, &plan, INPUT);
    assert!(expected.1 == Action::Redact);
    let cuts = match std::env::args().nth(1).as_deref() {
        Some("--sample") => {
            print!("{INPUT}");
            return;
        }
        Some(arg) => vec![serde_json::from_str::<Vec<usize>>(arg).unwrap()],
        None => (1..=16)
            .map(|size| {
                (size..INPUT.len())
                    .step_by(size)
                    .chain([INPUT.len()])
                    .collect()
            })
            .collect(),
    };
    for offsets in &cuts {
        assert!(
            offsets.last() == Some(&INPUT.len())
                && offsets[0] > 0
                && offsets.windows(2).all(|w| w[0] < w[1])
        );
    }
    for (name, width) in [
        ("perToken", 0),
        ("lookback32", 32),
        ("static", 72_768),
        ("dynamic", 0),
        ("full", usize::MAX),
    ] {
        let mut first = vec![];
        let mut steps = vec![];
        let mut latencies = vec![];
        let mut peak = 0usize;
        let mut leaked = 0;
        let mut equal = 0;
        for offsets in cuts.iter().cycle().take(cuts.len() * 20) {
            let start = Instant::now();
            let session = (name == "dynamic").then(|| {
                engine
                    .start_stream(plan.clone(), StreamConfig::default_for_plan(&plan))
                    .unwrap()
            });
            let mut out = String::new();
            let mut action = Action::Allow;
            let (mut previous, mut sent) = (0, 0);
            let mut emitted = false;
            for (i, &end) in offsets.iter().enumerate() {
                let t = Instant::now();
                if let Some(s) = &session {
                    let StreamStep::Emit {
                        text,
                        withheld_utf8,
                        ..
                    } = s.push_utf8(&INPUT.as_bytes()[previous..end]).unwrap()
                    else {
                        panic!("unexpected hold")
                    };
                    peak = peak.max(withheld_utf8 as usize);
                    out.push_str(&text);
                    if end == INPUT.len() {
                        let fin = s.finish().unwrap();
                        assert!(!fin.held && fin.report.status == Status::Complete);
                        out.push_str(&fin.emitted_text);
                        action = fin.report.action;
                        s.release();
                    }
                } else {
                    // Baselines keep the raw tail. Flush the pending span after a
                    // complete match, otherwise retain up to the requested width.
                    let cutoff = if end == INPUT.len() {
                        end
                    } else {
                        end.saturating_sub(width)
                    };
                    if cutoff > sent {
                        let (safe, decision) = scan(&engine, &plan, &INPUT[sent..end]);
                        if decision == Action::Redact {
                            action = decision;
                            out.push_str(&safe);
                            sent = end;
                        } else {
                            out.push_str(&INPUT[sent..cutoff]);
                            sent = cutoff;
                        }
                    }
                    peak = peak.max(end - sent);
                }
                previous = end;
                if !out.is_empty() && !emitted {
                    emitted = true;
                    first.push(start.elapsed().as_nanos());
                    steps.push((i + 1) as u128);
                }
                latencies.push(t.elapsed().as_nanos());
            }
            // The 16 planted bytes are the only digits in input or placeholders.
            leaked += out.bytes().filter(u8::is_ascii_digit).count();
            equal += usize::from((out, action) == expected);
        }
        let runs = cuts.len() * 20;
        assert_eq!(runs, first.len());
        println!(
            "{}",
            json!({"strategy":name,"runs":runs,"peakHeldBytes":peak,"leakedBytes":leaked,"sensitiveBytes":16*runs,"equivalent":equal,
            "firstTokensP50":percentile(&mut steps,50),"firstNsP50":percentile(&mut first,50),"firstNsP95":percentile(&mut first,95),"firstNsP99":percentile(&mut first,99),"tokenNsP95":percentile(&mut latencies,95)})
        );
        if name == "dynamic" {
            assert!(leaked == 0 && equal == runs);
        }
    }
    for (name, text) in [
        (
            "pem",
            format!(
                "-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----",
                "A".repeat(65532)
            ),
        ),
        ("padding", "\u{200b}".repeat(10000)),
    ] {
        let s = engine
            .start_stream(plan.clone(), StreamConfig::default_for_plan(&plan))
            .unwrap();
        let t = Instant::now();
        for chunk in text.as_bytes().chunks(256) {
            if matches!(s.push_utf8(chunk).unwrap(), StreamStep::Held { .. }) {
                break;
            }
        }
        let fin = s.finish().unwrap();
        println!(
            "{}",
            json!({"stress":name,"held":fin.held,"elapsedUs":t.elapsed().as_micros()})
        );
        s.release();
    }
    wait(engine.close());
}
