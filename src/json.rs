//! JSON values. Objects keep their order and numbers keep their exact spelling, so a conversation can be stored and
//! sent back to a model byte for byte as it arrived.
use std::fmt;

#[derive(Clone, Debug, PartialEq, Default)]
pub enum J { #[default] Null, Bool(bool), Num(String), Str(String), Arr(Vec<J>), Obj(Vec<(String, J)>) }
static NULL: J = J::Null;

impl From<&str> for J { fn from(v: &str) -> J { J::Str(v.into()) } }
impl From<String> for J { fn from(v: String) -> J { J::Str(v) } }
impl From<&String> for J { fn from(v: &String) -> J { J::Str(v.clone()) } }
impl From<bool> for J { fn from(v: bool) -> J { J::Bool(v) } }
impl From<Vec<J>> for J { fn from(v: Vec<J>) -> J { J::Arr(v) } }
impl From<&J> for J { fn from(v: &J) -> J { v.clone() } }
impl From<f64> for J { fn from(v: f64) -> J { if v.is_finite() { J::Num(format!("{v}")) } else { J::Null } } }
macro_rules! ints { ($($t:ty)*) => { $(impl From<$t> for J { fn from(v: $t) -> J { J::Num(v.to_string()) } })* } }
ints!(i32 u32 i64 u64 usize);
impl<T: Into<J>> From<Option<T>> for J { fn from(v: Option<T>) -> J { v.map_or(J::Null, |v| v.into()) } }

/// `jo!{"name": value, ...}` builds an object, `ja![a, b]` an array.
#[macro_export]
macro_rules! jo { ($($k:literal : $v:expr),* $(,)?) => { $crate::json::J::Obj(vec![$(($k.to_string(), $crate::json::J::from($v))),*]) } }
#[macro_export]
macro_rules! ja { ($($v:expr),* $(,)?) => { $crate::json::J::Arr(vec![$($crate::json::J::from($v)),*]) } }

impl std::ops::Index<&str> for J { type Output = J; fn index(&self, k: &str) -> &J { if let J::Obj(o) = self { o.iter().find(|e| e.0 == k).map_or(&NULL, |e| &e.1) } else { &NULL } } }
impl std::ops::Index<usize> for J { type Output = J; fn index(&self, i: usize) -> &J { self.arr().get(i).unwrap_or(&NULL) } }
impl J {
    pub fn str(&self) -> &str { if let J::Str(s) = self { s } else { "" } }
    pub fn arr(&self) -> &[J] { if let J::Arr(a) = self { a } else { &[] } }
    pub fn obj(&self) -> &[(String, J)] { if let J::Obj(o) = self { o } else { &[] } }
    pub fn num(&self) -> Option<f64> { if let J::Num(n) = self { n.parse().ok() } else { None } }
    pub fn int(&self) -> i64 { self.num().unwrap_or(0.0) as i64 }
    pub fn on(&self) -> bool { *self == J::Bool(true) }
    pub fn is_null(&self) -> bool { *self == J::Null }
    pub fn set(&mut self, k: &str, v: impl Into<J>) {
        if !matches!(self, J::Obj(_)) { *self = J::Obj(vec![]); }
        if let J::Obj(o) = self { match o.iter_mut().find(|e| e.0 == k) { Some(e) => e.1 = v.into(), None => o.push((k.into(), v.into())) } }
    }
    pub fn push(&mut self, v: impl Into<J>) { if !matches!(self, J::Arr(_)) { *self = J::Arr(vec![]); } if let J::Arr(a) = self { a.push(v.into()) } }
    /// Append text to a string member, creating it if needed.
    pub fn append(&mut self, k: &str, t: &str) { if let J::Obj(o) = self { if let Some((_, J::Str(s))) = o.iter_mut().find(|e| e.0 == k) { s.push_str(t); return; } } self.set(k, t); }

