// path: crates/rj-ipc/src/client.rs
// context: Rust 2021 / rj-ipc / async Unix domain socket client / Rejoin RS v5.0

use serde_json::Value;
use std::path::Path;
use std::time::Duration;
use tokio::net::UnixStream;

pub async fn send_ipc_command(
    sock_path: &Path,
    cmd: &str,
    arguments: Value,
    timeout: Duration,
) -> Result<Value, String> {
    if cmd.trim().is_empty() {
        return Err("ipc_invalid_command".to_string());
    }
    if !arguments.is_object() {
        return Err("ipc_invalid_arguments".to_string());
    }

    let io_future = async {
        let mut stream = UnixStream::connect(sock_path)
            .await
            .map_err(|_| "ipc_unavailable".to_string())?;
        let req = serde_json::json!({ "cmd": cmd, "arguments": arguments });
        let bytes = serde_json::to_vec(&req).map_err(|e| e.to_string())?;
        crate::framing::write_frame(&mut stream, &bytes)
            .await
            .map_err(|e| e.to_string())?;
        let raw = crate::framing::read_frame(&mut stream)
            .await
            .map_err(|_| "ipc_empty_response".to_string())?;
        let resp: Value =
            serde_json::from_slice(&raw).map_err(|_| "ipc_response_invalid".to_string())?;
        if resp.get("ok").and_then(|v| v.as_bool()) == Some(false) {
            return Err(resp
                .get("error")
                .and_then(|v| v.as_str())
                .unwrap_or("ipc_command_failed")
                .to_string());
        }
        Ok(resp.get("result").cloned().unwrap_or(Value::Null))
    };

    tokio::time::timeout(timeout, io_future)
        .await
        .map_err(|_| "ipc_timeout".to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::spawn_ipc_server;
    use tempfile::TempDir;

    #[tokio::test]
    async fn unix_socket_server_client_roundtrip() {
        let dir = TempDir::new().expect("tempdir");
        let sock = dir.path().join("test.sock");
        let handle = spawn_ipc_server(&sock, |cmd, args| async move {
            match cmd.as_str() {
                "echo" => Ok(serde_json::json!({ "echoed": args })),
                _ => Err("unknown_cmd".to_string()),
            }
        })
        .expect("spawn server");

        let res = send_ipc_command(
            &sock,
            "echo",
            serde_json::json!({"n": 42}),
            Duration::from_secs(2),
        )
        .await
        .expect("echo ok");
        assert_eq!(res["echoed"]["n"], 42);

        let err = send_ipc_command(
            &sock,
            "nope",
            serde_json::json!({}),
            Duration::from_secs(2),
        )
        .await
        .expect_err("unknown cmd should error");
        assert_eq!(err, "unknown_cmd");

        handle.shutdown().await;
        assert!(!sock.exists());
    }
}
