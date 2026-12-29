//! Calculator, Photos and the first-run Welcome.
use crate::client::ui::{Scroll, HEADER};
use crate::client::{App, Kind, Ui};
use crate::config::{ACCENTS, LAYOUTS};
use crate::gfx::icons::icon;
use crate::gfx::*;
use crate::{calc, keys};

#[derive(Default)]
pub struct Calculator { s: String, done: bool, past: Vec<(String, String)> }
impl Calculator {
    fn press(&mut self, k: &str) {
        match k {
            "C" => { self.s.clear(); self.done = false } "del" => { if self.done { self.s.clear(); } self.s.pop(); self.done = false }
            "=" => if let Some(v) = calc::eval(&self.s) { let r = calc::show(v); self.past.push((self.s.clone(), r.clone())); self.s = r; self.done = true; }
            "±" => self.s = if let Some(r) = self.s.strip_prefix("-(").and_then(|r| r.strip_suffix(')')) { r.into() } else if self.s.is_empty() { "-".into() } else { format!("-({})", self.s) },
            _ => { if self.done && k.starts_with(|c: char| c.is_ascii_digit() || c == '.' || c == '(') { self.s.clear(); } self.done = false; if self.s.len() < 80 { self.s += k; } }
        }
    }
}
impl App for Calculator {
    fn title(&self) -> String { "Calculator".into() }
    fn menus(&self) -> String { "Edit\n\tCopy|ctrl+c|copy\n\tPaste|ctrl+v|paste\n\tClear||clear\n".into() }
    fn menu(&mut self, id: &str, ui: &mut Ui) { match id { "copy" => { let s = calc::eval(&self.s).map(calc::show).unwrap_or(self.s.clone()); ui.copy(&s) } "paste" => { let s: String = ui.clip.chars().filter(|c| "0123456789.+-*/()%^".contains(*c)).take(60).collect(); self.press(&s) } _ => self.press("C") } }
    fn frame(&mut self, ui: &mut Ui) {
        let t = ui.t.clone(); for k in std::mem::take(&mut ui.keys) { match k.code { keys::ENTER | keys::KPENTER => self.press("="), keys::BACKSPACE => self.press("del"), keys::ESC => self.press("C"), _ => if let Some(c) = k.ch { if c == '=' { self.press("=") } else if "0123456789.+-*/()%^".contains(c) { self.press(&c.to_string().replace('*', "×").replace('/', "÷").replace('-', "−")) } } } }
        ui.header(rect(0.0, 0.0, ui.w, HEADER)); let w = ui.w - 32.0; let live = if self.done { None } else { calc::eval(&self.s).map(calc::show).filter(|r| *r != self.s) }; if let Some((a, _)) = self.past.last() { if self.done { ui.cv.text_in(rect(16.0, 48.0, w, 22.0), Align::Right, 14.0, Weight::Regular, t.dim, &font::ellipsize(a, 14.0, Weight::Regular, w)); } }
        let s = if self.s.is_empty() { "0" } else { &self.s }; let mut z = 42.0; while z > 18.0 && font::width(s, z, Weight::Medium) > w { z -= 1.0; } let mut v = s; while font::width(v, z, Weight::Medium) > w { let mut c = v.chars(); c.next(); v = c.as_str(); } ui.cv.text_in(rect(16.0, 70.0, w, 52.0), Align::Right, z, Weight::Medium, t.text, v); ui.cv.text_in(rect(16.0, 122.0, w, 22.0), Align::Right, 15.0, Weight::Regular, t.dim, &live.map_or(String::new(), |l| format!("= {l}")));
        let g = 8.0; let (bw, bh) = ((ui.w - 32.0 - g * 3.0) / 4.0, (ui.h - 156.0 - 16.0 - g * 4.0) / 5.0);
        for (i, k) in ["C", "(", ")", "÷", "7", "8", "9", "×", "4", "5", "6", "−", "1", "2", "3", "+", "±", "0", ".", "="].iter().enumerate() { let r = rect(16.0 + (i % 4) as f32 * (bw + g), 156.0 + (i / 4) as f32 * (bh + g), bw, bh); let h = ui.hit(600 + i as u64, r, true); let (mut c, f) = if *k == "=" { (t.accent, t.on_accent) } else if i % 4 == 3 || i < 4 { (t.press, if i % 4 == 3 { t.accent } else { t.text }) } else { (t.card, t.text) }; if h.held { c = mix(c, t.text, 0.18) } else if h.hot { c = mix(c, t.text, 0.07) } ui.cv.rrect(r, 12.0, c); if i % 4 < 3 && i > 3 { ui.cv.stroke_rrect(r, 12.0, 1.0, t.line); } if h.focused { ui.cv.stroke_rrect(r.inset(-2.0), 14.0, 2.0, alpha(t.accent, 0.6)); } ui.cv.text_in(r, Align::Center, 19.0, Weight::Medium, f, k); if h.clicked { self.press(k); } }
    }
}

