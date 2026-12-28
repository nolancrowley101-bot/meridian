//! Vector paths: SVG-style parsing, anti-aliased filling and stroking.
#[derive(Clone, Default)]
pub struct Path { pub subs: Vec<(Vec<(f32, f32)>, bool)> }
pub struct Mask { pub x: i32, pub y: i32, pub w: i32, pub h: i32, pub cov: Vec<u8> }

impl Path {
    pub fn new() -> Self { Self::default() }
    fn cur(&self) -> (f32, f32) { self.subs.last().and_then(|s| s.0.last().copied()).unwrap_or((0.0, 0.0)) }
    pub fn move_to(&mut self, x: f32, y: f32) { self.subs.push((vec![(x, y)], false)) }
    pub fn line_to(&mut self, x: f32, y: f32) { if let Some(s) = self.subs.last_mut() { s.0.push((x, y)) } }
    pub fn close(&mut self) { if let Some(s) = self.subs.last_mut() { s.1 = true; let p = s.0[0]; s.0.push(p); } }
    pub fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (x0, y0) = self.cur();
        self.cubic_to(x0 + (x1 - x0) * 2.0 / 3.0, y0 + (y1 - y0) * 2.0 / 3.0, x + (x1 - x) * 2.0 / 3.0, y + (y1 - y) * 2.0 / 3.0, x, y)
    }
    pub fn cubic_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (x0, y0) = self.cur();
        for i in 1..=12 {
            let t = i as f32 / 12.0; let u = 1.0 - t;
            let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
            self.line_to(a * x0 + b * x1 + c * x2 + d * x, a * y0 + b * y1 + c * y2 + d * y);
        }
    }
    /// Circular arc around (cx, cy) from angle a0 to a1 (radians, clockwise on screen).
    pub fn arc(&mut self, cx: f32, cy: f32, r: f32, a0: f32, a1: f32, start: bool) {
        for i in 0..=24 {
            let a = a0 + (a1 - a0) * i as f32 / 24.0;
            let (x, y) = (cx + r * a.cos(), cy + r * a.sin());
            if i == 0 && start { self.move_to(x, y) } else { self.line_to(x, y) }
        }
    }
    pub fn circle(&mut self, cx: f32, cy: f32, r: f32) { self.arc(cx, cy, r, 0.0, std::f32::consts::TAU, true); self.close(); }
    pub fn rrect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32) {
        use std::f32::consts::PI;
        if r <= 0.0 { self.move_to(x, y); self.line_to(x + w, y); self.line_to(x + w, y + h); self.line_to(x, y + h); self.close(); return; }
        self.arc(x + r, y + r, r, PI, 1.5 * PI, true);
        self.arc(x + w - r, y + r, r, 1.5 * PI, 2.0 * PI, false);
        self.arc(x + w - r, y + h - r, r, 0.0, 0.5 * PI, false);
        self.arc(x + r, y + h - r, r, 0.5 * PI, PI, false);
        self.close();
    }
    /// Superellipse: the continuous-curvature shape used for app icons.
    pub fn squircle(cx: f32, cy: f32, r: f32) -> Path {
        let mut p = Path::new();
        for i in 0..96 {
            let a = i as f32 / 96.0 * std::f32::consts::TAU;
            let f = |v: f32| v.signum() * v.abs().powf(2.0 / 5.0);
            let (x, y) = (cx + r * f(a.cos()), cy + r * f(a.sin()));
            if i == 0 { p.move_to(x, y) } else { p.line_to(x, y) }
        }
        p.close(); p
    }
    pub fn transform(&self, s: f32, dx: f32, dy: f32) -> Path {
        Path { subs: self.subs.iter().map(|(v, c)| (v.iter().map(|&(x, y)| (x * s + dx, y * s + dy)).collect(), *c)).collect() }
    }
    /// SVG path subset (M L H V C Q Z, absolute and relative) plus `O cx cy r` (circle) and `R x y w h r` (rounded rect).
    pub fn parse(d: &str) -> Path {
        let mut p = Path::new();
        let mut toks: Vec<(char, Vec<f32>)> = vec![];
        let mut num = String::new();
        let flush = |n: &mut String, t: &mut Vec<(char, Vec<f32>)>| { if let (Ok(v), Some(l)) = (n.parse::<f32>(), t.last_mut()) { l.1.push(v) } n.clear() };
        for ch in d.chars() {
            match ch {
                'a'..='z' | 'A'..='Z' => { flush(&mut num, &mut toks); toks.push((ch, vec![])) }
                '-' => { flush(&mut num, &mut toks); num.push(ch) }
                '.' if num.contains('.') => { flush(&mut num, &mut toks); num.push(ch) }
                '0'..='9' | '.' => num.push(ch),
                _ => flush(&mut num, &mut toks),
            }
        }
        flush(&mut num, &mut toks);
        for (c, v) in toks {
            let rel = c.is_ascii_lowercase();
            let n = match c.to_ascii_uppercase() { 'M' | 'L' => 2, 'H' | 'V' => 1, 'C' => 6, 'Q' => 4, 'O' => 3, 'R' => 5, _ => { p.close(); continue } };
            for (i, a) in v.chunks_exact(n).enumerate() {
                let (ox, oy) = if rel { p.cur() } else { (0.0, 0.0) };
                match c.to_ascii_uppercase() {
                    'M' if i == 0 => p.move_to(a[0] + ox, a[1] + oy),
                    'M' | 'L' => p.line_to(a[0] + ox, a[1] + oy),
                    'H' => { let y = p.cur().1; p.line_to(a[0] + ox, y) }
                    'V' => { let x = p.cur().0; p.line_to(x, a[0] + oy) }
                    'C' => p.cubic_to(a[0] + ox, a[1] + oy, a[2] + ox, a[3] + oy, a[4] + ox, a[5] + oy),
                    'Q' => p.quad_to(a[0] + ox, a[1] + oy, a[2] + ox, a[3] + oy),
                    'O' => p.circle(a[0], a[1], a[2]),
                    _ => p.rrect(a[0], a[1], a[2], a[3], a[4]),
                }
            }
        }
        p
    }
    fn bounds(&self) -> (f32, f32, f32, f32) {
        let mut b = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for (v, _) in &self.subs { for &(x, y) in v { b = (b.0.min(x), b.1.min(y), b.2.max(x), b.3.max(y)); } }
        b
    }
}

