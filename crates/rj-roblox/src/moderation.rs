// path: crates/rj-roblox/src/moderation.rs
// context: Rust 2021 / rj-roblox / account moderation classification & parallel validator / Rejoin RS v5.0

use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tokio::sync::Semaphore;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModerationState {
    Clean,
    Warning,
    Banned,
    Deleted,
    Captcha,
    CaptchaLock,
    FaceId,
    Expired401,
}

impl ModerationState {
    pub fn switched_category(&self) -> Option<&'static str> {
        match self {
            Self::Clean => None,
            Self::Warning => Some("warning"),
            Self::Banned => Some("banned"),
            Self::Deleted => Some("deleted"),
            Self::Captcha => Some("captcha"),
            Self::CaptchaLock => Some("captcha_lock"),
            Self::FaceId => Some("faceid"),
            Self::Expired401 => Some("expired"),
        }
    }

    pub fn description(&self) -> &'static str {
        match self {
            Self::Clean => "Clean",
            Self::Warning => "Account warning detected",
            Self::Banned => "Account banned",
            Self::Deleted => "Account deleted",
            Self::Captcha => "Captcha challenge required",
            Self::CaptchaLock => "Captcha lock required",
            Self::FaceId => "Face verification required",
            Self::Expired401 => "Cookie expired (HTTP 401)",
        }
    }
}

pub fn classify_moderation_body(status: u16, body: &str) -> ModerationState {
    if status == 401 {
        return ModerationState::Expired401;
    }
    let lower = body.to_ascii_lowercase();
    if lower.contains("account deleted") || lower.contains("terminated") || lower.contains("deleted") {
        ModerationState::Deleted
    } else if lower.contains("banned") || lower.contains("ban") {
        ModerationState::Banned
    } else if lower.contains("face") && (lower.contains("verif") || lower.contains("id") || lower.contains("unlock")) {
        ModerationState::FaceId
    } else if lower.contains("captcha") && lower.contains("lock") {
        ModerationState::CaptchaLock
    } else if lower.contains("captcha") || lower.contains("proofofspace") || lower.contains("funcaptcha") {
        ModerationState::Captcha
    } else if lower.contains("warn") {
        ModerationState::Warning
    } else {
        ModerationState::Clean
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CookieValidationResult {
    pub raw_line: String,
    pub state: ModerationState,
    pub user_id: Option<u64>,
    pub username: Option<String>,
}

pub async fn inspect_cookie_health(
    client: &reqwest::Client,
    cookie: &str,
) -> (ModerationState, Option<u64>, Option<String>) {
    let resp = match client
        .get(crate::api::ROBLOX_AUTHENTICATED_URL)
        .header("Cookie", format!(".ROBLOSECURITY={cookie}"))
        .send()
        .await
    {
        Ok(r) => r,
        Err(_) => return (ModerationState::Clean, None, None),
    };
    let status = resp.status().as_u16();
    let text = resp.text().await.unwrap_or_default();
    if status == 200 {
        if let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) {
            let uid = json.get("id").and_then(|v| v.as_u64());
            let name = json
                .get("name")
                .and_then(|v| v.as_str())
                .map(ToString::to_string);
            if uid.is_some() {
                return (ModerationState::Clean, uid, name);
            }
        }
    }
    (classify_moderation_body(status, &text), None, None)
}

/// Validates a batch of `(raw_line, cookie)` pairs concurrently with bounded semaphore concurrency.
pub async fn validate_cookies_parallel(
    client: reqwest::Client,
    items: Vec<(String, String)>,
    max_concurrency: usize,
) -> Vec<CookieValidationResult> {
    let sem = Arc::new(Semaphore::new(max_concurrency.clamp(1, 16)));
    let mut handles = Vec::with_capacity(items.len());
    for (raw_line, cookie) in items {
        let sem_c = Arc::clone(&sem);
        let client_c = client.clone();
        handles.push(tokio::spawn(async move {
            let _permit = sem_c.acquire().await.expect("semaphore open");
            let (state, user_id, username) = inspect_cookie_health(&client_c, &cookie).await;
            CookieValidationResult {
                raw_line,
                state,
                user_id,
                username,
            }
        }));
    }
    let mut results = Vec::with_capacity(handles.len());
    for h in handles {
        if let Ok(item) = h.await {
            results.push(item);
        }
    }
    results
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_all_eight_moderation_states() {
        assert_eq!(classify_moderation_body(401, ""), ModerationState::Expired401);
        assert_eq!(classify_moderation_body(403, "Account Deleted"), ModerationState::Deleted);
        assert_eq!(classify_moderation_body(403, "User is banned for 7 days"), ModerationState::Banned);
        assert_eq!(classify_moderation_body(403, "Face verification required"), ModerationState::FaceId);
        assert_eq!(classify_moderation_body(403, "Captcha lock active"), ModerationState::CaptchaLock);
        assert_eq!(classify_moderation_body(403, "FunCaptcha challenge"), ModerationState::Captcha);
        assert_eq!(classify_moderation_body(403, "Official warning notice"), ModerationState::Warning);
        assert_eq!(classify_moderation_body(200, r#"{"id":1,"name":"ok"}"#), ModerationState::Clean);
    }
}
