//! The room an agent works in. The kernel, not the agent's good behaviour, keeps it inside:
//!  - its own user, process, mount and (unless allowed) network namespaces, no privileges, a filter on system calls;
//!  - the system is visible read-only; saved keys, other agents and the desktop's control sockets do not exist in there;
//!  - your files appear through an overlay: the agent can change them freely, but the changes land in a separate folder
//!    until you keep them. Hidden files and folders at the top of Home look empty.
//! Stopping an agent kills process 1 of its room, and the kernel then ends everything else in it.
use super::work;
use crate::jo;
use crate::json::J;
use std::collections::HashMap;
use std::ffi::CString;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};

pub const HOME: &str = "/home/user";
/// `files`: "home", "none", "private" (a folder of its own that persists), or the path of one folder. `store` holds changes.
#[derive(Clone, Default, Debug)]
pub struct Conf { pub files: String, pub store: String, pub net: bool, pub exec: String, pub theme: String,
    /// For an app that was made for the user: the folder with its code.
    pub app: String }
impl Conf {
    fn json(&self) -> J { jo! {"files": &self.files, "store": &self.store, "net": self.net, "exec": &self.exec, "theme": &self.theme, "app": &self.app} }
    fn from(j: &J) -> Conf { let s = |k: &str| j[k].str().to_string(); Conf { files: s("files"), store: s("store"), net: j["net"].on(), exec: s("exec"), theme: s("theme"), app: s("app") } }
    /// The real folder that the agent sees through the overlay.
    pub fn base(&self) -> Option<String> { match self.files.as_str() { "home" => Some(home()), "none" | "private" | "" => None, f => Some(f.into()) } }
}
/// The user's real home folder (differs from HOME only in tests).
pub fn home() -> String { crate::config::home() }

// ---- outside: the service's handle on a room ----

type Waiting = Arc<Mutex<HashMap<u64, Sender<J>>>>;
pub struct Room { child: Mutex<Child>, input: Mutex<ChildStdin>, wait: Waiting, next: Mutex<u64> }
pub fn start(c: &Conf) -> Result<Child, String> {
    if !c.store.is_empty() { for d in ["up", "work", "home"] { std::fs::create_dir_all(format!("{}/{d}", c.store)).map_err(|e| format!("The agent's storage could not be made: {e}"))?; } }
    let me = std::env::current_exe().map_err(|e| e.to_string())?; let mut k = Command::new(me);
    k.arg("agent-room").env_clear().env("HOME", home()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).current_dir("/");
    unsafe { k.pre_exec(|| { libc::setsid(); Ok(()) }); }
    let mut k = k.spawn().map_err(|e| format!("The agent's workspace could not start: {e}"))?;
    k.stdin.as_mut().unwrap().write_all(format!("{}\n", c.json()).as_bytes()).map_err(|e| e.to_string())?; Ok(k)
}
/// Start OpenClaw in its den. Also returns the last of what it prints, for when it fails.
pub fn den(j: &J) -> Result<(Child, Arc<Mutex<Vec<u8>>>), String> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?; let mut k = Command::new(me); k.arg("agent-room").env_clear().stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).current_dir("/"); unsafe { k.pre_exec(|| { libc::setsid(); Ok(()) }); }
    let mut k = k.spawn().map_err(|e| format!("OpenClaw could not start: {e}"))?; k.stdin.as_mut().unwrap().write_all(format!("{j}\n").as_bytes()).map_err(|e| e.to_string())?;
    let tail: Arc<Mutex<Vec<u8>>> = Arc::default(); let t = tail.clone(); if let Some(mut e) = k.stderr.take() { std::thread::spawn(move || { let mut b = [0; 4096]; while let Ok(n) = e.read(&mut b) { if n == 0 { break; } let mut t = t.lock().unwrap(); t.extend(&b[..n]); let l = t.len(); if l > 65536 { t.drain(..l - 32768); } } }); } Ok((k, tail))
}
impl Room {
    pub fn open(c: &Conf) -> Result<Room, String> {
        let mut k = start(c)?; let mut out = BufReader::new(k.stdout.take().unwrap()); let mut l = String::new(); let _ = out.read_line(&mut l);
        if !J::parse(&l).unwrap_or_default()["ready"].on() { let _ = k.kill(); let mut e = String::new(); let _ = k.stderr.take().unwrap().take(2000).read_to_string(&mut e); let _ = k.wait(); return Err(format!("The agent's workspace could not start. {}", e.trim())); }
        if let Some(mut e) = k.stderr.take() { std::thread::spawn(move || { let mut b = [0; 4096]; while e.read(&mut b).is_ok_and(|n| n > 0) {} }); }
        let wait: Waiting = Arc::default(); let w = wait.clone();
        std::thread::spawn(move || { for l in out.lines() { let Ok(l) = l else { break }; if let Ok(j) = J::parse(&l) { let id = j["id"].int() as u64; let mut m = w.lock().unwrap(); if let Some(t) = m.get(&id) { let _ = t.send(j.clone()); } if j["part"].is_null() { m.remove(&id); } } } w.lock().unwrap().clear(); });
        Ok(Room { input: Mutex::new(k.stdin.take().unwrap()), child: Mutex::new(k), wait, next: Mutex::new(1) })
    }
    /// Ask for one action. `part` receives output while a command is still running.
    pub fn call(&self, mut q: J, part: &mut dyn FnMut(&str)) -> Result<J, String> {
        let id = { let mut n = self.next.lock().unwrap(); *n += 1; *n }; q.set("id", id); let (t, r) = channel(); self.wait.lock().unwrap().insert(id, t);
        let gone = "The agent's workspace was closed.".to_string(); if self.input.lock().unwrap().write_all(format!("{q}\n").as_bytes()).is_err() { self.wait.lock().unwrap().remove(&id); return Err(gone); }
        loop { match r.recv() { Ok(j) if !j["part"].is_null() => part(j["part"].str()), Ok(j) => return if j["error"].is_null() { Ok(j) } else { Err(j["error"].str().into()) }, Err(_) => return Err(gone) } }
    }
    pub fn alive(&self) -> bool { matches!(self.child.lock().unwrap().try_wait(), Ok(None)) }
    pub fn close(&self) { let mut c = self.child.lock().unwrap(); let _ = c.kill(); let _ = c.wait(); }
}
impl Drop for Room { fn drop(&mut self) { self.close() } }

