//! Paired full-session screen for the supplemental English model.
//! Run from the repository root. Emits only aggregate counts and timings.
mod common;
use common::{percentile, wait};
use ondevice_guard_core::{GuardEngine, Limits, Status, packs::ids};
use serde_json::json;
use std::time::Instant;

fn main() {
    let mut groups: std::collections::BTreeMap<String, Vec<String>> =
        serde_json::from_slice(&std::fs::read("tools/bench/profanity_eval.json").unwrap()).unwrap();
    // Frozen synthetic regression screen. Contextual false alarms are
    // measured separately from benign spelling controls.
    assert_eq!(groups.len(), 4);
    let challenge: std::collections::BTreeMap<String, Vec<String>> =
        serde_json::from_slice(&std::fs::read("tools/bench/lite_challenge.json").unwrap()).unwrap();
    groups.extend(challenge);
    assert_eq!(groups.len(), 7);
    let engine = GuardEngine::new(Limits::default()).unwrap();
    let sessions = [
        ids::MODERATION_PROFANITY_EN_V2,
        ids::MODERATION_PROFANITY_LITE_EN_V1,
        ids::MODERATION_PROFANITY_LITE_EN_V2,
    ]
    .map(|id| engine.text_session(&[id]).unwrap());
    let mut timings = [Vec::new(), Vec::new(), Vec::new()];
    for (group, texts) in groups {
        let mut hits = [0usize; 3];

        for text in &texts {
            let mut found = [false; 3];
            for round in 0..=21 {
                for i in 0..3 {
                    let index = (round + i) % 3;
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
                        if !group.starts_with("new_") {
                            timings[index].push(elapsed);
                        }
                    }
                }
            }
            assert!(!found[0] || (found[1] && found[2]));
            if matches!(group.as_str(), "variant" | "new_positive") {
                assert!(!found[1] || found[2], "Lost a previous positive");
            }
        }
        match group.as_str() {
            "keyword" => assert_eq!(hits, [16, 16, 16]),
            "variant" => assert!(texts.len() == 40 && hits == [0, 21, 40]),
            "benign" => assert!(texts.len() == 64 && hits == [0, 0, 0]),
            "context" => assert_eq!(hits, [4, 8, 4]),
            "new_positive" => assert_eq!(hits, [0, 14, 22]),
            "new_negative" => assert_eq!(hits, [0, 0, 0]),
            "new_context" => assert_eq!(hits, [4, 9, 4]),
            _ => panic!("Unknown screen"),
        }
        println!(
            "{}",
            json!({"slice":group,"documents":texts.len(),"keyword":hits[0],"lite_v1":hits[1],"lite_v2":hits[2]})
        );
    }
    for (label, times) in ["keyword", "lite_v1", "lite_v2"]
        .into_iter()
        .zip(&mut timings)
    {
        println!(
            "{}",
            json!({"pack":label,"checks":times.len(),"p50Ns":percentile(times,50),"p95Ns":percentile(times,95)})
        );
    }
    stress(&engine, std::env::args().any(|a| a == "--stress"));
    wait(engine.close());
}

// Cross product of 512 distinct run-collapsed families with 4096 surfaces.
// Four different runs each take one of four lengths and one of two cases.
// Neither the corpus nor the timing code belongs in the detector.
fn stress(engine: &GuardEngine, full: bool) {
    let sessions = [
        ids::MODERATION_PROFANITY_LITE_EN_V1,
        ids::MODERATION_PROFANITY_LITE_EN_V2,
    ]
    .map(|id| engine.text_session(&[id]).unwrap());
    let mut canonical = std::collections::HashSet::new();
    let families: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string("tools/bench/lite_stress.json").unwrap())
            .unwrap();
    for group in ["positive", "negative"] {
        let mut hits = [0usize; 2];
        let mut count = 0;
        let mut input = String::with_capacity(24);
        for stem in families[group].as_array().unwrap() {
            for suffix in families["suffix"].as_array().unwrap() {
                let base = format!("{}{}", stem.as_str().unwrap(), suffix.as_str().unwrap());
                let mut key = base.as_bytes().to_vec();
                key.dedup();
                assert!(key.len() >= 4 && base.len() <= 12 && canonical.insert(key));
                for mut bits in 0..if full { 4096 } else { 1 } {
                    input.clear();
                    let mut previous = None;
                    let mut runs = 0;
                    for c in base.chars() {
                        if previous != Some(c) && runs < 4 {
                            runs += 1;
                            let letter = if bits & 4 == 0 {
                                c
                            } else {
                                c.to_ascii_uppercase()
                            };
                            input.extend(std::iter::repeat_n(letter, (bits & 3) + 1));
                            bits >>= 3;
                        } else {
                            input.push(c);
                        }
                        previous = Some(c);
                    }
                    for (i, session) in sessions.iter().enumerate() {
                        let report = wait(session.evaluate(&input)).unwrap();
                        assert_eq!(report.status, Status::Complete);
                        if !report.findings.is_empty() {
                            hits[i] += 1;
                            assert_eq!(report.findings.len(), 1);
                            let f = &report.findings[0];
                            assert_eq!((f.start_utf8, f.end_utf8 as usize), (0, input.len()));
                        }
                    }
                    count += 1;
                }
            }
        }
        assert_eq!(count, if full { 1_048_576 } else { 256 });
        let expected = match (group, full) {
            ("positive", false) => [210, 254],
            ("positive", true) => [489648, 1040384],
            ("negative", false) => [23, 0],
            ("negative", true) => [14032, 0],
            _ => unreachable!(),
        };
        assert_eq!(hits, expected);
        println!(
            "{}",
            json!({"slice":group,"documents":count,"lite_v1":hits[0],"lite_v2":hits[1]})
        );
    }
}
