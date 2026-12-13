//! One loaded profile: decides which regions to capture, reads them
//! (pixels, line OCR or readout OCR), evaluates the rules and logs alerts.
//! The host (ClientCapture, C++) only finds the window and supplies frames.

use std::collections::{BTreeMap, HashMap};
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::chat::{ChatLine, ChatReader};
use crate::image::Image;
use crate::layout::{ChatLocator, ChatVerdict, GridLocator};
use crate::ocr_engine::OcrEngine;
use crate::profile::{self, Profile, ReadMode};
use crate::region::{Grid, Rect, resolve};
use crate::rules::{Alert, Poll, Rule};

#[derive(Clone, Debug, Default)]
pub struct Options {
    pub ocr_engine: Option<String>,
    pub device: Option<String>,
    /// Run rules on regions marked "calibrated": false.
    pub allow_uncalibrated: bool,
    /// Where alerts.jsonl is written; None disables the log.
    pub state_dir: Option<PathBuf>,
}

impl Options {
    /// "ocr=ppocr-small;device=cpu;allow_uncalibrated=1;state_dir=state"
    pub fn parse(s: &str) -> Result<Self, String> {
        let mut o = Self::default();
        for part in s.split(';').map(str::trim).filter(|p| !p.is_empty()) {
            let (k, v) = part.split_once('=').ok_or_else(|| format!("bad option '{part}'"))?;
            match k.trim() {
                "ocr" => o.ocr_engine = Some(v.trim().into()),
                "device" => o.device = Some(v.trim().into()),
                "allow_uncalibrated" => o.allow_uncalibrated = matches!(v.trim(), "1" | "true" | "yes"),
                "state_dir" => o.state_dir = Some(v.trim().into()),
                other => return Err(format!("unknown option '{other}'")),
            }
        }
        Ok(o)
    }
}

#[derive(Debug, Default)]
pub struct StepOutput {
    pub alerts: Vec<Alert>,
    /// New lines this poll: (region, text).
    pub lines: Vec<(String, String)>,
    pub state: BTreeMap<String, String>,
    pub snapshot: Option<String>,
    pub errors: Vec<String>,
}

pub struct Engine {
    pub profile: Profile,
    pub warnings: Vec<String>,
    /// Regions to capture and how each is read.
    pub modes: BTreeMap<String, ReadMode>,
    ocr: Option<OcrEngine>,
    readers: HashMap<String, ChatReader>,
    grids: HashMap<String, (Grid, bool)>,
    rules: Vec<Rule>,
    frames: HashMap<String, Image>,
    alert_log: Option<PathBuf>,
    size_checked: bool,
    panel: crate::panel::Panel,
    health: HashMap<String, crate::health::Health>,
    /// Panels followed when moved (region `locate`), and the box each
    /// region was captured from this poll.
    grid_locators: HashMap<String, GridLocator>,
    chat_locators: HashMap<String, ChatLocator>,
    used: HashMap<String, Rect>,
}

const SEARCH_PREFIX: &str = "__locate.";

