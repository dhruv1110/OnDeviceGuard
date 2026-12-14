use crate::CoverageState;
use regex::Regex;
use std::sync::LazyLock;

// Explicit initial coverage; no account-existence or all-country claim.
pub const IBAN_LENGTHS: &[(&str, usize)] = &[
    ("AT", 20),
    ("BE", 16),
    ("CH", 21),
    ("DE", 22),
    ("DK", 18),
    ("ES", 24),
    ("FI", 18),
    ("FR", 27),
    ("GB", 22),
    ("IE", 22),
    ("IT", 27),
    ("LU", 20),
    ("NL", 18),
    ("NO", 15),
    ("PL", 28),
    ("PT", 25),
    ("SE", 24),
];

pub(crate) static CARD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b[0-9](?:[ -]?[0-9]){12,18}\b").unwrap());
pub(crate) static SSN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b[0-9]{3}-[0-9]{2}-[0-9]{4}\b").unwrap());
pub(crate) static SSN_CONTEXT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(?:SSN|SOCIAL SECURITY(?: NUMBER)?)\s*[:#=]?\s*([0-9]{9})\b").unwrap()
});
pub(crate) static IBAN_START: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b[A-Z]{2}[0-9]{2}").unwrap());
pub(crate) static PRIVATE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"-----BEGIN ((?:RSA |EC |OPENSSH |ENCRYPTED )?PRIVATE KEY)-----").unwrap()
});

/// Internal failure vocabulary. Keep wire tokens stable and state classification
/// exhaustive when adding a failure; never attach input or regex compiler text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScanFailure {
    InvalidCandidate,
    ShortCircuit,
    DeadlineExceeded,
    NormalizationLimit,
    Interrupted,
    FindingLimit,
    UnterminatedPrivateKey,
    PrivateKeyLimit,
    MalformedPrivateKey,
    HoldbackLimit,
}

impl ScanFailure {
    pub fn token(self) -> &'static str {
        match self {
            Self::InvalidCandidate => "invalidCandidate",
            Self::ShortCircuit => "shortCircuit",
            Self::DeadlineExceeded => "deadlineExceeded",
            Self::NormalizationLimit => "normalizationLimit",
            Self::Interrupted => "interrupted",
            Self::FindingLimit => "findingLimit",
            Self::UnterminatedPrivateKey => "unterminatedPrivateKey",
            Self::PrivateKeyLimit => "privateKeyLimit",
            Self::MalformedPrivateKey => "malformedPrivateKey",
            Self::HoldbackLimit => "holdbackLimit",
        }
    }

    pub fn coverage_state(self) -> CoverageState {
        match self {
            Self::ShortCircuit => CoverageState::Skipped,
            Self::InvalidCandidate | Self::UnterminatedPrivateKey | Self::MalformedPrivateKey => {
                CoverageState::Failed
            }
            Self::DeadlineExceeded
            | Self::NormalizationLimit
            | Self::Interrupted
            | Self::FindingLimit
            | Self::PrivateKeyLimit
            | Self::HoldbackLimit => CoverageState::LimitExceeded,
        }
    }
}

/// Checks a nonzero 13–19 digit ASCII card candidate using Luhn.
/// Separators and non-ASCII digits are rejected; issuance is not verified.
pub fn luhn(digits: &str) -> bool {
    if !(13..=19).contains(&digits.len())
        || !digits.bytes().all(|b| b.is_ascii_digit())
        || digits.bytes().all(|b| b == b'0')
    {
        return false;
    }
    let sum: u32 = digits
        .bytes()
        .rev()
        .enumerate()
        .map(|(i, b)| {
            let mut n = (b - b'0') as u32;
            if i % 2 == 1 {
                n *= 2;
                if n > 9 {
                    n -= 9;
                }
            }
            n
        })
        .sum();
    sum.is_multiple_of(10)
}

/// Checks nine ASCII digits against the supported SSN structural exclusions.
/// Separators are rejected; assignment or issuance is not verified.
pub fn valid_ssn(digits: &str) -> bool {
    if digits.len() != 9 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let area: u32 = digits[..3].parse().unwrap_or(0);
    area != 0 && area != 666 && area < 900 && &digits[3..5] != "00" && &digits[5..] != "0000"
}

/// Checks a declared-country IBAN candidate's length and mod-97 checksum.
/// ASCII spaces and lowercase letters are accepted; account existence and full
/// country-specific BBAN syntax are not verified. See engine capabilities for countries.
pub fn valid_iban(iban: &str) -> bool {
    iban_in(iban, IBAN_LENGTHS)
}

pub(crate) fn iban_in(iban: &str, lengths: &[(&str, usize)]) -> bool {
    if !iban.bytes().all(|b| b == b' ' || b.is_ascii_alphanumeric()) {
        return false;
    }
    let data = zeroize::Zeroizing::new(
        iban.bytes()
            .filter(|b| *b != b' ')
            .map(|b| b.to_ascii_uppercase())
            .collect::<Vec<u8>>(),
    );
    if data.len() < 4
        || !data[..2].iter().all(u8::is_ascii_alphabetic)
        || !data[2..4].iter().all(u8::is_ascii_digit)
    {
        return false;
    }
    let country = std::str::from_utf8(&data[..2]).unwrap_or("");
    if !lengths
        .iter()
        .any(|(c, l)| *c == country && *l == data.len())
    {
        return false;
    }
    let mut rem = 0u32;
    for b in data[4..].iter().chain(data[..4].iter()) {
        if b.is_ascii_digit() {
            rem = (rem * 10 + (b - b'0') as u32) % 97;
        } else {
            rem = (rem * 100 + (b - b'A' + 10) as u32) % 97;
        }
    }
    rem == 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failure_wire_tokens_and_coverage_states_are_stable() {
        use CoverageState::{Failed, LimitExceeded, Skipped};
        use ScanFailure::*;
        for (failure, token, state) in [
            (InvalidCandidate, "invalidCandidate", Failed),
            (ShortCircuit, "shortCircuit", Skipped),
            (DeadlineExceeded, "deadlineExceeded", LimitExceeded),
            (NormalizationLimit, "normalizationLimit", LimitExceeded),
            (Interrupted, "interrupted", LimitExceeded),
            (FindingLimit, "findingLimit", LimitExceeded),
            (UnterminatedPrivateKey, "unterminatedPrivateKey", Failed),
            (PrivateKeyLimit, "privateKeyLimit", LimitExceeded),
            (MalformedPrivateKey, "malformedPrivateKey", Failed),
            (HoldbackLimit, "holdbackLimit", LimitExceeded),
        ] {
            assert_eq!(failure.token(), token);
            assert_eq!(failure.coverage_state(), state);
        }
    }
}
