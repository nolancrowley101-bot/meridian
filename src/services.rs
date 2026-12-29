//! Wi-Fi, Bluetooth, sound and sleep. The hard protocols are done by wpa_supplicant, BlueZ and PipeWire, which run inside
//! hardware.img; this starts them, tells them what the user wants, and writes what they report to /run/status for the
//! desktop to show. Runs in the service manager, as root.
use crate::dbus::{self, Bus, V};
use crate::drivers::HW;
use crate::init::{c, log, mnt, state, UID};
use crate::json::J;
use crate::jo;
use std::collections::HashMap;
use std::fs;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{mpsc, Mutex};
use std::time::{Duration, Instant};

const STATUS: &str = "/run/status";
pub fn report(name: &str, j: &J) { let _ = fs::create_dir_all(STATUS); static LAST: Mutex<Option<HashMap<String, String>>> = Mutex::new(None); let s = j.to_string(); let mut g = LAST.lock().unwrap(); let m = g.get_or_insert_with(HashMap::new); if m.get(name) == Some(&s) { return; } let p = format!("{STATUS}/{name}"); if fs::write(format!("{p}.new"), &s).is_ok() && fs::rename(format!("{p}.new"), &p).is_ok() { m.insert(name.into(), s); } }
fn nap(ms: u64) { std::thread::sleep(Duration::from_millis(ms)); }
/// A program from the hardware image, with that image as its root. `user`: as the desktop user, able to run on time for sound.
fn service(prog: &str, args: &[&str], user: bool) -> Command {
    let mut k = Command::new(prog); k.args(args).env_clear().env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin").env("LANG", "C.UTF-8").stdin(Stdio::null()).stdout(Stdio::null());
    if user { k.envs([("HOME", "/home/user"), ("USER", "user"), ("XDG_RUNTIME_DIR", "/run/user"), ("XDG_STATE_HOME", "/run/user/state"), ("DBUS_SYSTEM_BUS_ADDRESS", "unix:path=/run/dbus/system_bus_socket")]); }
    k.stderr(fs::OpenOptions::new().create(true).append(true).open(format!("/run/log/{}.log", prog.rsplit('/').next().unwrap())).map(Stdio::from).unwrap_or(Stdio::null())); let root = c(HW);
    unsafe { k.pre_exec(move || {
        if libc::chroot(root.as_ptr()) != 0 || libc::chdir(c"/".as_ptr()) != 0 { return Err(std::io::Error::last_os_error()); }
        if user { for (r, n) in [(libc::RLIMIT_RTPRIO, 90), (libc::RLIMIT_NICE, 31), (libc::RLIMIT_MEMLOCK, 64 << 20)] { let l = libc::rlimit { rlim_cur: n, rlim_max: n }; libc::setrlimit(r, &l); } libc::setgroups(0, std::ptr::null()); if libc::setgid(UID) != 0 || libc::setuid(UID) != 0 { return Err(std::io::Error::last_os_error()); } } Ok(())
    }); } k
}
fn there(p: &str) -> bool { Path::new(&format!("{HW}{p}")).exists() }
fn some(dir: &str, start: &str) -> bool { fs::read_dir(dir).into_iter().flatten().flatten().any(|e| e.file_name().to_string_lossy().starts_with(start)) }
fn bus() { static B: std::sync::Once = std::sync::Once::new(); B.call_once(|| { let _ = fs::create_dir_all("/run/dbus"); std::thread::spawn(|| loop { let _ = fs::remove_file("/run/dbus/dbus.pid"); let _ = service("/usr/bin/dbus-daemon", &["--system", "--nofork", "--nopidfile"], false).status(); nap(1000); }); }); for _ in 0..100 { if Path::new("/run/dbus/system_bus_socket").exists() { break; } nap(50); } }

pub fn start() {
    let _ = fs::create_dir_all(STATUS); report("power", &jo! {"sleep": can_sleep()}); if !there("/usr/bin") { return; }
    for f in [wifi as fn(), bluetooth, sound] { std::thread::spawn(f); }
}

// ---- Wi-Fi ----

