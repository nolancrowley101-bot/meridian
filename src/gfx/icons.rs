//! Meridian's icon set: line icons on a 24-unit grid, and squircle app icons.
use super::path::{stroke_mask, Mask};
use super::{mix, rgb, Canvas, Color, Path, Rect};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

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
        "lock" => "R5 11 14 10 2.5M8 11V8C8 5.8 9.8 4 12 4C14.2 4 16 5.8 16 8V11M12 15V17",
        "network" => "O12 12 9M3 12H21M12 3C9 6 8 9 8 12C8 15 9 18 12 21C15 18 16 15 16 12C16 9 15 6 12 3",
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
        "agent" => "R4.5 8 15 11.5 4M12 8V4.5M12 4.5V4.4M9.3 12.6V14.4M14.7 12.6V14.4M2.2 12.5V15M21.8 12.5V15",
        "meridian" => "O12 12 9M12 3C7.5 7 7.5 17 12 21M12 3C16.5 7 16.5 17 12 21",
        _ => "R4 4 16 16 3",
    }
}

thread_local!(static CACHE: RefCell<HashMap<(String, u32, u32), Rc<Mask>>> = RefCell::new(HashMap::new()));

/// Line icon centered at (cx, cy) in a `size` box.
pub fn icon(c: &mut Canvas, name: &str, cx: f32, cy: f32, size: f32, color: Color) { icon_w(c, name, cx, cy, size, 1.8, color) }
pub fn icon_w(c: &mut Canvas, name: &str, cx: f32, cy: f32, size: f32, weight: f32, color: Color) {
    let k = size * c.scale / 24.0;
    let m = CACHE.with(|h| h.borrow_mut().entry((name.into(), (k * 1000.0) as u32, (weight * 100.0) as u32)).or_insert_with(|| Rc::new(stroke_mask(&Path::parse(data(name)), weight, k))).clone());
    let (x, y) = (((cx - size / 2.0) * c.scale).round() as i32, ((cy - size / 2.0) * c.scale).round() as i32);
    c.mask(&m, x + m.x, y + m.y, color);
}

/// (top color, bottom color, symbol) for each built-in app.
pub fn app_style(id: &str) -> (Color, Color, &'static str) {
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
        "store" => (rgb(0xff7fae), rgb(0xd72c74), "store"),
        "launcher" => (rgb(0x7c8596), rgb(0x3d4553), "grid"),
        "trash" => (rgb(0xe9edf3), rgb(0xb7c0cd), "trash"),
        _ => (rgb(0x8d9bff), rgb(0x5a55d6), "window"),
    }
}
pub fn app_icon(c: &mut Canvas, id: &str, r: Rect) {
    let (a, b, sym) = app_style(id);
    let (cx, cy, rad) = (r.cx(), r.cy(), r.w / 2.0 * 0.94);
    c.fill_path_grad(&Path::squircle(cx, cy, rad), a, b);
    // a faint light edge along the top gives the tile its shape on dark wallpapers
    let p = Path::squircle(cx, cy, rad - 0.5);
    let m = stroke_mask(&p, 0.9, c.scale);
    let old = c.push_clip(super::rect(r.x, r.y, r.w, r.h * 0.45));
    c.mask(&m, m.x, m.y, super::alpha(rgb(0xffffff), 0.30));
    c.clip = old;
    let fg = if id == "trash" { rgb(0x4a5566) } else { rgb(0xffffff) };
    icon_w(c, sym, cx, cy, r.w * 0.54, 1.9, mix(fg, b, 0.04));
}
