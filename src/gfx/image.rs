//! PNG reading and writing, including a small DEFLATE decoder.
pub struct Image { pub w: i32, pub h: i32, pub px: Vec<u32> }

struct Bits<'a> { d: &'a [u8], p: usize, b: u32, n: u32 }
impl Bits<'_> {
    fn get(&mut self, n: u32) -> Option<u32> {
        while self.n < n { self.b |= (*self.d.get(self.p)? as u32) << self.n; self.p += 1; self.n += 8; }
        let v = self.b & ((1u32 << n) - 1); self.b >>= n; self.n -= n; Some(v)
    }
}
struct Huff { count: [u16; 16], sym: Vec<u16> }
impl Huff {
    fn new(l: &[u8]) -> Huff {
        let mut count = [0u16; 16]; for &x in l { count[x as usize] += 1 } count[0] = 0;
        let mut off = [0usize; 16]; for i in 1..16 { off[i] = off[i - 1] + count[i - 1] as usize }
        let mut sym = vec![0; l.len()];
        for (i, &x) in l.iter().enumerate() { if x > 0 { sym[off[x as usize]] = i as u16; off[x as usize] += 1 } }
        Huff { count, sym }
    }
    fn dec(&self, b: &mut Bits) -> Option<u16> {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for l in 1..16 {
            code |= b.get(1)? as i32; let c = self.count[l] as i32;
            if code - c < first { return self.sym.get((index + code - first) as usize).copied(); }
            index += c; first = (first + c) << 1; code <<= 1;
        }
        None
    }
}
const LB: [u16; 29] = [3,4,5,6,7,8,9,10,11,13,15,17,19,23,27,31,35,43,51,59,67,83,99,115,131,163,195,227,258];
const LE: [u8; 29] = [0,0,0,0,0,0,0,0,1,1,1,1,2,2,2,2,3,3,3,3,4,4,4,4,5,5,5,5,0];
const DB: [u16; 30] = [1,2,3,4,5,7,9,13,17,25,33,49,65,97,129,193,257,385,513,769,1025,1537,2049,3073,4097,6145,8193,12289,16385,24577];
const DE: [u8; 30] = [0,0,0,0,1,1,2,2,3,3,4,4,5,5,6,6,7,7,8,8,9,9,10,10,11,11,12,12,13,13];

pub fn inflate(d: &[u8], limit: usize) -> Option<Vec<u8>> {
    let mut b = Bits { d, p: 0, b: 0, n: 0 };
    let mut out: Vec<u8> = Vec::new();
    loop {
        let last = b.get(1)?;
        let (lit, dist) = match b.get(2)? {
            0 => {
                b.b = 0; b.n = 0;
                let n = *d.get(b.p)? as usize | (*d.get(b.p + 1)? as usize) << 8; b.p += 4;
                out.extend_from_slice(d.get(b.p..b.p + n)?); b.p += n;
                if last == 1 { return Some(out) } continue;
            }
            1 => { let mut l = [8u8; 288]; l[144..256].fill(9); l[256..280].fill(7); (Huff::new(&l), Huff::new(&[5; 30])) }
            2 => {
                let (hl, hd, hc) = (b.get(5)? as usize + 257, b.get(5)? as usize + 1, b.get(4)? as usize + 4);
                let mut cl = [0u8; 19];
                for &i in [16,17,18,0,8,7,9,6,10,5,11,4,12,3,13,2,14,1,15].iter().take(hc) { cl[i] = b.get(3)? as u8 }
                let h = Huff::new(&cl); let mut l: Vec<u8> = vec![];
                while l.len() < hl + hd {
                    match h.dec(&mut b)? {
                        16 => { let v = *l.last()?; for _ in 0..3 + b.get(2)? { l.push(v) } }
                        17 => for _ in 0..3 + b.get(3)? { l.push(0) },
                        18 => for _ in 0..11 + b.get(7)? { l.push(0) },
                        s => l.push(s as u8),
                    }
                }
                (Huff::new(&l[..hl]), Huff::new(&l[hl..hl + hd]))
            }
            _ => return None,
        };
        loop {
            let s = lit.dec(&mut b)? as usize;
            if s < 256 { out.push(s as u8) } else if s == 256 { break } else {
                let s = s - 257; let len = *LB.get(s)? as usize + b.get(LE[s] as u32)? as usize;
                let ds = dist.dec(&mut b)? as usize; let dd = *DB.get(ds)? as usize + b.get(DE[ds] as u32)? as usize;
                if dd > out.len() { return None }
                for _ in 0..len { out.push(out[out.len() - dd]) }
            }
            if out.len() > limit { return None }
        }
        if last == 1 { return Some(out) }
    }
}

