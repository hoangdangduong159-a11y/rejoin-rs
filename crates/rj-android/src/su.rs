// path: crates/rj-android/src/su.rs
// context: Rust 2021 / rj-android / safe Android root shell runner / Rejoin RS v5.0

use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;

/// POSIX single-quote shell escaping.
pub fn sh_quote(raw: &str) -> String {
    if raw.is_empty() {
        return "''".to_string();
    }
    let mut out = String::with_capacity(raw.len() + 2);
    out.push('\'');
    for ch in raw.chars() {
        if ch == '\'' {
            out.push_str("'\"'\"'");
        } else {
            out.push(ch);
        }
    }
    out.push('\'');
    out
}

pub fn is_already_root() -> bool {
    unsafe { libc::geteuid() == 0 }
}

/// Execute a shell snippet with root privileges, enforcing a strict timeout.
pub async fn run_su(script: &str, timeout: Duration) -> Result<(i32, String, String), String> {
    let mut cmd = if is_already_root() {
        let mut c = Command::new("/system/bin/sh");
        c.args(["-c", script]);
        c
    } else {
        let mut c = Command::new("su");
        c.args(["-c", script]);
        c
    };
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let child = cmd.spawn().map_err(|e| format!("su_spawn_failed: {e}"))?;
    match tokio::time::timeout(timeout, child.wait_with_output()).await {
        Ok(Ok(out)) => {
            let code = out.status.code().unwrap_or(-1);
            let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
            let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
            Ok((code, stdout, stderr))
        }
        Ok(Err(e)) => Err(format!("su_wait_failed: {e}")),
        Err(_) => Err("su_timeout".to_string()),
    }
}

pub async fn has_root() -> bool {
    if is_already_root() {
        return true;
    }
    match run_su("id -u", Duration::from_secs(4)).await {
        Ok((0, out, _)) => out.trim() == "0",
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sh_quote_escapes_single_quotes_and_metacharacters() {
        assert_eq!(sh_quote(""), "''");
        assert_eq!(sh_quote("abc"), "'abc'");
        assert_eq!(sh_quote("a'b;rm -rf /"), "'a'\"'\"'b;rm -rf /'");
    }
}
