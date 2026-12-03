// path: crates/rj-android/src/optimizer.rs
// context: Rust 2021 / rj-android / cloud-phone tuning, low-graphics XML & PNG screenshot / Rejoin RS v5.0

use crate::su::{run_su, sh_quote};
use regex::Regex;
use rj_platform::flock::atomic_write;
use rj_platform::validate::validate_package_name;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;
use std::sync::OnceLock;
use std::time::Duration;

const PNG_MAGIC: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CloudOptimizeReport {
    pub animations_disabled: bool,
    pub doze_whitelisted: usize,
    pub stay_awake_enabled: bool,
}

/// Updates Roblox `GlobalBasicSettings_13.xml` framerate cap and graphics quality fields.
pub fn patch_graphics_xml(xml_text: &str, fps_cap: u32, low_quality: bool) -> String {
    static FPS_RE: OnceLock<Regex> = OnceLock::new();
    static QUAL_RE: OnceLock<Regex> = OnceLock::new();
    static SAVED_RE: OnceLock<Regex> = OnceLock::new();

    let mut out = xml_text.to_string();
    if fps_cap > 0 {
        let re = FPS_RE.get_or_init(|| {
            Regex::new(r#"(<int name="FramerateCap">)-?\d+(</int>)"#).expect("fps regex")
        });
        out = re
            .replace_all(&out, format!("${{1}}{fps_cap}${{2}}"))
            .into_owned();
    }
    if low_quality {
        let qre = QUAL_RE.get_or_init(|| {
            Regex::new(r#"(<int name="GraphicsQualityLevel">)-?\d+(</int>)"#).expect("qual regex")
        });
        out = qre.replace_all(&out, "${1}1${2}").into_owned();
        let sre = SAVED_RE.get_or_init(|| {
            Regex::new(r#"(<token name="SavedQualityLevel">)-?\d+(</token>)"#).expect("saved re")
        });
        out = sre.replace_all(&out, "${1}1${2}").into_owned();
    }
    out
}

pub async fn apply_low_graphics(
    pkg: &str,
    fps_cap: u32,
    low_quality: bool,
    tmp_dir: &Path,
) -> Result<bool, String> {
    let pkg = validate_package_name(pkg).map_err(str::to_string)?;
    let gbs_dst = format!("/data/data/{pkg}/files/appData/GlobalBasicSettings_13.xml");
    let local = tmp_dir.join(format!("{pkg}_gbs.xml"));
    fs::create_dir_all(tmp_dir).map_err(|e| e.to_string())?;

    let pull = format!(
        "test -f {gbs} && cp {gbs} {loc} && chmod 666 {loc}",
        gbs = sh_quote(&gbs_dst),
        loc = sh_quote(&local.to_string_lossy())
    );
    let mut updated = false;
    if matches!(run_su(&pull, Duration::from_secs(8)).await, Ok((0, _, _))) && local.exists() {
        if let Ok(raw) = fs::read_to_string(&local) {
            let patched = patch_graphics_xml(&raw, fps_cap, low_quality);
            atomic_write(&local, patched.as_bytes(), 0o666).map_err(|e| e.to_string())?;
            let push = format!(
                "U=$(stat -c %u:%g /data/data/{pkg}) && cp {loc} {gbs} && chown $U {gbs} && chmod 660 {gbs} && restorecon {gbs} 2>/dev/null; true",
                loc = sh_quote(&local.to_string_lossy()),
                gbs = sh_quote(&gbs_dst)
            );
            if matches!(run_su(&push, Duration::from_secs(8)).await, Ok((0, _, _))) {
                updated = true;
            }
        }
        let _ = fs::remove_file(&local);
    }

    if fps_cap > 0 {
        let cas_dir = format!("/data/data/{pkg}/files/ClientSettings");
        let cas_path = format!("{cas_dir}/ClientAppSettings.json");
        let cas_local = tmp_dir.join(format!("{pkg}_cas.json"));
        let json = serde_json::json!({
            "DFIntTaskSchedulerTargetFps": fps_cap,
            "FFlagDebugGraphicsPreferOpenGLES": true
        });
        atomic_write(&cas_local, json.to_string().as_bytes(), 0o666).map_err(|e| e.to_string())?;
        let push_cas = format!(
            "U=$(stat -c %u:%g /data/data/{pkg}) && mkdir -p {dir} && cp {loc} {dst} && chown -R $U {dir} && chmod 660 {dst}",
            dir = sh_quote(&cas_dir),
            loc = sh_quote(&cas_local.to_string_lossy()),
            dst = sh_quote(&cas_path)
        );
        if matches!(
            run_su(&push_cas, Duration::from_secs(8)).await,
            Ok((0, _, _))
        ) {
            updated = true;
        }
        let _ = fs::remove_file(&cas_local);
    }
    Ok(updated)
}

pub async fn optimize_cloud_device(packages: &[String]) -> CloudOptimizeReport {
    let mut report = CloudOptimizeReport::default();
    let anim_cmd = "settings put global window_animation_scale 0; \
                    settings put global transition_animation_scale 0; \
                    settings put global animator_duration_scale 0";
    if matches!(
        run_su(anim_cmd, Duration::from_secs(8)).await,
        Ok((0, _, _))
    ) {
        report.animations_disabled = true;
    }

    if matches!(
        run_su("svc power stayon true", Duration::from_secs(5)).await,
        Ok((0, _, _))
    ) {
        report.stay_awake_enabled = true;
    }

    let mut targets = vec!["com.termux".to_string()];
    for pkg in packages {
        if validate_package_name(pkg).is_ok() && !targets.contains(pkg) {
            targets.push(pkg.clone());
        }
    }
    for pkg in targets {
        let cmd = format!("dumpsys deviceidle whitelist +{}", sh_quote(&pkg));
        if matches!(run_su(&cmd, Duration::from_secs(5)).await, Ok((0, _, _))) {
            report.doze_whitelisted += 1;
        }
    }
    report
}

pub fn is_valid_png(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    if meta.len() < 128 {
        return false;
    }
    let Ok(bytes) = fs::read(path) else {
        return false;
    };
    bytes.len() >= 8 && &bytes[..8] == PNG_MAGIC
}

pub async fn capture_screenshot(out_path: &Path) -> Result<Vec<u8>, String> {
    if let Some(parent) = out_path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let q_out = sh_quote(&out_path.to_string_lossy());
    let cmd = format!("/system/bin/screencap -p {q_out} && chmod 644 {q_out}");
    if matches!(run_su(&cmd, Duration::from_secs(12)).await, Ok((0, _, _)))
        && is_valid_png(out_path)
    {
        return fs::read(out_path).map_err(|e| e.to_string());
    }

    if let Ok((0, out_d, _)) = run_su(
        "/system/bin/dumpsys SurfaceFlinger --display-id",
        Duration::from_secs(8),
    )
    .await
    {
        static DISP_RE: OnceLock<Regex> = OnceLock::new();
        let re = DISP_RE.get_or_init(|| Regex::new(r"(?m)^Display\s+(\d+)\s+\(").expect("disp re"));
        for cap in re.captures_iter(&out_d) {
            if let Some(disp) = cap.get(1).map(|m| m.as_str()) {
                let dcmd =
                    format!("/system/bin/screencap -d {disp} -p {q_out} && chmod 644 {q_out}");
                if matches!(run_su(&dcmd, Duration::from_secs(12)).await, Ok((0, _, _)))
                    && is_valid_png(out_path)
                {
                    return fs::read(out_path).map_err(|e| e.to_string());
                }
            }
        }
    }
    Err("screenshot_unavailable".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patches_roblox_graphics_xml_fields() {
        let xml = r#"<roblox><int name="FramerateCap">60</int><int name="GraphicsQualityLevel">7</int><token name="SavedQualityLevel">7</token></roblox>"#;
        let out = patch_graphics_xml(xml, 15, true);
        assert!(out.contains(r#"<int name="FramerateCap">15</int>"#));
        assert!(out.contains(r#"<int name="GraphicsQualityLevel">1</int>"#));
        assert!(out.contains(r#"<token name="SavedQualityLevel">1</token>"#));
    }
}
