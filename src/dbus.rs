//! A small D-Bus client, for talking to the Bluetooth service. Calls, replies, signals, and answering calls made to us.
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
pub enum V { Byte(u8), Bool(bool), I16(i16), U16(u16), I32(i32), U32(u32), I64(i64), U64(u64), F64(f64), Str(String), Path(String), Sig(String), Arr(String, Vec<V>), Struct(Vec<V>), Pair(Box<V>, Box<V>), Var(Box<V>) }
impl V {
    pub fn sig(&self) -> String { match self { V::Byte(_) => "y".into(), V::Bool(_) => "b".into(), V::I16(_) => "n".into(), V::U16(_) => "q".into(), V::I32(_) => "i".into(), V::U32(_) => "u".into(), V::I64(_) => "x".into(), V::U64(_) => "t".into(), V::F64(_) => "d".into(), V::Str(_) => "s".into(), V::Path(_) => "o".into(), V::Sig(_) => "g".into(), V::Arr(s, _) => format!("a{s}"), V::Struct(v) => format!("({})", v.iter().map(|x| x.sig()).collect::<String>()), V::Pair(a, b) => format!("{{{}{}}}", a.sig(), b.sig()), V::Var(_) => "v".into() } }
    pub fn str(&self) -> &str { match self { V::Str(s) | V::Path(s) | V::Sig(s) => s, V::Var(v) => v.str(), _ => "" } }
    pub fn on(&self) -> bool { match self { V::Bool(b) => *b, V::Var(v) => v.on(), _ => false } }
    pub fn num(&self) -> i64 { match self { V::Byte(n) => *n as i64, V::I16(n) => *n as i64, V::U16(n) => *n as i64, V::I32(n) => *n as i64, V::U32(n) => *n as i64, V::I64(n) => *n, V::U64(n) => *n as i64, V::Var(v) => v.num(), _ => 0 } }
    pub fn all(&self) -> &[V] { match self { V::Arr(_, v) | V::Struct(v) => v, V::Var(v) => v.all(), _ => &[] } }
    /// Look something up in a dictionary.
    pub fn get(&self, k: &str) -> Option<&V> { self.all().iter().find_map(|e| if let V::Pair(a, b) = e { (a.str() == k).then(|| if let V::Var(v) = &**b { &**v } else { &**b }) } else { None }) }
}
impl From<&str> for V { fn from(s: &str) -> V { V::Str(s.into()) } }
impl From<bool> for V { fn from(b: bool) -> V { V::Bool(b) } }

fn align(s: u8) -> usize { match s { b'y' | b'g' | b'v' => 1, b'n' | b'q' => 2, b'b' | b'i' | b'u' | b's' | b'o' | b'a' => 4, _ => 8 } }
fn pad(b: &mut Vec<u8>, n: usize) { while b.len() % n != 0 { b.push(0); } }
fn put(b: &mut Vec<u8>, v: &V) {
    pad(b, align(v.sig().as_bytes()[0]));
    match v {
        V::Byte(n) => b.push(*n), V::Bool(x) => b.extend((*x as u32).to_le_bytes()), V::I16(n) => b.extend(n.to_le_bytes()), V::U16(n) => b.extend(n.to_le_bytes()), V::I32(n) => b.extend(n.to_le_bytes()), V::U32(n) => b.extend(n.to_le_bytes()), V::I64(n) => b.extend(n.to_le_bytes()), V::U64(n) => b.extend(n.to_le_bytes()), V::F64(n) => b.extend(n.to_le_bytes()),
        V::Str(s) | V::Path(s) => { b.extend((s.len() as u32).to_le_bytes()); b.extend(s.as_bytes()); b.push(0); } V::Sig(s) => { b.push(s.len() as u8); b.extend(s.as_bytes()); b.push(0); }
        V::Arr(s, v) => { let at = b.len(); b.extend([0; 4]); pad(b, align(s.as_bytes()[0])); let from = b.len(); for x in v { put(b, x); } let n = (b.len() - from) as u32; b[at..at + 4].copy_from_slice(&n.to_le_bytes()); }
        V::Struct(v) => for x in v { put(b, x); }, V::Pair(a, x) => { put(b, a); put(b, x); } V::Var(x) => { put(b, &V::Sig(x.sig())); put(b, x); }
    }
}
/// The first complete type in a signature.
fn first(s: &str) -> Option<usize> { if !s.is_ascii() { return None; } let b = s.as_bytes(); match b.first()? { b'a' => first(&s[1..]).map(|n| n + 1), b'(' | b'{' => { let mut d = 0; for (i, c) in b.iter().enumerate() { match c { b'(' | b'{' => d += 1, b')' | b'}' => { d -= 1; if d == 0 { return Some(i + 1); } } _ => {} } } None } _ => Some(1) } }
struct Rd<'a> { b: &'a [u8], p: usize }
impl Rd<'_> {
    fn take(&mut self, n: usize) -> Option<&[u8]> { let r = self.b.get(self.p..self.p.checked_add(n)?)?; self.p += n; Some(r) }
    fn al(&mut self, n: usize) { self.p = self.p.next_multiple_of(n); }
    fn u32(&mut self) -> Option<u32> { self.al(4); Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?)) }
    fn text(&mut self, n: usize) -> Option<String> { let s = String::from_utf8_lossy(self.take(n)?).into_owned(); self.take(1)?; Some(s) }
    fn val(&mut self, s: &str, depth: u32) -> Option<V> {
        if depth > 32 { return None; } let c = *s.as_bytes().first()?; self.al(align(c));
        Some(match c {
            b'y' => V::Byte(self.take(1)?[0]), b'b' => V::Bool(self.u32()? != 0), b'n' => V::I16(i16::from_le_bytes(self.take(2)?.try_into().ok()?)), b'q' => V::U16(u16::from_le_bytes(self.take(2)?.try_into().ok()?)), b'i' => V::I32(self.u32()? as i32), b'u' | b'h' => V::U32(self.u32()?),
            b'x' => V::I64(i64::from_le_bytes(self.take(8)?.try_into().ok()?)), b't' => V::U64(u64::from_le_bytes(self.take(8)?.try_into().ok()?)), b'd' => V::F64(f64::from_le_bytes(self.take(8)?.try_into().ok()?)),
            b's' => { let n = self.u32()? as usize; V::Str(self.text(n)?) } b'o' => { let n = self.u32()? as usize; V::Path(self.text(n)?) } b'g' => { let n = self.take(1)?[0] as usize; V::Sig(self.text(n)?) }
            b'v' => { let n = self.take(1)?[0] as usize; let s = self.text(n)?; if first(&s)? != s.len() { return None; } V::Var(Box::new(self.val(&s, depth + 1)?)) }
            b'a' => { let n = self.u32()? as usize; let t = &s[1..first(s)?]; self.al(align(*t.as_bytes().first()?)); let end = self.p.checked_add(n)?; if end > self.b.len() { return None; } let mut v = vec![]; while self.p < end { v.push(self.val(t, depth + 1)?); } V::Arr(t.into(), v) }
            b'(' => V::Struct(self.many(&s[1..first(s)? - 1], depth + 1)?), b'{' => { let mut v = self.many(&s[1..first(s)? - 1], depth + 1)?; if v.len() != 2 { return None; } let b = v.pop()?; V::Pair(Box::new(v.pop()?), Box::new(b)) }
            _ => return None,
        })
    }
    fn many(&mut self, mut s: &str, depth: u32) -> Option<Vec<V>> { let mut v = vec![]; while !s.is_empty() { let n = first(s)?; v.push(self.val(s.get(..n)?, depth)?); s = s.get(n..)?; } Some(v) }
}

