//! Formatted text: lays out the Markdown that language models write, and draws it.
use super::Ui;
use crate::gfx::icons::icon;
use crate::gfx::*;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ink { Text, Dim, Accent }
#[derive(Clone, Debug)]
pub enum Piece { Text { x: f32, y: f32, size: f32, w: Weight, ink: Ink, s: String, link: String }, Code { r: Rect, s: String }, Chip(Rect), Bar(Rect), Line(Rect), Cell(Rect, bool) }
#[derive(Clone, Debug, Default)]
pub struct Doc { pub h: f32, pub v: Vec<Piece> }
#[derive(Clone, PartialEq)]
struct Run { s: String, bold: bool, soft: bool, code: bool, link: String }

/// Split a line into runs: **bold**, *soft*, `code` and [links](https://…). Marks without a partner stay as they are.
fn runs(t: &str) -> Vec<Run> {
    let c: Vec<char> = t.chars().collect(); let mut v: Vec<Run> = vec![]; let mut cur = String::new(); let (mut bold, mut soft) = (false, false); let mut i = 0;
    let find = |from: usize, m: &[char]| (from..(c.len() + 1).saturating_sub(m.len())).find(|k| c[*k..*k + m.len()] == *m); let word = |i: usize| c.get(i).is_some_and(|x| x.is_alphanumeric());
    while i < c.len() {
        let mut put = |cur: &mut String, r: Option<Run>, bold, soft| { if !cur.is_empty() { v.push(Run { s: std::mem::take(cur), bold, soft, code: false, link: String::new() }); } if let Some(r) = r { v.push(r); } };
        match c[i] {
            '\\' if c.get(i + 1).is_some_and(|x| x.is_ascii_punctuation()) => { cur.push(c[i + 1]); i += 2; continue; }
            '`' => { let n = c[i..].iter().take_while(|x| **x == '`').count(); let m = vec!['`'; n]; if let Some(e) = find(i + n, &m) { let s: String = c[i + n..e].iter().collect(); put(&mut cur, Some(Run { s: if s.len() > 2 && s.starts_with(' ') && s.ends_with(' ') { s[1..s.len() - 1].into() } else { s }, bold, soft, code: true, link: String::new() }), bold, soft); i = e + n; continue; } }
            '*' | '_' if c.get(i + 1) == Some(&c[i]) => { let m = [c[i]; 2]; if bold || (c.get(i + 2).is_some_and(|x| !x.is_whitespace()) && find(i + 3, &m).is_some()) { put(&mut cur, None, bold, soft); bold = !bold; i += 2; continue; } }
            '*' | '_' if !(c[i] == '_' && i > 0 && word(i - 1) && word(i + 1)) => { let m = [c[i]]; if (soft && i > 0 && !c[i - 1].is_whitespace()) || (!soft && c.get(i + 1).is_some_and(|x| !x.is_whitespace()) && find(i + 2, &m).is_some_and(|e| !c[e - 1].is_whitespace())) { put(&mut cur, None, bold, soft); soft = !soft; i += 1; continue; } }
            '[' => if let Some(m) = find(i + 1, &[']', '(']) { if let Some(e) = find(m + 2, &[')']) { let u: String = c[m + 2..e].iter().collect(); let l: String = c[i + 1..m].iter().collect(); if !u.contains(char::is_whitespace) && !l.contains('[') { let web = u.starts_with("https://") || u.starts_with("http://"); put(&mut cur, Some(Run { s: l.replace(['*', '`'], ""), bold, soft, code: false, link: if web { u } else { String::new() } }), bold, soft); i = e + 1; continue; } } },
            'h' if !(i > 0 && word(i - 1)) && (c[i..].starts_with(&['h', 't', 't', 'p', 's', ':', '/', '/']) || c[i..].starts_with(&['h', 't', 't', 'p', ':', '/', '/'])) => { let mut e = i; while e < c.len() && !c[e].is_whitespace() && !"<>\"'`|*".contains(c[e]) { e += 1; } while e > i + 9 && ".,;:!?)".contains(c[e - 1]) { e -= 1; } let u: String = c[i..e].iter().collect(); put(&mut cur, Some(Run { s: u.clone(), bold, soft, code: false, link: u }), bold, soft); i = e; continue; }
            _ => {}
        }
        cur.push(c[i]); i += 1;
    }
    if !cur.is_empty() { v.push(Run { s: cur, bold, soft, code: false, link: String::new() }); } v
}
impl Doc {
    /// Width that the text really takes up.
    pub fn w(&self) -> f32 { self.v.iter().map(|p| if let Piece::Text { x, size, w, s, .. } = p { x + font::width(s, *size, *w) } else { 0.0 }).fold(0.0, f32::max).ceil() }
    fn para(&mut self, x0: f32, w: f32, size: f32, bold: bool, ink: Ink, t: &str) { let y = self.h; self.h += self.flow(x0, y, w, size, bold, ink, t); }
    /// Lay out one paragraph; returns its height.
    fn flow(&mut self, x0: f32, y0: f32, w: f32, size: f32, bold: bool, ink: Ink, t: &str) -> f32 {
        let lh = (size * 1.5).round(); let (mut x, mut y) = (0.0, y0); let mut gap = false;
        for r in runs(t) {
            let wt = if r.code { Weight::Mono } else if bold || r.bold { Weight::Bold } else { Weight::Regular }; let sz = if r.code { size - 1.0 } else { size }; let ink = if !r.link.is_empty() { Ink::Accent } else if r.soft && ink == Ink::Text { Ink::Dim } else { ink };
            let sp = font::width(" ", size, Weight::Regular); let mut first = true;
            for (k, word) in r.s.split(' ').enumerate() {
                if k > 0 { gap = true; } if word.is_empty() { continue; } let mut word = word.to_string();
                loop {
                    let ww = font::width(&word, sz, wt); let g = if gap && x > 0.0 { sp } else { 0.0 } + if r.code && first && x > 0.0 { 2.0 } else { 0.0 };
                    if x + g + ww <= w || (x == 0.0 && word.chars().count() == 1) { self.word(x0 + x + g, y, sz, wt, ink, &word, &r.link, r.code, lh, !first && g > 0.0); x += g + ww; break; }
                    if ww <= w { x = 0.0; y += lh; gap = false; first = true; continue; }
                    // longer than a whole line: break it where it reaches the edge
                    let room = w - x - g; let mut n = 0; let mut acc = 0.0; for ch in word.chars() { let d = font::width(ch.encode_utf8(&mut [0; 4]), sz, wt); if acc + d > room { break; } acc += d; n += ch.len_utf8(); }
                    if n == 0 && x == 0.0 { n = word.chars().next().unwrap().len_utf8(); } if n > 0 { let (a, b) = word.split_at(n); self.word(x0 + x + g, y, sz, wt, ink, a, &r.link, r.code, lh, false); word = b.into(); } x = 0.0; y += lh; gap = false; first = true; if word.is_empty() { break; }
                }
                gap = false; first = false;
            }
            if r.code { x += 3.0; } if r.s.ends_with(' ') { gap = true; }
        }
        y + lh - y0
    }
    fn word(&mut self, x: f32, y: f32, size: f32, w: Weight, ink: Ink, s: &str, link: &str, code: bool, lh: f32, join: bool) {
        let ty = y + (lh - font::line_h(size)) / 2.0; let ww = font::width(s, size, w);
        if code { if let (true, Some(Piece::Chip(r))) = (join, self.v.iter_mut().rev().find(|p| matches!(p, Piece::Chip(_)))) { r.w = x + ww + 3.0 - r.x; } else { self.v.push(Piece::Chip(rect(x - 3.0, y + 1.0, ww + 6.0, lh - 2.0))); } }
        // words of one run on one line become one piece, which keeps drawing fast
        if join { if let Some(Piece::Text { s: p, y: py, w: pw, size: ps, .. }) = self.v.iter_mut().rev().find(|p| matches!(p, Piece::Text { .. })) { if *py == ty && *pw == w && *ps == size && w != Weight::Mono { p.push(' '); p.push_str(s); return; } } }
        self.v.push(Piece::Text { x, y: ty, size, w, ink, s: s.into(), link: link.into() });
    }
    fn code(&mut self, x: f32, w: f32, t: &str) {
        let a = font::mono_advance(12.5); let n = (((w - 24.0) / a) as usize).max(4); let y0 = self.h; let mut y = y0 + 10.0; let mut v = vec![]; let cs = t.trim_end().replace('\t', "    ");
        for l in cs.lines() { let c: Vec<char> = l.chars().collect(); for k in 0..c.len().div_ceil(n).max(1) { let s: String = c[(k * n).min(c.len())..((k + 1) * n).min(c.len())].iter().collect(); if !s.trim().is_empty() { v.push(Piece::Text { x: x + 12.0, y, size: 12.5, w: Weight::Mono, ink: Ink::Text, s, link: String::new() }); } y += 18.0; } }
        self.v.push(Piece::Code { r: rect(x, y0, w, y + 8.0 - y0), s: cs }); self.v.append(&mut v); self.h = y + 8.0;
    }
    fn table(&mut self, x: f32, w: f32, rows: &[Vec<String>]) {
        let n = rows.iter().map(|r| r.len()).max().unwrap_or(1).max(1); let plain = |s: &str| runs(s).into_iter().map(|r| r.s).collect::<String>();
        let mut ws: Vec<f32> = (0..n).map(|c| rows.iter().map(|r| r.get(c).map_or(0.0, |s| font::width(&plain(s), 13.5, Weight::Bold))).fold(24.0, f32::max) + 22.0).collect(); let sum: f32 = ws.iter().sum();
        if sum > w { // narrow columns keep their width; wide ones share what is left
            let fair = w / n as f32; let small: f32 = ws.iter().filter(|c| **c <= fair).sum(); let big: f32 = ws.iter().filter(|c| **c > fair).sum(); for c in ws.iter_mut() { if *c > fair { *c = (*c / big * (w - small)).max(40.0); } } }
        for (i, r) in rows.iter().enumerate() {
            let y = self.h; let at = self.v.len(); let mut h = 0.0f32; let mut cx = x; for (c, cw) in ws.iter().enumerate() { let s = r.get(c).cloned().unwrap_or_default(); h = h.max(self.flow(cx + 11.0, y + 5.0, cw - 20.0, 13.5, i == 0, Ink::Text, &s)); cx += cw; }
            let q = rect(x, y, cx - x, h + 10.0); self.v.insert(at, Piece::Cell(q, i == 0)); self.h = q.bottom();
        }
    }
}
/// Lay out Markdown for a column of this width.
pub fn markdown(t: &str, w: f32) -> Doc {
    let mut d = Doc::default(); let ls: Vec<&str> = t.lines().collect(); let mut i = 0; let mut para = String::new();
    let gap = |d: &mut Doc, g: f32| if d.h > 0.0 { d.h += g };
    macro_rules! done { () => { if !para.is_empty() { gap(&mut d, 8.0); let p = std::mem::take(&mut para); d.para(0.0, w, 14.0, false, Ink::Text, &p); } } }
    let mut in_list = false;
    while i < ls.len() {
        let l = ls[i]; let s = l.trim(); let ind = (l.len() - l.trim_start().len()).min(24) as f32;
        if s.starts_with("```") || s.starts_with("~~~") { done!(); let f = &s[..3]; let mut b = vec![]; i += 1; while i < ls.len() && !ls[i].trim_start().starts_with(f) { b.push(ls[i]); i += 1; } i += 1; gap(&mut d, 9.0); let x = if in_list { 20.0 } else { 0.0 }; d.code(x, w - x, &b.join("\n")); continue; }
        if s.is_empty() { done!(); in_list = in_list && ls[i + 1..].iter().find(|l| !l.trim().is_empty()).is_some_and(|l| l.starts_with([' ', '-', '*', '+']) || l.starts_with(|c: char| c.is_ascii_digit())); i += 1; continue; }
        let hs = s.bytes().take_while(|b| *b == b'#').count(); if (1..=6).contains(&hs) && s[hs..].starts_with(' ') { done!(); in_list = false; gap(&mut d, if hs < 3 { 16.0 } else { 12.0 }); d.para(0.0, w, [19.0, 17.0, 15.0, 14.0, 14.0, 14.0][hs - 1], true, Ink::Text, s[hs..].trim().trim_end_matches('#').trim_end()); i += 1; continue; }
        if s.len() > 2 && ["-", "*", "_"].iter().any(|c| s.replace(' ', "").replace(c, "").is_empty()) { done!(); gap(&mut d, 12.0); let y = d.h; d.v.push(Piece::Line(rect(0.0, y, w, 1.0))); d.h += 5.0; i += 1; continue; }
        if s.starts_with('|') && ls.get(i + 1).is_some_and(|n| n.contains("--") && n.trim().chars().all(|c| "|-: ".contains(c))) {
            done!(); let row = |l: &str| l.trim().trim_matches('|').replace("\\|", "\u{1}").split('|').map(|c| c.trim().replace('\u{1}', "|")).collect::<Vec<String>>(); let mut rows = vec![row(s)]; i += 2; while i < ls.len() && ls[i].trim().starts_with('|') { rows.push(row(ls[i])); i += 1; } gap(&mut d, 9.0); d.table(0.0, w, &rows); continue; }
        if let Some(q) = s.strip_prefix('>') { done!(); let mut b = vec![q.trim().to_string()]; i += 1; while i < ls.len() && ls[i].trim().starts_with('>') { b.push(ls[i].trim()[1..].trim().into()); i += 1; } gap(&mut d, 8.0); let y = d.h; for p in b.join("\n").split("\n\n") { d.para(14.0, w - 14.0, 14.0, false, Ink::Dim, &p.replace('\n', " ")); } let h = d.h - y; d.v.push(Piece::Bar(rect(0.0, y, 3.0, h))); continue; }
        let num = s.bytes().take_while(|b| b.is_ascii_digit()).count(); let bullet = s.starts_with("- ") || s.starts_with("* ") || s.starts_with("+ ") || s.starts_with("• "); let number = (1..=4).contains(&num) && (s[num..].starts_with(". ") || s[num..].starts_with(") "));
        if bullet || number {
            done!(); let g = if in_list { 3.0 } else { 7.0 }; gap(&mut d, g); in_list = true; let x = (ind / 2.0).floor() * 9.0; let mut b = if bullet { s[s.char_indices().nth(2).map_or(s.len(), |c| c.0)..].to_string() } else { s[num + 2..].to_string() }; i += 1;
            while i < ls.len() { let n = ls[i].trim(); let k = n.bytes().take_while(|b| b.is_ascii_digit()).count(); if n.is_empty() || !ls[i].starts_with(' ') || n.starts_with(['-', '*', '+', '#', '|', '>', '`']) || (k > 0 && n[k..].starts_with(['.', ')'])) { break; } b.push(' '); b.push_str(n); i += 1; }
            let y = d.h; let (mark, mw) = if bullet { match b.get(..4) { Some("[ ] ") => { b.drain(..4); ("☐".to_string(), 20.0) } Some("[x] " | "[X] ") => { b.drain(..4); ("✓".to_string(), 20.0) } _ => ("•".to_string(), 16.0) } } else { (format!("{}.", &s[..num]), 10.0 + num as f32 * 9.0) };
            d.v.push(Piece::Text { x: x + 3.0, y: y + 2.0, size: 14.0, w: Weight::Regular, ink: Ink::Dim, s: mark, link: String::new() }); d.para(x + mw + 4.0, w - x - mw - 4.0, 14.0, false, Ink::Text, &b); continue;
        }
        in_list = false; if !para.is_empty() { para.push(' '); } para.push_str(s); i += 1; if l.ends_with("  ") { done!(); }
    }
    done!(); d
}
/// Lay out text as it is, line by line.
pub fn plain(t: &str, w: f32, size: f32, wt: Weight) -> Doc {
    let mut d = Doc::default(); let lh = (size * 1.45).round(); let mono = wt == Weight::Mono; let n = ((w / font::mono_advance(size)) as usize).max(4);
    for l in t.trim_end().replace('\t', "    ").lines() {
        let v: Vec<String> = if mono { let c: Vec<char> = l.chars().collect(); c.chunks(n).map(|c| c.iter().collect()).collect() } else { font::wrap(l, size, wt, w) };
        for s in if v.is_empty() { vec![String::new()] } else { v } { if !s.trim().is_empty() { d.v.push(Piece::Text { x: 0.0, y: d.h + 1.0, size, w: wt, ink: Ink::Text, s, link: String::new() }); } d.h += lh; }
    }
    d
}
/// Draw a laid-out text at a place; returns the link that was clicked.
pub fn draw(ui: &mut Ui, d: &Doc, x: f32, y: f32, top: Ink) -> Option<String> {
    let t = ui.t.clone(); let mut hit = None; let clip = ui.cv.clip; let s = ui.cv.scale; let (lo, hi) = (clip.y0 as f32 / s - 40.0, clip.y1 as f32 / s + 4.0);
    for p in &d.v {
        match p {
            Piece::Text { x: a, y: b, size, w, ink, s, link } => {
                let (a, b) = (x + a, y + b); if b < lo || b > hi { continue; } let c = match if *ink == Ink::Text { top } else { *ink } { Ink::Text => t.text, Ink::Dim => t.dim, Ink::Accent => t.accent };
                ui.cv.text(a, b, *size, *w, c, s);
                if !link.is_empty() { let r = rect(a, b - 1.0, font::width(s, *size, *w), size * 1.4); let h = ui.hit(super::ui::hash(link) ^ (a as u64) << 16 ^ b as u64, r, false); ui.kind("link", s); if h.hot { ui.cursor = 4; ui.cv.fill(rect(r.x, r.bottom() - 2.0, r.w, 1.0), c); ui.tip = Some(link.clone()); } if h.clicked { hit = Some(link.clone()); } }
            }
            Piece::Code { r, s } => { let q = r.offset(x, y); if q.bottom() < lo || q.y > hi { continue; } ui.cv.rrect(q, 9.0, t.field); ui.cv.stroke_rrect(q, 9.0, 1.0, t.line); let b = rect(q.right() - 32.0, q.y + 5.0, 26.0, 26.0); if ui.over(q) && ui.icon_btn(b, "copy", false, true) { ui.copy(s); } else { icon(&mut ui.cv, "copy", b.cx(), b.cy(), 15.0, t.faint); } }
            Piece::Chip(r) => ui.cv.rrect(r.offset(x, y), 4.0, t.press), Piece::Bar(r) => ui.cv.rrect(r.offset(x, y), 1.5, t.faint), Piece::Line(r) => ui.cv.fill(r.offset(x, y), t.line),
            Piece::Cell(r, head) => { let q = r.offset(x, y); if *head { ui.cv.fill(q, t.hover); } ui.cv.fill(rect(q.x, q.bottom() - 1.0, q.w, 1.0), t.line); }
        }
    }
    hit
}

