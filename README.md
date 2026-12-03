# Rejoin RS v5.0

High-performance, standalone Rust multi-instance **Roblox Auto-Rejoin, Hybrid Monitor, Cookie Queue & Web Control Panel** for Android / Termux / Cloud Phones (UgPhone, Redfinger, VPhone, VMOS).

Zero external license servers. Zero Python runtime overhead. Native AArch64 binary built on an 8-crate Tokio workspace.

---

## Features

| Subsystem | Crate | Highlights |
|---|---|---|
| **Platform & Security** | `rj-platform` | RAII `flock` file locks, atomic writes, `/proc` CPU/RAM/RSS telemetry, automatic cookie & webhook redaction, strict package-name & SSRF validation. |
| **Unix Socket IPC** | `rj-ipc` | Big-endian length-prefixed framing (`2 MiB` cap), `0600` socket permissions, `SO_PEERCRED` UID verification, graceful shutdown. |
| **Android & Hybrid Log Engine** | `rj-android` | Safe root runner, Roblox/VNG/SameHWID clone detection, 4 freeform window layouts (`left_to_right`, `horizontal_strip`, `grid`, `tiny`), batched native Roblox log tail parser (`264`, `267`, `268`, `273`, `277`, `279`, `524`, `529`, `id=17`), ANR dialog detector, multi-executor Lua heartbeat deployer, cloud optimizer & PNG screenshot capture. |
| **Roblox & Cookie SQLite** | `rj-roblox` | Standalone `rustls` + `ring` WebPKI HTTPS client (works under Android `su -c`), Auth/Presence/Server-Hop APIs, Chromium v14 SQLite `.ROBLOSECURITY` atomic injector + VNG/Global `appStorage.json` sync, parallel cookie moderation validator, masked Discord embeds. |
| **Queue, Rules & Download Hub** | `rj-store` | `FileLock`-protected FIFO cookie queue + SQLite credentials/leases/spool, Blox Fruits `config-change.json` matcher (supports numeric tiers and named races like `"Cyborg V4"`), custom Workspace trigger parser, priority profile rule engine (`stop > rotate > rejoin > notify`), and `/storage/emulated/0/Download` hot-folder ingestion & output mirroring. |
| **Hybrid Monitor Engine** | `rj-engine` | 3-layer supervision (Lua heartbeat + native client log tail + Presence API fallback), cache-clear recovery on error `268`, cooldown/rotate on error `264`, optional Server-Hop avoiding active JobIds, periodic tab arrangement, and Discord status reporting. |
| **Web Control Panel (`:8787`)** | `rj-web` | Axum Dark Glass responsive dashboard & REST API with constant-time Bearer/`X-API-Token` auth, strict security headers (`CSP`, `X-Frame-Options: DENY`, `nosniff`), live CPU/RAM/Disk meters, 1-click Rejoin/Rotate/Stop, 4 layout chips, live screenshot, cookie dropbox, bulk links, and Blox Fruits config editor. |
| **CLI & Interactive Menu** | `bins/rejoin` | Single native `rejoin` binary with interactive menu, foreground runner, daemon IPC control, cookie validation, window arranger, and cloud-phone optimizer. |

---

## Quick Install (Termux)

```bash
bash <(curl -sL https://raw.githubusercontent.com/hoangdangduong159-a11y/rejoin-rs/main/setup.sh)
```

Or build from source:

```bash
git clone https://github.com/hoangdangduong159-a11y/rejoin-rs.git
cd rejoin-rs
cargo build --release --bin rejoin
```

---

## Common Commands

```bash
# Interactive terminal menu
rejoin-rs

# Detect installed Roblox/clone packages & sync into config.json
rejoin-rs detect --sync --target 2753915549

# Deploy multi-executor Lua heartbeat & anti-AFK script
rejoin-rs deploy-lua --fps 15

# Run hybrid monitor + Web Control Panel on http://127.0.0.1:8787
rejoin-rs run --web

# Run standalone Web Control Panel with Bearer token
rejoin-rs web --host 127.0.0.1 --port 8787 --token YOUR_SECRET

# Parallel cookie validation & cleanup
rejoin-rs cookies validate --clean

# Arrange clone windows (left_to_right | horizontal_strip | grid | tiny)
rejoin-rs tabs --mode left_to_right

# Cloud-phone optimization (disable animations, Doze whitelist, 15 FPS cap)
rejoin-rs optimize --cloud-tune --fps 15

# Hot-folder Download sync or external folder import
rejoin-rs hub sync
rejoin-rs hub import --from /storage/emulated/0/Download/Backup
```

---

## Testing & Quality Verification

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```
