//! English spelling classifiers. The two immutable revisions share the folded
//! view and use packed, read-only INT8 tables. No allocation per token.
use super::profanity_tables::*;
use zeroize::Zeroizing;

// One presence bit per possible trigram. Rank within the block selects
// the coefficient in a densely packed array of nonzero weights.
#[inline]
fn weight(key: u16, mask: &[u64], base: &[u16], values: &[i8]) -> i32 {
    let block = usize::from(key >> 6);
    let bit = 1u64 << (key & 63);
    let present = mask[block];
    if present & bit == 0 {
        return 0;
    }
    let index = usize::from(base[block]) + (present & (bit - 1)).count_ones() as usize;
    i32::from(values[index])
}

fn boundary(c: char) -> bool {
    !c.is_alphanumeric() && c != '_'
}

pub(super) fn candidates(
    input: &str,
    v2: bool,
    review: bool,
) -> impl Iterator<Item = (usize, &str)> {
    let mut offset = 0;
    // Each separator is decoded once. Include the final unterminated word.
    input
        .match_indices(boundary)
        .chain(std::iter::once((input.len(), "")))
        .filter_map(move |(end, separator)| {
            let start = offset;
            offset = end + separator.len();
            if start == end {
                return None;
            }
            let word = &input[start..end];
            if !v2 {
                return flagged_v1(word).then_some((start, word));
            }
            // Narrow masks and euphemisms. Extend only through a whole target,
            // keeping the mapped range in the existing view. A stripped asterisk
            // in "sht" must also be verified in the original by the scanner.
            let tail = &input[start..];
            let hit = match word {
                "sh" | "d" | "b" if separator == "!" => {
                    let mask = [
                        "sh!t",
                        "sh!ts",
                        "sh!tty",
                        "sh!thead",
                        "d!ckhead",
                        "d!ckheads",
                        "b!tch",
                        "b!tches",
                    ]
                    .into_iter()
                    .find(|s| whole_prefix(tail, s))?;
                    &tail[..mask.len()]
                }
                "eff" if whole_prefix(tail, "eff yourself") => &tail[.."eff yourself".len()],
                "sht" => word,
                // Restrict the raw-spelling fallback to common endings.
                // Repeated c in a ch cluster (e.g. fuchsia) is not a ck mask.
                _ if flagged_v2(word) || doubled_c_variant(word) => word,
                _ => return None,
            };
            (!review || !quoted_example(&input[..start], &tail[hit.len()..]))
                .then_some((start, hit))
        })
}

fn doubled_c_variant(word: &str) -> bool {
    matches!(
        word.strip_prefix("fucc"),
        Some("" | "ed" | "ing" | "in" | "er" | "ers" | "boy" | "boi" | "wit" | "head" | "up")
    ) && flagged_v1(word)
}

fn whole_prefix(input: &str, phrase: &str) -> bool {
    input
        .strip_prefix(phrase)
        .is_some_and(|rest| rest.chars().next().is_none_or(boundary))
}

// Only an isolated quoted candidate with an adjacent reporting or teaching
// cue. Keep quotes alone and direct address under review. Bound the search
// independently of document length and never skip another candidate.
fn quoted_example(before: &str, after: &str) -> bool {
    let Some(quote) = before.chars().next_back() else {
        return false;
    };
    let close = match quote {
        '\'' | '"' => quote,
        '‘' => '’',
        '“' => '”',
        _ => return false,
    };
    let Some(right) = after.strip_prefix(close) else {
        return false;
    };
    if !right.chars().next().is_none_or(boundary) {
        return false;
    }
    let left = &before[..before.len() - quote.len_utf8()];
    // Use checked byte windows. If a window splits a scalar, keep the
    // candidate rather than relying on a partial cue.
    let Some(prefix) = left.get(left.len().saturating_sub(64)..) else {
        return false;
    };
    let Some(suffix) = right.get(..right.len().min(32)) else {
        return false;
    };
    let directed = |s: &str| matches!(s, "you" | "your" | "yourself" | "yours" | "u");
    if prefix
        .rsplit(boundary)
        .filter(|s| !s.is_empty())
        .take(3)
        .any(directed)
        || suffix
            .split(boundary)
            .filter(|s| !s.is_empty())
            .take(3)
            .any(directed)
    {
        return false;
    }
    let mut words = prefix.split_ascii_whitespace().rev();
    let cue = words.next().unwrap_or_default();
    match cue {
        "spelling" | "misspelling" | "spellings" | "reported" | "quoted" | "quoting" => true,
        "term" | "word" => {
            suffix.starts_with(" was removed") || suffix.starts_with(" is prohibited")
        }
        "as" => words.next() == Some("such") && words.next() == Some("examples"),
        "compared" => suffix.starts_with(" with ") && suffix.contains("spelling"),
        "text" | "writing" | "expression" | "on" | "used" | "shows" => words.take(4).any(|w| {
            matches!(
                w,
                "report"
                    | "reported"
                    | "reporting"
                    | "filter"
                    | "flag"
                    | "example"
                    | "exercise"
                    | "transcript"
            )
        }),
        _ => false,
    }
}

