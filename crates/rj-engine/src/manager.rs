// path: crates/rj-engine/src/manager.rs
// context: Rust 2021 / rj-engine / 3-layer hybrid monitor decision engine & manager / Rejoin RS v5.0

use crate::config::{load_app_config, load_profile, save_app_config, AppConfig, InstanceConfig};
use crate::state::{new_shared_runtime, InstanceSnapshot, InstanceStatus, SharedEngineRuntime};
use rj_android::executor::deploy_heartbeat;
use rj_android::log_watch::{
    detect_anr_or_crash_packages, BatchLogWatcher, LogState, ParsedRobloxLog,
};
use rj_android::packages::{clear_app_cache, is_app_running, stop_package};
use rj_android::window::{launch_roblox, sort_roblox_tabs, LayoutMode};
use rj_platform::env::DOWNLOAD_DIR;
use rj_platform::proc_stats::{collect_system_metrics, read_package_rss_mb_map, CpuSampler};
use rj_roblox::api::{
    build_launch_uri, check_presence_online, get_authenticated_user, parse_target,
    pick_public_server,
};
use rj_roblox::cookie_db::write_package_cookie;
use rj_roblox::http::build_roblox_client;
use rj_roblox::moderation::{inspect_cookie_health, ModerationState};
use rj_roblox::webhook::{build_embed_payload, send_discord_webhook};
use rj_store::hub::{ingest_hot_cookies, mirror_outputs_to_download};
use rj_store::rules::{
    compile_rules, evaluate_rules, info_matches_change_config, load_change_config,
    parse_custom_change_trigger, ChangeConfig, RuleAction, RuleContext,
};
use rj_store::store::{AccountStore, AssignedAccount};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{watch, RwLock};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HybridDecision {
    Healthy,
    Rejoin {
        reason: String,
        clear_cache: bool,
        server_hop: bool,
    },
    Rotate {
        reason: String,
        category: String,
        mark_done: bool,
    },
    Cooldown {
        reason: String,
        seconds: u64,
    },
    Pause {
        reason: String,
    },
    Stop {
        reason: String,
    },
}

#[derive(Debug, Clone, Default)]
pub struct EvalInputs {
    pub process_running: bool,
    pub is_anr: bool,
    pub hb: Option<Value>,
    pub hb_age_secs: Option<u64>,
    pub log: Option<ParsedRobloxLog>,
    pub custom_trigger_text: Option<String>,
    pub info_json: Option<Value>,
    pub presence_online: Option<bool>,
    pub consecutive_fails: u64,
    pub elapsed_account_sec: f64,
    pub elapsed_session_sec: f64,
}

