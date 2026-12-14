//! Rule evaluation: screen-watcher's 16 rule kinds, game-agnostic. Each rule
//! reads one poll (`Poll`) and may return an `Alert`; it also publishes
//! "<rule>.<key>" state for snapshots. Line rules receive only lines that are
//! new this poll (the shared ChatReader primes on existing scrollback), which
//! replaces upstream's per-rule seen-sets.

use std::collections::{BTreeMap, HashMap};
use std::sync::LazyLock;

use regex::Regex;

use crate::chat::ChatLine;
use crate::image::Image;
use crate::pixels;
use crate::profile::{RuleSpec, compile};
use crate::region::Grid;
use crate::template::{Val, Vals, render, thousands};

/// Everything read this poll, keyed by region name.
pub struct Poll<'a> {
    pub now: f64,
    pub frames: &'a HashMap<String, Image>,
    pub lines: &'a HashMap<String, Vec<ChatLine>>,
    pub texts: &'a HashMap<String, String>,
    /// Region grids and whether the covered-slot guard applies.
    pub grids: &'a HashMap<String, (Grid, bool)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Alert {
    pub rule: String,
    pub title: String,
    pub body: String,
    pub urgency: String,
    pub sound: Option<String>,
    pub timeout_ms: u32,
    pub source_text: Option<String>,
}

#[derive(Default)]
struct Patterns {
    pattern: Option<Regex>,
    suppress: Option<Regex>,
    ignore: Option<Regex>,
    item: Option<Regex>,
    trip: Option<Regex>,
    out: Option<Regex>,
    corroborate: Option<Regex>,
}

#[derive(Default)]
struct State {
    last_fired: Option<f64>,
    disarmed: bool,
    primed: bool,
    last_frame: Option<Image>,
    last_change: f64,
    history: Vec<(f64, usize)>,
    full_since: Option<f64>,
    last_activity: Option<f64>,
    last_activity_source: Option<String>,
    streak: u32,
    low_streak: u32,
    high_streak: u32,
    last_reading: Option<i64>,
    level: &'static str,
    level_since: f64,
    counts: HashMap<String, u32>,
    stacks: Vec<u32>,
    pending_slots: Vec<usize>,
    pending_since: f64,
    pending_base: Vec<u32>,
    elapsed: i64,
    absent_since: Option<f64>,
    last_poll: Option<f64>,
    total: i64,
    milestone: i64,
    last_match: Option<f64>,
    matches: u64,
}

pub struct Rule {
    pub spec: RuleSpec,
    re: Patterns,
    st: State,
}

fn opt(p: &Option<String>) -> Option<Regex> {
    p.as_deref().and_then(|p| compile(p).ok()) // validated at load
}

static TIMER_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\d{1,2}):([0-5]\d):([0-5]\d)").unwrap());
static DROP_QTY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)receive[:;.]{0,2}\s*([\dIl|&SBOoZ]{1,5})\s*[xX\u{00bb}\u{00d7}*]").unwrap());

impl Rule {
    pub fn new(spec: RuleSpec) -> Self {
        let re = Patterns {
            pattern: opt(&spec.pattern),
            suppress: opt(&spec.suppress_pattern),
            ignore: opt(&spec.ignore_pattern),
            item: opt(&spec.item_pattern),
            trip: opt(&spec.trip_pattern),
            out: opt(&spec.out_pattern),
            corroborate: opt(&spec.corroborate_pattern),
        };
        Self { spec, re, st: State { level: "", ..Default::default() } }
    }

    fn ready(&self, now: f64) -> bool {
        self.st.last_fired.is_none_or(|t| now - t >= self.spec.cooldown)
    }

    fn armed(&self) -> bool {
        !self.st.disarmed
    }

    fn fire(&mut self, now: f64, body: String, source: Option<String>, template: Option<&str>, mut vals: Vals) -> Alert {
        self.st.last_fired = Some(now);
        let tpl = template.unwrap_or(&self.spec.alert_body);
        let mut rendered = body.clone();
        if !tpl.is_empty() {
            let line = source.clone().unwrap_or_else(|| body.clone());
            vals.entry("body".into()).or_insert(Val::Str(body.clone()));
            vals.entry("line".into()).or_insert(Val::Str(line.clone()));
            vals.entry("text".into()).or_insert(Val::Str(line));
            vals.entry("source_text".into()).or_insert(Val::Str(source.clone().unwrap_or_default()));
            match render(tpl, &vals) {
                Some(s) => rendered = s,
                None => eprintln!("rule '{}': invalid alert body template; using detector message", self.spec.name),
            }
        }
        Alert {
            rule: self.spec.name.clone(),
            title: if self.spec.message.is_empty() { self.spec.name.clone() } else { self.spec.message.clone() },
            body: rendered,
            urgency: self.spec.urgency.clone(),
            sound: self.spec.sound.clone(),
            timeout_ms: self.spec.timeout_ms,
            source_text: source,
        }
    }

    fn put(&self, out: &mut BTreeMap<String, String>, key: &str, v: impl ToString) {
        out.insert(format!("{}.{key}", self.spec.name), v.to_string());
    }

