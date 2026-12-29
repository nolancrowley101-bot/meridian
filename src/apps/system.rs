//! Activity (task manager), the installer, and Software.
use crate::client::ui::{hash, Scroll, HEADER};
use crate::client::{App, Kind, Ui};
use crate::gfx::icons::icon;
use crate::gfx::*;
use crate::wire::init_call;
use std::collections::HashMap;
use std::fs;
use std::time::Instant;

fn title(ui: &mut Ui, s: &str) { let (l, r) = ui.insets(); let t = ui.t.clone(); let h = rect(0.0, 0.0, ui.w, HEADER); ui.cv.fill(h, t.side); ui.cv.fill(rect(0.0, HEADER - 1.0, ui.w, 1.0), t.line); let m = l.max(r); ui.cv.text_in(rect(m, 0.0, ui.w - m * 2.0, HEADER), Align::Center, 13.5, Weight::Bold, t.text, s); }
fn bar(ui: &mut Ui, r: Rect, v: f32) { let t = ui.t.clone(); ui.cv.rrect(r, r.h / 2.0, t.press); if v > 0.0 { ui.cv.rrect(rect(r.x, r.y, (r.w * v.min(1.0)).max(r.h), r.h), r.h / 2.0, t.accent); } }

struct Proc { pid: i32, name: String, cpu: f32, mem: u64, uid: u32 }
pub struct Monitor { procs: Vec<Proc>, last: HashMap<i32, u64>, total: (u64, u64), cpu: Vec<f32>, mem: (u64, u64), cores: usize, at: Option<Instant>, sort: usize, sel: Option<i32>, scroll: Scroll, q: String, ask: bool, err: String }
/// (parent-independent) name and cpu ticks from one /proc/<pid>/stat line. The name may itself contain spaces and brackets.
fn stat(s: &str) -> Option<(String, u64)> { let (a, b) = (s.find('(')?, s.rfind(')')?); let f: Vec<&str> = s.get(b + 1..)?.split_whitespace().collect(); Some((s.get(a + 1..b)?.into(), f.get(11)?.parse::<u64>().ok()? + f.get(12)?.parse::<u64>().ok()?)) }
impl Monitor {
    pub fn new() -> Monitor { Monitor { procs: vec![], last: HashMap::new(), total: (0, 0), cpu: vec![], mem: (0, 1), cores: 1, at: None, sort: 1, sel: None, scroll: Scroll::default(), q: String::new(), ask: false, err: String::new() } }
    fn sample(&mut self) {
        let s = fs::read_to_string("/proc/stat").unwrap_or_default(); let f: Vec<u64> = s.lines().next().unwrap_or("").split_whitespace().skip(1).take(8).filter_map(|x| x.parse().ok()).collect(); let (tot, idle) = (f.iter().sum::<u64>(), f.get(3).unwrap_or(&0) + f.get(4).unwrap_or(&0)); self.cores = s.lines().filter(|l| l.starts_with("cpu") && !l.starts_with("cpu ")).count().max(1);
        let dt = tot.saturating_sub(self.total.0).max(1) as f32; if self.total.0 > 0 { self.cpu.push((1.0 - idle.saturating_sub(self.total.1) as f32 / dt).clamp(0.0, 1.0)); if self.cpu.len() > 60 { self.cpu.remove(0); } } let first = self.total.0 == 0; self.total = (tot, idle);
        let m = fs::read_to_string("/proc/meminfo").unwrap_or_default(); let g = |k: &str| m.lines().find_map(|l| l.strip_prefix(k)?.split_whitespace().next()?.parse::<u64>().ok()).unwrap_or(0) * 1024; let t = g("MemTotal:"); self.mem = (t.saturating_sub(g("MemAvailable:")), t.max(1));
        let mut last = HashMap::new(); self.procs.clear();
        for e in fs::read_dir("/proc").into_iter().flatten().flatten() {
            let Ok(pid) = e.file_name().to_string_lossy().parse::<i32>() else { continue }; let d = format!("/proc/{pid}"); let Some((mut name, ticks)) = fs::read_to_string(format!("{d}/stat")).ok().and_then(|s| stat(&s)) else { continue };
            let cmd = fs::read(format!("{d}/cmdline")).unwrap_or_default(); if cmd.is_empty() { continue; } // kernel threads
            let a: Vec<String> = cmd.split(|b| *b == 0).map(|b| String::from_utf8_lossy(b).into_owned()).collect(); if a[0].ends_with("meridian") || a[0].ends_with("/init") { name = match (a.get(1).map(|s| s.as_str()), a.get(2)) { (Some("app"), Some(n)) => { let mut c = n.chars(); format!("{}{}", c.next().map_or(String::new(), |c| c.to_uppercase().to_string()), c.as_str()).replace("Monitor", "Activity").replace("Store", "Software").replace("Viewer", "Photos") } (Some("server"), _) => "Window server".into(), (Some("manager"), _) => "System services".into(), _ => "System".into() }; }
            let mem = fs::read_to_string(format!("{d}/statm")).ok().and_then(|s| { let v: Vec<u64> = s.split_whitespace().filter_map(|x| x.parse().ok()).collect(); Some(v.get(1)?.saturating_sub(*v.get(2)?) * 4096) }).unwrap_or(0); let uid = std::os::unix::fs::MetadataExt::uid(&match e.metadata() { Ok(m) => m, _ => continue });
            let cpu = if first { 0.0 } else { self.last.get(&pid).map_or(0.0, |l| ticks.saturating_sub(*l) as f32 / dt) }; last.insert(pid, ticks); self.procs.push(Proc { pid, name, cpu, mem, uid });
        }
        self.last = last; if self.sel.is_some_and(|s| !self.procs.iter().any(|p| p.pid == s)) { self.sel = None; self.ask = false; } self.order();
    }
    fn order(&mut self) { let s = self.sort; self.procs.sort_by(|a, b| match s { 0 => a.name.to_lowercase().cmp(&b.name.to_lowercase()), 1 => b.cpu.total_cmp(&a.cpu).then(b.mem.cmp(&a.mem)), 2 => b.mem.cmp(&a.mem), _ => a.pid.cmp(&b.pid) }.then(a.pid.cmp(&b.pid))); }
    fn kill(&mut self, sig: i32) { if let Some(p) = self.sel { self.err = if unsafe { libc::kill(p, sig) } == 0 { String::new() } else { "That process belongs to the system and cannot be ended from here.".into() }; self.at = None; } }
}
impl App for Monitor {
    fn title(&self) -> String { "Activity".into() }
    fn menus(&self) -> String { "Process\n\tQuit Process||quit\n\tForce Quit…||force\nView\n\tSort by Name||s0\n\tSort by Processor||s1\n\tSort by Memory||s2\n".into() }
    fn menu(&mut self, id: &str, _: &mut Ui) { match id { "quit" => self.kill(libc::SIGTERM), "force" => self.ask = self.sel.is_some(), _ => if let Some(n) = id.strip_prefix('s').and_then(|n| n.parse().ok()) { self.sort = n; self.order(); } } }
    fn frame(&mut self, ui: &mut Ui) {
        if self.at.is_none_or(|t| t.elapsed().as_millis() > 1900) { let quick = self.total.0 == 0; self.sample(); self.at = Some(Instant::now()); if quick { self.at = Instant::now().checked_sub(std::time::Duration::from_millis(1500)); } } ui.after(if self.cpu.is_empty() { 450 } else { 2000 });
        let ask = self.ask; ui.block(ask); let t = ui.t.clone(); let (_, r) = ui.insets(); title(ui, "Activity"); let mut q = self.q.clone(); ui.field(rect(ui.w - r - 192.0, 7.0, 180.0, 30.0), "q", &mut q, "Search", false); self.q = q; ui.header(rect(0.0, 0.0, ui.w, HEADER));
        let cw = (ui.w - 48.0) / 2.0; let pct = self.cpu.last().copied().unwrap_or(0.0);
        for (i, (n, big, sub)) in [("Processor", format!("{:.0}%", pct * 100.0), format!("{} core{}", self.cores, if self.cores == 1 { "" } else { "s" })), ("Memory", super::size(self.mem.0), format!("of {}", super::size(self.mem.1)))].into_iter().enumerate() {
            let c = rect(16.0 + i as f32 * (cw + 16.0), HEADER + 14.0, cw, 96.0); ui.cv.rrect(c, 12.0, t.card); ui.cv.stroke_rrect(c, 12.0, 1.0, t.line); ui.text(c.x + 16.0, c.y + 12.0, 12.5, Weight::Medium, t.dim, n); let w = ui.text(c.x + 16.0, c.y + 32.0, 24.0, Weight::Bold, t.text, &big); let _ = w; ui.text(c.x + 16.0, c.y + 66.0, 12.5, Weight::Regular, t.dim, &sub);
            let g = rect(c.x + 130.0, c.y + 16.0, c.w - 146.0, 64.0); if i == 1 { bar(ui, rect(g.x, g.cy() - 5.0, g.w, 10.0), self.mem.0 as f32 / self.mem.1 as f32); } else { ui.cv.fill(rect(g.x, g.bottom(), g.w, 1.0), t.line); let bw = g.w / 60.0; for (k, v) in self.cpu.iter().enumerate() { let h = (v * g.h).max(1.0); ui.cv.fill(rect(g.right() - (self.cpu.len() - k) as f32 * bw, g.bottom() - h, (bw - 1.0).max(1.0), h), t.accent); } }
        }
        let top = HEADER + 122.0; let cols = [28.0, ui.w - 330.0, ui.w - 220.0, ui.w - 100.0]; for (i, n) in ["Name", "Processor", "Memory", "ID"].iter().enumerate() { let q = rect(cols[i] - 8.0, top, if i == 0 { 140.0 } else { 90.0 }, 26.0); let h = ui.hit(800 + i as u64, q, true); if h.clicked { self.sort = i; self.order(); } if h.hot { ui.cv.rrect(q, 6.0, t.hover); } ui.cv.text_in(rect(q.x + 8.0, q.y, q.w, q.h), Align::Left, 12.5, if self.sort == i { Weight::Bold } else { Weight::Medium }, if self.sort == i { t.accent } else { t.dim }, n); } ui.cv.fill(rect(16.0, top + 28.0, ui.w - 32.0, 1.0), t.line);
        let body = rect(0.0, top + 30.0, ui.w, ui.h - top - 30.0 - 52.0); let ql = self.q.to_lowercase(); let me = unsafe { libc::getuid() }; let rows: Vec<&Proc> = self.procs.iter().filter(|p| ql.is_empty() || p.name.to_lowercase().contains(&ql)).collect(); let total = rows.len() as f32 * 32.0 + 8.0; let mut s = self.scroll; let (old, y0) = ui.scroll(body, &mut s, total); let mut pick = None;
        for (i, p) in rows.iter().enumerate() { let q = rect(16.0, y0 + 4.0 + i as f32 * 32.0, ui.w - 38.0, 30.0); if q.bottom() < body.y || q.y > body.bottom() { continue; } let h = ui.hit(hash("p") ^ p.pid as u64, q, false); if h.clicked { pick = Some(p.pid); } let on = self.sel == Some(p.pid); if on { ui.cv.rrect(q, 7.0, t.accent); } else if h.hot { ui.cv.rrect(q, 7.0, t.hover); } let (c, d) = if on { (t.on_accent, t.on_accent) } else { (t.text, t.dim) }; let f = |ui: &mut Ui, k: usize, w: f32, c, s: &str| ui.cv.text_in(rect(cols[k], q.y, w, q.h), Align::Left, 13.0, Weight::Regular, c, s); f(ui, 0, cols[1] - 60.0, c, &if p.uid == me { p.name.clone() } else { format!("{} (system)", p.name) }); f(ui, 1, 90.0, d, &format!("{:.1}%", p.cpu * 100.0)); f(ui, 2, 100.0, d, &super::size(p.mem)); f(ui, 3, 80.0, d, &p.pid.to_string()); }
        if rows.is_empty() { ui.cv.text_in(body, Align::Center, 13.5, Weight::Regular, t.dim, "Nothing matches your search."); } if pick.is_some() { self.sel = pick; self.err.clear(); } ui.end_scroll(body, &s, total, old); self.scroll = s;
        let f = rect(0.0, ui.h - 52.0, ui.w, 52.0); ui.cv.fill(f, t.side); ui.cv.fill(rect(0.0, f.y, ui.w, 1.0), t.line); let n = format!("{} processes", self.procs.len()); let m = if self.err.is_empty() { n } else { self.err.clone() }; ui.dim(rect(20.0, f.y, ui.w - 280.0, f.h), &m); if self.sel.is_some() { if ui.btn(rect(ui.w - 226.0, f.y + 10.0, 104.0, 32.0), "Force Quit…", Kind::Plain) { self.ask = true; } if ui.btn(rect(ui.w - 114.0, f.y + 10.0, 98.0, 32.0), "Quit", Kind::Primary) { self.kill(libc::SIGTERM); } }
        ui.unblock(ask); if ask { let n = self.procs.iter().find(|p| Some(p.pid) == self.sel).map_or(String::new(), |p| p.name.clone()); let r = ui.dialog(420.0, 170.0, &format!("Force “{n}” to quit?")); ui.para(r.x, r.y, r.w, "Any changes it has not saved will be lost."); if ui.btn(rect(r.right() - 218.0, r.bottom() - 32.0, 96.0, 32.0), "Cancel", Kind::Plain) || ui.keys.iter().any(|k| k.code == crate::keys::ESC) { self.ask = false; ui.again = true; } if ui.btn(rect(r.right() - 112.0, r.bottom() - 32.0, 112.0, 32.0), "Force Quit", Kind::Danger) { self.ask = false; self.kill(libc::SIGKILL); ui.again = true; } }
    }
}

