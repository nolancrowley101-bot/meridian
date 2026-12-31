//! New versions of Meridian. The boot volume has room for two: the one in use and the next one. The boot menu tries a new
//! version once; only when its desktop came up is it kept, otherwise the next start uses the old one again.
//! Runs in the service manager, as root. What talks to the internet is a separate process without any rights.
use crate::init::{job, log, mnt, run};
use crate::json::J;
use crate::jo;
use aws_lc_rs::digest;
use std::fs;
use std::io::{Read, Write};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Mutex;

/// Where new versions are published. A file only root can change may name another place, for testing or for a version of one's own.
const HOME: &str = "https://github.com/nolancrowley101-bot/meridian/releases/";
const NPM: &str = "https://registry.npmjs.org/";
const ESP: &str = "/run/esp";
pub const SYSTEM: &str = "/data/system";
const TOOLS: &str = "/usr/lib/devtools/opt/ai";
fn source() -> String { fs::read_to_string("/data/etc/update-source").ok().map(|s| s.trim().to_string()).filter(|s| s.starts_with("http")).unwrap_or(format!("{HOME}latest/download/meridian.json")) }
fn base() -> String { let s = source(); if s.starts_with(HOME) { HOME.into() } else { s[..=s.rfind('/').unwrap()].into() } }

// ---- the boot volume ----

/// The partition the data is on, as found at the start. The boot volume is the one before it on the same disk.
pub static DATA: Mutex<String> = Mutex::new(String::new());
fn esp_device() -> Option<String> { let d = DATA.lock().unwrap().clone(); let n = d.strip_suffix('3')?; Some(format!("{n}2")).filter(|p| Path::new(p).exists()) }
static BOOT: Mutex<()> = Mutex::new(());
fn with_esp<T>(f: impl FnOnce(&str) -> Result<T, String>) -> Result<T, String> {
    let _g = BOOT.lock().unwrap_or_else(|e| e.into_inner()); let d = esp_device().ok_or("The boot volume was not found.")?;
    if !mnt(&d, ESP, "vfat", libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC, "") { return Err("The boot volume could not be opened.".into()); }
    let r = f(&format!("{ESP}/meridian")); unsafe { libc::sync(); libc::umount(c"/run/esp".as_ptr()); } r
}
pub fn write_env(p: &str, v: &[(&str, &str)]) -> Result<(), String> {
    let mut s = String::from("# GRUB Environment Block\n"); for (k, x) in v { s += &format!("{k}={x}\n"); } while s.len() < 1024 { s.push('#'); }
    // the boot menu changes this file in place, so it has to stay one piece of exactly this size
    fs::OpenOptions::new().write(true).create(true).truncate(false).open(p).and_then(|mut f| { f.write_all(s.as_bytes())?; f.sync_all() }).map_err(|e| e.to_string())
}
pub fn slot() -> &'static str { static S: std::sync::OnceLock<String> = std::sync::OnceLock::new(); S.get_or_init(|| fs::read_to_string("/proc/cmdline").unwrap_or_default().split_whitespace().find_map(|w| w.strip_prefix("meridian.slot=")).unwrap_or("").to_string()) }
fn other() -> &'static str { if slot() == "a" { "b" } else { "a" } }
pub fn trying() -> bool { fs::read_to_string("/proc/cmdline").unwrap_or_default().split_whitespace().any(|w| w == "meridian.trying") }

// ---- the images a version needs, each named by what is in it ----

