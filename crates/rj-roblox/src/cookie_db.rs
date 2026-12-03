// path: crates/rj-roblox/src/cookie_db.rs
// context: Rust 2021 / rj-roblox / Chromium v14 SQLite cookie DB & appStorage sync / Rejoin RS v5.0

use rj_android::packages::app_storage_filename;
use rj_android::su::{run_su, sh_quote};
use rj_platform::flock::atomic_write;
use rj_platform::validate::validate_package_name;
use rusqlite::{params, Connection};
use std::fs;
use std::path::Path;
use std::time::Duration;

pub const COOKIES_SCHEMA_SQL: &str = "
PRAGMA journal_mode=WAL;
CREATE TABLE IF NOT EXISTS cookies (
    creation_utc INTEGER NOT NULL,
    host_key TEXT NOT NULL,
    name TEXT NOT NULL,
    value TEXT NOT NULL,
    path TEXT NOT NULL,
    expires_utc INTEGER NOT NULL,
    is_secure INTEGER NOT NULL,
    is_httponly INTEGER NOT NULL,
    last_access_utc INTEGER NOT NULL,
    has_expires INTEGER NOT NULL DEFAULT 1,
    is_persistent INTEGER NOT NULL DEFAULT 1,
    priority INTEGER NOT NULL DEFAULT 1,
    encrypted_value BLOB DEFAULT '',
    samesite INTEGER NOT NULL DEFAULT -1,
    source_scheme INTEGER NOT NULL DEFAULT 0,
    source_port INTEGER NOT NULL DEFAULT -1,
    is_same_party INTEGER NOT NULL DEFAULT 0,
    UNIQUE (host_key, name, path)
);
INSERT OR IGNORE INTO cookies VALUES (
    0, '.roblox.com', '.ROBLOSECURITY', 'cookie', '/', 0, 1, 1, 0,
    1, 1, 1, X'', -1, 2, 443, 0
);
CREATE TABLE IF NOT EXISTS meta (
    key LONGVARCHAR NOT NULL UNIQUE PRIMARY KEY,
    value LONGVARCHAR
);
INSERT OR IGNORE INTO meta VALUES ('last_compatible_version', '14');
INSERT OR IGNORE INTO meta VALUES ('version', '14');
";

const COOKIE_DB_REL_CANDIDATES: &[&str] = &[
    "app_webview/Default/Cookies",
    "app_webview/Cookies",
    "databases/Cookies",
];

pub fn unix_to_webkit_micros(unix_secs: i64) -> i64 {
    (unix_secs + 11_644_473_600) * 1_000_000
}

pub fn read_roblosecurity_cookie(db_path: &Path) -> Result<Option<String>, String> {
    let conn = Connection::open(db_path).map_err(|e| format!("open_cookie_db: {e}"))?;
    let mut stmt = conn
        .prepare(
            "SELECT value FROM cookies
             WHERE (host_key = '.roblox.com' OR host_key = 'www.roblox.com')
               AND name = '.ROBLOSECURITY'
             ORDER BY last_access_utc DESC LIMIT 1",
        )
        .map_err(|e| format!("prepare_cookie_query: {e}"))?;
    let mut rows = stmt
        .query([])
        .map_err(|e| format!("exec_cookie_query: {e}"))?;
    if let Some(row) = rows.next().map_err(|e| format!("row_cookie_query: {e}"))? {
        let val: String = row.get(0).map_err(|e| format!("read_cookie_col: {e}"))?;
        if !val.trim().is_empty() && val != "cookie" {
            return Ok(Some(val));
        }
    }
    Ok(None)
}

