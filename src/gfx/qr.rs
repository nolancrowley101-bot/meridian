//! QR codes, so that a phone can pick up an address from the screen: text of up to 213 bytes, able to lose 15% of its dots.

/// Per version: blocks of the first size, data bytes in them, blocks one byte longer, check bytes per block.
const V: [(usize, usize, usize, usize); 10] = [(1, 16, 0, 10), (1, 28, 0, 16), (1, 44, 0, 26), (2, 32, 0, 18), (2, 43, 0, 24), (4, 27, 0, 16), (4, 31, 0, 18), (2, 38, 2, 22), (3, 36, 2, 22), (4, 43, 1, 26)];
const ALIGN: [&[usize]; 10] = [&[], &[6, 18], &[6, 22], &[6, 26], &[6, 30], &[6, 34], &[6, 22, 38], &[6, 24, 42], &[6, 26, 46], &[6, 28, 50]];

fn mul(a: u8, b: u8) -> u8 { let (mut r, mut a, mut b) = (0u8, a as u16, b); while b > 0 { if b & 1 > 0 { r ^= a as u8; } a <<= 1; if a & 256 > 0 { a ^= 0x11d; } b >>= 1; } r }
/// Reed-Solomon: the remainder that lets a reader repair what it could not see.
fn check(d: &[u8], n: usize) -> Vec<u8> {
    let mut g = vec![0u8; n]; g[n - 1] = 1; let mut root = 1u8; for _ in 0..n { for i in 0..n { g[i] = mul(g[i], root); if i + 1 < n { g[i] ^= g[i + 1]; } } root = mul(root, 2); }
    let mut r = vec![0u8; n]; for b in d { let f = b ^ r.remove(0); r.push(0); for (x, g) in r.iter_mut().zip(&g) { *x ^= mul(*g, f); } } r
}
fn bch(v: u32, poly: u32, bits: u32) -> u32 { let mut r = v << bits; let top = 31 - poly.leading_zeros(); while r != 0 && 31 - r.leading_zeros() >= top { r ^= poly << (31 - r.leading_zeros() - top); } v << bits | r }

