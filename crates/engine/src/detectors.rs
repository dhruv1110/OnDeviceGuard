use crate::normalize::{TextView, original_finding};
use crate::{Action, Detector, Error, Finding, Policy, Rule, Unavailable};
use regex::{Regex, RegexBuilder};
use std::collections::HashSet;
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

static CARD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b[0-9](?:[ -]?[0-9]){12,18}\b").unwrap());
static SSN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b[0-9]{3}-[0-9]{2}-[0-9]{4}\b").unwrap());
static SSN_CONTEXT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(?:SSN|SOCIAL SECURITY(?: NUMBER)?)\s*[:#=]?\s*([0-9]{9})\b").unwrap()
});
static IBAN_START: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b[A-Z]{2}[0-9]{2}").unwrap());
static GITHUB: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(?:ghp_[A-Za-z0-9]{36}|github_pat_[A-Za-z0-9]{22}_[A-Za-z0-9]{59})\b").unwrap()
});
static PRIVATE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"-----BEGIN ((?:RSA |EC |OPENSSH |ENCRYPTED )?PRIVATE KEY)-----").unwrap()
});

pub(crate) struct CompiledRule {
    pub rule: Rule,
    regex: Option<Regex>,
}
pub struct ValidatedPolicy {
    pub(crate) policy: Policy,
    pub(crate) rules: Vec<CompiledRule>,
}

impl ValidatedPolicy {
    pub fn new(policy: Policy) -> Result<Self, Error> {
        if policy.id.is_empty()
            || policy.id.len() > 128
            || policy.version.is_empty()
            || policy.version.len() > 64
            || policy.rules.is_empty()
            || policy.rules.len() > 64
        {
            return Err(Error::InvalidPolicy);
        }
        let mut ids = HashSet::new();
        let custom_count = policy
            .rules
            .iter()
            .filter(|r| r.detector == Detector::CustomRegex)
            .count()
            .max(1);
        let mut pattern_bytes = 0usize;
        let mut allowlist_bytes = 0usize;
        let mut rules = Vec::new();
        for rule in &policy.rules {
            allowlist_bytes += rule.allowlist.iter().map(String::len).sum::<usize>();
            if allowlist_bytes > 262_144 {
                return Err(Error::InvalidPolicy);
            }
            if rule.id.is_empty()
                || rule.id.len() > 128
                || !ids.insert(&rule.id)
                || !matches!(rule.on_match, Action::Warn | Action::Redact | Action::Block)
                || (rule.required && rule.on_unavailable == Unavailable::RecordWarning)
                || rule.allowlist.len() > 64
                || rule
                    .allowlist
                    .iter()
                    .any(|s| s.is_empty() || s.len() > 4096)
            {
                return Err(Error::InvalidPolicy);
            }
            let regex = if rule.detector == Detector::CustomRegex {
                let pattern = rule.pattern.as_deref().ok_or(Error::InvalidPolicy)?;
                pattern_bytes += pattern.len();
                if pattern.is_empty() || pattern.len() > 4096 || pattern_bytes > 65_536 {
                    return Err(Error::InvalidRegex);
                }
                // A zero-width rule cannot produce a redactable finding. Checking
                // only is_match("") misses contextual assertions such as \b.
                let hir = regex_syntax::Parser::new()
                    .parse(pattern)
                    .map_err(|_| Error::InvalidRegex)?;
                if !hir.properties().minimum_len().is_some_and(|n| n > 0) {
                    return Err(Error::InvalidRegex);
                }
                let regex = RegexBuilder::new(pattern)
                    .size_limit(1_048_576 / custom_count)
                    .dfa_size_limit(131_072 / custom_count)
                    .build()
                    .map_err(|_| Error::InvalidRegex)?;
                if regex.is_match("") {
                    return Err(Error::InvalidRegex);
                }
                Some(regex)
            } else {
                if rule.pattern.is_some() {
                    return Err(Error::InvalidPolicy);
                }
                None
            };
            rules.push(CompiledRule {
                rule: rule.clone(),
                regex,
            });
        }
        Ok(Self { policy, rules })
    }

    pub fn specification(&self) -> &Policy {
        &self.policy
    }
}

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

