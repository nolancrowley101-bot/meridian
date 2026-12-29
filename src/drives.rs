//! USB sticks, memory cards and other drives. One that is plugged in opens by itself under /run/drives and shows up in
//! Files; disks inside the computer open when they are clicked. Encrypted ones ask for their password. Runs in the service
//! manager, as root.
use crate::init::{block_devs, c, live_medium, log, sys, UID};
use crate::json::J;
use crate::{crypt, jo};
use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::FileExt;
use std::sync::Mutex;
use std::time::Duration;

pub const AT: &str = "/run/drives";
#[derive(Clone, Default, Debug)]
pub struct Drive {
    /// Its name in the kernel, such as sdb1.
    pub id: String, pub disk: String, pub name: String, pub kind: String, pub uuid: String, pub size: u64, pub outside: bool,
    /// Where it is open; empty when it is not.
    pub at: String, pub fixed: bool, pub note: String, pub locked: bool,
}
static LIST: Mutex<Vec<Drive>> = Mutex::new(vec![]);
/// One thing at a time: opening, ejecting and erasing must not get in each other's way.
static BUSY: Mutex<()> = Mutex::new(());
pub fn list() -> Vec<Drive> { LIST.lock().unwrap_or_else(|e| e.into_inner()).clone() }
fn change(id: &str, f: impl Fn(&mut Drive)) { if let Some(d) = LIST.lock().unwrap_or_else(|e| e.into_inner()).iter_mut().find(|d| d.id == id) { f(d) } tell(); }
fn tell() { let v: Vec<J> = list().iter().map(|d| { let (f, t) = if d.at.is_empty() { (0, 0) } else { room(&d.at) }; jo! {"id": d.id.as_str(), "disk": d.disk.as_str(), "name": d.name.as_str(), "kind": d.kind.as_str(), "uuid": d.uuid.as_str(), "size": if t > 0 { t } else { d.size } as i64, "free": f as i64, "outside": d.outside, "at": d.at.as_str(), "fixed": d.fixed, "locked": d.locked, "note": d.note.as_str()} }).collect(); crate::services::report("drives", &J::Arr(v)); }
/// Free and total room where a path is.
pub fn room(p: &str) -> (u64, u64) { let mut s: libc::statvfs = unsafe { std::mem::zeroed() }; if unsafe { libc::statvfs(c(p).as_ptr(), &mut s) } != 0 { return (0, 0); } (s.f_bavail as u64 * s.f_frsize as u64, s.f_blocks as u64 * s.f_frsize as u64) }