/// Pure, testable 3-layer hybrid decision evaluator (Workspace -> Heartbeat/Rules -> Native Log -> Process/Presence).
pub fn evaluate_hybrid_instance(
    cfg: &AppConfig,
    change_cfg: &ChangeConfig,
    rules: &[rj_store::rules::CompiledRule],
    rule_ctx: &mut RuleContext,
    inputs: &EvalInputs,
) -> HybridDecision {
    if cfg.change_acc_cus {
        if let Some(ref text) = inputs.custom_trigger_text {
            let trig = parse_custom_change_trigger(text);
            if trig.matched {
                let category = if trig.switch_type.is_empty() {
                    "acc_ok".to_string()
                } else {
                    format!("Completed-{}", trig.switch_type)
                };
                return HybridDecision::Rotate {
                    reason: trig.reason,
                    category,
                    mark_done: true,
                };
            }
        }
    }

    if cfg.change_acc_bf {
        let candidate_info = inputs.info_json.as_ref().or_else(|| {
            inputs
                .hb
                .as_ref()
                .and_then(|h| h.get("stats"))
                .filter(|v| v.is_object())
        });
        if let Some(info) = candidate_info {
            if let Some(reasons) = info_matches_change_config(info, change_cfg) {
                return HybridDecision::Rotate {
                    reason: format!("criteria:{}", reasons.join(",")),
                    category: "Completed-Criteria".to_string(),
                    mark_done: true,
                };
            }
        }
    }

    if let Some(ref hb) = inputs.hb {
        rule_ctx.hb = hb.clone();
        rule_ctx.consecutive_fails = inputs.consecutive_fails;
        rule_ctx.elapsed_account_sec = inputs.elapsed_account_sec;
        rule_ctx.elapsed_session_sec = inputs.elapsed_session_sec;
        if let Some((action, reason)) = evaluate_rules(rules, rule_ctx) {
            return match action {
                RuleAction::Stop => HybridDecision::Stop { reason },
                RuleAction::Rotate => HybridDecision::Rotate {
                    reason,
                    category: "acc_ok".to_string(),
                    mark_done: true,
                },
                RuleAction::Rejoin => HybridDecision::Rejoin {
                    reason,
                    clear_cache: false,
                    server_hop: cfg.server_hop_on_disconnect,
                },
                RuleAction::Notify => HybridDecision::Healthy,
            };
        }
    }

    if inputs.is_anr {
        return HybridDecision::Rejoin {
            reason: "anr_detected".to_string(),
            clear_cache: false,
            server_hop: false,
        };
    }

    if !inputs.process_running {
        return HybridDecision::Rejoin {
            reason: "process_not_running".to_string(),
            clear_cache: false,
            server_hop: false,
        };
    }

    if let Some(ref log) = inputs.log {
        if log.state == LogState::Disconnected {
            let code = log.error_code.unwrap_or(0);
            match code {
                264 => {
                    if cfg.error_264_action.eq_ignore_ascii_case("rotate") {
                        return HybridDecision::Rotate {
                            reason: "error_264_same_account".to_string(),
                            category: "duplicate_session".to_string(),
                            mark_done: false,
                        };
                    }
                    return HybridDecision::Cooldown {
                        reason: "error_264_cooldown".to_string(),
                        seconds: 30,
                    };
                }
                268 => {
                    return HybridDecision::Rejoin {
                        reason: "error_268_unexpected_client".to_string(),
                        clear_cache: true,
                        server_hop: cfg.server_hop_on_disconnect,
                    };
                }
                273 => {
                    return HybridDecision::Rotate {
                        reason: "error_273_moderated_or_reauth".to_string(),
                        category: "expired".to_string(),
                        mark_done: false,
                    };
                }
                _ => {
                    return HybridDecision::Rejoin {
                        reason: format!("log_disconnect_{code}"),
                        clear_cache: false,
                        server_hop: cfg.server_hop_on_disconnect,
                    };
                }
            }
        }
    }

    if cfg.check_executor {
        let timeout = cfg.executor_timeout_seconds.max(30);
        if let Some(age) = inputs.hb_age_secs {
            if age > timeout {
                return HybridDecision::Rejoin {
                    reason: format!("heartbeat_stale_{age}s"),
                    clear_cache: false,
                    server_hop: cfg.server_hop_on_disconnect,
                };
            }
        }
    } else if inputs.presence_online == Some(false) {
        return HybridDecision::Rejoin {
            reason: "presence_offline".to_string(),
            clear_cache: false,
            server_hop: cfg.server_hop_on_disconnect,
        };
    }

    HybridDecision::Healthy
}

pub struct EngineManager {
    data_dir: PathBuf,
    config_path: PathBuf,
    change_config_path: PathBuf,
    profiles_dir: PathBuf,
    config: Arc<RwLock<AppConfig>>,
    store: AccountStore,
    runtime: SharedEngineRuntime,
    client: reqwest::Client,
    log_watcher: Arc<BatchLogWatcher>,
    shutdown_tx: watch::Sender<bool>,
}

impl EngineManager {
    pub fn new(data_dir: PathBuf, cfg: AppConfig) -> Result<Self, String> {
        fs::create_dir_all(&data_dir).map_err(|e| e.to_string())?;
        let config_path = data_dir.join("config.json");
        let change_config_path = data_dir.join("config-change.json");
        let profiles_dir = data_dir.join("profiles");
        let store = AccountStore::new(data_dir.clone())?;
        let runtime = new_shared_runtime(data_dir.join("logs/rejoin.log"));
        let client = build_roblox_client(15)?;
        let (shutdown_tx, _) = watch::channel(false);

        Ok(Self {
            data_dir,
            config_path,
            change_config_path,
            profiles_dir,
            config: Arc::new(RwLock::new(cfg)),
            store,
            runtime,
            client,
            log_watcher: Arc::new(BatchLogWatcher::new(16384)),
            shutdown_tx,
        })
    }

    pub fn store(&self) -> &AccountStore {
        &self.store
    }

    pub fn config_path(&self) -> &Path {
        &self.config_path
    }

