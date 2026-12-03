// path: crates/rj-android/src/log_watch.rs
// context: Rust 2021 / rj-android / native Roblox log parser, batched watcher & ANR detector / Rejoin RS v5.0

use crate::su::{run_su, sh_quote};
use regex::Regex;
use rj_platform::validate::validate_package_name;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogState {
    #[default]
    Unknown,
    Joining,
    InGame,
    Disconnected,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ParsedRobloxLog {
    pub state: LogState,
    pub error_code: Option<u16>,
    pub error_kind: Option<String>,
    pub place_id: Option<u64>,
    pub job_id: Option<String>,
    pub message: String,
    pub log_path: Option<String>,
    pub mtime: Option<i64>,
}

const VALID_DISCONNECT_CODES: &[u16] = &[
    260, 261, 262, 264, 266, 267, 268, 271, 272, 273, 274, 275, 277, 278, 279, 280, 285, 286, 291,
    517, 523, 524, 525, 528, 529, 533, 600, 769, 772, 773,
];

const IGNORED_FLOG_MARKERS: &[&str] = &[
    "[flog::jniappbridge]",
    "[flog::ixpcontroller]",
    "[flog::humanoidfloorprocess]",
    "[flog::voicechatlogs]",
    "[flog::assetsuploadapiflow]",
    "[flog::graphics]",
    "[flog::audio]",
    "[flog::surfacecontroller]",
    "[flog::preloadedcacheverifier]",
    "[flog::datamodelpatchconfigurer]",
    "[flog::avatarautosetup]",
    "[flog::avatarcreation]",
    "[flog::photo2avatar]",
    "[flog::luaappexperiencecontroller]",
    "videostream:",
    "mediacodec error",
];

const JOIN_PATTERNS: &[&str] = &[
    "joining game",
    "joining server",
    "gamejoinloadtime",
    "client:connect(",
    "connecting to ",
    "udpconnect",
    "doteleport",
    "initiateteleporttoinstance",
    "makejoinscriptrequestforteleport",
    "nativeappbridgev2startgame",
];

const IN_GAME_PATTERNS: &[&str] = &[
    "connection accepted from",
    "replicator created",
    "server joined",
    "received join data",
    "networkclient:connectionaccepted",
    "nativeappbridgev2sendappeventongameloaded",
];

const STRICT_DISCONNECT_PATTERNS: &[&str] = &[
    "disconnected from game",
    "disconnect from server",
    "lost connection",
    "connection lost",
    "failed to connect to the game",
    "connection attempt failed",
    "same account launched",
    "kicked from this",
    "you were kicked",
    "unexpected client behavior",
    "not authorized to join",
    "http 529",
    "error 529",
];

const ERR_SOURCE_MARKERS: &[&str] = &["[flog::network]", "[flog::output]", "errorprompt", "guiservice"];

pub fn error_kind_for_code(code: u16) -> &'static str {
    match code {
        264 => "same_account_launched",
        267 => "kicked_by_script",
        268 => "unexpected_client",
        273 => "account_moderated_or_reauth",
        277 => "lost_connection",
        279 => "connect_failed",
        524 => "vip_unauthorized",
        529 => "roblox_service_down",
        _ => "disconnected",
    }
}

fn clean_log_msg(line: &str) -> String {
    static PREFIX_RE: OnceLock<Regex> = OnceLock::new();
    let re = PREFIX_RE.get_or_init(|| {
        Regex::new(r"(?i)^\d{4}-\d{2}-\d{2}T[0-9:.]+Z,[0-9.]+,[0-9a-f]+,\d+,\w+\s+")
            .expect("prefix regex")
    });
    let cleaned = re.replace(line, "");
    let trimmed = cleaned.trim();
    let target = if trimmed.is_empty() { line } else { trimmed };
    let chars: Vec<char> = target.chars().collect();
    if chars.len() > 180 {
        chars[chars.len() - 180..].iter().collect()
    } else {
        target.to_string()
    }
}

fn err_code_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)\b(?:error\s*code|disconnect(?:ed)?\s*(?:from\s+server\s*,?\s*)?(?:with\s*)?(?:reason|code))\s*[:=()]?\s*(\d{3})\b",
        )
        .expect("err code regex")
    })
}

