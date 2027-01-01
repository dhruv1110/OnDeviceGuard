//! Structural candidate checks only. No directory, network, or issuance lookups.
use super::Algorithm;
use crate::detectors::ScanFailure;
use zeroize::Zeroizing;

// Additional fixed lengths, distinct from the immutable 17-country legacy catalogue.
// Source: SWIFT IBAN Registry release 101, see docs/PACKS.md for subset limits.
pub(crate) const ADDITIONAL_IBAN: &[(&str, usize)] = &[
    ("AD", 24),
    ("AE", 23),
    ("AL", 28),
    ("AZ", 28),
    ("BA", 20),
    ("BG", 22),
    ("BH", 22),
    ("BR", 29),
    ("BY", 28),
    ("CR", 22),
    ("CY", 28),
    ("CZ", 24),
    ("DO", 28),
    ("EE", 20),
    ("EG", 29),
    ("FO", 18),
    ("GE", 22),
    ("GI", 23),
    ("GL", 18),
    ("GR", 27),
    ("GT", 28),
    ("HR", 21),
    ("HU", 28),
    ("IL", 23),
    ("IQ", 23),
    ("IS", 26),
    ("JO", 30),
    ("KW", 30),
    ("KZ", 20),
    ("LB", 28),
    ("LC", 32),
    ("LI", 21),
    ("LT", 20),
    ("LV", 21),
    ("MC", 27),
    ("MD", 24),
    ("ME", 22),
    ("MK", 19),
    ("MR", 27),
    ("MT", 31),
    ("MU", 30),
    ("PK", 24),
    ("PS", 29),
    ("QA", 29),
    ("RO", 24),
    ("RS", 22),
    ("SA", 24),
    ("SC", 31),
    ("SI", 19),
    ("SK", 24),
    ("SM", 27),
    ("ST", 25),
    ("SV", 28),
    ("TL", 23),
    ("TN", 24),
    ("TR", 26),
    ("UA", 29),
    ("VA", 22),
    ("VG", 24),
    ("XK", 20),
];

fn verhoeff(digits: &[u8]) -> bool {
    const P: [[u8; 10]; 8] = [
        [0, 1, 2, 3, 4, 5, 6, 7, 8, 9],
        [1, 5, 7, 6, 2, 8, 3, 0, 9, 4],
        [5, 8, 0, 3, 7, 9, 6, 1, 4, 2],
        [8, 9, 1, 6, 0, 4, 3, 5, 2, 7],
        [9, 4, 5, 3, 1, 2, 6, 8, 7, 0],
        [4, 2, 8, 6, 5, 7, 3, 9, 0, 1],
        [2, 7, 9, 3, 8, 0, 6, 4, 1, 5],
        [7, 0, 4, 6, 9, 1, 3, 2, 5, 8],
    ];
    // Dihedral group multiplication: reflection reverses rotation.
    digits.iter().rev().enumerate().fold(0u8, |a, (i, n)| {
        let b = P[i % 8][*n as usize];
        let rotation = if a < 5 { a + b } else { a + 10 - b };
        rotation % 5 + 5 * u8::from((a < 5) != (b < 5))
    }) == 0
}

fn phone_v2(value: &str) -> bool {
    // The regex bounds the extension and includes it in the finding. Only
    // the base number participates in the calling-code and length checks.
    let base = value.split(['x', 'X']).next().unwrap_or_default();
    if let Some((prefix, rest)) = base.split_once("(0)") {
        let code = prefix.strip_suffix(' ').unwrap_or(prefix);
        if !matches!(code, "+31" | "+33" | "+44" | "+49")
            || rest.contains("(0)")
            || rest.starts_with(')')
        {
            return false;
        }
        let mut number = Zeroizing::new(String::with_capacity(base.len()));
        number.push_str(code);
        number.push_str(rest);
        return phone(&number);
    }
    phone(base)
}

fn balanced_phone_groups(value: &str) -> bool {
    let mut open = false;
    for c in value.bytes() {
        match c {
            b'(' if !open => open = true,
            b')' if open => open = false,
            b'(' | b')' => return false,
            _ => {}
        }
    }
    !open
}

fn labeled_phone(value: &str) -> bool {
    let base = value.split(['x', 'X']).next().unwrap_or_default();
    // No default country. Require a phone label in the regex, balanced
    // formatting and a plausible digit count. Never accept a date as a number.
    let mut digits = base.bytes().filter(u8::is_ascii_digit);
    let Some(first) = digits.next() else {
        return false;
    };
    if digits.all(|d| d == first) || !balanced_phone_groups(base) {
        return false;
    }
    let mut parts = base.split(['-', '/', '.']).map(str::len);
    !matches!(
        (parts.next(), parts.next(), parts.next(), parts.next()),
        (Some(4), Some(1..=2), Some(1..=2), None) | (Some(1..=2), Some(1..=2), Some(4), None)
    )
}

