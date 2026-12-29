//! What a connected phone can do besides talking to agents: get notifications, send and fetch files, share the clipboard,
//! and have speech turned into text. The requests arrive through web.rs, which has checked that they are from a phone.
use crate::config::Config;
use crate::jo;
use crate::json::{base64, unbase64, J};
use aws_lc_rs::{aead, agreement, hmac, rand::SystemRandom, signature};
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const PART: usize = 3 << 20;
fn now() -> i64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64) }
fn root() -> String { super::service::root() }
/// Base64 the way web addresses spell it.
pub fn b64u(b: &[u8]) -> String { base64(b).trim_end_matches('=').replace('+', "-").replace('/', "_") }
pub fn unb64u(s: &str) -> Vec<u8> { unbase64(&s.replace('-', "+").replace('_', "/")) }

// ---- notifications (Web Push: RFC 8030, 8291, 8292) ----

fn mac(k: &[u8], parts: &[&[u8]]) -> [u8; 32] { let mut c = hmac::Context::with_key(&hmac::Key::new(hmac::HMAC_SHA256, k)); for p in parts { c.update(p); } c.sign().as_ref().try_into().unwrap() }
/// Only the phone's browser can open what comes out; the company that delivers it cannot.
fn lock_for(phone: &[u8], auth: &[u8], text: &[u8], mine: &agreement::PrivateKey, salt: &[u8; 16]) -> Result<Vec<u8>, String> {
    let bad = |_| "The phone's notification key is not valid.".to_string(); let me = mine.compute_public_key().map_err(bad)?; let me = me.as_ref();
    let ikm = agreement::agree(mine, agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, phone), aws_lc_rs::error::Unspecified, |s| Ok(mac(&mac(auth, &[s]), &[b"WebPush: info\0", phone, me, b"\x01"]))).map_err(bad)?;
    let prk = mac(salt, &[&ikm]); let cek = mac(&prk, &[b"Content-Encoding: aes128gcm\0\x01"]); let n = mac(&prk, &[b"Content-Encoding: nonce\0\x01"]); let mut t = text.to_vec(); t.push(2);
    let k = aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_128_GCM, &cek[..16]).map_err(bad)?); k.seal_in_place_append_tag(aead::Nonce::assume_unique_for_key(n[..12].try_into().unwrap()), aead::Aad::empty(), &mut t).map_err(bad)?;
    let mut o = salt.to_vec(); o.extend(4096u32.to_be_bytes()); o.push(me.len() as u8); o.extend(me); o.extend(t); Ok(o)
}
/// The key that shows push services that messages come from the same sender. Made once, on this computer.
fn sender() -> Result<signature::EcdsaKeyPair, String> {
    static ONE: Mutex<()> = Mutex::new(()); let _g = ONE.lock(); let f = format!("{}/push.key", root()); let alg = &signature::ECDSA_P256_SHA256_FIXED_SIGNING;
    if let Ok(b) = fs::read(&f) { if let Ok(k) = signature::EcdsaKeyPair::from_pkcs8(alg, &b) { return Ok(k); } let _ = fs::remove_file(&f); }
    let k = signature::EcdsaKeyPair::generate_pkcs8(alg, &SystemRandom::new()).map_err(|_| "No key could be made.")?; fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&f).and_then(|mut o| o.write_all(k.as_ref())).map_err(|e| e.to_string())?; signature::EcdsaKeyPair::from_pkcs8(alg, k.as_ref()).map_err(|_| "No key could be made.".into())
}
pub fn sender_key() -> String { use signature::KeyPair; sender().map(|k| b64u(k.public_key().as_ref())).unwrap_or_default() }
/// Browsers name the address that takes their notifications. Only the known ones, so that nobody can make this computer
/// send requests elsewhere.
pub fn deliverer(u: &str) -> bool { super::http::Url::parse(u).is_ok_and(|u| u.tls && u.port == 443 && (["fcm.googleapis.com", "updates.push.services.mozilla.com", "web.push.apple.com"].contains(&u.host.as_str()) || [".push.apple.com", ".notify.windows.com", ".push.services.mozilla.com"].iter().any(|e| u.host.ends_with(e)))) }
/// Send one notification. `Ok(false)` means that the phone does not want any more of them.
pub fn push(sub: &J, m: &J) -> Result<bool, String> {
    let u = super::http::Url::parse(sub["endpoint"].str())?; let test = std::env::var("MERIDIAN_PUSH_TEST").is_ok(); if !test && !deliverer(sub["endpoint"].str()) { return Ok(false); }
    let k = sender()?; let mine = agreement::PrivateKey::generate(&agreement::ECDH_P256).map_err(|_| "No key could be made.")?; let mut salt = [0; 16]; fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut salt)).map_err(|e| e.to_string())?;
    let body = lock_for(&unb64u(sub["p256dh"].str()), &unb64u(sub["auth"].str()), m.to_string().as_bytes(), &mine, &salt)?;
    let aud = format!("{}://{}", if u.tls { "https" } else { "http" }, u.authority()); let t = format!("{}.{}", b64u(br#"{"typ":"JWT","alg":"ES256"}"#), b64u(jo! {"aud": aud, "exp": now() + 40_000, "sub": sub["at"].str()}.to_string().as_bytes())); let s = k.sign(&SystemRandom::new(), t.as_bytes()).map_err(|_| "The notification could not be signed.")?;
    let h = [("TTL", "86400".to_string()), ("Urgency", "high".into()), ("Content-Encoding", "aes128gcm".into()), ("Content-Type", "application/octet-stream".into()), ("Authorization", format!("vapid t={t}.{}, k={}", b64u(s.as_ref()), sender_key()))];
    let r = super::http::send("POST", &u, &h, Some(&body), super::http::Opts { total: Duration::from_secs(30), public_only: !test, ..Default::default() })?; match r.status { 200..=299 => Ok(true), 404 | 410 => Ok(false), s => Err(format!("The notification was refused ({s}): {}", super::tools::plain(&r.text(300), 200))) }
}
/// Tell phones what an agent needs or has finished, as it happens.
pub fn watch(tell: impl Fn(&J)) {
    let mut v = 0; let mut was: Option<std::collections::HashMap<String, (String, bool)>> = None;
    loop {
        let j = super::service::follow("", v, &|| false); let n = j["v"].int().max(0) as u64; if n == v || j["tasks"].is_null() { std::thread::sleep(Duration::from_millis(300)); continue; } v = n;
        let new: std::collections::HashMap<_, _> = j["tasks"].arr().iter().map(|t| (t["id"].str().to_string(), (t["status"].str().to_string(), t["seen"].on()))).collect();
        if let Some(old) = &was { for t in j["tasks"].arr() {
            let (id, st) = (t["id"].str(), t["status"].str()); let before = old.get(id).map_or("", |o| o.0.as_str()); if before == st || super::quiet(t) { continue; } let title = super::tools::plain(t["title"].str(), 60); let note = super::tools::plain(t["note"].str(), 160);
            let (h, b) = match st { "asking" => ("Your agent needs you", if note.is_empty() { title } else { format!("{title}: {note}") }), "done" if before == "working" || before == "asking" => ("Your agent is done", match t["changes"].int() { 0 => title, 1 => format!("{title}. 1 change to review."), n => format!("{title}. {n} changes to review.") }), "paused" if before == "working" && !note.is_empty() => ("Your agent stopped", format!("{title}: {note}")), _ => continue };
            tell(&jo! {"title": h, "body": b, "to": format!("/t/{id}"), "tag": id});
        } } was = Some(new);
    }
}

// ---- files ----

fn list_file() -> String { format!("{}/for-phones.json", root()) }
/// What the user sent to the phone: only where it is, not a copy. It is forgotten after a week.
fn outbox() -> Vec<J> { J::parse(&fs::read_to_string(list_file()).unwrap_or_default()).unwrap_or_default().arr().iter().filter(|e| now() - e["at"].int() < 7 * 86400 && Path::new(e["path"].str()).is_file()).cloned().collect() }
pub fn offer(paths: &[J]) -> Result<String, String> {
    let mut v = outbox(); let mut n = vec![]; for p in paths.iter().take(20) { let p = fs::canonicalize(p.str()).map_err(|e| e.to_string())?; if !p.is_file() { return Err("Folders cannot be sent. Choose the files inside.".into()); } let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned(); let path = p.to_string_lossy().into_owned(); v.retain(|e| e["path"].str() != path); n.push(name.clone()); let mut id = [0; 6]; let _ = fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut id)); v.insert(0, jo! {"id": b64u(&id), "path": path, "name": name, "at": now()}); }
    v.truncate(50); fs::write(list_file(), J::Arr(v).to_string()).map_err(|e| e.to_string())?; Ok(if n.len() == 1 { n.remove(0) } else { format!("{} files", n.len()) })
}
fn size(p: &Path) -> i64 { fs::metadata(p).map_or(0, |m| m.len() as i64) }
/// A place in the user's own folder, as the phone names it. Hidden things stay hidden: that is where programs keep keys.
fn inside(rel: &str) -> Result<PathBuf, String> {
    if !Config::load().on("phone.files") { return Err("Looking through files is switched off on the computer, in Settings under Phone.".into()); } let home = fs::canonicalize(crate::config::home()).map_err(|e| e.to_string())?; let gone = || "That is not there any more.".to_string();
    let p = fs::canonicalize(home.join(rel.trim_start_matches('/'))).map_err(|_| gone())?; let r = p.strip_prefix(&home).map_err(|_| gone())?; if r.components().any(|c| c.as_os_str().to_string_lossy().starts_with('.')) { return Err(gone()); } Ok(p)
}
pub fn files(q: &J) -> Result<J, String> {
    let sent: Vec<J> = outbox().iter().map(|e| jo! {"id": e["id"].str(), "name": e["name"].str(), "size": size(Path::new(e["path"].str())), "at": e["at"].int()}).collect(); if q["dir"].is_null() { return Ok(jo! {"sent": sent}); }
    let d = inside(q["dir"].str())?; let mut v: Vec<(bool, String, i64, i64)> = fs::read_dir(&d).map_err(|e| e.to_string())?.flatten().filter_map(|e| { let n = e.file_name().into_string().ok()?; if n.starts_with('.') { return None; } let m = fs::metadata(e.path()).ok()?; (m.is_dir() || m.is_file()).then(|| (m.is_file(), n, m.len() as i64, m.mtime())) }).collect(); v.sort_by_key(|e| (e.0, e.1.to_lowercase())); let more = v.len() > 1000; v.truncate(1000);
    Ok(jo! {"list": v.into_iter().map(|(f, n, s, t)| jo! {"name": n, "dir": !f, "size": s, "at": t}).collect::<Vec<J>>(), "more": more})
}
pub fn get(q: &J) -> Result<J, String> {
    let p = if q["id"].str().is_empty() { inside(q["path"].str())? } else { outbox().iter().find(|e| e["id"].str() == q["id"].str()).map(|e| PathBuf::from(e["path"].str())).ok_or("That file is not there any more.")? }; if !p.is_file() { return Err("That file is not there any more.".into()); }
    let mut f = fs::File::open(&p).map_err(|e| e.to_string())?; let n = f.metadata().map_err(|e| e.to_string())?.len(); let at = q["at"].int().max(0) as u64; f.seek(SeekFrom::Start(at)).map_err(|e| e.to_string())?; let mut b = vec![]; f.take(PART as u64).read_to_end(&mut b).map_err(|e| e.to_string())?; Ok(jo! {"size": n as i64, "data": base64(&b)})
}
fn free(d: &Path, n: &str) -> PathBuf { let p = d.join(n); if !p.exists() { return p; } let (a, b) = match n.rfind('.') { Some(i) if i > 0 => n.split_at(i), _ => (n, "") }; (2..).map(|i| d.join(format!("{a} ({i}){b}"))).find(|p| !p.exists()).unwrap() }
/// A piece of a file from the phone. It goes to Downloads, and gets its name when the last piece has arrived.
pub fn put(phone: &str, q: &J) -> Result<J, String> {
    let id: String = q["id"].str().chars().filter(|c| c.is_ascii_alphanumeric()).take(16).collect(); if id.is_empty() { return Err("That was not understood.".into()); } let d = Path::new(&crate::config::home()).join("Downloads"); fs::create_dir_all(&d).map_err(|e| e.to_string())?; let part = d.join(format!(".{}-{id}.part", &phone[..6])); let at = q["at"].int().max(0) as u64;
    if at == 0 { for e in fs::read_dir(&d).into_iter().flatten().flatten() { let n = e.file_name().to_string_lossy().into_owned(); if n.starts_with('.') && n.ends_with(".part") && e.metadata().is_ok_and(|m| now() - m.mtime() > 86400) { let _ = fs::remove_file(e.path()); } } let _ = fs::remove_file(&part); }
    let b = unbase64(q["data"].str()); let mut f = if at == 0 { fs::OpenOptions::new().write(true).create_new(true).mode(0o644).open(&part) } else { fs::OpenOptions::new().append(true).custom_flags(libc::O_NOFOLLOW).open(&part) }.map_err(|e| e.to_string())?; if f.metadata().map_or(0, |m| m.len()) != at { return Err("A piece of the file is missing. Send it again.".into()); }
    if let Err(e) = f.write_all(&b) { let _ = fs::remove_file(&part); return Err(format!("The file could not be saved: {e}")); } if !q["end"].on() { return Ok(jo! {"at": (at + b.len() as u64) as i64}); }
    let n = super::tools::plain(q["name"].str().rsplit(['/', '\\']).next().unwrap_or(""), 120).replace(['\n', '|'], " "); let n = n.trim().trim_start_matches('.'); let to = free(&d, if n.is_empty() { "From my phone" } else { n }); fs::rename(&part, &to).map_err(|e| e.to_string())?; let n = to.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let m = format!("notify A file from your phone|{n} is in your Downloads folder."); std::thread::spawn(move || { let _ = crate::client::desktop(&m, ""); }); Ok(jo! {"name": n})
}

