//! Boot. PID 1 stays tiny (mount, start the manager, reap, shut down); the manager, a separate process,
//! runs services, hands devices to the desktop user, and performs privileged requests from the desktop.
use std::ffi::CString;
use std::fs;
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{atomic::Ordering::Relaxed, Mutex};
use std::time::{Duration, Instant};

pub const UID: u32 = 1000;
const LABEL: &str = "MERIDIAN";

pub fn log(s: &str) {
    if let Ok(mut f) = fs::OpenOptions::new().write(true).open("/dev/kmsg") { let _ = f.write_all(format!("<5>meridian: {s}\n").as_bytes()); } // one write is one log line
    // the same line on the first serial port, if there is one: the simplest way to see inside a virtual machine.
    // The port stays open for good and never blocks; closing it would wait up to 30 s for a listener that may not exist.
    static SERIAL: std::sync::OnceLock<Option<fs::File>> = std::sync::OnceLock::new();
    let f = SERIAL.get_or_init(|| std::os::unix::fs::OpenOptionsExt::custom_flags(fs::OpenOptions::new().write(true), libc::O_NONBLOCK | libc::O_NOCTTY | libc::O_CLOEXEC).open("/dev/ttyS0").ok());
    if let Some(mut f) = f.as_ref() { let _ = f.write_all(format!("meridian: {s}\r\n").as_bytes()); }
}
pub fn c(s: &str) -> CString { CString::new(s.replace('\0', "")).unwrap() }
pub fn mnt(src: &str, dst: &str, ty: &str, flags: libc::c_ulong, data: &str) -> bool {
    let _ = fs::create_dir_all(dst);
    let r = unsafe { libc::mount(c(src).as_ptr(), c(dst).as_ptr(), c(ty).as_ptr(), flags, c(data).as_ptr() as _) } == 0;
    if !r { log(&format!("mount {dst}: {}", std::io::Error::last_os_error())); }
    r
}
pub fn cmdline(flag: &str) -> bool { fs::read_to_string("/proc/cmdline").unwrap_or_default().split_whitespace().any(|w| w == flag) }
pub fn run(cmd: &str, args: &[&str]) -> Result<String, String> {
    let o = Command::new(cmd).args(args).stdin(Stdio::null()).output().map_err(|e| format!("{cmd}: {e}"))?;
    if o.status.success() { Ok(String::from_utf8_lossy(&o.stdout).into()) } else { Err(format!("{} failed: {}", cmd.rsplit('/').next().unwrap(), String::from_utf8_lossy(&o.stderr).trim())) }
}

/// The kernel unpacks the system into its built-in initial file system, which can never be replaced or left. Containers
/// (`linux-run`, browser sandboxes) need a root they can switch away from, so move everything to a normal tmpfs first.
fn real_root() {
    use std::os::unix::process::CommandExt;
    if std::env::var_os("MERIDIAN_ROOT").is_some() { return; }
    let _ = fs::create_dir("/new");
    if !mnt("root", "/new", "tmpfs", 0, "mode=755,size=80%") { return; }
    let sh = |bin: &str, s: &str| Command::new(bin).args(["sh", "-c", s]).status().is_ok_and(|s| s.success());
    if !sh("/bin/busybox", "for f in /*; do [ $f = /new ] || cp -a $f /new/ || exit 1; done") { unsafe { libc::umount(c("/new").as_ptr()); } return; }
    let _ = sh("/new/bin/busybox", "for f in /*; do [ $f = /new ] || /new/bin/busybox rm -rf $f; done");
    let _ = std::env::set_current_dir("/new");
    if unsafe { libc::mount(c(".").as_ptr(), c("/").as_ptr(), std::ptr::null(), libc::MS_MOVE, std::ptr::null()) != 0 || libc::chroot(c(".").as_ptr()) != 0 } { return; }
    let _ = std::env::set_current_dir("/");
    let _ = Command::new("/init").env("MERIDIAN_ROOT", "1").exec();
}

pub fn pid1() -> ! {
    use libc::*;
    real_root();
    mnt("proc", "/proc", "proc", MS_NOSUID | MS_NODEV | MS_NOEXEC, "");
    mnt("sysfs", "/sys", "sysfs", MS_NOSUID | MS_NODEV | MS_NOEXEC, "");
    if !fs::read_to_string("/proc/mounts").unwrap_or_default().contains(" /dev devtmpfs ") { mnt("dev", "/dev", "devtmpfs", MS_NOSUID, "mode=755"); }
    mnt("devpts", "/dev/pts", "devpts", MS_NOSUID | MS_NOEXEC, "gid=5,mode=620,ptmxmode=666");
    mnt("shm", "/dev/shm", "tmpfs", MS_NOSUID | MS_NODEV, "mode=1777");
    mnt("run", "/run", "tmpfs", MS_NOSUID | MS_NODEV, "mode=755");
    mnt("tmp", "/tmp", "tmpfs", MS_NOSUID | MS_NODEV, "mode=1777");
    log("init started");
    let mut sig: sigset_t = unsafe { std::mem::zeroed() };
    unsafe { sigfillset(&mut sig); sigprocmask(SIG_BLOCK, &sig, std::ptr::null_mut()); reboot(LINUX_REBOOT_CMD_CAD_OFF); }
    let spawn = || {
        let mut cmd = Command::new("/proc/self/exe");
        cmd.arg("manager").env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin");
        unsafe { cmd.pre_exec(|| { let mut s: sigset_t = std::mem::zeroed(); sigemptyset(&mut s); sigprocmask(SIG_SETMASK, &s, std::ptr::null_mut()); Ok(()) }); }
        cmd.spawn().map(|c| c.id() as i32).unwrap_or(-1)
    };
    let mut mgr = spawn();
    // a new version that has no desktop after five minutes gives way to the one before it
    if crate::update::trying() { unsafe { alarm(300); } }
    loop {
        let s = unsafe { sigwaitinfo(&sig, std::ptr::null_mut()) };
        if s == SIGALRM {
            // while it waits for the password of the disk, nothing is wrong; the five minutes start when it is open
            let open = fs::metadata("/run/unlocked").ok().and_then(|m| m.modified().ok()?.elapsed().ok()).map_or(300, |t| t.as_secs());
            if Path::new("/run/version-good").exists() { } else if Path::new("/run/unlocking").exists() { unsafe { alarm(60); } } else if open < 300 { unsafe { alarm(300 - open as u32); } } else { log("the new version did not start properly"); halt(false); }
        }
        else if s == SIGCHLD {
            loop {
                let p = unsafe { waitpid(-1, std::ptr::null_mut(), WNOHANG) };
                if p <= 0 { break; }
                if p == mgr { log("service manager exited; restarting it"); std::thread::sleep(Duration::from_millis(500)); mgr = spawn(); }
            }
        } else if s == SIGUSR2 || s == SIGTERM || s == SIGINT {
            halt(s == SIGUSR2);
        }
    }
}
fn halt(off: bool) -> ! {
    use libc::*;
    log(if off { "powering off" } else { "restarting" });
    unsafe {
        kill(-1, SIGTERM);
        let t = Instant::now();
        while t.elapsed() < Duration::from_millis(1500) { let r = waitpid(-1, std::ptr::null_mut(), WNOHANG); if r < 0 { break; } if r == 0 { std::thread::sleep(Duration::from_millis(20)); } }
        kill(-1, SIGKILL);
        sync();
        // everything that was opened, last first, so that the disk is left in order
        let all: Vec<String> = fs::read_to_string("/proc/mounts").unwrap_or_default().lines().filter_map(|l| l.split(' ').nth(1)).filter(|m| !["/", "/proc", "/sys", "/dev"].contains(m)).map(String::from).collect();
        for m in all.iter().rev() { if umount2(c(m).as_ptr(), 0) != 0 { umount2(c(m).as_ptr(), MNT_DETACH); } }
        sync();
        reboot(if off { LINUX_REBOOT_CMD_POWER_OFF } else { LINUX_REBOOT_CMD_RESTART });
    }
    loop { std::thread::sleep(Duration::from_secs(1)); }
}

