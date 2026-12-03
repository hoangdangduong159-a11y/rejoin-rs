// path: crates/rj-store/src/store.rs
// context: Rust 2021 / rj-store / FileLock-protected cookie queue & assignment store / Rejoin RS v5.0

use crate::line::{parse_account_line, ParsedAccountLine};
use crate::password_db::CredentialsDb;
use regex::Regex;
use rj_platform::flock::{atomic_write, mask_secrets, FileLock};
use rj_platform::validate::join_under_root;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct QueueCounts {
    pub queued: usize,
    pub done: usize,
    pub dead: usize,
    pub assigned: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AssignedAccount {
    pub cookie: String,
    pub raw_line: String,
    pub user_id: Option<u64>,
    pub username: Option<String>,
    pub assigned_at: i64,
}

#[derive(Debug, Clone)]
pub struct AccountStore {
    root: PathBuf,
}

impl AccountStore {
    pub fn new(root: PathBuf) -> Result<Self, String> {
        let store = Self { root };
        store.ensure_files()?;
        Ok(store)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn cookies_path(&self) -> PathBuf {
        self.root.join("cookies.txt")
    }

    pub fn done_path(&self) -> PathBuf {
        self.root.join("done.txt")
    }

    pub fn dead_path(&self) -> PathBuf {
        self.root.join("dead.txt")
    }

    pub fn state_path(&self) -> PathBuf {
        self.root.join("state.json")
    }

    pub fn switched_dir(&self) -> PathBuf {
        self.root.join("switched")
    }

    pub fn creds_db_path(&self) -> PathBuf {
        self.root.join("credentials.db")
    }

    fn lock_path(&self) -> PathBuf {
        self.root.join("cookies.txt.lock")
    }

    fn lock(&self) -> Result<FileLock, String> {
        FileLock::acquire_with_timeout(&self.lock_path(), Duration::from_secs(10))
            .map_err(|e| format!("store_lock_failed: {e}"))
    }

    pub fn ensure_files(&self) -> Result<(), String> {
        fs::create_dir_all(&self.root).map_err(|e| e.to_string())?;
        fs::create_dir_all(self.switched_dir()).map_err(|e| e.to_string())?;
        for p in [self.cookies_path(), self.done_path(), self.dead_path()] {
            if !p.exists() {
                atomic_write(&p, b"", 0o600).map_err(|e| e.to_string())?;
            }
        }
        if !self.state_path().exists() {
            atomic_write(&self.state_path(), b"{}", 0o600).map_err(|e| e.to_string())?;
        }
        let _ = CredentialsDb::open(&self.creds_db_path())?;
        Ok(())
    }

    fn read_nonempty_lines(path: &Path) -> Vec<String> {
        fs::read_to_string(path)
            .unwrap_or_default()
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .map(ToString::to_string)
            .collect()
    }

    pub fn queue(&self) -> Vec<ParsedAccountLine> {
        let _guard = self.lock().ok();
        Self::read_nonempty_lines(&self.cookies_path())
            .iter()
            .filter_map(|l| parse_account_line(l))
            .collect()
    }

    pub fn counts(&self) -> QueueCounts {
        let _guard = self.lock().ok();
        let queued = Self::read_nonempty_lines(&self.cookies_path()).len();
        let done = Self::read_nonempty_lines(&self.done_path()).len();
        let dead = Self::read_nonempty_lines(&self.dead_path()).len();
        let assigned = self.read_state_unlocked().len();
        QueueCounts {
            queued,
            done,
            dead,
            assigned,
        }
    }

    pub fn switched_counts(&self) -> BTreeMap<String, usize> {
        let mut counts = BTreeMap::new();
        let Ok(entries) = fs::read_dir(self.switched_dir()) else {
            return counts;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if let Some(stem) = name.strip_suffix(".txt") {
                let n = Self::read_nonempty_lines(&entry.path()).len();
                counts.insert(stem.to_string(), n);
            }
        }
        counts
    }

    pub fn switched_preview(&self, max_per_category: usize) -> BTreeMap<String, Vec<String>> {
        let mut out = BTreeMap::new();
        let Ok(entries) = fs::read_dir(self.switched_dir()) else {
            return out;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if let Some(stem) = name.strip_suffix(".txt") {
                let lines = Self::read_nonempty_lines(&entry.path());
                let start = lines.len().saturating_sub(max_per_category);
                let masked: Vec<String> = lines[start..].iter().map(|l| mask_secrets(l)).collect();
                out.insert(stem.to_string(), masked);
            }
        }
        out
    }

    /// Appends unique valid cookie lines into `cookies.txt` and saves any `user:pass` into `credentials.db`.
    pub fn add_cookies(&self, raw_text: &str) -> Result<usize, String> {
        let _guard = self.lock()?;
        let mut existing_lines = Self::read_nonempty_lines(&self.cookies_path());
        let mut seen: HashSet<String> = existing_lines
            .iter()
            .filter_map(|l| parse_account_line(l).map(|p| p.sha256))
            .collect();

        let creds = CredentialsDb::open(&self.creds_db_path()).ok();
        let mut added = 0usize;
        for line in raw_text.lines() {
            if let Some(parsed) = parse_account_line(line) {
                if let (Some(ref u), Some(ref p), Some(ref db)) =
                    (&parsed.username_hint, &parsed.password_hint, &creds)
                {
                    let _ = db.save_password(u, p);
                }
                if seen.insert(parsed.sha256) {
                    existing_lines.push(parsed.raw);
                    added += 1;
                }
            }
        }

        if added > 0 {
            let mut body = existing_lines.join("\n");
            body.push('\n');
            atomic_write(&self.cookies_path(), body.as_bytes(), 0o600)
                .map_err(|e| e.to_string())?;
        }
        Ok(added)
    }

    pub fn pop(&self) -> Result<Option<ParsedAccountLine>, String> {
        let _guard = self.lock()?;
        let mut lines = Self::read_nonempty_lines(&self.cookies_path());
        let mut popped = None;
        let mut remaining = Vec::with_capacity(lines.len());
        for line in lines.drain(..) {
            if popped.is_none() {
                if let Some(parsed) = parse_account_line(&line) {
                    popped = Some(parsed);
                    continue;
                }
            }
            remaining.push(line);
        }
        let body = if remaining.is_empty() {
            String::new()
        } else {
            format!("{}\n", remaining.join("\n"))
        };
        atomic_write(&self.cookies_path(), body.as_bytes(), 0o600).map_err(|e| e.to_string())?;
        Ok(popped)
    }

    pub fn push_front(&self, raw_line: &str) -> Result<bool, String> {
        let Some(parsed) = parse_account_line(raw_line) else {
            return Ok(false);
        };
        let _guard = self.lock()?;
        let existing = Self::read_nonempty_lines(&self.cookies_path());
        if existing
            .iter()
            .filter_map(|l| parse_account_line(l))
            .any(|p| p.sha256 == parsed.sha256)
        {
            return Ok(false);
        }
        let mut out = Vec::with_capacity(existing.len() + 1);
        out.push(parsed.raw);
        out.extend(existing);
        let body = format!("{}\n", out.join("\n"));
        atomic_write(&self.cookies_path(), body.as_bytes(), 0o600).map_err(|e| e.to_string())?;
        Ok(true)
    }

    pub fn return_tail(&self, raw_line: &str) -> Result<bool, String> {
        Ok(self.add_cookies(raw_line)? > 0)
    }

    pub fn prune_invalid_cookies(&self) -> Result<usize, String> {
        let _guard = self.lock()?;
        let lines = Self::read_nonempty_lines(&self.cookies_path());
        let before = lines.len();
        let mut seen = HashSet::new();
        let mut kept = Vec::new();
        for line in lines {
            if let Some(p) = parse_account_line(&line) {
                if seen.insert(p.sha256) {
                    kept.push(p.raw);
                }
            }
        }
        let removed = before.saturating_sub(kept.len());
        let body = if kept.is_empty() {
            String::new()
        } else {
            format!("{}\n", kept.join("\n"))
        };
        atomic_write(&self.cookies_path(), body.as_bytes(), 0o600).map_err(|e| e.to_string())?;
        Ok(removed)
    }

    fn append_line(path: &Path, line: &str) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .map_err(|e| e.to_string())?;
        writeln!(file, "{}", line.trim()).map_err(|e| e.to_string())
    }

    pub fn record_done(&self, line: &str, reason: &str) -> Result<(), String> {
        let _guard = self.lock()?;
        let entry = if reason.trim().is_empty() {
            line.trim().to_string()
        } else {
            format!("{} # {}", line.trim(), reason.trim())
        };
        Self::append_line(&self.done_path(), &entry)
    }

    pub fn record_dead(&self, line: &str, reason: &str) -> Result<(), String> {
        let _guard = self.lock()?;
        let entry = if reason.trim().is_empty() {
            line.trim().to_string()
        } else {
            format!("{} # {}", line.trim(), reason.trim())
        };
        Self::append_line(&self.dead_path(), &entry)
    }

    pub fn record_switched(&self, category: &str, line: &str, reason: &str) -> Result<(), String> {
        let _guard = self.lock()?;
        let safe_cat = sanitize_category(category);
        let fname = format!("{safe_cat}.txt");
        let path = join_under_root(&self.switched_dir(), &fname).map_err(str::to_string)?;
        let entry = if reason.trim().is_empty() {
            line.trim().to_string()
        } else {
            format!("{} # {}", line.trim(), reason.trim())
        };
        Self::append_line(&path, &entry)
    }

    fn read_state_unlocked(&self) -> HashMap<String, AssignedAccount> {
        fs::read_to_string(self.state_path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn all_assigned(&self) -> HashMap<String, AssignedAccount> {
        let _guard = self.lock().ok();
        self.read_state_unlocked()
    }

    pub fn get_assignment(&self, instance: &str) -> Option<AssignedAccount> {
        let _guard = self.lock().ok();
        self.read_state_unlocked().remove(instance)
    }

    pub fn set_assignment(
        &self,
        instance: &str,
        account: Option<AssignedAccount>,
    ) -> Result<(), String> {
        let _guard = self.lock()?;
        let mut map = self.read_state_unlocked();
        match account {
            Some(acc) => {
                map.insert(instance.to_string(), acc);
            }
            None => {
                map.remove(instance);
            }
        }
        let body = serde_json::to_string_pretty(&map).map_err(|e| e.to_string())?;
        atomic_write(&self.state_path(), body.as_bytes(), 0o600).map_err(|e| e.to_string())
    }
}

pub fn sanitize_category(raw: &str) -> String {
    static CAT_RE: OnceLock<Regex> = OnceLock::new();
    let re = CAT_RE.get_or_init(|| Regex::new(r"[^A-Za-z0-9._-]+").expect("cat re"));
    let cleaned = re
        .replace_all(raw.trim(), "_")
        .trim_matches(|c| c == '.' || c == '_' || c == '-')
        .to_string();
    if cleaned.is_empty() {
        "switched".to_string()
    } else {
        cleaned
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn queue_dedup_fifo_push_front_and_switched_categories() {
        let dir = TempDir::new().expect("tempdir");
        let store = AccountStore::new(dir.path().to_path_buf()).expect("store");
        let c1 = "u1:p1:_|WARNING:-DO-NOT-SHARE-THIS.--COOKIE_ONE_0000000000000000000001";
        let c2 = "u2:p2:_|WARNING:-DO-NOT-SHARE-THIS.--COOKIE_TWO_0000000000000000000002";
        let added = store.add_cookies(&format!("{c1}\n{c1}\n{c2}\nbadline\n")).expect("add");
        assert_eq!(added, 2);
        assert_eq!(store.counts().queued, 2);

        let first = store.pop().expect("pop").expect("item");
        assert_eq!(first.username_hint.as_deref(), Some("u1"));
        assert!(store.push_front(&first.raw).expect("push_front"));
        let again = store.pop().expect("pop again").expect("item");
        assert_eq!(again.username_hint.as_deref(), Some("u1"));

        store.record_switched("Completed-MaxLevel", &again.raw, "done").expect("sw");
        assert_eq!(store.switched_counts().get("Completed-MaxLevel"), Some(&1));
    }
}
