// path: crates/rj-store/src/rules.rs
// context: Rust 2021 / rj-store / Blox Fruits criteria, custom triggers & profile rule engine / Rejoin RS v5.0

use crate::store::sanitize_category;
use regex::Regex;
use rj_platform::flock::atomic_write;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::sync::OnceLock;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RaceRequirement {
    Numeric(u8),
    Named(String),
}

impl Default for RaceRequirement {
    fn default() -> Self {
        Self::Numeric(0)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ChangeConfig {
    pub level: u64,
    pub beli: u64,
    pub fragment: u64,
    #[serde(rename = "bounty/honor")]
    pub bounty_honor: u64,
    pub tier: u64,
    pub race_ver: RaceRequirement,
    pub pull_level: bool,
    pub god_human: bool,
    pub sanguine_art: bool,
    pub cursed_dual_katana: bool,
    pub true_triple_katana: bool,
    pub shark_anchor: bool,
    pub skull_guitar: bool,
    pub mirror_fractal: bool,
    pub valkyrie_helm: bool,
}

pub fn load_change_config(path: &Path) -> ChangeConfig {
    fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str::<ChangeConfig>(&raw).ok())
        .unwrap_or_default()
}

pub fn save_change_config(path: &Path, cfg: &ChangeConfig) -> Result<(), String> {
    let body = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    atomic_write(path, body.as_bytes(), 0o644).map_err(|e| e.to_string())
}

fn lookup_info<'a>(info: &'a serde_json::Map<String, Value>, aliases: &[&str]) -> Option<&'a Value> {
    for (k, v) in info {
        let low = k.to_ascii_lowercase();
        if aliases.iter().any(|a| *a == low) {
            return Some(v);
        }
    }
    None
}

fn value_as_f64(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
}

fn value_as_bool(v: &Value) -> bool {
    match v {
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|x| x != 0.0),
        Value::String(s) => matches!(
            s.trim().to_ascii_lowercase().as_str(),
            "true" | "1" | "yes" | "on"
        ),
        _ => false,
    }
}

fn extract_race_tier(v: &Value) -> Option<u8> {
    static TIER_RE: OnceLock<Regex> = OnceLock::new();
    match v {
        Value::Number(n) => n
            .as_u64()
            .and_then(|x| (1..=4).contains(&x).then_some(x as u8)),
        Value::String(s) => {
            let t = s.trim();
            if let Ok(n) = t.parse::<u8>() {
                return (1..=4).contains(&n).then_some(n);
            }
            let re = TIER_RE.get_or_init(|| Regex::new(r"(?i)\bv?([1-4])\b").expect("tier re"));
            re.captures(t)
                .and_then(|c| c.get(1))
                .and_then(|m| m.as_str().parse::<u8>().ok())
        }
        _ => None,
    }
}

