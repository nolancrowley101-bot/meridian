//! Window server: owns the screen and input, speaks Wayland to apps, and draws the desktop shell.
mod backend;
pub mod lesson;
mod proto;
pub mod shell;
use crate::config::{Config, Theme};
use crate::gfx::*;
use crate::keys;
use crate::wire::{a, Conn};
use backend::{Backend, Ev};
use proto::{Client, Obj, Surface};
use std::collections::{HashMap, HashSet};
use std::os::fd::AsRawFd;
use std::rc::Rc;
use std::time::{Duration, Instant};

pub type Sid = u64;
pub const TITLE: f32 = 34.0;
const SHADOW: f32 = 46.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State { Normal, Max, Full, Snap([f32; 4]) }
#[derive(Clone, Copy, PartialEq)]
pub enum Deco { Client, Server, Unified }
#[derive(Clone, Copy, PartialEq)]
pub enum Grab { Move, Resize(u32) }
pub enum Cursor { Shape(u32), Surface(Sid, i32, i32), Hidden }

pub struct Window {
    pub sid: Sid, xs: u32, tl: u32, pub title: String, pub app: String, pub r: Rect, pub mapped: bool, pub state: State, min: (f32, f32), pub deco: Deco,
    pub menus: Vec<shell::MenuDef>, pub ws: usize, restore: Rect, pub parent: Option<Sid>, pub hidden: bool, about: String, /// The file or folder it shows, if its app says so.
    pub doc: String, configured: bool, born: Option<Instant>, sent: (i32, i32, u32),
    /// Its turn when windows arrange themselves.
    pub order: Sid, before: Option<Rect>,
}
impl Window {
    fn new(sid: Sid, xs: u32, tl: u32) -> Window {
        Window { sid, xs, tl, title: String::new(), app: String::new(), r: Rect::default(), mapped: false, state: State::Normal, min: (120.0, 80.0), deco: Deco::Client, menus: vec![], ws: 0, restore: Rect::default(), parent: None, hidden: false, about: String::new(), doc: String::new(), configured: false, born: None, sent: (-1, -1, 0), order: sid, before: None }
    }
    fn bar(&self) -> f32 { if self.deco == Deco::Server && self.state != State::Full { TITLE } else { 0.0 } }
    fn radius(&self, cfg: &Config) -> f32 { if matches!(self.state, State::Max | State::Full) || self.deco == Deco::Client { 0.0 } else { cfg.num("window.radius").clamp(0.0, 24.0) } }
}
/// A fading picture of a window that has closed or been minimized.
struct Ghost { px: Vec<u32>, w: i32, h: i32, from: Rect, to: Rect, t: Instant }

pub struct Srv {
    logged: Instant,
    be: Backend, cv: Canvas, pub lw: f32, pub lh: f32, scale: f32,
    pub cfg: Config, pub th: Theme, wall: Vec<u32>, frost: Vec<u32>, wall_key: String,
    clients: HashMap<u32, Client>, next_client: u32, surfs: HashMap<Sid, Surface>, next_sid: Sid, serial: u32,
    pub wins: Vec<Window>, popups: Vec<Sid>, ghosts: Vec<Ghost>, pub ws: usize,
    mx: f32, my: f32, pub mods: u32, caps: bool, buttons: u32, ptr_focus: Option<(Sid, f32, f32)>, kb_focus: Option<Sid>, cursor: Cursor, last_cursor: IRect,
    grab: Option<(Sid, Grab, f32, f32, Rect)>, snap_hint: Option<[f32; 4]>, eaten: HashSet<u32>, last_click: (Instant, f32, f32), selection: Option<(u32, u32)>, board: Option<String>, under: Option<Sid>,
    damage: Vec<IRect>, want_frame: bool, start: Instant, pub sh: shell::Shell,
    /// Somebody driving this desktop waits for the picture to stop changing: (give up at, last change).
    calm: Option<(Instant, Instant)>,
}

pub fn run() -> ! {
    unsafe { libc::signal(libc::SIGPIPE, libc::SIG_IGN); }
    let cfg = Config::load();
    let be = Backend::new(cfg.get("display.mode"));
    let (w, h) = be.size();
    let th = Theme::new(&cfg);
    let mut s = Srv { logged: Instant::now(), be, cv: Canvas::new(w, h, 1.0), lw: 0.0, lh: 0.0, scale: 1.0, cfg, th, wall: vec![], frost: vec![], wall_key: String::new(), clients: HashMap::new(), next_client: 1, surfs: HashMap::new(), next_sid: 1, serial: 1,
        wins: vec![], popups: vec![], ghosts: vec![], ws: 0, mx: 0.0, my: 0.0, mods: 0, caps: false, buttons: 0, ptr_focus: None, kb_focus: None, cursor: Cursor::Shape(1), last_cursor: IRect::default(),
        grab: None, snap_hint: None, eaten: HashSet::new(), last_click: (Instant::now(), 0.0, 0.0), selection: None, board: None, under: None, damage: vec![], want_frame: false, start: Instant::now(), sh: shell::Shell::new(), calm: None };
    let dir = crate::wire::runtime_dir(); let sock = format!("{dir}/wayland-0"); let _ = std::fs::remove_file(&sock);
    let l = std::os::unix::net::UnixListener::bind(&sock).unwrap_or_else(|e| { eprintln!("{sock}: {e}"); std::process::exit(1) });
    let _ = l.set_nonblocking(true);
    std::env::set_var("WAYLAND_DISPLAY", "wayland-0"); std::env::set_var("XDG_SESSION_TYPE", "wayland"); std::env::set_var("XDG_CURRENT_DESKTOP", "Meridian");
    s.apply_config(true);
    (s.mx, s.my) = (s.lw / 2.0, s.lh / 2.0);
    s.start_session();
    let mut told = false;
    let ino = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
    if let Some(d) = std::path::Path::new(&crate::config::path()).parent() { let _ = std::fs::create_dir_all(d); let p = std::ffi::CString::new(d.to_string_lossy().as_bytes()).unwrap(); unsafe { libc::inotify_add_watch(ino, p.as_ptr(), libc::IN_CLOSE_WRITE | libc::IN_MOVED_TO); } }
    loop {
        let mut fds: Vec<libc::pollfd> = vec![]; let mut add = |fd, ev| fds.push(libc::pollfd { fd, events: ev, revents: 0 });
        add(l.as_raw_fd(), libc::POLLIN); add(ino, libc::POLLIN);
        let ids: Vec<u32> = s.clients.keys().copied().collect();
        for i in &ids { let c = &s.clients[i].conn; add(c.fd, libc::POLLIN | if c.pending() > 0 { libc::POLLOUT } else { 0 }); }
        for f in s.be.fds() { add(f, libc::POLLIN); }
        let busy = s.animating();
        let at = s.strip(); if at != s.sh.strip_at { for r in [at, s.sh.strip_at].into_iter().flatten() { s.damage_r(r.inset(-28.0)); } s.sh.strip_at = at; s.sh.strip_hot = false; }
        let wait = if !s.damage.is_empty() || s.want_frame || busy { if s.be.ready() { 0 } else { 8 } } else if s.calm.is_some() { 20 } else { s.sh.next_tick() };
        unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, wait); }
        if let Ok((c, _)) = l.accept() { use std::os::fd::IntoRawFd; s.accept(c.into_raw_fd()); }
        for (k, i) in ids.iter().enumerate() { if fds[k + 2].revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR) != 0 { s.read_client(*i); } }
        for e in s.be.read() { s.input(e); }
        if fds[1].revents != 0 { let mut b = [0u8; 4096]; unsafe { while libc::read(ino, b.as_mut_ptr() as _, b.len()) > 0 {} } let n = Config::load(); if n != s.cfg { s.cfg = n; s.apply_config(false); } }
        s.tick();
        if s.be.ready() && (busy || !s.damage.is_empty() || s.want_frame) { s.frame(); s.settle(); if !told { told = true; let d = s.be.describe(); std::thread::spawn(move || crate::wire::init_call(&format!("ready {d}"))); } }
        if let Some((end, last)) = s.calm { if last.elapsed() > Duration::from_millis(130) || Instant::now() > end { s.calm = None; reply(); } }
        for i in s.clients.keys().copied().collect::<Vec<_>>() { let c = s.clients.get_mut(&i).unwrap(); if c.conn.flush().is_err() { c.dead = true; } if c.dead { s.drop_client(i); } }
    }
}