const CTRL: &str = "/run/wifi/ctrl";
static WIFI: Mutex<Option<mpsc::Sender<(String, mpsc::Sender<Result<String, String>>)>>> = Mutex::new(None);
pub fn card() -> Option<String> { fs::read_dir("/sys/class/net").into_iter().flatten().flatten().find(|e| e.path().join("phy80211").exists()).map(|e| e.file_name().to_string_lossy().into_owned()) }
struct Wpa { s: std::os::unix::net::UnixDatagram, me: String }
impl Wpa {
    fn open(card: &str) -> Option<Wpa> { let me = format!("/run/wifi/me-{card}"); let _ = fs::remove_file(&me); let s = std::os::unix::net::UnixDatagram::bind(&me).ok()?; s.connect(format!("{CTRL}/{card}")).ok()?; let _ = s.set_read_timeout(Some(Duration::from_secs(4))); Some(Wpa { s, me }) }
    fn ask(&self, q: &str) -> Result<String, String> { let mut b = vec![0u8; 65536]; self.s.send(q.as_bytes()).map_err(|_| "The Wi-Fi service stopped.".to_string())?; loop { let n = self.s.recv(&mut b).map_err(|_| "The Wi-Fi service did not answer.".to_string())?; if b[0] != b'<' { return Ok(String::from_utf8_lossy(&b[..n]).into_owned()); } } }
    fn ok(&self, q: &str) -> Result<(), String> { if self.ask(q)?.starts_with("OK") { Ok(()) } else { Err("The Wi-Fi service did not accept that.".into()) } }
}
impl Drop for Wpa { fn drop(&mut self) { let _ = fs::remove_file(&self.me); } }
/// Network names are bytes; the service writes the unusual ones as \xNN.
pub fn unescape(s: &str) -> Vec<u8> {
    let b = s.as_bytes(); let mut o = vec![]; let mut i = 0;
    while i < b.len() { if b[i] == b'\\' && i + 1 < b.len() { match b[i + 1] { b'x' if i + 3 < b.len() => { if let Ok(v) = u8::from_str_radix(&s[i + 2..i + 4], 16) { o.push(v); } i += 4; continue; } b'n' => o.push(b'\n'), b't' => o.push(b'\t'), b'r' => o.push(b'\r'), b'e' => o.push(27), x => o.push(x) } i += 2; } else { o.push(b[i]); i += 1; } } o
}
fn hex(b: &[u8]) -> String { b.iter().map(|b| format!("{b:02x}")).collect() }
/// What a network needs: "open", "password", "company" (a user name, which is not supported), or "old" (WEP).
pub fn lock(flags: &str) -> &'static str { if flags.contains("PSK") || flags.contains("SAE") { "password" } else if flags.contains("EAP") { "company" } else if flags.contains("WEP") { "old" } else { "open" } }
/// The networks in reach, the strongest access point for each name, strongest first.
pub fn networks(scan: &str) -> Vec<(Vec<u8>, i32, String)> {
    let mut v: Vec<(Vec<u8>, i32, String)> = vec![]; for l in scan.lines().skip(1) { let f: Vec<&str> = l.split('\t').collect(); if f.len() < 5 || f[4].is_empty() { continue; } let (id, s) = (unescape(f[4]), f[2].parse().unwrap_or(-100)); if id.iter().all(|b| *b == 0) { continue; } match v.iter_mut().find(|n| n.0 == id) { Some(n) => if s > n.1 { n.1 = s; n.2 = f[3].into(); }, None => v.push((id, s, f[3].into())) } }
    v.sort_by_key(|n| -n.1); v
}
fn save_wifi() { let d = format!("{}/wifi", state()); let _ = fs::create_dir_all(&d); let t = format!("{d}/net.conf.new"); if fs::copy("/run/wifi/net.conf", &t).is_ok() { let _ = fs::set_permissions(&t, std::os::unix::fs::PermissionsExt::from_mode(0o600)); let _ = fs::rename(&t, format!("{d}/net.conf")); } }
fn wifi() {
    loop {
        let Some(card) = card() else { report("wifi", &jo! {"card": false}); nap(3000); continue };
        let _ = fs::create_dir_all(CTRL); let conf = "/run/wifi/net.conf"; let _ = fs::set_permissions("/run/wifi", std::os::unix::fs::PermissionsExt::from_mode(0o700));
        let saved = fs::read_to_string(format!("{}/wifi/net.conf", state())).unwrap_or_default(); let nets = saved.find("network={").map_or("", |i| &saved[i..]);
        let country = saved.lines().find_map(|l| l.strip_prefix("country=")).map_or(String::new(), |c| format!("country={c}\n")); let _ = fs::write(conf, format!("ctrl_interface={CTRL}\nupdate_config=1\np2p_disabled=1\nsae_pwe=2\npmf=1\n{country}{nets}"));
        let _ = fs::write("/run/log/wpa_supplicant.log", ""); let Ok(mut child) = service("/usr/sbin/wpa_supplicant", &["-i", &card, "-D", "nl80211", "-c", conf], false).spawn().or_else(|_| service("/sbin/wpa_supplicant", &["-i", &card, "-D", "nl80211", "-c", conf], false).spawn()) else { report("wifi", &jo! {"card": false}); return };
        log(&format!("Wi-Fi card {card}")); let mut w = None; for _ in 0..50 { nap(100); w = Wpa::open(&card); if w.is_some() { break; } } let Some(w) = w else { let _ = child.kill(); let _ = child.wait(); nap(5000); continue };
        let (tx, rx) = mpsc::channel(); *WIFI.lock().unwrap() = Some(tx); let mut lease: Option<Child> = None; let mut scans = Instant::now(); let mut list = String::new(); let _ = w.ask("SCAN"); let mut on = !Path::new(&format!("{}/wifi/off", state())).exists(); if !on { let _ = w.ask("DISCONNECT"); }
        let mut busy = String::new(); let mut told = false;
        'run: loop {
            let st = match w.ask("STATUS") { Ok(s) => s, Err(_) => break 'run }; let g = |k: &str| st.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix('=')).unwrap_or("").to_string(); let up = g("wpa_state") == "COMPLETED"; if up && !told { log("Wi-Fi connected"); } told = up;
            if up && lease.is_none() { lease = Command::new("/bin/busybox").args(["udhcpc", "-f", "-i", &card, "-s", "/etc/udhcpc.script", "-S", "-t", "5", "-A", "3"]).stdout(Stdio::null()).stderr(Stdio::null()).spawn().ok(); }
            else if !up { if let Some(mut l) = lease.take() { let _ = l.kill(); let _ = l.wait(); let _ = Command::new("/bin/busybox").args(["ip", "addr", "flush", "dev", &card]).status(); } }
            if lease.as_mut().is_some_and(|l| l.try_wait().is_ok_and(|s| s.is_some())) { lease = None; }
            if on && scans.elapsed() > Duration::from_secs(if up { 60 } else { 15 }) { let _ = w.ask("SCAN"); scans = Instant::now(); } if let Ok(s) = w.ask("SCAN_RESULTS") { list = s; }
            let known: Vec<(String, Vec<u8>, String)> = w.ask("LIST_NETWORKS").unwrap_or_default().lines().skip(1).filter_map(|l| { let f: Vec<&str> = l.split('\t').collect(); Some((f.first()?.to_string(), unescape(f.get(1)?), f.get(3).unwrap_or(&"").to_string())) }).collect(); let now = unescape(&g("ssid"));
            let nets: Vec<J> = networks(&list).into_iter().map(|(id, s, f)| jo! {"id": hex(&id), "name": String::from_utf8_lossy(&id).into_owned(), "level": s, "lock": lock(&f), "known": known.iter().any(|k| k.1 == id), "on": up && id == now}).collect();
            report("wifi", &jo! {"card": true, "on": on, "state": if up { "connected" } else if busy.is_empty() { "off" } else { "connecting" }, "name": String::from_utf8_lossy(&now).into_owned(), "address": g("ip_address"), "nets": J::Arr(nets), "known": J::Arr(known.iter().map(|k| jo!{"id": hex(&k.1), "name": String::from_utf8_lossy(&k.1).into_owned()}).collect())});
            let Ok((q, back)): Result<(String, mpsc::Sender<Result<String, String>>), _> = rx.recv_timeout(Duration::from_millis(1000)) else { if child.try_wait().is_ok_and(|s| s.is_some()) || !Path::new(&format!("/sys/class/net/{card}")).exists() { break 'run; } continue };
            let (op, a) = q.split_once(' ').unwrap_or((&q, "")); let find = |id: &str| known.iter().filter(|k| hex(&k.1) == id).map(|k| k.0.clone()).collect::<Vec<_>>();
            let r: Result<String, String> = match op {
                "scan" => { if scans.elapsed() > Duration::from_secs(4) { let _ = w.ask("SCAN"); scans = Instant::now(); } Ok(String::new()) }
                "on" => { on = true; let _ = fs::remove_file(format!("{}/wifi/off", state())); let _ = w.ask("RECONNECT"); let _ = w.ask("SCAN"); Ok(String::new()) }
                "off" => { on = false; let _ = fs::create_dir_all(format!("{}/wifi", state())); let _ = fs::write(format!("{}/wifi/off", state()), ""); let _ = w.ask("DISCONNECT"); Ok(String::new()) }
                "forget" => { for n in find(a) { let _ = w.ask(&format!("REMOVE_NETWORK {n}")); } let _ = w.ask("SAVE_CONFIG"); save_wifi(); Ok(String::new()) }
                "join" => { let (id, pw) = a.split_once(' ').unwrap_or((a, "")); busy = id.to_string(); let r = join(&w, id, pw, &find(id), networks(&list).into_iter().find(|n| hex(&n.0) == id).map_or(String::new(), |n| n.2)); busy.clear(); if r.is_ok() { on = true; let _ = fs::remove_file(format!("{}/wifi/off", state())); } save_wifi(); if let Some(mut l) = lease.take() { let _ = l.kill(); let _ = l.wait(); } r.map(|_| String::new()) }
                _ => Err("Unknown request.".into()),
            }; let _ = back.send(r);
        }
        *WIFI.lock().unwrap() = None; if let Some(mut l) = lease { let _ = l.kill(); let _ = l.wait(); } let _ = child.kill(); let _ = child.wait(); nap(1500);
    }
}
fn join(w: &Wpa, id: &str, pw: &str, known: &[String], flags: String) -> Result<(), String> {
    if id.is_empty() || id.len() > 64 || !id.bytes().all(|b| b.is_ascii_hexdigit()) { return Err("Choose a network.".into()); } let kind = lock(&flags);
    let n = match known.first() { Some(n) if pw.is_empty() => n.clone(), _ => {
        match kind { "company" => return Err("Networks that ask for a user name are not supported yet.".into()), "old" => return Err("This network uses WEP, which is not safe any more and not supported.".into()), _ => {} }
        if kind == "password" && !(8..=63).contains(&pw.len()) { return Err("A Wi-Fi password has 8 to 63 characters.".into()); } if pw.chars().any(|c| c.is_control()) { return Err("That password has a character that cannot be used.".into()); }
        for k in known { let _ = w.ask(&format!("REMOVE_NETWORK {k}")); } let n = w.ask("ADD_NETWORK")?.trim().to_string(); let set = |k: &str, v: &str| w.ok(&format!("SET_NETWORK {n} {k} {v}")); let r = (|| { set("ssid", id)?; set("scan_ssid", if flags.is_empty() { "1" } else { "0" })?;
            if kind == "password" || !pw.is_empty() { set("key_mgmt", "WPA-PSK WPA-PSK-SHA256 SAE")?; set("psk", &format!("\"{pw}\""))?; set("ieee80211w", "1") } else { set("key_mgmt", if flags.contains("OWE") { "OWE" } else { "NONE" }) } })();
        if let Err(e) = r { let _ = w.ask(&format!("REMOVE_NETWORK {n}")); return Err(e); } n
    } };
    w.ok(&format!("SELECT_NETWORK {n}"))?; let t = Instant::now(); let mut why = "The network did not answer. Move closer and try again.";
    let ok = loop { nap(300); let s = w.ask("STATUS")?; if s.contains("wpa_state=COMPLETED") && s.lines().any(|l| l == format!("id={n}")) { break true; } if w.ask("LIST_NETWORKS")?.lines().any(|l| l.starts_with(&format!("{n}\t")) && l.contains("TEMP-DISABLED")) { why = "That password is not right."; break false; } if t.elapsed() > Duration::from_secs(25) { break false; } };
    let _ = w.ask("ENABLE_NETWORK all"); if ok { let _ = w.ask("SAVE_CONFIG"); Ok(()) } else { if known.is_empty() || !pw.is_empty() { let _ = w.ask(&format!("REMOVE_NETWORK {n}")); let _ = w.ask("SAVE_CONFIG"); } let _ = w.ask("RECONNECT"); Err(why.into()) }
}
pub fn wifi_call(q: &str) -> Result<String, String> { let (tx, rx) = mpsc::channel(); WIFI.lock().unwrap().as_ref().ok_or("This computer has no Wi-Fi that Meridian can use.")?.send((q.into(), tx)).map_err(|_| "The Wi-Fi service stopped.")?; rx.recv_timeout(Duration::from_secs(40)).map_err(|_| "The Wi-Fi service did not answer.".to_string())? }

// ---- Bluetooth ----

const BZ: &str = "org.bluez"; const AGENT: &str = "/meridian/agent";
static BLUE: Mutex<Option<mpsc::Sender<String>>> = Mutex::new(None);
fn bluetooth() {
    loop {
        if !some("/sys/class/bluetooth", "hci") { report("bluetooth", &jo! {"card": false}); nap(3000); continue; } bus(); let keep = format!("{}/bluetooth", state()); let _ = fs::create_dir_all(&keep); let _ = fs::set_permissions(&keep, std::os::unix::fs::PermissionsExt::from_mode(0o700));
        let at = format!("{HW}/var/lib/bluetooth"); if !fs::read_to_string("/proc/mounts").unwrap_or_default().contains(&at) { mnt(&keep, &at, "", libc::MS_BIND, ""); }
        let prog = ["/usr/lib/bluetooth/bluetoothd", "/usr/libexec/bluetooth/bluetoothd"].into_iter().find(|p| there(p)).unwrap_or("/usr/lib/bluetooth/bluetoothd"); let Ok(mut child) = service(prog, &["-n"], false).spawn() else { return };
        if let Err(e) = blue_session() { log(&format!("Bluetooth: {e}")); } *BLUE.lock().unwrap() = None; let _ = child.kill(); let _ = child.wait(); nap(2000);
    }
}
fn blue_session() -> Result<(), String> {
    let mut b = None; for _ in 0..60 { nap(250); if let Ok(mut x) = Bus::open("/run/dbus/system_bus_socket") { if x.call(BZ, "/", "org.freedesktop.DBus.ObjectManager", "GetManagedObjects", vec![], 5).is_ok_and(|v| !v[0].all().is_empty()) { b = Some(x); break; } } } let mut b = b.ok_or("the service did not start")?;
    b.call(BZ, "/org/bluez", "org.bluez.AgentManager1", "RegisterAgent", vec![V::Path(AGENT.into()), "KeyboardDisplay".into()], 5)?; let _ = b.call(BZ, "/org/bluez", "org.bluez.AgentManager1", "RequestDefaultAgent", vec![V::Path(AGENT.into())], 5);
    let (tx, rx) = mpsc::channel::<String>(); *BLUE.lock().unwrap() = Some(tx); log("Bluetooth ready"); let (mut ask, mut show, mut trouble, mut busy) = (None::<(dbus::Msg, String, String)>, None::<(String, String)>, String::new(), HashMap::<u32, (String, String)>::new());
    if !Path::new(&format!("{}/bluetooth-off", state())).exists() { let _ = power(&mut b, true); }
    loop {
        let o = b.call(BZ, "/", "org.freedesktop.DBus.ObjectManager", "GetManagedObjects", vec![], 8)?; let mut hci = String::new(); let (mut on, mut looking) = (false, false); let mut devs = vec![];
        for e in o[0].all() { let V::Pair(p, i) = e else { continue }; if let Some(a) = i.get("org.bluez.Adapter1") { hci = p.str().into(); on = a.get("Powered").is_some_and(|v| v.on()); looking = a.get("Discovering").is_some_and(|v| v.on()); }
            if let Some(d) = i.get("org.bluez.Device1") { let s = |k: &str| d.get(k).map_or("", |v| v.str()).to_string(); let f = |k: &str| d.get(k).is_some_and(|v| v.on()); let addr = s("Address"); if s("Name").is_empty() && !f("Paired") { continue; }
                devs.push(jo! {"id": addr.as_str(), "name": if s("Alias").is_empty() { s("Name") } else { s("Alias") }, "icon": s("Icon"), "paired": f("Paired"), "connected": f("Connected"), "near": d.get("RSSI").map_or(-200, |v| v.num()), "battery": i.get("org.bluez.Battery1").and_then(|x| x.get("Percentage")).map_or(-1, |v| v.num()), "busy": busy.values().any(|v| v.0 == addr)}); } }
        if hci.is_empty() { return Err("the adapter went away".into()); } let dev = |id: &str| format!("{hci}/dev_{}", id.replace(':', "_"));
        report("bluetooth", &jo! {"card": true, "on": on, "looking": looking, "devices": J::Arr(devs), "ask": ask.as_ref().map_or(J::Null, |a| jo!{"device": a.1.as_str(), "code": a.2.as_str()}), "show": show.as_ref().map_or(J::Null, |a| jo!{"device": a.0.as_str(), "code": a.1.as_str()}), "trouble": trouble.as_str()});
        let mut wait = Instant::now() + Duration::from_millis(900); while Instant::now() < wait {
            if let Ok(q) = rx.try_recv() {
                let (op, id) = q.split_once(' ').unwrap_or((&q, "")); trouble.clear(); if op != "yes" && op != "no" && op != "look" && !id.is_empty() && !(id.len() == 17 && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b':')) { continue; } let d1 = "org.bluez.Device1";
                match op {
                    "on" => { let _ = fs::remove_file(format!("{}/bluetooth-off", state())); let _ = power(&mut b, true); } "off" => { let _ = fs::write(format!("{}/bluetooth-off", state()), ""); let _ = power(&mut b, false); }
                    "look" => { let _ = b.call(BZ, &hci, "org.bluez.Adapter1", "StartDiscovery", vec![], 5); } "rest" => { let _ = b.call(BZ, &hci, "org.bluez.Adapter1", "StopDiscovery", vec![], 5); }
                    "pair" => { let _ = b.call(BZ, &hci, "org.bluez.Adapter1", "StopDiscovery", vec![], 5); let n = b.start(BZ, &dev(id), d1, "Pair", vec![])?; busy.insert(n, (id.into(), "pair".into())); }
                    "connect" => { let n = b.start(BZ, &dev(id), d1, "Connect", vec![])?; busy.insert(n, (id.into(), "connect".into())); } "disconnect" => { let n = b.start(BZ, &dev(id), d1, "Disconnect", vec![])?; busy.insert(n, (id.into(), "disconnect".into())); }
                    "remove" => { let _ = b.call(BZ, &hci, "org.bluez.Adapter1", "RemoveDevice", vec![V::Path(dev(id))], 8); }
                    "yes" | "no" => if let Some((m, _, _)) = ask.take() { b.answer(&m, if op == "yes" { Ok(vec![]) } else { Err("org.bluez.Error.Rejected") })?; } _ => {}
                } wait = Instant::now() + Duration::from_millis(100);
            }
            let m = match b.queue.pop_front() { Some(m) => m, None => match b.next(Duration::from_millis(120))? { Some(m) => m, None => continue } };
            if m.kind == 2 || m.kind == 3 { if let Some((id, what)) = busy.remove(&m.reply) { show = None; if m.kind == 3 { trouble = blue_trouble(&m, &what); } else if what == "pair" { let _ = b.call(BZ, &dev(&id), "org.freedesktop.DBus.Properties", "Set", vec!["org.bluez.Device1".into(), "Trusted".into(), V::Var(Box::new(true.into()))], 5); let n = b.start(BZ, &dev(&id), "org.bluez.Device1", "Connect", vec![])?; busy.insert(n, (id, "connect".into())); } wait = Instant::now(); } }
            else if m.kind == 1 && m.path == AGENT {
                let of = m.body.first().map_or("", |v| v.str()).rsplit("dev_").next().unwrap_or("").replace('_', ":"); let num = |i: usize| m.body.get(i).map_or(0, |v| v.num());
                match m.name.as_str() { "RequestConfirmation" => ask = Some((m.clone(), of, format!("{:06}", num(1)))), "DisplayPasskey" => { show = Some((of, format!("{:06}", num(1)))); b.answer(&m, Ok(vec![]))?; } "DisplayPinCode" => { show = Some((of, m.body.get(1).map_or("", |v| v.str()).into())); b.answer(&m, Ok(vec![]))?; }
                    "RequestPinCode" => b.answer(&m, Ok(vec!["0000".into()]))?, "RequestPasskey" => b.answer(&m, Ok(vec![V::U32(0)]))?, "RequestAuthorization" => ask = Some((m.clone(), of, String::new())),
                    // a device that is paired may use what it offers; a stranger may not
                    "AuthorizeService" => { let p = m.body[0].str().to_string(); let ok = b.call(BZ, &p, "org.freedesktop.DBus.Properties", "Get", vec!["org.bluez.Device1".into(), "Paired".into()], 5).is_ok_and(|v| v[0].on()); b.answer(&m, if ok { Ok(vec![]) } else { Err("org.bluez.Error.Rejected") })?; }
                    _ => { if m.name == "Cancel" { ask = None; show = None; } b.answer(&m, Ok(vec![]))?; } } wait = Instant::now();
            } else if m.kind == 4 && m.from != "" && m.name == "NameOwnerChanged" { return Err("the service stopped".into()); }
        }
    }
}
fn blue_trouble(m: &dbus::Msg, what: &str) -> String { let e = m.error.rsplit('.').next().unwrap_or(""); match e { "AuthenticationFailed" | "AuthenticationRejected" | "AuthenticationCanceled" => "Pairing was refused. Check the code and try again.", "AuthenticationTimeout" => "The device did not answer in time.", "AlreadyExists" => "That device is already paired.", "ConnectionAttemptFailed" | "Failed" if what != "disconnect" => "Could not connect. Make sure the device is on, close by and ready to pair.", _ => return format!("Bluetooth reported: {}", dbus::failure(m)) }.into() }
fn power(b: &mut Bus, on: bool) -> Result<(), String> { let _ = fs::read_dir("/sys/class/rfkill").map(|d| for e in d.flatten() { if fs::read_to_string(e.path().join("type")).is_ok_and(|t| t.trim() == "bluetooth") && on { let _ = fs::write(e.path().join("soft"), "0"); } }); let o = b.call(BZ, "/", "org.freedesktop.DBus.ObjectManager", "GetManagedObjects", vec![], 8)?; for e in o[0].all() { if let V::Pair(p, i) = e { if i.get("org.bluez.Adapter1").is_some() { b.call(BZ, p.str(), "org.freedesktop.DBus.Properties", "Set", vec!["org.bluez.Adapter1".into(), "Powered".into(), V::Var(Box::new(on.into()))], 8)?; } } } Ok(()) }
pub fn blue_call(q: &str) -> Result<String, String> { BLUE.lock().unwrap().as_ref().ok_or("This computer has no Bluetooth that Meridian can use.")?.send(q.into()).map(|_| String::new()).map_err(|_| "The Bluetooth service stopped.".into()) }

// ---- sound ----

fn pactl(a: &[&str]) -> Result<String, String> { let o = service("/usr/bin/pactl", a, true).stdout(Stdio::piped()).stderr(Stdio::piped()).output().map_err(|e| e.to_string())?; if o.status.success() { Ok(String::from_utf8_lossy(&o.stdout).into()) } else { Err(String::from_utf8_lossy(&o.stderr).trim().into()) } }
/// PipeWire learns about sound cards from udev's notes about devices. Meridian has no udev, so it writes these notes itself.
/// Returns what cards there are.
fn cards() -> String {
    let mut v: Vec<String> = fs::read_dir("/sys/class/sound").into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("card") && n[4..].bytes().all(|b| b.is_ascii_digit())).collect(); v.sort(); let _ = fs::create_dir_all("/run/udev/data");
    for n in &v {
        let d = fs::canonicalize(format!("/sys/class/sound/{n}/device")).unwrap_or_default(); let mut u = d.clone(); let usb = loop { if u.join("idVendor").exists() { break true; } if !u.pop() { break false; } }; let mut t = "E:SOUND_INITIALIZED=1\n".to_string();
        let path: String = d.to_string_lossy().trim_start_matches("/sys/devices/").chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect(); t += &format!("E:ID_PATH={path}\n"); if usb { let m = fs::read_to_string(u.join("product")).unwrap_or_default(); t += &format!("E:ID_BUS=usb\nE:ID_MODEL_FROM_DATABASE={}\n", m.trim()); } else { t += "E:SOUND_FORM_FACTOR=internal\n"; } let _ = fs::write(format!("/run/udev/data/+sound:{n}"), t);
    } v.join(" ")
}
fn sound() {
    loop {
        let blue = || fs::read_to_string(format!("{STATUS}/bluetooth")).is_ok_and(|s| s.contains("\"icon\":\"audio")); if !some("/sys/class/sound", "card") && !blue() { report("sound", &jo! {"card": false}); nap(2000); continue; } if some("/sys/class/bluetooth", "hci") { bus(); }
        let _ = fs::create_dir_all("/run/user/state"); unsafe { libc::chown(c"/run/user/state".as_ptr(), UID, UID); } let mut all: Vec<Child> = vec![]; let had = cards();
        for p in ["pipewire", "wireplumber", "pipewire-pulse"] { if let Ok(k) = service(&format!("/usr/bin/{p}"), &[], true).spawn() { all.push(k); } nap(300); }
        for _ in 0..40 { if pactl(&["info"]).is_ok() { break; } nap(250); } log("sound ready"); let sub = service("/usr/bin/pactl", &["subscribe"], true).stdout(Stdio::piped()).spawn(); let (tx, rx) = mpsc::channel(); let mut sub = match sub { Ok(mut s) => { let o = s.stdout.take().unwrap(); std::thread::spawn(move || { use std::io::BufRead; for l in std::io::BufReader::new(o).lines().map_while(Result::ok) { if (l.contains("sink") || l.contains("source") || l.contains("server") || l.contains("card")) && !l.contains("-input") && !l.contains("-output") && tx.send(()).is_err() { return; } } }); s } Err(_) => { nap(5000); continue } };
        loop {
            let j = (|| { let p = |s: String| J::parse(&s); let (o, i) = (p(pactl(&["-f", "json", "list", "sinks"])?)?, p(pactl(&["-f", "json", "list", "sources"])?)?); let n = p(pactl(&["-f", "json", "info"])?)?; let f = |a: &J, d: &str| J::Arr(a.arr().iter().filter(|s| !s["name"].str().ends_with(".monitor") && s["name"].str() != "auto_null").map(|s| jo! {"name": s["name"].str(), "title": s["description"].str(), "vol": s["volume"].obj().first().map_or(0, |v| v.1["value_percent"].str().trim().trim_end_matches('%').parse::<i64>().unwrap_or(0)), "mute": s["mute"].on(), "on": s["name"].str() == d}).collect()); Ok::<J, String>(jo! {"card": true, "out": f(&o, n["default_sink_name"].str()), "in": f(&i, n["default_source_name"].str())}) })();
            match j { Ok(j) => report("sound", &j), Err(e) => { log(&format!("sound: {e}")); } }
            loop { match rx.recv_timeout(Duration::from_secs(3)) { Ok(()) => { nap(80); while rx.try_recv().is_ok() {} break; } Err(mpsc::RecvTimeoutError::Disconnected) => { nap(500); break; } Err(_) => if cards() != had || all.iter_mut().any(|k| k.try_wait().is_ok_and(|s| s.is_some())) { break; } } }
            if cards() != had || all.iter_mut().any(|k| k.try_wait().is_ok_and(|s| s.is_some())) || sub.try_wait().is_ok_and(|s| s.is_some()) { break; }
        }
        let _ = sub.kill(); let _ = sub.wait(); for k in &mut all { let _ = k.kill(); let _ = k.wait(); } log("starting the sound service again"); nap(500);
    }
}
pub fn sound_call(q: &str) -> Result<String, String> {
    let w: Vec<&str> = q.split_whitespace().collect(); let (kind, def) = match w.first() { Some(&"out") => ("sink", "@DEFAULT_SINK@"), Some(&"in") => ("source", "@DEFAULT_SOURCE@"), _ => return Err("Unknown request.".into()) };
    match (w.get(1), w.get(2)) {
        (Some(&"vol"), Some(v)) => { let v = v.parse::<u32>().map_err(|_| "That is not a volume.")?.min(100); pactl(&[&format!("set-{kind}-volume"), def, &format!("{v}%")])?; if v > 0 { pactl(&[&format!("set-{kind}-mute"), def, "0"])?; } Ok(String::new()) }
        (Some(&"mute"), Some(v)) if ["0", "1", "toggle"].contains(v) => pactl(&[&format!("set-{kind}-mute"), def, v]).map(|_| String::new()),
        (Some(&"use"), Some(n)) if n.chars().all(|c| c.is_ascii_alphanumeric() || "._:-+".contains(c)) && !n.starts_with('-') => pactl(&[&format!("set-default-{kind}"), n]).map(|_| String::new()), _ => Err("Unknown request.".into()),
    }
}