// ---- inside ----

fn c(s: &str) -> CString { CString::new(s).unwrap_or_default() }
fn os(what: &str) -> String { format!("{what}: {}", std::io::Error::last_os_error()) }
fn ck(r: i64, what: &str) -> Result<(), String> { if r == 0 { Ok(()) } else { Err(os(what)) } }
fn mount(src: &str, dst: &str, ty: &str, fl: libc::c_ulong, data: &str) -> Result<(), String> {
    let p = |s: &CString| if s.is_empty() { std::ptr::null() } else { s.as_ptr() }; let (s, d, t, o) = (c(src), c(dst), c(ty), c(data)); ck(unsafe { libc::mount(p(&s), d.as_ptr(), p(&t), fl, p(&o) as _) } as _, &format!("mounting {dst}"))
}
const SAFE: libc::c_ulong = libc::MS_NOSUID | libc::MS_NODEV;
fn bind(a: &str, b: &str, ro: bool) -> Result<(), String> {
    mount(a, b, "", libc::MS_BIND | libc::MS_REC, "")?; if !ro { return Ok(()); }
    // flags the outside has set may not be lifted, only added to
    let mut v: libc::statvfs = unsafe { std::mem::zeroed() }; unsafe { libc::statvfs(c(b).as_ptr(), &mut v); }
    mount("", b, "", libc::MS_BIND | libc::MS_REMOUNT | libc::MS_RDONLY | SAFE | if v.f_flag & libc::ST_NOEXEC != 0 { libc::MS_NOEXEC } else { 0 }, "")
}
fn dir(p: &str) -> Result<(), String> { std::fs::create_dir_all(p).map_err(|e| format!("{p}: {e}")) }

