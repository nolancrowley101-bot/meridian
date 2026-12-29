//! Backups: once a day the files in the home folder are copied to a drive, or to a shared folder on another computer. The
//! copies are ordinary files that any computer can open. What was replaced or deleted stays in “Older” for a month.
//!
//! The service manager, which is root, freezes the files in a snapshot and starts the copying as the desktop user. Drives and
//! other computers are not to be trusted: whatever is on them, a copy can only ever touch what the user could touch.
use crate::init::{c, log, state, UID};
use crate::json::J;
use crate::{crypt, drives, jo};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{BufRead, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const FOLDER: &str = "Meridian Backup";
const SOURCE: &str = "/data/.backup";
/// Not worth copying, or not for others to see: caches, the trash, and the sign-ins of the AI tools.
const LEAVE: [&str; 5] = [".cache", ".Trash", ".local/share/Trash", ".claude/.credentials.json", ".codex/auth.json"];
const KEEP_DAYS: i64 = 30;
fn now() -> i64 { unsafe { libc::time(std::ptr::null_mut()) } }

// ---- names that every file system can hold ----

/// The name for the copy of a file. Windows does not allow some letters and names; they are written as %XX.
fn store_name(n: &[u8]) -> String {
    let mut o = String::new(); match std::str::from_utf8(n) { Ok(s) => for ch in s.chars() { if (ch as u32) < 32 || "\"*/:<>?\\|%\u{7f}".contains(ch) { o += &format!("%{:02X}", ch as u32); } else { o.push(ch); } }, Err(_) => for b in n { if (32..127).contains(b) && !b"\"*/:<>?\\|%".contains(b) { o.push(*b as char) } else { o += &format!("%{b:02X}") } } }
    if o.ends_with(['.', ' ']) { let l = o.pop().unwrap(); o += &format!("%{:02X}", l as u32); }
    let stem = o.split('.').next().unwrap().to_ascii_uppercase(); if ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str()) || stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.ends_with(|c: char| c.is_ascii_digit()) { o = format!("%{:02X}{}", o.as_bytes()[0], &o[1..]); } o
}
/// The way back. None if it is not the name of something inside its folder.
fn real_name(s: &str) -> Option<Vec<u8>> {
    let t = s.split_once("%~").map(|(a, b)| format!("{a}{}", b.trim_start_matches(|c: char| c.is_ascii_digit()))); let s = t.as_deref().unwrap_or(s); let b = s.as_bytes(); let mut o = vec![]; let mut i = 0;
    while i < b.len() { if b[i] == b'%' { o.push(u8::from_str_radix(s.get(i + 1..i + 3)?, 16).ok()?); i += 3; } else { o.push(b[i]); i += 1; } }
    if o.is_empty() || o == b"." || o == b".." || o.contains(&b'/') || o.contains(&0) { None } else { Some(o) }
}
fn real_path(s: &str) -> Option<PathBuf> { use std::os::unix::ffi::OsStringExt; let mut p = PathBuf::new(); for x in s.split('/') { p.push(std::ffi::OsString::from_vec(real_name(x)?)); } Some(p) }

// ---- the list of what was copied ----

#[derive(Clone, PartialEq, Debug)]
struct Item { kind: char, mode: u32, time: i64, size: u64, link: String }
fn line(p: &str, i: &Item) -> String { format!("{}\t{:o}\t{}\t{}\t{p}\t{}\n", i.kind, i.mode, i.time, i.size, i.link) }
fn read_list(p: &Path) -> Vec<(String, Item)> { let mut s = String::new(); if fs::File::open(p).and_then(|f| f.take(1 << 30).read_to_string(&mut s)).is_err() { return vec![]; } s.lines().filter_map(|l| { let mut f = l.split('\t'); Some((Item { kind: f.next()?.chars().next()?, mode: u32::from_str_radix(f.next()?, 8).ok()?, time: f.next()?.parse().ok()?, size: f.next()?.parse().ok()?, link: String::new() }, f.next()?.to_string(), f.next().unwrap_or("").to_string())) }).map(|(mut i, p, l)| { i.link = l; (p, i) }).collect() }
/// Everything below a folder, each folder before what is in it.
fn walk(dir: &Path, at: &str, real: &str, out: &mut Vec<(String, PathBuf, Item)>, missed: &mut Vec<String>) {
    let d = match fs::read_dir(dir) { Ok(d) => d, Err(_) => { missed.push(format!("{real}: cannot be read")); return; } }; let mut v: Vec<_> = d.flatten().map(|e| e.file_name()).collect(); v.sort(); let mut used = HashSet::new();
    for n in v {
        use std::os::unix::ffi::OsStrExt; let p = dir.join(&n); let shown = if real.is_empty() { n.to_string_lossy().into_owned() } else { format!("{real}/{}", n.to_string_lossy()) }; if LEAVE.contains(&shown.as_str()) { continue; } let Ok(m) = fs::symlink_metadata(&p) else { continue };
        // “a.txt” and “A.txt” are the same file on most other systems
        let mut s = store_name(n.as_bytes()); let mut k = 1; while !used.insert(s.to_lowercase()) { k += 1; let w = store_name(n.as_bytes()); let (a, b) = match w.rfind('.') { Some(i) if i > 0 => w.split_at(i), _ => (w.as_str(), "") }; s = format!("{a}%~{k}{b}"); }
        if s.encode_utf16().count() > 250 { missed.push(format!("{shown}: the name is too long")); continue; } let s = if at.is_empty() { s } else { format!("{at}/{s}") }; let t = m.file_type(); let mut i = Item { kind: 'f', mode: m.mode() & 0o777, time: m.mtime(), size: m.size(), link: String::new() };
        if t.is_dir() { i.kind = 'd'; i.size = 0; i.time = 0; out.push((s.clone(), p.clone(), i)); walk(&p, &s, &shown, out, missed); } else if t.is_symlink() { i.kind = 'l'; i.size = 0; i.link = fs::read_link(&p).map(|l| l.as_os_str().as_bytes().iter().map(|b| if *b < 33 || *b > 126 || *b == b'%' { format!("%{b:02X}") } else { (*b as char).to_string() }).collect()).unwrap_or_default(); out.push((s, p, i)); } else if t.is_file() { out.push((s, p, i)); }
    }
}
fn set_time(p: &Path, t: i64) { use std::os::unix::ffi::OsStrExt; let ts = [libc::timespec { tv_sec: t, tv_nsec: 0 }; 2]; unsafe { libc::utimensat(libc::AT_FDCWD, c(&String::from_utf8_lossy(p.as_os_str().as_bytes())).as_ptr(), ts.as_ptr(), libc::AT_SYMLINK_NOFOLLOW); } }
fn stamp(t: i64) -> String { unsafe { let mut m: libc::tm = std::mem::zeroed(); libc::localtime_r(&t, &mut m); format!("{:04}-{:02}-{:02} {:02}.{:02}", m.tm_year + 1900, m.tm_mon + 1, m.tm_mday, m.tm_hour, m.tm_min) } }
fn flush(p: &Path) { use std::os::fd::AsRawFd; if let Ok(f) = fs::File::open(p) { unsafe { libc::syncfs(f.as_raw_fd()); } } }

