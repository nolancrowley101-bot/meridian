//! The tools an agent is given, when it has to ask first, and what the user is told about each use.
use super::work::clean;
use crate::json::J;
use crate::{ja, jo};

fn tool(name: &str, about: &str, props: J, need: &[&str]) -> J { jo! {"name": name, "description": about, "input_schema": jo!{"type": "object", "properties": props, "required": need.iter().map(|s| J::from(*s)).collect::<Vec<J>>(), "additionalProperties": false}} }
fn text(about: &str) -> J { jo! {"type": "string", "description": about} }
fn int(about: &str) -> J { jo! {"type": "integer", "description": about} }
fn flag(about: &str) -> J { jo! {"type": "boolean", "description": about} }
/// The list for one conversation. It never changes once the conversation has started.
pub fn all(vision: bool, extra: &[J]) -> J {
    let see = "Set to true to also get a picture. The text description is usually enough for Meridian's own apps; other apps need the picture."; let pic = |mut p: J| { if vision { p.set("picture", flag(see)); } p };
    let act = jo! {"type": "object", "properties": jo!{"do": jo!{"type": "string", "enum": ja!["click", "double_click", "right_click", "move", "drag", "scroll", "type", "key", "wait"]}, "x": int("Pixels from the left"), "y": int("Pixels from the top"), "to_x": int("End of a drag"), "to_y": int("End of a drag"),
        "amount": int("Scroll steps, positive is down"), "text": text("Text to type. A line break presses Enter."), "keys": text("One key combination, such as ctrl+s, enter or alt+f4"), "ms": int("How long to wait")}, "required": ja!["do"], "additionalProperties": false};
    let mut v = vec![
        tool("run_command", "Run a shell command (BusyBox sh, plus any installed Linux tools) and get its output. It starts in the working folder every time. Programs that wait for typed input do not work; long-running servers belong in the background with &.", jo! {"command": text("The command"), "timeout": int("Seconds before it is stopped. Default 120, at most 3600.")}, &["command"]),
        tool("read_file", "Read a text file, list a folder, or look at a picture file. Long files come in parts of 2000 lines.", jo! {"path": text("Path, absolute or relative to the working folder"), "offset": int("First line, counting from 1"), "limit": int("Number of lines")}, &["path"]),
        tool("write_file", "Create a file or replace all of it. Missing folders are created.", jo! {"path": text("Path of the file"), "content": text("The complete new content")}, &["path", "content"]),
        tool("edit_file", "Replace an exact piece of text in a file. Read the file first.", jo! {"path": text("Path of the file"), "old_text": text("The text to replace, exactly as it is in the file and long enough to be unique"), "new_text": text("What to put there"), "all": flag("Replace every occurrence")}, &["path", "old_text", "new_text"]),
        tool("open_app", "Open an app on your own private desktop, which is separate from the user's. Returns a description of the screen. Meridian's apps: files, terminal, editor, viewer, calculator, monitor, settings. Installed Linux apps work too, by name.", jo! {"app": text("The app's name"), "argument": text("A file, folder or address to open with it")}, &["app"]),
        tool("see_screen", "Describe your private desktop: windows, buttons, fields and text, with positions.", pic(jo! {}), &[]),
        tool("use_screen", "Use the mouse and keyboard on your private desktop. Give several actions at once when you can. Returns the screen afterwards.", pic(jo! {"actions": jo!{"type": "array", "items": act, "description": "Done in order"}}), &["actions"]),
        tool("user_desktop", "Do something on the user's own desktop, which they are looking at: list the open windows, open an app, open a file or a web page for them, change a preference, or show a notification.", jo! {"action": jo!{"type": "string", "enum": ja!["list_windows", "open_app", "open_file", "open_page", "set_preference", "notify"]}, "target": text("The app, path, address, preference name, or notification title"), "value": text(&format!("The preference's new value, or the notification's text. Preferences: {}", PREFS.iter().map(|p| format!("{} ({})", p.0, p.1)).collect::<Vec<_>>().join(", ")))}, &["action"]),
        tool("fetch_page", "Get a page or file from the internet as text. The user may have to approve the site first.", jo! {"url": text("The full address, starting with https://")}, &["url"]),
        tool("install_software", "Install Linux programs from the Alpine package collection, for you and the user. The user always has to approve. Afterwards the commands are available to run_command.", jo! {"packages": jo!{"type": "array", "items": jo!{"type": "string"}, "description": "Package names, such as python3, git or ffmpeg"}, "reason": text("Why it is needed, for the user")}, &["packages", "reason"]),
        tool("ask_person", "Ask the user a question and wait for the answer. Use it when a decision is theirs or something essential is missing, not for permission: tools ask for that themselves.", jo! {"question": text("The question"), "options": jo!{"type": "array", "items": jo!{"type": "string"}, "description": "Short answers to choose from, if there are obvious ones"}}, &["question"]),
        tool("app_guide", "How to make a small app for the user: a window of its own with an icon in the dock, written in Python with Meridian's kit. Read it before you write one. Offer an app when the user wants something they will use again, such as a tracker, a converter, a timer or a game.", jo! {}, &[]),
        tool("install_app", "Give the user an app you have written and tried, or a new version of one: it appears in the dock and the launcher. It runs in a closed room, without the user's files. The user is asked. Read app_guide first.", jo! {"folder": text("The folder with main.py"), "name": text("What it is called, one or two words. The name of an app that is already there replaces that app and keeps what is saved in it"), "description": text("One sentence for the user: what it does"), "icon": text("A symbol: activity, bell, book, calculator, camera, cart, chart, clock, coin, documents, edit, folder, game, globe, grid, heart, home, image, leaf, list, mic, moon, music, phone, search, sparkle, star, sun, terminal, text, user. Or draw one: an SVG path of lines on a field of 24 by 24, starting with M"), "color": text("The icon's color, such as #2f8f6b"), "internet": jo!{"type": "boolean", "description": "Whether it may use the internet. Only if it cannot work without"}, "width": int("Width of its window, 560 if left out"), "height": int("Height of its window, 620 if left out")}, &["folder", "name", "description", "icon", "color"]),
        tool("plan_team", "Split this job into cards for a team: other agents who work on them side by side, a few at a time, with the same files as you. Use it when the user asked for a team, or for a large job with parts that do not depend on each other; the user is asked in that case. Afterwards end your turn: you are told when all cards are finished. Called again, it adds cards.", jo! {"cards": jo!{"type": "array", "description": "From 2 to 10 cards, the most important first", "items": jo!{"type": "object", "properties": jo!{"title": text("A few words"), "task": text("Everything somebody needs who has not read this conversation: what to make, in which files, what it has to fit with, how to know that it is right. Two cards that run at the same time must not write to the same files"), "after": jo!{"type": "array", "items": int("Number"), "description": "Numbers of cards that have to be finished first. The first card has number 1"}}, "required": ja!["title", "task"], "additionalProperties": false}}}, &["cards"]),
        tool("see_team", "See the team's board: all cards, how far they are, and what came out of those that are finished.", jo! {}, &[]),
        tool("save_routine", "Save a routine: a job the user can have done again and again, by hand or at set times. Use it when they ask for something to be done regularly, or to turn something you were shown into a routine. The user sees everything in it and has to approve.", jo! {"name": text("A short name, such as Tidy Downloads"), "instructions": text("Everything an agent needs to do the job later without having seen this conversation, in plain words"), "every": jo!{"type": "string", "enum": ja!["none", "hour", "day", "weekdays", "week"], "description": "How often it runs by itself. none, the default, means only when the user starts it. Choose another only if the user asked for it."}, "at": text("The time of day, such as 08:30"), "day": int("For every week: the day, 1 is Monday")}, &["name", "instructions"]),
        tool("remember", "Save a short fact for all future conversations, such as a preference the user stated. The user has to approve.", jo! {"note": text("One sentence")}, &["note"]),
    ];
    v.extend(extra.iter().cloned()); J::Arr(v)
}
/// Preferences an agent may offer to change. None of them can run a program, weaken a permission or lock the user out.
pub const PREFS: [(&str, &str); 14] = [("theme", "light or dark"), ("accent", "a color such as #35b26f"), ("wallpaper", "name or path of a picture"), ("animations", "true or false"), ("menubar", "true or false"), ("clock.24h", "true or false"), ("dock.position", "bottom, left or right"), ("dock.style", "floating or bar"), ("dock.size", "36 to 72"), ("dock.autohide", "true or false"), ("window.radius", "0 to 20"), ("tiling", "true or false"), ("mouse.speed", "0.2 to 3"), ("dnd", "true or false")];