// ---- service manager ----

/// Where settings that must survive a restart live: the data partition when installed, memory when running live.
pub fn state() -> &'static str { if Path::new("/data/.meridian").exists() { "/data/etc" } else { "/etc/meridian" } }
fn chown(p: &str, uid: u32) { unsafe { libc::chown(c(p).as_ptr(), uid, uid); } }

/// The file system of a Meridian data volume, if there is one on this device: btrfs, or ext4 from the first versions.
pub fn data_volume(dev: &str) -> Option<&'static str> {
    use std::os::unix::fs::FileExt;
    let f = fs::File::open(dev).ok()?; let mut b = [0u8; 1024]; let is = |b: &[u8]| String::from_utf8_lossy(b).trim_end_matches('\0') == LABEL;
    if f.read_exact_at(&mut b, 0x10000).is_ok() && &b[0x40..0x48] == b"_BHRfS_M" && is(&b[0x12b..0x22b]) { return Some("btrfs"); }
    if f.read_exact_at(&mut b, 1024).is_ok() && b[0x38..0x3a] == [0x53, 0xef] && is(&b[0x78..0x88]) { return Some("ext4"); } None
}
pub fn block_devs() -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir("/sys/class/block").into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    v.sort(); v
}
pub fn open_data(dev: &str, kind: &str, at: &str) -> bool { mnt(dev, at, kind, libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOATIME, if kind == "btrfs" { "compress=zstd:1,discard=async" } else { "" }) }
/// Where the layer above the developer tools is, and the work folder that has to be next to it.
fn layer(data: &str) -> (String, String) { if crate::snaps::is_subvolume(&format!("{data}/linux")) { (format!("{data}/linux/up"), format!("{data}/linux/work")) } else { (format!("{data}/linux"), format!("{data}/.linux-work")) } }
fn mount_data() {
    if !cmdline("meridian.installed") { return; }
    // the manager was started again: everything is open already
    if let Ok(d) = fs::read_to_string("/run/data-device") { let (d, lock) = d.split_once(' ').unwrap_or((&d, "")); *crate::update::DATA.lock().unwrap() = d.into(); if lock == "encrypted" { *crate::crypt::OURS.lock().unwrap() = d.into(); } return; }
    // disks can take a moment to appear
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let lock = crate::crypt::find(); let typed = lock.as_ref().map(|d| unlock(d)).unwrap_or_default();
        for dev in if lock.is_some() { vec![OPEN.to_string()] } else { block_devs().into_iter().map(|d| format!("/dev/{d}")).collect() } {
            let Some(kind) = data_volume(&dev) else { continue };
            if kind == "ext4" { let _ = Command::new("/sbin/e2fsck").args(["-p", &dev]).stdout(Stdio::null()).status(); }
            if open_data(&dev, kind, "/data") {
                log(&format!("data volume on {dev}")); let part = lock.clone().unwrap_or(dev); let _ = fs::write("/run/data-device", format!("{part}{}", if lock.is_some() { " encrypted" } else { "" }));
                if let Some(d) = &lock { *crate::crypt::OURS.lock().unwrap() = d.clone(); FRESH.store(true, Relaxed); } *crate::update::DATA.lock().unwrap() = part; if let Some(e) = crate::snaps::carry_out() { log(&e); }
                let up = layer("/data").0; for (d, t) in [("/data/home", "/home"), (&up, "/linux")] { let _ = fs::create_dir_all(d); let _ = fs::create_dir_all(t); mnt(d, t, "", libc::MS_BIND, ""); }
                let _ = fs::create_dir_all("/data/etc"); crate::update::arrived();
                // going back to old settings brings an old password back; the one that opens the disk is the right one
                if !typed.is_empty() && !crate::crypt::is_recovery(&typed) && (stored().is_none() || !check(&typed)) { let _ = set_password(&typed); } return;
            }
        }
        if Instant::now() > deadline { return log("the data volume was not found"); }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// The name of the opened disk.
const OPEN: &str = "/dev/mapper/meridian";
/// The password was typed for the disk a moment ago, so the desktop does not ask for it once more.
static FRESH: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// The disk is encrypted: ask for the password on a screen of its own, before anything else starts. Returns what was typed.
fn unlock(dev: &str) -> String {
    log("waiting for the password of the disk"); let _ = fs::write("/proc/sys/kernel/printk", "3 4 1 3"); quiet_console(); fix_perms();
    let at = "/run/unlock"; let _ = fs::create_dir_all(at); chown(at, UID); let _ = fs::remove_file("/run/init.sock");
    let l = UnixListener::bind("/run/init.sock").expect("control socket"); let _ = fs::set_permissions("/run/init.sock", fs::Permissions::from_mode(0o666)); let _ = l.set_nonblocking(true);
    let start = || { let out = fs::File::create("/run/log/unlock.log").map(Stdio::from).unwrap_or(Stdio::null()); as_user(Command::new("/usr/bin/meridian").arg("server")).env("HOME", at).env("MERIDIAN_UNLOCK", "1").current_dir(at).stdin(Stdio::null()).stdout(Stdio::null()).stderr(out).spawn().ok() };
    let mut typed: Option<(String, Instant)> = None; let mut screen = start(); let mut looked = Instant::now();
    loop {
        let gone = screen.as_mut().is_none_or(|k| !matches!(k.try_wait(), Ok(None)));
        if let Some((t, since)) = &typed { if gone || since.elapsed() > Duration::from_secs(3) { if let Some(k) = &mut screen { let _ = k.kill(); let _ = k.wait(); } let t = t.clone(); let _ = fs::remove_file("/run/init.sock"); let _ = fs::write("/run/unlocked", ""); let _ = fs::remove_file("/run/unlocking"); log("the disk is open"); return t; } }
        else if gone { log("the password screen ended; starting it again"); std::thread::sleep(Duration::from_secs(1)); screen = start(); }
        if looked.elapsed() > Duration::from_millis(500) { looked = Instant::now(); fix_perms(); } // a keyboard may be connected only now
        let Ok((mut s, _)) = l.accept() else { std::thread::sleep(Duration::from_millis(25)); continue }; let _ = s.set_nonblocking(false);
        let Some(q) = hear(&mut s) else { continue }; let (cmd, arg) = q.split_once(' ').unwrap_or((q.trim(), ""));
        let r = match cmd {
            "auth" => match crate::crypt::open(dev, "meridian", arg) { Ok(Some(_)) => { typed = Some((arg.into(), Instant::now())); Ok(String::new()) } Ok(None) => Err("That password is not right.".into()), Err(e) => Err(e) },
            "ready" => { let _ = fs::write("/run/unlocking", ""); Ok(String::new()) } "haspw" => Ok("yes".into()), "poweroff" | "reboot" => request(cmd, arg), _ => Err("The disk is locked.".to_string()),
        };
        let _ = s.write_all(match r { Ok(v) => format!("ok {v}"), Err(e) => format!("err {e}") }.as_bytes());
    }
}

fn fix_perms() {
    for (dir, pre) in [("/dev/input", "event"), ("/dev/dri", "card"), ("/dev/dri", "render"), ("/dev/snd", "")] {
        for e in fs::read_dir(dir).into_iter().flatten().flatten() {
            if e.file_name().to_string_lossy().starts_with(pre) { chown(&e.path().to_string_lossy(), UID); }
        }
    }
    for e in fs::read_dir("/sys/class/backlight").into_iter().flatten().flatten() { chown(&format!("{}/brightness", e.path().display()), UID); }
    let _ = fs::set_permissions("/dev/ptmx", fs::Permissions::from_mode(0o666));
}
/// Kernel hotplug events: adjust ownership of new devices and bring new network cards up.
fn hotplug() {
    unsafe {
        let s = libc::socket(libc::AF_NETLINK, libc::SOCK_DGRAM | libc::SOCK_CLOEXEC, libc::NETLINK_KOBJECT_UEVENT);
        let mut a: libc::sockaddr_nl = std::mem::zeroed(); a.nl_family = libc::AF_NETLINK as _; a.nl_groups = 1;
        libc::bind(s, &a as *const _ as _, std::mem::size_of_val(&a) as _);
        let mut b = [0u8; 8192];
        loop {
            let n = libc::recv(s, b.as_mut_ptr() as _, b.len(), 0);
            if n <= 0 { std::thread::sleep(Duration::from_millis(200)); continue; }
            let m = String::from_utf8_lossy(&b[..n as usize]).into_owned();
            if m.starts_with("add@") || m.starts_with("change@") { crate::drivers::plugged(&m); std::thread::sleep(Duration::from_millis(20)); fix_perms(); network(); }
        }
    }
}
static NICS: Mutex<Vec<String>> = Mutex::new(vec![]);
fn network() {
    let mut up = NICS.lock().unwrap();
    for e in fs::read_dir("/sys/class/net").into_iter().flatten().flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        if n == "lo" || up.contains(&n) || !e.path().join("device").exists() || e.path().join("phy80211").exists() { continue; } // Wi-Fi has its own way in `services`
        up.push(n.clone());
        log(&format!("network interface {n}"));
        std::thread::spawn(move || loop {
            let _ = Command::new("/bin/busybox").args(["ip", "link", "set", &n, "up"]).status();
            let _ = Command::new("/bin/busybox").args(["udhcpc", "-f", "-i", &n, "-s", "/etc/udhcpc.script", "-S", "-t", "5", "-A", "10"]).stdout(Stdio::null()).stderr(Stdio::null()).status();
            std::thread::sleep(Duration::from_secs(5));
        });
    }
}
/// Hand the screen over: stop the text console drawing and stop it receiving keystrokes.
fn quiet_console() {
    if let Ok(t) = fs::OpenOptions::new().read(true).write(true).open("/dev/tty1") {
        unsafe { libc::ioctl(t.as_raw_fd(), 0x4B3A as _, 1); libc::ioctl(t.as_raw_fd(), 0x4B45 as _, 4); } // KDSETMODE graphics, KDSKBMODE off
        std::mem::forget(t);
    }
}
pub fn as_user(cmd: &mut Command) -> &mut Command {
    let env = [("HOME", "/home/user"), ("USER", "user"), ("LOGNAME", "user"), ("SHELL", "/bin/sh"), ("XDG_RUNTIME_DIR", "/run/user"), ("PATH", "/usr/bin:/bin:/usr/sbin:/sbin:/linux/.commands"), ("LANG", "C.UTF-8"), ("TERM", "xterm-256color")];
    cmd.env_clear().envs(env).current_dir("/home/user");
    unsafe { cmd.pre_exec(|| { libc::setgroups(0, std::ptr::null()); if libc::setgid(UID) != 0 || libc::setuid(UID) != 0 { return Err(std::io::Error::last_os_error()); } Ok(()) }) }
}
static SESSIONS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
fn session() {
    let mut fails = 0;
    loop {
        SESSIONS.fetch_add(1, Relaxed);
        let t = Instant::now();
        let out = fs::File::create("/run/log/session.log").map(Stdio::from).unwrap_or(Stdio::null());
        let st = as_user(Command::new("/usr/bin/meridian").arg("server")).stdin(Stdio::null()).stdout(Stdio::null()).stderr(out).status();
        log(&format!("desktop session ended: {st:?}"));
        if let Ok(l) = fs::read_to_string("/run/log/session.log") { for x in l.lines().rev().take(6).collect::<Vec<_>>().into_iter().rev() { log(x); } }
        fails = if t.elapsed() < Duration::from_secs(10) { fails + 1 } else { 0 };
        std::thread::sleep(Duration::from_millis(if fails > 3 { 5000 } else { 300 }));
    }
}