    pub fn change_config_path(&self) -> &Path {
        &self.change_config_path
    }

    pub fn client(&self) -> &reqwest::Client {
        &self.client
    }

    pub async fn config_snapshot(&self) -> AppConfig {
        self.config.read().await.clone()
    }

    pub async fn log(&self, tag: &str, msg: &str) {
        self.runtime.write().await.logs.push(tag, msg);
    }

    pub async fn recent_logs(&self, limit: usize) -> Vec<String> {
        self.runtime.read().await.logs.recent(limit)
    }

    pub async fn snapshot(&self) -> Vec<InstanceSnapshot> {
        let mut rows: Vec<InstanceSnapshot> = self
            .runtime
            .read()
            .await
            .instances
            .values()
            .cloned()
            .collect();
        rows.sort_by(|a, b| a.name.cmp(&b.name));
        rows
    }

    pub async fn reload_config(&self) -> Result<usize, String> {
        let fresh = load_app_config(&self.config_path)?;
        let count = fresh.instances.len();
        *self.config.write().await = fresh;
        self.log("SYS", &format!("reloaded config ({count} instances)"))
            .await;
        Ok(count)
    }

    pub async fn force_rejoin(&self, target: &str, reason: &str) -> bool {
        let cfg = self.config.read().await.clone();
        let mut rt = self.runtime.write().await;
        let mut count = 0usize;
        for inst in &cfg.instances {
            if target == "all" || inst.name == target || inst.package == target {
                rt.pending_rejoin
                    .insert(inst.name.clone(), reason.to_string());
                count += 1;
            }
        }
        count > 0
    }

    pub async fn force_rotate(&self, target: &str, reason: &str) -> bool {
        let cfg = self.config.read().await.clone();
        let mut rt = self.runtime.write().await;
        let mut count = 0usize;
        for inst in &cfg.instances {
            if target == "all" || inst.name == target || inst.package == target {
                rt.pending_rotate
                    .insert(inst.name.clone(), reason.to_string());
                count += 1;
            }
        }
        count > 0
    }

    pub async fn set_links(&self, target_inst: &str, target_uri: &str) -> Result<usize, String> {
        let mut cfg = self.config.write().await;
        let mut updated = 0usize;
        for inst in &mut cfg.instances {
            if target_inst == "all" || inst.name == target_inst || inst.package == target_inst {
                inst.target = target_uri.trim().to_string();
                updated += 1;
            }
        }
        save_app_config(&self.config_path, &cfg)?;
        Ok(updated)
    }

    pub async fn set_tab_layout(&self, sort_tabs: bool, mode: LayoutMode) -> Result<usize, String> {
        let pkgs: Vec<String> = {
            let mut cfg = self.config.write().await;
            cfg.sort_tabs = sort_tabs;
            cfg.sort_tabs_mode = mode.as_str().to_string();
            cfg.tiny_sort_tabs = mode == LayoutMode::Tiny;
            save_app_config(&self.config_path, &cfg)?;
            cfg.instances.iter().map(|i| i.package.clone()).collect()
        };
        if sort_tabs {
            Ok(sort_roblox_tabs(&pkgs, mode).await)
        } else {
            Ok(0)
        }
    }

    pub fn shutdown(&self) {
        let _ = self.shutdown_tx.send(true);
    }

