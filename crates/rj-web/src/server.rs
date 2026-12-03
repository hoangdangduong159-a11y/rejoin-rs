// path: crates/rj-web/src/server.rs
// context: Rust 2021 / rj-web / Axum REST API, constant-time token auth & security headers / Rejoin RS v5.0

use crate::ui_html::WEB_UI_HTML;
use axum::extract::{DefaultBodyLimit, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, Request, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use rj_android::optimizer::{capture_screenshot, optimize_cloud_device};
use rj_android::packages::force_stop;
use rj_android::su::run_su;
use rj_android::window::{sort_roblox_tabs, LayoutMode};
use rj_engine::config::{load_app_config, save_app_config};
use rj_engine::manager::EngineManager;
use rj_ipc::client::send_ipc_command;
use rj_platform::env::DEFAULT_HUB_DIR;
use rj_platform::flock::mask_secrets;
use rj_platform::proc_stats::{collect_system_metrics, CpuSampler};
use rj_roblox::http::build_roblox_client;
use rj_roblox::webhook::{build_embed_payload, send_discord_webhook};
use rj_store::hub::mirror_outputs_to_download;
use rj_store::rules::{load_change_config, save_change_config, ChangeConfig};
use rj_store::store::AccountStore;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::net::TcpListener;

const MAX_BODY_BYTES: usize = 256 * 1024;

pub struct WebAppState {
    pub token: String,
    pub data_dir: PathBuf,
    pub ipc_sock: PathBuf,
    pub manager: Option<Arc<EngineManager>>,
    pub store: AccountStore,
    pub cpu_sampler: Mutex<CpuSampler>,
}

impl WebAppState {
    pub fn new(
        data_dir: PathBuf,
        ipc_sock: PathBuf,
        token: String,
        manager: Option<Arc<EngineManager>>,
    ) -> Result<Self, String> {
        let store = match &manager {
            Some(m) => m.store().clone(),
            None => AccountStore::new(data_dir.clone())?,
        };
        Ok(Self {
            token,
            data_dir,
            ipc_sock,
            manager,
            store,
            cpu_sampler: Mutex::new(CpuSampler::new()),
        })
    }

    fn config_path(&self) -> PathBuf {
        self.data_dir.join("config.json")
    }

    fn change_config_path(&self) -> PathBuf {
        self.data_dir.join("config-change.json")
    }
}

fn is_authorized(expected_token: &str, headers: &HeaderMap, query: &HashMap<String, String>) -> bool {
    if expected_token.is_empty() {
        return true;
    }
    let bearer = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer ").or_else(|| s.strip_prefix("bearer ")))
        .map(str::trim);
    let api_hdr = headers
        .get("x-api-token")
        .and_then(|v| v.to_str().ok())
        .map(str::trim);
    let q_tok = query.get("token").map(|s| s.trim());

    let candidate = bearer.or(api_hdr).or(q_tok).unwrap_or("");
    if candidate.is_empty() {
        return false;
    }
    let cand_hash = Sha256::digest(candidate.as_bytes());
    let exp_hash = Sha256::digest(expected_token.as_bytes());
    bool::from(cand_hash.as_slice().ct_eq(exp_hash.as_slice()))
}

async fn security_headers_middleware(req: Request<axum::body::Body>, next: Next) -> Response {
    let mut resp = next.run(req).await;
    let headers = resp.headers_mut();
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-store"),
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'self'; img-src 'self' data:; style-src 'self' 'unsafe-inline'; script-src 'self' 'unsafe-inline'",
        ),
    );
    resp
}

pub fn build_router(state: Arc<WebAppState>) -> Router {
    Router::new()
        .route("/", get(get_index))
        .route("/api/status", get(get_status))
        .route("/api/switched", get(get_switched))
        .route("/api/screenshot.png", get(get_screenshot))
        .route("/api/action", post(post_action))
        .route("/api/cookies", post(post_cookies))
        .route("/api/links", post(post_links))
        .route("/api/change-config", post(post_change_config))
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .layer(middleware::from_fn(security_headers_middleware))
        .with_state(state)
}

