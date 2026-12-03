// path: crates/rj-android/src/window.rs
// context: Rust 2021 / rj-android / freeform multi-window layout & Roblox launcher / Rejoin RS v5.0

use crate::su::{run_su, sh_quote};
use regex::Regex;
use rj_platform::validate::validate_package_name;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowBounds {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayoutMode {
    #[default]
    LeftToRight,
    HorizontalStrip,
    Grid,
    Tiny,
}

impl LayoutMode {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "horizontal_strip" | "strip" => Self::HorizontalStrip,
            "grid" => Self::Grid,
            "tiny" => Self::Tiny,
            _ => Self::LeftToRight,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::LeftToRight => "left_to_right",
            Self::HorizontalStrip => "horizontal_strip",
            Self::Grid => "grid",
            Self::Tiny => "tiny",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct DisplayMetrics {
    pub width: i32,
    pub height: i32,
    pub top_inset: i32,
    pub app_bottom: i32,
    pub min_size: i32,
}

impl Default for DisplayMetrics {
    fn default() -> Self {
        Self {
            width: 1080,
            height: 1920,
            top_inset: 48,
            app_bottom: 1872,
            min_size: 216,
        }
    }
}

/// Compute freeform window rectangles across all 4 layout strategies.
pub fn calculate_grid_positions(
    count: usize,
    width: i32,
    height: i32,
    top_inset: i32,
    min_size: i32,
    mode: LayoutMode,
) -> Vec<WindowBounds> {
    if count == 0 || width <= 0 || height <= top_inset {
        return Vec::new();
    }
    let usable_h = (height - top_inset).max(min_size);
    let min_sz = if mode == LayoutMode::Tiny {
        min_size.clamp(120, 180)
    } else {
        min_size.max(160)
    };
    let gap = 4;

    match mode {
        LayoutMode::Tiny => {
            let cols = (width / min_sz).max(1) as usize;
            let cols = cols.min(count.max(1));
            let rows = count.div_ceil(cols).max(1);
            let tile_w = (width / cols as i32).min(min_sz + 40).max(min_sz);
            let tile_h = (usable_h / rows as i32).min(min_sz + 40).max(min_sz);
            let mut rects = Vec::with_capacity(count);
            for idx in 0..count {
                let r = (idx / cols) as i32;
                let c = (idx % cols) as i32;
                let left = (c * tile_w + gap).min((width - min_sz).max(0));
                let top = (top_inset + r * tile_h + gap).min((height - min_sz).max(top_inset));
                let right = (left + tile_w - gap).min(width);
                let bottom = (top + tile_h - gap).min(height);
                rects.push(WindowBounds {
                    left,
                    top,
                    right: right.max(left + 1),
                    bottom: bottom.max(top + 1),
                });
            }
            rects
        }
        LayoutMode::HorizontalStrip => {
            let max_cols = (width / min_sz).max(1) as usize;
            if count <= max_cols {
                let cell_w = width / count as i32;
                let row_h = if width >= height {
                    usable_h
                } else {
                    ((usable_h as f64) * 0.52).round() as i32
                }
                .max(min_sz);
                let bottom = (top_inset + row_h).min(height);
                let mut rects = Vec::with_capacity(count);
                for idx in 0..count {
                    let i = idx as i32;
                    let left = i * cell_w + if idx > 0 { gap } else { 0 };
                    let mut right = if idx + 1 == count {
                        width
                    } else {
                        (i + 1) * cell_w - gap
                    };
                    if right - left < min_sz {
                        right = (left + min_sz).min(width);
                    }
                    rects.push(WindowBounds {
                        left,
                        top: top_inset,
                        right,
                        bottom,
                    });
                }
                return rects;
            }
            let tile_w = (width / count.min(3) as i32).max(min_sz);
            let tile_h = if width >= height {
                usable_h
            } else {
                ((usable_h as f64) * 0.52).round() as i32
            }
            .max(min_sz);
            let bottom = (top_inset + tile_h).min(height);
            let span_x = (width - tile_w).max(0);
            (0..count)
                .map(|idx| {
                    let left = if count > 1 {
                        ((idx as f64) * (span_x as f64) / ((count - 1) as f64)).round() as i32
                    } else {
                        0
                    };
                    WindowBounds {
                        left,
                        top: top_inset,
                        right: (left + tile_w).min(width),
                        bottom,
                    }
                })
                .collect()
        }
        LayoutMode::LeftToRight => {
            let max_cols = (width / min_sz).max(1) as usize;
            if count == 1 {
                if height > width {
                    let h1 = (((usable_h as f64) * 0.52).round() as i32).max(min_sz);
                    return vec![WindowBounds {
                        left: gap,
                        top: top_inset,
                        right: (width - gap).max(gap + min_sz),
                        bottom: (top_inset + h1).min(height),
                    }];
                }
                let w1 = (width / 2 - gap).max(min_sz);
                return vec![WindowBounds {
                    left: gap,
                    top: top_inset,
                    right: (gap + w1).min(width),
                    bottom: (height - gap).max(top_inset + min_sz),
                }];
            }
            let (cols, rows, eff_h) = if count == 2 && max_cols >= 2 {
                let h = if width >= height {
                    usable_h
                } else {
                    (((usable_h as f64) * 0.58).round() as i32).max(min_sz)
                };
                (2, 1, h)
            } else if count == 3 && max_cols >= 3 {
                let h = if width >= height {
                    usable_h
                } else {
                    (((usable_h as f64) * 0.52).round() as i32).max(min_sz)
                };
                (3, 1, h)
            } else if count == 4 {
                let c = if width >= height && max_cols >= 4 {
                    4
                } else {
                    max_cols.min(2)
                };
                (c, count.div_ceil(c).max(1), usable_h)
            } else {
                let c = count.min(max_cols).max(1);
                (c, count.div_ceil(c).max(1), usable_h)
            };

            if eff_h / rows as i32 >= min_sz {
                let cell_w = width / cols as i32;
                let cell_h = eff_h / rows as i32;
                let mut rects = Vec::with_capacity(count);
                for idx in 0..count {
                    let r = idx / cols;
                    let c = idx % cols;
                    let left = c as i32 * cell_w + if c > 0 { gap } else { 0 };
                    let top = top_inset + r as i32 * cell_h + if r > 0 { gap } else { 0 };
                    let mut right = if c + 1 == cols {
                        width
                    } else {
                        (c as i32 + 1) * cell_w - gap
                    };
                    let mut bottom = if r + 1 == rows {
                        top_inset + eff_h
                    } else {
                        top_inset + (r as i32 + 1) * cell_h - gap
                    };
                    if right - left < min_sz {
                        right = (left + min_sz).min(width);
                    }
                    if bottom - top < min_sz {
                        bottom = (top + min_sz).min(height);
                    }
                    rects.push(WindowBounds {
                        left,
                        top,
                        right,
                        bottom,
                    });
                }
                return rects;
            }

            let tile_w = (width / max_cols.clamp(1, 3) as i32).max(min_sz);
            let tile_h = (((usable_h as f64) * 0.45).round() as i32).max(min_sz);
            let span_x = (width - tile_w).max(0);
            let span_y = (usable_h - tile_h).max(0);
            let y_steps = count.clamp(1, 4);
            (0..count)
                .map(|idx| {
                    let frac = (idx as f64) / ((count - 1).max(1) as f64);
                    let left = (frac * span_x as f64).round() as i32;
                    let y_div = (y_steps - 1).max(1) as f64;
                    let top =
                        top_inset + (((idx % y_steps) as f64) * (span_y as f64) / y_div).round() as i32;
                    WindowBounds {
                        left,
                        top,
                        right: (left + tile_w).min(width),
                        bottom: (top + tile_h).min(height),
                    }
                })
                .collect()
        }
        LayoutMode::Grid => {
            let (cols, rows) = if count == 2 {
                if height > width {
                    (1, 2)
                } else {
                    (2, 1)
                }
            } else {
                let c = (count as f64).sqrt().ceil() as usize;
                let c = c.max(1);
                (c, count.div_ceil(c).max(1))
            };
            let cell_w = width / cols as i32;
            let cell_h = usable_h / rows as i32;
            let mut rects = Vec::with_capacity(count);
            for idx in 0..count {
                let r = idx / cols;
                let c = idx % cols;
                let left = c as i32 * cell_w;
                let top = top_inset + r as i32 * cell_h;
                let right = if c + 1 == cols {
                    width
                } else {
                    (c as i32 + 1) * cell_w
                };
                let bottom = if r + 1 == rows {
                    height
                } else {
                    top_inset + (r as i32 + 1) * cell_h
                };
                rects.push(WindowBounds {
                    left,
                    top,
                    right,
                    bottom,
                });
            }
            rects
        }
    }
}

pub async fn get_display_metrics() -> DisplayMetrics {
    let mut metrics = DisplayMetrics::default();
    if let Ok((0, out, _)) = run_su("wm size", Duration::from_secs(5)).await {
        static SIZE_RE: OnceLock<Regex> = OnceLock::new();
        let re = SIZE_RE.get_or_init(|| Regex::new(r"(\d+)x(\d+)").expect("size regex"));
        if let Some(cap) = re.captures_iter(&out).last() {
            if let (Some(w), Some(h)) = (
                cap.get(1).and_then(|m| m.as_str().parse::<i32>().ok()),
                cap.get(2).and_then(|m| m.as_str().parse::<i32>().ok()),
            ) {
                metrics.width = w;
                metrics.height = h;
                metrics.app_bottom = (h - 48).max(metrics.min_size);
            }
        }
    }
    metrics
}

pub async fn ensure_freeform_support() {
    let _ = run_su(
        "settings put global enable_freeform_support 1; settings put global force_resizable_activities 1",
        Duration::from_secs(6),
    )
    .await;
}

pub async fn launch_roblox(
    package: &str,
    place_uri: &str,
    bounds: Option<WindowBounds>,
) -> Result<(), String> {
    let pkg = validate_package_name(package).map_err(str::to_string)?;
    let activity = format!("{pkg}/com.roblox.client.ActivityProtocolLaunch");
    let mut cmd = format!(
        "am start -n {} -a android.intent.action.VIEW -d {}",
        sh_quote(&activity),
        sh_quote(place_uri)
    );
    if bounds.is_some() {
        cmd.push_str(" --windowingMode 5");
    }
    let (rc, _, stderr) = run_su(&cmd, Duration::from_secs(12)).await?;
    if rc == 0 {
        Ok(())
    } else {
        Err(format!("launch_roblox_failed: {}", stderr.trim()))
    }
}

pub fn parse_task_ids_from_stack_list(raw: &str, packages: &[String]) -> HashMap<String, i32> {
    static TASK_RE: OnceLock<Regex> = OnceLock::new();
    let task_re =
        TASK_RE.get_or_init(|| Regex::new(r"taskId=(\d+):([A-Za-z0-9_.]+)/").expect("task regex"));
    let mut map = HashMap::new();
    for cap in task_re.captures_iter(raw) {
        let Some(tid) = cap.get(1).and_then(|m| m.as_str().parse::<i32>().ok()) else {
            continue;
        };
        let Some(pkg) = cap.get(2).map(|m| m.as_str()) else {
            continue;
        };
        if packages.iter().any(|p| p == pkg) {
            map.insert(pkg.to_string(), tid);
        }
    }
    map
}

pub async fn sort_roblox_tabs(packages: &[String], mode: LayoutMode) -> usize {
    let valid_pkgs: Vec<String> = packages
        .iter()
        .filter(|p| validate_package_name(p).is_ok())
        .cloned()
        .collect();
    if valid_pkgs.is_empty() {
        return 0;
    }
    ensure_freeform_support().await;
    let Ok((0, out, _)) = run_su("am stack list", Duration::from_secs(8)).await else {
        return 0;
    };
    let tasks = parse_task_ids_from_stack_list(&out, &valid_pkgs);
    let ordered: Vec<String> = valid_pkgs
        .into_iter()
        .filter(|p| tasks.contains_key(p))
        .collect();
    if ordered.is_empty() {
        return 0;
    }

    let metrics = get_display_metrics().await;
    let rects = calculate_grid_positions(
        ordered.len(),
        metrics.width,
        metrics.app_bottom,
        metrics.top_inset,
        metrics.min_size,
        mode,
    );
    let mut cmds = Vec::with_capacity(ordered.len());
    for (pkg, b) in ordered.iter().zip(rects.iter()) {
        if let Some(&tid) = tasks.get(pkg) {
            cmds.push(format!(
                "am task resizeable {tid} 2 >/dev/null 2>&1; \
                 cmd activity task set-windowing-mode {tid} 5 >/dev/null 2>&1; \
                 am task resize {tid} {} {} {} {} >/dev/null 2>&1 && echo RJ_OK_{tid}",
                b.left, b.top, b.right, b.bottom
            ));
        }
    }
    if cmds.is_empty() {
        return 0;
    }
    match run_su(&cmds.join("; "), Duration::from_secs(15)).await {
        Ok((_, stdout, _)) => stdout.matches("RJ_OK_").count(),
        Err(_) => 0,
    }
}

pub async fn remove_package_tasks(package: &str) -> bool {
    let Ok(pkg) = validate_package_name(package) else {
        return false;
    };
    let Ok((0, out, _)) = run_su("am stack list", Duration::from_secs(8)).await else {
        return false;
    };
    let tasks = parse_task_ids_from_stack_list(&out, &[pkg.to_string()]);
    if let Some(&tid) = tasks.get(pkg) {
        let cmd = format!("am stack remove {tid} >/dev/null 2>&1");
        return matches!(run_su(&cmd, Duration::from_secs(6)).await, Ok((0, _, _)));
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_positions_cover_all_four_modes_within_screen_bounds() {
        for mode in [
            LayoutMode::LeftToRight,
            LayoutMode::HorizontalStrip,
            LayoutMode::Grid,
            LayoutMode::Tiny,
        ] {
            for count in [1usize, 2, 3, 4, 6] {
                let rects = calculate_grid_positions(count, 1080, 1920, 48, 216, mode);
                assert_eq!(rects.len(), count, "mode={mode:?} count={count}");
                for r in rects {
                    assert!(r.left >= 0 && r.right <= 1080 && r.left < r.right);
                    assert!(r.top >= 48 && r.bottom <= 1920 && r.top < r.bottom);
                }
            }
        }
    }

    #[test]
    fn parses_task_ids_from_am_stack_list() {
        let sample = "  taskId=102:com.roblox.client/com.roblox.client.ActivityNativeMain bounds=[0,0][540,960]\n\
                      taskId=108:com.delta.clone1/com.roblox.client.ActivityNativeMain bounds=[540,0][1080,960]";
        let map = parse_task_ids_from_stack_list(
            sample,
            &[
                "com.roblox.client".to_string(),
                "com.delta.clone1".to_string(),
            ],
        );
        assert_eq!(map.get("com.roblox.client"), Some(&102));
        assert_eq!(map.get("com.delta.clone1"), Some(&108));
    }
}
