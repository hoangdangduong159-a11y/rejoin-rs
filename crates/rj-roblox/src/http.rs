// path: crates/rj-roblox/src/http.rs
// context: Rust 2021 / rj-roblox / rustls+ring standalone HTTPS client / Rejoin RS v5.0

use std::sync::Once;
use std::time::Duration;

pub const ROBLOX_ANDROID_UA: &str = "Mozilla/5.0 (Linux; Android 13; SM-S918U) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Mobile Safari/537.36";

static TLS_INIT: Once = Once::new();

/// Installs the `ring` crypto provider for `rustls` so HTTPS works standalone under Android root.
pub fn init_tls_provider() {
    TLS_INIT.call_once(|| {
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

pub fn build_roblox_client(timeout_secs: u64) -> Result<reqwest::Client, String> {
    init_tls_provider();
    rj_platform::env::sanitize_network_env();
    reqwest::Client::builder()
        .timeout(Duration::from_secs(timeout_secs.max(3)))
        .user_agent(ROBLOX_ANDROID_UA)
        .build()
        .map_err(|e| format!("http_client_build: {e}"))
}
