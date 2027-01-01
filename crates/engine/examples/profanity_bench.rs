//! Paired full-session screen for the supplemental English model.
//! Run from the repository root. Emits only aggregate counts and timings.
mod common;
use common::{percentile, wait};
use ondevice_guard_core::{GuardEngine, Limits, Status, packs::ids};
use serde_json::json;
use std::time::Instant;

fn main() {
    let groups: std::collections::BTreeMap<String, Vec<String>> =
        serde_json::from_slice(&std::fs::read("tools/bench/profanity_eval.json").unwrap()).unwrap();
    // Frozen synthetic regression screen. Contextual false alarms are
    // measured separately from benign spelling controls.
    assert_eq!(groups.len(), 4);
    let engine = GuardEngine::new(Limits::default()).unwrap();
    let sessions = [
        ids::MODERATION_PROFANITY_EN_V2,
        ids::MODERATION_PROFANITY_LITE_EN_V1,
    ]
    .map(|id| engine.text_session(&[id]).unwrap());
    let mut timings = [Vec::new(), Vec::new()];
    for (group, texts) in groups {
        let mut hits = [0usize; 2];
        let mut extra = 0;
        for text in &texts {
            let mut found = [false; 2];
            for round in 0..=20 {
                for index in [round % 2, 1 - round % 2] {
                    let start = Instant::now();
                    let result = wait(sessions[index].evaluate(text)).unwrap();
                    let elapsed = start.elapsed().as_nanos();
                    assert_eq!(result.status, Status::Complete);
                    let matched = !result.findings.is_empty();
                    if round == 0 {
                        found[index] = matched;
                        hits[index] += usize::from(matched);
                    } else {
                        assert_eq!(found[index], matched);
                        timings[index].push(elapsed);
                    }
                }
            }
            assert!(!found[0] || found[1]);
            extra += usize::from(!found[0] && found[1]);
        }
        match group.as_str() {
            "keyword" => assert_eq!(hits, [16, 16]),
            "variant" => assert!(texts.len() == 40 && hits[0] == 0 && hits[1] >= 21),
            "benign" => assert!(texts.len() == 64 && hits == [0, 0]),
            "context" => assert_eq!(hits, [4, 8]),
            _ => panic!("Unknown screen"),
        }
        println!(
            "{}",
            json!({"slice":group,"documents":texts.len(),"keyword":hits[0],"combined":hits[1],"added":extra})
        );
    }
    for (label, times) in ["keyword", "combined"].into_iter().zip(&mut timings) {
        println!(
            "{}",
            json!({"pack":label,"checks":times.len(),"p50Ns":percentile(times,50),"p95Ns":percentile(times,95)})
        );
    }
    wait(engine.close());
}
