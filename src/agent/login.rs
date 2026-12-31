//! Agents that run on a subscription: Claude through Claude Code, ChatGPT through Codex. Both programs sign in by
//! themselves, in their own window. Meridian starts them, asks them who is signed in, and hands OpenClaw the folder the
//! login is kept in, so that it can start the same programs. It never opens the login.
use crate::json::J;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub struct Login { pub kind: &'static str, tool: &'static str, pub name: &'static str, pub program: &'static str, folder: &'static str, pub file: &'static str }
pub const LOGINS: [Login; 2] = [
    Login { kind: "claude-code", tool: "claude", name: "Claude", program: "Claude Code", folder: ".claude", file: ".credentials.json" },
    Login { kind: "codex", tool: "codex", name: "ChatGPT", program: "Codex", folder: ".codex", file: "auth.json" },
];
pub fn of(kind: &str) -> Option<&'static Login> { LOGINS.iter().find(|l| l.kind == kind) }
/// Where Claude Code and Codex are, as they came with Meridian. Agents use these copies, not ones the user installed.
pub fn programs() -> String { format!("{}/opt/ai", std::env::var("MERIDIAN_DEVTOOLS").unwrap_or("/usr/lib/devtools".into())) }
impl Login {
    pub fn folder(&self) -> String { format!("{}/{}", crate::config::home(), self.folder) }
    /// Whether there is a login at all. Whether it still works only shows when it is used.
    pub fn there(&self) -> bool { std::path::Path::new(&self.folder()).join(self.file).exists() }
    pub fn bundled(&self) -> bool { std::path::Path::new(&format!("{}/bin/{}", programs(), self.tool)).exists() }
    /// Why it cannot be used yet, if it is not here. Claude Code is fetched from its maker after the first start.
    pub fn missing(&self) -> Option<String> {
        if self.bundled() { return None; } let s = if self.tool == "claude" { crate::wire::init_call("update claude").unwrap_or_default() } else { String::new() };
        Some(match s.split_once(' ') { _ if s == "there" => return None, Some(("wait", p)) => format!("Claude Code is being fetched from Anthropic ({p}%). Try again in a moment."), Some(("fail", e)) => format!("Claude Code could not be fetched from Anthropic yet: {e} Meridian keeps trying."), _ => format!("{} is not on this system. Start Meridian from its disc or USB stick, or install it from there again.", self.program) })
    }
    /// The command to sign in with, for Terminal. With `code`, a code is typed in on another device instead.
    pub fn begin(&self, code: bool) -> String { match (self.kind, code) { ("codex", true) => "linux-run codex login --device-auth", ("codex", _) => "linux-run codex login", _ => "linux-run claude auth login" }.into() }
    fn run(&self, a: &[&str]) -> Result<(bool, String), String> {
        let mut c = Command::new(std::env::current_exe().unwrap_or("/usr/bin/meridian".into())).arg0("linux-run").arg(self.tool).args(a).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).process_group(0).spawn().map_err(|e| e.to_string())?; let t = Instant::now();
        loop { match c.try_wait() { Ok(None) if t.elapsed() < Duration::from_secs(40) => std::thread::sleep(Duration::from_millis(50)), Ok(None) => { unsafe { libc::kill(-(c.id() as i32), libc::SIGKILL); } let _ = c.wait(); return Err(format!("{} does not answer.", self.program)); } _ => break } }
        let o = c.wait_with_output().map_err(|e| e.to_string())?; Ok((o.status.success(), format!("{}\n{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))))
    }
    /// Who is signed in, in the program's own words, or why it cannot be used.
    pub fn who(&self) -> Result<String, String> { if !self.there() { return Err(String::new()); } if let Some(e) = self.missing() { return Err(e); } let (ok, t) = self.run(if self.kind == "codex" { &["login", "status"] } else { &["auth", "status"] })?; self.read(ok, &t) }
    fn read(&self, ok: bool, t: &str) -> Result<String, String> {
        if self.kind == "codex" { let l = t.lines().map(str::trim).find(|l| l.starts_with("Logged in")).unwrap_or(""); return if l.contains("API key") { Err("Codex is signed in with an API key. Sign out, then sign in with ChatGPT.".into()) } else if ok && !l.is_empty() { Ok("Signed in".into()) } else { Err(String::new()) }; }
        let j = t.find('{').and_then(|a| Some(&t[a..=t.rfind('}')?])).and_then(|t| J::parse(t).ok()).unwrap_or_default(); if !j["loggedIn"].on() { return Err(String::new()); }
        if j["authMethod"].str() != "claude.ai" { return Err("Claude Code is not signed in with a subscription. Sign out, then sign in again.".into()); }
        let plan = j["subscriptionType"].str(); let mut c = plan.chars(); let plan = c.next().map(|a| a.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default(); let who = j["email"].str(); Ok(match (who.is_empty(), plan.is_empty()) { (false, false) => format!("{who} ({plan})"), (false, _) => who.into(), (_, false) => format!("Signed in ({plan})"), _ => "Signed in".into() })
    }
    pub fn out(&self) -> Result<(), String> { let (ok, t) = self.run(if self.kind == "codex" { &["logout"] } else { &["auth", "logout"] })?; if ok && !self.there() { Ok(()) } else { Err(t.trim().lines().last().unwrap_or("Signing out did not work.").chars().take(200).collect()) } }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_who_is_signed_in() {
        let c = of("claude-code").unwrap(); assert_eq!(c.read(true, "{\n \"loggedIn\": true, \"authMethod\": \"claude.ai\", \"email\": \"a@example.com\", \"subscriptionType\": \"max\"\n}\n").unwrap(), "a@example.com (Max)");
        assert_eq!(c.read(false, "{\"loggedIn\": false, \"authMethod\": \"none\"}").unwrap_err(), ""); assert!(c.read(true, "{\"loggedIn\": true, \"authMethod\": \"api_key\"}").unwrap_err().contains("subscription")); assert!(c.read(true, "nonsense").is_err());
        let c = of("codex").unwrap(); assert_eq!(c.read(true, "\nLogged in using ChatGPT\n").unwrap(), "Signed in"); assert!(c.read(true, "\nLogged in using an API key - sk-1***\n").unwrap_err().contains("API key")); assert_eq!(c.read(false, "\nNot logged in\n").unwrap_err(), ""); assert!(of("claude").is_none());
    }
}
