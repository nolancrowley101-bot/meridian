//! Teams: one agent splits a job into cards, and a few others work on them at the same time. All of them share one room
//! and one set of file changes, so there is one thing to review in the end; each has a card, a conversation and a desktop
//! of its own. The cards live in the task of the agent that leads. The user can watch the board, and move, add, change
//! and remove cards while the team works.
use super::*;

const MOST: usize = 24;
pub const PLAN: &str = "The user wants a team of agents on this, and you lead it. Look at what is there first, as far as a good plan needs it. Then split the job with plan_team into cards that can be done side by side, and end your turn with one sentence about the plan. The others do the work; you are told when all cards are finished.";

fn st(c: &J) -> &str { c["status"].str() }
fn live(c: &J) -> bool { ["doing", "asking"].contains(&st(c)) }
fn total(s: &State) -> (f64, u64) { s.cards.iter().fold((s.cost + s.spare.0, s.tokens + s.spare.1), |a, c| (a.0 + c["cost"].num().unwrap_or(0.0), a.1 + c["tokens"].int().max(0) as u64)) }
/// Whether anybody works on the board, or will without the user having to do anything.
pub(super) fn active(s: &State) -> bool { !s.halt && s.hold.is_empty() && (s.cards.iter().any(live) || ready(s).is_some() || (!s.told && !s.cards.is_empty() && s.cards.iter().all(|c| st(c) == "done"))) }
/// The next card that nobody has to wait for.
fn ready(s: &State) -> Option<&J> { s.cards.iter().find(|c| st(c) == "todo" && c["after"].arr().iter().all(|a| s.cards.iter().find(|x| x["id"].str() == a.str()).is_none_or(|x| st(x) == "done"))) }
/// How the lead's task looks from outside: it goes on for as long as its team does.
pub(super) fn shown(s: &State) -> (String, String) {
    let own = (s.status.clone(), s.note.clone()); if s.cards.is_empty() || ["working", "asking"].contains(&s.status.as_str()) { return own; } if !s.hold.is_empty() { return ("paused".into(), s.hold.clone()); }
    let n = s.cards.iter().filter(|c| st(c) == "done").count(); let one = |k: &str| s.cards.iter().find(|c| st(c) == k); if let Some(c) = one("asking") { return ("working".into(), format!("“{}” is waiting for your answer", c["title"].str())); }
    if active(s) { return ("working".into(), format!("{n} of {} cards done", s.cards.len())); } if let Some(c) = one("stuck") { return ("paused".into(), format!("“{}” needs you: {}", c["title"].str(), c["note"].str())); } own
}
pub(super) fn money(s: &State) -> (f64, u64) { total(s) }

impl Task {
    /// The task that leads the team this one is part of.
    pub fn lead(&self) -> Option<Arc<Task>> { let l = lock(&self.st).lead.clone(); if l.is_empty() { None } else { lock(&ALL).get(&l).cloned() } }
}
fn member(id: &str) -> Option<Arc<Task>> { if id.is_empty() { None } else { lock(&ALL).get(id).cloned() } }
/// Change the card that this member works on, if it still does.
fn card(l: &Task, t: &str, f: impl FnOnce(&mut State, usize)) -> bool { l.with(|s| match s.cards.iter().position(|c| !t.is_empty() && c["task"].str() == t) { Some(i) => { f(s, i); true } None => false }) }

