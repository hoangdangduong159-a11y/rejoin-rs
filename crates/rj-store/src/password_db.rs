// path: crates/rj-store/src/password_db.rs
// context: Rust 2021 / rj-store / SQLite credentials, leases & spool persistence / Rejoin RS v5.0

use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

const CREDENTIALS_SCHEMA_SQL: &str = "
PRAGMA journal_mode=WAL;
CREATE TABLE IF NOT EXISTS credentials (
    username_key TEXT PRIMARY KEY,
    username TEXT NOT NULL,
    password TEXT NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS leases (
    lease_id TEXT PRIMARY KEY,
    package_name TEXT NOT NULL,
    cookie_sha256 TEXT NOT NULL,
    owner_pid INTEGER NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS pending_spool (
    request_id TEXT PRIMARY KEY,
    action TEXT NOT NULL,
    payload_json TEXT NOT NULL,
    updated_at INTEGER NOT NULL
);
";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PoolLease {
    pub lease_id: String,
    pub package_name: String,
    pub cookie_sha256: String,
    pub owner_pid: u32,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingSpoolEntry {
    pub request_id: String,
    pub action: String,
    pub payload: serde_json::Value,
    pub updated_at: i64,
}

pub struct CredentialsDb {
    conn: Connection,
}

impl CredentialsDb {
    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let conn = Connection::open(path).map_err(|e| format!("open_creds_db: {e}"))?;
        conn.execute_batch(CREDENTIALS_SCHEMA_SQL)
            .map_err(|e| format!("init_creds_db: {e}"))?;
        Ok(Self { conn })
    }

    pub fn save_password(&self, username: &str, password: &str) -> Result<(), String> {
        let key = username.trim().to_ascii_lowercase();
        if key.is_empty() || password.is_empty() {
            return Ok(());
        }
        let now = chrono::Utc::now().timestamp();
        self.conn
            .execute(
                "INSERT INTO credentials (username_key, username, password, updated_at)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(username_key) DO UPDATE SET
                   username = excluded.username,
                   password = excluded.password,
                   updated_at = excluded.updated_at",
                params![key, username.trim(), password, now],
            )
            .map_err(|e| format!("save_password: {e}"))?;
        Ok(())
    }

    pub fn get_password(&self, username: &str) -> Result<Option<String>, String> {
        let key = username.trim().to_ascii_lowercase();
        let mut stmt = self
            .conn
            .prepare("SELECT password FROM credentials WHERE username_key = ?1")
            .map_err(|e| e.to_string())?;
        let mut rows = stmt.query(params![key]).map_err(|e| e.to_string())?;
        if let Some(row) = rows.next().map_err(|e| e.to_string())? {
            return row.get(0).map(Some).map_err(|e| e.to_string());
        }
        Ok(None)
    }

    pub fn upsert_lease(&self, lease: &PoolLease) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT INTO leases (lease_id, package_name, cookie_sha256, owner_pid, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(lease_id) DO UPDATE SET
                   package_name = excluded.package_name,
                   cookie_sha256 = excluded.cookie_sha256,
                   owner_pid = excluded.owner_pid,
                   created_at = excluded.created_at",
                params![
                    lease.lease_id,
                    lease.package_name,
                    lease.cookie_sha256,
                    lease.owner_pid as i64,
                    lease.created_at
                ],
            )
            .map_err(|e| format!("upsert_lease: {e}"))?;
        Ok(())
    }

    pub fn release_lease(&self, lease_id: &str) -> Result<(), String> {
        self.conn
            .execute("DELETE FROM leases WHERE lease_id = ?1", params![lease_id])
            .map_err(|e| format!("release_lease: {e}"))?;
        Ok(())
    }

    pub fn enqueue_spool(&self, entry: &PendingSpoolEntry) -> Result<(), String> {
        let payload_json = serde_json::to_string(&entry.payload).map_err(|e| e.to_string())?;
        self.conn
            .execute(
                "INSERT OR REPLACE INTO pending_spool (request_id, action, payload_json, updated_at)
                 VALUES (?1, ?2, ?3, ?4)",
                params![entry.request_id, entry.action, payload_json, entry.updated_at],
            )
            .map_err(|e| format!("enqueue_spool: {e}"))?;
        Ok(())
    }

    pub fn list_spool(&self) -> Result<Vec<PendingSpoolEntry>, String> {
        let mut stmt = self
            .conn
            .prepare("SELECT request_id, action, payload_json, updated_at FROM pending_spool ORDER BY updated_at ASC")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                let raw: String = r.get(2)?;
                let payload = serde_json::from_str(&raw).unwrap_or(serde_json::Value::Null);
                Ok(PendingSpoolEntry {
                    request_id: r.get(0)?,
                    action: r.get(1)?,
                    payload,
                    updated_at: r.get(3)?,
                })
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for item in rows {
            out.push(item.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn credentials_leases_and_spool_crud() {
        let dir = TempDir::new().expect("tempdir");
        let db = CredentialsDb::open(&dir.path().join("credentials.db")).expect("open");
        db.save_password("Alice", "secret1").expect("save");
        assert_eq!(db.get_password("alice").expect("get").as_deref(), Some("secret1"));

        let lease = PoolLease {
            lease_id: "l1".to_string(),
            package_name: "com.roblox.client".to_string(),
            cookie_sha256: "abc".to_string(),
            owner_pid: 99,
            created_at: 1000,
        };
        db.upsert_lease(&lease).expect("upsert");
        db.release_lease("l1").expect("release");

        db.enqueue_spool(&PendingSpoolEntry {
            request_id: "req1".to_string(),
            action: "rotate".to_string(),
            payload: serde_json::json!({"pkg":"com.roblox.client"}),
            updated_at: 2000,
        })
        .expect("spool");
        assert_eq!(db.list_spool().expect("list").len(), 1);
    }
}
