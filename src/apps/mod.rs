pub mod agents;
pub mod editor;
pub mod files;
pub mod hardware;
pub mod made;
pub mod small;
pub mod settings;
pub mod phone;
pub mod settings_agents;
pub mod system;
pub mod terminal;
pub mod timeline;
use crate::client::run;

pub fn start(name: &str, arg: Option<&str>) {
    let a = arg.unwrap_or("");
    match name {
        "agents" => run(&mut agents::Agents::new(a), name, 1000, 680),
        "terminal" => run(&mut terminal::Terminal::new(a), name, 780, 480),
        "files" => run(&mut files::Files::new(a), name, 900, 560),
        "editor" => run(&mut editor::Editor::new(a), name, 820, 580),
        "settings" => run(&mut settings::Settings::new(a), name, 860, 600),
        "monitor" => run(&mut system::Monitor::new(), name, 820, 560),
        "installer" => run(&mut system::Installer::new(), name, 640, 470),
        "store" => run(&mut system::Store::new(), name, 860, 580),
        "timeline" => run(&mut timeline::Timeline::new(a), name, 820, 620),
        "calculator" => run(&mut small::Calculator::default(), name, 320, 470),
        "viewer" => run(&mut small::Viewer::new(a), name, 860, 600),
        "welcome" => run(&mut small::Welcome::default(), name, 720, 600),
        "made" => run(&mut made::Made::new(a), name, 560, 620),
        n if n.starts_with("my-") => { let i = made::info(n); let z = |k: &str, d: i64| match i[k].int() { 0 => d, v => v.clamp(300, 1600) } as i32; let mut m = made::Made::new(n); if a == "change" { m.change(); } run(&mut m, name, z("width", 560), z("height", 620)) }
        _ => { eprintln!("no such app: {name}"); std::process::exit(2) }
    }
}
/// "1.4 MB" style sizes.
pub fn size(n: u64) -> String { let u = ["bytes", "KB", "MB", "GB", "TB"]; let mut v = n as f64; let mut i = 0; while v >= 1000.0 && i < 4 { v /= 1000.0; i += 1; } if i == 0 { format!("{n} bytes") } else if v < 10.0 { format!("{v:.1} {}", u[i]) } else { format!("{v:.0} {}", u[i]) } }
