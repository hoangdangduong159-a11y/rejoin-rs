// path: crates/rj-store/src/hub.rs
// context: Rust 2021 / rj-store / /sdcard/Download hot-folder ingestion & output mirroring / Rejoin RS v5.0

use crate::line::parse_account_line;
use crate::rules::{load_change_config, save_change_config};
use crate::store::AccountStore;
use rj_platform::flock::{atomic_write, FileLock};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ImportSummary {
    pub cookies_added: usize,
    pub change_config_imported: bool,
    pub autoexec_copied: usize,
    pub workspace_copied: usize,
}

pub fn ensure_hub_dirs(hub_dir: &Path) -> bool {
    let Some(parent) = hub_dir.parent() else {
        return false;
    };
    if !parent.is_dir() {
        return false;
    }
    for sub in ["", "Autoexec", "Workspace", "switched"] {
        let dir = if sub.is_empty() {
            hub_dir.to_path_buf()
        } else {
            hub_dir.join(sub)
        };
        if fs::create_dir_all(&dir).is_err() {
            return false;
        }
    }
    true
}

/// Atomically ingests cookies dropped into Download/cookie.txt or hub inbox files.
pub fn ingest_hot_cookies(
    store: &AccountStore,
    download_dir: &Path,
    hub_dir: &Path,
) -> Result<usize, String> {
    let candidates = [
        download_dir.join("cookie.txt"),
        hub_dir.join("cookies_inbox.txt"),
        hub_dir.join("cookie.txt"),
    ];
    ingest_cookie_files(store, &candidates)
}

pub fn ingest_cookie_files(store: &AccountStore, files: &[PathBuf]) -> Result<usize, String> {
    let mut total_added = 0usize;
    for path in files {
        if !path.is_file() {
            continue;
        }
        let Ok(meta) = fs::metadata(path) else {
            continue;
        };
        if meta.len() == 0 {
            continue;
        }
        let lock_path = PathBuf::from(format!("{}.pool.lock", path.display()));
        let Ok(_guard) = FileLock::acquire_with_timeout(&lock_path, Duration::from_secs(5)) else {
            continue;
        };
        let Ok(raw) = fs::read_to_string(path) else {
            continue;
        };
        if !raw.lines().any(|l| parse_account_line(l).is_some()) {
            continue;
        }
        total_added += store.add_cookies(&raw)?;
        let _ = atomic_write(path, b"", 0o660);
    }
    Ok(total_added)
}

fn copy_if_changed(src: &Path, dst: &Path) -> bool {
    if !src.is_file() {
        return false;
    }
    let Ok(bytes) = fs::read(src) else {
        return false;
    };
    if dst.is_file() {
        if let Ok(existing) = fs::read(dst) {
            if existing == bytes {
                return false;
            }
        }
    }
    atomic_write(dst, &bytes, 0o660).is_ok()
}

/// Mirrors done.txt, dead.txt, config-change.json, and switched/*.txt into `hub_dir`.
pub fn mirror_outputs_to_download(
    store: &AccountStore,
    change_config_path: &Path,
    hub_dir: &Path,
) -> usize {
    if !ensure_hub_dirs(hub_dir) {
        return 0;
    }
    let mut copied = 0usize;
    let pairs = [
        (store.done_path(), hub_dir.join("done.txt")),
        (store.dead_path(), hub_dir.join("dead.txt")),
        (
            change_config_path.to_path_buf(),
            hub_dir.join("config-change.json"),
        ),
    ];
    for (src, dst) in pairs {
        if copy_if_changed(&src, &dst) {
            copied += 1;
        }
    }
    if let Ok(entries) = fs::read_dir(store.switched_dir()) {
        let dst_sw = hub_dir.join("switched");
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.ends_with(".txt") && copy_if_changed(&entry.path(), &dst_sw.join(&name)) {
                copied += 1;
            }
        }
    }
    copied
}

/// Generic importer for an external directory containing cookies, config-change.json, Autoexec/, and Workspace/.
pub fn import_external_folder(
    store: &AccountStore,
    from_dir: &Path,
    change_config_dst: &Path,
    shared_autoexec: &Path,
    shared_workspace: &Path,
) -> Result<ImportSummary, String> {
    let mut summary = ImportSummary::default();
    if !from_dir.is_dir() {
        return Err("import_source_not_found".to_string());
    }

    let cc_src = from_dir.join("config-change.json");
    if cc_src.is_file() {
        let parsed = load_change_config(&cc_src);
        save_change_config(change_config_dst, &parsed)?;
        summary.change_config_imported = true;
    }

    summary.cookies_added += ingest_cookie_files(
        store,
        &[from_dir.join("cookie.txt"), from_dir.join("cookies.txt")],
    )?;

    let ae_src = from_dir.join("Autoexec");
    if ae_src.is_dir() {
        fs::create_dir_all(shared_autoexec).map_err(|e| e.to_string())?;
        if let Ok(entries) = fs::read_dir(&ae_src) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if (name.ends_with(".lua") || name.ends_with(".luau") || name.ends_with(".lua.disabled"))
                    && name != "rejoin_heartbeat.lua"
                    && entry.path().is_file()
                    && copy_if_changed(&entry.path(), &shared_autoexec.join(&name))
                {
                    summary.autoexec_copied += 1;
                }
            }
        }
    }

    let ws_src = from_dir.join("Workspace");
    if ws_src.is_dir() {
        fs::create_dir_all(shared_workspace).map_err(|e| e.to_string())?;
        if let Ok(entries) = fs::read_dir(&ws_src) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if !name.ends_with(".lock")
                    && !name.ends_with(".log")
                    && !name.ends_with(".tmp")
                    && entry.path().is_file()
                    && copy_if_changed(&entry.path(), &shared_workspace.join(&name))
                {
                    summary.workspace_copied += 1;
                }
            }
        }
    }

    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn ingests_hot_cookies_and_mirrors_outputs() {
        let root = TempDir::new().expect("root");
        let dl = TempDir::new().expect("dl");
        let hub = dl.path().join("RejoinTool");
        let store = AccountStore::new(root.path().to_path_buf()).expect("store");

        let drop_file = dl.path().join("cookie.txt");
        fs::write(
            &drop_file,
            "bob:pass:_|WARNING:-DO-NOT-SHARE-THIS.--HOT_FOLDER_COOKIE_000000000001\n",
        )
        .expect("drop");

        let added = ingest_hot_cookies(&store, dl.path(), &hub).expect("ingest");
        assert_eq!(added, 1);
        assert_eq!(fs::read_to_string(&drop_file).expect("cleared"), "");

        store.record_done("bob", "ok").expect("done");
        let cc = root.path().join("config-change.json");
        save_change_config(&cc, &crate::rules::ChangeConfig::default()).expect("save cc");
        let mirrored = mirror_outputs_to_download(&store, &cc, &hub);
        assert!(mirrored >= 2);
        assert!(hub.join("done.txt").is_file());
        assert!(hub.join("config-change.json").is_file());
    }
}
