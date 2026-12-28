//! `agent` on the command line: give an agent a task from a terminal, follow it, and answer its questions.
use super::{ask, Link};
use crate::json::J;
use crate::jo;
use std::io::{IsTerminal, Write};

const HELP: &str = "agent TASK            give an agent a task and follow it (try: agent \"tidy up my Downloads folder\")
  --folder PATH       let it see only this folder
  --no-files          let it see none of your files
  --net               let its commands use the internet
agent list            show tasks
agent say ID TEXT     continue a task
agent changes ID      list the file changes waiting for you
agent keep ID         keep them        agent discard ID   drop them
agent stop [ID]       stop one task, or all of them";
fn fail(e: String) -> ! { eprintln!("{e}"); std::process::exit(1) }
pub fn main(a: &[String]) -> ! {
    let w: Vec<&str> = a.iter().map(|s| s.as_str()).collect(); let one = |q: J| match ask(q) { Ok(j) => j, Err(e) => fail(e) };
    let id = |p: &str| -> String { let l = one(jo! {"op": "list"}); let v: Vec<&J> = l["tasks"].arr().iter().filter(|t| t["id"].str().ends_with(p)).collect(); if v.len() == 1 { v[0]["id"].str().into() } else { fail(format!("There is no task {p}. See: agent list")) } }; let short = |i: &str| i[i.len().saturating_sub(4)..].to_string();
    match w[..] {
        [] | ["help" | "--help" | "-h"] => println!("{HELP}"),
        ["list"] => for t in one(jo! {"op": "list"})["tasks"].arr() { println!("{}  {:8} {}{}", short(t["id"].str()), t["status"].str(), t["title"].str(), match t["changes"].int() { 0 => String::new(), n => format!("  [{n} changes to review]") }) },
        ["stop" | "stop-all"] => println!("Stopped {}.", one(jo! {"op": "stop_all"})["stopped"].int()), ["stop", i] => { one(jo! {"op": "stop", "id": id(i)}); println!("Stopped."); }
        ["changes", i] => for c in one(jo! {"op": "changes", "id": id(i)})["changes"].arr() { println!("{:8} {}{}", c["kind"].str(), c["path"].str(), if c["warn"].str().is_empty() { String::new() } else { format!("  ({})", c["warn"].str()) }) },
        ["keep", i] => println!("Kept {} changes.", one(jo! {"op": "keep", "id": id(i)})["done"].int()), ["discard", i] => println!("Dropped {} changes.", one(jo! {"op": "discard", "id": id(i)})["done"].int()),
        ["say", i, ref t @ ..] if !t.is_empty() => { let i = id(i); let n = one(jo! {"op": "list"})["tasks"].arr().iter().find(|t| t["id"].str() == i).map_or(0, |_| 0); one(jo! {"op": "say", "id": &i, "text": t.join(" ")}); follow(&i, n, true) }
        _ => {
            let mut q = jo! {"op": "new"}; let mut t: Vec<&str> = vec![]; let mut i = 0; while i < w.len() { match w[i] { "--net" => q.set("net", true), "--no-files" => q.set("files", "none"), "--folder" if i + 1 < w.len() => { i += 1; q.set("files", std::fs::canonicalize(w[i]).map_or(w[i].to_string(), |p| p.to_string_lossy().into_owned())); } s if s.starts_with("--") => fail(format!("Unknown option {s}\n\n{HELP}")), s => t.push(s) } i += 1; }
            q.set("text", t.join(" ")); let r = one(q); follow(r["id"].str(), 0, false)
        }
    }
    std::process::exit(0)
}
/// Print what happens until the agent finishes.
fn follow(id: &str, _from: usize, again: bool) -> ! {
    let mut l = Link::open().unwrap_or_else(|e| fail(e)); if let Err(e) = l.send(&jo! {"op": "watch", "id": id}) { fail(e); } let tty = std::io::stdout().is_terminal(); let dim = |s: &str| if tty { format!("\x1b[2m{s}\x1b[0m") } else { s.to_string() };
    let mut seen: std::collections::HashMap<usize, (usize, String)> = Default::default(); let mut first = again; let mut last = usize::MAX; let mut told = String::new();
    loop {
        let j = l.next().unwrap_or_else(|e| fail(e)); if j["gone"].on() { fail("The task was deleted.".into()); } let cut = if first { first = false; let mut n = 0; for i in j["items"].arr() { if i["k"].str() == "user" { n = i["i"].int(); } } n } else { -1 };
        for i in j["items"].arr() {
            let n = i["i"].int() as usize; if (n as i64) <= cut { seen.insert(n, (usize::MAX, "x".into())); continue; } let e = seen.entry(n).or_default(); if e.0 == usize::MAX { continue; } let mut part = |t: &str| { if last != n && last != usize::MAX { println!(); } last = n; print!("{t}"); let _ = std::io::stdout().flush(); };
            match i["k"].str() {
                "say" => { let t = i["text"].str(); if t.len() > e.0 { part(&t[e.0..]); e.0 = t.len(); } } "note" => { let t = i["text"].str(); if t.len() > e.0 { part(&dim(&t[e.0..])); e.0 = t.len(); } }
                "act" => { let s = i["state"].str().to_string(); if e.1.is_empty() { part(&dim(&format!("> {}", i["title"].str()))); } if s != e.1 && ["failed", "denied"].contains(&s.as_str()) { part(&dim(&format!("  [{s}]"))); } e.1 = s; if !i["ask"].is_null() && e.0 != i["ask"]["id"].int() as usize { e.0 = i["ask"]["id"].int() as usize; println!(); question(id, &i["ask"]); } }
                "error" | "info" if e.0 == 0 => { e.0 = 1; told = i["text"].str().into(); part(&told); } _ => {}
            }
        }
        let t = &j["task"]; if ["done", "paused"].contains(&t["status"].str()) { println!(); if t["status"].str() == "paused" && t["note"].str() != told { println!("{}", dim(t["note"].str())); } let c = t["changes"].int(); let s = &id[id.len().saturating_sub(4)..]; if c > 0 { println!("{}", dim(&format!("\n{c} file change{} waiting: agent changes {s}, then agent keep {s} or agent discard {s}", if c == 1 { "" } else { "s" }))); } std::process::exit((t["status"].str() == "paused") as i32) }
    }
}
fn question(id: &str, a: &J) {
    if !std::io::stdin().is_terminal() { println!("{}\n(Answer in the Agents app.)", a["what"].str()); return; } let q = a["question"].on(); println!("\n{}", a["what"].str()); if !a["detail"].str().is_empty() { println!("  {}", a["detail"].str().replace('\n', "\n  ")); } for (n, o) in a["options"].arr().iter().enumerate() { println!("  {}. {}", n + 1, o.str()); }
    let cover = a["covers"].str(); print!("{}", if q { "> ".to_string() } else if cover.is_empty() { "Allow? [y/N] ".into() } else { format!("Allow? [y = yes, a = yes and allow {cover} for this task, N = no] ") }); let _ = std::io::stdout().flush(); let mut l = String::new(); let _ = std::io::stdin().read_line(&mut l); let l = l.trim();
    let j = if q { let t = l.parse::<usize>().ok().and_then(|n| a["options"].arr().get(n.wrapping_sub(1))).map_or(l, |o| o.str()); jo! {"op": "answer", "id": id, "ask": &a["id"], "answer": "text", "text": t} } else { jo! {"op": "answer", "id": id, "ask": &a["id"], "answer": match l { "y" | "yes" => "once", "a" => "always", _ => "no" }} }; if let Err(e) = ask(j) { println!("{e}"); }
}
