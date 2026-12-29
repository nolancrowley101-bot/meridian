//! The parts of Settings that deal with the machine: Wi-Fi, Bluetooth, sound, and updates with their snapshots. What is
//! shown comes from the files the service manager keeps in /run/status; what the user does goes back to it as requests.
use super::settings::{set, Row};
use crate::client::{Kind, Ui};
use crate::gfx::icons::icon;
use crate::gfx::*;
use crate::json::J;
use crate::wire::init_call;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub fn status(name: &str) -> J { std::fs::read_to_string(format!("/run/status/{name}")).ok().and_then(|s| J::parse(&s).ok()).unwrap_or(J::Null) }
/// One request at a time, away from the window so that it never stops responding.
#[derive(Default, Clone)]
pub struct Later(Arc<Mutex<(bool, String, Option<Result<String, String>>)>>);
impl Later {
    pub fn go(&self, tag: &str, q: String) { let me = self.0.clone(); { let mut g = me.lock().unwrap(); if g.0 { return; } *g = (true, tag.into(), None); } std::thread::spawn(move || { let r = init_call(&q); let mut g = me.lock().unwrap(); g.0 = false; g.2 = Some(r); }); }
    pub fn busy(&self) -> bool { self.0.lock().unwrap().0 }
    pub fn at(&self) -> String { let g = self.0.lock().unwrap(); if g.0 { g.1.clone() } else { String::new() } }
    pub fn done(&self) -> Option<(String, Result<String, String>)> { let mut g = self.0.lock().unwrap(); let t = g.1.clone(); g.2.take().map(|r| (t, r)) }
}
#[derive(Default)]
pub struct Hw { seen: Option<Instant>, wifi: J, blue: J, sound: J, open: String, pw: String, hidden: String, late: Later, note: (String, bool), vol: [f32; 2], sent: Option<Instant>, up: J, snaps: Vec<[String; 4]>, room: (u64, u64, bool), job: Option<(u32, String)>, sure: String, looked: bool }
fn bars(ui: &mut Ui, x: f32, cy: f32, level: i64) { let t = ui.t.clone(); let n = match level { -55..=0 => 4, -67..=-56 => 3, -78..=-68 => 2, _ => 1 }; for i in 0..4 { let h = 5.0 + i as f32 * 4.0; ui.cv.rrect(rect(x + i as f32 * 5.5, cy + 8.0 - h, 3.5, h), 1.0, if i < n { t.text } else { alpha(t.text, 0.22) }); } }
pub fn date(t: i64) -> String { unsafe { let mut m: libc::tm = std::mem::zeroed(); libc::localtime_r(&t, &mut m); let mut n: libc::tm = std::mem::zeroed(); let now = libc::time(std::ptr::null_mut()); libc::localtime_r(&now, &mut n); let d = if m.tm_year == n.tm_year && m.tm_yday == n.tm_yday { "Today".into() } else if now - t < 172800 && (n.tm_yday - m.tm_yday == 1 || n.tm_yday == 0) { "Yesterday".into() } else { format!("{} {}", ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][m.tm_mon as usize % 12], m.tm_mday) }; format!("{d}, {:02}:{:02}", m.tm_hour, m.tm_min) } }
impl Hw {
    fn look(&mut self, ui: &mut Ui) {
        if self.seen.is_none_or(|t| t.elapsed() > Duration::from_millis(600)) { self.seen = Some(Instant::now()); self.wifi = status("wifi"); self.blue = status("bluetooth"); self.sound = status("sound"); } ui.after(700);
        if let Some((tag, r)) = self.late.done() { match (&r, tag.as_str()) { (Ok(_), t) if t.starts_with("join") => { self.open.clear(); self.pw.clear(); self.hidden.clear(); self.note.0.clear(); } (Ok(m), "snap") => { self.note = (if m.is_empty() { "Done.".into() } else { "The snapshot was made.".into() }, true); self.looked = false; } (Ok(_), "back") => self.note = ("Restart the computer to go back. Until then nothing changes.".into(), true), (Ok(_), "previous") => self.note = ("The earlier version starts the next time you restart.".into(), true), (Ok(_), _) => self.note.0.clear(), (Err(e), _) => self.note = (e.clone(), false) } self.seen = None; ui.again = true; }
    }
    fn say(&mut self, ui: &mut Ui, c: &mut Row) { let (m, ok) = self.note.clone(); if m.is_empty() { return; } let t = ui.t.clone(); icon(&mut ui.cv, if ok { "check" } else { "warning" }, c.x + 9.0, c.y + 10.0, 16.0, if ok { t.good } else { t.danger }); for l in font::wrap(&m, 13.5, Weight::Medium, c.w - 30.0) { ui.text(c.x + 26.0, c.y + 1.0, 13.5, Weight::Medium, if ok { t.good } else { t.danger }, &l); c.y += 20.0; } c.y += 14.0; }
    fn none(&self, ui: &mut Ui, c: &mut Row, ic: &str, title: &str, text: &str) { let t = ui.t.clone(); icon(&mut ui.cv, ic, c.x + c.w / 2.0, c.y + 60.0, 40.0, t.faint); ui.cv.text_in(rect(c.x, c.y + 96.0, c.w, 26.0), Align::Center, 16.0, Weight::Bold, t.text, title); let w = (c.w - 60.0).min(460.0); c.y += 132.0; c.y += ui.para(c.x + (c.w - w) / 2.0, c.y, w, text); }