/// What programs expect of any system: processes, a few devices, and places for temporary files.
fn basics(r: &str) -> Result<(), String> {
    let at = |p: &str| format!("{r}{p}");
    mount("proc", &at("/proc"), "proc", SAFE | libc::MS_NOEXEC, "")?;
    mount("tmpfs", &at("/dev"), "tmpfs", libc::MS_NOSUID | libc::MS_NOEXEC, "mode=755,size=64k")?;
    for d in ["null", "zero", "full", "random", "urandom", "tty"] { let p = at(&format!("/dev/{d}")); std::fs::write(&p, "").map_err(|e| e.to_string())?; mount(&format!("/dev/{d}"), &p, "", libc::MS_BIND, "")?; }
    dir(&at("/dev/pts"))?; mount("devpts", &at("/dev/pts"), "devpts", libc::MS_NOSUID | libc::MS_NOEXEC, "newinstance,ptmxmode=0666,mode=620")?;
    for (a, b) in [("pts/ptmx", "ptmx"), ("/proc/self/fd", "fd"), ("/proc/self/fd/0", "stdin"), ("/proc/self/fd/1", "stdout"), ("/proc/self/fd/2", "stderr")] { let _ = std::os::unix::fs::symlink(a, at(&format!("/dev/{b}"))); }
    dir(&at("/dev/shm"))?; mount("tmpfs", &at("/dev/shm"), "tmpfs", SAFE, "mode=1777,size=25%")?;
    mount("tmpfs", &at("/tmp"), "tmpfs", SAFE, "mode=1777,size=25%")?; mount("tmpfs", &at("/run"), "tmpfs", SAFE, "mode=755,size=8m")?; Ok(())
}
/// Make the finished tree the root, for good.
fn enter_tree(r: &str) -> Result<(), String> {
    std::env::set_current_dir(r).map_err(|e| e.to_string())?;
    unsafe { ck(libc::syscall(libc::SYS_pivot_root, c(".").as_ptr(), c(".").as_ptr()), "entering the workspace")?; ck(libc::umount2(c(".").as_ptr(), libc::MNT_DETACH) as _, "leaving the old root")?; }
    std::env::set_current_dir("/").map_err(|e| e.to_string())?;
    mount("", "/", "", libc::MS_BIND | libc::MS_REMOUNT | libc::MS_RDONLY | SAFE, "")
}
/// The room OpenClaw itself runs in: its own programs, its storage, and the internet. None of the user's files, no desktop.
fn build_den(j: &J) -> Result<(), String> {
    mount("", "/", "", libc::MS_REC | libc::MS_PRIVATE, "")?; let r = "/tmp"; let at = |p: &str| format!("{r}{p}"); let hold = "/dev/shm";
    mount("tmpfs", hold, "tmpfs", SAFE, "mode=700,size=1m")?; for (k, ro) in [("den", true), ("state", false), ("run", true)] { let d = format!("{hold}/{k}"); dir(&d)?; bind(j[k].str(), &d, ro)?; }
    let sub = !j["ai"].str().is_empty(); if sub { for d in ["projects", "sessions"] { dir(&format!("{}/{d}", j["login"].str()))?; } for (k, ro) in [("ai", true), ("login", false)] { let d = format!("{hold}/{k}"); dir(&d)?; bind(j[k].str(), &d, ro)?; } }
    mount("tmpfs", r, "tmpfs", SAFE, "mode=755,size=16m")?; for d in ["/proc", "/sys", "/dev", "/run/meridian", "/tmp", "/etc", "/state", HOME] { dir(&at(d))?; }
    for e in std::fs::read_dir(format!("{hold}/den")).map_err(|e| e.to_string())?.flatten() {
        let n = format!("/{}", e.file_name().to_string_lossy()); if ["/etc", "/proc", "/sys", "/dev", "/run", "/tmp", "/state", "/home"].contains(&n.as_str()) { continue; } let Ok(t) = e.file_type() else { continue };
        if t.is_symlink() { let _ = std::fs::read_link(e.path()).and_then(|l| std::os::unix::fs::symlink(l, at(&n))); } else if t.is_dir() { dir(&at(&n))?; bind(&e.path().to_string_lossy(), &at(&n), true)?; }
    }
    bind("/etc", &at("/etc"), true)?; if Path::new("/etc/meridian").is_dir() { mount("tmpfs", &at("/etc/meridian"), "tmpfs", SAFE | libc::MS_RDONLY, "mode=555,size=4k")?; }
    // the host may tell programs to look for their libraries where the image has none
    let l = "/etc/ld-musl-x86_64.path"; if Path::new(l).is_file() { let f = format!("{hold}/libs"); std::fs::write(&f, "/lib:/usr/lib").map_err(|e| e.to_string())?; bind(&f, &at(l), true)?; }
    // for a subscription: the program that belongs to it, and the folder with its login. Nothing else in that folder is
    // shown: not what the user asked before, nor their settings. It can only be the whole folder, since a login that is
    // renewed arrives as a new file
    if sub {
        dir(&at("/opt/ai"))?; bind(&format!("{hold}/ai"), &at("/opt/ai"), true)?; dir(&at("/login"))?; bind(&format!("{hold}/login"), &at("/login"), false)?;
        for e in std::fs::read_dir(at("/login")).map_err(|e| e.to_string())?.flatten() { let (p, n) = (e.path().to_string_lossy().to_string(), e.file_name()); if n == j["file"].str() || n.to_string_lossy().ends_with(".lock") { continue; } match e.file_type() { Ok(t) if t.is_dir() => mount("tmpfs", &p, "tmpfs", SAFE | libc::MS_RDONLY, "mode=555,size=4k")?, Ok(t) if t.is_file() => bind("/dev/null", &p, true)?, _ => {} } }
    }
    basics(r)?; dir(&at("/run/meridian"))?; bind(&format!("{hold}/run"), &at("/run/meridian"), true)?; bind(&format!("{hold}/state"), &at("/state"), false)?; bind(&format!("{hold}/state/book"), &at(HOME), false)?; enter_tree(r)
}
/// The room of the program that carries the website to the internet: that one program, how to find names and check
/// certificates, and nothing else. No storage, so it cannot keep anything either.
fn build_tunnel(j: &J) -> Result<(), String> {
    mount("", "/", "", libc::MS_REC | libc::MS_PRIVATE, "")?; let r = "/tmp"; let at = |p: &str| format!("{r}{p}"); let hold = "/dev/shm"; let bin = format!("{hold}/bin");
    mount("tmpfs", hold, "tmpfs", SAFE, "mode=700,size=1m")?; dir(&bin)?; bind(j["tunnel"].str(), &bin, true)?; let file = |from: &str, to: &str| -> Result<(), String> { std::fs::write(to, "").map_err(|e| e.to_string())?; bind(from, to, true) };
    let certs = std::fs::canonicalize("/etc/ssl/certs/ca-certificates.crt").map_err(|_| "The system's certificates are missing.")?; for (f, n) in [("/etc/resolv.conf", "resolv"), ("/etc/hosts", "hosts"), (&*certs.to_string_lossy(), "certs")] { if let Ok(b) = std::fs::read(f) { std::fs::write(format!("{hold}/{n}"), b).map_err(|e| e.to_string())?; } }
    mount("tmpfs", r, "tmpfs", SAFE, "mode=755,size=2m")?; for d in ["/proc", "/sys", "/dev", "/run", "/tmp", "/etc/ssl/certs", "/bin", HOME] { dir(&at(d))?; } bind(&bin, &at("/bin"), true)?;
    for (n, to) in [("resolv", "/etc/resolv.conf"), ("hosts", "/etc/hosts"), ("certs", "/etc/ssl/certs/ca-certificates.crt")] { let f = format!("{hold}/{n}"); if Path::new(&f).exists() { file(&f, &at(to))?; } } basics(r)?; enter_tree(r)
}
/// A room with one folder, which nobody can write to, and no network.
fn build_sealed(j: &J) -> Result<(), String> {
    mount("", "/", "", libc::MS_REC | libc::MS_PRIVATE, "")?; let r = "/tmp"; let at = |p: &str| format!("{r}{p}"); let hold = "/dev/shm"; mount("tmpfs", hold, "tmpfs", SAFE, "mode=700,size=1m")?; let d = format!("{hold}/it"); dir(&d)?; bind(j["sealed"].str(), &d, true)?;
    mount("tmpfs", r, "tmpfs", SAFE, "mode=755,size=1m")?; for d in ["/proc", "/sys", "/dev", "/run", "/tmp"] { dir(&at(d))?; }
    for e in std::fs::read_dir(&d).map_err(|e| e.to_string())?.flatten() { let n = format!("/{}", e.file_name().to_string_lossy()); if e.file_type().is_ok_and(|t| t.is_dir()) && !["/proc", "/sys", "/dev", "/run", "/tmp"].contains(&n.as_str()) { dir(&at(&n))?; bind(&e.path().to_string_lossy(), &at(&n), true)?; } } basics(r)?; enter_tree(r)
}
/// Build the room's file tree on a private mount and make it the root.
fn build(k: &Conf) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    mount("", "/", "", libc::MS_REC | libc::MS_PRIVATE, "")?;
    let r = "/tmp"; let at = |p: &str| format!("{r}{p}");
    // reach the real folders before the new tree covers /tmp
    let base = k.base(); if let Some(b) = &base { if !Path::new(b).is_dir() { return Err(format!("The folder {b} does not exist.")); } }
    let hold = "/dev/shm"; mount("tmpfs", hold, "tmpfs", SAFE, "mode=700,size=1m")?; for d in ["low", "store", "app"] { dir(&format!("{hold}/{d}"))?; }
    // the code of the user's own apps, to learn from or to change a copy of. What they have saved is not shown
    let mut made = vec![]; if k.exec.is_empty() { for e in std::fs::read_dir(crate::apps::made::dir()).into_iter().flatten().flatten() { let n = e.file_name().to_string_lossy().into_owned(); let c = e.path().join("code"); if n.starts_with("my-") && c.is_dir() { let d = format!("{hold}/{n}"); dir(&d)?; bind(&c.to_string_lossy(), &d, true)?; made.push(n); } } }
    if !k.app.is_empty() { bind(&k.app, &format!("{hold}/app"), true)?; }
    if let Some(b) = &base { bind(b, &format!("{hold}/low"), false)?; } if !k.store.is_empty() { bind(&k.store, &format!("{hold}/store"), false)?; }
    mount("tmpfs", r, "tmpfs", SAFE, "mode=755,size=16m")?;
    for d in ["/proc", "/sys", "/dev", "/run", "/tmp", "/etc", "/home/user", "/linux"] { dir(&at(d))?; }
    for d in ["/bin", "/sbin", "/usr", "/lib", "/lib64", "/etc", "/linux"] {
        match std::fs::symlink_metadata(d) { Ok(m) if m.is_symlink() => { let _ = std::os::unix::fs::symlink(std::fs::read_link(d).unwrap(), at(d)); } Ok(m) if m.is_dir() => { dir(&at(d))?; bind(d, &at(d), true)?; } _ => {} }
    }
    if Path::new("/etc/meridian").is_dir() { mount("tmpfs", &at("/etc/meridian"), "tmpfs", SAFE | libc::MS_RDONLY, "mode=555,size=4k")?; }
    basics(r)?;
    for n in made { let d = at(&format!("/run/apps/{n}")); dir(&d)?; bind(&format!("{hold}/{n}"), &d, true)?; }
    if !k.app.is_empty() { dir(&at("/run/user/app"))?; bind(&format!("{hold}/app"), &at("/run/user/app"), true)?; dir(&at("/run/user/kit"))?; std::fs::write(at("/run/user/kit/meridian.py"), crate::apps::made::KIT).map_err(|e| e.to_string())?; }
    dir(&at("/run/user"))?; let _ = std::fs::set_permissions(at("/run/user"), PermissionsExt::from_mode(0o700));
    if k.files == "private" { bind(&format!("{hold}/store/home"), &at(HOME), false)?; }
    else if k.files == "none" || base.is_none() { mount("tmpfs", &at(HOME), "tmpfs", SAFE, "mode=755,size=25%")?; }
    else {
        let to = if k.files == "home" { at(HOME) } else { mount("tmpfs", &at(HOME), "tmpfs", SAFE, "mode=755,size=25%")?; at(&inside(&k.files)) }; dir(&to)?;
        mount("overlay", &to, "overlay", SAFE, &format!("lowerdir={hold}/low,upperdir={hold}/store/up,workdir={hold}/store/work,userxattr"))?;
        // the user's private settings, keys and browser profile: present by name, empty inside, and never written back
        if k.files == "home" { for e in std::fs::read_dir(format!("{hold}/low")).map_err(|e| e.to_string())?.flatten() {
            let n = e.file_name().to_string_lossy().into_owned(); let Ok(t) = e.file_type() else { continue }; if !n.starts_with('.') || t.is_symlink() { continue; } let p = format!("{to}/{n}");
            if t.is_dir() { mount("tmpfs", &p, "tmpfs", SAFE, "mode=700,size=5%")?; } else { let f = at("/run/.empty"); if !Path::new(&f).exists() { std::fs::write(&f, "").map_err(|e| e.to_string())?; } mount(&f, &p, "", libc::MS_BIND, "")?; mount("", &p, "", libc::MS_BIND | libc::MS_REMOUNT | libc::MS_RDONLY | SAFE, "")?; }
        } }
    }
    enter_tree(r)
}
/// Where a chosen folder appears in the room: at its own path if that is under Home, else under /home/user by name.
pub fn inside(p: &str) -> String { match p.strip_prefix(&format!("{}/", home())) { Some(r) => format!("{HOME}/{r}"), None => format!("{HOME}/{}", p.trim_end_matches('/').rsplit('/').next().unwrap_or("folder")) } }

