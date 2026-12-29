//! The Agents page of Settings: which AI model to use, what agents may do, and extra tools for them.
use super::settings::{set, Row};
use crate::agent::{ask, bound};
use crate::agent::login;
use crate::agent::model::{CODEX, KNOWN};
use crate::client::{Kind, Ui};
use crate::gfx::*;
use crate::{jo, wire::init_call};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct St { keys: Vec<String>, models: Vec<String>, bad: Vec<String>, msg: (String, bool), busy: bool, url: String, asked: bool, who: Option<Result<String, String>>, wait: bool }
#[derive(Default)]
pub struct Page { sh: Arc<Mutex<St>>, key: String, tool: [String; 3], name: String, had: String, pub h: f32 }
const EFFORT: [(&str, &str); 5] = [("low", "Low, quick and cheap"), ("medium", "Medium"), ("high", "High"), ("xhigh", "Very high"), ("max", "Highest, slow and costly")];
const SERVICES: [(&str, &str); 5] = [("claude-code", "Claude subscription (Claude Code)"), ("codex", "ChatGPT subscription (Codex)"), ("claude", "Claude with an API key"), ("openai", "Another service"), ("local", "On my own computers")];
const MODES: [(&str, &str); 3] = [("all", "Ask before anything"), ("smart", "Ask when it matters"), ("free", "Don't ask")];

/// The address of the computer this one gets its network from: for a virtual machine, usually the PC it runs on.
fn gateway() -> Option<String> { let t = std::fs::read_to_string("/proc/net/route").ok()?; t.lines().skip(1).find_map(|l| { let f: Vec<&str> = l.split_whitespace().collect(); (f.get(1) == Some(&"00000000")).then(|| u32::from_str_radix(f.get(2)?, 16).ok()).flatten() }).map(|g| { let b = g.to_ne_bytes(); format!("{}.{}.{}.{}", b[0], b[1], b[2], b[3]) }) }