/// Why a file could not be copied: something about this file, or something that ends the whole backup.
enum Fail { File(String), All(String) }
fn why(e: &std::io::Error, big: bool) -> Fail { match e.raw_os_error() { Some(libc::ENOSPC) | Some(libc::EDQUOT) => Fail::All("The drive is full.".into()), Some(libc::EFBIG) => Fail::File(if big { "is larger than 4 GB, which this drive cannot hold" } else { "is too large for this drive" }.into()), Some(libc::EROFS) => Fail::All("This drive can only be read.".into()), Some(libc::EIO) | Some(libc::ENODEV) | Some(libc::ENXIO) | Some(libc::EHOSTDOWN) | Some(libc::ENOTCONN) | Some(libc::ESTALE) | Some(libc::ETIMEDOUT) | Some(libc::ECONNABORTED) => Fail::All("The connection to the drive or computer was lost.".into()), Some(libc::EACCES) | Some(libc::EPERM) => Fail::File("cannot be read or written".into()), _ => Fail::File(e.to_string()) } }
fn copy(a: &Path, b: &Path, said: &mut impl FnMut(u64)) -> std::io::Result<u64> {
    let mut f = fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(a)?; let _ = fs::remove_file(b); let mut t = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(b)?; let mut buf = vec![0u8; 1 << 20]; let mut n = 0;
    loop { let k = f.read(&mut buf)?; if k == 0 { break; } t.write_all(&buf[..k])?; n += k as u64; said(k as u64); } Ok(n)
}

