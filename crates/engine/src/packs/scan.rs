use super::{
    Algorithm, InputView, LexiconMatchMode,
    compiler::CompiledRule,
    lexicon::{has_unicode_word_boundary_after, has_unicode_word_boundary_before},
    regional,
};
use crate::Finding;
use crate::detectors::{
    CARD, IBAN_LENGTHS, IBAN_START, PRIVATE, SSN, SSN_CONTEXT, ScanFailure, iban_in, luhn,
    valid_ssn,
};
use crate::normalize::{OriginalSpans, TextView};

#[derive(Clone, Copy, Default)]
pub(crate) struct ScanViews<'a> {
    pub identifier: Option<&'a TextView>,
    pub lexicon_folded: Option<&'a TextView>,
    pub lexicon_plain: Option<&'a TextView>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum StreamScanMode {
    Final,
    Streaming,
}

pub(crate) struct ScanOutput {
    pub findings: Vec<Finding<String>>,
    /// Parallel to `findings`: earliest original UTF-8 offset of the full regex/context
    /// match (<= `finding.start_utf8`), so unfinalized findings never trim away required
    /// prefixes like `SSN`, `Authorization: Bearer`, or `password =`.
    pub full_starts: Vec<usize>,
    /// Earliest original UTF-8 byte offset pinned by an open streaming latch
    /// (e.g., an open PEM private-key header or open labeled assignment).
    pub pending_latch_start: Option<usize>,
}

/// All algorithms emit only candidate boundaries. This sink owns mapping, quotas and exclusions.
pub(crate) fn scan(
    compiled: &CompiledRule,
    views: ScanViews<'_>,
    original_spans: &mut OriginalSpans<'_>,
    max: usize,
    interrupted: impl FnMut() -> bool,
) -> Result<Vec<Finding<String>>, ScanFailure> {
    scan_with_mode(
        compiled,
        views,
        original_spans,
        max,
        StreamScanMode::Final,
        interrupted,
    )
    .map(|out| out.findings)
}

