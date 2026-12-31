//! Drivers for real computers. They are kernel modules in drivers.img; this loads the ones that the hardware asks for, with
//! the modules they need, and does the same for devices that are plugged in later. Runs in the service manager, as root.
use crate::init::{c, log, mnt};
use std::collections::HashMap;
use std::fs;
use std::os::fd::AsRawFd;
use std::path::Path;
use std::sync::OnceLock;

pub const HW: &str = "/usr/lib/hardware";
#[derive(Default)]
struct Index { dir: String, deps: HashMap<String, (String, Vec<String>)>, alias: Vec<(String, String)>, soft: HashMap<String, Vec<String>> }
fn plain(p: &str) -> String { p.rsplit('/').next().unwrap_or(p).trim_end_matches(".ko").replace('-', "_") }
fn index(dir: &str) -> Index {
    let f = |n: &str| fs::read_to_string(format!("{dir}/{n}")).unwrap_or_default(); let mut i = Index { dir: dir.into(), ..Default::default() };
    for l in f("modules.dep").lines() { if let Some((m, d)) = l.split_once(':') { i.deps.insert(plain(m), (m.into(), d.split_whitespace().map(plain).collect())); } }
    for l in f("modules.alias").lines() { let mut w = l.split_whitespace().skip(1); if let (Some(a), Some(m)) = (w.next(), w.next()) { i.alias.push((a.into(), plain(m))); } }
    for l in f("modules.softdep").lines() { let mut w = l.split_whitespace().skip(1); if let Some(m) = w.next() { i.soft.insert(plain(m), w.filter(|x| !x.ends_with(':')).map(plain).collect()); } } i
}
fn modules() -> Option<&'static Index> { static I: OnceLock<Index> = OnceLock::new(); let v = fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default(); let d = format!("/usr/lib/drivers/{}", v.trim()); if !Path::new(&d).is_dir() { return None; } Some(I.get_or_init(|| index(&d))) }
impl Index {
    /// The modules behind a name: a module itself, or everything whose pattern fits.
    fn find(&self, n: &str) -> Vec<String> {
        let p = plain(n); if self.deps.contains_key(&p) { return vec![p]; } let n = c(n); let mut v: Vec<String> = vec![];
        for (a, m) in &self.alias { if unsafe { libc::fnmatch(c(a).as_ptr(), n.as_ptr(), 0) } == 0 && !v.contains(m) { v.push(m.clone()); } } v
    }
    /// The files to load for a module, in order.
    fn order(&self, m: &str, out: &mut Vec<String>, depth: u32) { let Some((f, d)) = self.deps.get(m) else { return }; if depth > 30 || out.contains(f) { return; } for x in d.iter().rev() { self.order(x, out, depth + 1); } if !out.contains(f) { out.push(f.clone()); } }
    fn load(&self, m: &str) -> bool {
        if Path::new(&format!("/sys/module/{m}")).exists() { return true; } let mut v = vec![]; self.order(m, &mut v, 0); let mut ok = !v.is_empty();
        for f in &v { let n = plain(f); if Path::new(&format!("/sys/module/{n}")).exists() { continue; }
            let Ok(h) = fs::File::open(format!("{}/{f}", self.dir)) else { ok = false; continue }; let r = unsafe { libc::syscall(libc::SYS_finit_module, h.as_raw_fd(), c"".as_ptr(), 0) }; let e = std::io::Error::last_os_error();
            if r != 0 && e.raw_os_error() != Some(libc::EEXIST) { ok = false; if e.raw_os_error() != Some(libc::ENODEV) { log(&format!("driver {n}: {e}")); } } }
        if ok { for s in self.soft.get(m).into_iter().flatten() { if s != m { self.load(s); } } } ok
    }
}
pub fn load(name: &str) -> bool { let Some(i) = modules() else { return false }; let mut any = false; for m in i.find(name) { any |= i.load(&m); } any }
/// `modprobe -q -- NAME`, which is how the kernel itself asks for a module.
pub fn modprobe(a: &[String]) -> ! { let n = a.iter().rfind(|x| !x.starts_with('-')); std::process::exit(if n.is_some_and(|n| load(n)) { 0 } else { 1 }) }