pub fn decode_png(d: &[u8]) -> Option<Image> {
    if d.get(..8)? != b"\x89PNG\r\n\x1a\n" { return None }
    let be = |o: usize| Some(u32::from_be_bytes(d.get(o..o + 4)?.try_into().ok()?));
    let (w, h, depth, ct, il) = (be(16)? as usize, be(20)? as usize, d[24], *d.get(25)?, *d.get(28)?);
    if w == 0 || h == 0 || w > 16384 || h > 16384 || w * h > 100_000_000 || il != 0 { return None }
    let (mut z, mut pal, mut trns, mut p) = (vec![], vec![], vec![], 8);
    while let Some(n) = be(p) {
        let c = d.get(p + 8..p + 8 + n as usize)?;
        match &d[p + 4..p + 8] { b"IDAT" => z.extend_from_slice(c), b"PLTE" => pal = c.to_vec(), b"tRNS" => trns = c.to_vec(), b"IEND" => break, _ => {} }
        p += 12 + n as usize;
    }
    let ch = match ct { 0 | 3 => 1, 2 => 3, 4 => 2, 6 => 4, _ => return None };
    let bits = ch * depth as usize; let bpp = (bits / 8).max(1); let st = (w * bits).div_ceil(8);
    let mut r = inflate(z.get(2..)?, (st + 1) * h + 1)?;
    if r.len() < (st + 1) * h { return None }
    for y in 0..h {
        let o = y * (st + 1); let f = r[o];
        for x in 1..=st {
            let a = if x > bpp { r[o + x - bpp] as i32 } else { 0 };
            let b = if y > 0 { r[o - st - 1 + x] as i32 } else { 0 };
            let c = if y > 0 && x > bpp { r[o - st - 1 + x - bpp] as i32 } else { 0 };
            let v = match f { 0 => 0, 1 => a, 2 => b, 3 => (a + b) / 2, 4 => { let q = a + b - c; let (pa, pb, pc) = ((q - a).abs(), (q - b).abs(), (q - c).abs()); if pa <= pb && pa <= pc { a } else if pb <= pc { b } else { c } } _ => return None };
            r[o + x] = r[o + x].wrapping_add(v as u8);
        }
    }
    let mut px = Vec::with_capacity(w * h);
    for y in 0..h {
        let row = &r[y * (st + 1) + 1..(y + 1) * (st + 1)];
        for x in 0..w {
            let s = |c: usize| -> u32 { match depth { 8 => row[x * ch + c] as u32, 16 => row[(x * ch + c) * 2] as u32, n => { let n = n as usize; let v = (row[x * n / 8] as usize >> (8 - n - (x * n) % 8)) & ((1 << n) - 1); if ct == 3 { v as u32 } else { (v * 255 / ((1 << n) - 1)) as u32 } } } };
            let (rr, g, b, a) = match ct {
                0 => (s(0), s(0), s(0), 255), 2 => (s(0), s(1), s(2), 255), 4 => (s(0), s(0), s(0), s(1)), 6 => (s(0), s(1), s(2), s(3)),
                _ => { let i = s(0) as usize; let q = pal.get(i * 3..i * 3 + 3)?; (q[0] as u32, q[1] as u32, q[2] as u32, trns.get(i).map_or(255, |v| *v as u32)) }
            };
            let m = |v: u32| (v * a + 127) / 255;
            px.push(a << 24 | m(rr) << 16 | m(g) << 8 | m(b));
        }
    }
    Some(Image { w: w as i32, h: h as i32, px })
}