/// Answer one line on standard output (scripted displays only).
fn reply() { use std::io::Write; let mut o = std::io::stdout(); let _ = o.write_all(b"ok\n"); let _ = o.flush(); }

impl Srv {
    fn bump(&mut self) -> u32 { self.serial += 1; self.serial }
    fn now(&self) -> u32 { self.start.elapsed().as_millis() as u32 }
    pub fn anim(&self) -> bool { self.cfg.on("animations") }
    pub fn win(&self, s: Sid) -> Option<&Window> { self.wins.iter().find(|w| w.sid == s) }
    pub fn win_mut(&mut self, s: Sid) -> Option<&mut Window> { self.wins.iter_mut().find(|w| w.sid == s) }
    pub fn visible(&self, w: &Window) -> bool { w.mapped && !w.hidden && w.ws == self.ws }
    pub fn active(&self) -> Option<&Window> { self.kb_focus.and_then(|f| self.win(f)) }
    fn root_of(&self, mut s: Sid) -> Sid { while let Some(p) = self.surfs.get(&s).and_then(|s| s.parent) { s = p; } s }
    fn ptr_client_is(&self, c: u32) -> bool { self.ptr_focus.is_some_and(|f| self.surfs.get(&f.0).is_some_and(|s| s.client == c)) }

    // ---- configuration ----
    pub fn apply_config(&mut self, first: bool) {
        if !first { let m = self.cfg.get("display.mode").to_string(); if !m.is_empty() { self.be.set_mode(&m); } }
        self.th = Theme::new(&self.cfg); icons::use_set(self.cfg.get("icons"), self.th.dark); self.sh.binds = self.cfg.hotkeys();
        let last = self.cfg.workspaces() - 1; for w in &mut self.wins { w.ws = w.ws.min(last); } if self.ws > last { self.ws = last; self.focus_top(); }
        let (w, h) = self.be.size();
        let sc = match self.cfg.num("scale") as i32 { 1 => 1.0, 2 => 2.0, _ => if h >= 1700 { 2.0 } else { 1.0 } };
        let resized = (w, h) != (self.cv.w, self.cv.h) || sc != self.scale;
        self.scale = sc; self.cv = Canvas::new(w, h, sc); (self.lw, self.lh) = (w as f32 / sc, h as f32 / sc);
        let key = format!("{} {w} {h}", self.cfg.get("wallpaper"));
        if key != self.wall_key {
            self.wall = wallpaper::render(self.cfg.get("wallpaper"), w, h);
            self.frost = self.wall.clone(); blur(&mut self.frost, w, h, (h / 26).max(4)); self.wall_key = key;
        }
        std::env::set_var("TZ", self.cfg.get("timezone")); extern "C" { fn tzset(); } unsafe { tzset(); }
        let t = self.shared_config();
        for c in self.clients.keys().copied().collect::<Vec<_>>() {
            for o in self.objs_of(c, |o| matches!(o, Obj::Shell)) { self.send(c, o, 0, a().s(&t)); }
            if resized { for o in self.objs_of(c, |o| matches!(o, Obj::Output)) { self.send_output(c, o, 3); } }
        }
        self.relayout(); self.damage_all();
    }
    /// Preferences as sent to apps, plus facts about the display (keys starting with `_`).
    pub fn shared_config(&self) -> String {
        let (l, r) = self.insets();
        format!("{}_modes = {}\n_mode = {}x{}\n_scale = {}\n_left = {l}\n_right = {r}\n", self.cfg.text(), self.be.modes().join(","), self.cv.w, self.cv.h, self.scale)
    }
    /// Header space that apps with unified title bars must leave for the window buttons.
    fn insets(&self) -> (f32, f32) {
        let b = if self.cfg.get("window.button-style") == "dots" { 78.0 } else { 116.0 };
        let m = if self.has_bar() { 0.0 } else { 34.0 };
        if self.cfg.get("window.buttons") == "left" { (b + m, 0.0) } else { (m, b) }
    }
    /// Re-place every window whose geometry follows the screen.
    pub fn relayout(&mut self) {
        for i in 0..self.wins.len() { if self.wins[i].state != State::Normal && self.wins[i].mapped { let s = self.wins[i].sid; self.fit(s); } }
        if !self.cfg.on("tiling") { for i in 0..self.wins.len() { if let Some(r) = self.wins[i].before.take() { let s = self.wins[i].sid; if self.wins[i].state == State::Normal { self.set_rect(s, r); } else { self.wins[i].restore = r; } } } }
        self.tile();
        let wa = self.work_area();
        for w in &mut self.wins { if w.state == State::Normal { w.r.y = w.r.y.clamp(wa.y, (wa.bottom() - 40.0).max(wa.y)); w.r.x = w.r.x.clamp(wa.x - w.r.w + 80.0, wa.right() - 80.0); } }
    }

    // ---- damage ----
    pub fn damage(&mut self, r: IRect) {
        let r = r.and(&self.cv.full()); if r.empty() { return; }
        for d in &mut self.damage { let u = d.or(&r); if u.area() <= (d.area() + r.area()) * 5 / 4 { *d = u; return; } }
        self.damage.push(r);
        if self.damage.len() > 10 { let u = self.damage.iter().fold(IRect::default(), |a, b| a.or(b)); self.damage = vec![u]; }
    }
    pub fn damage_r(&mut self, r: Rect) { let d = self.cv.device(r); self.damage(IRect::new(d.x0 - 1, d.y0 - 1, d.x1 + 1, d.y1 + 1)) }
    pub fn damage_all(&mut self) { self.damage = vec![self.cv.full()]; }
    pub fn damage_win(&mut self, s: Sid) { if let Some(w) = self.win(s) { if w.mapped { let r = w.r; let e = if w.deco == Deco::Client { 80.0 } else { SHADOW }; self.damage_r(r.inset(-e)); } } }
    fn damage_title(&mut self, s: Sid) { if let Some(w) = self.win(s) { let r = rect(w.r.x, w.r.y, w.r.w, TITLE); self.damage_r(r); } self.damage_bar(); }
    pub fn damage_surface(&mut self, s: Sid) {
        if let (Some((x, y)), Some(sf)) = (self.origin(s), self.surfs.get(&s)) { let r = rect(x, y, sf.lw() as f32, sf.lh() as f32); self.damage_r(r); for k in self.surfs[&s].kids.clone() { self.damage_surface(k); } }
    }
    pub fn damage_cursor(&mut self) {
        let old = self.last_cursor; self.damage(old);
        let e = match self.cursor { Cursor::Surface(s, hx, hy) => self.surfs.get(&s).map(|f| rect(self.mx - hx as f32, self.my - hy as f32, f.lw() as f32, f.lh() as f32)), _ => None };
        let d = self.cv.device(e.unwrap_or(rect(self.mx - 14.0, self.my - 14.0, 34.0, 38.0)));
        self.last_cursor = IRect::new(d.x0 - 1, d.y0 - 1, d.x1 + 1, d.y1 + 1); self.damage(self.last_cursor);
    }
    pub fn set_cursor(&mut self, sh: u32) { if !matches!(self.cursor, Cursor::Shape(s) if s == sh) { self.cursor = Cursor::Shape(sh); self.damage_cursor(); } }

