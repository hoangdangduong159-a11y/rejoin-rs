// path: crates/rj-platform/src/env.rs
// context: Rust 2021 / rj-platform / tokio / 64-bit AArch64 Android / Rejoin RS v5.0

use std::path::PathBuf;

pub const TERMUX_HOME: &str = "/data/data/com.termux/files/home";
pub const DOWNLOAD_DIR: &str = "/storage/emulated/0/Download";
pub const DEFAULT_HUB_DIR: &str = "/storage/emulated/0/Download/RejoinTool";
pub const DEFAULT_IPC_SOCK: &str = "/data/data/com.termux/files/home/.rejoin_rs_ipc.sock";
pub const DEFAULT_DAEMON_LOCK: &str = "/data/data/com.termux/files/home/.rejoin_rs_daemon.lock";
pub const TERMUX_BOOT_DIR: &str = "/data/data/com.termux/files/home/.termux/boot";
pub const TERMUX_BOOT_SCRIPT: &str = "/data/data/com.termux/files/home/.termux/boot/rejoin_rs.sh";
pub const DEFAULT_AUTOEXEC_DIR: &str = "/storage/emulated/0/Delta/Autoexecute";
pub const DEFAULT_WORKSPACE_DIR: &str = "/storage/emulated/0/Delta/Workspace";

const PROXY_AND_TLS_ENV_VARS: &[&str] = &[
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "http_proxy",
    "https_proxy",
    "all_proxy",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "REQUESTS_CA_BUNDLE",
    "CURL_CA_BUNDLE",
    "NODE_EXTRA_CA_CERTS",
];

/// Returns the active runtime data directory (`RJ_HOME` override or `~/.local/share/rejoin-rs`).
pub fn data_dir() -> PathBuf {
    if let Ok(custom) = std::env::var("RJ_HOME") {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        let trimmed = home.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed).join(".local/share/rejoin-rs");
        }
    }
    PathBuf::from(TERMUX_HOME).join(".local/share/rejoin-rs")
}

/// Returns the default Unix domain socket path (`RJ_IPC_SOCK` override or `DEFAULT_IPC_SOCK`).
pub fn ipc_socket_path() -> PathBuf {
    if let Ok(custom) = std::env::var("RJ_IPC_SOCK") {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    PathBuf::from(DEFAULT_IPC_SOCK)
}

/// Strip untrusted proxy and custom CA override variables before outbound HTTPS calls.
pub fn sanitize_network_env() {
    for key in PROXY_AND_TLS_ENV_VARS {
        std::env::remove_var(key);
    }
}

pub fn is_termux_env() -> bool {
    std::path::Path::new(TERMUX_HOME).exists()
}
