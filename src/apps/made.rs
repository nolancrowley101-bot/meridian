//! Apps that an agent has made for the user. The app itself is a Python script in a closed room of its own: it cannot see
//! the user's files or the desktop, and only reaches the internet if the user has allowed that. It says what should be in
//! the window, line by line; everything is drawn here, with Meridian's own controls.
use crate::agent::room;
use crate::client::ui::{hash, Kind, Scroll, Ui, HEADER};
use crate::client::App;
use crate::gfx::icons::icon;
use crate::gfx::*;
use crate::jo;
use crate::json::{base64, unbase64, J};
use crate::keys;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::process::{Child, ChildStdin, ChildStdout};
use std::sync::{Arc, Mutex};

pub const KIT: &str = include_str!("made/meridian.py");
pub const GUIDE: &str = include_str!("made/guide.md");
/// Where installed apps are. Agents see their code, not this folder, since it is hidden.
pub fn dir() -> String { format!("{}/.local/share/meridian/apps", crate::config::home()) }
pub fn info(id: &str) -> J { J::parse(&std::fs::read_to_string(format!("{}/{id}/app.json", dir())).unwrap_or_default()).unwrap_or_default() }
/// All installed apps: their id and what is known about them.
pub fn all() -> Vec<J> { let mut v: Vec<J> = std::fs::read_dir(dir()).into_iter().flatten().flatten().filter_map(|e| { let id = e.file_name().to_string_lossy().into_owned(); if !id.starts_with("my-") { return None; } let mut j = info(&id); if j["name"].str().is_empty() { return None; } j.set("id", id); Some(j) }).collect(); v.sort_by_key(|j| j["name"].str().to_lowercase()); v }

pub struct Made {
    id: String, folder: String, name: String, child: Option<Child>, input: Option<ChildStdin>, out: Option<ChildStdout>, got: Vec<u8>, send: Vec<u8>, log: Arc<Mutex<Vec<u8>>>, tree: J, err: String, sent: i64,
    /// What each control shows: the value, which change by the app it knows of, and the last message about it.
    vals: HashMap<String, (J, i64, i64)>, imgs: HashMap<String, image::Image>, scroll: Scroll, tables: HashMap<String, Scroll>, dlg: Dlg, wh: (i32, i32), held: Option<String>, notes: Vec<J>, up: bool,
}
enum Dlg { None, Change(String), Remove, Pick { id: String, kinds: Vec<String>, at: String, s: Scroll }, Save { name: String, data: Vec<u8>, msg: String }, Page(String) }
fn room_mode() -> bool { std::env::var_os("MERIDIAN_ROOM").is_some() }
fn slow(fd: i32) { unsafe { let f = libc::fcntl(fd, libc::F_GETFL); libc::fcntl(fd, libc::F_SETFL, f | libc::O_NONBLOCK); } }