/// Streaming-aware scan entry point. In `StreamScanMode::Streaming`, unterminated PEM
/// blocks (within 64 KiB) and unclosed labeled assignments (within 4 KiB) report a
/// `pending_latch_start` instead of immediately failing.
pub(crate) fn scan_with_mode(
    compiled: &CompiledRule,
    views: ScanViews<'_>,
    original_spans: &mut OriginalSpans<'_>,
    max: usize,
    mode: StreamScanMode,
    mut interrupted: impl FnMut() -> bool,
) -> Result<ScanOutput, ScanFailure> {
    let streaming = mode == StreamScanMode::Streaming;
    let detector = compiled.descriptor;
    let kind = detector.algorithm;
    let original = original_spans.input();
    let active_view: Option<&TextView> = match detector.view {
        InputView::Identifier => Some(views.identifier.ok_or(ScanFailure::NormalizationLimit)?),
        InputView::Lexicon => {
            let lex = compiled
                .lexicon_matcher()
                .ok_or(ScanFailure::InvalidCandidate)?;
            let selected = if lex.fold_obfuscation {
                views.lexicon_folded
            } else {
                views.lexicon_plain
            };
            Some(selected.ok_or(ScanFailure::NormalizationLimit)?)
        }
        InputView::Original => None,
    };
    let input = match active_view {
        Some(v) => &v.text[..],
        None => original,
    };
    let mut out = Vec::new();
    let mut full_starts = Vec::new();
    let mut pending_latch_start: Option<usize> = None;
    let mut pin = |pos: usize| {
        pending_latch_start = Some(pending_latch_start.map_or(pos, |old| old.min(pos)));
    };
    let mut add_with_context =
        |full_start: usize, start: usize, end: usize| -> Result<(), ScanFailure> {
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
            let mut finding = if let Some(v) = active_view {
                v.finding(start, end, detector, &compiled.rule.id)
                    .ok_or(ScanFailure::InvalidCandidate)?
            } else {
                original_spans
                    .finding(start, end, detector, &compiled.rule.id, &mut interrupted)
                    .ok_or(ScanFailure::Interrupted)?
            };
            finding.evidence = detector.evidence.clone();
            let orig_full_start = if let Some(v) = active_view {
                v.original_start_for_norm(full_start, original.len())
                    .min(finding.start_utf8 as usize)
            } else {
                full_start.min(finding.start_utf8 as usize)
            };
            full_starts.push(orig_full_start);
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
                    add_with_context(m.start(), m.start(), m.end())?;
                }
            }
        }
        Algorithm::Ssn => {
            for m in SSN.find_iter(input) {
                if valid_ssn(&zeroize::Zeroizing::new(m.as_str().replace('-', ""))) {
                    add_with_context(m.start(), m.start(), m.end())?;
                }
            }
            for c in SSN_CONTEXT.captures_iter(input) {
                let full = c.get(0).unwrap();
                let m = c.get(1).unwrap();
                if valid_ssn(m.as_str()) {
                    add_with_context(full.start(), m.start(), m.end())?;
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
                    add_with_context(head.start(), head.start(), end)?;
                }
            }
        }
        Algorithm::PrivateKey => {
            for c in PRIVATE.captures_iter(input) {
                let header = c.get(0).unwrap();
                let footer = format!("-----END {}-----", &c[1]);
                let tail = &input[header.end()..];
                let Some(offset) = tail.find(&footer) else {
                    if streaming {
                        if tail.len() > 65_536 {
                            return Err(ScanFailure::PrivateKeyLimit);
                        }
                        // Reject immediately if a non-base64 byte appears outside a valid
                        // trailing prefix of the expected footer.
                        let prefix_len = trailing_prefix_len(tail, &footer);
                        let body_prefix = &tail[..tail.len() - prefix_len];
                        if !body_prefix
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"+/=\r\n\t ".contains(&b))
                        {
                            return Err(ScanFailure::MalformedPrivateKey);
                        }
                        pin(header.start());
                        break;
                    }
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
                    add_with_context(
                        header.start(),
                        header.start(),
                        header.end() + offset + footer.len(),
                    )?;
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
                add_with_context(m.start(), m.start(), m.end())?;
            }
        }
        Algorithm::Lexicon
        | Algorithm::WordList
        | Algorithm::PromptInjectionMarkers
        | Algorithm::ProfanityEn
        | Algorithm::ProfanityEnV2 => {
            let lex = compiled
                .lexicon_matcher()
                .ok_or(ScanFailure::InvalidCandidate)?;
            let lex_view = active_view.ok_or(ScanFailure::NormalizationLimit)?;
            for m in lex.matcher.find_iter(input) {
                if lex.match_mode == LexiconMatchMode::WholeWord
                    && (!has_unicode_word_boundary_before(input, m.start())
                        || !has_unicode_word_boundary_after(input, m.end()))
                {
                    continue;
                }
                if lex.fold_obfuscation {
                    // Prevent purely numeric/symbol tokens (e.g. "455", "$50") from
                    // triggering folded leetspeak word matches.
                    let orig_start = lex_view.original_start_for_norm(m.start(), original.len());
                    let orig_end = lex_view
                        .finding(m.start(), m.end(), detector, &compiled.rule.id)
                        .map(|f| f.end_utf8 as usize)
                        .unwrap_or(original.len());
                    let orig_slice = original.get(orig_start..orig_end).unwrap_or("");
                    if !orig_slice.chars().any(char::is_alphabetic) {
                        continue;
                    }
                }
                add_with_context(m.start(), m.start(), m.end())?;
            }
        }
        Algorithm::ProfanityVariantEn | Algorithm::ProfanityVariantEnV2 => {
            let v2 = kind == Algorithm::ProfanityVariantEnV2;
            let view = active_view.ok_or(ScanFailure::NormalizationLimit)?;
            // Exact hits belong to the independently pinned v2 keyword rule.
            let keywords = compiled
                .lexicon_matcher()
                .ok_or(ScanFailure::InvalidCandidate)?;
            for (start, word) in super::profanity::candidates(
                input,
                v2,
                compiled.rule.on_match == crate::Action::NeedsReview,
            ) {
                if keywords.contains_term(word) {
                    continue;
                }
                let end = start + word.len();
                let from = view.original_start_for_norm(start, original.len());
                let to = view.original_start_for_norm(end, original.len());
                if v2 && word == "sht" && !original[from..to].eq_ignore_ascii_case("sh*t") {
                    continue;
                }
                if original[from..to].chars().any(char::is_alphabetic) {
                    add_with_context(start, start, end)?;
                }
            }
        }
        Algorithm::PhoneNumberV2 => {
            let search = detector
                .expression()
                .ok()
                .flatten()
                .ok_or(ScanFailure::InvalidCandidate)?;
            for caps in regional::phone_candidates(search, input) {
                let full = caps.get(0).ok_or(ScanFailure::InvalidCandidate)?;
                let start = caps.name("value").map_or(full.start(), |m| m.start());
                let end = caps.name("extension").map_or(full.end(), |m| m.start());
                if regional::phone_number_v2(input, full.start(), start, end, full.end()) {
                    add_with_context(full.start(), start, full.end())?;
                }
            }
        }
        _ => {
            let regex = detector
                .expression()
                .ok()
                .flatten()
                .ok_or(ScanFailure::InvalidCandidate)?;
            for caps in regex.captures_iter(input) {
                let full = caps.get(0).ok_or(ScanFailure::InvalidCandidate)?;
                let m = caps
                    .name("value")
                    .or_else(|| caps.get(0))
                    .ok_or(ScanFailure::InvalidCandidate)?;
                match regional::candidate(kind, input, full.start(), m.start(), m.end(), streaming)?
                {
                    regional::CandidateMatch::Accepted(start, end) => {
                        add_with_context(full.start(), start, end)?;
                    }
                    regional::CandidateMatch::Ignored => {}
                    regional::CandidateMatch::PendingLatch(start) => pin(start),
                }
            }
        }
    }
    Ok(ScanOutput {
        findings: out,
        full_starts,
        pending_latch_start,
    })
}

pub(crate) fn trailing_prefix_len(tail: &str, needle: &str) -> usize {
    let max = tail.len().min(needle.len().saturating_sub(1));
    for len in (1..=max).rev() {
        if tail.as_bytes().ends_with(&needle.as_bytes()[..len]) {
            return len;
        }
    }
    0
}
