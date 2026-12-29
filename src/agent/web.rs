//! The website for phones: the agents on this computer, from anywhere the user allows. It is served from here, by this
//! file, and off until the user turns it on. Three layers keep others out:
//!  - where it can be reached: nowhere, from the same network, or from everywhere through a tunnel;
//!  - what it says to strangers: nothing but the empty page. A phone gets its own key by scanning a code that is on this
//!    computer's screen at that moment, and every request and answer is sealed with that key (ChaCha20-Poly1305). So it
//!    needs no certificate on a home network, and those who carry the data to the internet see only sealed text. (They
//!    do deliver the page itself, so the user trusts them, or the home network, not to change it on the way.)
//!  - what a connected phone may ask: what is in `MAY`, which concerns agents only, not settings, keys or this list.
use super::service;
use crate::config::Config;
use crate::jo;
use crate::json::{base64, J};
use aws_lc_rs::aead::{Aad, LessSafeKey, Nonce, UnboundKey, CHACHA20_POLY1305};
use std::collections::HashSet;
use std::io::{Read, Write};
use std::net::{IpAddr, Shutdown, TcpListener, TcpStream};
use std::os::fd::AsRawFd;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

const MAY: [&str; 19] = ["card", "team_go", "routines", "routine_run", "watch", "new", "say", "retry", "answer", "stop", "stop_all", "set", "changes", "diff", "keep", "discard", "screen", "input", "picture"];
const MOST: usize = 64; const MOST_EACH: usize = 16; const MOST_PHONES: usize = 12; const BODY: usize = 14 << 20;
/// Letters that cannot be mistaken for one another. Sixteen of them are 80 random bits.
const LETTERS: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

struct Phone { id: String, key: [u8; 32], name: String, added: i64, seen: i64, push: J }
struct Pair { code: [u8; 10], until: Instant }
#[derive(Default)]
struct Web { phones: Vec<Phone>, pair: Option<Pair>, epoch: [u8; 8], used: HashSet<[u8; 12]>, mode: String, port: u16, err: String, url: String, tunnel: &'static str, tunnel_err: String, open: Vec<(usize, IpAddr, TcpStream)> }
static WEB: OnceLock<Mutex<Web>> = OnceLock::new();
fn web() -> MutexGuard<'static, Web> { WEB.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner()) }
fn rnd<const N: usize>() -> [u8; N] { let mut b = [0; N]; std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).expect("random numbers"); b }
fn hex(b: &[u8]) -> String { b.iter().map(|b| format!("{b:02x}")).collect() }
fn now() -> i64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64) }
fn host() -> String { std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default().trim().to_string() }

// ---- sealing ----

fn seal(key: &[u8; 32], aad: &[u8], t: &[u8]) -> Vec<u8> { let n: [u8; 12] = rnd(); let k = LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, key).unwrap()); let mut b = t.to_vec(); k.seal_in_place_append_tag(Nonce::assume_unique_for_key(n), Aad::from(aad), &mut b).unwrap(); let mut o = n.to_vec(); o.extend(b); o }
/// `b` is the number used once, then the sealed text.
fn unseal(key: &[u8; 32], aad: &[u8], b: &[u8]) -> Option<Vec<u8>> { let n: [u8; 12] = b.get(..12)?.try_into().ok()?; let k = LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, key).ok()?); let mut t = b[12..].to_vec(); let l = k.open_in_place(Nonce::assume_unique_for_key(n), Aad::from(aad), &mut t).ok()?.len(); t.truncate(l); Some(t) }
/// The code is used as a key once, for handing over the real one.
fn code_key(c: &[u8; 10]) -> [u8; 32] { let mut k = [0; 32]; k[..10].copy_from_slice(c); k[10..].copy_from_slice(b"meridian phone pairing"); k }
fn letters(c: &[u8; 10]) -> String { let mut o = String::new(); for h in c.chunks(5) { let v = h.iter().fold(0u64, |a, b| a << 8 | *b as u64); for i in (0..8).rev() { o.push(LETTERS[(v >> (i * 5) & 31) as usize] as char); } } o }

