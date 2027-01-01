use crate::{Error, Finding, packs::Descriptor};
use unicode_normalization::UnicodeNormalization;
use unicode_segmentation::UnicodeSegmentation;
use zeroize::Zeroizing;

#[derive(Clone, Copy)]
struct Segment {
    normalized_start: u32,
    normalized_end: u32,
    original_start_utf8: u32,
    original_end_utf8: u32,
    original_start_utf16: u32,
    original_end_utf16: u32,
}

/// A conservative range map. Each extended grapheme maps to its entire original range.
/// Identifier normalization does not rewrite the separate credential detector input.
pub(crate) struct TextView {
    pub text: Zeroizing<String>,
    segments: Vec<Segment>,
}

pub(crate) fn is_stripped_identifier_char(c: char) -> bool {
    matches!(
        c,
        '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}'
    )
}

/// Returns true for characters stripped during obfuscation-folded lexicon normalization
/// (zero-width/bidi characters, combining diacritical marks, and inline `*` obfuscators).
pub(crate) fn is_stripped_lexicon_char(c: char, fold_obfuscation: bool) -> bool {
    if is_stripped_identifier_char(c) {
        return true;
    }
    if fold_obfuscation {
        // Combining Diacritical Marks (U+0300..=U+036F) + inline asterisk obfuscation (e.g. f*u*c*k).
        return matches!(c, '\u{0300}'..='\u{036F}' | '*');
    }
    false
}

/// Curated context-free homoglyph & leetspeak fold for obfuscated abusive/injection lexicons.
/// Preserves non-Latin scripts (Devanagari, Arabic, CJK, etc.) untouched unless a specific
/// Latin lookalike confusable is mapped.
fn fold_lexicon_char(c: char) -> char {
    match c {
        // Common Cyrillic lookalikes (lowercase)
        '\u{0430}' => 'a', // а
        '\u{0435}' => 'e', // е
        '\u{0454}' => 'e', // є
        '\u{0456}' => 'i', // і
        '\u{0457}' => 'i', // ї
        '\u{0458}' => 'j', // ј
        '\u{043A}' => 'k', // к
        '\u{043C}' => 'm', // м
        '\u{043E}' => 'o', // о
        '\u{0440}' => 'p', // р
        '\u{0441}' => 'c', // с
        '\u{0455}' => 's', // ѕ
        '\u{0442}' => 't', // т
        '\u{0443}' => 'y', // у
        '\u{0445}' => 'x', // х
        '\u{04BB}' => 'h', // һ
        '\u{0501}' => 'd', // ԁ
        '\u{051B}' => 'q', // ԛ
        '\u{051D}' => 'w', // ԝ
        // Common Greek lookalikes (lowercase)
        '\u{03B1}' => 'a', // α
        '\u{03B5}' => 'e', // ε
        '\u{03B9}' => 'i', // ι
        '\u{03BA}' => 'k', // κ
        '\u{03BD}' => 'v', // ν
        '\u{03BF}' => 'o', // ο
        '\u{03C1}' => 'p', // ρ
        '\u{03C4}' => 't', // τ
        '\u{03C5}' => 'u', // υ
        '\u{03C7}' => 'x', // χ
        // Common Armenian lookalikes
        '\u{0578}' => 'n', // ո
        '\u{0570}' => 'h', // հ
        '\u{057D}' => 'u', // ս
        // Leetspeak substitutions (keep sentence-ending punctuation like '!' as boundaries)
        '0' => 'o',
        '1' => 'i',
        '3' => 'e',
        '4' | '@' => 'a',
        '5' | '$' => 's',
        '7' => 't',
        '8' => 'b',
        other => other,
    }
}

// ASCII is invariant under NFKC and NFD. Case conversion and the curated
// substitutions preserve byte width for every retained ASCII scalar.
fn folded_ascii(byte: u8) -> Option<char> {
    let c = char::from(byte);
    (!is_stripped_lexicon_char(c, true)).then(|| fold_lexicon_char(c.to_ascii_lowercase()))
}