fn drop_powers() -> Result<(), String> {
    unsafe {
        for (r, v) in [(libc::RLIMIT_CORE, 0), (libc::RLIMIT_NPROC, 512), (libc::RLIMIT_FSIZE, 8 << 30)] { let l = libc::rlimit { rlim_cur: v, rlim_max: v }; libc::setrlimit(r as _, &l); }
        let _ = std::fs::write("/proc/self/oom_score_adj", "700"); // if memory runs out, agents go first, never the desktop
        for cap in 0..64 { libc::prctl(libc::PR_CAPBSET_DROP, cap, 0, 0, 0); }
        let head = [0x2008_0522u32, 0]; let none = [0u32; 6]; ck(libc::syscall(libc::SYS_capset, head.as_ptr(), none.as_ptr()), "dropping privileges")?;
        ck(libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) as _, "locking privileges")?;
    }
    filter()
}
/// System calls that programs in a room have no use for but that attacks on the kernel do.
fn filter() -> Result<(), String> {
    const NO: [u32; 33] = [103, 153, 163, 164, 167, 168, 169, 172, 173, 175, 176, 179, 180, 212, 227, 246, 248, 249, 250, 279, 298, 304, 313, 320, 321, 323, 425, 426, 427, 428, 430, 431, 433];
    let st = |code: u16, jt: u8, jf: u8, k: u32| libc::sock_filter { code, jt, jf, k }; let (ld, eq, ge, ret) = (0x20, 0x15, 0x35, 0x06); let (allow, kill, nosys, denied) = (0x7fff_0000, 0x8000_0000, 0x0005_0026, 0x0005_0061);
    let mut p = vec![st(ld, 0, 0, 4), st(eq, 1, 0, 0xc000_003e), st(ret, 0, 0, kill), st(ld, 0, 0, 0), st(ge, 0, 1, 0x4000_0000), st(ret, 0, 0, nosys)];
    for n in NO { p.push(st(eq, 0, 1, n)); p.push(st(ret, 0, 0, nosys)); }
    // sockets: local, IPv4, IPv6 and netlink. Others, such as the channel between a virtual machine and its host, ignore the network boundary
    p.extend([st(eq, 0, 6, 41), st(ld, 0, 0, 16), st(eq, 4, 0, 1), st(eq, 3, 0, 2), st(eq, 2, 0, 10), st(eq, 1, 0, 16), st(ret, 0, 0, denied), st(ret, 0, 0, allow)]);
    let prog = libc::sock_fprog { len: p.len() as _, filter: p.as_mut_ptr() }; ck(unsafe { libc::prctl(libc::PR_SET_SECCOMP, 2, &prog as *const _, 0, 0) } as _, "filtering system calls")
}
fn loopback() { unsafe { let s = libc::socket(libc::AF_INET, libc::SOCK_DGRAM, 0); let mut q: libc::ifreq = std::mem::zeroed(); q.ifr_name[0] = b'l' as _; q.ifr_name[1] = b'o' as _; q.ifr_ifru.ifru_flags = (libc::IFF_UP | libc::IFF_RUNNING) as _; libc::ioctl(s, libc::SIOCSIFFLAGS as _, &q); libc::close(s); } }

