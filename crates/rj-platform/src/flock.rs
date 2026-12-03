// path: crates/rj-platform/src/flock.rs
// context: Rust 2021 / rj-platform / POSIX flock + atomic write + secret redaction / Rejoin RS v5.0

use regex::Regex;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::io::AsRawFd;
use std::path::Path;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

pub struct FileLock {
    file: File,
}

impl FileLock {
    pub fn acquire_with_timeout(path: &Path, timeout: Duration) -> io::Result<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path)?;
        let deadline = Instant::now() + timeout;
        loop {
            let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
            if rc == 0 {
                return Ok(Self { file });
            }
            let err = io::Error::last_os_error();
            let raw = err.raw_os_error();
            if raw != Some(libc::EWOULDBLOCK) && raw != Some(libc::EINTR) {
                return Err(err);
            }
            if Instant::now() >= deadline {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "flock timeout"));
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    pub fn try_acquire(path: &Path) -> io::Result<Option<Self>> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path)?;
        let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        if rc == 0 {
            Ok(Some(Self { file }))
        } else {
            let err = io::Error::last_os_error();
            if err.raw_os_error() == Some(libc::EWOULDBLOCK) {
                Ok(None)
            } else {
                Err(err)
            }
        }
    }
}

impl Drop for FileLock {
    fn drop(&mut self) {
        unsafe {
            libc::flock(self.file.as_raw_fd(), libc::LOCK_UN);
        }
    }
}

/// Write bytes atomically via a sibling temp file, fsync, chmod, and rename.
pub fn atomic_write(path: &Path, data: &[u8], mode: u32) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let stamp = std::process::id();
    let tid = format!("{:?}", std::thread::current().id())
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>();
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("tmpfile");
    let tmp_path = path.with_file_name(format!(".{file_name}.{stamp}.{tid}.tmp"));

    let mut file = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(&tmp_path)?;
    if let Err(err) = file
        .write_all(data)
        .and_then(|_| file.sync_all())
        .and_then(|_| fs::set_permissions(&tmp_path, fs::Permissions::from_mode(mode)))
        .and_then(|_| fs::rename(&tmp_path, path))
    {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    Ok(())
}

/// Redact Roblox session cookies and Discord webhook tokens from logs and API output.
pub fn mask_secrets(text: &str) -> String {
    static COOKIE_RE: OnceLock<Regex> = OnceLock::new();
    static WEBHOOK_RE: OnceLock<Regex> = OnceLock::new();

    let cookie_re = COOKIE_RE
        .get_or_init(|| Regex::new(r#"_\|WARNING:[^\s;"']+"#).expect("valid cookie regex"));
    let webhook_re = WEBHOOK_RE.get_or_init(|| {
        Regex::new(r"(https?://(?:ptb\.|canary\.)?(?:discord\.com|discordapp\.com)/api/webhooks/\d+/)[^\s/?#]+")
            .expect("valid webhook regex")
    });

    let step1 = cookie_re.replace_all(text, |caps: &regex::Captures| {
        let matched = caps.get(0).map(|m| m.as_str()).unwrap_or_default();
        let prefix: String = matched.chars().take(20).collect();
        format!("{prefix}...<redacted>")
    });
    webhook_re
        .replace_all(&step1, "${1}<redacted>")
        .into_owned()
}

/// Short masked display for a raw session cookie value.
pub fn short_cookie(cookie: &str) -> String {
    let trimmed = cookie.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let head: String = trimmed.chars().take(20).collect();
    if trimmed.chars().count() <= 20 {
        head
    } else {
        format!("{head}...<redacted>")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn flock_blocks_concurrent_acquisition() {
        let dir = TempDir::new().expect("tempdir");
        let lock_path = dir.path().join("pool.lock");
        let guard = FileLock::try_acquire(&lock_path)
            .expect("first acquire")
            .expect("lock acquired");
        assert!(FileLock::try_acquire(&lock_path).expect("second try").is_none());
        let timed = FileLock::acquire_with_timeout(&lock_path, Duration::from_millis(60));
        assert!(timed.is_err());
        drop(guard);
        assert!(FileLock::try_acquire(&lock_path).expect("re-acquire").is_some());
    }

    #[test]
    fn atomic_write_persists_content_and_mode() {
        let dir = TempDir::new().expect("tempdir");
        let target = dir.path().join("nested/config.json");
        atomic_write(&target, br#"{"ok":true}"#, 0o600).expect("atomic write");
        assert_eq!(fs::read_to_string(&target).expect("read"), r#"{"ok":true}"#);
        let mode = fs::metadata(&target).expect("meta").permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    #[test]
    fn mask_secrets_redacts_cookies_and_webhooks() {
        let sample = "auth _|WARNING:-DO-NOT-SHARE-THIS.--EXAMPLETOKEN1234567890 sent to https://discord.com/api/webhooks/123456/super-secret-token";
        let masked = mask_secrets(sample);
        assert!(!masked.contains("EXAMPLETOKEN1234567890"));
        assert!(!masked.contains("super-secret-token"));
        assert!(masked.contains("...<redacted>"));
        assert!(masked.contains("https://discord.com/api/webhooks/123456/<redacted>"));
    }
}