async fn get_index() -> Html<&'static str> {
    Html(WEB_UI_HTML)
}

async fn get_status(
    State(state): State<Arc<WebAppState>>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    if !is_authorized(&state.token, &headers, &query) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "ok": false, "error": "unauthorized" })),
        )
            .into_response();
    }

    let cfg = match &state.manager {
        Some(m) => m.config_snapshot().await,
        None => load_app_config(&state.config_path()).unwrap_or_default(),
    };
    let config_summary = json!({
        "device_name": cfg.device_name,
        "download_hub_sync": cfg.download_hub_sync,
        "server_hop_on_disconnect": cfg.server_hop_on_disconnect,
        "error_264_action": cfg.error_264_action,
        "sort_tabs": cfg.sort_tabs,
        "sort_tabs_mode": cfg.sort_tabs_mode,
        "tiny_sort_tabs": cfg.tiny_sort_tabs,
        "sort_tabs_interval_seconds": cfg.sort_tabs_interval_seconds,
    });
    let system = {
        let mut sampler = state.cpu_sampler.lock().expect("cpu sampler lock");
        collect_system_metrics(&mut sampler)
    };
    let change_config = load_change_config(&state.change_config_path());

    if let Some(ref mgr) = state.manager {
        let instances = mgr.snapshot().await;
        let logs: Vec<String> = mgr
            .recent_logs(40)
            .await
            .into_iter()
            .map(|l| mask_secrets(&l))
            .collect();
        return Json(json!({
            "ok": true,
            "daemon_alive": true,
            "instances": instances,
            "counts": state.store.counts(),
            "switched": state.store.switched_counts(),
            "system": system,
            "logs": logs,
            "change_config": change_config,
            "config_summary": config_summary,
        }))
        .into_response();
    }

    if let Ok(ipc_res) =
        send_ipc_command(&state.ipc_sock, "status", json!({}), Duration::from_millis(1200)).await
    {
        return Json(json!({
            "ok": true,
            "daemon_alive": true,
            "instances": ipc_res.get("instances").cloned().unwrap_or_else(|| json!([])),
            "counts": state.store.counts(),
            "switched": state.store.switched_counts(),
            "system": system,
            "logs": ipc_res.get("logs").cloned().unwrap_or_else(|| json!([])),
            "change_config": change_config,
            "config_summary": config_summary,
        }))
        .into_response();
    }

    let assigned = state.store.all_assigned();
    let offline_rows: Vec<Value> = cfg
        .instances
        .iter()
        .map(|i| {
            let uname = assigned
                .get(&i.name)
                .and_then(|a| a.username.clone())
                .unwrap_or_else(|| "-".to_string());
            json!({
                "name": i.name,
                "package": i.package,
                "profile_name": i.profile,
                "username": uname,
                "status": if i.enabled { "IDLE" } else { "STOPPED" },
                "rejoin_count": 0,
                "rotate_count": 0,
                "last_event": i.target,
            })
        })
        .collect();

    Json(json!({
        "ok": true,
        "daemon_alive": false,
        "instances": offline_rows,
        "counts": state.store.counts(),
        "switched": state.store.switched_counts(),
        "system": system,
        "logs": [],
        "change_config": change_config,
        "config_summary": config_summary,
    }))
    .into_response()
}

async fn get_switched(
    State(state): State<Arc<WebAppState>>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    if !is_authorized(&state.token, &headers, &query) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "ok": false, "error": "unauthorized" })),
        )
            .into_response();
    }
    Json(json!({
        "ok": true,
        "counts": state.store.switched_counts(),
        "items": state.store.switched_preview(50),
    }))
    .into_response()
}

async fn get_screenshot(
    State(state): State<Arc<WebAppState>>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    if !is_authorized(&state.token, &headers, &query) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "ok": false, "error": "unauthorized" })),
        )
            .into_response();
    }
    let tmp = state.data_dir.join(".tmp/web_screen.png");
    let res = capture_screenshot(&tmp).await;
    let _ = fs::remove_file(&tmp);
    match res {
        Ok(bytes) => ([(header::CONTENT_TYPE, "image/png")], bytes).into_response(),
        Err(_) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "ok": false, "error": "screenshot_unavailable" })),
        )
            .into_response(),
    }
}

