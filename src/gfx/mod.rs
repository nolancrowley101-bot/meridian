//! Software 2D graphics. Everything on screen is drawn by this module: no GPU or external library needed.
pub mod qr;
pub mod font;
pub mod icons;
pub mod image;
pub mod path;
pub mod wallpaper;
pub use font::Weight;
pub use image::Image;
pub use path::Path;

/// Straight-alpha 0xAARRGGBB.
pub type Color = u32;

pub const fn rgb(v: u32) -> Color { 0xff000000 | v }
pub fn alpha(c: Color, a: f32) -> Color {
    let na = ((c >> 24) as f32 * a.clamp(0.0, 1.0)) as u32;
    (c & 0xffffff) | (na << 24)
}
pub fn mix(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    let f = |s: u32| {
        let (x, y) = (((a >> s) & 255) as f32, ((b >> s) & 255) as f32);
        ((x + (y - x) * t + 0.5) as u32).min(255) << s
    };
    f(0) | f(8) | f(16) | f(24)
}
/// Perceived brightness, 0..1; used to pick readable text on accent colors.
pub fn luma(c: Color) -> f32 {
    (0.299 * ((c >> 16) & 255) as f32 + 0.587 * ((c >> 8) & 255) as f32 + 0.114 * (c & 255) as f32) / 255.0
}