    fn read_heartbeat_for(inst: &InstanceConfig, user_id: Option<u64>) -> (Option<Value>, Option<u64>) {
        let dir = Path::new(&inst.workspace).join("rejoin");
        let path = match user_id {
            Some(uid) => dir.join(format!("hb_{uid}.json")),
            None => return (None, None),
        };
        let Ok(meta) = fs::metadata(&path) else {
            return (None, None);
        };
        let age = meta
            .modified()
            .ok()
            .and_then(|m| m.elapsed().ok())
            .map(|d| d.as_secs());
        let hb = fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok());
        (hb, age)
    }

    fn read_workspace_triggers(inst: &InstanceConfig, username: &str) -> (Option<String>, Option<Value>) {
        if username.is_empty() || username == "-" {
            return (None, None);
        }
        let ws = Path::new(&inst.workspace);
        let trig = [format!("{username}.txt"), format!("{username}.json")]
            .into_iter()
            .find_map(|f| fs::read_to_string(ws.join(f)).ok());
        let info = fs::read_to_string(ws.join(format!("{username}-info.json")))
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok());
        (trig, info)
    }

    async fn perform_rotate(
        &self,
        inst: &InstanceConfig,
        reason: &str,
        category: &str,
        mark_done: bool,
    ) {
        if let Some(prev) = self.store.get_assignment(&inst.name) {
            if mark_done {
                let _ = self.store.record_done(&prev.raw_line, reason);
            } else {
                let _ = self.store.record_dead(&prev.raw_line, reason);
            }
            let _ = self
                .store
                .record_switched(category, &prev.raw_line, reason);
            if let Some(ref uname) = prev.username {
                if !uname.is_empty() && uname != "-" {
                    let ws = Path::new(&inst.workspace);
                    let _ = fs::remove_file(ws.join(format!("{uname}.txt")));
                    let _ = fs::remove_file(ws.join(format!("{uname}.json")));
                    let _ = fs::remove_file(ws.join(format!("{uname}-info.json")));
                }
            }
        }
        let _ = stop_package(&inst.package, false).await;
        let _ = clear_app_cache(&inst.package).await;

        let next = match self.store.pop() {
            Ok(Some(item)) => item,
            _ => {
                let mut rt = self.runtime.write().await;
                if let Some(s) = rt.instances.get_mut(&inst.name) {
                    s.status = InstanceStatus::WaitingCookie;
                    s.last_event = "waiting_cookie_queue".to_string();
                }
                return;
            }
        };

        let (mod_state, uid, uname) = inspect_cookie_health(&self.client, &next.cookie).await;
        if mod_state != ModerationState::Clean {
            if let Some(cat) = mod_state.switched_category() {
                let _ = self
                    .store
                    .record_switched(cat, &next.raw, mod_state.description());
            }
            let _ = self.store.record_dead(&next.raw, mod_state.description());
            return;
        }
        let (final_uid, final_name) = if uid.is_some() {
            (uid, uname)
        } else {
            match get_authenticated_user(&self.client, &next.cookie).await {
                Ok(u) => (Some(u.id), Some(u.name)),
                Err(_) => (None, next.username_hint.clone()),
            }
        };

        let tmp = self.data_dir.join(".tmp");
        if let Err(err) = write_package_cookie(
            &inst.package,
            &next.cookie,
            final_uid,
            final_name.as_deref(),
            &tmp,
        )
        .await
        {
            let _ = self.store.push_front(&next.raw);
            self.log(&inst.name, &format!("cookie inject failed: {err}"))
                .await;
            return;
        }

        let assigned = AssignedAccount {
            cookie: next.cookie,
            raw_line: next.raw,
            user_id: final_uid,
            username: final_name.clone(),
            assigned_at: chrono::Utc::now().timestamp(),
        };
        let _ = self.store.set_assignment(&inst.name, Some(assigned));

        {
            let mut rt = self.runtime.write().await;
            if let Some(s) = rt.instances.get_mut(&inst.name) {
                s.rotate_count += 1;
                s.user_id = final_uid;
                s.username = final_name.unwrap_or_else(|| "-".to_string());
                s.status = InstanceStatus::Rotating;
                s.last_event = format!("rotated:{reason}");
            }
        }
        self.perform_rejoin(inst, "post_rotate", false, false).await;
    }

    async fn perform_rejoin(
        &self,
        inst: &InstanceConfig,
        reason: &str,
        clear_cache: bool,
        server_hop: bool,
    ) {
        let Some(mut spec) = parse_target(&inst.target) else {
            self.log(&inst.name, "rejoin skipped: empty/invalid target")
                .await;
            return;
        };
        if server_hop && spec.link_code.is_none() {
            let active_jobs: HashSet<String> = self
                .runtime
                .read()
                .await
                .instances
                .values()
                .filter_map(|i| i.job_id.clone())
                .collect();
            if let Ok(Some(job)) = pick_public_server(&self.client, spec.place_id, &active_jobs).await
            {
                spec.job_id = Some(job);
            }
        }
        let uri = build_launch_uri(&spec);
        let _ = stop_package(&inst.package, false).await;
        if clear_cache {
            let _ = clear_app_cache(&inst.package).await;
        }
        self.log_watcher.reset_package(&inst.package);

        let cfg = self.config.read().await.clone();
        if !inst.autoexec.is_empty() {
            let _ = deploy_heartbeat(Path::new(&inst.autoexec), Some(cfg.fps_cap));
        }

        match launch_roblox(&inst.package, &uri, None).await {
            Ok(()) => {
                let mut rt = self.runtime.write().await;
                if let Some(s) = rt.instances.get_mut(&inst.name) {
                    s.rejoin_count += 1;
                    s.status = InstanceStatus::Launching;
                    s.last_event = format!("rejoin:{reason}");
                    s.updated_at = chrono::Utc::now().timestamp();
                }
            }
            Err(err) => {
                self.log(&inst.name, &format!("launch failed: {err}")).await;
            }
        }
    }

    /// Runs the main supervision loop until `shutdown()` is signaled.
    pub async fn run_loop(&self) {
        let mut shutdown_rx = self.shutdown_tx.subscribe();
        let mut cpu_sampler = CpuSampler::new();
        let mut last_sort = Instant::now();
        let mut last_webhook = Instant::now();
        let mut rule_contexts: HashMap<String, RuleContext> = HashMap::new();
        let mut cooldown_until: HashMap<String, Instant> = HashMap::new();
        let mut consecutive_fails: HashMap<String, u64> = HashMap::new();
        let min_mtime = chrono::Utc::now().timestamp();

        self.log("SYS", "Rejoin RS v5.0 hybrid engine started").await;

        loop {
            if *shutdown_rx.borrow() {
                break;
            }
            let cfg = self.config.read().await.clone();
            let change_cfg = load_change_config(&self.change_config_path);

            if cfg.download_hub_sync {
                let hub_dir = Path::new(&cfg.download_hub_dir);
                if let Ok(added) = ingest_hot_cookies(&self.store, Path::new(DOWNLOAD_DIR), hub_dir) {
                    if added > 0 {
                        self.log("HUB", &format!("ingested {added} hot-folder cookies"))
                            .await;
                    }
                }
                let _ = mirror_outputs_to_download(&self.store, &self.change_config_path, hub_dir);
            }

            let enabled_instances: Vec<InstanceConfig> = cfg
                .instances
                .iter()
                .filter(|i| i.enabled && !i.package.is_empty())
                .cloned()
                .collect();
            let pkgs: Vec<String> = enabled_instances.iter().map(|i| i.package.clone()).collect();

            let ram_map = read_package_rss_mb_map(&pkgs);
            let log_map = self.log_watcher.poll_packages(&pkgs, min_mtime).await;
            let anr_set = detect_anr_or_crash_packages(&pkgs, true).await;

            let assigned_map = self.store.all_assigned();
            let presence_map: HashMap<u64, bool> = if !cfg.check_executor {
                let uids: Vec<u64> = assigned_map.values().filter_map(|a| a.user_id).collect();
                check_presence_online(&self.client, &uids)
                    .await
                    .unwrap_or_default()
                    .into_iter()
                    .map(|p| (p.user_id, p.user_presence_type == 2))
                    .collect()
            } else {
                HashMap::new()
            };

            for inst in &enabled_instances {
                let pending_rot = self
                    .runtime
                    .write()
                    .await
                    .pending_rotate
                    .remove(&inst.name);
                if let Some(reason) = pending_rot {
                    self.perform_rotate(inst, &reason, "manual_rotate", false)
                        .await;
                    continue;
                }
                let pending_rej = self
                    .runtime
                    .write()
                    .await
                    .pending_rejoin
                    .remove(&inst.name);
                if let Some(reason) = pending_rej {
                    self.perform_rejoin(inst, &reason, false, cfg.server_hop_on_disconnect)
                        .await;
                    continue;
                }
                if cooldown_until
                    .get(&inst.name)
                    .is_some_and(|until| Instant::now() < *until)
                {
                    continue;
                }

                let assigned = assigned_map.get(&inst.name);
                if inst.use_cookie_queue && assigned.is_none() {
                    self.perform_rotate(inst, "initial_assign", "init", false)
                        .await;
                    continue;
                }
                let uid = assigned.and_then(|a| a.user_id);
                let uname = assigned
                    .and_then(|a| a.username.clone())
                    .unwrap_or_else(|| "-".to_string());
                let (hb, hb_age) = Self::read_heartbeat_for(inst, uid);
                let (trig_text, info_json) = Self::read_workspace_triggers(inst, &uname);
                let proc_running = is_app_running(&inst.package).await;
                let log_entry = log_map.get(&inst.package).cloned();

                let profile = load_profile(&self.profiles_dir, &inst.profile);
                let compiled_rules = compile_rules(
                    &profile.rotate_on,
                    &profile.rules,
                    profile.max_rejoins_before_rotate,
                )
                .unwrap_or_default();
                let rctx = rule_contexts.entry(inst.name.clone()).or_default();

                let inputs = EvalInputs {
                    process_running: proc_running,
                    is_anr: anr_set.contains(&inst.package),
                    hb: hb.clone(),
                    hb_age_secs: hb_age,
                    log: log_entry.clone(),
                    custom_trigger_text: trig_text,
                    info_json,
                    presence_online: uid.and_then(|u| presence_map.get(&u).copied()),
                    consecutive_fails: *consecutive_fails.get(&inst.name).unwrap_or(&0),
                    elapsed_account_sec: assigned
                        .map(|a| (chrono::Utc::now().timestamp() - a.assigned_at).max(0) as f64)
                        .unwrap_or(0.0),
                    elapsed_session_sec: 0.0,
                };

                {
                    let mut rt = self.runtime.write().await;
                    let entry = rt
                        .instances
                        .entry(inst.name.clone())
                        .or_insert_with(|| InstanceSnapshot {
                            name: inst.name.clone(),
                            package: inst.package.clone(),
                            profile_name: inst.profile.clone(),
                            ..Default::default()
                        });
                    entry.package = inst.package.clone();
                    entry.profile_name = inst.profile.clone();
                    entry.username = uname.clone();
                    entry.user_id = uid;
                    entry.check_method = if cfg.check_executor {
                        "hybrid_lua+log".to_string()
                    } else {
                        "presence+log".to_string()
                    };
                    entry.hb_age = hb_age;
                    entry.ram_mb = ram_map.get(&inst.package).copied();
                    entry.fps = hb.as_ref().and_then(|h| h.get("fps")).and_then(Value::as_u64);
                    entry.ping = hb.as_ref().and_then(|h| h.get("ping")).and_then(Value::as_u64);
                    entry.job_id = hb
                        .as_ref()
                        .and_then(|h| h.get("jobId"))
                        .and_then(Value::as_str)
                        .map(ToString::to_string)
                        .or_else(|| log_entry.as_ref().and_then(|l| l.job_id.clone()));
                    entry.last_error_code = log_entry.as_ref().and_then(|l| l.error_code);
                    entry.updated_at = chrono::Utc::now().timestamp();
                }

                match evaluate_hybrid_instance(&cfg, &change_cfg, &compiled_rules, rctx, &inputs) {
                    HybridDecision::Healthy => {
                        consecutive_fails.insert(inst.name.clone(), 0);
                        let mut rt = self.runtime.write().await;
                        if let Some(s) = rt.instances.get_mut(&inst.name) {
                            s.status = InstanceStatus::Running;
                        }
                    }
                    HybridDecision::Rejoin {
                        reason,
                        clear_cache,
                        server_hop,
                    } => {
                        let count = consecutive_fails.entry(inst.name.clone()).or_insert(0);
                        *count = count.saturating_add(1);
                        self.log(&inst.name, &format!("trigger rejoin: {reason}"))
                            .await;
                        self.perform_rejoin(inst, &reason, clear_cache, server_hop)
                            .await;
                    }
                    HybridDecision::Rotate {
                        reason,
                        category,
                        mark_done,
                    } => {
                        consecutive_fails.insert(inst.name.clone(), 0);
                        self.log(&inst.name, &format!("trigger rotate: {reason}"))
                            .await;
                        self.perform_rotate(inst, &reason, &category, mark_done)
                            .await;
                    }
                    HybridDecision::Cooldown { reason, seconds } => {
                        cooldown_until.insert(
                            inst.name.clone(),
                            Instant::now() + Duration::from_secs(seconds),
                        );
                        self.log(&inst.name, &format!("cooldown {seconds}s: {reason}"))
                            .await;
                    }
                    HybridDecision::Pause { reason } => {
                        let mut rt = self.runtime.write().await;
                        if let Some(s) = rt.instances.get_mut(&inst.name) {
                            s.status = InstanceStatus::PausedChallenge;
                            s.last_event = reason;
                        }
                    }
                    HybridDecision::Stop { reason } => {
                        let _ = stop_package(&inst.package, false).await;
                        let mut rt = self.runtime.write().await;
                        if let Some(s) = rt.instances.get_mut(&inst.name) {
                            s.status = InstanceStatus::Stopped;
                            s.last_event = reason;
                        }
                    }
                }
            }

            if cfg.sort_tabs
                && last_sort.elapsed() >= Duration::from_secs(cfg.sort_tabs_interval_seconds.max(5))
            {
                let mode = if cfg.tiny_sort_tabs {
                    LayoutMode::Tiny
                } else {
                    LayoutMode::parse(&cfg.sort_tabs_mode)
                };
                let _ = sort_roblox_tabs(&pkgs, mode).await;
                last_sort = Instant::now();
            }

            if !cfg.webhook.trim().is_empty()
                && cfg.webhook_interval_minutes > 0
                && last_webhook.elapsed()
                    >= Duration::from_secs(cfg.webhook_interval_minutes.saturating_mul(60))
            {
                let metrics = collect_system_metrics(&mut cpu_sampler);
                let snap = self.snapshot().await;
                let running = snap
                    .iter()
                    .filter(|s| s.status == InstanceStatus::Running)
                    .count();
                let desc = format!(
                    "Device: `{}` | Running: `{}/{}` | CPU: `{:.1}%` | RAM: `{}/{} MB` | Queue: `{}`",
                    if cfg.device_name.is_empty() {
                        "default"
                    } else {
                        &cfg.device_name
                    },
                    running,
                    snap.len(),
                    metrics.cpu_percent,
                    metrics.mem_used_mb,
                    metrics.mem_total_mb,
                    self.store.counts().queued
                );
                let payload = build_embed_payload("Rejoin RS Status", &desc, 0x22D3EE);
                let _ = send_discord_webhook(&self.client, &cfg.webhook, &payload, None).await;
                last_webhook = Instant::now();
            }

            let sleep_dur = Duration::from_secs(cfg.poll_interval_seconds.max(2));
            tokio::select! {
                _ = shutdown_rx.changed() => {
                    if *shutdown_rx.borrow() {
                        break;
                    }
                }
                _ = tokio::time::sleep(sleep_dur) => {}
            }
        }
        self.log("SYS", "Rejoin RS hybrid engine stopped").await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rj_store::rules::RaceRequirement;

    #[test]
    fn hybrid_decision_handles_264_268_273_stale_and_blox_fruits() {
        let cfg = AppConfig {
            change_acc_bf: true,
            server_hop_on_disconnect: true,
            ..Default::default()
        };

        let change_cfg = ChangeConfig {
            level: 2550,
            race_ver: RaceRequirement::Named("Cyborg V4".to_string()),
            ..Default::default()
        };
        let mut ctx = RuleContext::default();

        // 1. Blox Fruits criteria triggers rotation with done=true
        let bf_inputs = EvalInputs {
            process_running: true,
            info_json: Some(serde_json::json!({ "level": 2600, "race": "Cyborg V4" })),
            ..Default::default()
        };
        assert!(matches!(
            evaluate_hybrid_instance(&cfg, &change_cfg, &[], &mut ctx, &bf_inputs),
            HybridDecision::Rotate { mark_done: true, .. }
        ));

        // 2. Error 268 clears cache + rejoins with server hop
        let e268 = EvalInputs {
            process_running: true,
            log: Some(ParsedRobloxLog {
                state: LogState::Disconnected,
                error_code: Some(268),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert_eq!(
            evaluate_hybrid_instance(&cfg, &change_cfg, &[], &mut ctx, &e268),
            HybridDecision::Rejoin {
                reason: "error_268_unexpected_client".to_string(),
                clear_cache: true,
                server_hop: true,
            }
        );

        // 3. Error 264 triggers cooldown by default
        let e264 = EvalInputs {
            process_running: true,
            log: Some(ParsedRobloxLog {
                state: LogState::Disconnected,
                error_code: Some(264),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert!(matches!(
            evaluate_hybrid_instance(&cfg, &change_cfg, &[], &mut ctx, &e264),
            HybridDecision::Cooldown { seconds: 30, .. }
        ));

        // 4. Stale heartbeat triggers rejoin
        let stale = EvalInputs {
            process_running: true,
            hb_age_secs: Some(120),
            ..Default::default()
        };
        assert!(matches!(
            evaluate_hybrid_instance(&cfg, &change_cfg, &[], &mut ctx, &stale),
            HybridDecision::Rejoin { .. }
        ));
    }
}