// A Unicode \b in the label branch sends the entire search through the
// slower regex engine on non-ASCII documents, even those without phones.
// Defer that assertion to the actual label starts. Keep the catalog pattern
// as the source of truth for both the grammar and the stream width.
pub(super) fn phone_search_pattern(pattern: &str) -> Result<regex::Regex, crate::Error> {
    let tail = pattern
        .strip_prefix(r"(?:(?i:\b")
        .ok_or(crate::Error::InvalidConfiguration)?;
    regex::Regex::new(&format!("(?:(?i:{tail}")).map_err(|_| crate::Error::InvalidConfiguration)
}

pub(super) fn phone_candidates<'a>(
    search: &'a regex::Regex,
    input: &'a str,
) -> impl Iterator<Item = regex::Captures<'a>> {
    let mut cursor = 0;
    std::iter::from_fn(move || {
        loop {
            let caps = search.captures_at(input, cursor)?;
            let full = caps.get(0).expect("whole regex capture");
            // Only the label branch captures "value", and every label starts
            // with a word character. Use the regex engine's Unicode \w table,
            // including marks, connector punctuation and join controls.
            if caps.name("value").is_some()
                && input[..full.start()]
                    .chars()
                    .next_back()
                    .is_some_and(regex_syntax::is_word_character)
            {
                // A rejected label can contain a valid standalone number or a
                // second label. Resume after its first scalar, not after its end.
                cursor = input.ceil_char_boundary(full.start() + 1);
                continue;
            }
            cursor = full.end();
            return Some(caps);
        }
    })
}

// Keep the same bounded lookbehind when the stream advances beyond a label.
pub(crate) const PHONE_CONTEXT: usize = 48;

fn non_phone_label(before: &str) -> bool {
    static REFERENCE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)\b(?:order|account|tracking|invoice|reference|ref|serial|version|id)(?:[ \t_-]{1,3}(?:number|id|no))?[ \t:#.=-]{1,8}\z").expect("fixed reference labels")
    });
    let start = before.ceil_char_boundary(before.len().saturating_sub(PHONE_CONTEXT));
    REFERENCE.is_match(&before[start..])
}

fn local_phone_v2(base: &str) -> bool {
    if base.bytes().filter(u8::is_ascii_digit).count() > 15
        || !labeled_phone(base)
        || base.parse::<std::net::Ipv4Addr>().is_ok()
    {
        return false;
    }
    // A three-digit area code followed by a split local number needs
    // a complete exchange and subscriber group.
    if base.starts_with('(') && base.as_bytes().get(4) == Some(&b')') {
        let tail = base[5..].trim_start();
        if let Some((exchange, subscriber)) = tail.split_once('-')
            && exchange.len() == 3
            && subscriber.len() < 4
        {
            return false;
        }
    }
    // Spaced date labels and compact YYYYMMDD dates were accepted as phones.
    let mut groups = base.split_ascii_whitespace();
    if let (Some(a), Some(b), Some(c), None) =
        (groups.next(), groups.next(), groups.next(), groups.next())
        && matches!(
            (a.len(), b.len(), c.len()),
            (4, 1..=2, 1..=2) | (1..=2, 1..=2, 4)
        )
    {
        return false;
    }
    !(base.len() == 8
        && base.bytes().all(|d| d.is_ascii_digit())
        && matches!(base[..4].parse::<u16>(), Ok(1900..=2099))
        && matches!(base[4..6].parse::<u8>(), Ok(1..=12))
        && matches!(base[6..].parse::<u8>(), Ok(1..=31)))
}