    /// The region's frame and grid, or None when missing or - with the
    /// slot guard on - when anything covers a slot this poll.
    fn grid_frame<'a>(&self, p: &'a Poll, region: &str, out: &mut BTreeMap<String, String>) -> Option<(&'a Image, Grid)> {
        let img = p.frames.get(region)?;
        let &(g, guard) = p.grids.get(region)?;
        let ok = !guard || pixels::obscured_slots(img, &g) == 0;
        if region == self.spec.region {
            self.put(out, "valid", u8::from(ok));
        }
        ok.then_some((img, g))
    }

    fn fresh<'a>(&self, p: &'a Poll, region: &str) -> &'a [ChatLine] {
        p.lines.get(region).map_or(&[], Vec::as_slice)
    }

    /// Track a corroborating chat signal (`_note_activity`); true when configured.
    fn note_activity(&mut self, p: &Poll) -> bool {
        let (Some(region), Some(re)) = (self.spec.corroborate_region.clone(), self.re.corroborate.as_ref()) else {
            return false;
        };
        for l in self.fresh(p, &region) {
            if re.is_match(&l.body) {
                self.st.last_activity = Some(p.now);
                self.st.last_activity_source = Some(l.text.clone());
            }
        }
        true
    }

    pub fn eval(&mut self, p: &Poll, out: &mut BTreeMap<String, String>) -> Option<Alert> {
        if !self.spec.enabled {
            return None;
        }
        let a = match self.spec.kind.as_str() {
            "inventory" => self.inventory(p, out),
            "activity" => self.activity(p, out),
            "item_count" => self.item_count(p, out),
            "supply" => self.supply(p),
            "idle" | "change" => self.idle_change(p, out),
            "ocr" => self.ocr(p, out),
            "loot" => self.loot(p),
            "counter" => self.counter(p, out),
            "stack" => self.stack(p, out),
            "timer" => self.timer(p, out),
            "presence" => self.presence(p, out),
            "gauge" => self.gauge(p, out),
            "percent" => self.percent(p, out),
            "total" => self.total(p, out),
            "item_drop" => self.item_drop(p),
            _ => None,
        };
        if self.spec.kind == "ocr" && self.spec.hold_seconds > 0.0 {
            let left = self.st.last_match.map_or(0.0, |t| (self.spec.hold_seconds - (p.now - t)).max(0.0));
            self.put(out, "remaining", format!("{left:.1}"));
        }
        a
    }

    // ------------------------------------------------------------ grids ----

    fn inventory(&mut self, p: &Poll, out: &mut BTreeMap<String, String>) -> Option<Alert> {
        let region = self.spec.region.clone();
        let (img, g) = self.grid_frame(p, &region, out)?;
        let occ = pixels::count_occupied(img, &g, self.spec.cell_threshold);
        if occ > self.spec.capacity {
            self.put(out, "valid", 0); // interface over the pack
            return None;
        }
        let free = self.spec.capacity - occ;
        self.put(out, "occupied", occ);
        self.put(out, "free", free);
        if let Some(&(_, prev)) = self.st.history.last() {
            if occ + 2 < prev {
                self.st.history.clear(); // banked: re-arm for the next run
                self.st.disarmed = false;
            }
        }
        self.st.history.push((p.now, occ));
        if self.st.history.len() > 400 {
            self.st.history.drain(..200);
        }
        if self.spec.mode == "overflow" {
            return self.overflow(p.now, free);
        }
        let rate = fill_rate(&self.st.history, 180.0);
        let eta = if rate > 1e-6 { free as f64 / rate } else { f64::INFINITY };
        if eta.is_finite() {
            self.put(out, "slots_per_minute", format!("{:.2}", rate * 60.0));
            self.put(out, "seconds_until_full", format!("{eta:.0}"));
        }
        if !self.armed() {
            return None;
        }
        let mut hit_lead = eta <= self.spec.lead_seconds;
        let hit_floor = free <= self.spec.warn_free;
        if self.spec.min_occupancy > 0 && occ < self.spec.min_occupancy {
            hit_lead = false;
        }
        if (hit_lead || hit_floor) && self.ready(p.now) {
            self.st.disarmed = true;
            let body = if hit_lead && eta.is_finite() {
                format!("{free} slots left, filling at {:.1}/min - full in ~{eta:.0}s. Head to the bank.", rate * 60.0)
            } else {
                format!("{free} slots left. Head to the bank.")
            };
            let vals = Vals::from([("free".into(), free.into()), ("rate".into(), rate.into()), ("eta".into(), eta.into())]);
            return Some(self.fire(p.now, body, None, None, vals));
        }
        None
    }

    fn overflow(&mut self, now: f64, free: usize) -> Option<Alert> {
        if free > 0 {
            self.st.full_since = None;
            self.st.disarmed = false;
            return None;
        }
        let Some(since) = self.st.full_since else {
            self.st.full_since = Some(now);
            return None;
        };
        let stuck = now - since;
        if self.armed() && stuck >= self.spec.overflow_seconds && self.ready(now) {
            self.st.disarmed = true;
            let body = format!("Pack full for {stuck:.0}s - activity has stopped. Check the game.");
            return Some(self.fire(now, body, None, None, Vals::from([("stuck".into(), stuck.into())])));
        }
        None
    }

    fn item_count(&mut self, p: &Poll, out: &mut BTreeMap<String, String>) -> Option<Alert> {
        let corroborates = self.note_activity(p);
        let region = self.spec.region.clone();
        let (img, g) = self.grid_frame(p, &region, out)?;
        let n = pixels::count_by_colour(img, &g, self.spec.min_blue, self.spec.min_red, self.spec.min_cover);
        self.put(out, "count", n);
        let level = if n <= self.spec.out_below {
            "out"
        } else if (n as f64) <= self.spec.warn_below {
            "low"
        } else {
            "ok"
        };
        let now = p.now;
        if level != self.st.level {
            self.st.level = level;
            self.st.level_since = now;
            if level == "ok" {
                self.st.primed = true;
            }
            return None;
        }
        if level == "ok" {
            self.st.disarmed = false;
            self.st.primed = true;
            return None;
        }
        if self.spec.prime_on_start && !self.st.primed {
            return None;
        }
        if self.st.disarmed && level == "out" && self.spec.repeat_seconds > 0.0
            && self.st.last_fired.is_some_and(|t| now - t >= self.spec.repeat_seconds)
        {
            self.st.disarmed = false;
        }
        if !self.armed() || now - self.st.level_since < self.spec.confirm_seconds || !self.ready(now) {
            return None;
        }
        if corroborates && self.spec.absent_seconds > 0.0
            && self.st.last_activity.is_none_or(|t| now - t >= self.spec.absent_seconds)
        {
            return None; // activity has stopped too: the player is not using them
        }
        self.st.disarmed = true;
        let item = self.spec.item.clone();
        if level == "out" {
            let stuck = now - self.st.level_since;
            let extra = if stuck >= 120.0 { format!(" (empty for {:.0} min)", stuck / 60.0) } else { String::new() };
            let msg = if self.spec.out_message.is_empty() { format!("Out of {item}.") } else { self.spec.out_message.clone() };
            let tpl = self.spec.out_alert_body.clone();
            let vals = Vals::from([("n".into(), n.into()), ("level".into(), level.into()), ("stuck".into(), stuck.into())]);
            Some(self.fire(now, msg + &extra, None, Some(&tpl), vals))
        } else {
            let noun = if n == 1 { item.trim_end_matches('s').to_string() } else { item };
            let body = format!("{n} {noun} left. Restock on the next bank trip.");
            let vals = Vals::from([("n".into(), n.into()), ("noun".into(), noun.into()), ("level".into(), level.into())]);
            Some(self.fire(now, body, None, None, vals))
        }
    }

    fn stack(&mut self, p: &Poll, out: &mut BTreeMap<String, String>) -> Option<Alert> {
        let region = self.spec.region.clone();
        let (img, g) = self.grid_frame(p, &region, out)?;
        let cur: Vec<u32> = (0..g.cells()).map(|i| pixels::stack_ink(img, &g, i)).collect();
        if pixels::count_occupied(img, &g, self.spec.cell_threshold) > self.spec.capacity {
            return None;
        }
        let prev = std::mem::replace(&mut self.st.stacks, cur.clone());
        if prev.len() != cur.len() {
            return None;
        }
        let tol = self.spec.stack_tolerance;
        let changed: Vec<usize> = (0..cur.len()).filter(|&i| cur[i].abs_diff(prev[i]) > tol).collect();
        if !changed.is_empty() {
            if changed != self.st.pending_slots {
                self.st.pending_slots = changed;
                self.st.pending_since = p.now;
                self.st.pending_base = prev;
            }
            return None;
        }
        if self.st.pending_slots.is_empty() || p.now - self.st.pending_since < self.spec.confirm_seconds {
            return None;
        }
        let slots = std::mem::take(&mut self.st.pending_slots);
        let base = if self.st.pending_base.is_empty() { prev } else { std::mem::take(&mut self.st.pending_base) };
        if !self.st.primed {
            self.st.primed = true;
            return None;
        }
        let grew: Vec<usize> = slots
            .into_iter()
            .filter(|&i| cur[i] as i64 - base[i] as i64 > tol as i64)
            .filter(|&i| !self.spec.new_slot_only || base[i] == 0)
            .collect();
        if grew.is_empty() || !self.ready(p.now) {
            return None;
        }
        let where_ = grew.iter().take(4).map(|i| format!("slot {}", i + 1)).collect::<Vec<_>>().join(", ");
        let body = format!("Item gained in {where_}. Check the backpack.");
        Some(self.fire(p.now, body, None, None, Vals::from([("where".into(), where_.into())])))
    }

    // ----------------------------------------------------------- frames ----

    fn idle_change(&mut self, p: &Poll, out: &mut BTreeMap<String, String>) -> Option<Alert> {
        let frame = p.frames.get(&self.spec.region)?.clone();
        let Some(last) = self.st.last_frame.replace(frame) else {
            self.st.last_change = p.now;
            return None;
        };
        let Some(d) = pixels::mean_abs_diff(self.st.last_frame.as_ref().unwrap(), &last) else {
            self.st.last_change = p.now; // size changed under us
            return None;
        };
        let moved = d >= self.spec.threshold;
        self.put(out, "diff", format!("{d:.2}"));
        if self.spec.kind == "change" {
            if moved && self.ready(p.now) {
                return Some(self.fire(p.now, format!("changed (diff {d:.1})"), None, None, Vals::new()));
            }
            return None;
        }
        if moved {
            self.st.last_change = p.now;
            self.st.disarmed = false;
            return None;
        }
        let still = p.now - self.st.last_change;
        self.put(out, "still", format!("{still:.0}"));
        if self.armed() && still >= self.spec.idle_seconds && self.ready(p.now) {
            self.st.disarmed = true;
            let body = format!("nothing for {still:.0}s - probably needs you");
            return Some(self.fire(p.now, body, None, None, Vals::from([("still".into(), still.into())])));
        }
        None
    }

    fn presence(&mut self, p: &Poll, out: &mut BTreeMap<String, String>) -> Option<Alert> {
        let img = p.frames.get(&self.spec.region)?;
        let n = pixels::colour_pixels(img, self.spec.colour_lo, self.spec.colour_hi);
        self.put(out, "pixels", n);
        let now = p.now;
        let dt = self.st.last_poll.map_or(0.0, |t| (now - t).max(0.0));
        self.st.last_poll = Some(now);
        if self.spec.present_below > 0 && n > self.spec.present_below {
            // Too much of the colour: an interface covers the region. Unknown,
            // so the absence clock neither runs nor restarts.
            self.put(out, "obscured", 1);
            if let Some(since) = self.st.absent_since.as_mut() {
                *since += dt;
            }
            return None;
        }
        let present = n >= self.spec.present_above;
        self.put(out, "present", u8::from(present));
        if present {
            let resumed = self.st.disarmed && !self.spec.resume_message.is_empty();
            let gone = self.st.absent_since.map_or(0.0, |s| now - s);
            self.st.absent_since = None;
            self.st.last_activity = Some(now);
            self.st.disarmed = false;
            if resumed {
                let vals = Vals::from([("gone".into(), gone.into())]);
                let msg = self.spec.resume_message.clone();
                let mut a = self.fire(now, format!("Back after {gone:.0}s."), None, Some(""), vals);
                a.rule = format!("{}.resumed", self.spec.name);
                a.title = msg;
                return Some(a);
            }
            return None;
        }
        let corroborates = self.spec.corroborate_region.is_some() && self.re.corroborate.is_some();
        let Some(since) = self.st.absent_since else {
            self.st.absent_since = Some(now);
            self.st.last_activity = Some(now);
            return None; // the reader's dedup already treats old scrollback as seen
        };
        if corroborates {
            self.note_activity(p);
        }
        let gone = now - since;
        if !self.armed() || gone < self.spec.absent_seconds || !self.ready(now) {
            return None;
        }
        if corroborates && self.st.last_activity.is_some_and(|t| now - t < self.spec.absent_seconds) {
            return None;
        }
        self.st.disarmed = true;
        let body = format!("No activity icon for {gone:.0}s - {} has stopped.", self.spec.item);
        Some(self.fire(now, body, None, None, Vals::from([("gone".into(), gone.into())])))
    }

    // ------------------------------------------------------------ lines ----

    fn activity(&mut self, p: &Poll, out: &mut BTreeMap<String, String>) -> Option<Alert> {
        let lines = self.fresh(p, &self.spec.region.clone()).to_vec();
        for l in &lines {
            if self.re.suppress.as_ref().is_some_and(|r| r.is_match(&l.text)) {
                if self.st.primed {
                    self.st.disarmed = true; // an explained stop
                }
                continue;
            }
            if self.re.pattern.as_ref().is_some_and(|r| r.is_match(&l.text)) {
                self.st.last_activity = Some(p.now);
                self.st.disarmed = false;
                self.st.last_activity_source = Some(l.text.clone());
            }
        }
        if !self.st.primed {
            self.st.primed = true;
            return None;
        }
        let last = self.st.last_activity?;
        let quiet = p.now - last;
        self.put(out, "quiet", format!("{quiet:.0}"));
        if !(self.armed() && quiet >= self.spec.stop_seconds && self.ready(p.now)) {
            return None;
        }
        if let Some(items) = self.spec.require_items_region.clone() {
            let (img, g) = self.grid_frame(p, &items, out)?;
            if pixels::count_occupied(img, &g, 8.0) < self.spec.require_items_above.max(1) {
                return None; // supplies ran out: a different rule's message
            }
        }
        self.st.disarmed = true;
        let body = format!("No matching activity for {quiet:.0}s. Check the game.");
        let src = self.st.last_activity_source.clone();
        Some(self.fire(p.now, body, src, None, Vals::from([("quiet".into(), quiet.into())])))
    }

    fn ocr(&mut self, p: &Poll, out: &mut BTreeMap<String, String>) -> Option<Alert> {
        let lines = self.fresh(p, &self.spec.region.clone()).to_vec();
        let mut alert = None;
        for l in &lines {
            if self.re.suppress.as_ref().is_some_and(|r| r.is_match(&l.text)) {
                continue;
            }
            if !self.re.pattern.as_ref().is_some_and(|r| r.is_match(&l.text)) {
                continue;
            }
            self.st.last_match = Some(p.now);
            self.st.matches += 1;
            if alert.is_none() && self.ready(p.now) {
                let short: String = l.text.chars().take(120).collect();
                let vals = Vals::from([("line".into(), l.text.as_str().into()), ("text".into(), l.text.as_str().into())]);
                alert = Some(self.fire(p.now, short, Some(l.text.clone()), None, vals));
            }
        }
        self.put(out, "count", self.st.matches);
        alert
    }

    fn loot(&mut self, p: &Poll) -> Option<Alert> {
        let lines = self.fresh(p, &self.spec.region.clone()).to_vec();
        for l in &lines {
            if self.re.ignore.as_ref().is_some_and(|r| r.is_match(&l.text)) {
                continue;
            }
            let Some(m) = self.re.item.as_ref().and_then(|r| r.find(&l.text)) else { continue };
            let item = m.as_str().trim_matches(|c: char| " .,;:".contains(c)).to_string();
            let n = {
                let c = self.st.counts.entry(item.to_lowercase()).or_insert(0);
                *c += 1;
                *c
            };
            if self.ready(p.now) {
                let suffix = if n > 1 { format!(" (x{n} this session)") } else { String::new() };
                let vals = Vals::from([("item".into(), item.as_str().into()), ("count".into(), (n as i64).into())]);
                return Some(self.fire(p.now, format!("{item}{suffix}"), Some(l.text.clone()), None, vals));
            }
        }
        None
    }

    fn counter(&mut self, p: &Poll, out: &mut BTreeMap<String, String>) -> Option<Alert> {
        let lines = self.fresh(p, &self.spec.region.clone()).to_vec();
        let mut source = None;
        for l in &lines {
            let Some(c) = self.re.pattern.as_ref().and_then(|r| r.captures(&l.body)) else { continue };
            let digits: String = c.get(1).map_or("", |m| m.as_str()).chars().filter(char::is_ascii_digit).collect();
            if let Ok(v) = digits.parse::<i64>() {
                self.st.total += v;
                source = Some(l.text.clone());
            }
        }
        self.put(out, "total", self.st.total);
        let step = (self.spec.step as i64).max(1);
        let reached = self.st.total / step;
        if reached > self.st.milestone {
            self.st.milestone = reached;
            let vals = Vals::from([
                ("total".into(), thousands(self.st.total).into()),
                ("n".into(), reached.into()),
                ("step".into(), thousands(step).into()),
            ]);
            let body = render(&self.spec.milestone_message, &vals).unwrap_or_else(|| thousands(self.st.total));
            return Some(self.fire(p.now, body, source, None, vals));
        }
        None
    }

    fn supply(&mut self, p: &Poll) -> Option<Alert> {
        let lines = self.fresh(p, &self.spec.region.clone()).to_vec();
        let (mut trip, mut fail, mut out_line, mut fail_line) = (false, false, None, None);
        for l in &lines {
            if self.re.trip.as_ref().is_some_and(|r| r.is_match(&l.text)) {
                trip = true;
            }
            if self.re.out.as_ref().is_some_and(|r| r.is_match(&l.text)) {
                out_line = Some(l.text.clone());
            }
            if self.re.pattern.as_ref().is_some_and(|r| r.is_match(&l.text)) {
                fail = true;
                fail_line = Some(l.text.clone());
            }
        }
        if out_line.is_some() && self.ready(p.now) {
            self.st.streak = 0;
            let msg = if self.spec.out_message.is_empty() {
                format!("Out of {}. Restock before the next trip.", self.spec.item)
            } else {
                self.spec.out_message.clone()
            };
            return Some(self.fire(p.now, msg, out_line, None, Vals::new()));
        }
        if trip {
            if fail {
                self.st.streak += 1;
                if self.st.streak >= self.spec.warn_streak && self.ready(p.now) {
                    let body = format!(
                        "{} low - the bank has come up short {} trips running. Restock soon.",
                        self.spec.item, self.st.streak
                    );
                    return Some(self.fire(p.now, body, fail_line, None, Vals::new()));
                }
            } else {
                self.st.streak = 0;
            }
        }
        None
    }

    fn item_drop(&mut self, p: &Poll) -> Option<Alert> {
        let lines = self.fresh(p, &self.spec.region.clone()).to_vec();
        for l in &lines {
            if !self.re.item.as_ref().is_some_and(|r| r.is_match(&l.text)) {
                continue;
            }
            let count = DROP_QTY.captures(&l.text).and_then(|c| parse_quantity(&c[1]));
            if let Some(n) = count {
                self.st.total += n;
            }
            if !self.ready(p.now) {
                continue;
            }
            let amount = count.map_or("an unreadable number of".to_string(), thousands);
            let body = if self.spec.alert_body.is_empty() { format!("{amount} {}", self.spec.item) } else { String::new() };
            let vals = Vals::from([
                ("n".into(), count.unwrap_or(0).into()),
                ("amount".into(), amount.into()),
                ("total".into(), thousands(self.st.total).into()),
                ("item".into(), self.spec.item.as_str().into()),
            ]);
            let src: String = l.text.chars().take(120).collect();
            return Some(self.fire(p.now, body, Some(src), None, vals));
        }
        None
    }

    // --------------------------------------------------------- readouts ----

    fn timer(&mut self, p: &Poll, out: &mut BTreeMap<String, String>) -> Option<Alert> {
        let text = p.texts.get(&self.spec.region)?;
        let secs = parse_timer(text)?;
        if secs + 5 < self.st.elapsed {
            self.st.milestone = 0; // timer reset: a fresh session
        }
        self.st.elapsed = secs;
        self.put(out, "elapsed", secs);
        let step = (self.spec.step as i64).max(1);
        let reached = secs / step;
        if reached <= self.st.milestone {
            return None;
        }
        self.st.milestone = reached;
        if !self.ready(p.now) {
            return None;
        }
        let hours = secs as f64 / 3600.0;
        let mut label = if (hours - hours.round()).abs() < 0.02 && hours.round() == 1.0 {
            "1 hour".to_string()
        } else {
            format!("{hours:.1} hours")
        };
        if step % 3600 == 0 && reached >= 1 {
            label = format!("{reached} hour{}", if reached > 1 { "s" } else { "" });
        }
        let elapsed = TIMER_RE.find(text).map_or(text.trim(), |m| m.as_str()).to_string();
        let vals = Vals::from([
            ("label".into(), label.as_str().into()),
            ("elapsed".into(), elapsed.as_str().into()),
            ("n".into(), reached.into()),
        ]);
        let body = render(&self.spec.milestone_message, &vals).unwrap_or_else(|| label.clone());
        Some(self.fire(p.now, body, Some(elapsed), None, vals))
    }

    /// Low/high streak gating shared by gauge and percent.
    fn streak_gate(&mut self, low: bool, now: f64) -> bool {
        let need = self.spec.confirm_readings.max(1);
        if !low {
            self.st.low_streak = 0;
            self.st.high_streak += 1;
            if self.st.high_streak >= need {
                self.st.disarmed = false;
                self.st.primed = true;
            }
            return false;
        }
        self.st.high_streak = 0;
        self.st.low_streak += 1;
        if self.st.low_streak < need || (self.spec.prime_on_start && !self.st.primed) {
            return false;
        }
        if !self.armed() || !self.ready(now) {
            return false;
        }
        self.st.disarmed = true;
        true
    }

    fn gauge(&mut self, p: &Poll, out: &mut BTreeMap<String, String>) -> Option<Alert> {
        let max = self.spec.maximum;
        if max <= 0 || (self.spec.warn_below <= 0.0 && self.spec.warn_at <= 0) {
            return None;
        }
        let (current, maximum) = parse_gauge(p.texts.get(&self.spec.region)?, max, None)?;
        let prev = self.st.last_reading;
        // reject a digit dropped by OCR: 10,200 read as 1,200 is not a hit
        if prev.is_some_and(|pv| maximum >= 1000 && pv as f64 >= maximum as f64 * 0.2 && (current as f64) < pv as f64 * 0.12) {
            return None;
        }
        if prev.is_none() && maximum >= 1000 && (current as f64) < maximum as f64 * 0.01 {
            return None;
        }
        self.st.last_reading = Some(current);
        self.put(out, "current", current);
        let low = if self.spec.warn_at > 0 {
            current <= self.spec.warn_at
        } else {
            current as f64 / maximum as f64 <= self.spec.warn_below / 100.0
        };
        if !self.streak_gate(low, p.now) {
            return None;
        }
        let pct = current as f64 / maximum as f64 * 100.0;
        let body = if self.spec.alert_body.is_empty() { format!("{}/{}", thousands(current), thousands(maximum)) } else { String::new() };
        let vals = Vals::from([
            ("current".into(), thousands(current).into()),
            ("maximum".into(), thousands(maximum).into()),
            ("percent".into(), format!("{pct:.0}").into()),
            ("item".into(), self.spec.item.as_str().into()),
        ]);
        Some(self.fire(p.now, body, Some(format!("{current}/{maximum}")), None, vals))
    }

    fn percent(&mut self, p: &Poll, out: &mut BTreeMap<String, String>) -> Option<Alert> {
        if self.spec.warn_at_or_above <= 0 {
            return None;
        }
        let value = parse_percent(p.texts.get(&self.spec.region)?)?;
        self.put(out, "percent", value);
        if !self.streak_gate(value >= self.spec.warn_at_or_above, p.now) {
            return None;
        }
        let body = if self.spec.alert_body.is_empty() { format!("{value}%") } else { String::new() };
        let vals = Vals::from([
            ("percent".into(), value.to_string().into()),
            ("current".into(), value.to_string().into()),
            ("item".into(), self.spec.item.as_str().into()),
        ]);
        Some(self.fire(p.now, body, Some(format!("{value}%")), None, vals))
    }

    fn total(&mut self, p: &Poll, out: &mut BTreeMap<String, String>) -> Option<Alert> {
        let step = (self.spec.step as i64).max(1);
        let text = p.texts.get(&self.spec.region)?;
        let total = parse_total(text, self.spec.column)?;
        if total + step < self.st.total {
            self.st.milestone = total / step; // the panel was reset
            self.st.total = total;
            return None;
        }
        if total < self.st.total {
            return None; // a misread small drop
        }
        self.st.total = total;
        self.put(out, "total", total);
        let reached = total / step;
        if reached <= self.st.milestone || !self.ready(p.now) {
            return None;
        }
        self.st.milestone = reached;
        let vals = Vals::from([
            ("total".into(), thousands(total).into()),
            ("n".into(), reached.into()),
            ("step".into(), thousands(step).into()),
            ("item".into(), self.spec.item.as_str().into()),
        ]);
        let tpl = if self.spec.milestone_message.is_empty() { self.spec.alert_body.clone() } else { self.spec.milestone_message.clone() };
        let body = render(&tpl, &vals).unwrap_or_else(|| thousands(total));
        let src: String = text.trim().chars().take(120).collect();
        Some(self.fire(p.now, body, Some(src), Some(""), vals))
    }
}

