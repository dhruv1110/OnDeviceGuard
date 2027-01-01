//! Synthetic privacy canary for the producer-host sandbox/interposer check.
use ondevice_guard_core::*;
use std::future::Future;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};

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
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let sentinel = "ODG_SYNTHETIC_PRIVACY_CANARY_7e92";
    let input = format!(
        "{sentinel} 4111111111111111 GB82 WEST 1234 5698 7654 32 SSN 123-45-6789 ghp_{}",
        "A".repeat(36)
    );
    let engine = GuardEngine::new(Limits::default())?;
    let mut specification = Policy {
        id: sentinel.into(),
        ..Policy::default()
    };
    specification.rules[0].id = sentinel.into();
    let policy = engine.validate_policy(specification)?;
    for _ in 0..64 {
        let snapshot = engine.capture_text(&input)?;
        let job = engine.start_text(&snapshot, policy.clone())?;
        let result = wait(job.completion())?;
        if result.status != Status::Complete || result.action != Action::Redact {
            return Err("privacy canary did not complete".into());
        }
        let artifact = job.read_redacted_text()?;
        if artifact.contains("4111111111111111") || artifact.contains("123-45-6789") {
            return Err("privacy canary artifact failed".into());
        }
        job.release();
        snapshot.release();
    }
    let impact = engine.impact_metrics();
    let exported = engine.export_impact_metrics_json()?;
    if impact.texts_evaluated != 64
        || impact.texts_flagged != 64
        || impact.texts_redacted != 64
        || exported.contains(sentinel)
        || exported.contains("4111111111111111")
    {
        return Err("impact snapshot failed".into());
    }
    let diagnostics = serde_json::to_string(&engine.diagnostics())?;
    if diagnostics.contains(sentinel) || diagnostics.contains("4111111111111111") {
        return Err("diagnostic allowlist failed".into());
    }
    if engine.capture_utf8(&[0xff]).err() != Some(Error::InvalidEncoding) {
        return Err("encoding rejection failed".into());
    }
    wait(engine.close());
    println!(
        "{}",
        serde_json::json!({"schemaVersion":1,"evaluations":64,"diagnosticAllowlist":true,"artifactGate":true,"passed":true})
    );
    Ok(())
}