/// Record the microphone for the desktop, into a file that only the user can read. It stops by itself after five minutes.
pub const HEARD: &str = "/run/user/.heard";
static MIC: Mutex<Option<(Child, Instant)>> = Mutex::new(None);
pub fn mic(q: &str) -> Result<String, String> {
    let mut g = MIC.lock().unwrap(); if let Some((mut k, _)) = g.take() { unsafe { libc::kill(k.id() as i32, libc::SIGTERM); } let _ = k.wait(); } let _ = fs::remove_file("/run/status/mic"); if q != "start" { return Ok(String::new()); }
    if !fs::read_to_string(format!("{STATUS}/sound")).is_ok_and(|s| J::parse(&s).is_ok_and(|j| !j["in"].arr().is_empty())) { return Err("This computer has no microphone that Meridian can use. You can talk to your agent from your phone instead.".into()); }
    let _ = fs::remove_file(HEARD); let f = std::os::unix::fs::OpenOptionsExt::mode(fs::OpenOptions::new().write(true).create_new(true), 0o600).open(HEARD).map_err(|e| e.to_string())?; std::os::unix::fs::fchown(&f, Some(UID), Some(UID)).map_err(|e| e.to_string())?;
    let k = service("/usr/bin/parec", &["--raw", "--rate=16000", "--channels=1", "--format=s16le", "--latency-msec=60", "--client-name=Meridian"], true).stdout(f).spawn().map_err(|e| e.to_string())?; let since = Instant::now(); *g = Some((k, since)); let _ = fs::write("/run/status/mic", "on");
    std::thread::spawn(move || { nap(300_000); if MIC.lock().unwrap().as_ref().is_some_and(|m| m.1 == since) { let _ = mic("stop"); } }); Ok(String::new())
}

