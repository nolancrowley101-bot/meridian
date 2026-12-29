//! The Timeline app: finds what the user had open, in plain words. It reads what the desktop wrote down (src/timeline.rs).
use crate::client::ui::{Scroll, HEADER};
use crate::client::{App, Kind, Ui};
use crate::gfx::icons::{app_icon, icon};
use crate::gfx::*;
use crate::keys;
use crate::timeline::{self, Entry};
use std::time::{Duration, Instant};

pub struct Timeline { q: String, was: String, read: Instant, list: Vec<(Entry, i64)>, when: String, scroll: Scroll, sel: usize, panel: bool, pscroll: Scroll, apps: Vec<(String, String)>, note: String, sure: bool, dirty: bool, fresh: bool }
impl Timeline {
    pub fn new(a: &str) -> Timeline { let mut apps: Vec<(String, String)> = crate::server::shell::load_apps().into_iter().filter(|a| !["timeline", "welcome", "installer", "launcher"].contains(&a.id.as_str())).map(|a| (a.id, a.name)).collect(); apps.sort_by_key(|a| a.1.to_lowercase()); Timeline { q: a.into(), was: "\0".into(), read: Instant::now(), list: vec![], when: String::new(), scroll: Scroll::default(), sel: 0, panel: false, pscroll: Scroll::default(), apps, note: String::new(), sure: false, dirty: false, fresh: true } }
    fn look(&mut self) { if self.was == self.q && !self.dirty && self.read.elapsed() < Duration::from_secs(10) { return; } if self.was != self.q { self.sel = 0; self.scroll = Scroll::default(); self.note.clear(); } self.was = self.q.clone(); self.dirty = false; self.read = Instant::now(); let q = timeline::understand(&self.q, unsafe { libc::time(std::ptr::null_mut()) }); self.list = timeline::search(&q, 400); self.when = q.when; }
    fn open(&mut self, i: usize, ui: &mut Ui) { let Some((e, _)) = self.list.get(i) else { return }; if e.at.starts_with('/') && !std::path::Path::new(&e.at).exists() { self.note = format!("“{}” is not at {} any more. It may have been moved or deleted.", e.title, e.at); return; } ui.command(&format!("reopen {}\t{}", e.app, e.at)); }
}
fn clock(t: i64, h24: bool) -> String { let m = timeline::local(t); if h24 { format!("{}:{:02}", m.tm_hour, m.tm_min) } else { format!("{}:{:02} {}", (m.tm_hour + 11) % 12 + 1, m.tm_min, if m.tm_hour < 12 { "AM" } else { "PM" }) } }
fn day(t: i64) -> String { let up = |s: &str| s[..1].to_uppercase() + &s[1..]; let m = timeline::local(t); let n = timeline::local(unsafe { libc::time(std::ptr::null_mut()) }); let d = format!("{}, {} {}", up(timeline::DAYS[m.tm_wday as usize]), up(timeline::MONTHS[m.tm_mon as usize]), m.tm_mday); if m.tm_year != n.tm_year { return format!("{d}, {}", m.tm_year + 1900); } match n.tm_yday - m.tm_yday { 0 => "Today".into(), 1 => "Yesterday".into(), _ => d } }
fn long(s: i64) -> String { match s { ..=59 => format!("{s} sec"), 60..=3599 => format!("{} min", s / 60), _ => format!("{} h {} min", s / 3600, s % 3600 / 60) } }
fn place(e: &Entry) -> String { if let Some(u) = e.at.strip_prefix("https://").or(e.at.strip_prefix("http://")) { return u.split('/').next().unwrap_or("").trim_start_matches("www.").into(); } let p = e.at.trim_start_matches("file://"); if p.is_empty() { return e.name.clone(); } let h = crate::config::home(); let p = p.strip_prefix(&h).map_or(p.to_string(), |r| format!("Home{r}")); format!("{} · {}", e.name, p.rsplit_once('/').map_or("", |x| x.0).replace('/', " › ").trim_start_matches(" › ")) }

