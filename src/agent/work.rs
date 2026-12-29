//! What an agent's actions do, carried out inside its room (see `room`), one request per line on standard input.
use super::room::{readable, HOME};
use crate::json::{base64, J};
use crate::jo;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const SCREEN: (i32, i32) = (1280, 800);
const MOST: usize = 30_000;

fn say(j: J) { let mut o = std::io::stdout().lock(); let _ = o.write_all(format!("{j}\n").as_bytes()); let _ = o.flush(); }
pub fn serve(cwd: String) -> ! {
    say(jo! {"ready": true}); let cwd = Arc::new(cwd);
    for l in std::io::stdin().lock().lines() {
        let Ok(l) = l else { break }; let Ok(q) = J::parse(&l) else { continue }; let cwd = cwd.clone();
        std::thread::spawn(move || { let id = q["id"].clone(); let mut a = match act(&q, &cwd) { Ok(a) => a, Err(e) => jo! {"error": e} }; a.set("id", id); say(a) });
    }
    std::process::exit(0)
}
fn act(q: &J, cwd: &str) -> Result<J, String> {
    let s = |k: &str| q[k].str(); let p = || full(s("path"), cwd);
    match s("op") {
        "run" => run(s("command"), cwd, q["timeout"].int().clamp(1, 3600) as u64, &q["id"], s("who")), "read" => read(&p(), q["offset"].int().max(1) as usize, q["limit"].int()),
        "write" => { if let Some(d) = std::path::Path::new(&p()).parent() { std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?; } std::fs::write(p(), s("content")).map_err(|e| format!("{}: {e}", p()))?; Ok(jo! {"text": format!("Wrote {} bytes to {}.", s("content").len(), p())}) }
        "edit" => { let t = std::fs::read_to_string(p()).map_err(|e| format!("{}: {e}", p()))?; let (t, n) = edit(&t, s("old_text"), s("new_text"), q["all"].on())?; std::fs::write(p(), t).map_err(|e| format!("{}: {e}", p()))?; Ok(jo! {"text": format!("Changed {n} place{} in {}.", if n == 1 { "" } else { "s" }, p())}) }
        "open" => desk(s("who"), |d| d.open(s("app"), s("argument"))), "look" => desk(s("who"), |d| d.look(q["picture"].on())), "act" => desk(s("who"), |d| { for a in q["actions"].arr() { d.act(a)?; } d.settle(1500)?; d.look(q["picture"].on()) }),
        "bundle" => bundle(&p()),
        // for the person watching: a picture, without starting a desktop that the agent never used
        "watch" => { let d = desks().get(s("who")).cloned(); let Some(d) = d else { return Ok(jo! {}) }; let mut d = d.lock().unwrap_or_else(|e| e.into_inner()); match d.as_mut() { Some(d) => Ok(jo! {"image": d.shot()?}), None => Ok(jo! {}) } }
        // one member of a team was stopped: end its programs and its desktop, and nobody else's
        "cancel" => { for (w, p) in RUNS.lock().unwrap_or_else(|e| e.into_inner()).iter() { if w == s("who") { unsafe { libc::kill(-p, libc::SIGKILL); } } } let d = desks().remove(s("who")); drop(d); Ok(jo! {}) }
        o => Err(format!("unknown action {o}")),
    }
}
/// All files of a small folder, for making an app of them. Python looks over the code first, if it is there.
fn bundle(d: &str) -> Result<J, String> {
    fn walk(d: &std::path::Path, base: &std::path::Path, out: &mut Vec<(String, Vec<u8>)>, sum: &mut u64, deep: u32) -> Result<(), String> { for e in std::fs::read_dir(d).map_err(|e| format!("{}: {e}", d.display()))?.flatten() { let n = e.file_name().to_string_lossy().into_owned(); let Ok(m) = std::fs::symlink_metadata(e.path()) else { continue }; if n.starts_with('.') || n == "__pycache__" { continue; } if m.is_dir() { if deep < 4 { walk(&e.path(), base, out, sum, deep + 1)?; } } else if m.is_file() { *sum += m.len(); if *sum > 6 << 20 || out.len() >= 200 { return Err("The app is too large: at most 200 files and 6 MB. Leave out what it does not need.".into()); } out.push((e.path().strip_prefix(base).unwrap().to_string_lossy().into_owned(), std::fs::read(e.path()).map_err(|x| format!("{n}: {x}"))?)); } } Ok(()) }
    let d = std::path::Path::new(d); if !d.is_dir() { return Err(format!("There is no folder {}.", d.display())); } let mut v = vec![]; walk(d, d, &mut v, &mut 0, 0)?; if !v.iter().any(|f| f.0 == "main.py") { return Err(format!("There is no main.py in {}.", d.display())); }
    let py: Vec<String> = v.iter().filter(|f| f.0.ends_with(".py")).map(|f| d.join(&f.0).to_string_lossy().into_owned()).collect(); if let Ok(o) = std::process::Command::new("python3").args(["-I", "-c", "import ast, sys\nfor f in sys.argv[1:]: ast.parse(open(f, encoding='utf-8').read(), f)"]).args(&py).output() { let e = String::from_utf8_lossy(&o.stderr); if !o.status.success() && e.contains("Error") { return Err(format!("Python cannot read the code:\n{}", e.trim())); } }
    v.sort(); Ok(jo! {"text": "", "files": v.into_iter().map(|(n, b)| jo! {"name": n, "b": crate::json::base64(&b)}).collect::<Vec<J>>()})
}
fn full(p: &str, cwd: &str) -> String { let p = p.trim(); if let Some(r) = p.strip_prefix('~') { format!("{HOME}{r}") } else if p.starts_with('/') { p.into() } else if p.is_empty() { cwd.into() } else { format!("{cwd}/{p}") } }

