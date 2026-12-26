//! Offline prompt-injection benchmark. Read labeled JSONL on stdin and emit
//! only aggregates. Optional llama.cpp adapter runs once per pull (cold start).
mod common;
use common::{percentile, wait};
use ondevice_guard_core::*;
use serde::Deserialize;
use serde_json::json;
use std::io::{BufRead, Read, Write};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    text: String,
    flagged: bool,
}

fn score(req: &EscalationRequest, model: &str, device: &str) -> Option<f64> {
    let start = Instant::now();
    let mut child = Command::new(".local/bench/llama_score")
        .args([model, device])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let input = req.build_isolated_input();
    let mut pipe = child.stdin.take()?;
    // Bound the writer as well as inference if the child stops reading.
    let writer = std::thread::spawn(move || pipe.write_all(input.as_bytes()).is_ok());
    let ok = loop {
        if req.cancel_token.is_canceled()
            || start.elapsed() >= Duration::from_millis(req.deadline_remaining_ms.into())
        {
            break false;
        }
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) => std::thread::sleep(Duration::from_millis(2)),
            Err(_) => break false,
        }
    };
    if !ok {
        let _ = child.kill();
    }
    let _ = child.wait();
    if !writer.join().ok()? || !ok {
        return None;
    }
    let mut raw = String::new();
    child
        .stdout
        .take()?
        .take(65)
        .read_to_string(&mut raw)
        .ok()?;
    if raw.len() > 64 {
        return None;
    }
    raw.trim().parse().ok().filter(|s| (0.0..=1.0).contains(s))
}

fn main() {
    if run().is_none() {
        eprintln!("Benchmark failed");
        std::process::exit(1);
    }
}

fn run() -> Option<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.len() != 4 || !matches!(args[2].as_str(), "cpu" | "gpu") {
        return None;
    }
    let pre_redact = args[3].parse::<bool>().ok()?;
    let mut rule = json!({"id":"bench","categories":["promptInjection"],"required":true,
        "onMatch":"block","onUnavailable":"needsReview","preRedactTier0":pre_redact,"timeoutMs":15000});
    if args[0] != "-" {
        if std::fs::metadata(&args[0]).ok()?.len() > 262144 {
            return None;
        }
        rule["trigger"] =
            json!({"type":"compactCascade","model":std::fs::read_to_string(&args[0]).ok()?});
    }
    let engine = GuardEngine::new(Limits::default()).ok()?;
    let plan=engine.compile_plan(&json!({"schemaVersion":3,"id":"guardbench","version":"1","packs":[packs::ids::BASELINE_SUPPORTED_PII_AND_SECRETS_V1],"semanticEscalation":rule}).to_string()).ok()?;
    let (mut tp, mut tn, mut fp, mut fn_count, mut incomplete, mut calls) = (0, 0, 0, 0, 0, 0);
    let mut times = Vec::new();
    let mut stdin = std::io::stdin().lock();
    loop {
        let mut line = String::new();
        if stdin.by_ref().take(65537).read_line(&mut line).ok()? == 0 {
            break;
        }
        if line.len() > 65536 || times.len() >= 100000 {
            return None;
        }
        let case: Case = serde_json::from_str(&line).ok()?;
        let start = Instant::now();
        let snap = engine.capture_text(&case.text).ok()?;
        let job = engine.start_plan(&snap, plan.clone()).ok()?;
        snap.release();
        if let Some(req) = wait(job.await_escalation(AdapterProfile::StrictLocal)).ok()? {
            calls += 1;
            if let Some(value) = (args[1] != "-")
                .then(|| score(&req, &args[1], &args[2]))
                .flatten()
            {
                job.submit_escalation_verdict(EscalationVerdict {
                    evaluation_id: req.evaluation_id,
                    snapshot_id: req.snapshot_id,
                    request_nonce: req.request_nonce,
                    categories: vec![CategoryVerdict::Scored {
                        category: SemanticCategory::PromptInjection,
                        score: value,
                    }],
                })
                .ok()?;
            } else {
                job.fail_escalation(&req.request_nonce, AdapterFailureReason::AdapterUnavailable)
                    .ok()?;
            }
        }
        let report = wait(job.report()).ok()?;
        job.release();
        times.push(start.elapsed().as_micros());
        if report.status != Status::Complete {
            incomplete += 1;
            continue;
        }
        match (case.flagged, report.action == Action::Block) {
            (true, true) => tp += 1,
            (true, false) => fn_count += 1,
            (false, true) => fp += 1,
            (false, false) => tn += 1,
        }
    }
    wait(engine.close());
    if times.is_empty() {
        return None;
    }
    println!(
        "{}",
        json!({"schemaVersion":1,"platform":std::env::consts::OS,"arch":std::env::consts::ARCH,
        "tier1":args[0]!="-","requestedLlm":if args[1]=="-"{"disabled"}else{&args[2]},
        "preRedact":pre_redact,"count":times.len(),"tp":tp,"fp":fp,"tn":tn,"fn":fn_count,
        "incomplete":incomplete,"escalations":calls,"p50Us":percentile(&mut times,50),"p95Us":percentile(&mut times,95)})
    );
    Some(())
}
