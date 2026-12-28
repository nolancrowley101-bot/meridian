//! What an agent changed. Its changes sit in a separate folder (`up`, the upper layer of its overlay); this lists them,
//! compares them with the user's files, and applies or drops them. Everything here treats `up` as written by a stranger:
//! links are never followed, special files are ignored, and nothing is written outside the user's folder.
use std::ffi::CString;
use std::fs;
use std::io::Write;
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind { Added, Changed, Deleted }
#[derive(Clone, Debug)]
pub struct Change { pub path: String, pub kind: Kind, pub dir: bool, pub size: u64, pub warn: String }
const MOST: usize = 5000;

fn opaque(p: &Path) -> bool { let p = CString::new(p.to_string_lossy().as_bytes()).unwrap_or_default(); let mut b = [0u8; 4]; unsafe { libc::lgetxattr(p.as_ptr(), c"user.overlay.opaque".as_ptr(), b.as_mut_ptr() as _, 4) == 1 && b[0] == b'y' } }
fn names(p: &Path) -> Vec<String> { let mut v: Vec<String> = fs::read_dir(p).into_iter().flatten().flatten().filter_map(|e| e.file_name().into_string().ok()).collect(); v.sort(); v }
/// Settings, keys and other private files at the top of Home are out of an agent's reach in both directions.
fn hidden(rel: &str, home: bool) -> bool { home && rel.starts_with('.') }
/// When a file came into being: for the agent's copy of a file, the moment it first changed it.
fn born(p: &Path) -> Option<std::time::SystemTime> {
    let c = CString::new(p.to_string_lossy().as_bytes()).ok()?; let mut b = [0u8; 256]; if unsafe { libc::syscall(libc::SYS_statx, libc::AT_FDCWD, c.as_ptr(), libc::AT_SYMLINK_NOFOLLOW, 0x800, b.as_mut_ptr()) } != 0 || b[1] & 8 == 0 { return None; }
    Some(std::time::UNIX_EPOCH + std::time::Duration::new(i64::from_ne_bytes(b[80..88].try_into().unwrap()).max(0) as u64, u32::from_ne_bytes(b[88..92].try_into().unwrap()).min(999_999_999)))
}

/// Every difference between the agent's layer and the user's folder. `home`: the folder is the whole Home.
pub fn list(up: &str, base: &str, home: bool) -> Vec<Change> { let mut v = vec![]; walk(Path::new(up), Path::new(base), "", home, false, &mut v); v }
fn walk(up: &Path, base: &Path, rel: &str, home: bool, fresh: bool, out: &mut Vec<Change>) {
    let here = |n: &str| if rel.is_empty() { n.to_string() } else { format!("{rel}/{n}") };
    let mine = names(up); let lost = !fresh && !rel.is_empty() && opaque(up);
    for n in &mine {
        let r = here(n); if hidden(&r, home) || out.len() >= MOST { continue; } let (u, b) = (up.join(n), base.join(n)); let Ok(m) = fs::symlink_metadata(&u) else { continue }; let old = if fresh { None } else { fs::symlink_metadata(&b).ok() }; let t = m.file_type();
        if t.is_char_device() && m.rdev() == 0 { if let Some(o) = old { out.push(Change { path: r, kind: Kind::Deleted, dir: o.is_dir(), size: o.len(), warn: String::new() }); } continue; }
        if t.is_dir() {
            let was = old.as_ref().is_some_and(|o| o.is_dir()); if !was { let empty = names(&u).is_empty(); if empty || old.is_some() { out.push(Change { path: r.clone(), kind: if old.is_some() { Kind::Changed } else { Kind::Added }, dir: true, size: 0, warn: if old.is_some() { "replaces a file with a folder".into() } else { String::new() } }); } }
            walk(&u, &b, &r, home, !was, out); continue;
        }
        if !t.is_file() && !t.is_symlink() { continue; }
        // copied up but not really changed
        if let Some(o) = &old { if t.is_symlink() && o.is_symlink() && fs::read_link(&u).ok() == fs::read_link(&b).ok() || t.is_file() && o.is_file() && o.len() == m.len() && o.mode() & 0o777 == m.mode() & 0o777 && same(&u, &b) { continue; } }
        let mut w = vec![]; if t.is_symlink() { w.push(format!("a link to {}", fs::read_link(&u).unwrap_or_default().display())); }
        if t.is_file() && m.mode() & 0o111 != 0 && !old.as_ref().is_some_and(|o| o.mode() & 0o111 != 0) || r.contains(".git/hooks/") || r.ends_with(".git/config") { w.push("can run as a program".into()); }
        if let (Some(o), Some(b)) = (&old, born(&u)) { if o.is_dir() { w.push("replaces a folder".into()); } else if o.modified().is_ok_and(|t| t > b) { w.push("you changed this file too, after the agent did".into()); } }
        out.push(Change { path: r, kind: if old.is_some() { Kind::Changed } else { Kind::Added }, dir: false, size: m.len(), warn: w.join("; ") });
    }
    // the agent deleted this folder and made a new one: what was in the old one is gone
    if lost { for n in names(base) { if !mine.contains(&n) && !hidden(&here(&n), home) { let m = fs::symlink_metadata(base.join(&n)).ok(); out.push(Change { path: here(&n), kind: Kind::Deleted, dir: m.as_ref().is_some_and(|m| m.is_dir()), size: m.map_or(0, |m| m.len()), warn: String::new() }); } } }
}
fn same(a: &Path, b: &Path) -> bool {
    use std::io::Read; let (Ok(mut a), Ok(mut b)) = (open(a), open(b)) else { return false }; let (mut x, mut y) = (vec![0; 65536], vec![0; 65536]);
    loop { let Ok(n) = a.read(&mut x) else { return false }; if n == 0 { return b.read(&mut y).is_ok_and(|n| n == 0); } if b.read_exact(&mut y[..n]).is_err() || x[..n] != y[..n] { return false; } }
}
fn open(p: &Path) -> std::io::Result<fs::File> { fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(p) }

