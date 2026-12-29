//! Meridian's icons: line symbols on a 24-unit grid, and app icons in five sets the user can choose from.
use super::path::{stroke_mask, Mask};
use super::{alpha, mix, rect, rgb, Canvas, Color, Path, Rect};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

pub fn data(name: &str) -> &'static str {
    match name {
        "folder" => "M3 7Q3 5 5 5H9L11.5 7.5H19Q21 7.5 21 9.5V17Q21 19 19 19H5Q3 19 3 17Z",
        "folder-plus" => "M3 7Q3 5 5 5H9L11.5 7.5H19Q21 7.5 21 9.5V17Q21 19 19 19H5Q3 19 3 17ZM12 10.5V16M9.25 13.25H14.75",
        "file" => "M6 3H14L19 8V19Q19 21 17 21H7Q5 21 5 19V4Q5 3 6 3ZM14 3V8H19",
        "text" => "M6 3H14L19 8V19Q19 21 17 21H7Q5 21 5 19V4Q5 3 6 3ZM14 3V8H19M8.5 13H15.5M8.5 16.5H13.5",
        "image" => "R3 4 18 16 2.5O8.5 9.5 1.6M4 18L10 12.5L13.5 16L16.5 13L21 17",
        "home" => "M4 11L12 4L20 11M6 9.5V19Q6 20 7 20H17Q18 20 18 19V9.5M10 20V14H14V20",
        "desktop" => "R3 4 18 12 2M8 20H16M12 16V20",
        "download" => "M12 4V15M7.5 10.5L12 15L16.5 10.5M4 19H20",
        "documents" => "M8 3H15L19 7V15Q19 17 17 17H8Q6 17 6 15V5Q6 3 8 3ZM15 3V7H19M3 8V19Q3 21 5 21H14",
        "trash" => "M4 6H20M9 6V4H15V6M6 6L7 19Q7.1 21 9 21H15Q16.9 21 17 19L18 6M10 10.5V16.5M14 10.5V16.5",
        "drive" => "R3 5 18 14 3M3 13H21M7 16H7.1M11 16H17",
        "terminal" => "M5 7L10 12L5 17M12.5 17H19",
        "search" => "O10.5 10.5 6.5M15.5 15.5L20.5 20.5",
        "settings" => "M4 7H13M17 7H20M4 17H7M11 17H20O15 7 2O9 17 2M4 12H20",
        "sun" => "O12 12 4M12 2.5V4.5M12 19.5V21.5M2.5 12H4.5M19.5 12H21.5M5.3 5.3L6.7 6.7M17.3 17.3L18.7 18.7M18.7 5.3L17.3 6.7M6.7 17.3L5.3 18.7",
        "moon" => "M20 14.2C18.9 14.7 17.8 15 16.5 15C11.8 15 9 12.2 9 7.5C9 6.2 9.3 5 9.8 4C6.4 5 4 8.1 4 11.8C4 16.3 7.7 20 12.2 20C15.9 20 19 17.6 20 14.2Z",
        "power" => "M12 3V12M7 6.2C5.2 7.6 4 9.7 4 12.2C4 16.6 7.6 20.2 12 20.2C16.4 20.2 20 16.6 20 12.2C20 9.7 18.8 7.6 17 6.2",
        "restart" => "M20 12C20 16.4 16.4 20 12 20C7.6 20 4 16.4 4 12C4 7.6 7.6 4 12 4C15 4 17.5 5.5 19 8M19.5 3.5V8.3H14.7",
        "eject" => "M12 5L19 14H5L12 5M5 19H19",
        "lock" => "R5 11 14 10 2.5M8 11V8C8 5.8 9.8 4 12 4C14.2 4 16 5.8 16 8V11M12 15V17",
        "wifi" => "M3 10C8 5 16 5 21 10M6 13.3C9.5 9.9 14.5 9.9 18 13.3M9 16.5C10.8 14.8 13.2 14.8 15 16.5M12 19.5V19.6",
        "bluetooth" => "M7 7.5L17 16.5L12 21V3L17 7.5L7 16.5",
        "sound" => "M4 9.5H7.5L12 5.5V18.5L7.5 14.5H4ZM15.5 9C17 10.6 17 13.4 15.5 15M18 6.5C21 9.6 21 14.4 18 17.5",
        "mute" => "M4 9.5H7.5L12 5.5V18.5L7.5 14.5H4ZM15.5 9.5L20.5 14.5M20.5 9.5L15.5 14.5",
        "mic" => "R9 3 6 11 3M6 11C6 14.5 8.6 17 12 17C15.4 17 18 14.5 18 11M12 17V21M9 21H15",
        "clock" => "O12 12 9M12 7V12L15.5 14",
        "network" | "globe" => "O12 12 9M3 12H21M12 3C9 6 8 9 8 12C8 15 9 18 12 21C15 18 16 15 16 12C16 9 15 6 12 3",
        "offline" => "O12 12 9M5.6 5.6L18.4 18.4",
        "battery" => "R2 8 17 9 2.5M22 11V14",
        "grid" => "R4 4 6.5 6.5 1.5R13.5 4 6.5 6.5 1.5R4 13.5 6.5 6.5 1.5R13.5 13.5 6.5 6.5 1.5",
        "list" => "M8 6H20M8 12H20M8 18H20M4 6H4.1M4 12H4.1M4 18H4.1",
        "tile" => "R3 4 18 16 2.5M12 4V20M12 12H21",
        "window" => "R3 4 18 16 2.5M3 9H21",
        "windows" => "R3 8 13 12 2.5M8 8V6.5Q8 4 10.5 4H18.5Q21 4 21 6.5V13.5Q21 16 18.5 16H16",
        "plus" => "M12 5V19M5 12H19",
        "minus" => "M5 12H19",
        "close" => "M6 6L18 18M18 6L6 18",
        "maximize" => "R5.5 5.5 13 13 2",
        "check" => "M5 12.5L10 17.5L19.5 7",
        "back" => "M14.5 5.5L8 12L14.5 18.5",
        "forward" => "M9.5 5.5L16 12L9.5 18.5",
        "up" => "M5.5 14.5L12 8L18.5 14.5",
        "down" => "M5.5 9.5L12 16L18.5 9.5",
        "bell" => "M6 16V10.5C6 7 8.6 4.5 12 4.5C15.4 4.5 18 7 18 10.5V16L19.5 17.5H4.5ZM10 20.5H14",
        "user" => "O12 8 4M4.5 20.5C5 16.5 8 14.5 12 14.5C16 14.5 19 16.5 19.5 20.5",
        "palette" => "M12 3C7 3 3 7 3 12C3 17 7 21 12 21C13.5 21 14 20 13.6 18.9C13 17.2 14 16 15.8 16H18C20 16 21 14.4 21 12C21 7 17 3 12 3ZM7.5 11.5H7.6M10 7.5H10.1M14.5 7.5H14.6M17 11H17.1",
        "keyboard" => "R2 6 20 12 2.5M6 10H6.1M10 10H10.1M14 10H14.1M18 10H18.1M7.5 14.5H16.5",
        "info" => "O12 12 9M12 11V16.5M12 7.7V7.8",
        "warning" => "M12 4L21 19.5H3ZM12 10V14M12 16.8V16.9",
        "cpu" => "R6 6 12 12 2R10 10 4 4 0.5M9 3V6M15 3V6M9 18V21M15 18V21M3 9H6M3 15H6M18 9H21M18 15H21",
        "memory" => "R3 7 18 10 1.5M7 10.5V13.5M12 10.5V13.5M17 10.5V13.5M7 17V19.5M12 17V19.5M17 17V19.5",
        "copy" => "R8 8 12 12 2.5M5 16Q4 16 4 14V6Q4 4 6 4H14Q16 4 16 5",
        "save" => "M5 4H16L20 8V19Q20 20 19 20H5Q4 20 4 19V5Q4 4 5 4ZM8 4V9H15V4M8 20V14H16V20",
        "edit" => "M4 20L5 15.5L16 4.5L19.5 8L8.5 19ZM13.5 7L17 10.5",
        "store" => "M5 8H19L20 20H4ZM8.5 11V7.5C8.5 5.5 10 4 12 4C14 4 15.5 5.5 15.5 7.5V11",
        "camera" => "M4 8Q4 7 5 7H8L9.5 5H14.5L16 7H19Q20 7 20 8V18Q20 19 19 19H5Q4 19 4 18ZO12 13 3.4",
        "calculator" => "R5 3 14 18 2.5M8.5 7.5H15.5M8.5 12H8.6M12 12H12.1M15.5 12H15.6M8.5 16.5H8.6M12 16.5H12.1M15.5 16.5H15.6",
        "activity" => "M3 12H7L10 5L14 19L17 12H21",
        "sparkle" => "M12 3C12.8 8.5 15.5 11.2 21 12C15.5 12.8 12.8 15.5 12 21C11.2 15.5 8.5 12.8 3 12C8.5 11.2 11.2 8.5 12 3Z",
        "dock" => "R3 4 18 16 2.5M7 16.5H17",
        "eye" => "M2.5 12C5 7.5 8 5.5 12 5.5C16 5.5 19 7.5 21.5 12C19 16.5 16 18.5 12 18.5C8 18.5 5 16.5 2.5 12ZO12 12 3",
        "eye-off" => "M4 4L20 20M9.3 5.8Q10.6 5.5 12 5.5C16 5.5 19 7.5 21.5 12Q20.4 14 18.9 15.4M14.6 18.2Q13.4 18.5 12 18.5C8 18.5 5 16.5 2.5 12Q3.9 9.5 5.7 7.9M10 10.2Q9.2 11 9.2 12Q9.2 14.8 12 14.8Q13 14.8 13.8 14",
        "phone" => "R7 2.5 10 19 2.8M10.8 18.6H13.2",
        "agent" => "R4.5 8 15 11.5 4M12 8V4.5M12 4.5V4.4M9.3 12.6V14.4M14.7 12.6V14.4M2.2 12.5V15M21.8 12.5V15",
        "meridian" => "O12 12 9M12 3C7.5 7 7.5 17 12 21M12 3C16.5 7 16.5 17 12 21",
        "external" => "M13 4H20V11M20 4L11 13M9 6H6Q4 6 4 8V18Q4 20 6 20H16Q18 20 18 18V15",
        "heart" => "M12 20C5 15.5 3.5 12 3.5 9C3.5 6.3 5.5 4.5 7.8 4.5C9.6 4.5 11.2 5.5 12 7C12.8 5.5 14.4 4.5 16.2 4.5C18.5 4.5 20.5 6.3 20.5 9C20.5 12 19 15.5 12 20Z",
        "star" => "M12 3.5L14.6 9L20.5 9.7L16.1 13.8L17.3 19.7L12 16.7L6.7 19.7L7.9 13.8L3.5 9.7L9.4 9Z",
        "music" => "M9 17.5V5L19 3V15.5O6.5 17.5 2.5O16.5 15.5 2.5",
        "book" => "M12 6C10 4.5 7 4 3.5 4V18.5C7 18.5 10 19 12 20.5C14 19 17 18.5 20.5 18.5V4C17 4 14 4.5 12 6ZM12 6V20.5",
        "cart" => "M3 4H5.5L8 15.5H18L20.5 7.5H6.3O9.5 19.5 1.4O16.5 19.5 1.4",
        "chart" => "M4 4V20H20M8 16V12M12.5 16V7M17 16V10",
        "game" => "R2.5 7 19 10.5 5M7.5 10V14.5M5.2 12.2H9.8O15.3 13.6 0.7O17.8 11 0.7",
        "coin" => "O12 12 8.5M14.8 9.2C14 8 13 7.8 12 7.8C10.3 7.8 9 8.6 9 9.9C9 13 15 11.2 15 14.2C15 15.5 13.6 16.3 12 16.3C10.8 16.3 9.8 15.9 9 14.9M12 6V7.8M12 16.3V18",
        "leaf" => "M5 19C4 10 9 4.5 20 4.5C20 15 15 20 7 17.5M5 20C7 15 10 11.5 14.5 9.5",
        n if n.starts_with('M') && n.contains(' ') => return own_shape(n),
        _ => "R4 4 16 16 3",
    }
}