    pub fn wifi(&mut self, ui: &mut Ui, c: &mut Row) {
        self.look(ui); let j = self.wifi.clone(); let t = ui.t.clone();
        if !j["card"].on() { return self.none(ui, c, "wifi", "No Wi-Fi card found", "In a virtual machine the network comes from the computer it runs on, so there is nothing to choose here. On a real computer, a card that is too new or needs a driver Meridian does not have yet does not show up."); }
        c.card(ui, 1); let r = c.line(ui, "Wi-Fi"); let mut on = j["on"].on(); if ui.toggle(r.right() - 42.0, r.y + 13.0, "wifi-on", &mut on) { self.late.go("on", format!("wifi {}", if on { "on" } else { "off" })); } if j["state"].str() == "connected" { ui.cv.text_in(rect(r.x + 60.0, r.y, r.w - 120.0, 50.0), Align::Right, 13.0, Weight::Regular, t.dim, &format!("{} {}", j["name"].str(), j["address"].str())); } c.y += 20.0; self.say(ui, c); if !on { return; }
        let v = j["nets"].arr().to_vec(); c.head(ui, "Networks"); let at = self.late.at(); if v.is_empty() { c.card(ui, 1); let r = c.line(ui, ""); ui.dim(r, "Looking for networks…"); }
        if !v.is_empty() {
            let opened = v.iter().any(|n| n["id"].str() == self.open); let h = v.len() as f32 * 50.0 + if opened { 52.0 } else { 0.0 }; ui.cv.rrect(rect(c.x, c.y, c.w, h), 12.0, t.card); ui.cv.stroke_rrect(rect(c.x, c.y, c.w, h), 12.0, 1.0, t.line);
            for (i, n) in v.iter().enumerate() {
                if i > 0 { ui.cv.fill(rect(c.x + 16.0, c.y, c.w - 32.0, 1.0), t.line); } let r = rect(c.x + 16.0, c.y, c.w - 32.0, 50.0); bars(ui, r.x, r.cy(), n["level"].int()); let id = n["id"].str().to_string(); let lk = n["lock"].str(); if lk != "open" { icon(&mut ui.cv, "lock", r.x + 36.0, r.cy(), 13.0, t.dim); } ui.cv.text_in(rect(r.x + 50.0, r.y, r.w - 250.0, 50.0), Align::Left, 13.5, if n["on"].on() { Weight::Bold } else { Weight::Regular }, t.text, n["name"].str());
                let mut x = r.right(); let pending = at == format!("join {id}");
                if n["known"].on() { x -= 72.0; if ui.btn(rect(x, r.y + 9.0, 72.0, 32.0), &format!("Forget{}", "\u{200b}".repeat(i)), Kind::Plain) { self.late.go("forget", format!("wifi forget {id}")); } x -= 8.0; }
                if n["on"].on() { icon(&mut ui.cv, "check", x - 12.0, r.cy(), 16.0, t.good); } else if pending { ui.cv.text_in(rect(x - 100.0, r.y, 100.0, 50.0), Align::Right, 13.0, Weight::Regular, t.dim, "Connecting…"); }
                else if self.open != id { x -= 84.0; if ui.btn(rect(x, r.y + 9.0, 84.0, 32.0), &format!("Connect{}", "\u{200b}".repeat(i)), Kind::Plain) { self.note.0.clear(); if n["known"].on() || lk == "open" { self.late.go(&format!("join {id}"), format!("wifi join {id}")); } else { self.open = id.clone(); self.pw.clear(); ui.focus_field("wifi-pw", None); } } } c.y += 50.0;
                if self.open == id && !n["on"].on() { let mut p = self.pw.clone(); let (_, go) = ui.field(rect(r.x + 50.0, c.y + 2.0, r.w - 50.0 - 188.0, 34.0), "wifi-pw", &mut p, "Password of the network", true); self.pw = p; if ui.btn(rect(r.right() - 180.0, c.y + 2.0, 84.0, 34.0), "Cancel", Kind::Plain) { self.open.clear(); } else if ui.btn(rect(r.right() - 88.0, c.y + 2.0, 88.0, 34.0), "Join", Kind::Primary) || go { self.late.go(&format!("join {id}"), format!("wifi join {id} {}", self.pw)); } c.y += 52.0; } else if self.open == id { c.y += 52.0; }
            }
        }
        c.y += 20.0; c.head(ui, "Hidden network"); let mut h = self.hidden.clone(); let mut p = if self.open.is_empty() { self.pw.clone() } else { String::new() }; let w = (c.w - 116.0) / 2.0; ui.field(rect(c.x, c.y, w, 34.0), "wifi-name", &mut h, "Exact name", false); ui.field(rect(c.x + w + 8.0, c.y, w, 34.0), "wifi-pw2", &mut p, "Password, if it has one", true); self.hidden = h; if self.open.is_empty() { self.pw = p; }
        if ui.btn(rect(c.x + c.w - 100.0, c.y, 100.0, 34.0), "Join Hidden", Kind::Plain) && !self.hidden.is_empty() { let id: String = self.hidden.bytes().map(|b| format!("{b:02x}")).collect(); self.late.go(&format!("join {id}"), format!("wifi join {id} {}", self.pw)); } c.y += 34.0;
    }

