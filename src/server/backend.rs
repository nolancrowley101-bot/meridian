//! Screen output (kernel mode setting, dumb buffers, page flips) and input (evdev), or a scripted in-memory
//! display for tests.
use crate::gfx::{Canvas, IRect};
use std::collections::HashMap;
use std::fs;
use std::os::fd::{AsRawFd, RawFd};
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub enum Ev { Rel(f32, f32), Abs(f32, f32), Button(u32, bool), Key(u32, bool), Scroll(f32, f32), Test(String) }

// ---- DRM structures (include/uapi/drm/drm_mode.h) ----
#[repr(C)] #[derive(Default)] struct Res { fb: u64, crtc: u64, conn: u64, enc: u64, nfb: u32, ncrtc: u32, nconn: u32, nenc: u32, minw: u32, maxw: u32, minh: u32, maxh: u32 }
#[repr(C)] #[derive(Default)] struct Connector { enc: u64, modes: u64, props: u64, vals: u64, nmodes: u32, nprops: u32, nenc: u32, enc_id: u32, id: u32, ty: u32, ty_id: u32, conn: u32, mmw: u32, mmh: u32, subpix: u32, pad: u32 }
#[repr(C)] #[derive(Default)] struct Encoder { id: u32, ty: u32, crtc: u32, crtcs: u32, clones: u32 }
#[repr(C)] #[derive(Default, Clone, Copy)] struct Mode { clock: u32, h: [u16; 5], v: [u16; 5], refresh: u32, flags: u32, ty: u32, name: [u8; 32] }
#[repr(C)] #[derive(Default)] struct Crtc { conns: u64, nconn: u32, id: u32, fb: u32, x: u32, y: u32, gamma: u32, valid: u32, mode: Mode }
#[repr(C)] #[derive(Default)] struct Dumb { h: u32, w: u32, bpp: u32, flags: u32, handle: u32, pitch: u32, size: u64 }
#[repr(C)] #[derive(Default)] struct Fb { id: u32, w: u32, h: u32, pitch: u32, bpp: u32, depth: u32, handle: u32 }
#[repr(C)] #[derive(Default)] struct Map { handle: u32, pad: u32, off: u64 }
#[repr(C)] #[derive(Default)] struct Flip { crtc: u32, fb: u32, flags: u32, res: u32, data: u64 }
#[repr(C)] #[derive(Default)] struct Dirty { fb: u32, flags: u32, color: u32, n: u32, clips: u64 }

fn ioc<T>(fd: RawFd, nr: u32, v: &mut T) -> bool {
    let req = 0xC000_0000u32 | (std::mem::size_of::<T>() as u32) << 16 | 0x6400 | nr;
    loop {
        let r = unsafe { libc::ioctl(fd, req as _, v as *mut T) };
        if r == 0 { return true; }
        let e = std::io::Error::last_os_error().raw_os_error();
        if e != Some(libc::EINTR) && e != Some(libc::EAGAIN) { return false; }
    }
}
struct Buf { fb: u32, map: *mut u32, stride: usize, len: usize, stale: IRect }
pub struct Drm { f: fs::File, crtc: u32, conn: u32, modes: Vec<Mode>, bufs: Vec<Buf>, back: usize, flipping: Option<Instant>, noflip: bool, w: i32, h: i32 }