/// What the copying program tells the service manager, a line at a time.
fn say(kind: char, s: &str) { let mut o = std::io::stdout().lock(); let _ = writeln!(o, "{kind}{}", s.replace('\n', " ")); let _ = o.flush(); }
/// `meridian backup-copy FROM FOLDER ID HOST`: bring the copies in FOLDER up to date.
pub fn copier(a: &[String]) -> ! {
    let r = if a.len() == 4 { update(Path::new(&a[0]), Path::new(&a[1]), &a[2], &a[3]) } else { Err("Wrong use.".into()) };
    match r { Ok(j) => { say('D', &j.to_string()); std::process::exit(0) } Err(e) => { say('E', &e); std::process::exit(1) } }
}
fn update(from: &Path, base: &Path, id: &str, host: &str) -> Result<J, String> {
    unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, 10); libc::syscall(libc::SYS_ioprio_set, 1, 0, 3 << 13); }
    let cannot = |e: std::io::Error| match why(&e, false) { Fail::All(e) => e, Fail::File(e) => format!("The folder for the copies could not be used: {e}") };
    let (files, older, list) = (base.join("Files"), base.join("Older"), base.join("list")); for d in [&files, &older] { fs::create_dir_all(d).map_err(cannot)?; }
    say('P', "1 Looking for changes"); let mut all = vec![]; let mut missed = vec![]; walk(from, "", "", &mut all, &mut missed); if all.is_empty() { return Err("There are no files to copy.".into()); }
    let old: HashMap<String, Item> = read_list(&list).into_iter().collect(); let here: HashMap<&str, char> = all.iter().map(|x| (x.0.as_str(), x.2.kind)).collect();
    // FAT32 has no room for a file's size beyond 4 GB
    let fat = unsafe { let mut s: libc::statfs = std::mem::zeroed(); libc::statfs(c(&base.to_string_lossy()).as_ptr(), &mut s) == 0 && s.f_type == 0x4d44 }; let huge = |i: &Item| fat && i.size > u32::MAX as u64;
    // ordinary files whose copy is not there, or is not the same
    let todo: Vec<&(String, PathBuf, Item)> = all.iter().filter(|(s, _, i)| i.kind == 'f' && !huge(i) && !fs::symlink_metadata(files.join(s)).is_ok_and(|m| m.is_file() && m.size() == i.size && (old.get(s).is_some_and(|o| o.time == i.time && o.size == i.size) || (m.mtime() - i.time).abs() <= 2))).collect();
    let need: u64 = todo.iter().map(|x| x.2.size + 4096).sum(); let at = |p: &Path| drives::room(&p.to_string_lossy());
    let mut past: Vec<String> = fs::read_dir(&older).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.len() == 16 && n.starts_with("20")).collect(); past.sort(); let limit = stamp(now() - KEEP_DAYS * 86400);
    while past.first().is_some_and(|p| *p < limit || at(base).0 < need + (64 << 20)) { let p = past.remove(0); say('P', "2 Making room"); let _ = fs::remove_dir_all(older.join(p)); }
    let (free, _) = at(base); if free < need + (16 << 20) { return Err(format!("There is not enough room: the copies need {}, and {} is free.", crate::apps::size(need), crate::apps::size(free))); }
    let aside = older.join(stamp(now())); let put_aside = |s: &str| -> std::io::Result<()> { let to = aside.join(s); if let Some(d) = to.parent() { fs::create_dir_all(d)?; } fs::rename(files.join(s), to) };
    // what is gone, or became something else: files first, then the folders they were in, deepest first
    let mut gone: Vec<(&String, &Item)> = old.iter().filter(|(s, i)| i.kind != 'l' && here.get(s.as_str()) != Some(&i.kind)).filter(|(s, _)| real_path(s).is_some()).collect(); gone.sort_by(|a, b| b.0.cmp(a.0));
    for (s, _) in gone.iter().filter(|g| g.1.kind == 'f') { if fs::symlink_metadata(files.join(s)).is_ok_and(|m| m.is_file()) { put_aside(s).map_err(cannot)?; } } for (s, _) in gone.iter().filter(|g| g.1.kind == 'd') { let _ = fs::remove_dir(files.join(s)); }
    let mut bad: HashSet<&str> = HashSet::new(); for (s, _, i) in &all { if huge(i) { missed.push(format!("{} is larger than 4 GB, which this drive cannot hold", real_path(s).unwrap_or_default().display())); bad.insert(s); } } for (s, _, i) in &all { if i.kind == 'd' && !files.join(s).is_dir() { if let Err(e) = fs::create_dir(files.join(s)) { match why(&e, false) { Fail::All(e) => return Err(e), Fail::File(e) => { missed.push(format!("{s} {e}")); bad.insert(s); } } } } }
    let mut copied = 0i64; let (mut done, mut told, part) = (0u64, Instant::now(), base.join("unfinished")); let (n, total) = (todo.len(), need.max(1));
    for (k, (s, p, i)) in todo.iter().enumerate() {
        let mut tick = |b: u64| { done += b; if told.elapsed() > Duration::from_millis(300) { told = Instant::now(); say('P', &format!("{} Copying {} of {n}", 3 + (done.min(total) * 95 / total), k + 1)); } }; tick(4096);
        let r = copy(p, &part, &mut tick).and_then(|_| { set_time(&part, i.time); let to = files.join(s); if fs::symlink_metadata(&to).is_ok() { put_aside(s)?; } fs::rename(&part, &to) });
        if r.is_ok() { copied += 1; }
        if let Err(e) = r { let _ = fs::remove_file(&part); if !base.is_dir() { return Err("The connection to the drive or computer was lost.".into()); } match why(&e, i.size > u32::MAX as u64) { Fail::All(e) => return Err(e), Fail::File(e) => { missed.push(format!("{} {e}", real_path(s).unwrap_or_default().display())); bad.insert(s); } } }
    }
    // the list comes last, when the copies are safely there
    say('P', "99 Finishing"); flush(base); let text: String = all.iter().filter(|x| !bad.contains(x.0.as_str())).map(|x| line(&x.0, &x.2)).collect(); let count = all.iter().filter(|x| x.2.kind == 'f').count(); let bytes: u64 = all.iter().map(|x| x.2.size).sum();
    let about = jo! {"id": id, "host": host, "time": now(), "files": count as i64, "bytes": bytes as i64}.to_string(); for (f, t) in [("list", &text), ("about.json", &about)] { let new = base.join(format!("{f}.new")); fs::File::create(&new).and_then(|mut f| { f.write_all(t.as_bytes())?; f.sync_all() }).and_then(|_| fs::rename(&new, base.join(f))).map_err(cannot)?; }
    let _ = fs::write(base.join("How to use these copies.txt"), "“Files” holds a copy of every file, as it was at the last backup. Open or copy them like any other file.\r\n“Older” holds what was changed or deleted since, by date, for 30 days.\r\n\r\nTo put everything back on a computer with Meridian: Settings, Backups, Put Everything Back.\r\nSome letters are not allowed in file names on every system; they appear here as % and two characters.\r\n"); flush(base);
    missed.truncate(200); Ok(jo! {"files": count as i64, "bytes": bytes as i64, "copied": copied, "missed": J::Arr(missed.into_iter().map(J::Str).collect())})
}

/// `meridian backup-restore FOLDER HOME`: put the files back. What is on the computer and not in the backup stays.
pub fn restorer(a: &[String]) -> ! { let r = if a.len() == 2 { restore(Path::new(&a[0]), Path::new(&a[1])) } else { Err("Wrong use.".into()) }; match r { Ok(j) => { say('D', &j.to_string()); std::process::exit(0) } Err(e) => { say('E', &e); std::process::exit(1) } } }
fn restore(base: &Path, home: &Path) -> Result<J, String> {
    let v = read_list(&base.join("list")); if v.is_empty() { return Err("The list of this backup is missing or damaged. You can still copy single files from its folder “Files”.".into()); }
    let total: u64 = v.iter().map(|x| x.1.size + 4096).sum::<u64>().max(1); let (mut done, mut told, mut back, mut missed) = (0u64, Instant::now(), 0i64, vec![]); let n = v.len();
    for (k, (s, i)) in v.iter().enumerate() {
        let Some(rel) = real_path(s) else { missed.push(format!("{s}: not a usable name")); continue }; let to = home.join(&rel); let m = fs::symlink_metadata(&to); done += 4096;
        let r: std::io::Result<()> = (|| { match i.kind {
            'd' => { if !m.is_ok_and(|m| m.is_dir()) { fs::DirBuilder::new().mode(0o700).create(&to)?; back += 1; } fs::set_permissions(&to, fs::Permissions::from_mode(i.mode & 0o777 | 0o700)) }
            'l' => { use std::os::unix::ffi::OsStringExt; let mut t = vec![]; let b = i.link.as_bytes(); let mut x = 0; while x < b.len() { if b[x] == b'%' && x + 2 < b.len() { t.push(u8::from_str_radix(&i.link[x + 1..x + 3], 16).unwrap_or(b'?')); x += 3; } else { t.push(b[x]); x += 1; } } let t = PathBuf::from(std::ffi::OsString::from_vec(t)); if fs::read_link(&to).is_ok_and(|l| l == t) { return Ok(()); } if m.is_ok() { fs::remove_file(&to)?; } std::os::unix::fs::symlink(t, &to)?; back += 1; Ok(()) }
            _ => {
                if m.is_ok_and(|m| m.is_file() && m.size() == i.size && m.mtime() == i.time) { done += i.size; return Ok(()); } let part = to.with_file_name(format!(".meridian-{}", std::process::id()));
                copy(&base.join("Files").join(s), &part, &mut |b| { done += b; if told.elapsed() > Duration::from_millis(300) { told = Instant::now(); say('P', &format!("{} Putting back {} of {n}", (done.min(total) * 98 / total).max(1), k + 1)); } }).and_then(|_| { fs::set_permissions(&part, fs::Permissions::from_mode(i.mode & 0o777 | 0o600))?; set_time(&part, i.time); fs::rename(&part, &to) }).inspect_err(|_| { let _ = fs::remove_file(&part); })?; back += 1; Ok(())
            } } })();
        if let Err(e) = r { if e.raw_os_error() == Some(libc::ENOSPC) { return Err("This computer's disk is full.".into()); } if !base.is_dir() { return Err("The connection to the drive or computer was lost.".into()); } missed.push(format!("{}: {}", rel.display(), match why(&e, false) { Fail::File(e) | Fail::All(e) => e })); }
    } missed.truncate(200); Ok(jo! {"files": n as i64, "copied": back, "missed": J::Arr(missed.into_iter().map(J::Str).collect())})
}