    pub fn bluetooth(&mut self, ui: &mut Ui, c: &mut Row) {
        self.look(ui); let j = self.blue.clone(); let t = ui.t.clone(); if !j["card"].on() { return self.none(ui, c, "bluetooth", "No Bluetooth found", "In a virtual machine, connect mice, keyboards and headphones to the computer it runs on instead."); }
        c.card(ui, 1); let r = c.line(ui, "Bluetooth"); let mut on = j["on"].on(); if ui.toggle(r.right() - 42.0, r.y + 13.0, "blue-on", &mut on) { self.late.go("on", format!("bluetooth {}", if on { "on" } else { "off" })); } c.y += 20.0; if !j["trouble"].str().is_empty() { self.note = (j["trouble"].str().into(), false); } self.say(ui, c); if !on { return; }
        let name = |id: &str| j["devices"].arr().iter().find(|d| d["id"].str() == id).map_or(id.to_string(), |d| d["name"].str().to_string());
        if !j["ask"].is_null() { let a = &j["ask"]; let q = rect(c.x, c.y, c.w, 92.0); ui.cv.rrect(q, 12.0, t.side); ui.cv.stroke_rrect(q, 12.0, 1.5, t.accent); ui.text(q.x + 16.0, q.y + 14.0, 14.0, Weight::Bold, t.text, &if a["code"].str().is_empty() { format!("Let “{}” connect?", name(a["device"].str())) } else { format!("Does “{}” show {}?", name(a["device"].str()), a["code"].str()) }); ui.text(q.x + 16.0, q.y + 38.0, 13.0, Weight::Regular, t.dim, "Only say yes to a device you are holding."); if ui.btn(rect(q.right() - 190.0, q.bottom() - 42.0, 82.0, 32.0), "No", Kind::Plain) { self.late.go("no", "bluetooth no".into()); } if ui.btn(rect(q.right() - 98.0, q.bottom() - 42.0, 86.0, 32.0), "Yes", Kind::Primary) { self.late.go("yes", "bluetooth yes".into()); } c.y += 108.0; }
        if !j["show"].is_null() { let a = &j["show"]; let q = rect(c.x, c.y, c.w, 74.0); ui.cv.rrect(q, 12.0, t.side); ui.cv.stroke_rrect(q, 12.0, 1.5, t.accent); ui.text(q.x + 16.0, q.y + 12.0, 13.5, Weight::Regular, t.text, &format!("Type this on “{}”, then press Enter there:", name(a["device"].str()))); ui.text(q.x + 16.0, q.y + 36.0, 22.0, Weight::Bold, t.accent, a["code"].str()); c.y += 90.0; }
        let mut v = j["devices"].arr().to_vec(); v.sort_by_key(|d| (!d["connected"].on(), -d["near"].int())); let (mine, near): (Vec<J>, Vec<J>) = v.into_iter().partition(|d| d["paired"].on());
        for (head, list, own) in [("My devices", mine, true), ("Nearby", near, false)] {
            if own && list.is_empty() { continue; } let y = c.y; c.head(ui, head); if !own { let on = j["looking"].on(); if ui.btn(rect(c.x + c.w - 100.0, y - 8.0, 100.0, 28.0), if on { "Stop Looking" } else { "Look Again" }, Kind::Plain) { self.late.go("look", format!("bluetooth {}", if on { "rest" } else { "look" })); } if !on && !self.looked { self.looked = true; self.late.go("look", "bluetooth look".into()); } }
            c.card(ui, list.len().max(1)); if list.is_empty() { let r = c.line(ui, ""); ui.dim(r, "Turn the device on and put it into pairing mode."); }
            for (i, d) in list.iter().enumerate() {
                let r = c.line(ui, ""); let id = d["id"].str(); let z = "\u{200b}".repeat(i + if own { 0 } else { 40 }); let k = d["icon"].str(); icon(&mut ui.cv, if k.contains("audio") { "sound" } else if k.contains("keyboard") { "keyboard" } else if k.contains("phone") { "phone" } else { "bluetooth" }, r.x + 9.0, r.cy(), 18.0, t.dim); ui.cv.text_in(rect(r.x + 32.0, r.y, r.w - 250.0, 50.0), Align::Left, 13.5, Weight::Medium, t.text, &format!("{}{}", d["name"].str(), if d["battery"].int() >= 0 { format!("  ·  {}%", d["battery"].int()) } else { String::new() }));
                if d["busy"].on() { ui.cv.text_in(r, Align::Right, 13.0, Weight::Regular, t.dim, "One moment…"); continue; }
                if own { if ui.btn(rect(r.right() - 72.0, r.y + 9.0, 72.0, 32.0), &format!("Forget{z}"), Kind::Plain) { self.late.go("remove", format!("bluetooth remove {id}")); } let on = d["connected"].on(); if ui.btn(rect(r.right() - 180.0, r.y + 9.0, 100.0, 32.0), &format!("{}{z}", if on { "Disconnect" } else { "Connect" }), if on { Kind::Plain } else { Kind::Primary }) { self.late.go("connect", format!("bluetooth {} {id}", if on { "disconnect" } else { "connect" })); } }
                else if ui.btn(rect(r.right() - 72.0, r.y + 9.0, 72.0, 32.0), &format!("Pair{z}"), Kind::Primary) { self.note.0.clear(); self.late.go("pair", format!("bluetooth pair {id}")); }
            } c.y += 22.0;
        }
    }

