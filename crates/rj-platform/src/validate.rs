// path: crates/rj-platform/src/validate.rs
// context: Rust 2021 / rj-platform / trust-boundary input & SSRF validation / Rejoin RS v5.0

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::{Component, Path, PathBuf};
use url::{Host, Url};

/// Strictly validates an Android package name (`com.roblox.client`) to block shell injection.
pub fn validate_package_name(pkg: &str) -> Result<&str, &'static str> {
    let trimmed = pkg.trim();
    if trimmed.is_empty() || trimmed.len() > 128 || !trimmed.contains('.') {
        return Err("invalid_package_name");
    }
    for segment in trimmed.split('.') {
        let mut chars = segment.chars();
        let Some(first) = chars.next() else {
            return Err("invalid_package_name");
        };
        if !first.is_ascii_alphabetic() {
            return Err("invalid_package_name");
        }
        if !chars.all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err("invalid_package_name");
        }
    }
    Ok(trimmed)
}

pub fn validate_http_url(raw: &str) -> Result<Url, &'static str> {
    let parsed = Url::parse(raw.trim()).map_err(|_| "invalid_url")?;
    match parsed.scheme() {
        "http" | "https" if parsed.host().is_some() => Ok(parsed),
        _ => Err("invalid_url"),
    }
}

fn is_private_v4(ip: Ipv4Addr) -> bool {
    ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_documentation()
        || ip.is_unspecified()
        || ip.octets()[0] == 100 && (ip.octets()[1] & 0b1100_0000) == 0b0100_0000
}

fn is_private_v6(ip: Ipv6Addr) -> bool {
    ip.is_loopback()
        || ip.is_unspecified()
        || (ip.segments()[0] & 0xfe00) == 0xfc00
        || (ip.segments()[0] & 0xffc0) == 0xfe80
        || ip.to_ipv4_mapped().is_some_and(is_private_v4)
}

pub fn is_restricted_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_private_v4(v4),
        IpAddr::V6(v6) => is_private_v6(v6),
    }
}

/// Validates an external HTTPS webhook URL, blocking localhost and private/link-local hosts.
pub fn validate_webhook_url(raw: &str) -> Result<Url, &'static str> {
    let parsed = validate_http_url(raw)?;
    if parsed.scheme() != "https" {
        return Err("webhook_must_be_https");
    }
    match parsed.host() {
        Some(Host::Domain(domain)) => {
            let low = domain.to_ascii_lowercase();
            if low == "localhost" || low.ends_with(".localhost") || low.ends_with(".local") {
                return Err("webhook_host_restricted");
            }
            if let Ok(ip) = low.parse::<IpAddr>() {
                if is_restricted_ip(ip) {
                    return Err("webhook_host_restricted");
                }
            }
            Ok(parsed)
        }
        Some(Host::Ipv4(v4)) if !is_private_v4(v4) => Ok(parsed),
        Some(Host::Ipv6(v6)) if !is_private_v6(v6) => Ok(parsed),
        _ => Err("webhook_host_restricted"),
    }
}

pub fn validate_safe_relative_name(name: &str) -> Result<&str, &'static str> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed.len() > 160
        || trimmed.contains('\0')
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed == "."
        || trimmed == ".."
    {
        return Err("invalid_file_name");
    }
    Ok(trimmed)
}

/// Joins a validated single-segment file name beneath `root`, rejecting traversal or symlink escape.
pub fn join_under_root(root: &Path, rel: &str) -> Result<PathBuf, &'static str> {
    let safe = validate_safe_relative_name(rel)?;
    let joined = root.join(safe);
    for comp in joined.components() {
        if matches!(comp, Component::ParentDir) {
            return Err("path_traversal_rejected");
        }
    }
    if root.exists() {
        let canon_root = std::fs::canonicalize(root).map_err(|_| "root_unresolvable")?;
        if joined.exists() {
            let canon_target = std::fs::canonicalize(&joined).map_err(|_| "target_unresolvable")?;
            if !canon_target.starts_with(&canon_root) || canon_target == canon_root {
                return Err("symlink_escape_rejected");
            }
        }
    }
    Ok(joined)
}

pub fn validate_device_name(name: &str) -> Result<&str, &'static str> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.len() > 64 || trimmed.contains('\0') {
        return Err("invalid_device_name");
    }
    Ok(trimmed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn package_name_blocks_shell_injection() {
        assert!(validate_package_name("com.roblox.client").is_ok());
        assert!(validate_package_name("com.vng.roblox.client_1").is_ok());
        assert!(validate_package_name("com.roblox;rm -rf /").is_err());
        assert!(validate_package_name("../etc/passwd").is_err());
        assert!(validate_package_name("singleword").is_err());
        assert!(validate_package_name("").is_err());
    }

    #[test]
    fn webhook_url_blocks_ssrf_targets() {
        assert!(validate_webhook_url("https://discord.com/api/webhooks/1/abc").is_ok());
        assert!(validate_webhook_url("http://discord.com/api/webhooks/1/abc").is_err());
        assert!(validate_webhook_url("https://127.0.0.1/hook").is_err());
        assert!(validate_webhook_url("https://169.254.169.254/latest/meta-data").is_err());
        assert!(validate_webhook_url("https://localhost:8787/api").is_err());
        assert!(validate_webhook_url("https://[::1]/api").is_err());
    }

    #[test]
    fn join_under_root_blocks_traversal_and_symlink_escape() {
        let root = TempDir::new().expect("root");
        let outside = TempDir::new().expect("outside");
        let secret = outside.path().join("secret.txt");
        std::fs::write(&secret, "secret").expect("write");

        assert!(join_under_root(root.path(), "script.lua").is_ok());
        assert!(join_under_root(root.path(), "../escape.lua").is_err());
        assert!(join_under_root(root.path(), "sub/file.lua").is_err());

        let link = root.path().join("evil.lua");
        std::os::unix::fs::symlink(&secret, &link).expect("symlink");
        assert!(join_under_root(root.path(), "evil.lua").is_err());
    }
}
