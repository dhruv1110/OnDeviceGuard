//! Offline exact-span gate for one approved detector/workflow/locale split.
//! Accepts JSONL on stdin. Never print text, labels, policy or individual results.
mod common;
use common::{percentile, wait};
use ondevice_guard_core::{GuardEngine, Limits, Status};
use serde::Deserialize;
use serde_json::json;
use std::collections::HashSet;
use std::io::{BufRead, Read};
use std::time::Instant;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Sample {
    text: String,
    spans: Vec<[usize; 2]>,
}

fn screen(pack: &str, detector: &str, minimum: usize, mut input: impl BufRead) -> Option<bool> {
    if !(1..=50_000).contains(&minimum) || !(1..=128).contains(&detector.len()) {
        return None;
    }
    let engine = GuardEngine::new(Limits::default()).ok()?;
    let result = (|| {
        let session = engine.text_session(&[pack]).ok()?;
        let mut timings = vec![];
        let mut seen = HashSet::new();
        let (mut fp, mut missed, mut wrong_span, mut incomplete) = (0, 0, 0, 0);
        let (mut total, mut positive) = (0, 0);
        let mut line = vec![];
        loop {
            line.clear();
            let n = input
                .by_ref()
                .take(65_537)
                .read_until(b'\n', &mut line)
                .ok()?;
            if n == 0 {
                break;
            }
            total += n;
            if n > 65_536 || total > 32 * 1024 * 1024 || timings.len() >= 100_000 {
                return None;
            }
            let Sample { text, spans } = serde_json::from_slice(&line).ok()?;
            if text.trim().is_empty() || text.len() > 8192 || spans.len() > 64 {
                return None;
            }
            let mut expected = vec![];
            let mut previous = 0;
            for [start, end] in spans {
                if start < previous || start >= end {
                    return None;
                }
                expected.push((
                    start,
                    end,
                    text.get(..start)?.encode_utf16().count(),
                    text.get(..end)?.encode_utf16().count(),
                ));
                previous = end;
            }
            positive += usize::from(!expected.is_empty());
            let start = Instant::now();
            let report = wait(session.evaluate(&text)).ok()?;
            timings.push(start.elapsed().as_micros());
            if !seen.insert(text) {
                return None;
            }
            if report.status != Status::Complete {
                incomplete += 1;
                continue;
            }
            let mut actual = report
                .findings
                .iter()
                .filter(|f| f.detector == detector)
                .map(|f| {
                    (
                        f.start_utf8 as usize,
                        f.end_utf8 as usize,
                        f.start_utf16 as usize,
                        f.end_utf16 as usize,
                    )
                })
                .collect::<Vec<_>>();
            actual.sort_unstable();
            if expected.is_empty() {
                if !report.can_submit() || !report.findings.is_empty() {
                    fp += 1;
                }
            } else if actual.is_empty() {
                missed += 1;
            } else if actual != expected
                || actual.len() != report.findings.len()
                || report.can_submit()
            {
                wrong_span += 1;
            }
        }
        let benign = timings.len() - positive;
        if positive.min(benign) < minimum {
            return None;
        }
        let pass = fp + missed + wrong_span + incomplete == 0;
        println!(
            "{}",
            json!({"positive": positive, "benign": benign, "falsePositives": fp,
           "misses": missed, "spanOrCoverageErrors": wrong_span, "incomplete": incomplete,
           "p95Us": percentile(&mut timings, 95), "passed": pass})
        );
        Some(pass)
    })();
    wait(engine.close());
    result
}

fn main() {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let result = match args.as_slice() {
        [pack, detector, min] => min
            .parse()
            .ok()
            .and_then(|n| screen(pack, detector, n, std::io::stdin().lock())),
        _ => None,
    };
    if result.is_none() {
        eprintln!("Invalid quality split, configuration or evaluation failure");
    }
    if result != Some(true) {
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn incomplete_labels_duplicates_and_inexact_offsets_never_pass() {
        let run = |rows: &str| screen("contact.email@v1", "emailAddress@v1", 1, rows.as_bytes());
        let data =
            "{\"text\":\"😀 a@b.invalid\",\"spans\":[[5,16]]}\n{\"text\":\"ok\",\"spans\":[]}\n";
        assert_eq!(run(data), Some(true));
        assert_eq!(run(&data.replace("[5,16]", "[5,15]")), Some(false));
        assert_eq!(run(&data.replace("[5,16]", "[2,16]")), None);
        assert_eq!(run(&data.repeat(2)), None);
        assert_eq!(run(&data.replace("[5,16]", "")), None);
        assert_eq!(run(&data.replace("ok", "a@b.invalid")), Some(false));
    }
}