impl Engine {
    pub fn load(path: &Path, opts: &Options) -> Result<Self, String> {
        let profile::Loaded { mut profile, mut warnings } = profile::load(path)?;
        let mut specs = profile.rules.clone();

        // Rules on regions never measured for this layout stay off by
        // default: they would read the wrong pixels and fail silently.
        for r in specs.iter_mut().filter(|r| r.enabled) {
            let mut regions = vec![r.region.clone()];
            regions.extend(r.corroborate_region.clone());
            regions.extend(r.require_items_region.clone());
            let uncal: Vec<_> = regions.into_iter().filter(|g| profile.regions.get(g).is_some_and(|s| !s.calibrated)).collect();
            if !uncal.is_empty() && !opts.allow_uncalibrated {
                r.enabled = false;
                warnings.push(format!(
                    "rule '{}' disabled: region '{}' is not calibrated for this client layout (measure it, or allow_uncalibrated=1)",
                    r.name,
                    uncal.join("', '")
                ));
            }
        }

        let mut modes: BTreeMap<String, ReadMode> = BTreeMap::new();
        let mut want = |region: &str, mode: ReadMode, who: &str| -> Result<(), String> {
            match modes.insert(region.to_string(), mode) {
                Some(prev) if prev != mode && prev != ReadMode::Pixels && mode != ReadMode::Pixels => Err(format!(
                    "rule '{who}': region '{region}' is read both as {prev:?} and {mode:?}; split it into two regions"
                )),
                Some(prev) if mode == ReadMode::Pixels => {
                    modes.insert(region.to_string(), prev);
                    Ok(())
                }
                _ => Ok(()),
            }
        };
        for r in specs.iter().filter(|r| r.enabled) {
            want(&r.region, r.read_mode(), &r.name)?;
            if let Some(c) = &r.corroborate_region {
                want(c, ReadMode::Lines, &r.name)?;
            }
            if let Some(c) = &r.require_items_region {
                want(c, ReadMode::Pixels, &r.name)?;
            }
        }

        if profile.game == "runescape3" && profile.regions.get("runemetrics").is_some_and(|r| r.calibrated) {
            want("runemetrics", ReadMode::Text, "RuneMetrics")?;
        }
        let needs_ocr = modes.values().any(|m| *m != ReadMode::Pixels);
        let mut ocr = None;
        if needs_ocr {
            let engine = opts.ocr_engine.clone().unwrap_or_else(|| profile.ocr.engine.clone());
            let device = opts.device.clone().unwrap_or_else(|| profile.ocr.device.clone());
            match OcrEngine::open(&engine, &device) {
                Ok(e) => ocr = Some(e),
                Err(e) => {
                    // Keep the pixel rules running rather than nothing at all.
                    warnings.push(format!("OCR unavailable ({e}); text rules disabled"));
                    modes.clear();
                    for r in specs.iter_mut().filter(|r| r.enabled) {
                        if r.read_mode() != ReadMode::Pixels || r.corroborate_region.is_some() {
                            r.enabled = false;
                        } else {
                            modes.insert(r.region.clone(), ReadMode::Pixels);
                            if let Some(region) = &r.require_items_region {
                                modes.insert(region.clone(), ReadMode::Pixels);
                            }
                        }
                    }
                }
            }
        }

        let readers = modes.iter().filter(|(_, m)| **m == ReadMode::Lines).map(|(k, _)| (k.clone(), ChatReader::default())).collect();
        let grids: HashMap<String, (Grid, bool)> = profile.regions.iter().filter_map(|(k, r)| r.grid.map(|g| (k.clone(), (g, r.slot_guard)))).collect();
        let (mut grid_locators, mut chat_locators) = (HashMap::new(), HashMap::new());
        for (name, mode) in &modes {
            match profile.regions.get(name).and_then(|r| r.locate.as_deref()) {
                None => {}
                Some("grid") if grids.contains_key(name) => { grid_locators.insert(name.clone(), GridLocator::default()); }
                Some("chat") if *mode == ReadMode::Lines => { chat_locators.insert(name.clone(), ChatLocator::default()); }
                Some(other) => warnings.push(format!("region '{name}': locate '{other}' needs a grid (\"grid\") or line reading (\"chat\"); it stays at its profile position")),
            }
        }
        let alert_log = opts.state_dir.as_ref().map(|d| d.join("alerts.jsonl"));
        // Report effective, not merely configured, rule counts to the host.
        profile.rules.clone_from(&specs);
        let rules = specs.into_iter().map(Rule::new).collect();
        Ok(Self { profile, warnings, modes, ocr, readers, grids, rules, frames: HashMap::new(), alert_log, size_checked: false,
            panel: Default::default(), health: HashMap::new(), grid_locators, chat_locators, used: HashMap::new() })
    }

    /// Regions to capture this poll for a client of `w` x `h`.
    pub fn regions(&mut self, w: i32, h: i32) -> Vec<(String, Rect)> {
        if !self.size_checked {
            self.size_checked = true;
            if let Some([fw, fh]) = self.profile.fingerprint.client_size {
                if (fw, fh) != (w, h) {
                    self.warnings.push(format!(
                        "profile regions were measured on a {fw}x{fh} client; this one is {w}x{h} - anchored panels usually follow, but check with `ClientCapture shot`"
                    ));
                }
            }
        }
        let mut out = Vec::new();
        self.used.clear();
        for name in self.modes.keys() {
            let Some(spec) = self.profile.regions.get(name) else { continue };
            let home = resolve(spec, w, h);
            let rect = if self.profile.game == "runescape3" && name == "runemetrics" {
                let Some(r) = self.panel.region(w, h, home) else { continue };
                r
            } else if let Some(l) = self.grid_locators.get_mut(name) {
                let r = l.rect(w, h, home);
                if l.wants_search() {
                    out.push((format!("{SEARCH_PREFIX}{name}"), Rect { x: 0, y: 0, w, h }));
                }
                r
            } else if let Some(l) = self.chat_locators.get_mut(name) {
                l.rect(w, h, home)
            } else { home };
            self.used.insert(name.clone(), rect);
            out.push((name.clone(), rect));
        }
        out
    }

    pub fn set_frame(&mut self, region: &str, img: Image) {
        self.frames.insert(region.to_string(), img);
    }

