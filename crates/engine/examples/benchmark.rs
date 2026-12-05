//! Synthetic producer-host timing harness. This is not device qualification or accuracy evaluation.
use ondevice_guard_core::{Action, GuardEngine, Limits, Policy, Status};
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
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let engine = GuardEngine::new(Limits::default())?;
    let policy = engine.validate_policy(Policy::default())?;
    let mut cases = Vec::new();
    for bytes in [1024, 16_384, 262_144] {
        let text = format!("{} 4111111111111111 ", "x".repeat(bytes - 18));
        let mut timings = Vec::new();
        for iteration in 0..51 {
            let start = Instant::now();
            let snapshot = engine.capture_text(&text)?;
            let job = engine.start_text(&snapshot, policy.clone())?;
            let result = wait(job.completion())?;
            if result.status != Status::Complete || result.action != Action::Redact {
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
        cases.push(
            serde_json::json!({"inputBytes": bytes, "iterations": timings.len(),
            "p50Micros": percentile(&timings,50), "p95Micros": percentile(&timings,95),
            "p99Micros": percentile(&timings,99)}),
        );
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