// ---- the service manager's part ----

fn file() -> String { format!("{}/backup.json", state()) }
static CONF: Mutex<Option<J>> = Mutex::new(None);
fn conf() -> J { CONF.lock().unwrap().get_or_insert_with(|| fs::read_to_string(file()).ok().and_then(|s| J::parse(&s).ok()).unwrap_or(jo! {})).clone() }
fn save(j: J) { let f = file(); let _ = fs::create_dir_all(state()); let _ = fs::remove_file(format!("{f}.new")); let r = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(format!("{f}.new")).and_then(|mut o| { o.write_all(j.to_string().as_bytes())?; o.sync_all() }).and_then(|_| fs::rename(format!("{f}.new"), &f)); if let Err(e) = r { log(&format!("backup settings not saved: {e}")); } *CONF.lock().unwrap() = Some(j); }
fn set(v: &[(&str, J)]) { let mut j = conf(); for (k, x) in v { j.set(k, x.clone()); } save(j); tell(); }
/// The key of an encrypted backup drive that Meridian made on this computer.
pub fn key(uuid: &str) -> String { let j = conf(); if !uuid.is_empty() && j["uuid"].str() == uuid { j["key"].str().into() } else { String::new() } }
/// Whether copies are being written to this drive, or read from it, right now.
pub fn uses(id: &str) -> bool { let run = RUN.lock().unwrap().as_ref().map(|r| r.back); run.is_some_and(|back| back || drives::list().iter().any(|d| d.id == id && wants(&d.uuid))) }
pub fn wants(uuid: &str) -> bool { !uuid.is_empty() && conf()["uuid"].str() == uuid }
/// The program that copies at the moment, what it said last, and whether it brings files back.
struct Run { child: Option<Child>, pct: i64, text: String, back: bool, stop: bool }
static RUN: Mutex<Option<Run>> = Mutex::new(None);
pub fn tell() {
    let j = conf(); let (run, pct, text, back) = RUN.lock().unwrap().as_ref().map_or((false, 0, String::new(), false), |r| (true, r.pct, r.text.clone(), r.back)); let d = drives::list().into_iter().find(|d| !d.uuid.is_empty() && d.uuid == j["uuid"].str()); let share = j["kind"].str() == "share";
    let (f, t) = d.as_ref().filter(|d| !d.at.is_empty()).map_or((0, 0), |d| drives::room(&d.at));
    crate::services::report("backup", &jo! {"set": !j["kind"].str().is_empty(), "kind": j["kind"].str(), "name": j["name"].str(), "user": j["user"].str(), "encrypted": !j["key"].str().is_empty(), "auto": j["auto"].is_null() || j["auto"].on(), "here": share || d.as_ref().is_some_and(|d| !d.at.is_empty()), "running": run, "pct": pct, "text": text.as_str(), "back": back, "last": j["last"].int(), "files": j["files"].int(), "bytes": j["bytes"].int(), "copied": j["copied"].int(), "missed": j["missed"].clone(), "trouble": j["trouble"].str(), "result": j["result"].str(), "free": f as i64, "total": t as i64, "can": state().starts_with("/data")});
}

