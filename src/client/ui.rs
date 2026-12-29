//! Immediate-mode widgets. An app redraws itself each frame by calling these; each returns what the user did.
use crate::config::{Config, Theme};
use crate::gfx::icons::icon;
use crate::gfx::*;
use crate::keys;
use std::time::{Duration, Instant};

pub const HEADER: f32 = 44.0;
#[derive(Clone)]
pub struct Key { pub code: u32, pub mods: u32, pub ch: Option<char> }
impl Key { pub fn chord(&self) -> String { keys::chord(self.code, self.mods & !keys::LOCK) } }
pub enum Act { Move, Maximize, Close, Copy(String), Notify(String, String), Command(String) }
#[derive(Clone, Copy, PartialEq)]
pub enum Kind { Plain, Primary, Danger, Ghost }
struct Popup { id: u64, items: Vec<String>, r: Rect, sel: Option<usize>, hover: Option<usize>, fresh: bool, ask: bool }
/// What every menu under the right mouse button ends with.
pub const ASK: &str = "Ask Your Agent";
/// An agent on its own desktop has nobody to ask.
pub fn asks() -> bool { static A: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *A.get_or_init(|| std::env::var_os("MERIDIAN_ROOM").is_none()) }
#[derive(Default, Clone)]
pub struct Edit { pub cur: usize, pub anchor: usize, off: f32 }
#[derive(Default, Clone, Copy)]
pub struct Scroll { pub y: f32, drag: Option<f32> }
impl Scroll { pub fn at(y: f32) -> Scroll { Scroll { y, drag: None } } }
pub struct Hit { pub hot: bool, pub held: bool, pub clicked: bool, pub focused: bool }

pub struct Ui {
    pub cv: Canvas, pub t: Theme, pub cfg: Config, pub w: f32, pub h: f32, pub active: bool, pub maximized: bool,
    pub mouse: (f32, f32), pub mods: u32, pub keys: Vec<Key>, later: Vec<Key>, pub wheel: f32, pub down: bool, pub pressed: bool, pub released: bool, pub rpressed: bool, pub dbl: bool,
    held: Option<u64>, pub focus: Option<u64>, order: Vec<u64>, edit: Edit, last: (Instant, f32, f32), blocked: u32, ring: bool, used: bool,
    pub cursor: u32, pub acts: Vec<Act>, pub repaint: Option<Instant>, pub again: bool, pub clip: String, popup: Option<Popup>, picked: Option<(u64, usize)>, grabbed: Option<(f32, f32)>,
    /// Keep a written description of the window for agents: controls with place, kind and label.
    /// Where the link under the pointer leads, shown at the bottom of the window.
    pub tip: Option<String>,
    pub describe: bool, controls: Vec<(Rect, String, String)>,
}
pub fn hash(s: &str) -> u64 { s.bytes().fold(0xcbf29ce484222325, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3)) }