/// Normalizes a lexicon term or allowlist entry using the engine's exact lexicon pipeline:
/// NFKC + zero-width/bidi stripping + Unicode lowercase, plus optional NFD diacritic strip,
/// curated Cyrillic/Greek homoglyph folding, and leetspeak folding when `fold_obfuscation` is true.
///
/// Rejects empty inputs or terms exceeding `max_bytes` (before or after normalization)
/// with [`Error::InvalidPolicy`].
pub fn normalize_lexicon_term(term: &str, fold_obfuscation: bool) -> Result<String, Error> {
    normalize_lexicon_term_bounded(term, fold_obfuscation, 4096)
}

pub(crate) fn normalize_lexicon_term_bounded(
    term: &str,
    fold_obfuscation: bool,
    max_bytes: usize,
) -> Result<String, Error> {
    if term.is_empty() || term.len() > max_bytes {
        return Err(Error::InvalidPolicy);
    }
    let mut out = String::with_capacity(term.len());
    // Session setup normalizes the complete built-in dictionary. Terms
    // need no span map, so even CRLF can be folded byte by byte here.
    if fold_obfuscation && term.is_ascii() {
        out.extend(term.bytes().filter_map(folded_ascii));
        return if out.is_empty() || out.len() > max_bytes {
            Err(Error::InvalidPolicy)
        } else {
            Ok(out)
        };
    }
    for cluster in term.graphemes(true) {
        if fold_obfuscation {
            for c in cluster.nfkc() {
                for d in c.nfd() {
                    if is_stripped_lexicon_char(d, true) {
                        continue;
                    }
                    for lc in d.to_lowercase() {
                        let mapped = fold_lexicon_char(lc);
                        if out.len() + mapped.len_utf8() > max_bytes {
                            return Err(Error::InvalidPolicy);
                        }
                        out.push(mapped);
                    }
                }
            }
        } else {
            for c in cluster.nfkc() {
                if is_stripped_lexicon_char(c, false) {
                    continue;
                }
                for lc in c.to_lowercase() {
                    if out.len() + lc.len_utf8() > max_bytes {
                        return Err(Error::InvalidPolicy);
                    }
                    out.push(lc);
                }
            }
        }
    }
    if out.is_empty() {
        return Err(Error::InvalidPolicy);
    }
    Ok(out)
}

/// Normalizes an identifier-view allowlist term using the engine's exact NFKC,
/// ASCII uppercase, and invisible-character stripping pipeline.
///
/// Rejects empty inputs or terms exceeding the 4,096-byte allowlist entry budget
/// (before or after normalization) with [`Error::InvalidPolicy`].
pub fn normalize_allowlist_term(term: &str) -> Result<String, Error> {
    if term.is_empty() || term.len() > 4096 {
        return Err(Error::InvalidPolicy);
    }
    let mut out = String::with_capacity(term.len());
    for cluster in term.graphemes(true) {
        for c in cluster.nfkc() {
            if is_stripped_identifier_char(c) {
                continue;
            }
            if out.len() + c.len_utf8() > 4096 {
                return Err(Error::InvalidPolicy);
            }
            out.push(c.to_ascii_uppercase());
        }
    }
    if out.is_empty() {
        return Err(Error::InvalidPolicy);
    }
    Ok(out)
}

impl TextView {
    pub fn new(input: &str, max: usize, interrupted: impl FnMut() -> bool) -> Result<Self, Error> {
        Self::new_bounded(input, max, None, None, interrupted)
    }