/// `\\PC\Folder\Sub`, `//pc/folder` or `smb://pc/folder`: computer, port, shared folder, folder inside it.
fn address(a: &str) -> Option<(String, u16, String, String)> { let a = a.trim().replace('\\', "/"); let a = a.strip_prefix("smb:").unwrap_or(&a).trim_start_matches('/'); let mut p = a.splitn(3, '/'); let host = p.next()?.trim(); let share = p.next()?.trim(); let sub = p.next().unwrap_or("").trim_matches('/'); let (host, port) = host.rsplit_once(':').and_then(|(h, p)| Some((h, p.parse().ok()?))).unwrap_or((host, 445)); let ok = |s: &str| !s.is_empty() && !s.contains(',') && !s.chars().any(|c| c.is_control()); if !ok(host) || !ok(share) || sub.split('/').any(|x| x == "..") { return None; } Some((host.into(), port, share.into(), sub.into())) }
/// The number of a computer in the network. Windows computers answer to their name with “.local” behind it.
fn find(host: &str) -> Option<std::net::IpAddr> {
    use std::net::{IpAddr, ToSocketAddrs, UdpSocket}; if let Ok(i) = host.parse::<IpAddr>() { return Some(i); }
    if let Ok(v) = (host, 445).to_socket_addrs() { let v: Vec<_> = v.collect(); if let Some(a) = v.iter().find(|a| a.is_ipv4()).or(v.first()) { return Some(a.ip()); } }
    let name = host.trim_end_matches(".local"); if name.contains('.') || name.len() > 60 { return None; } let mut q = vec![0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0]; for l in [name, "local"] { q.push(l.len() as u8); q.extend(l.as_bytes()); } q.extend([0, 0, 1, 0, 1]);
    let s = UdpSocket::bind("0.0.0.0:0").ok()?; s.set_read_timeout(Some(Duration::from_millis(700))).ok()?;
    for _ in 0..3 { let _ = s.send_to(&q, "224.0.0.251:5353"); let mut b = [0u8; 1500]; while let Ok((n, _)) = s.recv_from(&mut b) { if let Some(i) = answer(&b[..n]) { return Some(i.into()); } } } None
}
/// The first IPv4 address in an answer from the name service.
fn answer(b: &[u8]) -> Option<std::net::Ipv4Addr> {
    let n2 = |i: usize| Some(u16::from_be_bytes([*b.get(i)?, *b.get(i + 1)?]) as usize); let skip = |mut i: usize| -> Option<usize> { loop { let l = *b.get(i)? as usize; if l == 0 { return Some(i + 1); } if l & 0xc0 == 0xc0 { return Some(i + 2); } i += l + 1; } }; if *b.get(2)? & 0x80 == 0 { return None; }
    let mut i = 12; for _ in 0..n2(4)? { i = skip(i)? + 4; } for _ in 0..n2(6)? + n2(8)? + n2(10)? { i = skip(i)?; let (t, l) = (n2(i)?, n2(i + 8)?); if t == 1 && l == 4 { let a = b.get(i + 10..i + 14)?; return Some([a[0], a[1], a[2], a[3]].into()); } i += 10 + l; } None
}
/// Open the shared folder on the other computer. Returns where it is.
fn connect(j: &J) -> Result<String, String> {
    let (host, port, share, sub) = address(j["address"].str()).ok_or("Write the address like this: \\\\computer\\folder")?; let at = format!("{}/{share} on {host}", drives::AT); let inside = |at: &str| if sub.is_empty() { at.to_string() } else { format!("{at}/{sub}") }; if mounted(&at) { if fs::read_dir(&at).is_ok() { return Ok(inside(&at)); } disconnect(&at); }
    let ip = find(&host).ok_or(format!("The computer “{host}” was not found in the network. Is it on? Its IP address works, too."))?; crate::drivers::load("cifs"); let q = |s: &str| s.replace(',', ",,"); let (dom, user) = j["user"].str().split_once('\\').unwrap_or(("", j["user"].str()));
    let mut o = format!("ip={ip},port={port},uid={UID},gid={UID},forceuid,forcegid,file_mode=0600,dir_mode=0700,iocharset=utf8,soft,noperm"); o += &if user.is_empty() { ",guest,username=guest,password=".to_string() } else { format!(",username={user},password={}", q(j["pass"].str())) }; if !dom.is_empty() { o += &format!(",domain={dom}"); } if user.contains(',') || dom.contains(',') { return Err("That user name cannot be used.".into()); }
    drives::mount(&format!("//{host}/{share}"), &at, "cifs", 0, &o).map_err(|e| { log(&format!("shared folder: {e}")); match e.raw_os_error() { Some(libc::EACCES) | Some(libc::EPERM) | Some(126..=129) => "The other computer did not accept the user name or password, or does not allow this user into the folder.".into(), Some(libc::ENOENT) | Some(libc::ENXIO) | Some(libc::EBADF) => format!("“{host}” has no shared folder “{share}”."), Some(libc::EHOSTDOWN) | Some(libc::ECONNREFUSED) | Some(libc::ETIMEDOUT) | Some(libc::EHOSTUNREACH) | Some(libc::ENETUNREACH) => format!("“{host}” does not answer. Is it on, and is file sharing allowed in its firewall?"), Some(libc::ENODEV) => "This system has no driver for shared folders.".to_string(), _ => format!("The shared folder could not be opened: {e}") } })?;
    let p = inside(&at); if !Path::new(&p).is_dir() { disconnect(&at); return Err(format!("There is no folder “{sub}” in “{share}”.")); } Ok(p)
}
fn mounted(p: &str) -> bool { let e = p.replace(' ', "\\040"); fs::read_to_string("/proc/mounts").unwrap_or_default().lines().any(|l| l.split(' ').nth(1) == Some(&e)) }
fn disconnect(at: &str) { unsafe { libc::umount2(c(at).as_ptr(), libc::MNT_DETACH); } let _ = fs::remove_dir(at); }
/// Close the shared folder again, unless somebody looks at it.
fn leave(j: &J) { if let Some((h, _, s, _)) = address(j["address"].str()) { let at = format!("{}/{s} on {h}", drives::AT); if mounted(&at) && unsafe { libc::umount2(c(&at).as_ptr(), 0) } == 0 { let _ = fs::remove_dir(at); } } }
/// Where the copies go, opened.
fn place(j: &J) -> Result<String, String> { match j["kind"].str() { "share" => connect(j), "drive" => { let d = drives::list().into_iter().find(|d| d.uuid == j["uuid"].str()).ok_or(format!("The drive “{}” is not connected.", j["name"].str()))?; if d.at.is_empty() { drives::open(&d.id, "") } else { Ok(d.at) } } _ => Err("Choose where the copies should go first.".into()) } }

