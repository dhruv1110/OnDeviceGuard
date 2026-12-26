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

fn phone(value: &str) -> bool {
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
    (min..=max).contains(&(digits.len() - prefix)) && digits[prefix..].bytes().any(|b| b != b'0')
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