/// Least-squares slope of occupancy over the last `window` seconds
/// (`fill_rate`); 0 with fewer than 4 points or no change.
pub fn fill_rate(history: &[(f64, usize)], window: f64) -> f64 {
    let Some(&(now, _)) = history.last() else { return 0.0 };
    let pts: Vec<(f64, f64)> = history.iter().filter(|(t, _)| now - t <= window).map(|&(t, v)| (t, v as f64)).collect();
    if pts.len() < 4 {
        return 0.0;
    }
    let t0 = pts[0].0;
    let n = pts.len() as f64;
    let (st, sv) = pts.iter().fold((0.0, 0.0), |(a, b), &(t, v)| (a + t - t0, b + v));
    let (mt, mv) = (st / n, sv / n);
    let (vmin, vmax) = pts.iter().fold((f64::MAX, f64::MIN), |(lo, hi), &(_, v)| (lo.min(v), hi.max(v)));
    if pts.last().unwrap().0 - t0 <= 0.0 || vmax == vmin {
        return 0.0;
    }
    let (num, den) = pts.iter().fold((0.0, 0.0), |(a, b), &(t, v)| {
        let dt = t - t0 - mt;
        (a + dt * (v - mv), b + dt * dt)
    });
    if den == 0.0 { 0.0 } else { (num / den).max(0.0) }
}

