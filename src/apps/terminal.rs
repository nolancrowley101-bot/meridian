//! Terminal emulator with tabs, scrollback, 24-bit color and mouse selection.
use crate::client::ui::HEADER;
use crate::client::{App, Kind, Ui};
use crate::gfx::*;
use crate::keys::{self, *};
use std::collections::VecDeque;
use std::os::fd::RawFd;
use std::os::unix::process::CommandExt;

#[derive(Clone, Copy, PartialEq)]
struct Cell { c: char, fg: u32, bg: u32, a: u8 } // colors: 0 = default, 1..=256 = palette + 1, 0xffRRGGBB = direct
const BLANK: Cell = Cell { c: ' ', fg: 0, bg: 0, a: 0 };
const BOLD: u8 = 1; const DIM: u8 = 2; const UNDER: u8 = 4; const INV: u8 = 8; const STRIKE: u8 = 16;

enum St { Text, Esc, Csi, Osc, Charset, Str }
pub struct Vt {
    pub w: usize, pub h: usize, grid: Vec<Vec<Cell>>, back: VecDeque<Vec<Cell>>, alt: Option<Vec<Vec<Cell>>>, cx: usize, cy: usize, wrap: bool, pen: Cell, saved: (usize, usize, Cell), top: usize, bot: usize,
    st: St, buf: String, utf: Vec<u8>, app_keys: bool, paste: bool, show: bool, title: String, reply: Vec<u8>, line_gfx: bool, autowrap: bool,
}
impl Vt {
    pub fn new(w: usize, h: usize) -> Vt { Vt { w, h, grid: vec![vec![BLANK; w]; h], back: VecDeque::new(), alt: None, cx: 0, cy: 0, wrap: false, pen: BLANK, saved: (0, 0, BLANK), top: 0, bot: h - 1, st: St::Text, buf: String::new(), utf: vec![], app_keys: false, paste: false, show: true, title: String::new(), reply: vec![], line_gfx: false, autowrap: true } }
    pub fn resize(&mut self, w: usize, h: usize) {
        if (w, h) == (self.w, self.h) || w < 2 || h < 1 { return; }
        while self.grid.len() > h { if self.cy + 1 < self.grid.len() { self.grid.pop(); } else { let l = self.grid.remove(0); if self.alt.is_none() { self.back.push_back(l); } self.cy -= 1; } }
        while self.grid.len() < h { if let Some(l) = self.back.pop_back().filter(|_| self.alt.is_none()) { self.grid.insert(0, l); self.cy += 1; } else { self.grid.push(vec![BLANK; w]); } }
        for l in self.grid.iter_mut().chain(self.alt.iter_mut().flatten()) { l.resize(w, BLANK); }
        if let Some(a) = &mut self.alt { a.resize(h, vec![BLANK; w]); }
        (self.w, self.h, self.top, self.bot) = (w, h, 0, h - 1); self.cx = self.cx.min(w - 1); self.cy = self.cy.min(h - 1); self.wrap = false;
    }
    fn blank(&self) -> Cell { Cell { bg: self.pen.bg, ..BLANK } }
    fn up(&mut self, n: usize) { for _ in 0..n.min(self.h) { let b = self.blank(); let l = std::mem::replace(&mut self.grid[self.top], vec![b; self.w]); if self.top == 0 && self.alt.is_none() { self.back.push_back(l); if self.back.len() > 10_000 { self.back.pop_front(); } } self.grid[self.top..=self.bot].rotate_left(1); } }
    fn dn(&mut self, n: usize) { for _ in 0..n.min(self.h) { self.grid[self.top..=self.bot].rotate_right(1); let b = self.blank(); self.grid[self.top] = vec![b; self.w]; } }
    fn lf(&mut self) { if self.cy == self.bot { self.up(1) } else if self.cy + 1 < self.h { self.cy += 1 } self.wrap = false; }
    fn put(&mut self, c: char) {
        let c = if self.line_gfx { match c { 'q' => '─', 'x' => '│', 'l' => '┌', 'k' => '┐', 'm' => '└', 'j' => '┘', 't' => '├', 'u' => '┤', 'w' => '┬', 'v' => '┴', 'n' => '┼', 'a' => '▒', _ => c } } else { c };
        if self.wrap && self.autowrap { self.cx = 0; self.lf(); } self.wrap = false; self.grid[self.cy][self.cx] = Cell { c, ..self.pen }; if self.cx + 1 < self.w { self.cx += 1 } else { self.wrap = true }
    }
    pub fn feed(&mut self, d: &[u8]) {
        for &b in d {
            if b >= 0x80 || !self.utf.is_empty() {
                if b < 0x80 { self.utf.clear(); } else {
                    self.utf.push(b);
                    match std::str::from_utf8(&self.utf) { Ok(s) => { let c = s.chars().next().unwrap(); self.utf.clear(); match self.st { St::Text => self.put(c), St::Osc => self.buf.push(c), _ => {} } } Err(e) if e.error_len().is_some() || self.utf.len() > 4 => { self.utf.clear(); self.put('?') } _ => {} } continue;
                }
            }
            match self.st {
                St::Text => match b { 0x1b => self.st = St::Esc, b'\r' => { self.cx = 0; self.wrap = false } b'\n' | 11 | 12 => self.lf(), 8 => { self.cx = self.cx.saturating_sub(1); self.wrap = false } b'\t' => self.cx = ((self.cx / 8 + 1) * 8).min(self.w - 1), 32..=126 => self.put(b as char), _ => {} },
                St::Esc => { self.st = St::Text; match b { b'[' => { self.buf.clear(); self.st = St::Csi } b']' => { self.buf.clear(); self.st = St::Osc } b'P' | b'_' | b'^' => self.st = St::Str, b'(' | b')' | b'*' | b'+' => { self.buf = (b as char).into(); self.st = St::Charset } b'7' => self.saved = (self.cx, self.cy, self.pen), b'8' => self.restore(), b'D' => self.lf(), b'E' => { self.cx = 0; self.lf() } b'M' => if self.cy == self.top { self.dn(1) } else { self.cy = self.cy.saturating_sub(1) }, b'c' => { let (w, h) = (self.w, self.h); *self = Vt::new(w, h) } _ => {} } }
                St::Charset => { if self.buf == "(" { self.line_gfx = b == b'0'; } self.st = St::Text }
                St::Csi => if (0x40..=0x7e).contains(&b) { self.st = St::Text; let p = std::mem::take(&mut self.buf); self.csi(&p, b) } else if b == 0x1b { self.st = St::Esc } else if self.buf.len() < 200 { self.buf.push(b as char) },
                St::Osc => if b == 7 || b == 0x1b { self.st = if b == 7 { St::Text } else { St::Str }; if let Some((k, v)) = self.buf.split_once(';') { if k == "0" || k == "2" { self.title = v.chars().take(200).collect(); } } } else if self.buf.len() < 4096 { self.buf.push(b as char) },
                St::Str => if b == b'\\' || b == 7 { self.st = St::Text },
            }
        }
    }
    fn restore(&mut self) { (self.cx, self.cy, self.pen) = self.saved; self.cx = self.cx.min(self.w - 1); self.cy = self.cy.min(self.h - 1); self.wrap = false; }
    fn csi(&mut self, p: &str, f: u8) {
        let pr = p.starts_with(['?', '>', '=']); let q = p.trim_start_matches(['?', '>', '=']); let v: Vec<usize> = q.split([';', ':']).map(|s| s.parse().unwrap_or(0).min(9999)).collect(); let n = v[0].max(1); let g = |i: usize| v.get(i).copied().unwrap_or(0); let b = self.blank(); let (w, h) = (self.w, self.h);
        if !matches!(f, b'm' | b'h' | b'l' | b'n') { self.wrap = false; }
        match f {
            b'A' => self.cy = self.cy.saturating_sub(n).max(if self.cy >= self.top { self.top } else { 0 }), b'B' | b'e' => self.cy = (self.cy + n).min(if self.cy <= self.bot { self.bot } else { h - 1 }), b'C' | b'a' => self.cx = (self.cx + n).min(w - 1), b'D' => self.cx = self.cx.saturating_sub(n),
            b'E' => { self.cx = 0; self.cy = (self.cy + n).min(h - 1) } b'F' => { self.cx = 0; self.cy = self.cy.saturating_sub(n) } b'G' | b'`' => self.cx = (n - 1).min(w - 1), b'd' => self.cy = (n - 1).min(h - 1), b'H' | b'f' => { self.cy = (n - 1).min(h - 1); self.cx = g(1).max(1).min(w) - 1 }
            b'J' => { let (a, z) = match g(0) { 0 => { self.grid[self.cy][self.cx..].fill(b); (self.cy + 1, h) } 1 => { let c = self.cx; self.grid[self.cy][..=c].fill(b); (0, self.cy) } 3 => { self.back.clear(); (0, 0) } _ => (0, h) }; for l in &mut self.grid[a..z.max(a)] { l.fill(b) } }
            b'K' => { let c = self.cx; let l = &mut self.grid[self.cy]; match g(0) { 0 => l[c..].fill(b), 1 => l[..=c].fill(b), _ => l.fill(b) } }
            b'L' if (self.top..=self.bot).contains(&self.cy) => { let t = std::mem::replace(&mut self.top, self.cy); self.dn(n); self.top = t } b'M' if (self.top..=self.bot).contains(&self.cy) => { let y = self.cy; for _ in 0..n.min(self.bot - y + 1) { self.grid[y..=self.bot].rotate_left(1); let z = self.bot; self.grid[z] = vec![b; w]; } }
            b'P' => { let c = self.cx; let l = &mut self.grid[self.cy]; let n = n.min(w - c); l[c..].rotate_left(n); l[w - n..].fill(b) } b'@' => { let c = self.cx; let l = &mut self.grid[self.cy]; let n = n.min(w - c); l[c..].rotate_right(n); l[c..c + n].fill(b) } b'X' => { let c = self.cx; self.grid[self.cy][c..(c + n).min(w)].fill(b) }
            b'S' if !pr => self.up(n), b'T' if !pr => self.dn(n), b'r' if !pr => { let (t, z) = (n - 1, if g(1) == 0 { h } else { g(1).min(h) }); if t + 1 < z { (self.top, self.bot, self.cx, self.cy) = (t, z - 1, 0, 0) } }
            b's' if !pr => self.saved = (self.cx, self.cy, self.pen), b'u' if !pr => self.restore(),
            b'n' => if g(0) == 6 { self.reply.extend(format!("\x1b[{};{}R", self.cy + 1, self.cx + 1).bytes()) } else if g(0) == 5 { self.reply.extend(b"\x1b[0n") }, b'c' if !p.starts_with('=') => self.reply.extend(if p.starts_with('>') { &b"\x1b[>0;1;0c"[..] } else { &b"\x1b[?62;22c"[..] }),
            b'h' | b'l' if p.starts_with('?') => for m in v { let on = f == b'h'; match m {
                1 => self.app_keys = on, 7 => self.autowrap = on, 25 => self.show = on, 2004 => self.paste = on,
                47 | 1047 | 1049 => if on && self.alt.is_none() { if m == 1049 { self.saved = (self.cx, self.cy, self.pen) } self.alt = Some(std::mem::replace(&mut self.grid, vec![vec![BLANK; w]; h])) } else if !on { if let Some(g) = self.alt.take() { self.grid = g; (self.top, self.bot) = (0, h - 1); if m == 1049 { self.restore() } } }, _ => {} } },
            b'm' if !pr => self.sgr(&v), _ => {}
        }
    }
    fn sgr(&mut self, v: &[usize]) {
        let mut i = 0;
        while i < v.len() {
            let p = &mut self.pen;
            match v[i] { 0 => *p = BLANK, 1 => p.a |= BOLD, 2 => p.a |= DIM, 4 => p.a |= UNDER, 7 => p.a |= INV, 9 => p.a |= STRIKE, 22 => p.a &= !(BOLD | DIM), 24 => p.a &= !UNDER, 27 => p.a &= !INV, 29 => p.a &= !STRIKE, n @ 30..=37 => p.fg = n as u32 - 29, n @ 90..=97 => p.fg = n as u32 - 81, 39 => p.fg = 0, n @ 40..=47 => p.bg = n as u32 - 39, n @ 100..=107 => p.bg = n as u32 - 91, 49 => p.bg = 0,
                n @ (38 | 48) => { let c = if v.get(i + 1) == Some(&5) { i += 2; v.get(i).map_or(0, |c| (*c as u32 & 255) + 1) } else if v.get(i + 1) == Some(&2) { let g = |k: usize| (v.get(i + k).copied().unwrap_or(0) as u32).min(255); let c = rgb(g(2) << 16 | g(3) << 8 | g(4)); i += 4; c } else { 0 }; if n == 38 { p.fg = c } else { p.bg = c } } _ => {} }
            i += 1;
        }
    }
    pub fn line_text(&self, y: usize) -> String { let l = if y < self.back.len() { &self.back[y] } else { &self.grid[y - self.back.len()] }; l.iter().map(|c| c.c).collect() }
}