/// Exact-area coverage rasteriser: each edge adds signed area to an accumulation buffer, integrated per row.
pub fn rasterize(p: &Path, s: f32, ox: f32, oy: f32) -> Mask {
    let b = p.bounds();
    if b.0 > b.2 { return Mask { x: 0, y: 0, w: 0, h: 0, cov: vec![] }; }
    let (x0, y0) = ((b.0 * s + ox).floor() as i32, (b.1 * s + oy).floor() as i32);
    let (w, h) = ((b.2 * s + ox).ceil() as i32 - x0 + 1, (b.3 * s + oy).ceil() as i32 - y0 + 1);
    if w <= 0 || h <= 0 || w as i64 * h as i64 > 40_000_000 { return Mask { x: 0, y: 0, w: 0, h: 0, cov: vec![] }; }
    let mut acc = vec![0f32; ((w + 1) * h + 2) as usize];
    let st = (w + 1) as usize;
    for (v, closed) in &p.subs {
        let n = v.len();
        for i in 0..n {
            if i + 1 == n && *closed { break; }
            let (a, c) = (v[i], v[(i + 1) % n]);
            edge(&mut acc, st, h, a.0 * s + ox - x0 as f32, a.1 * s + oy - y0 as f32, c.0 * s + ox - x0 as f32, c.1 * s + oy - y0 as f32);
        }
    }
    let mut cov = vec![0u8; (w * h) as usize];
    for y in 0..h as usize {
        let mut sum = 0.0;
        for x in 0..w as usize { sum += acc[y * st + x]; cov[y * w as usize + x] = (sum.abs().min(1.0) * 255.0 + 0.5) as u8; }
    }
    Mask { x: x0, y: y0, w, h, cov }
}
fn edge(acc: &mut [f32], st: usize, h: i32, x0: f32, y0: f32, x1: f32, y1: f32) {
    if y0 == y1 { return; }
    let (dir, x0, y0, x1, y1) = if y0 < y1 { (1.0, x0, y0, x1, y1) } else { (-1.0, x1, y1, x0, y0) };
    let dxdy = (x1 - x0) / (y1 - y0);
    let mut x = x0;
    for y in y0 as i32..(y1.ceil() as i32).min(h) {
        let row = y as usize * st;
        let dy = (y as f32 + 1.0).min(y1) - (y as f32).max(y0);
        let xn = (x + dxdy * dy).max(0.0); // rounding may land a hair left of the first pixel
        let d = dy * dir;
        let (a, b) = if x < xn { (x, xn) } else { (xn, x) };
        let af = a.floor(); let ai = af as usize; let bc = b.ceil(); let bi = bc as usize;
        if bi <= ai + 1 {
            let m = 0.5 * (x + xn) - af;
            acc[row + ai] += d - d * m;
            acc[row + ai + 1] += d * m;
        } else {
            let s = 1.0 / (b - a);
            let x0f = a - af; let a0 = 0.5 * s * (1.0 - x0f) * (1.0 - x0f);
            let x1f = b - bc + 1.0; let am = 0.5 * s * x1f * x1f;
            acc[row + ai] += d * a0;
            if bi == ai + 2 { acc[row + ai + 1] += d * (1.0 - a0 - am); }
            else {
                let a1 = s * (1.5 - x0f);
                acc[row + ai + 1] += d * (a1 - a0);
                for xi in ai + 2..bi - 1 { acc[row + xi] += d * s; }
                let a2 = a1 + (bi - ai - 3) as f32 * s;
                acc[row + bi - 1] += d * (1.0 - a2 - am);
            }
            acc[row + bi] += d * am;
        }
        x = xn;
    }
}