/// The icon sets: the name in the preferences, and what to call it.
pub const SETS: [(&str, &str); 5] = [("meridian", "Meridian"), ("round", "Round"), ("outline", "Outline"), ("glass", "Glass"), ("pixel", "Pixel")];
static SET: AtomicUsize = AtomicUsize::new(0);
static LIGHT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Which set to draw from now on, and whether on light or dark surfaces.
pub fn use_set(name: &str, dark: bool) { LIGHT.store(!dark, Relaxed); SET.store(SETS.iter().position(|s| s.0 == name).unwrap_or(0), Relaxed); }

thread_local!(static CACHE: RefCell<HashMap<(String, u32, u32), Rc<Mask>>> = RefCell::new(HashMap::new()));

/// Line symbol centered at (cx, cy) in a `size` box, in the style of the set in use.
pub fn icon(c: &mut Canvas, name: &str, cx: f32, cy: f32, size: f32, color: Color) { icon_in(c, SET.load(Relaxed), name, cx, cy, size, color) }
fn icon_in(c: &mut Canvas, set: usize, name: &str, cx: f32, cy: f32, size: f32, color: Color) {
    match set { 1 => icon_w(c, name, cx, cy, size, 2.2, color), 2 => icon_w(c, name, cx, cy, size, 1.35, color), 4 => pixels(c, name, cx, cy, size, color), _ => icon_w(c, name, cx, cy, size, 1.8, color) }
}
pub fn icon_w(c: &mut Canvas, name: &str, cx: f32, cy: f32, size: f32, weight: f32, color: Color) {
    let k = size * c.scale / 24.0;
    let m = CACHE.with(|h| h.borrow_mut().entry((name.into(), (k * 1000.0) as u32, (weight * 100.0) as u32)).or_insert_with(|| Rc::new(stroke_mask(&Path::parse(data(name)), weight, k))).clone());
    let (x, y) = (((cx - size / 2.0) * c.scale).round() as i32, ((cy - size / 2.0) * c.scale).round() as i32);
    c.mask(&m, x + m.x, y + m.y, color);
}
/// The same symbol made of 16 by 16 dots.
fn pixels(c: &mut Canvas, name: &str, cx: f32, cy: f32, size: f32, color: Color) {
    let d = (size * c.scale / 16.0).round().max(1.0) as i32;
    let m = CACHE.with(|h| h.borrow_mut().entry((name.into(), d as u32, u32::MAX)).or_insert_with(|| {
        let m = stroke_mask(&Path::parse(data(name)), 1.9, 16.0 / 24.0); let (w, h) = (m.w * d, m.h * d);
        let a = (0..w * h).map(|i| if m.cov[((i / w / d) * m.w + (i % w) / d) as usize] > 104 { 255 } else { 0 }).collect(); Rc::new(Mask { x: m.x * d, y: m.y * d, w, h, cov: a })
    }).clone());
    let (x, y) = ((cx * c.scale).round() as i32 - 8 * d, (cy * c.scale).round() as i32 - 8 * d); c.mask(&m, x + m.x, y + m.y, color);
}

