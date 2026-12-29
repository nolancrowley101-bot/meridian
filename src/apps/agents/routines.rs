//! The pages for jobs that are done again and again: the list of routines, writing or changing one, and looking over what
//! was recorded while the user showed how something is done.
use super::*;

const EVERY: [(&str, &str); 5] = [("none", "Only when I start it"), ("hour", "Every hour"), ("day", "Every day"), ("weekdays", "Monday to Friday"), ("week", "Every week")];
const DAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];

#[derive(Clone, Default)]
pub struct Edit { pub id: String, name: String, text: String, every: usize, at: String, day: usize, on: bool, sure: bool }
impl Edit {
    pub fn new() -> Edit { Edit { at: "09:00".into(), on: true, ..Default::default() } }
    fn of(j: &J) -> Edit { let w = &j["when"]; Edit { id: j["id"].str().into(), name: j["name"].str().into(), text: j["text"].str().into(), every: EVERY.iter().position(|e| e.0 == w["every"].str()).unwrap_or(0), at: w["at"].str().into(), day: (w["day"].int().clamp(1, 7) - 1) as usize, on: j["on"].on(), sure: false } }
    fn json(&self) -> J { jo! {"id": &self.id, "name": &self.name, "text": &self.text, "on": self.on, "when": jo!{"every": EVERY[self.every].0, "at": &self.at, "day": self.day as i64 + 1}} }
}
/// A coming time the way people say it.
fn soon(t: i64) -> String { let (a, b) = (crate::timeline::local(unsafe { libc::time(std::ptr::null_mut()) }), crate::timeline::local(t)); let at = format!("{:02}:{:02}", b.tm_hour, b.tm_min); match b.tm_yday - a.tm_yday { 0 => format!("today at {at}"), 1 => format!("tomorrow at {at}"), _ => format!("{} at {at}", DAYS[((b.tm_wday + 6) % 7) as usize]) } }