#[derive(Debug, Deserialize)]
struct ActionBody {
    action: String,
    #[serde(default)]
    instance: String,
    #[serde(default)]
    mode: Option<String>,
    #[serde(default)]
    sort_tabs: Option<bool>,
}

async fn post_action(
    State(state): State<Arc<WebAppState>>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
    Json(body): Json<ActionBody>,
) -> Response {
    if !is_authorized(&state.token, &headers, &query) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "ok": false, "error": "unauthorized" })),
        )
            .into_response();
    }
    let cfg = match &state.manager {
        Some(m) => m.config_snapshot().await,
        None => load_app_config(&state.config_path()).unwrap_or_default(),
    };
    let pkgs: Vec<String> = cfg.instances.iter().map(|i| i.package.clone()).collect();

    let result = match body.action.trim() {
        "rejoin_instance" => {
            let inst = if body.instance.trim().is_empty() {
                "all"
            } else {
                body.instance.trim()
            };
            if let Some(ref mgr) = state.manager {
                let ok = mgr.force_rejoin(inst, "web_rejoin").await;
                json!({ "ok": ok, "action": "rejoin_instance", "instance": inst })
            } else {
                match send_ipc_command(
                    &state.ipc_sock,
                    "rejoin",
                    json!({ "instance": inst, "reason": "web_rejoin" }),
                    Duration::from_secs(3),
                )
                .await
                {
                    Ok(v) => json!({ "ok": true, "result": v }),
                    Err(e) => json!({ "ok": false, "error": e }),
                }
            }
        }
        "rotate_instance" => {
            let inst = body.instance.trim();
            if let Some(ref mgr) = state.manager {
                let ok = mgr.force_rotate(inst, "web_rotate").await;
                json!({ "ok": ok, "action": "rotate_instance", "instance": inst })
            } else {
                match send_ipc_command(
                    &state.ipc_sock,
                    "rotate",
                    json!({ "instance": inst, "reason": "web_rotate" }),
                    Duration::from_secs(3),
                )
                .await
                {
                    Ok(v) => json!({ "ok": true, "result": v }),
                    Err(e) => json!({ "ok": false, "error": e }),
                }
            }
        }
        "stop_instance" => {
            let pkg = cfg
                .instances
                .iter()
                .find(|i| i.name == body.instance.trim() || i.package == body.instance.trim())
                .map(|i| i.package.clone());
            match pkg {
                Some(p) => match force_stop(&p).await {
                    Ok(()) => json!({ "ok": true, "stopped": p }),
                    Err(e) => json!({ "ok": false, "error": e }),
                },
                None => json!({ "ok": false, "error": "instance_not_found" }),
            }
        }
        "sort_tabs" | "tiny_tabs" => {
            let mode = if body.action == "tiny_tabs" {
                LayoutMode::Tiny
            } else {
                LayoutMode::parse(body.mode.as_deref().unwrap_or(&cfg.sort_tabs_mode))
            };
            let resized = sort_roblox_tabs(&pkgs, mode).await;
            json!({ "ok": true, "resized": resized, "mode": mode.as_str() })
        }
        "set_tab_layout" => {
            let mode = LayoutMode::parse(body.mode.as_deref().unwrap_or(&cfg.sort_tabs_mode));
            let sort_on = body.sort_tabs.unwrap_or(true);
            if let Some(ref mgr) = state.manager {
                match mgr.set_tab_layout(sort_on, mode).await {
                    Ok(resized) => {
                        json!({ "ok": true, "sort_tabs": sort_on, "mode": mode.as_str(), "resized": resized })
                    }
                    Err(e) => json!({ "ok": false, "error": e }),
                }
            } else {
                let mut cur = load_app_config(&state.config_path()).unwrap_or_default();
                cur.sort_tabs = sort_on;
                cur.sort_tabs_mode = mode.as_str().to_string();
                cur.tiny_sort_tabs = mode == LayoutMode::Tiny;
                let _ = save_app_config(&state.config_path(), &cur);
                json!({ "ok": true, "sort_tabs": sort_on, "mode": mode.as_str() })
            }
        }
        "clean_ram" => {
            let ok = matches!(run_su("am kill-all", Duration::from_secs(12)).await, Ok((0, _, _)));
            json!({ "ok": ok })
        }
        "optimize_cloud" => {
            let rep = optimize_cloud_device(&pkgs).await;
            json!({ "ok": true, "result": rep })
        }
        "reload_config" => {
            if let Some(ref mgr) = state.manager {
                match mgr.reload_config().await {
                    Ok(n) => json!({ "ok": true, "instances": n }),
                    Err(e) => json!({ "ok": false, "error": e }),
                }
            } else {
                json!({ "ok": true })
            }
        }
        "sync_download" => {
            let hub = if cfg.download_hub_dir.is_empty() {
                PathBuf::from(DEFAULT_HUB_DIR)
            } else {
                PathBuf::from(&cfg.download_hub_dir)
            };
            let n = mirror_outputs_to_download(&state.store, &state.change_config_path(), &hub);
            json!({ "ok": true, "mirrored": n })
        }
        "webhook_test" => {
            if cfg.webhook.trim().is_empty() {
                json!({ "ok": false, "error": "webhook_not_configured" })
            } else {
                let client = match &state.manager {
                    Some(m) => Ok(m.client().clone()),
                    None => build_roblox_client(10),
                };
                match client {
                    Ok(c) => {
                        let payload = build_embed_payload(
                            "Rejoin RS Webhook Test",
                            "Triggered from Rejoin RS v5.0 Web Control Panel.",
                            0x57F287,
                        );
                        match send_discord_webhook(&c, &cfg.webhook, &payload, None).await {
                            Ok(()) => json!({ "ok": true }),
                            Err(e) => json!({ "ok": false, "error": e }),
                        }
                    }
                    Err(e) => json!({ "ok": false, "error": e }),
                }
            }
        }
        other => json!({ "ok": false, "error": format!("unknown_action:{other}") }),
    };

    let status = if result.get("ok").and_then(Value::as_bool) == Some(true) {
        StatusCode::OK
    } else {
        StatusCode::BAD_REQUEST
    };
    (status, Json(result)).into_response()
}

