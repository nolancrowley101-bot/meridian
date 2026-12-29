//! The timeline: which app, document or page was in front, and when. The desktop writes it down if the user has switched
//! it on; the Timeline app searches it in plain words. One file a day, in a folder that agents, phones and snapshots do
//! not reach. Private windows, the lock screen and the apps the user names are left out.
use crate::config::Config;
use crate::jo;
use crate::json::J;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::Path;

pub fn dir() -> String { format!("{}/timeline", crate::agent::service::root()) }
fn now() -> i64 { unsafe { libc::time(std::ptr::null_mut()) } }
pub fn local(t: i64) -> libc::tm { unsafe { let mut m: libc::tm = std::mem::zeroed(); libc::localtime_r(&t, &mut m); m } }
/// Midnight at the start of a day, counted from today.
fn midnight(now: i64, back: i64) -> i64 { let mut m = local(now); m.tm_mday -= back as i32; m.tm_hour = 0; m.tm_min = 0; m.tm_sec = 0; m.tm_isdst = -1; unsafe { libc::mktime(&mut m) } }
fn file(t: i64) -> String { let m = local(t); format!("{}/{:04}-{:02}-{:02}", dir(), m.tm_year + 1900, m.tm_mon + 1, m.tm_mday) }

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry { pub start: i64, pub end: i64, pub app: String, pub name: String, pub title: String, /// A file or a web address, if it is known.
    pub at: String }
impl Entry {
    fn line(&self) -> String { jo! {"s": self.start, "e": self.end, "app": self.app.as_str(), "name": self.name.as_str(), "title": self.title.as_str(), "at": self.at.as_str()}.to_string() + "\n" }
    fn read(l: &str) -> Option<Entry> { let j = J::parse(l).ok()?; let s = |k: &str| j[k].str().to_string(); (j["s"].int() > 0).then(|| Entry { start: j["s"].int(), end: j["e"].int(), app: s("app"), name: s("name"), title: s("title"), at: s("at") }) }
}

// ---- writing ----

/// What the desktop keeps about the window in front.
#[derive(Default)]
pub struct Log { cur: Option<Entry>, pid: i32, seen: i64, swept: i64 }
pub struct Front<'a> { pub app: &'a str, pub name: &'a str, pub title: &'a str, pub doc: &'a str, pub pid: i32 }
fn private(title: &str) -> bool { let t = title.to_lowercase(); ["private browsing", "privates fenster", "navigation privée", "navegación privada", "incognito", "inprivate"].iter().any(|p| t.contains(p)) }
impl Log {
    /// Called every second or so. `idle`: seconds since the user last did something.
    pub fn tick(&mut self, front: Option<Front>, idle: i64, c: &Config) {
        let t = now(); let keep = c.on("timeline"); let front = front.filter(|f| keep && idle < 300 && !f.title.trim().is_empty() && !["timeline", "welcome", "installer"].contains(&f.app) && !c.get("timeline.skip").split(',').any(|s| s == f.app) && !private(f.title));
        if t - self.seen > 120 { if let Some(e) = &mut self.cur { e.end = self.seen; } } let same = matches!((&self.cur, &front), (Some(e), Some(f)) if e.app == f.app && e.title == f.title && (f.doc.is_empty() || e.at == f.doc) && t - self.seen <= 120);
        if same { self.seen = t; self.cur.as_mut().unwrap().end = t; } else { self.finish(c.on("timeline")); if let Some(f) = front { self.pid = f.pid; self.cur = Some(Entry { start: t, end: t, app: f.app.into(), name: f.name.into(), title: f.title.chars().take(300).collect(), at: f.doc.chars().take(2000).collect() }); } self.seen = t; }
        if keep && t - self.swept > 3600 { self.swept = t; sweep(t, c.num("timeline.days") as i64); }
    }
    /// The window is no longer in front. What was only passed by is not worth a line.
    pub fn finish(&mut self, keep: bool) {
        let Some(e) = self.cur.take() else { return }; if !keep || e.end - e.start < 3 { return; } let pid = self.pid;
        // finding out which file or page it was can take a moment, so it happens on the side
        std::thread::spawn(move || { let mut e = e; if e.at.is_empty() { e.at = if e.app.contains("firefox") { std::thread::sleep(std::time::Duration::from_secs(16)); page(&e.title).unwrap_or_default() } else { opened(pid, &e.title).unwrap_or_default() }; } if !Config::load().on("timeline") { return; } add(&e); });
    }
}
fn add(e: &Entry) { let d = dir(); if !Path::new(&d).exists() { let _ = std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&d); } let _ = std::fs::OpenOptions::new().append(true).create(true).mode(0o600).open(file(e.start)).and_then(|mut f| f.write_all(e.line().as_bytes())); }
fn days() -> Vec<String> { let mut v: Vec<String> = std::fs::read_dir(dir()).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.len() == 10 && n.bytes().all(|b| b.is_ascii_digit() || b == b'-')).collect(); v.sort(); v }
fn sweep(t: i64, keep: i64) { if keep <= 0 { return; } let first = file(midnight(t, keep)); let first = first.rsplit('/').next().unwrap(); for d in days() { if d.as_str() < first { let _ = std::fs::remove_file(format!("{}/{d}", dir())); } } }

