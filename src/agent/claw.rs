//! OpenClaw is the agent framework: it talks to the AI model, keeps conversations and memory, and has skills, schedules,
//! helpers and chat channels. This file runs it in a closed room of its own ("den"), writes its settings, and speaks its
//! WebSocket protocol. What its agents do on this computer comes back to `service` through Meridian's plugin for it.
use super::model::Provider;
use super::{http, login, mcp, room, service, tools};
use crate::config::Config;
use crate::json::J;
use crate::{ja, jo};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::Child;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const APP: &str = "/app/node_modules/openclaw/openclaw.mjs";
/// The pinned copy of OpenClaw and Node.js, mounted read-only by init.
pub fn image() -> String { std::env::var("MERIDIAN_OPENCLAW").unwrap_or("/usr/lib/openclaw".into()) }
pub fn there() -> bool { std::path::Path::new(&format!("{}/app/node_modules/openclaw/openclaw.mjs", image())).exists() }
/// OpenClaw's own storage: settings, conversations, skills. Its notebook, with MEMORY.md, is the folder `book` in it.
pub fn state() -> String { format!("{}/openclaw", service::root()) }
pub fn book() -> String { format!("{}/book", state()) }
/// What only exists while it runs: the plugin and the socket its tools call.
fn run() -> String { format!("{}/openclaw", crate::wire::runtime_dir()) }
pub fn socket() -> String { format!("{}/tools.sock", run()) }