/// Remove terminal color codes and control characters, so what the user reads in the log is what is there.
pub fn clean(s: &str) -> String {
    let mut o = String::with_capacity(s.len()); let mut c = s.chars().peekable();
    while let Some(x) = c.next() {
        if x == '\u{1b}' { match c.peek() { Some('[') => { c.next(); while c.next().is_some_and(|y| !('@'..='~').contains(&y)) {} } Some(']') => while c.next().is_some_and(|y| y != '\u{7}' && y != '\\') {}, _ => { c.next(); } } continue; }
        if x == '\r' { if c.peek() != Some(&'\n') { o.push('\n'); } continue; }
        if (x.is_control() && x != '\n' && x != '\t') || matches!(x, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200e}' | '\u{200f}') { continue; } o.push(x);
    }
    o
}
/// Keep the beginning and the end of long text.
pub fn trim(s: &str, most: usize) -> String {
    if s.len() <= most { return s.into(); } let (mut a, mut b) = (most / 2, s.len() - most / 2); while !s.is_char_boundary(a) { a -= 1 } while !s.is_char_boundary(b) { b += 1 }
    format!("{}\n\n[... {} characters left out ...]\n\n{}", &s[..a], b - a, &s[b..])
}
/// Commands that are running, and for whom.
static RUNS: Mutex<Vec<(String, i32)>> = Mutex::new(Vec::new());
fn run(cmd: &str, cwd: &str, secs: u64, id: &J, who: &str) -> Result<J, String> {
    if cmd.trim().is_empty() { return Err("The command is empty.".into()); }
    let mut p = [0; 2]; unsafe { if libc::pipe2(p.as_mut_ptr(), libc::O_CLOEXEC) != 0 { return Err("no pipe".into()); } }
    use std::os::fd::FromRawFd; let (mut r, w) = unsafe { (std::fs::File::from_raw_fd(p[0]), std::fs::File::from_raw_fd(p[1])) };
    let mut k = Command::new("/bin/sh"); k.args(["-c", cmd]).current_dir(cwd).stdin(Stdio::null()).stdout(w.try_clone().map_err(|e| e.to_string())?).stderr(w); unsafe { k.pre_exec(|| { libc::setsid(); Ok(()) }); }
    let mut ch = k.spawn().map_err(|e| e.to_string())?; drop(k); let pid = ch.id() as i32; RUNS.lock().unwrap_or_else(|e| e.into_inner()).push((who.into(), pid)); let t = Instant::now(); let mut out: Vec<u8> = vec![]; let mut tail = vec![]; let mut lost = 0usize; let mut sent = Instant::now(); let mut fresh: Vec<u8> = vec![]; let mut end = None; let mut late = false;
    loop {
        let more = readable(r.as_raw_fd(), 50); let mut b = [0u8; 65536]; let n = if more { r.read(&mut b).unwrap_or(0) } else { 0 };
        if n > 0 { fresh.extend(&b[..n]); if out.len() < MOST * 2 { out.extend(&b[..n]); } else { tail.extend(&b[..n]); if tail.len() > MOST * 4 { lost += tail.len() - MOST; tail.drain(..tail.len() - MOST); } } }
        if !fresh.is_empty() && (sent.elapsed() > Duration::from_millis(250) || end.is_some()) { say(jo! {"id": id, "part": clean(&String::from_utf8_lossy(&fresh[fresh.len().saturating_sub(4000)..]))}); fresh.clear(); sent = Instant::now(); }
        if end.is_none() { end = ch.try_wait().ok().flatten().map(|s| (s, Instant::now())); }
        // a program left running in the background may hold the output open; do not wait for it
        if let Some((_, at)) = end { if (more && n == 0) || !more || at.elapsed() > Duration::from_millis(500) { break; } } else if more && n == 0 { std::thread::sleep(Duration::from_millis(20)); }
        if end.is_none() && t.elapsed().as_secs() >= secs { late = true; unsafe { libc::kill(-(ch.id() as i32), libc::SIGKILL); } let _ = ch.wait(); break; }
    }
    RUNS.lock().unwrap_or_else(|e| e.into_inner()).retain(|r| r.1 != pid);
    if lost > 0 { out.extend(format!("\n[... {lost} bytes left out ...]\n").as_bytes()); } out.extend(&tail);
    let mut o = trim(clean(&String::from_utf8_lossy(&out)).trim_end(), MOST); let code = end.map(|e| { use std::os::unix::process::ExitStatusExt; e.0.code().unwrap_or(128 + e.0.signal().unwrap_or(0)) });
    if late { o += &format!("\n[stopped: it was still running after {secs} seconds]"); } else if let Some(c) = code.filter(|c| *c != 0) { o += &format!("\n[ended with error code {c}]"); } if o.is_empty() { o = "[no output]".into(); }
    Ok(jo! {"text": o.trim_start_matches('\n'), "code": code.unwrap_or(-1)})
}
pub fn mime(b: &[u8]) -> Option<&'static str> { if b.starts_with(b"\x89PNG") { Some("image/png") } else if b.starts_with(&[0xff, 0xd8, 0xff]) { Some("image/jpeg") } else if b.starts_with(b"GIF8") { Some("image/gif") } else if b.len() > 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP" { Some("image/webp") } else { None } }
fn read(p: &str, from: usize, limit: i64) -> Result<J, String> {
    let m = std::fs::metadata(p).map_err(|e| format!("{p}: {e}"))?;
    if m.is_dir() {
        let mut v: Vec<String> = std::fs::read_dir(p).map_err(|e| format!("{p}: {e}"))?.flatten().map(|e| { let n = e.file_name().to_string_lossy().into_owned(); match e.metadata() { Ok(m) if m.is_dir() => format!("{n}/"), Ok(m) => format!("{n}  ({} bytes)", m.len()), _ => n } }).collect();
        v.sort(); let n = v.len(); v.truncate(500); return Ok(jo! {"text": if n == 0 { format!("{p} is empty.") } else { format!("{p} contains:\n{}{}", v.join("\n"), if n > 500 { format!("\n[{} more]", n - 500) } else { String::new() }) }});
    }
    if !m.is_file() { return Err(format!("{p} is not an ordinary file.")); }
    let mut b = vec![]; std::fs::File::open(p).and_then(|f| f.take(64 << 20).read_to_end(&mut b)).map_err(|e| format!("{p}: {e}"))?;
    if let Some(t) = mime(&b) { return if b.len() > 3_700_000 { Err("That picture is too large to look at. Make a smaller copy first.".into()) } else { Ok(jo! {"image": base64(&b), "mime": t, "text": format!("Picture {p}")}) }; }
    if b.iter().take(8000).any(|c| *c == 0) { return Err(format!("{p} is not text ({} bytes).", m.len())); }
    let t = String::from_utf8_lossy(&b); let n = t.lines().count(); let lim = if limit > 0 { limit as usize } else { 2000 }; let s: String = t.lines().skip(from - 1).take(lim).map(|l| format!("{l}\n")).collect(); let cut = s.len() > 100_000; let s = trim(&s, 100_000);
    Ok(jo! {"text": if n == 0 { format!("{p} is empty.") } else if from > 1 || from - 1 + lim < n || cut { format!("[lines {from} to {} of {n}]\n{s}", (from - 1 + lim).min(n)) } else { s }})
}
pub fn edit(t: &str, old: &str, new: &str, all: bool) -> Result<(String, usize), String> {
    if old.is_empty() { return Err("old_text is empty. To make a new file, use write_file.".into()); } if old == new { return Err("old_text and new_text are the same.".into()); }
    match t.matches(old).count() { 0 => Err("old_text was not found. It must match the file exactly, including spaces and line breaks. Read the file again.".into()), n if n > 1 && !all => Err(format!("old_text appears {n} times. Include more of the surrounding text, or set all to true.")), n => Ok((t.replace(old, new), n)) }
}