    /// Builds a lossless normalized view for lexicon/sensitive-word detectors.
    /// Completely isolated from `TextView::new` (identifier view) and original secret views.
    pub fn new_lexicon(
        input: &str,
        max: usize,
        fold_obfuscation: bool,
        max_invisible_run_bytes: Option<usize>,
        max_grapheme_bytes: Option<usize>,
        mut interrupted: impl FnMut() -> bool,
    ) -> Result<Self, Error> {
        let mut text = Zeroizing::new(String::new());
        let mut segments = Vec::new();
        let mut utf16 = 0u32;
        let mut invisible_run_bytes = 0usize;
        for (start, cluster) in input.grapheme_indices(true) {
            if interrupted() {
                return Err(Error::ResourceLimit);
            }
            if max_grapheme_bytes.is_some_and(|cap| cluster.len() > cap) {
                return Err(Error::ResourceLimit);
            }
            let ns = text.len();
            // One-byte graphemes are already NFKC and NFD. Keep the same
            // per-grapheme limits and span mapping, including the slow path
            // for CRLF and ASCII bases with combining marks.
            if fold_obfuscation && cluster.len() == 1 {
                if let Some(mapped) = folded_ascii(cluster.as_bytes()[0]) {
                    if text.len() + mapped.len_utf8() > max {
                        return Err(Error::ResourceLimit);
                    }
                    text.push(mapped);
                }
            } else if fold_obfuscation {
                for c in cluster.nfkc() {
                    for d in c.nfd() {
                        if is_stripped_lexicon_char(d, true) {
                            continue;
                        }
                        for lc in d.to_lowercase() {
                            let mapped = fold_lexicon_char(lc);
                            if text.len() + mapped.len_utf8() > max {
                                return Err(Error::ResourceLimit);
                            }
                            text.push(mapped);
                        }
                    }
                }
            } else {
                for c in cluster.nfkc() {
                    if is_stripped_lexicon_char(c, false) {
                        continue;
                    }
                    for lc in c.to_lowercase() {
                        if text.len() + lc.len_utf8() > max {
                            return Err(Error::ResourceLimit);
                        }
                        text.push(lc);
                    }
                }
            }
            let end16 = utf16 + cluster.encode_utf16().count() as u32;
            if text.len() > ns {
                invisible_run_bytes = 0;
                segments.push(Segment {
                    normalized_start: ns as u32,
                    normalized_end: text.len() as u32,
                    original_start_utf8: start as u32,
                    original_end_utf8: (start + cluster.len()) as u32,
                    original_start_utf16: utf16,
                    original_end_utf16: end16,
                });
            } else {
                invisible_run_bytes = invisible_run_bytes.saturating_add(cluster.len());
                if max_invisible_run_bytes.is_some_and(|cap| invisible_run_bytes > cap) {
                    return Err(Error::ResourceLimit);
                }
            }
            utf16 = end16;
        }
        Ok(Self { text, segments })
    }

    pub fn new_bounded(
        input: &str,
        max: usize,
        max_invisible_run_bytes: Option<usize>,
        max_grapheme_bytes: Option<usize>,
        mut interrupted: impl FnMut() -> bool,
    ) -> Result<Self, Error> {
        let mut text = Zeroizing::new(String::new());
        let mut segments = Vec::new();
        let mut utf16 = 0u32;
        let mut invisible_run_bytes = 0usize;
        for (start, cluster) in input.grapheme_indices(true) {
            if interrupted() {
                return Err(Error::ResourceLimit);
            }
            if max_grapheme_bytes.is_some_and(|cap| cluster.len() > cap) {
                return Err(Error::ResourceLimit);
            }
            let ns = text.len();
            for c in cluster.nfkc() {
                // Only the identifier view strips these obfuscators. Original content is retained.
                if is_stripped_identifier_char(c) {
                    continue;
                }
                if text.len() + c.len_utf8() > max {
                    return Err(Error::ResourceLimit);
                }
                text.push(c.to_ascii_uppercase());
            }
            let end16 = utf16 + cluster.encode_utf16().count() as u32;
            if text.len() > ns {
                invisible_run_bytes = 0;
                segments.push(Segment {
                    normalized_start: ns as u32,
                    normalized_end: text.len() as u32,
                    original_start_utf8: start as u32,
                    original_end_utf8: (start + cluster.len()) as u32,
                    original_start_utf16: utf16,
                    original_end_utf16: end16,
                });
            } else {
                invisible_run_bytes = invisible_run_bytes.saturating_add(cluster.len());
                if max_invisible_run_bytes.is_some_and(|cap| invisible_run_bytes > cap) {
                    return Err(Error::ResourceLimit);
                }
            }
            utf16 = end16;
        }
        Ok(Self { text, segments })
    }

