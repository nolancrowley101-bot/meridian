//! File manager.
use super::size;
use crate::client::ui::{Scroll, HEADER};
use crate::client::{App, Kind, Ui};
use crate::config::home;
use crate::gfx::icons::icon;
use crate::gfx::*;
use crate::json::J;
use crate::keys;
use super::hardware::{status, Later};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path as P, PathBuf};
use std::sync::{Arc, Mutex};

#[derive(Clone)]
struct Ent { name: String, dir: bool, size: u64, time: i64, link: bool }
enum Dlg { None, Name { old: Option<String>, v: String, err: String }, Delete(Vec<String>, bool), Info(String), Say(String), Unlock { id: String, name: String, pw: String, err: String } }
pub struct Files { dir: PathBuf, past: Vec<PathBuf>, next: Vec<PathBuf>, ents: Vec<Ent>, stamp: Option<std::time::SystemTime>, sel: BTreeSet<String>, scroll: Scroll, grid: bool, q: String, search: bool, sort: usize, hidden: bool, dlg: Dlg, clip: Option<(Vec<PathBuf>, bool)>, busy: Arc<Mutex<Option<String>>>, err: String, at: (f32, f32), last: String, drives: J, late: Later }

const DRIVES: &str = "/run/drives";
fn trash() -> PathBuf { P::new(&home()).join(".Trash") }
/// A name not yet taken in `d`: "a.txt", "a 2.txt", "a 3.txt"...
fn free(d: &P, n: &str) -> PathBuf { let p = d.join(n); if fs::symlink_metadata(&p).is_err() { return p; } let (s, e) = match n.rfind('.') { Some(i) if i > 0 => n.split_at(i), _ => (n, "") }; (2..).map(|i| d.join(format!("{s} {i}{e}"))).find(|p| fs::symlink_metadata(p).is_err()).unwrap() }
fn copy(a: &P, b: &P) -> std::io::Result<()> {
    let m = fs::symlink_metadata(a)?;
    if m.is_symlink() { std::os::unix::fs::symlink(fs::read_link(a)?, b) } else if m.is_dir() { fs::create_dir(b)?; for e in fs::read_dir(a)? { let e = e?; copy(&e.path(), &b.join(e.file_name()))?; } Ok(()) } else { fs::copy(a, b).map(|_| ()) }
}
fn mv(a: &P, b: &P) -> std::io::Result<()> { match fs::rename(a, b) { Err(e) if e.raw_os_error() == Some(libc::EXDEV) => { if let Some(d) = a.parent() { if unsafe { libc::access(crate::init::c(&d.to_string_lossy()).as_ptr(), libc::W_OK) } != 0 { return Err(std::io::Error::last_os_error()); } } copy(a, b)?; if fs::symlink_metadata(a)?.is_dir() { fs::remove_dir_all(a) } else { fs::remove_file(a) } } r => r } }
fn to_trash(p: &P) -> std::io::Result<()> { let t = trash(); fs::create_dir_all(t.join(".origin"))?; let d = free(&t, &p.file_name().unwrap().to_string_lossy()); fs::write(t.join(".origin").join(d.file_name().unwrap()), p.to_string_lossy().as_bytes())?; mv(p, &d) }
fn ago(t: i64) -> String { unsafe { let mut m: libc::tm = std::mem::zeroed(); libc::localtime_r(&t, &mut m); let mut b = [0u8; 40]; let n = libc::strftime(b.as_mut_ptr() as _, 40, b"%e %b %Y, %H:%M\0".as_ptr() as _, &m); String::from_utf8_lossy(&b[..n]).trim().into() } }
fn kind(e: &Ent) -> (&'static str, &'static str) { if e.dir { return ("folder", "Folder"); } match e.name.rsplit('.').next().unwrap_or("").to_lowercase().as_str() { "png" => ("image", "PNG image"), "jpg" | "jpeg" | "gif" | "webp" => ("image", "Image"), "txt" | "md" => ("text", "Text"), "conf" | "toml" | "json" | "yaml" | "yml" | "ini" => ("settings", "Settings file"), "sh" => ("terminal", "Shell script"), "rs" | "c" | "h" | "py" | "js" | "ts" | "html" | "css" | "go" => ("text", "Source code"), _ => ("file", "File") } }