impl Ui {
    pub fn new(t: Theme, cfg: Config) -> Ui {
        Ui { cv: Canvas::new(1, 1, 1.0), t, cfg, w: 0.0, h: 0.0, active: true, maximized: false, mouse: (-1e4, -1e4), mods: 0, keys: vec![], later: vec![], wheel: 0.0, down: false, pressed: false, released: false, rpressed: false, dbl: false, held: None, focus: None, order: vec![], edit: Edit::default(), last: (Instant::now() - Duration::from_secs(9), 0.0, 0.0), blocked: 0, ring: false, used: false,
            cursor: 1, acts: vec![], repaint: None, again: false, clip: String::new(), popup: None, picked: None, grabbed: None, tip: None, describe: false, controls: vec![] }
    }
    pub fn button(&mut self, b: u32, d: bool) {
        if b == 0x111 { self.rpressed = d; return; } if b != 0x110 { return; }
        self.down = d; if d { self.pressed = true; let (x, y) = self.mouse; self.dbl = self.last.0.elapsed() < Duration::from_millis(400) && (self.last.1 - x).abs() + (self.last.2 - y).abs() < 6.0; self.last = (if self.dbl { self.last.0 - Duration::from_secs(9) } else { Instant::now() }, x, y); self.ring = false; } else { self.released = true; }
    }
    pub fn lost_button(&mut self) { self.down = false; self.held = None; self.grabbed = None; }
    pub fn begin(&mut self) {
        // what is typed after Tab or Enter may be meant for another field, so it waits for the next pass
        if let Some(i) = self.keys.iter().position(|k| [keys::TAB, keys::ENTER].contains(&k.code)) { self.later = self.keys.split_off(i + 1); }
        self.cv.clip = self.cv.full(); self.controls.clear(); self.cv.said = self.describe.then(Vec::new); let bg = self.t.bg; self.cv.clear(bg); self.cursor = 1; self.order.clear(); self.used = false; self.blocked = self.popup.is_some() as u32; if self.pressed && self.popup.is_none() && !self.keep_focus() { } }
    fn keep_focus(&self) -> bool { false }
    pub fn end(&mut self) {
        self.cv.clip = self.cv.full(); if let Some(l) = self.tip.take() { let (t, l) = (self.t.clone(), font::ellipsize(&l, 12.5, Weight::Regular, self.w * 0.7)); let r = rect(8.0, self.h - 32.0, font::width(&l, 12.5, Weight::Regular) + 20.0, 24.0); self.cv.rrect(r, 7.0, if t.dark { rgb(0x363a43) } else { rgb(0xe9ecf0) }); self.cv.text_in(r, Align::Center, 12.5, Weight::Regular, t.text, &l); }
        // a right click that means nothing to the app still opens a menu
        if self.rpressed && self.popup.is_none() && asks() { self.command(if self.mouse.1 < HEADER { "window-menu" } else { "ask-menu" }); }
        self.draw_popup();
        if self.keys.iter().any(|k| k.code == keys::TAB) && !self.order.is_empty() && !self.used {
            let n = self.order.len(); let i = self.focus.and_then(|f| self.order.iter().position(|o| *o == f)); let back = self.mods & keys::SHIFT != 0;
            self.focus = Some(self.order[match i { Some(i) => (i + if back { n - 1 } else { 1 }) % n, None => if back { n - 1 } else { 0 } }]); self.edit = Edit { cur: usize::MAX, anchor: 0, off: 0.0 }; self.ring = true; self.again = true;
        }
        if self.released { self.held = None; self.grabbed = None; }
        self.pressed = false; self.released = false; self.rpressed = false; self.dbl = false; self.wheel = 0.0; self.keys = std::mem::take(&mut self.later); if !self.keys.is_empty() { self.again = true; }
    }
    pub fn after(&mut self, ms: u64) { let t = Instant::now() + Duration::from_millis(ms); self.repaint = Some(self.repaint.map_or(t, |r| r.min(t))); }
    pub fn modal(&self) -> bool { self.popup.is_some() }
    /// Ignore input for widgets drawn until `unblock`: used while a dialog is showing above them.
    pub fn block(&mut self, on: bool) { self.blocked += on as u32; }
    pub fn unblock(&mut self, on: bool) { self.blocked -= on as u32; }
    pub fn over(&self, r: Rect) -> bool { let (x, y) = self.mouse; self.blocked == 0 && r.contains(x, y) && { let s = self.cv.scale; let c = self.cv.clip; x * s >= c.x0 as f32 && y * s >= c.y0 as f32 && x * s < c.x1 as f32 && y * s < c.y1 as f32 } }
    pub fn live(&self) -> bool { self.blocked == 0 }
    pub fn command(&mut self, s: &str) { self.acts.push(Act::Command(s.into())) }
    pub fn notify(&mut self, t: &str, b: &str) { self.acts.push(Act::Notify(t.into(), b.into())) }
    pub fn copy(&mut self, s: &str) { self.acts.push(Act::Copy(s.into())) }

    pub fn hit(&mut self, id: u64, r: Rect, tab: bool) -> Hit {
        let hot = self.over(r); if tab && self.blocked == 0 { self.order.push(id); } self.note(r, "button", "");
        if hot && self.pressed { self.held = Some(id); self.used = true; }
        let held = self.held == Some(id); let mut clicked = held && hot && self.released;
        let focused = self.focus == Some(id) && self.blocked == 0;
        if focused && tab && self.ring && self.keys.iter().any(|k| (k.code == keys::ENTER || k.code == 57) && k.mods == 0) { clicked = true; self.keys.clear(); }
        Hit { hot: hot && (self.held.is_none() || held), held: held && hot, clicked, focused: focused && self.ring }
    }
    pub fn note(&mut self, r: Rect, kind: &str, label: &str) { if self.describe && self.blocked == 0 && self.cv.shows(r) { self.controls.push((r, kind.into(), label.into())); } }
    /// Say more about the control that was just placed.
    pub fn kind(&mut self, kind: &str, label: &str) { if self.describe { if let Some(c) = self.controls.last_mut() { c.1 = kind.into(); c.2 = label.into(); } } }
    /// Forget what lies under a dialog or menu that now covers the window.
    fn covered(&mut self) { self.controls.clear(); if let Some(s) = &mut self.cv.said { s.clear(); } }
    /// The window in words: one line per control or text, `kind<tab>label<tab>x<tab>y`, from top to bottom.
    pub fn description(&mut self) -> String {
        let mut said = std::mem::take(&mut self.cv.said).unwrap_or_default(); let mut out: Vec<(Rect, String, String)> = vec![];
        // innermost controls first, so a button inside a card keeps its own label
        let mut cs = std::mem::take(&mut self.controls); cs.sort_by(|a, b| (a.0.w * a.0.h).total_cmp(&(b.0.w * b.0.h)));
        for (r, k, l) in cs { let mut t = vec![]; said.retain(|(q, s)| { let i = r.contains(q.cx(), q.cy()); if i { t.push((*q, s.clone())); } !i }); let t = lines(t); let (k, by) = if k == "button" && l.is_empty() && t.len() > 1 && r.h > 110.0 { ("area".to_string(), "\u{23ce}") } else { (k, " ") }; let t = t.into_iter().map(|x| x.1).collect::<Vec<_>>().join(by); out.push((r, k, if l.is_empty() || !t.is_empty() && l.starts_with('=') { t + l.trim_start_matches('=') } else { l })); }
        out.extend(lines(said).into_iter().map(|(r, s)| (r, "text".into(), s))); out.sort_by(|a, b| ((a.0.cy() / 8.0).round(), a.0.x).partial_cmp(&((b.0.cy() / 8.0).round(), b.0.x)).unwrap());
        let mut s = String::new(); for (r, k, l) in out { let l: String = l.chars().filter(|c| !c.is_control() && *c != '\u{200b}').take(if k == "area" { 8000 } else { 400 }).collect(); if s.len() > 50_000 { break; } s += &format!("{k}\t{l}\t{:.0}\t{:.0}\t{:.0}\t{:.0}\n", if k == "text" { r.x + 4.0 } else { r.cx() }, r.cy(), r.w, r.h); } s
    }
    pub fn ring(&mut self, r: Rect, rad: f32) { let c = self.t.accent; self.cv.stroke_rrect(r.inset(-3.0), rad + 3.0, 2.0, alpha(c, 0.8)); }
    pub fn text(&mut self, x: f32, y: f32, size: f32, w: Weight, c: Color, s: &str) -> f32 { self.cv.text(x, y, size, w, c, s) }
    pub fn label(&mut self, r: Rect, s: &str) { let c = self.t.text; self.cv.text_in(r, Align::Left, 13.5, Weight::Regular, c, s) }
    pub fn dim(&mut self, r: Rect, s: &str) { let c = self.t.dim; self.cv.text_in(r, Align::Left, 13.0, Weight::Regular, c, s) }
    pub fn para(&mut self, x: f32, y: f32, w: f32, s: &str) -> f32 { let c = self.t.dim; let l = font::wrap(s, 13.5, Weight::Regular, w); for (i, t) in l.iter().enumerate() { self.cv.text(x, y + i as f32 * 20.0, 13.5, Weight::Regular, c, t); } l.len() as f32 * 20.0 }