/// Stroke with round caps and joins, computed from the distance to each segment.
pub fn stroke_mask(p: &Path, width: f32, s: f32) -> Mask {
    let b = p.bounds();
    if b.0 > b.2 { return Mask { x: 0, y: 0, w: 0, h: 0, cov: vec![] }; }
    let hw = (width * s / 2.0).max(0.4);
    let pad = hw + 1.0;
    let (x0, y0) = ((b.0 * s - pad).floor() as i32, (b.1 * s - pad).floor() as i32);
    let (w, h) = ((b.2 * s + pad).ceil() as i32 - x0, (b.3 * s + pad).ceil() as i32 - y0);
    if w <= 0 || h <= 0 || w as i64 * h as i64 > 40_000_000 { return Mask { x: 0, y: 0, w: 0, h: 0, cov: vec![] }; }
    let mut cov = vec![0u8; (w * h) as usize];
    for (v, _) in &p.subs {
        let one = [v[0], v[0]];
        let pts: &[(f32, f32)] = if v.len() == 1 { &one } else { v };
        for sg in pts.windows(2) {
            let (ax, ay) = (sg[0].0 * s - x0 as f32, sg[0].1 * s - y0 as f32);
            let (bx, by) = (sg[1].0 * s - x0 as f32, sg[1].1 * s - y0 as f32);
            let (dx, dy) = (bx - ax, by - ay);
            let l2 = (dx * dx + dy * dy).max(1e-6);
            for y in ((ay.min(by) - pad) as i32).max(0)..((ay.max(by) + pad) as i32 + 1).min(h) {
                for x in ((ax.min(bx) - pad) as i32).max(0)..((ax.max(bx) + pad) as i32 + 1).min(w) {
                    let (px, py) = (x as f32 + 0.5 - ax, y as f32 + 0.5 - ay);
                    let t = ((px * dx + py * dy) / l2).clamp(0.0, 1.0);
                    let (ex, ey) = (px - t * dx, py - t * dy);
                    let k = ((hw - (ex * ex + ey * ey).sqrt() + 0.5).clamp(0.0, 1.0) * 255.0) as u8;
                    let c = &mut cov[(y * w + x) as usize];
                    if k > *c { *c = k }
                }
            }
        }
    }
    Mask { x: x0, y: y0, w, h, cov }
}