/// (top color, bottom color, symbol) for each built-in app.
/// How the apps that agents have made look: their two colors and their symbol. It is read again when an app changes.
static MADE: std::sync::Mutex<Option<std::collections::HashMap<String, (Color, Color, &'static str)>>> = std::sync::Mutex::new(None);
pub fn forget_made() { *MADE.lock().unwrap() = None; }
fn made(id: &str) -> (Color, Color, &'static str) {
    let mut g = MADE.lock().unwrap(); *g.get_or_insert_with(Default::default).entry(id.into()).or_insert_with(|| { let j = crate::apps::made::info(id); let c = u32::from_str_radix(j["color"].str().trim_start_matches('#'), 16).map_or(rgb(0x6f7cf5), rgb); (mix(c, rgb(0xffffff), 0.22), mix(c, rgb(0x000000), 0.18), symbol(j["icon"].str()).unwrap_or("window")) })
}
/// A symbol by its name, or one that somebody has drawn: a path on a field of 24 by 24. None if it is neither.
pub fn symbol(s: &str) -> Option<&'static str> {
    if s.len() > 600 { return None; } let path = s.starts_with('M') && s.contains(' '); if path { let p = Path::parse(s); if p.subs.is_empty() || p.subs.iter().flat_map(|q| &q.0).any(|(x, y)| !(-1.0..=25.0).contains(x) || !(-1.0..=25.0).contains(y)) { return None; } } else if s.is_empty() || data(s) == data("?") { return None; } Some(own_shape(s))
}
/// Keep a text for as long as the program runs, once.
fn own_shape(s: &str) -> &'static str { static ALL: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new()); let mut g = ALL.lock().unwrap(); if let Some(o) = g.iter().find(|o| **o == s) { return o; } let o: &'static str = Box::leak(s.to_string().into_boxed_str()); g.push(o); o }
pub fn app_style(id: &str) -> (Color, Color, &'static str) {
    if id.starts_with("my-") { return made(id); }
    match id {
        "agents" => (rgb(0xb9e35f), rgb(0x4f9a21), "agent"),
        "files" => (rgb(0x5ab4ff), rgb(0x1f6fe5), "folder"),
        "terminal" => (rgb(0x3f4654), rgb(0x171a21), "terminal"),
        "editor" => (rgb(0xffc95c), rgb(0xf08c1b), "edit"),
        "settings" => (rgb(0xa3adbd), rgb(0x5d6778), "settings"),
        "monitor" => (rgb(0x55dba0), rgb(0x10966a), "activity"),
        "calculator" => (rgb(0xff9b71), rgb(0xe2532f), "calculator"),
        "viewer" => (rgb(0xc792ff), rgb(0x7a42e0), "image"),
        "welcome" => (rgb(0x7f8cff), rgb(0x4038c9), "sparkle"),
        "installer" => (rgb(0x4fd6d6), rgb(0x0b7f94), "drive"),
        "timeline" => (rgb(0x6fd3ff), rgb(0x3a6ff0), "clock"),
        "store" => (rgb(0xff7fae), rgb(0xd72c74), "store"),
        "devshell" => (rgb(0x3fb5a3), rgb(0x0e5f5c), "terminal"),
        "claude-code" => (rgb(0xf2a988), rgb(0xc7623c), "sparkle"),
        "codex" => (rgb(0x8e9bb0), rgb(0x39445a), "cpu"),
        "launcher" => (rgb(0x7c8596), rgb(0x3d4553), "grid"),
        "trash" => (rgb(0xe9edf3), rgb(0xb7c0cd), "trash"),
        _ => (rgb(0x8d9bff), rgb(0x5a55d6), "window"),
    }
}
pub fn app_icon(c: &mut Canvas, id: &str, r: Rect) { app_icon_in(c, SET.load(Relaxed), id, r) }
/// The icon of an app from one particular set.
pub fn app_icon_in(c: &mut Canvas, set: usize, id: &str, r: Rect) {
    let (a, b, sym) = app_style(id); let (cx, cy, rad) = (r.cx(), r.cy(), r.w / 2.0 * 0.94); let white = rgb(0xffffff); let ink = if id == "trash" { rgb(0x4a5566) } else { white };
    match set {
        1 => {
            let bg = if id == "terminal" { rgb(0x3c4659) } else { mix(a, b, 0.55) }; c.circle(cx, cy, rad, bg); let s = r.w * 0.6; let k = s / 24.0;
            if id.starts_with("my-") { icon_w(c, sym, cx, cy, s, 2.5, ink); return; }
            for (how, d) in solid(sym) { let p = Path::parse(d).transform(k, cx - s / 2.0, cy - s / 2.0); match how { 'f' => c.fill_path(&p, ink), 'h' => c.fill_path(&p, bg), 's' => c.stroke(&p, 2.4 * k, ink), _ => c.stroke(&p, 1.7 * k, bg) } }
        }
        2 => { let col = match id { "terminal" | "codex" => rgb(0x8f9cb3), "launcher" | "settings" | "trash" => rgb(0xa3adbd), _ => mix(a, b, 0.4) }; let col = if LIGHT.load(Relaxed) { mix(col, rgb(0x10141c), 0.38) } else { col }; icon_w(c, sym, cx, cy, r.w * 0.86, 1.45, col); }
        3 => {
            let q = r.inset(r.w * 0.05); let z = r.w * 0.25; let (u, v) = if LIGHT.load(Relaxed) { (0.86, 0.9) } else { (0.62, 0.42) }; c.rrect_grad(q, z, alpha(a, u), alpha(b, v)); let old = c.push_clip(rect(q.x, q.y, q.w, q.h * 0.5)); c.rrect_grad(q, z, alpha(white, 0.34), alpha(white, 0.04)); c.clip = old;
            c.stroke_rrect(q, z, (r.w / 44.0).max(1.0), alpha(white, 0.42)); icon_w(c, sym, cx, cy + r.w * 0.025, r.w * 0.52, 2.1, 0x38000000); icon_w(c, sym, cx, cy, r.w * 0.52, 2.1, white);
        }
        4 if id.starts_with("my-") => { let d = (r.w * 0.96 * c.scale / 16.0).round().max(1.0) / c.scale; let (x0, y0) = (cx - 8.0 * d, cy - 8.0 * d); for (x, y, w, h) in [(2.0, 0.0, 12.0, 16.0), (1.0, 1.0, 14.0, 14.0), (0.0, 2.0, 16.0, 12.0)] { c.fill(rect(x0 + x * d, y0 + y * d, w * d, h * d), mix(a, b, 0.55)); } c.fill(rect(x0 + 2.0 * d, y0, 12.0 * d, d), a); c.fill(rect(x0 + 2.0 * d, y0 + 15.0 * d, 12.0 * d, d), b); pixels(c, sym, cx, cy, r.w * 0.66, white); }
        4 => {
            let d = (r.w * 0.96 * c.scale / 16.0).round().max(1.0); let (x0, y0, d) = ((cx * c.scale - 8.0 * d).round() / c.scale, (cy * c.scale - 8.0 * d).round() / c.scale, d / c.scale); let s = art(match id { "devshell" | "claude-code" | "codex" => "terminal", i => i }).as_bytes();
            // neighbours of one color are drawn as one bar
            let mut i = 0; while i < 256 { let mut n = 1; while (i + n) % 16 != 0 && s[i + n] == s[i] { n += 1; } if s[i] != b'.' { c.fill(rect(x0 + (i % 16) as f32 * d, y0 + (i / 16) as f32 * d, n as f32 * d, d), paint(s[i], id)); } i += n; }
        }
        _ => {
            c.fill_path_grad(&Path::squircle(cx, cy, rad), a, b);
            // a faint light edge along the top gives the tile its shape on dark wallpapers
            let m = stroke_mask(&Path::squircle(cx, cy, rad - 0.5), 0.9, c.scale); let old = c.push_clip(rect(r.x, r.y, r.w, r.h * 0.45)); c.mask(&m, m.x, m.y, alpha(white, 0.30)); c.clip = old;
            icon_w(c, sym, cx, cy, r.w * 0.54, 1.9, mix(ink, b, 0.04));
        }
    }
}
/// Solid versions of the apps' symbols. Each part is filled or drawn, in the color of the symbol (f, s) or of the tile (h, c).
fn solid(sym: &str) -> &'static [(char, &'static str)] {
    match sym {
        "agent" => &[('s', "M12 8V5M2.2 12.5V15M21.8 12.5V15"), ('f', "O12 4.2 1.6R4.5 8 15 11.5 4"), ('h', "O9.2 13.6 1.7O14.8 13.6 1.7")],
        "folder" => &[('f', "M3 7Q3 5 5 5H9L11.5 7.5H19Q21 7.5 21 9.5V17Q21 19 19 19H5Q3 19 3 17Z"), ('c', "M3 10.6H21")],
        "terminal" => &[('f', "R2.5 4.5 19 15 3.5"), ('c', "M6.8 9L10 12L6.8 15M12.5 15.2H17")],
        "edit" => &[('f', "M3.6 20.4L4.9 15.2L15.8 4.3Q16.6 3.5 17.4 4.3L19.7 6.6Q20.5 7.4 19.7 8.2L8.8 19.1Z"), ('c', "M13.2 6.9L17.1 10.8")],
        "settings" => &[('s', "M3.5 7H20.5M3.5 17H20.5"), ('f', "O15.5 7 3.6O8.5 17 3.6"), ('h', "O15.5 7 1.4O8.5 17 1.4")],
        "activity" => &[('f', "R2.5 4 19 16 4"), ('c', "M5.5 12H8.3L10.5 7.8L13.5 16.2L15.7 12H18.5")],
        "calculator" => &[('f', "R4.5 2.5 15 19 3.5"), ('h', "R7.5 5.5 9 4 1.2O8.7 13.2 1.3O12 13.2 1.3O15.3 13.2 1.3O8.7 17.4 1.3O12 17.4 1.3O15.3 17.4 1.3")],
        "image" => &[('f', "R2.5 4 19 16 3.5"), ('h', "O8 9.2 1.9M5 17.2L10.3 11.6L13.2 14.6L15.8 12L19.2 17.2Z")],
        "sparkle" => &[('f', "M12 2.5C12.9 8.6 15.4 11.1 21.5 12C15.4 12.9 12.9 15.4 12 21.5C11.1 15.4 8.6 12.9 2.5 12C8.6 11.1 11.1 8.6 12 2.5Z")],
        "drive" => &[('f', "R2.5 5 19 14 3.5"), ('c', "M2.5 13H21.5M6.5 16H6.6M11 16H17.5")],
        "store" => &[('s', "M8.5 9V7.2C8.5 5.2 10 3.8 12 3.8C14 3.8 15.5 5.2 15.5 7.2V9"), ('f', "M4.6 8H19.4L20.6 20.6H3.4Z"), ('c', "M8.8 11.6C8.8 13.9 10.2 15 12 15C13.8 15 15.2 13.9 15.2 11.6")],
        "clock" => &[('f', "O12 12 9.6"), ('c', "M12 6.8V12L15.6 14.2")],
        "grid" => &[('f', "R3.6 3.6 7.4 7.4 2R13 3.6 7.4 7.4 2R3.6 13 7.4 7.4 2R13 13 7.4 7.4 2")],
        "trash" => &[('s', "M4.5 6H19.5M9.5 5.4V3.8H14.5V5.4"), ('f', "M5.8 8.4H18.2L17.2 19.4Q17 21.3 15.2 21.3H8.8Q7 21.3 6.8 19.4Z"), ('c', "M10 12V17.4M14 12V17.4")],
        "cpu" => &[('s', "M9 3V6M15 3V6M9 18V21M15 18V21M3 9H6M3 15H6M18 9H21M18 15H21"), ('f', "R5.5 5.5 13 13 3"), ('h', "R9.4 9.4 5.2 5.2 1")],
        _ => &[('f', "R2.5 4 19 16 3.5"), ('c', "M2.5 9.4H21.5")],
    }
}
fn paint(k: u8, id: &str) -> Color {
    rgb(match (k, id) { (b'g', "claude-code") => 0xf59a6c, (b'g', "codex") => 0x9fd0ff, (b'g', "devshell") => 0xffd45e, (b'k', _) => 0x1b1f2a, (b'w', _) => 0xffffff, (b'b', _) => 0x3b8cf0, (b'B', _) => 0x2464c4, (b'c', _) => 0x8fcbff, (b'y', _) => 0xffd45e, (b'o', _) => 0xf28a3c, (b'r', _) => 0xe8503c, (b'p', _) => 0xf06aa0, (b'P', _) => 0xc23f78, (b'g', _) => 0x62d98a, (b'G', _) => 0x2f9a5f, (b'v', _) => 0x9a62ee, (b'l', _) => 0xd5dbe4, (b'm', _) => 0x98a2b3, (b'd', _) => 0x3d4557, _ => 0x3fc4c4 })
}
/// The pixel set, drawn dot by dot: one letter for each color.
fn art(id: &str) -> &'static str {
    match id {
        "files" => "................\
            ................\
            ..kkkkk.........\
            .kccccck........\
            .kcccccckkkkkkk.\
            .kcccccccccccck.\
            .kbbbbbbbbbbbbk.\
            .kbbbbbbbbbbbbk.\
            .kbbbbbbbbbbbbk.\
            .kbbbbbbbbbbbbk.\
            .kbbbbbbbbbbbbk.\
            .kbbbbbbbbbbbbk.\
            .kBBBBBBBBBBBBk.\
            .kkkkkkkkkkkkkk.\
            ................\
            ................",
        "agents" => ".......kk.......\
            ......kyyk......\
            .......kk.......\
            ..kkkkkkkkkkkk..\
            .kggggggggggggk.\
            .kgkkkkkkkkkkgk.\
            kkgkwwkkkkwwkgkk\
            kGgkwwkkkkwwkgGk\
            kGgkkkkkkkkkkgGk\
            kkgkkwwwwwwkkgkk\
            .kgkkkkkkkkkkgk.\
            .kggggggggggggk.\
            .kGGGGGGGGGGGGk.\
            ..kkkkkkkkkkkk..\
            ................\
            ................",
        "terminal" => "................\
            .kkkkkkkkkkkkkk.\
            kllllllllllllllk\
            kkkkkkkkkkkkkkkk\
            kddddddddddddddk\
            kdgddddddddddddk\
            kddgdddddddddddk\
            kdddgddddddddddk\
            kddgdddddddddddk\
            kdgddwwwwddddddk\
            kddddddddddddddk\
            kddddddddddddddk\
            kddddddddddddddk\
            .kkkkkkkkkkkkkk.\
            ................\
            ................",
        "editor" => "..kkkkkkkkkk....\
            ..kwwwwwwwwk....\
            ..kwmmmmmmwk.kk.\
            ..kwwwwwwwwkkrrk\
            ..kwmmmmmmkyykrk\
            ..kwwwwwwkyyykk.\
            ..kwmmmmkyyykk..\
            ..kwwwwkyyyk....\
            ..kwmmkyyykk....\
            ..kwwkoyykwk....\
            ..kwwkookwwk....\
            ..kwwkkkwwwk....\
            ..kwwwwwwwwk....\
            ..kwmmmmmmwk....\
            ..kwwwwwwwwk....\
            ..kkkkkkkkkk....",
        "settings" => ".......kk.......\
            ..kk..kmmk..kk..\
            .kmmkkkmmkkkmmk.\
            .kmmmmmmmmmmmmk.\
            ..kmmmmllmmmmk..\
            ..kkmmkkkkmmkk..\
            .kkmmkk..kkmmkk.\
            kmmmmk....kmmmmk\
            kmmmmk....kmmmmk\
            .kkmmkk..kkmmkk.\
            ..kkmmkkkkmmkk..\
            ..kmmmmmmmmmmk..\
            .kmmmmmmmmmmmmk.\
            .kmmkkkmmkkkmmk.\
            ..kk..kmmk..kk..\
            .......kk.......",
        "monitor" => "................\
            .kkkkkkkkkkkkkk.\
            kddddddddddddddk\
            kddddddgdddddddk\
            kddddddggddddddk\
            kdddddgdgddddddk\
            kdddddgdgdddgddk\
            kggggggddgdgdggk\
            kddddddddgdgdddk\
            kddddddddggddddk\
            kdddddddddgddddk\
            kddddddddddddddk\
            .kkkkkkkkkkkkkk.\
            ......kmmk......\
            ....kkkkkkkk....\
            ................",
        "timeline" => ".....kkkkkk.....\
            ...kkBBBBBBkk...\
            ..kBBwwwwwwBBk..\
            .kBwwwwkkwwwwBk.\
            .kBwwwwkkwwwwBk.\
            kBwwwwwkkwwwwwBk\
            kBwwwwwkkwwwwwBk\
            kBwwwwwkkwwwwwBk\
            kBwwwwwkkkkkwwBk\
            kBwwwwwwkkkkwwBk\
            kBwwwwwwwwwwwwBk\
            .kBwwwwwwwwwwBk.\
            .kBwwwwwwwwwwBk.\
            ..kBBwwwwwwBBk..\
            ...kkBBBBBBkk...\
            .....kkkkkk.....",
        "calculator" => "..kkkkkkkkkkkk..\
            ..kooooooooook..\
            ..kokkkkkkkkok..\
            ..kokggggggkok..\
            ..kokkkkkkkkok..\
            ..kooooooooook..\
            ..kowwowwowwok..\
            ..kowwowwowwok..\
            ..kooooooooook..\
            ..kowwowwoyyok..\
            ..kowwowwoyyok..\
            ..kooooooooook..\
            ..kowwowwoyyok..\
            ..kowwowwoyyok..\
            ..kooooooooook..\
            ..kkkkkkkkkkkk..",
        "viewer" => "................\
            kkkkkkkkkkkkkkkk\
            kwwwwwwwwwwwwwwk\
            kwccccccccccccwk\
            kwccyyccccccccwk\
            kwccyyccccccccwk\
            kwccccccccvcccwk\
            kwcccccccvvvccwk\
            kwccccvcvvvvvcwk\
            kwcccvvvvvvvvvwk\
            kwccvvvvvvvvvvwk\
            kwGGGGGGGGGGGGwk\
            kwwwwwwwwwwwwwwk\
            kkkkkkkkkkkkkkkk\
            ................\
            ................",
        "welcome" => "................\
            .......kk.......\
            ......kyyk......\
            ......kyyk......\
            .....kyyyyk.....\
            .kkkkkyyyykkkkk.\
            kyyyyyyyyyyyyyyk\
            .kyyyykyykyyyyk.\
            ..kyyykyykyyyk..\
            ...kyyyyyyyyk...\
            ...kyyyyyyyyk...\
            ..kyyyooooyyyk..\
            ..kyyookkooyyk..\
            ..kookk..kkook..\
            ...kk......kk...\
            ................",
        "installer" => "......kkkk......\
            ......kttk......\
            ......kttk......\
            ...kkkkttkkkk...\
            ....kttttttk....\
            .....kttttk.....\
            ......kttk......\
            .kkkkkkkkkkkkkk.\
            kllllllllllllllk\
            kllllllllllllllk\
            kmmmmmmmmmmmmmmk\
            kmmmmmmmmmmggmmk\
            kmmmmmmmmmmmmmmk\
            .kkkkkkkkkkkkkk.\
            ................\
            ................",
        "store" => "................\
            .....kkkkkk.....\
            ....kk....kk....\
            ....k......k....\
            .kkkkkkkkkkkkkk.\
            .kppppppppppppk.\
            .kppkppppppkppk.\
            .kppkppppppkppk.\
            .kpppkppppkpppk.\
            .kppppkkkkppppk.\
            .kppppppppppppk.\
            .kppppppppppppk.\
            .kPPPPPPPPPPPPk.\
            .kPPPPPPPPPPPPk.\
            .kkkkkkkkkkkkkk.\
            ................",
        "launcher" => "................\
            .kkkkkk..kkkkkk.\
            .kbbbbk..kooook.\
            .kbbbbk..kooook.\
            .kbbbbk..kooook.\
            .kbbbbk..kooook.\
            .kkkkkk..kkkkkk.\
            ................\
            ................\
            .kkkkkk..kkkkkk.\
            .kggggk..kvvvvk.\
            .kggggk..kvvvvk.\
            .kggggk..kvvvvk.\
            .kggggk..kvvvvk.\
            .kkkkkk..kkkkkk.\
            ................",
        "trash" => "................\
            ......kkkk......\
            ..kkkkkkkkkkkk..\
            .kllllllllllllk.\
            .kkkkkkkkkkkkkk.\
            ..kwwwwwwwwwwk..\
            ..kwwkwwwwkwwk..\
            ..kwwkwwwwkwwk..\
            ..kwwkwwwwkwwk..\
            ..kwwkwwwwkwwk..\
            ..kwwkwwwwkwwk..\
            ..kwwkwwwwkwwk..\
            ..kwwwwwwwwwwk..\
            ...kllllllllk...\
            ...kkkkkkkkkk...\
            ................",
        _ => "................\
            .kkkkkkkkkkkkkk.\
            kbbbbbbbbbbbbbbk\
            kbrbybgbbbbbbbbk\
            kkkkkkkkkkkkkkkk\
            kwwwwwwwwwwwwwwk\
            kwwwwwwwwwwwwwwk\
            kwwwwwwwwwwwwwwk\
            kwwwwwwwwwwwwwwk\
            kwwwwwwwwwwwwwwk\
            kwwwwwwwwwwwwwwk\
            kwwwwwwwwwwwwwwk\
            kwwwwwwwwwwwwwwk\
            .kkkkkkkkkkkkkk.\
            ................\
            ................",
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_set_draws_every_app() {
        let ids = ["agents", "files", "terminal", "editor", "settings", "monitor", "calculator", "viewer", "welcome", "installer", "store", "timeline", "launcher", "trash", "devshell", "claude-code", "codex", "other"];
        for i in ids { assert_eq!(art(i).len(), 256, "{i}"); }
        for set in 0..SETS.len() { let mut seen = std::collections::HashSet::new(); for i in ids { for s in [1.0, 2.0] { let mut c = Canvas::new(48 * s as i32, 48 * s as i32, s); app_icon_in(&mut c, set, i, rect(0.0, 0.0, 48.0, 48.0)); assert!(c.px.iter().filter(|p| **p != 0).count() > 100, "{set} {i}"); if s == 1.0 { seen.insert(c.px); } } } assert_eq!(seen.len(), ids.len(), "{set}: two apps look the same"); }
    }
}