/// Everything OpenClaw is started with. When any of it changes, it is started again.
#[derive(Clone, PartialEq)]
struct Plan { conf: J, env: Vec<(String, String)>, tools: J }
/// Tools of OpenClaw's own that Meridian lets through: memory, helpers, schedules, goals and skills. Everything that would
/// act on files, run programs or reach the internet by itself is left out, because Meridian's tools do that under its rules.
const OWN: [&str; 12] = ["memory_search", "memory_get", "sessions_spawn", "sessions_yield", "subagents", "automations", "create_goal", "update_goal", "get_goal", "progress_card", "skills_search", "skills_read"];
fn plan(p: &Provider, extra: &[J]) -> Result<Plan, String> {
    let key = service::key(&p.key()); let mut env = vec![]; let mut e = |k: &str, v: &str| env.push((k.to_string(), v.to_string()));
    let sub = p.login(); if let Some(l) = sub { if !l.there() { return Err(format!("Sign in to {} in Settings, under Agents.", l.name)); } if !l.bundled() { return Err(format!("{} is not on this system. Start Meridian from its disc or USB stick, or install it from there again.", l.program)); } }
    if p.model.is_empty() || p.url.is_empty() && sub.is_none() { return Err("Choose an AI model in Settings, under Agents.".into()); } if p.claude() && key.is_empty() { return Err("Add a key for Claude in Settings, under Agents.".into()); } if sub.is_none() { p.at("")?; }
    let name = format!("{}/{}", match p.kind.as_str() { "claude" | "claude-code" => "anthropic", "codex" => "openai", _ => "own" }, p.model);
    // a small model has no room for the long descriptions of schedules and helpers
    let small = !p.claude() && p.context > 0 && p.context < 60_000; let mut allow: Vec<J> = vec!["meridian".into()]; allow.extend(OWN.iter().filter(|t| !small || !["sessions_spawn", "sessions_yield", "subagents", "automations"].contains(t)).map(|t| J::from(*t)));
    let mut agent = jo! {"workspace": room::HOME, "skipBootstrap": true, "utilityModel": "", "model": jo!{"primary": &name}, "reasoningDefault": "stream", "maxConcurrent": 12, "subagents": jo!{"maxConcurrent": 6}, "compaction": jo!{"memoryFlush": jo!{"enabled": false}}};
    let mut conf = jo! {
        "gateway": jo!{"mode": "local", "bind": "loopback", "auth": jo!{"mode": "token"}, "controlUi": jo!{"enabled": false}},
        "plugins": jo!{"allow": ja!["anthropic", "memory-core", "meridian"], "load": jo!{"paths": ja!["/run/meridian/plugin"]}, "entries": jo!{
            // Claude Code and Codex think and call Meridian's tools; what they could do by themselves stays off
            "anthropic": jo!{"enabled": true, "config": jo!{"managedNativeTools": jo!{"default": ja![]}}}, "meridian": jo!{"enabled": true, "hooks": jo!{"allowConversationAccess": true, "allowPromptInjection": true}}}},
        // OpenClaw may not run commands itself. Codex's plugin does not start with "deny"; its own shell is off because
        // the list of tools is a short one, and OpenClaw's is not on that list
        // its "code mode" would run programs written by the model next to the key, so it stays off
        "tools": jo!{"allow": allow, "codeMode": jo!{"enabled": false}, "toolSearch": false, "exec": jo!{"mode": if p.kind == "codex" { "ask" } else { "deny" }}},
        "skills": jo!{"allowBundled": ja!["skill-creator"]}, "memory": jo!{"search": jo!{"provider": "none"}}, "browser": jo!{"enabled": false},
        "update": jo!{"checkOnStart": false}, "telemetry": jo!{"enabled": false}, "logging": jo!{"level": "warn", "consoleLevel": "warn"}
    };
    if p.claude() || sub.is_some() { agent.set("thinkingDefault", if p.effort.is_empty() { "medium" } else { p.effort.as_str() }); }
    // which program runs the model: always said, since the settings file may still hold the last choice
    let by = match p.kind.as_str() { "claude-code" => "claude-cli", "codex" => "codex", _ => "openclaw" }; let any = format!("{}/*", name.split('/').next().unwrap_or("")); agent.set("models", J::Obj([name.as_str(), &any].iter().map(|n| (n.to_string(), jo! {"agentRuntime": jo!{"id": by}})).collect())); agent.set("cliLiveSessionMinFreeMiB", 256);
    if p.claude() { e("ANTHROPIC_API_KEY", &key); } else if sub.is_none() {
        // the key stays out of the settings file: OpenClaw fills it in from its environment
        e("MERIDIAN_MODEL_KEY", if key.is_empty() { "none" } else { &key }); let ctx = if p.context > 0 { p.context } else { 128_000 };
        conf.set("models", jo! {"providers": jo!{"own": jo!{"baseUrl": &p.url, "api": "openai-completions", "apiKey": "${MERIDIAN_MODEL_KEY}", "models": ja![jo!{"id": &p.model, "name": &p.model, "contextWindow": ctx, "maxTokens": (ctx / 4).clamp(1024, 32_000), "reasoning": false, "input": if p.vision { ja!["text", "image"] } else { ja!["text"] }, "cost": jo!{"input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0}}]}}});
    }
    // only named when it is used: looking at it makes every start much slower
    if p.kind == "codex" { let mut g = conf["plugins"].clone(); g.set("allow", ja!["anthropic", "memory-core", "meridian", "openai", "codex"]); let mut n = g["entries"].clone(); n.set("codex", jo! {"enabled": true, "config": jo!{"appServer": jo!{"homeScope": "user", "command": "/opt/ai/bin/codex", "sandbox": "read-only"}}}); g.set("entries", n); conf.set("plugins", g); }
    conf.set("agents", jo! {"defaults": agent}); let (proxy, ca) = http::system_proxy();
    if let Some(x) = proxy.filter(|x| !x.is_empty()) { for k in ["HTTPS_PROXY", "https_proxy"] { e(k, &x); } for k in ["NO_PROXY", "no_proxy"] { e(k, "localhost,127.0.0.1,::1"); } } if let Some(x) = ca { e("NODE_EXTRA_CA_CERTS", &x); }
    Ok(Plan { conf, env, tools: tools::all(p.vision, extra) })
}
/// Take the plugin that runs Codex out of the settings again after a change to another service.
fn drop_codex(j: &mut J) {
    if j["plugins"]["entries"]["codex"].is_null() { return; } let mut g = j["plugins"].clone(); let a = J::Arr(g["allow"].arr().iter().filter(|p| !["codex", "openai"].contains(&p.str())).cloned().collect()); g.set("allow", a);
    let e = J::Obj(g["entries"].obj().iter().filter(|(k, _)| k != "codex").cloned().collect()); g.set("entries", e); j.set("plugins", g);
}
/// Put Meridian's settings over those already in the file, which the user may have added to with the `openclaw` command.
fn merge(to: &mut J, from: &J, at: &str) {
    if let (J::Obj(_), J::Obj(o)) = (&*to, from) { for (k, v) in o { let p = format!("{at}/{k}"); let mut x = to[k.as_str()].clone(); merge(&mut x, v, &p); to.set(k, x); } return; }
    // lists of plugins may have grown; every other setting of Meridian's stands
    if ["/plugins/allow", "/plugins/load/paths", "/skills/allowBundled"].contains(&at) { let mut v = to.arr().to_vec(); for x in from.arr() { if !v.contains(x) { v.push(x.clone()); } } *to = J::Arr(v); return; } *to = from.clone();
}
fn put(path: &str, text: &str) -> Result<(), String> { use std::os::unix::fs::OpenOptionsExt; let _ = std::fs::remove_file(path); std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path).and_then(|mut f| f.write_all(text.as_bytes())).map_err(|e| format!("{path}: {e}")) }
const GUIDE: &str = "# This computer\n\nYou run inside Meridian, an operating system with agents built in. Its tools do the work: files, commands, apps on your own desktop, web pages and software. It asks the user for permission where that is needed.\n\nThis folder is your notebook. Your file and command tools do not reach it: they work in the user's home folder. MEMORY.md here holds what the user asked you to remember. Add to it with `remember`.\n";
fn write(p: &Plan, port: u16) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt; let (st, rn, bk) = (state(), run(), book()); let dir = |d: &str| std::fs::create_dir_all(d).and_then(|_| std::fs::set_permissions(d, PermissionsExt::from_mode(0o700))).map_err(|e| format!("{d}: {e}")); for d in [&st, &bk, &rn, &format!("{rn}/plugin")] { dir(d)?; }
    let f = format!("{st}/openclaw.json"); let old = std::fs::read_to_string(&f).unwrap_or_default(); let mut j = J::parse(&old).unwrap_or_else(|_| { if !old.trim().is_empty() { let _ = std::fs::rename(&f, format!("{f}.broken")); } jo! {} }); drop_codex(&mut j); merge(&mut j, &p.conf, ""); let mut g = j["gateway"].clone(); g.set("port", port as u32); j.set("gateway", g); put(&format!("{f}.new"), &j.to_string())?; std::fs::rename(format!("{f}.new"), &f).map_err(|e| e.to_string())?;
    if !std::path::Path::new(&format!("{bk}/AGENTS.md")).exists() { put(&format!("{bk}/AGENTS.md"), GUIDE)?; }
    // Claude Code and Codex keep their settings and records for agents here, apart from the user's own. Only the login is shared
    for l in &login::LOGINS { dir(&format!("{st}/{}", l.kind))?; } let a = format!("{st}/codex/auth.json"); if !std::path::Path::new(&a).is_symlink() { let _ = std::fs::remove_file(&a); std::os::unix::fs::symlink("/login/auth.json", &a).map_err(|e| format!("{a}: {e}"))?; }
    let names: Vec<J> = p.tools.arr().iter().map(|t| t["name"].clone()).collect(); let meta = J::Obj(names.iter().map(|n| (n.str().to_string(), jo! {"loading": "always"})).collect());
    let man = jo! {"id": "meridian", "name": "Meridian", "version": "1.0.0", "description": "Meridian's tools, rooms and permissions for OpenClaw agents.", "configSchema": jo!{"type": "object", "additionalProperties": false, "properties": jo!{}}, "activation": jo!{"onStartup": true}, "contracts": jo!{"tools": names}, "toolMetadata": meta};
    for (n, t) in [("index.js", include_str!("../../openclaw/plugin/index.js").to_string()), ("package.json", include_str!("../../openclaw/plugin/package.json").to_string()), ("openclaw.plugin.json", man.to_string()), ("tools.json", p.tools.to_string())] { put(&format!("{rn}/plugin/{n}"), &t)?; } Ok(())
}

// ---- the connection ----

type Reply = Result<J, J>;
pub struct Claw { den: Mutex<Option<Child>>, out: Mutex<TcpStream>, asked: Mutex<HashMap<String, Sender<Reply>>>, next: AtomicU64, dead: AtomicBool, plan: Plan, pub port: u16, pub token: String }
static NOW: Mutex<Option<Arc<Claw>>> = Mutex::new(None);
static START: Mutex<()> = Mutex::new(());
pub fn random(n: usize) -> String { let mut b = vec![0u8; n]; let _ = std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)); b.iter().map(|b| format!("{b:02x}")).collect() }
/// One text message as a client frame, which the protocol wants masked.
fn frame(kind: u8, b: &[u8]) -> Vec<u8> {
    let n = b.len(); let mut v = vec![0x80 | kind]; if n < 126 { v.push(0x80 | n as u8); } else if n < 65536 { v.push(0x80 | 126); v.extend((n as u16).to_be_bytes()); } else { v.push(0x80 | 127); v.extend((n as u64).to_be_bytes()); }
    let mut k = [0u8; 4]; let _ = std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut k)); v.extend(k); v.extend(b.iter().enumerate().map(|(i, c)| c ^ k[i % 4])); v
}
/// The next whole message. Answers pings on the way.
fn receive(r: &mut impl Read, pong: &mut dyn FnMut(&[u8])) -> std::io::Result<Vec<u8>> {
    let bad = |m: &str| std::io::Error::other(m.to_string()); let mut all = vec![];
    loop {
        let mut h = [0u8; 2]; r.read_exact(&mut h)?; let mut n = (h[1] & 127) as u64; if h[1] & 128 != 0 { return Err(bad("masked")); }
        if n == 126 { let mut b = [0; 2]; r.read_exact(&mut b)?; n = u16::from_be_bytes(b) as u64; } else if n == 127 { let mut b = [0; 8]; r.read_exact(&mut b)?; n = u64::from_be_bytes(b); }
        if n as usize + all.len() > 64 << 20 { return Err(bad("too long")); } let mut b = vec![0; n as usize]; r.read_exact(&mut b)?;
        match h[0] & 15 { 8 => return Err(bad("closed")), 9 => pong(&b), 10 => {} _ => { all.extend(b); if h[0] & 128 != 0 { return Ok(all); } } }
    }
}
fn connect(port: u16, token: &str) -> Result<(TcpStream, std::io::BufReader<TcpStream>), String> {
    let e = |e: std::io::Error| e.to_string(); let mut s = TcpStream::connect(("127.0.0.1", port)).map_err(e)?; let _ = s.set_nodelay(true); s.set_read_timeout(Some(Duration::from_secs(120))).map_err(e)?; s.set_write_timeout(Some(Duration::from_secs(20))).map_err(e)?;
    s.write_all(format!("GET / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: bWVyaWRpYW4tbWVyaWRpYQ==\r\nSec-WebSocket-Version: 13\r\n\r\n").as_bytes()).map_err(e)?;
    let mut r = std::io::BufReader::new(s.try_clone().map_err(e)?); let mut h = vec![]; while !h.ends_with(b"\r\n\r\n") { let mut b = [0]; r.read_exact(&mut b).map_err(e)?; h.push(b[0]); if h.len() > 16384 { return Err("not a WebSocket".into()); } } if !h.starts_with(b"HTTP/1.1 101") { return Err("not a WebSocket".into()); }
    let get = |r: &mut std::io::BufReader<TcpStream>| -> Result<J, String> { let b = receive(r, &mut |_| {}).map_err(e)?; J::parse(&String::from_utf8_lossy(&b)) };
    if get(&mut r)?["event"].str() != "connect.challenge" { return Err("unexpected greeting".into()); }
    let scopes = ja!["operator.read", "operator.write", "operator.admin", "operator.approvals", "operator.questions"];
    s.write_all(&frame(1, jo! {"type": "req", "id": "0", "method": "connect", "params": jo!{"minProtocol": 4, "maxProtocol": 4, "client": jo!{"id": "gateway-client", "version": "1.0.0", "platform": "linux", "mode": "backend"}, "role": "operator", "scopes": scopes, "caps": ja!["tool-events"], "auth": jo!{"token": token}}}.to_string().as_bytes())).map_err(e)?;
    loop { let j = get(&mut r)?; if j["id"].str() == "0" { if j["ok"].on() { break; } return Err(j["error"]["message"].str().to_string()); } } s.set_read_timeout(None).map_err(e)?; Ok((s, r))
}
impl Claw {
    pub fn tools(&self) -> &J { &self.plan.tools }
    pub fn dead(&self) -> bool { self.dead.load(Relaxed) }
    /// Ask OpenClaw for something. While it is still starting it says so, and the question is asked again.
    pub fn call(&self, method: &str, params: J) -> Result<J, String> { self.wait(method, params, 90, &|| false) }
    /// The same for what may take a slow computer minutes, such as the very first task. `off` ends the wait.
    pub fn wait(&self, method: &str, params: J, most: u64, off: &dyn Fn() -> bool) -> Result<J, String> {
        let end = Instant::now() + Duration::from_secs(most);
        loop {
            let id = self.next.fetch_add(1, Relaxed).to_string(); let (t, r) = channel(); self.asked.lock().unwrap().insert(id.clone(), t); let gone = "OpenClaw stopped.".to_string();
            if self.dead() || self.out.lock().unwrap().write_all(&frame(1, jo! {"type": "req", "id": &id, "method": method, "params": &params}.to_string().as_bytes())).is_err() { self.asked.lock().unwrap().remove(&id); return Err(gone); }
            let got = loop { match r.recv_timeout(Duration::from_millis(100)) { Err(RecvTimeoutError::Timeout) if Instant::now() < end => if off() { self.asked.lock().unwrap().remove(&id); return Err("stopped".into()); }, x => break x } };
            match got {
                Ok(Ok(j)) => return Ok(j), Err(RecvTimeoutError::Disconnected) => return Err(gone), Err(_) => { self.asked.lock().unwrap().remove(&id); return Err("OpenClaw does not answer.".into()); }
                Ok(Err(e)) => { if !e["retryable"].on() || Instant::now() > end { return Err(e["message"].str().into()); } std::thread::sleep(Duration::from_millis(e["retryAfterMs"].int().clamp(100, 2000) as u64)); }
            }
        }
    }
    /// End it: with `now` at once, otherwise with time to close its files.
    fn close(&self, now: bool) {
        self.dead.store(true, Relaxed); if let Some(mut c) = self.den.lock().unwrap().take() { if !now { drop(c.stdin.take()); let e = Instant::now(); while e.elapsed() < Duration::from_secs(8) { if !matches!(c.try_wait(), Ok(None)) { break; } std::thread::sleep(Duration::from_millis(50)); } } let _ = c.kill(); let _ = c.wait(); }
        let _ = self.out.lock().unwrap().shutdown(std::net::Shutdown::Both); self.asked.lock().unwrap().clear();
    }
}
/// Processor time, in hundredths of a second, that a process and everything below it have used. A slow computer may need
/// minutes to start OpenClaw; as long as this grows, it is getting somewhere.
fn effort(top: u32) -> u64 {
    let l: Vec<(u32, u32, u64)> = std::fs::read_dir("/proc").into_iter().flatten().flatten().filter_map(|e| { let p = e.file_name().to_str()?.parse().ok()?; let s = std::fs::read_to_string(e.path().join("stat")).ok()?; let f: Vec<&str> = s.rsplit_once(") ")?.1.split(' ').collect(); Some((p, f.get(1)?.parse().ok()?, f.get(11)?.parse::<u64>().ok()? + f.get(12)?.parse::<u64>().ok()?)) }).collect();
    let mut t = vec![top]; let mut i = 0; let mut n = 0; while i < t.len() { for p in &l { if p.0 == t[i] { n += p.2; } if p.1 == t[i] && !t.contains(&p.0) { t.push(p.0); } } i += 1; } n
}
/// The running OpenClaw, if there is one.
pub fn now() -> Option<Arc<Claw>> { NOW.lock().unwrap().clone().filter(|c| !c.dead()) }
pub fn stop(at_once: bool) { let c = NOW.lock().unwrap().take(); if let Some(c) = c { c.close(at_once); } }
/// Something the user should know, shown in the next task: the start may have happened before there was one.
pub static NOTE: Mutex<Option<String>> = Mutex::new(None);
/// OpenClaw with the current settings, started if needed. `off` ends the wait. `busy`: others are using it, so it is not started again now.
pub fn get(off: &dyn Fn() -> bool, busy: bool) -> Result<(Arc<Claw>, Vec<String>), String> {
    let c = Config::load(); let p = Provider::load(&c); let (extra, bad) = mcp::tools(); let want = plan(&p, &extra)?;
    let _one = loop { if let Ok(g) = START.try_lock() { break g; } if off() { return Err("stopped".into()); } std::thread::sleep(Duration::from_millis(50)); };
    if let Some(c) = now() { if c.plan == want || busy { return Ok((c, bad)); } stop(false); } else { stop(true); }
    if !there() { return Err("OpenClaw is not on this system. Start Meridian from its disc or USB stick, or install it from there again.".into()); }
    let mut last = String::new(); let mut refused = false;
    for again in [false, true] {
        let port = TcpListener::bind(("127.0.0.1", 0)).and_then(|l| l.local_addr()).map_err(|e| e.to_string())?.port(); let token = random(24); if again && refused { let f = format!("{}/openclaw.json", state()); let _ = std::fs::rename(&f, format!("{f}.broken")); } write(&want, port)?;
        let mut env = vars(&token); env.extend(want.env.iter().cloned()); if let Some(ca) = want.env.iter().find(|e| e.0 == "NODE_EXTRA_CA_CERTS") { env.push(("CODEX_CA_CERTIFICATE".into(), ca.1.clone())); } for ca in env.iter_mut().filter(|e| e.0 == "NODE_EXTRA_CA_CERTS" || e.0 == "CODEX_CA_CERTIFICATE") { let to = format!("{}/ca.pem", run()); let _ = std::fs::copy(&ca.1, to); ca.1 = "/run/meridian/ca.pem".into(); }
        let f = format!("{}/openclaw.json.broken", state()); if std::fs::metadata(&f).and_then(|m| m.modified()).is_ok_and(|m| m.elapsed().is_ok_and(|e| e.as_secs() < 5) || again && refused) { *NOTE.lock().unwrap() = Some("OpenClaw's settings had something in them that it does not accept. They are now in /data/agents/openclaw/openclaw.json.broken, and it runs without your additions.".into()); }
        let (mut den, tail) = room::den(&den(&p, env, &["gateway"], true))?; let t0 = Instant::now(); let mut seen = (0, t0);
        let got = loop {
            if let Ok(Some(s)) = den.try_wait() { refused = s.code() == Some(78); // its own word for settings it does not accept
                std::thread::sleep(Duration::from_millis(50)); let t = tail.lock().unwrap(); last = String::from_utf8_lossy(&t).trim().to_string(); eprintln!("openclaw ended ({s}): {last}"); break None; }
            if off() { let _ = den.kill(); let _ = den.wait(); return Err("stopped".into()); } if t0.elapsed().as_secs() >= 20 { let n = effort(den.id()); if n > seen.0 + 10 { seen = (n, Instant::now()); } }
            if seen.1.elapsed() > Duration::from_secs(90) || t0.elapsed() > Duration::from_secs(1500) { let _ = den.kill(); let _ = den.wait(); return Err("OpenClaw did not start in time. Try again.".into()); }
            if let Ok(x) = connect(port, &token) { break Some(x); } std::thread::sleep(Duration::from_millis(if t0.elapsed().as_secs() < 40 { 100 } else { 500 }));
        };
        // if the user's own additions to the settings were the reason, the second try is without them
        let Some((out, mut r)) = got else { continue };
        let c = Arc::new(Claw { den: Mutex::new(Some(den)), out: Mutex::new(out), asked: Default::default(), next: AtomicU64::new(1), dead: AtomicBool::new(false), plan: want, port, token }); *NOW.lock().unwrap() = Some(c.clone()); let me = c.clone();
        std::thread::spawn(move || {
            while let Ok(b) = receive(&mut r, &mut |p| { let _ = me.out.lock().unwrap().write_all(&frame(10, p)); }) {
                let Ok(j) = J::parse(&String::from_utf8_lossy(&b)) else { continue };
                if j["type"].str() == "res" { if let Some(t) = me.asked.lock().unwrap().remove(j["id"].str()) { let _ = t.send(if j["ok"].on() { Ok(j["payload"].clone()) } else { Err(j["error"].clone()) }); } } else { service::event(j["event"].str(), &j["payload"]); }
            }
            me.dead.store(true, Relaxed); me.asked.lock().unwrap().clear(); service::lost();
        });
        let _ = c.call("sessions.subscribe", jo! {}); service::joined(&c); return Ok((c, bad));
    }
    Err(format!("OpenClaw could not start. {}", last.lines().last().unwrap_or("").chars().take(300).collect::<String>()))
}
/// What every OpenClaw process gets. Two of these stop it from running commands itself, in schedules or in a terminal: that
/// would happen next to the key and outside Meridian's rules. The image carries OpenClaw's compiled code, which makes it start faster.
fn vars(token: &str) -> Vec<(String, String)> { let cache = if std::path::Path::new(&format!("{}/app/cache", image())).is_dir() { "/app/cache" } else { "/state/.cache" }; [("HOME", "/state"), ("PATH", "/usr/bin:/bin:/opt/ai/bin"), ("CLAUDE_CONFIG_DIR", "/state/claude-code"), ("CLAUDE_SECURESTORAGE_CONFIG_DIR", "/login"), ("CODEX_HOME", "/state/codex"), ("DISABLE_AUTOUPDATER", "1"), ("LD_LIBRARY_PATH", "/usr/lib:/lib"), ("LANG", "C.UTF-8"), ("OPENCLAW_STATE_DIR", "/state"), ("OPENCLAW_GATEWAY_TOKEN", token), ("OPENCLAW_DISABLE_BONJOUR", "1"), ("OPENCLAW_NO_RESPAWN", "1"), ("OPENCLAW_NO_AUTO_UPDATE", "1"), ("OPENCLAW_EXEC_SHELL_SNAPSHOT", "0"), ("OPENCLAW_DISABLE_CRON_HOST_EXECUTION", "1"), ("OPENCLAW_DISABLE_GATEWAY_LOCAL_TERMINALS", "1"), ("OPENCLAW_SKIP_GMAIL_WATCHER", "1"), ("OPENCLAW_SKIP_CANVAS_HOST", "1"), ("OPENCLAW_SKIP_BROWSER_CONTROL_SERVER", "1"), ("NODE_COMPILE_CACHE", cache), ("MERIDIAN_TOOLS", "/run/meridian/tools.sock")].iter().map(|(a, b)| (a.to_string(), b.to_string())).collect() }
fn den(p: &Provider, env: Vec<(String, String)>, args: &[&str], quiet: bool) -> J { let (ai, folder, file) = p.login().filter(|l| l.there() && l.bundled()).map_or(Default::default(), |l| (login::programs(), l.folder(), l.file)); let mut a = vec!["/usr/bin/node", APP]; a.extend(args); jo! {"den": image(), "state": state(), "run": run(), "ai": ai, "login": folder, "file": file, "quiet": quiet, "args": a.iter().map(|a| J::from(*a)).collect::<Vec<J>>(), "env": J::Obj(env.into_iter().map(|(k, v)| (k, v.into())).collect())} }

/// Make its folders, so that the `openclaw` command works before anything has been set up.
pub fn lay() -> Result<(), String> { for d in [book(), format!("{}/plugin", run())] { std::fs::create_dir_all(&d).map_err(|e| format!("{d}: {e}"))?; } Ok(()) }
/// Whether OpenClaw has something to do by itself: a schedule, or a chat channel to listen to.
pub fn needed(c: &Claw) -> bool {
    let on = |j: &J| !matches!(j["enabled"], J::Bool(false)); let ch = std::fs::read_to_string(format!("{}/openclaw.json", state())).ok().and_then(|t| J::parse(&t).ok()).is_some_and(|j| j["channels"].obj().iter().any(|(k, v)| k != "defaults" && on(v)));
    ch || c.call("cron.list", jo! {}).is_ok_and(|j| j["jobs"].arr().iter().any(on))
}

/// What went wrong with a turn, without advice about menus that Meridian does not have.
pub fn plain(e: &str, sub: Option<&login::Login>) -> String {
    let e = super::tools::plain(e.trim_start_matches(['⚠', '\u{fe0f}', ' ']).trim(), 1000); if e.is_empty() { return "The AI service reported an error.".into(); } let (a, b) = e.split_once("Error details:").unwrap_or((&e, "")); let has = |w: &str| a.contains(w);
    let said = if b.trim().is_empty() { String::new() } else { format!(" The service said: {}", b.trim()) };
    if has("sign in to the AI service") || has("accepting your login") || has("rejected your API key") { return match sub { Some(l) => format!("{} no longer accepts the sign-in. Sign in again in Settings, under Agents.{said}", l.name), None => format!("The AI service did not accept the key. Check it in Settings, under Agents.{said}") }; }
    // whole sentences go, so the rest still reads well
    let keep: Vec<&str> = a.split_inclusive(". ").flat_map(|x| x.split_inclusive('\n')).filter(|x| !["OpenClaw app", "`openclaw", "/new", "/compact", "Gateway", "/logs"].iter().any(|w| x.contains(w))).collect(); let a = keep.concat(); let a = a.trim(); if a.is_empty() { return format!("The AI service reported an error.{said}"); }
    format!("{a}{}{said}", if a.ends_with(['.', '!', '?']) { "" } else { "." })
}

/// `openclaw …` in the terminal: OpenClaw's own command line, in the room of the running one, or in one of its own if there is none.
pub fn cli(a: &[String]) -> ! {
    use std::os::unix::process::CommandExt; let die = |e: String| -> ! { eprintln!("{e}"); std::process::exit(1) }; if unsafe { libc::getuid() } == 0 { die("Run this as the normal user.".into()); }
    let j = super::ask(jo! {"op": "openclaw"}).unwrap_or_else(|e| die(e)); if !j["note"].str().is_empty() { eprintln!("{}", j["note"].str()); } let mut env = vars(j["token"].str()); for k in ["TERM", "COLORTERM", "COLUMNS", "LINES"] { if let Ok(v) = std::env::var(k) { env.push((k.into(), v)); } } for (k, v) in j["env"].obj() { env.push((k.clone(), v.str().into())); }
    let args: Vec<&str> = a.iter().map(|s| s.as_str()).collect(); let q = den(&Provider::load(&Config::load()), env, &args, false);
    if let Ok(c) = std::os::unix::net::UnixStream::connect(format!("{}/.run", state())) { if room::send_fds(&c, &q.to_string(), &[0, 1, 2]) {
        // keys such as Ctrl+C reach this process; it passes them on and waits for the result
        static LINE: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1); LINE.store(std::os::fd::AsRawFd::as_raw_fd(&c), Relaxed); extern "C" fn on(n: i32) { let b = n as u8; unsafe { libc::write(LINE.load(Relaxed), &b as *const u8 as _, 1); } }
        for n in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP, libc::SIGQUIT, libc::SIGWINCH] { unsafe { libc::signal(n, on as extern "C" fn(i32) as libc::sighandler_t); } }
        let mut b = [0u8]; loop { match (&c).read(&mut b) { Ok(1) => std::process::exit(b[0] as i32), Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {} _ => die("OpenClaw stopped.".into()) } }
    } }
    let e = std::process::Command::new(std::env::current_exe().unwrap_or("/usr/bin/meridian".into())).arg("agent-room").env_clear().env("MERIDIAN_DEN", q.to_string()).exec(); die(e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn counts_effort() { let mut c = std::process::Command::new("sh").args(["-c", "sh -c 'while :; do :; done' & read x; kill $!"]).stdin(std::process::Stdio::piped()).spawn().unwrap(); std::thread::sleep(Duration::from_millis(600)); let n = effort(c.id()); drop(c.stdin.take()); let _ = c.wait(); assert!(n > 10, "{n}"); assert_eq!(effort(0x7fff_fff0), 0); }
    #[test]
    fn frames_survive_the_trip() {
        for n in [0usize, 5, 125, 126, 65535, 65536, 200_000] {
            let b: Vec<u8> = (0..n).map(|i| i as u8).collect(); let f = frame(1, &b); assert!(receive(&mut &f[..], &mut |_| {}).is_err(), "a server never masks");
            // the same message as a server sends it
            let skip = if n < 126 { 2 } else if n < 65536 { 4 } else { 10 }; let k = &f[skip..skip + 4]; let mut s = f[..skip].to_vec(); s[1] &= 127; s.extend(f[skip + 4..].iter().enumerate().map(|(i, c)| c ^ k[i % 4])); assert_eq!(receive(&mut &s[..], &mut |_| {}).unwrap(), b);
        }
        let mut two = vec![0x01, 2, b'a', b'b', 0x89, 1, b'!', 0x80, 1, b'c']; let mut p = vec![]; assert_eq!(receive(&mut &two[..], &mut |x| p = x.to_vec()).unwrap(), b"abc"); assert_eq!(p, b"!"); two.truncate(4); assert!(receive(&mut &two[..], &mut |_| {}).is_err());
    }
    #[test]
    fn errors_make_sense_here() {
        assert_eq!(plain("⚠️ Couldn't sign in to the AI service. Sign in again under Models in the OpenClaw app or run `openclaw configure`.\n\nError details: invalid x-api-key", None), "The AI service did not accept the key. Check it in Settings, under Agents. The service said: invalid x-api-key");
        assert_eq!(plain("⚠️ The AI service is having trouble. Please try again in a moment. For details, open Settings → Logs in the OpenClaw app or run `openclaw logs`.", None), "The AI service is having trouble. Please try again in a moment."); assert_eq!(plain(" ", None), "The AI service reported an error."); assert_eq!(plain("test busy", None), "test busy.");
    }
    #[test]
    fn codex_leaves_no_trace() {
        let mut j = J::parse(r#"{"plugins":{"allow":["x","openai","codex"],"entries":{"codex":{"enabled":true},"y":{}}}}"#).unwrap(); drop_codex(&mut j); assert_eq!(j.to_string(), r#"{"plugins":{"allow":["x"],"entries":{"y":{}}}}"#); let was = j.to_string(); drop_codex(&mut j); assert_eq!(j.to_string(), was);
    }
    #[test]
    fn meridians_settings_win_but_additions_stay() {
        let mut have = J::parse(r#"{"channels":{"telegram":{"enabled":true}},"tools":{"allow":["exec"],"codeMode":{"enabled":true},"loop":1},"plugins":{"allow":["x"]}}"#).unwrap();
        merge(&mut have, &J::parse(r#"{"tools":{"allow":["meridian"],"codeMode":{"enabled":false}},"plugins":{"allow":["meridian"]}}"#).unwrap(), "");
        assert_eq!(have.to_string(), r#"{"channels":{"telegram":{"enabled":true}},"tools":{"allow":["meridian"],"codeMode":{"enabled":false},"loop":1},"plugins":{"allow":["x","meridian"]}}"#);
    }
}