/// The dots of the code, row by row, and how many there are in a row.
pub fn encode(t: &str) -> Option<(usize, Vec<bool>)> {
    let d = t.as_bytes(); let v = (0..10).find(|i| { let (a, n, b, _) = V[*i]; a * n + b * (n + 1) >= d.len() + if *i == 9 { 3 } else { 2 } })?; let (a, n, b, e) = V[v]; let total = a * n + b * (n + 1);
    // the message: its kind, its length, the bytes, then filling
    let mut bits: Vec<bool> = vec![]; let mut put = |x: u32, n: u32| for i in (0..n).rev() { bits.push(x >> i & 1 > 0) }; put(4, 4); put(d.len() as u32, if v == 9 { 16 } else { 8 }); for c in d { put(*c as u32, 8); } put(0, 4);
    bits.truncate(total * 8); while bits.len() % 8 > 0 { bits.push(false); } let mut data: Vec<u8> = bits.chunks(8).map(|c| c.iter().fold(0, |a, b| a << 1 | *b as u8)).collect(); let mut fill = 0xec; while data.len() < total { data.push(fill); fill ^= 0xec ^ 0x11; }
    let mut blocks = vec![]; let mut at = 0; for i in 0..a + b { let k = n + (i >= a) as usize; blocks.push((data[at..at + k].to_vec(), check(&data[at..at + k], e))); at += k; }
    let mut out = vec![]; for i in 0..=n { for (d, _) in &blocks { if let Some(x) = d.get(i) { out.push(*x); } } } for i in 0..e { for (_, c) in &blocks { out.push(c[i]); } }
    // the fixed parts: three finders, the lines between them, small squares, room for the format
    let s = 21 + v * 4; let mut m = vec![false; s * s]; let mut fixed = vec![false; s * s];
    let mut set = |x: usize, y: usize, on: bool| { m[y * s + x] = on; fixed[y * s + x] = true; };
    for i in 0..s { set(6, i, i % 2 == 0); set(i, 6, i % 2 == 0); }
    for (cx, cy) in [(3i32, 3i32), (s as i32 - 4, 3), (3, s as i32 - 4)] { for y in -4..=4i32 { for x in -4..=4i32 { let (px, py) = (cx + x, cy + y); if px >= 0 && py >= 0 && px < s as i32 && py < s as i32 { let r = x.abs().max(y.abs()); set(px as usize, py as usize, r != 2 && r != 4); } } } }
    let al = ALIGN[v]; for (i, cy) in al.iter().enumerate() { for (j, cx) in al.iter().enumerate() { let l = al.len() - 1; if (i, j) == (0, 0) || (i, j) == (0, l) || (i, j) == (l, 0) { continue; } for y in 0..5 { for x in 0..5 { let r = (x as i32 - 2).abs().max((y as i32 - 2).abs()); set(cx + x - 2, cy + y - 2, r != 1); } } } }
    let format = |mask: u32, set: &mut dyn FnMut(usize, usize, bool)| { let f = bch(mask, 0x537, 10) ^ 0x5412; let b = |i: u32| f >> i & 1 > 0; for i in 0..6 { set(8, i as usize, b(i)); } set(8, 7, b(6)); set(8, 8, b(7)); set(7, 8, b(8)); for i in 9..15 { set(14 - i as usize, 8, b(i)); } for i in 0..8 { set(s - 1 - i as usize, 8, b(i)); } for i in 8..15 { set(8, s - 15 + i as usize, b(i)); } set(8, s - 8, true); };
    format(0, &mut set); if v >= 6 { let f = bch(v as u32 + 1, 0x1f25, 12); for i in 0..18 { let (a, b) = (s - 11 + i % 3, i / 3); set(a, b, f >> i & 1 > 0); set(b, a, f >> i & 1 > 0); } }
    // the message winds upwards and downwards in pairs of columns, from the right
    let mut i = 0; let mut x = s as i32 - 1; let mut up = true;
    while x > 0 { if x == 6 { x -= 1; } for k in 0..s { let y = if up { s - 1 - k } else { k }; for c in 0..2 { let p = y * s + x as usize - c; if !fixed[p] { m[p] = out.get(i >> 3).is_some_and(|b| b >> (7 - (i & 7)) & 1 > 0); i += 1; } } } up = !up; x -= 2; }
    // of the eight ways to break up patterns, the one that leaves the fewest
    (0..8u32).map(|k| {
        let mut q = m.clone(); for y in 0..s { for x in 0..s { let f = match k { 0 => (x + y) % 2, 1 => y % 2, 2 => x % 3, 3 => (x + y) % 3, 4 => (x / 3 + y / 2) % 2, 5 => x * y % 2 + x * y % 3, 6 => (x * y % 2 + x * y % 3) % 2, _ => ((x + y) % 2 + x * y % 3) % 2 }; if f == 0 && !fixed[y * s + x] { q[y * s + x] ^= true; } } }
        format(k, &mut |x, y, on| q[y * s + x] = on); (score(&q, s), q)
    }).min_by_key(|q| q.0).map(|q| (s, q.1))
}
fn score(m: &[bool], s: usize) -> usize {
    let mut n = 0; const LIKE: [bool; 7] = [true, false, true, true, true, false, true];
    for flip in [false, true] { let at = |a: usize, b: usize| if flip { m[b * s + a] } else { m[a * s + b] }; for a in 0..s {
        let mut run = 1; for b in 1..=s { if b < s && at(a, b) == at(a, b - 1) { run += 1; } else { if run >= 5 { n += run - 2; } run = 1; } }
        for b in 0..=s - 7 { if (0..7).all(|i| at(a, b + i) == LIKE[i]) { let clear = |r: std::ops::Range<i32>| r.into_iter().all(|i| i < 0 || i >= s as i32 || !at(a, i as usize)); if clear(b as i32 - 4..b as i32) || clear(b as i32 + 7..b as i32 + 11) { n += 40; } } }
    } }
    for y in 1..s { for x in 1..s { let c = m[y * s + x]; if c == m[y * s + x - 1] && c == m[(y - 1) * s + x] && c == m[(y - 1) * s + x - 1] { n += 3; } } }
    let dark = m.iter().filter(|d| **d).count() * 100 / (s * s); n + (dark as i32 - 50).unsigned_abs() as usize / 5 * 10
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn known_sums() {
        // from the standard's own worked examples: format M with mask 5, version 7, and check bytes for "HELLO WORLD"
        assert_eq!(bch(5, 0x537, 10) ^ 0x5412, 0b100000011001110); assert_eq!(bch(7, 0x1f25, 12), 0b000111110010010100);
        assert_eq!(check(&[32, 91, 11, 120, 209, 114, 220, 77, 67, 64, 236, 17, 236, 17, 236, 17], 10), [196, 35, 39, 119, 235, 215, 231, 226, 93, 23]);
        assert_eq!(encode("http://192.168.1.20:8765/#p=ABCDEFGHJKMNPQRS").unwrap().0, 33); assert_eq!(encode(&"a".repeat(213)).unwrap().0, 57); assert!(encode(&"a".repeat(214)).is_none());
    }
}