fn wants(list: &str, name: &str) -> Option<String> { list.lines().find_map(|l| l.strip_prefix(name)?.strip_prefix(' ')).map(|h| h.trim().to_string()).filter(|h| h.len() == 16 && h.bytes().all(|b| b.is_ascii_hexdigit())) }
/// The file of an image on this disk: the one this version was made with, or the newest there is.
pub fn image(name: &str) -> Option<String> {
    let list = fs::read_to_string("/etc/meridian/images").unwrap_or_default(); if let Some(p) = wants(&list, name).map(|h| format!("{SYSTEM}/{name}-{h}.img")).filter(|p| Path::new(p).exists()) { return Some(p); }
    let mut v: Vec<(std::time::SystemTime, String)> = fs::read_dir(SYSTEM).into_iter().flatten().flatten().filter(|e| { let n = e.file_name().to_string_lossy().into_owned(); n == format!("{name}.img") || (n.starts_with(&format!("{name}-")) && n.ends_with(".img")) }).filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path().to_string_lossy().into_owned()))).collect(); v.sort(); v.pop().map(|v| v.1)
}
/// The AI tools of this version that are not in the developer tools: Claude Code, once it is here, or all of them from an update.
pub fn ai_tools() -> Option<String> { wants(&fs::read_to_string("/etc/meridian/images").unwrap_or_default(), "ai").map(|h| format!("{SYSTEM}/ai-{h}")).filter(|p| Path::new(&format!("{p}/bin/claude")).exists()) }
/// Put them in their place, for Meridian's agents and for Terminal.
pub fn show_ai(p: &str) {
    // what an update brings replaces everything; Claude Code alone is laid over the Codex from the disc
    let (at, both) = (TOOLS, Path::new(&format!("{p}/node_modules/@openai")).exists()); let ok = if both { mnt(p, at, "", libc::MS_BIND, "") } else { mnt("ai", at, "overlay", libc::MS_RDONLY | libc::MS_NOSUID | libc::MS_NODEV, &format!("lowerdir={p}:{at}")) };
    if ok && Path::new("/linux/opt/ai").exists() { mnt(at, "/linux/opt/ai", "", libc::MS_BIND, ""); }
}
fn sweep() {
    let mut keep = fs::read_to_string("/etc/meridian/images").unwrap_or_default(); let _ = with_esp(|m| { keep += &fs::read_to_string(format!("{m}/{}/images", other())).unwrap_or_default(); Ok(()) });
    let hashes: Vec<&str> = keep.lines().filter_map(|l| l.split_whitespace().nth(1)).collect(); if hashes.is_empty() { return; }
    let all: Vec<String> = fs::read_dir(SYSTEM).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    for n in &all { let Some((name, h)) = n.trim_end_matches(".img").rsplit_once('-') else { continue }; if h.len() != 16 || hashes.contains(&h) { continue; }
        // an image that no update can bring back stays as long as the one that should replace it is missing
        if !all.iter().any(|o| o != n && o.starts_with(&format!("{name}-")) && hashes.iter().any(|k| o.contains(k))) { continue; } let p = format!("{SYSTEM}/{n}"); let _ = fs::remove_file(&p).or_else(|_| fs::remove_dir_all(&p)); }
}

// ---- looking for a new version ----

#[derive(Default)]
struct State { new: J, checked: i64, trouble: String, ready: String, failed: String }
static STATE: Mutex<Option<State>> = Mutex::new(None);
fn state<T>(f: impl FnOnce(&mut State) -> T) -> T { let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner()); f(g.get_or_insert_with(State::default)) }
pub fn newer(a: &str, b: &str) -> bool { let v = |s: &str| -> Vec<u32> { s.split(['.', '-']).map(|x| x.parse().unwrap_or(0)).collect() }; v(a) > v(b) }

