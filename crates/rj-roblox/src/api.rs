// path: crates/rj-roblox/src/api.rs
// context: Rust 2021 / rj-roblox / Roblox auth, presence, target URI & Server-Hop APIs / Rejoin RS v5.0

use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::OnceLock;
use url::Url;

pub const ROBLOX_AUTHENTICATED_URL: &str = "https://users.roblox.com/v1/users/authenticated";
pub const ROBLOX_PRESENCE_URL: &str = "https://presence.roblox.com/v1/presence/users";
pub const ROPROXY_PRESENCE_URL: &str = "https://presence.roproxy.com/v1/presence/users";
pub const ROBLOX_LOGOUT_URL: &str = "https://auth.roblox.com/v2/logout";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthenticatedUser {
    pub id: u64,
    pub name: String,
    pub display_name: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UserPresence {
    pub user_id: u64,
    pub user_presence_type: u8,
    pub place_id: Option<u64>,
    pub root_place_id: Option<u64>,
    pub game_id: Option<String>,
    pub last_location: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TargetSpec {
    pub place_id: u64,
    pub job_id: Option<String>,
    pub link_code: Option<String>,
}

pub async fn get_authenticated_user(
    client: &reqwest::Client,
    cookie: &str,
) -> Result<AuthenticatedUser, String> {
    let resp = client
        .get(ROBLOX_AUTHENTICATED_URL)
        .header("Cookie", format!(".ROBLOSECURITY={cookie}"))
        .send()
        .await
        .map_err(|e| format!("auth_network_error: {e}"))?;
    if resp.status().as_u16() == 401 {
        return Err("cookie_expired_401".to_string());
    }
    if !resp.status().is_success() {
        return Err(format!("auth_http_{}", resp.status().as_u16()));
    }
    let body: serde_json::Value = resp
        .json()
        .await
        .map_err(|_| "auth_invalid_json".to_string())?;
    let id = body
        .get("id")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| "auth_missing_id".to_string())?;
    let name = body
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    let display_name = body
        .get("displayName")
        .and_then(|v| v.as_str())
        .unwrap_or(&name)
        .to_string();
    Ok(AuthenticatedUser {
        id,
        name,
        display_name,
    })
}

pub async fn check_presence_online(
    client: &reqwest::Client,
    user_ids: &[u64],
) -> Result<Vec<UserPresence>, String> {
    if user_ids.is_empty() {
        return Ok(Vec::new());
    }
    let payload = serde_json::json!({ "userIds": user_ids });
    let resp = match client.post(ROBLOX_PRESENCE_URL).json(&payload).send().await {
        Ok(r) if r.status().is_success() => r,
        _ => client
            .post(ROPROXY_PRESENCE_URL)
            .json(&payload)
            .send()
            .await
            .map_err(|e| format!("presence_error: {e}"))?,
    };
    let body: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    if let Some(arr) = body.get("userPresences").and_then(|v| v.as_array()) {
        for item in arr {
            let Some(uid) = item.get("userId").and_then(|v| v.as_u64()) else {
                continue;
            };
            out.push(UserPresence {
                user_id: uid,
                user_presence_type: item
                    .get("userPresenceType")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0) as u8,
                place_id: item.get("placeId").and_then(|v| v.as_u64()),
                root_place_id: item.get("rootPlaceId").and_then(|v| v.as_u64()),
                game_id: item
                    .get("gameId")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string),
                last_location: item
                    .get("lastLocation")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string(),
            });
        }
    }
    Ok(out)
}

