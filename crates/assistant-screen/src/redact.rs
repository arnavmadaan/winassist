//! Redaction of secrets and card numbers in captured screen text, applied
//! before anything reaches the model or the log.
//!
//! * Card-like digit runs (13–19 digits, spaces/dashes allowed) that pass the
//!   Luhn check → `«card ****1234»`.
//! * Well-known secret formats (`sk-…`, `ghp_…`, `AKIA…`, Slack/Google keys,
//!   JWTs, PEM private keys) → `«secret»`.
//! * Other long hex/base64-looking blobs (> 40 chars, mixed letters/digits) →
//!   `«token»`.

use regex::Regex;
use std::sync::LazyLock;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Redacted {
    pub text: String,
    /// How many things were replaced.
    pub count: usize,
}

static PEM: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----[\s\S]*?(-----END [A-Z0-9 ]*PRIVATE KEY-----|$)",
    )
    .unwrap()
});
static SECRETS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"\b(?:",
        r"sk-(?:ant-|proj-|live-|test-)?[A-Za-z0-9_\-]{20,}",
        r"|(?:ghp|gho|ghu|ghs|ghr)_[A-Za-z0-9]{30,}",
        r"|github_pat_[A-Za-z0-9_]{30,}",
        r"|(?:AKIA|ASIA)[0-9A-Z]{16}",
        r"|xox[abposr]-[A-Za-z0-9\-]{10,}",
        r"|AIza[0-9A-Za-z_\-]{35}",
        r"|eyJ[A-Za-z0-9_\-]{8,}\.eyJ[A-Za-z0-9_\-]{8,}\.[A-Za-z0-9_\-]{8,}",
        r"|(?:rk|pk|sk|whsec)_(?:live|test)_[A-Za-z0-9]{16,}",
        r")"
    ))
    .unwrap()
});
static CARD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b(?:\d[ \-]?){12,18}\d\b").unwrap());
static BLOB: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[A-Za-z0-9+/_\-]{41,}={0,2}").unwrap());

pub fn redact(input: &str) -> Redacted {
    let mut count = 0;
    let mut text = PEM
        .replace_all(input, |_: &regex::Captures| {
            count += 1;
            "«secret»"
        })
        .into_owned();
    text = SECRETS
        .replace_all(&text, |_: &regex::Captures| {
            count += 1;
            "«secret»"
        })
        .into_owned();
    text = CARD
        .replace_all(&text, |c: &regex::Captures| {
            let digits: String = c[0].chars().filter(char::is_ascii_digit).collect();
            if (13..=19).contains(&digits.len()) && luhn(&digits) {
                count += 1;
                format!("«card ****{}»", &digits[digits.len() - 4..])
            } else {
                c[0].to_string()
            }
        })
        .into_owned();
    text = BLOB
        .replace_all(&text, |c: &regex::Captures| {
            let s = &c[0];
            let digits = s.chars().filter(char::is_ascii_digit).count();
            let letters = s.chars().filter(char::is_ascii_alphabetic).count();
            // Long identifiers like a URL slug "how-to-change-the-desktop-background-…"
            // are mostly letters with dashes; tokens mix in plenty of digits.
            let dashes = s.chars().filter(|c| *c == '-' || *c == '_').count();
            if digits >= 4 && letters >= 4 && dashes * 6 < s.len() {
                count += 1;
                "«token»".to_string()
            } else {
                s.to_string()
            }
        })
        .into_owned();
    Redacted { text, count }
}

/// Luhn checksum over ASCII digits.
pub fn luhn(digits: &str) -> bool {
    let mut sum = 0;
    for (i, c) in digits.bytes().rev().enumerate() {
        let mut d = (c - b'0') as u32;
        if i % 2 == 1 {
            d *= 2;
            if d > 9 {
                d -= 9;
            }
        }
        sum += d;
    }
    sum % 10 == 0 && !digits.is_empty()
}

/// Length and a short hash, for logs (never log captured text itself).
pub fn fingerprint(s: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut h);
    format!("{} chars #{:08x}", s.chars().count(), h.finish() as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(s: &str) -> String {
        redact(s).text
    }

    #[test]
    fn cards() {
        assert_eq!(
            r("pay with 4111 1111 1111 1111 today"),
            "pay with «card ****1111» today"
        );
        assert_eq!(r("4111-1111-1111-1111"), "«card ****1111»");
        assert_eq!(r("5555555555554444"), "«card ****4444»");
        // Fails Luhn: left alone (order numbers, phone numbers).
        assert_eq!(r("order 1234567890123"), "order 1234567890123");
        assert_eq!(r("call +91 98765 43210"), "call +91 98765 43210");
    }

    #[test]
    fn secrets() {
        assert_eq!(r("key: sk-proj-abcdefghijklmnopqrstuvwx"), "key: «secret»");
        assert_eq!(r("sk-ant-api03-abcdefghijklmnopqrstuvwxyz"), "«secret»");
        assert_eq!(r("ghp_abcdefghijklmnopqrstuvwxyz0123456789"), "«secret»");
        assert_eq!(r("AKIAIOSFODNN7EXAMPLE"), "«secret»");
        assert_eq!(r("xoxb-123456789012-abcdefghij"), "«secret»");
        assert_eq!(r("AIzaSyA-abcdefghijklmnopqrstuvwxyz01234"), "«secret»");
        assert_eq!(r("sk_live_abcdefghijklmnop1234"), "«secret»");
        let jwt = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U";
        assert_eq!(r(&format!("Bearer {jwt}")), "Bearer «secret»");
        let pem = "-----BEGIN RSA PRIVATE KEY-----\nMIIEow\nabc\n-----END RSA PRIVATE KEY-----";
        assert_eq!(r(&format!("x {pem} y")), "x «secret» y");
        assert_eq!(
            redact("sk-proj-abcdefghijklmnopqrstuvwx and AKIAIOSFODNN7EXAMPLE").count,
            2
        );
    }

    #[test]
    fn blobs() {
        assert_eq!(
            r("token=9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08"),
            "token=«token»"
        );
        assert_eq!(
            r("aGVsbG8gd29ybGQgdGhpcyBpcyBhIGxvbmcgYmFzZTY0IHN0cmluZzEyMzQ1"),
            "«token»"
        );
    }

    #[test]
    fn no_false_positives_on_prose() {
        for s in [
            "The quick brown fox jumps over the lazy dog.",
            "Meeting on 2026-12-15 at 15:30, room 4B, budget 12000.",
            "https://example.com/how-to-change-the-desktop-background-on-windows-eleven",
            "Antidisestablishmentarianism is a long word.",
            "Version 10.0.26100.2605 build",
            "Invoice INV-2026-000123 total ₹4,500",
            "skate-park sk-8 is fine",
        ] {
            assert_eq!(r(s), s);
        }
    }

    #[test]
    fn luhn_and_fingerprint() {
        assert!(luhn("79927398713"));
        assert!(!luhn("79927398710"));
        assert!(fingerprint("hello").starts_with("5 chars #"));
    }
}