pub fn inject_cookie_database_atomically(
    db_path: &Path,
    cookie_value: &str,
    now_webkit_us: i64,
    expires_webkit_us: i64,
) -> Result<(), String> {
    if let Some(parent) = db_path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let conn = Connection::open(db_path).map_err(|e| format!("open_cookie_db: {e}"))?;
    conn.execute_batch(COOKIES_SCHEMA_SQL)
        .map_err(|e| format!("schema_cookie_db: {e}"))?;

    let changed = conn
        .execute(
            "UPDATE cookies
             SET creation_utc = ?1, value = ?2, last_access_utc = ?3, expires_utc = ?4, encrypted_value = X''
             WHERE host_key = '.roblox.com' AND name = '.ROBLOSECURITY'",
            params![now_webkit_us, cookie_value, now_webkit_us, expires_webkit_us],
        )
        .map_err(|e| format!("update_cookie_db: {e}"))?;

    if changed == 0 {
        conn.execute(
            "INSERT OR REPLACE INTO cookies
             (creation_utc, host_key, name, value, path, expires_utc, is_secure, is_httponly,
              last_access_utc, has_expires, is_persistent, priority, encrypted_value, samesite,
              source_scheme, source_port, is_same_party)
             VALUES (?1, '.roblox.com', '.ROBLOSECURITY', ?2, '/', ?3, 1, 1, ?1, 1, 1, 1, X'', -1, 2, 443, 0)",
            params![now_webkit_us, cookie_value, expires_webkit_us],
        )
        .map_err(|e| format!("insert_cookie_db: {e}"))?;
    }

    conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE); PRAGMA journal_mode=DELETE;")
        .map_err(|e| format!("checkpoint_cookie_db: {e}"))?;
    Ok(())
}

/// Patches Roblox `appStorage.json` or VNG `robloxapp.vnggames.com_appStorage.json` identity fields.
pub fn patch_app_storage_json(raw: &str, user_id: Option<u64>, username: Option<&str>) -> String {
    let mut obj: serde_json::Map<String, serde_json::Value> = serde_json::from_str(raw)
        .ok()
        .and_then(|v: serde_json::Value| v.as_object().cloned())
        .unwrap_or_default();
    if let Some(uid) = user_id {
        obj.insert("UserId".to_string(), serde_json::Value::String(uid.to_string()));
    }
    if let Some(name) = username.filter(|s| !s.is_empty()) {
        obj.insert(
            "Username".to_string(),
            serde_json::Value::String(name.to_string()),
        );
        obj.insert(
            "DisplayName".to_string(),
            serde_json::Value::String(name.to_string()),
        );
    }
    serde_json::Value::Object(obj).to_string()
}

pub async fn read_package_cookie(pkg: &str, tmp_dir: &Path) -> Result<Option<String>, String> {
    let pkg = validate_package_name(pkg).map_err(str::to_string)?;
    fs::create_dir_all(tmp_dir).map_err(|e| e.to_string())?;
    let local = tmp_dir.join(format!("{pkg}_read_cookies.db"));
    let _ = fs::remove_file(&local);

    for rel in COOKIE_DB_REL_CANDIDATES {
        let remote = format!("/data/data/{pkg}/{rel}");
        let cmd = format!(
            "test -f {r} && cp {r} {l} && chmod 666 {l}",
            r = sh_quote(&remote),
            l = sh_quote(&local.to_string_lossy())
        );
        if matches!(run_su(&cmd, Duration::from_secs(8)).await, Ok((0, _, _))) && local.exists() {
            let res = read_roblosecurity_cookie(&local);
            let _ = fs::remove_file(&local);
            if let Ok(Some(cookie)) = res {
                return Ok(Some(cookie));
            }
        }
    }
    let _ = fs::remove_file(&local);
    Ok(None)
}

