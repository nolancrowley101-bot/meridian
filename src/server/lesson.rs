//! Teaching by showing: while a lesson runs, the desktop writes down what the user does, in words: which window, which
//! button, what was typed, and which files are different afterwards. Passwords in Meridian's own apps are left out. It
//! all stays in one folder on this computer until the user has looked it over and hands it to an agent.
use super::shell::BAR;
use super::*;
use crate::gfx::icons::icon;
use std::sync::{Arc, Mutex};
use crate::jo;
use crate::json::J;
use std::path::Path;

const HINT: &str = "Now show how it is done"; const MOST: usize = 300; const PICS: usize = 16;
pub fn dir() -> String { format!("{}/lesson", crate::agent::service::root()) }

/// What is in the home folder: number, time of change, size, and whether it is a folder.
type Tree = HashMap<String, (u64, i64, u64, bool)>;
#[derive(Default)]
pub struct Lesson { steps: Vec<J>, typed: String, hidden: bool, at: Sid, pub paused: bool, pics: usize, files: Arc<Mutex<Option<Tree>>>, last: Option<Instant>, hot: usize }

fn scan(d: &str, depth: u32, out: &mut Tree) {
    use std::os::unix::fs::MetadataExt; if depth > 9 { return; }
    for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
        let n = e.file_name(); let n = n.to_string_lossy(); if n.starts_with('.') || out.len() > 40_000 { continue; } let Ok(m) = std::fs::symlink_metadata(e.path()) else { continue }; let p = e.path().to_string_lossy().into_owned();
        out.insert(p.clone(), (m.ino(), m.mtime() * 1000 + m.mtime_nsec() / 1_000_000, m.size(), m.is_dir())); if m.is_dir() && n != "node_modules" { scan(&p, depth + 1, out); }
    }
}
/// What is different, in words. A file that kept its number was moved, not deleted and made again.
fn compare(a: &Tree, b: &Tree, home: &str) -> Vec<String> {
    let short = |p: &str| p.strip_prefix(home).unwrap_or(p).trim_start_matches('/').to_string(); let mut v = vec![]; let gone: HashMap<u64, &String> = a.iter().filter(|(p, _)| !b.contains_key(*p)).map(|(p, m)| (m.0, p)).collect(); let mut moved = std::collections::HashSet::new();
    let mut n: Vec<_> = b.iter().collect(); n.sort_by_key(|x| x.0);
    for (p, m) in n { match a.get(p) { None => if let Some(o) = gone.get(&m.0) { moved.insert(m.0); let up = |p: &str| p.rsplit_once('/').map_or(String::new(), |x| x.0.to_string()); if !gone.values().any(|g| **g == up(o)) { v.push(format!("Moved or renamed: {} to {}", short(o), short(p))); } } else { v.push(format!("New {}: {}", if m.3 { "folder" } else { "file" }, short(p))); }, Some(o) => if !m.3 && (o.1 != m.1 || o.2 != m.2) { v.push(format!("Changed file: {}", short(p))); } } }
    let lost: std::collections::HashSet<&str> = gone.values().map(|p| p.as_str()).collect(); let mut d: Vec<_> = gone.iter().filter(|(i, p)| !moved.contains(*i) && !p.rsplit_once('/').is_some_and(|u| lost.contains(u.0))).map(|x| short(x.1)).collect(); d.sort(); v.extend(d.into_iter().map(|p| format!("Deleted: {p}"))); let k = v.len(); if k > 60 { v.truncate(60); v.push(format!("and {} more", k - 60)); } v
}

/// A window with a place for a password in it. What is typed there is never written down, whichever field it goes to:
/// which one has the keyboard is only known a moment later.
fn secret(about: &str) -> bool { about.lines().any(|l| l.starts_with("password")) }

