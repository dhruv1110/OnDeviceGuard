//! Synthetic producer-host timing harness. This is not device qualification or accuracy evaluation.
use ondevice_guard_core::{
    Action, Detector, GuardEngine, Limits, Policy, Rule, Status, Unavailable,
};
use std::future::Future;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::time::Instant;

struct ThreadWake(std::thread::Thread);
impl Wake for ThreadWake {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
    fn wake_by_ref(self: &Arc<Self>) {
        self.0.unpark();
    }
}
fn wait<F: Future>(future: F) -> F::Output {
    let waker = Waker::from(Arc::new(ThreadWake(std::thread::current())));
    let mut context = Context::from_waker(&waker);
    let mut future = std::pin::pin!(future);
    loop {
        if let Poll::Ready(result) = future.as_mut().poll(&mut context) {
            return result;
        }
        std::thread::park();
    }
}
fn percentile(sorted: &[u128], percent: usize) -> u128 {
    sorted[(sorted.len() * percent).div_ceil(100).saturating_sub(1)]
}

fn original_policy(detector: Detector) -> Policy {
    Policy {
        id: "syntheticOriginalView".into(),
        version: "1".into(),
        rules: vec![Rule {
            id: detector.id().into(),
            detector,
            required: true,
            on_match: Action::Redact,
            on_unavailable: Unavailable::NeedsReview,
            pattern: (detector == Detector::CustomRegex).then(|| "e".into()),
            allowlist: vec![],
        }],
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let engine = GuardEngine::new(Limits::default())?;
    let mut inputs = Vec::new();
    for bytes in [1024, 16_384, 262_144] {
        let text = format!("{} 4111111111111111 ", "x".repeat(bytes - 18));
        inputs.push(("normalizedCard", text, Policy::default(), 1));
    }
    // Long prefixes and many original-view findings expose repeated-prefix work
    // that a single normalized identifier does not exercise. Timings are reported,
    // never asserted against hardware-dependent latency thresholds.
    for detector in [Detector::CustomRegex, Detector::GithubPat] {
        let (name, token) = match detector {
            Detector::CustomRegex => ("originalCustom", "e\u{301}".to_owned()),
            Detector::GithubPat => ("originalGithubPat", format!("ghp_{}", "A".repeat(36))),
            _ => unreachable!(),
        };
        for findings in [1, 2048] {
            let suffix = format!("{token} ").repeat(findings);
            let text = format!("{} {suffix}", "x".repeat(262_144 - suffix.len() - 1));
            inputs.push((name, text, original_policy(detector), findings));
        }
    }
    let mut cases = Vec::new();
    for (name, text, specification, findings) in inputs {
        let policy = engine.validate_policy(specification)?;
        let mut timings = Vec::new();
        for iteration in 0..51 {
            let start = Instant::now();
            let snapshot = engine.capture_text(&text)?;
            let job = engine.start_text(&snapshot, policy.clone())?;
            let result = wait(job.completion())?;
            if result.status != Status::Complete
                || result.action != Action::Redact
                || result.findings.len() != findings
            {
                return Err("Synthetic benchmark did not complete with expected action".into());
            }
            let redacted = job.read_redacted_text()?;
            std::hint::black_box(redacted);
            job.release();
            snapshot.release();
            // Discard the first evaluation in each size stratum as warmup.
            if iteration > 0 {
                timings.push(start.elapsed().as_micros());
            }
        }
        timings.sort_unstable();
        cases.push(serde_json::json!({"case": name, "inputBytes": text.len(),
            "expectedFindings": findings, "iterations": timings.len(),
            "p50Micros": percentile(&timings,50), "p95Micros": percentile(&timings,95),
            "p99Micros": percentile(&timings,99)}));
    }
    wait(engine.close());
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "schemaVersion": 1, "coreVersion": env!("CARGO_PKG_VERSION"),
            "architecture": std::env::consts::ARCH, "os": std::env::consts::OS,
            "scope": "synthetic producer-host warm latency including capture, evaluation, artifact read and release; no device/accuracy/footprint claim",
            "cases": cases
        }))?
    );
    Ok(())
}