/// Check a request against the tool's own description, since a model can get it wrong.
pub fn valid(schema: &J, v: &J, at: &str) -> Result<(), String> {
    let p = |s: &str| if at.is_empty() { s.to_string() } else { format!("{at}.{s}") };
    let ok = match schema["type"].str() { "object" => matches!(v, J::Obj(_)), "string" => matches!(v, J::Str(_)), "integer" | "number" => matches!(v, J::Num(_)), "boolean" => matches!(v, J::Bool(_)), "array" => matches!(v, J::Arr(_)), _ => true };
    if !ok { return Err(format!("{} must be {}.", if at.is_empty() { "The input" } else { at }, match schema["type"].str() { "string" => "text", "integer" | "number" => "a number", "boolean" => "true or false", "array" => "a list", _ => "an object" })); }
    if !schema["enum"].is_null() && !schema["enum"].arr().iter().any(|e| e.to_string() == v.to_string()) { return Err(format!("{at} must be one of: {}.", schema["enum"].arr().iter().map(|e| e.str()).collect::<Vec<_>>().join(", "))); }
    for r in schema["required"].arr() { if v[r.str()].is_null() { return Err(format!("{} is missing.", p(r.str()))); } }
    for (k, x) in v.obj() { let s = &schema["properties"][k.as_str()]; if s.is_null() { if matches!(schema["additionalProperties"], J::Bool(false)) { return Err(format!("There is no {}.", p(k))); } continue; } if !x.is_null() { valid(s, x, &p(k))?; } }
    if !schema["items"].is_null() { for (i, x) in v.arr().iter().enumerate() { valid(&schema["items"], x, &format!("{at}[{i}]"))?; } } Ok(())
}