/// Polls the one background job PID 1 may be running. 100 = finished, 101 = failed.
fn job() -> (u32, String) { match init_call("job") { Ok(s) => { let (a, b) = s.split_once(' ').unwrap_or((&s, "")); (a.parse().unwrap_or(0), b.into()) } Err(e) => (101, e) } }

/// Shows the recovery key of an encrypted disk, with a code that a phone can take it from. Returns the height.
pub fn recovery(ui: &mut Ui, x: f32, y: f32, w: f32, key: &str) -> f32 {
    let t = ui.t.clone(); let r = rect(x, y, w, 132.0); ui.cv.rrect(r, 12.0, t.card); ui.cv.stroke_rrect(r, 12.0, 1.5, t.accent); let b = rect(r.x + 12.0, r.y + 12.0, 108.0, 108.0); ui.cv.rrect(b, 8.0, rgb(0xffffff));
    if let Some((n, m)) = crate::gfx::qr::encode(key) { let p = (96.0 / n as f32 * 2.0).floor() / 2.0; let o = (108.0 - p * n as f32) / 2.0; for (i, on) in m.iter().enumerate() { if *on { ui.cv.fill(rect(b.x + o + (i % n) as f32 * p, b.y + o + (i / n) as f32 * p, p, p), rgb(0)); } } }
    let x = b.right() + 18.0; ui.text(x, r.y + 16.0, 13.0, Weight::Regular, t.dim, "Recovery key"); let k: Vec<&str> = key.split('-').collect(); for (i, l) in k.chunks(4).enumerate() { ui.text(x, r.y + 38.0 + i as f32 * 26.0, 19.0, Weight::Bold, t.text, &l.join(" - ")); }
    if ui.btn(rect(r.right() - 84.0, r.bottom() - 42.0, 72.0, 30.0), "Copy", Kind::Plain) { ui.copy(key); } r.h
}
pub struct Installer { step: u8, disks: Vec<(String, u64, String, String)>, sel: Option<usize>, sure: bool, pct: u32, msg: String, live: bool, pw: [String; 2], key: String, noted: bool }
impl Installer {
    pub fn new() -> Installer { let mut i = Installer { step: 0, disks: vec![], sel: None, sure: false, pct: 0, msg: String::new(), live: init_call("mode").as_deref() != Ok("installed"), pw: Default::default(), key: String::new(), noted: false }; i.look(); i }
    fn look(&mut self) { self.sel = None; self.sure = false; self.disks = init_call("disks").unwrap_or_default().lines().filter_map(|l| { let mut f = l.split('\t'); Some((f.next()?.into(), f.next()?.parse().ok()?, f.next().unwrap_or("").trim().into(), f.next().unwrap_or("").trim().into())) }).collect(); }
    fn go(&mut self, ui: &mut Ui, how: &str) { let d = self.disks[self.sel.unwrap()].0.clone(); let p = std::mem::take(&mut self.pw)[0].clone(); match init_call(&format!("install {d} {how}\n{p}")) { Ok(_) => { self.step = 1; self.pct = 0; self.msg = "Starting".into(); } Err(e) => { self.msg = e; self.step = 3; } } ui.focus = None; ui.again = true; }
}
impl App for Installer {
    fn title(&self) -> String { "Install Meridian".into() }
    fn closing(&mut self) -> bool { self.step != 1 }
    fn frame(&mut self, ui: &mut Ui) {
        let t = ui.t.clone(); title(ui, "Install Meridian"); ui.header(rect(0.0, 0.0, ui.w, HEADER)); let (x, w) = (36.0, ui.w - 72.0); let by = ui.h - 58.0;
        match self.step {
            0 if !self.live => { icon(&mut ui.cv, "check", ui.w / 2.0, 170.0, 48.0, t.good); ui.cv.text_in(rect(x, 210.0, w, 30.0), Align::Center, 19.0, Weight::Bold, t.text, "Meridian is already installed"); ui.cv.text_in(rect(x, 242.0, w, 24.0), Align::Center, 13.5, Weight::Regular, t.dim, "You are running it from this computer's disk."); }
            0 => {
                ui.text(x, HEADER + 24.0, 20.0, Weight::Bold, t.text, "Where should Meridian go?"); ui.para(x, HEADER + 56.0, w, if self.disks.iter().any(|d| !d.3.is_empty()) { "Choose a disk. If Meridian is already on it, your files and settings can stay." } else { "Choose a disk. Everything already on it will be erased." }); let mut y = HEADER + 90.0;
                if self.disks.is_empty() { let r = rect(x, y, w, 96.0); ui.cv.rrect(r, 12.0, t.card); ui.cv.stroke_rrect(r, 12.0, 1.0, t.line); ui.cv.text_in(rect(x, y + 22.0, w, 24.0), Align::Center, 14.0, Weight::Bold, t.text, "No suitable disk was found"); ui.cv.text_in(rect(x, y + 48.0, w, 24.0), Align::Center, 13.0, Weight::Regular, t.dim, "Connect a disk of at least 8 GB, then check again."); }
                for (i, (n, b, m, has)) in self.disks.iter().enumerate().take(3) { let r = rect(x, y, w, 58.0); let h = ui.hit(900 + i as u64, r, true); let on = self.sel == Some(i); ui.cv.rrect(r, 12.0, if h.hot && !on { t.hover } else { t.card }); ui.cv.stroke_rrect(r, 12.0, if on { 2.0 } else { 1.0 }, if on { t.accent } else { t.line }); icon(&mut ui.cv, "drive", x + 30.0, r.cy(), 24.0, if on { t.accent } else { t.dim }); ui.cv.text(x + 58.0, y + 11.0, 14.0, Weight::Bold, t.text, &format!("{} {}", super::size(*b), if m.is_empty() { "disk" } else { m })); ui.cv.text(x + 58.0, y + 32.0, 12.5, Weight::Regular, t.dim, &format!("/dev/{n}{}", match has.as_str() { "" => "", "encrypted" => "  ·  Meridian is on this disk, encrypted", _ => "  ·  Meridian is on this disk" })); if h.clicked { self.sel = Some(i); self.sure = false; } y += 66.0; }
                if let Some(d) = self.sel.and_then(|s| self.disks.get(s)) { let r = rect(x, by - 58.0, w, 44.0); let lab = format!("Erase everything on /dev/{} and install Meridian", d.0); let mut on = self.sure; if ui.toggle(r.x, r.y + 10.0, "sure", &mut on) { self.sure = on; } ui.label(rect(r.x + 56.0, r.y, r.w - 56.0, r.h), &lab); }
                if ui.btn(rect(x, by, 112.0, 34.0), "Check Again", Kind::Plain) { self.look(); }
                let has = self.sel.and_then(|s| self.disks.get(s)).map_or(String::new(), |d| d.3.clone()); if !has.is_empty() && !self.sure { if ui.btn(rect(x + w - 220.0, by, 220.0, 34.0), "Update, Keep My Files", Kind::Primary) { if has == "encrypted" { self.step = 5; ui.focus_field("disk-pw", None); ui.again = true; } else { self.go(ui, "keep"); } } }
                if self.sel.is_some() && self.sure { if ui.btn(rect(x + w - 150.0, by, 150.0, 34.0), "Continue", Kind::Primary) { self.step = 4; ui.again = true; } }
            }
            4 => {
                ui.text(x, HEADER + 24.0, 20.0, Weight::Bold, t.text, "Should a password protect the disk?"); let mut y = HEADER + 56.0; y += ui.para(x, y, w, "Everything on it is then encrypted: without the password, nobody can read your files, not even with the disk in another computer. You type it when the computer starts, and it is also the password of the screen lock."); y += 12.0;
                for (i, l) in ["Password", "Password again"].iter().enumerate() { let mut v = self.pw[i].clone(); ui.dim(rect(x, y, 300.0, 20.0), l); ui.field(rect(x, y + 22.0, 300.0, 34.0), &format!("new-pw{i}"), &mut v, "", true); self.pw[i] = v; y += 66.0; }
                let (a, b) = (&self.pw[0], &self.pw[1]); let n = a.chars().count(); let bad = if n == 0 { "" } else if n < crate::crypt::SHORTEST { "At least 8 characters. A few words are easy to remember and hard to guess." } else if b.is_empty() { "" } else if a != b { "The two passwords are not the same." } else { "" }; let ok = n >= crate::crypt::SHORTEST && a == b; ui.para(x, y, w, bad);
                if ui.btn(rect(x, by, 80.0, 34.0), "Back", Kind::Plain) { self.step = 0; self.pw = Default::default(); ui.focus = None; ui.again = true; }
                if ui.btn(rect(x + w - 356.0, by, 186.0, 34.0), "Install Without One", if ok { Kind::Plain } else { Kind::Danger }) { self.pw = Default::default(); self.go(ui, ""); }
                else if ui.btn(rect(x + w - 160.0, by, 160.0, 34.0), "Encrypt and Install", if ok { Kind::Danger } else { Kind::Plain }) && ok { self.go(ui, "encrypt"); }
            }
            5 => {
                ui.text(x, HEADER + 24.0, 20.0, Weight::Bold, t.text, "Open the disk"); let y = HEADER + 56.0; let y = y + 16.0 + ui.para(x, y, w, "This disk is encrypted. Type its password, or the recovery key, so that your files and settings can stay."); let mut v = self.pw[0].clone(); let (_, enter) = ui.field(rect(x, y, 300.0, 34.0), "disk-pw", &mut v, "Password", true); self.pw[0] = v;
                if ui.btn(rect(x, by, 80.0, 34.0), "Back", Kind::Plain) { self.step = 0; self.pw = Default::default(); ui.focus = None; ui.again = true; } else if (ui.btn(rect(x + w - 220.0, by, 220.0, 34.0), "Update, Keep My Files", Kind::Primary) || enter) && !self.pw[0].is_empty() { self.go(ui, "keep"); }
            }
            1 => { let (p, m) = job(); self.pct = p; self.msg = m; if p == 100 { if let Some((_, k)) = self.msg.split_once('\n') { self.key = k.trim().into(); } self.step = 2; ui.again = true; } else if p > 100 { self.step = 3; ui.again = true; } ui.cv.text_in(rect(x, 170.0, w, 30.0), Align::Center, 19.0, Weight::Bold, t.text, "Installing Meridian"); bar(ui, rect(x + 60.0, 224.0, w - 120.0, 8.0), self.pct.min(100) as f32 / 100.0); let m = self.msg.clone(); ui.cv.text_in(rect(x, 244.0, w, 24.0), Align::Center, 13.5, Weight::Regular, t.dim, &m); ui.cv.text_in(rect(x, 268.0, w, 24.0), Align::Center, 13.5, Weight::Regular, t.dim, "Keep the computer turned on."); ui.after(250); }
            2 if !self.key.is_empty() => {
                ui.text(x, HEADER + 24.0, 20.0, Weight::Bold, t.text, "Meridian is installed. Keep this key safe."); let mut y = HEADER + 56.0; y += ui.para(x, y, w, "If you forget your password, this key is the only other way to your files. Write it down or take it with your phone's camera, and do not keep it only on this computer. It is not shown again."); y += 14.0; let k = self.key.clone(); y += recovery(ui, x, y, w, &k) + 18.0;
                let mut on = self.noted; if ui.toggle(x, y + 6.0, "noted", &mut on) { self.noted = on; } ui.label(rect(x + 56.0, y, w - 56.0, 34.0), "I have the key somewhere safe"); ui.dim(rect(x, by, w - 160.0, 34.0), "Remove the install disc or USB stick, then restart."); if self.noted && ui.btn(rect(x + w - 140.0, by, 140.0, 34.0), "Restart Now", Kind::Primary) { let _ = init_call("reboot"); }
            }
            2 => { icon(&mut ui.cv, "check", ui.w / 2.0, 150.0, 48.0, t.good); ui.cv.text_in(rect(x, 190.0, w, 30.0), Align::Center, 19.0, Weight::Bold, t.text, "Meridian is installed"); ui.cv.text_in(rect(x, 222.0, w, 24.0), Align::Center, 13.5, Weight::Regular, t.dim, "Remove the install disc or USB stick, then restart."); if ui.btn(rect(ui.w / 2.0 - 70.0, 264.0, 140.0, 36.0), "Restart Now", Kind::Primary) { let _ = init_call("reboot"); } }
            _ => { icon(&mut ui.cv, "warning", ui.w / 2.0, 140.0, 44.0, t.danger); ui.cv.text_in(rect(x, 176.0, w, 30.0), Align::Center, 19.0, Weight::Bold, t.text, "Meridian was not installed"); let m = self.msg.clone(); ui.para(x + 40.0, 214.0, w - 80.0, &m); if ui.btn(rect(ui.w / 2.0 - 60.0, by - 20.0, 120.0, 36.0), "Start Again", Kind::Primary) { self.step = 0; self.look(); ui.again = true; } }
        }
    }
}

