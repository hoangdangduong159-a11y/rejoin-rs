// path: bins/rejoin/src/menu.rs
// context: Rust 2021 / bins/rejoin / interactive terminal menu / Rejoin RS v5.0

use rj_android::executor::{deploy_heartbeat, scan_executor_dirs};
use rj_android::optimizer::optimize_cloud_device;
use rj_android::packages::detect_packages;
use rj_android::window::{sort_roblox_tabs, LayoutMode};
use rj_engine::config::{load_app_config, save_app_config, InstanceConfig};
use rj_engine::manager::EngineManager;
use rj_platform::env::{ipc_socket_path, DEFAULT_AUTOEXEC_DIR, DEFAULT_WORKSPACE_DIR};
use rj_platform::proc_stats::{collect_system_metrics, CpuSampler};
use rj_store::store::AccountStore;
use rj_web::server::{serve_web_panel, WebAppState};
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn prompt_line(label: &str) -> Option<String> {
    print!("{label}");
    let _ = io::stdout().flush();
    let mut line = String::new();
    match io::stdin().lock().read_line(&mut line) {
        Ok(0) | Err(_) => None,
        Ok(_) => Some(line.trim().to_string()),
    }
}

pub async fn run_interactive_menu(data_dir: &Path) -> Result<(), String> {
    let config_path = data_dir.join("config.json");
    let store = AccountStore::new(data_dir.to_path_buf())?;
    let mut sampler = CpuSampler::new();

    loop {
        let cfg = load_app_config(&config_path).unwrap_or_default();
        let counts = store.counts();
        let metrics = collect_system_metrics(&mut sampler);

        println!("\n=== Rejoin RS v5.0 (Rust / Termux) ===");
        println!(
            "Instances: {} | Queue: {} (Done: {}, Dead: {}) | RAM: {}/{} MB",
            cfg.instances.len(),
            counts.queued,
            counts.done,
            counts.dead,
            metrics.mem_used_mb,
            metrics.mem_total_mb
        );
        println!("  [1] Start Auto-Rejoin + Web Panel (:8787)");
        println!("  [2] Detect & Sync Installed Roblox Clones");
        println!("  [3] Assign Target PlaceID / VIP Link to All Clones");
        println!("  [4] Deploy Lua Heartbeat to Executors");
        println!("  [5] Sort Windows (Left -> Right)");
        println!("  [6] Cloud Phone Optimize (Animations + Doze)");
        println!("  [7] View Cookie Queue Summary");
        println!("  [0] Exit");

        let Some(choice) = prompt_line("Select> ") else {
            break;
        };

        match choice.as_str() {
            "1" => {
                let mgr = Arc::new(EngineManager::new(data_dir.to_path_buf(), cfg.clone())?);
                let web_state = Arc::new(WebAppState::new(
                    data_dir.to_path_buf(),
                    ipc_socket_path(),
                    cfg.web_token.clone(),
                    Some(Arc::clone(&mgr)),
                )?);
                let host = cfg.web_host.clone();
                let port = cfg.web_port;
                println!("Starting Web Panel at http://{host}:{port} (Ctrl+C to stop)...");
                let web_task = tokio::spawn(async move {
                    let _ = serve_web_panel(&host, port, web_state).await;
                });
                let mgr_run = Arc::clone(&mgr);
                tokio::select! {
                    _ = mgr_run.run_loop() => {}
                    _ = tokio::signal::ctrl_c() => {
                        mgr.shutdown();
                    }
                }
                web_task.abort();
            }
            "2" => {
                let pkgs = detect_packages().await;
                let execs = scan_executor_dirs();
                let default_ws = execs
                    .first()
                    .map(|e| e.workspace.to_string_lossy().into_owned())
                    .unwrap_or_else(|| DEFAULT_WORKSPACE_DIR.to_string());
                let default_ae = execs
                    .first()
                    .map(|e| e.autoexec.to_string_lossy().into_owned())
                    .unwrap_or_else(|| DEFAULT_AUTOEXEC_DIR.to_string());

                let mut updated = cfg;
                let mut added = 0usize;
                for pkg in pkgs {
                    if !updated.instances.iter().any(|i| i.package == pkg) {
                        let idx = updated.instances.len() + 1;
                        updated.instances.push(InstanceConfig {
                            name: format!("inst{idx}"),
                            package: pkg,
                            workspace: default_ws.clone(),
                            autoexec: default_ae.clone(),
                            ..Default::default()
                        });
                        added += 1;
                    }
                }
                save_app_config(&config_path, &updated)?;
                println!(
                    "Detected & synced: +{added} new (total {} instances)",
                    updated.instances.len()
                );
            }
            "3" => {
                if let Some(target) = prompt_line("PlaceID or VIP link> ") {
                    let mut updated = cfg;
                    for inst in &mut updated.instances {
                        inst.target = target.clone();
                    }
                    save_app_config(&config_path, &updated)?;
                    println!("Updated target on {} instance(s).", updated.instances.len());
                }
            }
            "4" => {
                let dirs: Vec<PathBuf> = scan_executor_dirs()
                    .into_iter()
                    .map(|e| e.autoexec)
                    .collect();
                let targets = if dirs.is_empty() {
                    vec![PathBuf::from(DEFAULT_AUTOEXEC_DIR)]
                } else {
                    dirs
                };
                for dir in targets {
                    match deploy_heartbeat(&dir, Some(cfg.fps_cap)) {
                        Ok(p) => println!("Deployed: {}", p.display()),
                        Err(e) => eprintln!("Failed {}: {e}", dir.display()),
                    }
                }
            }
            "5" => {
                let pkgs: Vec<String> = cfg.instances.iter().map(|i| i.package.clone()).collect();
                let n = sort_roblox_tabs(&pkgs, LayoutMode::parse(&cfg.sort_tabs_mode)).await;
                println!("Resized {n} window(s).");
            }
            "6" => {
                let pkgs: Vec<String> = cfg.instances.iter().map(|i| i.package.clone()).collect();
                let rep = optimize_cloud_device(&pkgs).await;
                println!(
                    "Cloud optimize: animations_disabled={}, doze_whitelisted={}, stay_awake={}",
                    rep.animations_disabled, rep.doze_whitelisted, rep.stay_awake_enabled
                );
            }
            "7" => {
                let c = store.counts();
                println!(
                    "Queued: {}, Assigned: {}, Done: {}, Dead: {}",
                    c.queued, c.assigned, c.done, c.dead
                );
                for (cat, n) in store.switched_counts() {
                    println!("  switched/{cat}: {n}");
                }
            }
            "0" | "q" | "quit" | "exit" => break,
            _ => println!("Unknown selection."),
        }
    }
    Ok(())
}