/// What is on a device: the kind of file system, its label and its number.
pub fn look(dev: &str) -> Option<(&'static str, String, String)> {
    let f = fs::File::open(dev).ok()?; let mut b = vec![0u8; 4096]; f.read_exact_at(&mut b, 0).ok()?; let at = |o: u64, n: usize| { let mut v = vec![0u8; n]; f.read_exact_at(&mut v, o).ok().map(|_| v) };
    let (n2, n4, n8) = (|b: &[u8], i: usize| u16::from_le_bytes([b[i], b[i + 1]]) as u64, |b: &[u8], i: usize| u32::from_le_bytes(b[i..i + 4].try_into().unwrap()) as u64, |b: &[u8], i: usize| u64::from_le_bytes(b[i..i + 8].try_into().unwrap()));
    let text = |b: &[u8]| String::from_utf8_lossy(b).trim_matches(|c: char| c == '\0' || c == ' ').to_string(); let wide = |b: &[u8]| String::from_utf16_lossy(&b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()); let id = |v: u64| format!("{:04X}-{:04X}", v >> 16 & 0xffff, v & 0xffff);
    if let Some((l, u)) = crypt::volume(dev) { return Some(("luks", l, u)); }
    if &b[3..11] == b"EXFAT   " {
        let (heap, root, s, k) = (n4(&b, 88), n4(&b, 96), b[108] as u32, b[109] as u32); let mut l = String::new(); if s < 16 && k < 26 && root >= 2 { if let Some(d) = at((heap + ((root - 2) << k)) << s, 4096) { if let Some(e) = d.chunks_exact(32).take_while(|e| e[0] != 0).find(|e| e[0] == 0x83) { l = wide(&e[2..2 + (e[1] as usize).min(11) * 2]); } } } return Some(("exfat", l, id(n4(&b, 100))));
    }
    if &b[3..11] == b"NTFS    " {
        let (s, k) = (n2(&b, 11), b[13] as u64); let rec = if (b[64] as i8) < 0 { 1u64 << (-(b[64] as i8)).min(16) } else { b[64] as u64 * k * s }; let mut l = String::new();
        // the fourth record of the file table is the volume itself; its name is attribute 0x60
        if let Some(d) = (256..=65536).contains(&rec).then(|| at(n8(&b, 48).wrapping_mul(k * s).wrapping_add(3 * rec), rec as usize)).flatten().filter(|d| &d[..4] == b"FILE") { let mut o = n2(&d, 20) as usize; while o + 24 < d.len() { let (t, n) = (n4(&d, o), n4(&d, o + 4) as usize); if t == 0xffffffff || n < 24 { break; } if t == 0x60 { let (len, off) = (n4(&d, o + 16) as usize, n2(&d, o + 20) as usize); if let Some(x) = d.get(o + off..o + off + len.min(256)) { l = wide(x); } break; } o += n; } }
        return Some(("ntfs3", l, format!("{:016X}", n8(&b, 72))));
    }
    if b[510..512] == [0x55, 0xaa] && (&b[82..87] == b"FAT32" || &b[54..57] == b"FAT") {
        let wide = &b[82..87] == b"FAT32"; let (s, k, res, n) = (n2(&b, 11), b[13] as u64, n2(&b, 14), b[16] as u64); let root = if wide { (res + n * n4(&b, 36)) * s + n4(&b, 44).saturating_sub(2) * k * s } else { (res + n * n2(&b, 22)) * s };
        let l = at(root, 4096).and_then(|d| d.chunks_exact(32).take_while(|e| e[0] != 0).find(|e| e[11] & 0x3f == 8 && e[0] != 0xe5).map(|e| text(&e[..11]))).unwrap_or_else(|| text(if wide { &b[71..82] } else { &b[43..54] })); return Some(("vfat", if l == "NO NAME" { String::new() } else { l }, id(n4(&b, if wide { 67 } else { 39 }))));
    }
    if b[1024 + 0x38..1024 + 0x3a] == [0x53, 0xef] { return Some(("ext4", text(&b[1024 + 0x78..1024 + 0x88]), crypt::hex(&b[1024 + 0x68..1024 + 0x78]))); }
    if let Some(s) = at(0x10000, 1024).filter(|s| &s[0x40..0x48] == b"_BHRfS_M") { return Some(("btrfs", text(&s[0x12b..0x22b]), crypt::hex(&s[0x20..0x30]))); }
    if let Some(s) = at(32768, 80).filter(|s| &s[1..6] == b"CD001") { return Some(("iso9660", text(&s[40..72]), String::new())); } None
}
fn parent(d: &str) -> String { if sys(d, "partition").is_empty() { return d.into(); } fs::canonicalize(format!("/sys/class/block/{d}")).ok().and_then(|p| Some(p.parent()?.file_name()?.to_string_lossy().into_owned())).unwrap_or(d.into()) }
/// Everything that could be opened, without what belongs to Meridian itself.
fn devices() -> Vec<(String, String)> {
    let all = block_devs(); let data = crate::update::DATA.lock().unwrap().clone(); let mut own: Vec<String> = data.strip_prefix("/dev/").map(|d| vec![parent(d)]).unwrap_or_default(); static LIVE: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    own.extend(LIVE.get_or_init(|| live_medium().map(|m| m.1)).clone());
    all.iter().filter(|d| !["loop", "ram", "zram", "dm-", "fd", "nbd"].iter().any(|p| d.starts_with(p))).map(|d| (d.clone(), parent(d))).filter(|(d, p)| !own.contains(p) && (d != p || !all.iter().any(|x| x != d && x.starts_with(d.as_str()) && parent(x) == *d)))
        .filter(|(d, _)| { let u = sys(d, "uevent"); !["EFI", "Microsoft reserved", "BIOS boot"].iter().any(|n| u.lines().any(|l| l.starts_with("PARTNAME=") && l.contains(n))) }).collect()
}
fn free_name(want: &str) -> String { let w: String = want.chars().map(|c| if c.is_control() || c == '/' { ' ' } else { c }).collect(); let w = w.trim().trim_matches('.').to_string(); let used: Vec<String> = list().iter().map(|d| d.at.clone()).collect(); (1..).map(|i| if i == 1 { w.clone() } else { format!("{w} {i}") }).find(|n| !used.contains(&format!("{AT}/{n}"))).unwrap() }