impl Page {
    fn bg(&self, f: impl FnOnce() -> Box<dyn FnOnce(&mut St) + Send> + Send + 'static) { let s = self.sh.clone(); s.lock().unwrap().busy = true; std::thread::spawn(move || { let g = f(); let mut s = s.lock().unwrap(); s.busy = false; g(&mut s); }); }
    fn load(&self) { self.bg(|| { let k = ask(jo! {"op": "keys"}); Box::new(move |s| if let Ok(k) = k { s.keys = k["keys"].arr().iter().map(|k| k.str().to_string()).collect(); }) }); }
    fn keep(&mut self, name: &str, key: &str) { let r = init_call(&format!("agentkey {name} {key}")); let mut s = self.sh.lock().unwrap(); match r { Ok(_) => { s.keys.retain(|k| k != name); if !key.is_empty() { s.keys.push(name.into()); } s.msg = (if key.is_empty() { "The key was removed." } else { "The key was saved." }.into(), true); } Err(e) => s.msg = (e, false) } }
    /// Look for a model service on this computer and on the PC it may be running inside.
    fn find(&self) {
        self.bg(|| {
            let mut hosts = vec!["localhost".to_string()]; hosts.extend(gateway()); let mut v = vec![]; for h in &hosts { for (p, n) in [(11434, "Ollama"), (1234, "LM Studio"), (8080, "llama.cpp"), (8000, "vLLM")] { let u = format!("http://{h}:{p}/v1"); v.push((n, u.clone(), std::thread::spawn(move || ask(jo! {"op": "check", "provider": jo!{"kind": "local", "url": u}})))); } }
            let hit = v.into_iter().filter_map(|(n, u, t)| t.join().ok()?.ok().map(|j| (n, u, j))).next();
            Box::new(move |s| match hit { Some((n, u, j)) => { s.models = j["models"].arr().iter().map(|m| m.str().into()).collect(); s.msg = (format!("Found {n}, with {} model{}.", s.models.len(), if s.models.len() == 1 { "" } else { "s" }), true); s.url = u; } None => s.msg = (format!("No model service was found on this computer{}. Start one, or type its address.", if hosts.len() > 1 { format!(" or at {}", hosts[1]) } else { String::new() }), false) })
        });
    }
    fn check(&self, ui: &Ui) {
        let k = ui.cfg.get("agent.provider").to_string(); let u = if k == "claude" { crate::agent::model::CLAUDE_URL.to_string() } else { ui.cfg.get(&format!("agent.{k}.url")).trim_end_matches('/').to_string() };
        self.bg(move || { let r = ask(jo! {"op": "check", "provider": jo!{"kind": k, "url": u}}); Box::new(move |s| match r { Ok(j) => { s.models = j["models"].arr().iter().map(|m| m.str().into()).collect(); s.msg = (format!("It works. {} model{} available.", s.models.len(), if s.models.len() == 1 { " is" } else { "s are" }), true); } Err(e) => s.msg = (e, false) }) });
    }
    /// Ask the program who is signed in. With `wait`, keep asking while the user signs in.
    fn who(&self, l: &'static login::Login, wait: bool) {
        { let mut s = self.sh.lock().unwrap(); if s.wait { return; } s.wait = wait; } let sh = self.sh.clone();
        std::thread::spawn(move || { let t = std::time::Instant::now(); loop { let r = l.who(); let end = !wait || !matches!(&r, Err(e) if e.is_empty()) || t.elapsed().as_secs() > 900; let mut s = sh.lock().unwrap(); if wait && !s.wait { return; } if end { s.wait = false; if r.is_ok() && wait { s.msg = ("You are signed in. Your agents can start.".into(), true); } } s.who = Some(r); if end { return; } drop(s); std::thread::sleep(std::time::Duration::from_secs(2)); } });
    }
    fn account(&mut self, ui: &mut Ui, c: &mut Row, l: &'static login::Login) {
        let r = c.line(ui, "Account"); let t = ui.t.clone(); let (who, wait) = { let s = self.sh.lock().unwrap(); (s.who.clone(), s.wait) }; if who.is_none() || wait { ui.after(300); }
        let shown = match &who { None => "Checking…".to_string(), Some(Ok(w)) => w.clone(), Some(Err(_)) if wait => "Waiting for you to sign in…".into(), _ => "Not signed in".into() }; let b = rect(r.right() - 92.0, r.y + 9.0, 92.0, 32.0); let mut x = b.x;
        match &who { None => x = r.right() + 12.0, Some(Err(e)) if e.is_empty() => {
            if ui.btn(b, "Sign In…", Kind::Primary) { self.sh.lock().unwrap().msg.0.clear(); ui.command(&format!("launch terminal {}", l.begin(false))); self.who(l, true); }
            if l.kind == "codex" { x -= 124.0; if ui.btn(rect(x, b.y, 116.0, 32.0), "With a Code…", Kind::Plain) { self.sh.lock().unwrap().msg.0.clear(); ui.command(&format!("launch terminal {}", l.begin(true))); self.who(l, true); } }
        } _ => if ui.btn(b, "Sign Out", Kind::Plain) { self.sh.lock().unwrap().who = None; self.bg(move || { let r = l.out(); let w = l.who(); Box::new(move |s| { s.msg = match r { Ok(()) => ("You are signed out.".into(), true), Err(e) => (e, false) }; s.who = Some(w); }) }); } }
        ui.cv.text_in(rect(r.x + 90.0, r.y, x - r.x - 102.0, r.h), Align::Right, 13.5, Weight::Medium, if matches!(who, Some(Ok(_))) { t.good } else { t.dim }, &shown);
        if let Some(Err(e)) = &who { let mut s = self.sh.lock().unwrap(); if !e.is_empty() && s.msg.0.is_empty() { s.msg = (e.clone(), false); } }
    }
    fn field(&self, ui: &mut Ui, c: &mut Row, label: &str, k: &str, hint: &str) { let r = c.line(ui, label); let mut v = ui.cfg.get(k).to_string(); if ui.field(rect(r.right() - 300.0, r.y + 9.0, 300.0, 32.0), k, &mut v, hint, false).0 { set(ui, k, v.trim_start()); } }
    fn choose(&self, ui: &mut Ui, c: &mut Row, label: &str, k: &str, o: &[(&str, &str)]) { let r = c.line(ui, label); let mut i = o.iter().position(|x| x.0 == ui.cfg.get(k)).unwrap_or(0); if ui.select(rect(r.right() - 230.0, r.y + 9.0, 230.0, 32.0), k, &o.iter().map(|x| x.1.to_string()).collect::<Vec<_>>(), &mut i) { set(ui, k, o[i].0); } }
    fn key_row(&mut self, ui: &mut Ui, c: &mut Row, label: &str, name: &str) {
        let r = c.line(ui, label); let t = ui.t.clone(); if self.sh.lock().unwrap().keys.iter().any(|k| k == name) { ui.cv.text_in(rect(r.x, r.y, r.w - 104.0, r.h), Align::Right, 13.5, Weight::Medium, t.good, "Saved"); if ui.btn(rect(r.right() - 92.0, r.y + 9.0, 92.0, 32.0), "Remove", Kind::Plain) { self.keep(name, ""); } return; }
        let mut v = std::mem::take(&mut self.key); let (_, sub) = ui.field(rect(r.right() - 300.0, r.y + 9.0, 220.0, 32.0), "agentkey", &mut v, "Paste your key", true); let v = v.trim().to_string(); if (ui.btn(rect(r.right() - 72.0, r.y + 9.0, 72.0, 32.0), "Save", if v.is_empty() { Kind::Plain } else { Kind::Primary }) || sub) && !v.is_empty() { self.keep(name, &v); ui.focus = None; if self.sh.lock().unwrap().msg.1 && !name.starts_with("tool.") { self.check(ui); } } else { self.key = v; }
    }
    pub fn draw(&mut self, ui: &mut Ui, c: &mut Row) {
        let t = ui.t.clone(); let y0 = c.y; if !std::mem::replace(&mut self.sh.lock().unwrap().asked, true) { self.load(); let s = self.sh.clone(); std::thread::spawn(move || { let r = ask(jo! {"op": "tools"}); if let Ok(j) = r { s.lock().unwrap().bad = j["errors"].arr().iter().map(|e| e.str().into()).collect(); } }); }
        let u = std::mem::take(&mut self.sh.lock().unwrap().url); if !u.is_empty() { set(ui, "agent.local.url", &u); let m = self.sh.lock().unwrap().models.clone(); if !m.iter().any(|m| m == ui.cfg.get("agent.local.model")) { if let Some(m) = m.first() { set(ui, "agent.local.model", m); } } }
        let kind = ui.cfg.get("agent.provider").to_string(); if kind != self.had { self.had = kind.clone(); self.key.clear(); let mut s = self.sh.lock().unwrap(); s.models.clear(); s.msg.0.clear(); s.who = None; s.wait = false; drop(s); if let Some(l) = login::of(&kind) { self.who(l, false); } }
        let (models, msg, busy, bad) = { let s = self.sh.lock().unwrap(); (s.models.clone(), s.msg.clone(), s.busy, s.bad.clone()) }; if busy { ui.after(150); }
        c.head(ui, "AI model"); let n = match kind.as_str() { "claude" => 5, "claude-code" | "codex" => 4, _ => 6 }; c.card(ui, n); { let r = c.line(ui, "Use"); let mut i = SERVICES.iter().position(|s| s.0 == kind).unwrap_or(2); if ui.select(rect(r.right() - 300.0, r.y + 9.0, 300.0, 32.0), "agent.provider", &SERVICES.map(|s| s.1.to_string()), &mut i) { set(ui, "agent.provider", SERVICES[i].0); } }
        let sub = login::of(&kind);
        if let Some(l) = sub {
            self.account(ui, c, l); let known = if kind == "codex" { &CODEX[..] } else { &KNOWN[..] }; let k = format!("agent.{kind}.model"); let cur = ui.cfg.get(&k).to_string(); let mut o: Vec<(&str, &str)> = known.iter().map(|k| (k.id, k.name)).collect(); if !o.iter().any(|o| o.0 == cur) { o.push((&cur, &cur)); } self.choose(ui, c, "Model", &k, &o); self.choose(ui, c, "Thinking", "agent.effort", &EFFORT);
            if !msg.0.is_empty() { c.y += 10.0; for s in font::wrap(&msg.0, 13.0, Weight::Medium, c.w - 8.0) { ui.text(c.x + 4.0, c.y, 13.0, Weight::Medium, if msg.1 { t.good } else { t.danger }, &s); c.y += 18.0; } }
        }
        else if kind == "claude" {
            self.key_row(ui, c, "API key", "claude"); let mut ids: Vec<(String, String)> = KNOWN.iter().map(|k| (k.id.to_string(), k.name.to_string())).collect(); for m in &models { if !ids.iter().any(|i| i.0 == *m) { ids.push((m.clone(), m.clone())); } } let cur = ui.cfg.get("agent.claude.model").to_string(); if !ids.iter().any(|i| i.0 == cur) { ids.push((cur.clone(), cur)); }
            let o: Vec<(&str, &str)> = ids.iter().map(|i| (i.0.as_str(), i.1.as_str())).collect(); self.choose(ui, c, "Model", "agent.claude.model", &o); self.choose(ui, c, "Thinking", "agent.effort", &EFFORT);
        } else {
            self.field(ui, c, "Address", &format!("agent.{kind}.url"), if kind == "openai" { "https://service.example/v1" } else { "http://localhost:11434/v1" }); if kind == "openai" { let n = bound("openai", ui.cfg.get("agent.openai.url")); self.key_row(ui, c, "API key", &n); }
            let k = format!("agent.{kind}.model"); if models.is_empty() { self.field(ui, c, "Model", &k, "Name of the model"); } else { let mut o: Vec<(&str, &str)> = models.iter().map(|m| (m.as_str(), m.as_str())).collect(); let cur = ui.cfg.get(&k).to_string(); if !models.contains(&cur) { o.insert(0, (cur.as_str(), if cur.is_empty() { "Choose a model" } else { &cur })); } self.choose(ui, c, "Model", &k, &o); }
            c.toggle(ui, "The model can see pictures", &format!("agent.{kind}.vision")); if kind == "local" { self.choose(ui, c, "How much it can keep in mind", "agent.local.context", &[("8000", "8,000 tokens"), ("16000", "16,000 tokens"), ("32000", "32,000 tokens"), ("64000", "64,000 tokens"), ("128000", "128,000 tokens")]); }
        }
        if sub.is_none() { let r = c.line(ui, ""); let bw = 150.0; if ui.btn(rect(r.x, r.y + 9.0, bw, 32.0), if busy { "Checking…" } else { "Check Connection" }, Kind::Plain) && !busy { self.check(ui); } let mut mx = r.x + bw + 12.0; if kind == "local" { if ui.btn(rect(mx, r.y + 9.0, 110.0, 32.0), "Find Models", Kind::Plain) && !busy { self.find(); } mx += 122.0; }
        if !msg.0.is_empty() { let l = font::wrap(&msg.0, 12.5, Weight::Regular, r.right() - mx); for (i, s) in l.iter().take(3).enumerate() { ui.cv.text(mx, r.cy() - l.len().min(3) as f32 * 8.0 + i as f32 * 16.0, 12.5, Weight::Regular, if msg.1 { t.good } else { t.danger }, s); } } }
        c.y += 10.0; c.y += ui.para(c.x, c.y, c.w, match kind.as_str() {
            "claude-code" => "Uses your Claude plan and its limits, so there is no separate bill per task. You sign in inside Claude Code itself, in Terminal and your browser; Meridian does not read the login. OpenClaw starts Claude Code for its agents, and everything they do on this computer still goes through Meridian's permissions. Anthropic decides what a plan covers and may change it. What you ask, and the files and screens an agent looks at, are sent to Anthropic. Some models need an account that allows requests to be kept for 30 days.",
            "codex" => "Uses your ChatGPT plan and its limits, so there is no separate bill per task. You sign in inside Codex itself, in Terminal and your browser; Meridian does not read the login. If the browser does not come up, use a code instead; that has to be allowed in ChatGPT's security settings. OpenClaw starts Codex for its agents, and everything they do on this computer still goes through Meridian's permissions. What you ask, and the files and screens an agent looks at, are sent to OpenAI.",
            "claude" => "Create a key at platform.claude.com. It is stored where only the agent service can read it, and agents never see it. What you ask, and the files and screens an agent looks at, are sent to Anthropic. Some models, such as Claude Opus 5.6, need an account that allows requests to be kept for 30 days.", "openai" => "For any service that offers the OpenAI chat format. What you ask, and the files and screens an agent looks at, are sent there.", _ => "Nothing leaves your network. Works with Ollama, LM Studio, llama.cpp and vLLM, on this computer or another. Find Models also looks on the PC that runs this virtual machine; the service there must accept connections from the network. Choose a model that can use tools." }) + 20.0;
        c.head(ui, "What agents may do"); c.card(ui, 4); self.choose(ui, c, "When they need permission", "agent.mode", &MODES); self.choose(ui, c, "Files", "agent.files", &[("home", "Home folder"), ("none", "No files")]); c.toggle(ui, "Internet for the programs they run", "agent.net"); c.toggle(ui, "Let me review file changes first", "agent.review");
        c.y += 10.0; c.y += ui.para(c.x, c.y, c.w, "Agents run on OpenClaw. Each one works in a closed room: it cannot see your screen, passwords, hidden settings or other agents. Installing software always needs your permission. You can change the first three for a single task when you start it.") + 20.0;
        c.head(ui, "Limits for one task"); c.card(ui, 2 + (kind == "claude") as usize); c.slide(ui, "Steps before it checks in with you", "agent.steps", 10.0, 200.0, 10.0); if kind == "claude" { c.slide(ui, "Spending, in dollars", "agent.budget", 1.0, 50.0, 1.0); } c.slide(ui, "Agents on a team at the same time", "agent.team", 1.0, 6.0, 1.0); c.y += 22.0;
        c.head(ui, "More tools"); let tools = crate::agent::mcp::configured(&ui.cfg); c.card(ui, tools.len() + 1);
        for (n, v) in &tools {
            let r = c.line(ui, n); let web = v.starts_with("http"); let kn = bound(&format!("tool.{n}"), v); let has = self.sh.lock().unwrap().keys.contains(&kn); let warn = bad.iter().any(|b| b.contains(&format!("\"{n}\""))); ui.cv.text_in(rect(r.x + 110.0, r.y, r.w - 110.0 - if web { 180.0 } else { 100.0 }, r.h), Align::Left, 12.5, Weight::Mono, if warn { t.danger } else { t.dim }, v);
            if ui.btn(rect(r.right() - 84.0, r.y + 10.0, 84.0, 30.0), &format!("Remove{}", "\u{200b}".repeat(n.len())), Kind::Plain) { ui.cfg.map.remove(&format!("agent.tool.{n}")); ui.command(&format!("unset agent.tool.{n}")); if has { self.keep(&kn, ""); } }
            if web && ui.btn(rect(r.right() - 160.0, r.y + 10.0, 68.0, 30.0), &format!("{}{}", if has { "No Key" } else { "Key…" }, "\u{200b}".repeat(n.len())), Kind::Plain) { if has { self.keep(&kn, ""); } else { self.name = if self.name == *n { String::new() } else { n.clone() }; self.key.clear(); } }
        }
        let r = c.line(ui, ""); let mut v = std::mem::take(&mut self.tool); ui.field(rect(r.x, r.y + 9.0, 110.0, 32.0), "toolname", &mut v[0], "Name", false); let (_, sub) = ui.field(rect(r.x + 120.0, r.y + 9.0, r.w - 200.0, 32.0), "toolcmd", &mut v[1], "Command, or https:// address", false); v[0].retain(|c| c.is_ascii_alphanumeric() || c == '-'); v[0].truncate(24);
        if (ui.btn(rect(r.right() - 70.0, r.y + 9.0, 70.0, 32.0), "Add", if v[0].is_empty() || v[1].trim().is_empty() { Kind::Plain } else { Kind::Primary }) || sub) && !v[0].is_empty() && !v[1].trim().is_empty() { set(ui, &format!("agent.tool.{}", v[0].to_lowercase()), v[1].trim()); v = Default::default(); ui.focus = None; } self.tool = v;
        if let Some((_, u)) = tools.iter().find(|x| x.0 == self.name && !self.name.is_empty()) { let kn = bound(&format!("tool.{}", self.name), u); c.y += 8.0; c.card(ui, 1); let n = self.name.clone(); self.key_row(ui, c, &format!("Key for {n}"), &kn); if self.sh.lock().unwrap().keys.contains(&kn) { self.name.clear(); } }
        for b in &bad { c.y += 6.0; for l in font::wrap(b, 12.5, Weight::Regular, c.w) { ui.text(c.x, c.y, 12.5, Weight::Regular, t.danger, &l); c.y += 17.0; } }
        c.y += 10.0; c.y += ui.para(c.x, c.y, c.w, "Add MCP servers here, and new tasks can use their tools. A command runs in a closed room of its own, without your files. Put “net” in front of it if it needs the internet, as in “net python3 server.py”. Agents ask before they use added tools. For everything else OpenClaw can do, such as schedules, skills and chat apps, type “openclaw” in Terminal.") + 20.0; self.h = c.y - y0 + 24.0;
    }
}