/// Text from an agent as the user should see it: no control characters or tricks with the direction of writing.
pub fn plain(s: &str, most: usize) -> String { let s = clean(s); let n = s.chars().count(); if n <= most { s } else { format!("{}… [{} more characters]", s.chars().take(most).collect::<String>(), n - most) } }
/// One line for the activity list, and the details behind it.
pub fn title(name: &str, i: &J) -> (String, String) {
    let s = |k: &str| plain(i[k].str(), 4000); let one = |k: &str| { let t = plain(i[k].str(), 4000); let l = t.trim().lines().next().unwrap_or("").to_string(); plain(&l, 90) }; let short = |p: &str| p.strip_prefix("/home/user/").map_or(p.to_string(), |r| r.to_string());
    match name {
        "run_command" => (one("command"), s("command")), "read_file" => (format!("Read {}", short(&one("path"))), String::new()), "write_file" => (format!("Write {}", short(&one("path"))), plain(i["content"].str(), 20_000)), "edit_file" => (format!("Edit {}", short(&one("path"))), format!("- {}\n+ {}", s("old_text").replace('\n', "\n- "), s("new_text").replace('\n', "\n+ "))),
        "open_app" if i["app"].str() == "made" => (format!("Try out {}", short(&one("argument"))), String::new()), "open_app" => (format!("Open {}{}", one("app"), if i["argument"].str().is_empty() { String::new() } else { format!(" with {}", short(&one("argument"))) }), String::new()), "see_screen" => ("Look at its screen".into(), String::new()),
        "use_screen" => { let a: Vec<String> = i["actions"].arr().iter().map(|a| match a["do"].str() { "type" => format!("Type \"{}\"", plain(a["text"].str(), 300)), "key" => format!("Press {}", plain(a["keys"].str(), 40)), "wait" => "Wait".into(), "scroll" => "Scroll".into(), d => format!("{} at {}, {}", match d { "click" => "Click", "double_click" => "Double-click", "right_click" => "Right-click", "drag" => "Drag", _ => "Point" }, a["x"].int(), a["y"].int()) }).collect(); (plain(&a.join(", ").replace('\n', " "), 90), a.join("\n")) }
        "user_desktop" => (match i["action"].str() { "list_windows" => "Look at your open windows".into(), "open_app" => format!("Open {} for you", one("target")), "open_file" => format!("Show you {}", short(&one("target"))), "open_page" => format!("Open {} for you", one("target")), "set_preference" => format!("Change {} to {}", one("target"), one("value")), _ => format!("Notify you: {}", one("target")) }, s("value")),
        "fetch_page" => (format!("Get {}", one("url")), s("url")), "install_software" => (format!("Install {}", plain(&i["packages"].arr().iter().map(|p| p.str()).collect::<Vec<_>>().join(", "), 200)), s("reason")), "ask_person" => ("Question".into(), s("question")), "remember" => ("Remember something".into(), s("note")), "app_guide" => ("Read how apps are made".into(), String::new()), "see_team" => ("Look at the team's board".into(), String::new()), "plan_team" => (format!("Plan the work of a team: {} cards", i["cards"].arr().len()), i["cards"].arr().iter().map(|c| format!("- {}", c["title"].str().replace('\n', " "))).collect::<Vec<_>>().join("\n")), "install_app" => { let id = app_id(&s("name")); let there = !crate::apps::made::info(&id)["name"].str().is_empty(); (if there { format!("Replace your app “{}” with a new version", one("name")) } else { format!("Install the app “{}”", one("name")) }, format!("{}\n\nIt runs in a closed room and cannot see your files or your screen. {}{}", s("description"), if i["internet"].on() { "It can use the internet." } else { "It cannot use the internet." }, if there { " What you have saved in it stays." } else { "" })) }
        "save_routine" => (format!("Save the routine “{}”", one("name")), format!("{}\n\n{}", super::routine::times(i).map_or_else(|e| e, |w| super::routine::words(&w)), plain(i["instructions"].str(), 20_000))),
        n => (match n.strip_prefix("mcp_").and_then(|n| n.split_once("__")) { Some((a, b)) => format!("{a}: {}", b.replace('_', " ")), None => n.replace('_', " ") }, plain(&i.to_string(), 4000)),
    }
}
/// The same for the tools OpenClaw brings itself. `None`: too small to mention.
pub fn theirs(name: &str, i: &J) -> Option<(String, String)> {
    let one = |j: &J| plain(j.str().trim().lines().next().unwrap_or(""), 90); let job = &i["job"];
    Some(match name {
        "memory_search" => (format!("Search its memory for {}", one(&i["query"])), String::new()), "memory_get" => ("Look something up in its memory".into(), String::new()),
        "sessions_spawn" => (format!("Start a helper: {}", one(if i["label"].str().is_empty() { &i["task"] } else { &i["label"] })), plain(i["task"].str(), 8000)), "sessions_yield" | "subagents" | "create_goal" | "update_goal" | "get_goal" | "progress_card" | "skills_search" => return None,
        "skills_read" => (format!("Read the skill {}", one(&i["name"])), String::new()),
        "automations" => match i["action"].str() {
            "add" => (format!("Schedule {}", one(&job["name"])), plan(job)), "update" => ("Change a scheduled task".into(), plan(if i["patch"].is_null() { i } else { &i["patch"] })), "run" => ("Run a scheduled task now".into(), String::new()), "remove" => ("Remove a scheduled task".into(), String::new()), _ => return None,
        },
        n => (format!("Use OpenClaw's {}", n.replace('_', " ")), plain(&i.to_string(), 4000)),
    })
}
/// A schedule in words the user can check: when, and exactly what the agent will be told then.
fn plan(j: &J) -> String {
    let s = &j["schedule"]; let when = match s["kind"].str() { "cron" => format!("At {} (minute, hour, day, month, weekday){}", s["expr"].str(), if s["tz"].str().is_empty() { String::new() } else { format!(", {} time", s["tz"].str()) }), "every" => format!("Every {} minutes", s["everyMs"].int() / 60_000), "at" => format!("Once, at {}", s["at"].str()), _ => s.to_string() };
    let p = &j["payload"]; let what = [&p["message"], &p["text"]].iter().map(|t| t.str()).find(|t| !t.is_empty()).map_or(p.to_string(), |t| t.to_string()); plain(&format!("{when}\n{what}"), 8000)
}

