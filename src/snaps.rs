//! Snapshots of files, settings and added programs, so that anything can be undone. The data volume is btrfs, where a
//! snapshot is instant and only takes room for what changes afterwards. Runs in the service manager, as root.
use std::ffi::CString;
use std::fs;
use std::os::fd::AsRawFd;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::Mutex;

/// What a snapshot holds: the folder on the data volume, and what to call it.
pub const PARTS: [(&str, &str); 3] = [("home", "files"), ("etc", "settings"), ("linux", "programs")];
const DIR: &str = "/data/.snapshots";
static LOCK: Mutex<()> = Mutex::new(());

fn ioctl(dir: &str, nr: libc::c_ulong, arg: &[u8; 4096]) -> Result<(), String> {
    let f = fs::File::open(dir).map_err(|e| format!("{dir}: {e}"))?;
    if unsafe { libc::ioctl(f.as_raw_fd(), nr as _, arg.as_ptr()) } == 0 { Ok(()) } else { Err(std::io::Error::last_os_error().to_string()) }
}
fn split(p: &str) -> (&str, &str) { p.rsplit_once('/').map_or((".", p), |(d, n)| (if d.is_empty() { "/" } else { d }, n)) }
pub fn is_btrfs(p: &str) -> bool { let mut s: libc::statfs = unsafe { std::mem::zeroed() }; unsafe { libc::statfs(CString::new(p).unwrap().as_ptr(), &mut s) == 0 && s.f_type as u32 == 0x9123683e } }
/// The first folder of a subvolume always has this number.
pub fn is_subvolume(p: &str) -> bool { is_btrfs(p) && fs::metadata(p).is_ok_and(|m| m.ino() == 256) }
pub fn create(p: &str) -> Result<(), String> { let (d, n) = split(p); let mut a = [0u8; 4096]; a[8..8 + n.len()].copy_from_slice(n.as_bytes()); ioctl(d, 0x5000940e, &a) }
fn delete(p: &str) -> Result<(), String> { let (d, n) = split(p); let mut a = [0u8; 4096]; a[8..8 + n.len()].copy_from_slice(n.as_bytes()); ioctl(d, 0x5000940f, &a) }
fn copy(from: &str, to: &str, frozen: bool) -> Result<(), String> {
    let f = fs::File::open(from).map_err(|e| format!("{from}: {e}"))?; let (d, n) = split(to); let mut a = [0u8; 4096];
    a[..8].copy_from_slice(&(f.as_raw_fd() as i64).to_ne_bytes()); a[16..24].copy_from_slice(&(if frozen { 2u64 } else { 0 }).to_ne_bytes()); a[56..56 + n.len()].copy_from_slice(n.as_bytes());
    ioctl(d, 0x50009417, &a)
}
/// A view that does not change, for as long as somebody needs it.
pub fn freeze(from: &str, to: &str) -> Result<(), String> { copy(from, to, true) }
pub fn thaw(p: &str) -> Result<(), String> { if is_subvolume(p) { delete(p) } else { Ok(()) } }
pub fn there() -> bool { is_subvolume("/data/home") }

#[derive(Clone, Debug, PartialEq)]
pub struct Snap { pub id: String, pub time: i64, pub kind: String, pub label: String }
fn now() -> i64 { unsafe { libc::time(std::ptr::null_mut()) } }
/// Newest first.
pub fn list() -> Vec<Snap> {
    let mut v: Vec<Snap> = fs::read_dir(DIR).into_iter().flatten().flatten().filter_map(|e| { let id = e.file_name().to_string_lossy().into_owned(); let s = fs::read_to_string(e.path().join("about")).ok()?; let mut l = s.lines(); Some(Snap { time: l.next()?.parse().ok()?, kind: l.next()?.into(), label: l.next().unwrap_or("").into(), id }) }).collect();
    v.sort_by(|a, b| (b.time, &b.id).cmp(&(a.time, &a.id))); v
}
/// Which automatic snapshots are no longer needed: all of the last day, one a day for two weeks, one a week for three
/// months. What the user made stays until they remove it.
pub fn extra(v: &[Snap], now: i64) -> Vec<String> {
    let (mut days, mut weeks, mut recent) = (vec![], vec![], 0); let mut out = vec![];
    for s in v.iter().filter(|s| s.kind != "own") {
        let age = now - s.time; let (d, w) = (s.time / 86400, s.time / 604800);
        let keep = if age < 86400 && recent < 40 { recent += 1; days.push(d); weeks.push(w); true } else if age < 14 * 86400 && !days.contains(&d) { days.push(d); weeks.push(w); true } else if age < 91 * 86400 && !weeks.contains(&w) { weeks.push(w); true } else { false };
        if !keep { out.push(s.id.clone()); }
    } out
}
/// Free and total room on the data volume.
pub fn room() -> (u64, u64) { let mut s: libc::statvfs = unsafe { std::mem::zeroed() }; if unsafe { libc::statvfs(CString::new("/data").unwrap().as_ptr(), &mut s) } != 0 { return (0, 0); } (s.f_bavail as u64 * s.f_frsize as u64, s.f_blocks as u64 * s.f_frsize as u64) }

