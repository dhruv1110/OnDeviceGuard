#![no_main]
use libfuzzer_sys::fuzz_target;
use ondevice_guard_core::*;
use std::sync::{Arc, LazyLock};
static ENGINE: LazyLock<GuardEngine> =
    LazyLock::new(|| GuardEngine::new(Limits::default()).unwrap());
static PLAN: LazyLock<Arc<ExecutionPlan>> = LazyLock::new(|| {
    ENGINE
        .validate_policy(Policy::default())
        .unwrap()
        .execution_plan()
});
fuzz_target!(|data: &[u8]| {
    let Some((&n, bytes)) = data.split_first() else {
        return;
    };
    if bytes.len() > 4096 {
        return;
    }
    let run = |size| {
        let s = ENGINE
            .start_stream(PLAN.clone(), StreamConfig::default_for_plan(&PLAN))
            .unwrap();
        let mut text = String::new();
        for chunk in bytes.chunks(size) {
            match s.push_utf8(chunk) {
                Ok(StreamStep::Emit { text: part, .. }) => text.push_str(&part),
                _ => {
                    s.release();
                    return None;
                }
            }
        }
        let end = s.finish().ok()?;
        s.release();
        if end.held {
            return None;
        }
        text.push_str(&end.emitted_text);
        Some((text, end.report.action))
    };
    let split = run(usize::from(n) + 1);
    if std::str::from_utf8(bytes).is_err() {
        assert!(split.is_none());
    } else if let (Some(a), Some(b)) = (split, run(bytes.len().max(1))) {
        assert!(a == b);
    }
});