fn flagged_v1(word: &str) -> bool {
    if !(4..=24).contains(&word.len()) || !word.bytes().all(|b| b.is_ascii_lowercase()) {
        return false;
    }
    let mut seen = Zeroizing::new([0u16; 24]);
    let mut score = 0i32;
    let mut letters = word.bytes().map(|b| u16::from(b - b'a' + 1));
    let mut pair = letters.next().unwrap_or(0);
    for (i, value) in letters.chain([0]).enumerate() {
        let key = pair * 27 + value;
        pair = key % (27 * 27);
        if !seen[..i].contains(&key) {
            score += weight(key, &V1_MASK, &V1_BASE, &V1_VALUE);
        }
        seen[i] = key;
    }
    score >= V1_THRESHOLD
}

// Reject impossible initial pairs before searching the prefix dictionary.
// This index is derived at compile time from the same canonical keys.
static INITIAL: [u32; 32] = {
    let mut out = [0; 32];
    let mut i = 0;
    while i < PREFIXES.len() {
        let mut pair = PREFIXES[i];
        while pair >= 1024 {
            pair >>= 5;
        }
        out[(pair >> 5) as usize] |= 1 << (pair & 31);
        i += 1;
    }
    out
};

fn flagged_v2(word: &str) -> bool {
    if !(3..=24).contains(&word.len()) {
        return false;
    }
    let masked = word.starts_with("f_ck");
    let mut key = 0u32;
    let mut last = 0;
    let mut n = 0;
    for (i, b) in word.bytes().enumerate() {
        if masked && i == 1 {
            continue;
        }
        if !b.is_ascii_lowercase() {
            return false;
        }
        if last != b {
            last = b;
            key = (key << 5) + u32::from(b - 96);
            n += 1;
            if n == 2 && INITIAL[(key >> 5) as usize] & (1 << (key & 31)) == 0 {
                return false;
            }
            if n == 6 || (n >= 4 && ROOTS.contains(&key)) {
                break;
            }
        }
    }
    if PREFIXES.binary_search(&key).is_err() {
        return false;
    }
    // Match the training transform: collapse runs, then count every
    // trigram including a single sentinel at either boundary.
    let (mut a, mut b) = (0u16, 0u16);
    let mut score = 0;
    for (i, ch) in word.bytes().enumerate() {
        if masked && i == 1 {
            continue;
        }
        if !ch.is_ascii_lowercase() {
            return false;
        }
        let c = u16::from(ch - 96);
        if b == c {
            continue;
        }
        if b != 0 {
            score += weight((a * 27 + b) * 27 + c, &V2_MASK, &V2_BASE, &V2_VALUE);
        }
        a = b;
        b = c;
    }
    score + weight((a * 27 + b) * 27, &V2_MASK, &V2_BASE, &V2_VALUE) >= V2_THRESHOLD
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packs::profanity_weights::{THRESHOLD, WEIGHTS};

    #[test]
    fn packed_weights_preserve_v1_and_fit_the_original_budget() {
        assert_eq!(THRESHOLD, V1_THRESHOLD);
        for (i, w) in WEIGHTS.iter().enumerate() {
            assert_eq!(
                weight(i as u16, &V1_MASK, &V1_BASE, &V1_VALUE),
                i32::from(*w)
            );
        }
        let bytes = size_of_val(&INITIAL)
            + size_of_val(&ROOTS)
            + size_of_val(&PREFIXES)
            + size_of_val(&V1_MASK)
            + size_of_val(&V2_MASK)
            + size_of_val(&V1_BASE)
            + size_of_val(&V2_BASE)
            + size_of_val(&V1_VALUE)
            + size_of_val(&V2_VALUE);
        assert!(bytes <= WEIGHTS.len());
    }
}