fn id17_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)(?:^|[\s(\[,])id\s*=\s*17\b").expect("id17 regex"))
}

fn infer_error_code(line: &str, low: &str) -> Option<u16> {
    if let Some(cap) = err_code_re().captures(line) {
        if let Some(code) = cap.get(1).and_then(|m| m.as_str().parse::<u16>().ok()) {
            if VALID_DISCONNECT_CODES.contains(&code) {
                return Some(code);
            }
        }
    }
    if low.contains("same account launched") {
        return Some(264);
    }
    if low.contains("unexpected client behavior") {
        return Some(268);
    }
    if low.contains("kicked from this") || low.contains("was kicked") || low.contains("you were kicked")
    {
        return Some(267);
    }
    if low.contains("lost connection") || low.contains("connection lost") {
        return Some(277);
    }
    if low.contains("failed to connect to the game")
        || low.contains("connection attempt failed")
        || (id17_re().is_match(line)
            && (low.contains("failed to connect") || low.contains("[flog::network]")))
    {
        return Some(279);
    }
    if low.contains("not authorized to join") {
        return Some(524);
    }
    if low.contains("529")
        && (low.contains("service") || low.contains("http") || low.contains("error"))
    {
        return Some(529);
    }
    if low.contains("account")
        && (low.contains("moderated") || low.contains("reauth") || low.contains("another session"))
    {
        return Some(273);
    }
    static FALLBACK_RE: OnceLock<Regex> = OnceLock::new();
    let re = FALLBACK_RE
        .get_or_init(|| Regex::new(r"\b(26[478]|27[379]|52[49])\b").expect("fallback code regex"));
    if let Some(cap) = re.captures(line) {
        if ["error", "disconnect", "kick", "network", "connection"]
            .iter()
            .any(|k| low.contains(k))
        {
            return cap.get(1).and_then(|m| m.as_str().parse::<u16>().ok());
        }
    }
    None
}

/// Chronologically parses a native Roblox Android client log tail into latest connection state.
pub fn parse_roblox_log_tail(text: &str) -> ParsedRobloxLog {
    static PLACE_RE: OnceLock<Regex> = OnceLock::new();
    static JOB_KEY_RE: OnceLock<Regex> = OnceLock::new();
    static UUID_RE: OnceLock<Regex> = OnceLock::new();

    let place_re = PLACE_RE.get_or_init(|| {
        Regex::new(r"(?i)(?:place(?:id)?[=: ]+|(?:place|joining\s+game)\s+)(\d{5,15})")
            .expect("re")
    });
    let job_key_re = JOB_KEY_RE.get_or_init(|| {
        Regex::new(r"(?i)(?:jobid|gameinstanceid|serverid)[=: ]+([0-9a-f-]{36})").expect("re")
    });
    let uuid_re = UUID_RE.get_or_init(|| {
        Regex::new(r"(?i)\b([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})\b")
            .expect("re")
    });

    let mut parsed = ParsedRobloxLog::default();
    if text.is_empty() {
        return parsed;
    }

    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let low = line.to_ascii_lowercase();

        if let Some(cap) = place_re.captures(line) {
            if let Some(pid) = cap.get(1).and_then(|m| m.as_str().parse::<u64>().ok()) {
                if pid > 0 {
                    parsed.place_id = Some(pid);
                }
            }
        }
        if let Some(cap) = job_key_re.captures(line) {
            if let Some(m) = cap.get(1) {
                parsed.job_id = Some(m.as_str().to_string());
            }
        } else if low.contains("joining")
            || low.contains("connection accepted")
            || low.contains("job")
        {
            if let Some(cap) = uuid_re.captures(line) {
                if let Some(m) = cap.get(1) {
                    parsed.job_id = Some(m.as_str().to_string());
                }
            }
        }

        if IN_GAME_PATTERNS.iter().any(|p| low.contains(p)) {
            parsed.state = LogState::InGame;
            parsed.error_code = None;
            parsed.error_kind = None;
            parsed.message = clean_log_msg(line);
            continue;
        }
        if JOIN_PATTERNS.iter().any(|p| low.contains(p)) {
            parsed.state = LogState::Joining;
            parsed.error_code = None;
            parsed.error_kind = None;
            parsed.message = clean_log_msg(line);
            continue;
        }
        if IGNORED_FLOG_MARKERS.iter().any(|m| low.contains(m)) {
            continue;
        }

        let has_strict = STRICT_DISCONNECT_PATTERNS.iter().any(|p| low.contains(p));
        let has_err_src =
            ERR_SOURCE_MARKERS.iter().any(|m| low.contains(m)) && err_code_re().is_match(line);
        let has_id17 = id17_re().is_match(line)
            && (low.contains("failed to connect")
                || low.contains("connection attempt failed")
                || low.contains("[flog::network]"));

        if has_strict || has_err_src || has_id17 {
            if let Some(code) = infer_error_code(line, &low) {
                parsed.state = LogState::Disconnected;
                parsed.error_code = Some(code);
                parsed.error_kind = Some(error_kind_for_code(code).to_string());
                parsed.message = clean_log_msg(line);
            }
        }
    }

    parsed
}