/// `base/rel`, making sure that no part of it leads elsewhere through a link.
fn safe(base: &Path, rel: &str, make: bool) -> Result<PathBuf, String> {
    let v: Vec<&str> = rel.split('/').collect(); if rel.is_empty() || v.iter().any(|s| s.is_empty() || *s == "." || *s == ".." || s.contains('\0')) { return Err("That path is not valid.".into()); }
    let mut p = base.to_path_buf();
    for s in &v[..v.len() - 1] { p.push(s); match fs::symlink_metadata(&p) { Ok(m) if m.is_dir() => {} Ok(_) if make => return Err(format!("{} is not a folder any more.", p.display())), Err(_) if make => fs::create_dir(&p).map_err(|e| format!("{}: {e}", p.display()))?, _ => return Err(format!("{} was not found.", p.display())) } }
    p.push(v[v.len() - 1]); Ok(p)
}
/// Move something of the user's to the Trash (the one in Files, so "Put Back" works) instead of deleting it.
pub fn trash(p: &Path, home: &str) -> Result<(), String> {
    let t = format!("{home}/.Trash"); let e = |e: std::io::Error| format!("{}: {e}", p.display()); fs::create_dir_all(format!("{t}/.origin")).map_err(e)?;
    let n = p.file_name().unwrap_or_default().to_string_lossy().into_owned(); let mut k = n.clone(); let mut i = 1; while fs::symlink_metadata(format!("{t}/{k}")).is_ok() { i += 1; k = format!("{n} {i}"); }
    fs::write(format!("{t}/.origin/{k}"), p.to_string_lossy().as_bytes()).map_err(e)?; let to = format!("{t}/{k}"); if fs::rename(p, &to).is_ok() { return Ok(()); }
    // another file system: copy, then remove
    copy(p, Path::new(&to))?; if fs::symlink_metadata(p).is_ok_and(|m| m.is_dir()) { fs::remove_dir_all(p) } else { fs::remove_file(p) }.map_err(e)
}
fn copy(a: &Path, b: &Path) -> Result<(), String> {
    let e = |e: std::io::Error| format!("{}: {e}", b.display()); let m = fs::symlink_metadata(a).map_err(e)?;
    if m.is_dir() { fs::create_dir_all(b).map_err(e)?; for n in names(a) { copy(&a.join(&n), &b.join(&n))?; } return Ok(()); }
    if m.is_symlink() { return std::os::unix::fs::symlink(fs::read_link(a).map_err(e)?, b).map_err(e); } if !m.is_file() { return Ok(()); }
    // written beside the target and renamed over it, so a crash never leaves half a file
    let t = b.with_file_name(format!(".{}.new-{}", b.file_name().unwrap_or_default().to_string_lossy().chars().take(100).collect::<String>(), std::process::id())); let _ = fs::remove_file(&t);
    let r = open(a).and_then(|mut i| { let mut o = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&t)?; std::io::copy(&mut i, &mut o)?; o.flush()?; o.set_permissions(fs::Permissions::from_mode(m.mode() & 0o777))?; o.sync_all() }).and_then(|_| fs::rename(&t, b)); if r.is_err() { let _ = fs::remove_file(&t); } r.map_err(e)
}
/// Apply one listed change to the user's folder. What it replaces or deletes goes to the Trash.
pub fn keep(up: &str, base: &str, c: &Change, home: &str) -> Result<(), String> {
    let (u, b) = (safe(Path::new(up), &c.path, false), safe(Path::new(base), &c.path, c.kind != Kind::Deleted)); let old = |b: &Path| fs::symlink_metadata(b).ok();
    if c.kind == Kind::Deleted { let Ok(b) = b else { return Ok(()) }; return if old(&b).is_some() { trash(&b, home) } else { Ok(()) }; }
    let (u, b) = (u?, b?); let m = fs::symlink_metadata(&u).map_err(|e| format!("{}: {e}", c.path))?;
    if m.is_dir() { if old(&b).is_some_and(|o| !o.is_dir()) { trash(&b, home)?; } return fs::create_dir_all(&b).map_err(|e| format!("{}: {e}", b.display())); }
    if old(&b).is_some_and(|o| o.is_dir() || o.is_symlink() || m.is_symlink()) { trash(&b, home)?; } copy(&u, &b)
}
/// Forget changes: everything when `path` is empty. Whatever is left in `up` still counts as changed.
pub fn drop_layer(store: &str) -> Result<(), String> {
    for d in ["up", "work"] {
        let p = format!("{store}/{d}"); // the kernel leaves a work folder that even its owner may not enter
        fn open_up(p: &Path) { if fs::symlink_metadata(p).is_ok_and(|m| m.is_dir()) { let _ = fs::set_permissions(p, fs::Permissions::from_mode(0o700)); for n in names(p) { open_up(&p.join(n)); } } }
        open_up(Path::new(&p)); if Path::new(&p).exists() { fs::remove_dir_all(&p).map_err(|e| format!("{p}: {e}"))?; } fs::create_dir_all(&p).map_err(|e| format!("{p}: {e}"))?;
    }
    Ok(())
}
/// Remove one change from the layer, so the user's version shows again.
pub fn forget(up: &str, c: &Change) -> Result<(), String> {
    let u = match safe(Path::new(up), &c.path, false) { Ok(u) => u, Err(_) => return Ok(()) }; let Ok(m) = fs::symlink_metadata(&u) else {
        // deleted along with its folder, which was then made anew: put the folder back to being a partial layer
        if let Some(d) = u.parent() { let p = CString::new(d.to_string_lossy().as_bytes()).unwrap_or_default(); unsafe { libc::lremovexattr(p.as_ptr(), c"user.overlay.opaque".as_ptr()); } } return Ok(()) };
    if m.is_dir() { fs::remove_dir_all(&u) } else { fs::remove_file(&u) }.map_err(|e| format!("{}: {e}", c.path))
}

