// path: crates/rj-roblox/src/webhook.rs
// context: Rust 2021 / rj-roblox / SSRF-guarded & secret-masked Discord webhook sender / Rejoin RS v5.0

use reqwest::multipart;
use rj_platform::flock::mask_secrets;
use rj_platform::validate::validate_webhook_url;

pub fn build_embed_payload(title: &str, description: &str, color: u32) -> serde_json::Value {
    serde_json::json!({
        "embeds": [{
            "title": mask_secrets(title),
            "description": mask_secrets(description),
            "color": color,
            "footer": { "text": "Rejoin RS v5.0" }
        }]
    })
}

pub async fn send_discord_webhook(
    client: &reqwest::Client,
    webhook_url: &str,
    payload: &serde_json::Value,
    screenshot_png: Option<Vec<u8>>,
) -> Result<(), String> {
    let valid_url = validate_webhook_url(webhook_url).map_err(str::to_string)?;
    let safe_json = mask_secrets(&payload.to_string());

    let resp = if let Some(png) = screenshot_png {
        let form = multipart::Form::new().text("payload_json", safe_json).part(
            "file",
            multipart::Part::bytes(png)
                .file_name("screenshot.png")
                .mime_str("image/png")
                .map_err(|e| e.to_string())?,
        );
        client.post(valid_url).multipart(form).send().await
    } else {
        let parsed: serde_json::Value =
            serde_json::from_str(&safe_json).unwrap_or_else(|_| payload.clone());
        client.post(valid_url).json(&parsed).send().await
    };

    let resp = resp.map_err(|e| format!("webhook_network_error: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("webhook_http_{}", resp.status().as_u16()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embed_payload_masks_leaked_cookies() {
        let p = build_embed_payload(
            "Status",
            "User token _|WARNING:-DO-NOT-SHARE-THIS.SECRETVALUE999",
            0x57F287,
        );
        let desc = p["embeds"][0]["description"].as_str().unwrap_or("");
        assert!(!desc.contains("SECRETVALUE999"));
        assert!(desc.contains("...<redacted>"));
    }
}