impl Drm {
    fn open(want: &str) -> Option<Drm> {
        let mut cards: Vec<_> = fs::read_dir("/dev/dri").ok()?.flatten().map(|e| e.path()).filter(|p| p.file_name().unwrap().to_string_lossy().starts_with("card")).collect();
        cards.sort();
        // a later card is a real driver that replaced the firmware framebuffer
        cards.iter().rev().find_map(|p| Drm::card(p, want))
    }
    fn card(p: &std::path::Path, want: &str) -> Option<Drm> {
        let f = fs::OpenOptions::new().read(true).write(true).open(p).map_err(|e| eprintln!("{p:?}: {e}")).ok()?;
        let fd = f.as_raw_fd();
        let mut r = Res::default();
        if !ioc(fd, 0xA0, &mut r) { return None; }
        let (mut crtcs, mut conns, mut encs, mut fbs) = (vec![0u32; r.ncrtc as usize], vec![0u32; r.nconn as usize], vec![0u32; r.nenc as usize], vec![0u32; r.nfb as usize]);
        r.crtc = crtcs.as_mut_ptr() as _; r.conn = conns.as_mut_ptr() as _; r.enc = encs.as_mut_ptr() as _; r.fb = fbs.as_mut_ptr() as _;
        if !ioc(fd, 0xA0, &mut r) { return None; }
        for id in conns {
            let mut c = Connector { id, ..Default::default() };
            if !ioc(fd, 0xA7, &mut c) || c.conn != 1 || c.nmodes == 0 { continue; }
            let mut modes = vec![Mode::default(); c.nmodes as usize];
            let mut ce = vec![0u32; c.nenc as usize];
            let (mut pr, mut pv) = (vec![0u32; c.nprops as usize], vec![0u64; c.nprops as usize]);
            c.modes = modes.as_mut_ptr() as _; c.enc = ce.as_mut_ptr() as _; c.props = pr.as_mut_ptr() as _; c.vals = pv.as_mut_ptr() as _;
            if !ioc(fd, 0xA7, &mut c) { continue; }
            let mut crtc = 0;
            for e in std::iter::once(c.enc_id).chain(ce) {
                let mut en = Encoder { id: e, ..Default::default() };
                if e == 0 || !ioc(fd, 0xA6, &mut en) { continue; }
                crtc = if en.crtc != 0 { en.crtc } else { (0..crtcs.len()).find(|i| en.crtcs & (1 << i) != 0).map_or(0, |i| crtcs[i]) };
                if crtc != 0 { break; }
            }
            if crtc == 0 { continue; }
            let mut d = Drm { f, crtc, conn: id, modes, bufs: vec![], back: 0, flipping: None, noflip: false, w: 0, h: 0 };
            return if d.set_mode(want) { Some(d) } else { None };
        }
        None
    }
    fn set_mode(&mut self, want: &str) -> bool {
        let fd = self.f.as_raw_fd();
        let m = self.modes.iter().find(|m| format!("{}x{}", m.h[0], m.v[0]) == want).or_else(|| self.modes.iter().find(|m| m.ty & 8 != 0)).or(self.modes.first()).copied();
        let Some(m) = m else { return false };
        for b in self.bufs.drain(..) { unsafe { libc::munmap(b.map as _, b.len); } let mut id = b.fb; ioc(fd, 0xAF, &mut id); }
        (self.w, self.h) = (m.h[0] as i32, m.v[0] as i32);
        for _ in 0..2 {
            let mut d = Dumb { w: self.w as u32, h: self.h as u32, bpp: 32, ..Default::default() };
            if !ioc(fd, 0xB2, &mut d) { eprintln!("no scanout buffer"); break; }
            let mut fb = Fb { w: d.w, h: d.h, pitch: d.pitch, bpp: 32, depth: 24, handle: d.handle, id: 0 };
            let mut mp = Map { handle: d.handle, ..Default::default() };
            if !ioc(fd, 0xAE, &mut fb) || !ioc(fd, 0xB3, &mut mp) { break; }
            let p = unsafe { libc::mmap(std::ptr::null_mut(), d.size as usize, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, fd, mp.off as _) };
            if p == libc::MAP_FAILED { break; }
            self.bufs.push(Buf { fb: fb.id, map: p as _, stride: d.pitch as usize / 4, len: d.size as usize, stale: IRect::new(0, 0, self.w, self.h) });
        }
        if self.bufs.is_empty() { return false; }
        self.noflip = self.bufs.len() < 2; self.back = 0; self.flipping = None;
        let mut conn = self.conn;
        let mut c = Crtc { conns: &mut conn as *mut _ as _, nconn: 1, id: self.crtc, fb: self.bufs[0].fb, valid: 1, mode: m, ..Default::default() };
        let ok = ioc(fd, 0xA2, &mut c);
        if !ok { eprintln!("mode set failed: {}", std::io::Error::last_os_error()); }
        if !self.noflip { self.back = 1; }
        ok
    }
    fn present(&mut self, cv: &Canvas, dmg: &[IRect]) {
        for b in &mut self.bufs { for d in dmg { b.stale = b.stale.or(d); } }
        let b = &mut self.bufs[self.back];
        let r = b.stale.and(&IRect::new(0, 0, self.w.min(cv.w), self.h.min(cv.h)));
        if !r.empty() { for y in r.y0..r.y1 {
            let s = (y * cv.w + r.x0) as usize; let n = (r.x1 - r.x0) as usize;
            unsafe { std::ptr::copy_nonoverlapping(cv.px.as_ptr().add(s), b.map.add(y as usize * b.stride + r.x0 as usize), n); }
        } }
        b.stale = IRect::default();
        let fb = b.fb; let fd = self.f.as_raw_fd();
        if !self.noflip {
            let mut f = Flip { crtc: self.crtc, fb, flags: 1, ..Default::default() };
            if ioc(fd, 0xB0, &mut f) { self.flipping = Some(Instant::now()); self.back ^= 1; return; }
            eprintln!("page flip unavailable, drawing directly: {}", std::io::Error::last_os_error());
            // stay on the buffer that is on screen from now on
            self.noflip = true; self.back ^= 1; self.bufs[self.back].stale = IRect::new(0, 0, self.w, self.h);
            return self.present(cv, &[]);
        }
        let clip = [r.x0 as u16, r.y0 as u16, r.x1 as u16, r.y1 as u16];
        ioc(fd, 0xB1, &mut Dirty { fb, n: 1, clips: clip.as_ptr() as _, ..Default::default() });
    }
}