#[derive(Debug, PartialEq)]
pub struct Ask { pub what: String, pub detail: String, /// What "allow for this task" would cover; empty if every use needs its own answer.
    pub rule: String, pub covers: String }
pub fn host(url: &str) -> String { super::http::Url::parse(url).map(|u| u.host).unwrap_or_default() }
/// Whether this use needs the user's permission. `mode`: "all" asks before anything that acts, "smart" when something
/// leaves the computer or touches the user's own things, "free" only for software. `said`: everything the user wrote.
pub fn check(name: &str, i: &J, mode: &str, said: &str) -> Result<Option<Ask>, String> {
    let s = |k: &str| i[k].str(); let (t, d) = title(name, i); let ask = |what: &str, rule: &str, covers: &str| Some(Ask { what: what.into(), detail: if d.is_empty() { t.clone() } else { d.clone() }, rule: rule.into(), covers: covers.into() });
    let site = |url: &str, verb: &str| -> Result<Option<Ask>, String> {
        let h = host(url); if h.is_empty() { return Err("That is not a complete web address. It has to start with https://".into()); } if mode == "free" { return Ok(None); }
        // an address the user gave themselves, unchanged, can carry nothing out
        let given = said.split(|c: char| c.is_whitespace() || "<>\"'()[]".contains(c)).any(|w| w.trim_end_matches(['.', ',', '!', '?', ';', ':']) == url); if given && mode == "smart" { return Ok(None); }
        Ok(Some(Ask { what: format!("{verb} {h}?"), detail: plain(url, 2000), rule: format!("web:{h}"), covers: format!("everything on {h}") }))
    };
    Ok(match name {
        "ask_person" | "read_file" | "see_screen" => None,
        "install_software" => { if i["packages"].arr().is_empty() || !i["packages"].arr().iter().all(|p| p.str().starts_with(|c: char| c.is_ascii_alphanumeric()) && p.str().chars().all(|c| c.is_ascii_alphanumeric() || "-_.+".contains(c))) { return Err("Give plain package names, such as python3.".into()); } Some(Ask { what: format!("{} on this computer?", t), detail: d, rule: String::new(), covers: String::new() }) }
        "fetch_page" => site(s("url"), "Contact")?,
        "user_desktop" => match s("action") {
            "open_page" => site(s("target"), "Open a page on")?, "list_windows" if mode != "free" => ask("Look at the names of your open windows?", "windows", "seeing your open windows"),
            "set_preference" => { let (k, v) = (s("target"), s("value")); if !PREFS.iter().any(|p| p.0 == k) { return Err(format!("{k} is not a preference that agents can change.")); } if v.is_empty() || v.len() > 200 || v.contains(['\n', '\r', '=']) { return Err("That value is not valid.".into()); } if mode == "free" { None } else { Some(Ask { what: format!("{t}?"), detail: String::new(), rule: "preferences".into(), covers: "changing the desktop's look".into() }) } }
            _ if mode == "all" => ask("Do this on your desktop?", "desktop", "opening things on your desktop"), _ => None,
        },
        // a schedule goes on acting later, when nobody is watching
        "automations" if ["add", "update", "run"].contains(&s("action")) && mode != "free" => { let (t, d) = theirs(name, i).unwrap_or_default(); Some(Ask { what: format!("{t}?"), detail: d, rule: String::new(), covers: String::new() }) }
        "sessions_spawn" if mode == "all" => { let (t, d) = theirs(name, i).unwrap_or_default(); Some(Ask { what: format!("{t}?"), detail: d, rule: "helpers".into(), covers: "starting helpers".into() }) }
        // it will act later, when nobody is watching, so the user always sees it first
        // several agents cost several times as much, also when nothing is asked otherwise
        "plan_team" => Some(Ask { what: "Let a team of agents work on this?".into(), detail: d, rule: "team".into(), covers: "planning the work of this team".into() }),
        "install_app" => { app_look(i)?; Some(Ask { what: format!("{t}?"), detail: d, rule: String::new(), covers: String::new() }) }
        "save_routine" => { super::routine::times(i)?; Some(Ask { what: format!("{t}?"), detail: d, rule: String::new(), covers: String::new() }) }
        "remember" if mode != "free" => ask("Remember this for future conversations?", "", ""),
        n if n.starts_with("mcp_") && mode != "free" => { let k = n.split("__").next().unwrap_or(n); let k = &k[4..]; ask(&format!("Use the {k} tool?"), &format!("tool:{n}"), &format!("this action of {k}")) }
        "run_command" if mode == "all" => ask("Run this command?", "commands", "running commands"), "write_file" | "edit_file" if mode == "all" => Some(Ask { what: format!("{t}?"), detail: d, rule: "files".into(), covers: "changing files".into() }), "open_app" | "use_screen" if mode == "all" => ask("Do this on its own desktop?", "screen", "using its own desktop"), _ => None,
    })
}