    pub fn step(&mut self, now: f64) -> StepOutput {
        let mut out = StepOutput::default();
        let mut lines: HashMap<String, Vec<ChatLine>> = HashMap::new();
        let mut texts: HashMap<String, String> = HashMap::new();
        for (name, loc) in &mut self.grid_locators {
            let Some((grid, _)) = self.grids.get(name) else { continue };
            if let Some(full) = self.frames.remove(&format!("{SEARCH_PREFIX}{name}")) {
                if let Some(used) = self.used.get(name) {
                    loc.search(&full, grid, *used);
                }
                // The region frame came from the old box; read again next poll.
                self.frames.remove(name);
            } else if let Some(frame) = self.frames.get(name) {
                if !loc.verify(frame, grid) {
                    self.frames.remove(name);
                }
            }
            out.state.insert(format!("layout.{name}"), loc.status.clone());
        }
        for (region, mode) in &self.modes {
            if region == "runemetrics" && self.profile.game == "runescape3" {
                out.state.insert("panel.status".into(), "Searching".into());
                if let (Some(img), Some(ocr)) = (self.frames.get(region), self.ocr.as_ref()) {
                    match ocr.recognize(img) {
                        Ok(rows) => self.panel.observe(&rows, &mut out.state),
                        Err(_) => { self.panel.observe(&[], &mut out.state); out.state.insert("panel.status".into(), "OCR unavailable".into()); }
                    }
                }
                continue;
            }
            if let Some(frame) = self.frames.get(region) {
                if let Some(status) = self.health.entry(region.clone()).or_default().note(frame) {
                    out.state.insert(format!("health.{region}"), status.into());
                }
            }
            if *mode == ReadMode::Pixels {
                continue;
            }
            let (Some(img), Some(ocr)) = (self.frames.get(region), self.ocr.as_ref()) else { continue };
            match ocr.recognize(img) {
                Ok(ocr_lines) if *mode == ReadMode::Lines => {
                    if let (Some(loc), Some(used)) = (self.chat_locators.get_mut(region), self.used.get(region)) {
                        let verdict = loc.observe(&ocr_lines, *used);
                        out.state.insert(format!("layout.{region}"), loc.status.clone());
                        match verdict {
                            ChatVerdict::Use => {}
                            ChatVerdict::Skip => continue,
                            ChatVerdict::Moved => {
                                // New box: lines coming into view are history, not events.
                                self.readers.insert(region.clone(), ChatReader::default());
                                continue;
                            }
                        }
                    }
                    let fresh = self.readers.get_mut(region).map(|r| r.read(&ocr_lines)).unwrap_or_default();
                    out.lines.extend(fresh.iter().map(|l| (region.clone(), l.text.clone())));
                    lines.insert(region.clone(), fresh);
                }
                Ok(ocr_lines) => {
                    let text = ocr_lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join(" ");
                    out.state.insert(format!("text.{region}"), text.clone());
                    texts.insert(region.clone(), text);
                }
                Err(e) => out.errors.push(format!("OCR of '{region}': {e}")),
            }
        }
        let poll = Poll { now, frames: &self.frames, lines: &lines, texts: &texts, grids: &self.grids };
        out.state.insert("window".into(), "1".into());
        for rule in &mut self.rules {
            if let Some(a) = rule.eval(&poll, &mut out.state) {
                out.alerts.push(a);
            }
        }
        self.frames.clear();
        out.snapshot = self.snapshot(&out.state);
        if let Err(e) = self.log(&out.alerts, now) {
            out.errors.push(format!("alert log: {e}"));
        }
        out
    }

    fn snapshot(&self, state: &BTreeMap<String, String>) -> Option<String> {
        let spec = self.profile.snapshot.as_ref()?;
        let truthy = |src: &str| state.get(src).is_some_and(|v| !matches!(v.as_str(), "" | "0" | "0.0" | "false"));
        let mut parts: Vec<String> = spec.flags.iter().filter(|(_, src)| truthy(src)).map(|(n, _)| n.clone()).collect();
        parts.extend(spec.fields.iter().filter_map(|(n, src)| state.get(src).map(|v| format!("{n}={v}"))));
        Some(parts.join("|"))
    }

    fn log(&self, alerts: &[Alert], now: f64) -> std::io::Result<()> {
        let Some(path) = &self.alert_log else { return Ok(()) };
        if alerts.is_empty() {
            return Ok(());
        }
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
        let wall = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
        for a in alerts {
            let rec = serde_json::json!({
                "time": wall, "monotonic": now, "game": self.profile.game, "profile": self.profile.name,
                "rule": a.rule, "title": a.title, "body": a.body, "source_text": a.source_text,
            });
            writeln!(f, "{rec}")?;
        }
        Ok(())
    }
}
