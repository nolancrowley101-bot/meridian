//! User preferences: a plain `key = value` file that Settings edits and that anyone can edit by hand.
use crate::gfx::{luma, mix, rgb, Color};
use std::collections::BTreeMap;

#[derive(Clone, Default, PartialEq)]
pub struct Config { pub map: BTreeMap<String, String> }

pub const DEFAULTS: &[(&str, &str)] = &[
    ("theme", "dark"), ("accent", "#4c8dff"), ("wallpaper", "meridian"), ("icons", "meridian"), ("web", "off"), ("web.port", "8765"), ("web.host", ""), ("phone.clip", "true"), ("phone.files", "false"), ("scale", "0"), ("animations", "true"), ("glass", "0.7"),
    ("menubar", "true"), ("menubar.autohide", "false"), ("clock.24h", "false"), ("clock.date", "false"), ("clock.center", "false"),
    ("dock.position", "bottom"), ("dock.style", "floating"), ("dock.align", "center"), ("dock.size", "50"), ("dock.zoom", "1"), ("dock.autohide", "false"), ("dock.titles", "false"), ("dock.launcher", "true"), ("dock.running", "true"), ("dock.trash", "true"),
    ("dock.pins", "files,agents,terminal,firefox-esr,editor,viewer,calculator,monitor,store,settings"),
    ("window.buttons", "left"), ("window.button-style", "dots"), ("window.radius", "12"), ("window.shadow", "true"), ("window.focus", "click"), ("window.open", "center"),
    ("workspaces", "4"), ("workspaces.show", "true"), ("keys.numbers", "workspaces"), ("keys.super", "true"), ("launcher.place", "center"),
    ("tiling", "false"), ("tiling.layout", "main"), ("tiling.main", "55"), ("tiling.gap", "10"), ("snap", "true"),
    ("corner.tl", "none"), ("corner.tr", "none"), ("corner.bl", "none"), ("corner.br", "none"),
    ("widget.clock", "none"), ("widget.system", "none"), ("widget.agents", "none"),
    ("voice.lang", "auto"), ("voice.send", "false"), ("sleep.lid", "true"), ("sleep.idle", "0"), ("updates", "on"), ("timeline", "false"), ("timeline.skip", ""), ("timeline.days", "30"), ("mouse.speed", "1.0"), ("mouse.natural-scroll", "false"),
    ("agent.provider", "claude"), ("agent.claude.model", "claude-opus-5-6"), ("agent.effort", "medium"), ("agent.claude-code.model", "claude-opus-5-6"), ("agent.codex.model", "gpt-6-astra"),
    ("agent.openai.url", ""), ("agent.openai.model", ""), ("agent.openai.vision", "false"), ("agent.openai.context", "0"),
    ("agent.local.url", "http://localhost:11434/v1"), ("agent.local.model", ""), ("agent.local.vision", "false"), ("agent.local.context", "32000"),
    ("agent.mode", "smart"), ("agent.team", "3"), ("agent.files", "home"), ("agent.net", "false"), ("agent.review", "true"), ("agent.steps", "60"), ("agent.budget", "5"), ("agent.tokens", "3000000"),
    ("welcomed", "false"),
];
/// Something a shortcut can do. `cmd` is a command of the desktop's; `#` in it stands for the active window.
pub struct Action { pub id: &'static str, pub group: &'static str, pub name: &'static str, pub keys: &'static str, pub cmd: &'static str }
const fn act(id: &'static str, group: &'static str, name: &'static str, keys: &'static str, cmd: &'static str) -> Action { Action { id, group, name, keys, cmd } }
/// Everything with a shortcut, and the shortcut it has until the user chooses another. `bind.<id>` in the preferences holds
/// theirs: one or more, separated by spaces, or `none`.
pub const ACTIONS: [Action; 67] = [
    act("agents-stop", "Agents", "Stop all agents", "super+esc", "agents-stop"), act("agents", "Agents", "Open Agents", "super+a", "launch agents"), act("ask-agent", "Agents", "Ask your agent about the screen", "super+space", "ask-agent now"), act("teach", "Agents", "Teach by showing (start and finish)", "none", "teach"), act("apps", "Agents", "Have an app made", "none", "launch agents apps"), act("talk", "Agents", "Talk to your agent (hold and speak)", "super+v", "talk hold"), act("ask", "Agents", "New task for an agent", "shift+super+a", "launch agents new"),
    act("launcher", "Desktop", "Open launcher", "ctrl+space", "launcher"), act("overview", "Desktop", "Show all windows", "super+w", "overview"), act("desktop", "Desktop", "Show the desktop", "super+d", "desktop"), act("keys", "Desktop", "Show all shortcuts", "super+/", "keys"),
    act("control", "Desktop", "Open quick settings", "super+s", "control"), act("calendar", "Desktop", "Open calendar", "super+n", "calendar"), act("lock", "Desktop", "Lock screen", "super+l", "lock"), act("screenshot", "Desktop", "Take a picture of the screen", "print", "screenshot"), act("screenshot-window", "Desktop", "Take a picture of the window", "alt+print", "screenshot #"),
    act("theme", "Desktop", "Switch light or dark", "none", "toggle theme"), act("dnd", "Desktop", "Do not disturb", "none", "toggle dnd"), act("dock-hide", "Desktop", "Hide or show the dock", "none", "toggle dock.autohide"), act("layout-next", "Desktop", "Next desktop layout", "none", "layout next"),
    act("terminal", "Apps", "Terminal", "super+t", "launch terminal"), act("devshell", "Apps", "Developer shell", "shift+super+t", "launch devshell"), act("files", "Apps", "Files", "super+e", "launch files"), act("browser", "Apps", "Web browser", "super+b", "start browser"), act("settings", "Apps", "Settings", "super+i", "launch settings"),
    act("monitor", "Apps", "Activity", "ctrl+shift+esc", "launch monitor"), act("editor", "Apps", "Editor", "none", "launch editor"), act("timeline", "Apps", "Timeline", "super+h", "launch timeline"), act("calculator", "Apps", "Calculator", "none", "launch calculator"), act("store", "Apps", "Software", "none", "launch store"), act("claude-code", "Apps", "Claude Code", "none", "launch claude-code"), act("codex", "Apps", "Codex", "none", "launch codex"),
    act("close", "Windows", "Close", "super+q alt+f4", "close #"), act("minimize", "Windows", "Minimize", "super+down", "min #"), act("maximize", "Windows", "Maximize", "super+up", "max #"), act("fullscreen", "Windows", "Full screen", "super+f", "full #"), act("center", "Windows", "Move to the middle", "ctrl+alt+c", "center #"),
    act("bigger", "Windows", "Make larger", "ctrl+alt+=", "grow # 60"), act("smaller", "Windows", "Make smaller", "ctrl+alt+-", "grow # -60"), act("same-app", "Windows", "Next window of the same app", "alt+`", "same-app"),
    act("focus-left", "Windows", "Go to the window on the left", "alt+super+left", "go left"), act("focus-right", "Windows", "Go to the window on the right", "alt+super+right", "go right"), act("focus-up", "Windows", "Go to the window above", "alt+super+up", "go up"), act("focus-down", "Windows", "Go to the window below", "alt+super+down", "go down"),
    act("left", "Snapping", "Left half", "super+left", "snap # left"), act("right", "Snapping", "Right half", "super+right", "snap # right"), act("top", "Snapping", "Top half", "none", "snap # top"), act("bottom", "Snapping", "Bottom half", "none", "snap # bottom"),
    act("top-left", "Snapping", "Top left quarter", "ctrl+alt+u", "snap # top-left"), act("top-right", "Snapping", "Top right quarter", "ctrl+alt+i", "snap # top-right"), act("bottom-left", "Snapping", "Bottom left quarter", "ctrl+alt+j", "snap # bottom-left"), act("bottom-right", "Snapping", "Bottom right quarter", "ctrl+alt+k", "snap # bottom-right"),
    act("first-third", "Snapping", "First third", "ctrl+alt+d", "snap # first-third"), act("middle-third", "Snapping", "Middle third", "ctrl+alt+f", "snap # middle-third"), act("last-third", "Snapping", "Last third", "ctrl+alt+g", "snap # last-third"), act("first-two-thirds", "Snapping", "First two thirds", "ctrl+alt+e", "snap # first-two-thirds"), act("last-two-thirds", "Snapping", "Last two thirds", "ctrl+alt+t", "snap # last-two-thirds"),
    act("tiling", "Tiling", "Turn tiling on or off", "super+y", "toggle tiling"), act("tiling-next", "Tiling", "Next arrangement", "shift+super+y", "tiling-next"), act("tiling-main", "Tiling", "Make this the main window", "super+enter", "main #"), act("tiling-grow", "Tiling", "Larger main window", "super+=", "main-size 5"), act("tiling-shrink", "Tiling", "Smaller main window", "super+-", "main-size -5"),
    act("ws-next", "Workspaces", "Next workspace", "ctrl+super+right", "ws-go 1"), act("ws-prev", "Workspaces", "Previous workspace", "ctrl+super+left", "ws-go -1"), act("ws-send-next", "Workspaces", "Take the window to the next one", "shift+super+right", "ws-take # 1"), act("ws-send-prev", "Workspaces", "Take the window to the previous one", "shift+super+left", "ws-take # -1"), act("ws-last", "Workspaces", "Back to the last one", "super+tab", "ws-last"),
];
pub fn action(id: &str) -> Option<&'static Action> { ACTIONS.iter().find(|a| a.id == id) }
/// Where a window can be sent to: a name, and the part of the screen as left, top, width and height.
pub const ZONES: [(&str, [f32; 4]); 13] = [("left", [0.0, 0.0, 0.5, 1.0]), ("right", [0.5, 0.0, 0.5, 1.0]), ("top", [0.0, 0.0, 1.0, 0.5]), ("bottom", [0.0, 0.5, 1.0, 0.5]), ("top-left", [0.0, 0.0, 0.5, 0.5]), ("top-right", [0.5, 0.0, 0.5, 0.5]), ("bottom-left", [0.0, 0.5, 0.5, 0.5]), ("bottom-right", [0.5, 0.5, 0.5, 0.5]),
    ("first-third", [0.0, 0.0, 1.0 / 3.0, 1.0]), ("middle-third", [1.0 / 3.0, 0.0, 1.0 / 3.0, 1.0]), ("last-third", [2.0 / 3.0, 0.0, 1.0 / 3.0, 1.0]), ("first-two-thirds", [0.0, 0.0, 2.0 / 3.0, 1.0]), ("last-two-thirds", [1.0 / 3.0, 0.0, 2.0 / 3.0, 1.0])];
/// What a corner of the screen can do when the pointer is pushed into it.
pub const CORNERS: [(&str, &str); 8] = [("none", "Nothing"), ("overview", "Show all windows"), ("desktop", "Show the desktop"), ("launcher", "Open launcher"), ("control", "Quick settings"), ("agents", "Open Agents"), ("lock", "Lock screen"), ("ws-next", "Next workspace")];
pub const ACCENTS: [(&str, &str); 8] = [("#4c8dff", "Blue"), ("#8b6cff", "Violet"), ("#e85aad", "Pink"), ("#f0564a", "Red"), ("#f28a2e", "Orange"), ("#e0b020", "Yellow"), ("#35b26f", "Green"), ("#8a93a3", "Graphite")];
/// The settings that make up a layout. A saved layout is a line `layout.<name>` holding these, and nothing else changes with it.
pub const LAYOUT_KEYS: [&str; 29] = ["launcher.place", "menubar", "menubar.autohide", "clock.center", "clock.date", "dock.position", "dock.style", "dock.align", "dock.size", "dock.zoom", "dock.autohide", "dock.titles", "dock.launcher", "dock.running", "dock.trash", "window.buttons", "window.button-style", "window.radius", "window.shadow", "window.open", "workspaces.show", "tiling", "tiling.layout", "tiling.main", "tiling.gap", "widget.clock", "widget.system", "widget.agents", "glass"];
/// Whole-desktop layouts. What one does not name goes back to its default; each setting stays adjustable by itself.
pub const LAYOUTS: [(&str, &str, &[(&str, &str)]); 6] = [
    ("Meridian", "Menu bar on top, floating dock", &[]),
    ("Taskbar", "Full-width bar, buttons on the right", &[("menubar", "false"), ("dock.style", "bar"), ("dock.size", "36"), ("launcher.place", "dock"), ("window.buttons", "right"), ("window.button-style", "glyphs")]),
    ("Classic", "Taskbar with window titles", &[("menubar", "false"), ("dock.style", "bar"), ("dock.align", "start"), ("dock.size", "28"), ("dock.titles", "true"), ("dock.trash", "false"), ("launcher.place", "dock"), ("window.buttons", "right"), ("window.button-style", "glyphs"), ("window.radius", "4")]),
    ("Side panel", "Everything on the left, clock in the middle", &[("clock.center", "true"), ("clock.date", "true"), ("dock.position", "left"), ("dock.style", "bar"), ("dock.align", "start"), ("dock.size", "42"), ("launcher.place", "dock"), ("window.buttons", "right"), ("window.button-style", "glyphs")]),
    ("Tiling", "Windows arrange themselves", &[("dock.position", "left"), ("dock.size", "38"), ("window.buttons", "right"), ("window.button-style", "glyphs"), ("window.radius", "8"), ("tiling", "true")]),
    ("Focus", "Bar and dock hide until you need them", &[("menubar.autohide", "true"), ("dock.autohide", "true"), ("dock.zoom", "1.5"), ("widget.clock", "bl")]),
];

pub fn home() -> String { std::env::var("HOME").unwrap_or_else(|_| "/home/user".into()) }
pub fn path() -> String { std::env::var("MERIDIAN_CONFIG").unwrap_or_else(|_| format!("{}/.config/meridian.conf", home())) }

pub fn default(k: &str) -> Option<&'static str> { k.strip_prefix("bind.").and_then(action).map(|a| a.keys).or_else(|| DEFAULTS.iter().find(|d| d.0 == k).map(|d| d.1)) }

impl Config {
    pub fn parse(s: &str) -> Config {
        Config { map: s.lines().filter_map(|l| { let l = l.trim(); if l.starts_with('#') { return None; } let (k, v) = l.split_once('=')?; Some((k.trim().into(), v.trim().into())) }).collect() }
    }
    pub fn load() -> Config { Config::parse(&std::fs::read_to_string(path()).unwrap_or_default()) }
    pub fn save(&self) -> std::io::Result<()> {
        let p = path();
        if let Some(d) = std::path::Path::new(&p).parent() { std::fs::create_dir_all(d)?; }
        // write then rename, so a crash or power cut never leaves a half-written file
        std::fs::write(format!("{p}.new"), format!("# Meridian preferences. Edit freely; changes apply when the file is saved.\n{}", self.text()))?;
        std::fs::rename(format!("{p}.new"), p)
    }
    pub fn text(&self) -> String { self.map.iter().map(|(k, v)| format!("{k} = {v}\n")).collect() }
    pub fn get(&self, k: &str) -> &str { self.map.get(k).map(|s| s.as_str()).or_else(|| default(k)).unwrap_or("") }
    pub fn on(&self, k: &str) -> bool { self.get(k) == "true" }
    pub fn num(&self, k: &str) -> f32 {
        let d = || default(k).and_then(|d| d.parse().ok()).unwrap_or(0.0);
        self.get(k).parse().ok().filter(|v: &f32| v.is_finite()).unwrap_or_else(d)
    }
    pub fn set(&mut self, k: &str, v: impl ToString) { self.map.insert(k.into(), v.to_string()); }
    /// The shortcuts of an action, always written the same way.
    pub fn binds(&self, id: &str) -> Vec<String> {
        let v: Vec<String> = self.get(&format!("bind.{id}")).split_whitespace().filter(|c| *c != "none").map(crate::keys::tidy).collect();
        // the emergency stop cannot be left without a key
        if v.is_empty() && id == "agents-stop" { vec!["super+esc".into()] } else { v }
    }
    /// The first shortcut of an action, for menus.
    pub fn bind(&self, id: &str) -> String { self.binds(id).into_iter().next().unwrap_or_default() }
    /// Shortcuts the user made: the name of the setting, the keys, and the command they run.
    pub fn own_keys(&self) -> Vec<(String, String, String)> {
        self.map.iter().filter_map(|(k, v)| if k.starts_with("hotkey.") { let (c, d) = v.split_once(' ')?; Some((k.clone(), crate::keys::tidy(c), d.trim().to_string())) } else { let r = k.strip_prefix("bind.run.")?; Some((k.clone(), crate::keys::tidy(v), format!("exec {}", r.replace('_', " ")))) }).collect()
    }
    /// Every shortcut with the command it runs. The user's own come first, then what they chose for an action, then the defaults.
    pub fn hotkeys(&self) -> std::collections::HashMap<String, String> {
        let mut m = std::collections::HashMap::new(); for (_, c, d) in self.own_keys() { m.entry(c).or_insert(d); }
        for mine in [true, false] { for a in &ACTIONS { if self.map.contains_key(&format!("bind.{}", a.id)) == mine { for c in self.binds(a.id) { m.entry(c).or_insert(a.cmd.into()); } } } }
        for c in self.binds("agents-stop") { m.insert(c, "agents-stop".into()); } m
    }
    pub fn workspaces(&self) -> usize { self.num("workspaces").clamp(1.0, 9.0) as usize }
    /// Layouts the user saved, by name.
    pub fn layouts(&self) -> Vec<(String, String)> { self.map.iter().filter_map(|(k, v)| Some((k.strip_prefix("layout.")?.to_string(), v.clone()))).collect() }
    /// The current layout as the text a saved one is stored as.
    pub fn layout(&self) -> String { LAYOUT_KEYS.iter().filter(|k| Some(self.get(k)) != default(k)).map(|k| format!("{k}={}", self.get(k))).collect::<Vec<_>>().join(" ") }
    /// Take over a layout: one of the ready-made ones, or a saved one.
    pub fn use_layout(&mut self, name: &str) -> bool {
        let t = if let Some(l) = LAYOUTS.iter().find(|l| l.0 == name) { l.2.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(" ") } else if let Some(v) = self.map.get(&format!("layout.{name}")) { v.clone() } else { return false };
        for k in LAYOUT_KEYS { self.map.remove(k); } for (k, v) in t.split_whitespace().filter_map(|p| p.split_once('=')) { if LAYOUT_KEYS.contains(&k) { self.set(k, v); } } true
    }
    /// The name of the layout in use, if nothing in it was changed.
    pub fn layout_name(&self) -> Option<String> { let now = self.layout(); LAYOUTS.iter().map(|l| l.0.to_string()).chain(self.layouts().into_iter().map(|l| l.0)).find(|n| { let mut c = self.clone(); c.use_layout(n) && c.layout() == now }) }
}

#[derive(Clone)]
pub struct Theme {
    pub dark: bool, pub accent: Color, pub on_accent: Color,
    pub bg: Color, pub side: Color, pub card: Color, pub field: Color, pub line: Color,
    pub text: Color, pub dim: Color, pub faint: Color, pub hover: Color, pub press: Color,
    pub danger: Color, pub good: Color,
    /// Tint laid over the blurred wallpaper for menus, dock and bars.
    pub glass: Color, pub glass_line: Color,
}
impl Theme {
    pub fn new(c: &Config) -> Theme {
        let accent = u32::from_str_radix(c.get("accent").trim_start_matches('#'), 16).map(|v| rgb(v & 0xffffff)).unwrap_or(rgb(0x4c8dff));
        let on_accent = if luma(accent) > 0.68 { rgb(0x16181d) } else { rgb(0xffffff) };
        // how much of the wallpaper shines through bars and menus: 0 all of it, 1 nothing
        let glass = |c0: u32| (((c.num("glass").clamp(0.0, 1.0) * 255.0) as u32) << 24) | c0;
        if c.get("theme") != "light" {
            Theme { dark: true, accent, on_accent, bg: rgb(0x1c1e23), side: rgb(0x24272d), card: rgb(0x282b32), field: rgb(0x14161a), line: 0x16ffffff,
                text: rgb(0xeceef2), dim: rgb(0xa4abb8), faint: rgb(0x6d7584), hover: 0x12ffffff, press: 0x22ffffff, danger: rgb(0xf0564a), good: rgb(0x3fc380), glass: glass(0x181a20), glass_line: 0x24ffffff }
        } else {
            Theme { dark: false, accent: mix(accent, rgb(0), 0.06), on_accent, bg: rgb(0xffffff), side: rgb(0xf1f3f6), card: rgb(0xf6f7f9), field: rgb(0xffffff), line: 0x1a10182a,
                text: rgb(0x1b1e24), dim: rgb(0x5a6372), faint: rgb(0x8d95a3), hover: 0x0e10182a, press: 0x1c10182a, danger: rgb(0xd83a2e), good: rgb(0x1f9d5b), glass: glass(0xf7f8fb), glass_line: 0x2010182a }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parse_defaults_and_bad_values() {
        let c = Config::parse("# note\ntheme = light\n dock.size= huge \nbroken\naccent = #12g");
        assert_eq!(c.get("theme"), "light"); assert_eq!(c.num("dock.size"), 50.0); assert_eq!(c.get("dock.position"), "bottom");
        assert_eq!(Theme::new(&c).dark, false);
        assert_eq!(Config::parse(&c.text()).map, c.map);
    }
    #[test]
    fn every_shortcut_has_one_meaning() {
        let mut seen = std::collections::HashMap::new(); for a in &ACTIONS { for k in a.keys.split(' ').filter(|k| *k != "none") { assert_eq!(crate::keys::tidy(k), k, "{}", a.id); if let Some(o) = seen.insert(k, a.id) { panic!("{k} is both {o} and {}", a.id); } } }
        assert!(ACTIONS.iter().enumerate().all(|(i, a)| ACTIONS.iter().skip(i + 1).all(|b| a.id != b.id)));
        let c = Config::parse("bind.lock = super+z\nbind.launcher = none\nbind.agents-stop = none\nhotkey.1 = super+f exec foot\nbind.run.a_b = super+shift+x\nhotkey.2 = super+esc exec evil"); let h = c.hotkeys();
        assert_eq!(h["super+z"], "lock"); assert!(!h.contains_key("super+l") && !h.contains_key("ctrl+space")); assert_eq!(h["super+f"], "exec foot"); assert_eq!(h["shift+super+x"], "exec a b"); assert_eq!(h["super+esc"], "agents-stop"); assert_eq!(h["super+q"], h["alt+f4"]);
    }
    #[test]
    fn layouts_come_and_go() {
        let mut c = Config::parse("theme = light\nwindow.buttons = right"); assert_eq!(c.layout_name(), None); for l in &LAYOUTS { assert!(l.2.iter().all(|(k, _)| LAYOUT_KEYS.contains(k)), "{}", l.0); assert!(c.use_layout(l.0)); assert_eq!(c.layout_name().as_deref(), Some(l.0)); assert_eq!(c.get("theme"), "light"); }
        c.set("dock.size", 60); let t = c.layout(); c.set("layout.Mine", t); assert_eq!(c.layout_name().as_deref(), Some("Mine")); assert!(c.use_layout("Taskbar")); assert!(c.use_layout("Mine")); assert_eq!(c.num("dock.size"), 60.0); assert!(!c.use_layout("nothing"));
    }
}