fn as_user(args: &[&str]) -> Command { let mut k = Command::new("/usr/bin/meridian"); crate::init::as_user(k.args(args)).current_dir("/"); k.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()); if let Ok(t) = fs::read_to_string("/home/user/.config/meridian.conf") { if let Some(z) = t.lines().find_map(|l| l.strip_prefix("timezone = ")) { k.env("TZ", z.trim()); } } k }
/// Start the copying program and follow it to its end.
fn follow(mut k: Command) -> Result<J, String> {
    let mut p = k.spawn().map_err(|e| e.to_string())?; let out = p.stdout.take().unwrap(); if let Some(r) = RUN.lock().unwrap().as_mut() { if r.stop { let _ = p.kill(); } r.child = Some(p); } let mut end = None;
    for l in std::io::BufReader::new(out).lines().map_while(Result::ok) { let (a, b) = l.split_at(l.chars().next().map_or(0, |c| c.len_utf8())); match a { "P" => { let (n, t) = b.split_once(' ').unwrap_or((b, "")); if let Some(r) = RUN.lock().unwrap().as_mut() { r.pct = n.parse().unwrap_or(0); r.text = t.into(); } tell(); } "D" => end = Some(J::parse(b).map_err(|_| "The backup ended in an unexpected way.".to_string())), "E" => end = Some(Err(b.into())), _ => {} } }
    let (stop, child) = RUN.lock().unwrap().as_mut().map_or((false, None), |r| (r.stop, r.child.take())); if let Some(mut c) = child { let _ = c.wait(); } if stop { return Err("stopped".into()); } end.unwrap_or(Err("The backup ended in an unexpected way.".into()))
}
fn begin(back: bool, f: impl FnOnce() -> Result<(), String> + Send + 'static) -> Result<String, String> {
    { let mut r = RUN.lock().unwrap(); if r.is_some() { return Err("A backup is being made or put back already.".into()); } *r = Some(Run { child: None, pct: 0, text: "Starting".into(), back, stop: false }); } tell();
    std::thread::spawn(move || { let r = f(); *RUN.lock().unwrap() = None; if let Err(e) = r { if e != "stopped" { log(&format!("backup: {e}")); set(&[("trouble", J::Str(e))]); } } tell(); }); Ok(String::new())
}
/// The folder of this computer on the drive. One that another computer with the same name made is left alone.
fn folder(root: &str, id: &str, host: &str) -> Result<String, String> {
    let mk = |p: &str| -> Result<(), String> { match fs::symlink_metadata(p) { Ok(m) if m.is_dir() => Ok(()), Ok(_) => Err("There is something in the way on the drive.".into()), Err(_) => { fs::create_dir(p).map_err(|e| match why(&e, false) { Fail::All(e) => e, Fail::File(e) => format!("The folder for the copies could not be made: {e}") })?; unsafe { libc::lchown(c(p).as_ptr(), UID, UID); } let _ = fs::set_permissions(p, fs::Permissions::from_mode(0o700)); Ok(()) } } };
    let top = format!("{root}/{FOLDER}"); mk(&top)?;
    for i in 1..50 { let p = if i == 1 { format!("{top}/{host}") } else { format!("{top}/{host} {i}") }; let about = fs::read_to_string(format!("{p}/about.json")).ok().and_then(|s| J::parse(&s).ok()); let empty = fs::read_dir(&p).map_or(true, |mut d| d.next().is_none()); let begun = Path::new(&format!("{p}/for-{id}")).exists(); if empty || begun || about.is_some_and(|a| a["id"].str() == id) { mk(&p)?; let _ = fs::write(format!("{p}/for-{id}"), ""); unsafe { libc::lchown(c(&format!("{p}/for-{id}")).as_ptr(), UID, UID); } return Ok(p); } } Err("There are too many backups on this drive.".into())
}
fn host() -> String { let h = fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default().trim().to_string(); if h.is_empty() { "meridian".into() } else { h } }
fn now_please() -> Result<String, String> {
    if conf()["kind"].str().is_empty() { return Err("Choose where the copies should go first.".into()); } set(&[("tried", now().into())]);
    begin(false, || {
        let mut j = conf(); if j["id"].str().is_empty() { j.set("id", crypt::hex(&crypt::random(8))); save(j.clone()); } let root = place(&j)?; let base = folder(&root, j["id"].str(), &host())?;
        // a frozen view, so that files that change meanwhile are copied as they are now
        let frozen = crate::snaps::there(); if frozen { let _ = crate::snaps::thaw(SOURCE); unsafe { libc::sync(); } crate::snaps::freeze("/data/home", SOURCE)?; } let from = if frozen { format!("{SOURCE}/user") } else { "/home/user".into() };
        let r = follow(as_user(&["backup-copy", &from, &base, j["id"].str(), &host()])); if frozen { let _ = crate::snaps::thaw(SOURCE); } if j["kind"].str() == "share" { leave(&j); }
        let r = r?; log(&format!("backup: {} files, {} copied", r["files"].int(), r["copied"].int())); set(&[("last", now().into()), ("files", r["files"].clone()), ("bytes", r["bytes"].clone()), ("copied", r["copied"].clone()), ("missed", r["missed"].clone()), ("trouble", "".into()), ("result", "".into())]); Ok(())
    })
}
/// Backups on everything that is open now: folder, computer, time, files, bytes.
fn found() -> Vec<(String, J)> { let mut roots: Vec<String> = drives::list().into_iter().map(|d| d.at).filter(|a| !a.is_empty()).collect(); let j = conf(); if j["kind"].str() == "share" { if let Ok(p) = connect(&j) { roots.push(p); } } let mut v = vec![]; for r in roots { for e in fs::read_dir(format!("{r}/{FOLDER}")).into_iter().flatten().flatten() { let p = e.path().to_string_lossy().into_owned(); if let Some(a) = fs::read_to_string(format!("{p}/about.json")).ok().and_then(|s| J::parse(&s).ok()) { v.push((p, a)); } } } v.sort_by_key(|x| -x.1["time"].int()); v }
/// Make a drive empty and encrypted, for backups. It opens by itself on this computer, and with the password on others.
fn erase(id: &str, pw: &str) -> Result<String, String> {
    use std::os::fd::AsRawFd; use std::os::unix::fs::FileExt; if pw.chars().count() < crypt::SHORTEST { return Err(format!("The password needs at least {} characters.", crypt::SHORTEST)); } let k = crypt::hex(&crypt::random(32)); let job = crate::init::job;
    let u = drives::take(id, |d| { let dev = format!("/dev/{}", d.disk); job(10, "Emptying the drive"); if !d.outside { return Err("Only drives that can be taken out can be erased here.".into()); }
        { let f = fs::OpenOptions::new().write(true).custom_flags(libc::O_EXCL).open(&dev).map_err(|_| "Something still uses this drive.")?; let size = crate::init::sys(&d.disk, "size").parse::<u64>().unwrap_or(0) * 512; if size < 64 << 20 { return Err("This drive is too small.".into()); } let z = vec![0u8; 1 << 20]; f.write_all_at(&z, 0).and_then(|_| f.write_all_at(&z, size - (1 << 20))).and_then(|_| f.sync_all()).map_err(|e| format!("The drive cannot be written: {e}"))?; unsafe { libc::ioctl(f.as_raw_fd(), 0x125F as _); } }
        job(30, "Encrypting the drive"); crypt::format(&dev, crypt::BACKUP, pw, &k)?; let at = crypt::open(&dev, "backup-new", &k)?.ok_or("The drive could not be opened.")?; job(70, "Preparing the drive");
        let r = crate::init::hw("mkfs.btrfs", &["-q", "-f", "-L", FOLDER, &at]).and_then(|_| { let m = "/run/backup-new"; drives::mount(&at, m, "btrfs", 0, "").map_err(|e| e.to_string())?; unsafe { libc::chown(c(m).as_ptr(), UID, UID); libc::umount(c(m).as_ptr()); } let _ = fs::remove_dir(m); Ok(()) }); crypt::close("backup-new"); r?; crypt::volume(&dev).map(|v| v.1).ok_or("The drive could not be read again.".into()) })?;
    choose(&[("kind", "drive".into()), ("name", FOLDER.into()), ("uuid", u.as_str().into()), ("key", k.as_str().into())]); job(90, "Opening the drive"); let t = Instant::now(); while t.elapsed() < Duration::from_secs(25) { if drives::list().iter().any(|d| d.uuid == u && !d.at.is_empty()) { let _ = now_please(); return Ok("Done".into()); } std::thread::sleep(Duration::from_millis(300)); } Err("The drive was prepared but did not come back. Take it out and connect it again.".into())
}
/// A new place for the copies. The number of this computer stays the same.
fn choose(v: &[(&str, J)]) { let o = conf(); let mut j = jo! {"id": o["id"].str(), "auto": true}; for (k, x) in v { j.set(k, x.clone()); } save(j); tell(); }

