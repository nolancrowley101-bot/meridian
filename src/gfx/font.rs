//! TrueType parser, glyph cache and text drawing.
use super::path::{rasterize, Mask, Path};
use super::{Canvas, Color};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Weight { Regular, Medium, Bold, Mono, MonoBold }

struct Font { d: &'static [u8], glyf: usize, loca: usize, long: bool, hmtx: usize, nhm: usize, cmap: HashMap<u32, u16>, upm: f32, asc: f32, desc: f32, nglyph: usize }

fn u16(d: &[u8], o: usize) -> u16 { if o + 2 <= d.len() { u16::from_be_bytes([d[o], d[o + 1]]) } else { 0 } }
fn i16(d: &[u8], o: usize) -> i16 { u16(d, o) as i16 }
fn u32(d: &[u8], o: usize) -> u32 { (u16(d, o) as u32) << 16 | u16(d, o + 2) as u32 }

impl Font {
    fn new(d: &'static [u8]) -> Font {
        let t: HashMap<&[u8], usize> = (0..u16(d, 4) as usize).map(|i| (&d[12 + i * 16..16 + i * 16], u32(d, 20 + i * 16) as usize)).collect();
        let (head, hhea, cm) = (t[&b"head"[..]], t[&b"hhea"[..]], t[&b"cmap"[..]]);
        let mut cmap = HashMap::new();
        for i in 0..u16(d, cm + 2) as usize {
            let s = cm + u32(d, cm + 8 + i * 8) as usize;
            match u16(d, s) {
                4 => {
                    let n = u16(d, s + 6) as usize / 2;
                    for k in 0..n {
                        let (end, start) = (u16(d, s + 14 + k * 2) as u32, u16(d, s + 16 + n * 2 + k * 2) as u32);
                        let (delta, ro) = (u16(d, s + 16 + n * 4 + k * 2), s + 16 + n * 6 + k * 2);
                        let r = u16(d, ro) as usize;
                        if start == 0xffff { continue; }
                        for c in start..=end {
                            let g = if r == 0 { (c as u16).wrapping_add(delta) } else {
                                let g = u16(d, ro + r + (c - start) as usize * 2);
                                if g == 0 { 0 } else { g.wrapping_add(delta) }
                            };
                            if g != 0 { cmap.insert(c, g); }
                        }
                    }
                }
                12 => for k in 0..u32(d, s + 12) as usize {
                    let o = s + 16 + k * 12;
                    for c in u32(d, o)..=u32(d, o + 4) { cmap.insert(c, (u32(d, o + 8) + c - u32(d, o)) as u16); }
                },
                _ => {}
            }
        }
        Font { d, glyf: t[&b"glyf"[..]], loca: t[&b"loca"[..]], long: u16(d, head + 50) == 1, hmtx: t[&b"hmtx"[..]], nhm: u16(d, hhea + 34) as usize, cmap,
            upm: u16(d, head + 18) as f32, asc: i16(d, hhea + 4) as f32, desc: -(i16(d, hhea + 6) as f32), nglyph: u16(d, t[&b"maxp"[..]] + 4) as usize }
    }
    fn advance(&self, g: u16) -> f32 { u16(self.d, self.hmtx + (g as usize).min(self.nhm - 1) * 4) as f32 / self.upm }
    fn outline(&self, g: u16, depth: u8) -> Path {
        let d = self.d;
        let mut p = Path::new();
        if g as usize >= self.nglyph || depth > 5 { return p; }
        let loc = |i: usize| if self.long { u32(d, self.loca + i * 4) as usize } else { u16(d, self.loca + i * 2) as usize * 2 };
        let (o, e) = (loc(g as usize), loc(g as usize + 1));
        if e <= o { return p; }
        let o = self.glyf + o;
        let nc = i16(d, o);
        if nc < 0 {
            let mut q = o + 10;
            loop {
                let (fl, gi) = (u16(d, q), u16(d, q + 2)); q += 4;
                let (dx, dy) = if fl & 1 != 0 { q += 4; (i16(d, q - 4) as f32, i16(d, q - 2) as f32) } else { q += 2; (d[q - 2] as i8 as f32, d[q - 1] as i8 as f32) };
                let f = |o: usize| i16(d, o) as f32 / 16384.0;
                let (mut a, mut b, mut c, mut e) = (1.0, 0.0, 0.0, 1.0);
                if fl & 8 != 0 { a = f(q); e = a; q += 2 } else if fl & 0x40 != 0 { a = f(q); e = f(q + 2); q += 4 }
                else if fl & 0x80 != 0 { a = f(q); b = f(q + 2); c = f(q + 4); e = f(q + 6); q += 8 }
                for (v, cl) in self.outline(gi, depth + 1).subs { p.subs.push((v.into_iter().map(|(x, y)| (a * x + c * y + dx, b * x + e * y + dy)).collect(), cl)); }
                if fl & 0x20 == 0 { break; }
            }
            return p;
        }
        let nc = nc as usize;
        let ends: Vec<usize> = (0..nc).map(|i| u16(d, o + 10 + i * 2) as usize).collect();
        let n = ends.last().map_or(0, |e| e + 1);
        let mut q = o + 10 + nc * 2; q += 2 + u16(d, q) as usize;
        let mut fl = Vec::with_capacity(n);
        while fl.len() < n { let f = d[q]; q += 1; fl.push(f); if f & 8 != 0 { for _ in 0..d[q] { fl.push(f) } q += 1; } }
        let mut coord = |short: u8, same: u8| -> Vec<f32> {
            let mut v = 0i32;
            fl[..n].iter().map(|f| {
                if f & short != 0 { v += if f & same != 0 { d[q] as i32 } else { -(d[q] as i32) }; q += 1 }
                else if f & same == 0 { v += i16(d, q) as i32; q += 2 }
                v as f32
            }).collect()
        };
        let xs = coord(2, 16); let ys = coord(4, 32);
        let mut s = 0;
        for e in ends {
            let m = e + 1 - s;
            if m >= 2 {
                let pt = |i: usize| { let k = s + i % m; (xs[k], ys[k], fl[k] & 1 != 0) };
                let mid = |a: (f32, f32, bool), b: (f32, f32, bool)| ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
                let (st, first) = match (0..m).find(|&i| pt(i).2) { Some(i) => (i, (pt(i).0, pt(i).1)), None => (0, mid(pt(m - 1), pt(0))) };
                let base = if pt(st).2 { 1 } else { 0 };
                p.move_to(first.0, first.1);
                let mut i = base;
                while i < m + base {
                    let a = pt(st + i);
                    if a.2 { p.line_to(a.0, a.1) } else {
                        let last = i + 1 >= m + base;
                        let b = if last { (first.0, first.1, true) } else { pt(st + i + 1) };
                        if b.2 { p.quad_to(a.0, a.1, b.0, b.1); i += 1 } else { let c = mid(a, b); p.quad_to(a.0, a.1, c.0, c.1) }
                    }
                    i += 1;
                }
                p.close();
            }
            s = e + 1;
        }
        p
    }
}

struct Cache { fonts: Vec<Font>, glyphs: HashMap<(u8, u16, u16, u8), Rc<Mask>> }
thread_local!(static C: RefCell<Cache> = RefCell::new(Cache {
    fonts: vec![Font::new(include_bytes!("../../assets/fonts/Sans-Regular.ttf")), Font::new(include_bytes!("../../assets/fonts/Sans-Medium.ttf")), Font::new(include_bytes!("../../assets/fonts/Sans-SemiBold.ttf")),
        Font::new(include_bytes!("../../assets/fonts/Mono-Regular.ttf")), Font::new(include_bytes!("../../assets/fonts/Mono-Bold.ttf"))],
    glyphs: HashMap::new() }));

fn idx(w: Weight) -> usize { w as usize }
/// Tighten letters slightly as size grows, as Inter's designer recommends.
fn tracking(w: Weight, size: f32) -> f32 { if matches!(w, Weight::Mono | Weight::MonoBold) { 0.0 } else { size * -0.0223 * (1.0 - (-0.0055 * size * size / 10.0).exp()).clamp(0.0, 1.0) } }

pub fn line_h(size: f32) -> f32 { size * 1.21 }
pub fn mono_advance(size: f32) -> f32 { C.with(|c| { let c = c.borrow(); let f = &c.fonts[3]; f.advance(f.cmap[&('0' as u32)]) * size }) }

pub fn width(s: &str, size: f32, w: Weight) -> f32 {
    C.with(|c| {
        let c = c.borrow(); let f = &c.fonts[idx(w)]; let t = tracking(w, size);
        s.chars().map(|ch| f.advance(f.cmap.get(&(ch as u32)).copied().unwrap_or(0)) * size + t).sum()
    })
}
pub fn ellipsize(s: &str, size: f32, w: Weight, max: f32) -> String {
    if width(s, size, w) <= max + 0.5 { return s.to_string(); }
    let mut out: String = s.to_string();
    while out.pop().is_some() { if width(&out, size, w) + width("…", size, w) <= max { return out.trim_end().to_string() + "…"; } }
    String::new()
}
/// Break text into lines no wider than `max`.
pub fn wrap(s: &str, size: f32, w: Weight, max: f32) -> Vec<String> {
    let mut out = vec![];
    for para in s.split('\n') {
        let mut line = String::new();
        for word in para.split(' ') {
            let cand = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
            if width(&cand, size, w) > max && !line.is_empty() { out.push(std::mem::replace(&mut line, word.to_string())); } else { line = cand; }
        }
        out.push(line);
    }
    out
}
pub fn draw(cv: &mut Canvas, x: f32, y: f32, size: f32, w: Weight, color: Color, s: &str) -> f32 {
    let k = cv.scale;
    let mut pen = x * k;
    let px = size * k;
    let t = tracking(w, size) * k;
    let (base, vis) = C.with(|c| {
        let c = c.borrow(); let f = &c.fonts[idx(w)];
        let content = (f.asc + f.desc) / f.upm * px;
        (((y * k) + (line_h(size) * k - content) / 2.0 + f.asc / f.upm * px).round(), y * k < cv.clip.y1 as f32 && (y + size * 1.5) * k > cv.clip.y0 as f32)
    });
    for ch in s.chars() {
        let (m, adv) = C.with(|c| {
            let c = &mut *c.borrow_mut(); let f = &c.fonts[idx(w)];
            let g = f.cmap.get(&(ch as u32)).copied().unwrap_or(0);
            let adv = f.advance(g) * px;
            if !vis || pen > cv.clip.x1 as f32 || pen + adv * 2.0 < cv.clip.x0 as f32 { return (None, adv); }
            let sub = ((pen - pen.floor()) * 4.0) as u8;
            let key = (idx(w) as u8, g, (px * 8.0) as u16, sub);
            if c.glyphs.len() > 6000 { c.glyphs.clear(); }
            let m = c.glyphs.entry(key).or_insert_with(|| {
                let mut o = f.outline(g, 0);
                for sp in &mut o.subs { for q in &mut sp.0 { q.1 = -q.1; } }
                Rc::new(rasterize(&o, px / f.upm, sub as f32 / 4.0, 0.0))
            }).clone();
            (Some(m), adv)
        });
        if let Some(m) = m { cv.mask(&m, pen.floor() as i32 + m.x, base as i32 + m.y, color); }
        pen += adv + t;
    }
    pen / k - x
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn metrics_and_ellipsis() {
        assert!(width("iii", 14.0, Weight::Regular) < width("WWW", 14.0, Weight::Regular));
        assert!((width("ab", 13.0, Weight::Mono) - width("ii", 13.0, Weight::Mono)).abs() < 0.01);
        let e = ellipsize("a very long title indeed", 14.0, Weight::Regular, 60.0);
        assert!(e.ends_with('…') && width(&e, 14.0, Weight::Regular) <= 60.0);
        assert_eq!(ellipsize("ok", 14.0, Weight::Regular, 60.0), "ok");
    }
    #[test]
    fn draws_ink() {
        let mut c = Canvas::new(60, 30, 1.0);
        c.text(2.0, 2.0, 20.0, Weight::Bold, 0xffffffff, "Ag");
        assert!(c.px.iter().filter(|p| **p >> 24 > 200).count() > 40);
    }
}