    pub fn btn(&mut self, r: Rect, label: &str, k: Kind) -> bool {
        let h = self.hit(hash(label) ^ ((r.x as u64) << 32 | r.y as u64), r, true); let t = &self.t;
        let (bg, fg) = match k { Kind::Primary => (t.accent, t.on_accent), Kind::Danger => (t.danger, rgb(0xffffff)), Kind::Plain => (if t.dark { rgb(0x363a43) } else { rgb(0xe9ecf0) }, t.text), Kind::Ghost => (0, t.accent) };
        let bg = if h.held { mix(bg | 0, rgb(0), 0.14) } else if h.hot { if k == Kind::Ghost { t.hover } else { mix(bg, rgb(if t.dark || k != Kind::Plain { 0xffffff } else { 0 }), 0.08) } } else { bg };
        let bg = if k == Kind::Ghost && h.held { t.press } else { bg };
        self.cv.rrect(r, 8.0, bg); self.cv.text_in(r.inset(4.0), Align::Center, 13.5, Weight::Medium, fg, label); self.kind("button", label); if h.focused { self.ring(r, 8.0); } h.clicked
    }
    pub fn icon_btn(&mut self, r: Rect, name: &str, on: bool, enabled: bool) -> bool {
        let id = hash(name) ^ ((r.x as u64) << 32 | r.y as u64); let h = if enabled { let h = self.hit(id, r, true); self.kind("button", name); h } else { Hit { hot: false, held: false, clicked: false, focused: false } }; let t = &self.t;
        let (bg, c) = (if h.held || on { t.press } else if h.hot { t.hover } else { 0 }, if !enabled { alpha(t.faint, 0.6) } else if on { t.accent } else { t.text });
        self.cv.rrect(r, 7.0, bg); icon(&mut self.cv, name, r.cx(), r.cy(), 18.0, c); if h.focused { self.ring(r, 7.0); } h.clicked
    }
    pub fn toggle(&mut self, x: f32, y: f32, key: &str, on: &mut bool) -> bool {
        let r = rect(x, y, 42.0, 24.0); let h = self.hit(hash(key), r, true); if h.clicked { *on = !*on; } self.kind(if *on { "switch, on" } else { "switch, off" }, key);
        let c = if *on { self.t.accent } else if self.t.dark { rgb(0x4a4f5a) } else { rgb(0xc9ced7) }; self.cv.rrect(r, 12.0, c); self.cv.circle(if *on { r.right() - 12.0 } else { r.x + 12.0 }, r.cy(), 9.0, rgb(0xffffff)); if h.focused { self.ring(r, 12.0); } h.clicked
    }
    pub fn slider(&mut self, r: Rect, key: &str, v: &mut f32, lo: f32, hi: f32, step: f32) -> bool {
        let h = self.hit(hash(key), r, true); let id = hash(key); let old = *v; self.kind("slider", &format!("{key} = {old}")); let tr = rect(r.x + 9.0, r.cy() - 2.5, r.w - 18.0, 5.0);
        if self.held == Some(id) { *v = lo + ((self.mouse.0 - tr.x) / tr.w).clamp(0.0, 1.0) * (hi - lo); }
        if h.focused { for k in &self.keys { match k.code { keys::LEFT => *v -= step, keys::RIGHT => *v += step, _ => {} } } }
        *v = ((*v / step).round() * step).clamp(lo, hi); let f = (*v - lo) / (hi - lo); let t = &self.t;
        self.cv.rrect(tr, 2.5, t.press); self.cv.rrect(rect(tr.x, tr.y, tr.w * f, tr.h), 2.5, t.accent); let cx = tr.x + tr.w * f; self.cv.circle(cx, r.cy() + 0.5, 9.5, 0x40000000); self.cv.circle(cx, r.cy(), 8.5, rgb(0xffffff)); if h.focused { self.ring(rect(cx - 8.5, r.cy() - 8.5, 17.0, 17.0), 8.5); } *v != old
    }
    pub fn segments(&mut self, r: Rect, opts: &[&str], sel: &mut usize) -> bool {
        let bg = if self.t.dark { self.t.field } else { rgb(0xe6e9ee) }; self.cv.rrect(r, 9.0, bg); let w = r.w / opts.len() as f32; let mut ch = false;
        for (i, o) in opts.iter().enumerate() { let c = rect(r.x + i as f32 * w, r.y, w, r.h).inset(3.0); let h = self.hit(hash(o) ^ r.y as u64 ^ (r.x as u64) << 20, c, true); if h.clicked && *sel != i { *sel = i; ch = true; } self.kind(if *sel == i { "option, chosen" } else { "option" }, o); let t = &self.t; if *sel == i { let f = if t.dark { rgb(0x3d424d) } else { rgb(0xffffff) }; self.cv.rrect(c, 7.0, f); } else if h.hot { self.cv.rrect(c, 7.0, t.hover); } let fg = if *sel == i { t.text } else { t.dim }; self.cv.text_in(c, Align::Center, 13.0, Weight::Medium, fg, o); if h.focused { self.ring(c, 7.0); } }
        ch
    }
    pub fn select(&mut self, r: Rect, key: &str, opts: &[String], sel: &mut usize) -> bool {
        let id = hash(key); let h = self.hit(id, r, true); self.kind("menu button", opts.get(*sel).map_or("", |s| s)); let bg = if self.t.dark { rgb(0x363a43) } else { rgb(0xe9ecf0) }; self.cv.rrect(r, 8.0, if h.hot { mix(bg, rgb(0x808080), 0.12) } else { bg });
        let c = self.t.text; self.cv.text_in(rect(r.x + 12.0, r.y, r.w - 36.0, r.h), Align::Left, 13.5, Weight::Regular, c, opts.get(*sel).map_or("", |s| s)); let d = self.t.dim; icon(&mut self.cv, "down", r.right() - 16.0, r.cy(), 14.0, d); if h.focused { self.ring(r, 8.0); }
        if h.clicked { self.menu(id, opts.to_vec(), r.x, r.bottom() + 4.0, r.w, Some(*sel)); }
        if let Some(i) = self.pick(id) { if i != *sel { *sel = i; return true; } } false
    }
    /// Open a popup menu; the choice arrives through `pick` with the same id.
    pub fn menu(&mut self, id: u64, mut items: Vec<String>, x: f32, y: f32, minw: f32, sel: Option<usize>) {
        let ask = self.rpressed && asks(); if ask { items.extend(["-".into(), ASK.into()]); }
        let w = items.iter().map(|s| font::width(s, 13.5, Weight::Regular) + 48.0).fold(minw.max(140.0), f32::max); let h = (items.len() as f32 * 28.0 + 12.0).min(self.h - 12.0);
        self.popup = Some(Popup { id, items, r: rect(x.min(self.w - w - 6.0).max(6.0), y.min(self.h - h - 6.0).max(6.0), w, h), sel, hover: None, fresh: true, ask }); self.again = true;
    }
    pub fn pick(&mut self, id: u64) -> Option<usize> { if self.picked.is_some_and(|p| p.0 == id) { self.picked.take().map(|p| p.1) } else { None } }
    fn draw_popup(&mut self) {
        let Some(mut p) = self.popup.take() else { return }; self.blocked = 0; self.covered(); let (r, t) = (p.r, self.t.clone()); let vis = ((r.h - 12.0) / 28.0) as usize; let off = p.sel.unwrap_or(0).saturating_sub(vis / 2).min(p.items.len().saturating_sub(vis));
        self.cv.shadow(r, 10.0, 24.0, 8.0, 0x60000000); let bg = if t.dark { rgb(0x2b2e36) } else { rgb(0xffffff) }; self.cv.rrect(r, 10.0, bg); self.cv.stroke_rrect(r, 10.0, 1.0, t.line);
        let at = |i: usize| rect(r.x + 6.0, r.y + 6.0 + i as f32 * 28.0, r.w - 12.0, 28.0);
        let m = (0..vis.min(p.items.len())).find(|i| at(*i).contains(self.mouse.0, self.mouse.1)).map(|i| i + off); if m.is_some() || p.fresh { p.hover = m; }
        let n = p.items.len(); let mut done = false;
        for k in std::mem::take(&mut self.keys) { match k.code { keys::ESC => done = true, keys::DOWN => p.hover = Some(p.hover.map_or(0, |h| (h + 1) % n)), keys::UP => p.hover = Some(p.hover.map_or(n - 1, |h| (h + n - 1) % n)), keys::ENTER => { if let Some(h) = p.hover { self.picked = Some((p.id, h)); } done = true; } _ => {} } }
        for i in off..(off + vis).min(n) { let q = at(i - off); let on = p.hover == Some(i); if p.items[i] != "-" { self.note(q, "menu item", &p.items[i]); } if p.items[i] == "-" { self.cv.fill(rect(q.x + 6.0, q.cy(), q.w - 12.0, 1.0), t.line); continue; } if on { self.cv.rrect(q, 6.0, t.accent); } let c = if on { t.on_accent } else { t.text }; if p.sel == Some(i) { icon(&mut self.cv, "check", q.x + 13.0, q.cy(), 14.0, c); } self.cv.text_in(rect(q.x + 26.0, q.y, q.w - 30.0, q.h), Align::Left, 13.5, Weight::Regular, c, &p.items[i]); }
        if (self.pressed || self.rpressed) && !p.fresh { if let Some(h) = m { if p.items[h] != "-" { self.picked = Some((p.id, h)); done = true; } } else { done = true; } }
        if p.ask && self.picked == Some((p.id, n - 1)) { self.picked = None; self.command("ask-agent"); }
        p.fresh = false; if done { self.again = true; self.held = None; } else { self.popup = Some(p); }
    }

