//! Arithmetic used by both the launcher and the Calculator app.
struct P<'a> { s: std::iter::Peekable<std::str::Chars<'a>>, depth: u32 }
impl P<'_> {
    fn ws(&mut self) { while self.s.peek().is_some_and(|c| c.is_whitespace()) { self.s.next(); } }
    fn eat(&mut self, c: char) -> bool { self.ws(); if self.s.peek() == Some(&c) { self.s.next(); true } else { false } }
    fn sum(&mut self) -> Option<f64> { let mut v = self.mul()?; loop { if self.eat('+') { v += self.mul()? } else if self.eat('-') || self.eat('−') { v -= self.mul()? } else { return Some(v) } } }
    fn mul(&mut self) -> Option<f64> {
        let mut v = self.unary()?;
        loop { if self.eat('*') || self.eat('×') { v *= self.unary()? } else if self.eat('/') || self.eat('÷') { v /= self.unary()? } else if self.eat('%') { self.ws(); if self.s.peek().is_some_and(|c| c.is_ascii_digit() || *c == '(') { v %= self.unary()? } else { v /= 100.0 } } else { return Some(v) } }
    }
    fn unary(&mut self) -> Option<f64> { if self.eat('-') || self.eat('−') { Some(-self.unary()?) } else if self.eat('+') { self.unary() } else { self.pow() } }
    fn pow(&mut self) -> Option<f64> { let v = self.atom()?; if self.eat('^') { Some(v.powf(self.unary()?)) } else { Some(v) } }
    fn atom(&mut self) -> Option<f64> {
        self.depth += 1; if self.depth > 200 { return None; }
        self.ws();
        if self.eat('(') { let v = self.sum()?; return self.eat(')').then_some(v); }
        let mut t = String::new();
        if self.s.peek()?.is_alphabetic() {
            while self.s.peek().is_some_and(|c| c.is_alphanumeric()) { t.push(self.s.next()?) }
            return match t.as_str() { "pi" | "π" => Some(std::f64::consts::PI), "e" => Some(std::f64::consts::E), _ => {
                if !self.eat('(') { return None; } let v = self.sum()?; if !self.eat(')') { return None; }
                Some(match t.as_str() { "sqrt" => v.sqrt(), "sin" => v.sin(), "cos" => v.cos(), "tan" => v.tan(), "ln" => v.ln(), "log" => v.log10(), "abs" => v.abs(), "round" => v.round(), _ => return None })
            } };
        }
        while self.s.peek().is_some_and(|c| c.is_ascii_digit() || *c == '.' || *c == ',') { let c = self.s.next()?; if c != ',' { t.push(c) } }
        t.parse().ok()
    }
}
pub fn eval(s: &str) -> Option<f64> { let mut p = P { s: s.chars().peekable(), depth: 0 }; let v = p.sum()?; p.ws(); (p.s.next().is_none() && v.is_finite()).then_some(v) }
pub fn show(v: f64) -> String {
    if v != 0.0 && (v.abs() >= 1e15 || v.abs() < 1e-9) { return format!("{v:e}"); }
    let digits = (14 - v.abs().max(1.0).log10() as i32).clamp(0, 10) as usize;
    let s = format!("{v:.digits$}"); let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.') } else { &s };
    if s == "-0" { "0".into() } else { s.into() }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn arithmetic() {
        for (e, r) in [("2+3*4", "14"), ("(2+3)*4", "20"), ("-2^2", "-4"), ("2^3^2", "512"), ("0.1+0.2", "0.3"), ("200*15%", "30"), ("10%3", "1"), ("sqrt(2)^2", "2"), ("1,000/8", "125"), ("7 ÷ 2 − 1", "2.5")] { assert_eq!(show(eval(e).expect(e)), r, "{e}"); }
        for e in ["", "2+", "1/0", "foo(2)", "2 2", "(1", &"(".repeat(5000)] { assert!(eval(e).is_none(), "{e}"); }
    }
}
