//! Agents: give AI models work, follow what they do, answer their questions, and decide which file changes to keep.
mod apps;
mod board;
mod routines;
use super::size;
use crate::agent::{ask, Link};
use crate::client::rich::{self, Doc, Ink};
use crate::client::ui::{hash, Scroll, HEADER};
use crate::client::{App, Kind, Ui};
use crate::gfx::icons::{app_icon, icon};
use crate::gfx::*;
use crate::json::J;
use crate::{jo, keys};
use std::collections::{HashMap, HashSet};
use std::os::fd::RawFd;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const MODES: [(&str, &str); 3] = [("all", "Ask before anything"), ("smart", "Ask when it matters"), ("free", "Don't ask")];
const IDEAS: [(&str, &str); 3] = [("Tidy my Downloads folder", "Sort the files in my Downloads folder into folders by type, and tell me what you moved."), ("Summarize my documents", "Read the files in my Documents folder and give me a short summary of what is there."), ("Make a small web page", "Make a simple, good-looking web page about a topic you choose and save it in my Projects folder.")];

#[derive(Default)]
struct St {
    tasks: Vec<J>, online: bool, loaded: bool, id: String, meta: J, items: Vec<J>, gone: bool, link: Option<std::os::unix::net::UnixStream>,
    changes: Option<Result<Vec<J>, String>>, diff: Option<(String, J)>, screen: Option<(Image, u64)>, watching: String, keys: Option<Vec<String>>, err: String, go: String, busy: bool,
    routines: Option<Vec<J>>, lesson: Option<J>, made: Option<Vec<J>>,
}
/// What the threads talking to the service share with the window; a byte in the pipe asks for a new frame.
struct Shared { st: Mutex<St>, pipe: RawFd }
impl Shared {
    fn get(&self) -> MutexGuard<'_, St> { self.st.lock().unwrap_or_else(|e| e.into_inner()) }
    fn wake(&self) { unsafe { libc::write(self.pipe, [0u8].as_ptr() as _, 1); } }
}
enum Dlg { None, Delete, Discard, Rename(String), Folder(String, Scroll), Card(String, String, String), Again(String, String, String) }
/// What is shown when no task is open.
enum Page { New, Routines, Edit(routines::Edit), Lesson(String, bool), Apps(String, String) }
pub struct Agents {
    page: Page, board: board::Board, team: bool, fresh: bool, sh: Arc<Shared>, fd: RawFd, sel: String, view: usize, drafts: HashMap<String, String>, files: String, folder: String, net: Option<bool>, mode: Option<usize>, side: Scroll, scroll: Scroll, stick: bool, docs: HashMap<(i64, u8), (u64, i32, Arc<Doc>)>, open: HashSet<i64>,
    pick: String, cs: Scroll, ds: Scroll, dlg: Dlg, start: Instant, reply: String, asked: i64, take: bool, ctx: i64, busy: bool, pics: HashMap<String, Option<Arc<crate::gfx::image::Image>>>,
}
fn when(t: i64) -> String {
    unsafe { let now = libc::time(std::ptr::null_mut()); let d = now - t; if d < 60 { return "just now".into(); } if d < 3600 { return format!("{} min ago", d / 60); } let mut n: libc::tm = std::mem::zeroed(); libc::localtime_r(&t, &mut n); let mut o: libc::tm = std::mem::zeroed(); libc::localtime_r(&now, &mut o);
        if (n.tm_yday, n.tm_year) == (o.tm_yday, o.tm_year) { format!("{:02}:{:02}", n.tm_hour, n.tm_min) } else { format!("{} {}", n.tm_mday, ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][n.tm_mon as usize % 12]) } }
}
fn short(p: &str) -> String { let h = crate::config::home(); p.strip_prefix(&h).map_or(p.into(), |r| if r.is_empty() { "Home".into() } else { r.trim_start_matches('/').into() }) }
fn tokens(n: i64) -> String { if n < 1000 { format!("{n} tokens") } else if n < 1_000_000 { format!("{:.0}k tokens", n as f64 / 1e3) } else { format!("{:.1}M tokens", n as f64 / 1e6) } }