/// Only one OpenClaw may use its storage. Every process in the den keeps this file open and locked, so the lock is free
/// once the last of them is gone. What a killed one left behind says otherwise and is cleared away.
fn alone(state: &str, wait: bool) {
    let mut mine = false; if let Ok(f) = std::fs::OpenOptions::new().create(true).append(true).open(format!("{state}/.den")) { unsafe { let n = libc::dup(std::os::fd::AsRawFd::as_raw_fd(&f)); while { mine = libc::flock(n, libc::LOCK_EX | if wait { 0 } else { libc::LOCK_NB }) == 0; !mine } && std::io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) {} } } if !mine { return; }
    for d in std::fs::read_dir(format!("{state}/tmp")).into_iter().flatten().flatten() { for f in std::fs::read_dir(d.path()).into_iter().flatten().flatten() { let n = f.file_name(); let n = n.to_string_lossy(); if n.ends_with(".lock") && n.contains("state") && std::fs::read_to_string(f.path()).is_ok_and(|t| t.contains("\"gateway\"")) { let _ = std::fs::remove_file(f.path()); } } }
}
// `openclaw` commands run in the den of the running OpenClaw, because it only trusts what shares its process space. The
// command hands over its terminal and one end of a line on which signals go in and the result comes out.
pub fn send_fds(s: &std::os::unix::net::UnixStream, text: &str, fds: &[i32]) -> bool {
    use std::os::fd::AsRawFd; let mut b = text.as_bytes().to_vec(); b.push(b'\n'); let mut c = [0u64; 8]; let n = std::mem::size_of_val(fds); let mut io = libc::iovec { iov_base: b.as_mut_ptr() as _, iov_len: b.len() };
    unsafe { let mut m: libc::msghdr = std::mem::zeroed(); m.msg_iov = &mut io; m.msg_iovlen = 1; m.msg_control = c.as_mut_ptr() as _; m.msg_controllen = libc::CMSG_SPACE(n as u32) as _; let h = libc::CMSG_FIRSTHDR(&m); (*h).cmsg_level = libc::SOL_SOCKET; (*h).cmsg_type = libc::SCM_RIGHTS; (*h).cmsg_len = libc::CMSG_LEN(n as u32) as _; std::ptr::copy_nonoverlapping(fds.as_ptr() as *const u8, libc::CMSG_DATA(h), n); let r = libc::sendmsg(s.as_raw_fd(), &m, libc::MSG_NOSIGNAL); r > 0 && std::io::Write::write_all(&mut &*s, &b[r as usize..]).is_ok() }
}
/// The first part of a message and the files that came with it.
fn take_fds(s: &std::os::unix::net::UnixStream) -> (Vec<u8>, Vec<std::os::fd::OwnedFd>) {
    use std::os::fd::{AsRawFd, FromRawFd}; let mut b = vec![0u8; 65536]; let mut c = [0u64; 8]; let mut v = vec![]; let mut io = libc::iovec { iov_base: b.as_mut_ptr() as _, iov_len: b.len() };
    unsafe { let mut m: libc::msghdr = std::mem::zeroed(); m.msg_iov = &mut io; m.msg_iovlen = 1; m.msg_control = c.as_mut_ptr() as _; m.msg_controllen = std::mem::size_of_val(&c) as _; let r = libc::recvmsg(s.as_raw_fd(), &mut m, libc::MSG_CMSG_CLOEXEC); if r <= 0 { return (vec![], v); } b.truncate(r as usize);
        let h = libc::CMSG_FIRSTHDR(&m); if !h.is_null() && (*h).cmsg_type == libc::SCM_RIGHTS { let n = ((*h).cmsg_len as usize - libc::CMSG_LEN(0) as usize) / 4; for i in 0..n { v.push(std::os::fd::OwnedFd::from_raw_fd(std::ptr::read_unaligned((libc::CMSG_DATA(h) as *const i32).add(i)))); } } }
    (b, v)
}
static GUESTS: Mutex<Vec<(i32, std::os::unix::net::UnixStream)>> = Mutex::new(Vec::new());
fn guests(l: std::os::unix::net::UnixListener) {
    for c in l.incoming().flatten() {
        std::thread::spawn(move || {
            let (mut b, mut f) = take_fds(&c); while !b.is_empty() && b.last() != Some(&b'\n') { let mut x = [0u8; 65536]; match (&c).read(&mut x) { Ok(n) if n > 0 => b.extend(&x[..n]), _ => return } } if f.len() != 3 { return; }
            let j = J::parse(&String::from_utf8_lossy(&b)).unwrap_or_default(); let a: Vec<&str> = j["args"].arr().iter().map(|a| a.str()).collect(); if a.is_empty() { return; } let (e, o, i) = (f.pop().unwrap(), f.pop().unwrap(), f.pop().unwrap());
            let mut k = Command::new(a[0]); k.args(&a[1..]).env_clear().envs(j["env"].obj().iter().map(|(k, v)| (k.as_str(), v.str()))).current_dir(HOME).stdin(i).stdout(o).stderr(e); unsafe { k.pre_exec(|| { libc::setsid(); Ok(()) }); }
            let p = { let mut g = GUESTS.lock().unwrap(); let Ok(p) = k.spawn() else { return }; let p = p.id() as i32; if let Ok(c) = c.try_clone() { g.push((p, c)); } p }; drop(k);
            loop { let mut s = [0u8]; let n = (&c).read(&mut s).unwrap_or(0); if !GUESTS.lock().unwrap().iter().any(|g| g.0 == p) { return; } unsafe { libc::kill(-p, if n == 1 { s[0] as i32 } else { libc::SIGHUP }); } if n != 1 { return; } }
        });
    }
}
/// Entry point of `meridian agent-room`: reads its configuration as one line, closes the door behind itself, then works.
pub fn enter() -> ! {
    let die = |e: String| -> ! { eprintln!("{e}"); std::process::exit(1) };
    let mut l = vec![]; if let Ok(v) = std::env::var("MERIDIAN_DEN") { l = v.into_bytes(); } else { let mut b = [0u8]; while unsafe { libc::read(0, b.as_mut_ptr() as _, 1) } == 1 && b[0] != b'\n' { l.push(b[0]); } }
    let j = J::parse(&String::from_utf8_lossy(&l)).unwrap_or_default(); let den = !j["den"].is_null(); let mut k = Conf::from(&j); if den { k.net = true; alone(j["state"].str(), j["quiet"].on()); }
    let (u, g) = unsafe { (libc::getuid(), libc::getgid()) }; if u == 0 { die("Agents never run as the administrator.".into()); }
    let fl = libc::CLONE_NEWUSER | libc::CLONE_NEWNS | libc::CLONE_NEWPID | libc::CLONE_NEWIPC | libc::CLONE_NEWUTS | libc::CLONE_NEWCGROUP | if k.net { 0 } else { libc::CLONE_NEWNET };
    if let Err(e) = ck(unsafe { libc::unshare(fl) } as _, "The kernel refused a private workspace") { die(e); }
    for (f, v) in [("setgroups", "deny".to_string()), ("uid_map", format!("{u} {u} 1")), ("gid_map", format!("{g} {g} 1"))] { if let Err(e) = std::fs::write(format!("/proc/self/{f}"), v) { die(format!("{f}: {e}")); } }
    unsafe { libc::sethostname(b"agent".as_ptr() as _, 5); } if !k.net { loopback(); }
    let parent = |p: i32| -> ! { let mut st = 0; unsafe { while libc::waitpid(p, &mut st, 0) != p {} } std::process::exit(if libc::WIFEXITED(st) { libc::WEXITSTATUS(st) } else { 1 }) };
    match unsafe { libc::fork() } { 0 => {} p if p > 0 => parent(p), _ => die(os("fork")) }
    // process 1 of the room: ends with the service's handle, and collects processes that lost their parent
    unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0); }
    if let Err(e) = (if !j["tunnel"].is_null() { build_tunnel(&j) } else if !j["sealed"].is_null() { build_sealed(&j) } else if den { build_den(&j) } else { build(&k) }).and_then(|_| drop_powers()) { die(e); }
    match unsafe { libc::fork() } { 0 => {} p if p > 0 => { if j["quiet"].on() { // the service lets go of its end when OpenClaw should finish
            std::thread::spawn(move || { let mut b = [0u8; 64]; while unsafe { libc::read(0, b.as_mut_ptr() as _, 64) } > 0 {} unsafe { libc::kill(p, libc::SIGTERM); } std::thread::sleep(std::time::Duration::from_secs(8)); std::process::exit(1) }); }
        if den && j["quiet"].on() { let p = "/state/.run"; let _ = std::fs::remove_file(p); if let Ok(l) = std::os::unix::net::UnixListener::bind(p) { let _ = std::fs::set_permissions(p, std::os::unix::fs::PermissionsExt::from_mode(0o600)); std::thread::spawn(move || guests(l)); } }
        loop {
            let mut st = 0; let w = unsafe { libc::waitpid(-1, &mut st, 0) }; let code = if libc::WIFEXITED(st) { libc::WEXITSTATUS(st) } else { 128 + libc::WTERMSIG(st) };
            if w == p || w < 0 { std::process::exit(if libc::WIFEXITED(st) { code } else { 1 }) } let mut g = GUESTS.lock().unwrap(); if let Some(i) = g.iter().position(|g| g.0 == w) { let mut c = g.remove(i).1; let _ = c.write_all(&[code as u8]); let _ = c.shutdown(std::net::Shutdown::Both); }
        } } _ => die(os("fork")) }
    if den {
        // it leads a process group of its own: one from outside the room has no number in here, and Codex's plugin checks
        if j["quiet"].on() { unsafe { let n = libc::open(c"/dev/null".as_ptr(), libc::O_RDONLY); libc::dup2(n, 0); libc::setpgid(0, 0); } } let a: Vec<&str> = j["args"].arr().iter().map(|a| a.str()).collect(); if a.is_empty() { die("Nothing to run.".into()); }
        let e = Command::new(a[0]).args(&a[1..]).env_clear().envs(j["env"].obj().iter().map(|(k, v)| (k.as_str(), v.str()))).current_dir(HOME).exec(); die(format!("{}: {e}", a[0]))
    }
    if !j["sealed"].is_null() { let a: Vec<&str> = j["args"].arr().iter().map(|a| a.str()).collect(); if a.is_empty() { die("Nothing to run.".into()); } let e = Command::new(a[0]).args(&a[1..]).env_clear().env("LANG", "C.UTF-8").current_dir("/").exec(); die(format!("{}: {e}", a[0])) }
    let cwd = match k.files.as_str() { "home" | "none" | "private" | "" => HOME.to_string(), f => inside(f) };
    for (a, v) in [("HOME", HOME), ("USER", "user"), ("LOGNAME", "user"), ("SHELL", "/bin/sh"), ("LANG", "C.UTF-8"), ("TERM", "dumb"), ("MERIDIAN_ROOM", "1"), ("NO_COLOR", "1"), ("PAGER", "cat"), ("GIT_PAGER", "cat"), ("PATH", "/usr/bin:/bin:/usr/sbin:/sbin:/linux/.commands"), ("XDG_RUNTIME_DIR", "/run/user"), ("WAYLAND_DISPLAY", "wayland-0"), ("MERIDIAN_CONFIG", "/run/user/meridian.conf"), ("MERIDIAN_DESCRIBE", "1")] { std::env::set_var(a, v); }
    let _ = std::fs::write("/run/user/meridian.conf", format!("welcomed = true\nanimations = false\nwindow.radius = 8\nscale = 1\n{}", k.theme)); let _ = std::env::set_current_dir(&cwd);
    if !k.exec.is_empty() { let e = Command::new("/bin/sh").args(["-c", &k.exec]).exec(); die(e.to_string()); }
    work::serve(cwd)
}
/// Wait up to `ms` for a file descriptor to have something to read.
pub fn readable(fd: i32, ms: i32) -> bool { let mut p = libc::pollfd { fd, events: libc::POLLIN, revents: 0 }; unsafe { libc::poll(&mut p, 1, ms) > 0 } }