/// The catalog bounds the three parts separately. Extensions belong to the
/// span but never count toward the base length or calling code.
pub(super) fn phone_number_v2(
    input: &str,
    full: usize,
    start: usize,
    end: usize,
    extended: usize,
) -> bool {
    let before = &input[..start];
    let base = &input[start..end];
    let after = &input[extended..];
    if before.ends_with(|c: char| c.is_alphanumeric() || matches!(c, '+' | '_' | '@' | '$'))
        || after.starts_with(|c: char| c.is_alphanumeric() || matches!(c, '_' | '@'))
        || (after.starts_with(')') && !before.ends_with('('))
    {
        return false;
    }
    // Reject clipped suffixes of longer numeric identifiers and dotted versions.
    if before
        .strip_suffix(['.', '-', '/'])
        .is_some_and(|s| s.ends_with(|c: char| c.is_ascii_digit()))
        || after
            .strip_prefix(['.', '-', '/'])
            .is_some_and(|s| s.starts_with(|c: char| c.is_ascii_digit()))
    {
        return false;
    }
    if base.starts_with('+') {
        return phone_v2(base);
    }
    if base.starts_with("(+") || base.starts_with("[+") {
        let Some((code, rest)) = base[1..].split_once([')', ']']) else {
            return false;
        };
        let number = Zeroizing::new(format!("{code}{rest}"));
        return phone_with_prefix(&number, Some(code.len() - 1));
    }
    if full == start && (before.ends_with(['-', '/']) || non_phone_label(before)) {
        return false;
    }
    local_phone_v2(base)
}

fn phone(value: &str) -> bool {
    phone_with_prefix(value, None)
}

fn phone_with_prefix(value: &str, required_prefix: Option<usize>) -> bool {
    let digits = Zeroizing::new(
        value
            .chars()
            .filter(char::is_ascii_digit)
            .collect::<String>(),
    );
    if !balanced_phone_groups(value) || !(7..=15).contains(&digits.len()) {
        return false;
    }
    // Deliberately bounded E.164 subset. No default region or trunk-prefix guessing.
    let (prefix, min, max) = match &digits[..1] {
        "1" | "7" => (1, 10, 10),
        _ => match &digits[..2] {
            "44" => (2, 9, 10),
            "91" => (2, 10, 10),
            "30" | "52" | "90" => (2, 10, 10),
            "20" | "27" | "31" | "33" | "34" | "40" | "41" | "48" | "51" | "56" | "61" | "64" => {
                (2, 9, 9)
            }
            "45" | "47" | "65" => (2, 8, 8),
            "32" | "36" | "46" | "60" | "66" | "81" | "82" | "84" | "86" => (2, 8, 11),
            "39" | "43" | "49" | "62" => (2, 6, 12),
            "54" | "55" | "63" | "92" => (2, 9, 11),
            _ => match &digits[..3] {
                "351" | "353" | "358" | "380" | "420" | "966" | "971" | "972" | "974" | "880"
                | "886" => (3, 8, 10),
                "852" | "853" | "973" => (3, 8, 8),
                _ => return false,
            },
        },
    };
    required_prefix.is_none_or(|n| n == prefix)
        && (min..=max).contains(&(digits.len() - prefix))
        && digits[prefix..].bytes().any(|b| b != b'0')
}

pub(super) enum CandidateMatch {
    Accepted(usize, usize),
    Ignored,
    PendingLatch(usize),
}

fn assignment(
    input: &str,
    match_start: usize,
    start: usize,
    streaming: bool,
) -> Result<CandidateMatch, ScanFailure> {
    let tail = &input.as_bytes()[start..];
    let quote = tail[0];
    let quoted = matches!(quote, b'"' | b'\'');
    let offset = usize::from(quoted);
    let mut escape = false;
    let mut end = None;
    for (i, &b) in tail.iter().enumerate().skip(offset).take(4097) {
        if quoted {
            if matches!(b, b'\r' | b'\n') {
                return Err(ScanFailure::InvalidCandidate);
            }
            if escape {
                escape = false;
                continue;
            }
            if b == b'\\' {
                escape = true;
                continue;
            }
            if b == quote {
                end = Some(i);
                break;
            }
        } else if b.is_ascii_whitespace() || b",;}]".contains(&b) {
            end = Some(i);
            break;
        }
    }
    let n = match end {
        Some(n) => n,
        None if tail.len() > 4096 => return Err(ScanFailure::InvalidCandidate),
        None if streaming => return Ok(CandidateMatch::PendingLatch(match_start)),
        None if quoted => return Err(ScanFailure::InvalidCandidate),
        None => tail.len(),
    };
    let v = input[start + offset..start + n].trim();
    if v.is_empty()
        || (v.starts_with("${") && v.ends_with('}'))
        || (v.starts_with('<') && v.ends_with('>'))
        || v.bytes().all(|b| b == b'*')
        || ["changeme", "your_api_key", "redacted", "null"]
            .iter()
            .any(|s| s.eq_ignore_ascii_case(v))
    {
        return Ok(CandidateMatch::Ignored);
    }
    Ok(CandidateMatch::Accepted(start + offset, start + n))
}