/// Starts the process that talks to the internet, and reads what it sends.
fn fetch(url: &str, from: u64) -> Result<std::process::Child, String> {
    let mut c = Command::new("/proc/self/exe"); c.args(["fetch", url, &from.to_string()]).env_clear().current_dir("/").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    unsafe { c.pre_exec(|| { libc::setgroups(0, std::ptr::null()); if libc::setgid(65534) != 0 || libc::setuid(65534) != 0 || libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0 { return Err(std::io::Error::last_os_error()); } Ok(()) }); }
    c.spawn().map_err(|e| e.to_string())
}
/// The other side: `meridian fetch URL OFFSET`.
pub fn fetcher(url: &str, from: u64) -> Result<(), String> {
    use crate::agent::http::{request, Opts, Url}; let mut u = Url::parse(url)?; let safe = u.tls;
    for _ in 0..6 {
        let mut h = vec![("Accept", "*/*".to_string())]; if from > 0 { h.push(("Range", format!("bytes={from}-"))); }
        let mut r = request("GET", &u, &h, None, Opts { total: std::time::Duration::from_secs(4 * 3600), ..Default::default() })?;
        if (300..400).contains(&r.status) { u = u.join(r.header("location").ok_or("The server sent a page without an address.")?)?; if safe && !u.tls { return Err("The server pointed to a place without encryption.".into()); } continue; }
        if r.status == 404 { return Err(if url.ends_with(".json") { "No new version has been published yet." } else { "The server does not have this file any more." }.into()); } if r.status != if from > 0 { 206 } else { 200 } { return Err(format!("The server answered with code {}.", r.status)); }
        let mut o = std::io::stdout().lock(); return r.copy(&mut o).map_err(|e| format!("The download stopped: {e}"));
    } Err("The server kept pointing somewhere else.".into())
}
fn small(url: &str, max: u64) -> Result<Vec<u8>, String> {
    let mut c = fetch(url, 0)?; let mut v = vec![]; let _ = c.stdout.take().unwrap().take(max + 1).read_to_end(&mut v); let mut e = String::new(); let _ = c.stderr.take().unwrap().take(1000).read_to_string(&mut e);
    if v.len() as u64 > max { let _ = c.kill(); let _ = c.wait(); return Err("The answer was too long.".into()); } if c.wait().is_ok_and(|s| s.success()) { Ok(v) } else { Err(if e.trim().is_empty() { "The download stopped.".into() } else { e.trim().into() }) }
}
fn hex(b: &[u8]) -> String { b.iter().map(|b| format!("{b:02x}")).collect() }
/// Is this a description of a version that this program understands? Names and addresses are checked, so that nothing in it
/// can lead outside the places meant for it.
pub fn valid(j: &J, base: &str) -> Result<(), String> {
    let bad = |w: &str| Err(format!("The description of the new version is not usable ({w}).")); let v = j["version"].str(); if v.is_empty() || v.len() > 20 || !v.chars().all(|c| c.is_ascii_digit() || c == '.') { return bad("version"); }
    let names = ["vmlinuz", "system.img", "drivers.img", "hardware.img", "openclaw.img", "voice.img", "devtools.img"]; let f = j["files"].arr();
    for x in f { if !names.contains(&x["name"].str()) || x["sha256"].str().len() != 64 || !x["sha256"].str().bytes().all(|b| b.is_ascii_hexdigit()) || !(1..4 << 30).contains(&x["size"].int()) || !x["url"].str().starts_with(base) { return bad("files"); } }
    for n in ["vmlinuz", "system.img"] { if f.iter().filter(|x| x["name"].str() == n).count() != 1 { return bad(n); } }
    for a in j["ai"].arr() { let p = a["path"].str(); if p.is_empty() || p.contains("..") || p.starts_with('/') || !p.chars().all(|c| c.is_ascii_alphanumeric() || "@/-_.".contains(c)) || !(a["url"].str().starts_with(NPM) || a["url"].str().starts_with(base)) || crate::json::unbase64(a["sha512"].str()).len() != 64 { return bad("tools"); } } Ok(())
}
pub fn check() -> Result<(), String> {
    let r: Result<J, String> = (|| { let b = small(&source(), 200_000)?; let j = J::parse(&String::from_utf8_lossy(&b)).map_err(|_| "The description of the new version could not be read.".to_string())?; valid(&j, &base())?; Ok(j) })();
    state(|s| { s.checked = unsafe { libc::time(std::ptr::null_mut()) }; match r { Ok(j) => { s.trouble.clear(); s.new = if newer(j["version"].str(), env!("CARGO_PKG_VERSION")) { j } else { J::Null }; Ok(()) } Err(e) => { s.trouble = e.clone(); Err(e) } } })?;
    // the desktop looks at this file and tells the user
    let v = state(|s| s.new["version"].str().to_string()); let _ = if v.is_empty() { fs::remove_file("/run/new-version") } else { fs::write("/run/new-version", v) }; Ok(())
}
fn wanted() -> bool { !fs::read_to_string("/home/user/.config/meridian.conf").unwrap_or_default().lines().any(|l| l.split_once('=').is_some_and(|(k, v)| k.trim() == "updates" && v.trim() == "off")) }
pub fn watch() { std::thread::sleep(std::time::Duration::from_secs(120)); loop { let ok = !wanted() || check().is_ok(); std::thread::sleep(std::time::Duration::from_secs(if ok { 12 * 3600 } else { 1800 })); } }
pub fn installed() -> bool { Path::new("/data/.meridian").exists() && !slot().is_empty() }
pub fn status() -> String {
    let prev = if installed() { with_esp(|m| Ok(fs::read_to_string(format!("{m}/{}/version", other())).unwrap_or_default().trim().to_string())).unwrap_or_default() } else { String::new() };
    state(|s| { let need = size(&s.new); jo! {"version": env!("CARGO_PKG_VERSION"), "installed": installed(), "previous": prev, "new": s.new["version"].str(), "notes": s.new["notes"].clone(), "size": need as i64, "checked": s.checked, "trouble": s.trouble.as_str(), "ready": s.ready.as_str(), "failed": s.failed.as_str()}.to_string() })
}
fn have(x: &J) -> bool { x["name"].str().strip_suffix(".img").filter(|n| *n != "system").is_some_and(|n| Path::new(&format!("{SYSTEM}/{n}-{}.img", &x["sha256"].str()[..16])).exists()) }
fn ai_id(j: &J) -> Option<String> { let a = j["ai"].arr(); if a.is_empty() { return None; } Some(hex(digest::digest(&digest::SHA256, a.iter().map(|x| x["sha512"].str()).collect::<Vec<_>>().join("\n").as_bytes()).as_ref())[..16].into()) }
/// What the version still needs from the internet.
fn size(j: &J) -> u64 { j["files"].arr().iter().filter(|x| !have(x)).map(|x| x["size"].int() as u64).sum::<u64>() + if ai_there(j) { 0 } else { j["ai"].arr().iter().map(|x| x["size"].int().max(0) as u64).sum() } }
/// The copy inside the developer tools counts, too.
fn ai_there(j: &J) -> bool { ai_id(j).is_none_or(|h| Path::new(&format!("{SYSTEM}/ai-{h}")).exists() || fs::read_to_string("/usr/lib/devtools/opt/ai/id").is_ok_and(|i| i.trim() == h)) }

