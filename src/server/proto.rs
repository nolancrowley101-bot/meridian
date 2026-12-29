//! Wayland protocol: turns client requests into surface and window state.
use super::*;
use crate::wire::{a, Msg};
use std::os::unix::fs::FileExt;

pub const GLOBALS: [(&str, u32); 10] = [("wl_compositor", 4), ("wl_subcompositor", 1), ("wl_shm", 1), ("wl_seat", 5), ("wl_output", 3), ("xdg_wm_base", 2),
    ("wl_data_device_manager", 3), ("zxdg_decoration_manager_v1", 1), ("wp_cursor_shape_manager_v1", 1), ("meridian_shell_v1", 1)];

pub struct Pool { pub f: std::fs::File }
#[derive(Clone)]
pub struct Buffer { pool: Rc<Pool>, off: u64, w: i32, h: i32, stride: i32, opaque: bool }
#[derive(Clone, Default, Copy)]
pub struct Positioner { size: (i32, i32), anchor: (i32, i32, i32, i32), edge: u32, gravity: u32, off: (i32, i32) }
impl Positioner {
    /// Top-left of the popup relative to the parent's window geometry.
    fn place(&self) -> (i32, i32) {
        let (ax, ay, aw, ah) = self.anchor;
        let (l, r, t, b) = (|e| matches!(e, 3 | 5 | 6), |e| matches!(e, 4 | 7 | 8), |e| matches!(e, 1 | 5 | 7), |e| matches!(e, 2 | 6 | 8));
        let px = if l(self.edge) { ax } else if r(self.edge) { ax + aw } else { ax + aw / 2 };
        let py = if t(self.edge) { ay } else if b(self.edge) { ay + ah } else { ay + ah / 2 };
        let x = if l(self.gravity) { px - self.size.0 } else if r(self.gravity) { px } else { px - self.size.0 / 2 };
        let y = if t(self.gravity) { py - self.size.1 } else if b(self.gravity) { py } else { py - self.size.1 / 2 };
        (x + self.off.0, y + self.off.1)
    }
}

#[derive(Clone)]
pub enum Obj {
    Registry, Compositor, Subcompositor, Shm, Pool(Rc<Pool>), Buffer(Buffer), Surface(Sid), Region(Vec<(i32, i32, i32, i32)>), Seat, Pointer, Keyboard, Inert, Output,
    Wm, Positioner(Positioner), XdgSurface(Sid), Toplevel(Sid), Popup(Sid), Subsurface(Sid), DataMgr, DataDevice, DataSource(Vec<String>), DataOffer(u32, u32), DecoMgr, Deco(Sid), CursorMgr, CursorDev, Shell,
}

#[derive(Default)]
pub struct Pending { buffer: Option<Option<(u32, Buffer)>>, frames: Vec<u32>, scale: Option<i32>, input: Option<Option<Vec<(i32, i32, i32, i32)>>>, geom: Option<(i32, i32, i32, i32)>, damage: Vec<(i32, i32, i32, i32)> }

pub struct Surface {
    pub client: u32, pub id: u32, pub px: Vec<u32>, pub w: i32, pub h: i32, pub scale: i32, pub opaque: bool, pub mapped: bool,
    pub parent: Option<Sid>, pub kids: Vec<Sid>, pub pos: (i32, i32), pub input: Option<Vec<(i32, i32, i32, i32)>>, pub geom: Option<(i32, i32, i32, i32)>,
    pub frames: Vec<u32>, pub popup: Option<(u32, u32, Sid)>, pub is_cursor: bool, pending: Pending,
}
impl Surface {
    pub fn lw(&self) -> i32 { self.w / self.scale.max(1) }
    pub fn lh(&self) -> i32 { self.h / self.scale.max(1) }
    /// Visible window bounds within the surface (excludes shadows drawn by the client itself).
    pub fn bounds(&self) -> (i32, i32, i32, i32) { self.geom.unwrap_or((0, 0, self.lw(), self.lh())) }
    pub fn takes_input(&self, x: f32, y: f32) -> bool {
        x >= 0.0 && y >= 0.0 && x < self.lw() as f32 && y < self.lh() as f32 && self.input.as_ref().is_none_or(|r| r.iter().any(|&(a, b, w, h)| x >= a as f32 && y >= b as f32 && x < (a + w) as f32 && y < (b + h) as f32))
    }
}