    pub fn sound(&mut self, ui: &mut Ui, c: &mut Row) {
        self.look(ui); let j = self.sound.clone(); if !j["card"].on() { return self.none(ui, c, "sound", "No sound device found", "Hyper-V does not give its machines a sound card. Sound works on a real computer, over Bluetooth headphones, and with a USB sound device."); }
        self.say(ui, c); for (n, (k, title, what)) in [("out", "Play sound through", "Volume"), ("in", "Microphone", "Loudness")].into_iter().enumerate() {
            let v = j[k].arr().to_vec(); c.head(ui, title); if v.is_empty() { c.card(ui, 1); let r = c.line(ui, ""); ui.dim(r, if n == 0 { "Nothing to play sound through." } else { "No microphone." }); c.y += 22.0; continue; }
            c.card(ui, 3); let mut i = v.iter().position(|d| d["on"].on()).unwrap_or(0); let r = c.line(ui, "Device"); let names: Vec<String> = v.iter().map(|d| d["title"].str().into()).collect(); if ui.select(rect(r.right() - 330.0, r.y + 9.0, 330.0, 32.0), k, &names, &mut i) { self.late.go("use", format!("sound {k} use {}", v[i]["name"].str())); }
            let r = c.line(ui, what); if self.sent.is_none_or(|t| t.elapsed() > Duration::from_millis(1500)) { self.vol[n] = v[i]["vol"].int() as f32; } let mut x = self.vol[n]; let d = ui.t.dim; ui.cv.text_in(rect(r.right() - 44.0, r.y, 44.0, 50.0), Align::Right, 13.0, Weight::Regular, d, &format!("{x:.0}%")); if ui.slider(rect(r.right() - 290.0, r.y, 236.0, 50.0), what, &mut x, 0.0, 100.0, 1.0) { self.vol[n] = x; self.sent = Some(Instant::now()); self.late.go("vol", format!("sound {k} vol {x:.0}")); }
            let r = c.line(ui, "Mute"); let mut m = v[i]["mute"].on(); if ui.toggle(r.right() - 42.0, r.y + 13.0, &format!("mute-{k}"), &mut m) { self.late.go("mute", format!("sound {k} mute {}", m as u8)); } c.y += 22.0;
        }
    }