    /// Logical screen position of a surface's top-left pixel; None if it is not on screen.
    pub fn origin(&self, s: Sid) -> Option<(f32, f32)> {
        let sf = self.surfs.get(&s)?;
        if let Some(p) = sf.parent { let o = self.origin(p)?; return Some((o.0 + sf.pos.0 as f32, o.1 + sf.pos.1 as f32)); }
        if let Some((_, _, p)) = sf.popup { let o = self.origin(p)?; let (g, me) = (self.surfs.get(&p)?.bounds(), sf.bounds()); return Some((o.0 + (g.0 + sf.pos.0 - me.0) as f32, o.1 + (g.1 + sf.pos.1 - me.1) as f32)); }
        let w = self.win(s).filter(|w| self.visible(w))?; let g = sf.bounds();
        Some((w.r.x - g.0 as f32, w.r.y + w.bar() - g.1 as f32))
    }

    // ---- windows ----
    pub fn configure(&mut self, s: Sid) {
        let act = self.kb_focus == Some(s);
        let Some(w) = self.win(s) else { return }; let Some(sf) = self.surfs.get(&s) else { return };
        let (c, xs, tl, bar) = (sf.client, w.xs, w.tl, w.bar());
        let (cw, ch) = if w.r.w > 0.0 { (w.r.w as i32, (w.r.h - bar) as i32) } else { (0, 0) };
        let resizing = matches!(self.grab, Some((g, Grab::Resize(_), ..)) if g == s);
        let mut st: Vec<u32> = vec![];
        match w.state { State::Max => st.push(1), State::Full => st.push(2), _ => {} }
        if resizing { st.push(3) } if act { st.push(4) }
        let key = (cw, ch, st.iter().fold(0, |a, b| a | 1 << b));
        if key == w.sent && w.configured { return; }
        let w = self.win_mut(s).unwrap(); w.sent = key; w.configured = true;
        let bytes: Vec<u8> = st.iter().flat_map(|v| v.to_ne_bytes()).collect();
        self.send(c, tl, 0, a().i(cw).i(ch).arr(&bytes)); let n = self.bump(); self.send(c, xs, 0, a().u(n));
    }
    fn window_commit(&mut self, s: Sid, resized: bool) {
        let mapped = self.surfs[&s].mapped; let g = self.surfs[&s].bounds();
        let w = self.win(s).unwrap();
        if !mapped { if !w.configured { self.configure(s); } return; }
        if !w.mapped { return self.map_window(s, g.2 as f32, g.3 as f32); }
        let (nw, nh) = (g.2 as f32, g.3 as f32 + w.bar());
        if !resized && (w.r.w, w.r.h) == (nw, nh) { return; }
        // the client decides its final size; when dragging a left or top edge keep the opposite edge still
        if w.state == State::Normal && !self.tiled(w) && (nw, nh) != (w.r.w, w.r.h) {
            self.damage_win(s);
            let edge = match self.grab { Some((g, Grab::Resize(e), ..)) if g == s => e, _ => 0 };
            let w = self.win_mut(s).unwrap();
            if edge & 4 != 0 { w.r.x += w.r.w - nw; } if edge & 1 != 0 { w.r.y += w.r.h - nh; }
            (w.r.w, w.r.h) = (nw, nh);
        }
        self.damage_win(s);
    }
    fn map_window(&mut self, s: Sid, w: f32, h: f32) {
        let wa = self.work_area(); let ws = self.ws; let anim = self.anim();
        let n = self.wins.iter().filter(|w| self.visible(w)).count() as f32;
        let par = self.win(s).unwrap().parent.and_then(|p| self.win(p)).map(|p| p.r);
        let win = self.win_mut(s).unwrap();
        // on a small screen, a new window gets the room there is instead of hiding behind the dock
        let want = (w, h + win.bar()); let (w, h) = (w.min((wa.w - 16.0).max(win.min.0)), want.1.min((wa.h - 12.0).max(win.min.1 + win.bar()))); let squeeze = (w, h) != want;
        let (cx, cy) = par.map_or((wa.cx() + (n % 6.0) * 28.0 - 28.0, wa.cy() + (n % 6.0) * 24.0 - 24.0), |p| (p.cx(), p.cy()));
        win.r = rect((cx - w / 2.0).max(wa.x + 4.0).round(), (cy - h / 2.0).min(wa.bottom() - h - 6.0).max(wa.y + 4.0).round(), w.round(), h.round());
        win.mapped = true; win.ws = ws; win.born = anim.then(Instant::now); win.hidden = false;
        if win.state != State::Normal { win.restore = win.r; }
        let st = win.state;
        if st == State::Normal && par.is_none() && self.cfg.get("window.open") == "max" && !self.cfg.on("tiling") && self.win(s).is_some_and(|w| w.app != "calculator" && w.app != "welcome") { self.set_state(s, State::Max); } else if st != State::Normal { self.fit(s); } else if squeeze { self.configure(s); }
        self.focus(Some(s)); self.tile(); self.damage_win(s); self.damage_dock();
    }
    pub fn unmap_window(&mut self, s: Sid) {
        if !self.win(s).is_some_and(|w| w.mapped) { return; }
        self.damage_win(s);
        if self.visible(self.win(s).unwrap()) { self.ghost(s, None); }
        if self.grab.is_some_and(|g| g.0 == s) { self.grab = None; self.snap_hint = None; }
        self.sh.forget(s);
        if let Some(w) = self.win_mut(s) { w.mapped = false; w.configured = false; }
        if self.kb_focus == Some(s) { self.focus_top(); }
        self.tile(); self.damage_dock(); self.damage_all();
    }
    fn ghost(&mut self, s: Sid, to: Option<Rect>) {
        if !self.anim() { return; }
        let (Some(w), Some(sf)) = (self.win(s), self.surfs.get(&s)) else { return };
        if w.deco == Deco::Client || sf.px.len() > 6_000_000 { return; }
        let from = rect(w.r.x, w.r.y + w.bar(), w.r.w, w.r.h - w.bar());
        let to = to.unwrap_or(from.inset(from.w * 0.02));
        self.ghosts.push(Ghost { px: sf.px.clone(), w: sf.w, h: sf.h, from, to, t: Instant::now() });
    }
    pub fn focus_top(&mut self) { let t = self.wins.iter().rev().find(|w| self.visible(w)).map(|w| w.sid); self.focus(t); }
    pub fn focus(&mut self, s: Option<Sid>) { self.focus_to(s, true) }
    fn focus_to(&mut self, s: Option<Sid>, raise: bool) {
        if let Some(s) = s.filter(|_| raise) {
            // raise the window, keeping its dialogs above it
            if let Some(i) = self.wins.iter().position(|w| w.sid == s) { let w = self.wins.remove(i); self.wins.push(w); }
            let kids: Vec<Sid> = self.wins.iter().filter(|w| w.parent == Some(s)).map(|w| w.sid).collect();
            for k in kids { if let Some(i) = self.wins.iter().position(|w| w.sid == k) { let w = self.wins.remove(i); self.wins.push(w); } }
            self.damage_win(s);
        }
        if s == self.kb_focus { return; }
        let old = self.kb_focus;
        if let Some(o) = old { if let Some(sf) = self.surfs.get(&o) { let (c, id) = (sf.client, sf.id); let n = self.bump(); for k in self.objs_of(c, |o| matches!(o, Obj::Keyboard)) { self.send(c, k, 2, a().u(n).u(id)); } } }
        self.kb_focus = s;
        if let Some(o) = old { self.configure(o); self.damage_win(o); }
        if let Some(s) = s { let c = self.surfs[&s].client; self.offer_selection(c); self.kb_enter(s, None); self.configure(s); }
        self.damage_bar(); self.damage_dock();
    }
    pub fn kb_enter(&mut self, s: Sid, only: Option<u32>) {
        let (c, id) = (self.surfs[&s].client, self.surfs[&s].id); let n = self.bump();
        for k in self.objs_of(c, |o| matches!(o, Obj::Keyboard)) { if only.is_none_or(|o| o == k) { self.send(c, k, 1, a().u(n).u(id).arr(&[])); } }
        self.send_mods();
    }
    fn send_mods(&mut self) {
        let Some(c) = self.kb_focus.and_then(|s| self.surfs.get(&s)).map(|s| s.client) else { return };
        let (n, m, l) = (self.bump(), self.mods, if self.caps { keys::LOCK } else { 0 });
        for k in self.objs_of(c, |o| matches!(o, Obj::Keyboard)) { self.send(c, k, 4, a().u(n).u(m).u(0).u(l).u(0)); }
    }
    pub fn tiled(&self, w: &Window) -> bool { self.cfg.on("tiling") && w.parent.is_none() && w.state == State::Normal }
    /// Arrange the windows of this workspace in the chosen way.
    pub fn tile(&mut self) {
        if !self.cfg.on("tiling") { return; }
        let g = self.cfg.num("tiling.gap").clamp(0.0, 60.0); let wa = self.work_area().inset(g); let main = self.cfg.num("tiling.main").clamp(20.0, 80.0) / 100.0;
        let mut v: Vec<(Sid, Sid)> = self.wins.iter().filter(|w| self.visible(w) && self.tiled(w)).map(|w| (w.order, w.sid)).collect(); v.sort();
        for (_, s) in &v { let w = self.win_mut(*s).unwrap(); if w.before.is_none() { w.before = Some(w.r); } }
        for ((_, s), r) in v.iter().zip(arrange(self.cfg.get("tiling.layout"), v.len(), wa, g, main)) { self.set_rect(*s, rect(r.x.round(), r.y.round(), r.w.round(), r.h.round())); }
    }
    /// Move or resize a window that is not held in place by tiling: `f` gets its frame and the space there is.
    pub fn place(&mut self, s: Sid, f: impl Fn(Rect, Rect) -> Rect) {
        let Some(w) = self.win(s) else { return }; if self.tiled(w) || !w.mapped || w.state == State::Full { return; } let r = f(if w.state == State::Max { w.restore } else { w.r }, self.work_area());
        self.win_mut(s).unwrap().state = State::Normal; self.set_rect(s, rect(r.x.round(), r.y.round(), r.w.round(), r.h.round())); self.damage_all();
    }
    fn set_rect(&mut self, s: Sid, r: Rect) { self.damage_win(s); if let Some(w) = self.win_mut(s) { w.r = r; } self.damage_win(s); self.configure(s); }
    fn fit(&mut self, s: Sid) {
        let wa = self.work_area(); let g = 6.0;
        let r = match self.win(s).map(|w| w.state) {
            Some(State::Max) => wa, Some(State::Full) => rect(0.0, 0.0, self.lw, self.lh),
            Some(State::Snap(f)) => { let a = wa.inset(g / 2.0); rect(a.x + a.w * f[0], a.y + a.h * f[1], a.w * f[2], a.h * f[3]).inset(g / 2.0) }
            _ => return,
        };
        self.set_rect(s, rect(r.x.round(), r.y.round(), r.w.round(), r.h.round()));
    }
    pub fn set_state(&mut self, s: Sid, st: State) {
        let Some(w) = self.win_mut(s) else { return };
        if w.state == st { return; }
        if w.state == State::Normal { w.restore = w.r; }
        w.state = st;
        if !w.mapped { return; }
        if st == State::Normal { let r = w.restore; self.set_rect(s, r); self.tile(); } else { self.fit(s); }
        self.damage_all();
    }
    pub fn minimize(&mut self, s: Sid) {
        if !self.win(s).is_some_and(|w| w.mapped && !w.hidden) { return; }
        let to = self.dock_target(s); self.ghost(s, Some(to));
        self.win_mut(s).unwrap().hidden = true;
        if self.kb_focus == Some(s) { self.focus_top(); }
        self.tile(); self.damage_all();
    }
    pub fn activate(&mut self, s: Sid) {
        let Some(w) = self.win_mut(s) else { return }; let ws = w.ws; let was = std::mem::take(&mut w.hidden);
        if was { let t = self.anim().then(Instant::now); self.win_mut(s).unwrap().born = t; }
        if ws != self.ws { self.switch_ws(ws); }
        self.focus(Some(s)); self.tile(); self.damage_all();
    }
    pub fn switch_ws(&mut self, n: usize) { if n != self.ws { self.sh.last_ws = self.ws; self.ws = n; self.ptr_focus = None; self.focus_top(); self.tile(); self.damage_all(); } }
    pub fn close(&mut self, s: Sid) { if let (Some(w), Some(sf)) = (self.win(s), self.surfs.get(&s)) { let (c, t) = (sf.client, w.tl); self.send(c, t, 1, a()); } }
    pub fn start_grab(&mut self, s: Sid, g: Grab) {
        let Some(w) = self.win(s) else { return }; let r = w.r; let st = w.state;
        if st == State::Full || (self.tiled(w) && !matches!(g, Grab::Move)) || (matches!(g, Grab::Resize(_)) && st == State::Max) { return; }
        self.ptr_leave();
        // anchor at the press, not at wherever a fast pointer has got to by the time the app asks
        self.grab = Some((s, g, self.last_click.1, self.last_click.2, r)); self.focus(Some(s)); self.grab_motion();
    }
    fn grab_motion(&mut self) {
        let Some((s, g, gx, gy, r0)) = self.grab else { return };
        let (dx, dy) = (self.mx - gx, self.my - gy);
        let Some(w) = self.win(s) else { return self.grab = None };
        match g {
            Grab::Move if self.tiled(w) => {
                // over another window: the two change places
                let me = w.order; let hit = self.wins.iter().filter(|o| o.sid != s && self.visible(o) && self.tiled(o) && o.r.contains(self.mx, self.my)).map(|o| (o.sid, o.order)).next();
                if let Some((o, n)) = hit { if !r0.contains(self.mx, self.my) || n != me { self.win_mut(o).unwrap().order = me; self.win_mut(s).unwrap().order = n; self.tile(); self.damage_all(); } }
            }
            Grab::Move => {
                if w.state != State::Normal {
                    if dx.abs() + dy.abs() < 8.0 { return; }
                    // pulling a snapped window restores its size under the pointer
                    let rs = w.restore; let f = ((gx - r0.x) / r0.w).clamp(0.05, 0.95);
                    let nr = rect(self.mx - rs.w * f, r0.y, rs.w, rs.h);
                    self.win_mut(s).unwrap().state = State::Normal; self.set_rect(s, nr); self.damage_all();
                    self.grab = Some((s, g, self.mx, self.my, nr)); return;
                }
                let top = self.work_area().y;
                let r = rect((r0.x + dx).round(), (r0.y + dy).round().max(top), r0.w, r0.h);
                self.damage_win(s); self.win_mut(s).unwrap().r = r; self.damage_win(s);
                let hint = if self.cfg.on("snap") { self.snap_zone() } else { None };
                if hint != self.snap_hint { self.snap_hint = hint; self.damage_all(); }
            }
            Grab::Resize(e) => {
                let m = (w.min.0.max(160.0), w.min.1.max(90.0) + w.bar());
                let mut r = r0;
                if e & 8 != 0 { r.w = (r0.w + dx).max(m.0) } if e & 2 != 0 { r.h = (r0.h + dy).max(m.1) }
                if e & 4 != 0 { r.w = (r0.w - dx).max(m.0) } if e & 1 != 0 { r.h = (r0.h - dy).max(m.1) }
                // ask the client; the frame follows once it has drawn the new size
                let w = self.win_mut(s).unwrap(); let keep = w.r; if w.state != State::Normal { w.state = State::Normal; } w.r = rect(keep.x, keep.y, r.w.round(), r.h.round());
                self.configure(s); self.win_mut(s).unwrap().r = keep;
            }
        }
    }
    fn snap_zone(&self) -> Option<[f32; 4]> {
        let (x, y) = (self.mx, self.my); let e = 6.0; let c = 90.0;
        let top = y < self.work_area().y + 4.0;
        if x < e { Some(if y < c { [0.0, 0.0, 0.5, 0.5] } else if y > self.lh - c { [0.0, 0.5, 0.5, 0.5] } else { [0.0, 0.0, 0.5, 1.0] }) }
        else if x > self.lw - e { Some(if y < c { [0.5, 0.0, 0.5, 0.5] } else if y > self.lh - c { [0.5, 0.5, 0.5, 0.5] } else { [0.5, 0.0, 0.5, 1.0] }) }
        else if top { Some([0.0, 0.0, 1.0, 1.0]) } else { None }
    }
    fn end_grab(&mut self) {
        if let Some((s, g, ..)) = self.grab.take() {
            if let Some(h) = self.snap_hint.take() {
                let r0 = self.win(s).map(|w| w.r); self.set_state(s, if h == [0.0, 0.0, 1.0, 1.0] { State::Max } else { State::Snap(h) });
                if let (Some(w), Some(mut r)) = (self.win_mut(s), r0) { r.y += 40.0; r.x = r.x.max(20.0); w.restore = r; }
            }
            if matches!(g, Grab::Resize(_)) { self.configure(s); }
            self.pointer();
        }
    }