#[derive(Debug, Deserialize)]
struct CookiesBody {
    #[serde(default)]
    text: String,
    #[serde(default)]
    prune: bool,
}

async fn post_cookies(
    State(state): State<Arc<WebAppState>>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
    Json(body): Json<CookiesBody>,
) -> Response {
    if !is_authorized(&state.token, &headers, &query) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "ok": false, "error": "unauthorized" })),
        )
            .into_response();
    }
    let added = match state.store.add_cookies(&body.text) {
        Ok(n) => n,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "ok": false, "error": e })),
            )
                .into_response()
        }
    };
    let pruned = if body.prune {
        state.store.prune_invalid_cookies().ok()
    } else {
        None
    };
    Json(json!({
        "ok": true,
        "added": added,
        "pruned": pruned,
        "counts": state.store.counts(),
    }))
    .into_response()
}

#[derive(Debug, Deserialize)]
struct LinksBody {
    #[serde(default)]
    instance: String,
    #[serde(default)]
    target: String,
}

async fn post_links(
    State(state): State<Arc<WebAppState>>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
    Json(body): Json<LinksBody>,
) -> Response {
    if !is_authorized(&state.token, &headers, &query) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "ok": false, "error": "unauthorized" })),
        )
            .into_response();
    }
    let inst = if body.instance.trim().is_empty() {
        "all"
    } else {
        body.instance.trim()
    };
    if let Some(ref mgr) = state.manager {
        return match mgr.set_links(inst, &body.target).await {
            Ok(updated) => Json(json!({ "ok": true, "updated": updated })).into_response(),
            Err(e) => (
                StatusCode::BAD_REQUEST,
                Json(json!({ "ok": false, "error": e })),
            )
                .into_response(),
        };
    }

    let mut cfg = load_app_config(&state.config_path()).unwrap_or_default();
    let mut updated = 0usize;
    for row in &mut cfg.instances {
        if inst == "all" || row.name == inst || row.package == inst {
            row.target = body.target.trim().to_string();
            updated += 1;
        }
    }
    if let Err(e) = save_app_config(&state.config_path(), &cfg) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response();
    }
    Json(json!({ "ok": true, "updated": updated })).into_response()
}

