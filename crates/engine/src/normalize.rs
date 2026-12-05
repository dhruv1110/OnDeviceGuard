use crate::{Detector, Error, Finding};
use unicode_normalization::UnicodeNormalization;
use unicode_segmentation::UnicodeSegmentation;
use zeroize::Zeroizing;

#[derive(Clone, Copy)]
struct Segment {
    ns: u32,
    ne: u32,
    os: u32,
    oe: u32,
    us: u32,
    ue: u32,
}

/// A conservative range map. Each extended grapheme maps to its entire original range.
/// Identifier normalization does not rewrite the separate credential detector input.
pub(crate) struct TextView {
    pub text: Zeroizing<String>,
    segments: Vec<Segment>,
}

impl TextView {
    pub fn empty() -> Self {
        Self {
            text: Zeroizing::new(String::new()),
            segments: vec![],
        }
    }
    pub fn new(
        input: &str,
        max: usize,
        mut interrupted: impl FnMut() -> bool,
    ) -> Result<Self, Error> {
        let mut text = Zeroizing::new(String::new());
        let mut segments = Vec::new();
        let mut utf16 = 0u32;
        for (start, cluster) in input.grapheme_indices(true) {
            if interrupted() {
                return Err(Error::ResourceLimit);
            }
            let ns = text.len();
            for c in cluster.nfkc() {
                // Only the identifier view strips these obfuscators. Original content is retained.
                if matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}')
                {
                    continue;
                }
                if text.len() + c.len_utf8() > max {
                    return Err(Error::ResourceLimit);
                }
                text.push(c.to_ascii_uppercase());
            }
            let end16 = utf16 + cluster.encode_utf16().count() as u32;
            if text.len() > ns {
                segments.push(Segment {
                    ns: ns as u32,
                    ne: text.len() as u32,
                    os: start as u32,
                    oe: (start + cluster.len()) as u32,
                    us: utf16,
                    ue: end16,
                });
            }
            utf16 = end16;
        }
        Ok(Self { text, segments })
    }

    pub fn finding(
        &self,
        start: usize,
        end: usize,
        detector: Detector,
        rule: &str,
    ) -> Option<Finding> {
        if start >= end {
            return None;
        }
        let first = self.segments.partition_point(|s| s.ne as usize <= start);
        let last = self
            .segments
            .partition_point(|s| (s.ns as usize) < end)
            .checked_sub(1)?;
        let a = *self.segments.get(first)?;
        let b = *self.segments.get(last)?;
        Some(Finding {
            start_utf8: a.os,
            end_utf8: b.oe,
            start_utf16: a.us,
            end_utf16: b.ue,
            detector,
            rule_id: rule.into(),
            category: detector.category().into(),
            evidence: "deterministicPattern".into(),
        })
    }
}

pub(crate) fn original_finding(
    input: &str,
    start: usize,
    end: usize,
    detector: Detector,
    rule: &str,
) -> Finding {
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
    let (start, end) = (expanded_start, expanded_end);
    Finding {
        start_utf8: start as u32,
        end_utf8: end as u32,
        start_utf16: input[..start].encode_utf16().count() as u32,
        end_utf16: input[..end].encode_utf16().count() as u32,
        detector,
        rule_id: rule.into(),
        category: detector.category().into(),
        evidence: "deterministicPattern".into(),
    }
}