/// Parses raw PlaceID, `roblox://` URI, or `https://www.roblox.com/games/<id>?privateServerLinkCode=...`.
pub fn parse_target(raw: &str) -> Option<TargetSpec> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.chars().all(|c| c.is_ascii_digit()) {
        let place_id = trimmed.parse::<u64>().ok()?;
        return (place_id > 0).then_some(TargetSpec {
            place_id,
            job_id: None,
            link_code: None,
        });
    }

    let normalized = if let Some(rest) = trimmed.strip_prefix("roblox://") {
        if rest.contains('?') {
            trimmed.to_string()
        } else {
            format!("roblox://launch?{rest}")
        }
    } else {
        trimmed.to_string()
    };

    if let Ok(parsed) = Url::parse(&normalized) {
        let mut place_id = None;
        let mut job_id = None;
        let mut link_code = None;

        for (k, v) in parsed.query_pairs() {
            match k.to_ascii_lowercase().as_str() {
                "placeid" => {
                    if let Ok(pid) = v.parse::<u64>() {
                        place_id = Some(pid);
                    }
                }
                "gameinstanceid" | "jobid" if !v.is_empty() => {
                    job_id = Some(v.into_owned());
                }
                "privateserverlinkcode" | "linkcode" | "code" if !v.is_empty() => {
                    link_code = Some(v.into_owned());
                }
                _ => {}
            }
        }

        if place_id.is_none() {
            static GAMES_RE: OnceLock<Regex> = OnceLock::new();
            let re = GAMES_RE.get_or_init(|| Regex::new(r"/games/(\d+)").expect("games re"));
            if let Some(cap) = re.captures(parsed.path()) {
                place_id = cap.get(1).and_then(|m| m.as_str().parse::<u64>().ok());
            }
        }

        if let Some(pid) = place_id.filter(|&p| p > 0) {
            return Some(TargetSpec {
                place_id: pid,
                job_id,
                link_code,
            });
        }
    }

    static FALLBACK_PID: OnceLock<Regex> = OnceLock::new();
    let re = FALLBACK_PID.get_or_init(|| Regex::new(r"\b(\d{6,15})\b").expect("pid re"));
    let pid = re
        .captures(trimmed)
        .and_then(|c| c.get(1))
        .and_then(|m| m.as_str().parse::<u64>().ok())?;
    Some(TargetSpec {
        place_id: pid,
        job_id: None,
        link_code: None,
    })
}

pub fn build_launch_uri(spec: &TargetSpec) -> String {
    let mut uri = format!("roblox://placeId={}", spec.place_id);
    if let Some(ref code) = spec.link_code {
        if !code.is_empty() {
            uri.push_str(&format!("&linkCode={code}"));
            return uri;
        }
    }
    if let Some(ref job) = spec.job_id {
        if !job.is_empty() {
            uri.push_str(&format!("&gameInstanceId={job}"));
        }
    }
    uri
}

/// Picks an open public server JobId for Server-Hop while avoiding currently occupied `exclude_job_ids`.
pub async fn pick_public_server(
    client: &reqwest::Client,
    place_id: u64,
    exclude_job_ids: &HashSet<String>,
) -> Result<Option<String>, String> {
    let url = format!(
        "https://games.roblox.com/v1/games/{place_id}/servers/Public?sortOrder=Asc&limit=50"
    );
    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("server_hop_net: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("server_hop_http_{}", resp.status().as_u16()));
    }
    let body: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    let Some(data) = body.get("data").and_then(|v| v.as_array()) else {
        return Ok(None);
    };
    for server in data {
        let Some(id) = server.get("id").and_then(|v| v.as_str()) else {
            continue;
        };
        let playing = server.get("playing").and_then(|v| v.as_u64()).unwrap_or(0);
        let max_players = server
            .get("maxPlayers")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        if playing < max_players && !exclude_job_ids.contains(id) {
            return Ok(Some(id.to_string()));
        }
    }
    Ok(None)
}

pub async fn logout_cookie(client: &reqwest::Client, cookie: &str) -> Result<(), String> {
    let probe = client
        .post(ROBLOX_LOGOUT_URL)
        .header("Cookie", format!(".ROBLOSECURITY={cookie}"))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if probe.status().is_success() {
        return Ok(());
    }
    if let Some(csrf) = probe
        .headers()
        .get("x-csrf-token")
        .and_then(|v| v.to_str().ok())
    {
        let resp = client
            .post(ROBLOX_LOGOUT_URL)
            .header("Cookie", format!(".ROBLOSECURITY={cookie}"))
            .header("X-CSRF-TOKEN", csrf)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if resp.status().is_success() {
            return Ok(());
        }
    }
    Err("logout_failed".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_place_vip_and_job_targets() {
        let plain = parse_target("2753915549").expect("plain pid");
        assert_eq!(build_launch_uri(&plain), "roblox://placeId=2753915549");

        let vip = parse_target(
            "https://www.roblox.com/games/2753915549/Blox-Fruits?privateServerLinkCode=1234567890",
        )
        .expect("vip");
        assert_eq!(
            build_launch_uri(&vip),
            "roblox://placeId=2753915549&linkCode=1234567890"
        );

        let deep = parse_target("roblox://placeId=2753915549&gameInstanceId=abc-123").expect("deep");
        assert_eq!(
            build_launch_uri(&deep),
            "roblox://placeId=2753915549&gameInstanceId=abc-123"
        );
    }
}
