//! Plain text and code editor.
use crate::client::ui::{Scroll, HEADER};
use crate::client::{App, Kind, Ui};
use crate::gfx::*;
use crate::keys;
use std::fs;
use std::path::PathBuf;

type Pos = (usize, usize); // line, column in characters
struct Op { at: Pos, old: String, new: String, group: u32 }
#[derive(PartialEq, Clone, Copy)]
enum Dlg { None, SaveAs, Close, Problem }
pub struct Editor { path: Option<PathBuf>, lines: Vec<String>, cur: Pos, anchor: Pos, want: Option<usize>, scroll: Scroll, hx: f32, undo: Vec<Op>, redo: Vec<Op>, group: u32, typing: bool, dirty: bool, crlf: bool, find: Option<String>, dlg: Dlg, name: String, msg: String, after: bool, quit: bool, size: f32, seek: bool, wide: usize }

fn byte(l: &str, c: usize) -> usize { l.char_indices().nth(c).map_or(l.len(), |x| x.0) }
fn len(l: &str) -> usize { l.chars().count() }
fn end_of(a: Pos, t: &str) -> Pos { match t.rfind('\n') { Some(i) => (a.0 + t.matches('\n').count(), len(&t[i + 1..])), None => (a.0, a.1 + len(t)) } }
fn vis(l: &str, c: usize) -> usize { l.chars().take(c).fold(0, |v, ch| if ch == '\t' { (v / 4 + 1) * 4 } else { v + 1 }) }
fn unvis(l: &str, x: f32) -> usize { let mut v = 0; for (i, ch) in l.chars().enumerate() { let n = if ch == '\t' { (v / 4 + 1) * 4 } else { v + 1 }; if x < (v + n) as f32 / 2.0 { return i; } v = n; } len(l) }

