//! Agents: AI models that can use this computer. OpenClaw does the thinking (`claw`). Everything an agent does to the
//! computer goes through `tools`, runs inside a `room`, is checked and logged by `service`, and can be followed and
//! stopped from the Agents app.
pub mod claw;
pub mod http;
pub mod login;
pub mod model;
pub mod review;
pub mod routine;
pub mod room;
pub mod tools;
pub mod work;
pub mod service;
pub mod web;
pub mod remote;
pub mod mcp;
pub mod cli;

/// Where the service listens. Only the desktop user can reach this folder, and agents' rooms do not contain it.
pub fn socket() -> String { std::env::var("MERIDIAN_AGENTS_SOCKET").unwrap_or_else(|_| format!("{}/agents.sock", crate::wire::runtime_dir())) }
/// The name a key is saved under. It includes the address, so a key is never sent anywhere but where it was entered for,
/// even if a program changes the address in the settings file.
pub fn bound(name: &str, url: &str) -> String { http::Url::parse(url).map_or(name.to_string(), |u| format!("{name}@{}", u.origin())) }
/// A connection to the agent service, for the Agents app, the desktop shell and the command line.
pub struct Link { s: std::os::unix::net::UnixStream, r: std::io::BufReader<std::os::unix::net::UnixStream> }
impl Link {
    pub fn open() -> Result<Link, String> { let s = std::os::unix::net::UnixStream::connect(socket()).map_err(|_| "The agent service is not running.".to_string())?; Ok(Link { r: std::io::BufReader::new(s.try_clone().map_err(|e| e.to_string())?), s }) }
    pub fn send(&mut self, q: &crate::json::J) -> Result<(), String> { std::io::Write::write_all(&mut self.s, format!("{q}\n").as_bytes()).map_err(|_| "The agent service stopped.".into()) }
    pub fn next(&mut self) -> Result<crate::json::J, String> { let mut l = String::new(); match std::io::BufRead::read_line(&mut self.r, &mut l) { Ok(n) if n > 0 => crate::json::J::parse(&l), _ => Err("The agent service stopped.".into()) } }
    pub fn ask(&mut self, q: &crate::json::J) -> Result<crate::json::J, String> { self.send(q)?; let j = self.next()?; if j["error"].is_null() { Ok(j) } else { Err(j["error"].str().into()) } }
    pub fn closer(&self) -> Option<std::os::unix::net::UnixStream> { self.s.try_clone().ok() }
}
/// Whether news about this task is not worth a notice: a member of a team has finished its card, or the team waits for one
/// that has told the user about itself already.
pub fn quiet(t: &crate::json::J) -> bool { let st = t["status"].str(); (st == "done" && !t["lead"].str().is_empty()) || (st == "paused" && t["team"].on() && t["note"].str().starts_with('“')) || (st == "paused" && t["note"].str() == "Stopped.") }
pub fn ask(q: crate::json::J) -> Result<crate::json::J, String> { Link::open()?.ask(&q) }