// ---- getting it ----

/// Download to `to`, going on where an earlier try stopped, and check it.
fn get(url: &str, to: &str, size: u64, sum: &[u8], alg: &'static digest::Algorithm, step: &mut dyn FnMut(u64)) -> Result<(), String> {
    let mut h = digest::Context::new(alg); let mut n = 0u64; let mut b = vec![0u8; 1 << 18];
    if let Ok(mut f) = fs::File::open(to) { while let Ok(k) = f.read(&mut b) { if k == 0 { break; } h.update(&b[..k]); n += k as u64; } step(n); }
    if n > size && size > 0 { let _ = fs::remove_file(to); return get(url, to, size, sum, alg, step); }
    let mut tries = 0; while n < size || size == 0 {
        let mut f = fs::OpenOptions::new().create(true).append(true).open(to).map_err(|e| e.to_string())?; let mut c = fetch(url, n)?; let mut o = c.stdout.take().unwrap(); let had = n;
        loop { match o.read(&mut b) { Ok(0) => break, Ok(k) => { if let Err(e) = f.write_all(&b[..k]) { let _ = c.kill(); let _ = c.wait(); return Err(format!("The download could not be saved: {e}")); } h.update(&b[..k]); n += k as u64; step(k as u64); if n > size.max(1) && size > 0 { let _ = c.kill(); break; } } Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {} Err(_) => break } }
        let mut e = String::new(); let _ = c.stderr.take().unwrap().take(500).read_to_string(&mut e); let ok = c.wait().is_ok_and(|s| s.success()); if ok && size == 0 { break; } if n >= size && size > 0 { break; }
        tries = if n > had { 0 } else { tries + 1 }; if tries > 4 || (ok && n == had) { return Err(if e.trim().is_empty() { "The download stopped too early.".into() } else { e.trim().to_string() }); } std::thread::sleep(std::time::Duration::from_secs(2));
    }
    if h.finish().as_ref() != sum { let _ = fs::remove_file(to); return Err("A downloaded file is damaged, so it was thrown away. Try again.".into()); }
    fs::File::open(to).and_then(|f| f.sync_all()).map_err(|e| e.to_string())
}
/// Download AI tools from their makers into the folder `to`, which appears only when it is complete.
fn unpack(j: &J, to: &str, inn: &str, want: &dyn Fn(&str) -> bool, step: &mut dyn FnMut(u64), say: &dyn Fn()) -> Result<(), String> {
    let new = format!("{inn}/ai"); let _ = fs::remove_dir_all(&new); fs::create_dir_all(format!("{new}/bin")).map_err(|e| e.to_string())?;
    for a in j["ai"].arr().iter().filter(|a| want(a["path"].str())) {
        let sum = crate::json::unbase64(a["sha512"].str()); let t = format!("{inn}/tool-{}.tgz", &hex(&sum)[..16]); get(a["url"].str(), &t, a["size"].int().max(0) as u64, &sum, &digest::SHA512, step)?; say();
        let d = format!("{new}/node_modules/{}", a["path"].str()); fs::create_dir_all(&d).map_err(|e| e.to_string())?; run("/bin/busybox", &["tar", "-xzf", &t, "-C", &d, "--strip-components", "1", "-o"])?; let _ = fs::remove_file(&t);
    }
    for l in j["links"].obj() { let at = format!("{new}/node_modules/{}", l.1.str()); if l.0.chars().all(|c| c.is_ascii_lowercase()) && !l.1.str().starts_with('/') && Path::new(&at).exists() { let _ = std::os::unix::fs::symlink(format!("../node_modules/{}", l.1.str()), format!("{new}/bin/{}", l.0)); let _ = fs::set_permissions(&at, std::os::unix::fs::PermissionsExt::from_mode(0o755)); } }
    let _ = fs::remove_dir_all(to); fs::rename(&new, to).map_err(|e| e.to_string())
}

