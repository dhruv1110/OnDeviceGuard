//! Measure retained plan memory in a fresh process with an external peak RSS tool.
//! Provide a local benchmark model path and a bounded number of compiled plans.
use ondevice_guard_core::{GuardEngine, Limits};
use serde_json::json;

fn run() -> Option<()> {
    let mut args = std::env::args().skip(1);
    let path = args.next()?;
    let count = args.next()?.parse::<usize>().ok()?;
    if !(1..=512).contains(&count)
        || args.next().is_some()
        || std::fs::metadata(&path).ok()?.len() > 262144
    {
        return None;
    }
    let model = std::fs::read_to_string(path).ok()?;
    let document = json!({
        "schemaVersion":3,"id":"memory","version":"1","packs":["contact.all@v1"],
        "semanticEscalation":{"id":"bench","categories":["promptInjection"],"required":true,
        "onMatch":"block","onUnavailable":"needsReview",
        "trigger":{"type":"compactCascade","model":model}}
    })
    .to_string();
    let engine = GuardEngine::new(Limits::default()).ok()?;
    let mut plans = Vec::with_capacity(count);
    for _ in 0..count {
        plans.push(engine.compile_plan(&document).ok()?);
    }
    println!("{}", json!({"plans":std::hint::black_box(plans).len()}));
    Some(())
}

fn main() {
    if run().is_none() {
        eprintln!("Plan memory benchmark failed");
        std::process::exit(1);
    }
}