pub(super) fn candidate(
    kind: Algorithm,
    input: &str,
    match_start: usize,
    start: usize,
    end: usize,
    streaming: bool,
) -> Result<CandidateMatch, ScanFailure> {
    let value = &input[start..end];
    let before = &input[..start];
    let after = &input[end..];
    let accepted = match kind {
        Algorithm::Assignment => return assignment(input, match_start, start, streaming),
        Algorithm::Phone | Algorithm::PhoneV2 | Algorithm::PhoneNumber => {
            let valid = match kind {
                Algorithm::Phone => phone(value),
                Algorithm::PhoneNumber if match_start < start => labeled_phone(value),
                _ => phone_v2(value),
            };
            valid
                && !before.ends_with(|c: char| c.is_alphanumeric() || c == '+')
                && !after.starts_with(|c: char| c.is_alphanumeric() || c == ')')
        }
        Algorithm::Email | Algorithm::EmailV2 => {
            let (local, domain) = value.split_once('@').ok_or(ScanFailure::InvalidCandidate)?;
            value.len() <= 254
                && local.len() <= 64
                && !local.starts_with('.')
                && !local.ends_with('.')
                && !local.contains("..")
                && domain.split('.').all(|s| {
                    !s.is_empty() && s.len() <= 63 && !s.starts_with('-') && !s.ends_with('-')
                })
                && !before.ends_with(|c: char| c.is_alphanumeric() || ".@_+-".contains(c))
                && !after.starts_with(|c: char| c.is_alphanumeric() || "@_-".contains(c))
        }
        Algorithm::Sin | Algorithm::Aadhaar | Algorithm::Routing => {
            let digits = Zeroizing::new(
                value
                    .bytes()
                    .filter(u8::is_ascii_digit)
                    .map(|b| b - b'0')
                    .collect::<Vec<_>>(),
            );
            if digits.iter().all(|n| *n == 0) {
                return Ok(CandidateMatch::Ignored);
            }
            match kind {
                Algorithm::Aadhaar => digits.len() == 12 && digits[0] >= 2 && verhoeff(&digits),
                Algorithm::Sin => {
                    digits.len() == 9
                        && digits[0] != 0
                        && digits
                            .iter()
                            .enumerate()
                            .map(|(i, n)| {
                                let d = if i % 2 == 1 { 2 * n } else { *n };
                                d / 10 + d % 10
                            })
                            .sum::<u8>()
                            .is_multiple_of(10)
                }
                _ => {
                    digits.len() == 9
                        && matches!(10*digits[0]+digits[1],0..=12|21..=32|61..=72|80)
                        && digits
                            .iter()
                            .enumerate()
                            .map(|(i, n)| u16::from(*n) * [3, 7, 1][i % 3])
                            .sum::<u16>()
                            .is_multiple_of(10)
                }
            }
        }
        Algorithm::Nino => !matches!(
            value.get(..2),
            Some("BG" | "GB" | "KN" | "NK" | "NT" | "TN" | "ZZ")
        ),
        Algorithm::Credential => {
            // Reject ambiguous overlong candidates instead of masking just a prefix.
            if after.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
                return Err(ScanFailure::InvalidCandidate);
            }
            true
        }
        Algorithm::Pattern => true,
        _ => return Err(ScanFailure::InvalidCandidate),
    };
    Ok(if accepted {
        CandidateMatch::Accepted(start, end)
    } else {
        CandidateMatch::Ignored
    })
}

#[cfg(test)]
mod phone_tests {
    use super::*;

    fn ranges(caps: regex::Captures<'_>) -> Vec<Option<std::ops::Range<usize>>> {
        caps.iter().map(|m| m.map(|m| m.range())).collect()
    }

    #[test]
    fn phone_search_preserves_catalog_captures_and_resumes_inside_invalid_labels() {
        let descriptor = super::super::lookup("phoneNumber@v2").unwrap();
        let original = regex::Regex::new(descriptor.pattern_str().unwrap()).unwrap();
        let search = descriptor.expression().unwrap().unwrap();
        for prefix in [
            "", "x", "_", "4", "é", "猫", "\u{301}", "\u{203f}", "\u{200d}", "☎", "😀", "\r\n",
        ] {
            for candidate in [
                "phone 2025550100 x123",
                "TÉL: 202-555-0100",
                "phone (202) 555-0100 ext. 2",
                "contact-phone: 2025550100",
                "call me at 202.555.0100",
                "+1 202 555 0100",
            ] {
                let input = format!("{prefix}{candidate} / ☎ mobile: 2025550101 / (202) 555-0102");
                let expected = original.captures_iter(&input).map(ranges);
                assert!(phone_candidates(search, &input).map(ranges).eq(expected));
            }
        }
    }
}
