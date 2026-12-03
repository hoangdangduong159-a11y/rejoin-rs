// path: crates/rj-engine/src/config.rs
// context: Rust 2021 / rj-engine / application, instance & profile configuration / Rejoin RS v5.0

use rj_android::window::LayoutMode;
use rj_platform::env::{DEFAULT_AUTOEXEC_DIR, DEFAULT_HUB_DIR, DEFAULT_WORKSPACE_DIR};
use rj_platform::flock::atomic_write;
use rj_platform::validate::validate_device_name;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::path::Path;

fn default_true() -> bool {
    true
}
fn default_profile_name() -> String {
    "default".to_string()
}
fn default_hub_dir() -> String {
    DEFAULT_HUB_DIR.to_string()
}
fn default_error_264_action() -> String {
    "cooldown".to_string()
}
fn default_sort_mode() -> String {
    LayoutMode::LeftToRight.as_str().to_string()
}
fn default_tab_delay() -> u64 {
    12
}
fn default_exec_timeout() -> u64 {
    90
}
fn default_sort_interval() -> u64 {
    15
}
fn default_webhook_interval() -> u64 {
    5
}
fn default_poll_interval() -> u64 {
    4
}
fn default_web_host() -> String {
    "127.0.0.1".to_string()
}
fn default_web_port() -> u16 {
    8787
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct InstanceConfig {
    pub name: String,
    pub package: String,
    #[serde(default = "default_profile_name")]
    pub profile: String,
    pub target: String,
    pub workspace: String,
    pub autoexec: String,
    #[serde(default = "default_true")]
    pub use_cookie_queue: bool,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

impl Default for InstanceConfig {
    fn default() -> Self {
        Self {
            name: String::new(),
            package: String::new(),
            profile: default_profile_name(),
            target: String::new(),
            workspace: DEFAULT_WORKSPACE_DIR.to_string(),
            autoexec: DEFAULT_AUTOEXEC_DIR.to_string(),
            use_cookie_queue: true,
            enabled: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub device_name: String,
    pub webhook: String,
    #[serde(default = "default_webhook_interval")]
    pub webhook_interval_minutes: u64,
    #[serde(default = "default_true")]
    pub check_executor: bool,
    #[serde(default = "default_exec_timeout")]
    pub executor_timeout_seconds: u64,
    #[serde(default = "default_tab_delay")]
    pub tab_delay_seconds: u64,
    #[serde(default = "default_poll_interval")]
    pub poll_interval_seconds: u64,
    #[serde(default = "default_true")]
    pub sort_tabs: bool,
    #[serde(default = "default_sort_mode")]
    pub sort_tabs_mode: String,
    pub tiny_sort_tabs: bool,
    #[serde(default = "default_sort_interval")]
    pub sort_tabs_interval_seconds: u64,
    #[serde(default = "default_true")]
    pub download_hub_sync: bool,
    #[serde(default = "default_hub_dir")]
    pub download_hub_dir: String,
    pub server_hop_on_disconnect: bool,
    #[serde(default = "default_error_264_action")]
    pub error_264_action: String,
    pub change_acc_cus: bool,
    pub change_acc_bf: bool,
    pub no_rejoin_captcha: bool,
    pub no_rejoin_faceid: bool,
    pub fps_cap: u32,
    #[serde(default = "default_web_host")]
    pub web_host: String,
    #[serde(default = "default_web_port")]
    pub web_port: u16,
    pub web_token: String,
    pub instances: Vec<InstanceConfig>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            device_name: String::new(),
            webhook: String::new(),
            webhook_interval_minutes: default_webhook_interval(),
            check_executor: true,
            executor_timeout_seconds: default_exec_timeout(),
            tab_delay_seconds: default_tab_delay(),
            poll_interval_seconds: default_poll_interval(),
            sort_tabs: true,
            sort_tabs_mode: default_sort_mode(),
            tiny_sort_tabs: false,
            sort_tabs_interval_seconds: default_sort_interval(),
            download_hub_sync: true,
            download_hub_dir: default_hub_dir(),
            server_hop_on_disconnect: false,
            error_264_action: default_error_264_action(),
            change_acc_cus: true,
            change_acc_bf: false,
            no_rejoin_captcha: false,
            no_rejoin_faceid: false,
            fps_cap: 15,
            web_host: default_web_host(),
            web_port: default_web_port(),
            web_token: String::new(),
            instances: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ProfileConfig {
    pub name: String,
    pub rotate_on: Vec<String>,
    pub rules: Vec<Value>,
    pub max_rejoins_before_rotate: u64,
    pub heartbeat_timeout_seconds: u64,
}

pub fn load_app_config(path: &Path) -> Result<AppConfig, String> {
    if !path.exists() {
        return Ok(AppConfig::default());
    }
    let raw = fs::read_to_string(path).map_err(|e| format!("read_config: {e}"))?;
    let cfg: AppConfig =
        serde_json::from_str(&raw).map_err(|e| format!("parse_config_invalid: {e}"))?;
    if !cfg.device_name.is_empty() {
        validate_device_name(&cfg.device_name).map_err(str::to_string)?;
    }
    Ok(cfg)
}

pub fn save_app_config(path: &Path, cfg: &AppConfig) -> Result<(), String> {
    let body = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    atomic_write(path, body.as_bytes(), 0o644).map_err(|e| e.to_string())
}

pub fn load_profile(profiles_dir: &Path, name: &str) -> ProfileConfig {
    let safe_name = name.trim();
    if safe_name.is_empty()
        || safe_name.contains('/')
        || safe_name.contains('\\')
        || safe_name.contains("..")
    {
        return ProfileConfig::default();
    }
    let path = profiles_dir.join(format!("{safe_name}.json"));
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<ProfileConfig>(&s).ok())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn app_config_roundtrip_and_defaults() {
        let dir = TempDir::new().expect("tempdir");
        let path = dir.path().join("config.json");
        let mut cfg = AppConfig {
            device_name: "node-1".to_string(),
            ..Default::default()
        };
        cfg.instances.push(InstanceConfig {
            name: "inst1".to_string(),
            package: "com.roblox.client".to_string(),
            target: "2753915549".to_string(),
            ..Default::default()
        });
        save_app_config(&path, &cfg).expect("save");
        let loaded = load_app_config(&path).expect("load");
        assert_eq!(loaded.device_name, "node-1");
        assert_eq!(loaded.instances.len(), 1);
        assert_eq!(loaded.sort_tabs_mode, "left_to_right");
    }
}