// name, package, needed extras, description, command ("" = use from Terminal)
const APPS: [(&str, &str, &str, &str, &str); 21] = [
    ("Firefox", "firefox-esr", "font-dejavu", "Web browser", "firefox-esr"), ("GIMP", "gimp", "font-dejavu", "Photo editor (untested)", "gimp"), ("Inkscape", "inkscape", "font-dejavu", "Vector drawing (untested)", "inkscape"), ("LibreOffice", "libreoffice", "font-dejavu", "Documents, sheets and slides (untested)", "libreoffice"),
    ("Mousepad", "mousepad", "font-dejavu", "Small GTK text editor", "mousepad"), ("Foot", "foot", "font-dejavu", "Fast Wayland terminal", "foot"), ("mpv", "mpv", "font-dejavu", "Video player (untested)", "mpv --player-operation-mode=pseudo-gui"), ("Evince", "evince", "font-dejavu", "PDF reader (untested)", "evince"),
    ("Geany", "geany", "font-dejavu", "Small code editor with projects (untested)", "geany"), ("Python", "python3", "", "Programming language", ""), ("Java", "openjdk25-jdk", "", "Java 25 with compiler", ""), ("Maven", "maven", "", "Builds Java projects", ""), ("Gradle", "gradle", "openjdk25-jdk", "Builds Java and Kotlin projects", ""), ("Go", "go", "", "Programming language", ""), ("Rust", "rust", "cargo", "Programming language, with Cargo", ""), ("PHP", "php84", "composer", "Programming language, with Composer", ""), ("Git", "git", "openssh-client", "Version control", ""), ("Node.js", "nodejs", "npm", "JavaScript runtime", ""), ("C compiler", "build-base", "", "GCC, make and headers", ""), ("Vim", "vim", "", "Terminal text editor", ""), ("htop", "htop", "", "Terminal process viewer", "")];
