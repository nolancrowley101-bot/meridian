//! Choosing who can open the agents' website, and connecting phones to it: a page in Settings and a step in the setup.
use super::settings::{set, Row};
use crate::client::ui::{Kind, Ui};
use crate::gfx::icons::icon;
use crate::gfx::*;
use crate::jo;
use crate::json::J;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

pub const REACH: [(&str, &str, &str, &str); 3] = [("off", "Nowhere", "The website is off.", "eye-off"), ("lan", "This Network", "Phones on the same Wi-Fi or cable network.", "network"), ("everywhere", "Everywhere", "From any place, through Cloudflare's free tunnel.", "phone")];
#[derive(Default)]
pub struct Phone { now: Arc<Mutex<J>>, busy: Arc<AtomicBool>, code: bool, started: bool, known: usize, joined: String, qr: (String, usize, Vec<bool>), via: usize, token: String, said: String }
fn when(t: i64) -> String { let d = (unsafe { libc::time(std::ptr::null_mut()) } - t).max(0); if d < 600 { "Used just now".into() } else if d < 7200 { format!("Used {} minutes ago", d / 60) } else if d < 172_800 { format!("Used {} hours ago", d / 3600) } else { format!("Used {} days ago", d / 86400) } }
impl Phone {
    /// Hear from the agent service about once a second. While a code is on the screen this also keeps it valid.
    fn poll(&self, ui: &mut Ui) { ui.after(400); if self.busy.swap(true, Relaxed) { return; } let (n, b, code) = (self.now.clone(), self.busy.clone(), self.code); std::thread::spawn(move || { let j = crate::agent::ask(jo! {"op": "web_state", "pair": code}).unwrap_or_else(|e| jo! {"down": e}); *n.lock().unwrap() = j; std::thread::sleep(std::time::Duration::from_millis(500)); b.store(false, Relaxed); }); }
    /// The three choices, side by side. Returns the height.
    pub fn choices(&mut self, ui: &mut Ui, x: f32, y: f32, w: f32) -> f32 {
        let t = ui.t.clone(); let cur = ui.cfg.get("web").to_string(); let cw = (w - 24.0) / 3.0; let h = 112.0;
        for (i, (id, n, d, ic)) in REACH.iter().enumerate() {
            let q = rect(x + i as f32 * (cw + 12.0), y, cw, h); let on = *id == cur; let hit = ui.hit(520 + i as u64, q, true); ui.kind(if on { "option, chosen" } else { "option" }, n);
            ui.cv.rrect(q, 12.0, if hit.hot && !on { t.hover } else { t.card }); ui.cv.stroke_rrect(q, 12.0, if on { 2.0 } else { 1.0 }, if on { t.accent } else { t.line }); if hit.focused { ui.ring(q, 12.0); }
            icon(&mut ui.cv, ic, q.x + 25.0, q.y + 25.0, 20.0, if on { t.accent } else { t.dim }); ui.cv.text(q.x + 14.0, q.y + 44.0, 14.0, Weight::Bold, t.text, n); for (k, l) in font::wrap(d, 12.5, Weight::Regular, cw - 28.0).iter().take(2).enumerate() { ui.cv.text(q.x + 14.0, q.y + 65.0 + k as f32 * 17.0, 12.5, Weight::Regular, t.dim, l); }
            if hit.clicked && !on { set(ui, "web", id); self.joined.clear(); self.code = false; self.started = false; }
        } h
    }
    /// Everything about the website while it is on: where it is, a code for the next phone, the phones there are.
    pub fn more(&mut self, ui: &mut Ui, x: f32, y0: f32, w: f32, list: bool) -> f32 {
        let t = ui.t.clone(); self.poll(ui); let j = self.now.lock().unwrap().clone(); let mut y = y0; let want = ui.cfg.get("web").to_string(); if want == "off" { return 0.0; }
        let phones = j["phones"].arr(); if j["mode"].is_null() || j["mode"].str() != want { let s = if j["down"].is_null() { "Opening the website…" } else { j["down"].str() }; ui.cv.text(x + 2.0, y + 6.0, 13.5, Weight::Regular, t.dim, s); return 34.0; }
        if !self.started { self.started = true; self.known = phones.len(); self.code = phones.is_empty(); } if phones.len() > self.known { self.joined = phones.last().map_or(String::new(), |p| p["name"].str().into()); self.code = false; } self.known = phones.len();
        if !j["trouble"].str().is_empty() { y += ui.para(x, y, w, j["trouble"].str()) + 10.0; }
        let (url, lan) = (j["url"].str(), j["lan"].arr().first().map_or("", |a| a.str())); let far = want == "everywhere"; let ready = j["tunnel"].str() == "on" && !url.is_empty();
        let addrs: Vec<(&str, &str)> = [("Everywhere", if ready { url } else { "" }), ("This network", lan)].into_iter().filter(|a| !a.1.is_empty()).collect(); self.via = self.via.min(addrs.len().max(1) - 1);
        // a virtual machine's private network ends inside the PC
        if j["behind"].on() && !far { y += ui.para(x, y, w, "This computer is a virtual machine on Hyper-V's private network, which phones cannot reach. Choose Everywhere, or start this machine again with the option -Lan of Start-Meridian.ps1.") + 12.0; }
        if lan.is_empty() && !far { y += ui.para(x, y, w, "This computer has no address in a home network yet. Connect it with a cable, or choose Everywhere.") + 12.0; }
        if far && !ready { let e = j["tunnel_error"].str(); y += ui.para(x, y, w, &if e.is_empty() { "Opening the way to the internet. This takes a few seconds…".to_string() } else { e.to_string() }) + 12.0; }
        if !self.joined.is_empty() { let q = rect(x, y, w, 44.0); ui.cv.rrect(q, 12.0, alpha(t.accent, 0.16)); icon(&mut ui.cv, "check", q.x + 24.0, q.cy(), 18.0, t.accent); let s = format!("{} is connected.", self.joined); ui.label(rect(q.x + 44.0, q.y, q.w - 60.0, q.h), &s); y += 56.0; }
        let code = j["code"].str().to_string(); let addr = addrs.get(self.via).map_or("", |a| a.1).to_string();
        if self.code && code.len() == 16 && !addr.is_empty() {
            let link = format!("{addr}/#p={code}"); if self.qr.0 != link { if let Some((n, m)) = crate::gfx::qr::encode(&link) { self.qr = (link, n, m); } }
            let q = rect(x, y, w, 196.0); ui.cv.rrect(q, 12.0, t.card); ui.cv.stroke_rrect(q, 12.0, 1.0, t.line); let (n, m) = (self.qr.1, &self.qr.2); let s = 172.0; let b = rect(q.x + 12.0, q.y + 12.0, s, s); ui.cv.rrect(b, 8.0, rgb(0xffffff));
            // whole dots of the screen, so that every square of the code has the same size
            let k = ui.cv.scale; let d = (s * k / (n as f32 + 6.0)).floor() / k; let o = ((s - d * n as f32) / 2.0 * k).round() / k; let (bx, by) = ((b.x * k).round() / k + o, (b.y * k).round() / k + o); for r in 0..n { let mut c = 0; while c < n { let mut l = 1; if m[r * n + c] { while c + l < n && m[r * n + c + l] { l += 1; } ui.cv.fill(rect(bx + c as f32 * d, by + r as f32 * d, l as f32 * d, d), rgb(0x000000)); } c += l; } }
            let (tx, tw) = (b.right() + 22.0, q.right() - b.right() - 38.0); ui.cv.text(tx, q.y + 16.0, 15.0, Weight::Bold, t.text, "Scan this with your phone's camera"); let mut ty = q.y + 40.0; ty += ui.para(tx, ty, tw, "It opens the website and connects the phone. The code works once, and only while it is shown here.") + 8.0;
            ui.cv.text(tx, ty, 12.5, Weight::Regular, t.dim, "Or open this address and type the code:"); ty += 18.0; for l in font::wrap(&addr, 13.0, Weight::Mono, tw) { ui.cv.text(tx, ty, 13.0, Weight::Mono, t.text, &l); ty += 17.0; } let c: Vec<&str> = (0..4).map(|i| &code[i * 4..i * 4 + 4]).collect(); ui.cv.text(tx, ty + 3.0, 16.0, Weight::Mono, t.accent, &c.join("-")); ui.note(rect(tx, ty, tw, 22.0), "text", &format!("{addr} {}", c.join("-"))); y += 206.0;
            if addrs.len() > 1 { let n: Vec<&str> = addrs.iter().map(|a| a.0).collect(); let mut v = self.via; if ui.segments(rect(x, y, 250.0, 32.0), &n, &mut v) { self.via = v; } ui.cv.text_in(rect(x + 264.0, y, w - 264.0, 32.0), Align::Left, 12.5, Weight::Regular, t.dim, "The address in the code"); y += 44.0; }
        } else if !addr.is_empty() && !self.code { let full = j["full"].on(); if ui.btn(rect(x, y, 170.0, 34.0), if phones.is_empty() { "Connect a Phone" } else { "Connect Another" }, Kind::Primary) && !full { self.code = true; self.joined.clear(); } ui.cv.text_in(rect(x + 184.0, y, w - 184.0, 34.0), Align::Left, 12.5, Weight::Regular, t.dim, &font::ellipsize(if full { "That is the most phones there can be. Remove one first." } else { &addr }, 12.5, Weight::Regular, w - 184.0)); y += 46.0; }
        if list && !phones.is_empty() {
            y += 8.0; let mut c = Row { x, y, w }; c.head(ui, "Connected phones"); c.card(ui, phones.len());
            for p in phones { let r = c.line(ui, &format!("{}  ", p["name"].str())); ui.cv.text_in(rect(r.x, r.y, r.w - 106.0, r.h), Align::Right, 13.0, Weight::Regular, t.dim, &when(p["seen"].int())); if ui.btn(rect(r.right() - 90.0, r.y + 9.0, 90.0, 32.0), &format!("Remove{}", "\u{200b}".repeat(1 + p["added"].int() as usize % 89)), Kind::Plain) { let id = p["id"].str().to_string(); std::thread::spawn(move || { let _ = crate::agent::ask(jo! {"op": "web_remove", "id": id}); }); } } y = c.y;
        }
        y - y0
    }
    pub fn page(&mut self, ui: &mut Ui, c: &mut Row) {
        c.y += ui.para(c.x, c.y, c.w, "A website on this computer lets you follow and control your agents from your phone: give tasks, answer their questions, stop them, look at their screen. Choose who can open it.") + 14.0;
        c.y += self.choices(ui, c.x, c.y, c.w) + 18.0; c.y += self.more(ui, c.x, c.y, c.w, true) + 18.0;
        if ui.cfg.get("web") != "off" { c.head(ui, "What phones may do"); c.card(ui, 2); c.toggle(ui, "Share the clipboard", "phone.clip"); c.toggle(ui, "Look through my files, without changing them", "phone.files"); c.y += 14.0; }
        if ui.cfg.get("web") == "everywhere" {
            c.head(ui, "An address of my own"); c.y += ui.para(c.x + 2.0, c.y, c.w - 4.0, "The free address changes with every start. One that stays needs a domain at Cloudflare: make a tunnel there under Zero Trust, Networks, Tunnels, let its public hostname point to http://localhost:8765, and enter both here.".replace("8765", ui.cfg.get("web.port")).as_str()) + 10.0; let own = !ui.cfg.get("web.host").is_empty();
            let mut h = ui.cfg.get("web.host").to_string(); let (ch, _) = ui.field(rect(c.x, c.y, c.w * 0.42, 34.0), "webhost", &mut h, "agents.example.com", false); if ch { set(ui, "web.host", h.trim()); } let mut t = std::mem::take(&mut self.token); ui.field(rect(c.x + c.w * 0.42 + 10.0, c.y, c.w * 0.58 - 100.0, 34.0), "webtoken", &mut t, if own { "Token (saved ones are not shown)" } else { "The tunnel's token" }, true); self.token = t;
            if ui.btn(rect(c.x + c.w - 80.0, c.y, 80.0, 34.0), "Save", Kind::Plain) && !self.token.trim().is_empty() { let t = std::mem::take(&mut self.token); let t = t.split_whitespace().last().unwrap_or("").to_string(); self.said = match crate::wire::init_call(&format!("agentkey tunnel {t}")) { Ok(_) => "Saved. The website moves there in a few seconds.".into(), Err(e) => e }; } c.y += 42.0; if !self.said.is_empty() { let s = self.said.clone(); c.y += ui.para(c.x + 2.0, c.y, c.w, &s) + 6.0; } c.y += 8.0;
        }
        c.head(ui, "Good to know"); let h = ui.para(c.x + 2.0, c.y, c.w - 4.0, "Only phones you connect here can see or do anything, and what they send is encrypted with their own key. The way for Everywhere is a free Cloudflare tunnel, for which Cloudflare's terms apply. Its address changes when this computer restarts. Turn on notifications in the menu of the phone's page: they bring the new address along."); c.y += h + 10.0;
    }
}
