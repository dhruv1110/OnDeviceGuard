//! Lightweight English spelling classifier. Scores bounded, whole tokens in
//! the existing folded view. No text is retained and no adapter is involved.
use super::profanity_weights::{THRESHOLD, WEIGHTS};
use zeroize::Zeroizing;

pub(super) fn candidates(input: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut offset = 0;
    input
        .split_inclusive(|ch: char| !ch.is_alphanumeric() && ch != '_')
        .filter_map(move |part| {
            let start = offset;
            offset += part.len();
            let word = part.trim_end_matches(|ch: char| !ch.is_alphanumeric() && ch != '_');
            flagged(word).then_some((start, word))
        })
}

fn flagged(word: &str) -> bool {
    if !(4..=24).contains(&word.len()) || !word.bytes().all(|b| b.is_ascii_lowercase()) {
        return false;
    }
    // Binary trigram features: repeated letters cannot multiply one weight.
    // Base 27 is collision-free for a..z with zero as the boundary symbol.
    let mut seen = Zeroizing::new([0u16; 24]);
    let mut score = 0i32;
    let mut letters = word.bytes().map(|b| u16::from(b - b'a' + 1));
    let mut pair = letters.next().unwrap_or(0);
    for (i, value) in letters.chain([0]).enumerate() {
        let key = pair * 27 + value;
        pair = key % (27 * 27);
        if !seen[..i].contains(&key) {
            score += i32::from(WEIGHTS[usize::from(key)]);
        }
        seen[i] = key;
    }
    score >= THRESHOLD
}