pub async fn write_package_cookie(
    pkg: &str,
    cookie: &str,
    user_id: Option<u64>,
    username: Option<&str>,
    tmp_dir: &Path,
) -> Result<(), String> {
    let pkg = validate_package_name(pkg).map_err(str::to_string)?;
    fs::create_dir_all(tmp_dir).map_err(|e| e.to_string())?;
    let local = tmp_dir.join(format!("{pkg}_write_cookies.db"));
    let _ = fs::remove_file(&local);

    let target_remote = format!("/data/data/{pkg}/app_webview/Default/Cookies");
    let pull_cmd = format!(
        "test -f {r} && cp {r} {l} && chmod 666 {l}",
        r = sh_quote(&target_remote),
        l = sh_quote(&local.to_string_lossy())
    );
    let _ = run_su(&pull_cmd, Duration::from_secs(8)).await;

    let now_s = chrono::Utc::now().timestamp();
    let now_us = unix_to_webkit_micros(now_s);
    let exp_us = unix_to_webkit_micros(now_s + 365 * 24 * 3600);
    inject_cookie_database_atomically(&local, cookie, now_us, exp_us)?;

    let push_cmd = format!(
        "U=$(stat -c %u:%g /data/data/{pkg}) && \
         mkdir -p /data/data/{pkg}/app_webview/Default && \
         rm -f {r}-wal {r}-shm {r}-journal && \
         cp {l} {r} && chown $U {r} && chmod 660 {r} && restorecon {r} 2>/dev/null; true",
        r = sh_quote(&target_remote),
        l = sh_quote(&local.to_string_lossy())
    );
    let (rc, _, stderr) = run_su(&push_cmd, Duration::from_secs(10)).await?;
    let _ = fs::remove_file(&local);
    if rc != 0 {
        return Err(format!("push_cookie_db_failed: {}", stderr.trim()));
    }

    if user_id.is_some() || username.is_some() {
        let storage_name = app_storage_filename(pkg);
        let remote_storage = format!("/data/data/{pkg}/files/appData/LocalStorage/{storage_name}");
        let local_storage = tmp_dir.join(format!("{pkg}_appStorage.json"));
        let pull_s = format!(
            "test -f {r} && cp {r} {l} && chmod 666 {l}",
            r = sh_quote(&remote_storage),
            l = sh_quote(&local_storage.to_string_lossy())
        );
        let _ = run_su(&pull_s, Duration::from_secs(6)).await;
        let existing = fs::read_to_string(&local_storage).unwrap_or_else(|_| "{}".to_string());
        let patched = patch_app_storage_json(&existing, user_id, username);
        atomic_write(&local_storage, patched.as_bytes(), 0o666).map_err(|e| e.to_string())?;
        let push_s = format!(
            "U=$(stat -c %u:%g /data/data/{pkg}) && \
             mkdir -p /data/data/{pkg}/files/appData/LocalStorage && \
             cp {l} {r} && chown $U {r} && chmod 660 {r} && restorecon {r} 2>/dev/null; true",
            r = sh_quote(&remote_storage),
            l = sh_quote(&local_storage.to_string_lossy())
        );
        let _ = run_su(&push_s, Duration::from_secs(8)).await;
        let _ = fs::remove_file(&local_storage);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn chromium_v14_cookie_db_roundtrip() {
        let dir = TempDir::new().expect("tempdir");
        let db = dir.path().join("Cookies");
        let now = unix_to_webkit_micros(1_735_000_000);
        let exp = unix_to_webkit_micros(1_766_536_000);
        inject_cookie_database_atomically(&db, "_|WARNING:SAMPLE_TOKEN_A", now, exp)
            .expect("inject 1");
        assert_eq!(
            read_roblosecurity_cookie(&db).expect("read 1").as_deref(),
            Some("_|WARNING:SAMPLE_TOKEN_A")
        );

        inject_cookie_database_atomically(&db, "_|WARNING:SAMPLE_TOKEN_B", now + 10, exp + 10)
            .expect("inject 2");
        assert_eq!(
            read_roblosecurity_cookie(&db).expect("read 2").as_deref(),
            Some("_|WARNING:SAMPLE_TOKEN_B")
        );
    }

    #[test]
    fn patches_app_storage_preserving_other_keys() {
        let patched = patch_app_storage_json(r#"{"AppInstallationId":"xyz"}"#, Some(42), Some("alice"));
        let v: serde_json::Value = serde_json::from_str(&patched).expect("json");
        assert_eq!(v["AppInstallationId"], "xyz");
        assert_eq!(v["UserId"], "42");
        assert_eq!(v["Username"], "alice");
    }
}