pub struct Client { pub conn: Conn, pub objs: HashMap<u32, Obj>, pub dead: bool, pub serial: u32, next_offer: u32 }

impl Srv {
    pub fn accept(&mut self, fd: i32) {
        let id = self.next_client; self.next_client += 1;
        self.clients.insert(id, Client { conn: Conn::new(fd), objs: HashMap::new(), dead: false, serial: 0, next_offer: 0xff000000 });
    }
    pub fn send(&mut self, c: u32, obj: u32, op: u16, args: crate::wire::Args) {
        if let Some(cl) = self.clients.get_mut(&c) { cl.conn.send(obj, op, args); if cl.conn.pending() > 8 << 20 { cl.dead = true; } }
    }
    fn obj(&self, c: u32, id: u32) -> Option<Obj> { self.clients.get(&c)?.objs.get(&id).cloned() }
    pub fn objs_of(&self, c: u32, f: impl Fn(&Obj) -> bool) -> Vec<u32> { self.clients.get(&c).map_or(vec![], |c| c.objs.iter().filter(|(_, o)| f(o)).map(|(i, _)| *i).collect()) }
    fn add(&mut self, c: u32, id: u32, o: Obj) { if let Some(cl) = self.clients.get_mut(&c) { cl.objs.insert(id, o); } }
    fn del(&mut self, c: u32, id: u32) { if let Some(cl) = self.clients.get_mut(&c) { cl.objs.remove(&id); if id < 0xff000000 { cl.conn.send(1, 1, a().u(id)); } } }
    fn fail(&mut self, c: u32, obj: u32, why: &str) {
        eprintln!("client {c}: {why}");
        if let Some(cl) = self.clients.get_mut(&c) { cl.conn.send(1, 0, a().u(obj).u(1).s(why)); cl.dead = true; }
    }
    pub fn read_client(&mut self, c: u32) {
        let gone = self.clients.get_mut(&c).is_none_or(|cl| cl.conn.fill().is_err());
        while let Some(m) = self.clients.get_mut(&c).filter(|c| !c.dead).and_then(|cl| cl.conn.next()) { self.dispatch(c, m); }
        if gone { if let Some(cl) = self.clients.get_mut(&c) { cl.dead = true; } }
    }
    pub fn drop_client(&mut self, c: u32) {
        let mine: Vec<Sid> = self.surfs.iter().filter(|(_, s)| s.client == c).map(|(i, _)| *i).collect();
        for s in mine { self.drop_surface(s); }
        if self.selection.as_ref().is_some_and(|s| s.0 == c) { self.selection = None; }
        self.clients.remove(&c);
    }
    pub fn drop_surface(&mut self, s: Sid) {
        if self.wins.iter().any(|w| w.sid == s) { self.unmap_window(s); self.wins.retain(|w| w.sid != s); }
        self.damage_surface(s);
        if let Some(sf) = self.surfs.remove(&s) {
            if let Some(p) = sf.parent.and_then(|p| self.surfs.get_mut(&p)) { p.kids.retain(|k| *k != s); }
            for k in sf.kids { if let Some(k) = self.surfs.get_mut(&k) { k.parent = None; } }
        }
        self.popups.retain(|p| *p != s);
        if self.ptr_focus.is_some_and(|f| f.0 == s) { self.ptr_focus = None; }
        if self.kb_focus == Some(s) { self.kb_focus = None; }
        if let Cursor::Surface(cs, ..) = self.cursor { if cs == s { self.cursor = Cursor::Shape(1); } }
    }