    // ---- input ----
    fn input(&mut self, e: Ev) {
        self.sh.last_input = Instant::now();
        match e {
            Ev::Rel(dx, dy) => {
                // gentle acceleration: slow movements stay precise, fast ones cover distance
                let v = (dx * dx + dy * dy).sqrt(); let k = self.cfg.num("mouse.speed").clamp(0.2, 4.0) * (0.8 + (v / 14.0).min(1.4)) / self.scale;
                self.move_to(self.mx + dx * k, self.my + dy * k)
            }
            Ev::Abs(x, y) => self.move_to(x * self.lw, y * self.lh),
            Ev::Button(b, d) => self.button(b, d),
            Ev::Key(k, d) => self.key(k, d),
            Ev::Scroll(x, y) => { let s = if self.cfg.on("mouse.natural-scroll") { -1.0 } else { 1.0 }; self.scroll(x * s, y * s) }
            Ev::Test(l) => self.test(&l),
        }
    }
    fn move_to(&mut self, x: f32, y: f32) {
        (self.mx, self.my) = (x.clamp(0.0, self.lw - 1.0), y.clamp(0.0, self.lh - 1.0));
        self.damage_cursor();
        if self.grab.is_some() { self.grab_motion() } else { self.pointer(); self.corner(); }
    }
    /// Topmost client surface under a point, with its origin.
    fn surface_at(&self, x: f32, y: f32) -> Option<(Sid, f32, f32)> {
        fn tree(s: &Srv, id: Sid, x: f32, y: f32) -> Option<(Sid, f32, f32)> {
            let sf = s.surfs.get(&id)?; if !sf.mapped { return None; }
            for k in sf.kids.iter().rev() { if let Some(h) = tree(s, *k, x, y) { return Some(h); } }
            let o = s.origin(id)?; sf.takes_input(x - o.0, y - o.1).then_some((id, o.0, o.1))
        }
        for p in self.popups.iter().rev() { if let Some(h) = tree(self, *p, x, y) { return Some(h); } }
        for w in self.wins.iter().rev().filter(|w| self.visible(w)) {
            if let Some(h) = tree(self, w.sid, x, y) { return Some(h); }
            if w.r.contains(x, y) { return None; }
        }
        None
    }
    /// Which resize edges (1 top, 2 bottom, 4 left, 8 right) the point is on.
    fn edges(&self, w: &Window) -> u32 {
        if w.state == State::Max || w.state == State::Full || w.deco == Deco::Client || self.tiled(w) { return 0; }
        let (r, x, y) = (w.r, self.mx, self.my); if !r.inset(-6.0).contains(x, y) { return 0; }
        let mut e = 0;
        if y < r.y + 2.0 { e |= 1 } if y > r.bottom() - 3.0 { e |= 2 } if x < r.x + 2.0 { e |= 4 } if x > r.right() - 3.0 { e |= 8 }
        if e != 0 { let c = 16.0; if y < r.y + c { e |= 1 } if y > r.bottom() - c { e |= 2 } if x < r.x + c { e |= 4 } if x > r.right() - c { e |= 8 } if e & 3 == 3 { e &= !3 } if e & 12 == 12 { e &= !12 } }
        e
    }
    /// The window whose frame (including the resize margin) is under the pointer.
    fn frame_at(&self) -> Option<&Window> { self.wins.iter().rev().filter(|w| self.visible(w)).find(|w| w.r.contains(self.mx, self.my) || self.edges(w) != 0) }
    pub fn pointer(&mut self) {
        let shell = self.buttons == 0 && self.shell_motion();
        if self.buttons > 0 && self.sh.pressed { self.shell_motion(); return; }
        let on = self.strip().is_some_and(|r| r.contains(self.mx, self.my)); if on != self.sh.strip_hot { self.sh.strip_hot = on; if let Some(r) = self.strip() { self.damage_r(r.inset(-2.0)); } }
        if shell || (on && self.buttons == 0) || (self.buttons == 0 && self.lesson_hover()) { self.ptr_leave(); self.set_cursor(1); return; }
        if self.buttons == 0 && !self.popups.iter().any(|_| true) {
            if self.cfg.get("window.focus") == "hover" { if let Some(s) = self.frame_at().map(|w| w.sid) { if self.kb_focus != Some(s) { self.focus_to(Some(s), false); } } }
            if let Some(w) = self.frame_at() {
                let e = self.edges(w); let over_btn = self.win_button(w).is_some();
                let hot = Some((w.sid, self.win_button(w)));
                let hot = if over_btn { hot.and_then(|h| h.1.map(|b| (h.0, b))) } else { None };
                if hot != self.sh.hot_btn { let ids = [hot, self.sh.hot_btn]; self.sh.hot_btn = hot; for (s, _) in ids.into_iter().flatten() { if let Some(w) = self.win(s) { let r = rect(w.r.x, w.r.y, w.r.w, 46.0); self.damage_r(r); } } }
                if e != 0 { self.ptr_leave(); return self.set_cursor(match e { 1 | 2 => 27, 4 | 8 => 26, 5 | 10 => 29, _ => 28 }); }
                if over_btn { self.ptr_leave(); return self.set_cursor(1); }
            } else if self.sh.hot_btn.take().is_some() { self.damage_all(); }
        }
        let t = self.now();
        let hit = if self.buttons > 0 { self.ptr_focus } else { self.surface_at(self.mx, self.my) };
        let Some((s, ox, oy)) = hit else { self.ptr_leave(); return self.set_cursor(1) };
        let Some(sf) = self.surfs.get(&s) else { return }; let (c, id) = (sf.client, sf.id); let (lx, ly) = (self.mx - ox, self.my - oy);
        let ps = self.objs_of(c, |o| matches!(o, Obj::Pointer));
        if self.ptr_focus.map(|f| f.0) != Some(s) {
            self.ptr_leave(); self.set_cursor(1); let n = self.bump();
            for p in &ps { self.send(c, *p, 0, a().u(n).u(id).f(lx).f(ly)); self.send(c, *p, 5, a()); }
        } else { for p in &ps { self.send(c, *p, 2, a().u(t).f(lx).f(ly)); self.send(c, *p, 5, a()); } }
        self.ptr_focus = Some((s, ox, oy));
    }
    /// After a frame: if a window opened, closed or moved beneath a still pointer, tell the app now under it.
    fn settle(&mut self) {
        let u = self.surface_at(self.mx, self.my).map(|h| h.0);
        if u != self.under { self.under = u; self.repoint(); }
    }
    /// Re-evaluate pointer focus after surfaces moved under a still pointer.
    fn repoint(&mut self) { if self.buttons == 0 && self.grab.is_none() { self.pointer(); } }
    fn ptr_leave(&mut self) {
        if let Some((s, ..)) = self.ptr_focus.take() { if let Some(sf) = self.surfs.get(&s) { let (c, id) = (sf.client, sf.id); let n = self.bump(); for p in self.objs_of(c, |o| matches!(o, Obj::Pointer)) { self.send(c, p, 1, a().u(n).u(id)); self.send(c, p, 5, a()); } } }
    }
    fn button(&mut self, b: u32, down: bool) {
        self.sh.super_alone = false;
        if down { self.buttons += 1 } else { self.buttons = self.buttons.saturating_sub(1) }
        if self.grab.is_some() { if !down && self.buttons == 0 { self.end_grab(); } return; }
        if down && self.buttons == 1 {
            if self.strip().is_some_and(|r| r.contains(self.mx, self.my)) { self.drop_popups(); self.sh.pressed = true; return self.command("ask-agent"); }
            if b == 0x111 { self.remember(); } self.sh.right = (b == 0x111).then(Instant::now);
            let dbl = self.last_click.0.elapsed() < Duration::from_millis(400) && (self.last_click.1 - self.mx).abs() + (self.last_click.2 - self.my).abs() < 6.0;
            self.last_click = (if dbl { self.start } else { Instant::now() }, self.mx, self.my);
            if self.lesson_press() { self.sh.pressed = true; return; } if self.sh.lesson.is_some() { self.lesson_click(b, dbl); }
            if self.shell_press(b) { self.sh.pressed = true; return; }
            // clicking elsewhere dismisses client menus
            if !self.popups.is_empty() && !self.surface_at(self.mx, self.my).is_some_and(|h| self.popups.contains(&self.root_of(h.0))) {
                self.drop_popups();
                return;
            }
            let hit = self.frame_at().map(|w| (w.sid, self.edges(w), self.win_button(w), w.deco, my_in_title(w, self.my), w.state, w.r));
            if let Some((s, e, btn, deco, title, st, r)) = hit {
                self.focus(Some(s));
                if b == 0x110 && e != 0 { return self.start_grab(s, Grab::Resize(e)); }
                if let Some(k) = btn { self.sh.pressed = true; if b == 0x110 { match k { 0 => self.close(s), 1 => self.minimize(s), 2 => self.set_state(s, if st == State::Max { State::Normal } else { State::Max }), _ => self.open_app_menu(s, r) } } return; }
                if self.mods & keys::SUPER != 0 && b == 0x110 { return self.start_grab(s, Grab::Move); }
                if deco == Deco::Server && title {
                    if b == 0x111 { return self.open_window_menu(s); }
                    return if dbl { self.set_state(s, if st == State::Max { State::Normal } else { State::Max }) } else { self.start_grab(s, Grab::Move) };
                }
            } else if self.surface_at(self.mx, self.my).is_none() { self.focus(None); if b == 0x111 { self.open_desktop_menu(); self.sh.pressed = true; } return; }
            self.pointer();
        } else if !down && self.sh.pressed { if self.buttons == 0 { self.sh.pressed = false; self.shell_release(); self.pointer(); } return; }
        if let Some((s, ..)) = self.ptr_focus {
            let c = self.surfs[&s].client; let (n, t) = (self.bump(), self.now());
            for p in self.objs_of(c, |o| matches!(o, Obj::Pointer)) { self.send(c, p, 3, a().u(n).u(t).u(b).u(down as u32)); self.send(c, p, 5, a()); }
        }
        if !down && self.buttons == 0 { self.pointer(); }
    }
    fn drop_popups(&mut self) { for p in self.popups.clone().into_iter().rev() { if let Some(sf) = self.surfs.get(&p) { if let Some((_, id, _)) = sf.popup { let c = sf.client; self.send(c, id, 1, a()); } } } }
    fn scroll(&mut self, x: f32, y: f32) {
        if self.shell_scroll(y) { return; }
        if let Some((s, ..)) = self.ptr_focus {
            let c = self.surfs[&s].client; let t = self.now();
            for p in self.objs_of(c, |o| matches!(o, Obj::Pointer)) { if y != 0.0 { self.send(c, p, 4, a().u(t).u(0).f(y)); } if x != 0.0 { self.send(c, p, 4, a().u(t).u(1).f(x)); } self.send(c, p, 5, a()); }
        }
    }
    pub fn key(&mut self, k: u32, down: bool) {
        let m = keys::modifier(k);
        if down { self.mods |= m } else { self.mods &= !m }
        if k == keys::CAPS && down { self.caps = !self.caps; }
        if m != 0 || k == keys::CAPS { self.send_mods(); }
        if m == keys::SUPER { if down { self.sh.super_alone = true } else if std::mem::take(&mut self.sh.super_alone) && self.cfg.on("keys.super") && !self.recording() { self.toggle_launcher(); } } else if down { self.sh.super_alone = false; }
        if !down && m == keys::ALT { self.finish_switch(); }
        if down && m == 0 { if self.sh.hold == 0 { self.sh.hold = k; } let mine = self.shell_key(k); if !self.sh.listening() { self.sh.hold = 0; } if mine { self.eaten.insert(k); return; } }
        if !down && k == self.sh.hold && self.sh.listening() { self.sh.hush(false); self.damage_all(); }
        if !down && self.eaten.remove(&k) { return; }
        if self.locked() { return; } if down && m == 0 && self.sh.lesson.is_some() { self.lesson_key(k); }
        if let Some(s) = self.kb_focus {
            let c = self.surfs[&s].client; let (n, t) = (self.bump(), self.now());
            for o in self.objs_of(c, |o| matches!(o, Obj::Keyboard)) { self.send(c, o, 3, a().u(n).u(t).u(k).u(down as u32)); }
        }
    }
    /// Scripted input, for an agent's own desktop and for automated tests (only reachable with the in-memory display).
    fn test(&mut self, l: &str) {
        let (c, r) = l.split_once(' ').unwrap_or((l, "")); let n: Vec<f32> = r.split(' ').filter_map(|v| v.parse().ok()).collect();
        match (c, n.as_slice()) {
            ("move", [x, y]) => self.move_to(*x, *y),
            ("down", _) => self.button(0x110, true), ("up", _) => self.button(0x110, false),
            ("click", [x, y]) | ("dbl", [x, y]) => { for _ in 0..if c == "dbl" { 2 } else { 1 } { self.move_to(*x, *y); self.button(0x110, true); self.button(0x110, false); } }
            ("rclick", [x, y]) => { self.move_to(*x, *y); self.button(0x111, true); self.button(0x111, false); }
            ("scroll", [y]) => self.scroll(0.0, *y),
            ("key", _) => {
                let p: Vec<&str> = r.split('+').collect(); let codes: Vec<u32> = p.iter().filter_map(|p| match *p { "ctrl" => Some(keys::LCTRL), "alt" => Some(keys::LALT), "shift" => Some(keys::LSHIFT), "super" => Some(keys::LSUPER), "escape" => Some(keys::ESC), n => (1..128).find(|k| keys::name(*k) == n) }).collect();
                for k in &codes { self.key(*k, true); } for k in codes.iter().rev() { self.key(*k, false); }
            }
            ("type", _) => for ch in r.chars() {
                if let Some((k, s)) = (1..100).flat_map(|k| [(k, 0), (k, keys::SHIFT)]).find(|(k, s)| *k != 55 && !(59..=98).contains(k) && keys::ch(*k, *s) == Some(ch)) { if s != 0 { self.key(keys::LSHIFT, true); } self.key(k, true); self.key(k, false); if s != 0 { self.key(keys::LSHIFT, false); } }
            },
            ("shot", _) => { let t = Instant::now(); while self.animating() && t.elapsed() < Duration::from_secs(1) { self.frame(); } self.frame(); let _ = std::fs::write(r, image::encode_png(self.cv.w, self.cv.h, &self.cv.px)); reply(); }
            ("settle", [ms]) => self.calm = Some((Instant::now() + Duration::from_millis(*ms as u64), Instant::now())),
            ("tree", _) => { let t = self.describe(); let _ = std::fs::write(r, t); reply(); }
            ("start", _) => { let (app, arg) = r.split_once('\t').unwrap_or((r, "")); self.start_app(app, arg); }
            ("dump", _) => { let s: String = self.wins.iter().map(|w| format!("{}|{}|{:?}|{:?}|ws{}|mapped={}|hidden={}|focus={}\n", w.app, w.title, w.r, w.state, w.ws, w.mapped, w.hidden, self.kb_focus == Some(w.sid))).collect(); let _ = std::fs::write(r, s); }
            _ => self.command(l),
        }
    }