impl Editor {
    pub fn new(a: &str) -> Editor {
        let mut e = Editor { path: None, lines: vec![String::new()], cur: (0, 0), anchor: (0, 0), want: None, scroll: Scroll::default(), hx: 0.0, undo: vec![], redo: vec![], group: 0, typing: false, dirty: false, crlf: false, find: None, dlg: Dlg::None, name: String::new(), msg: String::new(), after: false, quit: false, size: 13.5, seek: false, wide: 0 };
        if !a.is_empty() {
            let p = PathBuf::from(a);
            match fs::read(&p) {
                Ok(b) if b.len() > 30 << 20 => { e.msg = "This file is too large to edit here.".into(); e.dlg = Dlg::Problem }
                Ok(b) => match String::from_utf8(b) { Ok(s) => { e.crlf = s.contains("\r\n"); let s = s.replace("\r\n", "\n"); e.lines = s.split('\n').map(String::from).collect(); e.path = Some(p) } Err(_) => { e.msg = "This file is not text, so it was not opened.".into(); e.dlg = Dlg::Problem } },
                Err(x) if x.kind() == std::io::ErrorKind::NotFound => e.path = Some(p), Err(x) => { e.msg = format!("The file could not be opened: {x}"); e.dlg = Dlg::Problem }
            }
        }
        e
    }
    fn get(&self, a: Pos, b: Pos) -> String { if a.0 == b.0 { let l = &self.lines[a.0]; return l[byte(l, a.1)..byte(l, b.1)].into(); } let mut s = self.lines[a.0][byte(&self.lines[a.0], a.1)..].to_string(); for l in &self.lines[a.0 + 1..b.0] { s.push('\n'); s += l; } s.push('\n'); s += &self.lines[b.0][..byte(&self.lines[b.0], b.1)]; s }
    fn raw(&mut self, a: Pos, b: Pos, t: &str) -> Pos {
        let head = self.lines[a.0][..byte(&self.lines[a.0], a.1)].to_string(); let tail = self.lines[b.0][byte(&self.lines[b.0], b.1)..].to_string();
        let mut v: Vec<String> = t.split('\n').map(String::from).collect(); v[0].insert_str(0, &head); v.last_mut().unwrap().push_str(&tail); self.lines.splice(a.0..=b.0, v); self.dirty = true; self.wide = 0; end_of(a, t)
    }
    fn sel(&self) -> (Pos, Pos) { if self.cur <= self.anchor { (self.cur, self.anchor) } else { (self.anchor, self.cur) } }
    fn insert(&mut self, t: &str, typing: bool) {
        let (a, b) = self.sel(); let old = self.get(a, b); if old.is_empty() && t.is_empty() { return; }
        // consecutive typing undoes as one step, a word at a time
        if !(typing && self.typing && old.is_empty() && t != " " && t != "\n") { self.group += 1; }
        self.typing = typing; let e = self.raw(a, b, t); self.undo.push(Op { at: a, old, new: t.into(), group: self.group }); self.redo.clear(); self.cur = e; self.anchor = e; self.seek = true; self.want = None;
    }
    fn step(&mut self, back: bool) {
        let g = match if back { self.undo.last() } else { self.redo.last() } { Some(o) => o.group, None => return };
        while let Some(o) = if back { self.undo.pop_if(|o| o.group == g) } else { self.redo.pop_if(|o| o.group == g) } { let (rm, ins) = if back { (&o.new, &o.old) } else { (&o.old, &o.new) }; let (rm, ins) = (rm.clone(), ins.clone()); self.cur = self.raw(o.at, end_of(o.at, &rm), &ins); self.anchor = self.cur; if back { self.redo.push(o) } else { self.undo.push(o) } }
        self.typing = false; self.seek = true;
    }
    fn save(&mut self) -> bool {
        let Some(p) = self.path.clone() else { self.name = "Untitled.txt".into(); self.dlg = Dlg::SaveAs; return false };
        let p = fs::canonicalize(&p).unwrap_or(p); let s = self.lines.join(if self.crlf { "\r\n" } else { "\n" }); let tmp = p.with_file_name(format!(".{}.saving", p.file_name().unwrap_or_default().to_string_lossy()));
        // write beside the original, then swap, so a failure never damages the existing file
        let r = fs::write(&tmp, &s).and_then(|_| { if let Ok(m) = fs::metadata(&p) { fs::set_permissions(&tmp, m.permissions())?; } fs::rename(&tmp, &p) });
        match r { Ok(_) => { self.dirty = false; self.msg = "Saved".into(); if self.quit { std::process::exit(0); } true } Err(e) => { let _ = fs::remove_file(&tmp); self.msg = format!("The file was not saved: {e}"); self.dlg = Dlg::Problem; false } }
    }
    fn next(&mut self, back: bool) {
        let Some(q) = self.find.clone().filter(|q| !q.is_empty()).map(|q| q.to_lowercase()) else { return }; let n = self.lines.len(); let from = if back { self.sel().0 } else { self.sel().1 };
        for i in 0..=n { let y = if back { (from.0 + n * 2 - i) % n } else { (from.0 + i) % n }; let l = self.lines[y].to_lowercase(); let c = byte(&l, from.1); let hit = if back { if i == 0 { l[..c].rfind(&q) } else { l.rfind(&q) } } else if i == 0 { l[c..].find(&q).map(|k| k + c) } else { l.find(&q) }; if let Some(k) = hit { let s = len(&l[..k]); self.anchor = (y, s); self.cur = (y, s + len(&q)); self.seek = true; self.msg.clear(); return; } }
        self.msg = "Not found".into();
    }
    fn act(&mut self, id: &str, ui: &mut Ui) {
        self.msg.clear();
        match id { "new" => ui.command("launch editor"), "open" => ui.command("launch files"), "save" => { self.save(); if self.dlg == Dlg::SaveAs { ui.focus_field("sname", Some(8)); } } "saveas" => { self.name = self.path.as_ref().map_or("Untitled.txt".into(), |p| p.display().to_string()); self.dlg = Dlg::SaveAs; ui.focus_field("sname", None) }
            "undo" => self.step(true), "redo" => self.step(false), "copy" | "cut" => { let (a, b) = self.sel(); if a != b { let s = self.get(a, b); ui.copy(&s); if id == "cut" { self.insert("", false); } } } "paste" => { let s = ui.clip.clone(); if !s.is_empty() { self.insert(&s, false) } } "all" => { self.anchor = (0, 0); let l = self.lines.len() - 1; self.cur = (l, len(&self.lines[l])) }
            "find" => { let (a, b) = self.sel(); let s = if a.0 == b.0 { self.get(a, b) } else { String::new() }; self.find = Some(if s.is_empty() { self.find.clone().unwrap_or_default() } else { s }); ui.focus_field("find", Some(999)) } "next" => self.next(false), "prev" => self.next(true), "big" => self.size = (self.size + 1.0).min(30.0), "small" => self.size = (self.size - 1.0).max(9.0), _ => {} }
    }
    fn keys(&mut self, ui: &mut Ui, page: usize) {
        for k in std::mem::take(&mut ui.keys) {
            let (sh, ctrl) = (k.mods & keys::SHIFT != 0, k.mods & keys::CTRL != 0); let (y, x) = self.cur; let l = len(&self.lines[y]); let last = self.lines.len() - 1;
            let word = |s: &str, mut i: usize, back: bool| { let c: Vec<char> = s.chars().collect(); let w = |c: char| c.is_alphanumeric() || c == '_'; if back { while i > 0 && !w(c[i - 1]) { i -= 1 } while i > 0 && w(c[i - 1]) { i -= 1 } } else { while i < c.len() && !w(c[i]) { i += 1 } while i < c.len() && w(c[i]) { i += 1 } } i };
            let vert = |n: isize, me: &mut Self| { let w = *me.want.get_or_insert(vis(&me.lines[y], x)); let t = (y as isize + n).clamp(0, last as isize) as usize; (t, unvis(&me.lines[t], w as f32)) };
            let to = match k.code {
                keys::LEFT => { let (a, b) = self.sel(); self.want = None; Some(if a != b && !sh && !ctrl { a } else if ctrl && x > 0 { (y, word(&self.lines[y], x, true)) } else if x > 0 { (y, x - 1) } else if y > 0 { (y - 1, len(&self.lines[y - 1])) } else { (0, 0) }) }
                keys::RIGHT => { let (a, b) = self.sel(); self.want = None; Some(if a != b && !sh && !ctrl { b } else if ctrl && x < l { (y, word(&self.lines[y], x, false)) } else if x < l { (y, x + 1) } else if y < last { (y + 1, 0) } else { (y, x) }) }
                keys::UP => Some(vert(-1, self)), keys::DOWN => Some(vert(1, self)), keys::PGUP => Some(vert(-(page as isize), self)), keys::PGDN => Some(vert(page as isize, self)),
                keys::HOME => { self.want = None; let ind = self.lines[y].chars().take_while(|c| c.is_whitespace()).count(); Some(if ctrl { (0, 0) } else if x == ind { (y, 0) } else { (y, ind) }) } keys::END => { self.want = None; Some(if ctrl { (last, len(&self.lines[last])) } else { (y, l) }) } _ => None };
            if let Some(p) = to { self.cur = p; if !sh { self.anchor = p; } self.typing = false; self.seek = true; continue; }
            match k.code {
                keys::BACKSPACE | keys::DELETE => { if self.cur == self.anchor { self.anchor = if k.code == keys::BACKSPACE { if x > 0 { (y, if ctrl { word(&self.lines[y], x, true) } else { x - 1 }) } else if y > 0 { (y - 1, len(&self.lines[y - 1])) } else { continue } } else if x < l { (y, if ctrl { word(&self.lines[y], x, false) } else { x + 1 }) } else if y < last { (y + 1, 0) } else { continue }; } self.insert("", false) }
                keys::ENTER | keys::KPENTER => { let ind: String = self.lines[self.sel().0 .0].chars().take_while(|c| *c == ' ' || *c == '\t').take(self.sel().0 .1).collect(); self.insert(&format!("\n{ind}"), true) }
                keys::TAB => { let (a, b) = self.sel(); if a.0 != b.0 || sh { let (ca, cb) = (a.0, b.0); let old = self.get((ca, 0), (cb, len(&self.lines[cb]))); let new: Vec<String> = old.split('\n').map(|l| if sh { l.strip_prefix('\t').unwrap_or_else(|| l.trim_start_matches(' ').len().max(l.len().saturating_sub(4)).min(l.len()).checked_sub(0).map_or(l, |n| &l[l.len() - n..])).into() } else { format!("    {l}") }).collect(); self.anchor = (ca, 0); self.cur = (cb, len(&self.lines[cb])); self.insert(&new.join("\n"), false); self.anchor = (ca, 0); } else { self.insert("    ", false) } }
                keys::ESC => { self.find = None; self.anchor = self.cur } _ => if let Some(c) = k.ch.filter(|_| k.mods & (keys::CTRL | keys::ALT | keys::SUPER) == 0) { self.insert(&c.to_string(), true) }
            }
        }
    }
    /// Color runs for one line: (start column, color).
    fn paint(&self, l: &str, t: &crate::config::Theme) -> Vec<Color> {
        let ext = self.path.as_ref().and_then(|p| p.extension()).map_or(String::new(), |e| e.to_string_lossy().to_lowercase()); let c: Vec<char> = l.chars().collect(); let mut out = vec![t.text; c.len()]; if ["txt", "", "md"].contains(&ext.as_str()) { if ext == "md" && l.starts_with('#') { out.fill(t.accent); } return out; }
        let (com, st, num, kw) = if t.dark { (rgb(0x7d8798), rgb(0x8fd19e), rgb(0xf0b072), rgb(0xb79bff)) } else { (rgb(0x7c8594), rgb(0x1f7a45), rgb(0xa85a08), rgb(0x6b3fc4)) }; let slash = ["rs", "c", "h", "js", "ts", "go", "css", "cpp", "java"].contains(&ext.as_str());
        const KW: &[&str] = &["fn", "let", "mut", "pub", "use", "mod", "struct", "enum", "impl", "trait", "match", "if", "else", "for", "while", "loop", "return", "break", "continue", "const", "static", "async", "await", "def", "class", "import", "from", "as", "in", "is", "not", "and", "or", "try", "except", "function", "var", "new", "this", "self", "true", "false", "True", "False", "None", "null", "int", "char", "void", "float", "double", "unsigned", "include", "define", "do", "done", "then", "fi", "elif", "case", "esac", "echo", "export", "func", "package", "type", "interface", "switch", "default", "with", "lambda", "yield", "typedef", "sizeof"];
        let mut i = 0; while i < c.len() {
            if (slash && c[i] == '/' && c.get(i + 1) == Some(&'/')) || (!slash && c[i] == '#') { out[i..].fill(com); break; }
            if c[i] == '"' || (c[i] == '\'' && !(ext == "rs")) { let q = c[i]; let s = i; i += 1; while i < c.len() && c[i] != q { if c[i] == '\\' { i += 1; } i += 1; } i = (i + 1).min(c.len()); out[s..i].fill(st); continue; }
            if c[i].is_alphanumeric() || c[i] == '_' { let s = i; while i < c.len() && (c[i].is_alphanumeric() || c[i] == '_') { i += 1; } if c[s].is_ascii_digit() { out[s..i].fill(num) } else { let w: String = c[s..i].iter().collect(); if KW.contains(&w.as_str()) { out[s..i].fill(kw) } } continue; } i += 1;
        }
        out
    }
}
impl App for Editor {
    fn doc(&self) -> String { self.path.as_ref().map_or(String::new(), |p| p.to_string_lossy().into_owned()) }
    fn title(&self) -> String { format!("{}{}", self.path.as_ref().and_then(|p| p.file_name()).map_or("Untitled".into(), |n| n.to_string_lossy()), if self.dirty { " (edited)" } else { "" }) }
    fn menus(&self) -> String { "File\n\tNew|ctrl+n|new\n\tOpen…|ctrl+o|open\n\t-\n\tSave|ctrl+s|save\n\tSave As…|ctrl+shift+s|saveas\nEdit\n\tUndo|ctrl+z|undo\n\tRedo|ctrl+shift+z|redo\n\t-\n\tCut|ctrl+x|cut\n\tCopy|ctrl+c|copy\n\tPaste|ctrl+v|paste\n\tSelect All|ctrl+a|all\nFind\n\tFind…|ctrl+f|find\n\tFind Next|ctrl+g|next\n\tFind Previous|ctrl+shift+g|prev\nView\n\tLarger Text|ctrl+=|big\n\tSmaller Text|ctrl+-|small\n".into() }
    fn menu(&mut self, id: &str, ui: &mut Ui) { if self.dlg == Dlg::None && !(ui.focus.is_some() && ["cut", "copy", "paste", "all"].contains(&id)) { self.act(id, ui) } else if let Some(c) = match id { "cut" => Some('x'), "copy" => Some('c'), "paste" => Some('v'), "all" => Some('a'), _ => None } { ui.keys.push(crate::client::ui::Key { code: 0, mods: keys::CTRL, ch: Some(c) }) } }
    fn closing(&mut self) -> bool { if self.dirty { self.dlg = Dlg::Close; false } else { true } }
    fn frame(&mut self, ui: &mut Ui) {
        let t = ui.t.clone(); let modal = self.dlg != Dlg::None; ui.block(modal); let (l, r) = ui.insets(); let head = rect(0.0, 0.0, ui.w, HEADER); ui.cv.fill(head, t.side); ui.cv.fill(rect(0.0, HEADER - 1.0, ui.w, 1.0), t.line);
        for (i, (ic, a, on)) in [("folder", "open", true), ("save", "save", self.dirty), ("back", "undo", !self.undo.is_empty()), ("forward", "redo", !self.redo.is_empty())].iter().enumerate() { if ui.icon_btn(rect(l + 8.0 + i as f32 * 32.0, 8.0, 28.0, 28.0), ic, false, *on) { self.act(a, ui); } }
        if ui.icon_btn(rect(ui.w - r - 38.0, 8.0, 28.0, 28.0), "search", self.find.is_some(), true) { if self.find.is_some() { self.find = None; ui.focus = None } else { self.act("find", ui) } }
        let m = l.max(r) + 146.0; let ti = self.title(); ui.cv.text_in(rect(m, 0.0, ui.w - m * 2.0, HEADER), Align::Center, 13.5, Weight::Bold, t.text, &ti); ui.header(head);
        let mut body = rect(0.0, HEADER, ui.w, ui.h - HEADER); let foot = body.cut_bottom(26.0);
        if let Some(mut q) = self.find.clone() {
            let b = body.cut_top(42.0); ui.cv.fill(b, t.side); ui.cv.fill(rect(0.0, b.bottom() - 1.0, ui.w, 1.0), t.line); let (ch, sub) = ui.field(rect(12.0, b.y + 6.0, 260.0, 30.0), "find", &mut q, "Find in this document", false); self.find = Some(q);
            if ch { self.cur = self.sel().0; self.anchor = self.cur; self.next(false); } if sub { let back = ui.mods & keys::SHIFT != 0; self.next(back); } if ui.icon_btn(rect(280.0, b.y + 7.0, 28.0, 28.0), "up", false, true) { self.next(true); } if ui.icon_btn(rect(310.0, b.y + 7.0, 28.0, 28.0), "down", false, true) { self.next(false); } if ui.focus.is_some() && ui.key(keys::ESC) { self.find = None; ui.focus = None; }
        }
        let (cw, lh) = (font::mono_advance(self.size), (self.size * 1.55).round()); let gut = (self.lines.len().to_string().len().max(2) as f32 + 2.5) * cw; let total = self.lines.len() as f32 * lh + 16.0 + body.h * 0.3; let vw = body.w - gut - 24.0;
        if ui.live() && ui.focus.is_none() { self.keys(ui, (body.h / lh) as usize); }
        if self.seek { self.seek = false; let y = self.cur.0 as f32 * lh; self.scroll.y = self.scroll.y.min(y).max(y + lh + 24.0 - body.h); let x = vis(&self.lines[self.cur.0], self.cur.1) as f32 * cw; if x - self.hx > vw - cw { self.hx = x - vw + cw * 4.0; } if x < self.hx { self.hx = (x - cw * 4.0).max(0.0); } }
        let mut s = self.scroll; let (old, top) = ui.scroll(body, &mut s, total); let top = top + 8.0; let area = rect(gut, body.y, body.w - gut - 12.0, body.h); let h = ui.hit(7, rect(0.0, body.y, body.w - 12.0, body.h), false); if ui.over(area) { ui.cursor = 9; }
        if h.held && (ui.down || ui.pressed) { let y = (((ui.mouse.1 - top) / lh).max(0.0) as usize).min(self.lines.len() - 1); let p = (y, unvis(&self.lines[y], (ui.mouse.0 - gut + self.hx) / cw)); if ui.pressed { ui.focus = None; self.typing = false; self.want = None; if ui.dbl { let c: Vec<char> = self.lines[y].chars().collect(); let w = |c: char| c.is_alphanumeric() || c == '_'; let (mut a, mut b) = (p.1.min(c.len()), p.1.min(c.len())); while a > 0 && w(c[a - 1]) { a -= 1 } while b < c.len() && w(c[b]) { b += 1 } self.anchor = (y, a); self.cur = (y, b); } else { self.cur = p; if ui.mods & keys::SHIFT == 0 { self.anchor = p; } } } else if ui.down && p != self.cur && self.last_drag(p) { self.cur = p; } }
        let (a, b) = self.sel(); let q = self.find.clone().unwrap_or_default().to_lowercase();
        for y in ((body.y - top) / lh).max(0.0) as usize..self.lines.len().min(((body.bottom() - top) / lh) as usize + 1) {
            let py = top + y as f32 * lh; let ln = &self.lines[y]; let here = y == self.cur.0; if here && a == b { ui.cv.fill(rect(0.0, py, body.w, lh), t.hover); } let ty = py + (lh - font::line_h(self.size)) / 2.0;
            let n = (y + 1).to_string(); ui.cv.text(gut - cw * (n.len() as f32 + 1.4), ty, self.size, Weight::Mono, if here { t.dim } else { alpha(t.faint, 0.7) }, &n); let oc = ui.cv.push_clip(area); let x0 = gut - self.hx;
            if !q.is_empty() { let low = ln.to_lowercase(); let mut k = 0; while let Some(i) = low[k..].find(&q) { let s = len(&low[..k + i]); let (xa, xb) = (vis(ln, s) as f32 * cw, vis(ln, s + len(&q)) as f32 * cw); ui.cv.rrect(rect(x0 + xa, py + 1.0, xb - xa, lh - 2.0), 3.0, 0x50f2b73f); k += i + q.len(); } }
            if a != b && y >= a.0 && y <= b.0 { let xa = if y == a.0 { vis(ln, a.1) as f32 * cw } else { 0.0 }; let xb = if y == b.0 { vis(ln, b.1) as f32 * cw } else { (vis(ln, len(ln)) as f32 + 0.6) * cw }; ui.cv.fill(rect(x0 + xa, py, xb - xa, lh), alpha(t.accent, 0.32)); }
            let col = self.paint(ln, &t); let mut v = 0; let mut buf = [0; 4]; for (i, ch) in ln.chars().enumerate() { let x = x0 + v as f32 * cw; if x > body.w { break; } if ch == '\t' { v = (v / 4 + 1) * 4; continue; } v += 1; if ch != ' ' && x + cw > gut { ui.cv.text(x, ty, self.size, Weight::Mono, col[i], ch.encode_utf8(&mut buf)); } }
            if here && ui.active && ui.focus.is_none() { ui.cv.fill(rect(x0 + vis(ln, self.cur.1) as f32 * cw - 0.5, py + 2.0, 2.0, lh - 4.0), t.accent); } ui.cv.clip = oc;
        }
        ui.end_scroll(body, &s, total, old); self.scroll = s;
        ui.cv.fill(foot, t.side); ui.cv.fill(rect(0.0, foot.y, ui.w, 1.0), t.line); let wc: usize = if self.wide == 0 { self.lines.iter().map(|l| l.split_whitespace().count()).sum::<usize>() + 1 } else { self.wide }; self.wide = wc;
        let st = format!("Line {}, column {}", self.cur.0 + 1, self.cur.1 + 1); ui.cv.text_in(rect(14.0, foot.y, 260.0, foot.h), Align::Left, 12.0, Weight::Regular, t.dim, &st); ui.cv.text_in(rect(ui.w - 214.0, foot.y, 200.0, foot.h), Align::Right, 12.0, Weight::Regular, t.dim, &format!("{} word{}", wc - 1, if wc == 2 { "" } else { "s" })); let ms = if self.dlg == Dlg::Problem { "" } else { &self.msg }; ui.cv.text_in(rect(200.0, foot.y, ui.w - 400.0, foot.h), Align::Center, 12.0, Weight::Medium, t.dim, ms);
        ui.unblock(modal); if modal { self.dialog(ui); }
    }
}
impl Editor {
    fn last_drag(&self, _p: Pos) -> bool { true }
    fn dialog(&mut self, ui: &mut Ui) {
        let esc = ui.keys.iter().any(|k| k.code == keys::ESC);
        match self.dlg {
            Dlg::SaveAs => {
                let r = ui.dialog(420.0, 188.0, "Save as"); let mut n = self.name.clone(); let (_, sub) = ui.field(rect(r.x, r.y + 2.0, r.w, 34.0), "sname", &mut n, "File name", false); self.name = n; ui.dim(rect(r.x, r.y + 42.0, r.w, 20.0), if self.name.starts_with('/') { "Saved at this exact location." } else { "Saved in your Documents folder." });
                if ui.btn(rect(r.right() - 200.0, r.bottom() - 32.0, 94.0, 32.0), "Cancel", Kind::Plain) || esc { self.dlg = Dlg::None; self.quit = false; ui.focus = None; }
                if (ui.btn(rect(r.right() - 98.0, r.bottom() - 32.0, 98.0, 32.0), "Save", Kind::Primary) || sub) && !self.name.trim().is_empty() {
                    let d = PathBuf::from(crate::config::home()).join("Documents"); let p = if self.name.starts_with('/') { PathBuf::from(self.name.trim()) } else { let _ = fs::create_dir_all(&d); d.join(self.name.trim()) };
                    if p.exists() && Some(&p) != self.path.as_ref() && !self.after { self.after = true; self.msg = "replace".into(); } else { self.after = false; self.path = Some(p); self.dlg = Dlg::None; ui.focus = None; self.save(); }
                }
                if self.after { let c = ui.t.danger; ui.text(r.x, r.y + 62.0, 12.5, Weight::Medium, c, "That file exists. Save again to replace it."); }
            }
            Dlg::Close => {
                let r = ui.dialog(430.0, 168.0, "Save your changes?"); ui.para(r.x, r.y, r.w, "Changes you made since the last save will be lost if you do not save them.");
                if ui.btn(rect(r.x, r.bottom() - 32.0, 110.0, 32.0), "Don't Save", Kind::Danger) { std::process::exit(0); } if ui.btn(rect(r.right() - 196.0, r.bottom() - 32.0, 92.0, 32.0), "Cancel", Kind::Plain) || esc { self.dlg = Dlg::None; } if ui.btn(rect(r.right() - 96.0, r.bottom() - 32.0, 96.0, 32.0), "Save", Kind::Primary) { self.dlg = Dlg::None; self.quit = true; self.save(); if self.dlg == Dlg::SaveAs { ui.focus_field("sname", Some(8)); } }
            }
            Dlg::Problem => { let r = ui.dialog(420.0, 160.0, "Something went wrong"); let m = self.msg.clone(); ui.para(r.x, r.y, r.w, &m); if ui.btn(rect(r.right() - 96.0, r.bottom() - 32.0, 96.0, 32.0), "Close", Kind::Primary) || esc { self.dlg = Dlg::None; self.msg.clear(); self.quit = false; } }
            Dlg::None => {}
        }
        ui.again |= self.dlg == Dlg::None;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edit_undo_redo() {
        let mut e = Editor::new(""); for c in "hi you".chars() { e.insert(&c.to_string(), true); } e.insert("\nzwei\ndrei", false); assert_eq!(e.lines, ["hi you", "zwei", "drei"]);
        e.anchor = (0, 2); e.cur = (2, 1); assert_eq!(e.get((0, 2), (2, 1)), " you\nzwei\nd"); e.insert("é", false); assert_eq!(e.lines, ["hiérei"]);
        e.step(true); assert_eq!(e.lines, ["hi you", "zwei", "drei"]); e.step(true); assert_eq!(e.lines, ["hi you"]); e.step(true); assert_eq!(e.lines, ["hi"]); e.step(true); assert_eq!(e.lines, [""]);
        for _ in 0..4 { e.step(false); } assert_eq!(e.lines, ["hiérei"]);
    }
    #[test]
    fn save_keeps_line_endings_and_mode() {
        use std::os::unix::fs::PermissionsExt; let p = std::env::temp_dir().join(format!("meridian-ed-{}.txt", std::process::id())); fs::write(&p, "a\r\nb\r\n").unwrap(); fs::set_permissions(&p, fs::Permissions::from_mode(0o640)).unwrap();
        let mut e = Editor::new(p.to_str().unwrap()); e.insert("X", false); assert!(e.save()); assert_eq!(fs::read(&p).unwrap(), b"Xa\r\nb\r\n"); assert_eq!(fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o640);
        fs::write(&p, [0xff, 0xfe, 0]).unwrap(); let e = Editor::new(p.to_str().unwrap()); assert!(e.path.is_none() && e.dlg == Dlg::Problem); fs::remove_file(&p).unwrap();
    }
    #[test]
    fn tabs_map_both_ways() { assert_eq!(vis("\ta", 1), 4); assert_eq!(unvis("\ta", 4.2), 1); assert_eq!(unvis("abc", 9.0), 3); }
}