fn devices() -> Vec<(String, String)> {
    let mut v = vec![]; for b in fs::read_dir("/sys/bus").into_iter().flatten().flatten() { for d in fs::read_dir(b.path().join("devices")).into_iter().flatten().flatten() { if let Ok(m) = fs::read_to_string(d.path().join("modalias")) { let m = m.trim().to_string(); if !m.is_empty() { v.push((m, fs::read_to_string(d.path().join("class")).unwrap_or_default().trim().to_string())); } } } } v
}
/// Opens the images and tells the kernel where modules and firmware are.
pub fn open() {
    if !crate::init::image("drivers", "Drivers were") { return; } let hw = crate::init::image("hardware", "The hardware services were"); // the image is the same everywhere, so the number in it is covered with one of this computer's own, new at every start
    if hw && fs::write("/run/machine-id", format!("{}\n", fs::read_to_string("/proc/sys/kernel/random/uuid").unwrap_or_default().trim().replace('-', ""))).is_ok() { crate::init::mnt("/run/machine-id", &format!("{HW}/etc/machine-id"), "", libc::MS_BIND, ""); } let _ = fs::write("/proc/sys/kernel/modprobe", "/usr/bin/modprobe");
    if hw { let _ = fs::write("/sys/module/firmware_class/parameters/path", format!("{HW}/lib/firmware")); for d in ["dev", "proc", "sys", "run", "tmp"] { mnt(&format!("/{d}"), &format!("{HW}/{d}"), "", libc::MS_BIND | libc::MS_REC, ""); } mnt("tmpfs", &format!("{HW}/var/lib"), "tmpfs", libc::MS_NOSUID | libc::MS_NODEV, "mode=755"); }
}
/// The graphics card comes before the desktop starts, because its driver takes the screen over from the simple one.
pub fn graphics() { if crate::init::cmdline("nomodeset") { return; } for (m, k) in devices() { if k.starts_with("0x03") { load(&m); } } }
pub fn rest() { let t = std::time::Instant::now(); let v = devices(); for (m, k) in v { if !k.starts_with("0x03") { load(&m); } } log(&format!("drivers looked up in {} ms", t.elapsed().as_millis())); }
/// A line of a message about a new device.
pub fn plugged(m: &str) { if let Some(a) = m.split('\0').find_map(|l| l.strip_prefix("MODALIAS=")) { load(a); } }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn finds_modules_and_what_they_need() {
        let d = std::env::temp_dir().join(format!("mods-{}", std::process::id())); fs::create_dir_all(&d).unwrap(); let w = |n: &str, s: &str| fs::write(d.join(n), s).unwrap();
        w("modules.dep", "kernel/net/a-b.ko: kernel/net/c.ko kernel/net/d.ko\nkernel/net/c.ko: kernel/net/d.ko\nkernel/net/d.ko:\n"); w("modules.alias", "# x\nalias pci:v00008086d*sv*sd*bc02sc80i* a-b\nalias net-pf-31 c\n"); w("modules.softdep", "# s\nsoftdep c pre: d post: a_b\n");
        let i = index(d.to_str().unwrap()); let _ = fs::remove_dir_all(d); assert_eq!(i.find("pci:v00008086d0000A0F0sv00008086sd00000074bc02sc80i00"), ["a_b"]); assert_eq!(i.find("net-pf-31"), ["c"]); assert!(i.find("usb:v1").is_empty()); assert_eq!(i.find("a-b"), ["a_b"]);
        let mut o = vec![]; i.order("a_b", &mut o, 0); assert_eq!(o, ["kernel/net/d.ko", "kernel/net/c.ko", "kernel/net/a-b.ko"]); assert_eq!(i.soft["c"], ["d", "a_b"]);
    }
}
