#![no_main]
use libfuzzer_sys::fuzz_target;
use ondevice_guard_core::{GuardEngine, Limits};
use std::sync::LazyLock;
static ENGINE: LazyLock<GuardEngine> =
    LazyLock::new(|| GuardEngine::new(Limits::default()).unwrap());
fuzz_target!(|document: &str| {
    if let Ok(plan) = ENGINE.compile_plan(document) {
        let _ = plan.describe();
    }
});