    // ---- drawing ----
    fn animating(&self) -> bool { !self.ghosts.is_empty() || self.wins.iter().any(|w| w.born.is_some()) || self.sh.animating() }
    fn frame(&mut self) {
        let done: Vec<(Sid, bool)> = self.wins.iter().filter_map(|w| w.born.map(|b| (w.sid, b.elapsed() > Duration::from_millis(170)))).collect();
        for (s, d) in done { if d { self.win_mut(s).unwrap().born = None; } self.damage_win(s); }
        for i in 0..self.ghosts.len() { let r = self.ghosts[i].from; let t = self.ghosts[i].to; let u = rect(r.x.min(t.x), r.y.min(t.y), r.right().max(t.right()) - r.x.min(t.x), r.bottom().max(t.bottom()) - r.y.min(t.y)); self.damage_r(u); }
        self.ghosts.retain(|g| g.t.elapsed() < Duration::from_millis(200));
        self.shell_frame();
        let dmg = std::mem::take(&mut self.damage);
        if !dmg.is_empty() { if let Some(c) = &mut self.calm { c.1 = Instant::now(); }
            let mut cv = std::mem::replace(&mut self.cv, Canvas::new(0, 0, self.scale));
            for d in &dmg { cv.clip = *d; self.compose(&mut cv); }
            cv.clip = cv.full(); self.cv = cv;
            self.be.present(&self.cv, &dmg);
        }
        self.want_frame = false; let t = self.now();
        let cbs: Vec<(u32, u32)> = self.surfs.values_mut().flat_map(|s| { let c = s.client; s.frames.drain(..).map(move |f| (c, f)).collect::<Vec<_>>() }).collect();
        for (c, f) in cbs { self.send(c, f, 0, a().u(t)); if let Some(cl) = self.clients.get_mut(&c) { cl.objs.remove(&f); cl.conn.send(1, 1, a().u(f)); } }
    }
    fn compose(&self, cv: &mut Canvas) {
        let clip = cv.clip;
        if self.locked() { self.draw_lock(cv); self.draw_cursor(cv); return; }
        // start from the topmost window that hides everything below it here
        let vis: Vec<&Window> = self.wins.iter().filter(|w| self.visible(w)).collect();
        let base = vis.iter().rposition(|w| {
            let sf = &self.surfs[&w.sid]; let i = self.cv_rect(w.r.inset(w.radius(&self.cfg)));
            w.born.is_none() && sf.opaque && w.deco != Deco::Client && i.and(&clip) == clip
        });
        if base.is_none() { let (w, h) = (cv.w, cv.h); cv.blit(&self.wall, w, h, 0, 0, 0.0, 1.0, true); self.draw_widgets(cv); }
        let full = vis.last().is_some_and(|w| w.state == State::Full);
        for w in vis.iter().skip(base.unwrap_or(0)) { self.draw_window(cv, w); }
        for g in &self.ghosts {
            let t = ease(g.t.elapsed().as_secs_f32() / 0.2); let l = |a: f32, b: f32| a + (b - a) * t;
            cv.image(&g.px, g.w, g.h, rect(l(g.from.x, g.to.x), l(g.from.y, g.to.y), l(g.from.w, g.to.w), l(g.from.h, g.to.h)), 12.0, 1.0 - t);
        }
        if let Some(f) = self.snap_hint { let wa = self.work_area(); let r = rect(wa.x + wa.w * f[0], wa.y + wa.h * f[1], wa.w * f[2], wa.h * f[3]).inset(8.0); cv.rrect(r, 14.0, alpha(self.th.accent, 0.28)); cv.stroke_rrect(r, 14.0, 2.0, alpha(self.th.accent, 0.9)); }
        self.draw_shell(cv, full);
        for p in &self.popups { if let Some(o) = self.origin(*p) { self.draw_tree(cv, *p, o.0, o.1, 0.0); } }
        self.draw_strip(cv); self.draw_lesson(cv);
        self.draw_cursor(cv);
    }
    fn cv_rect(&self, r: Rect) -> IRect { let s = self.scale; IRect::new((r.x * s).ceil() as i32, (r.y * s).ceil() as i32, ((r.x + r.w) * s).floor() as i32, ((r.y + r.h) * s).floor() as i32) }
    fn draw_tree(&self, cv: &mut Canvas, s: Sid, ox: f32, oy: f32, radius: f32) {
        let Some(sf) = self.surfs.get(&s) else { return }; if !sf.mapped { return; }
        if sf.scale as f32 == self.scale { cv.blit(&sf.px, sf.w, sf.h, (ox * self.scale).round() as i32, (oy * self.scale).round() as i32, radius, 1.0, sf.opaque); }
        else { cv.image(&sf.px, sf.w, sf.h, rect(ox, oy, sf.lw() as f32, sf.lh() as f32), radius, 1.0); }
        for k in &sf.kids { if let Some(kf) = self.surfs.get(k) { self.draw_tree(cv, *k, ox + kf.pos.0 as f32, oy + kf.pos.1 as f32, 0.0); } }
    }
    fn draw_window(&self, cv: &mut Canvas, w: &Window) {
        let out = cv.device(w.r.inset(if w.deco == Deco::Client { -80.0 } else { -SHADOW })); if out.and(&cv.clip).empty() { return; }
        let act = self.kb_focus == Some(w.sid); let rad = w.radius(&self.cfg); let sf = &self.surfs[&w.sid];
        if let Some(b) = w.born {
            let t = ease(b.elapsed().as_secs_f32() / 0.17); let k = 0.95 + 0.05 * t;
            let r = rect(w.r.cx() - w.r.w * k / 2.0, w.r.cy() - w.r.h * k / 2.0, w.r.w * k, w.r.h * k);
            if w.deco == Deco::Server { cv.rrect(r, rad, alpha(self.th.side, t)); }
            let b = w.bar() * k; cv.image(&sf.px, sf.w, sf.h, rect(r.x, r.y + b, r.w, r.h - b), rad, t); return;
        }
        let Some((ox, oy)) = self.origin(w.sid) else { return };
        if w.deco == Deco::Client { return self.draw_tree(cv, w.sid, ox, oy, 0.0); }
        if !matches!(w.state, State::Max | State::Full) && self.cfg.on("window.shadow") {
            cv.shadow(w.r, rad, if act { 34.0 } else { 20.0 }, if act { 10.0 } else { 5.0 }, if act { 0x80000000 } else { 0x55000000 });
        }
        if w.deco == Deco::Server && w.state != State::Full {
            let old = cv.push_clip(rect(w.r.x, w.r.y, w.r.w, TITLE)); cv.rrect(rect(w.r.x, w.r.y, w.r.w, TITLE + rad + 2.0), rad, self.th.side);
            let (l, r) = self.insets(); let pad = l.max(r) + 8.0;
            cv.text_in(rect(w.r.x + pad, w.r.y, w.r.w - pad * 2.0, TITLE), Align::Center, 13.0, Weight::Medium, if act { self.th.text } else { self.th.faint }, &w.title); cv.clip = old;
            let split = w.r.bottom() - rad;
            let old = cv.push_clip(rect(w.r.x, w.r.y + TITLE, w.r.w, split - w.r.y - TITLE)); self.draw_tree(cv, w.sid, ox, oy, 0.0); cv.clip = old;
            let old = cv.push_clip(rect(w.r.x, split, w.r.w, rad)); self.draw_tree(cv, w.sid, ox, oy, rad); cv.clip = old;
        } else {
            // while a resize is in flight the surface can be smaller than the frame
            if (sf.lw() as f32) < w.r.w || (sf.lh() as f32) < w.r.h { cv.rrect(w.r, rad, self.th.bg); }
            let old = cv.push_clip(w.r); self.draw_tree(cv, w.sid, ox, oy, rad); cv.clip = old;
        }
        if w.state != State::Full {
            if w.state != State::Max { cv.stroke_rrect(w.r, rad, 1.0, if self.th.dark { 0x22ffffff } else { 0x26000000 }); }
            self.draw_buttons(cv, w, act);
        }
    }
    fn draw_cursor(&self, cv: &mut Canvas) {
        let (x, y) = (self.mx, self.my);
        let sh = match self.cursor { Cursor::Hidden => return, Cursor::Surface(s, hx, hy) => return self.draw_tree(cv, s, x - hx as f32, y - hy as f32, 0.0), Cursor::Shape(s) => s };
        let (w, k) = (rgb(0xffffff), rgb(0x101216));
        let mut two = |d: &str, s: f32| { let p = Path::parse(d).transform(s, x, y); cv.stroke(&p, 3.6, w); cv.stroke(&p, 1.6, k); };
        match sh {
            4 => { let p = Path::parse("M0 0V11.5L2.9 8.9L5 13.6L7.2 12.6L5.1 8H9Z").transform(1.25, x, y); cv.stroke(&p, 2.6, k); cv.fill_path(&p, w); } // pointer: inverted arrow marks links
            9 => two("M-3 -8Q0 -8 0 -6Q0 -8 3 -8M0 -6V6M-3 8Q0 8 0 6Q0 8 3 8", 1.0),
            26 | 18 | 25 | 30 => two("M-8 0H8M-5 -3L-8 0L-5 3M5 -3L8 0L5 3", 1.0),
            27 | 19 | 22 | 31 => two("M0 -8V8M-3 -5L0 -8L3 -5M-3 5L0 8L3 5", 1.0),
            28 | 20 | 24 => two("M6 -6L-6 6M1.5 -6H6V-1.5M-1.5 6H-6V1.5", 1.0),
            29 | 21 | 23 => two("M-6 -6L6 6M-1.5 -6H-6V-1.5M1.5 6H6V1.5", 1.0),
            13 | 16 | 17 => two("M-8 0H8M0 -8V8M-6 -2L-8 0L-6 2M6 -2L8 0L6 2M-2 -6L0 -8L2 -6M-2 6L0 8L2 6", 1.0),
            _ => { let p = Path::parse("M0 0V11.5L2.9 8.9L5 13.6L7.2 12.6L5.1 8H9Z").transform(1.25, x, y); cv.stroke(&p, 2.8, w); cv.fill_path(&p, k); }
        }
    }
}
/// Where each of `n` windows goes in the area `a`, with a gap of `g` between them.
fn arrange(how: &str, n: usize, a: Rect, g: f32, main: f32) -> Vec<Rect> {
    let split = |a: Rect, n: usize, across: bool| -> Vec<Rect> { let k = n as f32; (0..n).map(|i| if across { let w = (a.w - g * (k - 1.0)) / k; rect(a.x + i as f32 * (w + g), a.y, w, a.h) } else { let h = (a.h - g * (k - 1.0)) / k; rect(a.x, a.y + i as f32 * (h + g), a.w, h) }).collect() };
    if n < 2 { return vec![a; n]; }
    match how {
        "columns" => split(a, n, true), "rows" => split(a, n, false),
        "grid" => { let c = (n as f32).sqrt().ceil() as usize; let rows = n.div_ceil(c); split(a, rows, false).into_iter().enumerate().flat_map(|(i, r)| split(r, c.min(n - i * c), true)).collect() }
        "spiral" => { let (mut v, mut a, mut across) = (vec![], a, a.w >= a.h); for i in 0..n { if i == n - 1 { v.push(a); break; } let f = if i == 0 { main } else { 0.5 }; if across { let w = (a.w - g) * f; v.push(rect(a.x, a.y, w, a.h)); a = rect(a.x + w + g, a.y, a.w - w - g, a.h); } else { let h = (a.h - g) * f; v.push(rect(a.x, a.y, a.w, h)); a = rect(a.x, a.y + h + g, a.w, a.h - h - g); } across = !across; } v }
        _ => { let w = (a.w - g) * main; let mut v = vec![rect(a.x, a.y, w, a.h)]; v.extend(split(rect(a.x + w + g, a.y, a.w - w - g, a.h), n - 1, false)); v }
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn windows_never_overlap_or_leave_the_area() {
        let a = super::rect(10.0, 40.0, 1200.0, 700.0);
        for how in ["main", "columns", "rows", "grid", "spiral"] { for n in 0..9 {
            let v = super::arrange(how, n, a, 10.0, 0.55); assert_eq!(v.len(), n);
            for (i, r) in v.iter().enumerate() { assert!(r.w > 20.0 && r.h > 20.0 && r.x >= a.x - 0.1 && r.y >= a.y - 0.1 && r.right() <= a.right() + 0.1 && r.bottom() <= a.bottom() + 0.1, "{how} {n} {r:?}"); for o in &v[i + 1..] { assert!(r.right() <= o.x + 0.1 || o.right() <= r.x + 0.1 || r.bottom() <= o.y + 0.1 || o.bottom() <= r.y + 0.1, "{how} {n}"); } }
        } }
    }
}
fn my_in_title(w: &Window, y: f32) -> bool { y < w.r.y + TITLE }
pub fn ease(t: f32) -> f32 { let t = t.clamp(0.0, 1.0); 1.0 - (1.0 - t).powi(3) }
/// The id of the menu item with this shortcut, looked up in an app's menu text.
pub fn menu_id(menus: &str, chord: &str) -> Option<String> { shell::parse_menus(menus).into_iter().flat_map(|m| m.items).find(|i| i.key == chord && !i.cmd.is_empty()).map(|i| i.cmd) }