/// A member goes on with something, or has a question.
pub fn moved(t: &Task, status: &str, note: &str) {
    let Some(l) = t.lead() else { return }; let k = match status { "asking" => "asking", "working" => "doing", _ => return };
    card(&l, &t.id, |s, i| { if st(&s.cards[i]) == "done" { s.told = false; } s.cards[i].set("status", k); s.cards[i].set("now", note); });
}
pub fn spent(t: &Task) { let Some(l) = t.lead() else { return }; let (a, b) = { let s = lock(&t.st); (s.cost, s.tokens) }; card(&l, &t.id, |s, i| { s.cards[i].set("cost", a); s.cards[i].set("tokens", b as i64); }); }
/// A member's turn is over. What it said last is the result of its card.
pub fn ended(t: &Task) {
    let Some(l) = t.lead() else { return }; let (status, note, said) = { let s = lock(&t.st); (s.status.clone(), s.note.clone(), s.log.iter().rev().take_while(|i| i.j["k"].str() != "user").find(|i| i.j["k"].str() == "say").map(|i| i.j["text"].str().trim().to_string()).unwrap_or_default()) }; spent(t);
    let mine = card(&l, &t.id, |s, i| { let c = &mut s.cards[i]; c.set("now", ""); if status == "done" { c.set("status", "done"); c.set("note", ""); c.set("result", super::super::work::trim(&said, 6000)); } else { c.set("status", "stuck"); c.set("note", &note); } });
    if mine { settle(&l, false); l.save(); tick(&l); }
}

/// Held while cards are handed out, so that no card goes to two members.
static ONE: Mutex<()> = Mutex::new(());
/// Hand out cards for as long as there are free hands, and tell the lead when everything is done.
pub fn tick(l: &Arc<Task>) {
    let _g = lock(&ONE); let c = Config::load(); let (hands, budget, limit) = (c.num("agent.team").clamp(1.0, 6.0) as usize, c.num("agent.budget") as f64, c.num("agent.tokens") as u64);
    loop {
        let next = {
            let mut s = lock(&l.st); if s.cards.is_empty() || !active(&s) { return; }
            if let Some(c) = ready(&s).cloned() {
                if s.cards.iter().filter(|c| live(c)).count() >= hands { return; }
                // the limits that hold for one task hold for the team as a whole
                let (cost, used) = total(&s); let why = if s.p.claude() && budget > 0.0 && cost - s.paid.0 >= budget { format!("The team has used ${:.2}.", cost - s.paid.0) } else if limit > 0 && used.saturating_sub(s.paid.1) >= limit { format!("The team has used {} million tokens.", (used - s.paid.1) / 1_000_000) } else { String::new() };
                if !why.is_empty() { s.hold = why; None } else { Some(c) }
            } else if s.cards.iter().all(|c| st(c) == "done") && !s.told { s.told = true; None } else { return }
        };
        match next { Some(c) => if !start(l, &c) { return; }, None => { if lock(&l.st).hold.is_empty() { report(l); } else { l.save(); news(); } return; } }
    }
}
pub fn tick_all() { let v: Vec<Arc<Task>> = lock(&ALL).values().cloned().collect(); for t in v { let on = { let s = lock(&t.st); !s.cards.is_empty() && active(&s) }; if on { tick(&t); } } }
/// Give a card to a new member. False if that is not possible right now.
fn start(l: &Arc<Task>, c: &J) -> bool {
    let id = c["id"].str(); let (q, allow, about) = { let s = lock(&l.st);
        let mut a = format!("This is card {id} of a job that a team works on. The whole job, as the user gave it:\n{}\n\nThe other cards:\n", super::super::work::trim(&said(&s), 6000)); for x in s.cards.iter().filter(|x| x["id"].str() != id) { a += &format!("- {} ({}): {}\n", x["id"].str(), match st(x) { "done" => "done", "todo" => "not begun", _ => "somebody is on it now" }, x["title"].str()); }
        for x in s.cards.iter().filter(|x| st(x) == "done" && c["after"].arr().iter().any(|a| a.str() == x["id"].str())) { a += &format!("\nWhat card {} ({}) led to:\n{}\n", x["id"].str(), x["title"].str(), super::super::work::trim(x["result"].str(), 3000)); }
        if !c["again"].is_null() { a += &format!("\nThis card was done before, with this result:\n{}\nThe user wants it done again{}\n", super::super::work::trim(c["result"].str(), 3000), if c["again"].str().is_empty() { "; look at what is there and make it better.".into() } else { format!(": {}", c["again"].str()) }); }
        (jo! {"text": c["title"].str(), "files": &s.files, "mode": &s.mode, "net": s.net}, s.allow.clone(), a) };
    let t = match create(&q, "") { Ok(t) => t, Err(e) => { l.with(|s| s.hold = e); return false; } };
    t.with(|s| { s.title = c["title"].str().into(); s.lead = l.id.clone(); s.card = id.into(); s.allow = allow; s.log.push(Item { v: u64::MAX, j: jo! {"k": "user", "card": true, "text": format!("{}\n\n{}", c["title"].str(), c["text"].str()).trim(), "at": now()} }); s.queue.push(Msg { text: format!("{}\n\n{}", c["title"].str(), c["text"].str()), about, pics: vec![] }); });
    l.with(|s| if let Some(x) = s.cards.iter_mut().find(|x| x["id"].str() == id) { x.set("task", &t.id); x.set("status", "doing"); x.set("now", "Starting"); x.set("note", ""); x.set("again", J::Null); });
    if go(&t, false).is_err() { l.with(|s| if let Some(x) = s.cards.iter_mut().find(|x| x["id"].str() == id) { x.set("task", ""); x.set("status", "todo"); x.set("again", &c["again"]); }); lock(&ALL).remove(&t.id); let _ = std::fs::remove_dir_all(t.dir()); news(); return false; } t.save(); l.save(); true
}
/// The words the user wrote in this task, and only those.
pub(super) fn said(s: &State) -> String { s.log.iter().filter(|i| i.j["k"].str() == "user" && !i.j["card"].on()).map(|i| i.j["text"].str()).collect::<Vec<_>>().join("\n") }
fn board(s: &State, most: usize) -> String {
    s.cards.iter().map(|c| { let a: Vec<&str> = c["after"].arr().iter().map(|a| a.str()).collect(); format!("Card {}, {}{}: {}\n{}", c["id"].str(), match st(c) { "todo" => "to do", "done" => "done", "stuck" => "stopped", "asking" => "waiting for the user", _ => "in progress" }, if a.is_empty() { String::new() } else { format!(", after {}", a.join(" and ")) }, c["title"].str(), if c["result"].str().is_empty() { String::new() } else { format!("Result: {}\n", super::super::work::trim(c["result"].str(), most)) }) }).collect::<Vec<_>>().join("\n")
}
fn report(l: &Arc<Task>) {
    let (n, b) = { let s = lock(&l.st); (s.cards.len(), board(&s, 3000)) }; l.add(jo! {"k": "info", "text": format!("The team has finished {}.", if n == 1 { "its card".into() } else { format!("all {n} cards") })});
    l.with(|s| s.queue.push(Msg::of(&format!("All cards are finished.\n\n{b}\nNow look at the work as a whole: open or run it, fix what does not fit together, and tell the user the result in a few sentences. If something larger is missing, add cards with plan_team and end your turn again.")))); if go(l, false).is_err() { l.with(|s| { s.queue.pop(); s.log.pop(); s.told = false; }); } l.save();
}