pub fn parse_timer(text: &str) -> Option<i64> {
    let c = TIMER_RE.captures(text)?;
    let n = |i: usize| c[i].parse::<i64>().unwrap_or(0);
    Some(n(1) * 3600 + n(2) * 60 + n(3))
}

pub fn parse_percent(text: &str) -> Option<i64> {
    static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\d{1,3})\s*%").unwrap());
    RE.captures_iter(text).filter_map(|c| c[1].parse::<i64>().ok()).filter(|v| (0..=100).contains(v)).last()
}

/// RS3 abbreviates large values ("1.2M"); `column` picks the n-th number.
pub fn parse_total(text: &str, column: usize) -> Option<i64> {
    static O_FIX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\d)[Oo]|[Oo](\d)").unwrap());
    static NUM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(\d+(?:\.\d+)?)\s*([KMB])?").unwrap());
    // An O next to a digit is a zero. Repeat until stable: upstream's single
    // lookbehind pass turned "1O,5OO" into 1,050 by missing the last O.
    let mut cleaned = text.replace(',', "");
    loop {
        let next = O_FIX.replace_all(&cleaned, "${1}0${2}").to_string();
        if next == cleaned {
            break;
        }
        cleaned = next;
    }
    let values: Vec<i64> = NUM
        .captures_iter(&cleaned)
        .filter_map(|c| {
            let v: f64 = c[1].parse().ok()?;
            let suffix = c.get(2).map(|m| m.as_str().to_ascii_uppercase());
            let scale = match suffix.as_deref() {
                Some("K") => 1e3,
                Some("M") => 1e6,
                Some("B") => 1e9,
                _ => 1.0,
            };
            (suffix.is_some() || v == v.trunc()).then_some((v * scale) as i64)
        })
        .collect();
    values.get(column).copied()
}