impl Srv {
    /// Apps describe their buttons and fields while a lesson runs, so that it can name what was clicked.
    fn describing(&mut self, on: bool) { if !on { for w in &mut self.wins { w.about.clear(); } } let v: Vec<u32> = self.clients.keys().copied().collect(); for c in v { for o in self.objs_of(c, |o| matches!(o, Obj::Shell)) { self.send(c, o, 3, a().u(on as u32)); } } }
    pub fn teach(&mut self, what: &str) {
        if std::env::var_os("MERIDIAN_ROOM").is_some() || self.locked() { return; } let on = self.sh.lesson.is_some();
        match what {
            "" | "start" if !on => {
                let d = dir(); let _ = std::fs::remove_dir_all(&d); if let Err(e) = std::os::unix::fs::DirBuilderExt::mode(std::fs::DirBuilder::new().recursive(true), 0o700).create(&d) { return self.notify("That cannot be recorded", &e.to_string()); }
                let l = Lesson::default(); let f = l.files.clone(); std::thread::spawn(move || { let mut t = Tree::new(); scan(&crate::config::home(), 0, &mut t); *f.lock().unwrap() = Some(t); });
                self.sh.lesson = Some(l); self.describing(true); if let Some(s) = self.active().filter(|w| w.app == "agents").map(|w| w.sid) { self.minimize(s); } self.notify(HINT, "Do the task once, the way you always do. Press Done at the top when you are finished.");
            }
            "pause" => { self.write_typed(false); if let Some(l) = &mut self.sh.lesson { l.paused = !l.paused; } }
            "cancel" if on => { self.sh.lesson = None; self.describing(false); let _ = std::fs::remove_dir_all(dir()); }
            "" | "done" if on => {
                self.write_typed(false); let l = self.sh.lesson.take().unwrap(); self.describing(false); let w = self.todo();
                // looking through the files again can take a moment
                std::thread::spawn(move || { let mut t = Tree::new(); let h = crate::config::home(); scan(&h, 0, &mut t); let f = match l.files.lock().unwrap().as_ref() { Some(o) => compare(o, &t, &h), None => vec![] }; let j = jo! {"steps": l.steps, "files": f.into_iter().map(J::from).collect::<Vec<J>>()}; let _ = std::fs::write(format!("{}/lesson.json", dir()), j.to_string()); w("launch agents lesson".into()); });
            }
            _ => {}
        }
        if self.sh.lesson.is_none() { self.untoast(HINT); } self.damage_all();
    }
    fn step(&mut self, kind: &str, text: String, pic: Option<usize>, w: Option<Sid>) {
        let place = w.and_then(|s| self.win(s)).map(|w| { let n = self.sh.apps.iter().find(|a| a.id == w.app).map_or(w.app.as_str(), |a| a.name.as_str()); if !w.doc.is_empty() { format!("{n}, {}", w.doc) } else if w.title.is_empty() || w.title == n { n.to_string() } else { format!("{n}, “{}”", w.title) } }).unwrap_or_default();
        let Some(l) = &mut self.sh.lesson else { return }; if l.paused || l.steps.len() >= MOST { return; }
        // a click on a menu's entry and what it sets off are one step
        if kind == "open" && l.last.is_some_and(|t| t.elapsed() < Duration::from_millis(60)) { return; } if kind == "choose" { l.last = Some(Instant::now()); }
        if let Some(p) = l.steps.last_mut() { if p["text"].str() == text && p["in"].str() == place && pic.is_none() { let n = p["times"].int().max(1) + 1; p.set("times", n); return; } }
        let mut j = jo! {"k": kind, "text": text, "in": place}; if let Some(p) = pic { j.set("pic", p); } l.steps.push(j); if let Some(r) = self.lesson_bar().map(|b| b.0) { self.damage_r(r.inset(-8.0)); }
    }
    pub fn lesson_did(&mut self, c: &str, r: &str) {
        if self.sh.lesson.is_none() { return; } let r = r.trim(); let (a, arg) = r.split_once(' ').unwrap_or((r, "")); let name = |s: &Srv, a: &str| s.sh.apps.iter().find(|x| x.id == a).map_or(a.to_string(), |x| x.name.clone());
        let t = match c { "launch" | "start" if a == "agents" || a.is_empty() => return, "launch" | "start" => if arg.is_empty() { format!("Opened {}", name(self, a)) } else { format!("Opened {} in {}", arg.replace(&format!("{}/", crate::config::home()), ""), name(self, a)) }, "page" => format!("Opened the page {r}"), "exec" => format!("Ran {r}"), "set" | "toggle" => format!("Changed a setting: {r}"), "layout" => format!("Changed the desktop's layout to {r}"), _ => return };
        self.write_typed(false); self.step("open", t, None, None);
    }
    /// The mouse went down. Name what is under it before anything changes.
    pub fn lesson_click(&mut self, b: u32, dbl: bool) {
        if self.sh.lesson.as_ref().is_none_or(|l| l.paused) || self.locked() { return; } self.write_typed(false); if let Some(t) = self.shell_word() { return self.step("choose", format!("Chose “{t}” from the menu"), None, None); } if self.shell_busy() { return; }
        let verb = if b == 0x111 { "Right-clicked" } else if dbl { "Double-clicked" } else { "Clicked" }; let Some((s, btn, title)) = self.frame_at().map(|w| (w.sid, self.win_button(w), w.deco == Deco::Server && my_in_title(w, self.my))) else { return };
        if let Some(k) = btn { let what = ["Closed", "Minimized", "Enlarged"].get(k).unwrap_or(&"Opened the menu of"); return self.step("window", format!("{what} the window"), None, Some(s)); } if title { return; } let w = self.win(s).unwrap(); let (x, y) = (self.mx - w.r.x, self.my - w.r.y); let (wr, about) = (w.r, w.about.clone());
        if about.is_empty() {
            // a program from elsewhere cannot say what is where, so a picture has to
            let r = self.cv.device(wr).and(&self.cv.full()); let n = self.sh.lesson.as_ref().unwrap().pics + 1; let pic = (n <= PICS && !r.empty()).then_some(n);
            if let Some(n) = pic { self.sh.lesson.as_mut().unwrap().pics = n; let (cw, ch) = (r.x1 - r.x0, r.y1 - r.y0); let px: Vec<u32> = (r.y0..r.y1).flat_map(|y| self.cv.px[(y * self.cv.w + r.x0) as usize..(y * self.cv.w + r.x1) as usize].iter().copied()).collect(); let k = self.scale; std::thread::spawn(move || {
                let i = image::shrink(&px, cw, ch, 1100, 800); let f = i.w as f32 / cw as f32; let mut c = Canvas::new(i.w, i.h, 1.0); c.px = i.px; let (x, y) = (x * k * f, y * k * f); c.stroke_rrect(rect(x - 16.0, y - 16.0, 32.0, 32.0), 16.0, 4.0, rgb(0xff3b30)); c.rrect(rect(8.0, 8.0, 40.0, 30.0), 8.0, rgb(0xff3b30)); c.text_in(rect(8.0, 8.0, 40.0, 30.0), Align::Center, 18.0, Weight::Bold, rgb(0xffffff), &n.to_string()); let _ = std::fs::write(format!("{}/{n}.png", dir()), image::encode_png(c.w, c.h, &c.px)); }); }
            return self.step("click", format!("{verb} at {:.0}% from the left and {:.0}% from the top{}", x / wr.w * 100.0, y / wr.h * 100.0, pic.map_or(String::new(), |n| format!(" (picture {n})"))), pic, Some(s));
        }
        let mut hit: Option<(f32, String, String)> = None;
        for l in about.lines() { let p: Vec<&str> = l.split('\t').collect(); let [k, t, cx, cy, cw, ch] = p[..] else { continue }; let n = |s: &str| s.parse::<f32>().unwrap_or(0.0); let (cx, cy, cw, ch) = (n(cx), n(cy), n(cw), n(ch)); let r = if k == "text" { rect(cx - 4.0, cy - ch / 2.0, cw, ch) } else { rect(cx - cw / 2.0, cy - ch / 2.0, cw, ch) }; let size = cw * ch * if k == "text" { 1000.0 } else { 1.0 }; if r.contains(x, y) && hit.as_ref().is_none_or(|h| size < h.0) { hit = Some((size, k.split(',').next().unwrap_or(k).into(), t.into())); } }
        let Some((_, k, t)) = hit else { return }; let t: String = t.split('\u{23ce}').next().unwrap_or("").chars().take(120).collect(); let t = t.trim(); if t.is_empty() && k == "text" { return; }
        if dbl { let l = self.sh.lesson.as_mut().unwrap(); if l.steps.last().is_some_and(|x| x["text"].str().starts_with("Clicked") && x["text"].str().contains(&format!("“{t}”"))) { l.steps.pop(); } }
        self.step("click", if ["field", "password", "area"].contains(&k.as_str()) { format!("{verb} into the {}", if k == "area" { "text" } else { "field" }) } else if t.is_empty() { format!("{verb} a {k}") } else { format!("{verb} the {k} “{t}”") }, None, Some(s));
    }
    /// A key goes to an app: letters become words, shortcuts are named by what they do there.
    pub fn lesson_key(&mut self, k: u32) {
        let Some(l) = self.sh.lesson.as_ref() else { return }; if l.paused { return; } let Some(s) = self.kb_focus else { return }; if l.at != s { self.write_typed(false); self.sh.lesson.as_mut().unwrap().at = s; } let Some(w) = self.win(s) else { return };
        if secret(&w.about) { self.sh.lesson.as_mut().unwrap().hidden = true; } let Some(w) = self.win(s) else { return };
        let special = self.mods & (keys::CTRL | keys::ALT | keys::SUPER) != 0; let c = keys::ch(k, self.mods | if self.caps { keys::LOCK } else { 0 }).filter(|_| !special);
        if let Some(c) = c { let l = self.sh.lesson.as_mut().unwrap(); if l.typed.len() < 4000 { l.typed.push(c); } return; }
        match k {
            keys::BACKSPACE if !special => { if self.sh.lesson.as_mut().unwrap().typed.pop().is_none() { self.step("key", "Pressed Backspace".into(), None, Some(s)); } } keys::ENTER | keys::KPENTER if !special => { if self.sh.lesson.as_ref().unwrap().typed.is_empty() { self.step("key", "Pressed Enter".into(), None, Some(s)); } else { self.write_typed(true); } }
            _ => { let ch = keys::chord(k, self.mods); let what = w.menus.iter().flat_map(|m| m.items.iter().map(move |i| (m, i))).find(|(_, i)| i.key == ch && !i.cmd.is_empty()).map(|(m, i)| format!("Chose “{}” ({}) in the menu {}", i.label, keys::pretty(&ch), m.title)); self.write_typed(false); self.step("key", what.unwrap_or_else(|| format!("Pressed {}", keys::pretty(&ch))), None, Some(s)); }
        }
    }
    fn write_typed(&mut self, enter: bool) {
        let Some(l) = &mut self.sh.lesson else { return }; let t = std::mem::take(&mut l.typed); let hide = std::mem::take(&mut l.hidden); let s = l.at; if t.is_empty() { return; }
        if hide || self.win(s).is_none_or(|w| secret(&w.about)) { return self.step("type", "Typed something (not written down, because there is a password field)".into(), None, Some(s)); } let open = self.win(s).is_some_and(|w| w.about.is_empty());
        self.step("type", format!("Typed “{t}”{}", if enter { " and pressed Enter" } else { "" }), None, Some(s)); if open { if let Some(j) = self.sh.lesson.as_mut().and_then(|l| l.steps.last_mut()) { j.set("check", true); } }
    }
    /// The sign that a lesson is running, with its buttons. It sits in the middle of the menu bar.
    pub fn lesson_bar(&self) -> Option<(Rect, [(Rect, &'static str, &'static str); 3])> {
        let l = self.sh.lesson.as_ref()?; let w = 336.0; let r = rect(((self.lw - w) / 2.0).round(), if self.has_bar() { ((BAR - 26.0) / 2.0).round() } else { 8.0 }, w, 26.0); let b = |x: f32, w: f32| rect(r.right() - x, r.y + 3.0, w, 20.0);
        Some((r, [(b(168.0, 58.0), if l.paused { "Go On" } else { "Pause" }, "teach pause"), (b(107.0, 50.0), "Done", "teach done"), (b(54.0, 50.0), "Cancel", "teach cancel")]))
    }
    pub fn lesson_press(&mut self) -> bool { let Some((r, b)) = self.lesson_bar() else { return false }; if self.locked() || !r.contains(self.mx, self.my) { return false; } if let Some(c) = b.iter().find(|b| b.0.contains(self.mx, self.my)).map(|b| b.2) { self.command(c); } true }
    pub fn lesson_hover(&mut self) -> bool { let Some((r, b)) = self.lesson_bar() else { return false }; let h = b.iter().position(|b| b.0.contains(self.mx, self.my)).map_or(0, |i| i + 1); let l = self.sh.lesson.as_mut().unwrap(); if l.hot != h { l.hot = h; self.damage_r(r); } r.contains(self.mx, self.my) }
    pub fn draw_lesson(&self, cv: &mut Canvas) {
        let (Some((r, b)), Some(l)) = (self.lesson_bar(), self.sh.lesson.as_ref()) else { return }; let t = &self.th; let red = rgb(0xe5484d); cv.rrect(r, 13.0, if l.paused { if t.dark { rgb(0x3a3d46) } else { rgb(0xdfe1e7) } } else { red }); let c = if l.paused { t.text } else { rgb(0xffffff) };
        if l.paused { icon(cv, "eye-off", r.x + 16.0, r.cy(), 15.0, c); } else { cv.circle(r.x + 16.0, r.cy(), 4.5, c); } let n = l.steps.len(); cv.text_in(rect(r.x + 28.0, r.y, 140.0, r.h), Align::Left, 13.0, Weight::Medium, c, &if l.paused { "Not watching".to_string() } else { format!("Watching · {n} step{}", if n == 1 { "" } else { "s" }) });
        for (i, (q, s, _)) in b.iter().enumerate() { cv.rrect(*q, 10.0, alpha(if l.paused && !t.dark { rgb(0x000000) } else { rgb(0xffffff) }, if l.hot == i + 1 { 0.34 } else { 0.18 })); cv.text_in(*q, Align::Center, 12.5, Weight::Medium, c, s); }
    }
}