// ---- the phones ----

fn file() -> String { format!("{}/phones.json", service::root()) }
fn load(w: &mut Web) {
    let j = J::parse(&std::fs::read_to_string(file()).unwrap_or_default()).unwrap_or_default();
    w.phones = j["phones"].arr().iter().filter_map(|p| Some(Phone { id: p["id"].str().into(), key: crate::json::unbase64(p["key"].str()).try_into().ok()?, name: p["name"].str().into(), added: p["added"].int(), seen: p["seen"].int(), push: p["push"].clone() })).collect();
}
fn save(w: &Web) -> Result<(), String> {
    use std::os::unix::fs::OpenOptionsExt; let j = jo! {"phones": w.phones.iter().map(|p| jo! {"id": &p.id, "key": base64(&p.key), "name": &p.name, "added": p.added, "seen": p.seen, "push": &p.push}).collect::<Vec<J>>()}; let f = file();
    let _ = std::fs::remove_file(format!("{f}.new")); std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(format!("{f}.new")).and_then(|mut o| o.write_all(j.to_string().as_bytes())).and_then(|_| std::fs::rename(format!("{f}.new"), &f)).map_err(|e| format!("The phone could not be saved: {e}"))
}
/// A picture of the screen is about to leave: a code that is showing on it must not be worth anything.
pub fn forget_code() { web().pair = None; }

/// What Settings asks for. These requests come over the desktop's own socket, never from a phone.
pub fn local(q: &J) -> Result<J, String> {
    let mut w = web();
    match q["op"].str() {
        "web_state" => {
            let left = |p: &Pair| p.until > Instant::now(); if w.pair.as_ref().is_some_and(|p| !left(p)) { w.pair = None; }
            // the code lives for as long as it is being shown
            if q["pair"].on() && w.mode != "off" && w.phones.len() < MOST_PHONES { match &mut w.pair { Some(p) => p.until = Instant::now() + Duration::from_secs(6), None => w.pair = Some(Pair { code: rnd(), until: Instant::now() + Duration::from_secs(6) }) } } else if !q["pair"].is_null() { w.pair = None; }
            let lan: Vec<J> = here().iter().map(|a| J::from(format!("http://{a}:{}", w.port))).collect();
            Ok(jo! {"mode": &w.mode, "port": w.port as u32, "trouble": &w.err, "lan": lan, "url": &w.url, "tunnel": w.tunnel, "tunnel_error": &w.tunnel_err, "behind": behind(), "full": w.phones.len() >= MOST_PHONES, "code": w.pair.as_ref().map_or(String::new(), |p| letters(&p.code)), "phones": w.phones.iter().map(|p| jo! {"id": &p.id, "name": &p.name, "added": p.added, "seen": p.seen, "push": !p.push.is_null()}).collect::<Vec<J>>()})
        }
        "web_remove" => { let n = w.phones.len(); w.phones.retain(|p| p.id != q["id"].str()); if w.phones.len() == n { return Err("That phone is not in the list.".into()); } save(&w)?; Ok(jo! {"ok": true}) }
        "web_send" => { drop(w); let n = super::remote::offer(q["paths"].arr())?; let k = web().phones.len(); std::thread::spawn(move || tell(&jo! {"title": "A file from your computer", "body": n, "to": "/files", "tag": "files"})); Ok(jo! {"phones": k as i64}) }
        _ => Err("Unknown request.".into()),
    }
}
/// Send a notification to every phone that wants them. It carries the address the website has now, so that a tap still
/// finds this computer when that address has changed since.
fn tell(m: &J) {
    let (l, u) = { let w = web(); (w.phones.iter().filter(|p| !p.push.is_null()).map(|p| (p.id.clone(), p.push.clone())).collect::<Vec<_>>(), w.url.clone()) }; let mut m = m.clone(); m.set("url", u);
    for (id, s) in l { match super::remote::push(&s, &m) { Ok(true) => {} Ok(false) => { let mut w = web(); if let Some(p) = w.phones.iter_mut().find(|p| p.id == id && p.push == s) { p.push = J::Null; let _ = save(&w); } } Err(e) => eprintln!("notification: {e}") } }
}
/// This computer's addresses in its own network.
fn here() -> Vec<std::net::Ipv4Addr> {
    let mut v = vec![]; unsafe { let mut l: *mut libc::ifaddrs = std::ptr::null_mut(); if libc::getifaddrs(&mut l) != 0 { return v; } let mut p = l; while !p.is_null() { let a = &*p; if !a.ifa_addr.is_null() && (*a.ifa_addr).sa_family as i32 == libc::AF_INET && a.ifa_flags & libc::IFF_LOOPBACK as u32 == 0 { let s = &*(a.ifa_addr as *const libc::sockaddr_in); let i = std::net::Ipv4Addr::from(u32::from_be(s.sin_addr.s_addr)); if super::http::private(i.into()) && !i.is_link_local() { v.push(i); } } p = a.ifa_next; } libc::freeifaddrs(l); } v
}
/// Whether this is a virtual machine on Hyper-V's own small network, which phones cannot see.
fn behind() -> bool { std::fs::read_to_string("/sys/class/dmi/id/sys_vendor").is_ok_and(|v| v.contains("Microsoft")) && here().iter().any(|a| { let o = a.octets(); o[0] == 172 && (16..32).contains(&o[1]) }) }