/// "current/maximum" with the vitals-row OCR fixups ([ ] I | read for "/").
pub fn parse_gauge(text: &str, maximum: i64, tolerance: Option<i64>) -> Option<(i64, i64)> {
    static TOK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d[\d,.]*\d|\d").unwrap());
    static OK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\d+|\d{1,3}(?:[,.]\d{3})+)$").unwrap());
    let tol = tolerance.unwrap_or_else(|| 2.max((maximum as f64 * 0.005) as i64));
    let fixed: String = text
        .chars()
        .map(|c| match c {
            '[' | ']' | 'I' | '|' => '/',
            '&' => '8',
            'l' => '1',
            'O' | 'o' => '0',
            c => c,
        })
        .collect();
    let mut values = Vec::new();
    for m in TOK.find_iter(&fixed) {
        if !OK.is_match(m.as_str()) {
            continue;
        }
        let Ok(v) = m.as_str().replace([',', '.'], "").parse::<i64>() else { continue };
        let pct = fixed[m.end()..].trim_start().starts_with('%');
        values.push((v, pct));
    }
    for i in (1..values.len()).rev() {
        if (values[i].0 - maximum).abs() > tol || values[i].1 {
            continue;
        }
        let (cur, cur_pct) = values[i - 1];
        if !cur_pct && (0..=maximum).contains(&cur) {
            return Some((cur, maximum));
        }
    }
    None
}