    /// Maps a normalized byte offset to the conservative original UTF-8 byte offset
    /// that starts its containing (or next) original grapheme.
    pub fn original_start_for_norm(&self, norm_pos: usize, original_len: usize) -> usize {
        if norm_pos >= self.text.len() {
            return original_len;
        }
        let idx = self
            .segments
            .partition_point(|s| s.normalized_end as usize <= norm_pos);
        self.segments
            .get(idx)
            .map(|s| s.original_start_utf8 as usize)
            .unwrap_or(original_len)
    }

    /// Returns the original UTF-8 start of the last visible (non-stripped) grapheme
    /// strictly before `before_orig`, or 0 if none exists.
    pub fn last_visible_start_before(&self, before_orig: usize) -> usize {
        let idx = self
            .segments
            .partition_point(|s| (s.original_end_utf8 as usize) <= before_orig);
        idx.checked_sub(1)
            .and_then(|i| self.segments.get(i))
            .map(|s| s.original_start_utf8 as usize)
            .unwrap_or(0)
    }

    pub fn finding(
        &self,
        start: usize,
        end: usize,
        detector: &Descriptor,
        rule: &str,
    ) -> Option<Finding<String>> {
        if start >= end {
            return None;
        }
        let first = self
            .segments
            .partition_point(|s| s.normalized_end as usize <= start);
        let last = self
            .segments
            .partition_point(|s| (s.normalized_start as usize) < end)
            .checked_sub(1)?;
        let a = *self.segments.get(first)?;
        let b = *self.segments.get(last)?;
        Some(Finding {
            start_utf8: a.original_start_utf8,
            end_utf8: b.original_end_utf8,
            start_utf16: a.original_start_utf16,
            end_utf16: b.original_end_utf16,
            detector: detector.id.clone(),
            rule_id: rule.into(),
            category: detector.category.clone(),
            evidence: "deterministicPattern".into(),
        })
    }
}

#[derive(Clone, Copy)]
struct Boundary {
    utf8: u32,
    utf16: u32,
}

enum OriginalIndex {
    Ascii,
    Unicode(Vec<Boundary>),
}

/// Lazily index original spans once per evaluation. ASCII offsets map
/// directly. Unicode findings use two binary searches on grapheme boundaries.
/// There are at most input.len() + 1 entries, each containing two offsets only.
pub(crate) struct OriginalSpans<'a> {
    input: &'a str,
    index: Option<OriginalIndex>,
}

impl<'a> OriginalSpans<'a> {
    pub fn new(input: &'a str) -> Self {
        Self { input, index: None }
    }