/// The agent service: always running, as the desktop user. Keys for AI services live in a file only root can read and
/// reach the service through this pipe; when the pipe closes the service ends, and everything its agents started with it.
static AGENTS: Mutex<Option<(std::process::ChildStdin, u32)>> = Mutex::new(None);
fn agent_keys() -> Vec<(String, String)> { fs::read_to_string(format!("{}/agent-keys", state())).unwrap_or_default().lines().filter_map(|l| l.split_once(' ')).map(|(a, b)| (a.to_string(), b.to_string())).collect() }
/// OpenClaw and the developer tools come as read-only images: on the disk of an installed system, otherwise on the disc or
/// stick it runs from.
pub fn image(name: &str, what: &str) -> bool {
    let at = &format!("/usr/lib/{name}"); let _ = fs::create_dir_all(at);
    let img = if let Some(own) = crate::update::image(name) { own } else if fs::read_dir("/run/medium/boot").is_ok() { format!("/run/medium/boot/{name}.img") } else {
        // the medium can take a few seconds to appear
        let t = Instant::now(); let m = loop { if let Some(m) = live_medium() { break m.0; } if t.elapsed() > Duration::from_secs(10) { log(&format!("{what} not found: no install medium")); return false; } std::thread::sleep(Duration::from_millis(250)); };
        if !mnt(&m, "/run/medium", "iso9660", libc::MS_RDONLY | libc::MS_NOSUID | libc::MS_NODEV, "") { log(&format!("{what} not found: the medium could not be read")); return false; } format!("/run/medium/boot/{name}.img")
    };
    if let Err(e) = run("/bin/busybox", &["mount", "-t", "squashfs", "-o", "ro,loop,nosuid,nodev", &img, at]) { log(&format!("{what} could not be opened: {e}")); return false; } true
}
/// The developer tools are the bottom layer of /linux. What `pkg` adds or changes goes into the layer above: on the disk of
/// an installed system, in memory otherwise.
fn tools() {
    if !image("devtools", "The developer tools were") { return; } let _ = fs::create_dir_all("/linux");
    let up = if Path::new("/data/.meridian").exists() { "/data" } else { let d = "/run/linux"; let _ = fs::create_dir_all(d); if !mnt("tmpfs", d, "tmpfs", libc::MS_NOSUID | libc::MS_NODEV, "size=60%,mode=755") { return log("There is no room for the developer tools"); } d };
    let (over, work) = layer(up); for d in [&over, &work] { let _ = fs::create_dir_all(d); }
    if !mnt("linux", "/linux", "overlay", libc::MS_NOSUID | libc::MS_NODEV, &format!("lowerdir=/usr/lib/devtools,upperdir={over},workdir={work}")) { return log(&format!("The developer tools could not be opened: {}", std::io::Error::last_os_error())); }
    if let Some(p) = crate::update::ai_tools() { crate::update::show_ai(&p); } std::thread::spawn(crate::update::claude);
    // scripts name the program that runs them by its full path, such as /bin/bash or /usr/bin/python3
    for n in fs::read_dir("/linux/.commands").into_iter().flatten().flatten() { for d in ["/usr/bin", "/bin"] { let to = Path::new(d).join(n.file_name()); if !to.exists() { let _ = fs::remove_file(&to); let _ = std::os::unix::fs::symlink(n.path(), to); } } }
    // programs expect every computer to have its own number
    if fs::read_to_string("/linux/etc/machine-id").is_ok_and(|s| s.trim().is_empty()) { let _ = fs::write("/linux/etc/machine-id", fs::read_to_string("/proc/sys/kernel/random/uuid").unwrap_or_default().replace('-', "")); }
}
fn agents() {
    image("openclaw", "OpenClaw was"); image("voice", "Speech recognition was"); tools();
    let d = "/data/agents"; let _ = fs::create_dir_all(d); chown(d, UID); let _ = fs::set_permissions(d, fs::Permissions::from_mode(0o700));
    loop {
        let out = fs::OpenOptions::new().create(true).append(true).open("/run/log/agents.log").map(Stdio::from).unwrap_or(Stdio::null());
        if let Ok(mut c) = as_user(Command::new("/usr/bin/meridian").arg("agentd")).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(out).spawn() {
            let mut p = c.stdin.take().unwrap(); { let mut g = AGENTS.lock().unwrap(); for (k, v) in agent_keys() { let _ = p.write_all(format!("{k} {v}\n").as_bytes()); } *g = Some((p, c.id())); }
            let st = c.wait(); *AGENTS.lock().unwrap() = None; log(&format!("agent service ended: {st:?}"));
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}
fn set_agent_key(name: &str, key: &str) -> Result<(), String> {
    if name.is_empty() || name.len() > 300 || !name.chars().all(|c| c.is_ascii_alphanumeric() || "-.:@_".contains(c)) { return Err("That name cannot be used.".into()); }
    if key.len() > 3000 || !key.chars().all(|c| c.is_ascii_graphic()) { return Err("That does not look like a key. Copy it again, without spaces.".into()); }
    let mut g = AGENTS.lock().unwrap(); let mut v = agent_keys(); v.retain(|k| k.0 != name); if !key.is_empty() { v.push((name.into(), key.into())); }
    let p = format!("{}/agent-keys", state()); let t = format!("{p}.new"); let _ = fs::create_dir_all(state()); let _ = fs::remove_file(&t);
    std::os::unix::fs::OpenOptionsExt::mode(fs::OpenOptions::new().write(true).create_new(true), 0o600).open(&t).and_then(|mut f| { f.write_all(v.iter().map(|(a, b)| format!("{a} {b}\n")).collect::<String>().as_bytes())?; f.sync_all() }).and_then(|_| fs::rename(&t, &p)).map_err(|e| e.to_string())?;
    if let Some((s, _)) = g.as_mut() { let _ = s.write_all(format!("{name} {key}\n").as_bytes()); } Ok(())
}

pub fn manager() -> ! {
    let _ = fs::create_dir_all("/run/log");
    let _ = fs::create_dir_all("/run/user"); chown("/run/user", UID); let _ = fs::set_permissions("/run/user", fs::Permissions::from_mode(0o700));
    mount_data();
    let first = !Path::new("/home/user").exists() || fs::read_dir("/home/user").map_or(true, |mut d| d.next().is_none());
    if first {
        let _ = Command::new("/bin/busybox").args(["mkdir", "-p", "/home/user"]).status();
        let _ = Command::new("/bin/busybox").args(["cp", "-a", "/etc/skel/.", "/home/user/"]).status();
        let _ = Command::new("/bin/busybox").args(["chown", "-R", "1000:1000", "/home/user"]).status();
    }
    let host = fs::read_to_string(format!("{}/hostname", state())).unwrap_or("meridian".into());
    let _ = fs::write("/proc/sys/kernel/hostname", host.trim());
    let _ = fs::write("/proc/sys/kernel/printk", "3 4 1 3");
    let _ = Command::new("/bin/busybox").args(["ip", "link", "set", "lo", "up"]).status();
    crate::drivers::open(); crate::drivers::graphics();
    quiet_console();
    fix_perms();
    std::thread::spawn(hotplug);
    network();
    std::thread::spawn(|| { crate::drivers::rest(); fix_perms(); network(); crate::services::start(); });
    if cmdline("meridian.debug") {
        std::thread::spawn(|| loop {
            let Ok(t) = fs::OpenOptions::new().read(true).write(true).open("/dev/ttyS0") else { return };
            let _ = Command::new("/bin/busybox").arg("sh").env("PS1", "# ").env("HOME", "/root").stdin(t.try_clone().unwrap()).stdout(t.try_clone().unwrap()).stderr(t).status();
            std::thread::sleep(Duration::from_secs(1));
        });
    }
    std::thread::spawn(crate::drives::watch); std::thread::spawn(crate::backup::daily);
    std::thread::spawn(session);
    std::thread::spawn(agents);
    if crate::update::installed() { std::thread::spawn(crate::update::watch); std::thread::spawn(crate::snaps::daily); }
    // Linux apps have their own root folder but share /run, so this is how an outside agent there reaches `meridian mcp`
    if fs::write("/run/meridian", "").is_ok() { mnt("/usr/bin/meridian", "/run/meridian", "", libc::MS_BIND, ""); }
    let _ = fs::remove_file("/run/init.sock");
    let l = UnixListener::bind("/run/init.sock").expect("control socket");
    let _ = fs::set_permissions("/run/init.sock", fs::Permissions::from_mode(0o666));
    log("system ready");
    for s in l.incoming().flatten() { std::thread::spawn(move || serve(s)); }
    std::process::exit(1)
}

/// What a program of the desktop user, or of root, has to say.
fn hear(s: &mut UnixStream) -> Option<String> {
    let mut cr: libc::ucred = unsafe { std::mem::zeroed() };
    let mut n = std::mem::size_of_val(&cr) as libc::socklen_t;
    unsafe { libc::getsockopt(s.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, &mut cr as *mut _ as _, &mut n); }
    if cr.uid != 0 && cr.uid != UID { let _ = s.write_all(b"err Not allowed."); return None; }
    let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
    let mut q = String::new();
    s.take(4096).read_to_string(&mut q).ok()?; Some(q)
}
fn serve(mut s: UnixStream) {
    let Some(q) = hear(&mut s) else { return };
    let (cmd, arg) = q.split_once(' ').unwrap_or((q.trim(), ""));
    let r = request(cmd, arg);
    let _ = s.write_all(match r { Ok(v) => format!("ok {v}"), Err(e) => format!("err {e}") }.as_bytes());
}

extern "C" { fn crypt(key: *const libc::c_char, salt: *const libc::c_char) -> *mut libc::c_char; }
static CRYPT: Mutex<()> = Mutex::new(());
fn hash(pw: &str, salt: &str) -> Option<String> {
    let _g = CRYPT.lock().ok()?; // crypt() uses a static buffer
    unsafe { let p = crypt(c(pw).as_ptr(), c(salt).as_ptr()); if p.is_null() { None } else { Some(std::ffi::CStr::from_ptr(p).to_string_lossy().into()) } }
}
fn stored() -> Option<String> { fs::read_to_string(format!("{}/password", state())).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) }
fn check(pw: &str) -> bool {
    match stored() { None => true, Some(h) => { let ok = hash(pw, &h).is_some_and(|x| x.len() == h.len() && x.bytes().zip(h.bytes()).fold(0, |a, (p, q)| a | (p ^ q)) == 0); if !ok { std::thread::sleep(Duration::from_millis(700)); } ok } }
}
fn set_password(new: &str) -> Result<(), String> { let _ = fs::create_dir_all(state()); write_password(state(), new) }
fn write_password(dir: &str, new: &str) -> Result<(), String> {
    let p = format!("{dir}/password");
    if new.is_empty() { let _ = fs::remove_file(p); return Ok(()); }
    let mut r = [0u8; 12]; fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut r)).map_err(|e| e.to_string())?;
    let salt: String = r.iter().map(|b| b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789./"[(b & 63) as usize] as char).collect();
    let h = hash(new, &format!("$6$rounds=60000${salt}$")).filter(|h| h.starts_with("$6$")).ok_or("Could not protect the password.")?;
    fs::write(&p, h).map_err(|e| e.to_string())?;
    let _ = fs::set_permissions(&p, fs::Permissions::from_mode(0o600)); Ok(())
}