// ---- Claude Code, which is not on the disc ----

/// Only one download of the AI tools at a time.
static AI: Mutex<()> = Mutex::new(());
/// How far it is, in percent, or why it does not work at the moment; and whether somebody is waiting for it.
static COMING: Mutex<(u32, String, bool)> = Mutex::new((0, String::new(), false));
/// Claude Code belongs to Anthropic, so nobody else may hand it on. This version knows where Anthropic publishes it and its
/// checksum (/etc/meridian/ai.json). As soon as the computer is online it is fetched from there: once to an installed
/// system's disk, otherwise into memory. With updates off it waits until somebody wants to use it.
pub fn claude() {
    if Path::new(&format!("{TOOLS}/bin/claude")).exists() || !Path::new(TOOLS).exists() { return; } let mut wait = 5; let mut went = std::time::Instant::now();
    loop {
        if wanted() || COMING.lock().unwrap().2 { match claude_now() { Ok(()) => { COMING.lock().unwrap().0 = 100; return log(&format!("Claude Code is here after {} s", went.elapsed().as_secs())); } Err(e) => { let mut c = COMING.lock().unwrap(); if c.1 != e { log(&format!("Claude Code could not be fetched: {e}")); } c.1 = e; c.2 = false; } } } else { went = std::time::Instant::now(); }
        // the network can take a moment after the start; whoever wants it now does not wait
        for _ in 0..wait { std::thread::sleep(std::time::Duration::from_secs(1)); if COMING.lock().unwrap().2 { break; } } wait = (wait * 2).min(600);
    }
}
fn claude_now() -> Result<(), String> {
    let _one = AI.lock().unwrap_or_else(|e| e.into_inner()); if Path::new(&format!("{TOOLS}/bin/claude")).exists() { return Ok(()); }
    let mut j = J::parse(&fs::read_to_string("/etc/meridian/ai.json").unwrap_or_default()).map_err(|_| "This version does not say where to get it.".to_string())?; let id = ai_id(&j).ok_or("This version does not say where to get it.")?;
    let disk = installed() || Path::new("/data/.meridian").exists(); let dir = if disk { SYSTEM } else { "/run/linux" }; let to = format!("{dir}/ai-{id}"); let need = |p: &str| !Path::new(&format!("{TOOLS}/node_modules/{p}/package.json")).exists();
    // a mirror of one's own has the same files under their last name
    if base() != HOME { let b = base(); let v: Vec<J> = j["ai"].arr().iter().map(|a| { let mut a = a.clone(); let u = a["url"].str().rsplit('/').next().unwrap_or("").to_string(); a.set("url", format!("{b}{u}").as_str()); a }).collect(); j.set("ai", J::Arr(v)); }
    let all = j["ai"].arr().iter().filter(|a| need(a["path"].str())).map(|a| a["size"].int().max(0) as u64).sum::<u64>().max(1); let room = room(dir);
    if room < all * 4 { return Err(format!("There is not enough room {}: it needs {}.", if disk { "on the disk" } else { "in memory. Install Meridian on a disk, or give this computer more memory" }, crate::apps::size(all * 4))); }
    let inn = format!("{dir}/claude-incoming"); fs::create_dir_all(&inn).map_err(|e| e.to_string())?; let mut done = 0u64; COMING.lock().unwrap().0 = 1;
    unpack(&j, &to, &inn, &need, &mut |n| { done += n; let mut c = COMING.lock().unwrap(); c.0 = 1 + (done.min(all) * 95 / all) as u32; if n > 0 { c.1.clear(); } }, &|| {})?; let _ = fs::remove_dir_all(&inn); show_ai(&to);
    if Path::new(&format!("{TOOLS}/bin/claude")).exists() { Ok(()) } else { Err("It was fetched, but could not be opened.".into()) }
}
fn room(p: &str) -> u64 { let mut s: libc::statvfs = unsafe { std::mem::zeroed() }; if unsafe { libc::statvfs(crate::init::c(p).as_ptr(), &mut s) } != 0 { return 0; } let disk = s.f_bavail * s.f_frsize; if p.starts_with("/data") { return disk; }
    disk.min(fs::read_to_string("/proc/meminfo").unwrap_or_default().lines().find_map(|l| l.strip_prefix("MemAvailable:")?.trim().split(' ').next()?.parse::<u64>().ok()).unwrap_or(0) * 1024) }
