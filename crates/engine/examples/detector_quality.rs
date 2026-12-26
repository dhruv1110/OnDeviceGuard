//! Offline exact-span gate for one approved detector/workflow/locale split.
//! Accepts JSONL on stdin. Never print text, labels, policy or individual results.
mod common;
use common::{percentile, wait};
use ondevice_guard_core::{GuardEngine, Limits, Status};
use serde::{Deserialize, Serialize};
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

type Span = (usize, usize, usize, usize);

/// Describe disagreements without changing any reference or gate. These
/// counts use individual spans, unlike the document-level pass criteria.
#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Review {
    exact: usize,
    bracket_only: usize,
    other_overlap: usize,
    missing_at: usize,
    invalid_card: usize,
    outside_iban_v1: usize,
    phone_without_plus: usize,
    other_unmatched: usize,
    unmarked_repeat: usize,
    other_unmarked: usize,
}

impl Review {
    fn inspect(&mut self, detector: &str, text: &str, expected: &[Span], actual: &[Span]) {
        for &range @ (a, b, _, _) in expected {
            let value = &text[a..b];
            if actual.contains(&range) {
                self.exact += 1;
            } else if value.starts_with('[')
                && value.ends_with(']')
                && actual.iter().any(|&(i, j, u, v)| {
                    i == a + 1 && j + 1 == b && u == range.2 + 1 && v + 1 == range.3
                })
            {
                self.bracket_only += 1;
            } else if actual.iter().any(|&(i, j, _, _)| i < b && a < j) {
                self.other_overlap += 1;
            } else if matches!(detector, "emailAddress@v1" | "emailAddress@v2")
                && !value.contains('@')
            {
                self.missing_at += 1;
            } else if detector == "paymentCard@v1"
                && !ondevice_guard_core::luhn(
                    &value
                        .chars()
                        .filter(char::is_ascii_digit)
                        .collect::<String>(),
                )
            {
                self.invalid_card += 1;
            } else if detector == "iban@v1" && !ondevice_guard_core::valid_iban(value) {
                self.outside_iban_v1 += 1;
            } else if matches!(
                detector,
                "phoneNumber@v1" | "internationalPhone@v1" | "internationalPhone@v2"
            ) && !value.starts_with('+')
            {
                self.phone_without_plus += 1;
            } else {
                self.other_unmatched += 1;
            }
        }
        for &(a, b, _, _) in actual {
            if expected.iter().any(|&(i, j, _, _)| i < b && a < j) {
                continue;
            }
            if expected
                .iter()
                .any(|&(i, j, _, _)| text.get(i..j) == text.get(a..b))
            {
                self.unmarked_repeat += 1;
            } else {
                self.other_unmarked += 1;
            }
        }
    }
}

fn screen(pack: &str, detector: &str, minimum: usize, mut input: impl BufRead) -> Option<bool> {
    if !(1..=50_000).contains(&minimum) || !(1..=128).contains(&detector.len()) {
        return None;
    }
    let engine = GuardEngine::new(Limits::default()).ok()?;
    let result = (|| {
        let session = engine.text_session(&[pack]).ok()?;
        let mut review = Review::default();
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
            if report.status != Status::Complete {
                if !seen.insert(text) {
                    return None;
                }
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
            review.inspect(detector, &text, &expected, &actual);
            if !seen.insert(text) {
                return None;
            }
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
           "spanReview": review, "p95Us": percentile(&mut timings, 95), "passed": pass})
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
    fn annotation_hints_never_rewrite_the_gate() {
        let mut review = Review::default();
        review.inspect(
            "emailAddress@v2",
            "[a@b.co] a@b.co other",
            &[(0, 8, 0, 8), (16, 21, 16, 21)],
            &[(1, 7, 1, 7), (9, 15, 9, 15)],
        );
        assert_eq!(review.bracket_only, 1);
        assert_eq!(review.missing_at, 1);
        assert_eq!(review.other_unmarked, 1);
        review.inspect("paymentCard@v1", "1234", &[(0, 4, 0, 4)], &[]);
        assert_eq!(review.invalid_card, 1);
        review.inspect("phoneNumber@v1", "1234567", &[(0, 7, 0, 7)], &[]);
        assert_eq!(review.phone_without_plus, 1);
        let data = r#"{"text":"[a@b.co]","spans":[[0,8]]}
{"text":"ok","spans":[]}
"#;
        assert_eq!(
            screen("contact.email@v2", "emailAddress@v2", 1, data.as_bytes()),
            Some(false)
        );
    }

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