/// The recovery key of the disk counts as the password, for somebody who forgot theirs.
fn by_recovery(typed: &str) -> bool { crate::crypt::is_recovery(typed) && crate::crypt::ours().is_some_and(|d| crate::crypt::check(&d, typed)) }

static JOB: Mutex<(u32, String, bool)> = Mutex::new((0, String::new(), false)); // percent, message, running
pub fn job(p: u32, m: &str) { let mut j = JOB.lock().unwrap(); j.0 = p; j.1 = m.into(); }
pub fn start_job(f: impl FnOnce() -> Result<String, String> + Send + 'static) -> Result<String, String> {
    { let mut j = JOB.lock().unwrap(); if j.2 { return Err("Another task is still running.".into()); } *j = (0, "Starting".into(), true); }
    std::thread::spawn(move || { let r = f(); let mut j = JOB.lock().unwrap(); match r { Ok(m) => { j.0 = 100; j.1 = m } Err(e) => { log(&e); j.0 = 101; j.1 = e } } j.2 = false; });
    Ok(String::new())
}

/// The desktop reported that it is up. If it still runs a little later, this version of the system is good.
fn settled() { static ONCE: std::sync::Once = std::sync::Once::new(); ONCE.call_once(|| { std::thread::spawn(|| loop { let n = SESSIONS.load(Relaxed); std::thread::sleep(Duration::from_secs(20)); if SESSIONS.load(Relaxed) == n { crate::update::confirm(); return; } }); }); }
fn request(cmd: &str, arg: &str) -> Result<String, String> {
    let sig = |s| { unsafe { libc::kill(1, s); } Ok(String::new()) };
    match cmd {
        "poweroff" => sig(libc::SIGUSR2),
        "reboot" => sig(libc::SIGTERM),
        "sleep" => crate::services::sleep(),
        "wifi" => crate::services::wifi_call(arg.trim_end_matches('\n')),
        "bluetooth" => crate::services::blue_call(arg.trim()),
        "sound" => crate::services::sound_call(arg.trim()),
        "mic" => crate::services::mic(arg.trim()),
        "auth" => if check(arg) || by_recovery(arg) { Ok(String::new()) } else { Err("That password is not right.".into()) },
        "ready" => { settled(); log(&format!("desktop ready: {}", arg.chars().filter(|c| !c.is_control()).take(300).collect::<String>())); Ok(String::new()) }
        "haspw" if arg == "start" && FRESH.swap(false, Relaxed) => Ok("no".into()),
        "haspw" => Ok(if stored().is_some() { "yes" } else { "no" }.into()),
        "passwd" => {
            let (o, n) = arg.split_once('\n').ok_or("Bad request.")?; if !check(o) && !by_recovery(o) { return Err("The current password is not right.".into()); }
            if let Some(d) = crate::crypt::ours() { if n.chars().count() < crate::crypt::SHORTEST { return Err(if n.is_empty() { "This computer's disk is encrypted, so it needs a password.".into() } else { format!("The password also opens the disk, so it needs at least {} characters.", crate::crypt::SHORTEST) }); } crate::crypt::change(&d, o, n)?; }
            set_password(n).map(|_| String::new())
        }
        "encrypted" => Ok(if crate::crypt::ours().is_some() { "yes" } else { "no" }.into()),
        "recovery" => crate::crypt::renew(&crate::crypt::ours().ok_or("This disk is not encrypted.")?, arg),
        "hostname" => {
            let h = arg.trim();
            if h.is_empty() || h.len() > 40 || !h.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') || h.starts_with('-') { return Err("Use letters, numbers and hyphens only.".into()); }
            let _ = fs::create_dir_all(state()); fs::write(format!("{}/hostname", state()), h).map_err(|e| e.to_string())?;
            fs::write("/proc/sys/kernel/hostname", h).map_err(|e| e.to_string())?; Ok(String::new())
        }
        "mode" => Ok(if state().starts_with("/data") { "installed" } else { "live" }.into()),
        "agentkey" => { let (n, k) = arg.trim_end_matches('\n').split_once(' ').unwrap_or((arg.trim(), "")); set_agent_key(n, k.trim()).map(|_| String::new()) }
        "agents" if arg == "restart" => { match AGENTS.lock().unwrap().as_ref() { Some((_, p)) => { unsafe { libc::kill(*p as i32, libc::SIGKILL); } Ok(String::new()) } None => Ok(String::new()) } }
        "disks" => Ok(disks()),
        "drive" => { let (op, a) = arg.split_once(' ').unwrap_or((arg, "")); let (id, pw) = a.split_once('\n').unwrap_or((a, "")); match op { "open" => crate::drives::open(id.trim(), pw), "eject" => crate::drives::eject(id.trim()).map(|_| String::new()), _ => Err("Unknown request.".into()) } }
        "backup" => crate::backup::call(arg),
        "update" => match arg.trim() { "" | "status" => Ok(crate::update::status()), "check" => start_job(|| { job(20, "Asking for new versions"); crate::update::check().map(|_| "Done".into()) }), "get" => start_job(crate::update::apply), "previous" => crate::update::previous().map(|_| String::new()), "claude" => Ok(crate::update::claude_status()), _ => Err("Unknown request.".into()) },
        "snap" => {
            let (op, a) = arg.trim().split_once(' ').unwrap_or((arg.trim(), "")); use crate::snaps::*;
            match op {
                "list" => Ok(list().iter().map(|s| format!("{}\t{}\t{}\t{}\n", s.id, s.time, s.kind, s.label)).collect::<String>() + &{ let (f, t) = room(); format!("room\t{f}\t{t}\t{}", if there() { "yes" } else { "no" }) }),
                "make" => make("own", if a.trim().is_empty() { "Made by you" } else { a.trim() }), "agent" => make("agent", &format!("Before keeping what {} did", if a.trim().is_empty() { "an agent" } else { a.trim() })),
                "remove" => remove(a.trim()).map(|_| String::new()), "back" => { let (id, w) = a.trim().split_once(' ').ok_or("Choose what should go back.")?; plan(id, w).map(|_| String::new()) } _ => Err("Unknown request.".into())
            }
        }
        "job" => { let mut j = JOB.lock().unwrap(); let r = format!("{} {}", j.0, j.1); if let (100, Some((a, _))) = (j.0, j.1.split_once('\n')) { j.1 = a.into(); } Ok(r) } // a recovery key is told once
        "install" => { let (a, pw) = arg.split_once('\n').unwrap_or((arg, "")); let (d, how) = a.trim().split_once(' ').unwrap_or((a.trim(), "")); let (d, how, pw) = (d.to_string(), how.to_string(), pw.to_string()); start_job(move || install(&d, &how, &pw)) }
        "pkg" => {
            let w: Vec<String> = arg.split_whitespace().map(String::from).collect();
            if w.len() < 2 || !["add", "del"].contains(&w[0].as_str()) || !w[1..].iter().all(|p| p.starts_with(|c: char| c.is_ascii_alphanumeric()) && p.chars().all(|c| c.is_ascii_alphanumeric() || "-_.+".contains(c))) { return Err("Unknown package request.".into()); }
            start_job(move || {
                job(10, "Working"); let _ = crate::snaps::make("programs", &format!("Before {} {}", if w[0] == "add" { "adding" } else { "removing" }, w[1..].join(", ")));
                let a: Vec<&str> = w.iter().map(|s| s.as_str()).collect();
                run("/usr/bin/pkg", &a).map(|_| "Done".into())
            })
        }
        _ => Err("Unknown request.".into()),
    }
}