#[inline(always)]
fn premul(c: Color, cov: u32) -> u32 {
    let a = ((c >> 24) * cov + 127) / 255;
    let m = |s: u32| ((((c >> s) & 255) * a + 127) / 255) << s;
    (a << 24) | m(16) | m(8) | m(0)
}
/// Source-over with a premultiplied source.
#[inline(always)]
pub fn over(dst: u32, src: u32) -> u32 {
    let ia = 256 - ((src >> 24) + (src >> 31));
    let rb = (((dst & 0xff00ff) * ia) >> 8) & 0xff00ff;
    let ag = (((dst >> 8) & 0xff00ff) * ia) & 0xff00ff00;
    src.wrapping_add(rb | ag)
}
#[inline(always)]
pub fn scale_px(p: u32, a: u32) -> u32 {
    let a = a + (a >> 7);
    let rb = (((p & 0xff00ff) * a) >> 8) & 0xff00ff;
    let ag = (((p >> 8) & 0xff00ff) * a) & 0xff00ff00;
    rb | ag
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Rect { pub x: f32, pub y: f32, pub w: f32, pub h: f32 }
pub const fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect { Rect { x, y, w, h } }
impl Rect {
    pub fn contains(&self, x: f32, y: f32) -> bool { x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h }
    pub fn inset(&self, d: f32) -> Rect { rect(self.x + d, self.y + d, (self.w - 2.0 * d).max(0.0), (self.h - 2.0 * d).max(0.0)) }
    pub fn right(&self) -> f32 { self.x + self.w }
    pub fn bottom(&self) -> f32 { self.y + self.h }
    pub fn cx(&self) -> f32 { self.x + self.w / 2.0 }
    pub fn cy(&self) -> f32 { self.y + self.h / 2.0 }
    pub fn offset(&self, dx: f32, dy: f32) -> Rect { rect(self.x + dx, self.y + dy, self.w, self.h) }
    /// Cut `n` units off an edge, returning the cut piece and shrinking self.
    pub fn cut_top(&mut self, n: f32) -> Rect { let r = rect(self.x, self.y, self.w, n); self.y += n; self.h = (self.h - n).max(0.0); r }
    pub fn cut_bottom(&mut self, n: f32) -> Rect { self.h = (self.h - n).max(0.0); rect(self.x, self.y + self.h, self.w, n) }
    pub fn cut_left(&mut self, n: f32) -> Rect { let r = rect(self.x, self.y, n, self.h); self.x += n; self.w = (self.w - n).max(0.0); r }
    pub fn cut_right(&mut self, n: f32) -> Rect { self.w = (self.w - n).max(0.0); rect(self.x + self.w, self.y, n, self.h) }
}

/// Integer pixel rectangle, half-open.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct IRect { pub x0: i32, pub y0: i32, pub x1: i32, pub y1: i32 }
impl IRect {
    pub fn new(x0: i32, y0: i32, x1: i32, y1: i32) -> Self { IRect { x0, y0, x1, y1 } }
    pub fn empty(&self) -> bool { self.x1 <= self.x0 || self.y1 <= self.y0 }
    pub fn and(&self, o: &IRect) -> IRect { IRect::new(self.x0.max(o.x0), self.y0.max(o.y0), self.x1.min(o.x1), self.y1.min(o.y1)) }
    pub fn or(&self, o: &IRect) -> IRect {
        if self.empty() { return *o; }
        if o.empty() { return *self; }
        IRect::new(self.x0.min(o.x0), self.y0.min(o.y0), self.x1.max(o.x1), self.y1.max(o.y1))
    }
    pub fn area(&self) -> i64 { if self.empty() { 0 } else { (self.x1 - self.x0) as i64 * (self.y1 - self.y0) as i64 } }
}

pub struct Canvas {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
    /// Device pixels per logical unit. All float coordinates below are logical.
    pub scale: f32,
    pub clip: IRect,
    /// Text drawn since the last `begin`, with its place, when somebody wants a written description of the picture.
    pub said: Option<Vec<(Rect, String)>>,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Align { Left, Center, Right }

impl Canvas {
    pub fn new(w: i32, h: i32, scale: f32) -> Self {
        Canvas { w, h, px: vec![0; (w.max(0) * h.max(0)) as usize], scale, clip: IRect::new(0, 0, w, h), said: None }
    }
    pub fn full(&self) -> IRect { IRect::new(0, 0, self.w, self.h) }
    pub fn device(&self, r: Rect) -> IRect {
        let s = self.scale;
        IRect::new((r.x * s).floor() as i32, (r.y * s).floor() as i32, ((r.x + r.w) * s).ceil() as i32, ((r.y + r.h) * s).ceil() as i32)
    }
    /// Restrict drawing to `r`; returns the previous clip, to be restored by the caller.
    pub fn push_clip(&mut self, r: Rect) -> IRect {
        let old = self.clip;
        let s = self.scale;
        let d = IRect::new((r.x * s).round() as i32, (r.y * s).round() as i32, ((r.x + r.w) * s).round() as i32, ((r.y + r.h) * s).round() as i32);
        self.clip = old.and(&d);
        old
    }
    pub fn clear(&mut self, c: Color) {
        let p = premul(c, 255);
        let k = self.clip.and(&self.full());
        if k.empty() { return; }
        for y in k.y0..k.y1 { let o = (y * self.w) as usize; self.px[o + k.x0 as usize..o + k.x1 as usize].fill(p); }
    }
    #[inline]
    fn span(&mut self, y: i32, x0: i32, x1: i32, p: u32) {
        let (x0, x1) = (x0.max(self.clip.x0), x1.min(self.clip.x1));
        if x1 <= x0 || y < self.clip.y0 || y >= self.clip.y1 { return; }
        let o = (y * self.w) as usize;
        let row = &mut self.px[o + x0 as usize..o + x1 as usize];
        if p >> 24 == 255 { row.fill(p) } else if p != 0 { for d in row { *d = over(*d, p) } }
    }
    #[inline(always)]
    fn dot(&mut self, x: i32, y: i32, c: Color, cov: u32) {
        if cov == 0 || x < self.clip.x0 || x >= self.clip.x1 || y < self.clip.y0 || y >= self.clip.y1 { return; }
        let i = (y * self.w + x) as usize;
        self.px[i] = over(self.px[i], premul(c, cov));
    }
    pub fn fill(&mut self, r: Rect, c: Color) { self.rrect_grad(r, 0.0, c, c) }
    pub fn rrect(&mut self, r: Rect, radius: f32, c: Color) { self.rrect_grad(r, radius, c, c) }
    /// Anti-aliased rounded rectangle with a vertical gradient.
    pub fn rrect_grad(&mut self, r: Rect, radius: f32, c0: Color, c1: Color) {
        if c0 >> 24 == 0 && c1 >> 24 == 0 || r.w <= 0.0 || r.h <= 0.0 { return; }
        let s = self.scale;
        let (x0, y0, x1, y1) = (r.x * s, r.y * s, (r.x + r.w) * s, (r.y + r.h) * s);
        let rad = (radius * s).min((x1 - x0) / 2.0).min((y1 - y0) / 2.0).max(0.0);
        let (ix0, ix1) = (x0.floor() as i32, x1.ceil() as i32);
        let (cx0, cx1) = ((x0 + rad).ceil() as i32 + 1, (x1 - rad).floor() as i32 - 1);
        for y in (y0.floor() as i32).max(self.clip.y0)..(y1.ceil() as i32).min(self.clip.y1) {
            let fy = y as f32 + 0.5;
            let c = if c0 == c1 { c0 } else { mix(c0, c1, (fy - y0) / (y1 - y0)) };
            let cov = |x: i32| -> u32 {
                let fx = x as f32 + 0.5;
                if rad < 0.5 {
                    let cx = (fx + 0.5).min(x1) - (fx - 0.5).max(x0);
                    let cy = (fy + 0.5).min(y1) - (fy - 0.5).max(y0);
                    return (cx.clamp(0.0, 1.0) * cy.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
                }
                let d = sdf(fx, fy, x0, y0, x1, y1, rad);
                ((0.5 - d).clamp(0.0, 1.0) * 255.0 + 0.5) as u32
            };
            if cx1 > cx0 {
                for x in ix0.max(self.clip.x0)..cx0.min(self.clip.x1) { let k = cov(x); self.dot(x, y, c, k); }
                let m = cov(cx0);
                self.span(y, cx0, cx1, premul(c, m));
                for x in cx1.max(self.clip.x0)..ix1.min(self.clip.x1) { let k = cov(x); self.dot(x, y, c, k); }
            } else {
                for x in ix0.max(self.clip.x0)..ix1.min(self.clip.x1) { let k = cov(x); self.dot(x, y, c, k); }
            }
        }
    }
    pub fn stroke_rrect(&mut self, r: Rect, radius: f32, width: f32, c: Color) {
        let s = self.scale;
        let (x0, y0, x1, y1) = (r.x * s, r.y * s, (r.x + r.w) * s, (r.y + r.h) * s);
        let w = width * s;
        let rad = (radius * s).min((x1 - x0) / 2.0).min((y1 - y0) / 2.0).max(0.0);
        let band = (rad + w + 1.0).ceil() as i32;
        let (ix0, ix1, iy0, iy1) = (x0.floor() as i32, x1.ceil() as i32, y0.floor() as i32, y1.ceil() as i32);
        for y in iy0.max(self.clip.y0)..iy1.min(self.clip.y1) {
            let mid_y = y > iy0 + band && y < iy1 - band;
            let mut x = ix0.max(self.clip.x0);
            while x < ix1.min(self.clip.x1) {
                let d = sdf(x as f32 + 0.5, y as f32 + 0.5, x0, y0, x1, y1, rad);
                let cov = (0.5 - d).clamp(0.0, 1.0).min((d + w + 0.5).clamp(0.0, 1.0));
                self.dot(x, y, c, (cov * 255.0 + 0.5) as u32);
                x += 1;
                if mid_y && x > ix0 + band && x < ix1 - band { x = ix1 - band; }
            }
        }
    }
    /// Soft drop shadow around `r`. Pixels inside `r` are skipped: the caller draws an opaque body there.
    pub fn shadow(&mut self, r: Rect, radius: f32, blur: f32, dy: f32, c: Color) {
        let s = self.scale;
        let hole = (r.x * s, r.y * s, (r.x + r.w) * s, (r.y + r.h) * s);
        let (x0, y0, x1, y1) = (hole.0, hole.1 + dy * s, hole.2, hole.3 + dy * s);
        let (b, rad) = (blur * s, (radius + blur * 0.4) * s);
        let rad = rad.min((x1 - x0) / 2.0).min((y1 - y0) / 2.0);
        let hr = radius * s;
        let fall = |d: f32| { let t = ((b - d) / (2.0 * b)).clamp(0.0, 1.0); t * t * (3.0 - 2.0 * t) * t };
        let (cx0, cx1) = ((x0 + rad.max(b)).ceil() as i32, (x1 - rad.max(b)).floor() as i32);
        for y in ((y0 - b) as i32).max(self.clip.y0)..((y1 + b) as i32 + 1).min(self.clip.y1) {
            let fy = y as f32 + 0.5;
            let inside_y = fy > hole.1 + hr && fy < hole.3 - hr;
            let mut x = ((x0 - b) as i32).max(self.clip.x0);
            let end = ((x1 + b) as i32 + 1).min(self.clip.x1);
            while x < end {
                let fx = x as f32 + 0.5;
                if inside_y && fx > hole.0 && fx < hole.2 { x = (hole.2.ceil() as i32).max(x + 1); continue; }
                if x == cx0.max(self.clip.x0) && cx1 > x && !inside_y {
                    let a = fall(sdf(cx0 as f32 + 0.5, fy, x0, y0, x1, y1, rad));
                    if !(fy > hole.1 + 1.0 && fy < hole.3 - 1.0) { self.span(y, x, cx1, premul(c, (a * 255.0) as u32)); }
                    x = cx1; continue;
                }
                if sdf(fx, fy, hole.0, hole.1, hole.2, hole.3, hr) > -1.0 {
                    let a = fall(sdf(fx, fy, x0, y0, x1, y1, rad));
                    self.dot(x, y, c, (a * 255.0) as u32);
                }
                x += 1;
            }
        }
    }
    pub fn circle(&mut self, cx: f32, cy: f32, r: f32, c: Color) { self.rrect(rect(cx - r, cy - r, r * 2.0, r * 2.0), r, c) }
    pub fn line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, w: f32, c: Color) {
        let mut p = Path::new(); p.move_to(x0, y0); p.line_to(x1, y1);
        self.stroke(&p, w, c);
    }
    pub fn fill_path(&mut self, p: &Path, c: Color) { self.fill_path_grad(p, c, c) }
    pub fn fill_path_grad(&mut self, p: &Path, c0: Color, c1: Color) {
        let m = path::rasterize(p, self.scale, 0.0, 0.0);
        for y in 0..m.h {
            let c = if c0 == c1 { c0 } else { mix(c0, c1, y as f32 / m.h as f32) };
            for x in 0..m.w { let k = m.cov[(y * m.w + x) as usize]; self.dot(m.x + x, m.y + y, c, k as u32); }
        }
    }
    pub fn stroke(&mut self, p: &Path, width: f32, c: Color) {
        let m = path::stroke_mask(p, width, self.scale);
        self.mask(&m, m.x, m.y, c);
    }
    pub fn mask(&mut self, m: &path::Mask, x0: i32, y0: i32, c: Color) {
        let k = self.clip.and(&IRect::new(x0, y0, x0 + m.w, y0 + m.h)).and(&self.full());
        if k.empty() { return; }
        for y in k.y0..k.y1 {
            let mo = ((y - y0) * m.w - x0) as isize;
            let o = (y * self.w) as usize;
            for x in k.x0..k.x1 {
                let cov = m.cov[(mo + x as isize) as usize];
                if cov != 0 { let d = &mut self.px[o + x as usize]; *d = over(*d, premul(c, cov as u32)); }
            }
        }
    }
    /// Draw text with its line box's top-left at (x, y); returns the advance width.
    pub fn text(&mut self, x: f32, y: f32, size: f32, w: Weight, c: Color, s: &str) -> f32 {
        let n = font::draw(self, x, y, size, w, c, s);
        if self.said.is_some() && !s.trim().is_empty() { let r = rect(x, y, n.max(size * 0.4), font::line_h(size)); if self.shows(r) { self.said.as_mut().unwrap().push((r, s.into())); } } n
    }
    /// Whether the middle of `r` is inside the area being drawn.
    pub fn shows(&self, r: Rect) -> bool { let (x, y) = (r.cx() * self.scale, r.cy() * self.scale); x >= self.clip.x0 as f32 && y >= self.clip.y0 as f32 && x < self.clip.x1 as f32 && y < self.clip.y1 as f32 }
    /// Draw one line of text aligned in `r`, vertically centered, shortened with an ellipsis if too wide.
    pub fn text_in(&mut self, r: Rect, al: Align, size: f32, w: Weight, c: Color, s: &str) {
        let s = font::ellipsize(s, size, w, r.w);
        let tw = font::width(&s, size, w);
        let x = match al { Align::Left => r.x, Align::Center => r.x + (r.w - tw) / 2.0, Align::Right => r.x + r.w - tw };
        self.text(x, r.y + (r.h - font::line_h(size)) / 2.0, size, w, c, &s);
    }
    /// Copy premultiplied pixels 1:1 to device position, clipped to a rounded rectangle.
    pub fn blit(&mut self, src: &[u32], sw: i32, sh: i32, dx: i32, dy: i32, radius: f32, opacity: f32, opaque: bool) {
        let k = self.clip.and(&IRect::new(dx, dy, dx + sw, dy + sh)).and(&self.full());
        if k.empty() || src.len() < (sw * sh) as usize { return; }
        let rad = radius * self.scale;
        let op = (opacity.clamp(0.0, 1.0) * 255.0) as u32;
        for y in k.y0..k.y1 {
            let so = ((y - dy) * sw - dx) as isize;
            let o = (y * self.w) as isize;
            let near = ((y - dy) as f32) < rad || ((dy + sh - 1 - y) as f32) < rad;
            let r = if near { rad.ceil() as i32 } else { 0 };
            let (a, b) = ((dx + r).clamp(k.x0, k.x1), (dx + sw - r).clamp(k.x0, k.x1));
            for (s0, s1) in [(k.x0, a), (b.max(a), k.x1)] {
                for x in s0..s1 {
                    let d = sdf(x as f32 + 0.5, y as f32 + 0.5, dx as f32, dy as f32, (dx + sw) as f32, (dy + sh) as f32, rad);
                    let cov = ((0.5 - d).clamp(0.0, 1.0) * op as f32) as u32;
                    if cov == 0 { continue; }
                    let mut p = src[(so + x as isize) as usize];
                    if opaque { p |= 0xff000000; }
                    let q = &mut self.px[(o + x as isize) as usize];
                    *q = over(*q, scale_px(p, cov));
                }
            }
            if b <= a { continue; }
            let sr = &src[(so + a as isize) as usize..(so + b as isize) as usize];
            let dr = &mut self.px[(o + a as isize) as usize..(o + b as isize) as usize];
            if opaque && op == 255 { for (d, s) in dr.iter_mut().zip(sr) { *d = *s | 0xff000000; } }
            else if op == 255 { for (d, s) in dr.iter_mut().zip(sr) { *d = if s >> 24 == 255 { *s } else { over(*d, *s) }; } }
            else { for (d, s) in dr.iter_mut().zip(sr) { *d = over(*d, scale_px(if opaque { *s | 0xff000000 } else { *s }, op)); } }
        }
    }
    /// Draw an image scaled into `r` (bilinear; box-filtered when shrinking a lot).
    pub fn image(&mut self, src: &[u32], sw: i32, sh: i32, r: Rect, radius: f32, opacity: f32) {
        let s = self.scale;
        let (x0, y0, w, h) = ((r.x * s).round() as i32, (r.y * s).round() as i32, (r.w * s).round() as i32, (r.h * s).round() as i32);
        let k = self.clip.and(&IRect::new(x0, y0, x0 + w, y0 + h)).and(&self.full());
        if k.empty() || sw < 1 || sh < 1 || src.len() < (sw * sh) as usize { return; }
        let (fx, fy) = (sw as f32 / w as f32, sh as f32 / h as f32);
        let n = (fx.max(fy).ceil() as i32).clamp(1, 4);
        let (rad, op) = (radius * s, opacity.clamp(0.0, 1.0) * 255.0);
        for y in k.y0..k.y1 { for x in k.x0..k.x1 {
            let p = if n == 1 {
                sample(src, sw, sh, (x - x0) as f32 * fx + fx * 0.5 - 0.5, (y - y0) as f32 * fy + fy * 0.5 - 0.5)
            } else {
                let (mut a, mut rr, mut g, mut b) = (0, 0, 0, 0);
                for j in 0..n { for i in 0..n {
                    let sx = (((x - x0) as f32 + (i as f32 + 0.5) / n as f32) * fx) as i32;
                    let sy = (((y - y0) as f32 + (j as f32 + 0.5) / n as f32) * fy) as i32;
                    let p = src[(sy.clamp(0, sh - 1) * sw + sx.clamp(0, sw - 1)) as usize];
                    a += p >> 24; rr += (p >> 16) & 255; g += (p >> 8) & 255; b += p & 255;
                } }
                let q = (n * n) as u32;
                (a / q) << 24 | (rr / q) << 16 | (g / q) << 8 | (b / q)
            };
            let cov = if rad > 0.0 { (0.5 - sdf(x as f32 + 0.5, y as f32 + 0.5, x0 as f32, y0 as f32, (x0 + w) as f32, (y0 + h) as f32, rad)).clamp(0.0, 1.0) } else { 1.0 };
            let i = (y * self.w + x) as usize;
            self.px[i] = over(self.px[i], scale_px(p, (cov * op) as u32));
        } }
    }
}

#[inline]
fn sample(src: &[u32], sw: i32, sh: i32, x: f32, y: f32) -> u32 {
    let (x, y) = (x.clamp(0.0, (sw - 1) as f32), y.clamp(0.0, (sh - 1) as f32));
    let (ix, iy) = (x as i32, y as i32);
    let (tx, ty) = (((x - ix as f32) * 256.0) as u32, ((y - iy as f32) * 256.0) as u32);
    let (jx, jy) = ((ix + 1).min(sw - 1), (iy + 1).min(sh - 1));
    let g = |x: i32, y: i32| src[(y * sw + x) as usize];
    let l = |a: u32, b: u32, t: u32| {
        let rb = (((a & 0xff00ff) * (256 - t) + (b & 0xff00ff) * t) >> 8) & 0xff00ff;
        let ag = (((a >> 8) & 0xff00ff) * (256 - t) + ((b >> 8) & 0xff00ff) * t) & 0xff00ff00;
        rb | ag
    };
    l(l(g(ix, iy), g(jx, iy), tx), l(g(ix, jy), g(jx, jy), tx), ty)
}

/// Signed distance to a rounded rectangle.
#[inline(always)]
fn sdf(x: f32, y: f32, x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> f32 {
    let qx = (x - (x0 + x1) * 0.5).abs() - (x1 - x0) * 0.5 + r;
    let qy = (y - (y0 + y1) * 0.5).abs() - (y1 - y0) * 0.5 + r;
    if qx <= 0.0 || qy <= 0.0 { qx.max(qy) - r } else { (qx * qx + qy * qy).sqrt() - r }
}

/// Three-pass box blur, used once per wallpaper to create the frosted panel backdrop.
pub fn blur(px: &mut [u32], w: i32, h: i32, radius: i32) {
    let mut tmp = vec![0u32; px.len()];
    for _ in 0..3 { box_pass(px, &mut tmp, w, h, radius); box_pass(&tmp, px, h, w, radius); }
}
fn box_pass(src: &[u32], dst: &mut [u32], w: i32, h: i32, r: i32) {
    let n = (2 * r + 1) as u32;
    for y in 0..h {
        let row = &src[(y * w) as usize..((y + 1) * w) as usize];
        let g = |x: i32| row[x.clamp(0, w - 1) as usize];
        let (mut a, mut b, mut c) = (0u32, 0u32, 0u32);
        for x in -r..=r { let p = g(x); a += (p >> 16) & 255; b += (p >> 8) & 255; c += p & 255; }
        for x in 0..w {
            dst[(x * h + y) as usize] = 0xff000000 | (a / n) << 16 | (b / n) << 8 | (c / n);
            let (p, q) = (g(x + r + 1), g(x - r));
            a = a + ((p >> 16) & 255) - ((q >> 16) & 255);
            b = b + ((p >> 8) & 255) - ((q >> 8) & 255);
            c = c + (p & 255) - (q & 255);
        }
    }
}

impl Canvas {
    /// Fill a rounded rectangle from a same-sized picture (the blurred wallpaper), tinted: the frosted panel look.
    pub fn frost(&mut self, src: &[u32], r: Rect, radius: f32, tint: Color) {
        let s = self.scale;
        let (x0, y0, x1, y1) = (r.x * s, r.y * s, (r.x + r.w) * s, (r.y + r.h) * s);
        let rad = (radius * s).min((x1 - x0) / 2.0).min((y1 - y0) / 2.0);
        let k = self.clip.and(&self.device(r)).and(&self.full());
        if k.empty() || src.len() != self.px.len() { return; }
        let t = premul(tint, 255);
        for y in k.y0..k.y1 {
            let edge = (y as f32) < y0 + rad + 1.0 || (y as f32) > y1 - rad - 2.0;
            for x in k.x0..k.x1 {
                let i = (y * self.w + x) as usize;
                let p = over(src[i], t);
                if !edge && x as f32 > x0 + 1.0 && (x as f32) < x1 - 2.0 { self.px[i] = p; continue; }
                let cov = ((0.5 - sdf(x as f32 + 0.5, y as f32 + 0.5, x0, y0, x1, y1, rad)).clamp(0.0, 1.0) * 255.0) as u32;
                if cov > 0 { self.px[i] = over(self.px[i], scale_px(p, cov)); }
            }
        }
    }
}