async fn post_change_config(
    State(state): State<Arc<WebAppState>>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
    Json(body): Json<ChangeConfig>,
) -> Response {
    if !is_authorized(&state.token, &headers, &query) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "ok": false, "error": "unauthorized" })),
        )
            .into_response();
    }
    if let Err(e) = save_change_config(&state.change_config_path(), &body) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response();
    }
    Json(json!({ "ok": true, "change_config": body })).into_response()
}

pub async fn serve_web_panel(
    host: &str,
    port: u16,
    state: Arc<WebAppState>,
) -> Result<(), String> {
    let addr: SocketAddr = format!("{host}:{port}")
        .parse()
        .map_err(|e| format!("invalid_web_bind: {e}"))?;
    let listener = TcpListener::bind(addr)
        .await
        .map_err(|e| format!("web_bind_failed: {e}"))?;
    let app = build_router(state);
    axum::serve(listener, app)
        .await
        .map_err(|e| format!("web_serve_failed: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use http::Method;
    use tempfile::TempDir;
    use tower::ServiceExt;

    #[tokio::test]
    async fn web_panel_auth_headers_cookies_and_change_config() {
        let dir = TempDir::new().expect("tempdir");
        let state = Arc::new(
            WebAppState::new(
                dir.path().to_path_buf(),
                dir.path().join("none.sock"),
                "s3cr3t-token".to_string(),
                None,
            )
            .expect("state"),
        );
        let app = build_router(state);

        // 1. Index serves HTML with security headers
        let res = app
            .clone()
            .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
            .await
            .expect("index");
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(
            res.headers().get(header::X_FRAME_OPTIONS).unwrap(),
            "DENY"
        );
        assert_eq!(
            res.headers().get(header::X_CONTENT_TYPE_OPTIONS).unwrap(),
            "nosniff"
        );

        // 2. /api/status rejects missing token
        let unauth = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/status")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .expect("unauth");
        assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

        // 3. /api/status succeeds with Bearer token
        let auth_ok = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/status")
                    .header(header::AUTHORIZATION, "Bearer s3cr3t-token")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .expect("auth");
        assert_eq!(auth_ok.status(), StatusCode::OK);

        // 4. POST /api/cookies adds cookie to store
        let add_req = Request::builder()
            .method(Method::POST)
            .uri("/api/cookies")
            .header(header::AUTHORIZATION, "Bearer s3cr3t-token")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                r#"{"text":"user1:pass1:_|WARNING:-DO-NOT-SHARE-THIS.--WEB_TEST_COOKIE_0000000001","prune":true}"#,
            ))
            .unwrap();
        let add_res = app.clone().oneshot(add_req).await.expect("post cookies");
        assert_eq!(add_res.status(), StatusCode::OK);

        // 5. POST /api/change-config saves Blox Fruits config
        let cc_req = Request::builder()
            .method(Method::POST)
            .uri("/api/change-config")
            .header(header::AUTHORIZATION, "Bearer s3cr3t-token")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"level":2550,"race_ver":"Cyborg V4","cursed_dual_katana":true}"#))
            .unwrap();
        let cc_res = app.oneshot(cc_req).await.expect("post change-config");
        assert_eq!(cc_res.status(), StatusCode::OK);
        let saved = load_change_config(&dir.path().join("config-change.json"));
        assert_eq!(saved.level, 2550);
        assert!(saved.cursed_dual_katana);
    }
}