    /// Clip to `r` and offset content by the scroll position. Returns (previous clip, y of the content's top).
    pub fn scroll(&mut self, r: Rect, s: &mut Scroll, content: f32) -> (IRect, f32) {
        let max = (content - r.h).max(0.0); if self.over(r) && self.wheel != 0.0 { s.y += self.wheel * 2.6; self.wheel = 0.0; }
        if max > 0.0 {
            let th = (r.h * r.h / content).max(30.0); let track = r.h - 6.0 - th; let b = rect(r.right() - 10.0, r.y + 3.0 + track * (s.y.clamp(0.0, max) / max), 10.0, th);
            if self.pressed && self.over(rect(r.right() - 12.0, r.y, 12.0, r.h)) { s.drag = Some(if b.contains(b.x + 1.0, self.mouse.1) { self.mouse.1 - b.y } else { th / 2.0 }); self.used = true; self.held = Some(1); }
            if !self.down { s.drag = None; } if let Some(d) = s.drag { s.y = (self.mouse.1 - d - r.y - 3.0) / track.max(1.0) * max; }
        }
        s.y = s.y.clamp(0.0, max).round(); (self.cv.push_clip(r), r.y - s.y)
    }
    pub fn end_scroll(&mut self, r: Rect, s: &Scroll, content: f32, old: IRect) {
        self.cv.clip = old; let max = content - r.h; if max <= 0.0 { return; } let th = (r.h * r.h / content).max(30.0); let y = r.y + 3.0 + (r.h - 6.0 - th) * (s.y / max); let wide = s.drag.is_some() || self.over(rect(r.right() - 12.0, r.y, 12.0, r.h)); let w = if wide { 7.0 } else { 5.0 }; let c = alpha(self.t.text, if wide { 0.45 } else { 0.25 }); self.cv.rrect(rect(r.right() - w - 3.0, y, w, th), w / 2.0, c);
    }
    /// Unified title area: drag to move, double-click to maximize. Call after the widgets placed on it.
    pub fn header(&mut self, r: Rect) {
        if self.pressed && !self.used && self.over(r) { self.used = true; if self.dbl { self.acts.push(Act::Maximize); } else { self.grabbed = Some(self.mouse); } }
        if let Some(g) = self.grabbed { if self.down && (g.0 - self.mouse.0).abs() + (g.1 - self.mouse.1).abs() > 3.0 { self.acts.push(Act::Move); self.grabbed = None; } }
    }
    /// Space taken by window buttons on each side of the header.
    pub fn insets(&self) -> (f32, f32) { (self.cfg.num("_left"), self.cfg.num("_right")) }