/// A web page as plain text with its links. Not a browser: scripts are not run.
pub fn page(html: &str, url: &super::http::Url) -> String {
    let mut o = String::new(); let mut r = html; let mut link: Option<(String, usize)> = None; let mut pre = 0; let mut head = String::new();
    let nl = |o: &mut String, n: usize| { while o.ends_with(' ') { o.pop(); } if o.is_empty() { return; } let have = o.len() - o.trim_end_matches('\n').len(); for _ in have..n { o.push('\n'); } };
    while !r.is_empty() {
        let i = r.find('<').unwrap_or(r.len()); let t = entities(&r[..i]);
        if pre > 0 { o += &t; } else { for c in t.chars() { if c.is_whitespace() { if !o.is_empty() && !o.ends_with([' ', '\n']) { o.push(' '); } } else { o.push(c); } } }
        r = &r[i..]; if r.is_empty() { break; }
        if r.starts_with("<!--") { r = r.find("-->").map_or("", |e| &r[e + 3..]); continue; }
        // the end of a tag is the first > outside quotes
        let mut q = '\0'; let Some(e) = r.char_indices().skip(1).find(|(_, c)| { if q != '\0' { if *c == q { q = '\0'; } false } else if *c == '"' || *c == '\'' { q = *c; false } else { *c == '>' } }).map(|x| x.0) else { break };
        let tag = &r[1..e]; r = &r[e + 1..]; let close = tag.starts_with('/'); let n = tag.trim_start_matches('/').split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or("").to_ascii_lowercase();
        let attr = |k: &str| -> Option<String> { let l = tag.to_ascii_lowercase(); let i = l.find(&format!(" {k}="))? + k.len() + 2; let v = tag.get(i..)?; let c = v.chars().next()?; Some(entities(if c == '"' || c == '\'' { v[1..].split(c).next()? } else { v.split(|c: char| c.is_whitespace()).next()? })) };
        match n.as_str() {
            "script" | "style" | "noscript" | "svg" | "template" | "iframe" | "title" if !close && !tag.ends_with('/') => { let l = r.to_ascii_lowercase(); let e = l.find(&format!("</{n}")).unwrap_or(r.len()); if n == "title" && head.is_empty() { head = entities(&r[..e]).split_whitespace().collect::<Vec<_>>().join(" "); } r = r[e..].split_once('>').map_or("", |x| x.1); }
            "a" => if !close { link = attr("href").filter(|h| !h.starts_with('#') && !h.starts_with("javascript:")).and_then(|h| url.join(&h).ok()).map(|u| (u.to_string(), o.len())); } else if let Some((u, at)) = link.take() { if o.get(at..).is_some_and(|t| t.trim().len() > 1) { o += &format!(" ({u})"); } },
            "img" => if let Some(a) = attr("alt").filter(|a| a.trim().len() > 2) { o += &format!("[picture: {}]", a.trim()); }, "br" => nl(&mut o, 1), "li" => if !close { nl(&mut o, 1); o += "- "; }, "td" | "th" => if !close && !o.is_empty() && !o.ends_with('\n') { while o.ends_with(' ') { o.pop(); } o += " | "; }, "pre" => { nl(&mut o, 1); if close { pre -= (pre > 0) as i32; } else { pre += 1; } }
            "h1" | "h2" | "h3" | "h4" => { nl(&mut o, 2); if !close { o += &"#".repeat((n.as_bytes()[1] - b'0') as usize); o.push(' '); } } "p" | "table" | "section" | "article" | "ul" | "ol" | "blockquote" => nl(&mut o, 2), "div" | "tr" | "header" | "footer" | "nav" | "main" | "form" | "dt" | "dd" | "option" | "figure" => nl(&mut o, 1), _ => {}
        }
    }
    let b = o.trim(); if head.is_empty() { b.into() } else { format!("Title: {head}\n\n{b}") }
}
fn entities(s: &str) -> String {
    let mut o = String::with_capacity(s.len()); let mut r = s;
    while let Some(i) = r.find('&') {
        o += &r[..i]; r = &r[i..]; let e = r.char_indices().take(12).find(|c| c.1 == ';').map(|c| c.0); let Some(e) = e else { o.push('&'); r = &r[1..]; continue }; let n = &r[1..e];
        let c = match n { "amp" => Some('&'), "lt" => Some('<'), "gt" => Some('>'), "quot" => Some('"'), "apos" => Some('\''), "nbsp" => Some(' '), "mdash" => Some('—'), "ndash" => Some('–'), "hellip" => Some('…'), "copy" => Some('©'), "rsquo" => Some('’'), "lsquo" => Some('‘'), "ldquo" => Some('“'), "rdquo" => Some('”'), "middot" => Some('·'), "bull" => Some('•'), _ => n.strip_prefix('#').and_then(|n| if let Some(h) = n.strip_prefix(['x', 'X']) { u32::from_str_radix(h, 16).ok() } else { n.parse().ok() }).and_then(char::from_u32) };
        match c { Some(c) => { o.push(c); r = &r[e + 1..]; } None => { o.push('&'); r = &r[1..]; } }
    }
    o + r
}