/// Encode opaque RGB. Uses run-length matches with fixed Huffman codes: small for UI screenshots, and simple.
pub fn encode_png(w: i32, h: i32, px: &[u32]) -> Vec<u8> {
    let st = w as usize * 3;
    let mut raw = Vec::with_capacity((st + 1) * h as usize);
    let mut prev = vec![0u8; st];
    for y in 0..h as usize {
        let row: Vec<u8> = px[y * w as usize..(y + 1) * w as usize].iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
        raw.push(2); raw.extend(row.iter().zip(&prev).map(|(a, b)| a.wrapping_sub(*b)));
        prev = row;
    }
    let mut z = vec![0x78u8, 0x01]; let (mut acc, mut n) = (0u32, 0u32);
    let mut put = |z: &mut Vec<u8>, v: u32, c: u32| { acc |= v << n; n += c; while n >= 8 { z.push(acc as u8); acc >>= 8; n -= 8 } };
    let rev = |v: u32, c: u32| v.reverse_bits() >> (32 - c);
    let code = |s: u32| match s { 0..=143 => (rev(0x30 + s, 8), 8), 144..=255 => (rev(0x190 + s - 144, 9), 9), 256..=279 => (rev(s - 256, 7), 7), _ => (rev(0xc0 + s - 280, 8), 8) };
    put(&mut z, 1, 1); put(&mut z, 1, 2);
    let mut i = 0;
    while i < raw.len() {
        let mut best = (0usize, 0usize);
        for (k, &d) in [1usize, 3].iter().enumerate() {
            if i >= d { let mut l = 0; while l < 258 && i + l < raw.len() && raw[i + l] == raw[i + l - d] { l += 1 } if l > best.0 { best = (l, k) } }
        }
        if best.0 >= 4 {
            let li = LB.iter().rposition(|&b| b as usize <= best.0).unwrap();
            let (c, b) = code(257 + li as u32); put(&mut z, c, b);
            if LE[li] > 0 { put(&mut z, best.0 as u32 - LB[li] as u32, LE[li] as u32) }
            put(&mut z, rev([0, 2][best.1], 5), 5); i += best.0;
        } else { let (c, b) = code(raw[i] as u32); put(&mut z, c, b); i += 1 }
    }
    let (c, b) = code(256); put(&mut z, c, b); put(&mut z, 0, 7);
    let (mut a, mut bb) = (1u32, 0u32); for &x in &raw { a = (a + x as u32) % 65521; bb = (bb + a) % 65521 }
    z.extend((bb << 16 | a).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |t: &[u8], d: &[u8]| { out.extend((d.len() as u32).to_be_bytes()); let s = out.len(); out.extend(t); out.extend(d); let c = crc32(&out[s..]); out.extend(c.to_be_bytes()) };
    let mut hd = vec![]; hd.extend((w as u32).to_be_bytes()); hd.extend((h as u32).to_be_bytes()); hd.extend([8, 2, 0, 0, 0]);
    chunk(b"IHDR", &hd); chunk(b"IDAT", &z); chunk(b"IEND", b"");
    out
}
/// Make a picture fit into `mw` by `mh`, each new dot being the average of what it covers.
pub fn shrink(px: &[u32], w: i32, h: i32, mw: i32, mh: i32) -> Image {
    let k = (mw as f32 / w as f32).min(mh as f32 / h as f32).min(1.0); let (nw, nh) = (((w as f32 * k).round() as i32).max(1), ((h as f32 * k).round() as i32).max(1)); if k == 1.0 { return Image { w, h, px: px.to_vec() }; }
    let mut out = Vec::with_capacity((nw * nh) as usize);
    for y in 0..nh { let (y0, y1) = ((y as i64 * h as i64 / nh as i64) as i32, (((y + 1) as i64 * h as i64 + nh as i64 - 1) / nh as i64) as i32); for x in 0..nw {
        let (x0, x1) = ((x as i64 * w as i64 / nw as i64) as i32, (((x + 1) as i64 * w as i64 + nw as i64 - 1) / nw as i64) as i32); let mut s = [0u32; 3];
        for r in y0..y1 { for p in &px[(r * w + x0) as usize..(r * w + x1) as usize] { s[0] += p >> 16 & 255; s[1] += p >> 8 & 255; s[2] += p & 255; } }
        let n = ((y1 - y0) * (x1 - x0)) as u32; out.push(0xff00_0000 | (s[0] / n) << 16 | (s[1] / n) << 8 | s[2] / n);
    } }
    Image { w: nw, h: nh, px: out }
}
pub fn crc32(d: &[u8]) -> u32 {
    let mut t = [0u32; 256];
    for i in 0..256u32 { let mut c = i; for _ in 0..8 { c = if c & 1 == 1 { 0xedb88320 ^ (c >> 1) } else { c >> 1 } } t[i as usize] = c }
    !d.iter().fold(!0u32, |c, b| t[((c ^ *b as u32) & 255) as usize] ^ (c >> 8))
}
pub fn load(p: &str) -> Option<Image> { decode_png(&std::fs::read(p).ok()?) }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn png_round_trip() {
        let px: Vec<u32> = (0..64 * 40u32).map(|i| 0xff000000 | (i * 7919) & 0xffff ^ ((i / 64) << 18)).collect();
        let i = decode_png(&encode_png(64, 40, &px)).unwrap();
        assert_eq!((i.w, i.h), (64, 40)); assert!(i.px == px);
    }
    #[test]
    fn rejects_garbage() { assert!(decode_png(b"\x89PNG\r\n\x1a\nnope").is_none()); assert!(inflate(&[7, 1, 2], 100).is_none()); }
    #[test]
    fn crc() { assert_eq!(crc32(b"123456789"), 0xcbf43926) }
}