struct Tab { vt: Vt, fd: RawFd, pid: i32, off: f32, sel: Option<((usize, usize), (usize, usize))>, dead: bool }
impl Tab {
    fn new(cmd: &str) -> Tab {
        let (mut m, mut s) = (-1, -1); let ws = libc::winsize { ws_row: 24, ws_col: 80, ws_xpixel: 0, ws_ypixel: 0 };
        unsafe { libc::openpty(&mut m, &mut s, std::ptr::null_mut(), std::ptr::null_mut(), &ws as *const _ as _); libc::fcntl(m, libc::F_SETFD, libc::FD_CLOEXEC); let f = libc::fcntl(m, libc::F_GETFL); libc::fcntl(m, libc::F_SETFL, f | libc::O_NONBLOCK); }
        let sh = std::env::var("SHELL").unwrap_or("/bin/sh".into()); let mut c = std::process::Command::new(&sh); c.arg("-l").env("TERM", "xterm-256color").env("COLORTERM", "truecolor").current_dir(crate::config::home());
        let instead = cmd.starts_with("exec "); if instead { c.args(["-c", cmd]); } // it takes the place of the shell, so there is nothing to type into one
        unsafe { c.pre_exec(move || { libc::setsid(); libc::ioctl(s, libc::TIOCSCTTY as _, 0); for i in 0..3 { libc::dup2(s, i); } if s > 2 { libc::close(s); } Ok(()) }); }
        let mut vt = Vt::new(80, 24); let pid = match c.spawn() { Ok(c) => c.id() as i32, Err(e) => { vt.feed(format!("Could not start {sh}: {e}").as_bytes()); 0 } };
        unsafe { libc::close(s); } let t = Tab { vt, fd: m, pid, off: 0.0, sel: None, dead: false }; if !cmd.is_empty() && !instead { t.write(format!("{cmd}\n").as_bytes()); } t
    }
    fn write(&self, mut d: &[u8]) { while !d.is_empty() { let n = unsafe { libc::write(self.fd, d.as_ptr() as _, d.len()) }; if n > 0 { d = &d[n as usize..]; } else { let mut p = libc::pollfd { fd: self.fd, events: libc::POLLOUT, revents: 0 }; if std::io::Error::last_os_error().kind() != std::io::ErrorKind::WouldBlock || unsafe { libc::poll(&mut p, 1, 500) } <= 0 { return; } } } }
    fn range(&self) -> Option<((usize, usize), (usize, usize))> { self.sel.filter(|s| s.0 != s.1).map(|(a, b)| if a <= b { (a, b) } else { (b, a) }) }
    fn selected(&self) -> String { let Some((a, b)) = self.range() else { return String::new() }; let n = self.vt.back.len() + self.vt.h; (a.0..=b.0.min(n - 1)).map(|y| { let l: Vec<char> = self.vt.line_text(y).chars().collect(); let s = if y == a.0 { a.1 } else { 0 }.min(l.len()); let e = if y == b.0 { b.1 } else { l.len() }.min(l.len()).max(s); l[s..e].iter().collect::<String>().trim_end().to_string() }).collect::<Vec<_>>().join("\n") }
}
pub struct Terminal { tabs: Vec<Tab>, cur: usize, ep: RawFd, size: f32 }
impl Terminal {
    pub fn new(cmd: &str) -> Terminal { let ep = unsafe { libc::epoll_create1(libc::EPOLL_CLOEXEC) }; let mut t = Terminal { tabs: vec![], cur: 0, ep, size: 13.5 }; t.open(cmd); t }
    fn open(&mut self, cmd: &str) { let t = Tab::new(cmd); let mut e = libc::epoll_event { events: libc::EPOLLIN as u32, u64: 0 }; unsafe { libc::epoll_ctl(self.ep, libc::EPOLL_CTL_ADD, t.fd, &mut e); } self.tabs.push(t); self.cur = self.tabs.len() - 1; }
    fn close(&mut self, i: usize) { let t = self.tabs.remove(i); unsafe { libc::close(t.fd); if t.pid > 0 { libc::kill(-t.pid, libc::SIGHUP); libc::waitpid(t.pid, std::ptr::null_mut(), libc::WNOHANG); } } if self.tabs.is_empty() { std::process::exit(0); } if self.cur >= i && self.cur > 0 { self.cur -= 1; } }
}
fn palette(i: u32, dark: bool) -> Color {
    const D: [u32; 16] = [0x2a2e37, 0xf0665c, 0x4fc67f, 0xe5b84b, 0x5b9bff, 0xb98aff, 0x3fc3d0, 0xd5dae3, 0x6d7584, 0xff877e, 0x74dd9c, 0xf6cf70, 0x85b5ff, 0xcfabff, 0x6ddbe5, 0xffffff];
    const L: [u32; 16] = [0x1b1e24, 0xc4382d, 0x1a8a4c, 0x9a6b00, 0x2563d6, 0x7c3fd0, 0x0b7f8e, 0x5a6372, 0x7a8292, 0xd94a3e, 0x229a58, 0xb07d08, 0x3b78ea, 0x9156e2, 0x1594a5, 0x1b1e24];
    match i { 0..=15 => rgb(if dark { D } else { L }[i as usize]), 16..=231 => { let i = i - 16; let f = |v: u32| if v == 0 { 0 } else { 55 + v * 40 }; rgb(f(i / 36) << 16 | f(i / 6 % 6) << 8 | f(i % 6)) } _ => { let v = 8 + (i - 232) * 10; rgb(v << 16 | v << 8 | v) } }
}
/// Line-drawing and block characters are drawn directly so they always join up.
fn special(cv: &mut Canvas, c: char, r: Rect, col: Color) -> bool {
    let (cx, cy) = (r.x + (r.w / 2.0).floor(), r.y + (r.h / 2.0).floor());
    let arms = match c { '─' | '━' | '═' => 3, '│' | '┃' | '║' => 12, '┌' | '╭' | '╔' | '┏' => 10, '┐' | '╮' | '╗' | '┓' => 9, '└' | '╰' | '╚' | '┗' => 6, '┘' | '╯' | '╝' | '┛' => 5, '├' | '╠' | '┣' => 14, '┤' | '╣' | '┫' => 13, '┬' | '╦' | '┳' => 11, '┴' | '╩' | '┻' => 7, '┼' | '╬' | '╋' => 15, _ => 0 }; // left 1, right 2, up 4, down 8
    if arms != 0 { let t = if "━┃┏┓┗┛┣┫┳┻╋═║╔╗╚╝╠╣╦╩╬".contains(c) { 2.0 } else { 1.0 }; if arms & 1 != 0 { cv.fill(rect(r.x, cy, cx - r.x + t, t), col) } if arms & 2 != 0 { cv.fill(rect(cx, cy, r.right() - cx, t), col) } if arms & 4 != 0 { cv.fill(rect(cx, r.y, t, cy - r.y + t), col) } if arms & 8 != 0 { cv.fill(rect(cx, cy, t, r.bottom() - cy), col) } return true; }
    let u = c as u32; let f = match c { '█' => r, '▀' => rect(r.x, r.y, r.w, r.h / 2.0), '▌' => rect(r.x, r.y, r.w / 2.0, r.h), '▐' => rect(r.x + r.w / 2.0, r.y, r.w / 2.0, r.h), '░' | '▒' | '▓' => { cv.fill(r, alpha(col, (u - 0x2590) as f32 * 0.25)); return true } '▁'..='▇' => { let h = r.h * (u - 0x2580) as f32 / 8.0; rect(r.x, r.bottom() - h, r.w, h) } '▉'..='▏' => rect(r.x, r.y, r.w * (0x2590 - u) as f32 / 8.0, r.h), _ => return false };
    cv.fill(f, col); true
}
/// Is a program reading a line that it does not show, such as a password?
fn quiet(fd: i32) -> bool { let mut m: libc::termios = unsafe { std::mem::zeroed() }; let ok = unsafe { libc::tcgetattr(fd, &mut m) } == 0; ok && m.c_lflag & libc::ICANON != 0 && m.c_lflag & libc::ECHO == 0 }