pub fn valid_ssn(digits: &str) -> bool {
    if digits.len() != 9 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let area: u32 = digits[..3].parse().unwrap_or(0);
    area != 0 && area != 666 && area < 900 && &digits[3..5] != "00" && &digits[5..] != "0000"
}

pub fn valid_iban(iban: &str) -> bool {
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
    if !IBAN_LENGTHS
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

/// Returns findings or a content-free failure reason. Original credentials never use normalized text.
pub(crate) fn scan(
    rule: &CompiledRule,
    original: &str,
    view: &TextView,
    max: usize,
    mut interrupted: impl FnMut() -> bool,
) -> Result<Vec<Finding>, &'static str> {
    let detector = rule.rule.detector;
    let mut out = Vec::new();
    let mut add = |start: usize, end: usize, original_view: bool| -> Result<(), &'static str> {
        if interrupted() {
            return Err("interrupted");
        }
        if start >= end {
            return Ok(());
        }
        let matched = if original_view {
            &original[start..end]
        } else {
            &view.text[start..end]
        };
        if rule.rule.allowlist.iter().any(|term| term == matched) {
            return Ok(());
        }
        let finding = if original_view {
            Some(original_finding(
                original,
                start,
                end,
                detector,
                &rule.rule.id,
            ))
        } else {
            view.finding(start, end, detector, &rule.rule.id)
        };
        if let Some(finding) = finding {
            if out.len() >= max {
                return Err("findingLimit");
            }
            out.push(finding);
        }
        Ok(())
    };
    match detector {
        Detector::PaymentCard => {
            for m in CARD.find_iter(&view.text) {
                let digits = zeroize::Zeroizing::new(
                    m.as_str()
                        .chars()
                        .filter(char::is_ascii_digit)
                        .collect::<String>(),
                );
                if luhn(&digits) {
                    add(m.start(), m.end(), false)?;
                }
            }
        }
        Detector::UsSsn => {
            for m in SSN.find_iter(&view.text) {
                if valid_ssn(&zeroize::Zeroizing::new(m.as_str().replace('-', ""))) {
                    add(m.start(), m.end(), false)?;
                }
            }
            for c in SSN_CONTEXT.captures_iter(&view.text) {
                let m = c.get(1).unwrap();
                if valid_ssn(m.as_str()) {
                    add(m.start(), m.end(), false)?;
                }
            }
        }
        Detector::Iban => {
            for head in IBAN_START.find_iter(&view.text) {
                let Some((_, expected)) =
                    IBAN_LENGTHS.iter().find(|(c, _)| *c == &head.as_str()[..2])
                else {
                    continue;
                };
                let mut compact = zeroize::Zeroizing::new(String::new());
                let mut end = head.start();
                for (i, c) in view.text[head.start()..].char_indices().take(100) {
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
                let boundary = view.text[end..]
                    .chars()
                    .next()
                    .is_none_or(|c| !c.is_ascii_alphanumeric());
                if boundary && valid_iban(&compact) {
                    add(head.start(), end, false)?;
                }
            }
        }
        Detector::GithubPat => {
            for m in GITHUB.find_iter(original) {
                add(m.start(), m.end(), true)?;
            }
        }
        Detector::PrivateKey => {
            for c in PRIVATE.captures_iter(original) {
                let header = c.get(0).unwrap();
                let footer = format!("-----END {}-----", &c[1]);
                let tail = &original[header.end()..];
                let Some(offset) = tail.find(&footer) else {
                    return Err("unterminatedPrivateKey");
                };
                if offset > 65_536 {
                    return Err("privateKeyLimit");
                }
                let body = &tail[..offset];
                if body.chars().filter(|c| !c.is_whitespace()).count() >= 16
                    && body
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"+/=\r\n\t ".contains(&b))
                {
                    add(header.start(), header.end() + offset + footer.len(), true)?;
                } else {
                    return Err("malformedPrivateKey");
                }
            }
        }
        Detector::CustomRegex => {
            for m in rule.regex.as_ref().unwrap().find_iter(original) {
                add(m.start(), m.end(), true)?;
            }
        }
    }
    Ok(out)
}