#[derive(Clone, Debug, Default)]
pub struct Msg { pub kind: u8, pub serial: u32, pub path: String, pub iface: String, pub name: String, pub error: String, pub reply: u32, pub from: String, pub body: Vec<V> }
fn encode(m: &Msg, to: &str, serial: u32) -> Vec<u8> {
    let mut body = vec![]; for v in &m.body { put(&mut body, v); } let sig: String = m.body.iter().map(|v| v.sig()).collect(); let mut f = vec![]; let mut add = |k: u8, v: V| f.push(V::Struct(vec![V::Byte(k), V::Var(Box::new(v))]));
    if !m.path.is_empty() { add(1, V::Path(m.path.clone())); } if !m.iface.is_empty() { add(2, V::Str(m.iface.clone())); } if !m.name.is_empty() { add(3, V::Str(m.name.clone())); } if !m.error.is_empty() { add(4, V::Str(m.error.clone())); } if m.reply != 0 { add(5, V::U32(m.reply)); } if !to.is_empty() { add(6, V::Str(to.into())); } if !sig.is_empty() { add(8, V::Sig(sig)); }
    let mut b = vec![b'l', m.kind, 0, 1]; b.extend((body.len() as u32).to_le_bytes()); b.extend(serial.to_le_bytes()); put(&mut b, &V::Arr("(yv)".into(), f)); pad(&mut b, 8); b.extend(body); b
}
fn decode(b: &[u8]) -> Option<Msg> {
    let mut r = Rd { b, p: 4 }; let _ = r.u32()?; let mut m = Msg { kind: b[1], serial: r.u32()?, ..Default::default() }; let V::Arr(_, f) = r.val("a(yv)", 0)? else { return None }; let mut sig = String::new();
    for x in f { let V::Struct(x) = x else { continue }; let s = x[1].str().to_string(); match x[0].num() { 1 => m.path = s, 2 => m.iface = s, 3 => m.name = s, 4 => m.error = s, 5 => m.reply = x[1].num() as u32, 7 => m.from = s, 8 => sig = s, _ => {} } }
    r.al(8); m.body = r.many(&sig, 0)?; Some(m)
}
/// How long a message is, once its first 16 bytes are there.
fn length(b: &[u8]) -> Option<usize> { if b.len() < 16 { return None; } let u = |i: usize| u32::from_le_bytes(b[i..i + 4].try_into().unwrap()) as usize; Some((16 + u(12)).next_multiple_of(8) + u(4)) }

