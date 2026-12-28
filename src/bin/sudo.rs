//! Run a command as root after checking the user's password with init. Installed setuid root.
use std::io::{Read, Write};
use std::os::unix::process::CommandExt;

fn ask(cmd: &str) -> Option<String> {
    let mut s = std::os::unix::net::UnixStream::connect("/run/init.sock").ok()?;
    s.write_all(cmd.as_bytes()).ok()?; s.shutdown(std::net::Shutdown::Write).ok()?;
    let mut r = String::new(); s.read_to_string(&mut r).ok()?; Some(r)
}
fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.is_empty() { eprintln!("usage: sudo command [arguments]"); std::process::exit(2) }
    let uid = unsafe { libc::getuid() };
    if uid != 0 && uid != 1000 { eprintln!("sudo: not allowed"); std::process::exit(1) }
    if uid != 0 && ask("haspw").as_deref() != Some("ok no") {
        // read the password from the terminal itself with echo off, never from redirected input
        let c = std::fs::OpenOptions::new().read(true).write(true).open("/dev/tty");
        let Ok(mut t) = c else { eprintln!("sudo: a terminal is needed to ask for your password"); std::process::exit(1) };
        let _ = write!(t, "Password: ");
        let mut pw = String::new();
        unsafe {
            use std::os::fd::AsRawFd;
            let mut o: libc::termios = std::mem::zeroed(); libc::tcgetattr(t.as_raw_fd(), &mut o);
            let mut n = o; n.c_lflag &= !libc::ECHO; libc::tcsetattr(t.as_raw_fd(), libc::TCSAFLUSH, &n);
            let _ = std::io::BufRead::read_line(&mut std::io::BufReader::new(&t), &mut pw);
            libc::tcsetattr(t.as_raw_fd(), libc::TCSAFLUSH, &o);
        }
        let _ = writeln!(t);
        if !ask(&format!("auth {}", pw.trim_end_matches('\n'))).is_some_and(|r| r.starts_with("ok")) { eprintln!("sudo: that password is not right"); std::process::exit(1) }
    }
    unsafe { if libc::setgroups(0, std::ptr::null()) != 0 || libc::setgid(0) != 0 || libc::setuid(0) != 0 { eprintln!("sudo: must be installed setuid root"); std::process::exit(1) } }
    // a fixed, minimal environment: nothing the caller sets can influence the root process
    let e = std::process::Command::new(&args[0]).args(&args[1..]).env_clear().envs([("PATH", "/usr/bin:/bin:/usr/sbin:/sbin"), ("HOME", "/root"), ("USER", "root"), ("TERM", "xterm-256color")]).exec();
    eprintln!("sudo: {}: {e}", args[0].to_string_lossy()); std::process::exit(127)
}