// ---- serving ----

/// Follow the settings: open, close or move the website when the user changes them.
pub fn run() {
    { let mut w = web(); w.epoch = rnd(); w.mode = "off".into(); load(&mut w); } std::thread::spawn(|| super::remote::watch(tell)); let mut on: Option<(Arc<AtomicBool>, u16)> = None; let mut tun: Option<Tunnel> = None;
    loop {
        let c = Config::load(); let mode = match c.get("web") { m @ ("lan" | "everywhere") => m, _ => "off" }.to_string(); let port = (c.num("web.port") as u16).max(1024);
        if on.as_ref().is_some_and(|o| mode == "off" || o.1 != port) { let (f, _) = on.take().unwrap(); f.store(true, Relaxed); tun = None; let mut w = web(); w.pair = None; for (_, _, s) in w.open.drain(..) { let _ = s.shutdown(Shutdown::Both); } drop(w); std::thread::sleep(Duration::from_millis(300)); }
        if mode != "off" && on.is_none() {
            match TcpListener::bind(("0.0.0.0", port)) { Ok(l) => { let f = Arc::new(AtomicBool::new(false)); let g = f.clone(); std::thread::spawn(move || listen(l, g)); on = Some((f, port)); web().err.clear(); } Err(e) => web().err = format!("The website could not be opened on port {port}: {e}") }
        }
        if mode == "everywhere" && on.is_some() { if tun.is_none() { tun = Some(Tunnel::default()); } tun.as_mut().unwrap().tick(port); } else { tun = None; }
        { let mut w = web(); w.mode = mode; w.port = port; if tun.is_none() { w.url.clear(); w.tunnel = ""; w.tunnel_err.clear(); } } std::thread::sleep(Duration::from_millis(400));
    }
}
fn listen(l: TcpListener, stop: Arc<AtomicBool>) {
    static N: AtomicUsize = AtomicUsize::new(0);
    while !stop.load(Relaxed) {
        if !super::room::readable(l.as_raw_fd(), 200) { continue; } let Ok((s, a)) = l.accept() else { std::thread::sleep(Duration::from_millis(50)); continue }; let ip = a.ip();
        // the internet comes in through the tunnel, which is on this computer, and in no other way
        if !super::http::private(ip) { continue; } let n = N.fetch_add(1, Relaxed); { let mut w = web(); if w.open.len() >= MOST || (!ip.is_loopback() && w.open.iter().filter(|o| o.1 == ip).count() >= MOST_EACH) { continue; } let Ok(c) = s.try_clone() else { continue }; w.open.push((n, ip, c)); }
        let f = stop.clone(); std::thread::spawn(move || { let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| talk(s, &f))); web().open.retain(|o| o.0 != n); });
    }
}
/// One connection, request after request.
fn talk(mut s: TcpStream, stop: &AtomicBool) -> std::io::Result<()> {
    s.set_nodelay(true)?; s.set_write_timeout(Some(Duration::from_secs(20)))?; let mut b: Vec<u8> = vec![]; let mut wait = 20;
    let more = |s: &mut TcpStream, b: &mut Vec<u8>, end: Instant| -> bool { let left = end.saturating_duration_since(Instant::now()); if left.is_zero() || s.set_read_timeout(Some(left)).is_err() { return false; } let mut x = [0u8; 16384]; match s.read(&mut x) { Ok(n) if n > 0 => { b.extend(&x[..n]); true } _ => false } };
    loop {
        let mut end = Instant::now() + Duration::from_secs(wait); while b.is_empty() { if !more(&mut s, &mut b, end) { return Ok(()); } } end = Instant::now() + Duration::from_secs(20);
        let at = loop { if let Some(i) = b.windows(4).position(|w| w == b"\r\n\r\n") { break i; } if b.len() > 16384 || !more(&mut s, &mut b, end) { return Ok(()); } };
        let head = String::from_utf8_lossy(&b[..at]).into_owned(); b.drain(..at + 4); let mut l = head.split("\r\n"); let mut f = l.next().unwrap_or("").split(' '); let (method, path) = (f.next().unwrap_or(""), f.next().unwrap_or("")); let path = path.split('?').next().unwrap_or("");
        let hd = |k: &str| head.split("\r\n").skip(1).find_map(|l| { let (n, v) = l.split_once(':')?; n.eq_ignore_ascii_case(k).then(|| v.trim()) }); let last = hd("connection").is_some_and(|v| v.eq_ignore_ascii_case("close")); if stop.load(Relaxed) { return Ok(()); }
        match (method, path) {
            ("GET" | "HEAD", p) => { let (ty, x): (&str, &[u8]) = match p { "/" => ("text/html; charset=utf-8", include_bytes!("web/index.html")), "/app.css" => ("text/css; charset=utf-8", include_bytes!("web/app.css")), "/app.js" => ("text/javascript; charset=utf-8", include_bytes!("web/app.js")), "/sw.js" => ("text/javascript; charset=utf-8", include_bytes!("web/sw.js")), "/app.webmanifest" => ("application/manifest+json", include_bytes!("web/app.webmanifest")), "/icon.png" => ("image/png", badge(0)), "/icon-192.png" => ("image/png", badge(1)), "/icon-512.png" => ("image/png", badge(2)), _ => ("", b"") }; reply(&mut s, if ty.is_empty() { "404 Not Found" } else { "200 OK" }, if ty.is_empty() { "text/plain" } else { ty }, x, method == "HEAD")?; if hd("content-length").is_some_and(|l| l != "0") { return Ok(()); } }
            ("POST", p @ ("/api" | "/pair")) => {
                let Some(n) = hd("content-length").and_then(|n| n.parse::<usize>().ok()).filter(|n| (29..=if p == "/api" { BODY } else { 2000 }).contains(n)) else { return reply(&mut s, "400 Bad Request", "text/plain", b"", false) };
                // who it is comes first, so that strangers cannot make this computer take in megabytes
                while b.len() < n.min(28) { if !more(&mut s, &mut b, end) { return Ok(()); } } let key = if p == "/api" { let id = hex(&b[..8]); match web().phones.iter().find(|p| p.id == id).map(|p| p.key) { Some(k) => Some((id, k)), None => { return reply(&mut s, "401 Unauthorized", "text/plain", b"", false); } } } else { None };
                end = Instant::now() + Duration::from_secs(90); while b.len() < n { if !more(&mut s, &mut b, end) { return Ok(()); } } let rest = b.split_off(n); let body = std::mem::replace(&mut b, rest);
                match match key { Some((id, k)) => api(&id, &k, &body, stop), None => pair(&body) } { Ok(o) => reply(&mut s, "200 OK", "application/octet-stream", &o, false)?, Err((c, t)) => reply(&mut s, c, "text/plain", t.as_bytes(), false)? }
            }
            _ => return reply(&mut s, "405 Method Not Allowed", "text/plain", b"", false),
        }
        if last { return Ok(()); } wait = 90;
    }
}
fn reply(s: &mut TcpStream, st: &str, ty: &str, b: &[u8], head: bool) -> std::io::Result<()> {
    let h = format!("HTTP/1.1 {st}\r\nContent-Type: {ty}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\nReferrer-Policy: no-referrer\r\nX-Robots-Tag: noindex\r\nContent-Security-Policy: default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data: blob:; connect-src 'self'; manifest-src 'self'; worker-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'\r\n\r\n", b.len());
    let mut o = h.into_bytes(); if !head { o.extend(b); } s.write_all(&o)
}
fn badge(i: usize) -> &'static [u8] { static B: [OnceLock<Vec<u8>>; 3] = [OnceLock::new(), OnceLock::new(), OnceLock::new()]; B[i].get_or_init(|| { let n = [180, 192, 512][i]; let k = n as f32; let mut c = crate::gfx::Canvas::new(n, n, 1.0); c.clear(crate::gfx::rgb(0x14161c)); crate::gfx::icons::app_icon_in(&mut c, 0, "agents", crate::gfx::rect(k * 0.045, k * 0.045, k * 0.91, k * 0.91)); crate::gfx::image::encode_png(n, n, &c.px) }) }

