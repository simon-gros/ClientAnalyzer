//! Profiles: game-agnostic JSON describing which window to watch, which
//! regions to read, and which rules turn readings into alerts. The format
//! is screen-watcher's (same rule kinds, same keys) generalised with:
//!   - `game` and a `window` matched by exe / class / title,
//!   - `extends`, so per-activity profiles share a game base file,
//!   - per-region `calibrated`, `slot_guard` and `read`,
//!   - `ocr` engine settings and an optional `snapshot` for ClientAnalyzer.
//! Keys starting with "_" are comments.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use regex::{Regex, RegexBuilder};
use serde::Deserialize;
use serde_json::{Map, Value};

use crate::region::RegionSpec;

#[derive(Clone, Debug, Default, Deserialize)]
pub struct WindowSpec {
    #[serde(default)]
    pub exe: String,
    #[serde(default)]
    pub class: String,
    #[serde(default)]
    pub title: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct OcrSpec {
    #[serde(default = "default_engine")]
    pub engine: String,
    #[serde(default = "default_device")]
    pub device: String,
}

impl Default for OcrSpec {
    fn default() -> Self {
        Self { engine: default_engine(), device: default_device() }
    }
}

fn default_engine() -> String {
    "ppocr-medium".into()
}
fn default_device() -> String {
    "gpu".into()
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Fingerprint {
    /// Client-area size the regions were measured on.
    #[serde(default)]
    pub client_size: Option<[i32; 2]>,
    #[serde(default)]
    pub last_validated: String,
}

/// `snapshot`: a ClientAnalyzer line built from rule state. `flags` are
/// bare fields included when their source is truthy; `fields` become
/// Name=value. Sources are "<rule>.<key>" or "window".
#[derive(Clone, Debug, Default, Deserialize)]
pub struct SnapshotSpec {
    #[serde(default)]
    pub flags: Vec<(String, String)>,
    #[serde(default)]
    pub fields: Vec<(String, String)>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct RuleSpec {
    pub name: String,
    pub kind: String,
    pub region: String,
    pub enabled: bool,
    pub message: String,
    pub alert_body: String,
    pub out_alert_body: String,
    pub cooldown: f64,
    pub sound: Option<String>,
    pub urgency: String,
    pub timeout_ms: u32,
    pub mask: Option<String>,
    // idle / change
    pub idle_seconds: f64,
    pub threshold: f64,
    // text
    pub pattern: Option<String>,
    pub suppress_pattern: Option<String>,
    pub ignore_pattern: Option<String>,
    pub item_pattern: Option<String>,
    /// ocr: publish "<rule>.remaining" counting down this long after a match.
    pub hold_seconds: f64,
    // inventory
    pub capacity: usize,
    pub lead_seconds: f64,
    pub warn_free: usize,
    pub min_occupancy: usize,
    pub cell_threshold: f64,
    pub mode: String,
    pub overflow_seconds: f64,
    pub log_occupancy: bool,
    // activity
    pub stop_seconds: f64,
    pub require_items_region: Option<String>,
    pub require_items_above: usize,
    // gauge / percent / total
    pub maximum: i64,
    pub warn_below: f64,
    pub warn_at: i64,
    pub warn_at_or_above: i64,
    pub column: usize,
    pub prime_on_start: bool,
    pub confirm_readings: u32,
    // supply / item_count / loot / item_drop
    pub item: String,
    pub trip_pattern: Option<String>,
    pub out_pattern: Option<String>,
    pub out_message: String,
    pub warn_streak: u32,
    pub min_blue: f64,
    pub min_red: f64,
    pub min_cover: f64,
    pub out_below: usize,
    pub confirm_seconds: f64,
    pub repeat_seconds: f64,
    // presence
    pub colour_lo: [u8; 3],
    pub colour_hi: [u8; 3],
    pub present_above: u32,
    /// presence: more matching pixels than this means something else covers the
    /// region (an open interface), so the poll counts as neither present nor absent. 0 = off.
    pub present_below: u32,
    pub absent_seconds: f64,
    /// presence: alert when the colour returns after an absence alert. Empty = off.
    pub resume_message: String,
    pub corroborate_region: Option<String>,
    pub corroborate_pattern: Option<String>,
    // stack
    pub stack_tolerance: u32,
    pub new_slot_only: bool,
    // counter / timer / total
    pub step: f64,
    pub milestone_message: String,
}

/// Defaults are screen-watcher's `Rule` dataclass defaults.
impl Default for RuleSpec {
    fn default() -> Self {
        Self {
            name: String::new(),
            kind: String::new(),
            region: String::new(),
            enabled: true,
            message: String::new(),
            alert_body: String::new(),
            out_alert_body: String::new(),
            cooldown: 120.0,
            sound: None,
            urgency: "normal".into(),
            timeout_ms: 8000,
            mask: None,
            idle_seconds: 45.0,
            threshold: 2.0,
            pattern: None,
            suppress_pattern: None,
            ignore_pattern: None,
            item_pattern: None,
            hold_seconds: 0.0,
            capacity: 28,
            lead_seconds: 90.0,
            warn_free: 3,
            min_occupancy: 0,
            cell_threshold: 8.0,
            mode: "lead".into(),
            overflow_seconds: 20.0,
            log_occupancy: true,
            stop_seconds: 25.0,
            require_items_region: None,
            require_items_above: 1,
            maximum: 0,
            warn_below: 2.0,
            warn_at: 0,
            warn_at_or_above: 0,
            column: 0,
            prime_on_start: false,
            confirm_readings: 2,
            item: "supplies".into(),
            trip_pattern: None,
            out_pattern: None,
            out_message: String::new(),
            warn_streak: 3,
            min_blue: 40.0,
            min_red: 0.0,
            min_cover: 0.30,
            out_below: 0,
            confirm_seconds: 6.0,
            repeat_seconds: 0.0,
            colour_lo: [150, 80, 0],
            colour_hi: [255, 200, 90],
            present_above: 200,
            present_below: 0,
            absent_seconds: 12.0,
            resume_message: String::new(),
            corroborate_region: None,
            corroborate_pattern: None,
            stack_tolerance: 3,
            new_slot_only: false,
            step: 1_000_000.0,
            milestone_message: "{total} reached.".into(),
        }
    }
}

pub const RULE_KINDS: &[&str] = &[
    "inventory", "activity", "item_count", "supply", "idle", "change", "ocr", "loot", "counter", "stack", "timer",
    "presence", "gauge", "percent", "total", "item_drop",
];

/// How a region's pixels are consumed, inferred from the rules using it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadMode {
    Pixels,
    /// Chat-like: OCR into lines, reported once each across polls.
    Lines,
    /// A readout (timer, gauge, total): OCR text every poll.
    Text,
}

impl RuleSpec {
    pub fn read_mode(&self) -> ReadMode {
        match self.kind.as_str() {
            "ocr" | "activity" | "supply" | "loot" | "counter" | "item_drop" => ReadMode::Lines,
            "timer" | "gauge" | "percent" | "total" => ReadMode::Text,
            _ => ReadMode::Pixels,
        }
    }
    pub fn needs_grid(&self) -> bool {
        matches!(self.kind.as_str(), "inventory" | "item_count" | "stack")
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct Profile {
    #[serde(default)]
    pub schema_version: u32,
    #[serde(default)]
    pub game: String,
    /// Activity name: skill, boss, quest... (screen-watcher's `skill`).
    #[serde(default, alias = "skill")]
    pub name: String,
    #[serde(default)]
    pub profile_type: String,
    #[serde(default)]
    pub window: WindowSpec,
    #[serde(default)]
    pub fingerprint: Fingerprint,
    #[serde(default = "default_interval")]
    pub interval: f64,
    #[serde(default)]
    pub ocr: OcrSpec,
    #[serde(default)]
    pub regions: BTreeMap<String, RegionSpec>,
    #[serde(default)]
    pub rules: Vec<RuleSpec>,
    #[serde(default)]
    pub snapshot: Option<SnapshotSpec>,
    #[serde(skip)]
    pub path: PathBuf,
}

fn default_interval() -> f64 {
    1.5
}

/// Deep-merge `over` onto `base`: objects merge key by key; `rules` arrays
/// merge by rule name (an override can change single keys or set
/// "enabled": false); anything else is replaced.
fn merge(base: &mut Value, over: Value) {
    match (base, over) {
        (Value::Object(b), Value::Object(o)) => {
            for (k, v) in o {
                if k == "rules" {
                    merge_rules(b.entry("rules").or_insert_with(|| Value::Array(vec![])), v);
                } else if k == "extends" {
                    continue;
                } else {
                    match b.get_mut(&k) {
                        Some(slot) if slot.is_object() && v.is_object() => merge(slot, v),
                        _ => {
                            b.insert(k, v);
                        }
                    }
                }
            }
        }
        (b, o) => *b = o,
    }
}

fn merge_rules(base: &mut Value, over: Value) {
    let (Value::Array(b), Value::Array(o)) = (base, over) else { return };
    for rule in o {
        let name = rule.get("name").and_then(Value::as_str).map(str::to_owned);
        match name.and_then(|n| b.iter_mut().find(|r| r.get("name").and_then(Value::as_str) == Some(&n))) {
            Some(existing) => merge(existing, rule),
            None => b.push(rule),
        }
    }
}

fn load_value(path: &Path, depth: usize) -> Result<Value, String> {
    if depth > 8 {
        return Err(format!("{}: `extends` chain too deep", path.display()));
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut v: Value = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    if let Some(parent) = v.get("extends").and_then(Value::as_str).map(str::to_owned) {
        let base_path = path.parent().unwrap_or(Path::new(".")).join(parent);
        let mut base = load_value(&base_path, depth + 1)?;
        if let Some(obj) = v.as_object_mut() {
            obj.remove("extends");
        }
        merge(&mut base, v);
        v = base;
    }
    Ok(v)
}

/// Drop "_comment" keys everywhere, so serde never sees them.
fn strip_comments(v: &mut Value) {
    match v {
        Value::Object(m) => {
            m.retain(|k, _| !k.starts_with('_'));
            m.values_mut().for_each(strip_comments);
        }
        Value::Array(a) => a.iter_mut().for_each(strip_comments),
        _ => {}
    }
}

/// Unknown rule keys are reported, not silently ignored: a typo such as
/// "stop_second" would otherwise quietly fall back to a default.
fn unknown_rule_keys(v: &Value) -> Vec<String> {
    let known: Map<String, Value> = match serde_json::to_value(RuleKeys::default()) {
        Ok(Value::Object(m)) => m,
        _ => Map::new(),
    };
    let mut out = Vec::new();
    for r in v.get("rules").and_then(Value::as_array).into_iter().flatten() {
        let name = r.get("name").and_then(Value::as_str).unwrap_or("?");
        for k in r.as_object().into_iter().flat_map(|m| m.keys()) {
            if !known.contains_key(k) {
                out.push(format!("rule '{name}': unknown key '{k}' (ignored)"));
            }
        }
    }
    out
}

/// Every RuleSpec key, for the unknown-key check.
#[derive(serde::Serialize, Default)]
struct RuleKeys {
    name: (), kind: (), region: (), enabled: (), message: (), alert_body: (), out_alert_body: (), cooldown: (),
    sound: (), urgency: (), timeout_ms: (), mask: (), idle_seconds: (), threshold: (), pattern: (),
    suppress_pattern: (), ignore_pattern: (), item_pattern: (), hold_seconds: (), capacity: (), lead_seconds: (),
    warn_free: (), min_occupancy: (), cell_threshold: (), mode: (), overflow_seconds: (), log_occupancy: (),
    stop_seconds: (), require_items_region: (), require_items_above: (), maximum: (), warn_below: (), warn_at: (),
    warn_at_or_above: (), column: (), prime_on_start: (), confirm_readings: (), item: (), trip_pattern: (),
    out_pattern: (), out_message: (), warn_streak: (), min_blue: (), min_red: (), min_cover: (), out_below: (),
    confirm_seconds: (), repeat_seconds: (), colour_lo: (), colour_hi: (), present_above: (), present_below: (), absent_seconds: (), resume_message: (),
    corroborate_region: (), corroborate_pattern: (), stack_tolerance: (), new_slot_only: (), step: (),
    milestone_message: (),
}

pub fn compile(pattern: &str) -> Result<Regex, String> {
    // screen-watcher matched every pattern with re.I
    RegexBuilder::new(pattern).case_insensitive(true).build().map_err(|e| e.to_string())
}

#[derive(Debug)]
pub struct Loaded {
    pub profile: Profile,
    pub warnings: Vec<String>,
}

pub fn load(path: &Path) -> Result<Loaded, String> {
    let mut v = load_value(path, 0)?;
    strip_comments(&mut v);
    let mut warnings = unknown_rule_keys(&v);
    let mut profile: Profile = serde_json::from_value(v).map_err(|e| format!("{}: {e}", path.display()))?;
    profile.path = path.to_path_buf();
    let errors = validate(&profile, &mut warnings);
    if !errors.is_empty() {
        return Err(format!("{}:\n  {}", path.display(), errors.join("\n  ")));
    }
    Ok(Loaded { profile, warnings })
}

/// Structural checks before any window is searched for (as screen-watcher).
fn validate(p: &Profile, warnings: &mut Vec<String>) -> Vec<String> {
    let mut errors = Vec::new();
    if p.window.exe.is_empty() && p.window.class.is_empty() && p.window.title.is_empty() {
        errors.push("window: give at least one of exe, class, title".into());
    }
    if !(0.05..=600.0).contains(&p.interval) {
        errors.push(format!("interval {} out of range (0.05-600 s)", p.interval));
    }
    for (name, r) in &p.regions {
        if name.is_empty() || name.chars().any(char::is_control) {
            errors.push("region names must be nonempty and contain no control characters".into());
        }
        if r.w <= 0 || r.h <= 0 {
            errors.push(format!("region '{name}': w and h must be positive"));
        }
        if let Some(g) = r.grid {
            if g.cols <= 0 || g.rows <= 0 || g.cell_w <= 0 || g.cell_h <= 0 {
                errors.push(format!("region '{name}': grid sizes must be positive"));
            } else if g.x0 + g.cols * g.cell_w > r.w + 1 || g.y0 + g.rows * g.cell_h > r.h + 1 {
                errors.push(format!("region '{name}': grid extends outside the region"));
            }
        }
    }
    let mut names = std::collections::HashSet::new();
    for r in &p.rules {
        let who = format!("rule '{}'", r.name);
        if r.name.is_empty() {
            errors.push("a rule has no name".into());
        } else if !names.insert(&r.name) {
            errors.push(format!("{who}: duplicate name"));
        }
        if !RULE_KINDS.contains(&r.kind.as_str()) {
            errors.push(format!("{who}: unknown kind '{}' (expected one of {})", r.kind, RULE_KINDS.join(", ")));
        }
        for (field, reg) in [("region", Some(&r.region)), ("corroborate_region", r.corroborate_region.as_ref()),
                             ("require_items_region", r.require_items_region.as_ref())] {
            if let Some(reg) = reg {
                match p.regions.get(reg) {
                    None => errors.push(format!("{who}: {field} '{reg}' is not defined")),
                    Some(spec) if field != "region" || !r.needs_grid() => {
                        if field == "require_items_region" && spec.grid.is_none() {
                            errors.push(format!("{who}: require_items_region '{reg}' has no grid"));
                        }
                    }
                    Some(spec) => {
                        if spec.grid.is_none() {
                            errors.push(format!("{who}: kind '{}' needs a grid on region '{reg}'", r.kind));
                        }
                    }
                }
            }
        }
        for (field, pat) in [("pattern", &r.pattern), ("suppress_pattern", &r.suppress_pattern),
                             ("ignore_pattern", &r.ignore_pattern), ("item_pattern", &r.item_pattern),
                             ("trip_pattern", &r.trip_pattern), ("out_pattern", &r.out_pattern),
                             ("corroborate_pattern", &r.corroborate_pattern)] {
            if let Some(pat) = pat {
                if let Err(e) = compile(pat) {
                    errors.push(format!("{who}: bad {field}: {e}"));
                }
            }
        }
        let needs_pattern = matches!(r.kind.as_str(), "ocr" | "activity" | "counter" | "supply");
        if needs_pattern && r.pattern.is_none() {
            errors.push(format!("{who}: kind '{}' needs a pattern", r.kind));
        }
        if matches!(r.kind.as_str(), "loot" | "item_drop") && r.item_pattern.is_none() {
            errors.push(format!("{who}: kind '{}' needs an item_pattern", r.kind));
        }
        if r.cooldown < 0.0 || r.step <= 0.0 {
            errors.push(format!("{who}: cooldown must be >= 0 and step > 0"));
        }
        if r.kind == "inventory" && !matches!(r.mode.as_str(), "lead" | "overflow") {
            errors.push(format!("{who}: mode must be 'lead' or 'overflow'"));
        }
        if r.mask.is_some() {
            warnings.push(format!("{who}: 'mask' is not supported yet; the whole region is compared"));
        }
    }
    errors
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(dir: &Path, name: &str, body: &str) -> PathBuf {
        let p = dir.join(name);
        std::fs::write(&p, body).unwrap();
        p
    }

    #[test]
    fn extends_merges_regions_and_rules_by_name() {
        let dir = std::env::temp_dir().join("clientcore_profile_test");
        std::fs::create_dir_all(dir.join("skills")).unwrap();
        write(&dir, "base.json", r#"{
            "game": "testgame", "window": {"exe": "game.exe"},
            "regions": {"chat": {"anchor": "bottom-left", "dx": 0, "dy": 0, "w": 100, "h": 50, "_note": "c"}},
            "rules": [{"name": "level_up", "kind": "ocr", "region": "chat", "pattern": "level"},
                      {"name": "noise", "kind": "ocr", "region": "chat", "pattern": "x"}]
        }"#);
        let p = write(&dir.join("skills"), "fish.json", r#"{
            "extends": "../base.json", "skill": "fishing", "profile_type": "skill",
            "rules": [{"name": "noise", "enabled": false},
                      {"name": "caught", "kind": "activity", "region": "chat", "pattern": "you catch", "stop_secs": 3}]
        }"#);
        let l = load(&p).unwrap();
        assert_eq!(l.profile.name, "fishing");
        assert_eq!(l.profile.game, "testgame");
        assert_eq!(l.profile.rules.len(), 3);
        assert!(!l.profile.rules.iter().find(|r| r.name == "noise").unwrap().enabled);
        assert_eq!(l.profile.rules[0].pattern.as_deref(), Some("level"));
        assert!(l.warnings.iter().any(|w| w.contains("stop_secs")), "typo reported: {:?}", l.warnings);
    }

    #[test]
    fn validation_catches_structural_errors() {
        let dir = std::env::temp_dir().join("clientcore_profile_test2");
        std::fs::create_dir_all(&dir).unwrap();
        let p = write(&dir, "bad.json", r#"{
            "window": {"exe": "g.exe"},
            "regions": {"pack": {"dx": 0, "dy": 0, "w": 10, "h": 10}},
            "rules": [{"name": "a", "kind": "inventory", "region": "pack"},
                      {"name": "b", "kind": "ocr", "region": "nope", "pattern": "("},
                      {"name": "c", "kind": "warp"}]
        }"#);
        let e = load(&p).unwrap_err();
        assert!(e.contains("needs a grid"), "{e}");
        assert!(e.contains("'nope' is not defined"), "{e}");
        assert!(e.contains("bad pattern"), "{e}");
        assert!(e.contains("unknown kind 'warp'"), "{e}");
    }
}