#[derive(Debug, Clone)]
struct CachedLogEntry {
    path: String,
    mtime: i64,
    size: u64,
    parsed: ParsedRobloxLog,
}

pub struct BatchLogWatcher {
    tail_bytes: usize,
    cache: Mutex<HashMap<String, CachedLogEntry>>,
}

impl BatchLogWatcher {
    pub fn new(tail_bytes: usize) -> Self {
        Self {
            tail_bytes: tail_bytes.max(4096),
            cache: Mutex::new(HashMap::new()),
        }
    }

    pub fn reset_package(&self, pkg: &str) {
        if let Ok(mut guard) = self.cache.lock() {
            guard.remove(pkg);
        }
    }

    /// Polls newest log tails across all packages in one batched root command.
    pub async fn poll_packages(
        &self,
        packages: &[String],
        min_mtime: i64,
    ) -> HashMap<String, ParsedRobloxLog> {
        let mut unique = Vec::new();
        for p in packages {
            if validate_package_name(p).is_ok() && !unique.contains(p) {
                unique.push(p.clone());
            }
        }
        if unique.is_empty() {
            return HashMap::new();
        }

        let mut cmds = Vec::with_capacity(unique.len());
        for pkg in &unique {
            let log_dir = sh_quote(&format!("/data/data/{pkg}/files/appData/logs"));
            cmds.push(format!(
                "D={log_dir}; \
                 F=$(ls -1t \"$D\"/log_*.txt \"$D\"/*.log 2>/dev/null | head -n 1); \
                 if [ -n \"$F\" ] && [ -f \"$F\" ]; then \
                   MT=$(stat -c %Y \"$F\" 2>/dev/null || echo 0); \
                   SZ=$(stat -c %s \"$F\" 2>/dev/null || echo 0); \
                   if [ \"$MT\" -ge \"{min_mtime}\" ] 2>/dev/null; then \
                     echo \"<<<RJ_LOG_HDR|{pkg}|$F|$MT|$SZ>>>\"; \
                     tail -c {} \"$F\" 2>/dev/null; \
                     echo \"\"; echo \"<<<RJ_LOG_END|{pkg}>>>\"; \
                   fi; \
                 fi",
                self.tail_bytes
            ));
        }

        let Ok((0, out, _)) = run_su(&cmds.join("; "), Duration::from_secs(15)).await else {
            return HashMap::new();
        };

        let mut results = HashMap::new();
        let mut cur_pkg: Option<String> = None;
        let mut cur_meta: Option<(String, i64, u64)> = None;
        let mut buf: Vec<&str> = Vec::new();

        for line in out.lines() {
            if let Some(rest) = line
                .strip_prefix("<<<RJ_LOG_HDR|")
                .and_then(|s| s.strip_suffix(">>>"))
            {
                let parts: Vec<&str> = rest.splitn(4, '|').collect();
                if parts.len() == 4 {
                    cur_pkg = Some(parts[0].to_string());
                    let mtime = parts[2].parse::<i64>().unwrap_or(0);
                    let size = parts[3].parse::<u64>().unwrap_or(0);
                    cur_meta = Some((parts[1].to_string(), mtime, size));
                    buf.clear();
                }
                continue;
            }
            if let Some(ref pkg) = cur_pkg {
                if line == format!("<<<RJ_LOG_END|{pkg}>>>") {
                    if let Some((fpath, mtime, size)) = cur_meta.take() {
                        let mut parsed = {
                            let mut guard = self.cache.lock().expect("log cache mutex");
                            if let Some(prev) = guard.get(pkg) {
                                if prev.path == fpath && prev.mtime == mtime && prev.size == size {
                                    prev.parsed.clone()
                                } else {
                                    let fresh = parse_roblox_log_tail(&buf.join("\n"));
                                    guard.insert(
                                        pkg.clone(),
                                        CachedLogEntry {
                                            path: fpath.clone(),
                                            mtime,
                                            size,
                                            parsed: fresh.clone(),
                                        },
                                    );
                                    fresh
                                }
                            } else {
                                let fresh = parse_roblox_log_tail(&buf.join("\n"));
                                guard.insert(
                                    pkg.clone(),
                                    CachedLogEntry {
                                        path: fpath.clone(),
                                        mtime,
                                        size,
                                        parsed: fresh.clone(),
                                    },
                                );
                                fresh
                            }
                        };
                        parsed.log_path = Some(fpath);
                        parsed.mtime = Some(mtime);
                        results.insert(pkg.clone(), parsed);
                    }
                    cur_pkg = None;
                    buf.clear();
                    continue;
                }
                buf.push(line);
            }
        }
        results
    }
}

