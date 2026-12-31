//! Runs programs from the optional Alpine Linux tree in /linux without mixing it into the system image.
//! A private user + mount namespace makes /linux the root directory while sharing home, devices and the display.
use std::ffi::CString;
use std::os::unix::process::CommandExt;

fn c(s: &str) -> CString { CString::new(s).unwrap_or_default() }
fn ck(r: libc::c_long, what: &str) -> Result<(), String> { if r == 0 { Ok(()) } else { Err(format!("{what}: {}", std::io::Error::last_os_error())) } }
fn bind(a: &str, b: &str) -> Result<(), String> { ck(unsafe { libc::mount(c(a).as_ptr(), c(b).as_ptr(), std::ptr::null(), libc::MS_BIND | libc::MS_REC, std::ptr::null()) } as _, &format!("sharing {a}")) }

fn enter() -> Result<(), String> {
    let (u, g) = unsafe { (libc::getuid(), libc::getgid()) };
    let cwd = std::env::current_dir().ok();
    unsafe {
        ck(libc::unshare(libc::CLONE_NEWNS | if u != 0 { libc::CLONE_NEWUSER } else { 0 }) as _, "creating the container")?;
        if u != 0 { for (f, v) in [("setgroups", "deny".to_string()), ("uid_map", format!("{u} {u} 1")), ("gid_map", format!("{g} {g} 1"))] { std::fs::write(format!("/proc/self/{f}"), v).map_err(|e| format!("{f}: {e}"))?; } }
        ck(libc::mount(std::ptr::null(), c("/").as_ptr(), std::ptr::null(), libc::MS_REC | libc::MS_SLAVE, std::ptr::null()) as _, "isolating mounts")?;
        // a copy of the tree becomes the new root; the old root is detached right after, so nothing outside is reachable
        bind("/linux", "/linux")?;
        for d in ["/proc", "/sys", "/dev", "/run", "/tmp", "/home"] { bind(d, &format!("/linux{d}"))?; }
        if std::path::Path::new("/etc/resolv.conf").exists() && std::path::Path::new("/linux/etc/resolv.conf").exists() { bind("/etc/resolv.conf", "/linux/etc/resolv.conf")?; }
        std::env::set_current_dir("/linux").map_err(|e| e.to_string())?;
        ck(libc::syscall(libc::SYS_pivot_root, c(".").as_ptr(), c(".").as_ptr()), "switching root")?;
        ck(libc::umount2(c(".").as_ptr(), libc::MNT_DETACH) as _, "leaving the old root")?;
    }
    std::env::set_current_dir("/").map_err(|e| e.to_string())?;
    if let Some(d) = cwd { let _ = std::env::set_current_dir(d); }
    Ok(())
}
/// Claude Code is not on Meridian's disc; the system fetches it from its maker when the computer is online. Whoever starts it
/// before that sees how far it is, and it starts by itself when it is there.
fn claude() {
    use std::io::{IsTerminal, Write}; let home = std::env::var("HOME").unwrap_or_default(); if ["/linux/opt/ai/bin/claude".to_string(), format!("{home}/.local/bin/claude")].iter().any(|p| std::path::Path::new(p).exists()) { return; }
    let tty = std::io::stderr().is_terminal(); let mut said = false; let mut bad = 0; loop {
        let s = crate::wire::init_call("update claude").unwrap_or_else(|e| format!("fail {e}")); let (k, v) = s.split_once(' ').unwrap_or((&s, "")); if k == "there" { if said && tty { eprint!("\r\x1b[2K"); } return; }
        if !tty { eprintln!("Claude Code is still being fetched from Anthropic."); std::process::exit(1) } if !said { eprintln!("Claude Code comes straight from its maker, Anthropic. This happens once."); said = true; }
        if k == "fail" { bad += 1; if bad > 12 { eprintln!("\r\x1b[2KClaude Code could not be fetched: {v}\nMeridian keeps trying. Is this computer online?"); std::process::exit(1) } } else { bad = 0; }
        eprint!("\r\x1b[2KDownloading Claude Code: {}", if k != "wait" { "waiting for the internet…".into() } else if v.len() < 2 { "connecting…".into() } else { format!("{v}%") }); let _ = std::io::stderr().flush(); std::thread::sleep(std::time::Duration::from_millis(700));
    }
}
/// Programs with windows find each other through a message bus, for example to open a link in the Firefox that is already
/// running. The first program that needs it starts it; it stays until the desktop ends.
fn bus() {
    use std::os::{fd::AsRawFd, unix::net::UnixStream}; let Ok(d) = std::env::var("XDG_RUNTIME_DIR") else { return }; let p = format!("{d}/bus"); let at = format!("unix:path={p}");
    if std::env::var_os("MERIDIAN_ROOM").is_some() || !std::path::Path::new("/usr/bin/dbus-daemon").exists() { return; } std::env::set_var("DBUS_SESSION_BUS_ADDRESS", &at); if UnixStream::connect(&p).is_ok() { return; }
    let Ok(l) = std::fs::File::create(format!("{p}.lock")) else { return }; unsafe { libc::flock(l.as_raw_fd(), libc::LOCK_EX); } if UnixStream::connect(&p).is_ok() { return; }
    let mut c = std::process::Command::new("/usr/bin/dbus-daemon"); c.args(["--session", "--nofork", "--nopidfile", "--address", &at]).current_dir("/").stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    unsafe { c.pre_exec(|| { libc::setsid(); Ok(()) }); } if c.spawn().is_ok() { for _ in 0..100 { if UnixStream::connect(&p).is_ok() { break; } std::thread::sleep(std::time::Duration::from_millis(10)); } }
}
/// `args` is the program and its arguments; empty means an interactive shell.
pub fn run(args: &[String]) -> ! {
    if !std::path::Path::new("/linux/bin/busybox").exists() { eprintln!("No Linux packages are installed yet. Add one in Software, or run: pkg add <name>"); std::process::exit(1) }
    if args.first().is_some_and(|a| a == "claude") { claude(); }
    if let Err(e) = enter() { eprintln!("linux-run: {e}"); std::process::exit(1) }
    bus(); let is = |p: &str| std::path::Path::new(p).exists(); let sh = if is("/bin/bash") { "/bin/bash" } else { "/bin/sh" }; let home = std::env::var("HOME").unwrap_or("/root".into());
    let a: Vec<&str> = if args.is_empty() { vec![sh, "-l"] } else { args.iter().map(|s| s.as_str()).collect() };
    let mut cmd = std::process::Command::new(a[0]);
    // folders of their own that the user put on the path, such as an active Python environment, stay in front. What they
    // installed for themselves (pip, npm, uv, a newer Claude Code) comes next
    let own: String = std::env::var("PATH").unwrap_or_default().split(':').filter(|p| p.starts_with(&format!("{home}/")) && *p != format!("{home}/.local/bin")).map(|p| format!("{p}:")).collect();
    let path = format!("{own}{home}/.local/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin"); std::env::set_var("PATH", &path); if unsafe { libc::getuid() } != 0 { cmd.env("NPM_CONFIG_PREFIX", format!("{home}/.local")); }
    if is("/usr/lib/jvm/default-jvm") { cmd.env("JAVA_HOME", "/usr/lib/jvm/default-jvm"); } if is("/usr/bin/firefox-esr") { cmd.env("BROWSER", "firefox-esr"); } if is("/usr/bin/vim") && std::env::var("EDITOR").is_ok_and(|e| e == "vi") { cmd.env("EDITOR", "vim"); }
    // the copy that comes with Meridian cannot replace itself; `claude install` puts a newer one in the user's folder
    if !is(&format!("{home}/.local/bin/claude")) { cmd.env("DISABLE_AUTOUPDATER", "1"); }
    cmd.args(&a[1..]).env("PATH", &path).env("SHELL", sh).env("XDG_SESSION_TYPE", "wayland").env("XDG_CURRENT_DESKTOP", "Meridian")
        .env("GDK_BACKEND", "wayland").env("QT_QPA_PLATFORM", "wayland").env("SDL_VIDEODRIVER", "wayland").env("MOZ_ENABLE_WAYLAND", "1")
        // the display takes ordinary memory buffers only, so ask toolkits for their software renderers
        .env("GSK_RENDERER", "cairo").env("LIBGL_ALWAYS_SOFTWARE", "1").env("GDK_DISABLE", "gl,vulkan").env("QT_QUICK_BACKEND", "software");
    let e = cmd.exec();
    eprintln!("{}: {}", a[0], if e.kind() == std::io::ErrorKind::NotFound { "command not found in the Linux packages".to_string() } else { e.to_string() });
    std::process::exit(127)
}
