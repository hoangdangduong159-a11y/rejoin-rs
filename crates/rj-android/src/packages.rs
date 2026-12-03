// path: crates/rj-android/src/packages.rs
// context: Rust 2021 / rj-android / clone package detection & process control / Rejoin RS v5.0

use crate::su::{run_su, sh_quote};
use regex::Regex;
use rj_platform::validate::validate_package_name;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::sync::OnceLock;
use std::time::Duration;

const EXCLUDED_PACKAGES: &[&str] = &[
    "com.termux",
    "com.termux.boot",
    "bin.mt.plus",
    "ru.zdevs.zarchiver",
    "org.swiftapps.swiftbackup",
    "com.cloudflare.onedotonedotonedotone",
    "com.og.launcher",
    "com.og.toolcenter",
    "com.og.gamecenter",
    "com.lwi.android.flapps",
    "ahapps.controlthescreenorientation",
];

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CloneMetadata {
    pub package: String,
    pub is_vng: bool,
    pub clone_number: Option<u32>,
    pub badge: Option<String>,
}

fn roblox_pkg_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)^(com\.roblox|com\.vng\.roblox|free\.noka|com\.delta|com\.codex|com\.arceus|com\.fluxus|com\.cryptic|com\.vegax|vip\.|.*samehwid|.*clone)",
        )
        .expect("valid package regex")
    })
}

pub fn is_candidate_roblox_package(pkg: &str) -> bool {
    let trimmed = pkg.trim();
    if validate_package_name(trimmed).is_err() {
        return false;
    }
    if EXCLUDED_PACKAGES.contains(&trimmed) {
        return false;
    }
    roblox_pkg_regex().is_match(trimmed)
}

pub fn is_vng_package(pkg: &str) -> bool {
    let low = pkg.to_ascii_lowercase();
    low.contains("vng") || low.contains("vietnam")
}

pub fn app_storage_filename(pkg: &str) -> &'static str {
    if is_vng_package(pkg) {
        "robloxapp.vnggames.com_appStorage.json"
    } else {
        "appStorage.json"
    }
}

pub fn parse_pm_packages_output(raw: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut pkgs = Vec::new();
    for line in raw.lines() {
        let cleaned = line.trim().strip_prefix("package:").unwrap_or(line.trim());
        if is_candidate_roblox_package(cleaned) && seen.insert(cleaned.to_string()) {
            pkgs.push(cleaned.to_string());
        }
    }
    pkgs.sort();
    pkgs
}

pub async fn detect_packages() -> Vec<String> {
    if let Ok((0, out, _)) = run_su("pm list packages -3", Duration::from_secs(10)).await {
        let found = parse_pm_packages_output(&out);
        if !found.is_empty() {
            return found;
        }
    }
    if let Ok((0, out, _)) = run_su("ls -1 /data/data", Duration::from_secs(8)).await {
        return parse_pm_packages_output(&out);
    }
    Vec::new()
}

pub async fn read_clone_metadata(pkg: &str) -> Result<CloneMetadata, String> {
    let pkg = validate_package_name(pkg).map_err(str::to_string)?;
    let mut meta = CloneMetadata {
        package: pkg.to_string(),
        is_vng: is_vng_package(pkg),
        clone_number: None,
        badge: None,
    };
    let settings_path = format!("/data/data/{pkg}/files/cloneSettings.json");
    let cmd = format!("cat {} 2>/dev/null", sh_quote(&settings_path));
    if let Ok((0, out, _)) = run_su(&cmd, Duration::from_secs(5)).await {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&out) {
            meta.clone_number = val
                .get("cloneNumber")
                .and_then(|v| v.as_u64())
                .map(|n| n as u32);
            meta.badge = val
                .get("badge")
                .and_then(|v| v.as_str())
                .map(ToString::to_string);
        }
    }
    Ok(meta)
}

/// Fast non-root `/proc` process check with `pidof` root fallback.
pub fn is_app_running_proc(pkg: &str) -> bool {
    if validate_package_name(pkg).is_err() {
        return false;
    }
    let Ok(entries) = fs::read_dir("/proc") else {
        return false;
    };
    for entry in entries.flatten() {
        if !entry
            .file_name()
            .to_string_lossy()
            .chars()
            .all(|c| c.is_ascii_digit())
        {
            continue;
        }
        if let Ok(bytes) = fs::read(entry.path().join("cmdline")) {
            let cmd = String::from_utf8_lossy(&bytes);
            if cmd.split('\0').next() == Some(pkg) {
                return true;
            }
        }
    }
    false
}

pub async fn is_app_running(pkg: &str) -> bool {
    let Ok(valid) = validate_package_name(pkg) else {
        return false;
    };
    if is_app_running_proc(valid) {
        return true;
    }
    let cmd = format!("pidof {} 2>/dev/null", sh_quote(valid));
    matches!(run_su(&cmd, Duration::from_secs(4)).await, Ok((0, out, _)) if !out.trim().is_empty())
}

pub async fn force_stop(pkg: &str) -> Result<(), String> {
    let pkg = validate_package_name(pkg).map_err(str::to_string)?;
    let cmd = format!("am force-stop {}", sh_quote(pkg));
    let (rc, _, stderr) = run_su(&cmd, Duration::from_secs(8)).await?;
    if rc == 0 {
        Ok(())
    } else {
        Err(format!("force_stop_failed: {}", stderr.trim()))
    }
}

pub async fn stop_package(pkg: &str, focus_termux: bool) -> Result<(), String> {
    let pkg = validate_package_name(pkg).map_err(str::to_string)?;
    if focus_termux && is_app_running(pkg).await {
        let _ = run_su(
            "am start --activity-reorder-to-front -n com.termux/com.termux.app.TermuxActivity >/dev/null 2>&1",
            Duration::from_secs(5),
        )
        .await;
    }
    force_stop(pkg).await
}

pub async fn clear_app_cache(pkg: &str) -> Result<(), String> {
    let pkg = validate_package_name(pkg).map_err(str::to_string)?;
    let cmd = format!(
        "rm -rf /data/data/{pkg}/cache /data/data/{pkg}/code_cache /data/data/{pkg}/app_webview/Default/Cache '/data/data/{pkg}/app_webview/Default/Code Cache'"
    );
    let (rc, _, stderr) = run_su(&cmd, Duration::from_secs(10)).await?;
    if rc == 0 {
        Ok(())
    } else {
        Err(format!("clear_cache_failed: {}", stderr.trim()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_roblox_clones_and_rejects_system_apps() {
        let raw = "\
package:com.termux
package:com.roblox.client
package:com.vng.roblox.client
package:com.delta.clone1
package:bin.mt.plus
package:com.android.settings
package:free.noka.roblox2
";
        let list = parse_pm_packages_output(raw);
        assert_eq!(
            list,
            vec![
                "com.delta.clone1",
                "com.roblox.client",
                "com.vng.roblox.client",
                "free.noka.roblox2",
            ]
        );
        assert!(is_vng_package("com.vng.roblox.client"));
        assert!(!is_vng_package("com.roblox.client"));
        assert_eq!(
            app_storage_filename("com.vng.roblox.client"),
            "robloxapp.vnggames.com_appStorage.json"
        );
    }
}