    /// Sidebar row; returns true when clicked.
    pub fn nav(&mut self, r: Rect, ic: &str, label: &str, on: bool) -> bool {
        let h = self.hit(hash(label) ^ 77, r, true); self.kind(if on { "page, open" } else { "page" }, label); let t = self.t.clone(); if on { self.cv.rrect(r, 8.0, if self.active { t.accent } else { t.press }); } else if h.hot { self.cv.rrect(r, 8.0, t.hover); }
        let c = if on && self.active { t.on_accent } else { t.text }; icon(&mut self.cv, ic, r.x + 18.0, r.cy(), 17.0, if on { c } else { t.accent }); self.cv.text_in(rect(r.x + 34.0, r.y, r.w - 40.0, r.h), Align::Left, 13.5, Weight::Medium, c, label); if h.focused { self.ring(r, 8.0); } h.clicked
    }

    /// Single-line text input. Returns (changed, submitted).
    pub fn field(&mut self, r: Rect, key: &str, v: &mut String, hint: &str, secret: bool) -> (bool, bool) {
        let id = hash(key); let hot = self.over(r); if self.blocked == 0 { self.order.push(id); } self.note(r, match (secret, self.focus == Some(id)) { (true, true) => "password, active", (true, _) => "password", (_, true) => "field, active", _ => "field" }, if v.is_empty() { "= (empty)" } else { "" }); if hot { self.cursor = 9; }
        let chars: Vec<char> = v.chars().collect(); let mut shown: String = if secret { "•".repeat(chars.len()) } else { v.clone() }; let inner = rect(r.x + 10.0, r.y, r.w - 20.0, r.h); let wpre = |s: &str, n: usize| font::width(&s.chars().take(n).collect::<String>(), 14.0, Weight::Regular);
        let was = self.focus == Some(id);
        if self.pressed && self.blocked == 0 { if hot { self.used = true; self.held = Some(id); self.focus = Some(id); let x = self.mouse.0 - inner.x + if was { self.edit.off } else { 0.0 }; let i = (0..=chars.len()).min_by(|a, b| (wpre(&shown, *a) - x).abs().total_cmp(&(wpre(&shown, *b) - x).abs())).unwrap_or(0); if self.dbl { self.edit.anchor = 0; self.edit.cur = chars.len(); self.held = None; } else { self.edit.cur = i; self.edit.anchor = i; } } else if was { self.focus = None; } }
        let foc = self.focus == Some(id) && self.blocked == 0; let (mut ch, mut sub) = (false, false);
        if foc {
            let mut c = chars; let e = &mut self.edit; e.cur = e.cur.min(c.len()); e.anchor = e.anchor.min(c.len());
            if self.held == Some(id) && self.down { let x = self.mouse.0 - inner.x + e.off; e.cur = (0..=c.len()).min_by(|a, b| (wpre(&shown, *a) - x).abs().total_cmp(&(wpre(&shown, *b) - x).abs())).unwrap_or(0); }
            let (a, b) = self.typed(&mut c, secret, false); ch = a; sub = b; if ch { *v = c.iter().collect(); shown = if secret { "•".repeat(c.len()) } else { v.clone() }; }
            let x = wpre(&shown, self.edit.cur); let e = &mut self.edit; if x - e.off > inner.w { e.off = x - inner.w } if x < e.off { e.off = x } e.off = e.off.min((font::width(&shown, 14.0, Weight::Regular) - inner.w).max(0.0));
        }
        let t = self.t.clone(); self.cv.rrect(r, 8.0, t.field); self.cv.stroke_rrect(r, 8.0, if foc { 2.0 } else { 1.0 }, if foc { t.accent } else { mix(t.line, t.line | 0x20000000, 0.5) });
        let old = self.cv.push_clip(rect(r.x + 8.0, r.y, r.w - 16.0, r.h)); let ty = r.y + (r.h - font::line_h(14.0)) / 2.0; let off = if foc { self.edit.off } else { 0.0 };
        if foc { let (a, b) = (self.edit.cur.min(self.edit.anchor), self.edit.cur.max(self.edit.anchor)); if a != b { let (xa, xb) = (wpre(&shown, a), wpre(&shown, b)); self.cv.fill(rect(inner.x + xa - off, ty - 1.0, xb - xa, 19.0), alpha(t.accent, 0.35)); } }
        if shown.is_empty() { self.cv.text(inner.x, ty, 14.0, Weight::Regular, t.faint, hint); } else { self.cv.text(inner.x - off, ty, 14.0, Weight::Regular, t.text, &shown); }
        if foc && self.active { let x = inner.x + wpre(&shown, self.edit.cur) - off; self.cv.fill(rect(x.min(r.right() - 10.0), ty - 1.0, 1.5, 19.0), t.accent); } self.cv.clip = old; (ch, sub)
    }
    /// Apply the waiting keys to the text being edited. Returns (changed, submitted).
    fn typed(&mut self, c: &mut Vec<char>, secret: bool, multi: bool) -> (bool, bool) {
        let (mut ch, mut sub, mut out, mut keep) = (false, false, vec![], vec![]); let e = &mut self.edit;
        for k in std::mem::take(&mut self.keys) {
            let (lo, hi) = (e.cur.min(e.anchor), e.cur.max(e.anchor)); let sh = k.mods & keys::SHIFT != 0; let ctrl = k.mods & keys::CTRL != 0;
            let word = |c: &[char], mut i: usize, back: bool| { if back { while i > 0 && c[i - 1].is_whitespace() { i -= 1 } while i > 0 && !c[i - 1].is_whitespace() { i -= 1 } } else { while i < c.len() && c[i].is_whitespace() { i += 1 } while i < c.len() && !c[i].is_whitespace() { i += 1 } } i };
            match k.code {
                keys::LEFT => { e.cur = if ctrl { word(&c, e.cur, true) } else if lo != hi && !sh { lo } else { e.cur.saturating_sub(1) }; if !sh { e.anchor = e.cur } } keys::RIGHT => { e.cur = if ctrl { word(&c, e.cur, false) } else if lo != hi && !sh { hi } else { (e.cur + 1).min(c.len()) }; if !sh { e.anchor = e.cur } }
                keys::HOME => { e.cur = 0; if !sh { e.anchor = 0 } } keys::END => { e.cur = c.len(); if !sh { e.anchor = e.cur } }
                keys::BACKSPACE | keys::DELETE => { let (a, b) = if lo != hi { (lo, hi) } else if k.code == keys::BACKSPACE { (if ctrl { word(&c, lo, true) } else { lo.saturating_sub(1) }, lo) } else { (lo, (lo + 1).min(c.len())) }; if a != b { c.drain(a..b); ch = true; } e.cur = a; e.anchor = a }
                keys::ENTER | keys::KPENTER if multi && sh => { c.splice(lo..hi, ['\n']); e.cur = lo + 1; e.anchor = e.cur; ch = true } keys::ENTER | keys::KPENTER => sub = true,
                _ if ctrl => match k.ch { Some('a') => { e.anchor = 0; e.cur = c.len() } Some(x @ ('c' | 'x')) if lo != hi && !secret => { out.push(c[lo..hi].iter().collect::<String>()); if x == 'x' { c.drain(lo..hi); e.cur = lo; e.anchor = lo; ch = true } } Some('v') => { let t: Vec<char> = self.clip.chars().filter(|c| !c.is_control() || multi && *c == '\n').collect(); let n = t.len(); c.splice(lo..hi, t); e.cur = lo + n; e.anchor = e.cur; ch = true } _ => keep.push(k) },
                _ => match k.ch { Some(x) if k.mods & (keys::ALT | keys::SUPER) == 0 => { c.splice(lo..hi, [x]); e.cur = lo + 1; e.anchor = e.cur; ch = true } _ => keep.push(k) },
            }
        }
        self.keys = keep; for t in out { self.copy(&t); } (ch, sub)
    }
    /// Height that `area` needs for this text: it grows with what is typed, up to `most` lines.
    pub fn area_h(&self, v: &str, w: f32, most: usize) -> f32 { let c: Vec<char> = v.chars().collect(); flow(&c, w - 24.0).len().clamp(1, most) as f32 * 20.0 + 18.0 }
    /// Text input with several lines: Enter submits, Shift+Enter starts a new line. Returns (changed, submitted).
    pub fn area(&mut self, r: Rect, key: &str, v: &mut String, hint: &str) -> (bool, bool) {
        let id = hash(key); let hot = self.over(r); if self.blocked == 0 { self.order.push(id); } self.note(r, if self.focus == Some(id) { "field, active" } else { "field" }, if v.is_empty() { "= (empty)" } else { "" }); if hot { self.cursor = 9; }
        let mut c: Vec<char> = v.chars().collect(); let q = rect(r.x + 12.0, r.y + 9.0, r.w - 24.0, r.h - 18.0); let mut l = flow(&c, q.w); let (mut ch, mut sub) = (false, false);
        let x_of = |c: &[char], l: &[(usize, usize)], i: usize| { let n = l.iter().rposition(|p| p.0 <= i).unwrap_or(0); (n, font::width(&c[l[n].0..i.clamp(l[n].0, l[n].1.max(l[n].0))].iter().collect::<String>(), 14.0, Weight::Regular)) };
        let at = |c: &[char], l: &[(usize, usize)], n: usize, x: f32| { let p = l[n.min(l.len() - 1)]; let mut w = 0.0; for i in p.0..p.1 { let d = font::width(c[i].encode_utf8(&mut [0; 4]), 14.0, Weight::Regular); if x < w + d / 2.0 { return i; } w += d; } p.1 };
        let was = self.focus == Some(id); let line = |my: f32, off: f32| (((my - q.y + off) / 20.0).max(0.0)) as usize;
        if self.pressed && self.blocked == 0 { if hot { self.used = true; self.held = Some(id); self.focus = Some(id); if !was { self.edit.off = 0.0; } let i = at(&c, &l, line(self.mouse.1, self.edit.off), self.mouse.0 - q.x); self.edit.cur = i; self.edit.anchor = i; if self.dbl { self.edit.anchor = 0; self.edit.cur = c.len(); self.held = None; } } else if was { self.focus = None; } }
        let foc = self.focus == Some(id) && self.blocked == 0;
        if foc {
            self.edit.cur = self.edit.cur.min(c.len()); self.edit.anchor = self.edit.anchor.min(c.len()); if self.held == Some(id) && self.down { self.edit.cur = at(&c, &l, line(self.mouse.1, self.edit.off), self.mouse.0 - q.x); }
            let mut rest = vec![];
            for k in std::mem::take(&mut self.keys) {
                let (n, x) = x_of(&c, &l, self.edit.cur); let sh = k.mods & keys::SHIFT != 0; let ctrl = k.mods & keys::CTRL != 0;
                let to = match k.code { keys::UP => Some(if n == 0 { 0 } else { at(&c, &l, n - 1, x) }), keys::DOWN => Some(if n + 1 >= l.len() { c.len() } else { at(&c, &l, n + 1, x) }), keys::HOME if !ctrl => Some(l[n].0), keys::END if !ctrl => Some(l[n].1), _ => None };
                if let Some(i) = to { self.edit.cur = i; if !sh { self.edit.anchor = i; } continue; }
                self.keys = vec![k]; let (a, b) = self.typed(&mut c, false, true); if a { ch = true; l = flow(&c, q.w); } sub |= b; rest.append(&mut self.keys);
            }
            self.keys = rest; if ch { *v = c.iter().collect(); } let y = x_of(&c, &l, self.edit.cur).0 as f32 * 20.0; let e = &mut self.edit; e.off = e.off.min(y).max(y + 20.0 - q.h).clamp(0.0, (l.len() as f32 * 20.0 - q.h).max(0.0));
            if hot && self.wheel != 0.0 { self.edit.off = (self.edit.off + self.wheel * 2.6).clamp(0.0, (l.len() as f32 * 20.0 - q.h).max(0.0)); self.wheel = 0.0; }
        }
        let t = self.t.clone(); self.cv.rrect(r, 10.0, t.field); self.cv.stroke_rrect(r, 10.0, if foc { 2.0 } else { 1.0 }, if foc { t.accent } else { mix(t.line, t.line | 0x20000000, 0.5) });
        let old = self.cv.push_clip(rect(r.x + 8.0, r.y + 5.0, r.w - 16.0, r.h - 10.0)); let off = if foc { self.edit.off } else { 0.0 }; let (a, b) = (self.edit.cur.min(self.edit.anchor), self.edit.cur.max(self.edit.anchor));
        if c.is_empty() { self.cv.text(q.x, q.y + 1.0, 14.0, Weight::Regular, t.faint, hint); }
        for (n, (i, j)) in l.iter().enumerate() {
            let y = q.y + n as f32 * 20.0 - off; if y < q.y - 24.0 || y > q.bottom() + 4.0 { continue; } let w = |k: usize| font::width(&c[*i..k.clamp(*i, *j)].iter().collect::<String>(), 14.0, Weight::Regular);
            if foc && a != b && a <= *j && b > *i { let (x0, x1) = (w(a), w(b) + if b > *j { 5.0 } else { 0.0 }); self.cv.fill(rect(q.x + x0, y, x1 - x0, 20.0), alpha(t.accent, 0.35)); }
            self.cv.text(q.x, y + 1.0, 14.0, Weight::Regular, t.text, &c[*i..*j].iter().collect::<String>());
        }
        if foc && self.active { let (n, x) = x_of(&c, &l, self.edit.cur); self.cv.fill(rect(q.x + x, q.y + n as f32 * 20.0 - off, 1.5, 19.0), t.accent); } self.cv.clip = old; (ch, sub)
    }
    pub fn focus_field(&mut self, key: &str, select: Option<usize>) { self.focus = Some(hash(key)); self.edit = Edit { cur: select.unwrap_or(usize::MAX), anchor: if select.is_some() { 0 } else { usize::MAX }, off: 0.0 }; self.again = true; }

