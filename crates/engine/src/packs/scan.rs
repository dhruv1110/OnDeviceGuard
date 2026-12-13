use super::{Algorithm, InputView, compiler::CompiledRule, regional};
use crate::Finding;
use crate::detectors::{
    CARD, IBAN_LENGTHS, IBAN_START, PRIVATE, SSN, SSN_CONTEXT, ScanFailure, iban_in, luhn,
    valid_ssn,
};
use crate::normalize::{OriginalSpans, TextView};

/// All algorithms emit only candidate boundaries. This sink owns mapping, quotas and exclusions.
pub(crate) fn scan(
    compiled: &CompiledRule,
    view: Option<&TextView>,
    original_spans: &mut OriginalSpans<'_>,
    max: usize,
    mut interrupted: impl FnMut() -> bool,
) -> Result<Vec<Finding<String>>, ScanFailure> {
    let detector = compiled.descriptor;
    let kind = detector.algorithm;
    let original = original_spans.input();
    let normalized = detector.view == InputView::Identifier;
    let input = if normalized {
        &view.ok_or(ScanFailure::NormalizationLimit)?.text[..]
    } else {
        original
    };
    let mut out = Vec::new();
    let mut add = |start: usize, end: usize| -> Result<(), ScanFailure> {
        if interrupted() {
            return Err(ScanFailure::Interrupted);
        }
        let matched = input.get(start..end).ok_or(ScanFailure::InvalidCandidate)?;
        if matched.is_empty() || compiled.rule.allowlist.iter().any(|s| s == matched) {
            return Ok(());
        }
        if out.len() >= max {
            return Err(ScanFailure::FindingLimit);
        }
        let mut finding = if normalized {
            view.and_then(|v| v.finding(start, end, detector, &compiled.rule.id))
                .ok_or(ScanFailure::InvalidCandidate)?
        } else {
            original_spans
                .finding(start, end, detector, &compiled.rule.id, &mut interrupted)
                .ok_or(ScanFailure::Interrupted)?
        };
        finding.evidence = detector.evidence.clone();
        out.push(finding);
        Ok(())
    };
    match kind {
        Algorithm::Card => {
            for m in CARD.find_iter(input) {
                let digits = zeroize::Zeroizing::new(
                    m.as_str()
                        .chars()
                        .filter(char::is_ascii_digit)
                        .collect::<String>(),
                );
                if luhn(&digits) {
                    add(m.start(), m.end())?;
                }
            }
        }
        Algorithm::Ssn => {
            for m in SSN.find_iter(input) {
                if valid_ssn(&zeroize::Zeroizing::new(m.as_str().replace('-', ""))) {
                    add(m.start(), m.end())?;
                }
            }
            for c in SSN_CONTEXT.captures_iter(input) {
                let m = c.get(1).unwrap();
                if valid_ssn(m.as_str()) {
                    add(m.start(), m.end())?;
                }
            }
        }
        Algorithm::Iban | Algorithm::IbanExtended => {
            let lengths = if kind == Algorithm::Iban {
                IBAN_LENGTHS
            } else {
                super::regional::ADDITIONAL_IBAN
            };
            for head in IBAN_START.find_iter(input) {
                let Some((_, expected)) = lengths.iter().find(|(c, _)| *c == &head.as_str()[..2])
                else {
                    continue;
                };
                let mut compact = zeroize::Zeroizing::new(String::new());
                let mut end = head.start();
                for (i, c) in input[head.start()..].char_indices().take(100) {
                    if c == ' ' {
                        continue;
                    }
                    if !c.is_ascii_alphanumeric() {
                        break;
                    }
                    compact.push(c);
                    end = head.start() + i + c.len_utf8();
                    if compact.len() == *expected {
                        break;
                    }
                }
                let boundary = input[end..]
                    .chars()
                    .next()
                    .is_none_or(|c| !c.is_ascii_alphanumeric());
                if boundary && iban_in(&compact, lengths) {
                    add(head.start(), end)?;
                }
            }
        }
        Algorithm::PrivateKey => {
            for c in PRIVATE.captures_iter(input) {
                let header = c.get(0).unwrap();
                let footer = format!("-----END {}-----", &c[1]);
                let tail = &input[header.end()..];
                let Some(offset) = tail.find(&footer) else {
                    return Err(ScanFailure::UnterminatedPrivateKey);
                };
                if offset > 65_536 {
                    return Err(ScanFailure::PrivateKeyLimit);
                }
                let body = &tail[..offset];
                if body.chars().filter(|c| !c.is_whitespace()).count() >= 16
                    && body
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"+/=\r\n\t ".contains(&b))
                {
                    add(header.start(), header.end() + offset + footer.len())?;
                } else {
                    return Err(ScanFailure::MalformedPrivateKey);
                }
            }
        }

        Algorithm::Custom => {
            for m in compiled
                .regex
                .as_ref()
                .ok_or(ScanFailure::InvalidCandidate)?
                .find_iter(input)
            {
                add(m.start(), m.end())?;
            }
        }
        _ => {
            let regex = detector
                .expression()
                .ok()
                .flatten()
                .ok_or(ScanFailure::InvalidCandidate)?;
            for caps in regex.captures_iter(input) {
                let m = caps
                    .name("value")
                    .or_else(|| caps.get(0))
                    .ok_or(ScanFailure::InvalidCandidate)?;
                if let Some((start, end)) = regional::candidate(kind, input, m.start(), m.end())? {
                    add(start, end)?;
                }
            }
        }
    }
    Ok(out)
}