// ---- what the agent service makes of it ----

/// Put the pictures together, four on a sheet, since only a few can go along with a message.
pub fn sheets(d: &str) -> Vec<Vec<u8>> {
    let v: Vec<Image> = (1..=PICS).filter_map(|n| image::load(&format!("{d}/{n}.png"))).collect(); let many = v.len() > 4; let each = if many { 4 } else { 1 };
    v.chunks(each).take(4).map(|c| { if !many { return image::encode_png(c[0].w, c[0].h, &c[0].px); } let (w, h) = (1568, 1140); let mut o = Canvas::new(w, h, 1.0); o.clear(rgb(0x202020)); for (i, p) in c.iter().enumerate() { let q = image::shrink(&p.px, p.w, p.h, 780, 566); o.blit(&q.px, q.w, q.h, (i as i32 % 2) * 786 + 1, (i as i32 / 2) * 571 + 1, 0.0, 1.0, true); } image::encode_png(w, h, &o.px) }).collect()
}
pub fn there() -> bool { Path::new(&format!("{}/lesson.json", dir())).exists() }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sees_what_changed() {
        let t = |v: &[(&str, u64, i64, bool)]| v.iter().map(|x| (format!("/h/{}", x.0), (x.1, x.2, 1, x.3))).collect::<Tree>();
        let a = t(&[("a.txt", 1, 1, false), ("b.txt", 2, 1, false), ("D", 3, 1, true), ("D/x", 4, 1, false), ("same", 5, 1, false)]); let b = t(&[("a.txt", 1, 9, false), ("E", 3, 1, true), ("E/x", 4, 1, false), ("same", 5, 1, false), ("new", 8, 1, false)]);
        assert_eq!(compare(&a, &b, "/h"), ["Moved or renamed: D to E", "Changed file: a.txt", "New file: new", "Deleted: b.txt"]);
    }
}