// ---- clipboard ----

pub fn clipboard(q: &J) -> Result<J, String> {
    if !Config::load().on("phone.clip") { return Err("The shared clipboard is switched off on the computer, in Settings under Phone.".into()); }
    if q["op"].str() == "clip_set" { let t = q["text"].str(); if t.len() > 1 << 20 { return Err("That is too much text for the clipboard. Send it as a file.".into()); } let f = format!("{}/.clip-in", runtime()); let _ = fs::remove_file(&f); fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&f).and_then(|mut o| o.write_all(t.as_bytes())).map_err(|e| e.to_string())?; crate::client::desktop("clipboard take", "")?; return Ok(jo! {"ok": true}); }
    // the desktop asks the app that owns the text for it, and puts it in a file only this user can read
    let f = format!("{}/.clip-out", runtime()); let _ = fs::remove_file(&f); crate::client::desktop("clipboard give", "")?; let e = Instant::now();
    while e.elapsed() < Duration::from_secs(3) { if let Ok(b) = fs::read(&f) { let _ = fs::remove_file(&f); return Ok(jo! {"text": String::from_utf8_lossy(&b).into_owned()}); } std::thread::sleep(Duration::from_millis(30)); } Err("There is no text in the computer's clipboard.".into())
}
pub fn runtime() -> String { std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/run/user".into()) }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn push_as_in_the_standard() { // the example of RFC 8291, section 5
        let k = agreement::PrivateKey::from_private_key(&agreement::ECDH_P256, &unb64u("yfWPiYE-n46HLnH0KqZOF1fJJU3MYrct3AELtAQ-oRw")).unwrap(); let salt: [u8; 16] = unb64u("DGv6ra1nlYgDCS1FRnbzlw").try_into().unwrap();
        let o = lock_for(&unb64u("BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4"), &unb64u("BTBZMqHH6r4Tts7J_aSIgg"), b"When I grow up, I want to be a watermelon", &k, &salt).unwrap();
        assert_eq!(b64u(&o), "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPTpK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN");
        assert!(deliverer("https://fcm.googleapis.com/fcm/send/x") && deliverer("https://web.push.apple.com/Q") && !deliverer("https://fcm.googleapis.com.evil.net/x") && !deliverer("http://fcm.googleapis.com/x") && !deliverer("https://192.168.1.1/"));
    }
}