#[cfg(test)]
mod tests {
    use super::*;
    fn said(d: &Doc) -> String { let mut v: Vec<(i32, i32, String)> = d.v.iter().filter_map(|p| if let Piece::Text { x, y, s, .. } = p { Some((*y as i32, *x as i32, s.clone())) } else { None }).collect(); v.sort(); v.into_iter().map(|x| x.2).collect::<Vec<_>>().join("/") }
    #[test]
    fn marks() {
        let r = |s: &str| runs(s).into_iter().map(|r| format!("{}{}{}{}{}", r.s, if r.bold { "+b" } else { "" }, if r.soft { "+i" } else { "" }, if r.code { "+c" } else { "" }, if r.link.is_empty() { String::new() } else { format!("+{}", r.link) })).collect::<Vec<_>>().join("|");
        assert_eq!(r("a **b** *c* `d`"), "a |b+b| |c+i| |d+c"); assert_eq!(r("2 * 3 * 4 and snake_case_name"), "2 * 3 * 4 and snake_case_name"); assert_eq!(r("**open"), "**open"); assert_eq!(r("[x](https://a.b/c_d) y"), "x+https://a.b/c_d| y");
        assert_eq!(r("[x](javascript:1)"), "x"); assert_eq!(r("see https://a.b/c, ok"), "see |https://a.b/c+https://a.b/c|, ok"); assert_eq!(r("`a*b*`*"), "a*b*+c|*"); assert_eq!(r("***"), "***"); assert_eq!(r("\\*no\\*"), "*no*"); assert_eq!(r("**é** ü"), "é+b| ü");
    }
    #[test]
    fn layout() {
        let d = markdown("# Title\n\nSome *text* here.\nMore.\n\n- one\n- two\n  - deep\n1. first\n\n```sh\nls -la\n\necho\n```\n\n| A | B |\n|---|---|\n| 1 | **2** |\n\n> quote\n\n---\nend", 400.0); let s = said(&d);
        for w in ["Title", "one", "deep", "ls -la", "echo", "quote", "end", "1.", "2"] { assert!(s.contains(w), "{w}: {s}"); } assert!(!s.contains('#') && !s.contains("**") && !s.contains("```") && !s.contains("---"), "{s}"); assert!(d.h > 200.0 && d.h < 600.0);
        // nothing sticks out, whatever the width, and odd input never fails
        for t in [&"word ".repeat(80), &"x".repeat(500), "|a|b|\n|--|--|\n|c", "```", "- ", "1. ", ">", "**", "[a](", "| | |\n|-|-|", "#", "- [ ] x", "•", "• é", "- é"] { for w in [60.0, 300.0] { for p in markdown(t, w).v { if let Piece::Text { x, s, size, w: wt, .. } = &p { assert!(x + font::width(s, *size, *wt) <= w + 24.0, "{t:?} {w} {p:?}"); } } } }
    }
}