type Bad = (&'static str, String);
/// A phone that has read the code from the screen gets its own key.
fn pair(b: &[u8]) -> Result<Vec<u8>, Bad> {
    let mut w = web(); if b[..8] != w.epoch { return Err(("409 Conflict", hex(&w.epoch))); } let no = || ("403 Forbidden", String::new());
    let k = code_key(&w.pair.as_ref().filter(|p| p.until > Instant::now()).ok_or_else(no)?.code); let mut aad = b"pair".to_vec(); aad.extend(w.epoch); let t = unseal(&k, &aad, &b[8..]).ok_or_else(no)?;
    let j = J::parse(&String::from_utf8_lossy(&t)).map_err(|_| no())?; let name = super::tools::plain(j["name"].str().trim(), 40).replace(['\n', '|'], " "); let name = if name.is_empty() { "Phone".to_string() } else { name }; w.pair = None;
    let p = Phone { id: hex(&rnd::<8>()), key: rnd(), name: name.clone(), added: now(), seen: now(), push: J::Null }; let r = jo! {"id": &p.id, "key": base64(&p.key), "host": host()}; w.phones.push(p); if let Err(e) = save(&w) { w.phones.pop(); eprintln!("{e}"); return Err(("500 Internal Server Error", String::new())); } drop(w);
    std::thread::spawn(move || { let _ = crate::client::desktop(&format!("notify A phone was connected|{name} can now control your agents. If that was not you, remove it in Settings under Phone."), ""); });
    let mut aad = b"paired".to_vec(); aad.extend(&b[8..20]); Ok(seal(&k, &aad, r.to_string().as_bytes()))
}
fn api(id: &str, key: &[u8; 32], b: &[u8], stop: &AtomicBool) -> Result<Vec<u8>, Bad> {
    let n: [u8; 12] = b[16..28].try_into().unwrap();
    { let w = web(); if b[8..16] != w.epoch { return Err(("409 Conflict", hex(&w.epoch))); } }
    let mut aad = b">".to_vec(); aad.extend(&b[8..16]); let t = unseal(key, &aad, &b[16..]).ok_or(("401 Unauthorized", String::new()))?;
    // the same message a second time was recorded by somebody and is not from the phone
    { let mut w = web(); if !w.used.insert(n) { return Err(("403 Forbidden", String::new())); } if w.used.len() > 200_000 { w.used.clear(); w.epoch = rnd(); } let t = now(); let late = w.phones.iter_mut().find(|p| p.id == id).is_some_and(|p| { let l = t - p.seen > 300; if l { p.seen = t; } l }); if late { let _ = save(&w); } }
    let gone = || stop.load(Relaxed) || !web().phones.iter().any(|p| p.id == id);
    let r = J::parse(&String::from_utf8_lossy(&t)).map_err(|_| "That was not understood.".to_string()).and_then(|q| ask(id, &q, &gone)).unwrap_or_else(|e| jo! {"error": e}); if gone() { return Err(("401 Unauthorized", String::new())); }
    let mut aad = b"<".to_vec(); aad.extend(n); Ok(seal(key, &aad, r.to_string().as_bytes()))
}
fn ask(id: &str, q: &J, gone: &dyn Fn() -> bool) -> Result<J, String> {
    let op = q["op"].str();
    match op {
        "hello" => { let _ = service::answer(&jo! {"op": "warm"}); let w = web(); let c = Config::load(); Ok(jo! {"host": host(), "me": w.phones.iter().find(|p| p.id == id).map_or("", |p| p.name.as_str()), "accent": c.get("accent"), "model": super::model::Provider::load(&c).name(), "files": c.get("agent.files"), "voice": crate::voice::there(), "clip": c.on("phone.clip"), "browse": c.on("phone.files"), "push": w.phones.iter().find(|p| p.id == id).is_some_and(|p| !p.push.is_null()), "pushkey": super::remote::sender_key(), "url": &w.url, "lan": here().iter().map(|a| J::from(format!("http://{a}:{}", w.port))).collect::<Vec<J>>()}) }
        "bye" => { let mut w = web(); w.phones.retain(|p| p.id != id); save(&w)?; Ok(jo! {"ok": true}) }
        "watch" => { let mut j = service::follow(q["id"].str(), q["since"].int().max(0) as u64, gone); if let J::Obj(o) = &mut j { for (k, v) in o.iter_mut() { if k == "items" { if let J::Arr(a) = v { for i in a { let s = i["out"].str(); if s.len() > 4000 { let t = super::work::trim(s, 4000); i.set("out", t); } } } } } } Ok(j) }
        // a phone starts tasks with the rules the user has set on the computer, and may only choose to leave their files out
        "new" => { let mut n = jo! {"op": "new", "text": q["text"].str(), "pictures": &q["pictures"], "team": q["team"].on()}; if q["files"].str() == "none" { n.set("files", "none"); } service::answer(&n) }
        "set" => service::answer(&jo! {"op": "set", "id": q["id"].str(), "seen": q["seen"].on(), "title": q["title"].str()}),
        "screen" => { let mut j = service::answer(q)?; use std::hash::{Hash, Hasher}; let mut h = std::collections::hash_map::DefaultHasher::new(); j["image"].str().hash(&mut h); let h = format!("{:x}", h.finish()); if h == q["have"].str() { return Ok(jo! {"same": true}); } j.set("hash", h); Ok(j) }
        "input" => service::answer(&jo! {"op": "input", "id": q["id"].str(), "actions": &q["actions"]}),
        "push" => {
            let s = &q["sub"]; let mut w = web(); let p = w.phones.iter_mut().find(|p| p.id == id).ok_or("This phone is not connected.")?;
            if s.is_null() { p.push = J::Null; } else { if (!super::remote::deliverer(s["endpoint"].str()) && std::env::var("MERIDIAN_PUSH_TEST").is_err()) || super::remote::unb64u(s["p256dh"].str()).len() != 65 || super::remote::unb64u(s["auth"].str()).len() != 16 || s["endpoint"].str().len() > 2000 || !s["at"].str().starts_with("http") { return Err("This browser's notifications are not supported.".into()); } p.push = jo! {"endpoint": s["endpoint"].str(), "p256dh": s["p256dh"].str(), "auth": s["auth"].str(), "at": s["at"].str()}; }
            let s = p.push.clone(); let u = w.url.clone(); save(&w)?; drop(w); if !s.is_null() { super::remote::push(&s, &jo! {"title": "Notifications are on", "body": "You hear here when an agent needs you or is done.", "to": "/", "tag": "test", "url": u})?; } Ok(jo! {"ok": true})
        }
        "files_list" => super::remote::files(q), "get" => super::remote::get(q), "put" => super::remote::put(id, q), "clip_get" | "clip_set" => super::remote::clipboard(q),
        "hear" => { static ONE: Mutex<()> = Mutex::new(()); let _g = ONE.try_lock().map_err(|_| "The computer is still working on what was said before.")?; Ok(jo! {"text": crate::voice::text(&crate::json::unbase64(q["data"].str()), Config::load().get("voice.lang"))?}) }
        o if MAY.contains(&o) => { let mut q = q.clone(); q.set("about", ""); service::answer(&q) }
        _ => Err("Unknown request.".into()),
    }
}

// ---- the way to the internet ----

/// Cloudflare's tunnel program, in a closed room of its own. It connects outwards, so no router has to be set up, and gives
/// the website an address with a certificate. The address is a new one each time it starts.
#[derive(Default)]
struct Tunnel { it: Option<(std::process::Child, Arc<Mutex<Vec<u8>>>)>, own: (String, String), port: u16, next: Option<Instant>, fails: u32, since: Option<Instant> }
impl Tunnel {
    fn tick(&mut self, port: u16) {
        // an address of the user's own: a tunnel they made at Cloudflare, which that program joins with its token
        let own = { let h = Config::load().get("web.host").trim().trim_start_matches("https://").trim_end_matches('/').to_lowercase(); let k = service::key("tunnel"); if h.is_empty() || k.is_empty() || !h.contains('.') || !h.bytes().all(|b| b.is_ascii_alphanumeric() || b"-.".contains(&b)) { Default::default() } else { (h, k) } };
        if own != self.own { self.own = own; self.end(); self.next = None; self.fails = 0; let mut w = web(); w.url.clear(); w.tunnel = "starting"; w.tunnel_err.clear(); }
        if let Some((c, tail)) = &mut self.it {
            let t = String::from_utf8_lossy(&tail.lock().unwrap()).into_owned(); let dead = c.try_wait().ok().flatten().is_some() || self.port != port; let mut w = web();
            if !self.own.0.is_empty() { w.url = format!("https://{}", self.own.0); } else if let Some(u) = found(&t) { w.url = u; } if !w.url.is_empty() && t.contains("Registered tunnel connection") { w.tunnel = "on"; w.tunnel_err.clear(); self.fails = 0; }
            let slow = w.tunnel != "on" && self.since.is_some_and(|s| s.elapsed() > Duration::from_secs(90));
            if dead || slow { w.url.clear(); w.tunnel = "waiting"; w.tunnel_err = why(&t); drop(w); self.end(); self.fails += 1; self.next = Some(Instant::now() + Duration::from_secs([2, 5, 15, 30, 60][(self.fails as usize - 1).min(4)])); } return;
        }
        if self.next.is_some_and(|n| n > Instant::now()) { return; } let bin = super::login::programs().replace("/opt/ai", "/opt/cloudflared/bin"); let mut w = web(); w.url.clear(); w.tunnel = "starting";
        if !std::path::Path::new(&format!("{bin}/cloudflared")).exists() { w.tunnel_err = "The program for the way to the internet is missing from this system.".into(); self.next = Some(Instant::now() + Duration::from_secs(60)); return; } drop(w);
        let mut a = vec!["/bin/cloudflared".to_string()]; a.extend(["tunnel", "--no-autoupdate", "--url", &format!("http://127.0.0.1:{port}"), "--metrics", "127.0.0.1:0"].map(String::from)); if let Ok(s) = std::env::var("MERIDIAN_TUNNEL_SERVICE") { a.extend(["--quick-service".into(), s]); }
        if !self.own.0.is_empty() { a = ["/bin/cloudflared", "tunnel", "--no-autoupdate", "--metrics", "127.0.0.1:0", "run"].map(String::from).to_vec(); }
        let j = jo! {"den": "", "tunnel": bin, "quiet": true, "args": a.into_iter().map(J::from).collect::<Vec<J>>(), "env": jo!{"HOME": super::room::HOME, "PATH": "/bin", "TUNNEL_TOKEN": self.own.1.as_str()}}; self.port = port; self.since = Some(Instant::now());
        match super::room::den(&j) { Ok(x) => self.it = Some(x), Err(e) => { web().tunnel_err = e; self.next = Some(Instant::now() + Duration::from_secs(30)); } }
    }
    fn end(&mut self) { if let Some((mut c, _)) = self.it.take() { let _ = c.kill(); let _ = c.wait(); } }
}
impl Drop for Tunnel { fn drop(&mut self) { self.end(); } }
/// The address, from what the program prints about itself.
fn found(t: &str) -> Option<String> { t.split(|c: char| c.is_whitespace() || c == '|').rev().find(|w| w.starts_with("https://") && w.ends_with(".trycloudflare.com") && !w.contains("//api.") && w[8..].bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')).map(String::from) }
fn why(t: &str) -> String {
    let l = t.lines().rev().find(|l| l.contains(" ERR ") || l.contains(" FTL ") || l.starts_with("failed")).unwrap_or(""); let l = l.split(" ERR ").last().unwrap_or(l).split(" FTL ").last().unwrap_or(l).trim(); let l = l.split(" error=").last().unwrap_or(l).trim_matches('"');
    let far = ["API Connection failed", "DNS Resolution failed", "no such host", "server misbehaving", "network is unreachable", "i/o timeout"]; if far.iter().any(|x| t.contains(x)) { return "There is no way to the internet right now. Trying again.".into(); }
    if t.contains("failed to verify certificate") { return "The tunnel was not opened: something in this network opens encrypted connections, or this computer's clock is wrong.".into(); }
    if l.is_empty() { "The tunnel did not open. Trying again.".into() } else { format!("The tunnel did not open: {}", super::tools::plain(l, 160)) }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sealed_and_spelled() {
        let k = code_key(&[7; 10]); let s = seal(&k, b"a", b"hello"); assert_eq!(unseal(&k, b"a", &s).unwrap(), b"hello"); assert!(unseal(&k, b"b", &s).is_none() && unseal(&code_key(&[8; 10]), b"a", &s).is_none() && unseal(&k, b"a", &s[..11]).is_none());
        let mut t = s.clone(); t[14] ^= 1; assert!(unseal(&k, b"a", &t).is_none()); assert_eq!(letters(&[0xff; 10]), "Z".repeat(16)); assert_eq!(letters(&[0, 0, 0, 0, 1, 0, 0, 0, 0, 0]), "0000000100000000");
        assert_eq!(found("INF |  https://some-words-here.trycloudflare.com   |\nPOST https://api.trycloudflare.com/tunnel").as_deref(), Some("https://some-words-here.trycloudflare.com")); assert_eq!(found("https://evil.example/x.trycloudflare.com"), None);
        for o in ["check", "warm", "openclaw", "keys", "tools", "delete", "routine_save", "routine_delete", "learn", "lesson", "web_state", "web_remove", "web_send", "guest"] { assert!(!MAY.contains(&o), "{o}"); }
    }
}