pub fn parse_anr_windows(dumpsys_text: &str, packages: &[String]) -> HashSet<String> {
    let mut crashing = HashSet::new();
    if dumpsys_text.is_empty() || packages.is_empty() {
        return crashing;
    }
    const CRASH_MARKERS: &[&str] = &[
        "application not responding",
        "apperrordialog",
        "anr ",
        "not responding:",
        "application error:",
    ];
    for line in dumpsys_text.lines() {
        let low = line.to_ascii_lowercase();
        if !CRASH_MARKERS.iter().any(|m| low.contains(m)) {
            continue;
        }
        for pkg in packages {
            if contains_package_token(line, pkg) {
                crashing.insert(pkg.clone());
            }
        }
    }
    crashing
}

fn contains_package_token(line: &str, pkg: &str) -> bool {
    if pkg.is_empty() {
        return false;
    }
    for (idx, _) in line.match_indices(pkg) {
        let before_ok = idx == 0
            || !line[..idx]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.');
        let after_idx = idx + pkg.len();
        let after_ok = after_idx == line.len()
            || !line[after_idx..]
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.');
        if before_ok && after_ok {
            return true;
        }
    }
    false
}

pub async fn detect_anr_or_crash_packages(
    packages: &[String],
    dismiss_dialogs: bool,
) -> HashSet<String> {
    let valid: Vec<String> = packages
        .iter()
        .filter(|p| validate_package_name(p).is_ok())
        .cloned()
        .collect();
    if valid.is_empty() {
        return HashSet::new();
    }
    let mut crashing = HashSet::new();
    if let Ok((0, out, _)) = run_su("dumpsys window windows", Duration::from_secs(8)).await {
        crashing.extend(parse_anr_windows(&out, &valid));
    }
    if crashing.is_empty() {
        if let Ok((0, out, _)) = run_su("dumpsys activity processes", Duration::from_secs(8)).await {
            crashing.extend(parse_anr_windows(&out, &valid));
        }
    }
    if !crashing.is_empty() && dismiss_dialogs {
        let _ = run_su(
            "am broadcast -a android.intent.action.CLOSE_SYSTEM_DIALOGS",
            Duration::from_secs(5),
        )
        .await;
    }
    crashing
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_disconnect_codes_and_supersedes_on_rejoin() {
        let log_268 = "2026-12-01T10:00:00Z,1.0,abc,1,Info [FLog::Network] Disconnected from server with error code 268 unexpected client behavior";
        let p = parse_roblox_log_tail(log_268);
        assert_eq!(p.state, LogState::Disconnected);
        assert_eq!(p.error_code, Some(268));
        assert_eq!(p.error_kind.as_deref(), Some("unexpected_client"));

        let log_recovered = "\
2026-12-01T10:00:00Z,1.0,abc,1,Info [FLog::Network] Same account launched from different device (Error Code: 264)
2026-12-01T10:01:00Z,2.0,abc,1,Info Joining game 2753915549 jobId=11111111-2222-3333-4444-555555555555
2026-12-01T10:01:10Z,3.0,abc,1,Info Connection accepted from 128.116.0.1";
        let r = parse_roblox_log_tail(log_recovered);
        assert_eq!(r.state, LogState::InGame);
        assert_eq!(r.error_code, None);
        assert_eq!(r.place_id, Some(2753915549));
        assert_eq!(
            r.job_id.as_deref(),
            Some("11111111-2222-3333-4444-555555555555")
        );

        let log_id17 = "2026-12-01T10:05:00Z,4.0,abc,1,Error [FLog::Network] Failed to connect id=17";
        let c = parse_roblox_log_tail(log_id17);
        assert_eq!(c.state, LogState::Disconnected);
        assert_eq!(c.error_code, Some(279));
    }

    #[test]
    fn parses_anr_windows_exact_token() {
        let dumpsys = "Window #3: Application Not Responding: com.roblox.client\n\
                       Window #4: AppErrorDialog com.delta.clone1";
        let pkgs = vec![
            "com.roblox.client".to_string(),
            "com.roblox.client2".to_string(),
            "com.delta.clone1".to_string(),
        ];
        let found = parse_anr_windows(dumpsys, &pkgs);
        assert!(found.contains("com.roblox.client"));
        assert!(found.contains("com.delta.clone1"));
        assert!(!found.contains("com.roblox.client2"));
    }
}
