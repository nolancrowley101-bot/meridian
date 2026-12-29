//! App runtime: connects to the window server, runs the event loop and presents frames.
pub mod rich;
pub mod ui;
use crate::config::{Config, Theme};
use crate::gfx::Canvas;
use crate::keys;
use crate::wire::{a, memfd, runtime_dir, Conn, Msg};
use std::os::fd::{IntoRawFd, RawFd};
use std::time::{Duration, Instant};
pub use ui::{Act, Kind, Ui};

pub trait App {
    fn title(&self) -> String;
    fn frame(&mut self, ui: &mut Ui);
    /// The file or folder that is open, as a full path.
    fn doc(&self) -> String { String::new() }
    /// Menu bar contents; see `server::shell::parse_menus` for the format.
    fn menus(&self) -> String { String::new() }
    fn menu(&mut self, _id: &str, _ui: &mut Ui) {}
    /// Return false to keep the window open (for example to offer to save).
    fn closing(&mut self) -> bool { true }
    fn fd(&self) -> Option<RawFd> { None }
    fn readable(&mut self) {}
    /// Terminals want every key; other apps let menu shortcuts go first.
    fn raw_keys(&self) -> bool { false }
}

struct Shm { fd: RawFd, map: *mut u32, len: usize, pool: u32, buf: u32, w: i32, h: i32, busy: bool }
struct Cl {
    c: Conn, next: u32, comp: u32, shm: u32, seat: u32, wm: u32, shell: u32, ddm: u32, curs: u32,
    surf: u32, xs: u32, tl: u32, ptr: u32, kb: u32, dd: u32, cdev: u32, reg: u32, sync: u32, synced: bool,
    buf: Option<Shm>, prev: Vec<u32>, cb: Option<(u32, Instant)>, size: (i32, i32), conf: Option<(i32, i32, bool)>, ready: bool, enter: u32, serial: u32, shape: u32,
    offer: u32, offers: Vec<(u32, bool)>, src: u32, clip: String, cfg: String, quit: bool, menu: Vec<String>, evs: Vec<E>, max: bool, active: bool, reply: Option<String>, describe: Option<bool>,
}
enum E { Move(f32, f32), Leave, Button(u32, bool), Scroll(f32), Key(u32, bool), Mods(u32) }