// ---- installer ----

pub fn sys(d: &str, f: &str) -> String { fs::read_to_string(format!("/sys/class/block/{d}/{f}")).unwrap_or_default().trim().into() }
/// The disk holding the live medium, so it is never offered as an install target.
pub fn live_medium() -> Option<(String, String)> {
    use std::os::unix::fs::FileExt;
    for d in block_devs() {
        let Ok(f) = fs::File::open(format!("/dev/{d}")) else { continue };
        let mut b = [0u8; 80];
        if f.read_exact_at(&mut b, 32768).is_ok() && &b[1..6] == b"CD001" && b[40..].starts_with(b"MERIDIAN_LIVE") {
            let disk = fs::canonicalize(format!("/sys/class/block/{d}")).ok().filter(|_| !sys(&d, "partition").is_empty()).and_then(|p| p.parent().map(|p| p.file_name().unwrap().to_string_lossy().into_owned())).unwrap_or(d.clone());
            return Some((format!("/dev/{d}"), disk));
        }
    }
    None
}
fn targets() -> Vec<(String, u64, String)> {
    let live = live_medium().map(|m| m.1);
    block_devs().into_iter().filter(|d| sys(d, "partition").is_empty() && !["loop", "ram", "sr", "fd", "zram", "dm", "md"].iter().any(|p| d.starts_with(p)) && Some(d) != live.as_ref() && sys(d, "ro") != "1")
        .map(|d| { let s = sys(&d, "size").parse::<u64>().unwrap_or(0) * 512; let m = sys(&d, "device/model"); (d, s, m) }).filter(|d| d.1 >= 8 << 30).collect()
}
fn part(disk: &str, n: u32) -> String { if disk.ends_with(|c: char| c.is_ascii_digit()) { format!("/dev/{disk}p{n}") } else { format!("/dev/{disk}{n}") } }
fn disks() -> String { targets().iter().map(|(d, s, m)| format!("{d}\t{s}\t{m}\t{}\n", data_volume(&part(d, 3)).unwrap_or(if locked(&part(d, 3)) { "encrypted" } else { "" }))).collect() }
fn locked(dev: &str) -> bool { crate::crypt::volume(dev).is_some_and(|v| v.0 == crate::crypt::DISK) }
/// Whether something on the disk is in use: mounted, or opened with its password.
fn busy(disk: &str) -> bool {
    fs::read_to_string("/proc/mounts").unwrap_or_default().lines().any(|l| l.starts_with(&format!("/dev/{disk}")))
        || block_devs().iter().filter(|d| d.starts_with(disk)).any(|d| fs::read_dir(format!("/sys/class/block/{d}/holders")).is_ok_and(|mut h| h.next().is_some()))
}
/// Programs from the hardware image run with that image as their root.
pub fn hw(cmd: &str, args: &[&str]) -> Result<String, String> { run("/bin/busybox", &[&["chroot", "/usr/lib/hardware", cmd], args].concat()).map_err(|e| e.replacen("busybox", cmd, 1)) }