impl Files {
    pub fn new(a: &str) -> Files {
        let d = if a.starts_with("drive:") { P::new(&home()).into() } else if a == "trash" { let _ = fs::create_dir_all(trash()); trash() } else if a.is_empty() { P::new(&home()).into() } else { let p = PathBuf::from(a); if p.is_dir() { p } else { p.parent().map_or("/".into(), |p| p.into()) } };
        let mut f = Files { dir: d, past: vec![], next: vec![], ents: vec![], stamp: None, sel: BTreeSet::new(), scroll: Scroll::default(), grid: true, q: String::new(), search: false, sort: 0, hidden: false, dlg: Dlg::None, clip: None, busy: Arc::new(Mutex::new(None)), err: String::new(), at: (0.0, 0.0), last: String::new(), drives: status("drives"), late: Later::default() }; f.load(); if let Some(d) = a.strip_prefix("drive:").and_then(|i| f.drives.arr().iter().find(|d| d["id"].str() == i).cloned()) { f.drive(&d); } f
    }
    fn load(&mut self) {
        use std::os::unix::fs::MetadataExt; self.stamp = fs::metadata(&self.dir).and_then(|m| m.modified()).ok(); self.ents.clear();
        match fs::read_dir(&self.dir) { Ok(d) => { self.err.clear(); for e in d.flatten() { let name = e.file_name().to_string_lossy().into_owned(); if name.starts_with('.') && !self.hidden { continue; } let l = e.file_type().is_ok_and(|t| t.is_symlink()); if let Ok(m) = fs::metadata(e.path()).or_else(|_| e.metadata()) { self.ents.push(Ent { name, dir: m.is_dir(), size: m.len(), time: m.mtime(), link: l }); } } } Err(e) => self.err = if e.kind() == std::io::ErrorKind::PermissionDenied { "You do not have permission to open this folder.".into() } else { "This folder is no longer there.".into() } }
        let s = self.sort; self.ents.sort_by(|a, b| b.dir.cmp(&a.dir).then_with(|| match s { 1 => b.time.cmp(&a.time), 2 => b.size.cmp(&a.size), _ => std::cmp::Ordering::Equal }).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))); let n: BTreeSet<&String> = self.ents.iter().map(|e| &e.name).collect(); self.sel.retain(|s| n.contains(s));
    }
    /// Show a drive; one that is closed is opened first, and an encrypted one asks for its password.
    fn drive(&mut self, d: &J) { if !d["at"].str().is_empty() { self.go(d["at"].str().into()); } else if d["locked"].on() { self.dlg = Dlg::Unlock { id: d["id"].str().into(), name: d["name"].str().into(), pw: String::new(), err: String::new() }; } else { self.late.go("open", format!("drive open {}", d["id"].str())); } }
    fn go(&mut self, d: PathBuf) { if d != self.dir { self.past.push(std::mem::replace(&mut self.dir, d)); self.next.clear(); self.fresh(); } }
    fn fresh(&mut self) { self.sel.clear(); self.q.clear(); self.search = false; self.scroll = Scroll::default(); self.load(); }
    fn open(&mut self, n: &str, ui: &mut Ui) { let p = self.dir.join(n); if p.is_dir() { self.go(p) } else { ui.command(&format!("open {}", p.display())) } }
    fn paths(&self) -> Vec<PathBuf> { self.sel.iter().map(|s| self.dir.join(s)).collect() }
    fn work(&mut self, what: &str, f: impl FnOnce() -> std::io::Result<()> + Send + 'static) { let b = self.busy.clone(); if b.lock().unwrap().is_some() { return; } *b.lock().unwrap() = Some(what.into()); std::thread::spawn(move || { let r = f(); *b.lock().unwrap() = r.err().map(|e| format!("!{e}")); }); }
    fn paste(&mut self) {
        let Some((v, cut)) = self.clip.clone() else { return }; let d = self.dir.clone();
        if v.iter().any(|p| d.starts_with(p) && p.is_dir()) { self.err = "A folder cannot be placed inside itself.".into(); return; } if cut { self.clip = None; }
        self.work(if cut { "Moving…" } else { "Copying…" }, move || { for p in v { if cut && p.parent() == Some(&d) { continue; } let t = free(&d, &p.file_name().unwrap().to_string_lossy()); if cut { mv(&p, &t)? } else { copy(&p, &t)? } } Ok(()) });
    }
    fn in_trash(&self) -> bool { self.dir.starts_with(trash()) }
    fn delete(&mut self) { if self.sel.is_empty() { return; } if self.in_trash() { self.dlg = Dlg::Delete(self.sel.iter().cloned().collect(), false); } else { let v = self.paths(); self.work("Moving to Trash…", move || { for p in v { to_trash(&p)?; } Ok(()) }); } }
    fn act(&mut self, a: &str, ui: &mut Ui) {
        match a {
            "Open" => { if let Some(n) = self.sel.iter().next().cloned() { self.open(&n, ui) } } "Open in Terminal" | "terminal" => ui.command(&format!("launch terminal cd '{}'", self.dir.display().to_string().replace('\'', "'\\''"))),
            "Give to an Agent…" => if !self.sel.is_empty() && !self.in_trash() { let h = crate::config::home(); let d = self.dir.strip_prefix(&h).unwrap_or(&self.dir).to_string_lossy().to_string(); let v: Vec<String> = self.sel.iter().take(12).map(|n| if d.is_empty() { n.clone() } else { format!("{d}/{n}") }).collect(); ui.command(&format!("launch agents about {}", v.join(", "))); },
            "Send to Phone" => if !self.sel.is_empty() && !self.in_trash() { let v: Vec<crate::json::J> = self.paths().iter().map(|p| crate::json::J::from(p.to_string_lossy().into_owned())).collect(); std::thread::spawn(move || {
                let (t, b) = match crate::agent::ask(crate::jo! {"op": "web_send", "paths": v}) { Ok(j) if j["phones"].int() == 0 => ("Connect a phone first".into(), "Settings, under Phone, shows how. The file then waits there for you.".to_string()), Ok(_) => ("Sent to your phone".to_string(), "It is on the agent website, under Files.".to_string()), Err(e) => ("That did not work".into(), e) }; let _ = crate::client::desktop(&format!("notify {t}|{b}"), ""); }); },
            "New Folder" => { self.dlg = Dlg::Name { old: None, v: "New Folder".into(), err: String::new() }; ui.focus_field("fname", Some(10)); } "Rename…" => if self.sel.len() == 1 { let n = self.sel.iter().next().unwrap().clone(); let l = n.rfind('.').filter(|i| *i > 0).unwrap_or(n.len()); let k = n[..l].chars().count(); self.dlg = Dlg::Name { old: Some(n.clone()), v: n, err: String::new() }; ui.focus_field("fname", Some(k)); },
            "Copy" => if !self.sel.is_empty() { self.clip = Some((self.paths(), false)) }, "Cut" => if !self.sel.is_empty() { self.clip = Some((self.paths(), true)) }, "Paste" => self.paste(), "Move to Trash" | "Delete Forever…" => self.delete(), "Get Info" => if let Some(n) = self.sel.iter().next() { self.dlg = Dlg::Info(n.clone()) },
            "Set as Wallpaper" => if let Some(p) = self.paths().first() { ui.command(&format!("set wallpaper {}", p.display())) },
            "Put Back" => { let v = self.paths(); self.work("Restoring…", move || { for p in v { let n = p.file_name().unwrap().to_owned(); let o = trash().join(".origin").join(&n); let to = PathBuf::from(fs::read_to_string(&o)?); let d = to.parent().unwrap(); fs::create_dir_all(d)?; mv(&p, &free(d, &to.file_name().unwrap().to_string_lossy()))?; let _ = fs::remove_file(o); } Ok(()) }) }
            "Empty Trash…" => self.dlg = Dlg::Delete(vec![], true), "all" => self.sel = self.ents.iter().map(|e| e.name.clone()).collect(), "hidden" => { self.hidden = !self.hidden; self.load() } "win" => ui.command(&format!("launch files {}", self.dir.display())), "find" => { self.search = true; ui.focus_field("find", None) }
            "up" => if let Some(p) = self.dir.parent().filter(|p| *p != P::new(DRIVES)).map(|p| p.to_path_buf()) { self.go(p) }, "back" => if let Some(p) = self.past.pop() { self.next.push(std::mem::replace(&mut self.dir, p)); self.fresh() }, "fwd" => if let Some(p) = self.next.pop() { self.past.push(std::mem::replace(&mut self.dir, p)); self.fresh() }, "home" => self.go(home().into()), "grid" => self.grid = true, "list" => self.grid = false, "s0" | "s1" | "s2" => { self.sort = a[1..].parse().unwrap(); self.load() } _ => {}
        }
    }
}
impl App for Files {
    fn doc(&self) -> String { self.dir.to_string_lossy().into_owned() }
    fn title(&self) -> String { if self.dir == trash() { "Trash".into() } else if self.dir == P::new(&home()) { "Home".into() } else { self.dir.file_name().map_or("Computer".into(), |n| n.to_string_lossy().into_owned()) } }
    fn menus(&self) -> String { let t = |b| if b { "✓" } else { "" }; format!("File\n\tNew Window|ctrl+n|win\n\tNew Folder|ctrl+shift+n|New Folder\n\t-\n\tOpen||Open\n\tGive to an Agent…||Give to an Agent…\n\tSend to Phone||Send to Phone\n\tRename…|f2|Rename…\n\tGet Info|ctrl+i|Get Info\n\t-\n\tMove to Trash|delete|Move to Trash\nEdit\n\tCut|ctrl+x|Cut\n\tCopy|ctrl+c|Copy\n\tPaste|ctrl+v|Paste\n\tSelect All|ctrl+a|all\n\t-\n\tFind|ctrl+f|find\nView\n\t{}Icons|ctrl+1|grid\n\t{}List|ctrl+2|list\n\t-\n\t{}Sort by Name||s0\n\t{}Sort by Date||s1\n\t{}Sort by Size||s2\n\t-\n\t{}Show Hidden Files|ctrl+h|hidden\nGo\n\tBack|alt+left|back\n\tForward|alt+right|fwd\n\tEnclosing Folder|alt+up|up\n\tHome|alt+home|home\n\t-\n\tOpen in Terminal||terminal\n", t(self.grid), t(!self.grid), t(self.sort == 0), t(self.sort == 1), t(self.sort == 2), t(self.hidden)) }
    fn menu(&mut self, id: &str, ui: &mut Ui) { if matches!(self.dlg, Dlg::None) && !(self.search && ui.focus.is_some() && ["Cut", "Copy", "Paste", "all", "Move to Trash"].contains(&id)) { self.act(id, ui) } }
    fn frame(&mut self, ui: &mut Ui) {
        ui.after(1500); let ds = status("drives"); if ds != self.drives { self.drives = ds; if let Ok(p) = self.dir.strip_prefix(DRIVES) { let root = P::new(DRIVES).join(p.iter().next().unwrap_or_default()); if !self.drives.arr().iter().any(|d| P::new(d["at"].str()) == root) && !root.join(".").exists() { self.go(home().into()); } } }
        match self.late.done() { Some((t, Ok(p))) if t == "open" => { self.dlg = Dlg::None; self.go(p.into()); } Some((t, Ok(_))) if t == "eject" => self.drives = status("drives"), Some((_, Err(m))) => match &mut self.dlg { Dlg::Unlock { err, pw, .. } => { *err = m; pw.clear(); } _ => self.dlg = Dlg::Say(m) }, _ => {} }
        let b = self.busy.lock().unwrap().clone();
        match b { Some(e) if e.starts_with('!') => { self.err = format!("That could not be finished: {}", &e[1..]); *self.busy.lock().unwrap() = None; self.load() } Some(_) => { ui.after(120); } None => if fs::metadata(&self.dir).and_then(|m| m.modified()).ok() != self.stamp { self.load() } }
        let t = ui.t.clone(); let modal = !matches!(self.dlg, Dlg::None); ui.block(modal); let (l, r) = ui.insets(); let sw = 190.0f32.max(l + 60.0);
        let side = rect(0.0, 0.0, sw, ui.h); ui.cv.fill(side, t.side); ui.cv.fill(rect(sw - 1.0, 0.0, 1.0, ui.h), t.line); let h = PathBuf::from(home());
        ui.text(18.0, 54.0, 12.0, Weight::Bold, t.faint, "Places"); let mut y = 74.0;
        for (n, i, p) in [("Home", "home", h.clone()), ("Documents", "documents", h.join("Documents")), ("Downloads", "download", h.join("Downloads")), ("Pictures", "image", h.join("Pictures")), ("Projects", "folder", h.join("Projects")), ("Trash", "trash", trash())] { if n != "Trash" && !p.exists() { continue; } if ui.nav(rect(8.0, y, sw - 17.0, 30.0), i, n, self.dir == p) { let _ = fs::create_dir_all(&p); self.go(p); } y += 32.0; }
        y += 14.0; ui.text(18.0, y, 12.0, Weight::Bold, t.faint, "Devices"); y += 20.0; if ui.nav(rect(8.0, y, sw - 17.0, 30.0), "drive", "Computer", self.dir == P::new("/")) { self.go("/".into()); }
        for (i, d) in self.drives.clone().arr().iter().enumerate() {
            y += 32.0; let open = !d["at"].str().is_empty(); let out = open && (d["outside"].on() || d["kind"].str() == "luks"); let z = "\u{200b}".repeat(i + 1); let q = rect(8.0, y, sw - 17.0 - if out { 28.0 } else { 0.0 }, 30.0);
            if ui.nav(q, if d["locked"].on() { "lock" } else { "drive" }, &format!("{}{z}", d["name"].str()), open && self.dir.starts_with(d["at"].str())) { self.drive(d); }
            if out && ui.icon_btn(rect(q.right() + 1.0, y + 1.0, 28.0, 28.0), "eject", false, !self.late.busy()) { if self.dir.starts_with(d["at"].str()) { self.go(home().into()); } self.late.go("eject", format!("drive eject {}", d["id"].str())); }
        }
        // toolbar
        let mut x = sw + 10.0; for (i, on, a) in [("back", !self.past.is_empty(), "back"), ("forward", !self.next.is_empty(), "fwd"), ("up", self.dir.parent().is_some_and(|p| p != P::new(DRIVES)), "up")] { if ui.icon_btn(rect(x, 8.0, 28.0, 28.0), i, false, on) { self.act(a, ui); } x += 32.0; }
        let mut rx = ui.w - r - 38.0; if ui.icon_btn(rect(rx, 8.0, 28.0, 28.0), "list", !self.grid, true) { self.grid = false; } rx -= 32.0; if ui.icon_btn(rect(rx, 8.0, 28.0, 28.0), "grid", self.grid, true) { self.grid = true; } rx -= 32.0; if ui.icon_btn(rect(rx, 8.0, 28.0, 28.0), "folder-plus", false, true) { self.act("New Folder", ui); } rx -= 8.0;
        if self.search { rx -= 180.0; ui.field(rect(rx, 8.0, 176.0, 28.0), "find", &mut self.q, "Filter this folder", false); if ui.key(keys::ESC) { self.search = false; self.q.clear(); ui.focus = None; } } else { rx -= 28.0; if ui.icon_btn(rect(rx, 8.0, 28.0, 28.0), "search", false, true) { self.act("find", ui); } }
        // breadcrumbs, shortened from the left when space is tight
        x += 8.0; let mut c: Vec<(String, PathBuf)> = vec![]; let mut d = self.dir.clone(); loop { let n = if d == h { "Home".into() } else if d == trash() { "Trash".into() } else { d.file_name().map_or("Computer".into(), |n| n.to_string_lossy().into_owned()) }; let stop = d == h || d == trash() || d.parent() == Some(P::new(DRIVES)); c.insert(0, (n, d.clone())); if stop || !d.pop() { break; } }
        while c.len() > 1 && c.iter().map(|c| font::width(&c.0, 14.0, Weight::Medium) + 24.0).sum::<f32>() > rx - x { c.remove(0); }
        for (i, (n, p)) in c.iter().enumerate() { let last = i + 1 == c.len(); let w = (font::width(n, 14.0, if last { Weight::Bold } else { Weight::Medium }) + 12.0).min((rx - x).max(20.0)); let q = rect(x, 9.0, w, 26.0); if !last { let hh = ui.hit(2000 + i as u64, q, false); if hh.hot { ui.cv.rrect(q, 6.0, t.hover); } if hh.clicked { self.go(p.clone()); } } ui.cv.text_in(q, Align::Center, 14.0, if last { Weight::Bold } else { Weight::Medium }, if last { t.text } else { t.dim }, n); x += w; if !last { icon(&mut ui.cv, "forward", x + 6.0, 22.0, 10.0, t.faint); x += 12.0; } }
        ui.header(rect(0.0, 0.0, ui.w, HEADER)); ui.cv.fill(rect(sw, HEADER - 1.0, ui.w - sw, 1.0), t.line);
        // contents
        let foot = 28.0; let body = rect(sw, HEADER, ui.w - sw, ui.h - HEADER - foot); let ql = self.q.to_lowercase(); let v: Vec<Ent> = self.ents.iter().filter(|e| ql.is_empty() || e.name.to_lowercase().contains(&ql)).cloned().collect();
        let cols = if self.grid { ((body.w - 24.0) / 112.0).floor().max(1.0) as usize } else { 1 }; let cw = if self.grid { (body.w - 24.0) / cols as f32 } else { body.w }; let rh = if self.grid { 112.0 } else { 34.0 }; let headh = if self.grid { 12.0 } else { 34.0 }; let total = v.len().div_ceil(cols) as f32 * rh + headh + 12.0;
        let cur = v.iter().position(|e| e.name == self.last);
        if ui.live() && !(self.search && ui.focus.is_some()) {
            let n = v.len(); let mut go = None;
            for k in std::mem::take(&mut ui.keys) { match k.code { keys::ENTER => go = Some(()), keys::BACKSPACE => self.act("up", ui), keys::ESC => self.sel.clear(),
                keys::DOWN | keys::UP | keys::LEFT | keys::RIGHT if n > 0 => { let i = match cur { None => 0, Some(i) => match k.code { keys::DOWN => if i + cols < n { i + cols } else { i }, keys::UP => i.checked_sub(cols).unwrap_or(i), keys::LEFT => i.saturating_sub(1), _ => (i + 1).min(n - 1) } }; if k.mods & keys::SHIFT == 0 { self.sel.clear(); } self.last = v[i].name.clone(); self.sel.insert(self.last.clone()); let iy = headh + (i / cols) as f32 * rh; self.scroll.y = self.scroll.y.min(iy - 8.0).max(iy + rh + 8.0 - body.h); }
                _ => if let Some(c) = k.ch.filter(|c| k.mods & (keys::CTRL | keys::ALT) == 0 && c.is_alphanumeric()) { if let Some(e) = v.iter().find(|e| e.name.to_lowercase().starts_with(c.to_ascii_lowercase())) { self.sel.clear(); self.last = e.name.clone(); self.sel.insert(e.name.clone()); } } } }
            if go.is_some() { for n in self.sel.clone() { self.open(&n, ui); if self.sel.is_empty() { break; } } }
        }
        let mut s = self.scroll; let (old, top) = ui.scroll(body, &mut s, total); let mut hitany = false; let mut open = None; let ctx = crate::client::ui::hash("ctx");
        if !self.grid { let hy = body.y; let w = body.w; for (i, (n, x, wd)) in [("Name", 48.0, 200.0), ("Changed", w - 330.0, 150.0), ("Size", w - 170.0, 70.0), ("Kind", w - 92.0, 80.0)].iter().enumerate() { if i > 0 && w < 520.0 { break; } ui.cv.text_in(rect(sw + x, hy + top - body.y, *wd, 32.0), Align::Left, 12.0, Weight::Medium, t.faint, n); } }
        for (i, e) in v.iter().enumerate() {
            let q = rect(sw + if self.grid { 12.0 + (i % cols) as f32 * cw } else { 8.0 }, top + headh + (i / cols) as f32 * rh, if self.grid { cw } else { cw - 20.0 }, rh); if q.bottom() < body.y || q.y > body.bottom() { continue; }
            let on = self.sel.contains(&e.name); let hh = ui.hit(crate::client::ui::hash(&e.name), if self.grid { rect(q.x + 4.0, q.y + 2.0, q.w - 8.0, q.h - 6.0) } else { q }, false);
            if hh.hot { hitany = true; if ui.pressed { let ctrl = ui.mods & keys::CTRL != 0; if ui.mods & keys::SHIFT != 0 { if let Some(c) = cur { for z in &v[c.min(i)..=c.max(i)] { self.sel.insert(z.name.clone()); } } } else if ctrl { if !self.sel.remove(&e.name) { self.sel.insert(e.name.clone()); } } else { self.sel.clear(); self.sel.insert(e.name.clone()); } self.last = e.name.clone(); if ui.dbl { open = Some(e.name.clone()); } }
                if ui.rpressed { if !on { self.sel.clear(); self.sel.insert(e.name.clone()); } self.at = ui.mouse; let mut m: Vec<&str> = if self.in_trash() { vec!["Put Back", "Delete Forever…"] } else { vec!["Open", "Give to an Agent…", "Send to Phone", "-", "Cut", "Copy", "Rename…", "Get Info", "-", "Move to Trash"] }; if e.name.to_lowercase().ends_with(".png") && !self.in_trash() { m.insert(1, "Set as Wallpaper"); } ui.menu(ctx, m.iter().map(|s| s.to_string()).collect(), ui.mouse.0, ui.mouse.1, 0.0, None); } }
            let on = self.sel.contains(&e.name); let (ic, kd) = kind(e); let cut = self.clip.as_ref().is_some_and(|(v, c)| *c && v.contains(&self.dir.join(&e.name))); let op = if cut || e.name.starts_with('.') { 0.5 } else { 1.0 };
            if self.grid {
                let ib = rect(q.cx() - 34.0, q.y + 6.0, 68.0, 62.0); if on { ui.cv.rrect(ib, 10.0, t.press); } else if hh.hot { ui.cv.rrect(ib, 10.0, t.hover); }
                if e.dir { folder(ui, rect(q.cx() - 25.0, q.y + 14.0, 50.0, 44.0), op) } else { page(ui, rect(q.cx() - 19.0, q.y + 12.0, 38.0, 48.0), ic, op) }
                let ls = two(&e.name, q.w - 14.0); for (k, s) in ls.iter().enumerate() { let w = font::width(s, 12.5, Weight::Medium); let lr = rect(q.cx() - w / 2.0 - 5.0, q.y + 71.0 + k as f32 * 17.0, w + 10.0, 17.0); if on { ui.cv.rrect(lr, 5.0, t.accent); } ui.cv.text_in(lr.inset(-4.0), Align::Center, 12.5, Weight::Medium, alpha(if on { t.on_accent } else { t.text }, op), s); }
            } else {
                if on { ui.cv.rrect(q.inset(1.0), 7.0, t.accent); } else if hh.hot { ui.cv.rrect(q.inset(1.0), 7.0, t.hover); } let (c, d) = if on { (t.on_accent, alpha(t.on_accent, 0.85)) } else { (alpha(t.text, op), t.dim) };
                icon(&mut ui.cv, ic, q.x + 20.0, q.cy(), 19.0, if on { c } else if e.dir { t.accent } else { t.dim }); let wide = body.w >= 520.0; ui.cv.text_in(rect(q.x + 40.0, q.y, if wide { body.w - 390.0 } else { q.w - 50.0 }, q.h), Align::Left, 13.5, Weight::Medium, c, &e.name);
                if wide { let w = body.w; ui.cv.text_in(rect(sw + w - 330.0, q.y, 150.0, q.h), Align::Left, 13.0, Weight::Regular, d, &ago(e.time)); ui.cv.text_in(rect(sw + w - 170.0, q.y, 74.0, q.h), Align::Left, 13.0, Weight::Regular, d, &if e.dir { "–".into() } else { size(e.size) }); ui.cv.text_in(rect(sw + w - 92.0, q.y, 74.0, q.h), Align::Left, 13.0, Weight::Regular, d, kd); }
            }
        }
        ui.end_scroll(body, &s, total, old); self.scroll = s;
        if ui.over(body) && !hitany { if ui.pressed { self.sel.clear(); ui.focus = None; } if ui.rpressed { self.sel.clear(); let m: Vec<&str> = if self.in_trash() { vec!["Empty Trash…"] } else { vec!["New Folder", "Paste", "-", "Open in Terminal"] }; ui.menu(ctx, m.iter().map(|s| s.to_string()).collect(), ui.mouse.0, ui.mouse.1, 0.0, None); } }
        if v.is_empty() { let m = if !self.err.is_empty() { self.err.as_str() } else if !ql.is_empty() { "Nothing here matches your filter" } else if self.in_trash() { "Trash is empty" } else { "This folder is empty" }; icon(&mut ui.cv, if self.in_trash() { "trash" } else { "folder" }, body.cx(), body.cy() - 34.0, 46.0, t.faint); ui.cv.text_in(rect(body.x, body.cy(), body.w, 24.0), Align::Center, 15.0, Weight::Medium, t.dim, m); }
        let fr = rect(sw, ui.h - foot, ui.w - sw, foot); ui.cv.fill(rect(sw, fr.y, fr.w, 1.0), t.line);
        let msg = if let Some(b) = self.busy.lock().unwrap().clone() { b } else if !self.err.is_empty() && !v.is_empty() { self.err.clone() } else if !self.sel.is_empty() { let z: u64 = self.ents.iter().filter(|e| self.sel.contains(&e.name) && !e.dir).map(|e| e.size).sum(); format!("{} of {} selected{}", self.sel.len(), v.len(), if z > 0 { format!(", {}", size(z)) } else { String::new() }) } else { let f = space(&self.dir); format!("{} item{}{}", v.len(), if v.len() == 1 { "" } else { "s" }, if f > 0 { format!(", {} available", size(f)) } else { String::new() }) };
        ui.cv.text_in(fr, Align::Center, 12.5, Weight::Regular, t.dim, &msg); if self.in_trash() && !v.is_empty() && ui.btn(rect(ui.w - 128.0, fr.y - 38.0, 114.0, 30.0), "Empty Trash…", Kind::Plain) { self.dlg = Dlg::Delete(vec![], true); }
        if let Some(n) = open { self.open(&n, ui); }
        let menu = ["Open", "Set as Wallpaper"]; let _ = menu;
        if let Some(i) = ui.pick(ctx) { let m: Vec<&str> = if self.sel.is_empty() { if self.in_trash() { vec!["Empty Trash…"] } else { vec!["New Folder", "Paste", "-", "Open in Terminal"] } } else if self.in_trash() { vec!["Put Back", "Delete Forever…"] } else { let mut m = vec!["Open", "Give to an Agent…", "Send to Phone", "-", "Cut", "Copy", "Rename…", "Get Info", "-", "Move to Trash"]; if self.sel.iter().any(|s| s.to_lowercase().ends_with(".png")) { m.insert(1, "Set as Wallpaper"); } m }; if let Some(a) = m.get(i) { self.act(a, ui); } }
        ui.unblock(modal); self.dialogs(ui);
    }
}
impl Files {
    fn dialogs(&mut self, ui: &mut Ui) {
        let mut d = std::mem::replace(&mut self.dlg, Dlg::None); let mut done = ui.keys.iter().any(|k| k.code == keys::ESC);
        match &mut d {
            Dlg::None => return,
            Dlg::Name { old, v, err } => {
                let r = ui.dialog(380.0, 180.0, if old.is_some() { "Rename" } else { "New folder" }); let (ch, sub) = ui.field(rect(r.x, r.y + 4.0, r.w, 34.0), "fname", v, "Name", false); if ch { err.clear(); } if !err.is_empty() { let c = ui.t.danger; ui.text(r.x, r.y + 46.0, 12.5, Weight::Regular, c, err); }
                if ui.btn(rect(r.right() - 210.0, r.bottom() - 32.0, 98.0, 32.0), "Cancel", Kind::Plain) { done = true; }
                if ui.btn(rect(r.right() - 104.0, r.bottom() - 32.0, 104.0, 32.0), if old.is_some() { "Rename" } else { "Create" }, Kind::Primary) || sub {
                    let n = v.trim().to_string(); let to = self.dir.join(&n);
                    if n.is_empty() || n.contains('/') || n == "." || n == ".." { *err = "Names cannot be empty or contain a slash.".into(); } else if old.as_ref() == Some(&n) { done = true; } else if fs::symlink_metadata(&to).is_ok() { *err = "Something here already has that name.".into(); }
                    else { let r = match old { Some(o) => fs::rename(self.dir.join(o), &to), None => fs::create_dir(&to) }; match r { Ok(_) => { done = true; self.load(); self.sel = [n.clone()].into(); self.last = n; } Err(e) => *err = e.to_string() } }
                }
            }
            Dlg::Delete(v, all) => {
                let r = ui.dialog(400.0, 176.0, if *all { "Empty Trash?" } else { "Delete forever?" }); ui.para(r.x, r.y, r.w, &if *all { "Everything in Trash will be deleted. This cannot be undone.".to_string() } else { format!("{} will be deleted. This cannot be undone.", if v.len() == 1 { format!("“{}”", v[0]) } else { format!("{} items", v.len()) }) });
                if ui.btn(rect(r.right() - 230.0, r.bottom() - 32.0, 98.0, 32.0), "Cancel", Kind::Plain) { done = true; }
                if ui.btn(rect(r.right() - 124.0, r.bottom() - 32.0, 124.0, 32.0), if *all { "Empty Trash" } else { "Delete" }, Kind::Danger) { done = true; let t = trash(); let v: Vec<PathBuf> = if *all { fs::read_dir(&t).into_iter().flatten().flatten().map(|e| e.path()).collect() } else { v.iter().map(|n| self.dir.join(n)).collect() }; self.work("Deleting…", move || { for p in v { if !p.starts_with(&t) { continue; } if fs::symlink_metadata(&p)?.is_dir() { fs::remove_dir_all(&p)? } else { fs::remove_file(&p)? } let _ = fs::remove_file(t.join(".origin").join(p.file_name().unwrap())); } Ok(()) }); }
            }
            Dlg::Say(m) => { let l = font::wrap(m, 13.5, Weight::Regular, 340.0).len() as f32; let r = ui.dialog(390.0, 116.0 + l * 20.0, "That did not work"); ui.para(r.x, r.y, r.w, m); if ui.btn(rect(r.right() - 90.0, r.bottom() - 32.0, 90.0, 32.0), "Close", Kind::Primary) { done = true; } }
            Dlg::Unlock { id, name, pw, err } => {
                let r = ui.dialog(400.0, 196.0, &format!("“{name}” is encrypted")); if ui.focus.is_none() && pw.is_empty() { ui.focus_field("drive-pw", None); } let (ch, sub) = ui.field(rect(r.x, r.y + 4.0, r.w, 34.0), "drive-pw", pw, "Its password", true); if ch { err.clear(); } let wait = self.late.busy();
                if !err.is_empty() { let c = ui.t.danger; for (i, l) in font::wrap(err, 12.5, Weight::Regular, r.w).iter().take(2).enumerate() { ui.text(r.x, r.y + 46.0 + i as f32 * 16.0, 12.5, Weight::Regular, c, l); } } else if wait { ui.dim(rect(r.x, r.y + 42.0, r.w, 22.0), "Opening the drive…"); ui.after(200); }
                if ui.btn(rect(r.right() - 206.0, r.bottom() - 32.0, 98.0, 32.0), "Cancel", Kind::Plain) { done = true; } if (ui.btn(rect(r.right() - 100.0, r.bottom() - 32.0, 100.0, 32.0), "Open", Kind::Primary) || sub) && !wait && !pw.is_empty() { self.late.go("open", format!("drive open {id}\n{pw}")); }
            }
            Dlg::Info(n) => {
                use std::os::unix::fs::PermissionsExt; let r = ui.dialog(400.0, 270.0, "Info"); let p = self.dir.join(&*n);
                if let Some(e) = self.ents.iter().find(|e| e.name == *n) { let m = fs::metadata(&p).map(|m| m.permissions().mode()).unwrap_or(0); let mut y = r.y; for (a, b) in [("Name", n.clone()), ("Kind", if e.link { format!("Link to {}", fs::read_link(&p).map(|p| p.display().to_string()).unwrap_or_default()) } else { kind(e).1.into() }), ("Size", if e.dir { "–".into() } else { size(e.size) }), ("Changed", ago(e.time)), ("Location", self.dir.display().to_string()), ("Access", format!("{:03o}", m & 0o777))] { ui.dim(rect(r.x, y, 80.0, 24.0), a); ui.label(rect(r.x + 86.0, y, r.w - 86.0, 24.0), &b); y += 25.0; } }
                if ui.btn(rect(r.right() - 98.0, r.bottom() - 32.0, 98.0, 32.0), "Close", Kind::Primary) { done = true; }
            }
        }
        if !done && matches!(self.dlg, Dlg::None) { self.dlg = d; } else { ui.focus = None; ui.again = true; }
    }
}
fn space(p: &P) -> u64 { unsafe { let mut s: libc::statvfs = std::mem::zeroed(); let c = std::ffi::CString::new(p.to_string_lossy().as_bytes()).unwrap_or_default(); if libc::statvfs(c.as_ptr(), &mut s) == 0 { s.f_bavail as u64 * s.f_frsize as u64 } else { 0 } } }
fn two(n: &str, w: f32) -> Vec<String> { if font::width(n, 12.5, Weight::Medium) <= w { return vec![n.into()]; } let c: Vec<char> = n.chars().collect(); let mut i = c.len(); while i > 1 && font::width(&c[..i].iter().collect::<String>(), 12.5, Weight::Medium) > w { i -= 1; } if let Some(s) = c[..i].iter().rposition(|c| " -_".contains(*c)).filter(|s| *s > i / 2) { i = s + 1; } vec![c[..i].iter().collect::<String>().trim_end().into(), font::ellipsize(&c[i..].iter().collect::<String>(), 12.5, Weight::Medium, w)] }
fn folder(ui: &mut Ui, r: Rect, op: f32) { let a = ui.t.accent; let (b, f) = (mix(a, rgb(0), 0.22), mix(a, rgb(0xffffff), 0.22)); let mut p = Path::new(); p.rrect(r.x, r.y, r.w * 0.46, r.h * 0.5, 5.0); ui.cv.fill_path(&p, alpha(b, op)); ui.cv.rrect(rect(r.x, r.y + 6.0, r.w, r.h - 8.0), 6.0, alpha(b, op)); ui.cv.rrect_grad(rect(r.x, r.y + 12.0, r.w, r.h - 12.0), 6.0, alpha(f, op), alpha(a, op)); }
fn page(ui: &mut Ui, r: Rect, ic: &str, op: f32) { let (d, a) = (ui.t.dark, ui.t.accent); let (p, l) = if d { (rgb(0xe4e8ef), rgb(0xb9c1ce)) } else { (rgb(0xffffff), rgb(0xc9d0da)) }; let c = 11.0; let s = Path::parse(&format!("M{} {}H{}L{} {}V{}H{}Z", r.x, r.y, r.right() - c, r.right(), r.y + c, r.bottom(), r.x)); ui.cv.fill_path(&s, alpha(p, op)); ui.cv.stroke(&s, 1.0, alpha(l, op)); ui.cv.fill_path(&Path::parse(&format!("M{} {}V{}H{}Z", r.right() - c, r.y, r.y + c, r.right())), alpha(l, op)); icon(&mut ui.cv, if ic == "file" || ic == "text" { "list" } else { ic }, r.cx(), r.cy() + 5.0, 19.0, alpha(mix(a, rgb(0x5a6372), 0.45), op)); }
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn copy_names_and_trash() {
        let d = std::env::temp_dir().join(format!("meridian-files-{}", std::process::id())); std::env::set_var("HOME", &d); fs::create_dir_all(d.join("a/b")).unwrap(); fs::write(d.join("a/b/x.txt"), "hi").unwrap(); std::os::unix::fs::symlink("x.txt", d.join("a/b/l")).unwrap();
        copy(&d.join("a"), &d.join("c")).unwrap(); assert_eq!(fs::read_to_string(d.join("c/b/x.txt")).unwrap(), "hi"); assert!(fs::symlink_metadata(d.join("c/b/l")).unwrap().is_symlink());
        assert_eq!(free(&d.join("a/b"), "x.txt"), d.join("a/b/x 2.txt")); assert_eq!(free(&d, "new"), d.join("new"));
        to_trash(&d.join("c")).unwrap(); fs::create_dir(d.join("c")).unwrap(); to_trash(&d.join("c")).unwrap(); assert!(trash().join("c").exists() && trash().join("c 2").exists() && !d.join("c").exists()); assert_eq!(fs::read_to_string(trash().join(".origin/c")).unwrap(), d.join("c").to_string_lossy());
        fs::remove_dir_all(&d).unwrap();
    }
}