// ---- evdev ----
struct Pad { fingers: [(i32, i32, bool); 5], slot: usize, last: Option<(i32, i32)>, n: usize, down: Option<(Instant, i32, i32)>, maxn: usize, unit: f32, moved: bool }
struct Dev { f: fs::File, abs: Option<(i32, i32, i32, i32)>, pad: Option<Pad>, ax: i32, ay: i32, rel: (f32, f32), moved: bool, hires: bool }

impl Dev {
    fn open(p: &str) -> Option<Dev> {
        use std::os::unix::fs::OpenOptionsExt;
        let f = fs::OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(p).ok()?;
        let fd = f.as_raw_fd();
        let bits = |ev: u32| { let mut b = [0u8; 96]; unsafe { libc::ioctl(fd, (0x8000_4520u32 + ev + (96 << 16)) as _, b.as_mut_ptr()); } b };
        let has = |b: &[u8; 96], n: usize| b[n / 8] & (1 << (n % 8)) != 0;
        let range = |c: u32| { let mut a = [0i32; 6]; unsafe { libc::ioctl(fd, (0x8018_4540u32 + c) as _, a.as_mut_ptr()); } (a[1], a[2]) };
        let (ev, key, ab, rel) = (bits(0), bits(1), bits(3), bits(2));
        let mut props = [0u8; 4]; unsafe { libc::ioctl(fd, 0x8004_4509u32 as _, props.as_mut_ptr()); }
        let mut d = Dev { f, abs: None, pad: None, ax: 0, ay: 0, rel: (0.0, 0.0), moved: false, hires: has(&ev, 2) && has(&rel, 11) };
        if has(&ev, 3) && has(&ab, 0x35) && has(&key, 0x145) && props[0] & 1 != 0 {
            let (x, _) = (range(0x35), range(0x36));
            d.pad = Some(Pad { fingers: [(0, 0, false); 5], slot: 0, last: None, n: 0, down: None, maxn: 0, unit: 900.0 / (x.1 - x.0).max(1) as f32, moved: false });
        } else if has(&ev, 3) && has(&ab, 0) && has(&ab, 1) && (has(&key, 0x110) || has(&key, 0x14a)) {
            let (x, y) = (range(0), range(1)); if x.1 > x.0 && y.1 > y.0 { d.abs = Some((x.0, x.1, y.0, y.1)); }
        }
        if !has(&ev, 1) && !has(&ev, 2) && !has(&ev, 3) && !has(&ev, 5) { return None; }
        Some(d)
    }
    /// Err when the device has been unplugged.
    fn read(&mut self, out: &mut Vec<Ev>) -> Result<(), ()> {
        let mut b = [0u8; 24 * 64];
        loop {
            let n = unsafe { libc::read(self.f.as_raw_fd(), b.as_mut_ptr() as _, b.len()) };
            if n < 0 { return if std::io::Error::last_os_error().kind() == std::io::ErrorKind::WouldBlock { Ok(()) } else { Err(()) }; }
            if n == 0 { return Err(()); }
            for e in b[..n as usize].chunks_exact(24) {
                let (t, c, v) = (u16::from_ne_bytes([e[16], e[17]]), u16::from_ne_bytes([e[18], e[19]]) as u32, i32::from_ne_bytes(e[20..24].try_into().unwrap()));
                self.event(t, c, v, out);
            }
        }
    }
    fn event(&mut self, t: u16, c: u32, v: i32, out: &mut Vec<Ev>) {
        match (t, c) {
            (1, 0x110..=0x117) => { self.sync(out); out.push(Ev::Button(if self.pad.as_ref().is_some_and(|p| p.n >= 2) && c == 0x110 { 0x111 } else { c }, v != 0)) }
            (1, 0x14a) if self.pad.is_none() => { self.sync(out); out.push(Ev::Button(0x110, v != 0)) }
            (1, 0..=0xff) if v != 2 => out.push(Ev::Key(c, v != 0)),
            (2, 0) => { self.rel.0 += v as f32; self.moved = true }
            (2, 1) => { self.rel.1 += v as f32; self.moved = true }
            // the lid of a laptop, passed on like a key
            (5, 0) if v == 1 => out.push(Ev::Key(0x1ff, true)),
            (2, 8) if !self.hires => out.push(Ev::Scroll(0.0, -v as f32 * 15.0)),
            (2, 11) => out.push(Ev::Scroll(0.0, -v as f32 / 8.0)),
            (2, 6) => out.push(Ev::Scroll(v as f32 * 15.0, 0.0)),
            (3, 0) => { self.ax = v; self.moved = true }
            (3, 1) => { self.ay = v; self.moved = true }
            (3, _) => if let Some(p) = &mut self.pad {
                match c { 0x2f => p.slot = (v.max(0) as usize).min(4), 0x35 => p.fingers[p.slot].0 = v, 0x36 => p.fingers[p.slot].1 = v, 0x39 => p.fingers[p.slot].2 = v >= 0, _ => {} }
            },
            (0, 0) => { self.sync(out); self.pad_frame(out) }
            _ => {}
        }
    }
    fn sync(&mut self, out: &mut Vec<Ev>) {
        if !self.moved || self.pad.is_some() { return; }
        self.moved = false;
        if let Some((x0, x1, y0, y1)) = self.abs { out.push(Ev::Abs((self.ax - x0) as f32 / (x1 - x0) as f32, (self.ay - y0) as f32 / (y1 - y0) as f32)); }
        else { out.push(Ev::Rel(self.rel.0, self.rel.1)); self.rel = (0.0, 0.0); }
    }
    /// Touchpad gestures: one finger moves, two scroll, taps click (two-finger tap is a right click).
    fn pad_frame(&mut self, out: &mut Vec<Ev>) {
        let Some(p) = &mut self.pad else { return };
        let f: Vec<_> = p.fingers.iter().filter(|f| f.2).collect();
        let n = f.len();
        if n > 0 {
            let c = (f.iter().map(|f| f.0).sum::<i32>() / n as i32, f.iter().map(|f| f.1).sum::<i32>() / n as i32);
            if p.n == 0 { p.down = Some((Instant::now(), c.0, c.1)); p.maxn = 0; p.moved = false; }
            p.maxn = p.maxn.max(n);
            if n == p.n { if let Some(l) = p.last {
                let (dx, dy) = ((c.0 - l.0) as f32 * p.unit, (c.1 - l.1) as f32 * p.unit);
                if (dx, dy) != (0.0, 0.0) { out.push(if n == 1 { Ev::Rel(dx, dy) } else { Ev::Scroll(-dx * 0.8, -dy * 0.8) }); }
            } }
            if let Some((_, x, y)) = p.down { if ((c.0 - x).abs() + (c.1 - y).abs()) as f32 * p.unit > 12.0 && n == p.maxn { p.moved = true; } }
            p.last = Some(c);
        } else if p.n > 0 {
            if let Some((t, ..)) = p.down.take() { if t.elapsed() < Duration::from_millis(220) && !p.moved && p.maxn <= 2 { let b = if p.maxn == 2 { 0x111 } else { 0x110 }; out.push(Ev::Button(b, true)); out.push(Ev::Button(b, false)); } }
            p.last = None;
        }
        p.n = n;
    }
}