/// Puts Meridian on a disk. `how` is "keep" when the disk already has it and only the system is replaced, or "encrypt".
fn install(disk: &str, how: &str, pw: &str) -> Result<String, String> {
    use std::io::{Seek, SeekFrom};
    let (_, size, _) = targets().into_iter().find(|t| t.0 == disk).ok_or("That disk is not available.")?;
    let _held = crate::drives::hold(disk)?; let (keep, encrypt) = (how == "keep", how == "encrypt"); if busy(disk) { return Err("That disk is in use.".into()); } if encrypt && pw.chars().count() < crate::crypt::SHORTEST { return Err(format!("The password needs at least {} characters.", crate::crypt::SHORTEST)); }
    let (iso, _) = live_medium().ok_or("The install medium was not found. Keep the USB stick or disc connected.")?;
    let e = |e: std::io::Error| e.to_string(); let p = |n: u32| part(disk, n); const NEW: &str = "meridian-new";
    let open = |pw: &str| crate::crypt::open(&p(3), NEW, pw)?.ok_or("That password is not right.".to_string()); let mut vol = p(3); if keep && locked(&vol) { job(3, "Opening the disk"); vol = open(pw)?; }
    let old = data_volume(&vol); if keep && old.is_none() { crate::crypt::close(NEW); return Err("There is no Meridian on that disk.".into()); }
    job(5, "Reading the install medium");
    let undo = |r: Result<String, String>| { for m in ["/run/target/esp", "/run/target/data", "/run/live"] { unsafe { libc::umount(c(m).as_ptr()); } } if encrypt || locked(&p(3)) { crate::crypt::close(NEW); } r };
    if !mnt(&iso, "/run/live", "iso9660", libc::MS_RDONLY, "") { return undo(Err("The install medium could not be read.".into())); }
    let mut go = || -> Result<String, String> {
        let boot = fs::read("/run/live/boot/install/boot.img").map_err(e)?;
        let mut core = fs::read("/run/live/boot/install/core.img").map_err(e)?;
        job(10, if keep { "Replacing the boot loader" } else { "Partitioning the disk" });
        let mut f = fs::OpenOptions::new().read(true).write(true).open(format!("/dev/{disk}")).map_err(e)?;
        let sectors = size / 512;
        let (mbr, primary, backup) = gpt(sectors, &boot);
        // first-stage loader: tell GRUB's core where the rest of itself lives (LBA 2049 onwards)
        core.resize(core.len().div_ceil(512) * 512, 0);
        if core.len() > 2048 * 512 || core.len() < 1024 { return Err("The boot loader image is not usable.".into()); }
        let rest = (core.len() / 512 - 1) as u16;
        core[0x1f4..0x1fc].copy_from_slice(&2049u64.to_le_bytes()); core[0x1fc..0x1fe].copy_from_slice(&rest.to_le_bytes()); core[0x1fe..0x200].copy_from_slice(&0x820u16.to_le_bytes());
        if !keep { f.write_all(&mbr).and_then(|_| f.write_all(&primary)).map_err(e)?; f.seek(SeekFrom::Start((sectors - 33) * 512)).and_then(|_| f.write_all(&backup)).map_err(e)?; }
        f.seek(SeekFrom::Start(2048 * 512)).and_then(|_| f.write_all(&core)).map_err(e)?;
        f.sync_all().map_err(e)?;
        if !keep && unsafe { libc::ioctl(f.as_raw_fd(), 0x125F as _) } != 0 { return Err("The disk is busy. Restart and try again.".into()); }
        drop(f);
        let t = Instant::now(); while !Path::new(&p(3)).exists() { if t.elapsed() > Duration::from_secs(10) { return Err("The new partitions did not appear.".into()); } std::thread::sleep(Duration::from_millis(100)); }
        let recovery = if encrypt { job(13, "Encrypting the disk"); let k = crate::crypt::recovery_key(); crate::crypt::format(&p(3), crate::crypt::DISK, pw, &k)?; vol = open(pw)?; k } else { String::new() };
        if !keep { job(15, "Formatting"); run("/bin/busybox", &["mkfs.vfat", "-n", "MERIDIANESP", &p(2)])?; hw("mkfs.btrfs", &["-q", "-f", "-L", LABEL, &vol])?; }
        let kind = if keep { old.unwrap() } else { "btrfs" }; let d = "/run/target/data";
        if !mnt(&p(2), "/run/target/esp", "vfat", 0, "") || !open_data(&vol, kind, d) { return Err("The volumes on the disk could not be opened.".into()); }
        if !keep { for x in ["home", "etc", "linux", "agents"] { crate::snaps::create(&format!("{d}/{x}"))?; } }
        let m = "/run/target/esp/meridian"; for x in ["EFI/BOOT", "meridian"] { fs::create_dir_all(format!("/run/target/esp/{x}")).map_err(e)?; }
        // the images come first: until the boot volume is changed, an older system on this disk still starts
        let list = fs::read_to_string("/etc/meridian/images").unwrap_or_default(); fs::create_dir_all(format!("{d}/system")).map_err(e)?;
        for (n, pc, say) in [("drivers", 20, "Copying the drivers"), ("hardware", 24, "Copying the drivers"), ("openclaw", 36, "Copying OpenClaw"), ("voice", 42, "Copying speech recognition"), ("devtools", 46, "Copying the developer tools. This takes a few minutes.")] {
            let img = format!("/run/live/boot/{n}.img"); if !Path::new(&img).exists() { continue; } let Some(h) = list.lines().find_map(|l| l.strip_prefix(n)?.strip_prefix(' ')) else { continue }; let to = format!("{d}/system/{n}-{h}.img");
            job(pc, say); if !Path::new(&to).exists() { let _ = fs::remove_file(format!("{to}.new")); fs::copy(&img, format!("{to}.new")).and_then(|_| fs::rename(format!("{to}.new"), &to)).map_err(e)?; } let _ = fs::remove_file(format!("{d}/system/{n}.img"));
        }
        // Claude Code, if it was fetched while running from the disc
        if let Some(h) = list.lines().find_map(|l| l.strip_prefix("ai ")) { let (from, to) = (format!("/run/linux/ai-{h}"), format!("{d}/system/ai-{h}")); if Path::new(&from).exists() && !Path::new(&to).exists() && run("/bin/busybox", &["cp", "-a", &from, &format!("{to}.new")]).is_ok() { let _ = fs::rename(format!("{to}.new"), &to); } }
        job(82, "Copying the system"); for x in ["a", "b", "vmlinuz", "system.img", "grubenv"] { let q = format!("{m}/{x}"); let _ = fs::remove_file(&q).or_else(|_| fs::remove_dir_all(&q)); } fs::create_dir_all(format!("{m}/a")).map_err(e)?;
        for (a, b) in [("install/BOOTX64.EFI", "EFI/BOOT/BOOTX64.EFI"), ("vmlinuz", "meridian/a/vmlinuz"), ("system.img", "meridian/a/system.img"), ("install/grub.cfg", "meridian/grub.cfg")] { fs::copy(format!("/run/live/boot/{a}"), format!("/run/target/esp/{b}")).map_err(e)?; }
        fs::write(format!("{m}/has-{}", env!("CARGO_PKG_VERSION")), "").and_then(|_| fs::write(format!("{m}/a/version"), env!("CARGO_PKG_VERSION"))).and_then(|_| fs::write(format!("{m}/a/images"), &list)).map_err(e)?; crate::update::write_env(&format!("{m}/grubenv"), &[("slot", "a"), ("try", "")])?;
        if !keep {
            job(88, "Copying your files and settings"); let up = layer(d).0; fs::create_dir_all(&up).map_err(e)?;
            run("/bin/busybox", &["cp", "-a", "/home/user", &format!("{d}/home/")])?;
            // what was added with `pkg` while running from the disc
            if Path::new("/run/linux/linux").exists() { run("/bin/busybox", &["cp", "-a", "/run/linux/linux/.", &up])?; layers(Path::new("/run/linux/linux"), Path::new(&up), 0); }
            for x in ["password", "hostname", "agent-keys", "wifi", "bluetooth"] { if Path::new(&format!("/etc/meridian/{x}")).exists() { run("/bin/busybox", &["cp", "-a", &format!("/etc/meridian/{x}"), &format!("{d}/etc/")])?; } }
            if Path::new("/data/agents").exists() { run("/bin/busybox", &["cp", "-a", "/data/agents/.", &format!("{d}/agents/")])?; marks(Path::new("/data/agents"), Path::new(&format!("{d}/agents")), 0); chown(&format!("{d}/agents"), UID); let _ = fs::set_permissions(format!("{d}/agents"), fs::Permissions::from_mode(0o700)); }
        }
        if encrypt { write_password(&format!("{d}/etc"), pw)?; }
        let _ = fs::remove_file(format!("{d}/etc/update-pending")); fs::write(format!("{d}/.meridian"), "2\n").map_err(e)?;
        job(95, "Finishing");
        unsafe { libc::sync(); }
        Ok(format!("Meridian is installed.{}{recovery}", if encrypt { "\n" } else { "" }))
    };
    let r = go(); undo(r)
}