impl Made {
    /// `at` is the id of an installed app or, on an agent's own desktop, the folder it is working on.
    pub fn new(at: &str) -> Made {
        let own = at.starts_with("my-"); let name = if own { info(at)["name"].str().to_string() } else { at.trim_end_matches('/').rsplit('/').next().unwrap_or("App").to_string() };
        let mut m = Made { id: if own { at.into() } else { String::new() }, folder: at.trim_end_matches('/').into(), name, child: None, input: None, out: None, got: vec![], send: vec![], log: Arc::default(), tree: J::Null, err: String::new(), sent: 0, vals: HashMap::new(), imgs: HashMap::new(), scroll: Scroll::default(), tables: HashMap::new(), dlg: Dlg::None, wh: (0, 0), held: None, notes: vec![], up: false }; m.begin(); m
    }
    /// Open with the question what should be different.
    pub fn change(&mut self) { self.dlg = Dlg::Change(String::new()); }
    fn begin(&mut self) {
        if let Some(mut c) = self.child.take() { let _ = c.kill(); let _ = c.wait(); } self.got.clear(); self.send.clear(); self.sent = 0; self.vals.clear(); self.tree = J::Null; self.err.clear(); self.log = Arc::default(); self.wh = (0, 0); self.up = true;
        let go = |code: &str, kit: &str| format!("PYTHONPATH={kit} PYTHONDONTWRITEBYTECODE=1 exec python3 -u {code}/main.py");
        let r = if !self.id.is_empty() { let d = format!("{}/{}", dir(), self.id); room::start(&room::Conf { files: "private".into(), store: format!("{d}/data"), net: info(&self.id)["net"].on(), exec: go("/run/user/app", "/run/user/kit"), theme: String::new(), app: format!("{d}/code") }) }
            else if room_mode() { let k = format!("{}/kit", std::env::var("XDG_RUNTIME_DIR").unwrap_or("/run/user".into())); let h = format!("{k}/home-{}", hash(&self.folder)); let _ = std::fs::create_dir_all(&h); let _ = std::fs::write(format!("{k}/meridian.py"), KIT);
                use std::process::{Command, Stdio}; use std::os::unix::process::CommandExt; let mut c = Command::new("/bin/sh"); c.args(["-c", &go("\"$APP\"", &k)]).env("APP", &self.folder).env("HOME", &h).current_dir(&h).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()); unsafe { c.pre_exec(|| { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0); Ok(()) }); } c.spawn().map_err(|e| e.to_string()) }
            else { Err("This is a folder with code, not an installed app.".into()) };
        match r { Err(e) => { self.err = e; self.child = None; self.out = None; self.input = None; } Ok(mut c) => {
            let (i, o) = (c.stdin.take().unwrap(), c.stdout.take().unwrap()); slow(i.as_raw_fd()); slow(o.as_raw_fd()); if let Some(mut e) = c.stderr.take() { let l = self.log.clone(); std::thread::spawn(move || { let mut b = [0; 4096]; while let Ok(n) = e.read(&mut b) { if n == 0 { break; } let mut l = l.lock().unwrap(); l.extend(&b[..n]); let k = l.len(); if k > 16384 { l.drain(..k - 8192); } } }); }
            self.child = Some(c); self.input = Some(i); self.out = Some(o);
        } }
    }
    fn tell(&mut self, mut j: J) -> i64 { self.sent += 1; j.set("n", self.sent); self.send.extend(format!("{j}\n").as_bytes()); self.push(); self.sent }
    fn push(&mut self) { if let Some(i) = &mut self.input { while !self.send.is_empty() { match i.write(&self.send) { Ok(n) if n > 0 => { self.send.drain(..n); } _ => break } } } if self.send.len() > 40 << 20 { self.send.clear(); } }
    fn message(&mut self, j: J) {
        if !j["c"].is_null() { self.err.clear(); self.tree = j; } else if !j["err"].is_null() { self.err = j["err"].str().trim().to_string(); }
        else if !j["img"].is_null() { if let Some(i) = image::decode_png(&unbase64(j["b"].str())) { self.imgs.insert(j["img"].str().into(), i); } } else if self.notes.len() < 20 { self.notes.push(j); }
    }
    /// The app says what a control holds, unless the user has just changed it and the app has not heard of that yet.
    fn value(&mut self, n: &J) -> J { let id = n["id"].str(); let (v, r) = (n["v"].clone(), n["r"].int()); let now = self.tree["n"].int(); match self.vals.get(id) { Some((old, or, at)) if now < *at || (!n["r"].is_null() && *or == r) => old.clone(), _ => { self.vals.insert(id.into(), (v.clone(), r, 0)); v } } }
    fn changed(&mut self, n: &J, v: J) { let id = n["id"].str().to_string(); let at = self.tell(jo! {"ev": "change", "id": &id, "v": &v}); self.vals.insert(id, (v, n["r"].int(), at)); }
    fn ev(&mut self, ev: &str, id: &str) { self.tell(jo! {"ev": ev, "id": id}); }

    /// How wide something in a row wants to be. None: it takes what is left.
    fn wide(n: &J) -> Option<f32> { let s = n["s"].str(); let w = |z: f32, b: Weight| font::width(s, z, b); match n["t"].str() {
        "button" => Some(w(13.5, Weight::Medium) + 28.0 + if n["icon"].str().is_empty() { 0.0 } else { 22.0 }), "check" => None, "toggle" => Some(w(13.5, Weight::Regular) + 56.0), "select" => Some(n["o"].arr().iter().map(|o| font::width(o.str(), 13.5, Weight::Regular)).fold(60.0, f32::max).min(260.0) + 48.0), "tabs" => Some(n["o"].arr().iter().map(|o| font::width(o.str(), 13.5, Weight::Medium) + 28.0).fold(0.0, f32::max) * n["o"].arr().len() as f32), "space" => Some(num(&n["h"], 12.0)), "canvas" => Some(num(&n["w"], 100.0)), _ => None } }
    fn stack(&mut self, ui: &mut Ui, v: &[J], x: f32, y: f32, w: f32, draw: bool) -> f32 { let mut h = 0.0; for (i, n) in v.iter().enumerate() { if i > 0 { h += 12.0; } h += self.node(ui, n, rect(x, y + h, w, 0.0), draw, false, 0); } h }
    /// Draw one part, or only find out how high it is.
    fn node(&mut self, ui: &mut Ui, n: &J, r: Rect, draw: bool, inrow: bool, deep: u32) -> f32 {
        if deep > 12 { return 0.0; } let t = ui.t.clone(); let (x, y, w) = (r.x, r.y, r.w.max(10.0)); let s = n["s"].str(); let id = n["id"].str(); let seen = draw && y * ui.cv.scale < ui.cv.clip.y1 as f32 && (y + 2100.0) * ui.cv.scale > ui.cv.clip.y0 as f32; let lab = if !inrow && !s.is_empty() { 22.0 } else { 0.0 };
        let label = |ui: &mut Ui| if lab > 0.0 && draw { let c = ui.t.dim; ui.text(x + 1.0, y, 12.5, Weight::Medium, c, s); };
        match n["t"].str() {
            "text" => { let z = num(&n["size"], 14.0).clamp(8.0, 90.0); let b = if n["mono"].on() { if n["bold"].on() { Weight::MonoBold } else { Weight::Mono } } else if n["bold"].on() { Weight::Bold } else { Weight::Regular }; let l = font::wrap(s, z, b, w); let lh = (z * 1.42).round(); if seen { let c = paint(&t, n["color"].str(), t.text); let al = match n["align"].str() { "center" => Align::Center, "right" => Align::Right, _ => Align::Left }; for (i, q) in l.iter().enumerate() { ui.cv.text_in(rect(x, y + i as f32 * lh, w, lh), al, z, b, c, q); } ui.note(rect(x, y, w, l.len() as f32 * lh), "text", s); } l.len() as f32 * lh }
            "space" => if inrow { 1.0 } else { num(&n["h"], 12.0) }, "line" => { if draw { ui.cv.fill(rect(x, y + 4.0, w, 1.0), t.line); } 9.0 }
            "progress" => { if draw { label(ui); let q = rect(x, y + lab, w, 8.0); ui.cv.rrect(q, 4.0, t.press); ui.cv.rrect(rect(q.x, q.y, (w * num(&n["v"], 0.0)).max(8.0), 8.0), 4.0, t.accent); ui.note(q, "progress", &format!("{s} {:.0}%", num(&n["v"], 0.0) * 100.0)); } lab + 8.0 }
            "button" => {
                let bw = Self::wide(n).unwrap().min(w.max(40.0)); let q = rect(x, y, if inrow { w } else { bw }, 34.0); if seen {
                    let (k, ic) = (if n["primary"].on() { Kind::Primary } else if n["danger"].on() { Kind::Danger } else { Kind::Plain }, n["icon"].str()); let hit = if ic.is_empty() { ui.btn(q, s, k) } else { let c = ui.btn(q, "", k); ui.kind("button", s); let col = if k == Kind::Plain { t.text } else { t.on_accent }; let tw = font::width(s, 13.5, Weight::Medium); let x0 = (q.cx() - (tw + 24.0) / 2.0).max(q.x + 8.0); icon(&mut ui.cv, ic, x0 + 8.0, q.cy(), 16.0, col); ui.cv.text_in(rect(x0 + 24.0, q.y, q.right() - x0 - 28.0, q.h), Align::Left, 13.5, Weight::Medium, col, s); c };
                    if hit { if !n["pick"].is_null() { self.dlg = Dlg::Pick { id: id.into(), kinds: n["pick"].arr().iter().map(|k| k.str().to_string()).collect(), at: crate::config::home(), s: Scroll::default() }; ui.again = true; } else if !n["url"].is_null() { self.dlg = Dlg::Page(n["url"].str().into()); ui.again = true; } else { self.ev("click", id); } }
                } 34.0 }
            "field" => { if seen { label(ui); let mut v = self.value(n).str().to_string(); let hint = if !n["hint"].is_null() { n["hint"].str() } else if inrow { s } else { "" }; let (c, e) = ui.field(rect(x, y + lab, w, 34.0), &key(id), &mut v, hint, n["secret"].on()); if c { self.changed(n, J::from(v)); } if e { self.ev("enter", id); } } lab + 34.0 }
            "area" => { let h = num(&n["rows"], 5.0).clamp(2.0, 60.0) * 20.0 + 18.0; if seen { label(ui); let mut v = self.value(n).str().to_string(); let (c, _) = ui.area(rect(x, y + lab, w, h), &key(id), &mut v, n["hint"].str()); if c { self.changed(n, J::from(v)); } } lab + h }
            "check" => { let l = font::wrap(s, 14.0, Weight::Regular, w - 34.0); let h = (l.len() as f32 * 20.0).max(24.0); if seen { let mut v = self.value(n).on(); let q = rect(x, y, w, h); let hit = ui.hit(hash(&key(id)), q, true); if hit.clicked { v = !v; self.changed(n, J::from(v)); } ui.kind(if v { "checkbox, on" } else { "checkbox, off" }, s); let b = rect(x + 1.0, y + 2.0, 20.0, 20.0); if v { ui.cv.rrect(b, 6.0, t.accent); icon(&mut ui.cv, "check", b.cx(), b.cy(), 14.0, t.on_accent); } else { ui.cv.rrect(b, 6.0, t.field); ui.cv.stroke_rrect(b, 6.0, 1.5, if hit.hot { t.accent } else { t.faint }); } for (i, q) in l.iter().enumerate() { ui.cv.text_in(rect(x + 32.0, y + 2.0 + i as f32 * 20.0, w - 32.0, 20.0), Align::Left, 14.0, Weight::Regular, if v { t.dim } else { t.text }, q); } if hit.focused { ui.ring(b, 6.0); } } h }
            "toggle" => { if seen { let mut v = self.value(n).on(); ui.cv.text_in(rect(x, y + 3.0, w - 54.0, 24.0), Align::Left, 14.0, Weight::Regular, t.text, s); if ui.toggle(x + w - 43.0, y + 3.0, &key(id), &mut v) { self.changed(n, J::from(v)); } ui.kind(if v { "switch, on" } else { "switch, off" }, s); } 30.0 }
            "slider" => { let (lo, hi) = (num(&n["lo"], 0.0), num(&n["hi"], 100.0)); if seen && hi > lo { let mut v = num(&self.value(n), lo); let st = num(&n["step"], 1.0).max((hi - lo) / 10_000.0); if !inrow { ui.text(x + 1.0, y, 12.5, Weight::Medium, t.dim, s); } let val = if st >= 1.0 { format!("{v:.0}") } else { format!("{v:.2}").trim_end_matches('0').trim_end_matches('.').to_string() }; let vw = if inrow { 46.0 } else { 0.0 }; ui.cv.text_in(rect(x + w - 80.0, if inrow { y + 5.0 } else { y - 2.0 }, 78.0, 20.0), Align::Right, 12.5, Weight::Medium, t.text, &val); if ui.slider(rect(x, y + lab, w - vw, 26.0), &key(id), &mut v, lo, hi, st) { self.changed(n, J::from((v as f64 / st as f64).round() * (st as f64 * 1e6).round() / 1e6)); } ui.kind("slider", &format!("{s} = {val}")); } lab + 26.0 }
            "select" => { if seen { label(ui); let o: Vec<String> = n["o"].arr().iter().map(|o| o.str().to_string()).collect(); let mut i = self.choice(n, &o); let q = rect(x, y + lab, if inrow { w } else { Self::wide(n).unwrap().min(w) }, 32.0); if ui.select(q, &key(id), &o, &mut i) { self.changed(n, J::from(o[i].as_str())); } } lab + 32.0 }
            "tabs" => { let o: Vec<&str> = n["o"].arr().iter().map(|o| o.str()).collect(); if seen && !o.is_empty() { let own: Vec<String> = o.iter().map(|s| s.to_string()).collect(); let mut i = self.choice(n, &own); let q = rect(x, y, if inrow { w } else { Self::wide(n).unwrap().min(w) }, 34.0); if ui.segments(q, &o, &mut i) { self.changed(n, J::from(o[i])); } } 34.0 }
            "table" => self.table(ui, n, x, y, w, draw),
            "image" => { let Some(i) = self.imgs.get(n["i"].str()) else { return 20.0 }; let (iw, ih) = (i.w.max(1) as f32, i.h.max(1) as f32); let h = if n["h"].is_null() { (ih.min(420.0)).min(w * ih / iw) } else { num(&n["h"], 200.0).clamp(1.0, 2000.0).min(w * ih / iw) }; let iw = h * iw / ih; if seen { ui.cv.image(&i.px, i.w, i.h, rect(x + if inrow { 0.0 } else { (w - iw) / 2.0 }, y, iw, h), 8.0, 1.0); } h }
            "chart" => { let h = num(&n["h"], 180.0).clamp(60.0, 1200.0); if seen { chart(ui, n, rect(x, y, w, h)); } h }
            "canvas" => self.canvas(ui, n, x, y, w, seen),
            "card" => { let i = 16.0; let top = if s.is_empty() { i } else { i + 28.0 }; let c = n["c"].arr(); let h = if draw { self.stack(ui, c, x + i, y + top, w - 2.0 * i, false) } else { return top + i + self.stack(ui, c, x + i, y + top, w - 2.0 * i, false) }; let q = rect(x, y, w, top + h + i); ui.cv.rrect(q, 12.0, t.card); ui.cv.stroke_rrect(q, 12.0, 1.0, t.line); if !s.is_empty() { ui.text(x + i, y + 14.0, 15.0, Weight::Bold, t.text, s); } self.stack(ui, c, x + i, y + top, w - 2.0 * i, true); q.h }
            "col" => self.stack(ui, n["c"].arr(), x, y, w, draw),
            "row" => {
                let c = n["c"].arr(); let gap = num(&n["gap"], 8.0).clamp(0.0, 100.0); let flex = |n: &J| match n["t"].str() { "col" => num(&n["weight"], 1.0).clamp(0.05, 100.0), _ => 1.0 }; let mut y = y; let start = y; let mut i = 0;
                // as many side by side as fit; the rest goes below
                while i < c.len() {
                    let (mut k, mut fixed, mut fl) = (i, 0.0, 0.0); while k < c.len() { let g = if k > i { gap } else { 0.0 }; let (a, b) = match Self::wide(&c[k]) { Some(z) => (z.min(w), 0.0), None => (match c[k]["t"].str() { "text" => font::width(c[k]["s"].str(), num(&c[k]["size"], 14.0), Weight::Bold).min(70.0), "check" => 90.0, _ => 120.0 }, flex(&c[k])) }; if k > i && fixed + g + a > w + 0.5 { break; } fixed += g + a; fl += b; k += 1; }
                    let fixed: f32 = (k - i - 1) as f32 * gap + c[i..k].iter().filter_map(|n| Self::wide(n).map(|z| z.min(w))).sum::<f32>(); let left = (w - fixed).max(0.0); let ws: Vec<f32> = c[i..k].iter().map(|n| Self::wide(n).map(|z| z.min(w)).unwrap_or(left * flex(n) / fl.max(0.05))).collect(); let hs: Vec<f32> = c[i..k].iter().zip(&ws).map(|(n, z)| self.node(ui, n, rect(x, y, *z, 0.0), false, true, deep + 1)).collect(); let h = hs.iter().copied().fold(0.0, f32::max);
                    if draw { let mut cx = x; for ((n, z), nh) in c[i..k].iter().zip(&ws).zip(&hs) { let top = matches!(n["t"].str(), "col" | "card" | "table" | "chart" | "image" | "canvas") || *nh > 80.0; self.node(ui, n, rect(cx, y + if top { 0.0 } else { ((h - nh) / 2.0).round() }, *z, 0.0), true, true, deep + 1); cx += z + gap; } } y += h + gap; i = k;
                } (y - start - gap).max(0.0) }
            _ => 0.0,
        }
    }
    fn choice(&mut self, n: &J, o: &[String]) -> usize { let id = n["id"].str(); let i = (n["v"].int().max(0) as usize).min(o.len().saturating_sub(1)); match self.vals.get(id) { Some((v, _, at)) if self.tree["n"].int() < *at => o.iter().position(|x| x == v.str()).unwrap_or(i), _ => i } }
    fn table(&mut self, ui: &mut Ui, n: &J, x: f32, y: f32, w: f32, draw: bool) -> f32 {
        let t = ui.t.clone(); let (head, rows) = (n["h"].arr(), n["rows"].arr()); let cols = rows.iter().take(200).map(|r| r.arr().len()).max().unwrap_or(0).max(head.len()).min(40); if cols == 0 { return 0.0; } let hh = if head.is_empty() { 0.0 } else { 30.0 }; let all = rows.len() as f32 * 30.0; let shown = all.min(12.0 * 30.0); let h = hh + shown + 2.0; if !draw { return h; }
        let mut ws: Vec<f32> = (0..cols).map(|i| rows.iter().take(60).chain(std::iter::once(&n["h"])).map(|r| font::width(r[i].str(), 13.0, Weight::Medium).min(320.0)).fold(24.0, f32::max) + 24.0).collect(); let sum: f32 = ws.iter().sum(); for z in &mut ws { *z *= w / sum; } let right = |i: usize| !rows.is_empty() && rows.iter().take(30).all(|r| { let s = r[i].str(); s.is_empty() || (s.trim_start_matches(['-', '$', '€', '+']).starts_with(|c: char| c.is_ascii_digit()) && s.chars().filter(|c| c.is_alphabetic()).count() < 3) });
        let q = rect(x, y, w, h); ui.cv.rrect(q, 10.0, t.card); ui.cv.stroke_rrect(q, 10.0, 1.0, t.line); let rt: Vec<bool> = (0..cols).map(right).collect(); let cell = |ui: &mut Ui, i: usize, cx: f32, cy: f32, z: f32, s: &str, b: Weight, c: Color| ui.cv.text_in(rect(cx + 12.0, cy, z - 18.0, 30.0), if rt[i] { Align::Right } else { Align::Left }, 13.0, b, c, s);
        if hh > 0.0 { let mut cx = x; for (i, z) in ws.iter().enumerate() { cell(ui, i, cx, y, *z, head.get(i).map_or("", |s| s.str()), Weight::Medium, t.dim); cx += z; } ui.cv.fill(rect(x, y + hh - 1.0, w, 1.0), t.line); }
        let id = n["id"].str().to_string(); let mut sc = self.tables.remove(&id).unwrap_or_default(); let b = rect(x + 1.0, y + hh, w - 2.0, shown); let (old, top) = ui.scroll(b, &mut sc, all); let mut hit = None;
        for (k, r) in rows.iter().enumerate().skip((sc.y / 30.0) as usize).take(14) { let l = rect(x + 1.0, top + k as f32 * 30.0, w - 2.0, 30.0); let g = ui.hit(hash(&key(&id)) ^ (k as u64 + 1) << 8, l, false); let s: Vec<&str> = r.arr().iter().map(|c| c.str()).collect(); ui.kind("row", &s.join(" | ")); if g.hot { ui.cv.fill(l, t.hover); } if g.clicked { hit = Some(k); } let mut cx = x; for (i, z) in ws.iter().enumerate() { cell(ui, i, cx, l.y, *z, r[i].str(), Weight::Regular, t.text); cx += z; } }
        ui.end_scroll(b, &sc, all, old); self.tables.insert(id.clone(), sc); if let Some(k) = hit { self.tell(jo! {"ev": "row", "id": id, "v": k}); } h
    }
    fn canvas(&mut self, ui: &mut Ui, n: &J, x: f32, y: f32, w: f32, seen: bool) -> f32 {
        let (cw, ch) = (num(&n["w"], 400.0).clamp(1.0, 8000.0), num(&n["h"], 300.0).clamp(1.0, 8000.0)); let k = (w / cw).min(1.0); let (vw, vh) = (cw * k, ch * k); if !seen { return vh; } let x = (x + (w - vw).max(0.0) / 2.0).round(); let q = rect(x, y, vw, vh); let t = ui.t.clone(); let id = n["id"].str().to_string();
        if n["bg"].str() != "none" { ui.cv.rrect(q, 10.0, paint(&t, n["bg"].str(), t.card)); } let old = ui.cv.push_clip(q); let f = |v: &J| num(v, 0.0).clamp(-20_000.0, 20_000.0) * k; let col = |v: &J| paint(&t, v.str(), t.accent); let way = |v: &J, close: bool| { let mut p = Path::new(); for (i, c) in v.arr().chunks_exact(2).enumerate() { let (a, b) = (x + f(&c[0]), y + f(&c[1])); if i == 0 { p.move_to(a, b) } else { p.line_to(a, b) } } if close { p.close(); } p };
        for d in n["d"].arr() { match d[0].str() {
            "r" => ui.cv.rrect(rect(x + f(&d[1]), y + f(&d[2]), f(&d[3]).max(0.0), f(&d[4]).max(0.0)), f(&d[6]).max(0.0), col(&d[5])), "f" => ui.cv.stroke_rrect(rect(x + f(&d[1]), y + f(&d[2]), f(&d[3]).max(0.0), f(&d[4]).max(0.0)), f(&d[6]).max(0.0), f(&d[7]).max(0.5), col(&d[5])),
            "c" => ui.cv.circle(x + f(&d[1]), y + f(&d[2]), f(&d[3]).max(0.0), col(&d[4])), "l" => ui.cv.line(x + f(&d[1]), y + f(&d[2]), x + f(&d[3]), y + f(&d[4]), f(&d[6]).max(0.5), col(&d[5])),
            "p" => ui.cv.stroke(&way(&d[1], false), f(&d[3]).max(0.5), col(&d[2])), "s" => ui.cv.fill_path(&way(&d[1], true), col(&d[2])),
            "t" => { let z = f(&d[4]).clamp(4.0, 400.0); let b = if d[7].on() { Weight::Bold } else { Weight::Regular }; let s = d[3].str(); let tw = font::width(s, z, b); let a = x + f(&d[1]) - match d[6].str() { "center" => tw / 2.0, "right" => tw, _ => 0.0 }; ui.cv.text(a, y + f(&d[2]), z, b, paint(&t, d[5].str(), t.text), s); }
            _ => {} } }
        ui.cv.clip = old; let h = ui.hit(hash(&key(&id)), q, false); let words: Vec<&str> = n["d"].arr().iter().filter(|d| d[0].str() == "t").map(|d| d[3].str()).take(40).collect(); ui.kind("drawing", &words.join(" ")); let at = |ui: &Ui| ((((ui.mouse.0 - x) / k) * 10.0).round() / 10.0, (((ui.mouse.1 - y) / k) * 10.0).round() / 10.0);
        if h.held && self.held.as_deref() != Some(&id) { let p = at(ui); self.held = Some(id.clone()); self.tell(jo! {"ev": "down", "id": &id, "x": p.0 as f64, "y": p.1 as f64}); self.vals.insert(id.clone(), (J::Arr(vec![J::from(p.0 as f64), J::from(p.1 as f64)]), 0, 0)); }
        else if self.held.as_deref() == Some(&id) { let p = at(ui); let j = J::Arr(vec![J::from(p.0 as f64), J::from(p.1 as f64)]); if !ui.down { self.held = None; self.tell(jo! {"ev": "up", "id": &id, "x": p.0 as f64, "y": p.1 as f64}); } else if self.vals.get(&id).is_none_or(|v| v.0.to_string() != j.to_string()) { self.vals.insert(id.clone(), (j, 0, 0)); self.tell(jo! {"ev": "drag", "id": &id, "x": p.0 as f64, "y": p.1 as f64}); } } vh
    }
    /// Give the app back to an agent, with what should be different.
    fn hand(&mut self, text: String) { let id = self.id.clone(); std::thread::spawn(move || match crate::agent::ask(jo! {"op": "app_change", "id": id, "text": text}) { Ok(j) => { let _ = crate::client::desktop(&format!("launch agents task {}", j["id"].str()), ""); } Err(e) => { let _ = crate::client::desktop(&format!("notify Your agent could not start|{e}"), ""); } }); }
    fn stopped(&mut self, ui: &mut Ui) {
        let t = ui.t.clone(); let missing = self.err.contains("python3") && self.err.contains("not found"); let b = rect(28.0, HEADER + 20.0, ui.w - 56.0, ui.h - HEADER - 40.0); ui.text(b.x, b.y, 18.0, Weight::Bold, t.text, if missing { "This app needs Python" } else { "The app has a problem" }); let mut y = b.y + 32.0;
        y += ui.para(b.x, y, b.w, if missing { "Python belongs to the developer tools. Open Software and add them, then start the app again." } else { "It stopped with this message. Your agent can look at it and repair the app. What you have saved in it is kept." }) + 12.0; let q = rect(b.x, y, b.w, (b.bottom() - y - 50.0).max(40.0)); ui.cv.rrect(q, 10.0, t.card);
        let l = font::wrap(&self.err, 12.0, Weight::Mono, q.w - 24.0); let n = ((q.h - 16.0) / 17.0) as usize; let from = l.len().saturating_sub(n); for (i, s) in l[from..].iter().enumerate() { ui.cv.text(q.x + 12.0, q.y + 8.0 + i as f32 * 17.0, 12.0, Weight::Mono, t.text, s); } ui.note(q, "text", &self.err.clone()); let y = q.bottom() + 14.0;
        if ui.btn(rect(b.x, y, 100.0, 34.0), "Try Again", if self.id.is_empty() { Kind::Primary } else { Kind::Plain }) { self.begin(); } if !self.id.is_empty() && !missing && ui.btn(rect(b.x + 110.0, y, 170.0, 34.0), "Repair with Agent", Kind::Primary) { let e = self.err.clone(); self.hand(format!("The app stops with this error. Please repair it.\n\n{e}")); }
    }
    fn dialogs(&mut self, ui: &mut Ui) {
        let esc = !matches!(self.dlg, Dlg::None) && ui.key(keys::ESC); let t = ui.t.clone(); let mut end = esc;
        match std::mem::replace(&mut self.dlg, Dlg::None) {
            Dlg::None => return,
            Dlg::Change(mut s) => { let r = ui.dialog((ui.w - 24.0).min(460.0), 262.0, "What should be different?"); ui.area(rect(r.x, r.y, r.w, 118.0), "mchange", &mut s, "Such as: sort the list by price, and add a total at the bottom."); let y = r.bottom() - 32.0; if ui.btn(rect(r.right() - 210.0, y, 94.0, 32.0), "Cancel", Kind::Plain) { end = true; } let ok = !s.trim().is_empty(); if ui.btn(rect(r.right() - 106.0, y, 106.0, 32.0), "Ask Agent", if ok { Kind::Primary } else { Kind::Plain }) && ok { self.hand(s.clone()); end = true; } if !end { self.dlg = Dlg::Change(s); } }
            Dlg::Remove => { let r = ui.dialog((ui.w - 24.0).min(420.0), 190.0, &format!("Remove {}?", self.name)); ui.para(r.x, r.y, r.w, "The app and everything it has saved are deleted. A snapshot of your files can bring both back."); let y = r.bottom() - 32.0; if ui.btn(rect(r.right() - 210.0, y, 94.0, 32.0), "Cancel", Kind::Plain) { end = true; } if ui.btn(rect(r.right() - 106.0, y, 106.0, 32.0), "Remove", Kind::Danger) { if let Some(mut c) = self.child.take() { let _ = c.kill(); let _ = c.wait(); } let _ = crate::agent::ask(jo! {"op": "app_remove", "id": &self.id}); let _ = crate::client::desktop("apps", ""); std::process::exit(0); } if !end { self.dlg = Dlg::Remove; } }
            Dlg::Page(u) => { let r = ui.dialog((ui.w - 24.0).min(460.0), 190.0, "Open this web page?"); for (i, l) in font::wrap(&u, 13.0, Weight::Mono, r.w).iter().take(4).enumerate() { ui.cv.text(r.x, r.y + i as f32 * 19.0, 13.0, Weight::Mono, t.text, l); } let y = r.bottom() - 32.0; // what an app without internet passes on in an address must be there to read, all of it
                let ok = (u.starts_with("https://") || u.starts_with("http://")) && (u.len() <= 160 || info(&self.id)["net"].on()); ui.note(rect(r.x, r.y, r.w, 76.0), "text", &u); if !ok { ui.cv.text_in(rect(r.x, y, r.w - 220.0, 32.0), Align::Left, 12.5, Weight::Regular, t.danger, "This address is not allowed."); } if ui.btn(rect(r.right() - 210.0, y, 94.0, 32.0), "Cancel", Kind::Plain) { end = true; } if ok && (ui.btn(rect(r.right() - 106.0, y, 106.0, 32.0), "Open", Kind::Primary) || ui.key(keys::ENTER)) { ui.command(&format!("page {}", u.replace(char::is_whitespace, "%20"))); end = true; } if !end { self.dlg = Dlg::Page(u); } }
            Dlg::Save { mut name, data, mut msg } => {
                let r = ui.dialog((ui.w - 24.0).min(460.0), 196.0, "Save as"); let (c, e) = ui.field(rect(r.x, r.y, r.w, 34.0), "msave", &mut name, "Where to save it", false); if c { msg.clear(); } if !msg.is_empty() { ui.cv.text_in(rect(r.x, r.y + 42.0, r.w, 22.0), Align::Left, 13.0, Weight::Regular, t.danger, &msg); ui.note(rect(r.x, r.y + 42.0, r.w, 22.0), "text", &msg); } let y = r.bottom() - 32.0; if ui.btn(rect(r.right() - 210.0, y, 94.0, 32.0), "Cancel", Kind::Plain) { end = true; }
                if ui.btn(rect(r.right() - 106.0, y, 106.0, 32.0), "Save", Kind::Primary) || e { let h = crate::config::home(); let p = if let Some(x) = name.strip_prefix("~/") { format!("{h}/{x}") } else if name.starts_with('/') { name.clone() } else { format!("{h}/{name}") }; use std::os::unix::fs::OpenOptionsExt; let w = std::path::Path::new(&p).parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| std::fs::OpenOptions::new().write(true).create_new(true).mode(0o644).open(&p)).and_then(|mut f| f.write_all(&data)); match w { Ok(_) => end = true, Err(x) if x.kind() == std::io::ErrorKind::AlreadyExists => msg = "There already is a file with this name.".into(), Err(x) => msg = x.to_string() } ui.again = true; }
                if !end { self.dlg = Dlg::Save { name, data, msg }; }
            }
            Dlg::Pick { id, kinds, mut at, mut s } => {
                let r = ui.dialog((ui.w - 24.0).min(520.0), (ui.h - 40.0).min(470.0), "Choose a file"); let home = crate::config::home(); if at != home && ui.icon_btn(rect(r.x - 4.0, r.y - 2.0, 28.0, 28.0), "up", false, true) { at = at.rsplit_once('/').map_or(home.clone(), |x| x.0.to_string()); s = Scroll::default(); } ui.cv.text_in(rect(r.x + 30.0, r.y, r.w - 30.0, 24.0), Align::Left, 13.0, Weight::Medium, t.dim, if at == home { "Home" } else { at.strip_prefix(&format!("{home}/")).unwrap_or(&at) });
                let mut v: Vec<(bool, String, u64)> = std::fs::read_dir(&at).into_iter().flatten().flatten().filter_map(|e| { let n = e.file_name().to_string_lossy().into_owned(); let m = std::fs::metadata(e.path()).ok()?; if n.starts_with('.') || (!m.is_dir() && !kinds.iter().any(|k| k == "*" || n.to_lowercase().ends_with(&format!(".{k}")))) { return None; } Some((!m.is_dir(), n, m.len())) }).collect(); v.sort_by_key(|x| (x.0, x.1.to_lowercase()));
                let l = rect(r.x, r.y + 32.0, r.w, r.h - 78.0); ui.cv.rrect(l, 8.0, t.field); let total = v.len() as f32 * 30.0 + 8.0; let (old, top) = ui.scroll(l, &mut s, total); let mut go = None;
                for (i, (file, n, z)) in v.iter().enumerate() { let q = rect(l.x + 4.0, top + 4.0 + i as f32 * 30.0, l.w - 8.0, 30.0); if q.bottom() < l.y || q.y > l.bottom() { continue; } let h = ui.hit(hash(n) ^ 91, q, true); ui.kind(if *file { "file" } else { "folder" }, n); if h.hot || h.focused { ui.cv.rrect(q, 6.0, t.hover); } icon(&mut ui.cv, if *file { "file" } else { "folder" }, q.x + 16.0, q.cy(), 16.0, t.accent); ui.cv.text_in(rect(q.x + 34.0, q.y, q.w - 120.0, q.h), Align::Left, 13.5, Weight::Regular, t.text, n); if *file { ui.cv.text_in(rect(q.right() - 90.0, q.y, 80.0, q.h), Align::Right, 12.0, Weight::Regular, t.dim, &super::size(*z)); } if h.clicked { go = Some(i); } }
                if v.is_empty() { ui.cv.text_in(rect(l.x, l.y + 60.0, l.w, 24.0), Align::Center, 13.0, Weight::Regular, t.dim, "There is nothing here that this app can open."); } ui.end_scroll(l, &s, total, old); if ui.btn(rect(r.right() - 94.0, r.bottom() - 32.0, 94.0, 32.0), "Cancel", Kind::Plain) { end = true; } ui.cv.text_in(rect(r.x, r.bottom() - 32.0, r.w - 110.0, 32.0), Align::Left, 12.5, Weight::Regular, t.dim, "The app sees only the file you choose.");
                if let Some((file, n, z)) = go.map(|i| v.swap_remove(i)) { let p = format!("{at}/{n}"); if !file { at = p; s = Scroll::default(); ui.again = true; } else if z > 24 << 20 { ui.notify("That file is too large", "Apps can open files of up to 24 MB."); } else if let Ok(b) = std::fs::read(&p) { self.tell(jo! {"ev": "file", "id": &id, "name": n, "b": base64(&b)}); end = true; } }
                if !end { self.dlg = Dlg::Pick { id, kinds, at, s }; }
            }
        }
        if end { ui.focus = None; ui.again = true; }
    }
}
fn key(id: &str) -> String { format!("m\0{id}") }
fn num(j: &J, or: f32) -> f32 { match j { J::Num(n) => n.parse::<f32>().ok().filter(|v| v.is_finite()).unwrap_or(or), _ => or } }
/// Colors have names, so that apps fit the light and the dark theme and the user's accent.
fn paint(t: &crate::config::Theme, s: &str, or: Color) -> Color {
    match s { "" => or, "text" => t.text, "dim" => t.dim, "accent" => t.accent, "danger" => t.danger, "good" => if t.dark { rgb(0x4cc38a) } else { rgb(0x1f9d61) }, "warn" => rgb(0xe8a317), "card" => t.card, "line" => t.line, "bg" => t.bg, "white" => rgb(0xffffff), "black" => rgb(0x000000), _ => s.strip_prefix('#').and_then(|h| match h.len() { 6 => u32::from_str_radix(h, 16).ok(), 3 => u32::from_str_radix(h, 16).ok().map(|v| (v >> 8 & 15) * 0x110000 + (v >> 4 & 15) * 0x1100 + (v & 15) * 0x11), _ => None }).map_or(or, rgb) }
}
/// Values as lines, bars or a pie, with round numbers on the axis.
fn chart(ui: &mut Ui, n: &J, r: Rect) {
    let t = ui.t.clone(); let hues = [t.accent, rgb(0xf28a3c), rgb(0x2fb48a), rgb(0xd1509c), rgb(0x9a7af0), rgb(0xe0b01f)]; let d: Vec<(&str, Vec<f32>)> = n["d"].arr().iter().map(|s| (s[0].str(), s[1].arr().iter().map(|v| num(v, 0.0)).collect())).collect(); let names = n["l"].arr(); let most = d.iter().map(|s| s.1.len()).max().unwrap_or(0); if most == 0 { ui.cv.text_in(r, Align::Center, 13.0, Weight::Regular, t.dim, "Nothing to show yet"); return; }
    let said: Vec<String> = d.iter().map(|s| format!("{} {}", s.0, s.1.iter().take(40).map(|v| v.to_string()).collect::<Vec<_>>().join(", "))).collect(); ui.note(r, "chart", &said.join("; ")); let nice = |v: f32| if v.abs() >= 1e6 { format!("{}M", (v / 1e5).round() / 10.0) } else if v.abs() >= 1e4 { format!("{}k", (v / 100.0).round() / 10.0) } else { format!("{}", (v * 100.0).round() / 100.0) };
    let key = |ui: &mut Ui, v: Vec<(String, Color)>, x: f32, y: f32, down: bool| { let (mut x, mut y) = (x, y); for (s, c) in v { ui.cv.circle(x + 5.0, y + 8.0, 4.5, c); let w = ui.text(x + 15.0, y, 12.0, Weight::Regular, t.dim, &s); if down { y += 21.0; } else { x += w.max(font::width(&s, 12.0, Weight::Regular)) + 32.0; } } };
    if n["k"].str() == "pie" { let v = &d[0].1; let sum: f32 = v.iter().map(|x| x.max(0.0)).sum(); if sum <= 0.0 { return; } let rad = r.h / 2.0 - 4.0; let (cx, cy) = (r.x + rad + 4.0, r.cy()); let mut a = -std::f32::consts::FRAC_PI_2; let mut l = vec![]; for (i, x) in v.iter().enumerate() { let c = hues[i % 6]; let e = a + x.max(0.0) / sum * std::f32::consts::TAU; let mut p = Path::new(); p.move_to(cx, cy); let k = ((e - a) * 24.0) as usize + 2; for j in 0..=k { let q = a + (e - a) * j as f32 / k as f32; p.line_to(cx + rad * q.cos(), cy + rad * q.sin()); } p.close(); ui.cv.fill_path(&p, c); a = e; l.push((format!("{}  {} ({:.0}%)", names.get(i).map_or("", |s| s.str()), nice(*x), x / sum * 100.0), c)); } key(ui, l, r.x + rad * 2.0 + 28.0, (r.cy() - v.len() as f32 * 10.5).max(r.y), true); return; }
    let many = d.len() > 1; let (mut lo, mut hi) = d.iter().flat_map(|s| &s.1).fold((0.0f32, 0.0f32), |a, v| (a.0.min(*v), a.1.max(*v))); if n["k"].str() == "line" { let m = d.iter().flat_map(|s| &s.1).fold(f32::MAX, |a, v| a.min(*v)); if m > 0.0 && m > hi * 0.6 { lo = m - (hi - m) * 0.2; } } if hi <= lo { hi = lo + 1.0; }
    let raw = (hi - lo) / 4.0; let p = 10f32.powf(raw.log10().floor()); let st = [1.0, 2.0, 2.5, 5.0, 10.0].iter().map(|m| m * p).find(|s| *s >= raw).unwrap_or(raw); (lo, hi) = ((lo / st).floor() * st, (hi / st).ceil() * st); let ks = ((hi - lo) / st).round() as i32; let lw = (0..=ks).map(|i| font::width(&nice(lo + i as f32 * st), 11.0, Weight::Regular)).fold(0.0, f32::max) + 10.0;
    let b = rect(r.x + lw, r.y + if many { 26.0 } else { 6.0 }, r.w - lw - 4.0, r.h - if many { 26.0 } else { 6.0 } - if names.is_empty() { 8.0 } else { 24.0 }); let y = |v: f32| b.bottom() - (v - lo) / (hi - lo) * b.h; for i in 0..=ks { let v = lo + i as f32 * st; ui.cv.fill(rect(b.x, y(v).round(), b.w, 1.0), if v.abs() < st / 100.0 { t.faint } else { t.line }); ui.cv.text_in(rect(r.x, y(v) - 9.0, lw - 8.0, 18.0), Align::Right, 11.0, Weight::Regular, t.dim, &nice(v)); }
    if many { let l = d.iter().enumerate().map(|(i, s)| (s.0.to_string(), hues[i % 6])).collect(); key(ui, l, b.x, r.y, false); } let bars = n["k"].str() == "bar"; let step = if bars { b.w / most as f32 } else { b.w / (most - 1).max(1) as f32 }; let x = |i: usize| b.x + if bars { (i as f32 + 0.5) * step } else if most == 1 { b.w / 2.0 } else { i as f32 * step };
    let each = names.iter().map(|s| font::width(s.str(), 11.0, Weight::Regular)).fold(0.0, f32::max) + 10.0; let skip = (each / step).ceil().max(1.0) as usize; for (i, s) in names.iter().take(most).enumerate().step_by(skip) { ui.cv.text_in(rect((x(i) - 80.0).max(r.x - 60.0), b.bottom() + 5.0, 160.0, 18.0), Align::Center, 11.0, Weight::Regular, t.dim, s.str()); }
    for (k, (_, v)) in d.iter().enumerate() { let c = hues[k % 6]; if bars { let w = (step * 0.72 / d.len() as f32).max(1.0); for (i, q) in v.iter().enumerate() { let (a, z) = (y(q.max(0.0)), y(q.min(0.0))); ui.cv.rrect(rect(x(i) - w * d.len() as f32 / 2.0 + k as f32 * w, a, (w - 1.5).max(1.0), (z - a).max(1.0)), 3.0f32.min(w / 3.0), c); } } else { let mut p = Path::new(); for (i, q) in v.iter().enumerate() { if i == 0 { p.move_to(x(i), y(*q)) } else { p.line_to(x(i), y(*q)) } } ui.cv.stroke(&p, 2.2, c); if v.len() <= 24 { for (i, q) in v.iter().enumerate() { ui.cv.circle(x(i), y(*q), 3.2, c); } } } }
}

