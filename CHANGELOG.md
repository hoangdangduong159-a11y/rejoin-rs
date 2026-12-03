# Changelog

All notable changes to **Rejoin RS** are documented in this file.

## [5.0.0] - 2026-12-04

### Added
- Full native Rust multi-crate rewrite (`rj-platform`, `rj-ipc`, `rj-android`, `rj-roblox`, `rj-store`, `rj-engine`, `rj-web`, `bins/rejoin`) targeting AArch64 Android / Termux.
- Standalone `rustls` + `ring` WebPKI HTTPS client that operates reliably under Android root (`su -c`) without system CA bundles.
- 3-layer hybrid supervision engine combining Lua heartbeat JSON, batched native Roblox client log tailing (`264`, `267`, `268`, `273`, `277`, `279`, `524`, `529`, `id=17`), ANR window detection, and Presence API fallback.
- Chromium v14 SQLite `.ROBLOSECURITY` atomic injector with Global/VNG `appStorage.json` synchronization and `FileLock`-guarded cookie queue + SQLite credentials/leases/spool storage.
- Customizable profile rule engine (`stop > rotate > rejoin > notify`) and Blox Fruits `config-change.json` criteria matcher supporting both numeric tiers and named race values.
- Axum Web Control Panel (`:8787`) with constant-time Bearer token auth, security headers, live system telemetry, 4 freeform window layouts, live screenshot capture, cookie dropbox, bulk links, and config editor.
- Termux one-command installer (`setup.sh`) and comprehensive unit & integration test suite across all crates.