pub struct Store { have: Vec<String>, base: Vec<String>, q: String, tab: usize, scroll: Scroll, busy: Option<String>, note: (String, bool) }
impl Store {
    pub fn new() -> Store { let mut s = Store { have: vec![], base: fs::read_to_string("/usr/lib/devtools/etc/apk/world").unwrap_or_default().split_whitespace().map(String::from).collect(), q: String::new(), tab: 0, scroll: Scroll::default(), busy: None, note: (String::new(), true) }; s.scan(); s }
    fn scan(&mut self) { self.have = fs::read_to_string("/linux/etc/apk/world").unwrap_or_default().split_whitespace().map(String::from).collect(); }
    fn go(&mut self, op: &str, p: &str) { match init_call(&format!("pkg {op} {p}")) { Ok(_) => { self.busy = Some(p.split(' ').next().unwrap().into()); self.note = (format!("{} {p}. The first install also fetches the base system.", if op == "add" { "Installing" } else { "Removing" }), true); } Err(e) => self.note = (e, false) } }
}
impl App for Store {
    fn title(&self) -> String { "Software".into() }
    fn frame(&mut self, ui: &mut Ui) {
        if self.busy.is_some() { let (p, m) = job(); if p >= 100 { self.busy = None; self.note = if p == 100 { ("Finished.".into(), true) } else { (m, false) }; self.scan(); } ui.after(500); }
        let t = ui.t.clone(); let (l, r) = ui.insets(); ui.cv.fill(rect(0.0, 0.0, ui.w, HEADER), t.side); ui.cv.fill(rect(0.0, HEADER - 1.0, ui.w, 1.0), t.line); let mut tab = self.tab; if ui.segments(rect(l + 16.0, 7.0, 200.0, 30.0), &["Discover", "Installed"], &mut tab) { self.tab = tab; self.scroll = Scroll::default(); } if ui.mods & crate::keys::CTRL != 0 && ui.key(33) { ui.focus_field("q", Some(self.q.len())); } let mut q = self.q.clone(); let (_, sub) = ui.field(rect(ui.w - r - 276.0, 7.0, 264.0, 30.0), "q", &mut q, "Search, or type any package name", false); self.q = q; ui.header(rect(0.0, 0.0, ui.w, HEADER));
        let foot = if self.note.0.is_empty() { 0.0 } else { 46.0 }; let body = rect(0.0, HEADER, ui.w, ui.h - HEADER - foot); let ql = self.q.trim().to_lowercase();
        let mut list: Vec<(String, String, String, String, String)> = APPS.iter().filter(|a| (self.tab == 0 || self.have.iter().any(|h| h == a.1)) && (ql.is_empty() || format!("{} {} {}", a.0, a.1, a.3).to_lowercase().contains(&ql))).map(|a| (a.0.into(), a.1.into(), a.2.into(), a.3.into(), a.4.into())).collect();
        if self.tab == 1 { for h in &self.have { if !APPS.iter().any(|a| a.1 == h || a.2 == h) && !self.base.contains(h) && h.contains(&ql) && !["alpine-baselayout", "busybox", "apk-tools", "alpine-keys", "musl-utils", "ca-certificates"].contains(&h.as_str()) { list.push((h.clone(), h.clone(), String::new(), "Alpine Linux package".into(), String::new())); } } }
        else if !ql.is_empty() && !list.iter().any(|a| a.1 == ql) && ql.chars().all(|c| c.is_ascii_alphanumeric() || "-_.+".contains(c)) { list.push((ql.clone(), ql.clone(), String::new(), "Look for this exact package in Alpine Linux".into(), String::new())); }
        let cw = (ui.w - 56.0) / 2.0; let total = list.len().div_ceil(2) as f32 * 88.0 + 76.0; let mut s = self.scroll; let (old, y0) = ui.scroll(body, &mut s, total); let busy = self.busy.clone();
        ui.text(20.0, y0 + 16.0, 19.0, Weight::Bold, t.text, if self.tab == 0 { "Add apps and tools" } else { "On this computer" }); if self.tab == 0 && ui.btn(rect(ui.w - 190.0, y0 + 20.0, 170.0, 32.0), "Have One Made…", Kind::Plain) { ui.command("launch agents apps"); }
        ui.dim(rect(20.0, y0 + 40.0, ui.w - 220.0, 20.0), if self.tab == 0 { "Downloaded from the Alpine Linux package library and kept separate from the system." } else { "Removing something here never affects the system itself." });
        for (i, (n, p, x, d, c)) in list.iter().enumerate() {
            let q = rect(20.0 + (i % 2) as f32 * (cw + 12.0), y0 + 72.0 + (i / 2) as f32 * 88.0, cw, 76.0); if q.bottom() < body.y || q.y > body.bottom() { continue; } ui.cv.rrect(q, 12.0, t.card); ui.cv.stroke_rrect(q, 12.0, 1.0, t.line); let h = hash(p); let col = [0x3b7cff, 0xe0584f, 0x1fa971, 0x8a5cf0, 0xd98613, 0x0f9fb3][(h % 6) as usize]; ui.cv.fill_path(&Path::squircle(q.x + 38.0, q.cy(), 22.0), rgb(col)); ui.cv.text_in(rect(q.x + 16.0, q.y, 44.0, q.h), Align::Center, 20.0, Weight::Bold, rgb(0xffffff), &n[..n.chars().next().map_or(0, |c| c.len_utf8())].to_uppercase());
            ui.cv.text(q.x + 74.0, q.y + 18.0, 14.0, Weight::Bold, t.text, &font::ellipsize(n, 14.0, Weight::Bold, cw - 190.0)); ui.cv.text(q.x + 74.0, q.y + 39.0, 12.5, Weight::Regular, t.dim, &font::ellipsize(d, 12.5, Weight::Regular, cw - 180.0)); let have = self.have.iter().any(|h| h == p); let b = rect(q.right() - 98.0, q.cy() - 16.0, 84.0, 32.0); let key = "\u{200b}".repeat(i);
            if busy.as_ref() == Some(p) { ui.cv.text_in(b, Align::Center, 13.0, Weight::Medium, t.dim, "Working…"); } else if !have { if ui.btn(b, &format!("Install{key}"), Kind::Plain) && busy.is_none() { self.go("add", format!("{p} {x}").trim()); } }
            else if !c.is_empty() && self.tab == 0 { if ui.btn(b, &format!("Open{key}"), Kind::Primary) { ui.command(&format!("exec linux-run {c}")); } } else if self.base.contains(p) { ui.cv.text_in(b, Align::Center, 13.0, Weight::Medium, t.dim, "Built in"); } else if ui.btn(b, &format!("Remove{key}"), Kind::Plain) && busy.is_none() { self.go("del", p); }
        }
        if list.is_empty() { ui.cv.text_in(rect(0.0, y0 + 110.0, ui.w, 30.0), Align::Center, 14.0, Weight::Regular, t.dim, if self.tab == 1 { "Nothing installed yet. Choose something from Discover." } else { "Nothing matches your search." }); } if sub && busy.is_none() && !ql.is_empty() && self.tab == 0 { if let Some(a) = list.iter().find(|a| a.1 == ql) { if !self.have.contains(&a.1) { let p = format!("{} {}", a.1, a.2); self.go("add", p.trim()); } } }
        ui.end_scroll(body, &s, total, old); self.scroll = s; if foot > 0.0 { let f = rect(0.0, ui.h - foot, ui.w, foot); ui.cv.fill(f, t.side); ui.cv.fill(rect(0.0, f.y, ui.w, 1.0), t.line); let c = if self.note.1 { t.dim } else { t.danger }; let n = font::ellipsize(&self.note.0, 13.0, Weight::Medium, ui.w - 40.0); ui.cv.text_in(rect(20.0, f.y, ui.w - 40.0, f.h), Align::Left, 13.0, Weight::Medium, c, &n); }
    }
}
#[cfg(test)]
mod tests { #[test] fn stat_with_odd_names() { assert_eq!(super::stat("12 (a) b (c)) S 1 2 3 4 5 6 7 8 9 10 30 12 0 0"), Some(("a) b (c)".into(), 42))); assert_eq!(super::stat("junk"), None); } }