    /// Dim the window and draw a dialog card; returns the content area.
    pub fn dialog(&mut self, w: f32, h: f32, title: &str) -> Rect {
        self.covered();
        let f = rect(0.0, 0.0, self.w, self.h); self.cv.fill(f, 0x66000000); let r = rect(((self.w - w) / 2.0).round(), ((self.h - h) / 2.0 - 10.0).round().max(8.0), w, h); let t = self.t.clone();
        self.cv.shadow(r, 14.0, 34.0, 12.0, 0x70000000); self.cv.rrect(r, 14.0, if t.dark { rgb(0x282b32) } else { rgb(0xffffff) }); self.cv.stroke_rrect(r, 14.0, 1.0, t.line); self.cv.text(r.x + 22.0, r.y + 20.0, 16.0, Weight::Bold, t.text, title); rect(r.x + 22.0, r.y + 50.0, w - 44.0, h - 72.0)
    }
    pub fn key(&mut self, code: u32) -> bool { if self.blocked > 0 { return false; } let n = self.keys.len(); self.keys.retain(|k| k.code != code); n != self.keys.len() }
}
/// Break text into lines that fit: (start, end) of each, without the space or line break at the end.
fn flow(c: &[char], w: f32) -> Vec<(usize, usize)> {
    let mut v = vec![]; let (mut s, mut x, mut sp) = (0, 0.0, None);
    for i in 0..c.len() {
        if c[i] == '\n' { v.push((s, i)); s = i + 1; x = 0.0; sp = None; continue; }
        x += font::width(c[i].encode_utf8(&mut [0; 4]), 14.0, Weight::Regular); if c[i] == ' ' { sp = Some(i); continue; }
        if x > w && i > s { let b = match sp { Some(p) if p > s => (p, p + 1), _ => (i, i) }; v.push((s, b.0)); s = b.1; sp = None; x = font::width(&c[s..=i].iter().collect::<String>(), 14.0, Weight::Regular); }
    }
    v.push((s, c.len())); v
}
/// Join pieces of text that sit next to each other on the same line.
fn lines(mut v: Vec<(Rect, String)>) -> Vec<(Rect, String)> {
    v.sort_by(|a, b| ((a.0.cy() / 4.0).round(), a.0.x).partial_cmp(&((b.0.cy() / 4.0).round(), b.0.x)).unwrap()); let mut out: Vec<(Rect, String)> = vec![];
    for (r, s) in v {
        if let Some((q, t)) = out.last_mut() { let gap = r.x - q.right(); let one = q.h * 0.62; if (q.cy() - r.cy()).abs() < 4.0 && gap > -4.0 && gap < one * 4.5 { if gap > one * 0.35 { t.push_str(&" ".repeat(((gap / one).round() as usize).clamp(1, 4))); } t.push_str(&s); q.w = r.right() - q.x; continue; } }
        out.push((r, s));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn text_flows() {
        let f = |s: &str, w| { let c: Vec<char> = s.chars().collect(); flow(&c, w).into_iter().map(|(a, b)| c[a..b].iter().collect::<String>()).collect::<Vec<_>>() };
        assert_eq!(f("", 100.0), [""]); assert_eq!(f("one\n\ntwo\n", 500.0), ["one", "", "two", ""]); let l = f("the quick brown fox jumps over the lazy dog", 90.0); assert!(l.len() > 2 && l.join(" ") == "the quick brown fox jumps over the lazy dog", "{l:?}"); assert_eq!(f(&"x".repeat(60), 100.0).concat(), "x".repeat(60));
    }
}