/// Agents' unreviewed changes are overlay layers, which mark replaced folders with attributes that `cp` leaves behind.
fn marks(a: &Path, b: &Path, depth: u32) { copy_marks(a, b, depth, "user") }
/// The same for the layer above the developer tools.
fn layers(a: &Path, b: &Path, depth: u32) { copy_marks(a, b, depth, "trusted") }
fn copy_marks(a: &Path, b: &Path, depth: u32, space: &str) {
    for e in fs::read_dir(a).into_iter().flatten().flatten() {
        if !e.file_type().is_ok_and(|t| t.is_dir()) || depth > 60 { continue; } let (p, q) = (e.path(), b.join(e.file_name())); let (cp, cq) = (c(&p.to_string_lossy()), c(&q.to_string_lossy()));
        for n in if space == "user" { &["opaque", "redirect", "origin"][..] } else { &["opaque", "redirect"][..] } { let mut v = [0u8; 4096]; let k = c(&format!("{space}.overlay.{n}")); unsafe { let l = libc::lgetxattr(cp.as_ptr(), k.as_ptr(), v.as_mut_ptr() as _, v.len()); if l > 0 { libc::lsetxattr(cq.as_ptr(), k.as_ptr(), v.as_ptr() as _, l as usize, 0); } } }
        copy_marks(&p, &q, depth + 1, space);
    }
}