/// A program from the Linux collection does not say which file it shows. It was started with it, or has it open.
fn opened(pid: i32, title: &str) -> Option<String> {
    if pid <= 1 { return None; } let ok = |p: &str| p.starts_with(&crate::config::home()) && p.rsplit('/').next().is_some_and(|n| n.len() > 2 && title.contains(n)) && Path::new(p).is_file();
    let c = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default(); let cwd = std::fs::read_link(format!("/proc/{pid}/cwd")).unwrap_or_default();
    c.split(|b| *b == 0).skip(1).map(|a| cwd.join(String::from_utf8_lossy(a).trim_start_matches("file://")).to_string_lossy().into_owned()).chain(std::fs::read_dir(format!("/proc/{pid}/fd")).into_iter().flatten().flatten().filter_map(|e| Some(std::fs::read_link(e.path()).ok()?.to_string_lossy().into_owned()))).find(|p| ok(p))
}
/// Firefox keeps a list of its open pages, for starting again after a crash. Private windows are not in it.
fn page(title: &str) -> Option<String> {
    let name = title.rsplit_once(" — ").map_or(title, |t| t.0).trim_end_matches(" — Mozilla Firefox").trim(); let dirs = [".mozilla/firefox", ".config/mozilla/firefox"].map(|d| format!("{}/{d}", crate::config::home()));
    let mut v: Vec<(std::time::SystemTime, std::path::PathBuf)> = dirs.iter().flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten()).filter_map(|e| { let p = e.path().join("sessionstore-backups/recovery.jsonlz4"); Some((p.metadata().ok()?.modified().ok()?, p)) }).collect(); v.sort(); let b = std::fs::read(&v.pop()?.1).ok()?;
    let j = J::parse(&String::from_utf8_lossy(&unpack(&b)?)).ok()?; let mut best = None;
    for w in j["windows"].arr() { for t in w["tabs"].arr() { for e in t["entries"].arr().iter().rev() { let u = e["url"].str(); if e["title"].str().trim() == name && (u.starts_with("http") || u.starts_with("file:///")) { best = best.max(Some((t["lastAccessed"].int(), u.to_string()))); } } } } best.map(|b| b.1)
}
/// Mozilla's file format: a mark, the length, and one LZ4 block.
fn unpack(b: &[u8]) -> Option<Vec<u8>> {
    let n = u32::from_le_bytes(b.strip_prefix(b"mozLz40\0")?.get(..4)?.try_into().ok()?) as usize; if n > 200 << 20 { return None; } let b = &b[12..]; let mut o: Vec<u8> = Vec::with_capacity(n); let mut i = 0;
    let more = |i: &mut usize, mut l: usize| -> Option<usize> { if l == 15 { loop { let x = *b.get(*i)?; *i += 1; l += x as usize; if x != 255 { break; } } } Some(l) };
    while i < b.len() {
        let t = b[i]; i += 1; let l = more(&mut i, (t >> 4) as usize)?; o.extend(b.get(i..i.checked_add(l)?)?); i += l; if i >= b.len() { break; }
        let d = u16::from_le_bytes([*b.get(i)?, *b.get(i + 1)?]) as usize; i += 2; let l = more(&mut i, (t & 15) as usize)? + 4; if d == 0 || d > o.len() || o.len() + l > n { return None; } for _ in 0..l { o.push(o[o.len() - d]); }
    } (o.len() == n).then_some(o)
}

