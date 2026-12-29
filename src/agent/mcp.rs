//! The Model Context Protocol, in both directions. As a client, Meridian gives its agents the tools of servers the user
//! added in Settings; each server that runs on this computer gets a room of its own. As a server (`meridian mcp`), it lets
//! an agent from outside, such as a coding assistant, use Meridian's tools under the same rules.
use super::http::{request, Opts, Url};
use super::room::{self, Conf};
use super::service::key;
use crate::config::Config;
use crate::json::J;
use crate::{ja, jo};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

const VERSION: &str = "2025-06-18";
type Waiting = Arc<Mutex<HashMap<u64, Sender<J>>>>;
enum Way { Program { child: Mutex<Child>, input: Mutex<ChildStdin>, wait: Waiting }, Web { url: Url, session: Mutex<String> } }
struct Server { name: String, line: String, way: Way, next: AtomicU64 }
impl Drop for Server { fn drop(&mut self) { if let Way::Program { child, .. } = &self.way { let mut c = child.lock().unwrap_or_else(|e| e.into_inner()); let _ = c.kill(); let _ = c.wait(); } } }
struct Known { servers: HashMap<String, Arc<Server>>, names: HashMap<String, (String, String)> }
static KNOWN: OnceLock<Mutex<Known>> = OnceLock::new();
fn known() -> std::sync::MutexGuard<'static, Known> { KNOWN.get_or_init(|| Mutex::new(Known { servers: HashMap::new(), names: HashMap::new() })).lock().unwrap_or_else(|e| e.into_inner()) }