pub fn make(kind: &str, label: &str) -> Result<String, String> {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if !there() { return Err("Snapshots need Meridian to be installed on this computer's disk.".into()); }
    let label: String = label.chars().map(|c| if c.is_control() { ' ' } else { c }).take(120).collect();
    // several changes kept right after one another belong to one moment
    if kind != "own" { if let Some(s) = list().first() { if s.kind == kind && s.label == label && now() - s.time < 60 { return Ok(s.id.clone()); } } }
    let (free, all) = room(); if free < (all / 50).max(300 << 20) { for s in list().into_iter().rev().filter(|s| s.kind != "own").take(3) { let _ = remove(&s.id); } if kind != "own" && room().0 < 200 << 20 { return Err("The disk is too full for a snapshot.".into()); } }
    let id = (0..).map(|i| format!("{}{}", now(), if i == 0 { String::new() } else { format!("-{i}") })).find(|i| !Path::new(&format!("{DIR}/{i}")).exists()).unwrap(); let d = format!("{DIR}/{id}");
    fs::create_dir_all(&d).map_err(|e| e.to_string())?; unsafe { libc::sync(); }
    for (p, _) in PARTS { if is_subvolume(&format!("/data/{p}")) { if let Err(e) = copy(&format!("/data/{p}"), &format!("{d}/{p}"), true) { let _ = remove(&id); return Err(format!("The snapshot could not be made: {e}")); } } }
    fs::write(format!("{d}/about"), format!("{}\n{kind}\n{label}\n", now())).map_err(|e| e.to_string())?;
    for x in extra(&list(), now()) { let _ = remove(&x); } Ok(id)
}
fn good(id: &str) -> Result<String, String> { if !id.is_empty() && id.chars().all(|c| c.is_ascii_digit() || c == '-') && Path::new(&format!("{DIR}/{id}")).is_dir() { Ok(format!("{DIR}/{id}")) } else { Err("That snapshot is not there any more.".into()) } }
pub fn remove(id: &str) -> Result<(), String> { let d = good(id)?; for (p, _) in PARTS { let s = format!("{d}/{p}"); if is_subvolume(&s) { delete(&s)?; } } fs::remove_dir_all(d).map_err(|e| e.to_string()) }
/// Going back happens while the computer starts, when nothing uses the files yet. `what` is a list of parts.
pub fn plan(id: &str, what: &str) -> Result<(), String> {
    good(id)?; let w: Vec<&str> = what.split_whitespace().filter(|w| PARTS.iter().any(|p| p.0 == *w)).collect(); if w.is_empty() { return Err("Choose what should go back.".into()); }
    fs::write("/data/.go-back", format!("{id} {}\n", w.join(" "))).map_err(|e| e.to_string())
}
/// Called after the data volume was opened and before anything on it is used.
pub fn carry_out() -> Option<String> {
    let s = fs::read_to_string("/data/.go-back").ok()?; let _ = fs::remove_file("/data/.go-back"); let mut w = s.split_whitespace(); let id = w.next()?.to_string(); let d = match good(&id) { Ok(d) => d, Err(e) => return Some(e) };
    let of = list().into_iter().find(|s| s.id == id).map_or(String::new(), |s| s.label); if let Err(e) = make("back", &format!("Before going back to “{of}”")) { return Some(e); }
    for p in w.filter(|w| PARTS.iter().any(|p| p.0 == *w)) {
        let (from, at, old) = (format!("{d}/{p}"), format!("/data/{p}"), format!("/data/.old-{p}")); if !is_subvolume(&from) { continue; }
        let _ = delete(&old); if fs::rename(&at, &old).is_err() { continue; }
        if let Err(e) = copy(&from, &at, false) { let _ = fs::rename(&old, &at); return Some(format!("Going back did not work: {e}")); } let _ = delete(&old);
    } None
}
/// A snapshot a day while the computer is on, and one shortly after it was started if the last is older than that.
pub fn daily() { std::thread::sleep(std::time::Duration::from_secs(180)); loop { if there() && list().first().is_none_or(|s| now() - s.time > 86000) { let _ = make("daily", "Daily"); } std::thread::sleep(std::time::Duration::from_secs(1800)); } }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn thinning() {
        let now = 1_800_000_000; let h = 3600; let s = |i: i64, k: &str| Snap { id: i.to_string(), time: now - i * h, kind: k.into(), label: String::new() };
        // one an hour for 100 days
        let v: Vec<Snap> = (0..2400).map(|i| s(i, "daily")).collect(); let out = extra(&v, now); let left: Vec<&Snap> = v.iter().filter(|x| !out.contains(&x.id)).collect();
        assert_eq!(left.iter().filter(|x| now - x.time < 24 * h).count(), 24); assert!((35..=52).contains(&left.len()), "{}", left.len()); assert!(left.iter().any(|x| now - x.time > 80 * 24 * h));
        assert!(extra(&[s(5000, "own")], now).is_empty()); assert_eq!(extra(&[s(5000, "daily")], now), ["5000"]);
    }
}
