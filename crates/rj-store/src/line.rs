// path: crates/rj-store/src/line.rs
// context: Rust 2021 / rj-store / account & cookie line parser / Rejoin RS v5.0

use rj_platform::flock::short_cookie;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const COOKIE_MARKER: &str = "_|WARNING:";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParsedAccountLine {
    pub raw: String,
    pub username_hint: Option<String>,
    pub password_hint: Option<String>,
    pub cookie: String,
    pub sha256: String,
    pub masked: String,
}

/// Parses `user:pass:_|WARNING:...`, `user:_|WARNING:...`, or raw `_|WARNING:...` lines.
pub fn parse_account_line(line: &str) -> Option<ParsedAccountLine> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return None;
    }
    let idx = trimmed.find(COOKIE_MARKER)?;
    let before = trimmed[..idx].trim_end_matches(':');
    let rest = &trimmed[idx..];
    let cookie = rest
        .split(|c: char| c.is_whitespace() || c == ';')
        .next()
        .unwrap_or(rest)
        .trim();
    if cookie.len() < 30 {
        return None;
    }

    let (username_hint, password_hint) = if before.is_empty() {
        (None, None)
    } else if let Some((u, p)) = before.split_once(':') {
        (
            (!u.trim().is_empty()).then(|| u.trim().to_string()),
            (!p.trim().is_empty()).then(|| p.trim().to_string()),
        )
    } else {
        (Some(before.trim().to_string()), None)
    };

    let sha256 = hex::encode(Sha256::digest(cookie.as_bytes()));
    let masked = short_cookie(cookie);
    Some(ParsedAccountLine {
        raw: trimmed.to_string(),
        username_hint,
        password_hint,
        cookie: cookie.to_string(),
        sha256,
        masked,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_combo_and_raw_cookie_lines() {
        let combo = "alice:pw123:_|WARNING:-DO-NOT-SHARE-THIS.--ABCDEFGHIJKLMNOPQRSTUVWXYZ012345";
        let p = parse_account_line(combo).expect("combo");
        assert_eq!(p.username_hint.as_deref(), Some("alice"));
        assert_eq!(p.password_hint.as_deref(), Some("pw123"));
        assert!(p.cookie.starts_with("_|WARNING:"));
        assert_eq!(p.sha256.len(), 64);

        let raw = "_|WARNING:-DO-NOT-SHARE-THIS.--ABCDEFGHIJKLMNOPQRSTUVWXYZ012345";
        let r = parse_account_line(raw).expect("raw");
        assert_eq!(r.username_hint, None);
        assert_eq!(r.sha256, p.sha256);

        assert!(parse_account_line("# comment").is_none());
        assert!(parse_account_line("not-a-cookie").is_none());
    }
}
