//! Evdev key codes to characters and names (US layout).
pub const ESC: u32 = 1; pub const BACKSPACE: u32 = 14; pub const TAB: u32 = 15; pub const ENTER: u32 = 28; pub const LCTRL: u32 = 29;
pub const LSHIFT: u32 = 42; pub const RSHIFT: u32 = 54; pub const LALT: u32 = 56; pub const CAPS: u32 = 58; pub const KPENTER: u32 = 96;
pub const RCTRL: u32 = 97; pub const PRINT: u32 = 99; pub const RALT: u32 = 100; pub const HOME: u32 = 102; pub const UP: u32 = 103; pub const PGUP: u32 = 104;
pub const LEFT: u32 = 105; pub const RIGHT: u32 = 106; pub const END: u32 = 107; pub const DOWN: u32 = 108; pub const PGDN: u32 = 109;
pub const INSERT: u32 = 110; pub const DELETE: u32 = 111; pub const LSUPER: u32 = 125; pub const RSUPER: u32 = 126; pub const F1: u32 = 59;

pub const SHIFT: u32 = 1; pub const LOCK: u32 = 2; pub const CTRL: u32 = 4; pub const ALT: u32 = 8; pub const SUPER: u32 = 64;

const LOW: &[u8] = b"\0\x001234567890-=\0\0qwertyuiop[]\0\0asdfghjkl;'`\0\\zxcvbnm,./\0*\0 ";
const UPP: &[u8] = b"\0\0!@#$%^&*()_+\0\0QWERTYUIOP{}\0\0ASDFGHJKL:\"~\0|ZXCVBNM<>?\0*\0 ";
pub fn ch(code: u32, mods: u32) -> Option<char> {
    let keypad = match code { 55 => '*', 71 => '7', 72 => '8', 73 => '9', 74 => '-', 75 => '4', 76 => '5', 77 => '6', 78 => '+', 79 => '1', 80 => '2', 81 => '3', 82 => '0', 83 => '.', 98 => '/', 117 => '=', _ => '\0' };
    if keypad != '\0' { return Some(keypad); }
    let l = *LOW.get(code as usize)?;
    if l == 0 { return None; }
    let up = (mods & SHIFT != 0) ^ (l.is_ascii_lowercase() && mods & LOCK != 0);
    Some(if up { UPP[code as usize] } else { l } as char)
}
pub fn modifier(code: u32) -> u32 { match code { LCTRL | RCTRL => CTRL, LSHIFT | RSHIFT => SHIFT, LALT | RALT => ALT, LSUPER | RSUPER => SUPER, _ => 0 } }
pub fn name(code: u32) -> String {
    match code {
        ESC => "esc".into(), BACKSPACE => "backspace".into(), TAB => "tab".into(), ENTER | KPENTER => "enter".into(), PRINT => "print".into(), HOME => "home".into(), END => "end".into(),
        UP => "up".into(), DOWN => "down".into(), LEFT => "left".into(), RIGHT => "right".into(), PGUP => "pageup".into(), PGDN => "pagedown".into(), DELETE => "delete".into(), INSERT => "insert".into(),
        57 => "space".into(), 59..=68 => format!("f{}", code - 58), 87 => "f11".into(), 88 => "f12".into(),
        LSUPER | RSUPER => "super".into(),
        _ => ch(code, 0).map(|c| c.to_string()).unwrap_or_default(),
    }
}
/// "ctrl+shift+n" style description of a key press, matching the format used in preferences and menus.
pub fn chord(code: u32, mods: u32) -> String {
    let n = name(code); let mut s = String::new();
    for (m, t) in [(CTRL, "ctrl+"), (ALT, "alt+"), (SHIFT, "shift+"), (SUPER, "super+")] { if mods & m != 0 && !(n == "super") { s += t } }
    s + &n
}
/// The same shortcut the way `chord` writes it, however a person typed it.
pub fn tidy(c: &str) -> String {
    let c = c.trim().to_lowercase(); let has = |w: &[&str]| c.split('+').any(|p| w.contains(&p.trim())); let mods: [(&[&str], &str); 4] = [(&["ctrl", "control"], "ctrl+"), (&["alt", "option"], "alt+"), (&["shift"], "shift+"), (&["super", "win", "windows", "cmd", "meta"], "super+")];
    let key = c.split('+').map(|p| p.trim()).filter(|p| !mods.iter().any(|m| m.0.contains(p))).last().unwrap_or(""); let key = match key { "" if c.ends_with("++") => "=", "escape" => "esc", "return" => "enter", "del" => "delete", "printscreen" => "print", k => k };
    mods.iter().filter(|m| has(m.0)).map(|m| m.1).collect::<String>() + key
}
/// "ctrl+shift+n" -> "Ctrl Shift N", for display.
pub fn pretty(chord: &str) -> String {
    chord.split('+').map(|p| { let mut c = p.chars(); c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default() }).collect::<Vec<_>>().join(" ")
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn table() {
        assert_eq!((ch(30, 0), ch(30, SHIFT), ch(30, LOCK), ch(30, LOCK | SHIFT)), (Some('a'), Some('A'), Some('A'), Some('a')));
        assert_eq!((ch(2, SHIFT), ch(2, LOCK), ch(57, 0), ch(53, SHIFT), ch(43, 0), ch(ESC, 0)), (Some('!'), Some('1'), Some(' '), Some('?'), Some('\\'), None));
        assert_eq!(chord(49, CTRL | SHIFT), "ctrl+shift+n"); assert_eq!(chord(LEFT, SUPER), "super+left"); assert_eq!(pretty("ctrl+n"), "Ctrl N");
        assert_eq!((tidy("Super+Shift+T"), tidy("win + escape"), tidy("print"), tidy("super+=")), ("shift+super+t".into(), "super+esc".into(), "print".into(), "super+=".into()));
    }
}