impl App for Terminal {
    fn title(&self) -> String { let t = &self.tabs[self.cur].vt.title; if t.is_empty() { "Terminal".into() } else { t.clone() } }
    fn raw_keys(&self) -> bool { true }
    fn fd(&self) -> Option<RawFd> { Some(self.ep) }
    fn menus(&self) -> String { "Shell\n\tNew Tab|ctrl+shift+t|tab\n\tNew Window|ctrl+shift+n|win\n\t-\n\tClose Tab|ctrl+shift+w|close\nEdit\n\tCopy|ctrl+shift+c|copy\n\tPaste|ctrl+shift+v|paste\n\t-\n\tClear|ctrl+shift+k|clear\nView\n\tLarger Text|ctrl+shift+=|big\n\tSmaller Text|ctrl+shift+-|small\n".into() }
    fn menu(&mut self, id: &str, ui: &mut Ui) {
        let c = self.cur;
        match id { "tab" => self.open(""), "win" => ui.command("launch terminal"), "close" => self.close(c), "copy" => { let s = self.tabs[c].selected(); if !s.is_empty() { ui.copy(&s) } } "clear" => { let t = &mut self.tabs[c]; t.vt.back.clear(); t.write(&[12]) } "big" => self.size = (self.size + 1.0).min(28.0), "small" => self.size = (self.size - 1.0).max(8.0),
            "paste" => { let t = &mut self.tabs[c]; let s = ui.clip.replace('\n', "\r").replace('\x1b', ""); t.off = 0.0; if t.vt.paste { t.write(format!("\x1b[200~{s}\x1b[201~").as_bytes()) } else { t.write(s.as_bytes()) } } _ => {} }
    }
    fn readable(&mut self) {
        let mut b = vec![0u8; 65536];
        for t in &mut self.tabs { for _ in 0..8 { let n = unsafe { libc::read(t.fd, b.as_mut_ptr() as _, b.len()) }; if n > 0 { let old = t.vt.back.len(); t.vt.feed(&b[..n as usize]); if t.off > 0.0 { t.off += (t.vt.back.len() - old.min(t.vt.back.len())) as f32; } if !t.vt.reply.is_empty() { let r = std::mem::take(&mut t.vt.reply); t.write(&r); } } else { if n == 0 || std::io::Error::last_os_error().kind() != std::io::ErrorKind::WouldBlock { t.dead = true; } break; } } }
        while let Some(i) = self.tabs.iter().position(|t| t.dead) { self.close(i); }
    }
    fn frame(&mut self, ui: &mut Ui) {
        let t = ui.t.clone(); let bg = if t.dark { rgb(0x16181d) } else { rgb(0xfcfcfd) }; let fgd = if t.dark { rgb(0xdfe3ea) } else { rgb(0x23272f) }; ui.cv.clear(bg);
        // a program that asks for a password turns off the echo; whoever writes down what is typed has to know
        if ui.describe && self.tabs.get(self.cur).is_some_and(|t| quiet(t.fd)) { ui.note(rect(0.0, HEADER, ui.w, ui.h - HEADER), "password, active", ""); }
        // header doubles as the tab strip
        let (l, r) = ui.insets(); let head = rect(0.0, 0.0, ui.w, HEADER); ui.cv.fill(head, t.side); let mut close = None; let n = self.tabs.len();
        if n == 1 { let s = self.title(); ui.cv.text_in(rect(l.max(r) + 40.0, 0.0, ui.w - 2.0 * l.max(r) - 80.0, HEADER), Align::Center, 13.0, Weight::Medium, t.dim, &s); }
        else { let w = ((ui.w - l - r - 52.0) / n as f32).min(200.0); for i in 0..n { let q = rect(l + 6.0 + i as f32 * w, 7.0, w - 4.0, 30.0); let x = rect(q.right() - 26.0, q.y + 4.0, 22.0, 22.0); if ui.icon_btn(x, "close", false, true) { close = Some(i); } let h = ui.hit(900 + i as u64, rect(q.x, q.y, q.w - 28.0, q.h), false); if h.clicked { self.cur = i; } if i == self.cur { ui.cv.rrect(q, 8.0, t.press) } else if h.hot { ui.cv.rrect(q, 8.0, t.hover) } let s = if self.tabs[i].vt.title.is_empty() { format!("Shell {}", i + 1) } else { self.tabs[i].vt.title.clone() }; ui.cv.text_in(rect(q.x + 12.0, q.y, q.w - 40.0, q.h), Align::Left, 13.0, Weight::Medium, if i == self.cur { t.text } else { t.dim }, &s); crate::gfx::icons::icon(&mut ui.cv, "close", x.cx(), x.cy(), 13.0, t.dim); } }
        if ui.icon_btn(rect(ui.w - r - 38.0, 8.0, 28.0, 28.0), "plus", false, true) { self.open(""); } ui.header(head); if let Some(i) = close { self.close(i); }
        let _ = Kind::Plain;
        let sz = self.size; let cw = font::mono_advance(sz); let ch = (sz * 1.38).round(); let area = rect(10.0, HEADER + 6.0, ui.w - 20.0, ui.h - HEADER - 12.0); let (cols, rows) = (((area.w / cw) as usize).max(2), ((area.h / ch) as usize).max(1)); let tab = &mut self.tabs[self.cur];
        if (cols, rows) != (tab.vt.w, tab.vt.h) { tab.vt.resize(cols, rows); let ws = libc::winsize { ws_row: rows as _, ws_col: cols as _, ws_xpixel: 0, ws_ypixel: 0 }; unsafe { libc::ioctl(tab.fd, libc::TIOCSWINSZ as _, &ws); } }
        for k in std::mem::take(&mut ui.keys) {
            let ctrl = k.mods & CTRL != 0; let alt = k.mods & ALT != 0; let sh = k.mods & SHIFT != 0;
            if sh && (k.code == PGUP || k.code == PGDN) { let d = rows as f32 - 1.0; tab.off += if k.code == PGUP { d } else { -d }; continue; }
            let m = 1 + sh as u32 + 2 * alt as u32 + 4 * ctrl as u32; let cur = |c: char, app: bool| if m > 1 { format!("\x1b[1;{m}{c}") } else if app { format!("\x1bO{c}") } else { format!("\x1b[{c}") }; let til = |n: u32| if m > 1 { format!("\x1b[{n};{m}~") } else { format!("\x1b[{n}~") }; let ap = tab.vt.app_keys;
            let s = match k.code { ENTER | KPENTER => "\r".into(), BACKSPACE => if ctrl { "\x08".into() } else { "\x7f".into() }, TAB => if sh { "\x1b[Z".into() } else { "\t".into() }, ESC => "\x1b".into(), UP => cur('A', ap), DOWN => cur('B', ap), RIGHT => cur('C', ap), LEFT => cur('D', ap), HOME => cur('H', ap), END => cur('F', ap), INSERT => til(2), DELETE => til(3), PGUP => til(5), PGDN => til(6), 59..=62 => format!("\x1bO{}", (b'P' + (k.code - 59) as u8) as char), 63 => til(15), 64..=68 => til(k.code - 64 + 17), 87 => til(23), 88 => til(24),
                _ => match k.ch { Some(c) if ctrl => match c.to_ascii_lowercase() { c @ 'a'..='z' => ((c as u8 - 96) as char).to_string(), ' ' | '@' | '2' => "\0".into(), '[' => "\x1b".into(), '\\' => "\x1c".into(), ']' => "\x1d".into(), '/' | '_' => "\x1f".into(), _ => continue }, Some(c) => c.to_string(), None => continue } };
            tab.off = 0.0; tab.sel = None; tab.write(if alt && !s.starts_with('\x1b') { format!("\x1b{s}") } else { s }.as_bytes());
        }
        let _ = keys::SUPER;
        if ui.over(area.inset(-6.0)) { ui.cursor = 9; if ui.wheel != 0.0 { if tab.vt.alt.is_some() { let s = if ui.wheel < 0.0 { "\x1b[A" } else { "\x1b[B" }; tab.write(s.repeat((ui.wheel.abs() / 5.0).ceil().min(9.0) as usize).as_bytes()); } else { tab.off -= ui.wheel / 5.0; } } }
        tab.off = tab.off.clamp(0.0, if tab.vt.alt.is_some() { 0.0 } else { tab.vt.back.len() as f32 }); let first = tab.vt.back.len() - tab.off as usize;
        let at = ((((ui.mouse.1 - area.y) / ch).clamp(0.0, rows as f32 - 1.0) as usize) + first, (((ui.mouse.0 - area.x) / cw + 0.5).clamp(0.0, cols as f32)) as usize);
        let h = ui.hit(5, rect(0.0, HEADER, ui.w, ui.h - HEADER), false);
        if ui.pressed && h.hot { tab.sel = Some((at, at)); if ui.dbl { let l: Vec<char> = tab.vt.line_text(at.0).chars().collect(); let w = |c: char| c.is_alphanumeric() || "_-./~:@".contains(c); let i = at.1.min(l.len() - 1); let (mut a, mut b) = (i, i); while a > 0 && w(l[a - 1]) { a -= 1 } while b < l.len() && w(l[b]) { b += 1 } tab.sel = Some(((at.0, a), (at.0, b))); } } else if h.held && ui.down && !ui.dbl { if let Some(s) = &mut tab.sel { if s.1 != at { s.1 = at; } } }
        let sel = tab.range(); let vt = &tab.vt;
        for y in 0..rows {
            let ly = first + y; let line: &[Cell] = if ly < vt.back.len() { &vt.back[ly] } else { &vt.grid[ly - vt.back.len()] }; let py = area.y + y as f32 * ch;
            let look = |c: &Cell, x: usize| { let q = |v: u32, d: Color| if v == 0 { d } else if v <= 256 { palette(v - 1, t.dark) } else { v }; let (mut f, mut b) = (q(if c.a & BOLD != 0 && (1..=8).contains(&c.fg) { c.fg + 8 } else { c.fg }, fgd), q(c.bg, 0)); if c.a & INV != 0 { (f, b) = (if b == 0 { bg } else { b }, f); } if c.a & DIM != 0 { f = mix(f, bg, 0.45); } if sel.is_some_and(|(a, z)| (ly, x) >= a && (ly, x) < z) { b = mix(bg, t.accent, 0.42); } (f, b, c.a & (BOLD | UNDER | STRIKE)) };
            let mut x = 0;
            while x < cols.min(line.len()) {
                let s = look(&line[x], x); let mut e = x + 1; while e < cols.min(line.len()) && look(&line[e], e) == s { e += 1; }
                let (px, pw) = (area.x + x as f32 * cw, (e - x) as f32 * cw); if s.1 != 0 { ui.cv.fill(rect(px.floor(), py, (px + pw).ceil() - px.floor(), ch), s.1); }
                let w = if s.2 & BOLD != 0 { Weight::MonoBold } else { Weight::Mono };
                for (i, c) in line[x..e].iter().enumerate() { if c.c == ' ' { continue; } let gx = px + i as f32 * cw; if c.c >= '\u{2500}' && c.c < '\u{25a0}' && special(&mut ui.cv, c.c, rect(gx.round(), py, (gx + cw).round() - gx.round(), ch), s.0) { continue; } let mut b = [0; 4]; ui.cv.text(gx, py + (ch - font::line_h(sz)) / 2.0, sz, w, s.0, c.c.encode_utf8(&mut b)); }
                if s.2 & UNDER != 0 { ui.cv.fill(rect(px, py + ch - 2.0, pw, 1.0), s.0); } if s.2 & STRIKE != 0 { ui.cv.fill(rect(px, py + ch / 2.0, pw, 1.0), s.0); } x = e;
            }
        }
        if vt.show && tab.off < 1.0 { let r = rect((area.x + vt.cx as f32 * cw).round(), area.y + vt.cy as f32 * ch, cw.ceil(), ch); if ui.active { ui.cv.rrect(r, 1.5, t.accent); let c = vt.grid[vt.cy][vt.cx].c; let mut b = [0; 4]; if c != ' ' { ui.cv.text(area.x + vt.cx as f32 * cw, r.y + (ch - font::line_h(sz)) / 2.0, sz, Weight::Mono, t.on_accent, c.encode_utf8(&mut b)); } } else { ui.cv.stroke_rrect(r, 1.5, 1.0, t.dim); } }
        if tab.off > 0.0 { let n = vt.back.len() as f32 + rows as f32; let th = (area.h * rows as f32 / n).max(24.0); ui.cv.rrect(rect(ui.w - 8.0, area.y + (area.h - th) * (first as f32 / vt.back.len() as f32), 4.0, th), 2.0, alpha(t.text, 0.3)); }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn row(v: &Vt, y: usize) -> String { v.line_text(v.back.len() + y).trim_end().into() }
    #[test]
    fn text_wrap_scroll() { let mut v = Vt::new(5, 3); v.feed(b"abcdefg\r\n1\r\n2\r\n3"); assert_eq!((row(&v, 0), row(&v, 1), row(&v, 2)), ("1".into(), "2".into(), "3".into())); assert_eq!(v.back.len(), 2); assert_eq!(v.line_text(0), "abcde"); }
    #[test]
    fn cursor_erase_color() { let mut v = Vt::new(10, 4); v.feed(b"hello\x1b[1;2HX\x1b[K\x1b[3;1H\x1b[1;38;2;1;2;3mZ\x1b[0m\x1b[6n"); assert_eq!(row(&v, 0), "hX"); assert_eq!(v.grid[2][0].fg, 0xff010203); assert_eq!(v.reply, b"\x1b[3;2R"); }
    #[test]
    fn alt_screen_and_regions() { let mut v = Vt::new(6, 4); v.feed(b"main\x1b[?1049h\x1b[2Jalt\x1b[?1049l"); assert_eq!(row(&v, 0), "main"); v.feed(b"\x1b[2;3r\x1b[2;1HA\r\nB\r\nC"); assert_eq!((row(&v, 0), row(&v, 1), row(&v, 2)), ("main".into(), "B".into(), "C".into())); }
    #[test]
    fn survives_noise_and_resizes() { let mut v = Vt::new(20, 6); let mut s = 1u32; for i in 0..4000 { let d: Vec<u8> = (0..32).map(|_| { s = s.wrapping_mul(1664525).wrapping_add(1013904223); if s >> 28 == 0 { 0x1b } else if s >> 28 == 1 { b'[' } else { (s >> 20) as u8 } }).collect(); v.feed(&d); if i % 7 == 0 { v.resize(2 + (s as usize >> 9) % 60, 1 + (s as usize >> 17) % 30); } } }
    #[test]
    fn utf8_split() { let mut v = Vt::new(8, 2); let b = "é─".as_bytes(); for x in b { v.feed(&[*x]); } assert_eq!(row(&v, 0), "é─"); }
}