    pub fn parse(s: &str) -> Result<J, String> {
        let mut p = P { b: s.as_bytes(), i: 0 }; let v = p.value(0)?; p.ws();
        if p.i == p.b.len() { Ok(v) } else { Err(format!("unexpected text at {}", p.i)) }
    }
}
struct P<'a> { b: &'a [u8], i: usize }
impl P<'_> {
    fn ws(&mut self) { while matches!(self.b.get(self.i), Some(b' ' | b'\n' | b'\r' | b'\t')) { self.i += 1 } }
    fn err<T>(&self, m: &str) -> Result<T, String> { Err(format!("{m} at {}", self.i)) }
    fn word(&mut self, w: &str, v: J) -> Result<J, String> { if self.b[self.i..].starts_with(w.as_bytes()) { self.i += w.len(); Ok(v) } else { self.err("unknown word") } }
    fn value(&mut self, depth: u32) -> Result<J, String> {
        if depth > 200 { return self.err("nested too deeply"); }
        self.ws();
        match self.b.get(self.i) {
            None => self.err("unexpected end"),
            Some(b'n') => self.word("null", J::Null), Some(b't') => self.word("true", J::Bool(true)), Some(b'f') => self.word("false", J::Bool(false)),
            Some(b'"') => self.string().map(J::Str),
            Some(b'[') => {
                self.i += 1; let mut v = vec![]; self.ws();
                if self.b.get(self.i) == Some(&b']') { self.i += 1; return Ok(J::Arr(v)); }
                loop { v.push(self.value(depth + 1)?); self.ws(); match self.b.get(self.i) { Some(b',') => self.i += 1, Some(b']') => { self.i += 1; return Ok(J::Arr(v)) } _ => return self.err("expected , or ]") } }
            }
            Some(b'{') => {
                self.i += 1; let mut v = vec![]; self.ws();
                if self.b.get(self.i) == Some(&b'}') { self.i += 1; return Ok(J::Obj(v)); }
                loop {
                    self.ws(); if self.b.get(self.i) != Some(&b'"') { return self.err("expected a name"); } let k = self.string()?; self.ws();
                    if self.b.get(self.i) != Some(&b':') { return self.err("expected :"); } self.i += 1;
                    v.push((k, self.value(depth + 1)?)); self.ws();
                    match self.b.get(self.i) { Some(b',') => self.i += 1, Some(b'}') => { self.i += 1; return Ok(J::Obj(v)) } _ => return self.err("expected , or }") }
                }
            }
            Some(b'-' | b'0'..=b'9') => {
                let s = self.i; while matches!(self.b.get(self.i), Some(b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9')) { self.i += 1 }
                let t = std::str::from_utf8(&self.b[s..self.i]).unwrap(); if t.parse::<f64>().is_ok() { Ok(J::Num(t.into())) } else { self.err("bad number") }
            }
            _ => self.err("unexpected character"),
        }
    }
    fn hex(&mut self) -> Result<u32, String> { let h = self.b.get(self.i..self.i + 4).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u32::from_str_radix(h, 16).ok()); self.i += 4; h.ok_or_else(|| "bad \\u escape".into()) }
    fn string(&mut self) -> Result<String, String> {
        self.i += 1; let mut out: Vec<u8> = vec![];
        loop {
            let s = self.i; while !matches!(self.b.get(self.i), None | Some(b'"' | b'\\' | 0..=0x1f)) { self.i += 1 } out.extend(&self.b[s..self.i]);
            match self.b.get(self.i) {
                Some(b'"') => { self.i += 1; return String::from_utf8(out).map_err(|_| "text is not valid".into()); }
                Some(b'\\') => {
                    self.i += 1; let c = *self.b.get(self.i).ok_or("unexpected end")?; self.i += 1;
                    let c = match c {
                        b'n' => '\n', b't' => '\t', b'r' => '\r', b'b' => '\u{8}', b'f' => '\u{c}', b'"' | b'\\' | b'/' => c as char,
                        b'u' => {
                            let mut u = self.hex()?;
                            if (0xd800..0xdc00).contains(&u) && self.b.get(self.i..self.i + 2) == Some(b"\\u") { let at = self.i; self.i += 2; let l = self.hex()?; if (0xdc00..0xe000).contains(&l) { u = 0x10000 + ((u - 0xd800) << 10) + (l - 0xdc00); } else { self.i = at; } }
                            char::from_u32(u).unwrap_or('\u{fffd}')
                        }
                        _ => return self.err("bad escape"),
                    };
                    out.extend(c.encode_utf8(&mut [0; 4]).as_bytes());
                }
                None => return self.err("unexpected end of text"), _ => return self.err("control character in text"),
            }
        }
    }
}
fn quote(f: &mut fmt::Formatter, s: &str) -> fmt::Result {
    f.write_str("\"")?; let mut from = 0;
    for (i, c) in s.char_indices() {
        let e = match c { '"' => "\\\"", '\\' => "\\\\", '\n' => "\\n", '\r' => "\\r", '\t' => "\\t", c if (c as u32) < 0x20 => "", _ => continue };
        f.write_str(&s[from..i])?; if e.is_empty() { write!(f, "\\u{:04x}", c as u32)? } else { f.write_str(e)? } from = i + c.len_utf8();
    }
    f.write_str(&s[from..])?; f.write_str("\"")
}
impl fmt::Display for J {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            J::Null => f.write_str("null"), J::Bool(b) => write!(f, "{b}"), J::Num(n) => f.write_str(n), J::Str(s) => quote(f, s),
            J::Arr(a) => { f.write_str("[")?; for (i, v) in a.iter().enumerate() { if i > 0 { f.write_str(",")?; } v.fmt(f)?; } f.write_str("]") }
            J::Obj(o) => { f.write_str("{")?; for (i, (k, v)) in o.iter().enumerate() { if i > 0 { f.write_str(",")?; } quote(f, k)?; f.write_str(":")?; v.fmt(f)?; } f.write_str("}") }
        }
    }
}