// ---- searching ----

pub const DAYS: [&str; 7] = ["sunday", "monday", "tuesday", "wednesday", "thursday", "friday", "saturday"];
pub const MONTHS: [&str; 12] = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];
const FILL: &[&str] = &["the", "a", "an", "i", "i've", "had", "have", "has", "open", "opened", "on", "in", "at", "of", "was", "were", "is", "are", "what", "where", "that", "this", "those", "these", "my", "me", "show", "find", "which", "did", "do", "when", "saw", "see", "seen", "looked", "looking", "look", "read", "reading", "about", "with", "for", "from", "to", "it", "been", "using", "used", "use", "worked", "working", "file", "files", "thing", "one", "some", "last", "past", "during", "around", "and", "or", "up", "visited", "went", "watched", "watching", "wrote", "written", "you", "we", "be", "by", "search", "please", "all", "everything", "ago", "day", "days", "time", "app", "program", "window"];
#[derive(Debug, Default, PartialEq)]
pub struct Query { pub from: i64, pub to: i64, pub kind: &'static str, pub words: Vec<String>, /// What was understood about the time, to show it.
    pub when: String }
fn number(w: &str) -> Option<i64> { w.parse().ok().or_else(|| Some(match w { "a" | "an" | "one" => 1, "two" | "couple" => 2, "three" | "few" => 3, "four" => 4, "five" => 5, "six" => 6, "seven" => 7, "eight" => 8, "nine" => 9, "ten" => 10, _ => return None })) }
/// "the PDF I had open on Tuesday" → a kind of thing, a span of time, and the words that are left.
pub fn understand(q: &str, now: i64) -> Query {
    let w: Vec<String> = q.to_lowercase().split(|c: char| c.is_whitespace() || ",;?!\"“”".contains(c)).map(|w| w.trim_end_matches(['.', ':']).trim_end_matches("'s").trim_end_matches("’s").to_string()).filter(|w| !w.is_empty()).collect();
    let used: Vec<std::cell::Cell<bool>> = w.iter().map(|_| Default::default()).collect(); let day = 86400; let mut r = Query { to: i64::MAX, ..Default::default() }; let at = |i: usize| w.get(i).map_or("", |s| s.as_str()); let today = local(now); let mut span: Option<(i64, i64, String)> = None; let cap = |s: &str| { let mut c = s.chars(); c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + c.as_str()) };
    let whole = |back: i64, n: i64| (midnight(now, back), midnight(now, back - n)); let mut part: Option<(i64, i64, &str)> = None;
    for i in 0..w.len() {
        if used[i].get() { continue; } let last = i > 0 && ["last", "past", "previous"].contains(&at(i - 1)); let this = i > 0 && at(i - 1) == "this"; let mut take = |n: usize, s: (i64, i64), t: String| { for u in used.iter().skip(i).take(n) { u.set(true); } span = Some((s.0, s.1, t)); };
        if let Some(d) = DAYS.iter().position(|d| at(i) == *d || at(i).strip_suffix('s') == Some(*d) || (at(i).len() >= 3 && at(i).len() <= 5 && d.starts_with(at(i)) && !["sun", "sat"].contains(&at(i)) || at(i) == "sat" && i > 0 && ["on", "last"].contains(&at(i - 1)))) { let mut back = (today.tm_wday as i64 - d as i64).rem_euclid(7); if back == 0 && last { back = 7; } take(1, whole(back, 1), cap(DAYS[d])); continue; }
        match at(i) {
            "today" => take(1, whole(0, 1), "Today".into()), "yesterday" => take(1, whole(1, 1), "Yesterday".into()), "tonight" => { take(1, whole(0, 1), "Today".into()); part = Some((17, 24, "evening")); }
            "week" if last => take(1, (midnight(now, (today.tm_wday as i64 + 6) % 7 + 7), midnight(now, (today.tm_wday as i64 + 6) % 7)), "Last week".into()), "week" if this => take(1, (midnight(now, (today.tm_wday as i64 + 6) % 7), i64::MAX), "This week".into()),
            "weekend" => { let b = if today.tm_wday == 0 { 1 } else if today.tm_wday == 6 { 0 } else { today.tm_wday as i64 + 1 }; take(1, whole(b, 2), "The weekend".into()) }
            "month" if last || this => { let first = today.tm_mday as i64 - 1; let a = midnight(now, first); if this { take(1, (a, i64::MAX), "This month".into()) } else { let n = local(a - day / 2).tm_mday as i64; take(1, (midnight(now, first + n), a), "Last month".into()) } }
            "hour" if last => take(1, (now - 3600, i64::MAX), "The last hour".into()),
            "morning" => { used[i].set(true); part = Some((4, 12, "morning")); if this { span = Some({ let s = whole(0, 1); (s.0, s.1, "Today".into()) }); } } "noon" | "lunch" | "lunchtime" => { used[i].set(true); part = Some((11, 14, "noon")); } "afternoon" => { used[i].set(true); part = Some((12, 18, "afternoon")); if this { span = Some({ let s = whole(0, 1); (s.0, s.1, "Today".into()) }); } }
            "evening" => { used[i].set(true); part = Some((17, 24, "evening")); if this { span = Some({ let s = whole(0, 1); (s.0, s.1, "Today".into()) }); } } "night" => { used[i].set(true); part = Some((18, 28, "night")); if last { span = Some({ let s = whole(1, 1); (s.0, s.1, "Yesterday".into()) }); } }
            x => {
                // "3 days ago", "an hour ago", "a couple of weeks ago"
                if let Some(n) = number(x) { let j = i + 1 + (at(i + 1) == "couple" || at(i + 1) == "few") as usize; let n = if j > i + 1 { number(at(i + 1)).unwrap_or(n) } else { n }; let j = j + (at(j) == "of") as usize; let u = at(j).trim_end_matches('s'); if at(j + 1) == "ago" || last { let l = last && at(j + 1) != "ago"; let k = j + 1 - i + !l as usize; let t = if l { format!("The last {n} {u}s") } else { w[i..i + k].join(" ") }; match u { "minute" | "min" => take(k, (now - n * 60 - if l { 0 } else { 900 }, if l { i64::MAX } else { now - n * 60 + 900 }), cap(&t)), "hour" => take(k, (now - n * 3600 - if l { 0 } else { 2700 }, if l { i64::MAX } else { now - n * 3600 + 2700 }), cap(&t)), "day" => take(k, if l { (midnight(now, n), i64::MAX) } else { whole(n, 1) }, cap(&t)), "week" => take(k, if l { (midnight(now, n * 7), i64::MAX) } else { whole(n * 7 + 3, 7) }, cap(&t)), "month" => take(k, if l { (midnight(now, n * 30), i64::MAX) } else { whole(n * 30 + 15, 30) }, cap(&t)), _ => {} } if used[i].get() { continue; } } }
                // "March", "5 March", "March 5th", "the 5th"
                let num = |s: &str| s.trim_end_matches(|c: char| c.is_ascii_alphabetic()).parse::<i32>().ok().filter(|n| (1..=31).contains(n)); let nth = |s: &str| ["st", "nd", "rd", "th"].iter().any(|e| s.ends_with(e)) && num(s).is_some();
                let date = |y: i32, m: i32, d: i32| { let mut t = local(now); t.tm_year = y; t.tm_mon = m; t.tm_mday = d; t.tm_hour = 0; t.tm_min = 0; t.tm_sec = 0; t.tm_isdst = -1; unsafe { libc::mktime(&mut t) } };
                if let Some(m) = MONTHS.iter().position(|m| x == *m && (x != "may" || (i > 0 && (at(i - 1) == "in" || num(at(i - 1)).is_some())) || num(at(i + 1)).is_some()) || (x.len() == 3 && m.starts_with(x) && x != "may" && x != "mar") ) {
                    let y = if date(today.tm_year, m as i32, 1) > now { today.tm_year - 1 } else { today.tm_year }; let before = i > 0 && num(at(i - 1)).is_some() && !used[i - 1].get(); let d = if before { num(at(i - 1)) } else { num(at(i + 1)) };
                    match d { Some(d) => { let a = date(y, m as i32, d); let k = if before { 1 } else { 2 }; take(k, (a, date(y, m as i32, d + 1)), format!("{} {d}", cap(MONTHS[m]))); if before { used[i - 1].set(true); } } None => take(1, (date(y, m as i32, 1), date(y, m as i32 + 1, 1)), cap(MONTHS[m])) }
                } else if nth(x) && !MONTHS.iter().any(|m| at(i + 1).len() > 2 && m.starts_with(at(i + 1))) { let d = num(x).unwrap(); let m = if d > today.tm_mday { today.tm_mon - 1 } else { today.tm_mon }; let a = date(today.tm_year, m, d); take(1, (a, date(today.tm_year, m, d + 1)), format!("{} {d}", cap(MONTHS[local(a).tm_mon as usize]))) }
                // "at 3 pm", "around 15:30"
                else if i > 0 && ["at", "around", "about", "near"].contains(&at(i - 1)) || x.ends_with("am") || x.ends_with("pm") { let (n, pm) = if let Some(n) = x.strip_suffix("pm") { (n, true) } else { (x.strip_suffix("am").unwrap_or(x), at(i + 1) == "pm") }; let (h, m) = n.split_once(':').unwrap_or((n, "0")); if let (Ok(h), Ok(m)) = (h.parse::<i64>(), m.parse::<i64>()) { if h < 24 && m < 60 { let h = if pm && h < 12 { h + 12 } else { h }; used[i].set(true); if ["am", "pm"].contains(&at(i + 1)) { used[i + 1].set(true); } part = Some((h * 60 + m, -1, "")); } } }
            }
        }
    }
    let kind = |s: &str| match s { "pdf" | "pdfs" => "pdf", "picture" | "pictures" | "photo" | "photos" | "image" | "images" | "screenshot" | "screenshots" => "picture", "page" | "pages" | "website" | "websites" | "site" | "article" | "web" | "link" => "page", "document" | "documents" | "text" | "note" | "notes" => "text", "video" | "videos" => "video", "folder" | "folders" => "folder", _ => "" };
    for (i, x) in w.iter().enumerate() { if used[i].get() { continue; } let k = kind(x); if !k.is_empty() && r.kind.is_empty() { r.kind = k; continue; } if FILL.contains(&x.as_str()) || (x.len() < 2 && x.is_ascii()) { continue; } r.words.push(x.clone()); }
    if let (Some(p), None) = (part, &span) { let s = if p.1 < 0 || local(now).tm_hour as i64 >= p.0 { whole(0, 1) } else { whole(1, 1) }; span = Some((s.0, s.1, if s.0 == midnight(now, 0) { "Today".into() } else { "Yesterday".into() })); }
    if let Some((a, b, t)) = span { (r.from, r.to, r.when) = (a, b, t); if let Some((h0, h1, n)) = part { if h1 < 0 { (r.from, r.to) = (a + h0 * 60 - 2700, a + h0 * 60 + 2700); r.when += &format!(" around {}:{:02}", h0 / 60, h0 % 60); } else { (r.from, r.to) = (a + h0 * 3600, a + h1 * 3600); r.when += &format!(", {n}"); } } } r
}
fn is(e: &Entry, kind: &str) -> bool {
    let s = format!("{} {}", e.title, e.at).to_lowercase(); let ext = |v: &[&str]| v.iter().any(|x| s.contains(x));
    match kind { "pdf" => ext(&[".pdf"]), "picture" => e.app == "viewer" || ext(&[".png", ".jpg", ".jpeg", ".gif", ".webp", ".svg"]), "page" => e.at.starts_with("http") || e.app.contains("firefox"), "text" => e.app == "editor" || ext(&[".txt", ".md", ".doc", ".odt", ".rtf"]), "video" => ext(&[".mp4", ".mkv", ".webm", "youtube", "vimeo", "netflix"]), "folder" => e.app == "files", _ => true }
}
fn fits(hay: &str, w: &str) -> bool { if hay.contains(w) { return true; } let stem = ["ing", "ed", "es", "s"].iter().find_map(|e| w.strip_suffix(e)).filter(|s| s.len() > 3); stem.is_some_and(|s| hay.contains(s)) }
/// The entries that fit best, newest first. What was in front several times on one day is one entry with all its time.
pub fn search(q: &Query, most: usize) -> Vec<(Entry, i64)> {
    let mut v: Vec<(usize, Entry, i64)> = vec![]; let (lo, hi) = (file(q.from.max(0)), if q.to == i64::MAX { "~".to_string() } else { file(q.to) }); let name = |p: &str| p.rsplit('/').next().unwrap_or("").to_string(); let (lo, hi) = (if q.from <= 0 { String::new() } else { name(&lo) }, name(&hi));
    for d in days().into_iter().rev() {
        if d < lo || d > hi { continue; } let first = v.len(); let mut seen: std::collections::HashMap<(String, String, String), usize> = Default::default();
        for e in std::fs::read_to_string(format!("{}/{d}", dir())).unwrap_or_default().lines().filter_map(Entry::read) {
            if e.end < q.from || e.start >= q.to || !is(&e, q.kind) { continue; } let hay = format!("{} {} {} {}", e.title, e.at, e.name, e.app).to_lowercase(); let n = q.words.iter().filter(|w| fits(&hay, w)).count(); if n == 0 && !q.words.is_empty() { continue; }
            let t = e.end - e.start; let k = (e.app.clone(), e.title.clone(), e.at.clone()); if let Some(i) = seen.get(&k) { let o = &mut v[*i]; o.1.end = o.1.end.max(e.end); o.1.start = o.1.start.min(e.start); o.2 += t; } else { seen.insert(k, v.len()); v.push((n, e, t)); }
        } v[first..].sort_by_key(|x| -x.1.end); if q.words.is_empty() && v.len() > most * 2 { break; }
    }
    // what fits every word comes alone, if there is any
    let top = v.iter().map(|x| x.0).max().unwrap_or(0); v.retain(|x| x.0 == top); v.sort_by_key(|x| -x.1.end); v.truncate(most); v.into_iter().map(|x| (x.1, x.2)).collect()
}
/// Forget what happened since then, or one entry of a day.
pub fn forget(from: i64, one: Option<&Entry>) {
    for d in days() { let p = format!("{}/{d}", dir()); let s = std::fs::read_to_string(&p).unwrap_or_default(); let keep: String = s.lines().filter(|l| Entry::read(l).is_some_and(|e| match one { Some(o) => !(e.app == o.app && e.title == o.title && e.at == o.at && e.start >= o.start && e.end <= o.end), None => e.end < from })).map(|l| format!("{l}\n")).collect(); if keep.is_empty() { let _ = std::fs::remove_file(&p); } else if keep.len() != s.len() { let t = format!("{p}.new"); let _ = std::fs::write(&t, keep).and_then(|_| std::fs::set_permissions(&t, std::os::unix::fs::PermissionsExt::from_mode(0o600))).and_then(|_| std::fs::rename(&t, &p)); } }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn plain_words() {
        let mut t = local(1_772_000_000); t.tm_year = 126; t.tm_mon = 2; t.tm_mday = 12; t.tm_hour = 15; t.tm_min = 0; t.tm_sec = 0; t.tm_isdst = -1; let now = unsafe { libc::mktime(&mut t) }; // a Thursday in March
        let u = |q: &str| understand(q, now); let back = |t: i64| (midnight(now, 0) - t) / 86400;
        let q = u("the PDF I had open on Tuesday"); assert_eq!((q.kind, q.words.len(), back(q.from), back(q.to), q.when.as_str()), ("pdf", 0, 2, 1, "Tuesday"));
        let q = u("website about sourdough bread yesterday morning"); assert_eq!((q.kind, q.words, back(q.from - 4 * 3600), q.to - q.from), ("page", vec!["sourdough".to_string(), "bread".into()], 1, 8 * 3600));
        let q = u("what did I do 3 days ago"); assert_eq!((q.words.len(), back(q.from)), (0, 3)); let q = u("budget last week"); assert_eq!((q.words, back(q.from), back(q.to)), (vec!["budget".to_string()], 10, 3));
        let q = u("tax notes from march 5th"); assert_eq!((q.kind, q.words, local(q.from).tm_mday, local(q.from).tm_mon), ("text", vec!["tax".to_string()], 5, 2)); let q = u("recipe in december"); assert_eq!((local(q.from).tm_mon, local(q.from).tm_year, local(q.to).tm_mon), (11, 125, 0));
        let q = u("an hour ago"); assert!(q.from < now - 3600 && q.to > now - 3600 && q.words.is_empty()); let q = u("around 3 pm yesterday"); assert_eq!((back(q.from - 14 * 3600 - 900), q.words.len()), (1, 0)); let q = u("invoice"); assert_eq!((q.from, q.to, q.when.as_str()), (0, i64::MAX, "")); assert_eq!(u("may contract").words, ["may", "contract"]);
    }
    #[test]
    fn firefox_list() { // "abcabcabcabc" and a tail, as LZ4 writes it
        let mut b = b"mozLz40\0".to_vec(); b.extend(17u32.to_le_bytes()); b.extend([0x35, b'a', b'b', b'c', 3, 0, 0x50, b'h', b'e', b'l', b'l', b'o']); assert_eq!(unpack(&b).unwrap(), b"abcabcabcabchello"); assert!(unpack(&b[..14]).is_none());
    }
    #[test]
    fn writes_and_finds() {
        let d = std::env::temp_dir().join(format!("tl-{}", std::process::id())); std::fs::create_dir_all(&d).unwrap(); std::env::set_var("MERIDIAN_AGENTS", &d); let t = now(); let e = |s: i64, app: &str, title: &str, at: &str| Entry { start: t - s, end: t - s + 60, app: app.into(), name: app.into(), title: title.into(), at: at.into() };
        for x in [e(200000, "firefox-esr", "Sourdough basics — Mozilla Firefox", "https://bread.example/a"), e(500, "firefox-esr", "rent.pdf — Mozilla Firefox", "file:///home/user/rent.pdf"), e(300, "editor", "notes.md", "/home/user/notes.md"), e(200, "editor", "notes.md", "/home/user/notes.md")] { add(&x); }
        let f = |q: &str| search(&understand(q, t), 50).into_iter().map(|x| (x.0.title, x.1)).collect::<Vec<_>>(); assert_eq!(f("pdf")[0].0, "rent.pdf — Mozilla Firefox"); assert_eq!(f("notes.md"), [("notes.md".to_string(), 120)]); assert_eq!(f("sourdough page").len(), 1); assert!(f("sourdough today").is_empty()); assert_eq!(f("").len(), 3); assert!(private("Bank — Mozilla Firefox Private Browsing"));
        let x = search(&understand("rent", t), 1).remove(0).0; forget(0, Some(&x)); assert!(f("rent").is_empty()); forget(t - 1000, None); assert_eq!(f("").len(), 1); forget(0, None); assert!(days().is_empty()); let _ = std::fs::remove_dir_all(&d);
    }
}
