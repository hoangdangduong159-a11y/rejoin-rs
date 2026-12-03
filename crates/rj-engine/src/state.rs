// path: crates/rj-engine/src/state.rs
// context: Rust 2021 / rj-engine / runtime instance state, snapshot & masked ring logger / Rejoin RS v5.0

use rj_platform::flock::mask_secrets;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::RwLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum InstanceStatus {
    #[default]
    Idle,
    Launching,
    Running,
    Rejoining,
    Rotating,
    WaitingCookie,
    PausedChallenge,
    Stopped,
    Error,
    Retired,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct InstanceSnapshot {
    pub name: String,
    pub package: String,
    pub profile_name: String,
    pub username: String,
    pub user_id: Option<u64>,
    pub status: InstanceStatus,
    pub check_method: String,
    pub hb_age: Option<u64>,
    pub ram_mb: Option<u64>,
    pub fps: Option<u64>,
    pub ping: Option<u64>,
    pub job_id: Option<String>,
    pub rejoin_count: u64,
    pub rotate_count: u64,
    pub last_event: String,
    pub last_error_code: Option<u16>,
    pub updated_at: i64,
}

#[derive(Debug, Clone)]
pub struct LogBuffer {
    cap: usize,
    log_file: PathBuf,
    entries: VecDeque<String>,
}

impl LogBuffer {
    pub fn new(log_file: PathBuf, cap: usize) -> Self {
        Self {
            cap: cap.max(50),
            log_file,
            entries: VecDeque::with_capacity(cap.max(50)),
        }
    }

    pub fn push(&mut self, tag: &str, msg: &str) {
        let now = chrono::Local::now();
        let line = format!("{} [{}] {}", now.format("%H:%M:%S"), tag, mask_secrets(msg));
        if self.entries.len() >= self.cap {
            self.entries.pop_front();
        }
        self.entries.push_back(line.clone());

        if let Some(parent) = self.log_file.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(mut f) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.log_file)
        {
            let _ = writeln!(f, "{} {}", now.format("%Y-%m-%d"), line);
        }
    }

    pub fn recent(&self, limit: usize) -> Vec<String> {
        let len = self.entries.len();
        let skip = len.saturating_sub(limit);
        self.entries.iter().skip(skip).cloned().collect()
    }
}

#[derive(Debug)]
pub struct EngineRuntime {
    pub instances: HashMap<String, InstanceSnapshot>,
    pub logs: LogBuffer,
    pub started_unix: i64,
    pub pending_rejoin: HashMap<String, String>,
    pub pending_rotate: HashMap<String, String>,
}

pub type SharedEngineRuntime = Arc<RwLock<EngineRuntime>>;

pub fn new_shared_runtime(log_file: PathBuf) -> SharedEngineRuntime {
    Arc::new(RwLock::new(EngineRuntime {
        instances: HashMap::new(),
        logs: LogBuffer::new(log_file, 300),
        started_unix: chrono::Utc::now().timestamp(),
        pending_rejoin: HashMap::new(),
        pending_rotate: HashMap::new(),
    }))
}