// ---- the agent's own desktop: a second copy of the window server that draws into memory ----

type Slot = Arc<Mutex<Option<Desk>>>;
/// One for each member of a team, by the number of its card. An agent on its own has the one without a name.
static DESKS: OnceLock<Mutex<std::collections::HashMap<String, Slot>>> = OnceLock::new();
fn desks() -> std::sync::MutexGuard<'static, std::collections::HashMap<String, Slot>> { DESKS.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner()) }
struct Desk { dir: String, child: Child, i: ChildStdin, o: BufReader<ChildStdout> }
fn desk(who: &str, f: impl FnOnce(&mut Desk) -> Result<J, String>) -> Result<J, String> {
    let slot = desks().entry(who.into()).or_default().clone(); let mut d = slot.lock().unwrap_or_else(|e| e.into_inner()); if d.as_mut().is_some_and(|d| d.child.try_wait().is_ok_and(|s| s.is_some())) { *d = None; }
    if d.is_none() { *d = Some(Desk::start(who)?); } let r = f(d.as_mut().unwrap()); if r.as_ref().is_err_and(|e| e == LOST) { *d = None; } r
}
const LOST: &str = "The agent's desktop closed unexpectedly. Try again to open a new one.";
impl Desk {
    fn start(who: &str) -> Result<Desk, String> {
        let dir = if who.is_empty() { "/run/user".to_string() } else { format!("/run/user/card-{who}") }; std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let me = std::env::current_exe().map_err(|e| e.to_string())?; let mut c = Command::new(me).arg("server").env("XDG_RUNTIME_DIR", &dir).env("MERIDIAN_TEST", format!("{}x{}", SCREEN.0, SCREEN.1)).env("TERM", "xterm-256color").env_remove("NO_COLOR").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| e.to_string())?;
        let mut d = Desk { dir, i: c.stdin.take().unwrap(), o: BufReader::new(c.stdout.take().unwrap()), child: c }; d.settle(5000)?; Ok(d)
    }
    fn send(&mut self, l: &str) -> Result<(), String> { self.i.write_all(format!("{}\n", l.replace('\n', " ")).as_bytes()).map_err(|_| LOST.to_string()) }
    /// Send a command that answers, and wait for the answer.
    fn ask(&mut self, l: &str) -> Result<(), String> { self.send(l)?; let mut s = String::new(); loop { s.clear(); if self.o.read_line(&mut s).unwrap_or(0) == 0 { return Err(LOST.into()); } if s.trim() == "ok" { return Ok(()); } } }
    /// Wait until the picture stops changing, or for `ms` at most.
    fn settle(&mut self, ms: u32) -> Result<(), String> { self.ask(&format!("settle {ms}")) }
    fn shot(&mut self) -> Result<String, String> { self.ask(&format!("shot {}/.screen", self.dir))?; std::fs::read(format!("{}/.screen", self.dir)).map(|b| base64(&b)).map_err(|e| e.to_string()) }
    fn tree(&mut self) -> Result<String, String> { self.ask(&format!("tree {}/.tree", self.dir))?; std::fs::read_to_string(format!("{}/.tree", self.dir)).map_err(|e| e.to_string()) }
    fn look(&mut self, pic: bool) -> Result<J, String> { let t = self.tree()?; let mut j = jo! {"text": trim(&t, MOST)}; if pic { j.set("image", self.shot()?); j.set("mime", "image/png"); } Ok(j) }
    fn open(&mut self, app: &str, arg: &str) -> Result<J, String> {
        let app = app.trim().to_lowercase(); if app.is_empty() || !app.chars().all(|c| c.is_alphanumeric() || "-_. ".contains(c)) { return Err("Give the app's name.".into()); }
        let n = |t: &str| t.lines().filter(|l| l.starts_with("window ")).count(); let was = n(&self.tree()?); self.send(&format!("start {app}\t{arg}"))?; let t = Instant::now();
        // Linux apps can take a while to load
        while n(&self.tree()?) <= was { if t.elapsed() > Duration::from_secs(25) { return Err(format!("No new window has appeared yet. Either {app} is not installed, or it is still starting: look again in a moment.")); } std::thread::sleep(Duration::from_millis(100)); }
        self.settle(2500)?; self.look(false)
    }
    fn act(&mut self, a: &J) -> Result<(), String> {
        let n = |k: &str| a[k].num().unwrap_or(0.0).clamp(-4000.0, 4000.0); let (x, y) = (n("x"), n("y"));
        match a["do"].str() {
            "click" => self.send(&format!("click {x} {y}"))?, "double_click" => self.send(&format!("dbl {x} {y}"))?, "right_click" => self.send(&format!("rclick {x} {y}"))?, "move" => self.send(&format!("move {x} {y}"))?,
            "scroll" => { self.send(&format!("move {x} {y}"))?; self.send(&format!("scroll {}", n("amount") * 40.0))? } "drag" => { self.send(&format!("move {x} {y}"))?; self.send("down")?; for i in 1..=8 { let f = i as f64 / 8.0; self.send(&format!("move {} {}", x + (n("to_x") - x) * f, y + (n("to_y") - y) * f))?; } self.send("up")? }
            "key" => self.send(&format!("key {}", a["keys"].str().to_lowercase()))?,
            "type" => for (i, l) in a["text"].str().split('\n').enumerate() { if i > 0 { self.send("key enter")?; } if !l.is_empty() { self.send(&format!("type {l}"))?; } }, "wait" => std::thread::sleep(Duration::from_millis(n("ms").clamp(0.0, 10_000.0) as u64)),
            o => return Err(format!("There is no screen action called \"{o}\".")),
        }
        self.settle(400)
    }
}
impl Drop for Desk { fn drop(&mut self) { let _ = self.child.kill(); let _ = self.child.wait(); } }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn text_is_shown_honestly() {
        assert_eq!(clean("\u{1b}[31mred\u{1b}[0m \u{1b}]0;title\u{7}x\r\ny\rz\u{202e}gnp.exe\u{0}"), "red x\ny\nzgnp.exe"); let t = trim(&"é".repeat(100), 21); assert!(t.starts_with("ééééé\n") && t.contains("left out"));
    }
    #[test]
    fn edits_are_exact() {
        assert_eq!(edit("a b a", "b", "c", false).unwrap(), ("a c a".into(), 1)); assert!(edit("a b a", "a", "c", false).unwrap_err().contains("2 times")); assert_eq!(edit("a b a", "a", "c", true).unwrap().0, "c b c"); assert!(edit("x", "y", "z", false).is_err() && edit("x", "", "z", false).is_err());
    }
}