impl Agents {
    pub fn new(a: &str) -> Agents {
        let mut p = [0; 2]; unsafe { libc::pipe2(p.as_mut_ptr(), libc::O_CLOEXEC | libc::O_NONBLOCK); } let sh = Arc::new(Shared { st: Mutex::new(St::default()), pipe: p[1] }); let s = sh.clone();
        std::thread::spawn(move || loop { // the list of tasks, for as long as the window is open
            let r = Link::open().and_then(|mut l| { let _ = crate::agent::ask(jo! {"op": "warm"}); l.send(&jo! {"op": "watch"})?; loop { let j = l.next()?; let mut g = s.get(); g.tasks = j["tasks"].arr().to_vec(); g.tasks.sort_by_key(|t| -t["created"].int()); g.online = true; g.loaded = true; drop(g); s.wake(); } });
            let _: Result<(), String> = r; { let mut g = s.get(); g.online = false; g.loaded = true; } s.wake(); std::thread::sleep(Duration::from_millis(700));
        });
        let mut m = Agents { page: Page::New, board: Default::default(), team: false, fresh: false, sh, fd: p[0], sel: String::new(), view: 0, drafts: HashMap::new(), files: String::new(), folder: String::new(), net: None, mode: None, side: Scroll::default(), scroll: Scroll::default(), stick: true, docs: HashMap::new(), open: HashSet::new(), pick: String::new(), cs: Scroll::default(), ds: Scroll::default(), dlg: Dlg::None, start: Instant::now(), reply: String::new(), asked: 0, take: false, ctx: 0, busy: false, pics: HashMap::new() };
        m.check(); m.arg(a); m
    }
    fn check(&self) { self.send(jo! {"op": "keys"}, |s, r| s.keys = r.ok().map(|j| j["keys"].arr().iter().map(|k| k.str().to_string()).collect())); }
    /// `task ID` opens a task, `new TEXT` starts one, `about FILES` begins writing about some files.
    fn arg(&mut self, a: &str) {
        let (c, r) = a.split_once(' ').unwrap_or((a, ""));
        match c { "routines" => self.show_routines(), "lesson" => self.load_lesson(), "apps" => self.show_apps(), "task" => self.select(r), "new" if r.is_empty() => self.select(""), "new" => { let c = crate::config::Config::load(); self.begin(r, c.get("agent.files"), c.on("agent.net"), c.get("agent.mode"), false); } "about" => { self.select(""); self.drafts.insert(String::new(), format!("About {r}: ")); } _ => {} }
    }
    /// Ask the service in the background, so a slow answer never freezes the window.
    fn send(&self, q: J, f: impl FnOnce(&mut St, Result<J, String>) + Send + 'static) { let s = self.sh.clone(); std::thread::spawn(move || { let r = ask(q); { let mut g = s.get(); f(&mut g, r); } s.wake(); }); }
    fn tell(&self, q: J) { self.send(q, |s, r| if let Err(e) = r { s.err = e; }); }
    fn begin(&mut self, text: &str, files: &str, net: bool, mode: &str, team: bool) {
        self.sh.get().busy = true; let q = jo! {"op": "new", "text": text, "files": files, "net": net, "mode": mode, "team": team}; let t = text.to_string();
        self.send(q, move |s, r| { s.busy = false; match r { Ok(j) => s.go = j["id"].str().into(), Err(e) => { s.err = e; s.go = format!("\0{t}"); } } });
    }
    fn select(&mut self, id: &str) {
        if let Some(l) = self.sh.get().link.take() { let _ = l.shutdown(std::net::Shutdown::Both); }
        self.sel = id.into(); self.page = Page::New; self.view = 0; self.fresh = true; self.board = Default::default(); self.scroll = Scroll::default(); self.scroll.y = 1e9; self.stick = true; self.docs.clear(); self.open.clear(); self.pick.clear(); self.reply.clear(); self.take = false; self.dlg = Dlg::None;
        { let mut g = self.sh.get(); g.id = id.into(); g.meta = J::Null; g.items.clear(); g.gone = false; g.changes = None; g.diff = None; g.screen = None; g.watching.clear(); g.err.clear(); } if id.is_empty() { return self.check(); }
        let (s, id) = (self.sh.clone(), id.to_string());
        std::thread::spawn(move || loop {
            let r: Result<(), String> = Link::open().and_then(|mut l| {
                l.send(&jo! {"op": "watch", "id": &id})?; { let mut g = s.get(); if g.id != id { return Ok(()); } g.link = l.closer(); g.items.clear(); }
                loop {
                    let j = l.next()?; let mut g = s.get(); if g.id != id { return Ok(()); } if j["gone"].on() || !j["error"].is_null() { g.gone = true; drop(g); s.wake(); return Ok(()); }
                    let n = j["len"].int().max(0) as usize; for i in j["items"].arr() { let k = i["i"].int() as usize; if g.items.len() <= k && k < 1_000_000 { g.items.resize(k + 1, J::Null); } if let Some(x) = g.items.get_mut(k) { *x = i.clone(); } } g.items.truncate(n);
                    if g.meta["changes"] != j["task"]["changes"] { g.changes = None; } g.meta = j["task"].clone(); drop(g); s.wake();
                }
            });
            if r.is_ok() || s.get().id != id { return; } std::thread::sleep(Duration::from_millis(700));
        });
    }
    fn doc(&mut self, k: (i64, u8), t: &str, w: f32, make: impl Fn(&str, f32) -> Doc) -> Arc<Doc> { let h = hash(t); match self.docs.get(&k) { Some((a, b, d)) if *a == h && *b == w as i32 => d.clone(), _ => { let d = Arc::new(make(t, w)); self.docs.insert(k, (h, w as i32, d.clone())); d } } }
    fn spin(&self, ui: &mut Ui, x: f32, y: f32, r: f32) {
        let on = ui.cfg.on("animations"); let k = if on { (self.start.elapsed().as_millis() / 90 % 8) as usize } else { 0 }; let c = ui.t.accent; for i in 0..8usize { let a = i as f32 * std::f32::consts::TAU / 8.0; let f = 1.0 - ((k + 8 - i) % 8) as f32 / 9.0; ui.cv.circle(x + a.sin() * r, y - a.cos() * r, r * 0.24, alpha(c, f)); } if on { ui.after(90); }
    }
    fn options(&mut self, ui: &mut Ui, x: f32, y: f32, w: f32) {
        let conf = |ui: &Ui, k: &str| ui.cfg.get(k).to_string(); if self.files.is_empty() { self.files = conf(ui, "agent.files"); } if self.folder.is_empty() && self.files.starts_with('/') { self.folder = self.files.clone(); }
        let net = self.net.unwrap_or(ui.cfg.on("agent.net")); let mode = self.mode.unwrap_or(MODES.iter().position(|m| m.0 == ui.cfg.get("agent.mode")).unwrap_or(1)); let t = ui.t.clone(); let cw = (w - 24.0) / 3.0;
        for (i, l) in ["Files it can use", "Internet for its programs", "When it needs permission"].iter().enumerate() { ui.text(x + i as f32 * (cw + 12.0) + 2.0, y, 12.0, Weight::Medium, t.dim, l); }
        let mut v = vec!["Home folder".to_string(), "No files".into()]; if !self.folder.is_empty() { v.push(short(&self.folder)); } v.push("Choose a folder…".into()); let last = v.len() - 1; let mut s = match self.files.as_str() { "home" => 0, "none" => 1, _ => 2 };
        if ui.select(rect(x, y + 20.0, cw, 32.0), "afiles", &v, &mut s) { if s == last { self.dlg = Dlg::Folder(crate::config::home(), Scroll::default()); } else { self.files = match s { 0 => "home".into(), 1 => "none".into(), _ => self.folder.clone() }; } }
        let mut n = net as usize; if ui.select(rect(x + cw + 12.0, y + 20.0, cw, 32.0), "anet", &["Off".into(), "On".into()], &mut n) { self.net = Some(n == 1); }
        let mut m = mode; if ui.select(rect(x + 2.0 * (cw + 12.0), y + 20.0, cw, 32.0), "amode", &MODES.map(|m| m.1.to_string()), &mut m) { self.mode = Some(m); }
    }
    /// Is there a model to talk to? Returns what is missing.
    fn missing(&self, ui: &Ui, s: &St) -> Option<&'static str> {
        let k = ui.cfg.get("agent.provider"); match k { "claude" => if s.keys.as_ref().is_some_and(|k| !k.iter().any(|k| k == "claude")) { Some("Agents need an AI model to think with. Sign in with a Claude or ChatGPT subscription, use an API key or another AI service, or run a model on a computer of your own.") } else { None }, k if crate::agent::login::of(k).is_some() => if crate::agent::login::of(k).is_some_and(|l| l.there()) { None } else { Some("Sign in with your subscription, and your agents can use it.") }, _ => if ui.cfg.get(&format!("agent.{k}.url")).is_empty() || ui.cfg.get(&format!("agent.{k}.model")).is_empty() { Some("Choose which AI model your agents should use.") } else { None } }
    }
    fn welcome(&mut self, ui: &mut Ui, b: Rect) {
        let t = ui.t.clone(); let w = (b.w - 48.0).min(620.0); let x = (b.cx() - w / 2.0).round(); let (miss, online, loaded, busy) = { let s = self.sh.get(); (self.missing(ui, &s), s.online, s.loaded, s.busy) }; let mut y = (b.y + (b.h * 0.5 - 230.0).max(14.0)).round();
        app_icon(&mut ui.cv, "agents", rect(b.cx() - 32.0, y, 64.0, 64.0)); y += 78.0; ui.cv.text_in(rect(x, y, w, 30.0), Align::Center, 22.0, Weight::Bold, t.text, "What should your agent do?"); y += 48.0;
        if loaded && !online { ui.cv.text_in(rect(x, y, w, 22.0), Align::Center, 13.5, Weight::Regular, t.danger, "The agent service is starting. This takes a moment."); y += 34.0; }
        if let Some(m) = miss { let l = font::wrap(m, 13.5, Weight::Regular, w - 40.0); let r = rect(x, y, w, 78.0 + l.len() as f32 * 20.0); ui.cv.rrect(r, 12.0, t.card); ui.cv.stroke_rrect(r, 12.0, 1.0, t.line); for (i, s) in l.iter().enumerate() { ui.cv.text(x + 20.0, y + 16.0 + i as f32 * 20.0, 13.5, Weight::Regular, t.text, s); } if ui.btn(rect(x + 20.0, r.bottom() - 48.0, 130.0, 32.0), "Set Up Agents", Kind::Primary) { ui.command("launch settings agents"); } y = r.bottom() + 16.0; ui.after(1500); if self.start.elapsed() > Duration::from_secs(2) { self.start = Instant::now(); self.check(); } }
        let mut d = self.drafts.remove("").unwrap_or_default(); let h = ui.area_h(&d, w, 8).max(78.0); let (_, sub) = ui.area(rect(x, y, w, h), "new", &mut d, "Describe the task. You can go into detail."); y += h + 14.0; self.options(ui, x, y, w); y += 70.0;
        let ready = !d.trim().is_empty() && !busy && online; let label = if busy { "Starting…" } else { "Start" }; let l = rect(x + w - 110.0, y, 110.0, 34.0); let mut m = self.team as usize; if ui.segments(rect(x, y + 1.0, 200.0, 32.0), &["One Agent", "A Team"], &mut m) { self.team = m == 1; } ui.cv.text_in(rect(x + 1.0, y + 42.0, w, 20.0), Align::Left, 13.0, Weight::Regular, t.dim, if self.team { "Several agents share the job on a board. Good for large jobs, but it uses more AI." } else if ui.cfg.on("agent.review") { "Changes to your files wait until you have looked at them." } else { "Changes to your files are saved when a task ends." });
        if (ui.btn(l, label, if ready { Kind::Primary } else { Kind::Plain }) || sub) && ready { let m = MODES[self.mode.unwrap_or(MODES.iter().position(|m| m.0 == ui.cfg.get("agent.mode")).unwrap_or(1))].0; let (f, n) = (self.files.clone(), self.net.unwrap_or(ui.cfg.on("agent.net"))); let team = std::mem::take(&mut self.team); self.begin(&d, &f, n, m, team); }
        y += 78.0; if d.is_empty() && y + 40.0 < b.bottom() { let cw = (w - 24.0) / 3.0; for (i, (a, p)) in IDEAS.iter().enumerate() { let r = rect(x + i as f32 * (cw + 12.0), y, cw, 40.0); let h = ui.hit(700 + i as u64, r, true); ui.cv.rrect(r, 10.0, if h.hot { t.hover } else { 0 }); ui.cv.stroke_rrect(r, 10.0, 1.0, t.line); ui.cv.text_in(r.inset(6.0), Align::Center, 13.0, Weight::Medium, t.dim, a); if h.focused { ui.ring(r, 10.0); } if h.clicked { d = p.to_string(); ui.focus_field("new", None); } } }
        self.drafts.insert(String::new(), d);
    }
    fn sidebar(&mut self, ui: &mut Ui, sw: f32) {
        let t = ui.t.clone(); ui.cv.fill(rect(0.0, 0.0, sw, ui.h), t.side); ui.cv.fill(rect(sw - 1.0, 0.0, 1.0, ui.h), t.line);
        if ui.nav(rect(8.0, 52.0, sw - 17.0, 34.0), "plus", "New Task", self.sel.is_empty() && matches!(self.page, Page::New)) { self.select(""); ui.focus_field("new", None); }
        let lead = self.sh.get().meta["lead"].str().to_string(); let tasks: Vec<J> = self.sh.get().tasks.iter().filter(|t| t["lead"].str().is_empty()).cloned().collect(); let live = tasks.iter().filter(|t| ["working", "asking"].contains(&t["status"].str())).count(); let foot = if live > 0 { 52.0 } else { 0.0 }; if ui.nav(rect(8.0, 88.0, sw - 17.0, 34.0), "restart", "Routines", self.sel.is_empty() && !matches!(self.page, Page::New | Page::Apps(..))) { self.show_routines(); } if ui.nav(rect(8.0, 124.0, sw - 17.0, 34.0), "grid", "Apps", self.sel.is_empty() && matches!(self.page, Page::Apps(..))) { self.show_apps(); } let r = rect(0.0, 168.0, sw - 1.0, ui.h - 172.0 - foot); let mut s = self.side; let total = tasks.len() as f32 * 52.0 + 6.0; let (old, top) = ui.scroll(r, &mut s, total); let mut go = None;
        for (i, k) in tasks.iter().enumerate() {
            let q = rect(8.0, top + i as f32 * 52.0, sw - 17.0, 50.0); if q.bottom() < r.y || q.y > r.bottom() { continue; } let id = k["id"].str(); let on = id == self.sel || (id == lead && !self.sel.is_empty()); let h = ui.hit(hash(id), q, true); let act = on && ui.active; ui.cv.rrect(q, 9.0, if act { t.accent } else if on { t.press } else if h.hot { t.hover } else { 0 }); let (c, d) = if act { (t.on_accent, alpha(t.on_accent, 0.8)) } else { (t.text, t.dim) };
            let (st, ch) = (if k["needs"].on() { "asking" } else { k["status"].str() }, k["changes"].int()); let sub = match st { "working" => k["note"].str().to_string(), "asking" => if k["needs"].on() { k["note"].str().to_string() } else { "Waiting for your answer".into() }, _ if ch > 0 => format!("{ch} change{} to review", if ch == 1 { "" } else { "s" }), "paused" => k["note"].str().to_string(), _ => format!("Done, {}", when(k["updated"].int())) };
            ui.cv.text_in(rect(q.x + 32.0, q.y + 7.0, q.w - 42.0, 18.0), Align::Left, 13.5, Weight::Medium, c, k["title"].str()); ui.cv.text_in(rect(q.x + 32.0, q.y + 26.0, q.w - 42.0, 17.0), Align::Left, 12.0, Weight::Regular, if st == "asking" && !act { t.accent } else { d }, &sub);
            let (cx, cy) = (q.x + 18.0, q.cy()); match st { "working" if !act => self.spin(ui, cx, cy, 6.0), "working" => icon(&mut ui.cv, "activity", cx, cy, 15.0, c), "asking" => { ui.cv.circle(cx, cy, 9.0, if act { c } else { t.accent }); ui.cv.text_in(rect(cx - 9.0, cy - 9.0, 18.0, 18.0), Align::Center, 13.0, Weight::Bold, if act { t.accent } else { t.on_accent }, "?"); } _ if ch > 0 => icon(&mut ui.cv, "edit", cx, cy, 15.0, if act { c } else { t.accent }), "paused" => icon(&mut ui.cv, "info", cx, cy, 15.0, d), _ => { icon(&mut ui.cv, "check", cx, cy, 14.0, d); if !k["seen"].on() && !on { ui.cv.circle(q.x + q.w - 12.0, q.y + 16.0, 3.5, t.accent); } } }
            if h.focused { ui.ring(q, 9.0); } if h.clicked { go = Some(id.to_string()); }
        }
        ui.end_scroll(r, &s, total, old); self.side = s; if tasks.is_empty() { let g = self.sh.get().loaded; if g { ui.cv.text_in(rect(8.0, 176.0, sw - 17.0, 20.0), Align::Center, 13.0, Weight::Regular, t.faint, "No tasks yet"); } }
        if live > 0 && ui.btn(rect(12.0, ui.h - 44.0, sw - 25.0, 32.0), if live == 1 { "Stop Agent" } else { "Stop All Agents" }, Kind::Plain) { self.tell(jo! {"op": "stop_all"}); }
        if let Some(i) = go { self.select(&i); ui.again = true; }
    }
    /// One step of the agent: a line that opens to show what was done and what came back. Returns its height.
    fn step(&mut self, ui: &mut Ui, it: &J, x: f32, y: f32, w: f32, draw: bool) -> f32 {
        let t = ui.t.clone(); let i = it["i"].int(); let st = it["state"].str(); let a = &it["ask"]; if st == "waiting" && !a.is_null() { return self.question(ui, it, x, y, w, draw); }
        let open = self.open.contains(&i); let (det, out) = (it["detail"].str(), it["out"].str()); let live = st == "running" && !out.is_empty(); let mut h = 34.0; let mut body = String::new();
        if open { if !det.is_empty() { body = det.to_string(); } if !out.is_empty() { if !body.is_empty() { body += "\n\n"; } body += out; } } else if live { let v: Vec<&str> = out.trim_end().lines().rev().take(5).collect(); body = v.into_iter().rev().collect::<Vec<_>>().join("\n"); }
        let d = if body.is_empty() { None } else { let l: Vec<&str> = body.lines().collect(); let b = if l.len() > 400 { format!("{}\n…\n{}", l[..150].join("\n"), l[l.len() - 200..].join("\n")) } else { body }; let d = self.doc((i, 1), &b, w - 24.0, |t, w| rich::plain(t, w, 12.5, Weight::Mono)); h += d.h + 18.0; Some(d) }; if !draw { return h; }
        let r = rect(x, y, w, h); ui.cv.rrect(r, 10.0, t.card); let q = rect(x, y, w, 34.0); let more = !det.is_empty() || !out.is_empty(); let hit = ui.hit(900 + i as u64, q, more); ui.kind(if open { "step, open" } else { "step" }, ""); if hit.hot && more { ui.cv.rrect(q, 10.0, t.hover); } if hit.clicked && more { if open { self.open.remove(&i); } else { self.open.insert(i); } ui.again = true; } if hit.focused { ui.ring(q, 10.0); }
        let ic = match it["tool"].str() { "run_command" => "terminal", "read_file" => "text", "write_file" | "edit_file" => "edit", "open_app" => "window", "see_screen" => "eye", "use_screen" => "desktop", "user_desktop" => "desktop", "fetch_page" => "network", "install_software" => "store", "ask_person" => "user", "remember" => "save", "save_routine" => "restart", "app_guide" => "book", "install_app" => "grid", _ => "grid" };
        icon(&mut ui.cv, ic, x + 19.0, q.cy(), 16.0, t.dim); let code = out.rsplit_once("[ended with error code ").map_or(String::new(), |c| format!("Code {}", c.1.trim_end().trim_end_matches(']'))); let word = match st { "failed" => "Did not work", "denied" => "Not allowed", "stopped" => "Stopped", _ => &code }; let ww = if word.is_empty() { 30.0 } else { font::width(word, 12.5, Weight::Medium) + 20.0 };
        ui.cv.text_in(rect(x + 36.0, q.y, w - 44.0 - ww, q.h), Align::Left, 13.5, Weight::Regular, t.text, it["title"].str());
        match st { "running" => self.spin(ui, r.right() - 18.0, q.cy(), 6.0), "done" if word.is_empty() => icon(&mut ui.cv, "check", r.right() - 18.0, q.cy(), 14.0, t.good), _ => ui.cv.text_in(rect(x, q.y, w - 12.0, q.h), Align::Right, 12.5, Weight::Medium, if st == "failed" { t.danger } else { t.dim }, word) }
        if let Some(d) = d { rich::draw(ui, &d, x + 12.0, y + 40.0, Ink::Dim); } h
    }
    /// Something only the user can decide: permission for a step, or a question from the agent.
    fn question(&mut self, ui: &mut Ui, it: &J, x: f32, y: f32, w: f32, draw: bool) -> f32 {
        let t = ui.t.clone(); let a = &it["ask"]; let i = it["i"].int(); let q = a["question"].on(); let what = self.doc((i, 2), a["what"].str(), w - 36.0, |t, w| if q { rich::markdown(t, w) } else { rich::plain(t, w, 14.5, Weight::Bold) });
        let detail = a["detail"].str(); let det = if detail.is_empty() { None } else { Some(self.doc((i, 3), detail, w - 60.0, |t, w| rich::plain(t, w, 12.5, Weight::Mono))) }; let dh = det.as_ref().map_or(0.0, |d| d.h.min(260.0) + 30.0); let opts: Vec<&str> = a["options"].arr().iter().map(|o| o.str()).collect(); let covers = a["covers"].str();
        let cov = if covers.is_empty() || q { vec![] } else { font::wrap(&format!("“{}” covers {covers}.", if self.sh.get().meta["routine"].str().is_empty() { "Allow for This Task" } else { "Always for This Routine" }), 12.5, Weight::Regular, w - 36.0) }; let mut h = 18.0 + what.h + dh; let oy = h; let mut ox = vec![]; if q { let mut cx = 0.0; let mut cy = 14.0; for o in &opts { let bw = (font::width(o, 13.5, Weight::Medium) + 32.0).min(w - 36.0); if cx > 0.0 && cx + bw > w - 36.0 { cx = 0.0; cy += 42.0; } ox.push((cx, cy, bw)); cx += bw + 10.0; } h += if opts.is_empty() { 14.0 } else { cy + 46.0 } + 36.0 + 16.0; } else { h += 14.0 + 34.0 + 18.0 + cov.len() as f32 * 17.0 + if cov.is_empty() { 0.0 } else { 8.0 }; } if !draw { return h; }
        let r = rect(x, y, w, h); ui.cv.rrect(r, 12.0, t.card); ui.cv.stroke_rrect(r, 12.0, 1.5, t.accent); if let Some(u) = rich::draw(ui, &what, x + 18.0, y + 16.0, Ink::Text) { ui.command(&format!("page {u}")); }
        if let Some(d) = det { let b = rect(x + 18.0, y + 16.0 + what.h + 8.0, w - 36.0, dh - 14.0); ui.cv.rrect(b, 8.0, t.field); let mut s = self.ds; let (old, top) = ui.scroll(b, &mut s, d.h + 16.0); rich::draw(ui, &d, b.x + 12.0, top + 8.0, Ink::Text); ui.end_scroll(b, &s, d.h + 16.0, old); self.ds = s; }
        let id = a["id"].int(); let say = |m: &mut Agents, ans: &str, text: &str| { let q = jo! {"op": "answer", "id": &m.sel, "ask": id, "answer": ans, "text": text}; m.tell(q); m.reply.clear(); };
        if q {
            for (o, (a, b, bw)) in opts.iter().zip(ox) { if ui.btn(rect(x + 18.0 + a, y + oy + b, bw, 34.0), o, Kind::Plain) { say(self, "text", o); } } let f = rect(x + 18.0, r.bottom() - 52.0, w - 36.0 - 100.0, 36.0); let mut v = std::mem::take(&mut self.reply); let (_, sub) = ui.field(f, "reply", &mut v, "Your answer", false); self.reply = v; if (ui.btn(rect(f.right() + 10.0, f.y, 90.0, 36.0), "Answer", Kind::Primary) || sub) && !self.reply.trim().is_empty() { let v = self.reply.clone(); say(self, "text", &v); }
            if self.asked != id { self.asked = id; ui.focus_field("reply", None); }
        } else {
            let by = y + oy + 14.0; let mut bx = x + 18.0; let mut b = |ui: &mut Ui, l: &str, k| { let w = font::width(l, 13.5, Weight::Medium) + 30.0; let r = ui.btn(rect(bx, by, w, 34.0), l, k); bx += w + 10.0; r };
            if b(ui, "Allow Once", Kind::Primary) { say(self, "once", ""); } if !covers.is_empty() && b(ui, if self.sh.get().meta["routine"].str().is_empty() { "Allow for This Task" } else { "Always for This Routine" }, Kind::Plain) { say(self, "always", ""); } if b(ui, "Don't Allow", Kind::Plain) { say(self, "no", ""); }
            for (n, l) in cov.iter().enumerate() { ui.cv.text(x + 18.0, by + 44.0 + n as f32 * 17.0, 12.5, Weight::Regular, t.dim, l); }
        }
        h
    }
    fn item(&mut self, ui: &mut Ui, it: &J, last: bool, x: f32, y: f32, w: f32, draw: bool) -> f32 {
        let t = ui.t.clone(); let i = it["i"].int(); let text = it["text"].str();
        match it["k"].str() {
            "user" => { let d = self.doc((i, 0), text, w * 0.82 - 28.0, |t, w| rich::plain(t, w, 14.0, Weight::Regular)); let bw = d.w() + 28.0; if draw { let r = rect(x + w - bw, y, bw, d.h + 18.0); ui.cv.rrect(r, 14.0, mix(t.bg, t.accent, if t.dark { 0.30 } else { 0.16 })); rich::draw(ui, &d, r.x + 14.0, r.y + 9.0, Ink::Text); self.copy_menu(ui, i, r, text); } d.h + 18.0 + self.pictures(ui, it, x + w, y + d.h + 24.0, draw) }
            "say" => { let d = self.doc((i, 0), text, w, rich::markdown); if draw { if let Some(u) = rich::draw(ui, &d, x, y, Ink::Text) { ui.command(&format!("page {u}")); } self.copy_menu(ui, i, rect(x, y, w, d.h), text); } d.h }
            "note" => { let d = self.doc((i, 0), text, w, |t, w| rich::plain(t, w, 13.5, Weight::Regular)); if draw { rich::draw(ui, &d, x, y, Ink::Dim); } d.h }
            "act" => self.step(ui, it, x, y, w, draw),
            "error" => { let d = self.doc((i, 0), text, w - 60.0, |t, w| rich::plain(t, w, 13.5, Weight::Regular)); let h = d.h + 22.0 + if last { 42.0 } else { 0.0 }; if draw { let r = rect(x, y, w, h); ui.cv.rrect(r, 10.0, alpha(t.danger, 0.12)); icon(&mut ui.cv, "warning", x + 22.0, y + 21.0, 18.0, t.danger); rich::draw(ui, &d, x + 42.0, y + 11.0, Ink::Text); if last { if ui.btn(rect(x + 42.0, r.bottom() - 42.0, 100.0, 30.0), "Try Again", Kind::Plain) { self.tell(jo! {"op": "retry", "id": &self.sel}); } if text.contains("Settings") && ui.btn(rect(x + 152.0, r.bottom() - 42.0, 130.0, 30.0), "Open Settings", Kind::Plain) { ui.command("launch settings agents"); } } } h }
            _ => { let d = self.doc((i, 0), text, w - 40.0, |t, w| rich::plain(t, w, 12.5, Weight::Regular)); if draw { rich::draw(ui, &d, x + (w - d.w()) / 2.0, y, Ink::Dim); } d.h }
        }
    }
    /// Pictures the user sent along, right-aligned below the text. Returns the height they take.
    fn pictures(&mut self, ui: &mut Ui, it: &J, right: f32, y: f32, draw: bool) -> f32 {
        let v = it["pics"].arr(); if v.is_empty() { return 0.0; } let t = ui.t.clone(); let mut x = right; const H: f32 = 116.0;
        for p in v { let key = format!("{}/{}", self.sel, p.str()); let f = format!("{}/{key}", crate::agent::service::root()); let img = self.pics.entry(key).or_insert_with(|| crate::gfx::image::load(&f).map(|i| Arc::new(crate::gfx::image::shrink(&i.px, i.w, i.h, 640, 400)))).clone(); let bw = img.as_ref().map_or(150.0, |i| (i.w as f32 * H / i.h as f32).clamp(60.0, 260.0)); x -= bw; if !draw { continue; } let r = rect(x, y, bw, H);
            match &img { Some(i) => { let bh = i.h as f32 * bw / i.w as f32; ui.cv.image(&i.px, i.w, i.h, rect(x, y + (H - bh) / 2.0, bw, bh), 10.0, 1.0); let h = ui.hit(hash(&f), r, true); if h.hot || h.focused { ui.ring(r, 10.0); } if h.clicked { ui.command(&format!("launch viewer {f}")); } } None => { ui.cv.rrect(r, 10.0, t.card); icon(&mut ui.cv, "image", r.cx(), r.cy() - 8.0, 26.0, t.dim); ui.cv.text_in(rect(r.x, r.cy() + 12.0, r.w, 18.0), Align::Center, 12.0, Weight::Regular, t.dim, "Photo"); } } x -= 8.0; }
        if it["unseen"].on() { if draw { ui.cv.text_in(rect(right - 420.0, y + H + 4.0, 420.0, 18.0), Align::Right, 12.0, Weight::Regular, t.dim, "Not sent: this model is set up without pictures (Settings, Agents)."); } return H + 28.0; } H + 6.0
    }
    fn copy_menu(&mut self, ui: &mut Ui, i: i64, r: Rect, text: &str) { if ui.rpressed && ui.over(r) { self.ctx = i; ui.menu(hash("msg"), vec!["Copy".into()], ui.mouse.0, ui.mouse.1, 0.0, None); } if self.ctx == i { if let Some(0) = ui.pick(hash("msg")) { ui.copy(text); } } }
    fn chat(&mut self, ui: &mut Ui, b: Rect, meta: &J) {
        let t = ui.t.clone(); let items = self.sh.get().items.clone(); let guest = !meta["by"].str().is_empty(); let st = meta["status"].str().to_string(); let busy = st == "working" || st == "asking"; let w = (b.w - 56.0).min(760.0); let x = (b.x + (b.w - w) / 2.0).round();
        // the box for the next message, which grows with it
        let mut d = self.drafts.remove(&self.sel).unwrap_or_default(); let ah = ui.area_h(&d, w - 50.0, 8); let foot = if guest { 44.0 } else { ah + 48.0 }; let r = rect(b.x, b.y, b.w, b.h - foot);
        let mut total = 18.0; let mut at = vec![]; for (n, i) in items.iter().enumerate() { if i.is_null() { continue; } let h = self.item(ui, i, n + 1 == items.len() && st == "paused", x, 0.0, w, false); if h <= 0.0 { continue; } let k = i["k"].str(); let tight = k == "act" && n > 0 && items[n - 1]["k"].str() == "act"; total += if at.is_empty() { 0.0 } else if tight { 4.0 } else { 14.0 }; at.push((n, total, h)); total += h; }
        let think = st == "working" && !items.last().is_some_and(|i| i["state"].str() == "running" || i["k"].str() == "say"); let ch = meta["changes"].int(); let review = ch > 0 && !busy; let tail = total + 14.0; total += if think { 38.0 } else { 0.0 } + if review { 76.0 } else { 0.0 } + 20.0;
        let mut s = self.scroll; let max = (total - r.h).max(0.0); if self.stick { s.y = max; } let (old, top) = ui.scroll(r, &mut s, total); self.stick = s.y >= max - 30.0;
        for (n, y, h) in &at { let y = top + y; if y + h < r.y || y > r.bottom() { continue; } let it = items[*n].clone(); self.item(ui, &it, *n + 1 == items.len() && st == "paused", x, y, w, true); }
        if think { self.spin(ui, x + 8.0, top + tail + 9.0, 7.0); let note = meta["note"].str(); ui.text(x + 26.0, top + tail, 13.5, Weight::Regular, t.dim, if note.is_empty() { "Thinking" } else { note }); }
        if review { let q = rect(x, top + tail + if think { 38.0 } else { 0.0 }, w, 62.0); ui.cv.rrect(q, 12.0, t.card); ui.cv.stroke_rrect(q, 12.0, 1.0, t.line); icon(&mut ui.cv, "edit", q.x + 26.0, q.cy(), 20.0, t.accent); ui.text(q.x + 50.0, q.y + 12.0, 14.0, Weight::Bold, t.text, &format!("{ch} file change{} to review", if ch == 1 { "" } else { "s" })); ui.text(q.x + 50.0, q.y + 33.0, 12.5, Weight::Regular, t.dim, "Your own files stay as they are until you keep them."); if ui.btn(rect(q.right() - 106.0, q.y + 14.0, 92.0, 34.0), "Review", Kind::Primary) { self.view = 1; ui.again = true; } }
        ui.end_scroll(r, &s, total, old); self.scroll = s; if !self.stick && at.len() > 1 { let q = rect(b.cx() - 17.0, r.bottom() - 44.0, 34.0, 34.0); ui.cv.shadow(q, 17.0, 10.0, 3.0, 0x40000000); ui.cv.rrect(q, 17.0, if t.dark { rgb(0x363a43) } else { rgb(0xffffff) }); if ui.icon_btn(q, "down", false, true) { self.stick = true; ui.again = true; } }
        let info = { let c = meta["cost"].num().unwrap_or(0.0); let mut v = vec![meta["model"].str().to_string()]; if c > 0.0 { v.push(if c < 0.01 { "under $0.01".into() } else { format!("${c:.2}") }); } let n = meta["tokens"].int(); if n > 0 { v.push(tokens(n)); } v.retain(|s| !s.is_empty()); v.join(" · ") };
        if guest { ui.cv.fill(rect(b.x, r.bottom(), b.w, 1.0), t.line); ui.cv.text_in(rect(b.x, r.bottom(), b.w, foot), Align::Center, 13.0, Weight::Regular, t.dim, &format!("{} is using this computer's tools. It gets its instructions elsewhere.", meta["by"].str())); return; }
        let ar = rect(x, r.bottom() + 6.0, w - 50.0, ah); let hint = if st == "working" { "Add to the task while it works" } else { "Reply, or give it something else to do" }; let (_, sub) = ui.area(ar, "msg", &mut d, hint); let q = rect(x + w - 40.0, ar.bottom() - 39.0, 40.0, 38.0); let stop = busy && d.trim().is_empty();
        let h = ui.hit(hash("send"), q, true); ui.kind("button", if stop { "stop" } else { "send" }); let full = !d.trim().is_empty(); let bg = if stop { t.danger } else if full { t.accent } else { t.press }; ui.cv.rrect(q, 10.0, if h.hot { mix(bg, rgb(0xffffff), 0.12) } else { bg }); if stop { ui.cv.rrect(rect(q.cx() - 6.0, q.cy() - 6.0, 12.0, 12.0), 2.5, rgb(0xffffff)); } else { icon(&mut ui.cv, "up", q.cx(), q.cy(), 18.0, if full { t.on_accent } else { t.faint }); } if h.focused { ui.ring(q, 10.0); }
        if h.clicked && stop { self.tell(jo! {"op": "stop", "id": &self.sel}); } else if (h.clicked || sub) && full { let keep = d.clone(); let sh = self.sh.clone(); let _ = sh; self.send(jo! {"op": "say", "id": &self.sel, "text": d.trim()}, move |s, r| if let Err(e) = r { s.err = e; s.go = format!("\0{keep}"); }); d.clear(); self.stick = true; }
        let mut m = MODES.iter().position(|k| k.0 == meta["mode"].str()).unwrap_or(1); if ui.select(rect(x, ar.bottom() + 7.0, 182.0, 26.0), "tmode", &MODES.map(|m| m.1.to_string()), &mut m) { self.tell(jo! {"op": "set", "id": &self.sel, "mode": MODES[m].0}); }
        let sees = match meta["files"].str() { "home" => "Home folder".to_string(), "none" => "No files".into(), f => short(f) }; ui.cv.text_in(rect(x + 194.0, ar.bottom() + 7.0, w - 194.0, 26.0), Align::Right, 12.5, Weight::Regular, t.dim, &format!("{sees}{}{info}", if meta["net"].on() { " · Internet on · " } else { " · " })); self.drafts.insert(self.sel.clone(), d);
    }
    fn review(&mut self, ui: &mut Ui, b: Rect, meta: &J) {
        let t = ui.t.clone(); let (list, busy) = { let mut g = self.sh.get(); (g.changes.take(), g.busy) }; let Some(list) = list else { if !busy && !self.busy { self.busy = true; self.sh.get().busy = true; let id = self.sel.clone(); self.send(jo! {"op": "changes", "id": &id}, move |s, r| { s.busy = false; if s.id == id { s.changes = Some(r.map(|j| j["changes"].arr().to_vec())); } }); } if busy { self.spin(ui, b.cx(), b.cy(), 9.0); } self.busy = false; return; };
        self.sh.get().changes = Some(list.clone()); let v = match list { Ok(v) => v, Err(e) => { ui.cv.text_in(b, Align::Center, 13.5, Weight::Regular, t.danger, &e); return; } };
        if v.is_empty() { icon(&mut ui.cv, "check", b.cx(), b.cy() - 34.0, 34.0, t.faint); ui.cv.text_in(rect(b.x, b.cy(), b.w, 24.0), Align::Center, 15.0, Weight::Medium, t.text, "Nothing to review"); ui.cv.text_in(rect(b.x, b.cy() + 24.0, b.w, 22.0), Align::Center, 13.0, Weight::Regular, t.dim, if meta["files"].str() == "none" { "This agent works without your files." } else { "Files that the agent adds, changes or deletes wait here for you." }); return; }
        let work = ["working", "asking"].contains(&meta["status"].str()); ui.dim(rect(b.x + 20.0, b.y, b.w - 300.0, 50.0), if work { "The agent is still working. You can decide now or when it is done." } else { "Your own files stay as they are until you keep a change." });
        let decide = |m: &Agents, op: &str, p: Option<&str>| { let mut q = jo! {"op": op, "id": &m.sel}; if let Some(p) = p { q.set("path", p); } m.sh.get().busy = true; m.send(q, |s, r| { s.busy = false; s.changes = None; if let Err(e) = r { s.err = e; } }); };
        if ui.btn(rect(b.right() - 116.0, b.y + 9.0, 100.0, 32.0), "Keep All", Kind::Primary) { decide(self, "keep", None); } if ui.btn(rect(b.right() - 236.0, b.y + 9.0, 110.0, 32.0), "Discard All…", Kind::Plain) { self.dlg = Dlg::Discard; } ui.cv.fill(rect(b.x, b.y + 50.0, b.w, 1.0), t.line);
        if !v.iter().any(|c| c["path"].str() == self.pick) { self.pick = v[0]["path"].str().into(); } let lw = (b.w * 0.38).clamp(200.0, 340.0); let l = rect(b.x, b.y + 51.0, lw, b.h - 51.0); let mut s = self.cs; let total = v.len() as f32 * 46.0 + 12.0; let (old, top) = ui.scroll(l, &mut s, total);
        for (i, c) in v.iter().enumerate() {
            let q = rect(l.x + 8.0, top + 6.0 + i as f32 * 46.0, lw - 18.0, 44.0); if q.bottom() < l.y || q.y > l.bottom() { continue; } let p = c["path"].str(); let on = p == self.pick; let h = ui.hit(hash(p) ^ 5, q, true); let act = on && ui.active; ui.cv.rrect(q, 8.0, if act { t.accent } else if on { t.press } else if h.hot { t.hover } else { 0 }); let (fg, dm) = if act { (t.on_accent, alpha(t.on_accent, 0.8)) } else { (t.text, t.dim) };
            let (ic, col, word) = match c["kind"].str() { "added" => ("plus", t.good, "Added"), "deleted" => ("trash", t.danger, "Deleted"), _ => ("edit", t.accent, "Changed") }; icon(&mut ui.cv, if c["dir"].on() { "folder" } else { ic }, q.x + 18.0, q.cy(), 16.0, if act { fg } else { col }); let (dir, name) = p.rsplit_once('/').unwrap_or(("", p));
            ui.cv.text_in(rect(q.x + 36.0, q.y + 5.0, q.w - 60.0, 18.0), Align::Left, 13.5, Weight::Medium, fg, name); ui.cv.text_in(rect(q.x + 36.0, q.y + 23.0, q.w - 60.0, 16.0), Align::Left, 12.0, Weight::Regular, dm, &if dir.is_empty() { word.to_string() } else { format!("{word} in {dir}") }); if !c["warn"].str().is_empty() { icon(&mut ui.cv, "warning", q.right() - 16.0, q.cy(), 16.0, if act { fg } else { t.danger }); }
            if h.focused { ui.ring(q, 8.0); } if h.clicked { self.pick = p.into(); self.ds = Scroll::default(); }
        }
        ui.end_scroll(l, &s, total, old); self.cs = s; ui.cv.fill(rect(l.right() - 1.0, l.y, 1.0, l.h), t.line); let c = v.iter().find(|c| c["path"].str() == self.pick).unwrap(); let p = self.pick.clone(); let r = rect(l.right(), l.y, b.right() - l.right(), l.h);
        ui.cv.text_in(rect(r.x + 16.0, r.y + 4.0, r.w - 210.0, 44.0), Align::Left, 14.0, Weight::Bold, t.text, p.rsplit('/').next().unwrap()); if ui.btn(rect(r.right() - 92.0, r.y + 11.0, 76.0, 30.0), "Keep", Kind::Primary) { decide(self, "keep", Some(&p)); } if ui.btn(rect(r.right() - 184.0, r.y + 11.0, 84.0, 30.0), "Discard", Kind::Plain) { decide(self, "discard", Some(&p)); }
        let mut y = r.y + 50.0; let warn = c["warn"].str(); if !warn.is_empty() { let w = font::wrap(&format!("Take care: {warn}."), 13.0, Weight::Regular, r.w - 76.0); let h = w.len() as f32 * 18.0 + 16.0; ui.cv.rrect(rect(r.x + 14.0, y, r.w - 30.0, h), 9.0, alpha(t.danger, 0.12)); icon(&mut ui.cv, "warning", r.x + 32.0, y + 17.0, 16.0, t.danger); for (i, l) in w.iter().enumerate() { ui.cv.text(r.x + 50.0, y + 9.0 + i as f32 * 18.0, 13.0, Weight::Regular, t.text, l); } y += h + 8.0; }
        let key = format!("{p}\0{}\0{}", c["size"].int(), meta["updated"].int()); let have = { let g = self.sh.get(); g.diff.as_ref().filter(|d| d.0 == key).map(|d| d.1.clone()) };
        let Some(df) = have else { self.sh.get().diff = Some((key.clone(), J::Null)); self.docs.remove(&(-1, 0)); let k = key.clone(); self.send(jo! {"op": "diff", "id": &self.sel, "path": &p}, move |s, r| if s.diff.as_ref().is_some_and(|d| d.0 == k) { s.diff = Some((k, r.unwrap_or_else(|e| jo! {"error": e}))); }); return; }; if df.is_null() { return; }
        let say = if c["dir"].on() { "A folder.".to_string() } else if !df["error"].is_null() { df["error"].str().into() } else if !df["text"].on() { format!("This file is not text, or is too long to compare here. Size: {}.", size(c["size"].int().max(0) as u64)) } else { String::new() }; if !say.is_empty() { for (i, l) in font::wrap(&say, 13.5, Weight::Regular, r.w - 32.0).iter().enumerate() { ui.cv.text(r.x + 16.0, y + 6.0 + i as f32 * 20.0, 13.5, Weight::Regular, t.dim, l); } return; }
        let q = rect(r.x, y, r.w, r.bottom() - y); let lines = df["lines"].arr(); let n = (((r.w - 52.0) / font::mono_advance(12.5)) as usize).max(8); let hs: Vec<usize> = lines.iter().map(|l| (l.str().chars().count().saturating_sub(1)).div_ceil(n).max(1)).collect(); let total = hs.iter().sum::<usize>() as f32 * 18.0 + 24.0; let mut s = self.ds; let (old, top) = ui.scroll(q, &mut s, total); let mut y = top + 4.0;
        for (l, h) in lines.iter().zip(hs) { let bh = h as f32 * 18.0; if y + bh > q.y && y < q.bottom() { let l = l.str(); let k = l.chars().next().unwrap_or(' '); let (bg, c) = match k { '+' => (alpha(t.good, 0.15), t.good), '-' => (alpha(t.danger, 0.15), t.danger), _ => (0, t.dim) }; if bg != 0 { ui.cv.fill(rect(q.x, y, q.w, bh), bg); } if k == '~' { ui.cv.fill(rect(q.x + 14.0, y + 9.0, q.w - 28.0, 1.0), t.line); } else { ui.cv.text(q.x + 14.0, y + 1.0, 12.5, Weight::Mono, c, &k.to_string()); let cs: Vec<char> = l.chars().skip(1).map(|c| if c == '\t' { ' ' } else { c }).collect(); for (j, p) in cs.chunks(n).enumerate() { ui.cv.text(q.x + 32.0, y + 1.0 + j as f32 * 18.0, 12.5, Weight::Mono, if bg == 0 { t.dim } else { t.text }, &p.iter().collect::<String>()); } } } y += bh; }
        ui.end_scroll(q, &s, total, old); self.ds = s;
    }
    fn screen(&mut self, ui: &mut Ui, b: Rect, meta: &J) {
        let t = ui.t.clone(); let desk = meta["desk"].on(); let id = self.sel.clone();
        if self.sh.get().watching != id { self.sh.get().watching = id.clone(); let s = self.sh.clone(); std::thread::spawn(move || { let mut n = 0; loop {
            if s.get().watching != id { return; } let r = ask(jo! {"op": "screen", "id": &id}); let im = r.ok().filter(|j| !j["image"].is_null()).and_then(|j| image::decode_png(&crate::json::unbase64(j["image"].str()))); let mut g = s.get(); if g.watching != id { return; }
            let same = match (&im, &g.screen) { (Some(a), Some((b, _))) => a.px == b.px, (None, None) => true, _ => false }; if !same { n += 1; g.screen = im.map(|i| (i, n)); } drop(g); if !same { s.wake(); } std::thread::sleep(Duration::from_millis(400)); } }); }
        let bar = rect(b.x, b.bottom() - 52.0, b.w, 52.0); let v = rect(b.x + 16.0, b.y + 8.0, b.w - 32.0, b.h - 68.0); let sh = self.sh.clone(); let g = sh.get(); let Some((im, _)) = g.screen.as_ref().filter(|_| desk) else { drop(g); icon(&mut ui.cv, "desktop", b.cx(), b.cy() - 34.0, 38.0, t.faint); ui.cv.text_in(rect(b.x, b.cy(), b.w, 24.0), Align::Center, 15.0, Weight::Medium, t.text, "The agent's desktop is not open"); ui.cv.text_in(rect(b.x, b.cy() + 24.0, b.w, 22.0), Align::Center, 13.0, Weight::Regular, t.dim, "Agents have a desktop of their own. You can watch it here when they open an app."); return; };
        let k = (v.w / im.w as f32).min(v.h / im.h as f32); let r = rect((v.cx() - im.w as f32 * k / 2.0).round(), v.y, im.w as f32 * k, im.h as f32 * k); ui.cv.image(&im.px, im.w, im.h, r, 8.0, 1.0); ui.cv.stroke_rrect(r, 8.0, if self.take { 2.0 } else { 1.0 }, if self.take { t.accent } else { t.line }); drop(g);
        if ui.btn(rect(bar.right() - 146.0, bar.y + 10.0, 130.0, 32.0), if self.take { "Stop Helping" } else { "Take Control" }, if self.take { Kind::Primary } else { Kind::Plain }) { self.take = !self.take; ui.focus = None; } ui.dim(rect(bar.x + 18.0, bar.y, bar.w - 190.0, bar.h), if self.take { "Your mouse and keyboard now work inside the agent's desktop." } else { "This is the agent's own desktop. It cannot see or use yours." });
        if !self.take { return; } let (x, y) = (((ui.mouse.0 - r.x) / k) as i64, ((ui.mouse.1 - r.y) / k) as i64); let mut acts: Vec<J> = vec![]; let over = ui.over(r); if over && ui.pressed { acts.push(jo! {"do": if ui.dbl { "double_click" } else { "click" }, "x": x, "y": y}); } if over && ui.rpressed { ui.rpressed = false; acts.push(jo! {"do": "right_click", "x": x, "y": y}); } if over && ui.wheel != 0.0 { acts.push(jo! {"do": "scroll", "x": x, "y": y, "amount": (ui.wheel / 15.0).round() as i64}); ui.wheel = 0.0; }
        for k in std::mem::take(&mut ui.keys) { match k.ch.filter(|c| !c.is_control() && k.mods & (keys::CTRL | keys::ALT | keys::SUPER) == 0) { Some(c) => acts.push(jo! {"do": "type", "text": c.to_string()}), None => acts.push(jo! {"do": "key", "keys": k.chord()}) } } if !acts.is_empty() { self.send(jo! {"op": "input", "id": &self.sel, "actions": J::Arr(acts)}, |_, _| {}); }
    }
    fn dialogs(&mut self, ui: &mut Ui) {
        let t = ui.t.clone(); let mut dlg = std::mem::replace(&mut self.dlg, Dlg::None); let mut close = !matches!(dlg, Dlg::None) && ui.key(keys::ESC);
        match &mut dlg {
            Dlg::None => return,
            Dlg::Card(..) | Dlg::Again(..) => close |= self.card_dialog(ui, &mut dlg),
            Dlg::Delete | Dlg::Discard => { let del = matches!(dlg, Dlg::Delete); let n = self.sh.get().meta["changes"].int(); let r = ui.dialog(400.0, 172.0, if del { "Delete this task?" } else { "Discard all changes?" }); ui.para(r.x, r.y, r.w, if !del { "What the agent did to your files is thrown away. Your own files stay as they are." } else if n > 0 { "The conversation and the file changes you have not kept are deleted for good." } else { "The conversation is deleted for good. Files you kept stay where they are." });
                if ui.btn(rect(r.right() - 218.0, r.bottom() - 32.0, 100.0, 32.0), "Cancel", Kind::Plain) { close = true; } if ui.btn(rect(r.right() - 108.0, r.bottom() - 32.0, 108.0, 32.0), if del { "Delete" } else { "Discard All" }, Kind::Danger) { close = true; let id = self.sel.clone(); if del { let (l, c) = { let g = self.sh.get(); (g.meta["lead"].str().to_string(), g.meta["card"].str().to_string()) }; if l.is_empty() { self.tell(jo! {"op": "delete", "id": &id}); } else { self.tell(jo! {"op": "card", "id": &l, "do": "delete", "card": c}); } self.select(&l); return; } self.sh.get().busy = true; self.send(jo! {"op": "discard", "id": &id}, |s, r| { s.busy = false; s.changes = None; if let Err(e) = r { s.err = e; } }); } }
            Dlg::Rename(v) => { let r = ui.dialog(400.0, 172.0, "Rename task"); let (_, sub) = ui.field(rect(r.x, r.y + 4.0, r.w, 34.0), "tname", v, "Name", false); if ui.btn(rect(r.right() - 218.0, r.bottom() - 32.0, 100.0, 32.0), "Cancel", Kind::Plain) { close = true; } if (ui.btn(rect(r.right() - 108.0, r.bottom() - 32.0, 108.0, 32.0), "Rename", Kind::Primary) || sub) && !v.trim().is_empty() { self.tell(jo! {"op": "set", "id": &self.sel, "title": v.as_str()}); close = true; } }
            Dlg::Folder(p, s) => {
                let home = crate::config::home(); let r = ui.dialog(460.0, 420.0, "Choose a folder"); if *p != home && ui.icon_btn(rect(r.x - 4.0, r.y - 6.0, 30.0, 30.0), "back", false, true) { *p = std::path::Path::new(p.as_str()).parent().map_or(home.clone(), |q| q.to_string_lossy().into_owned()); *s = Scroll::default(); } ui.cv.text_in(rect(r.x + if *p == home { 0.0 } else { 32.0 }, r.y - 6.0, r.w - 40.0, 30.0), Align::Left, 14.0, Weight::Medium, t.text, &short(p));
                let mut v: Vec<String> = std::fs::read_dir(p.as_str()).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| !n.starts_with('.')).collect(); v.sort_by_key(|n| n.to_lowercase()); let l = rect(r.x, r.y + 32.0, r.w, r.h - 80.0); ui.cv.rrect(l, 8.0, t.field); let total = v.len() as f32 * 32.0 + 12.0; let (old, top) = ui.scroll(l, s, total); let mut go = None;
                for (i, n) in v.iter().enumerate() { let q = rect(l.x + 6.0, top + 6.0 + i as f32 * 32.0, l.w - 18.0, 31.0); if ui.nav(q, "folder", n, false) { go = Some(format!("{p}/{n}")); } } if v.is_empty() { ui.cv.text_in(l, Align::Center, 13.0, Weight::Regular, t.faint, "No folders in here"); } let k = *s; ui.end_scroll(l, &k, total, old); if let Some(g) = go { *p = g; *s = Scroll::default(); }
                if ui.btn(rect(r.right() - 258.0, r.bottom() - 32.0, 100.0, 32.0), "Cancel", Kind::Plain) { close = true; } if ui.btn(rect(r.right() - 148.0, r.bottom() - 32.0, 148.0, 32.0), "Use This Folder", if *p == home { Kind::Plain } else { Kind::Primary }) { if *p == home { self.files = "home".into(); } else { self.files = p.clone(); self.folder = p.clone(); } close = true; }
            }
        }
        if !close { self.dlg = dlg; } else { ui.again = true; }
    }
}
impl App for Agents {
    fn title(&self) -> String { if self.sel.is_empty() { "Agents".into() } else { let g = self.sh.get(); let t = g.meta["title"].str(); if t.is_empty() { "Agents".into() } else { t.into() } } }
    fn menus(&self) -> String { let on = !self.sel.is_empty(); let id = |s: &str| if on { s.to_string() } else { String::new() }; let t = |i| if on && self.view == i { "✓" } else { "" }; format!("Task\n\tNew Task|ctrl+n|new\n\tRoutines|ctrl+r|routines\n\tTeach by Showing||teach\n\tApps||apps\n\t-\n\tStop|ctrl+.|{}\n\tStop All Agents||stopall\n\t-\n\tRename…||{}\n\tDelete…||{}\nView\n\t{}Team Board|ctrl+0|{}\n\t{}Conversation|ctrl+1|{}\n\t{}File Changes|ctrl+2|{}\n\t{}Agent's Screen|ctrl+3|{}\n\t-\n\tAgent Settings…||settings\n", id("stop"), id("rename"), id("delete"), t(3), { let g = self.sh.get(); if on && (g.meta["team"].on() || !g.meta["lead"].str().is_empty()) { "board" } else { "" } }, t(0), id("v0"), t(1), id("v1"), t(2), id("v2")) }
    fn menu(&mut self, id: &str, ui: &mut Ui) {
        if self.take && self.view == 2 && id == "stop" { return; }
        match id { "routines" => self.show_routines(), "teach" => ui.command("teach start"), "apps" => self.show_apps(), "new" => { self.select(""); ui.focus_field("new", None); } "stop" => self.tell(jo! {"op": "stop", "id": &self.sel}), "stopall" => self.tell(jo! {"op": "stop_all"}), "delete" => self.dlg = Dlg::Delete, "rename" => { let v = self.sh.get().meta["title"].str().to_string(); self.dlg = Dlg::Rename(v); ui.focus_field("tname", Some(999)); } "board" => if self.sh.get().meta["team"].on() { self.view = 3; } else { let l = self.sh.get().meta["lead"].str().to_string(); if !l.is_empty() { self.select(&l); } }, "v0" | "v1" | "v2" => { self.view = id[1..].parse().unwrap(); self.stick = true; } "settings" => ui.command("launch settings agents"), _ => if let Some(a) = id.strip_prefix("arg ") { self.arg(a); if self.sel.is_empty() { ui.focus_field("new", None); } } }
    }
    fn fd(&self) -> Option<RawFd> { Some(self.fd) }
    fn readable(&mut self) { let mut b = [0u8; 256]; while unsafe { libc::read(self.fd, b.as_mut_ptr() as _, 256) } > 0 {} }
    fn frame(&mut self, ui: &mut Ui) {
        let go = std::mem::take(&mut self.sh.get().go); if go == "\0\0apps" { self.load_made(); } else if go == "\0\0routines" { self.files.clear(); self.net = None; self.mode = None; self.show_routines(); } else if let Some(t) = go.strip_prefix('\0') { self.drafts.insert(self.sel.clone(), t.into()); } else if !go.is_empty() { self.drafts.remove(""); self.select(&go); ui.focus_field("msg", None); }
        if ui.focus.is_none() && self.sel.is_empty() && matches!(self.page, Page::New) && matches!(self.dlg, Dlg::None) && !ui.down { ui.focus_field("new", None); ui.again = false; }
        let (meta, gone, err) = { let g = self.sh.get(); (g.meta.clone(), g.gone, g.err.clone()) }; if gone { self.select(""); } if self.fresh && !meta.is_null() && meta["id"].str() == self.sel { self.fresh = false; if meta["team"].on() { self.view = 3; } } if self.view != 2 || self.sel.is_empty() { self.sh.get().watching.clear(); self.take = false; }
        let t = ui.t.clone(); let (l, r) = ui.insets(); let sw = (ui.w * 0.27).clamp(200.0f32.max(l + 60.0), 270.0); let modal = !matches!(self.dlg, Dlg::None); ui.block(modal); let taken = if self.take { std::mem::take(&mut ui.keys) } else { vec![] }; self.sidebar(ui, sw); ui.keys.extend(taken);
        let b = rect(sw, HEADER, ui.w - sw, ui.h - HEADER);
        if self.sel.is_empty() { match std::mem::replace(&mut self.page, Page::New) { Page::New => self.welcome(ui, b), Page::Routines => { self.page = Page::Routines; self.routines(ui, b); } Page::Edit(e) => self.edit(ui, b, e), Page::Lesson(n, p) => self.lesson(ui, b, n, p), Page::Apps(d, s) => self.apps(ui, b, d, s) } } else {
            let n = meta["changes"].int(); let lead = meta["lead"].str().to_string(); let mut labels = vec![(0, "Conversation".to_string()), (1, if n > 0 { format!("Changes ({n})") } else { "Changes".into() }), (2, "Screen".into())]; if meta["team"].on() { labels.insert(0, (3, "Board".into())); } if !lead.is_empty() { labels.remove(1); if self.view == 1 { self.view = 0; } }
            let vw = (labels.len() as f32 * 100.0).min(ui.w - sw - r - 60.0); let vr = rect(ui.w - r - 14.0 - 34.0 - vw, 7.0, vw, 30.0); let mut v = labels.iter().position(|l| l.0 == self.view).unwrap_or(0); let ls: Vec<&str> = labels.iter().map(|s| s.1.as_str()).collect(); let back = if lead.is_empty() { 0.0 } else { 30.0 }; if back > 0.0 && ui.icon_btn(rect(sw + 12.0, 7.0, 30.0, 30.0), "back", false, true) { self.select(&lead); ui.again = true; return; } if ui.segments(vr, &ls, &mut v) { let v = labels[v].0; self.view = v; self.stick = true; if v == 1 { self.sh.get().changes = None; } }
            ui.cv.text_in(rect(sw + 22.0 + back, 0.0, (vr.x - sw - 34.0 - back).max(0.0), HEADER), Align::Left, 15.0, Weight::Bold, t.text, meta["title"].str()); let m = rect(ui.w - r - 42.0, 7.0, 30.0, 30.0); let mid = hash("more"); if ui.icon_btn(m, "list", false, true) { ui.menu(mid, vec!["Rename…".into(), "Copy Conversation".into(), "-".into(), "Delete…".into()], m.x - 110.0, m.bottom() + 4.0, 0.0, None); }
            match ui.pick(mid) { Some(0) => { self.dlg = Dlg::Rename(meta["title"].str().into()); ui.focus_field("tname", Some(999)); } Some(1) => { let s: String = self.sh.get().items.iter().filter_map(|i| match i["k"].str() { "user" => Some(format!("You: {}\n\n", i["text"].str())), "say" => Some(format!("{}\n\n", i["text"].str())), "act" => Some(format!("[{}]\n\n", i["title"].str())), _ => None }).collect(); ui.copy(&s); } Some(3) => self.dlg = Dlg::Delete, _ => {} }
            ui.cv.fill(rect(sw, HEADER - 1.0, ui.w - sw, 1.0), t.line); if !meta.is_null() { match self.view { 0 => self.chat(ui, b, &meta), 1 => self.review(ui, b, &meta), 3 => self.board(ui, b, &meta), _ => self.screen(ui, b, &meta) } if !meta["seen"].on() && meta["status"].str() == "done" && ui.active { self.sh.get().meta.set("seen", true); self.tell(jo! {"op": "set", "id": &self.sel, "seen": true}); } }
        }
        if !err.is_empty() { let w = font::wrap(&err, 13.5, Weight::Regular, 380.0); let q = rect(b.cx() - 220.0, HEADER + 10.0, 440.0, w.len() as f32 * 19.0 + 24.0); ui.cv.shadow(q, 12.0, 18.0, 5.0, 0x50000000); ui.cv.rrect(q, 12.0, if t.dark { rgb(0x43292b) } else { rgb(0xfdecea) }); icon(&mut ui.cv, "warning", q.x + 22.0, q.y + 21.0, 17.0, t.danger); for (i, l) in w.iter().enumerate() { ui.cv.text(q.x + 42.0, q.y + 12.0 + i as f32 * 19.0, 13.5, Weight::Regular, t.text, l); } if ui.icon_btn(rect(q.right() - 32.0, q.y + 7.0, 26.0, 26.0), "close", false, true) { self.sh.get().err.clear(); } }
        ui.header(rect(0.0, 0.0, ui.w, HEADER)); ui.unblock(modal); self.dialogs(ui);
    }
}
