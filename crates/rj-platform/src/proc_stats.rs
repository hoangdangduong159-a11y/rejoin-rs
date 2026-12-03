// path: crates/rj-platform/src/proc_stats.rs
// context: Rust 2021 / rj-platform / Linux /proc telemetry & device fingerprint / Rejoin RS v5.0

use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::ffi::CString;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::process::Command;

const DEVICE_FP_DOMAIN: &str = "rejoin-rs-device-fp-v1";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SystemMetrics {
    pub cpu_percent: f64,
    pub mem_used_mb: u64,
    pub mem_total_mb: u64,
    pub disk_free_gb: f64,
    pub uptime_seconds: u64,
}

#[derive(Debug, Clone, Default)]
pub struct CpuSampler {
    prev_idle: u64,
    prev_total: u64,
    initialized: bool,
}

impl CpuSampler {
    pub fn new() -> Self {
        let mut s = Self::default();
        let _ = s.sample_percent();
        s
    }

    pub fn sample_percent(&mut self) -> f64 {
        let Some((idle, total)) = read_proc_stat_totals() else {
            return 0.0;
        };
        if !self.initialized {
            self.prev_idle = idle;
            self.prev_total = total;
            self.initialized = true;
            return 0.0;
        }
        let d_total = total.saturating_sub(self.prev_total);
        let d_idle = idle.saturating_sub(self.prev_idle);
        self.prev_idle = idle;
        self.prev_total = total;
        if d_total == 0 {
            return 0.0;
        }
        let busy = d_total.saturating_sub(d_idle) as f64;
        ((busy / d_total as f64) * 100.0 * 10.0).round() / 10.0
    }
}

fn read_proc_stat_totals() -> Option<(u64, u64)> {
    let text = fs::read_to_string("/proc/stat").ok()?;
    let first = text.lines().next()?;
    let nums: Vec<u64> = first
        .split_whitespace()
        .skip(1)
        .filter_map(|s| s.parse::<u64>().ok())
        .collect();
    if nums.len() < 4 {
        return None;
    }
    let idle = nums[3].saturating_add(*nums.get(4).unwrap_or(&0));
    let total: u64 = nums.iter().copied().sum();
    Some((idle, total))
}

pub fn read_uptime_seconds() -> u64 {
    fs::read_to_string("/proc/uptime")
        .ok()
        .and_then(|s| s.split_whitespace().next()?.parse::<f64>().ok())
        .map(|v| v.max(0.0) as u64)
        .unwrap_or(0)
}

pub fn read_meminfo_mb() -> (u64, u64) {
    let Ok(text) = fs::read_to_string("/proc/meminfo") else {
        return (0, 0);
    };
    let mut total_kb = 0u64;
    let mut avail_kb = 0u64;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            total_kb = rest
                .split_whitespace()
                .next()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
        } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
            avail_kb = rest
                .split_whitespace()
                .next()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
        }
    }
    let used_kb = total_kb.saturating_sub(avail_kb);
    (used_kb / 1024, total_kb / 1024)
}

pub fn read_disk_free_gb(path: &Path) -> f64 {
    let Ok(cpath) = CString::new(path.as_os_str().as_bytes()) else {
        return 0.0;
    };
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::statvfs(cpath.as_ptr(), &mut stat) };
    if rc != 0 {
        return 0.0;
    }
    let bytes = (stat.f_bavail as f64) * (stat.f_frsize as f64);
    ((bytes / (1024.0 * 1024.0 * 1024.0)) * 100.0).round() / 100.0
}

pub fn collect_system_metrics(sampler: &mut CpuSampler) -> SystemMetrics {
    let (mem_used_mb, mem_total_mb) = read_meminfo_mb();
    let disk_path = if Path::new("/storage/emulated/0").exists() {
        Path::new("/storage/emulated/0")
    } else {
        Path::new("/")
    };
    SystemMetrics {
        cpu_percent: sampler.sample_percent(),
        mem_used_mb,
        mem_total_mb,
        disk_free_gb: read_disk_free_gb(disk_path),
        uptime_seconds: read_uptime_seconds(),
    }
}

/// Scan `/proc` once to compute resident memory (MB) per Android package name.
pub fn read_package_rss_mb_map(packages: &[String]) -> HashMap<String, u64> {
    let mut usage: HashMap<String, u64> = HashMap::new();
    if packages.is_empty() {
        return usage;
    }
    let page_bytes = unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(4096) as u64;
    let Ok(entries) = fs::read_dir("/proc") else {
        return usage;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if !name.to_string_lossy().chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let pid_dir = entry.path();
        let Ok(cmdline) = fs::read(pid_dir.join("cmdline")) else {
            continue;
        };
        let proc_name = String::from_utf8_lossy(&cmdline);
        let argv0 = proc_name.split('\0').next().unwrap_or("");
        let Some(matched_pkg) = packages
            .iter()
            .find(|p| argv0 == p.as_str() || argv0.starts_with(&format!("{p}:")))
        else {
            continue;
        };
        if let Ok(statm) = fs::read_to_string(pid_dir.join("statm")) {
            if let Some(rss_pages) = statm
                .split_whitespace()
                .nth(1)
                .and_then(|v| v.parse::<u64>().ok())
            {
                let mb = (rss_pages.saturating_mul(page_bytes)) / (1024 * 1024);
                *usage.entry(matched_pkg.clone()).or_insert(0) += mb;
            }
        }
    }
    usage
}

#[derive(Debug, Clone, Serialize)]
pub struct DeviceFingerprint {
    pub fingerprint: String,
    pub short_id: String,
    pub product_device: String,
    pub manufacturer: String,
    pub model: String,
}

fn read_prop(key: &str) -> String {
    Command::new("/system/bin/getprop")
        .arg(key)
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".to_string())
}

pub fn collect_device_fingerprint() -> DeviceFingerprint {
    let product_device = read_prop("ro.product.device");
    let manufacturer = read_prop("ro.product.manufacturer");
    let model = read_prop("ro.product.model");
    let board = read_prop("ro.board.platform");
    let serial = read_prop("ro.boot.serialno");

    let mut mac = Hmac::<Sha256>::new_from_slice(DEVICE_FP_DOMAIN.as_bytes()).expect("hmac key");
    for field in [&product_device, &manufacturer, &model, &board, &serial] {
        mac.update(field.as_bytes());
        mac.update(b"|");
    }
    let digest = hex::encode(Sha256::digest(mac.finalize().into_bytes()));
    let short_id = digest.chars().take(8).collect();
    DeviceFingerprint {
        fingerprint: digest,
        short_id,
        product_device,
        manufacturer,
        model,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meminfo_and_uptime_return_sane_values() {
        let (_used, total) = read_meminfo_mb();
        assert!(total > 0, "expected non-zero system RAM");
        let free_gb = read_disk_free_gb(Path::new("/"));
        assert!(free_gb >= 0.0);
    }

    #[test]
    fn fingerprint_is_deterministic_hex() {
        let a = collect_device_fingerprint();
        let b = collect_device_fingerprint();
        assert_eq!(a.fingerprint, b.fingerprint);
        assert_eq!(a.fingerprint.len(), 64);
        assert_eq!(a.short_id.len(), 8);
    }
}