pub struct Viewer { files: Vec<String>, i: usize, img: Option<Image>, bad: bool, zoom: f32, off: (f32, f32), grab: Option<(f32, f32)>, grid: bool, thumbs: Vec<Option<Vec<u32>>>, scroll: Scroll }
fn cover(m: &Image, w: usize, h: usize) -> Vec<u32> { let s = (m.w as f32 / w as f32).min(m.h as f32 / h as f32); let (ox, oy) = ((m.w as f32 - w as f32 * s) / 2.0, (m.h as f32 - h as f32 * s) / 2.0); let n = (s.ceil() as usize).clamp(1, 6); let mut o = Vec::with_capacity(w * h); for y in 0..h { for x in 0..w { let mut a = [0u32; 4]; for j in 0..n { for i in 0..n { let px = ((ox + (x as f32 + (i as f32 + 0.5) / n as f32) * s) as usize).min(m.w as usize - 1); let py = ((oy + (y as f32 + (j as f32 + 0.5) / n as f32) * s) as usize).min(m.h as usize - 1); let p = m.px[py * m.w as usize + px]; for (k, v) in a.iter_mut().enumerate() { *v += p >> (24 - k * 8) & 255; } } } let d = (n * n) as u32; o.push((a[0] / d) << 24 | (a[1] / d) << 16 | (a[2] / d) << 8 | a[3] / d); } } o }
impl Viewer {
    pub fn new(a: &str) -> Viewer {
        let dir = if a.is_empty() { format!("{}/Pictures", crate::config::home()) } else { std::path::Path::new(a).parent().map_or("/".into(), |p| p.to_string_lossy().into_owned()) }; let mut f: Vec<String> = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path().to_string_lossy().into_owned()).filter(|p| p.to_lowercase().ends_with(".png")).collect(); f.sort(); let i = f.iter().position(|p| p == a); if i.is_none() && !a.is_empty() { f = vec![a.into()]; }
        let n = f.len(); let mut v = Viewer { files: f, i: i.unwrap_or(0), img: None, bad: false, zoom: 0.0, off: (0.0, 0.0), grab: None, grid: a.is_empty(), thumbs: vec![None; n], scroll: Scroll::default() }; if !v.grid { v.load(); } v
    }
    fn load(&mut self) { self.zoom = 0.0; self.off = (0.0, 0.0); self.img = self.files.get(self.i).and_then(|p| image::load(p)); self.bad = self.img.is_none(); }
    fn go(&mut self, d: isize) { let n = self.files.len() as isize; if n > 1 { self.i = (self.i as isize + d).rem_euclid(n) as usize; self.load(); } }
    fn name(&self) -> String { self.files.get(self.i).and_then(|p| p.rsplit('/').next()).unwrap_or("Photos").into() }
}
impl App for Viewer {
    fn doc(&self) -> String { self.files.get(self.i).filter(|_| !self.grid).cloned().unwrap_or_default() }
    fn title(&self) -> String { if self.grid { "Photos".into() } else { self.name() } }
    fn menus(&self) -> String { "View\n\tAll Pictures||all\n\t-\n\tZoom In|ctrl+=|in\n\tZoom Out|ctrl+-|out\n\tFit Window|ctrl+0|fit\n\t-\n\tNext||next\n\tPrevious||prev\nPicture\n\tUse as Wallpaper||wall\n".into() }
    fn menu(&mut self, id: &str, ui: &mut Ui) { match id { "all" => { if self.files.len() == 1 { *self = Viewer::new(""); } self.grid = true } "in" => self.zoom = (if self.zoom == 0.0 { 1.0 } else { self.zoom } * 1.25).min(16.0), "out" => self.zoom = (if self.zoom == 0.0 { 1.0 } else { self.zoom } / 1.25).max(0.05), "fit" => { self.zoom = 0.0; self.off = (0.0, 0.0) } "next" => self.go(1), "prev" => self.go(-1), "wall" => if let Some(p) = self.files.get(self.i).filter(|_| !self.grid) { ui.command(&format!("set wallpaper {p}")) }, _ => {} } }
    fn frame(&mut self, ui: &mut Ui) {
        let t = ui.t.clone(); let (l, r) = ui.insets(); ui.cv.fill(rect(0.0, 0.0, ui.w, HEADER), t.side); ui.cv.fill(rect(0.0, HEADER - 1.0, ui.w, 1.0), t.line); let body = rect(0.0, HEADER, ui.w, ui.h - HEADER); let ti = self.title(); let m = l.max(r) + 120.0; ui.cv.text_in(rect(m, 0.0, ui.w - m * 2.0, HEADER), Align::Center, 13.5, Weight::Bold, t.text, &ti);
        if !self.grid {
            if ui.icon_btn(rect(l + 8.0, 8.0, 28.0, 28.0), "grid", false, true) { self.menu("all", ui); ui.again = true; } let many = self.files.len() > 1; if ui.icon_btn(rect(l + 40.0, 8.0, 28.0, 28.0), "back", false, many) || ui.key(keys::LEFT) { self.go(-1); } if ui.icon_btn(rect(l + 70.0, 8.0, 28.0, 28.0), "forward", false, many) || ui.key(keys::RIGHT) { self.go(1); } if ui.icon_btn(rect(ui.w - r - 70.0, 8.0, 28.0, 28.0), "minus", false, self.img.is_some()) { self.menu("out", ui); } if ui.icon_btn(rect(ui.w - r - 38.0, 8.0, 28.0, 28.0), "plus", false, self.img.is_some()) { self.menu("in", ui); }
        }
        ui.header(rect(0.0, 0.0, ui.w, HEADER));
        if self.grid {
            if self.files.is_empty() { icon(&mut ui.cv, "image", body.cx(), body.cy() - 50.0, 52.0, t.faint); ui.cv.text_in(rect(0.0, body.cy() - 8.0, ui.w, 24.0), Align::Center, 15.0, Weight::Bold, t.text, "No pictures yet"); ui.cv.text_in(rect(0.0, body.cy() + 18.0, ui.w, 22.0), Align::Center, 13.5, Weight::Regular, t.dim, "Screenshots and PNG files in your Pictures folder appear here."); if ui.btn(rect(body.cx() - 80.0, body.cy() + 54.0, 160.0, 34.0), "Take a Screenshot", Kind::Primary) { ui.command("screenshot"); } return; }
            let n = ((ui.w - 32.0) / 200.0).max(1.0) as usize; let cw = (ui.w - 40.0 - (n - 1) as f32 * 12.0) / n as f32; let ch = cw * 0.68; let total = self.files.len().div_ceil(n) as f32 * (ch + 38.0) + 32.0; let mut s = self.scroll; let (old, y0) = ui.scroll(body, &mut s, total); let mut open = None; let mut loaded = false;
            for i in 0..self.files.len() { let q = rect(16.0 + (i % n) as f32 * (cw + 12.0), y0 + 16.0 + (i / n) as f32 * (ch + 38.0), cw, ch); if q.bottom() < body.y || q.y > body.bottom() { continue; } let h = ui.hit(5000 + i as u64, q, true); if self.thumbs[i].is_none() && !loaded { self.thumbs[i] = Some(image::load(&self.files[i]).map_or(vec![], |m| cover(&m, 320, 218))); loaded = true; ui.after(1); } match &self.thumbs[i] { Some(p) if !p.is_empty() => ui.cv.image(p, 320, 218, q, 10.0, 1.0), _ => { ui.cv.rrect(q, 10.0, t.press); icon(&mut ui.cv, "image", q.cx(), q.cy(), 28.0, t.faint); } } if h.hot || h.focused { ui.cv.stroke_rrect(q.inset(-3.0), 13.0, 2.0, t.accent); } let nm = self.files[i].rsplit('/').next().unwrap_or(""); ui.cv.text_in(rect(q.x, q.bottom() + 6.0, q.w, 18.0), Align::Center, 12.5, Weight::Regular, t.dim, &font::ellipsize(nm, 12.5, Weight::Regular, q.w)); if h.clicked { open = Some(i); } }
            ui.end_scroll(body, &s, total, old); self.scroll = s; if let Some(i) = open { self.i = i; self.grid = false; self.load(); ui.again = true; } return;
        }
        if self.bad { icon(&mut ui.cv, "warning", body.cx(), body.cy() - 30.0, 40.0, t.dim); ui.cv.text_in(rect(0.0, body.cy() + 4.0, ui.w, 24.0), Align::Center, 14.0, Weight::Medium, t.text, "This picture could not be read. Photos opens PNG files."); return; }
        let Some(m) = &self.img else { return }; let fit = ((body.w - 32.0) / m.w as f32).min((body.h - 32.0) / m.h as f32).min(1.0); if ui.over(body) && ui.wheel != 0.0 { let z = if self.zoom == 0.0 { fit } else { self.zoom }; let nz = (z * (-ui.wheel * 0.01).exp()).clamp(0.05, 16.0); let (mx, my) = (ui.mouse.0 - body.cx() - self.off.0, ui.mouse.1 - body.cy() - self.off.1); self.off.0 -= mx * (nz / z - 1.0); self.off.1 -= my * (nz / z - 1.0); self.zoom = nz; ui.wheel = 0.0; }
        let z = if self.zoom == 0.0 { fit } else { self.zoom }; let h = ui.hit(700, body, false); if h.held { if let Some(g) = self.grab { self.off.0 += ui.mouse.0 - g.0; self.off.1 += ui.mouse.1 - g.1; if self.zoom == 0.0 { self.zoom = fit; } } self.grab = Some(ui.mouse); } else { self.grab = None; } let (w, hh) = (m.w as f32 * z, m.h as f32 * z); let q = rect(body.cx() - w / 2.0 + self.off.0, body.cy() - hh / 2.0 + self.off.1, w, hh); let oc = ui.cv.push_clip(body); ui.cv.image(&m.px, m.w, m.h, q, 0.0, 1.0); ui.cv.clip = oc;
    }
}