impl Cl {
    /// Wait until the server has dealt with everything sent so far.
    fn sync(&mut self) -> bool { self.synced = false; self.sync = self.id(); let s = self.sync; self.c.send(1, 0, a().u(s)); while !self.synced { if !self.pump(3000) { return false; } } true }
    fn id(&mut self) -> u32 { self.next += 1; self.next }
    fn msg(&mut self, mut m: Msg) {
        let o = m.obj;
        if o == 1 { if m.op == 0 { let (_, _, s) = (m.u(), m.u(), m.s()); eprintln!("display error: {s}"); self.quit = true; } }
        else if o == self.reg && m.op == 0 {
            let (n, i, v) = (m.u(), m.s(), m.u());
            let slot = match i.as_str() { "wl_compositor" => 0, "wl_shm" => 1, "wl_seat" => 2, "xdg_wm_base" => 3, "meridian_shell_v1" => 4, "wl_data_device_manager" => 5, "wp_cursor_shape_manager_v1" => 6, _ => return };
            let id = self.id(); self.c.send(self.reg, 0, a().u(n).s(&i).u(v).u(id));
            *[&mut self.comp, &mut self.shm, &mut self.seat, &mut self.wm, &mut self.shell, &mut self.ddm, &mut self.curs][slot] = id;
        }
        else if o == self.sync { self.synced = true; }
        else if o == self.wm { let s = m.u(); self.c.send(self.wm, 3, a().u(s)); }
        else if o == self.shell && o != 0 { if m.op == 0 { self.cfg = m.s(); } else if m.op == 1 { m.u(); let s = m.s(); self.menu.push(s); } else if m.op == 3 { self.describe = Some(m.u() == 1); } else { self.reply = Some(m.s()); } }
        else if o == self.tl { if m.op == 0 { let (w, h, st) = (m.i(), m.i(), m.arr()); let st: Vec<u8> = st.chunks(4).map(|c| c[0]).collect(); self.conf = Some((w, h, st.contains(&1))); self.active = st.contains(&4); } else if m.op == 1 { self.quit = true; } }
        else if o == self.xs { let s = m.u(); self.c.send(self.xs, 4, a().u(s)); self.ready = true; }
        else if Some(o) == self.cb.map(|c| c.0) { self.cb = None; }
        else if self.buf.as_ref().is_some_and(|b| b.buf == o) { self.buf.as_mut().unwrap().busy = false; }
        else if o == self.ptr { match m.op {
            0 => { self.enter = m.u(); m.u(); let (x, y) = (m.f(), m.f()); self.shape = 0; self.evs.push(E::Move(x, y)) }
            1 => self.evs.push(E::Leave), 2 => { m.u(); let (x, y) = (m.f(), m.f()); self.evs.push(E::Move(x, y)) }
            3 => { self.serial = m.u(); m.u(); let (b, d) = (m.u(), m.u()); self.evs.push(E::Button(b, d == 1)) }
            4 => { m.u(); let (ax, v) = (m.u(), m.f()); if ax == 0 { self.evs.push(E::Scroll(v)) } } _ => {} } }
        else if o == self.kb { match m.op {
            0 => { let fd = self.c.take_fd(); if fd >= 0 { unsafe { libc::close(fd); } } }
            2 => self.evs.push(E::Mods(0)),
            3 => { self.serial = m.u(); m.u(); let (k, d) = (m.u(), m.u()); self.evs.push(E::Key(k, d == 1)) }
            4 => { m.u(); let (d, _, l) = (m.u(), m.u(), m.u()); self.evs.push(E::Mods(d | l)) } _ => {} } }
        else if o == self.dd { match m.op { 0 => { let id = m.u(); self.offers.push((id, false)) } 5 => { let id = m.u(); let old = std::mem::replace(&mut self.offer, id); if old != 0 && old != id { self.c.send(old, 2, a()); self.offers.retain(|f| f.0 != old); } } _ => {} } }
        else if let Some(f) = self.offers.iter_mut().find(|f| f.0 == o) { if m.op == 0 && m.s().starts_with("text/plain") { f.1 = true; } }
        else if o == self.src && o != 0 { if m.op == 1 { let fd = self.c.take_fd(); if fd >= 0 { let t = self.clip.clone(); std::thread::spawn(move || { use std::os::fd::FromRawFd; let _ = std::io::Write::write_all(&mut unsafe { std::fs::File::from_raw_fd(fd) }, t.as_bytes()); }); } } else if m.op == 2 { self.src = 0; } }
    }
    fn pump(&mut self, wait: i32) -> bool {
        let _ = self.c.flush();
        let mut p = libc::pollfd { fd: self.c.fd, events: libc::POLLIN, revents: 0 };
        unsafe { libc::poll(&mut p, 1, wait); }
        let ok = p.revents == 0 || self.c.fill().is_ok();
        while let Some(m) = self.c.next() { self.msg(m); }
        ok
    }
    fn copy(&mut self, t: String) {
        self.clip = t; let id = self.id(); self.src = id; self.c.send(self.ddm, 0, a().u(id));
        for m in ["text/plain;charset=utf-8", "text/plain", "UTF8_STRING"] { self.c.send(id, 0, a().s(m)); }
        self.c.send(self.dd, 1, a().u(id).u(self.serial));
    }
    fn paste(&mut self) -> String {
        if self.src != 0 { return self.clip.clone(); }
        if !self.offers.iter().any(|f| f.0 == self.offer && f.1) { return String::new(); }
        let mut p = [0; 2]; if unsafe { libc::pipe2(p.as_mut_ptr(), libc::O_CLOEXEC) } != 0 { return String::new(); }
        self.c.push_fd(p[1]); self.c.send(self.offer, 1, a().s("text/plain;charset=utf-8")); let _ = self.c.flush();
        let (mut out, t) = (vec![], Instant::now());
        loop {
            let mut q = libc::pollfd { fd: p[0], events: libc::POLLIN, revents: 0 }; let left = 1500 - t.elapsed().as_millis() as i32;
            if left <= 0 || unsafe { libc::poll(&mut q, 1, left) } <= 0 { break; }
            let mut b = [0u8; 16384]; let n = unsafe { libc::read(p[0], b.as_mut_ptr() as _, b.len()) }; if n <= 0 || out.len() > 32 << 20 { break; } out.extend(&b[..n as usize]);
        }
        unsafe { libc::close(p[0]); } String::from_utf8_lossy(&out).replace("\r\n", "\n")
    }
    /// Send what changed since the last frame. Comparing pixels keeps every app's screen updates minimal for free.
    fn present(&mut self, cv: &Canvas) {
        if self.buf.as_ref().is_none_or(|b| (b.w, b.h) != (cv.w, cv.h)) {
            if let Some(b) = self.buf.take() { self.c.send(b.buf, 0, a()); self.c.send(b.pool, 1, a()); unsafe { libc::munmap(b.map as _, b.len); libc::close(b.fd); } }
            let len = (cv.w * cv.h * 4) as usize; let fd = memfd(len);
            let map = unsafe { libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, fd, 0) };
            if fd < 0 || map == libc::MAP_FAILED { eprintln!("out of memory for the window"); std::process::exit(1); }
            let (pool, buf) = (self.id(), self.id()); self.c.push_fd(unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 3) });
            self.c.send(self.shm, 0, a().u(pool).i(len as i32)); self.c.send(pool, 0, a().u(buf).i(0).i(cv.w).i(cv.h).i(cv.w * 4).u(1));
            self.buf = Some(Shm { fd, map: map as _, len, pool, buf, w: cv.w, h: cv.h, busy: false }); self.prev.clear();
        }
        let w = cv.w as usize; let (mut y0, mut y1, mut x0, mut x1) = (cv.h as usize, 0, w, 0);
        if self.prev.len() != cv.px.len() { (y0, y1, x0, x1) = (0, cv.h as usize, 0, w); } else {
            for y in 0..cv.h as usize { let (n, o) = (&cv.px[y * w..(y + 1) * w], &self.prev[y * w..(y + 1) * w]); if n != o { y0 = y0.min(y); y1 = y + 1; x0 = x0.min(n.iter().zip(o).position(|(a, b)| a != b).unwrap()); x1 = x1.max(w - n.iter().rev().zip(o.iter().rev()).position(|(a, b)| a != b).unwrap()); } }
        }
        if y1 <= y0 { return; }
        let t = Instant::now(); while self.buf.as_ref().unwrap().busy && t.elapsed() < Duration::from_millis(500) { if !self.pump(50) { self.quit = true; return; } }
        let b = self.buf.as_mut().unwrap(); for y in y0..y1 { unsafe { std::ptr::copy_nonoverlapping(cv.px.as_ptr().add(y * w + x0), b.map.add(y * w + x0), x1 - x0); } } b.busy = true; let bid = b.buf;
        if self.prev.len() == cv.px.len() { for y in y0..y1 { self.prev[y * w + x0..y * w + x1].copy_from_slice(&cv.px[y * w + x0..y * w + x1]); } } else { self.prev = cv.px.clone(); }
        let cb = self.id(); self.c.send(self.surf, 1, a().u(bid).i(0).i(0)); self.c.send(self.surf, 9, a().i(x0 as i32).i(y0 as i32).i((x1 - x0) as i32).i((y1 - y0) as i32)); self.c.send(self.surf, 3, a().u(cb)); self.c.send(self.surf, 6, a());
        self.cb = Some((cb, Instant::now()));
    }
}