/// Servers in the preferences: `agent.tool.NAME = command`, `= net command` if it may use the internet, or `= https://…`.
pub fn configured(c: &Config) -> Vec<(String, String)> { c.map.iter().filter_map(|(k, v)| { let n = k.strip_prefix("agent.tool.")?; (!n.is_empty() && n.len() <= 24 && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') && !v.is_empty()).then(|| (n.to_string(), v.clone())) }).collect() }
/// Close connections that depend on a key that has just changed.
pub fn forget(k: &str) { if let Some(n) = k.strip_prefix("tool.").and_then(|n| n.split('@').next()) { known().servers.remove(n); } }

impl Server {
    fn open(name: &str, line: &str) -> Result<Server, String> {
        let way = if line.starts_with("http://") || line.starts_with("https://") {
            let url = Url::parse(line)?; if !url.tls && url.host != "localhost" && url.host != "127.0.0.1" { return Err("Use an https:// address.".into()); } Way::Web { url, session: Mutex::default() }
        } else {
            let (net, cmd) = match line.strip_prefix("net ") { Some(c) => (true, c), None => (false, line) }; let store = format!("{}/mcp-{name}", std::env::var("MERIDIAN_AGENTS").unwrap_or("/data/agents".into()));
            let mut c = room::start(&Conf { files: "private".into(), store, net, exec: format!("exec {cmd}"), theme: String::new(), app: String::new() })?; let wait: Waiting = Arc::default(); let w = wait.clone(); let out = BufReader::new(c.stdout.take().unwrap()); let mut err = c.stderr.take().unwrap();
            let input = c.stdin.take().unwrap(); let me = name.to_string(); std::thread::spawn(move || { let mut b = [0; 4096]; while let Ok(n) = err.read(&mut b) { if n == 0 { break; } eprint!("[{me}] {}", String::from_utf8_lossy(&b[..n])); } });
            std::thread::spawn(move || { for l in out.lines() { let Ok(l) = l else { break }; let Ok(j) = J::parse(&l) else { continue }; if j["method"].is_null() { if let Some(t) = w.lock().unwrap().remove(&(j["id"].int() as u64)) { let _ = t.send(j); } } } w.lock().unwrap().clear(); });
            Way::Program { child: Mutex::new(c), input: Mutex::new(input), wait }
        };
        let s = Server { name: name.into(), line: line.into(), way, next: AtomicU64::new(1) }; let no = Arc::new(AtomicBool::new(false));
        s.call("initialize", jo! {"protocolVersion": VERSION, "capabilities": jo!{}, "clientInfo": jo!{"name": "meridian", "version": env!("CARGO_PKG_VERSION")}}, 60, &no)?; s.tell("notifications/initialized")?; Ok(s)
    }
    fn tell(&self, m: &str) -> Result<(), String> { let j = jo! {"jsonrpc": "2.0", "method": m}; match &self.way { Way::Program { input, .. } => input.lock().unwrap().write_all(format!("{j}\n").as_bytes()).map_err(|e| e.to_string()), Way::Web { .. } => self.post(&j, 20, &Arc::default()).map(|_| ()) } }
    fn call(&self, m: &str, p: J, secs: u64, cancel: &Arc<AtomicBool>) -> Result<J, String> {
        let id = self.next.fetch_add(1, Relaxed); let q = jo! {"jsonrpc": "2.0", "id": id, "method": m, "params": p};
        let r = match &self.way {
            Way::Program { input, wait, .. } => {
                let (t, r) = channel(); wait.lock().unwrap().insert(id, t); let gone = || format!("The tool server \"{}\" stopped. Check its command in Settings, under Agents.", self.name); input.lock().unwrap().write_all(format!("{q}\n").as_bytes()).map_err(|_| gone())?; let at = Instant::now();
                loop { match r.recv_timeout(Duration::from_millis(200)) { Ok(j) => break j, Err(RecvTimeoutError::Disconnected) => return Err(gone()), Err(_) => { if cancel.load(Relaxed) { return Err("stopped".into()); } if at.elapsed().as_secs() > secs { wait.lock().unwrap().remove(&id); return Err(format!("\"{}\" did not answer within {secs} seconds.", self.name)); } } } }
            }
            Way::Web { .. } => self.post(&q, secs, cancel)?,
        };
        if !r["error"].is_null() { return Err(format!("{}: {}", self.name, super::tools::plain(r["error"]["message"].str(), 500))); } Ok(r["result"].clone())
    }
    fn post(&self, q: &J, secs: u64, cancel: &Arc<AtomicBool>) -> Result<J, String> {
        let Way::Web { url, session } = &self.way else { return Err("no address".into()) }; let mut h = vec![("Content-Type", "application/json".to_string()), ("Accept", "application/json, text/event-stream".into()), ("MCP-Protocol-Version", VERSION.into())];
        let k = key(&super::bound(&format!("tool.{}", self.name), &self.line)); if !k.is_empty() { h.push(("Authorization", format!("Bearer {k}"))); } let s = session.lock().unwrap().clone(); if !s.is_empty() { h.push(("Mcp-Session-Id", s)); }
        let r = request("POST", url, &h, Some(&q.to_string()), Opts { cancel: cancel.clone(), idle: Duration::from_secs(secs), ..Default::default() })?; if let Some(s) = r.header("mcp-session-id") { *session.lock().unwrap() = s.into(); }
        match r.status { 202 | 204 => return Ok(J::Null), 200 => {} 401 | 403 => return Err(format!("\"{}\" did not accept the key. Set it in Settings, under Agents.", self.name)), 404 if !session.lock().unwrap().is_empty() => { known().servers.remove(&self.name); return Err(format!("\"{}\" ended the connection. Try again.", self.name)); } n => return Err(format!("\"{}\" answered with error {n}.", self.name)) }
        if q["id"].is_null() { return Ok(J::Null); } if !r.header("content-type").unwrap_or("").contains("event-stream") { return J::parse(&r.text(16 << 20)).map_err(|e| format!("\"{}\" sent something damaged: {e}", self.name)); }
        let mut a = None; let e = r.events(|d| { if let Ok(j) = J::parse(d) { if j["id"].to_string() == q["id"].to_string() && j["method"].is_null() { a = Some(j); return false; } } true }); a.ok_or_else(|| e.err().map_or(format!("\"{}\" did not answer.", self.name), |e| e.to_string()))
    }
}
fn server(name: &str) -> Result<Arc<Server>, String> {
    let line = configured(&Config::load()).into_iter().find(|s| s.0 == name).map(|s| s.1).ok_or(format!("The tool server \"{name}\" was removed in Settings."))?;
    if let Some(s) = known().servers.get(name) { let alive = match &s.way { Way::Program { child, .. } => matches!(child.lock().unwrap().try_wait(), Ok(None)), _ => true }; if s.line == line && alive { return Ok(s.clone()); } }
    let s = Arc::new(Server::open(name, &line)?); known().servers.insert(name.into(), s.clone()); Ok(s)
}
/// Every tool of every configured server, named `mcp_SERVER__TOOL`, and what went wrong with servers that did not answer.
pub fn tools() -> (Vec<J>, Vec<String>) {
    let h: Vec<_> = configured(&Config::load()).into_iter().map(|(n, _)| { let m = n.clone(); (n, std::thread::spawn(move || -> Result<Vec<J>, String> { let s = server(&m)?; let no = Arc::default(); let mut v = vec![]; let mut cur = J::Null; for _ in 0..20 { let mut p = jo! {}; if !cur.is_null() { p.set("cursor", &cur); } let r = s.call("tools/list", p, 30, &no)?; v.extend(r["tools"].arr().iter().cloned()); cur = r["nextCursor"].clone(); if cur.is_null() { break; } } Ok(v) })) }).collect();
    let (mut v, mut bad) = (vec![], vec![]);
    for (n, t) in h {
        match t.join().unwrap_or(Err("failed".into())) {
            Err(e) => bad.push(format!("The tools of \"{n}\" are not available: {e}")),
            Ok(l) => for t in l.iter().take(60) { let o = t["name"].str(); let safe: String = o.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).collect(); let mut k = format!("mcp_{n}__{safe}"); k.truncate(64); let mut s = t["inputSchema"].clone(); if s["type"].str() != "object" { s = jo! {"type": "object", "properties": jo!{}}; } known().names.insert(k.clone(), (n.clone(), o.into())); v.push(jo! {"name": k, "description": format!("{} (from the tool server \"{n}\", which the user added)", super::tools::plain(t["description"].str(), 1500)), "input_schema": s}); },
        }
    }
    (v, bad)
}
pub fn call(name: &str, input: &J, cancel: &Arc<AtomicBool>) -> Result<(String, Option<(String, String)>), String> {
    let mut at = known().names.get(name).cloned(); if at.is_none() { tools(); at = known().names.get(name).cloned(); } let (s, tool) = at.ok_or("That tool is not available any more.")?;
    let r = server(&s)?.call("tools/call", jo! {"name": tool, "arguments": input}, 600, cancel)?; let mut t = vec![]; let mut pic = None;
    for c in r["content"].arr() { match c["type"].str() { "text" => t.push(super::work::clean(c["text"].str())), "image" => pic = Some((c["mimeType"].str().to_string(), c["data"].str().to_string())), "resource" => t.push(super::work::clean(c["resource"]["text"].str())), "resource_link" => t.push(c["uri"].str().into()), _ => {} } }
    if t.is_empty() && !r["structuredContent"].is_null() { t.push(r["structuredContent"].to_string()); } let t = t.join("\n"); if r["isError"].on() { Err(t) } else { Ok((if t.is_empty() && pic.is_none() { "Done.".into() } else { t }, pic)) }
}

/// `meridian mcp [folder]`: Meridian's tools for an agent from outside, over standard input and output.
pub fn serve(folder: Option<&str>) -> ! {
    fn out(j: J) { let mut o = std::io::stdout().lock(); let _ = o.write_all(format!("{j}\n").as_bytes()); let _ = o.flush(); }
    let files = folder.map(|f| std::fs::canonicalize(f).map_or(f.to_string(), |p| p.to_string_lossy().into_owned())); let (tx, rx) = channel::<J>();
    std::thread::spawn(move || {
        let mut link = None; let mut list = J::Null;
        for q in rx {
            let id = q["id"].clone(); let bad = |code: i64, m: &str| out(jo! {"jsonrpc": "2.0", "id": &id, "error": jo!{"code": code, "message": m}});
            match q["method"].str() {
                "initialize" => {
                    let name = q["params"]["clientInfo"]["name"].str(); let mut g = jo! {"op": "guest", "name": name}; if let Some(f) = &files { g.set("files", f); }
                    match super::Link::open().and_then(|mut l| l.ask(&g).map(|r| (l, r))) { Ok((l, r)) => { link = Some(l); list = r["tools"].clone(); } Err(e) => { bad(-32000, &e); continue; } }
                    let v = q["params"]["protocolVersion"].str(); out(jo! {"jsonrpc": "2.0", "id": &id, "result": jo!{"protocolVersion": if ["2024-11-05", "2025-03-26", VERSION].contains(&v) { v } else { VERSION }, "capabilities": jo!{"tools": jo!{}}, "serverInfo": jo!{"name": "meridian", "version": env!("CARGO_PKG_VERSION")},
                        "instructions": "Tools of the Meridian operating system. Commands, files and apps run in a private room; file changes are held until the user keeps them. Some tools wait for the user's permission, which can take a while."}});
                }
                "tools/list" => out(jo! {"jsonrpc": "2.0", "id": &id, "result": jo!{"tools": list.arr().iter().map(|t| jo!{"name": &t["name"], "description": &t["description"], "inputSchema": &t["input_schema"]}).collect::<Vec<J>>()}}),
                "tools/call" => { let Some(l) = &mut link else { bad(-32002, "Not initialized."); continue }; let p = &q["params"]; let i = if p["arguments"].is_null() { jo! {} } else { p["arguments"].clone() };
                    let r = l.ask(&jo! {"op": "call", "id": &id, "name": &p["name"], "input": i}); let (c, f) = match r { Ok(r) => (match &r["content"] { J::Str(s) => ja![jo!{"type": "text", "text": s}], a => J::Arr(a.arr().iter().map(|b| if b["type"].str() == "image" { jo! {"type": "image", "data": &b["source"]["data"], "mimeType": &b["source"]["media_type"]} } else { b.clone() }).collect()) }, r["failed"].on()), Err(e) => (ja![jo!{"type": "text", "text": e}], true) }; out(jo! {"jsonrpc": "2.0", "id": &id, "result": jo!{"content": c, "isError": f}}) }
                _ => bad(-32601, "Not supported."),
            }
        }
        std::process::exit(0)
    });
    // pings are answered at once, even while a tool waits for the user
    for l in std::io::stdin().lock().lines() { let Ok(l) = l else { break }; if l.trim().is_empty() { continue; } match J::parse(&l) { Err(_) => out(jo! {"jsonrpc": "2.0", "id": J::Null, "error": jo!{"code": -32700, "message": "Parse error"}}), Ok(q) if q["id"].is_null() => {} Ok(q) if q["method"].str() == "ping" => out(jo! {"jsonrpc": "2.0", "id": &q["id"], "result": jo!{}}), Ok(q) => { let _ = tx.send(q); } } }
    drop(tx); loop { std::thread::sleep(Duration::from_secs(1)); }
}