impl Agents {
    pub fn load_routines(&self) { self.send(jo! {"op": "routines"}, |s, r| match r { Ok(j) => s.routines = Some(j["routines"].arr().to_vec()), Err(e) => s.err = e }); }
    pub fn show_routines(&mut self) { self.select(""); self.page = Page::Routines; self.load_routines(); }
    fn bar(&self, ui: &mut Ui, b: Rect, title: &str) -> f32 { let t = ui.t.clone(); ui.cv.text_in(rect(b.x + 22.0, 0.0, (b.w - 300.0).max(80.0), HEADER), Align::Left, 15.0, Weight::Bold, t.text, title); ui.cv.fill(rect(b.x, HEADER - 1.0, b.w, 1.0), t.line); ui.w - ui.insets().1 - 14.0 }
    pub fn routines(&mut self, ui: &mut Ui, b: Rect) {
        let t = ui.t.clone(); let right = self.bar(ui, b, "Routines"); if ui.btn(rect(right - 150.0, 7.0, 150.0, 30.0), "Teach by Showing", Kind::Primary) { ui.command("teach start"); } if ui.btn(rect(right - 248.0, 7.0, 90.0, 30.0), "Write One", Kind::Plain) { self.page = Page::Edit(Edit::new()); self.net = None; self.mode = None; self.files.clear(); ui.focus_field("rname", None); return; }
        let list = self.sh.get().routines.clone(); let Some(v) = list else { return }; let w = (b.w - 56.0).min(760.0); let x = (b.x + (b.w - w) / 2.0).round();
        if v.is_empty() {
            let y = b.y + b.h * 0.5 - 130.0; icon(&mut ui.cv, "restart", b.cx(), y, 40.0, t.faint); ui.cv.text_in(rect(b.x, y + 34.0, b.w, 26.0), Align::Center, 17.0, Weight::Bold, t.text, "Jobs your agent does for you, again and again");
            for (i, l) in font::wrap("Press Teach by Showing and do the job once yourself. Your agent watches the steps, works out what you meant, and can do it from then on: when you press Run, or at a time you choose.", 13.5, Weight::Regular, 480.0).iter().enumerate() { ui.cv.text_in(rect(b.x, y + 68.0 + i as f32 * 20.0, b.w, 20.0), Align::Center, 13.5, Weight::Regular, t.dim, l); } return;
        }
        let mut s = self.scroll; let total = v.len() as f32 * 74.0 + 30.0; let (old, top) = ui.scroll(b, &mut s, total); let mut open = None;
        for (i, r) in v.iter().enumerate() {
            let q = rect(x, top + 18.0 + i as f32 * 74.0, w, 64.0); if q.bottom() < b.y || q.y > b.bottom() { continue; } let id = r["id"].str(); let run = rect(q.right() - 84.0, q.y + 16.0, 70.0, 32.0); let h = ui.hit(hash(id), rect(q.x, q.y, q.w - 92.0, q.h), true); ui.kind("routine", r["name"].str()); ui.cv.rrect(q, 12.0, if h.hot { t.hover } else { t.card }); ui.cv.stroke_rrect(q, 12.0, 1.0, t.line); icon(&mut ui.cv, if r["when"]["every"].str() == "none" { "forward" } else { "clock" }, q.x + 26.0, q.cy(), 20.0, t.accent);
            ui.cv.text_in(rect(q.x + 50.0, q.y + 10.0, q.w - 150.0, 22.0), Align::Left, 14.5, Weight::Bold, t.text, r["name"].str()); let mut sub = r["words"].str().to_string(); if !r["on"].on() && r["when"]["every"].str() != "none" { sub += ", paused"; } else if r["next"].int() > 0 { sub += &format!(" · next {}", soon(r["next"].int())); } if r["last"]["at"].int() > 0 { sub += &format!(" · last run {}", when(r["last"]["at"].int())); } ui.cv.text_in(rect(q.x + 50.0, q.y + 33.0, q.w - 150.0, 20.0), Align::Left, 12.5, Weight::Regular, t.dim, &sub);
            if h.focused { ui.ring(q, 12.0); } if h.clicked { open = Some(r.clone()); } if ui.btn(run, "Run", Kind::Plain) { self.send(jo! {"op": "routine_run", "id": id}, |s, r| match r { Ok(j) => s.go = j["id"].str().into(), Err(e) => s.err = e }); }
        }
        ui.end_scroll(b, &s, total, old); self.scroll = s;
        if let Some(r) = open { self.files = r["files"].str().into(); if self.files.starts_with('/') { self.folder = self.files.clone(); } self.net = Some(r["net"].on()); self.mode = MODES.iter().position(|m| m.0 == r["mode"].str()); self.scroll = Scroll::default(); self.page = Page::Edit(Edit::of(&r)); ui.again = true; }
    }
    pub fn edit(&mut self, ui: &mut Ui, b: Rect, mut e: Edit) {
        let t = ui.t.clone(); let right = self.bar(ui, b, if e.id.is_empty() { "New routine" } else { "Routine" }); let w = (b.w - 56.0).min(700.0); let x = (b.x + (b.w - w) / 2.0).round(); let mut y = b.y + 18.0; let lab = |ui: &mut Ui, x: f32, y: f32, l: &str| { let c = ui.t.dim; ui.text(x + 2.0, y, 12.0, Weight::Medium, c, l); };
        lab(ui, x, y, "Name"); ui.field(rect(x, y + 20.0, w, 34.0), "rname", &mut e.name, "Such as Tidy Downloads", false); y += 68.0; let h = (b.h - 356.0).clamp(90.0, 420.0);
        lab(ui, x, y, "What the agent should do"); ui.area(rect(x, y + 20.0, w, h), "rtext", &mut e.text, "Write it so that somebody who was not there can follow it: what to do, where things are, and how to tell that it worked."); y += h + 34.0;
        lab(ui, x, y, "When it runs"); let names = EVERY.map(|e| e.1.to_string()); ui.select(rect(x, y + 20.0, 210.0, 32.0), "revery", &names, &mut e.every); let mut cx = x + 220.0; if e.every == 4 { ui.select(rect(cx, y + 20.0, 140.0, 32.0), "rday", &DAYS.map(String::from), &mut e.day); cx += 150.0; }
        if e.every > 0 { ui.field(rect(cx, y + 20.0, 74.0, 32.0), "rat", &mut e.at, "09:00", false); if e.every == 1 { ui.dim(rect(cx + 84.0, y + 20.0, 240.0, 32.0), "Only the minutes count."); } ui.dim(rect(x + w - 130.0, y + 20.0, 80.0, 32.0), "Switched on"); ui.toggle(x + w - 42.0, y + 24.0, "ron", &mut e.on); } y += 70.0; self.options(ui, x, y, w); y += 66.0;
        ui.dim(rect(x, y, w - 20.0, 20.0), if e.every > 0 { "It also runs when you are away. Questions wait for you, here and on your phone." } else { "Changes to your files wait for you to look at them, as with every task." });
        let ok = !e.name.trim().is_empty() && !e.text.trim().is_empty(); let mut back = false; if ui.btn(rect(right - 70.0, 7.0, 70.0, 30.0), "Save", if ok { Kind::Primary } else { Kind::Plain }) && ok { let mut j = e.json(); j.set("files", self.files.as_str()); j.set("net", self.net.unwrap_or(ui.cfg.on("agent.net"))); j.set("mode", MODES[self.mode.unwrap_or(1)].0); self.send(jo! {"op": "routine_save", "routine": j}, |s, r| match r { Ok(_) => s.go = "\0\0routines".into(), Err(e) => s.err = e }); }
        if ui.btn(rect(right - 154.0, 7.0, 76.0, 30.0), "Cancel", Kind::Plain) { back = true; }
        if !e.id.is_empty() && ui.btn(rect(right - 254.0, 7.0, 92.0, 30.0), if e.sure { "Delete Now" } else { "Delete…" }, if e.sure { Kind::Danger } else { Kind::Plain }) { if e.sure { self.send(jo! {"op": "routine_delete", "id": &e.id}, |s, r| match r { Ok(_) => s.go = "\0\0routines".into(), Err(e) => s.err = e }); } e.sure = true; }
        let _ = t; if back { self.files.clear(); self.net = None; self.mode = None; self.show_routines(); ui.again = true; } else { self.page = Page::Edit(e); }
    }
    pub fn load_lesson(&mut self) { self.select(""); self.page = Page::Lesson(String::new(), true); self.sh.get().lesson = None; self.send(jo! {"op": "lesson"}, |s, r| match r { Ok(j) => s.lesson = Some(j), Err(e) => { s.err = e; s.go = "\0\0routines".into(); } }); }
    /// What was recorded, line by line, before any of it goes to an agent.
    pub fn lesson(&mut self, ui: &mut Ui, b: Rect, mut note: String, mut pics: bool) {
        let t = ui.t.clone(); let right = self.bar(ui, b, "What you showed"); let Some(j) = self.sh.get().lesson.clone() else { self.page = Page::Lesson(note, pics); return }; let (steps, files) = (j["steps"].arr().to_vec(), j["files"].arr().to_vec()); let n = j["pics"].int(); let w = (b.w - 56.0).min(760.0); let x = (b.x + (b.w - w) / 2.0).round(); let mut drop = None;
        let foot = 116.0 + if n > 0 { 34.0 } else { 0.0 }; let l = rect(b.x, b.y, b.w, b.h - foot); let mut rows: Vec<(f32, u8, usize)> = vec![]; let mut y = 48.0; let mut place = ""; for (i, s) in steps.iter().enumerate() { let p = s["in"].str(); if p != place && !p.is_empty() { rows.push((y, 0, i)); y += 28.0; } place = p; rows.push((y, 1, i)); y += 34.0; } if !files.is_empty() { rows.push((y, 2, 0)); y += 34.0; for i in 0..files.len() { rows.push((y, 3, i)); y += 26.0; } } let total = y + 14.0;
        let mut s = self.scroll; let (old, top) = ui.scroll(l, &mut s, total); ui.cv.text_in(rect(x, top + 12.0, w, 24.0), Align::Left, 13.0, Weight::Regular, t.dim, "Nothing has been sent yet. Take out what your agent should not see, passwords above all.");
        for (dy, k, i) in rows { let q = rect(x, top + dy, w, 32.0); if q.bottom() < l.y || q.y > l.bottom() { continue; } match k {
            0 => ui.cv.text_in(rect(q.x + 2.0, q.y + 4.0, q.w, 22.0), Align::Left, 12.5, Weight::Medium, t.dim, &steps[i]["in"].str().replace(&format!("{}/", crate::config::home()), "")),
            1 => { let r = &steps[i]; let check = r["check"].on(); ui.cv.rrect(q, 8.0, if check { alpha(t.danger, 0.10) } else { t.card }); let ic = match r["k"].str() { "type" => "keyboard", "key" => "keyboard", "open" => "window", "window" => "windows", "choose" => "list", _ => "tile" }; icon(&mut ui.cv, if check { "warning" } else { ic }, q.x + 18.0, q.cy(), 15.0, if check { t.danger } else { t.accent }); let times = r["times"].int(); let tx = format!("{}{}", r["text"].str(), if times > 1 { format!(" ({times} times)") } else { String::new() }); ui.cv.text_in(rect(q.x + 36.0, q.y, q.w - 76.0 - if check { 170.0 } else { 0.0 }, q.h), Align::Left, 13.5, Weight::Regular, t.text, &tx); if check { ui.cv.text_in(rect(q.right() - 214.0, q.y, 172.0, q.h), Align::Right, 12.0, Weight::Regular, t.dim, "Is there a password in it?"); } if ui.icon_btn(rect(q.right() - 32.0, q.y + 3.0, 26.0, 26.0), "close", false, true) { drop = Some(i); } }
            2 => { ui.text(q.x + 2.0, q.y + 12.0, 12.5, Weight::Medium, t.dim, "Different in your files afterwards"); } _ => ui.cv.text_in(rect(q.x + 14.0, q.y, q.w - 14.0, 24.0), Align::Left, 13.0, Weight::Regular, t.text, files[i].str()) } }
        if steps.is_empty() && files.is_empty() { ui.cv.text_in(rect(l.x, l.y + 100.0, l.w, 24.0), Align::Center, 14.0, Weight::Regular, t.dim, "Nothing was recorded."); } ui.end_scroll(l, &s, total, old); self.scroll = s; ui.cv.fill(rect(b.x, l.bottom(), b.w, 1.0), t.line); let mut y = l.bottom() + 12.0;
        if n > 0 { ui.toggle(x, y, "lpics", &mut pics); ui.cv.text_in(rect(x + 54.0, y, w - 54.0, 24.0), Align::Left, 13.0, Weight::Regular, t.text, &format!("Send the {n} picture{} of windows that were clicked, too", if n == 1 { "" } else { "s" })); y += 34.0; }
        ui.area(rect(x, y, w, 88.0), "lnote", &mut note, "What is it for, and what should be different each time? (You can leave this empty.)"); let some = !steps.is_empty() || !files.is_empty(); let busy = self.sh.get().busy;
        if ui.btn(rect(right - 128.0, 7.0, 128.0, 30.0), if busy { "Handing Over…" } else { "Make a Routine" }, if some { Kind::Primary } else { Kind::Plain }) && some && !busy { self.sh.get().busy = true; let q = jo! {"op": "learn", "text": &note, "steps": steps.clone(), "files": files.clone(), "pics": pics && n > 0}; self.send(q, |s, r| { s.busy = false; match r { Ok(j) => { s.go = j["id"].str().into(); s.lesson = None; } Err(e) => s.err = e } }); }
        if ui.btn(rect(right - 248.0, 7.0, 112.0, 30.0), "Throw Away", Kind::Plain) { self.tell(jo! {"op": "lesson", "drop": true}); self.show_routines(); ui.again = true; return; }
        if let Some(i) = drop { let mut v = steps; v.remove(i); if let Some(j) = &mut self.sh.get().lesson { j.set("steps", v); } ui.again = true; } self.page = Page::Lesson(note, pics);
    }
}