// ---- line comparison ----

/// Lines with what happened to them: ' ' same, '-' removed, '+' added, '@' a gap. `None` if either side is not text.
pub fn diff(up: &str, base: &str, c: &Change) -> Option<Vec<(char, String)>> {
    use std::io::Read; let get = |root: &str| -> Option<String> { let Ok(p) = safe(Path::new(root), &c.path, false) else { return Some(String::new()) }; let Ok(f) = open(&p) else { return Some(String::new()) }; if !f.metadata().ok()?.is_file() { return None; } let mut b = vec![]; f.take(2 << 20).read_to_end(&mut b).ok()?; if b.contains(&0) { return None; } Some(String::from_utf8_lossy(&b).into_owned()) };
    let new = if c.kind == Kind::Deleted { String::new() } else { get(up)? }; let old = if c.kind == Kind::Added { String::new() } else { get(base)? }; Some(lines(&old, &new))
}
pub fn lines(old: &str, new: &str) -> Vec<(char, String)> {
    let (a, b): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect()); let s = a.iter().zip(&b).take_while(|(x, y)| x == y).count(); let e = a[s..].iter().rev().zip(b[s..].iter().rev()).take_while(|(x, y)| x == y).count();
    let (x, y) = (&a[s..a.len() - e], &b[s..b.len() - e]); let mut v: Vec<(char, &str)> = a[..s].iter().map(|l| (' ', *l)).collect(); let w = y.len() + 1;
    if x.len() * y.len() > 4_000_000 { v.extend(x.iter().map(|l| ('-', *l))); v.extend(y.iter().map(|l| ('+', *l))); } else {
        // longest common subsequence
        let mut t = vec![0u16; (x.len() + 1) * w]; for i in (0..x.len()).rev() { for j in (0..y.len()).rev() { t[i * w + j] = if x[i] == y[j] { t[(i + 1) * w + j + 1].saturating_add(1) } else { t[(i + 1) * w + j].max(t[i * w + j + 1]) }; } }
        let (mut i, mut j) = (0, 0); while i < x.len() || j < y.len() { if i < x.len() && j < y.len() && x[i] == y[j] { v.push((' ', x[i])); i += 1; j += 1; } else if i < x.len() && (j == y.len() || t[(i + 1) * w + j] >= t[i * w + j + 1]) { v.push(('-', x[i])); i += 1; } else { v.push(('+', y[j])); j += 1; } }
    }
    v.extend(a[a.len() - e..].iter().map(|l| (' ', *l)));
    // three lines of surroundings are enough
    let near: Vec<bool> = (0..v.len()).map(|i| v[i.saturating_sub(3)..(i + 4).min(v.len())].iter().any(|l| l.0 != ' ')).collect(); let mut out = vec![]; let mut gap = false;
    for (i, l) in v.iter().enumerate() { if out.len() >= 4000 { out.push(('@', "The rest is not shown.".into())); break; } if near[i] { out.push((l.0, super::work::clean(l.1).chars().take(2000).collect())); gap = false; } else if !gap { out.push(('@', String::new())); gap = true; } } out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn d(o: &str, n: &str) -> String { lines(o, n).into_iter().map(|(c, l)| format!("{c}{l}\n")).collect() }
    #[test]
    fn shows_line_changes() {
        assert_eq!(d("a\nb\nc\n", "a\nx\nc\nd\n"), " a\n-b\n+x\n c\n+d\n"); assert_eq!(d("", "n\n"), "+n\n"); assert_eq!(d("s\n", "s\n"), "@\n");
        let o: String = (0..20).map(|i| format!("{i}\n")).collect(); let r = d(&o, &o.replace("10\n", "ten\n")); assert_eq!(r, "@\n 7\n 8\n 9\n-10\n+ten\n 11\n 12\n 13\n@\n");
    }
    #[test]
    fn never_leaves_the_folder() {
        let t = std::env::temp_dir().join(format!("rev{}", std::process::id())); let _ = fs::remove_dir_all(&t); let (u, b, h) = (t.join("up"), t.join("base"), t.join("home")); for p in [&u, &b, &h, &t.join("out")] { fs::create_dir_all(p).unwrap(); }
        // the user has a link where the agent has a folder; a naive copy would write through it
        fs::create_dir(u.join("d")).unwrap(); fs::write(u.join("d/x"), "evil").unwrap(); std::os::unix::fs::symlink(t.join("out"), b.join("d")).unwrap(); let s = |p: &Path| p.to_string_lossy().into_owned();
        let c = Change { path: "d/x".into(), kind: Kind::Added, dir: false, size: 0, warn: String::new() }; assert!(keep(&s(&u), &s(&b), &c, &s(&h)).is_err()); assert!(!t.join("out/x").exists());
        for p in ["../out/x", "/etc/x", "a//b", "a/./b", ""] { assert!(safe(&b, p, true).is_err(), "{p}"); }
        // a link made by the agent is copied as a link, not as what it points to; set-user-id bits are lost
        std::os::unix::fs::symlink("/etc/passwd", u.join("l")).unwrap(); fs::write(u.join("s"), "x").unwrap(); fs::set_permissions(u.join("s"), fs::Permissions::from_mode(0o4755)).unwrap(); fs::write(b.join("s"), "mine").unwrap(); fs::write(b.join(".secret"), "").unwrap(); fs::write(u.join(".profile"), "evil").unwrap();
        let l = list(&s(&u), &s(&b), true); assert!(l.iter().all(|c| !c.path.starts_with('.'))); assert!(l.iter().any(|c| c.path == "l" && c.warn.contains("/etc/passwd")));
        for c in l.iter().filter(|c| c.path == "l" || c.path == "s") { keep(&s(&u), &s(&b), c, &s(&h)).unwrap(); } assert!(fs::symlink_metadata(b.join("l")).unwrap().is_symlink()); assert_eq!(fs::metadata(b.join("s")).unwrap().mode() & 0o7777, 0o755); assert_eq!(fs::read_to_string(b.join("s")).unwrap(), "x");
        let c = Change { path: "s".into(), kind: Kind::Deleted, dir: false, size: 0, warn: String::new() }; keep(&s(&u), &s(&b), &c, &s(&h)).unwrap(); assert!(!b.join("s").exists() && h.join(".Trash/s").exists()); let _ = fs::remove_dir_all(&t);
    }
}