/// For whoever wants to use it now: "there", "wait PERCENT", or "fail WHY".
pub fn claude_status() -> String {
    if Path::new(&format!("{TOOLS}/bin/claude")).exists() { return "there".into(); } if !Path::new(TOOLS).exists() { return "fail The developer tools were not found. Start Meridian from its disc or USB stick, or install it again.".into(); }
    let mut c = COMING.lock().unwrap(); c.2 = true; if c.1.is_empty() { format!("wait {}", c.0) } else { format!("fail {}", c.1) }
}
pub fn apply() -> Result<String, String> {
    if !installed() { return Err("Install Meridian on this computer's disk first.".into()); } job(1, "Looking for the new version"); check()?; let j = state(|s| s.new.clone()); let v = j["version"].str().to_string(); if v.is_empty() { return Ok("Meridian is up to date.".into()); }
    let inn = format!("{SYSTEM}/incoming"); fs::create_dir_all(&inn).map_err(|e| e.to_string())?; let need = size(&j).max(1); let (free, _) = crate::snaps::room(); if free < need * 3 / 2 + (200 << 20) { return Err(format!("There is not enough room: the new version needs {}.", crate::apps::size(need * 3 / 2 + (200 << 20)))); }
    let mut done = 0u64; let say = format!("Downloading version {v}"); let mut step = |n: u64| { done += n; job(2 + (done.min(need) * 80 / need) as u32, &say); };
    let bytes = |s: &str| -> Vec<u8> { (0..s.len() / 2).map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap_or(0)).collect() };
    for x in j["files"].arr().iter().filter(|x| !have(x)) {
        let (n, s) = (x["name"].str(), x["sha256"].str().to_lowercase()); let to = format!("{inn}/{n}-{}", &s[..16]); get(x["url"].str(), &to, x["size"].int() as u64, &bytes(&s), &digest::SHA256, &mut step)?;
        if let Some(b) = n.strip_suffix(".img").filter(|b| *b != "system") { fs::rename(&to, format!("{SYSTEM}/{b}-{}.img", &s[..16])).map_err(|e| e.to_string())?; }
    }
    let _one = AI.lock().unwrap_or_else(|e| e.into_inner()); if !ai_there(&j) { let id = ai_id(&j).unwrap(); unpack(&j, &format!("{SYSTEM}/ai-{id}"), &inn, &|_| true, &mut step, &|| job(84, "Unpacking the AI tools"))?; } drop(_one);
    job(88, "Keeping a snapshot of your files and settings"); let _ = crate::snaps::make("update", &format!("Before version {v}"));
    job(92, "Preparing the next start"); let o = other(); let part = |n: &str| j["files"].arr().iter().find(|x| x["name"].str() == n).map(|x| format!("{inn}/{n}-{}", &x["sha256"].str().to_lowercase()[..16])).unwrap();
    let images: String = j["files"].arr().iter().filter_map(|x| x["name"].str().strip_suffix(".img").filter(|n| *n != "system").map(|n| format!("{n} {}\n", &x["sha256"].str().to_lowercase()[..16]))).collect::<String>() + &ai_id(&j).map_or(String::new(), |h| format!("ai {h}\n"));
    with_esp(|m| {
        write_env(&format!("{m}/grubenv"), &[("slot", slot()), ("try", "")])?; let d = format!("{m}/{o}"); let _ = fs::remove_dir_all(&d); fs::create_dir_all(&d).map_err(|e| e.to_string())?;
        for n in ["vmlinuz", "system.img"] { let mut f = fs::File::create(format!("{d}/{n}")).map_err(|e| e.to_string())?; std::io::copy(&mut fs::File::open(part(n)).map_err(|e| e.to_string())?, &mut f).and_then(|_| f.sync_all()).map_err(|e| format!("The boot volume is full: {e}"))?; }
        fs::write(format!("{m}/has-{v}"), "").and_then(|_| fs::write(format!("{d}/version"), &v)).and_then(|_| fs::write(format!("{d}/images"), &images)).map_err(|e| e.to_string())?; unsafe { libc::sync(); } write_env(&format!("{m}/grubenv"), &[("slot", slot()), ("try", o)])
    })?;
    fs::write("/data/etc/update-pending", format!("{o} {v}\n")).map_err(|e| e.to_string())?; let _ = fs::remove_dir_all(&inn); state(|s| { s.ready = v.clone(); s.failed.clear(); }); let _ = fs::remove_file("/run/new-version"); log(&format!("version {v} is ready in slot {o}")); Ok(format!("Version {v} is ready. Restart to use it."))
}
/// Choose the version that was used before, for the next start.
pub fn previous() -> Result<(), String> { let o = other(); with_esp(|m| { if !Path::new(&format!("{m}/{o}/vmlinuz")).exists() { return Err("There is no earlier version on this computer.".into()); } write_env(&format!("{m}/grubenv"), &[("slot", o), ("try", "")]) })?; let _ = fs::remove_file("/data/etc/update-pending"); Ok(()) }