/// Evaluates Blox Fruits `<User>-info.json` or heartbeat `stats` against `ChangeConfig`.
pub fn info_matches_change_config(info: &Value, cfg: &ChangeConfig) -> Option<Vec<String>> {
    let map = info.as_object()?;
    if map.is_empty() {
        return None;
    }

    let mut active = 0usize;
    let mut reasons = Vec::new();

    let int_checks: &[(&str, u64, &[&str])] = &[
        ("level", cfg.level, &["level"]),
        ("beli", cfg.beli, &["beli"]),
        ("fragment", cfg.fragment, &["fragment", "fragments"]),
        (
            "bounty/honor",
            cfg.bounty_honor,
            &["bounty/honor", "bounty", "honor"],
        ),
        ("tier", cfg.tier, &["tier"]),
    ];

    for (label, req, aliases) in int_checks {
        if *req > 0 {
            active += 1;
            let actual = lookup_info(map, aliases).and_then(value_as_f64)?;
            if actual < *req as f64 {
                return None;
            }
            reasons.push(format!("{label}>={req}"));
        }
    }

    let bool_checks: &[(&str, bool, &[&str])] = &[
        ("pull_level", cfg.pull_level, &["pull_level", "pull_lever", "pulllever"]),
        ("god_human", cfg.god_human, &["god_human", "godhuman"]),
        ("sanguine_art", cfg.sanguine_art, &["sanguine_art", "sanguineart"]),
        ("cursed_dual_katana", cfg.cursed_dual_katana, &["cursed_dual_katana", "cdk"]),
        ("true_triple_katana", cfg.true_triple_katana, &["true_triple_katana", "ttk"]),
        ("shark_anchor", cfg.shark_anchor, &["shark_anchor", "sharkanchor"]),
        ("skull_guitar", cfg.skull_guitar, &["skull_guitar", "skullguitar", "soul_guitar"]),
        ("mirror_fractal", cfg.mirror_fractal, &["mirror_fractal", "mirrorfractal"]),
        ("valkyrie_helm", cfg.valkyrie_helm, &["valkyrie_helm", "valkyriehelm"]),
    ];

    for (label, req, aliases) in bool_checks {
        if *req {
            active += 1;
            let ok = lookup_info(map, aliases).is_some_and(value_as_bool);
            if !ok {
                return None;
            }
            reasons.push((*label).to_string());
        }
    }

    match &cfg.race_ver {
        RaceRequirement::Numeric(0) => {}
        RaceRequirement::Numeric(req_tier) => {
            active += 1;
            let actual_tier = lookup_info(map, &["race_ver", "race"])
                .and_then(extract_race_tier)
                .or_else(|| lookup_info(map, &["tier"]).and_then(extract_race_tier))?;
            if actual_tier < *req_tier {
                return None;
            }
            reasons.push(format!("race_v>={req_tier}"));
        }
        RaceRequirement::Named(raw_req) if !raw_req.trim().is_empty() && raw_req.trim() != "0" => {
            active += 1;
            let req_str = raw_req.trim();
            let actual_val = lookup_info(map, &["race_ver", "race"])?;
            let actual_text = actual_val.as_str().unwrap_or_default().to_ascii_lowercase();
            let actual_tier = extract_race_tier(actual_val)
                .or_else(|| lookup_info(map, &["tier"]).and_then(extract_race_tier));

            static TIER_STRIP: OnceLock<Regex> = OnceLock::new();
            let strip_re =
                TIER_STRIP.get_or_init(|| Regex::new(r"(?i)\bv?[1-4]\b").expect("strip re"));
            let req_tier = extract_race_tier(&Value::String(req_str.to_string()));
            let req_name = strip_re.replace_all(req_str, "").trim().to_ascii_lowercase();

            if !req_name.is_empty() && !actual_text.contains(&req_name) {
                return None;
            }
            if let Some(rt) = req_tier {
                if actual_tier.is_none_or(|at| at < rt) {
                    return None;
                }
            }
            reasons.push(format!("race={req_str}"));
        }
        RaceRequirement::Named(_) => {}
    }

    if active == 0 {
        None
    } else {
        Some(reasons)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CustomTrigger {
    pub matched: bool,
    pub switch_type: String,
    pub reason: String,
}

/// Parses Workspace custom completion trigger file (`<User>.txt` or `<User>.json`).
pub fn parse_custom_change_trigger(text: &str) -> CustomTrigger {
    let raw = text.trim();
    if raw.is_empty() {
        return CustomTrigger::default();
    }
    if let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(raw) {
        let raw_type = obj.get("Type").or_else(|| obj.get("type"));
        let done_flag = obj
            .get("Completed")
            .or_else(|| obj.get("completed"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let st = obj
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        let type_str = raw_type.and_then(Value::as_str).unwrap_or("").trim();
        if !type_str.is_empty() || done_flag || st == "done" || st == "completed" {
            let sw = if type_str.is_empty() {
                String::new()
            } else {
                sanitize_category(type_str)
            };
            let reason = obj
                .get("Reason")
                .or_else(|| obj.get("reason"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
                .unwrap_or_else(|| {
                    if sw.is_empty() {
                        "Custom completed".to_string()
                    } else {
                        format!("Custom ({sw})")
                    }
                });
            return CustomTrigger {
                matched: true,
                switch_type: sw,
                reason,
            };
        }
        return CustomTrigger::default();
    }

    let first = raw.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    let low = first.to_ascii_lowercase();
    if let Some(rest) = low.strip_prefix("completed-") {
        let orig = &first[first.len() - rest.len()..];
        let sw = sanitize_category(orig);
        return CustomTrigger {
            matched: true,
            reason: format!("Custom ({sw})"),
            switch_type: sw,
        };
    }
    if matches!(low.as_str(), "completed" | "done" | "acc_ok") {
        return CustomTrigger {
            matched: true,
            switch_type: String::new(),
            reason: "Custom completed".to_string(),
        };
    }
    CustomTrigger::default()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleAction {
    Stop = 0,
    Rotate = 1,
    Rejoin = 2,
    Notify = 3,
}

impl RuleAction {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "stop" => Ok(Self::Stop),
            "rotate" => Ok(Self::Rotate),
            "rejoin" => Ok(Self::Rejoin),
            "notify" => Ok(Self::Notify),
            other => Err(format!("unsupported_rule_action:{other}")),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompiledRule {
    pub id: String,
    pub action: RuleAction,
    pub reason: String,
    pub when: Value,
}

#[derive(Debug, Clone, Default)]
pub struct RuleContext {
    pub hb: Value,
    pub account_state: String,
    pub elapsed_account_sec: f64,
    pub elapsed_session_sec: f64,
    pub consecutive_fails: u64,
    pub notified_rules: HashSet<String>,
}

fn parse_duration_seconds(val: &Value) -> Option<f64> {
    if let Some(num) = val.as_f64() {
        return Some(num * 60.0);
    }
    static DUR_RE: OnceLock<Regex> = OnceLock::new();
    let re = DUR_RE.get_or_init(|| Regex::new(r"(?i)^(\d+(?:\.\d+)?)\s*([smh]?)$").expect("dur re"));
    let s = val.as_str()?.trim();
    let cap = re.captures(s)?;
    let num: f64 = cap.get(1)?.as_str().parse().ok()?;
    let unit = cap.get(2).map(|m| m.as_str().to_ascii_lowercase()).unwrap_or_default();
    Some(match unit.as_str() {
        "s" => num,
        "h" => num * 3600.0,
        _ => num * 60.0,
    })
}

fn coerce_literal(raw: &str) -> Value {
    let s = raw.trim();
    if (s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')) {
        return Value::String(s[1..s.len() - 1].to_string());
    }
    if s.eq_ignore_ascii_case("true") {
        return Value::Bool(true);
    }
    if s.eq_ignore_ascii_case("false") {
        return Value::Bool(false);
    }
    if let Ok(i) = s.parse::<i64>() {
        return Value::from(i);
    }
    if let Ok(f) = s.parse::<f64>() {
        return Value::from(f);
    }
    Value::String(s.to_string())
}

fn compare_values(actual: Option<&Value>, op: &str, expected: &Value) -> bool {
    let Some(act) = actual else {
        return false;
    };
    if op == "~=" {
        let pat = expected.as_str().unwrap_or("");
        let target = act
            .as_str()
            .map(ToString::to_string)
            .unwrap_or_else(|| act.to_string());
        return Regex::new(&format!("(?i){pat}"))
            .map(|r| r.is_match(&target))
            .unwrap_or(false);
    }
    if expected.is_boolean() || act.is_boolean() {
        let ab = value_as_bool(act);
        let eb = value_as_bool(expected);
        return match op {
            "==" => ab == eb,
            "!=" => ab != eb,
            _ => false,
        };
    }
    if let (Some(an), Some(en)) = (value_as_f64(act), value_as_f64(expected)) {
        return match op {
            ">=" => an >= en,
            "<=" => an <= en,
            ">" => an > en,
            "<" => an < en,
            "==" => (an - en).abs() < f64::EPSILON,
            "!=" => (an - en).abs() >= f64::EPSILON,
            _ => false,
        };
    }
    let a_s = act.as_str().unwrap_or("");
    let e_s = expected.as_str().unwrap_or("");
    match op {
        "==" => a_s == e_s,
        "!=" => a_s != e_s,
        ">=" => a_s >= e_s,
        "<=" => a_s <= e_s,
        ">" => a_s > e_s,
        "<" => a_s < e_s,
        _ => false,
    }
}

pub fn parse_rule_shorthand(expr: &str, default_action: RuleAction) -> Result<CompiledRule, String> {
    static OP_RE: OnceLock<Regex> = OnceLock::new();
    let op_re = OP_RE.get_or_init(|| Regex::new(r"^(.+?)\s*(>=|<=|!=|==|~=|>|<)\s*(.+)$").expect("op re"));

    let mut text = expr.trim();
    let mut action = default_action;
    if let Some((lhs, rhs)) = text.split_once("->") {
        text = lhs.trim();
        action = RuleAction::parse(rhs)?;
    }

    if text.eq_ignore_ascii_case("kicked") {
        return Ok(CompiledRule {
            id: format!("sh:{expr}"),
            action,
            reason: text.to_string(),
            when: serde_json::json!({ "kicked": true }),
        });
    }

    let Some((prefix_raw, rest_raw)) = text.split_once(':') else {
        return Err(format!("invalid_rule_shorthand:{expr}"));
    };
    let prefix = prefix_raw.trim().to_ascii_lowercase();
    let rest = rest_raw.trim();

    let when = match prefix.as_str() {
        "status" => serde_json::json!({ "status": rest }),
        "account_state" => serde_json::json!({ "account_state": rest }),
        "kicked" => serde_json::json!({ "kicked": coerce_literal(rest) }),
        "elapsed_account" => serde_json::json!({ "elapsed_account": rest }),
        "elapsed_session" => serde_json::json!({ "elapsed_session": rest }),
        "rejoin_fails" => {
            if let Some(cap) = op_re.captures(&format!("_{rest}")) {
                let op = cap.get(2).map(|m| m.as_str()).unwrap_or(">=");
                let v = coerce_literal(cap.get(3).map(|m| m.as_str()).unwrap_or("1"));
                serde_json::json!({ "rejoin_fails": [op, v] })
            } else {
                serde_json::json!({ "rejoin_fails": [">=", coerce_literal(rest)] })
            }
        }
        "stat" => {
            if let Some(cap) = op_re.captures(rest) {
                let k = cap.get(1).map(|m| m.as_str().trim()).unwrap_or("");
                let op = cap.get(2).map(|m| m.as_str()).unwrap_or("==");
                let v = coerce_literal(cap.get(3).map(|m| m.as_str()).unwrap_or("true"));
                let mut m = HashMap::new();
                m.insert(k.to_string(), serde_json::json!([op, v]));
                serde_json::json!({ "stat": m })
            } else {
                let mut m = HashMap::new();
                m.insert(rest.to_string(), serde_json::json!(["==", true]));
                serde_json::json!({ "stat": m })
            }
        }
        _ => return Err(format!("unknown_rule_prefix:{prefix}")),
    };

    Ok(CompiledRule {
        id: format!("sh:{expr}"),
        action,
        reason: text.to_string(),
        when,
    })
}

fn eval_when(when: &Value, ctx: &RuleContext) -> bool {
    let Some(obj) = when.as_object() else {
        return false;
    };
    if obj.is_empty() {
        return false;
    }
    if let Some(all) = obj.get("all").and_then(Value::as_array) {
        return all.iter().all(|sub| eval_when(sub, ctx));
    }
    if let Some(any) = obj.get("any").and_then(Value::as_array) {
        return any.iter().any(|sub| eval_when(sub, ctx));
    }

    let stats = ctx.hb.get("stats").and_then(Value::as_object);
    for (k, expected) in obj {
        match k.as_str() {
            "status" => {
                let st = ctx.hb.get("status").and_then(Value::as_str).unwrap_or("");
                let exp = expected.as_str().unwrap_or("");
                if !st.eq_ignore_ascii_case(exp) {
                    return false;
                }
            }
            "account_state" => {
                let exp = expected.as_str().unwrap_or("");
                if !ctx.account_state.eq_ignore_ascii_case(exp) {
                    return false;
                }
            }
            "kicked" => {
                let is_kicked = ctx.hb.get("kicked").and_then(Value::as_bool).unwrap_or(false)
                    || ctx
                        .hb
                        .get("status")
                        .and_then(Value::as_str)
                        .is_some_and(|s| s.eq_ignore_ascii_case("kicked"));
                if let Some(exp_b) = expected.as_bool() {
                    if is_kicked != exp_b {
                        return false;
                    }
                } else {
                    let msg = ctx
                        .hb
                        .get("kickMsg")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    let sub = expected.as_str().unwrap_or("").to_ascii_lowercase();
                    if !is_kicked || !msg.contains(&sub) {
                        return false;
                    }
                }
            }
            "elapsed_account" => {
                let Some(limit) = parse_duration_seconds(expected) else {
                    return false;
                };
                if ctx.elapsed_account_sec < limit {
                    return false;
                }
            }
            "elapsed_session" => {
                let Some(limit) = parse_duration_seconds(expected) else {
                    return false;
                };
                if ctx.elapsed_session_sec < limit {
                    return false;
                }
            }
            "rejoin_fails" => {
                let (op, val) = normalize_cond(expected);
                if !compare_values(Some(&Value::from(ctx.consecutive_fails)), op, &val) {
                    return false;
                }
            }
            "stat" => {
                let Some(exp_stats) = expected.as_object() else {
                    return false;
                };
                let Some(actual_stats) = stats else {
                    return false;
                };
                for (sk, sv) in exp_stats {
                    let (op, val) = normalize_cond(sv);
                    if !compare_values(actual_stats.get(sk), op, &val) {
                        return false;
                    }
                }
            }
            _ => return false,
        }
    }
    true
}

fn normalize_cond(val: &Value) -> (&str, Value) {
    if let Some(arr) = val.as_array() {
        if arr.len() == 2 {
            if let Some(op) = arr[0].as_str() {
                return (op, arr[1].clone());
            }
        }
    }
    ("==", val.clone())
}

pub fn compile_rules(
    rotate_on: &[String],
    raw_rules: &[Value],
    max_rejoins_before_rotate: u64,
) -> Result<Vec<CompiledRule>, String> {
    let mut compiled = Vec::new();
    for item in rotate_on {
        if !item.trim().is_empty() {
            compiled.push(parse_rule_shorthand(item, RuleAction::Rotate)?);
        }
    }
    for (idx, item) in raw_rules.iter().enumerate() {
        if let Some(s) = item.as_str() {
            if !s.trim().is_empty() {
                compiled.push(parse_rule_shorthand(s, RuleAction::Rotate)?);
            }
        } else if let Some(obj) = item.as_object() {
            if let Some(when) = obj.get("when") {
                let act = RuleAction::parse(
                    obj.get("action")
                        .and_then(Value::as_str)
                        .unwrap_or("rotate"),
                )?;
                compiled.push(CompiledRule {
                    id: obj
                        .get("id")
                        .and_then(Value::as_str)
                        .map(ToString::to_string)
                        .unwrap_or_else(|| format!("rule_{idx}")),
                    action: act,
                    reason: obj
                        .get("reason")
                        .and_then(Value::as_str)
                        .map(ToString::to_string)
                        .unwrap_or_else(|| format!("rule_{idx}")),
                    when: when.clone(),
                });
            }
        }
    }
    if max_rejoins_before_rotate > 0 {
        compiled.push(CompiledRule {
            id: format!("__max_rejoins_{max_rejoins_before_rotate}"),
            action: RuleAction::Rotate,
            reason: format!("max_rejoins>={max_rejoins_before_rotate}"),
            when: serde_json::json!({ "rejoin_fails": [">=", max_rejoins_before_rotate] }),
        });
    }
    if !compiled
        .iter()
        .any(|r| r.when == serde_json::json!({ "status": "rejoin" }))
    {
        compiled.push(CompiledRule {
            id: "__builtin_status_rejoin".to_string(),
            action: RuleAction::Rejoin,
            reason: "lua_request_rejoin".to_string(),
            when: serde_json::json!({ "status": "rejoin" }),
        });
    }
    Ok(compiled)
}

pub fn evaluate_rules(rules: &[CompiledRule], ctx: &mut RuleContext) -> Option<(RuleAction, String)> {
    let mut matched: Vec<(RuleAction, usize, String)> = Vec::new();
    for (idx, rule) in rules.iter().enumerate() {
        if eval_when(&rule.when, ctx) {
            if rule.action == RuleAction::Notify && !ctx.notified_rules.insert(rule.id.clone()) {
                continue;
            }
            matched.push((rule.action, idx, rule.reason.clone()));
        }
    }
    matched.sort_by_key(|(act, idx, _)| (*act, *idx));
    matched.into_iter().next().map(|(act, _, r)| (act, r))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_blox_fruits_criteria_and_named_race_tier() {
        let cfg = ChangeConfig {
            level: 2550,
            cursed_dual_katana: true,
            race_ver: RaceRequirement::Named("Cyborg V4".to_string()),
            ..Default::default()
        };
        let info = serde_json::json!({
            "Level": 2600,
            "CDK": true,
            "Race": "Cyborg V4"
        });
        let matched = info_matches_change_config(&info, &cfg).expect("should match");
        assert_eq!(matched.len(), 3);

        let too_low = serde_json::json!({
            "Level": 2600,
            "CDK": true,
            "Race": "Cyborg V3"
        });
        assert!(info_matches_change_config(&too_low, &cfg).is_none());
    }

    #[test]
    fn custom_trigger_and_rule_priority_ordering() {
        let t = parse_custom_change_trigger(r#"{"Type":"CDK_Done","Completed":true,"Reason":"maxed"}"#);
        assert!(t.matched);
        assert_eq!(t.switch_type, "CDK_Done");

        let rules = compile_rules(
            &[
                "stat:level>=100 -> rotate".to_string(),
                "status:halt -> stop".to_string(),
                "kicked -> rejoin".to_string(),
            ],
            &[],
            0,
        )
        .expect("compile");

        let mut ctx = RuleContext {
            hb: serde_json::json!({
                "status": "halt",
                "kicked": true,
                "stats": { "level": 120 }
            }),
            ..Default::default()
        };
        let (act, _) = evaluate_rules(&rules, &mut ctx).expect("match");
        assert_eq!(act, RuleAction::Stop);
    }
}