pub enum Out { Drm(Drm), Test { w: i32, h: i32 } }
pub struct Backend { pub out: Out, devs: HashMap<String, Dev>, notify: RawFd, stdin: Vec<u8>, tick: Instant }

impl Backend {
    pub fn new(mode: &str) -> Backend {
        if let Ok(s) = std::env::var("MERIDIAN_TEST") {
            let (w, h) = s.split_once('x').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?))).unwrap_or((1280, 800));
            unsafe { let f = libc::fcntl(0, libc::F_GETFL); libc::fcntl(0, libc::F_SETFL, f | libc::O_NONBLOCK); }
            return Backend { out: Out::Test { w, h }, devs: HashMap::new(), notify: -1, stdin: vec![], tick: Instant::now() };
        }
        let t = Instant::now();
        let d = loop {
            if let Some(d) = Drm::open(mode) { break d; }
            if t.elapsed() > Duration::from_secs(15) { eprintln!("no usable display found"); std::process::exit(1); }
            std::thread::sleep(Duration::from_millis(150));
        };
        let notify = unsafe { let n = libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC); libc::inotify_add_watch(n, b"/dev/input\0".as_ptr() as _, libc::IN_CREATE | libc::IN_ATTRIB); n };
        let mut b = Backend { out: Out::Drm(d), devs: HashMap::new(), notify, stdin: vec![], tick: Instant::now() };
        b.scan(); b
    }
    fn scan(&mut self) {
        for e in fs::read_dir("/dev/input").into_iter().flatten().flatten() {
            let p = e.path().to_string_lossy().into_owned();
            if p.contains("event") && !self.devs.contains_key(&p) { if let Some(d) = Dev::open(&p) { self.devs.insert(p, d); } }
        }
    }
    /// One line about the hardware in use, for the system log.
    pub fn describe(&self) -> String {
        let Out::Drm(d) = &self.out else { return "test display".into() };
        let mut name = [0u8; 32]; let mut v = [0u64; 8]; v[2] = 31; v[3] = name.as_mut_ptr() as u64; // struct drm_version
        unsafe { libc::ioctl(d.f.as_raw_fd(), 0xC040_6400u32 as _, v.as_mut_ptr()); }
        let mut inputs: Vec<String> = self.devs.keys().filter_map(|p| fs::read_to_string(format!("/sys/class/input/{}/device/name", p.rsplit('/').next()?)).ok()).map(|n| n.trim().to_string()).collect(); inputs.sort();
        format!("{}x{} with {}{}; input: {}", d.w, d.h, String::from_utf8_lossy(&name).trim_end_matches('\0'), if d.noflip { " (direct drawing)" } else { "" }, inputs.join(", "))
    }
    pub fn size(&self) -> (i32, i32) { match &self.out { Out::Drm(d) => (d.w, d.h), Out::Test { w, h } => (*w, *h) } }
    pub fn modes(&self) -> Vec<String> {
        match &self.out { Out::Drm(d) => { let mut v: Vec<String> = vec![]; for m in &d.modes { let s = format!("{}x{}", m.h[0], m.v[0]); if !v.contains(&s) { v.push(s) } } v } Out::Test { w, h } => vec![format!("{w}x{h}")] }
    }
    /// After sleep the screen has to be set up again.
    pub fn wake(&mut self) { if let Out::Drm(d) = &mut self.out { let m = format!("{}x{}", d.w, d.h); d.set_mode(&m); } }
    pub fn set_mode(&mut self, m: &str) { if let Out::Drm(d) = &mut self.out { if format!("{}x{}", d.w, d.h) != m { d.set_mode(m); } } }
    pub fn fds(&self) -> Vec<RawFd> {
        match &self.out { Out::Drm(d) => [d.f.as_raw_fd(), self.notify].into_iter().chain(self.devs.values().map(|d| d.f.as_raw_fd())).collect(), Out::Test { .. } => vec![0] }
    }
    pub fn ready(&self) -> bool { match &self.out { Out::Drm(d) => d.flipping.is_none_or(|t| t.elapsed() > Duration::from_millis(500)), Out::Test { .. } => self.tick.elapsed() > Duration::from_millis(8) } }
    pub fn present(&mut self, cv: &Canvas, dmg: &[IRect]) { match &mut self.out { Out::Drm(d) => d.present(cv, dmg), _ => self.tick = Instant::now() } }
    pub fn read(&mut self) -> Vec<Ev> {
        let mut out = vec![];
        let mut b = [0u8; 4096];
        match &mut self.out {
            Out::Drm(d) => {
                let mut p = libc::pollfd { fd: d.f.as_raw_fd(), events: libc::POLLIN, revents: 0 };
                if unsafe { libc::poll(&mut p, 1, 0) } > 0 && unsafe { libc::read(p.fd, b.as_mut_ptr() as _, b.len()) } > 0 { d.flipping = None; }
                if unsafe { libc::read(self.notify, b.as_mut_ptr() as _, b.len()) } > 0 { self.scan(); }
                self.devs.retain(|_, d| d.read(&mut out).is_ok());
            }
            Out::Test { .. } => {
                let n = unsafe { libc::read(0, b.as_mut_ptr() as _, b.len()) };
                if n == 0 { std::process::exit(0); }
                if n > 0 { self.stdin.extend(&b[..n as usize]); }
                while let Some(i) = self.stdin.iter().position(|c| *c == b'\n') { let l: Vec<u8> = self.stdin.drain(..=i).collect(); out.push(Ev::Test(String::from_utf8_lossy(&l).trim().into())); }
            }
        }
        out
    }
}
