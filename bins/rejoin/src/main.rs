// path: bins/rejoin/src/main.rs
// context: Rust 2021 / bins/rejoin / CLI entrypoint, IPC daemon & web server runner / Rejoin RS v5.0

mod cli;
mod menu;

use clap::Parser;
use cli::{Cli, Commands, CookiesAction, DaemonAction, HubAction, LinksAction};
use rj_android::executor::{deploy_heartbeat, scan_executor_dirs};
use rj_android::log_watch::BatchLogWatcher;
use rj_android::optimizer::{apply_low_graphics, optimize_cloud_device};
use rj_android::packages::detect_packages;
use rj_android::window::{sort_roblox_tabs, LayoutMode};
use rj_engine::config::{load_app_config, save_app_config, InstanceConfig};
use rj_engine::manager::EngineManager;
use rj_ipc::client::send_ipc_command;
use rj_ipc::server::spawn_ipc_server;
use rj_platform::env::{
    data_dir, ipc_socket_path, DEFAULT_AUTOEXEC_DIR, DEFAULT_DAEMON_LOCK, DEFAULT_HUB_DIR,
    DEFAULT_WORKSPACE_DIR, DOWNLOAD_DIR,
};
use rj_platform::flock::{atomic_write, FileLock};
use rj_platform::proc_stats::{collect_system_metrics, CpuSampler};
use rj_roblox::cookie_db::read_package_cookie;
use rj_roblox::http::{build_roblox_client, init_tls_provider};
use rj_roblox::moderation::{validate_cookies_parallel, ModerationState};
use rj_roblox::webhook::{build_embed_payload, send_discord_webhook};
use rj_store::hub::{import_external_folder, ingest_hot_cookies, mirror_outputs_to_download};
use rj_store::rules::{load_change_config, save_change_config, RaceRequirement};
use rj_store::store::AccountStore;
use rj_web::server::{serve_web_panel, WebAppState};
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

async fn run_engine_session(
    data_dir: PathBuf,
    with_web: bool,
    host_override: Option<String>,
    port_override: Option<u16>,
    token_override: Option<String>,
) -> Result<(), String> {
    let lock_path = PathBuf::from(DEFAULT_DAEMON_LOCK);
    let _daemon_lock = FileLock::try_acquire(&lock_path)
        .map_err(|e| format!("daemon_lock_error: {e}"))?
        .ok_or_else(|| "daemon_already_running".to_string())?;

    let cfg = load_app_config(&data_dir.join("config.json")).unwrap_or_default();
    let mgr = Arc::new(EngineManager::new(data_dir.clone(), cfg.clone())?);

    let sock_path = ipc_socket_path();
    let ipc_mgr = Arc::clone(&mgr);
    let ipc_handle = spawn_ipc_server(&sock_path, move |cmd, args| {
        let m = Arc::clone(&ipc_mgr);
        async move {
            match cmd.as_str() {
                "status" => Ok(json!({
                    "instances": m.snapshot().await,
                    "counts": m.store().counts(),
                    "switched": m.store().switched_counts(),
                    "logs": m.recent_logs(40).await,
                })),
                "rejoin" => {
                    let inst = args.get("instance").and_then(|v| v.as_str()).unwrap_or("all");
                    let reason = args.get("reason").and_then(|v| v.as_str()).unwrap_or("ipc");
                    Ok(json!({ "queued": m.force_rejoin(inst, reason).await }))
                }
                "rotate" => {
                    let inst = args.get("instance").and_then(|v| v.as_str()).unwrap_or("all");
                    let reason = args.get("reason").and_then(|v| v.as_str()).unwrap_or("ipc");
                    Ok(json!({ "queued": m.force_rotate(inst, reason).await }))
                }
                "reload_config" => {
                    let n = m.reload_config().await?;
                    Ok(json!({ "instances": n }))
                }
                "shutdown" => {
                    m.shutdown();
                    Ok(json!({ "stopping": true }))
                }
                _ => Err("unknown_command".to_string()),
            }
        }
    })
    .map_err(|e| format!("ipc_bind_failed: {e}"))?;

    let web_task = if with_web {
        let host = host_override.unwrap_or_else(|| cfg.web_host.clone());
        let port = port_override.unwrap_or(cfg.web_port);
        let token = token_override.unwrap_or_else(|| cfg.web_token.clone());
        let state = Arc::new(WebAppState::new(
            data_dir.clone(),
            sock_path.clone(),
            token,
            Some(Arc::clone(&mgr)),
        )?);
        println!("Web Panel listening on http://{host}:{port}");
        Some(tokio::spawn(async move {
            if let Err(err) = serve_web_panel(&host, port, state).await {
                eprintln!("web panel error: {err}");
            }
        }))
    } else {
        None
    };

    let mgr_run = Arc::clone(&mgr);
    tokio::select! {
        _ = mgr_run.run_loop() => {}
        _ = tokio::signal::ctrl_c() => {
            mgr.shutdown();
        }
    }

    if let Some(t) = web_task {
        t.abort();
    }
    ipc_handle.shutdown().await;
    Ok(())
}