    pub fn input(&self) -> &'a str {
        self.input
    }

    /// Returns None if cooperative interruption stops index construction.
    /// Callers supply a nonempty range on original UTF-8 character boundaries.
    pub fn finding(
        &mut self,
        start: usize,
        end: usize,
        detector: &Descriptor,
        rule: &str,
        mut interrupted: impl FnMut() -> bool,
    ) -> Option<Finding<String>> {
        debug_assert!(start < end && end <= self.input.len());
        debug_assert!(self.input.is_char_boundary(start) && self.input.is_char_boundary(end));
        if self.index.is_none() {
            self.index = Some(if self.input.is_ascii() {
                if interrupted() {
                    return None;
                }
                OriginalIndex::Ascii
            } else {
                let mut boundaries = vec![Boundary { utf8: 0, utf16: 0 }];
                let mut utf16 = 0;
                for (offset, cluster) in self.input.grapheme_indices(true) {
                    if interrupted() {
                        return None;
                    }
                    utf16 += cluster.encode_utf16().count() as u32;
                    boundaries.push(Boundary {
                        utf8: (offset + cluster.len()) as u32,
                        utf16,
                    });
                }
                OriginalIndex::Unicode(boundaries)
            });
        }
        let (a, b) = match self.index.as_ref()? {
            OriginalIndex::Ascii => {
                // CRLF is the only multi-byte grapheme in an ASCII string.
                let inside_crlf = |pos: usize| {
                    self.input[..pos].ends_with('\r') && self.input[pos..].starts_with('\n')
                };
                let at = |offset: usize| Boundary {
                    utf8: offset as u32,
                    utf16: offset as u32,
                };
                (
                    at(start - usize::from(inside_crlf(start))),
                    at(end + usize::from(inside_crlf(end))),
                )
            }
            OriginalIndex::Unicode(boundaries) => {
                let first = boundaries.partition_point(|b| b.utf8 as usize <= start) - 1;
                let last = boundaries.partition_point(|b| (b.utf8 as usize) < end);
                (boundaries[first], boundaries[last])
            }
        };
        Some(Finding {
            start_utf8: a.utf8,
            end_utf8: b.utf8,
            start_utf16: a.utf16,
            end_utf16: b.utf16,
            detector: detector.id.clone(),
            rule_id: rule.into(),
            category: detector.category.clone(),
            evidence: "deterministicPattern".into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    // Deliberately retains the pre-index algorithm as an independent equivalence
    // oracle. It is used only on small synthetic test inputs.
    fn custom() -> &'static Descriptor {
        crate::packs::lookup("customRegex@v1").unwrap()
    }
    fn reference_finding(input: &str, start: usize, end: usize) -> Finding<String> {
        let (mut expanded_start, mut expanded_end) = (start, end);
        for (offset, cluster) in input.grapheme_indices(true) {
            let limit = offset + cluster.len();
            if offset <= start && start < limit {
                expanded_start = offset;
            }
            if offset < end && end <= limit {
                expanded_end = limit;
                break;
            }
        }
        Finding {
            start_utf8: expanded_start as u32,
            end_utf8: expanded_end as u32,
            start_utf16: input[..expanded_start].encode_utf16().count() as u32,
            end_utf16: input[..expanded_end].encode_utf16().count() as u32,
            detector: custom().id.clone(),
            rule_id: "test".into(),
            category: custom().category.clone(),
            evidence: "deterministicPattern".into(),
        }
    }

    fn index_is_bounded(spans: &OriginalSpans<'_>) -> bool {
        match &spans.index {
            Some(OriginalIndex::Unicode(boundaries)) => boundaries.len() <= spans.input.len() + 1,
            Some(OriginalIndex::Ascii) => spans.input.is_ascii(),
            None => false,
        }
    }

    #[test]
    fn folded_ascii_matches_term_pipeline_and_preserves_limits() {
        let mut input = String::from("😀e\u{301}\r\n");
        let ascii: String = (0..=127u8).map(char::from).collect();
        let fast = normalize_lexicon_term(&ascii, true).unwrap();
        // A non-ASCII prefix forces the original Unicode term pipeline.
        assert_eq!(
            normalize_lexicon_term(&format!("😀{ascii}"), true).unwrap(),
            format!("😀{fast}")
        );
        assert!(fast.is_ascii());
        assert!(normalize_lexicon_term("***", true).is_err());
        assert!(normalize_lexicon_term_bounded("a*b", true, 2).is_err());
        input.push_str(&ascii);
        input.push_str("*Ａß");
        let view = TextView::new_lexicon(&input, 4096, true, None, None, || false).unwrap();
        let expected = normalize_lexicon_term(&input, true).unwrap();
        assert_eq!(view.text.as_str(), expected);
        let mut offset = 0;
        for (start, cluster) in input.grapheme_indices(true) {
            if cluster == "*" {
                continue;
            }
            let term = normalize_lexicon_term(cluster, true).unwrap();
            let end = offset + term.len();
            let f = view.finding(offset, end, custom(), "test").unwrap();
            assert_eq!(
                (f.start_utf8 as usize, f.end_utf8 as usize),
                (start, start + cluster.len())
            );
            let utf16 = input[..start].encode_utf16().count();
            assert_eq!(
                (f.start_utf16 as usize, f.end_utf16 as usize),
                (utf16, utf16 + cluster.encode_utf16().count())
            );
            offset = end;
        }
        assert_eq!(offset, expected.len());
        for (s, max, run, grapheme) in [
            ("abc", 2, None, None),
            ("a**b", 10, Some(1), None),
            ("\r\n", 10, None, Some(1)),
        ] {
            assert!(matches!(
                TextView::new_lexicon(s, max, true, run, grapheme, || false),
                Err(Error::ResourceLimit)
            ));
        }
        assert!(matches!(
            TextView::new_lexicon("hello", 5, true, None, None, || true),
            Err(Error::ResourceLimit)
        ));
    }

    #[test]
    fn ascii_spans_respect_interruption_and_reuse_the_direct_mapping() {
        let mut spans = OriginalSpans::new("a\r\nb");
        assert!(spans.finding(1, 2, custom(), "test", || true).is_none());
        assert!(spans.index.is_none());
        spans.finding(1, 2, custom(), "test", || false).unwrap();
        assert!(matches!(spans.index, Some(OriginalIndex::Ascii)));
        let actual = spans
            .finding(2, 3, custom(), "test", || panic!("unexpected rescan"))
            .unwrap();
        assert_eq!(actual, reference_finding(spans.input, 2, 3));
    }

    #[test]
    fn original_index_matches_every_character_range_in_grapheme_examples() {
        for input in [
            "\r\nA\r\r\n\nB\r\n",
            "e\u{301}x",
            "😀👩‍👩‍👦🇺🇸z",
            "\r\n\u{200b}４\u{feff}क्‍ष",
            "\u{301}\u{302}a\u{200d}b",
        ] {
            let mut spans = OriginalSpans::new(input);
            let offsets: Vec<_> = input
                .char_indices()
                .map(|(offset, _)| offset)
                .chain(std::iter::once(input.len()))
                .collect();
            for (i, &start) in offsets.iter().enumerate() {
                for &end in &offsets[i + 1..] {
                    let actual = spans
                        .finding(start, end, custom(), "test", || false)
                        .unwrap();
                    assert_eq!(actual, reference_finding(input, start, end));
                }
            }
            assert!(index_is_bounded(&spans));
        }
    }

    #[test]
    fn original_index_is_lazy_reused_and_can_be_interrupted() {
        let input = "a😀e\u{301}z";
        let mut spans = OriginalSpans::new(input);
        assert!(spans.index.is_none());
        let mut checks = 0;
        assert!(
            spans
                .finding(0, 1, custom(), "test", || {
                    checks += 1;
                    checks == 2
                })
                .is_none()
        );
        assert!(spans.index.is_none());
        spans.finding(0, 1, custom(), "test", || false).unwrap();
        let actual = spans
            .finding(5, 6, custom(), "test", || {
                panic!("an existing index must not rescan the original text")
            })
            .unwrap();
        assert_eq!(actual, reference_finding(input, 5, 6));
    }

    proptest! {
        #[test]
        fn indexed_original_spans_equal_reference(
            parts in prop::collection::vec(
                prop_oneof![
                    any::<char>().prop_map(|c| c.to_string()),
                    prop::sample::select(vec![
                        "e\u{301}", "👩‍👩‍👦", "🇺🇸", "\r\n", "\u{200b}", "４", "क्‍ष",
                    ]).prop_map(str::to_owned),
                ],
                1..32,
            ),
            ranges in prop::collection::vec((any::<u16>(), any::<u16>()), 1..16),
        ) {
            let input = parts.concat();
            let offsets: Vec<_> = input.char_indices().map(|(offset, _)| offset)
                .chain(std::iter::once(input.len())).collect();
            let mut spans = OriginalSpans::new(&input);
            for (a, b) in ranges {
                let a = a as usize % (offsets.len() - 1);
                let b = 1 + b as usize % (offsets.len() - 1);
                let start = offsets[a.min(b - 1)];
                let end = offsets[b.max(a + 1)];
                let actual = spans.finding(start, end, custom(), "test", || false).unwrap();
                prop_assert_eq!(actual, reference_finding(&input, start, end));
            }
            prop_assert!(index_is_bounded(&spans));
        }
    }
}