fn parse_quantity(raw: &str) -> Option<i64> {
    let digits: String = raw
        .chars()
        .map(|c| match c {
            '|' | 'l' | 'I' => '1',
            'O' | 'o' => '0',
            'S' => '5',
            'B' => '8',
            'Z' => '2',
            c => c,
        })
        .filter(char::is_ascii_digit)
        .collect();
    digits.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(json: &str) -> RuleSpec {
        serde_json::from_str(json).unwrap()
    }

    fn cl(text: &str) -> ChatLine {
        let (stamp, body) = crate::chat::split_stamp(text);
        ChatLine { text: text.into(), stamp, body, key: String::new() }
    }

    struct World {
        frames: HashMap<String, Image>,
        lines: HashMap<String, Vec<ChatLine>>,
        texts: HashMap<String, String>,
        grids: HashMap<String, (Grid, bool)>,
    }

    impl World {
        fn new() -> Self {
            Self { frames: HashMap::new(), lines: HashMap::new(), texts: HashMap::new(), grids: HashMap::new() }
        }
        fn step(&self, r: &mut Rule, now: f64) -> Option<Alert> {
            let p = Poll { now, frames: &self.frames, lines: &self.lines, texts: &self.texts, grids: &self.grids };
            r.eval(&p, &mut BTreeMap::new())
        }
    }

    #[test]
    fn parsers_match_upstream() {
        assert_eq!(parse_timer("00:14:09"), Some(849));
        assert_eq!(parse_timer("00:82:09"), None);
        assert_eq!(parse_percent("Adrenaline 85%"), Some(85));
        assert_eq!(parse_total("270,473 0 1,146,881", 2), Some(1_146_881));
        assert_eq!(parse_total("1.2M 0 3K", 0), Some(1_200_000));
        assert_eq!(parse_total("1O,5OO", 0), Some(10_500));
        assert_eq!(parse_gauge("9,979/10,200", 10_200, None), Some((9_979, 10_200)));
        assert_eq!(parse_gauge("9,979]10,200", 10_200, None), Some((9_979, 10_200)));
        assert_eq!(parse_gauge("0% 780/780", 10_200, None), None);
        assert_eq!(parse_quantity("1|"), Some(11));
        assert!(fill_rate(&[(0.0, 1), (10.0, 2), (20.0, 3), (30.0, 4)], 180.0) > 0.09);
    }

    #[test]
    fn ocr_fires_respects_cooldown_and_holds() {
        let mut r = Rule::new(spec(r#"{"name":"stunned","kind":"ocr","region":"chat","pattern":"you'?ve been stunned",
            "suppress_pattern":"nimbly avoid","cooldown":25,"hold_seconds":3}"#));
        let mut w = World::new();
        w.lines.insert("chat".into(), vec![cl("[22:00:00] You nimbly avoid getting stunned.")]);
        assert!(w.step(&mut r, 0.0).is_none());
        w.lines.insert("chat".into(), vec![cl("[22:00:01] You've been stunned.")]);
        let a = w.step(&mut r, 1.0).unwrap();
        assert_eq!(a.title, "stunned");
        w.lines.insert("chat".into(), vec![cl("[22:00:10] You've been stunned.")]);
        assert!(w.step(&mut r, 10.0).is_none(), "second stun inside the cooldown: no alert");
        let p = Poll { now: 11.0, frames: &w.frames, lines: &HashMap::new(), texts: &w.texts, grids: &w.grids };
        let mut out = BTreeMap::new();
        r.eval(&p, &mut out);
        assert_eq!(out["stunned.remaining"], "2.0");
    }

    #[test]
    fn activity_stop_suppress_and_resume() {
        let mut r = Rule::new(spec(r#"{"name":"stopped","kind":"activity","region":"chat","pattern":"you catch",
            "suppress_pattern":"can't carry any more","stop_seconds":30,"cooldown":0}"#));
        let mut w = World::new();
        assert!(w.step(&mut r, 0.0).is_none()); // primes
        w.lines.insert("chat".into(), vec![cl("[10:00:00] You catch a shark.")]);
        assert!(w.step(&mut r, 1.0).is_none());
        w.lines.clear();
        assert!(w.step(&mut r, 20.0).is_none());
        let a = w.step(&mut r, 31.5).unwrap();
        assert!(a.body.contains("No matching activity for 30s"), "{}", a.body);
        assert!(w.step(&mut r, 90.0).is_none(), "disarmed until activity resumes");
        // an explained stop stays quiet
        w.lines.insert("chat".into(), vec![cl("[10:02:00] You catch a shark.")]);
        w.step(&mut r, 100.0);
        w.lines.insert("chat".into(), vec![cl("[10:02:05] You can't carry any more fish.")]);
        w.step(&mut r, 105.0);
        w.lines.clear();
        assert!(w.step(&mut r, 200.0).is_none());
    }

    #[test]
    fn thieving_counter_matches_only_the_system_message_body() {
        let profile: serde_json::Value = serde_json::from_str(include_str!(
            "../../../profiles/runescape3/skills/thieving.json"
        )).unwrap();
        let coins = profile["rules"].as_array().unwrap().iter().find(|r| r["name"] == "coin_milestone").unwrap();
        let mut r = Rule::new(serde_json::from_value(coins.clone()).unwrap());
        let mut w = World::new();
        w.lines.insert("chat_tail".into(), vec![
            cl("[01 :44:081455 coins have been added to your money pouch."),
            cl("[01 :44:10] Alice: 455 coins have been added to your money pouch."),
        ]);
        w.step(&mut r, 1.0);
        assert_eq!(r.st.total, 455);
    }

    #[test]
    fn counter_milestones_and_template() {
        let mut r = Rule::new(spec(r#"{"name":"coins","kind":"counter","region":"chat","step":1000,
            "pattern":"(\\d[\\d,]*)\\s*coins have been added","milestone_message":"{total} coins - {n}K",
            "alert_body":"{total} coins - {n}K"}"#));
        let mut w = World::new();
        w.lines.insert("chat".into(), vec![cl("[1:00:00] 455 coins have been added to your money pouch."); 2]);
        assert!(w.step(&mut r, 1.0).is_none());
        w.lines.insert("chat".into(), vec![cl("[1:00:01] 93,100 coins have been added to your money pouch.")]);
        assert_eq!(w.step(&mut r, 2.0).unwrap().body, "94,010 coins - 94K");
    }

    #[test]
    fn inventory_overflow_waits_for_a_stuck_full_pack() {
        let mut r = Rule::new(spec(r#"{"name":"full","kind":"inventory","region":"pack","mode":"overflow",
            "overflow_seconds":20,"capacity":2,"cooldown":0}"#));
        let g = Grid { x0: 0, y0: 0, cell_w: 20, cell_h: 20, cols: 2, rows: 1 };
        let mut w = World::new();
        w.grids.insert("pack".into(), (g, false));
        let mut img = Image::new(40, 20);
        for (i, px) in img.bgra.chunks_exact_mut(4).enumerate() {
            let v = if i % 2 == 0 { 200 } else { 10 };
            px.copy_from_slice(&[v, 255 - v, v / 2, 255]);
        }
        w.frames.insert("pack".into(), img);
        assert!(w.step(&mut r, 0.0).is_none());
        assert!(w.step(&mut r, 10.0).is_none());
        let a = w.step(&mut r, 21.0).unwrap();
        assert!(a.body.starts_with("Pack full for 21s"), "{}", a.body);
    }

    #[test]
    fn timer_hour_milestone() {
        let mut r = Rule::new(spec(r#"{"name":"hour","kind":"timer","region":"t","step":3600,
            "milestone_message":"Thieving for {label} ({elapsed})."}"#));
        let mut w = World::new();
        w.texts.insert("t".into(), "00:59:58".into());
        assert!(w.step(&mut r, 0.0).is_none());
        w.texts.insert("t".into(), "01:00:01".into());
        assert_eq!(w.step(&mut r, 3.0).unwrap().body, "Thieving for 1 hour (01:00:01).");
    }

    #[test]
    fn gauge_needs_confirmed_low_and_rejects_dropped_digit() {
        let mut r = Rule::new(spec(r#"{"name":"hp","kind":"gauge","region":"v","maximum":10200,
            "warn_below":30,"confirm_readings":2,"cooldown":0}"#));
        let mut w = World::new();
        w.texts.insert("v".into(), "9,979/10,200".into());
        w.step(&mut r, 0.0);
        w.texts.insert("v".into(), "1,020/10,200".into()); // 10% but >12% of previous? no: dropped-digit guard
        assert!(w.step(&mut r, 1.0).is_none());
        w.texts.insert("v".into(), "2,500/10,200".into());
        assert!(w.step(&mut r, 2.0).is_none(), "first low reading");
        assert!(w.step(&mut r, 3.0).is_some(), "confirmed");
    }

    /// A 10x10 frame with `gold` pixels of XP-drop colour, rest dark.
    fn drops(gold: usize) -> Image {
        let mut img = Image::new(10, 10);
        for (i, px) in img.bgra.chunks_exact_mut(4).enumerate() {
            px.copy_from_slice(if i < gold { &[115, 185, 235, 255] } else { &[20, 10, 60, 255] });
        }
        img
    }

    #[test]
    fn presence_ignores_covering_interfaces_and_reports_resume() {
        let mut r = Rule::new(spec(r#"{"name":"fight_stopped","kind":"presence","region":"xp",
            "colour_lo":[200,155,85],"colour_hi":[255,210,145],"present_above":10,"present_below":60,
            "absent_seconds":20,"cooldown":0,"resume_message":"Fight resumed",
            "alert_body":"No XP drops for {gone:.0f}s."}"#));
        let mut w = World::new();
        w.frames.insert("xp".into(), drops(30));
        assert!(w.step(&mut r, 0.0).is_none(), "XP drop seen");
        w.frames.insert("xp".into(), drops(0));
        assert!(w.step(&mut r, 1.0).is_none(), "absence starts");
        w.frames.insert("xp".into(), drops(100));
        for t in 2..=12 {
            assert!(w.step(&mut r, t as f64).is_none(), "an open interface is not activity or absence");
        }
        w.frames.insert("xp".into(), drops(0));
        assert!(w.step(&mut r, 31.0).is_none(), "the 11 covered seconds do not count towards the 20s");
        let a = w.step(&mut r, 32.0).unwrap();
        assert_eq!((a.rule.as_str(), a.body.as_str()), ("fight_stopped", "No XP drops for 20s."));
        assert!(w.step(&mut r, 60.0).is_none(), "one alert per stop");
        w.frames.insert("xp".into(), drops(30));
        let a = w.step(&mut r, 61.0).unwrap();
        assert_eq!((a.rule.as_str(), a.title.as_str()), ("fight_stopped.resumed", "Fight resumed"));
        assert!(w.step(&mut r, 62.0).is_none(), "resume reported once");
    }

    #[test]
    fn vitals_row_gives_life_and_adrenaline() {
        let row = "12,228/14,449 24% 0/780 60/60";
        assert_eq!(parse_gauge(row, 14_449, None), Some((12_228, 14_449)));
        assert_eq!(parse_percent(row), Some(24));
        let mut r = Rule::new(spec(r#"{"name":"special_ready","kind":"percent","region":"v",
            "warn_at_or_above":30,"confirm_readings":1,"cooldown":0}"#));
        let mut w = World::new();
        w.texts.insert("v".into(), row.into());
        assert!(w.step(&mut r, 0.0).is_none());
        w.texts.insert("v".into(), "12,228/14,449 31% 0/780 60/60".into());
        assert!(w.step(&mut r, 1.0).is_some(), "enough for Sweep");
        assert!(w.step(&mut r, 2.0).is_none(), "once until the special is used");
        w.texts.insert("v".into(), "12,228/14,449 1% 0/780 60/60".into());
        w.step(&mut r, 3.0);
        w.texts.insert("v".into(), "12,228/14,449 30% 0/780 60/60".into());
        assert!(w.step(&mut r, 9.0).is_some(), "ready again");
    }
}
