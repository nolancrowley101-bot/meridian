//! Which AI model the agents use: Claude, another service, or one running on your own computer. OpenClaw talks to it;
//! this file knows the choices, checks an address and key, and explains what is wrong with them.
use super::http::{request, Opts, Reply, Url};
use crate::json::J;
use crate::jo;
use std::time::Duration;

pub const CLAUDE_URL: &str = "https://api.anthropic.com";
/// The models to choose from in Settings.
pub struct Known { pub id: &'static str, pub name: &'static str }
pub const KNOWN: [Known; 4] = [
    Known { id: "claude-opus-5-6", name: "Claude Opus 5.6" },
    Known { id: "claude-sonnet-5-6", name: "Claude Sonnet 5.6" },
    Known { id: "claude-haiku-5-5", name: "Claude Haiku 5.5" },
    Known { id: "claude-fable-5-2", name: "Claude Fable 5.2" },
];
/// The models Codex offers. Which of them a plan includes is up to OpenAI.
pub const CODEX: [Known; 6] = [
    Known { id: "gpt-6-astra", name: "GPT-6 Astra" }, Known { id: "gpt-6.2-astra", name: "GPT-6.2 Astra" }, Known { id: "gpt-6.2-sol", name: "GPT-6.2 Sol" },
    Known { id: "gpt-6-sol", name: "GPT-6 Sol" }, Known { id: "gpt-6-luna", name: "GPT-6 Luna" }, Known { id: "gpt-5.5", name: "GPT-5.5" },
];

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Provider { pub kind: String, pub url: String, pub model: String, pub effort: String, pub vision: bool, pub context: usize }
impl Provider {
    pub fn load(c: &crate::config::Config) -> Provider {
        let kind = c.get("agent.provider").to_string(); let url = c.get(&format!("agent.{kind}.url")).trim_end_matches('/').to_string(); let claude = kind == "claude";
        let model = c.get(&format!("agent.{kind}.model")).to_string();
        Provider { vision: claude || super::login::of(&kind).is_some() || c.on(&format!("agent.{kind}.vision")), context: c.num(&format!("agent.{kind}.context")) as usize, effort: c.get("agent.effort").into(), url: if claude { CLAUDE_URL.into() } else { url }, model, kind }
    }
    pub fn json(&self) -> J { jo! {"kind": &self.kind, "url": &self.url, "model": &self.model, "effort": &self.effort, "vision": self.vision, "context": self.context} }
    pub fn from(j: &J) -> Provider { let s = |k: &str| j[k].str().to_string(); Provider { url: if s("kind") == "claude" { CLAUDE_URL.into() } else { s("url") }, kind: s("kind"), model: s("model"), effort: s("effort"), vision: j["vision"].on(), context: j["context"].int() as usize } }
    /// The Claude key only ever goes to Anthropic; others belong to the address they were entered for.
    pub fn key(&self) -> String { if self.claude() { "claude".into() } else { super::bound(&self.kind, &self.url) } }
    /// Claude with an API key, which is paid by use.
    pub fn claude(&self) -> bool { self.kind == "claude" }
    /// A subscription, used through the program that belongs to it.
    pub fn login(&self) -> Option<&'static super::login::Login> { super::login::of(&self.kind) }
    pub fn known(&self) -> Option<&'static Known> { match self.kind.as_str() { "claude" | "claude-code" => &KNOWN[..], "codex" => &CODEX[..], _ => &[] }.iter().find(|k| k.id == self.model) }
    pub fn name(&self) -> String { self.known().map_or(self.model.clone(), |k| k.name.into()) }
    pub fn at(&self, path: &str) -> Result<Url, String> {
        let u = Url::parse(&format!("{}{path}", self.url)).map_err(|_| "Set the address of the AI service in Settings, under Agents.".to_string())?;
        // a key or a private conversation must not cross the internet unprotected
        if !u.tls && u.host != "localhost" && !std::net::ToSocketAddrs::to_socket_addrs(&(u.host.as_str(), u.port)).map_err(|_| format!("{} was not found.", u.host))?.all(|a| super::http::private(a.ip())) { return Err("Use an https:// address. Without it, anyone on the way could read your conversations and key.".into()); }
        Ok(u)
    }
    fn auth(&self, key: &str) -> Vec<(&'static str, String)> {
        if self.claude() { vec![("x-api-key", key.into()), ("anthropic-version", "2026-10-21".into())] } else if key.is_empty() { vec![] } else { vec![("Authorization", format!("Bearer {key}"))] }
    }
}

/// Explain an error reply in plain words.
fn refused(r: Reply, p: &Provider) -> String {
    let st = r.status; let t = r.text(65536); let j = J::parse(&t).unwrap_or_default();
    let m = [&j["error"]["message"], &j["error"], &j["message"]].iter().map(|m| m.str()).find(|m| !m.is_empty()).unwrap_or("").chars().take(400).collect::<String>();
    let m = if m.is_empty() { String::new() } else { format!(" The service said: {m}") };
    match st {
        401 => "The AI service did not accept the key. Check it in Settings, under Agents.".into(), 402 => format!("The AI service reports a billing problem.{m}"), 403 => format!("This key is not allowed to do that.{m}"),
        404 => format!("The model \"{}\" was not found at {}.{m}", p.model, p.url), 413 => "The conversation is too large for the AI service. Start a new one.".into(), 429 => format!("The AI service's limit was reached.{m}"), 500.. => format!("The AI service is having trouble (error {st}).{m}"), _ => format!("The AI service refused the request (error {st}).{m}"),
    }
}
/// Models the service offers. Also the way to check that an address and key work, since it costs nothing.
pub fn list(p: &Provider, key: &str) -> Result<Vec<String>, String> {
    let u = p.at(if p.claude() { "/v1/models?limit=100" } else { "/models" })?;
    let r = request("GET", &u, &p.auth(key), None, Opts { idle: Duration::from_secs(20), total: Duration::from_secs(30), ..Default::default() })?;
    if r.status != 200 { return Err(refused(r, p)); }
    let j = J::parse(&r.text(8 << 20)).map_err(|_| format!("{} answered, but not like an AI service.", p.url))?; Ok(j["data"].arr().iter().map(|m| m["id"].str().to_string()).filter(|s| !s.is_empty()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn p(kind: &str) -> Provider { Provider { kind: kind.into(), url: CLAUDE_URL.into(), model: "claude-opus-5-6".into(), effort: "medium".into(), vision: true, context: 1000 } }
    #[test]
    fn keys_never_travel_unprotected() {
        let mut q = p("openai"); q.url = "http://8.8.8.8/v1".into(); assert!(q.at("/models").unwrap_err().contains("https://")); q.url = "http://192.168.1.5:11434/v1".into(); assert!(q.at("/models").is_ok()); q.url = "http://localhost:11434/v1".into(); assert!(q.at("/models").is_ok());
    }
}
