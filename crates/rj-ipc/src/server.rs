// path: crates/rj-ipc/src/server.rs
// context: Rust 2021 / rj-ipc / peer-verified Unix domain socket server / Rejoin RS v5.0

use serde_json::Value;
use std::fs;
use std::future::Future;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::watch;
use tokio::task::JoinHandle;

pub struct IpcServerHandle {
    sock_path: PathBuf,
    shutdown_tx: watch::Sender<bool>,
    task: Option<JoinHandle<()>>,
}

impl IpcServerHandle {
    pub fn sock_path(&self) -> &Path {
        &self.sock_path
    }

    pub async fn shutdown(mut self) {
        let _ = self.shutdown_tx.send(true);
        if let Some(handle) = self.task.take() {
            let _ = handle.await;
        }
        let _ = fs::remove_file(&self.sock_path);
    }
}

impl Drop for IpcServerHandle {
    fn drop(&mut self) {
        let _ = self.shutdown_tx.send(true);
        if let Some(handle) = self.task.take() {
            handle.abort();
        }
        let _ = fs::remove_file(&self.sock_path);
    }
}

fn peer_uid_allowed(stream: &UnixStream) -> bool {
    let Ok(cred) = stream.peer_cred() else {
        return false;
    };
    let my_uid = unsafe { libc::geteuid() };
    let peer_uid = cred.uid();
    peer_uid == 0 || peer_uid == my_uid
}

pub fn spawn_ipc_server<F, Fut>(sock_path: &Path, handler: F) -> io::Result<IpcServerHandle>
where
    F: Fn(String, Value) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Result<Value, String>> + Send,
{
    if let Some(parent) = sock_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    if sock_path.exists() {
        let _ = fs::remove_file(sock_path);
    }

    let listener = UnixListener::bind(sock_path)?;
    fs::set_permissions(sock_path, fs::Permissions::from_mode(0o600))?;

    let (shutdown_tx, mut shutdown_rx) = watch::channel(false);
    let handler = Arc::new(handler);
    let owned_path = sock_path.to_path_buf();

    let task = tokio::spawn(async move {
        loop {
            tokio::select! {
                changed = shutdown_rx.changed() => {
                    if changed.is_err() || *shutdown_rx.borrow() {
                        break;
                    }
                }
                accepted = listener.accept() => {
                    let Ok((mut stream, _)) = accepted else {
                        continue;
                    };
                    if !peer_uid_allowed(&stream) {
                        let _ = send_err(&mut stream, "ipc_peer_unauthorized").await;
                        continue;
                    }
                    let h = Arc::clone(&handler);
                    tokio::spawn(async move {
                        let Ok(raw) = crate::framing::read_frame(&mut stream).await else {
                            return;
                        };
                        let req: Value = match serde_json::from_slice::<Value>(&raw) {
                            Ok(v) if v.is_object() => v,
                            _ => {
                                let _ = send_err(&mut stream, "ipc_request_must_be_object").await;
                                return;
                            }
                        };
                        let cmd = req
                            .get("cmd")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .trim()
                            .to_string();
                        if cmd.is_empty() {
                            let _ = send_err(&mut stream, "ipc_invalid_command").await;
                            return;
                        }
                        let args = req
                            .get("arguments")
                            .cloned()
                            .unwrap_or_else(|| serde_json::json!({}));
                        if !args.is_object() {
                            let _ = send_err(&mut stream, "ipc_invalid_arguments").await;
                            return;
                        }
                        match h(cmd, args).await {
                            Ok(result) => {
                                let payload = serde_json::to_vec(
                                    &serde_json::json!({ "ok": true, "result": result }),
                                )
                                .unwrap_or_default();
                                let _ = crate::framing::write_frame(&mut stream, &payload).await;
                            }
                            Err(err) => {
                                let _ = send_err(&mut stream, &err).await;
                            }
                        }
                    });
                }
            }
        }
    });

    Ok(IpcServerHandle {
        sock_path: owned_path,
        shutdown_tx,
        task: Some(task),
    })
}

async fn send_err(stream: &mut UnixStream, err: &str) -> io::Result<()> {
    let payload = serde_json::to_vec(&serde_json::json!({ "ok": false, "error": err }))
        .unwrap_or_default();
    crate::framing::write_frame(stream, &payload).await
}