// ---- the first start of a new version ----

/// Right after the data volume is open: did the last update come up?
pub fn arrived() {
    let Ok(p) = fs::read_to_string("/data/etc/update-pending") else { return }; let Some((s, v)) = p.trim().split_once(' ') else { return };
    if s != slot() { log(&format!("version {v} did not start; back to {}", env!("CARGO_PKG_VERSION"))); let _ = fs::remove_file("/data/etc/update-pending"); let _ = fs::write("/run/version-failed", v); state(|x| x.failed = v.to_string());
        // a version that does not start is of no use to anybody
        if let Err(e) = with_esp(|m| { let _ = fs::remove_file(format!("{m}/has-{v}")); let _ = fs::remove_dir_all(format!("{m}/{s}")); write_env(&format!("{m}/grubenv"), &[("slot", slot()), ("try", "")]) }) { log(&e); } }
}
/// The desktop is up and stayed up: from now on this version starts by default.
pub fn confirm() {
    if !installed() { return; } let _ = fs::write("/run/version-good", ""); if trying() { match with_esp(|m| write_env(&format!("{m}/grubenv"), &[("slot", slot()), ("try", "")])) { Ok(()) => { log(&format!("version {} is kept", env!("CARGO_PKG_VERSION"))); let _ = fs::remove_file("/data/etc/update-pending"); let _ = fs::write("/run/version-new", env!("CARGO_PKG_VERSION")); } Err(e) => return log(&format!("the new version could not be kept: {e}")) } }
    sweep();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn descriptions() {
        assert!(newer("0.10.0", "0.9.9") && newer("1.0", "0.9.9") && !newer("0.2.0", "0.2.0") && !newer("0.1.9", "0.2.0"));
        let h = "a".repeat(64); let f = |n: &str, u: &str| jo! {"name": n, "sha256": h.as_str(), "size": 10, "url": u}; let ok = format!("{HOME}download/v1/x");
        let j = |fs: Vec<J>| { let mut j = jo! {"version": "1.0.0"}; j.set("files", J::Arr(fs)); j }; let good = vec![f("vmlinuz", &ok), f("system.img", &ok)];
        assert!(valid(&j(good.clone()), HOME).is_ok()); assert!(valid(&j(vec![f("vmlinuz", &ok)]), HOME).is_err()); assert!(valid(&j(vec![f("vmlinuz", &ok), f("system.img", "https://evil.example/x")]), HOME).is_err());
        assert!(valid(&j([good.clone(), vec![f("../../etc/passwd", &ok)]].concat()), HOME).is_err()); let mut a = j(good); a.set("ai", crate::ja![jo! {"path": "../x", "url": format!("{NPM}x"), "sha512": crate::json::base64(&[0; 64])}]); assert!(valid(&a, HOME).is_err());
        assert_eq!(wants("drivers 0123456789abcdef\nai fedcba9876543210\n", "ai").as_deref(), Some("fedcba9876543210")); assert_eq!(wants("drivers-x 0123456789abcdef\n", "drivers"), None);
        let p = std::env::temp_dir().join(format!("grubenv-{}", std::process::id())); write_env(p.to_str().unwrap(), &[("slot", "a"), ("try", "b")]).unwrap(); let s = fs::read_to_string(&p).unwrap(); let _ = fs::remove_file(p); assert_eq!(s.len(), 1024); assert!(s.starts_with("# GRUB Environment Block\nslot=a\ntry=b\n#"));
    }
}