impl App for Timeline {
    fn title(&self) -> String { "Timeline".into() }
    fn menus(&self) -> String { "Timeline\n\tSearch|ctrl+f|find\n\tSettings…|ctrl+,|panel\n\t-\n\tClose|ctrl+w|close\n".into() }
    fn menu(&mut self, id: &str, ui: &mut Ui) { match id { "find" => ui.focus_field("tl-q", Some(0)), "panel" => self.panel = true, "close" => ui.acts.push(crate::client::Act::Close), _ => {} } }
    fn frame(&mut self, ui: &mut Ui) {
        let t = ui.t.clone(); let on = ui.cfg.on("timeline"); let h24 = ui.cfg.on("clock.24h"); self.look(); ui.after(10_000); let (l, r) = ui.insets(); let quiet = self.panel; ui.block(quiet);
        ui.cv.fill(rect(0.0, 0.0, ui.w, HEADER), t.side); ui.cv.fill(rect(0.0, HEADER - 1.0, ui.w, 1.0), t.line); let body = rect(0.0, HEADER, ui.w, ui.h - HEADER);
        if !on && self.list.is_empty() && self.q.is_empty() {
            ui.header(rect(0.0, 0.0, ui.w, HEADER)); let (cx, w) = (ui.w / 2.0, (ui.w - 80.0).min(480.0)); let y = body.y + (body.h - 420.0).max(0.0) / 2.0; app_icon(&mut ui.cv, "timeline", rect(cx - 40.0, y, 80.0, 80.0)); ui.cv.text_in(rect(0.0, y + 98.0, ui.w, 32.0), Align::Center, 22.0, Weight::Bold, t.text, "Find what you had open");
            let mut y = y + 140.0; y += ui.para(cx - w / 2.0, y, w, "Meridian can remember which documents, pages and apps you had in front of you. Later you ask for them in your own words, like “the PDF I had open on Tuesday”.") + 16.0;
            for (ic, s) in [("lock", "It stays on this computer. Agents and phones cannot read it."), ("eye-off", "Private windows, passwords and what you type are never kept."), ("clock", "After 30 days it is deleted. You can forget any part of it at once."), ("check", "You choose apps that it leaves out.")] { icon(&mut ui.cv, ic, cx - w / 2.0 + 9.0, y + 10.0, 17.0, t.accent); ui.label(rect(cx - w / 2.0 + 30.0, y, w - 30.0, 20.0), s); y += 29.0; }
            if ui.btn(rect(cx - 80.0, y + 14.0, 160.0, 36.0), "Turn On", Kind::Primary) { ui.cfg.set("timeline", "true"); ui.command("set timeline true"); ui.again = true; } ui.unblock(quiet); return;
        }
        let x = l.max(16.0) + 8.0; let fr = rect(x, 7.0, ui.w - x - r.max(12.0) - 44.0, 30.0); if std::mem::take(&mut self.fresh) { ui.focus_field("tl-q", None); } let mut q = self.q.clone(); let (changed, go) = ui.field(fr, "tl-q", &mut q, "The PDF I had open on Tuesday", false); self.q = q; if changed { self.look(); ui.again = true; }
        if ui.icon_btn(rect(ui.w - r.max(12.0) - 34.0, 7.0, 30.0, 30.0), "settings", self.panel, true) { self.panel = true; } ui.kind("button", "Timeline settings"); ui.header(rect(0.0, 0.0, ui.w, HEADER));
        if ui.key(keys::DOWN) { self.sel = (self.sel + 1).min(self.list.len().saturating_sub(1)); } if ui.key(keys::UP) { self.sel = self.sel.saturating_sub(1); } if go { self.open(self.sel, ui); }
        let mut top = body.y; if !on { ui.cv.fill(rect(0.0, top, ui.w, 44.0), alpha(t.accent, 0.12)); ui.label(rect(20.0, top, ui.w - 180.0, 44.0), "Timeline is off. Nothing new is remembered."); if ui.btn(rect(ui.w - 116.0, top + 7.0, 96.0, 30.0), "Turn On", Kind::Primary) { ui.cfg.set("timeline", "true"); ui.command("set timeline true"); } top += 44.0; }
        if !self.note.is_empty() { let n = self.note.clone(); ui.cv.fill(rect(0.0, top, ui.w, 40.0), alpha(t.danger, 0.12)); ui.label(rect(20.0, top, ui.w - 40.0, 40.0), &n); top += 40.0; }
        let area = rect(0.0, top, ui.w, ui.h - top); let head = if self.q.trim().is_empty() { String::new() } else { format!("{}{}", match self.list.len() { 0 => "Nothing".into(), 1 => "1 match".into(), n => format!("{n} matches") }, if self.when.is_empty() { String::new() } else { format!(" · {}", self.when) }) };
        if self.list.is_empty() { let (a, b) = if self.q.trim().is_empty() { ("Nothing here yet", "What you have open from now on shows up here.") } else { ("Nothing found", "Try fewer words, or another day.") }; icon(&mut ui.cv, "clock", area.cx(), area.cy() - 46.0, 44.0, t.faint); ui.cv.text_in(rect(0.0, area.cy() - 8.0, ui.w, 24.0), Align::Center, 15.0, Weight::Bold, t.text, a); ui.cv.text_in(rect(0.0, area.cy() + 16.0, ui.w, 22.0), Align::Center, 13.5, Weight::Regular, t.dim, &format!("{b}{}", if self.when.is_empty() { String::new() } else { format!(" Meridian looked at: {}.", self.when) })); }
        else {
            let mut hs = vec![]; let mut last = String::new(); let mut y = if head.is_empty() { 6.0 } else { 34.0 }; for (e, _) in &self.list { let d = day(e.end); if d != last { hs.push((y, d.clone())); y += 38.0; last = d; } y += 52.0; } let total = y + 14.0; let mut s = self.scroll; let (old, y0) = ui.scroll(area, &mut s, total); if !head.is_empty() { ui.dim(rect(24.0, y0 + 8.0, ui.w - 48.0, 24.0), &head); }
            let mut y = y0 + if head.is_empty() { 6.0 } else { 34.0 }; let mut last = String::new(); let (mut open, mut gone) = (None, None);
            for (i, (e, n)) in self.list.iter().enumerate() {
                let d = day(e.end); if d != last { if y + 38.0 > area.y && y < area.bottom() { ui.cv.text_in(rect(24.0, y + 8.0, ui.w - 48.0, 26.0), Align::Left, 14.5, Weight::Bold, t.text, &d); } y += 38.0; last = d; }
                let q = rect(14.0, y, ui.w - 28.0, 50.0); y += 52.0; if q.bottom() < area.y || q.y > area.bottom() { continue; } let h = ui.hit(9000 + i as u64, q, false); ui.kind("entry", &e.title); if h.hot || i == self.sel { ui.cv.rrect(q, 9.0, if h.hot { t.hover } else { t.card }); }
                app_icon(&mut ui.cv, &e.app, rect(q.x + 10.0, q.y + 9.0, 32.0, 32.0)); let w = q.w - 250.0; ui.cv.text_in(rect(q.x + 54.0, q.y + 6.0, w, 20.0), Align::Left, 13.5, Weight::Medium, t.text, e.title.trim_end_matches(" — Mozilla Firefox")); ui.cv.text_in(rect(q.x + 54.0, q.y + 25.0, w, 18.0), Align::Left, 12.5, Weight::Regular, t.dim, &place(e));
                if ui.over(q) { let b = rect(q.right() - 38.0, q.y + 10.0, 30.0, 30.0); if ui.icon_btn(b, "trash", false, true) { gone = Some(i); } ui.kind("button", &format!("Forget {}", e.title)); } ui.cv.text_in(rect(q.right() - 200.0, q.y, 154.0, 50.0), Align::Right, 12.5, Weight::Regular, t.dim, &format!("{} · {}", clock(e.start, h24), long(*n))); if h.clicked && gone.is_none() { open = Some(i); }
            } ui.end_scroll(area, &s, total, old); self.scroll = s;
            if let Some(i) = gone { timeline::forget(0, Some(&self.list[i].0)); self.dirty = true; ui.again = true; } else if let Some(i) = open { self.sel = i; self.open(i, ui); ui.again = true; }
        }
        ui.unblock(quiet); if self.panel { self.panel(ui, on); }
    }
}
impl Timeline {
    fn panel(&mut self, ui: &mut Ui, on: bool) {
        let t = ui.t.clone(); let h = (ui.h - 60.0).min(500.0); let r = ui.dialog(460.0, h, "Timeline"); let (x, w) = (r.x, r.w); let mut y = r.y; let set = |ui: &mut Ui, k: &str, v: &str| { ui.cfg.set(k, v); ui.command(&format!("set {k} {v}")); };
        ui.label(rect(x, y, w - 60.0, 26.0), "Remember what I have open"); let mut v = on; if ui.toggle(x + w - 42.0, y + 1.0, "tl-on", &mut v) { set(ui, "timeline", if v { "true" } else { "false" }); } y += 40.0;
        ui.label(rect(x, y, 160.0, 30.0), "Keep it for"); let days = ["7", "30", "90"]; let mut s = days.iter().position(|d| *d == ui.cfg.get("timeline.days")).unwrap_or(1); if ui.segments(rect(x + w - 250.0, y, 250.0, 30.0), &["1 week", "30 days", "3 months"], &mut s) { set(ui, "timeline.days", days[s]); } y += 44.0;
        ui.text(x, y, 13.5, Weight::Bold, t.text, "Leave these apps out"); y += 26.0; let area = rect(x, y, w, r.bottom() - y - 88.0); ui.cv.rrect(area, 10.0, t.card); let skip: Vec<String> = ui.cfg.get("timeline.skip").split(',').filter(|s| !s.is_empty()).map(String::from).collect(); let total = self.apps.len() as f32 * 36.0 + 8.0; let mut sc = self.pscroll; let (old, y0) = ui.scroll(area, &mut sc, total); let mut flip = None;
        for (i, (id, name)) in self.apps.iter().enumerate() { let q = rect(x + 12.0, y0 + 4.0 + i as f32 * 36.0, w - 24.0, 36.0); if q.bottom() < area.y || q.y > area.bottom() { continue; } app_icon(&mut ui.cv, id, rect(q.x, q.y + 6.0, 24.0, 24.0)); ui.label(rect(q.x + 34.0, q.y, q.w - 90.0, 36.0), name); let mut v = skip.contains(id); if ui.toggle(q.right() - 42.0, q.y + 6.0, &format!("tl-skip-{id}"), &mut v) { flip = Some((id.clone(), v)); } }
        ui.end_scroll(area, &sc, total, old); self.pscroll = sc; if let Some((id, v)) = flip { let mut s = skip; s.retain(|x| *x != id); if v { s.push(id); } let v = s.join(","); if v.is_empty() { ui.cfg.set("timeline.skip", ""); ui.command("unset timeline.skip"); } else { set(ui, "timeline.skip", &v); } }
        y = area.bottom() + 12.0; let now = unsafe { libc::time(std::ptr::null_mut()) }; let mut m = timeline::local(now); m.tm_hour = 0; m.tm_min = 0; m.tm_sec = 0; let zero = unsafe { libc::mktime(&mut m) };
        for (i, (n, from)) in [("Forget Last Hour", now - 3600), ("Forget Today", zero), (if self.sure { "Really Everything?" } else { "Forget Everything" }, 0)].into_iter().enumerate() { let bw = (w - 16.0) / 3.0; if ui.btn(rect(x + i as f32 * (bw + 8.0), y, bw, 32.0), n, if i == 2 && self.sure { Kind::Danger } else { Kind::Plain }) { if i == 2 && !self.sure { self.sure = true; } else { self.sure = false; timeline::forget(from, None); self.dirty = true; } } }
        if ui.btn(rect(x + w - 90.0, r.bottom() - 34.0, 90.0, 34.0), "Done", Kind::Primary) || ui.key(keys::ESC) { self.panel = false; self.sure = false; ui.again = true; }
    }
}