/// Whether this agent can lead a team at all. Known before the user is asked.
pub fn may(t: &Task) -> Result<(), String> { let s = lock(&t.st); if !s.lead.is_empty() { Err("You are on a team yourself. Do your own card, and say in your result what else has to be done.".into()) } else if !s.by.is_empty() { Err("Only Meridian's own agents can lead a team.".into()) } else { Ok(()) } }
/// The lead's plan, or more cards for it. Cards have numbers, and `after` can only name lower ones, so nothing waits in a circle.
pub fn plan(t: &Task, q: &J) -> Result<String, String> {
    may(t)?; let l = member(&t.id).ok_or("This task is gone.")?;
    let (a, b) = l.with(|s| {
        let first = next_id(s); let mut v = vec![]; if q["cards"].arr().is_empty() { return Err("Give at least one card.".to_string()); } if s.cards.len() + q["cards"].arr().len() > MOST { return Err(format!("A board has room for {MOST} cards. Make fewer and larger ones.")); }
        for (i, c) in q["cards"].arr().iter().enumerate() {
            let id = first + i as i64; let title = tools::plain(c["title"].str().trim(), 80).replace('\n', " "); if title.is_empty() || c["task"].str().trim().is_empty() { return Err(format!("Card {id} needs a title and a task.")); }
            let mut after = vec![]; for a in c["after"].arr() { let n = a.int(); if n < 1 || n >= id || (n < first && !s.cards.iter().any(|x| x["id"].str() == n.to_string())) { return Err(format!("Card {id} cannot come after card {n}. Cards are numbered from {first} here, and may only wait for ones with a lower number.")); } after.push(J::from(n.to_string())); }
            v.push(jo! {"id": id.to_string(), "title": title, "text": tools::plain(c["task"].str().trim(), 8000), "status": "todo", "after": after});
        }
        if s.cards.is_empty() { s.paid = (s.cost, s.tokens); } s.cards.extend(v); s.team = true; s.told = false; s.hold.clear(); Ok((first, s.cards.len()))
    })?;
    l.save(); tick(&l); Ok(format!("The board has {b} card{}; the new ones begin with number {a}. Others are starting on them now. End your turn with one sentence for the user. You are told when all cards are finished.", if b == 1 { "" } else { "s" }))
}
fn next_id(s: &State) -> i64 { s.cards.iter().map(|c| c["id"].str().parse().unwrap_or(0)).max().unwrap_or(0) + 1 }
pub fn see(t: &Task) -> Result<String, String> { let l = t.lead().or_else(|| member(&t.id)).ok_or("This task is gone.")?; let s = lock(&l.st); if s.cards.is_empty() { return Err("There is no team in this task.".into()); } Ok(board(&s, 2000)) }