/// Mount, and say why it did not work.
pub fn mount(src: &str, at: &str, kind: &str, flags: libc::c_ulong, opts: &str) -> std::io::Result<()> { fs::create_dir_all(at)?; if unsafe { libc::mount(c(src).as_ptr(), c(at).as_ptr(), c(kind).as_ptr(), flags | libc::MS_NOSUID | libc::MS_NODEV, c(opts).as_ptr() as _) } == 0 { Ok(()) } else { let e = std::io::Error::last_os_error(); let _ = fs::remove_dir(at); Err(e) } }
/// Open a drive. With `typed`, that is its password.
pub fn open(id: &str, typed: &str) -> Result<String, String> { let _g = BUSY.lock().unwrap_or_else(|e| e.into_inner()); open_now(id, typed) }
fn open_now(id: &str, typed: &str) -> Result<String, String> {
    let d = list().into_iter().find(|d| d.id == id).ok_or("That drive is not there any more.")?; if !d.at.is_empty() { return Ok(d.at); } let (mut dev, mut kind, mut name) = (format!("/dev/{id}"), d.kind.clone(), d.name.clone());
    if kind == "luks" {
        let key = if typed.is_empty() { crate::backup::key(&d.uuid) } else { typed.into() }; if key.is_empty() { return Err("This drive needs its password.".into()); }
        dev = crypt::open(&dev, &format!("drive-{id}"), &key)?.ok_or("That password is not right.")?; let Some((k, l, _)) = look(&dev) else { crypt::close(&format!("drive-{id}")); return Err("There is nothing Meridian can read on this drive.".into()) }; kind = k.into(); if !l.is_empty() { name = l; }
    }
    if kind == "ntfs3" { crate::drivers::load("ntfs3"); } let own = format!("uid={UID},gid={UID},fmask=0133,dmask=0022"); let opts = match kind.as_str() { "vfat" => format!("{own},iocharset=iso8859-1,utf8,shortname=mixed,flush"), "exfat" | "ntfs3" => format!("{own},iocharset=utf8"), _ => String::new() };
    let at = format!("{AT}/{}", free_name(&name)); let ro = kind == "iso9660" || sys(id, "ro") == "1"; let first = if ro { libc::MS_RDONLY } else { 0 }; let mut note = if ro { "Read only" } else { "" };
    let mut r = mount(&dev, &at, &kind, first | libc::MS_NOATIME, &opts); if r.is_err() && !ro { r = mount(&dev, &at, &kind, libc::MS_RDONLY, &opts); if r.is_ok() { note = "Read only: it was not ejected properly, or is in use by a sleeping Windows"; } }
    if let Err(e) = r { if d.kind == "luks" { crypt::close(&format!("drive-{id}")); } log(&format!("drive {id} ({kind}): {e}")); change(id, |d| d.note = "It could not be opened".into()); return Err("This drive could not be opened. It may be damaged.".into()); }
    log(&format!("drive {id} ({kind}) is open")); change(id, |d| { d.at = at.clone(); d.locked = false; d.note = note.into(); d.name = name.clone(); }); Ok(at)
}
fn close(d: &Drive, gone: bool) -> Result<(), String> {
    if !d.at.is_empty() {
        if unsafe { libc::umount2(c(&d.at).as_ptr(), if gone { libc::MNT_DETACH } else { 0 }) } != 0 && !gone { let e = std::io::Error::last_os_error(); if e.raw_os_error() == Some(libc::EBUSY) { return Err(format!("Something still uses “{}”. Close the files and windows from it, then try again.", d.name)); } if e.raw_os_error() != Some(libc::EINVAL) { return Err(e.to_string()); } }
        let _ = fs::remove_dir(&d.at);
    } if d.kind == "luks" && (!d.at.is_empty() || gone) { crypt::close(&format!("drive-{}", d.id)); } Ok(())
}
/// Close everything on the disk a drive belongs to, so that it can be pulled out.
pub fn eject(id: &str) -> Result<(), String> { if crate::backup::uses(id) { return Err("A backup is being made to this drive. Stop it first, or wait until it is done.".into()); } let _g = BUSY.lock().unwrap_or_else(|e| e.into_inner()); eject_now(id) }
fn eject_now(id: &str) -> Result<(), String> {
    let v = list(); let d = v.iter().find(|d| d.id == id).ok_or("That drive is not there any more.")?;
    for x in v.iter().filter(|x| x.disk == d.disk) { close(x, false)?; let k = x.kind == "luks"; change(&x.id, |d| { d.at.clear(); d.locked = k; d.note = if d.outside { "Can be taken out".into() } else { String::new() }; }); } Ok(())
}
/// Keep the drives as they are until the answer is dropped, with nothing open on this disk: the installer is about to write to it.
pub fn hold(disk: &str) -> Result<std::sync::MutexGuard<'static, ()>, String> { let g = BUSY.lock().unwrap_or_else(|e| e.into_inner()); if let Some(d) = list().into_iter().find(|d| d.disk == disk) { eject_now(&d.id)?; } Ok(g) }
/// Hand a whole disk over to somebody who is going to write it anew; whatever was open on it is closed.
pub fn take<T>(id: &str, f: impl FnOnce(&Drive) -> Result<T, String>) -> Result<T, String> { let _g = BUSY.lock().unwrap_or_else(|e| e.into_inner()); let d = list().into_iter().find(|d| d.id == id).ok_or("That drive is not there any more.")?; eject_now(id)?; let r = f(&d); LIST.lock().unwrap_or_else(|e| e.into_inner()).retain(|x| x.disk != d.disk); tell(); r }