pub fn base64(d: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"; let mut s = String::with_capacity(d.len().div_ceil(3) * 4);
    for c in d.chunks(3) { let v = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32; for i in 0..4 { s.push(if i <= c.len() { A[(v >> (18 - 6 * i) & 63) as usize] as char } else { '=' }); } }
    s
}
pub fn unbase64(s: &str) -> Vec<u8> {
    let (mut v, mut n, mut out) = (0u32, 0, Vec::with_capacity(s.len() * 3 / 4));
    for b in s.bytes() { let d = match b { b'A'..=b'Z' => b - b'A', b'a'..=b'z' => b - b'a' + 26, b'0'..=b'9' => b - b'0' + 52, b'+' => 62, b'/' => 63, _ => continue }; v = v << 6 | d as u32; n += 6; if n >= 8 { n -= 8; out.push((v >> n) as u8); } }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn round_trips_exactly() {
        for s in [r#"{"b":1.0,"a":[1e5,-0,true,null,"x"],"é\n":{"":""}}"#, r#""\u0001 \" \\ 😀""#, "[]", "{}"] { assert_eq!(J::parse(s).unwrap().to_string(), s); }
        assert_eq!(J::parse(r#""\ud83d\ude00\/\u00e9\ud800x""#).unwrap().str(), "😀/é\u{fffd}x");
    }
    #[test]
    fn rejects_broken_text() {
        for s in ["", "{", "[1,]", "{\"a\":}", "\"abc", "{\"a\":1}x", "nul", "1.2.3", "\"\\q\"", "\"\\u12\"", "\"a\nb\"", &"[".repeat(100_000)] { assert!(J::parse(s).is_err(), "{}", &s[..s.len().min(20)]); }
    }
    #[test]
    fn building_and_reading() {
        let mut v = jo! {"a": 1, "list": ja!["x", 2.5, true]}; v.set("a", "now"); v.append("a", "!"); v.append("new", "t");
        assert_eq!(v.to_string(), r#"{"a":"now!","list":["x",2.5,true],"new":"t"}"#); assert_eq!(v["list"][1].num(), Some(2.5)); assert!(v["none"]["deeper"][3].is_null());
    }
    #[test]
    fn base64_both_ways() { for (a, b) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foobar", "Zm9vYmFy")] { assert_eq!(base64(a.as_bytes()), b); assert_eq!(unbase64(b), a.as_bytes()); } }
}