/// Build a GPT: BIOS boot (1 MiB), EFI system (512 MiB), data (the rest). Returns MBR, primary and backup tables.
fn gpt(sectors: u64, boot: &[u8]) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    use crate::gfx::image::crc32;
    let guid = |s: &str| -> Vec<u8> { // mixed-endian text form
        let h: Vec<u8> = s.bytes().filter(|b| *b != b'-').collect::<Vec<_>>().chunks(2).map(|c| u8::from_str_radix(std::str::from_utf8(c).unwrap(), 16).unwrap()).collect();
        [h[3], h[2], h[1], h[0], h[5], h[4], h[7], h[6]].into_iter().chain(h[8..].iter().copied()).collect()
    };
    let rnd = || { let mut r = [0u8; 16]; let _ = fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut r)); r[7] = r[7] & 0x0f | 0x40; r[8] = r[8] & 0x3f | 0x80; r };
    let last = (sectors - 34) / 2048 * 2048 - 1;
    let parts = [("21686148-6449-6E6F-744E-656564454649", 2048, 4095, "BIOS boot"), ("C12A7328-F81F-11D2-BA4B-00A0C93EC93B", 4096, 4096 + 1048576 - 1, "EFI system"), ("0FC63DAF-8483-4772-8E79-3D69D8477DE4", 4096 + 1048576, last, "Meridian data")];
    let mut ent = vec![0u8; 128 * 128];
    for (i, (t, a, b, n)) in parts.iter().enumerate() {
        let e = &mut ent[i * 128..(i + 1) * 128];
        e[..16].copy_from_slice(&guid(t)); e[16..32].copy_from_slice(&rnd()); e[32..40].copy_from_slice(&(*a as u64).to_le_bytes()); e[40..48].copy_from_slice(&{ *b }.to_le_bytes());
        for (k, u) in n.encode_utf16().enumerate() { e[56 + k * 2..58 + k * 2].copy_from_slice(&u.to_le_bytes()); }
    }
    let disk_id = rnd();
    let head = |me: u64, other: u64, tab: u64| {
        let mut h = vec![0u8; 512];
        h[..8].copy_from_slice(b"EFI PART"); h[8..12].copy_from_slice(&0x10000u32.to_le_bytes()); h[12..16].copy_from_slice(&92u32.to_le_bytes());
        h[24..32].copy_from_slice(&me.to_le_bytes()); h[32..40].copy_from_slice(&other.to_le_bytes()); h[40..48].copy_from_slice(&34u64.to_le_bytes()); h[48..56].copy_from_slice(&(sectors - 34).to_le_bytes());
        h[56..72].copy_from_slice(&disk_id); h[72..80].copy_from_slice(&tab.to_le_bytes()); h[80..84].copy_from_slice(&128u32.to_le_bytes()); h[84..88].copy_from_slice(&128u32.to_le_bytes());
        h[88..92].copy_from_slice(&crc32(&ent).to_le_bytes()); let k = crc32(&h[..92]); h[16..20].copy_from_slice(&k.to_le_bytes()); h
    };
    let mut mbr = vec![0u8; 512];
    let n = boot.len().min(440); mbr[..n].copy_from_slice(&boot[..n]);
    if n > 0x64 { mbr[0x5c..0x64].copy_from_slice(&2048u64.to_le_bytes()); mbr[0x64] = 0xff; }
    // protective entry, flagged active because some BIOSes refuse to boot otherwise
    mbr[446..462].copy_from_slice(&[0x80, 0, 2, 0, 0xee, 0xff, 0xff, 0xff, 1, 0, 0, 0, 0, 0, 0, 0]);
    mbr[458..462].copy_from_slice(&((sectors - 1).min(0xffffffff) as u32).to_le_bytes()); mbr[510] = 0x55; mbr[511] = 0xaa;
    let mut a = head(1, sectors - 1, 2); a.extend(&ent);
    let mut b = ent.clone(); b.extend(head(sectors - 1, 1, sectors - 33));
    (mbr, a, b)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gpt_layout() {
        let s = (4u64 << 30) / 512;
        let (m, a, b) = gpt(s, &[0x90; 512]);
        assert_eq!((m.len(), a.len(), b.len()), (512, 33 * 512, 33 * 512));
        assert_eq!(&m[510..], &[0x55, 0xaa]); assert_eq!(&a[..8], b"EFI PART"); assert_eq!(&b[32 * 512..32 * 512 + 8], b"EFI PART");
        // set MERIDIAN_GPT_OUT to write an image that sgdisk/fdisk can check independently
        if let Ok(p) = std::env::var("MERIDIAN_GPT_OUT") {
            use std::os::unix::fs::FileExt;
            let f = fs::File::create(p).unwrap(); f.set_len(4 << 30).unwrap(); f.write_all_at(&m, 0).unwrap(); f.write_all_at(&a, 512).unwrap(); f.write_all_at(&b, (s - 33) * 512).unwrap();
        }
    }
    #[test]
    fn passwords() {
        let h = hash("hunter2", "$6$rounds=1000$abcdefgh$").unwrap();
        assert!(h.starts_with("$6$")); assert_eq!(hash("hunter2", &h).unwrap(), h); assert_ne!(hash("hunter3", &h).unwrap(), h);
    }
}