pub fn call(q: &str) -> Result<String, String> {
    let (op, a) = q.split_once(' ').unwrap_or((q, "")); if !state().starts_with("/data") && !["found", "restore"].contains(&op) { return Err("Install Meridian on this computer's disk first.".into()); }
    match op {
        "drive" => { let at = drives::open(a.trim(), "")?; let d = drives::list().into_iter().find(|d| d.id == a.trim()).ok_or("That drive is not there any more.")?; if d.uuid.is_empty() || unsafe { let mut s: libc::statvfs = std::mem::zeroed(); libc::statvfs(c(&at).as_ptr(), &mut s) != 0 || s.f_flag & libc::ST_RDONLY != 0 } { return Err("This drive can only be read.".into()); } let k = if d.kind == "luks" { key(&d.uuid) } else { String::new() }; choose(&[("kind", "drive".into()), ("name", d.name.as_str().into()), ("uuid", d.uuid.as_str().into()), ("key", k.as_str().into())]); now_please() }
        "share" => { let mut l = a.splitn(3, '\n'); let (ad, u, p) = (l.next().unwrap_or("").trim(), l.next().unwrap_or("").trim(), l.next().unwrap_or("")); let (h, _, s, _) = address(ad).ok_or("Write the address like this: \\\\computer\\folder")?; let name = format!("{s} on {h}"); let v = [("kind", J::from("share")), ("name", name.as_str().into()), ("address", ad.into()), ("user", u.into()), ("pass", p.into())]; let mut j = jo! {}; for (k, x) in &v { j.set(k, x.clone()); } connect(&j)?; choose(&v); now_please() }
        "erase" => { let (id, pw) = a.split_once('\n').ok_or("Type a password.")?; let (id, pw) = (id.trim().to_string(), pw.to_string()); crate::init::start_job(move || erase(&id, &pw)) }
        "now" => now_please(), "auto" => { set(&[("auto", (a.trim() == "on").into())]); Ok(String::new()) }
        "stop" => { if let Some(r) = RUN.lock().unwrap().as_mut() { r.stop = true; if let Some(c) = &mut r.child { let _ = c.kill(); } } Ok(String::new()) }
        "forget" => { if RUN.lock().unwrap().is_some() { return Err("A backup is being made at the moment.".into()); } let j = conf(); if j["kind"].str() == "share" { leave(&j); } save(jo! {"id": j["id"].str()}); tell(); Ok(String::new()) }
        "open" => { let j = conf(); let p = place(&j)?; let h = format!("{p}/{FOLDER}"); Ok(if Path::new(&h).is_dir() { h } else { p }) }
        "found" => Ok(found().iter().map(|(p, a)| { let t = |s: &str| s.replace(['\t', '\n'], " "); format!("{}\t{}\t{}\t{}\t{}\n", t(p), t(a["host"].str()), a["time"].int(), a["files"].int(), a["bytes"].int()) }).collect()),
        "restore" => { let p = a.trim().to_string(); if !found().iter().any(|f| f.0 == p) { return Err("That backup is not there any more.".into()); } begin(true, move || { set(&[("result", "".into()), ("trouble", "".into())]); if crate::snaps::there() { crate::snaps::make("back", "Before putting a backup back")?; } let r = follow(as_user(&["backup-restore", &p, "/home/user"]))?; log(&format!("backup: {} put back", r["copied"].int())); let m = r["missed"].arr().len(); set(&[("result", J::Str(format!("Your files are back: {} of {} were missing or different. Settings that came back apply after the next start.{}", r["copied"].int(), r["files"].int(), if m > 0 { format!(" {m} could not be put back.") } else { String::new() }))), ("missed", r["missed"].clone())]); Ok(()) }) }
        _ => Err("Unknown request.".into()),
    }
}
/// Once a day, when the drive or the other computer is there. After trouble, an hour later again.
pub fn daily() { let _ = crate::snaps::thaw(SOURCE); tell(); std::thread::sleep(Duration::from_secs(90)); loop { let j = conf(); let auto = j["auto"].is_null() || j["auto"].on(); let here = j["kind"].str() == "share" || drives::list().iter().any(|d| d.uuid == j["uuid"].str() && !d.at.is_empty()); if !j["kind"].str().is_empty() && auto && here && now() - j["last"].int() > 20 * 3600 && now() - j["tried"].int() > 3600 { let _ = now_please(); } tell(); std::thread::sleep(Duration::from_secs(20)); } }