#[derive(Default)]
pub struct Welcome { step: usize, phone: super::phone::Phone }
impl App for Welcome {
    fn title(&self) -> String { "Welcome".into() }
    fn frame(&mut self, ui: &mut Ui) {
        ui.header(rect(0.0, 0.0, ui.w, HEADER)); let t = ui.t.clone(); let (x, w) = (48.0, ui.w - 96.0); let by = ui.h - 60.0; let c = ui.w / 2.0;
        fn set(ui: &mut Ui, k: &str, v: &str) { ui.cfg.set(k, v); ui.command(&format!("set {k} {v}")); }
        match self.step {
            0 => { ui.cv.fill_path_grad(&Path::squircle(c, 150.0, 46.0), t.accent, mix(t.accent, rgb(0x101030), 0.45)); icon(&mut ui.cv, "meridian", c, 150.0, 56.0, rgb(0xffffff)); ui.cv.text_in(rect(x, 218.0, w, 40.0), Align::Center, 28.0, Weight::Bold, t.text, "Welcome to Meridian"); ui.cv.text_in(rect(x, 262.0, w, 24.0), Align::Center, 15.0, Weight::Regular, t.dim, "A few quick choices, and you can change every one of them later."); let q = rect(c - 215.0, 318.0, 430.0, 72.0); ui.cv.rrect(q, 12.0, t.card); crate::gfx::icons::app_icon(&mut ui.cv, "agents", rect(q.x + 16.0, q.y + 16.0, 40.0, 40.0)); ui.text(q.x + 72.0, q.y + 17.0, 14.0, Weight::Bold, t.text, "Agents can work for you"); ui.text(q.x + 72.0, q.y + 38.0, 13.0, Weight::Regular, t.dim, "Press Super and A at any time to give one a task."); }
            1 => { ui.text(x, 64.0, 22.0, Weight::Bold, t.text, "How should it work?"); ui.para(x, 98.0, w, "Start from the layout that feels most familiar."); let cw = (w - 32.0) / 3.0; let now = ui.cfg.layout_name(); for (i, (n, d, _)) in LAYOUTS.iter().enumerate() { let q = rect(x + (i % 3) as f32 * (cw + 16.0), 132.0 + (i / 3) as f32 * 152.0, cw, 142.0); let on = now.as_deref() == Some(*n); let h = ui.hit(100 + i as u64, q, true); ui.kind(if on { "option, chosen" } else { "option" }, n); ui.cv.rrect(q, 12.0, if h.hot && !on { t.hover } else { t.card }); ui.cv.stroke_rrect(q, 12.0, if on { 2.0 } else { 1.0 }, if on { t.accent } else { t.line }); super::settings::preview(ui, rect(q.x + 12.0, q.y + 10.0, q.w - 24.0, 72.0), n); ui.cv.text(q.x + 14.0, q.y + 88.0, 14.0, Weight::Bold, t.text, n); for (k, z) in font::wrap(d, 12.0, Weight::Regular, q.w - 24.0).iter().take(2).enumerate() { ui.cv.text(q.x + 14.0, q.y + 107.0 + k as f32 * 15.0, 12.0, Weight::Regular, t.dim, z); } if h.clicked { ui.cfg.use_layout(n); ui.command(&format!("layout {n}")); } } }
            3 => { ui.text(x, 64.0, 22.0, Weight::Bold, t.text, "Pick your icons"); ui.para(x, 98.0, w, "Five sets, drawn for Meridian. The dock changes as you choose."); super::settings::icon_sets(ui, x, 134.0, w); }
            4 => { ui.text(x, 64.0, 22.0, Weight::Bold, t.text, "Control your agents from your phone"); let mut y = 98.0; y += ui.para(x, y, w, "This computer can host a small website for that. Who may open it?") + 12.0; y += self.phone.choices(ui, x, y, w) + 16.0; self.phone.more(ui, x, y, w, false); }
            _ => { ui.text(x, 64.0, 22.0, Weight::Bold, t.text, "Make it yours"); ui.text(x, 112.0, 14.0, Weight::Bold, t.text, "Theme"); let mut s = t.dark as usize; if ui.segments(rect(x, 136.0, 220.0, 34.0), &["Light", "Dark"], &mut s) { set(ui, "theme", ["light", "dark"][s]); } ui.text(x, 194.0, 14.0, Weight::Bold, t.text, "Accent color"); let cur = ui.cfg.get("accent").to_string(); for (i, (a, _)) in ACCENTS.iter().enumerate() { let q = rect(x + i as f32 * 44.0, 218.0, 34.0, 34.0); let h = ui.hit(200 + i as u64, q, true); let col = rgb(u32::from_str_radix(&a[1..], 16).unwrap()); ui.cv.circle(q.cx(), q.cy(), 13.0, col); if *a == cur || h.focused { ui.cv.stroke_rrect(q, 17.0, 2.0, col); } if h.clicked { set(ui, "accent", a); } } ui.text(x, 276.0, 14.0, Weight::Bold, t.text, "Wallpaper"); let cur = ui.cfg.get("wallpaper").to_string(); let cw = (w - 50.0) / 6.0; for (i, (n, _)) in wallpaper::NAMES.iter().enumerate() { let q = rect(x + i as f32 * (cw + 10.0), 304.0, cw, cw * 0.64); let h = ui.hit(220 + i as u64, q, true); let k = i + 1; let px = { thread_local!(static C: std::cell::RefCell<std::collections::HashMap<usize, Vec<u32>>> = Default::default()); C.with(|c| c.borrow_mut().entry(k).or_insert_with(|| wallpaper::render(n, 200, 128)).clone()) }; ui.cv.image(&px, 200, 128, q, 8.0, 1.0); if *n == cur || h.focused || h.hot { ui.cv.stroke_rrect(q.inset(-3.0), 11.0, 2.0, if *n == cur { t.accent } else { t.faint }); } if h.clicked { set(ui, "wallpaper", n); } } }
        }
        for i in 0..5 { ui.cv.circle(c - 28.0 + i as f32 * 14.0, by + 17.0, 3.5, if i == self.step { t.accent } else { t.press }); } if self.step > 0 && ui.btn(rect(x, by, 90.0, 34.0), "Back", Kind::Plain) { self.step -= 1; ui.again = true; }
        if ui.btn(rect(x + w - 130.0, by, 130.0, 34.0), ["Get Started", "Continue", "Continue", "Continue", "Start Using It"][self.step], Kind::Primary) { if self.step == 4 { set(ui, "welcomed", "true"); ui.acts.push(crate::client::Act::Close); } else { self.step += 1; ui.again = true; } }
    }
}
#[cfg(test)]
mod tests { use super::*; #[test] fn calculator_keys() { let mut c = Calculator::default(); for k in ["1", "2", "×", "(", "3", "+", "4", ")", "="] { c.press(k); } assert_eq!(c.s, "84"); c.press("−"); c.press("4"); c.press("="); assert_eq!(c.s, "80"); c.press("5"); assert_eq!(c.s, "5"); c.press("÷"); c.press("0"); c.press("="); assert_eq!(c.s, "5÷0"); } }
