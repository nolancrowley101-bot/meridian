//! Meridian userspace. One static binary, many roles: PID 1, service manager, window server, or an app.
mod agent;
mod apps;
mod backup;
mod calc;
mod client;
mod config;
mod crypt;
mod dbus;
mod drivers;
mod drives;
mod gfx;
mod init;
mod json;
mod keys;
mod linux;
mod server;
mod services;
mod snaps;
mod update;
mod timeline;
mod voice;
mod wire;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if std::process::id() == 1 { init::pid1() }
    // commands installed by `pkg` are links to this binary, found by the name they are called with
    let me = a.first().and_then(|p| p.rsplit('/').next()).unwrap_or("");
    if me == "modprobe" { drivers::modprobe(&a[1..]) }
    if me == "linux-run" { linux::run(&a[1..]) }
    if me == "agent" { agent::cli::main(&a[1..]) } if me == "openclaw" { agent::claw::cli(&a[1..]) }
    if !["meridian", "init", "exe"].contains(&me) {
        // a Python environment is a folder with links to Python, and Python finds it by the path it was started with
        let by = if a[0].contains('/') { a[0].clone() } else { let p = unsafe { libc::getauxval(libc::AT_EXECFN) } as *const libc::c_char; if p.is_null() { String::new() } else { unsafe { std::ffi::CStr::from_ptr(p) }.to_string_lossy().into_owned() } };
        let own = by.rsplit_once('/').is_some_and(|(d, n)| n == me && !["/bin", "/usr/bin", "/sbin", "/usr/sbin", "/linux/.commands"].contains(&d));
        linux::run(&[&[if own { by } else { me.to_string() }], &a[1..]].concat())
    }
    match a.get(1).map(|s| s.as_str()) {
        Some("manager") => init::manager(),
        Some("server") => server::run(),
        Some("fetch") if a.len() == 4 => if let Err(e) = update::fetcher(&a[2], a[3].parse().unwrap_or(0)) { eprintln!("{e}"); std::process::exit(1) },
        Some("backup-copy") => backup::copier(&a[2..]),
        Some("backup-restore") => backup::restorer(&a[2..]),
        Some("agentd") => agent::service::main(),
        Some("openclaw") => agent::claw::cli(&a[2..]),
        Some("agent-room") => agent::room::enter(),
        Some("agent") => agent::cli::main(&a[2..]),
        Some("mcp") => agent::mcp::serve(a.get(2).map(|s| s.as_str())),
        Some("app") if a.len() > 2 => apps::start(&a[2], a.get(3).map(|s| s.as_str())),
        Some("system") => match wire::init_call(&a[2..].join(" ")) { Ok(v) => println!("{v}"), Err(e) => { eprintln!("{e}"); std::process::exit(1) } },
        _ => eprintln!("usage: meridian server | app <name> [argument] | agent <task> | mcp"),
    }
}