impl App for Made {
    fn title(&self) -> String { self.name.clone() }
    fn menus(&self) -> String { if self.id.is_empty() { "App\n\tStart Again|ctrl+r|again".into() } else { "App\n\tStart Again|ctrl+r|again\n\t-\n\tChange This App…||change\n\tShow Its Code||code\n\t-\n\tRemove…||remove".into() } }
    fn menu(&mut self, id: &str, ui: &mut Ui) { match id { "again" => self.begin(), "change" => { self.dlg = Dlg::Change(String::new()); ui.focus_field("mchange", None); } "code" => ui.command(&format!("launch editor {}/{}/code/main.py", dir(), self.id)), "remove" => self.dlg = Dlg::Remove, _ => {} } }
    fn fd(&self) -> Option<i32> { self.out.as_ref().map(|o| o.as_raw_fd()) }
    fn readable(&mut self) {
        let mut b = vec![0; 1 << 16]; let mut end = false; let Some(o) = &mut self.out else { return }; for _ in 0..64 { match o.read(&mut b) { Ok(0) => { end = true; break; } Ok(n) => self.got.extend(&b[..n]), Err(_) => break } }
        while let Some(i) = self.got.iter().position(|c| *c == b'\n') { let l: Vec<u8> = self.got.drain(..=i).collect(); if let Ok(j) = J::parse(&String::from_utf8_lossy(&l)) { self.message(j); } } if self.got.len() > 64 << 20 { end = true; }
        if end { self.out = None; self.input = None; if let Some(mut c) = self.child.take() { let _ = c.kill(); let _ = c.wait(); } std::thread::sleep(std::time::Duration::from_millis(30)); let l = String::from_utf8_lossy(&self.log.lock().unwrap()).trim().to_string(); self.up = false; self.err = if l.is_empty() { "The app has ended.".into() } else { l }; }
    }
    fn frame(&mut self, ui: &mut Ui) {
        let t = ui.t.clone(); ui.cv.clear(t.bg); self.push(); if !self.send.is_empty() { ui.after(30); } let modal = !matches!(self.dlg, Dlg::None); ui.block(modal); let b = rect(0.0, HEADER, ui.w, ui.h - HEADER);
        let wh = ((ui.w - 40.0) as i32, (b.h - 32.0) as i32); if self.up && self.wh != wh { self.wh = wh; self.tell(jo! {"ev": "size", "wh": vec![J::from(wh.0), J::from(wh.1)]}); }
        if !self.err.is_empty() { self.stopped(ui); } else if self.tree.is_null() { ui.cv.text_in(rect(0.0, ui.h / 2.0 - 12.0, ui.w, 24.0), Align::Center, 13.5, Weight::Regular, t.dim, "Starting…"); } else {
            let tree = self.tree["c"].arr().to_vec(); let w = (ui.w - 40.0).max(80.0); let h = self.stack(ui, &tree, 20.0, 0.0, w, false) + 32.0; let mut s = self.scroll; let (old, top) = ui.scroll(b, &mut s, h); self.stack(ui, &tree, 20.0, top + 14.0, w, true); ui.end_scroll(b, &s, h, old); self.scroll = s;
            if self.tree["keys"].on() && ui.focus.is_none() && !modal { for k in std::mem::take(&mut ui.keys) { if keys::modifier(k.code) == 0 { let c = k.chord(); self.tell(jo! {"ev": "key", "k": c}); } } }
        }
        ui.cv.text_in(rect(90.0, 0.0, ui.w - 180.0, HEADER), Align::Center, 13.5, Weight::Bold, t.dim, &self.name); ui.header(rect(0.0, 0.0, ui.w, HEADER)); ui.unblock(modal); self.dialogs(ui);
        for j in std::mem::take(&mut self.notes) { if !j["notify"].is_null() { ui.notify(&format!("{}: {}", self.name, j["notify"][0].str()), j["notify"][1].str()); } else if !j["copy"].is_null() { ui.copy(j["copy"].str()); } else if !j["save"].is_null() { let n: String = j["save"].str().replace(['/', '\0'], "-"); self.dlg = Dlg::Save { name: format!("~/Downloads/{}", n.trim_start_matches('.')), data: unbase64(j["b"].str()), msg: String::new() }; ui.focus_field("msave", None); ui.again = true; } }
    }
}