/// Notice drives that come and go, for as long as the computer runs.
pub fn watch() {
    // left over from before the service manager was started again
    for l in fs::read_to_string("/proc/mounts").unwrap_or_default().lines() { if let Some(p) = l.split(' ').nth(1).filter(|p| p.starts_with(AT)) { let p = p.replace("\\040", " ").replace("\\134", "\\"); unsafe { libc::umount2(c(&p).as_ptr(), libc::MNT_DETACH); } let _ = fs::remove_dir(&p); } }
    for e in fs::read_dir("/dev/mapper").into_iter().flatten().flatten() { let n = e.file_name().to_string_lossy().into_owned(); if n.starts_with("drive-") { crypt::close(&n); } }
    let _ = fs::create_dir_all(AT); tell(); let mut seen: HashMap<String, String> = HashMap::new(); let mut n = 0u32;
    loop {
        {
            let _g = BUSY.lock().unwrap_or_else(|e| e.into_inner()); let now: Vec<(String, String)> = devices();
            for d in list() { let key = format!("{} {}", sys(&d.id, "size"), sys(&d.id, "diskseq")); if !now.iter().any(|x| x.0 == d.id) || seen.get(&d.id) != Some(&key) { log(&format!("drive {} is gone", d.id)); let _ = close(&d, true); seen.remove(&d.id); LIST.lock().unwrap_or_else(|e| e.into_inner()).retain(|x| x.id != d.id); tell(); crate::backup::tell(); } }
            seen.retain(|k, _| now.iter().any(|x| x.0 == *k));
            for (id, disk) in now {
                let key = format!("{} {}", sys(&id, "size"), sys(&id, "diskseq")); if seen.get(&id) == Some(&key) && (list().iter().any(|d| d.id == id) || n % 30 != 0) { continue; } seen.insert(id.clone(), key); let size = sys(&id, "size").parse::<u64>().unwrap_or(0) * 512; if size < 1 << 20 { continue; }
                let Some((kind, label, uuid)) = look(&format!("/dev/{id}")) else { continue }; if label == "MERIDIAN_LIVE" { continue; } let path = fs::canonicalize(format!("/sys/class/block/{id}")).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(); let outside = path.contains("/usb") || path.contains("/mmc") || sys(&disk, "removable") == "1"; let mine = kind == "luks" && !crate::backup::key(&uuid).is_empty();
                let system = label == crypt::DISK; let name = if label.is_empty() || system { format!("{} drive", crate::apps::size(size)) } else { label }; LIST.lock().unwrap_or_else(|e| e.into_inner()).push(Drive { id: id.clone(), disk, name, kind: kind.into(), uuid: uuid.clone(), size, outside, at: String::new(), fixed: !outside, note: String::new(), locked: kind == "luks" });
                if (outside && !system || mine || crate::backup::wants(&uuid)) && (kind != "luks" || mine) { if let Err(e) = open_now(&id, "") { log(&e); } } tell(); crate::backup::tell();
            }
        }
        n = n.wrapping_add(1); if n % 10 == 0 { tell(); } std::thread::sleep(Duration::from_secs(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn labels() {
        // made with the usual tools, if they are here; the label comes from the root folder, where Windows puts it
        let d = std::env::temp_dir().join(format!("mer-drives-{}", std::process::id())); fs::create_dir_all(&d).unwrap(); let mut n = 0;
        for (cmd, args, kind, label) in [("mkfs.vfat", vec!["-F", "32", "-n", "HOLIDAY"], "vfat", "HOLIDAY"), ("mkfs.vfat", vec!["-F", "16"], "vfat", ""), ("mkfs.exfat", vec!["-n", "Fotos ä"], "exfat", "Fotos ä"), ("mkfs.ntfs", vec!["-F", "-Q", "-L", "Windows Dönerstag"], "ntfs3", "Windows Dönerstag"), ("mkfs.ext4", vec!["-q", "-L", "linux"], "ext4", "linux"), ("mkfs.btrfs", vec!["-q", "-f", "-L", "big one"], "btrfs", "big one")] {
            let p = d.join(kind); let _ = fs::remove_file(&p); fs::File::create(&p).unwrap().set_len(300 << 20).unwrap(); let Ok(o) = std::process::Command::new(cmd).args(&args).arg(&p).output() else { continue }; if !o.status.success() { continue; } n += 1;
            let r = look(p.to_str().unwrap()).unwrap(); assert_eq!((r.0, r.1.as_str()), (kind, label)); assert!(!r.2.is_empty()); let _ = fs::remove_file(&p);
        } eprintln!("{n} kinds checked"); fs::write(d.join("x"), vec![7u8; 1 << 20]).unwrap(); assert!(look(d.join("x").to_str().unwrap()).is_none()); let _ = fs::remove_dir_all(d);
    }
}