#[tokio::main]
async fn main() {
    init_tls_provider();
    let cli = Cli::parse();
    let dir = data_dir();
    let _ = fs::create_dir_all(&dir);

    if let Err(err) = dispatch(cli, dir).await {
        eprintln!("error: {err}");
        std::process::exit(1);
    }
}

async fn dispatch(cli: Cli, dir: PathBuf) -> Result<(), String> {
    match cli.command {
        None => menu::run_interactive_menu(&dir).await,
        Some(Commands::Run {
            web,
            host,
            port,
            token,
        }) => run_engine_session(dir, web, host, port, token).await,
        Some(Commands::Daemon { action }) => match action {
            DaemonAction::Start { web } => run_engine_session(dir, web, None, None, None).await,
            DaemonAction::Stop => {
                match send_ipc_command(
                    &ipc_socket_path(),
                    "shutdown",
                    json!({}),
                    Duration::from_secs(3),
                )
                .await
                {
                    Ok(_) => {
                        println!("Daemon shutdown signal sent.");
                        Ok(())
                    }
                    Err(e) => Err(format!("daemon_stop_failed: {e}")),
                }
            }
            DaemonAction::Status => {
                match send_ipc_command(
                    &ipc_socket_path(),
                    "status",
                    json!({}),
                    Duration::from_secs(2),
                )
                .await
                {
                    Ok(v) => {
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&v).unwrap_or_else(|_| v.to_string())
                        );
                        Ok(())
                    }
                    Err(_) => {
                        println!("Daemon is not running.");
                        Ok(())
                    }
                }
            }
        },
        Some(Commands::Web { host, port, token }) => {
            let state = Arc::new(
                WebAppState::new(dir, ipc_socket_path(), token, None).expect("web state"),
            );
            println!("Standalone Web Panel listening on http://{host}:{port}");
            serve_web_panel(&host, port, state).await
        }
        Some(Commands::Detect { sync, target }) => {
            let pkgs = detect_packages().await;
            println!("Detected {} package(s):", pkgs.len());
            for p in &pkgs {
                println!("  - {p}");
            }
            if sync {
                let cfg_path = dir.join("config.json");
                let mut cfg = load_app_config(&cfg_path).unwrap_or_default();
                let execs = scan_executor_dirs();
                let ws = execs
                    .first()
                    .map(|e| e.workspace.to_string_lossy().into_owned())
                    .unwrap_or_else(|| DEFAULT_WORKSPACE_DIR.to_string());
                let ae = execs
                    .first()
                    .map(|e| e.autoexec.to_string_lossy().into_owned())
                    .unwrap_or_else(|| DEFAULT_AUTOEXEC_DIR.to_string());
                let mut added = 0usize;
                for pkg in pkgs {
                    if !cfg.instances.iter().any(|i| i.package == pkg) {
                        let idx = cfg.instances.len() + 1;
                        cfg.instances.push(InstanceConfig {
                            name: format!("inst{idx}"),
                            package: pkg,
                            target: target.clone().unwrap_or_default(),
                            workspace: ws.clone(),
                            autoexec: ae.clone(),
                            ..Default::default()
                        });
                        added += 1;
                    }
                }
                save_app_config(&cfg_path, &cfg)?;
                println!("Synced +{added} new instance(s) into {}", cfg_path.display());
            }
            Ok(())
        }
        Some(Commands::Status) => {
            let store = AccountStore::new(dir.clone())?;
            let cfg = load_app_config(&dir.join("config.json")).unwrap_or_default();
            let mut sampler = CpuSampler::new();
            let metrics = collect_system_metrics(&mut sampler);
            let live = send_ipc_command(
                &ipc_socket_path(),
                "status",
                json!({}),
                Duration::from_millis(800),
            )
            .await
            .is_ok();
            let summary = json!({
                "version": env!("CARGO_PKG_VERSION"),
                "data_dir": dir,
                "daemon_alive": live,
                "instances_configured": cfg.instances.len(),
                "counts": store.counts(),
                "switched": store.switched_counts(),
                "system": metrics,
            });
            println!(
                "{}",
                serde_json::to_string_pretty(&summary).unwrap_or_default()
            );
            Ok(())
        }
        Some(Commands::Links { action }) => {
            let cfg_path = dir.join("config.json");
            let mut cfg = load_app_config(&cfg_path).unwrap_or_default();
            match action {
                LinksAction::List => {
                    for i in &cfg.instances {
                        println!("{} ({}) -> {}", i.name, i.package, i.target);
                    }
                    Ok(())
                }
                LinksAction::Set { instance, target } => {
                    let mut n = 0usize;
                    for i in &mut cfg.instances {
                        if instance == "all" || i.name == instance || i.package == instance {
                            i.target = target.clone();
                            n += 1;
                        }
                    }
                    save_app_config(&cfg_path, &cfg)?;
                    println!("Updated target on {n} instance(s).");
                    Ok(())
                }
            }
        }
        Some(Commands::Cookies { action }) => {
            let store = AccountStore::new(dir.clone())?;
            match action {
                CookiesAction::List => {
                    let c = store.counts();
                    println!(
                        "Queued: {} | Assigned: {} | Done: {} | Dead: {}",
                        c.queued, c.assigned, c.done, c.dead
                    );
                    Ok(())
                }
                CookiesAction::Add { file } => {
                    let raw = fs::read_to_string(&file).map_err(|e| format!("read {file}: {e}"))?;
                    let added = store.add_cookies(&raw)?;
                    println!("Added {added} unique cookie(s).");
                    Ok(())
                }
                CookiesAction::Validate { clean } => {
                    let client = build_roblox_client(12)?;
                    let items: Vec<(String, String)> = store
                        .queue()
                        .into_iter()
                        .map(|p| (p.raw, p.cookie))
                        .collect();
                    let results = validate_cookies_parallel(client, items, 8).await;
                    let mut clean_lines = Vec::new();
                    let mut bad = 0usize;
                    for r in &results {
                        if r.state == ModerationState::Clean {
                            clean_lines.push(r.raw_line.clone());
                        } else {
                            bad += 1;
                            if clean {
                                if let Some(cat) = r.state.switched_category() {
                                    let _ = store.record_switched(
                                        cat,
                                        &r.raw_line,
                                        r.state.description(),
                                    );
                                }
                                let _ = store.record_dead(&r.raw_line, r.state.description());
                            }
                        }
                    }
                    if clean {
                        let body = if clean_lines.is_empty() {
                            String::new()
                        } else {
                            format!("{}\n", clean_lines.join("\n"))
                        };
                        atomic_write(&store.cookies_path(), body.as_bytes(), 0o600)
                            .map_err(|e| e.to_string())?;
                    }
                    println!(
                        "Validated {} cookie(s): {} clean, {} flagged (clean={clean}).",
                        results.len(),
                        clean_lines.len(),
                        bad
                    );
                    Ok(())
                }
                CookiesAction::Export { out } => {
                    let cfg = load_app_config(&dir.join("config.json")).unwrap_or_default();
                    let tmp = dir.join(".tmp");
                    let mut lines = Vec::new();
                    for inst in &cfg.instances {
                        if let Ok(Some(c)) = read_package_cookie(&inst.package, &tmp).await {
                            lines.push(format!("{}:{c}", inst.package));
                        }
                    }
                    let body = if lines.is_empty() {
                        String::new()
                    } else {
                        format!("{}\n", lines.join("\n"))
                    };
                    atomic_write(Path::new(&out), body.as_bytes(), 0o600)
                        .map_err(|e| e.to_string())?;
                    println!("Exported {} cookie(s) to {out}", lines.len());
                    Ok(())
                }
                CookiesAction::Prune => {
                    let removed = store.prune_invalid_cookies()?;
                    println!("Pruned {removed} invalid/duplicate line(s).");
                    Ok(())
                }
            }
        }
        Some(Commands::Rotate { instance }) => {
            let res = send_ipc_command(
                &ipc_socket_path(),
                "rotate",
                json!({ "instance": instance, "reason": "cli_rotate" }),
                Duration::from_secs(3),
            )
            .await?;
            println!("{res}");
            Ok(())
        }
        Some(Commands::Trigger { instance }) => {
            let res = send_ipc_command(
                &ipc_socket_path(),
                "rejoin",
                json!({ "instance": instance, "reason": "cli_rejoin" }),
                Duration::from_secs(3),
            )
            .await?;
            println!("{res}");
            Ok(())
        }
        Some(Commands::Tabs { mode }) => {
            let cfg = load_app_config(&dir.join("config.json")).unwrap_or_default();
            let pkgs: Vec<String> = cfg.instances.iter().map(|i| i.package.clone()).collect();
            let n = sort_roblox_tabs(&pkgs, LayoutMode::parse(&mode)).await;
            println!("Arranged {n} window(s) in mode '{mode}'.");
            Ok(())
        }
        Some(Commands::Optimize { fps, cloud_tune }) => {
            let cfg = load_app_config(&dir.join("config.json")).unwrap_or_default();
            let pkgs: Vec<String> = cfg.instances.iter().map(|i| i.package.clone()).collect();
            if cloud_tune {
                let rep = optimize_cloud_device(&pkgs).await;
                println!("{}", serde_json::to_string_pretty(&rep).unwrap_or_default());
            }
            let tmp = dir.join(".tmp");
            let mut patched = 0usize;
            for pkg in &pkgs {
                if matches!(apply_low_graphics(pkg, fps, true, &tmp).await, Ok(true)) {
                    patched += 1;
                }
            }
            println!("Applied low-graphics & {fps} FPS cap to {patched} package(s).");
            Ok(())
        }
        Some(Commands::Hub { action }) => {
            let store = AccountStore::new(dir.clone())?;
            let cfg = load_app_config(&dir.join("config.json")).unwrap_or_default();
            let hub_dir = if cfg.download_hub_dir.is_empty() {
                PathBuf::from(DEFAULT_HUB_DIR)
            } else {
                PathBuf::from(&cfg.download_hub_dir)
            };
            match action {
                HubAction::Status => {
                    println!(
                        "Hub dir: {} (exists={})",
                        hub_dir.display(),
                        hub_dir.is_dir()
                    );
                    Ok(())
                }
                HubAction::Sync => {
                    let added = ingest_hot_cookies(&store, Path::new(DOWNLOAD_DIR), &hub_dir)?;
                    let mirrored =
                        mirror_outputs_to_download(&store, &dir.join("config-change.json"), &hub_dir);
                    println!("Ingested {added} cookie(s), mirrored {mirrored} file(s).");
                    Ok(())
                }
                HubAction::Import { from } => {
                    let sum = import_external_folder(
                        &store,
                        Path::new(&from),
                        &dir.join("config-change.json"),
                        &dir.join("shared/Autoexec"),
                        &dir.join("shared/Workspace"),
                    )?;
                    println!("{}", serde_json::to_string_pretty(&sum).unwrap_or_default());
                    Ok(())
                }
            }
        }
        Some(Commands::Logs { package }) => {
            let cfg = load_app_config(&dir.join("config.json")).unwrap_or_default();
            let pkgs = match package {
                Some(p) => vec![p],
                None => cfg.instances.iter().map(|i| i.package.clone()).collect(),
            };
            let watcher = BatchLogWatcher::new(16384);
            let map = watcher.poll_packages(&pkgs, 0).await;
            println!("{}", serde_json::to_string_pretty(&map).unwrap_or_default());
            Ok(())
        }
        Some(Commands::DeployLua { fps }) => {
            let execs = scan_executor_dirs();
            let targets: Vec<PathBuf> = if execs.is_empty() {
                vec![PathBuf::from(DEFAULT_AUTOEXEC_DIR)]
            } else {
                execs.into_iter().map(|e| e.autoexec).collect()
            };
            for target in targets {
                let p = deploy_heartbeat(&target, Some(fps))?;
                println!("Deployed heartbeat Lua: {}", p.display());
            }
            Ok(())
        }
        Some(Commands::ChangeConfig {
            level,
            beli,
            fragment,
            race,
        }) => {
            let cc_path = dir.join("config-change.json");
            let mut cc = load_change_config(&cc_path);
            let mut modified = false;
            if let Some(v) = level {
                cc.level = v;
                modified = true;
            }
            if let Some(v) = beli {
                cc.beli = v;
                modified = true;
            }
            if let Some(v) = fragment {
                cc.fragment = v;
                modified = true;
            }
            if let Some(v) = race {
                cc.race_ver = match v.trim().parse::<u8>() {
                    Ok(n) => RaceRequirement::Numeric(n),
                    Err(_) => RaceRequirement::Named(v.trim().to_string()),
                };
                modified = true;
            }
            if modified {
                save_change_config(&cc_path, &cc)?;
            }
            println!("{}", serde_json::to_string_pretty(&cc).unwrap_or_default());
            Ok(())
        }
        Some(Commands::WebhookTest) => {
            let cfg = load_app_config(&dir.join("config.json")).unwrap_or_default();
            if cfg.webhook.trim().is_empty() {
                Err("webhook_not_configured".to_string())
            } else {
                let client = build_roblox_client(12)?;
                let payload = build_embed_payload(
                    "Rejoin RS CLI Test",
                    "Webhook connectivity verified from Rejoin RS v5.0.",
                    0x57F287,
                );
                send_discord_webhook(&client, &cfg.webhook, &payload, None).await?;
                println!("Webhook test delivered.");
                Ok(())
            }
        }
    }
}