    /// Settings for speech, shown with the sound devices.
    pub fn speech(&mut self, ui: &mut Ui, c: &mut Row) {
        if !crate::voice::there() { return; } c.y += 4.0; c.head(ui, "Talk to your agent"); c.card(ui, 2); c.list(ui, "Language", "voice.lang", &crate::voice::LANGS); c.toggle(ui, "Send as soon as I let go of the key", "voice.send"); c.y += 10.0; let k = ui.cfg.binds("talk"); let k = k.first().map_or("the shortcut".into(), |k| crate::keys::pretty(k));
        c.y += ui.para(c.x, c.y, c.w, &format!("Hold {k} and speak. Your voice is turned into words on this computer and is never sent anywhere; the recording is deleted right after. On your phone, use the microphone button on the agent website."));
    }

    // ---- updates and going back ----

    fn read_up(&mut self) {
        self.up = init_call("update status").ok().and_then(|s| J::parse(&s).ok()).unwrap_or(J::Null); let l = init_call("snap list").unwrap_or_default(); self.snaps.clear();
        for l in l.lines() { let f: Vec<&str> = l.split('\t').collect(); if f.len() == 4 { if f[0] == "room" { self.room = (f[1].parse().unwrap_or(0), f[2].parse().unwrap_or(0), f[3] == "yes"); } else { self.snaps.push([f[0].into(), f[1].into(), f[2].into(), f[3].into()]); } } }
    }
    pub fn updates(&mut self, ui: &mut Ui, c: &mut Row) {
        self.look(ui); let t = ui.t.clone(); if !self.looked { self.looked = true; self.read_up(); self.job = Some((0, String::new())); }
        if self.job.is_some() { let l = init_call("job").unwrap_or_default(); let (p, m) = l.split_once(' ').unwrap_or((&l, "")); let p: u32 = p.parse().unwrap_or(0); let was = self.job.clone().unwrap(); if (1..100).contains(&p) { self.job = Some((p, m.into())); ui.after(300); } else { self.job = None; if !was.1.is_empty() { self.note = (m.trim_start_matches("! ").to_string(), p != 0 && !m.is_empty() && p <= 100); if self.note.0 == "Done" { self.note.0.clear(); } } self.read_up(); } }
        let u = self.up.clone(); let (new, ready) = (u["new"].str().to_string(), u["ready"].str().to_string());
        let h = if ready.is_empty() && !new.is_empty() { let n: f32 = u["notes"].arr().iter().map(|n| font::wrap(n.str(), 13.5, Weight::Regular, c.w - 60.0).len() as f32 * 20.0).sum(); 88.0 + n + 52.0 } else { 88.0 }; let q = rect(c.x, c.y, c.w, h); ui.cv.rrect(q, 12.0, t.card); ui.cv.stroke_rrect(q, 12.0, 1.0, if new.is_empty() && ready.is_empty() { t.line } else { t.accent }); icon(&mut ui.cv, if new.is_empty() && ready.is_empty() { "check" } else { "download" }, q.x + 38.0, q.y + 44.0, 26.0, if new.is_empty() && ready.is_empty() { t.good } else { t.accent });
        let ver = u["version"].str(); let (a, b) = if !ready.is_empty() { (format!("Version {ready} is ready"), "It starts the next time you restart. If it does not work, this version comes back by itself.".to_string()) } else if !new.is_empty() { (format!("Version {new} is here"), format!("You have {ver}. Download: {}.", super::size(u["size"].int() as u64))) } else if u["checked"].int() == 0 { (format!("Version {ver}"), "Meridian has not looked for a new version since it started.".into()) } else { (if u["trouble"].str().is_empty() { "Meridian is up to date".to_string() } else { "Could not look for a new version".into() }, if u["trouble"].str().is_empty() { format!("Version {ver}. Last looked: {}.", date(u["checked"].int())) } else { u["trouble"].str().into() }) };
        ui.text(q.x + 74.0, q.y + 24.0, 16.0, Weight::Bold, t.text, &a); for (i, l) in font::wrap(&b, 13.0, Weight::Regular, q.w - 230.0).iter().take(2).enumerate() { ui.text(q.x + 74.0, q.y + 47.0 + i as f32 * 16.0, 13.0, Weight::Regular, t.dim, l); }
        if let Some((p, m)) = self.job.clone().filter(|j| !j.1.is_empty()) { ui.cv.text_in(rect(q.right() - 150.0, q.y + 22.0, 134.0, 20.0), Align::Right, 13.0, Weight::Medium, t.accent, &format!("{p}%")); let b = rect(q.right() - 150.0, q.y + 48.0, 134.0, 6.0); ui.cv.rrect(b, 3.0, t.press); ui.cv.rrect(rect(b.x, b.y, b.w * p as f32 / 100.0, 6.0), 3.0, t.accent); ui.cv.text_in(rect(q.x + 74.0, q.bottom() - 20.0, q.w - 90.0, 16.0), Align::Left, 12.0, Weight::Regular, t.dim, &m); }
        else if !ready.is_empty() { if ui.btn(rect(q.right() - 136.0, q.y + 27.0, 120.0, 34.0), "Restart Now", Kind::Primary) { ui.command("ask reboot"); } }
        else if ui.btn(rect(q.right() - 136.0, q.y + 27.0, 120.0, 34.0), "Look Now", Kind::Plain) { self.note.0.clear(); if let Err(e) = init_call("update check") { self.note = (e, false); } else { self.job = Some((1, " ".into())); } }
        if ready.is_empty() && !new.is_empty() { let mut y = q.y + 88.0; for n in u["notes"].arr() { for (i, l) in font::wrap(n.str(), 13.5, Weight::Regular, q.w - 60.0).iter().enumerate() { if i == 0 { ui.cv.circle(q.x + 26.0, y + 9.0, 2.5, t.accent); } ui.text(q.x + 38.0, y, 13.5, Weight::Regular, t.text, l); y += 20.0; } }
            if u["installed"].on() { if self.job.is_none() && ui.btn(rect(q.x + 16.0, y + 8.0, 150.0, 34.0), "Download & Prepare", Kind::Primary) { self.note.0.clear(); if let Err(e) = init_call("update get") { self.note = (e, false); } else { self.job = Some((1, " ".into())); } } ui.dim(rect(q.x + 180.0, y + 8.0, q.w - 190.0, 34.0), "You can keep working meanwhile."); } else { ui.dim(rect(q.x + 16.0, y + 8.0, q.w - 32.0, 34.0), "Install Meridian on this computer's disk first."); } }
        c.y += h + 16.0; self.say(ui, c); if !u["failed"].str().is_empty() { icon(&mut ui.cv, "warning", c.x + 9.0, c.y + 10.0, 16.0, t.danger); c.y += ui.para(c.x + 26.0, c.y, c.w - 30.0, &format!("Version {} did not start, so Meridian went back to {ver}. Your files were not touched.", u["failed"].str())); c.y += 14.0; }
        c.card(ui, 1 + !u["previous"].str().is_empty() as usize); let r = c.line(ui, "Look for new versions every day"); let mut on = ui.cfg.get("updates") != "off"; if ui.toggle(r.right() - 42.0, r.y + 13.0, "updates", &mut on) { set(ui, "updates", if on { "on" } else { "off" }); }
        if !u["previous"].str().is_empty() { let r = c.line(ui, &format!("Version {} is still on this computer", u["previous"].str())); if ui.btn(rect(r.right() - 160.0, r.y + 9.0, 160.0, 32.0), "Use It Again", Kind::Plain) { self.late.go("previous", "update previous".into()); } } c.y += 24.0;
        c.head(ui, "Go back in time"); if !u["installed"].on() || !self.room.2 { ui.para(c.x, c.y, c.w, if u["installed"].on() { "This disk was set up by an earlier Meridian that could not keep snapshots. Installing Meridian anew gives you them; updates work either way." } else { "Snapshots are kept once Meridian is installed on this computer's disk." }); c.y += 40.0; return; }
        c.y += ui.para(c.x, c.y, c.w, "Meridian keeps a snapshot every day, before each update, before an agent's changes are kept and before programs are added. They take almost no room, and they are on the same disk: they are not a backup."); c.y += 12.0;
        if ui.btn(rect(c.x, c.y, 150.0, 34.0), "Take a Snapshot", Kind::Plain) { self.late.go("snap", "snap make".into()); } ui.dim(rect(c.x + 166.0, c.y, c.w - 170.0, 34.0), &format!("{} free of {}", super::size(self.room.0), super::size(self.room.1))); c.y += 50.0;
        let v = self.snaps.clone(); for (i, s) in v.iter().enumerate() {
            let sure = self.sure == s[0]; let q = rect(c.x, c.y, c.w, if sure { 108.0 } else { 54.0 }); ui.cv.rrect(q, 12.0, t.card); ui.cv.stroke_rrect(q, 12.0, 1.0, if sure { t.accent } else { t.line }); icon(&mut ui.cv, match s[2].as_str() { "agent" => "agent", "update" => "download", "programs" => "store", "own" => "user", _ => "restart" }, q.x + 26.0, q.y + 27.0, 18.0, t.dim); ui.cv.text_in(rect(q.x + 48.0, q.y + 8.0, q.w - 290.0, 20.0), Align::Left, 13.5, Weight::Medium, t.text, &s[3]); ui.cv.text_in(rect(q.x + 48.0, q.y + 27.0, q.w - 290.0, 18.0), Align::Left, 12.5, Weight::Regular, t.dim, &date(s[1].parse().unwrap_or(0))); let z = "\u{200b}".repeat(i);
            if ui.btn(rect(q.right() - 232.0, q.y + 11.0, 92.0, 32.0), &format!("Look Inside{z}"), Kind::Plain) { ui.command(&format!("launch files /data/.snapshots/{}/home/user", s[0])); } if ui.btn(rect(q.right() - 134.0, q.y + 11.0, 84.0, 32.0), &format!("Go Back{z}"), Kind::Plain) { self.sure = if sure { String::new() } else { s[0].clone() }; } if ui.icon_btn(rect(q.right() - 42.0, q.y + 12.0, 30.0, 30.0), "trash", false, true) { self.late.go("snap", format!("snap remove {}", s[0])); }
            if sure { ui.dim(rect(q.x + 16.0, q.y + 60.0, 130.0, 32.0), "What should go back?"); let w = 118.0; for (k, (l, a)) in [("Files", "home"), ("Settings", "etc"), ("Programs", "linux"), ("Everything", "home etc linux")].iter().enumerate() { if ui.btn(rect(q.x + 154.0 + k as f32 * (w + 6.0), q.y + 60.0, w, 32.0), l, if k == 3 { Kind::Primary } else { Kind::Plain }) { self.late.go("back", format!("snap back {} {a}", s[0])); self.sure.clear(); } } }
            c.y += q.h + 8.0;
        }
        if v.is_empty() { ui.dim(rect(c.x, c.y, c.w, 24.0), "No snapshots yet."); c.y += 30.0; } c.y += 6.0; c.y += ui.para(c.x, c.y, c.w, "Going back happens at the next start. A snapshot of how things are now is made first, so you can also undo going back.");
    }
}