// ---- sleep ----

/// Hyper-V cannot put its machines to sleep from the inside; Windows does that when the lid is closed.
pub fn can_sleep() -> bool { let f = |p: &str| fs::read_to_string(p).unwrap_or_default(); f("/sys/power/state").split_whitespace().any(|s| s == "mem") && !(f("/sys/class/dmi/id/sys_vendor").starts_with("Microsoft") && f("/sys/class/dmi/id/product_name").starts_with("Virtual")) }
pub fn sleep() -> Result<String, String> {
    if !can_sleep() { return Err("This computer cannot be put to sleep from here.".into()); } static NOW: Mutex<()> = Mutex::new(()); let Ok(_g) = NOW.try_lock() else { return Ok(String::new()) };
    log("going to sleep"); nap(700); unsafe { libc::sync(); } let r = fs::write("/sys/power/state", "mem"); let _ = fs::write(format!("{STATUS}/woke"), unsafe { libc::time(std::ptr::null_mut()) }.to_string()); log(&match &r { Ok(()) => "awake again".to_string(), Err(e) => format!("sleep did not work: {e}") });
    let _ = wifi_call("scan"); r.map(|_| String::new()).map_err(|e| format!("The computer could not go to sleep: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wifi_lists() {
        let s = "bssid / frequency / signal level / flags / ssid\n02:00:00:00:00:00\t2437\t-40\t[WPA2-PSK-CCMP][ESS]\tCaf\\xc3\\xa9\n02:00:00:00:01:00\t5180\t-30\t[WPA2-PSK+SAE-CCMP][ESS]\tCaf\\xc3\\xa9\n02:00:00:00:02:00\t2412\t-70\t[ESS]\tFree \\\\ \\\"x\\\"\n02:00:00:00:03:00\t2412\t-10\t[ESS]\t\n";
        let n = networks(s); assert_eq!(n.len(), 2); assert_eq!((String::from_utf8_lossy(&n[0].0).as_ref(), n[0].1), ("Café", -30)); assert_eq!(n[1].0, b"Free \\ \"x\""); assert_eq!((lock(&n[0].2), lock(&n[1].2), lock("[WPA2-EAP-CCMP]")), ("password", "open", "company"));
    }
}