/// Take a member off its card, and forget its conversation. What it did to the files stays.
fn dismiss(l: &Task, id: &str) {
    let t = l.with(|s| { let c = s.cards.iter_mut().find(|c| c["id"].str() == id)?; let t = c["task"].str().to_string(); let (a, b) = (c["cost"].num().unwrap_or(0.0), c["tokens"].int().max(0) as u64); for k in ["task", "now", "note"] { c.set(k, ""); } c.set("cost", 0); c.set("tokens", 0); s.spare.0 += a; s.spare.1 += b; Some(t) }).unwrap_or_default();
    if let Some(m) = member(&t) { m.stop(); std::thread::spawn(move || { let _ = answer(&jo! {"op": "delete", "id": &m.id}); }); }
}
/// Everyone who works for this task.
pub fn members(l: &str) -> Vec<Arc<Task>> { lock(&ALL).values().filter(|t| lock(&t.st).lead == l).cloned().collect() }
/// Go on after a stop, a limit or trouble.
pub fn resume(l: &Arc<Task>) -> Result<(), String> {
    let stuck: Vec<String> = l.with(|s| { if s.cards.is_empty() { return vec![]; } s.halt = false; s.hold.clear(); s.paid = total(s); s.cards.iter().filter(|c| st(c) == "stuck").map(|c| c["task"].str().to_string()).collect() });
    for t in stuck { match member(&t) { Some(m) => { answer(&jo! {"op": "retry", "id": &m.id})?; } None => { card(l, &t, |s, i| s.cards[i].set("status", "todo")); } } } l.save(); tick(l); Ok(())
}
/// What the user does to the board: `do` is add, edit, move or delete. A card moves `to` a column and `before` another card.
pub fn change(l: &Arc<Task>, q: &J) -> Result<(), String> {
    { let s = lock(&l.st); if !s.lead.is_empty() || !s.by.is_empty() { return Err("This task has no board.".into()); } } let id = q["card"].str(); let what = q["do"].str(); let text = |k: &str, n: usize| tools::plain(q[k].str().trim(), n); let now = lock(&l.st).cards.iter().find(|c| c["id"].str() == id).cloned(); if what != "add" && now.is_none() { return Err("That card is gone.".into()); } let now = now.unwrap_or_default();
    let title = if text("title", 80).is_empty() { let t = text("text", 8000); let f = t.lines().next().unwrap_or("").to_string(); if f.chars().count() > 60 { format!("{}…", f.chars().take(58).collect::<String>().trim_end()) } else { f } } else { text("title", 80).replace('\n', " ") };
    match what {
        "add" => { if title.is_empty() { return Err("Write what the card is about.".into()); } l.with(|s| { if s.cards.len() >= MOST { return Err(format!("A board has room for {MOST} cards.")); } if s.cards.is_empty() { s.paid = (s.cost, s.tokens); } let id = next_id(s).to_string(); s.cards.push(jo! {"id": id, "title": &title, "text": text("text", 8000), "status": "todo", "after": Vec::<J>::new()}); s.team = true; s.told = false; Ok(()) })?; }
        "edit" => { if st(&now) != "todo" { return Err("Somebody has begun with this card. Open it to write to them, or move it back first.".into()); } if title.is_empty() { return Err("Write what the card is about.".into()); } l.with(|s| if let Some(c) = s.cards.iter_mut().find(|c| c["id"].str() == id) { c.set("title", &title); c.set("text", text("text", 8000)); }); }
        "delete" => { dismiss(l, id); l.with(|s| { s.cards.retain(|c| c["id"].str() != id); for c in &mut s.cards { let a: Vec<J> = c["after"].arr().iter().filter(|a| a.str() != id).cloned().collect(); c.set("after", a); } }); }
        "move" => {
            let to = q["to"].str(); let was = st(&now).to_string();
            match (was.as_str(), to) {
                ("todo", "todo") => {}
                ("todo", "doing") => { l.with(|s| { s.halt = false; s.hold.clear(); s.told = false; }); let _g = lock(&ONE); if lock(&l.st).cards.iter().any(|c| c["id"].str() == id && st(c) == "todo") && !start(l, &now) { let h = lock(&l.st).hold.clone(); return Err(if h.is_empty() { format!("{MOST_RUNNING} agents are already working. Wait for one to finish.") } else { h }); } }
                ("doing" | "asking", "doing") => {}
                ("stuck", "doing") => match member(now["task"].str()) { Some(m) => { l.with(|s| { s.halt = false; s.hold.clear(); }); answer(&jo! {"op": "retry", "id": &m.id})?; } None => { l.with(|s| if let Some(c) = s.cards.iter_mut().find(|c| c["id"].str() == id) { c.set("status", "todo"); }); } },
                ("done", "todo" | "doing") => { dismiss(l, id); let again = text("text", 4000); l.with(|s| { s.told = false; if let Some(c) = s.cards.iter_mut().find(|c| c["id"].str() == id) { c.set("status", "todo"); c.set("again", again); } }); }
                (_, "todo") => { dismiss(l, id); l.with(|s| if let Some(c) = s.cards.iter_mut().find(|c| c["id"].str() == id) { c.set("status", "todo"); }); }
                (_, "done") => { if was != "done" { if was != "todo" { dismiss(l, id); } l.with(|s| if let Some(c) = s.cards.iter_mut().find(|c| c["id"].str() == id) { c.set("status", "done"); c.set("result", "The user has taken care of this."); }); } }
                _ => return Err("A card cannot go there.".into()),
            }
            let b = q["before"].str(); if !q["before"].is_null() && b != id { l.with(|s| if let Some(i) = s.cards.iter().position(|c| c["id"].str() == id) { let c = s.cards.remove(i); let at = s.cards.iter().position(|c| c["id"].str() == b).unwrap_or(s.cards.len()); s.cards.insert(at, c); }); }
        }
        _ => return Err("Unknown request.".into()),
    }
    l.save(); tick(l); Ok(())
}
/// After a restart nobody is at work any more.
pub(super) fn wake(s: &mut State) { for c in &mut s.cards { if live(c) { c.set("status", "stuck"); c.set("note", "Interrupted when the computer or the agent service stopped."); c.set("now", ""); } } if !s.cards.is_empty() && s.hold.is_empty() && s.cards.iter().any(|c| st(c) != "done") { s.hold = "Interrupted when the computer or the agent service stopped.".into(); } }