    fn dispatch(&mut self, c: u32, mut m: Msg) {
        if m.obj == 1 {
            let id = m.u();
            if m.op == 0 { self.send(c, id, 0, a().u(self.serial)); self.del(c, id); }
            else { self.add(c, id, Obj::Registry); for (i, (n, v)) in GLOBALS.iter().enumerate() { if *v > 0 { self.send(c, id, 0, a().u(i as u32 + 1).s(n).u(*v)); } } }
            return;
        }
        let Some(o) = self.obj(c, m.obj) else { return }; // requests racing with destruction are normal
        let me = m.obj;
        match (o, m.op) {
            (Obj::Registry, 0) => { let (_, iface, ver, id) = (m.u(), m.s(), m.u(), m.u()); self.bind(c, &iface, ver, id) }
            (Obj::Compositor, 0) => {
                let id = m.u(); let s = self.next_sid; self.next_sid += 1;
                self.surfs.insert(s, Surface { client: c, id, px: vec![], w: 0, h: 0, scale: 1, opaque: false, mapped: false, parent: None, kids: vec![], pos: (0, 0), input: None, geom: None, frames: vec![], popup: None, is_cursor: false, pending: Pending::default() });
                self.add(c, id, Obj::Surface(s));
            }
            (Obj::Compositor, 1) => { let id = m.u(); self.add(c, id, Obj::Region(vec![])) }
            (Obj::Region(_), 0) | (Obj::Inert, 0) | (Obj::Positioner(_), 0) | (Obj::DataMgr, 9) | (Obj::Shm, 9) | (Obj::Wm, 0) | (Obj::DecoMgr, 0) | (Obj::Deco(_), 0) | (Obj::CursorMgr, 0) | (Obj::CursorDev, 0) | (Obj::Subcompositor, 0)
                | (Obj::Pool(_), 1) | (Obj::Buffer(_), 0) | (Obj::Keyboard, 0) | (Obj::Pointer, 1) | (Obj::Output, 0) | (Obj::Seat, 3) | (Obj::DataDevice, 2) | (Obj::DataOffer(..), 2) => self.del(c, me),
            (Obj::Region(mut r), 1) => { r.push((m.i(), m.i(), m.i(), m.i())); self.add(c, me, Obj::Region(r)) }
            (Obj::Shm, 0) => {
                let id = m.u();
                let fd = self.clients.get_mut(&c).map_or(-1, |c| c.conn.take_fd());
                if fd < 0 { return self.fail(c, me, "no file descriptor"); }
                use std::os::fd::FromRawFd;
                self.add(c, id, Obj::Pool(Rc::new(Pool { f: unsafe { std::fs::File::from_raw_fd(fd) } })))
            }
            (Obj::Pool(p), 0) => {
                let (id, off, w, h, st, f) = (m.u(), m.i(), m.i(), m.i(), m.i(), m.u());
                if off < 0 || w <= 0 || h <= 0 || w > 16384 || h > 16384 || st < w * 4 || f > 1 { return self.fail(c, me, "bad buffer"); }
                self.add(c, id, Obj::Buffer(Buffer { pool: p, off: off as u64, w, h, stride: st, opaque: f == 1 }))
            }
            (Obj::Surface(s), op) => self.surface_req(c, me, s, op, m),
            (Obj::Seat, 0) => { let id = m.u(); self.add(c, id, Obj::Pointer) }
            (Obj::Seat, 1) => {
                let id = m.u(); self.add(c, id, Obj::Keyboard);
                let km = include_bytes!("../../assets/us.xkb");
                let fd = crate::wire::memfd(km.len() + 1);
                if fd >= 0 {
                    unsafe { libc::pwrite(fd, km.as_ptr() as _, km.len(), 0); }
                    if let Some(cl) = self.clients.get_mut(&c) { cl.conn.push_fd(fd); cl.conn.send(id, 0, a().u(1).u(km.len() as u32 + 1)); }
                }
                self.send(c, id, 5, a().i(28).i(380));
                if let Some(f) = self.kb_focus.filter(|f| self.surfs.get(f).is_some_and(|s| s.client == c)) { self.kb_enter(f, Some(id)); }
            }
            (Obj::Seat, 2) => { let id = m.u(); self.add(c, id, Obj::Inert) }
            (Obj::Pointer, 0) => {
                let (_, sid, hx, hy) = (m.u(), m.u(), m.i(), m.i());
                if !self.ptr_client_is(c) { return; }
                self.cursor = match self.obj(c, sid) { Some(Obj::Surface(s)) => { if let Some(sf) = self.surfs.get_mut(&s) { sf.is_cursor = true; } Cursor::Surface(s, hx, hy) } _ => Cursor::Hidden };
                self.damage_cursor();
            }
            (Obj::CursorMgr, 1) => { let id = m.u(); self.add(c, id, Obj::CursorDev) }
            (Obj::CursorDev, 1) => { let (_, sh) = (m.u(), m.u()); if self.ptr_client_is(c) { self.set_cursor(sh); } }
            (Obj::Subcompositor, 1) => {
                let (id, s, p) = (m.u(), m.u(), m.u());
                if let (Some(Obj::Surface(s)), Some(Obj::Surface(p))) = (self.obj(c, s), self.obj(c, p)) {
                    if s == p || self.root_of(p) == s { return self.fail(c, me, "bad parent"); }
                    self.surfs.get_mut(&s).unwrap().parent = Some(p); self.surfs.get_mut(&p).unwrap().kids.push(s);
                    self.add(c, id, Obj::Subsurface(s));
                }
            }
            (Obj::Subsurface(s), 0) => {
                self.damage_surface(s);
                if let Some(p) = self.surfs.get_mut(&s).and_then(|s| s.parent.take()) { if let Some(p) = self.surfs.get_mut(&p) { p.kids.retain(|k| *k != s); } }
                self.del(c, me)
            }
            (Obj::Subsurface(s), 1) => { self.damage_surface(s); if let Some(sf) = self.surfs.get_mut(&s) { sf.pos = (m.i(), m.i()); } self.damage_surface(s) }
            (Obj::Wm, 1) => { let id = m.u(); self.add(c, id, Obj::Positioner(Positioner::default())) }
            (Obj::Wm, 2) => { let (id, s) = (m.u(), m.u()); if let Some(Obj::Surface(s)) = self.obj(c, s) { self.add(c, id, Obj::XdgSurface(s)) } }
            (Obj::Positioner(mut p), op) => {
                match op { 1 => p.size = (m.i(), m.i()), 2 => p.anchor = (m.i(), m.i(), m.i(), m.i()), 3 => p.edge = m.u(), 4 => p.gravity = m.u(), 6 => p.off = (m.i(), m.i()), _ => {} }
                self.add(c, me, Obj::Positioner(p))
            }
            (Obj::XdgSurface(s), 0) => { let _ = s; self.del(c, me) }
            (Obj::XdgSurface(s), 1) => { let id = m.u(); self.add(c, id, Obj::Toplevel(s)); self.wins.push(Window::new(s, me, id)) }
            (Obj::XdgSurface(s), 2) => {
                let (id, par, pos) = (m.u(), m.u(), m.u());
                if let (Some(Obj::XdgSurface(p)), Some(Obj::Positioner(ps))) = (self.obj(c, par), self.obj(c, pos)) {
                    self.add(c, id, Obj::Popup(s));
                    let (mut x, mut y) = ps.place();
                    // keep menus on screen by sliding them back inside
                    if let Some((ox, oy)) = self.origin(p) {
                        let g = self.surfs[&p].bounds(); let (ox, oy) = (ox + g.0 as f32, oy + g.1 as f32);
                        x = x.min((self.lw - ox) as i32 - ps.size.0 - 4).max(4 - ox as i32); y = y.min((self.lh - oy) as i32 - ps.size.1 - 4).max(4 - oy as i32);
                    }
                    if let Some(sf) = self.surfs.get_mut(&s) { sf.pos = (x, y); sf.popup = Some((me, id, p)); }
                    // the first menu after a right click in an app that is not ours: ours is shown next to it
                    if self.popups.is_empty() { self.sh.strip = if self.sh.right.is_some_and(|t| t.elapsed().as_millis() < 1500) && crate::client::ui::asks() { Some(s) } else { None }; }
                    self.popups.push(s);
                    self.send(c, id, 0, a().i(x).i(y).i(ps.size.0).i(ps.size.1));
                    let n = self.bump(); self.send(c, me, 0, a().u(n));
                }
            }
            (Obj::XdgSurface(s), 3) => { let g = (m.i(), m.i(), m.i(), m.i()); if g.2 > 0 && g.3 > 0 { if let Some(sf) = self.surfs.get_mut(&s) { sf.pending.geom = Some(g); } } }
            (Obj::Popup(s), 0) => {
                self.damage_surface(s); self.popups.retain(|p| *p != s);
                if let Some(sf) = self.surfs.get_mut(&s) { sf.popup = None; sf.mapped = false; }
                self.del(c, me)
            }
            (Obj::Popup(s), 1) => { let _ = s; }
            (Obj::Toplevel(s), op) => self.toplevel_req(c, me, s, op, m),
            (Obj::DataMgr, 0) => { let id = m.u(); self.add(c, id, Obj::DataSource(vec![])) }
            (Obj::DataMgr, 1) => { let id = m.u(); self.add(c, id, Obj::DataDevice); self.offer_selection(c) }
            (Obj::DataSource(mut v), 0) => { v.push(m.s()); self.add(c, me, Obj::DataSource(v)) }
            (Obj::DataSource(_), 1) => { if self.selection == Some((c, me)) { self.selection = None; } self.del(c, me) }
            (Obj::DataDevice, 0) => { let src = m.u(); if src != 0 { self.send(c, src, 2, a()); } } // drag and drop between apps is not supported yet
            (Obj::DataDevice, 1) => {
                let src = m.u();
                if let Some((oc, os)) = self.selection { if (oc, os) != (c, src) { self.send(oc, os, 2, a()); } }
                self.selection = if src == 0 { None } else { Some((c, src)) }; self.board = None;
                if let Some(f) = self.kb_focus { let fc = self.surfs[&f].client; self.offer_selection(fc); }
            }
            (Obj::DataOffer(oc, os), 1) => {
                let mime = m.s(); let fd = self.clients.get_mut(&c).map_or(-1, |c| c.conn.take_fd());
                if fd < 0 { return; }
                if oc == 0 { if let Some(t) = self.board.clone() { std::thread::spawn(move || { use std::io::Write; let _ = unsafe { <std::fs::File as std::os::fd::FromRawFd>::from_raw_fd(fd) }.write_all(t.as_bytes()); }); } else { unsafe { libc::close(fd); } } return; }
                match self.clients.get_mut(&oc) { Some(o) if self.selection == Some((oc, os)) => { o.conn.push_fd(fd); o.conn.send(os, 1, a().s(&mime)); } _ => unsafe { libc::close(fd); } }
            }
            (Obj::DecoMgr, 1) => {
                let (id, t) = (m.u(), m.u());
                if let Some(Obj::Toplevel(s)) = self.obj(c, t) { self.add(c, id, Obj::Deco(s)); if let Some(w) = self.win_mut(s) { w.deco = Deco::Server; } self.send(c, id, 0, a().u(2)); self.configure(s); }
            }
            (Obj::Deco(_), _) => self.send(c, me, 0, a().u(2)),
            (Obj::Shell, 0) => { let s = m.u(); if let Some(Obj::Surface(s)) = self.obj(c, s) { if let Some(w) = self.win_mut(s) { w.deco = Deco::Unified; } } }
            (Obj::Shell, 1) => { let (s, t) = (m.u(), m.s()); if let Some(Obj::Surface(s)) = self.obj(c, s) { let mm = shell::parse_menus(&t); if let Some(w) = self.win_mut(s) { w.menus = mm; } self.damage_bar(); } }
            (Obj::Shell, 2) => { let (t, b) = (m.s(), m.s()); self.notify(&t, &b) }
            (Obj::Shell, 3) => { let s = m.s(); self.command(&s) }
            (Obj::Shell, 4) => { let (s, t) = (m.u(), m.s()); if let Some(Obj::Surface(s)) = self.obj(c, s) { if let Some(w) = self.win_mut(s) { w.about = t; } } }
            (Obj::Shell, 6) => { let (s, t) = (m.u(), m.s()); if let Some(Obj::Surface(s)) = self.obj(c, s) { if let Some(w) = self.win_mut(s) { w.doc = t; } } }
            (Obj::Shell, 5) => { let q = m.s(); let t = if q == "windows" { self.window_list() } else if let Some(a) = q.strip_prefix("app ") { self.find_app(a).map(|a| a.id).unwrap_or_default() } else { String::new() }; self.send(c, me, 2, a().s(&t)); }
            _ => {}
        }
    }
    fn bind(&mut self, c: u32, iface: &str, ver: u32, id: u32) {
        let o = match iface {
            "wl_compositor" => Obj::Compositor, "wl_subcompositor" => Obj::Subcompositor, "wl_shm" => Obj::Shm, "wl_seat" => Obj::Seat, "wl_output" => Obj::Output, "xdg_wm_base" => Obj::Wm,
            "wl_data_device_manager" => Obj::DataMgr, "zxdg_decoration_manager_v1" => Obj::DecoMgr, "wp_cursor_shape_manager_v1" => Obj::CursorMgr, "meridian_shell_v1" => Obj::Shell,
            _ => return self.fail(c, 2, "unknown global"),
        };
        self.add(c, id, o.clone());
        match o {
            Obj::Shm => { self.send(c, id, 0, a().u(0)); self.send(c, id, 0, a().u(1)); }
            Obj::Seat => { self.send(c, id, 0, a().u(3)); if ver >= 2 { self.send(c, id, 1, a().s("seat0")); } }
            Obj::Output => self.send_output(c, id, ver),
            Obj::Shell => { let t = self.shared_config(); self.send(c, id, 0, a().s(&t)); if self.sh.lesson.is_some() { self.send(c, id, 3, a().u(1)); } }
            _ => {}
        }
    }
    pub fn send_output(&mut self, c: u32, id: u32, ver: u32) {
        let (w, h) = (self.cv.w, self.cv.h);
        self.send(c, id, 0, a().i(0).i(0).i((w as f32 * 0.26) as i32).i((h as f32 * 0.26) as i32).i(0).s("Meridian").s("Display").i(0));
        self.send(c, id, 1, a().u(3).i(w).i(h).i(60000));
        if ver >= 2 { let s = self.cv.scale as i32; self.send(c, id, 3, a().i(s)); self.send(c, id, 2, a()); }
    }
    fn surface_req(&mut self, c: u32, me: u32, s: Sid, op: u16, mut m: Msg) {
        let args = if op == 1 { let b = m.u(); Some((b, self.obj(c, b))) } else if op == 5 { let r = m.u(); Some((r, self.obj(c, r))) } else { None };
        let Some(sf) = self.surfs.get_mut(&s) else { return };
        match op {
            0 => { self.drop_surface(s); self.del(c, me) }
            1 => match args { Some((id, Some(Obj::Buffer(b)))) => sf.pending.buffer = Some(Some((id, b))), _ => sf.pending.buffer = Some(None) },
            2 => { let k = sf.pending.scale.unwrap_or(sf.scale); let d = (m.i(), m.i(), m.i(), m.i()); sf.pending.damage.push((d.0.saturating_mul(k), d.1.saturating_mul(k), d.2.saturating_mul(k), d.3.saturating_mul(k))) }
            9 => sf.pending.damage.push((m.i(), m.i(), m.i(), m.i())),
            3 => { let id = m.u(); sf.pending.frames.push(id); self.add(c, id, Obj::Inert) }
            5 => sf.pending.input = Some(match args { Some((_, Some(Obj::Region(r)))) => Some(r), _ => None }),
            6 => self.commit(c, s),
            8 => sf.pending.scale = Some(m.i().clamp(1, 4)),
            _ => {}
        }
    }
    fn commit(&mut self, c: u32, s: Sid) {
        let sf = self.surfs.get_mut(&s).unwrap();
        let p = std::mem::take(&mut sf.pending);
        sf.frames.extend(p.frames);
        if let Some(k) = p.scale { sf.scale = k; }
        if let Some(i) = p.input { sf.input = i; }
        if p.geom.is_some() { sf.geom = p.geom; }
        let mut full = false; let mut release = None; let mut dirty: Vec<IRect> = vec![];
        match p.buffer {
            Some(Some((id, b))) => {
                if (b.w, b.h) != (sf.w, sf.h) || !sf.mapped { full = true; }
                if full { sf.px = vec![0; (b.w * b.h) as usize]; }
                (sf.w, sf.h, sf.opaque) = (b.w, b.h, b.opaque);
                let whole = IRect::new(0, 0, b.w, b.h);
                let rects = if full || p.damage.is_empty() { vec![whole] } else {
                    let v: Vec<IRect> = p.damage.iter().map(|d| IRect::new(d.0, d.1, d.0.saturating_add(d.2), d.1.saturating_add(d.3)).and(&whole)).filter(|r| !r.empty()).collect();
                    if v.len() > 8 { vec![v.iter().fold(IRect::default(), |a, r| a.or(r))] } else { v }
                };
                // copied with pread, so a client that shrinks its buffer cannot crash the server
                for r in &rects { for y in r.y0..r.y1 {
                    let row = &mut sf.px[(y * b.w + r.x0) as usize..(y * b.w + r.x1) as usize];
                    let bytes = unsafe { std::slice::from_raw_parts_mut(row.as_mut_ptr() as *mut u8, row.len() * 4) };
                    if b.pool.f.read_exact_at(bytes, b.off + (y as u64 * b.stride as u64) + r.x0 as u64 * 4).is_err() { break; }
                } }
                dirty = rects; sf.mapped = true; release = Some(id);
            }
            Some(None) => { if sf.mapped { self.damage_surface(s); } let sf = self.surfs.get_mut(&s).unwrap(); sf.mapped = false; if self.wins.iter().any(|w| w.sid == s && w.mapped) { self.unmap_window(s); } }
            None => {}
        }
        if let Some(id) = release { if self.obj(c, id).is_some() { self.send(c, id, 0, a()); } }
        let is_win = self.wins.iter().any(|w| w.sid == s);
        if is_win { self.window_commit(s, full); }
        if full { self.damage_surface(s); if self.surfs[&s].popup.is_some() { self.repoint(); } }
        else if let Some((ox, oy)) = self.origin(s) {
            let sf = &self.surfs[&s]; let k = self.cv.scale / sf.scale as f32;
            for r in dirty { let f = |v: i32| v as f32 * k; let (dx, dy) = (ox * self.cv.scale, oy * self.cv.scale); self.damage(IRect::new((dx + f(r.x0)) as i32 - 1, (dy + f(r.y0)) as i32 - 1, (dx + f(r.x1)) as i32 + 1, (dy + f(r.y1)) as i32 + 1)); }
        }
        if matches!(self.cursor, Cursor::Surface(cs, ..) if cs == s) { self.damage_cursor(); }
        if !self.surfs[&s].frames.is_empty() { self.want_frame = true; }
    }
    fn toplevel_req(&mut self, c: u32, me: u32, s: Sid, op: u16, mut m: Msg) {
        match op {
            0 => { self.unmap_window(s); self.wins.retain(|w| w.sid != s); self.del(c, me) }
            1 => { let p = m.u(); let par = match self.obj(c, p) { Some(Obj::Toplevel(p)) => Some(p), _ => None }; if let Some(w) = self.win_mut(s) { w.parent = par; } }
            2 => { let t = m.s(); if let Some(w) = self.win_mut(s) { w.title = t; } self.damage_title(s); }
            3 => { let t = m.s(); if let Some(w) = self.win_mut(s) { w.app = super::shell::app_id(&t).into(); } self.damage_dock(); }
            5 => if self.buttons > 0 { self.start_grab(s, Grab::Move) },
            6 => { let (_, _, e) = (m.u(), m.u(), m.u()); if self.buttons > 0 { self.start_grab(s, Grab::Resize(e)) } }
            8 => { let z = (m.i(), m.i()); if let Some(w) = self.win_mut(s) { w.min = (z.0.max(0) as f32, z.1.max(0) as f32); } }
            9 => self.set_state(s, State::Max), 10 => if self.win(s).is_some_and(|w| w.state == State::Max) { self.set_state(s, State::Normal) },
            11 => self.set_state(s, State::Full), 12 => self.set_state(s, State::Normal), 13 => self.minimize(s),
            _ => {}
        }
    }
    /// The clipboard and a phone: "take" puts what the phone sent in it, "give" hands out its text through a file.
    pub fn clipboard(&mut self, what: &str) {
        let d = crate::agent::remote::runtime(); if what == "take" { let f = format!("{d}/.clip-in"); let Ok(t) = std::fs::read_to_string(&f) else { return }; let _ = std::fs::remove_file(f); if let Some((oc, os)) = self.selection.take() { self.send(oc, os, 2, a()); } self.board = Some(t); if let Some(f) = self.kb_focus { let c = self.surfs[&f].client; self.offer_selection(c); } return; }
        let put = move |b: &[u8]| { let f = format!("{d}/.clip-out"); let t = format!("{f}.new"); let _ = std::fs::remove_file(&t); let _ = std::os::unix::fs::OpenOptionsExt::mode(std::fs::OpenOptions::new().write(true).create_new(true), 0o600).open(&t).and_then(|mut o| std::io::Write::write_all(&mut o, b)).and_then(|_| std::fs::rename(&t, &f)); };
        if let Some(t) = &self.board { return put(t.as_bytes()); } let Some((oc, os)) = self.selection else { return }; let Some(Obj::DataSource(m)) = self.obj(oc, os) else { return }; let Some(m) = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"].into_iter().find(|t| m.iter().any(|x| x == t)) else { return };
        let mut p = [0; 2]; if unsafe { libc::pipe2(p.as_mut_ptr(), libc::O_CLOEXEC) } != 0 { return; } let Some(o) = self.clients.get_mut(&oc) else { return }; o.conn.push_fd(p[1]); o.conn.send(os, 1, a().s(m)); let r = p[0];
        std::thread::spawn(move || { let mut b = vec![]; let e = std::time::Instant::now(); let mut x = [0u8; 65536]; loop { let left = 2500 - e.elapsed().as_millis() as i32; let mut q = libc::pollfd { fd: r, events: libc::POLLIN, revents: 0 }; if left <= 0 || unsafe { libc::poll(&mut q, 1, left) } <= 0 { break; } let n = unsafe { libc::read(r, x.as_mut_ptr() as _, x.len()) }; if n <= 0 { put(&b); break; } b.extend(&x[..n as usize]); if b.len() > 1 << 20 { break; } } unsafe { libc::close(r); } });
    }
    /// Tell a client about the clipboard contents.
    pub fn offer_selection(&mut self, c: u32) {
        let src = self.selection.and_then(|(oc, os)| match self.obj(oc, os) { Some(Obj::DataSource(m)) => Some((oc, os, m)), _ => None }).or_else(|| self.board.is_some().then(|| (0, 0, ["text/plain;charset=utf-8", "text/plain", "UTF8_STRING"].map(String::from).to_vec())));
        for dev in self.objs_of(c, |o| matches!(o, Obj::DataDevice)) {
            let Some((oc, os, mimes)) = &src else { self.send(c, dev, 5, a().u(0)); continue };
            let cl = self.clients.get_mut(&c).unwrap(); let id = cl.next_offer; cl.next_offer += 1;
            self.add(c, id, Obj::DataOffer(*oc, *os));
            self.send(c, dev, 0, a().u(id)); for mm in mimes { self.send(c, id, 0, a().s(mm)); } self.send(c, dev, 5, a().u(id));
        }
    }
}