pub struct Bus { s: UnixStream, buf: Vec<u8>, serial: u32, pub queue: VecDeque<Msg> }
impl Bus {
    pub fn open(at: &str) -> Result<Bus, String> {
        let mut s = UnixStream::connect(at).map_err(|e| e.to_string())?; let _ = s.set_read_timeout(Some(Duration::from_secs(5))); let id: String = unsafe { libc::getuid() }.to_string().bytes().map(|b| format!("{b:02x}")).collect();
        s.write_all(format!("\0AUTH EXTERNAL {id}\r\n").as_bytes()).map_err(|e| e.to_string())?; let mut l = vec![]; let mut b = [0]; while !l.ends_with(b"\r\n") && l.len() < 500 { s.read_exact(&mut b).map_err(|e| e.to_string())?; l.push(b[0]); }
        if !l.starts_with(b"OK ") { return Err("The message bus refused the connection.".into()); } s.write_all(b"BEGIN\r\n").map_err(|e| e.to_string())?; let mut b = Bus { s, buf: vec![], serial: 0, queue: VecDeque::new() };
        b.call("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "Hello", vec![], 5)?; Ok(b)
    }
    fn send(&mut self, m: &Msg, to: &str) -> Result<u32, String> { self.serial += 1; self.s.write_all(&encode(m, to, self.serial)).map_err(|e| e.to_string())?; Ok(self.serial) }
    /// The next message, or none when the time is up.
    pub fn next(&mut self, wait: Duration) -> Result<Option<Msg>, String> {
        let end = Instant::now() + wait;
        loop {
            if let Some(n) = length(&self.buf) { if n > 16 << 20 { return Err("A message was too long.".into()); } if self.buf.len() >= n { let m: Vec<u8> = self.buf.drain(..n).collect(); if m[0] != b'l' { continue; } if let Some(m) = decode(&m) { return Ok(Some(m)); } continue; } }
            let left = end.saturating_duration_since(Instant::now()); if left.is_zero() { return Ok(None); } let _ = self.s.set_read_timeout(Some(left.max(Duration::from_millis(1)))); let mut b = [0u8; 16384];
            match self.s.read(&mut b) { Ok(0) => return Err("The message bus closed.".into()), Ok(n) => self.buf.extend(&b[..n]), Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut | std::io::ErrorKind::Interrupted) => {} Err(e) => return Err(e.to_string()) }
        }
    }
    pub fn call(&mut self, to: &str, path: &str, iface: &str, name: &str, body: Vec<V>, secs: u64) -> Result<Vec<V>, String> {
        let n = self.start(to, path, iface, name, body)?; let end = Instant::now() + Duration::from_secs(secs);
        loop { match self.next(end.saturating_duration_since(Instant::now()))? { None => return Err("No answer in time.".into()), Some(m) if m.reply == n && m.kind == 2 => return Ok(m.body), Some(m) if m.reply == n && m.kind == 3 => return Err(failure(&m)), Some(m) => self.queue.push_back(m) } }
    }
    /// Call without waiting. The answer arrives through `next`, with this number in `reply`.
    pub fn start(&mut self, to: &str, path: &str, iface: &str, name: &str, body: Vec<V>) -> Result<u32, String> { self.send(&Msg { kind: 1, path: path.into(), iface: iface.into(), name: name.into(), body, ..Default::default() }, to) }
    pub fn answer(&mut self, m: &Msg, r: Result<Vec<V>, &str>) -> Result<(), String> { let (kind, body, error) = match r { Ok(b) => (2, b, ""), Err(e) => (3, vec![e.into()], e) }; self.send(&Msg { kind, reply: m.serial, body, error: error.into(), ..Default::default() }, &m.from).map(|_| ()) }
}
pub fn failure(m: &Msg) -> String { let t = m.body.first().map_or("", |b| b.str()); if t.is_empty() { m.error.clone() } else { t.into() } }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn messages_survive_a_round_trip() {
        let d = V::Arr("{sv}".into(), vec![V::Pair(Box::new("Name".into()), Box::new(V::Var(Box::new("Mouse".into())))), V::Pair(Box::new("RSSI".into()), Box::new(V::Var(Box::new(V::I16(-60)))))]);
        let m = Msg { kind: 1, path: "/a/b".into(), iface: "x.Y".into(), name: "Do".into(), body: vec![V::Path("/z".into()), d.clone(), V::Bool(true), V::Struct(vec![V::Byte(3), V::U64(9)]), V::Arr("s".into(), vec![])], ..Default::default() };
        let b = encode(&m, "org.z", 7); assert_eq!(length(&b), Some(b.len())); let r = decode(&b).unwrap(); assert_eq!((r.serial, r.name.as_str(), r.path.as_str()), (7, "Do", "/a/b")); assert_eq!(r.body, m.body); assert_eq!(r.body[1].get("RSSI").unwrap().num(), -60); assert_eq!(r.body[1].get("Name").unwrap().str(), "Mouse");
        for i in 0..b.len() { let _ = decode(&[&b[..i.max(16).min(b.len())], &vec![0xff; b.len() - i.max(16).min(b.len())][..]].concat()); } assert_eq!(first("a{sa{sv}}u"), Some(9));
    }
}