#[cfg(test)]
mod tests {
    use super::*;
    fn tree(d: &Path) -> Vec<String> { let mut v = vec![]; let mut m = vec![]; walk(d, "", "", &mut v, &mut m); v.iter().map(|x| format!("{} {:o} {} {}", x.1.strip_prefix(d).unwrap().display(), x.2.mode, x.2.link, if x.2.kind == 'f' { fs::read_to_string(&x.1).unwrap_or("?".into()) } else { String::new() })).collect() }
    #[test]
    fn names() {
        for n in ["plain.txt", "Grüße – 日本.md", "a:b?.txt", "50%", "end.", "end ", "CON", "con.txt", "com1", "a%~2", "tab\there", "..."] { let s = store_name(n.as_bytes()); assert!(!s.contains([':', '?', '\t']) && !s.ends_with(['.', ' ']), "{s}"); assert_eq!(real_name(&s).unwrap(), n.as_bytes(), "{s}"); }
        assert_eq!(store_name(b"plain.txt"), "plain.txt"); assert_eq!(real_name("a%~2.txt").unwrap(), b"a.txt"); assert_eq!(real_name("a%~12").unwrap(), b"a"); assert_eq!(real_name(&store_name(&[0xff, 0x41])).unwrap(), [0xff, 0x41]); for bad in ["..", ".", "", "%2F", "a%2Fb", "%2E%2E", "%00", "%zz", "%"] { assert!(real_name(bad).is_none(), "{bad}"); } assert!(real_path("a/%2E%2E/b").is_none());
        assert_eq!(address(r"\\My-PC\Backup folder\sub\x"), Some(("My-PC".into(), 445, "Backup folder".into(), "sub/x".into()))); assert_eq!(address("smb://10.0.2.2:4450/b"), Some(("10.0.2.2".into(), 4450, "b".into(), "".into()))); assert!(address("pc").is_none() && address("//pc/a/../b").is_none() && address("//pc/a,uid=0").is_none());
        assert_eq!(answer(b"\0\0\x84\0\0\0\0\x01\0\0\0\0\x02pc\x05local\0\0\x01\x80\x01\0\0\0\x78\0\x04\xc0\xa8\x01\x07"), Some([192, 168, 1, 7].into())); assert_eq!(answer(b"\0\0\x84\0\0\0\0\x01\0\0\0\0\x02pc"), None);
    }
    #[test]
    fn there_and_back() {
        let d = std::env::temp_dir().join(format!("mer-backup-{}", std::process::id())); let _ = fs::remove_dir_all(&d); let (h, b, n) = (d.join("home"), d.join("copies"), d.join("new")); let w = |p: &str, t: &str| { let p = h.join(p); fs::create_dir_all(p.parent().unwrap()).unwrap(); fs::write(p, t).unwrap(); };
        w("Documents/a.txt", "one"); w("Documents/A.txt", "other"); w("Documents/what?.md", "q"); w(".config/x", "secret"); w(".cache/big", "no"); w(".claude/.credentials.json", "no"); w("run.sh", "#!"); fs::set_permissions(h.join("run.sh"), fs::Permissions::from_mode(0o755)).unwrap(); fs::set_permissions(h.join(".config/x"), fs::Permissions::from_mode(0o600)).unwrap(); fs::create_dir(h.join("empty")).unwrap(); std::os::unix::fs::symlink("Documents/a.txt", h.join("link")).unwrap(); set_time(&h.join("Documents/a.txt"), 1_700_000_000);
        let r = update(&h, &b, "id", "pc").unwrap(); assert_eq!((r["files"].int(), r["copied"].int(), r["missed"].arr().len()), (5, 5, 0)); assert!(!b.join("Files/.cache").exists() && !b.join("Files/.claude/.credentials.json").exists()); assert_eq!(fs::read_to_string(b.join("Files/Documents/what%3F.md")).unwrap(), "q");
        let r = update(&h, &b, "id", "pc").unwrap(); assert_eq!(r["copied"].int(), 0); // nothing changed
        w("Documents/a.txt", "one, longer"); fs::remove_file(h.join("run.sh")).unwrap(); fs::remove_dir(h.join("empty")).unwrap(); w("empty", "now a file"); fs::remove_file(h.join("Documents/what?.md")).unwrap(); let r = update(&h, &b, "id", "pc").unwrap(); assert_eq!(r["copied"].int(), 2); let old = fs::read_dir(b.join("Older")).unwrap().next().unwrap().unwrap().path(); assert_eq!(fs::read_to_string(old.join("run.sh")).unwrap(), "#!"); assert!(old.join("Documents/what%3F.md").exists());
        fs::remove_file(b.join("Files/.config/x")).unwrap(); assert_eq!(update(&h, &b, "id", "pc").unwrap()["copied"].int(), 1); // a copy that got lost comes back
        fs::create_dir_all(n.join("Documents")).unwrap(); fs::write(n.join("mine"), "stays").unwrap(); fs::write(n.join("Documents/A.txt"), "changed here").unwrap(); let r = restore(&b, &n).unwrap(); assert_eq!(r["missed"].arr().len(), 0); fs::remove_file(n.join("mine")).unwrap(); fs::remove_dir_all(h.join(".cache")).unwrap(); assert_eq!(tree(&h), tree(&n)); assert_eq!(restore(&b, &n).unwrap()["copied"].int(), 0);
        // a list that wants to write elsewhere
        fs::write(b.join("list"), "f\t644\t0\t3\t../out\t\nf\t644\t0\t3\t%2E%2E/out\t\n").unwrap(); let r = restore(&b, &n).unwrap(); assert_eq!(r["missed"].arr().len(), 2); assert!(!d.join("out").exists()); let _ = fs::remove_dir_all(d);
    }
}