fn connect(size: (i32, i32)) -> Result<Cl, String> {
    let p = format!("{}/{}", runtime_dir(), std::env::var("WAYLAND_DISPLAY").unwrap_or("wayland-0".into()));
    let s = std::os::unix::net::UnixStream::connect(&p).map_err(|e| format!("cannot reach the desktop at {p}: {e}"))?;
    let mut c = Cl { c: Conn::new(s.into_raw_fd()), next: 1, comp: 0, shm: 0, seat: 0, wm: 0, shell: 0, ddm: 0, curs: 0, surf: 0, xs: 0, tl: 0, ptr: 0, kb: 0, dd: 0, cdev: 0, reg: 0, sync: 0, synced: false, buf: None, prev: vec![], cb: None, size, conf: None, ready: false, enter: 0, serial: 0, shape: 0,
        offer: 0, offers: vec![], src: 0, clip: String::new(), cfg: String::new(), quit: false, menu: vec![], evs: vec![], max: false, active: false, reply: None, describe: None };
    c.reg = c.id(); c.c.send(1, 1, a().u(c.reg)); for _ in 0..2 { if !c.sync() { return Err("The desktop did not answer.".into()); } } Ok(c)
}
/// One request to the user's desktop from a program without a window: run a shell command, or ask about something.
pub fn desktop(cmd: &str, ask: &str) -> Result<String, String> {
    let mut c = connect((0, 0))?; if c.shell == 0 { return Err("This desktop is not Meridian.".into()); }
    if !cmd.is_empty() { c.c.send(c.shell, 3, a().s(cmd)); } if !ask.is_empty() { c.c.send(c.shell, 5, a().s(ask)); }
    let ok = c.sync(); let r = c.reply.take(); unsafe { libc::close(c.c.fd); } if ok { Ok(r.unwrap_or_default()) } else { Err("The desktop did not answer.".into()) }
}
pub fn run(app: &mut dyn App, id: &str, w: i32, h: i32) -> ! {
    let mut c = connect((w, h)).unwrap_or_else(|e| { eprintln!("{e}"); std::process::exit(1) });
    for f in [&c.comp, &c.shm, &c.seat, &c.wm] { if *f == 0 { eprintln!("the window server lacks a needed feature"); std::process::exit(1); } }
    (c.surf, c.xs, c.tl, c.ptr, c.kb) = (c.id(), c.id(), c.id(), c.id(), c.id());
    c.c.send(c.comp, 0, a().u(c.surf)); c.c.send(c.wm, 2, a().u(c.xs).u(c.surf)); c.c.send(c.xs, 1, a().u(c.tl)); c.c.send(c.seat, 0, a().u(c.ptr)); c.c.send(c.seat, 1, a().u(c.kb));
    if c.ddm != 0 { c.dd = c.id(); c.c.send(c.ddm, 1, a().u(c.dd).u(c.seat)); } if c.curs != 0 { c.cdev = c.id(); c.c.send(c.curs, 1, a().u(c.cdev).u(c.ptr)); }
    if c.shell != 0 { c.c.send(c.shell, 0, a().u(c.surf)); }
    c.c.send(c.tl, 3, a().s(id)); c.c.send(c.tl, 8, a().i(360).i(240)); c.c.send(c.surf, 6, a());
    while !c.ready { if !c.pump(3000) { std::process::exit(1); } }
    let cfg = Config::parse(&c.cfg); let mut ui = Ui::new(Theme::new(&cfg), cfg); ui.describe = std::env::var_os("MERIDIAN_DESCRIBE").is_some() && c.shell != 0; let mut told = String::new(); let mut doc = String::new(); let (mut title, mut menus, mut cfgs) = (String::new(), String::from("\0"), String::new());
    let mut rep: Option<(u32, Instant)> = None; let mut dirty = true; let mut scale = 0.0;
    loop {
        if c.cfg != cfgs { cfgs = c.cfg.clone(); let g = Config::parse(&cfgs); ui.t = Theme::new(&g); crate::gfx::icons::use_set(g.get("icons"), ui.t.dark); let s = g.num("_scale").clamp(1.0, 4.0); ui.cfg = g; if s != scale { scale = s; c.c.send(c.surf, 8, a().i(s as i32)); } dirty = true; }
        if let Some((w, h, m)) = c.conf.take() { if w > 0 && h > 0 { c.size = (w, h); } c.max = m; dirty = true; }
        let (pw, ph) = ((c.size.0 as f32 * scale) as i32, (c.size.1 as f32 * scale) as i32);
        if (ui.cv.w, ui.cv.h) != (pw, ph) || ui.cv.scale != scale { ui.cv = Canvas::new(pw, ph, scale); (ui.w, ui.h) = (c.size.0 as f32, c.size.1 as f32); dirty = true; }
        ui.active = c.active; ui.maximized = c.max; if let Some(on) = c.describe.take() { ui.describe = on || std::env::var_os("MERIDIAN_DESCRIBE").is_some(); told.clear(); dirty = true; }
        // deliver input; each button change gets its own pass so quick clicks are never lost
        let mut evs = std::mem::take(&mut c.evs); if let Some((k, t)) = rep { if t <= Instant::now() { evs.push(E::Key(k, true)); rep = Some((k, Instant::now() + Duration::from_millis(33))); } }
        for m in std::mem::take(&mut c.menu) { if m == "paste" { ui.clip = c.paste(); } app.menu(&m, &mut ui); dirty = true; }
        for e in evs {
            dirty = true;
            match e {
                E::Move(x, y) => ui.mouse = (x, y), E::Leave => ui.mouse = (-1e4, -1e4), E::Scroll(v) => ui.wheel += v, E::Mods(m) => { ui.mods = m; if m == 0 { rep = None; } }
                E::Button(b, d) => { ui.button(b, d); pass(app, &mut ui, &mut c); }
                E::Key(k, d) => {
                    if !d { if rep.is_some_and(|r| r.0 == k) { rep = None; } continue; }
                    if rep.is_none_or(|r| r.0 != k) { rep = if keys::modifier(k) == 0 { Some((k, Instant::now() + Duration::from_millis(380))) } else { None }; }
                    let ch = keys::chord(k, ui.mods & !keys::LOCK);
                    let hit = if app.raw_keys() && !ch.starts_with("ctrl+shift+") { None } else { crate::server::menu_id(&menus, &ch) };
                    if ch.ends_with("+v") || hit.as_deref() == Some("paste") { ui.clip = c.paste(); }
                    if let Some(i) = hit.filter(|_| !ui.modal()) { app.menu(&i, &mut ui); } else { ui.keys.push(ui::Key { code: k, mods: ui.mods, ch: keys::ch(k, ui.mods) }); }
                }
            }
        }
        if ui.repaint.is_some_and(|t| t <= Instant::now()) { ui.repaint = None; dirty = true; }
        let can = c.cb.is_none_or(|b| b.1.elapsed() > Duration::from_millis(1000));
        if dirty && can {
            dirty = false; pass(app, &mut ui, &mut c); for _ in 0..16 { if !std::mem::take(&mut ui.again) { break; } pass(app, &mut ui, &mut c); } dirty |= ui.again;
            let d = app.doc(); if d != doc { doc = d; if c.shell != 0 { c.c.send(c.shell, 6, a().u(c.surf).s(&doc)); } }
            let t = app.title(); if t != title { title = t; c.c.send(c.tl, 2, a().s(&title)); }
            let m = app.menus(); if m != menus { menus = m; if c.shell != 0 { c.c.send(c.shell, 1, a().u(c.surf).s(&menus)); } }
            if ui.cursor != c.shape && c.cdev != 0 { c.shape = ui.cursor; c.c.send(c.cdev, 1, a().u(c.enter).u(c.shape)); }
            if ui.describe && c.shell != 0 { let d = ui.description(); if d != told { c.c.send(c.shell, 4, a().u(c.surf).s(&d)); told = d; } }
            c.present(&ui.cv);
        }
        if c.quit { c.quit = false; if app.closing() { let _ = c.c.flush(); std::process::exit(0); } dirty = true; }
        let mut wait: i32 = if dirty && can { 0 } else { 60_000 };
        let until = |t: Instant| t.saturating_duration_since(Instant::now()).as_millis() as i32 + 1;
        if let Some((_, t)) = rep { wait = wait.min(until(t)); } if let Some(t) = ui.repaint { wait = wait.min(until(t)); } if dirty { wait = wait.min(50); }
        if c.c.flush().is_err() { std::process::exit(0); }
        // stop reading a noisy source while a frame is waiting to be shown
        let fd = app.fd().unwrap_or(-1);
        let mut p = [libc::pollfd { fd: c.c.fd, events: libc::POLLIN, revents: 0 }, libc::pollfd { fd, events: libc::POLLIN, revents: 0 }];
        unsafe { libc::poll(p.as_mut_ptr(), 2, wait); }
        if p[1].revents != 0 { app.readable(); dirty = true; }
        if p[0].revents != 0 && !c.pump(0) { std::process::exit(0); }
    }
}
fn pass(app: &mut dyn App, ui: &mut Ui, c: &mut Cl) {
    ui.begin(); app.frame(ui); ui.end();
    for x in std::mem::take(&mut ui.acts) {
        match x {
            Act::Move => { c.c.send(c.tl, 5, a().u(c.seat).u(c.serial)); ui.lost_button(); }
            Act::Maximize => c.c.send(c.tl, if c.max { 10 } else { 9 }, a()), Act::Close => c.quit = true, Act::Copy(t) => c.copy(t),
            Act::Notify(t, b) => c.c.send(c.shell, 2, a().s(&t).s(&b)), Act::Command(s) => c.c.send(c.shell, 3, a().s(&s)),
        }
    }
}