/// The id of an app that is called this.
pub fn app_id(name: &str) -> String { let mut o = String::from("my-"); for c in name.to_lowercase().chars() { if c.is_ascii_alphanumeric() { o.push(c); } else if !o.ends_with('-') { o.push('-'); } } let o = o.trim_end_matches('-').to_string(); if o == "my" || !name.is_ascii() { return format!("my-{:x}", crate::client::ui::hash(&name.to_lowercase())); } o }
/// Is everything there that an app needs for its place in the dock?
pub fn app_look(i: &J) -> Result<(), String> {
    let n = i["name"].str().trim(); if n.is_empty() || n.chars().count() > 30 || n.chars().any(|c| c.is_control()) { return Err("Give the app a name of at most 30 letters.".into()); } if i["description"].str().trim().is_empty() { return Err("Describe in one sentence what the app does.".into()); }
    if crate::gfx::icons::symbol(i["icon"].str()).is_none() { return Err("That icon does not exist. Use one of the names in the list, or an SVG path of lines from 0 to 24 that starts with M.".into()); } let c = i["color"].str().trim_start_matches('#'); if c.len() != 6 || u32::from_str_radix(c, 16).is_err() { return Err("Give the color as #rrggbb.".into()); } Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn all_text() -> String { include_str!("tools.rs").to_string() }
    #[test] fn the_icons_that_agents_are_told_about_exist() { let l = all_text(); let a = l.split("A symbol: ").nth(1).unwrap().split(". Or draw").next().unwrap(); for n in a.split(", ") { assert!(crate::gfx::icons::symbol(n).is_some(), "{n}"); } assert!(crate::gfx::icons::symbol("M4 4L20 20").is_some()); for n in ["", "nothing", "M99 0L5 5", "Mxx yy", "R4 4 16 16 3"] { assert!(crate::gfx::icons::symbol(n).is_none(), "{n}"); } }
    #[test] fn names_of_apps_become_ids() { assert_eq!(app_id("Habit Tracker!"), "my-habit-tracker"); assert_eq!(app_id("../../etc"), "my-etc"); assert!(app_id("Einkäufe").starts_with("my-") && app_id("Einkäufe") != app_id("Einkaufe")); assert_ne!(app_id("!!"), "my"); }
    fn need(n: &str, i: J, m: &str) -> Option<String> { check(n, &i, m, "please read https://a.example/x. thanks").unwrap().map(|a| a.rule) }
    #[test]
    fn asks_when_it_matters() {
        let u = |u: &str| jo! {"url": u}; assert_eq!(need("fetch_page", u("https://a.example/x"), "smart"), None); assert_eq!(need("fetch_page", u("https://a.example/x?data=secret"), "smart"), Some("web:a.example".into())); assert_eq!(need("fetch_page", u("https://a.example/x"), "all"), Some("web:a.example".into())); assert_eq!(need("fetch_page", u("https://b.example/"), "free"), None);
        assert_eq!(need("run_command", jo! {"command": "ls"}, "smart"), None); assert!(need("run_command", jo! {"command": "ls"}, "all").is_some());
        // software is asked about every time, whatever the mode, and no lasting permission is offered
        for m in ["all", "smart", "free"] { assert_eq!(need("install_software", jo! {"packages": ja!["git"], "reason": "x"}, m), Some(String::new())); } assert!(check("install_software", &jo! {"packages": ja!["--root=/ x"]}, "free", "").is_err());
        let p = |k: &str, v: &str| check("user_desktop", &jo! {"action": "set_preference", "target": k, "value": v}, "free", ""); assert!(p("theme", "dark").unwrap().is_none()); for (k, v) in [("bind.run.x", "rm"), ("agent.mode", "free"), ("theme", "dark\nagent.mode = free")] { assert!(p(k, v).is_err(), "{k}"); }
        assert_eq!(need("mcp_mail__send", jo! {}, "smart"), Some("tool:mcp_mail__send".into())); assert!(check("fetch_page", &u("file:///etc/passwd"), "free", "").is_err());
    }
    #[test]
    fn shows_what_will_really_happen() {
        let a = check("run_command", &jo! {"command": "echo hi\u{202e}\u{1b}[2K\rrm -r ~"}, "all", "").unwrap().unwrap(); assert_eq!(a.detail, "echo hi\nrm -r ~");
        assert!(title("run_command", &jo! {"command": "x".repeat(9000)}).1.contains("more characters"));
    }
    #[test]
    fn requests_are_checked() {
        let t = all(true, &[]); let s = |n: &str| t.arr().iter().find(|t| t["name"].str() == n).unwrap()["input_schema"].clone();
        assert!(valid(&s("run_command"), &jo! {"command": "ls"}, "").is_ok()); assert_eq!(valid(&s("run_command"), &jo! {}, "").unwrap_err(), "command is missing."); assert_eq!(valid(&s("run_command"), &jo! {"command": 5}, "").unwrap_err(), "command must be text."); assert!(valid(&s("run_command"), &jo! {"command": "ls", "sudo": true}, "").is_err());
        assert!(valid(&s("use_screen"), &jo! {"actions": ja![jo!{"do": "click", "x": 1, "y": 2}]}, "").is_ok()); assert!(valid(&s("use_screen"), &jo! {"actions": ja![jo!{"do": "explode"}]}, "").unwrap_err().contains("actions[0].do must be one of"));
        assert!(all(false, &[]).arr().iter().all(|t| t["input_schema"]["properties"]["picture"].is_null()));
    }
    #[test]
    fn pages_become_text() {
        let u = super::super::http::Url::parse("https://x.example/a/b").unwrap();
        let p = page("<html><head><title>T &amp; U</title><style>p{}</style></head><body><h1>Head</h1><p>One  two\n<b>three</b> <a href='../c?d=1&amp;e'>link</a>.<script>if (a<b) x()</script><ul><li>a<li>b</ul><pre>x\n  y</pre><table><tr><td>1<td>2</td></tr></table><!-- no > --><img alt=\"a > b\" src=x>&#8364;&bad;", &u);
        assert_eq!(p, "Title: T & U\n\n# Head\n\nOne two three link (https://x.example/c?d=1&e).\n\n- a\n- b\n\nx\n  y\n\n1 | 2\n\n[picture: a > b]€&bad;"); page("<", &u); page("<a href=é", &u); page("<p ü=\"", &u);
    }
}
