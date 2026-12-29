//! The encrypted disk. The kernel does the encrypting (dm-crypt, in the LUKS2 format that every Linux can open), and
//! cryptsetup looks after the keys; nothing about the cryptography is made here. A disk has two keys: the user's password,
//! and a recovery key that Meridian makes and shows once. Runs in the service manager, as root.
use crate::init::log;
use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::{FileExt, PermissionsExt};
use std::process::{Command, Stdio};
use std::sync::Mutex;

const TOOL: &str = "/usr/libexec/crypt";
/// What the encrypted parts are called: the system's own disk, and drives for backups.
pub const DISK: &str = "MERIDIAN"; pub const BACKUP: &str = "MERIDIAN BACKUP";
/// How hard guessing is made: a quarter gigabyte of memory and over a second for each try.
const COST: [&str; 6] = ["--pbkdf", "argon2id", "--pbkdf-memory", "262144", "--iter-time", "1500"];
/// Letters and digits that cannot be mistaken for each other.
const LETTERS: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
pub const SHORTEST: usize = 8;

/// The partition the system's own data is on, when it is encrypted.
pub static OURS: Mutex<String> = Mutex::new(String::new());
pub fn ours() -> Option<String> { Some(OURS.lock().unwrap_or_else(|e| e.into_inner()).clone()).filter(|s| !s.is_empty()) }

/// Label and number of an encrypted volume, if that is what is on this device.
pub fn volume(dev: &str) -> Option<(String, String)> {
    let f = fs::File::open(dev).ok()?; let mut b = [0u8; 208]; f.read_exact_at(&mut b, 0).ok()?; if &b[..8] != b"LUKS\xba\xbe\x00\x02" { return None; }
    let s = |r: std::ops::Range<usize>| String::from_utf8_lossy(&b[r]).trim_end_matches('\0').to_string(); Some((s(24..72), s(168..208)))
}
/// Run cryptsetup. Ok(false) is a wrong password.
fn tool(args: &[&str], input: &str) -> Result<bool, String> {
    let mut k = Command::new(format!("{TOOL}/ld-musl-x86_64.so.1")).args(["--library-path", TOOL, &format!("{TOOL}/cryptsetup"), "--batch-mode", "--disable-keyring"]).args(args).env_clear().env("DM_DISABLE_UDEV", "1").env("PATH", "/bin").stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().map_err(|e| format!("The encryption tool is missing: {e}"))?;
    let _ = k.stdin.take().unwrap().write_all(input.as_bytes()); let o = k.wait_with_output().map_err(|e| e.to_string())?;
    match o.status.code() { Some(0) => Ok(true), Some(2) => Ok(false), _ => { let e = String::from_utf8_lossy(&o.stderr).lines().last().unwrap_or("").trim().to_string(); log(&format!("cryptsetup {}: {e}", args.first().unwrap_or(&""))); Err(if e.is_empty() { "The encryption tool stopped.".into() } else { e }) } }
}
/// A key in a file that is only in memory and only for root, for as long as it is needed.
struct Key(String);
impl Key { fn new(k: &str) -> Result<Key, String> { let d = "/run/keys"; let _ = fs::create_dir_all(d); let _ = fs::set_permissions(d, fs::Permissions::from_mode(0o700)); let p = format!("{d}/{}", hex(&random(8))); std::os::unix::fs::OpenOptionsExt::mode(fs::OpenOptions::new().write(true).create_new(true), 0o600).open(&p).and_then(|mut f| f.write_all(k.as_bytes())).map_err(|e| e.to_string())?; Ok(Key(p)) } }
impl Drop for Key { fn drop(&mut self) { let _ = fs::remove_file(&self.0); } }
pub fn random(n: usize) -> Vec<u8> { let mut b = vec![0; n]; fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).expect("random numbers"); b }
pub fn hex(b: &[u8]) -> String { b.iter().map(|b| format!("{b:02x}")).collect() }

/// 28 letters, which is 140 bits: nobody guesses that.
pub fn recovery_key() -> String { let v: Vec<char> = random(28).iter().map(|b| LETTERS[(b & 31) as usize] as char).collect(); v.chunks(4).map(|c| c.iter().collect::<String>()).collect::<Vec<_>>().join("-") }
/// Whether this has the form of a recovery key.
pub fn is_recovery(typed: &str) -> bool { let k: Vec<char> = typed.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_uppercase()).collect(); k.len() == 28 && k.iter().all(|c| LETTERS.contains(&(*c as u8))) }
/// What was typed, and if it could be a recovery key, the same in the way it was made: small letters, spaces and missing dashes do not matter.
fn ways(typed: &str) -> Vec<String> {
    let mut v = vec![typed.to_string()]; let k: Vec<char> = typed.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_uppercase()).collect();
    if is_recovery(typed) { let k = k.chunks(4).map(|c| c.iter().collect::<String>()).collect::<Vec<_>>().join("-"); if k != typed { v.push(k); } } v
}
/// Which of the ways to read what was typed is a key of this volume.
fn fits(dev: &str, typed: &str) -> Result<Option<String>, String> { if typed.is_empty() { return Ok(None); } for k in ways(typed) { if tool(&["open", "--test-passphrase", "--type", "luks2", "--key-file", "-", dev], &k)? { return Ok(Some(k)); } } Ok(None) }
pub fn check(dev: &str, typed: &str) -> bool { matches!(fits(dev, typed), Ok(Some(_))) }

/// Make an encrypted volume. Everything on the device is lost.
pub fn format(dev: &str, label: &str, password: &str, second: &str) -> Result<(), String> {
    let (a, b) = (Key::new(password)?, Key::new(second)?);
    if !tool(&[&["luksFormat", "--type", "luks2", "--label", label, "--key-slot", "0", "--key-file", &a.0], &COST[..], &[dev]].concat(), "")? || !tool(&[&["luksAddKey", "--key-slot", "1", "--key-file", &a.0], &COST[..], &[dev, &b.0]].concat(), "")? { return Err("The disk could not be encrypted.".into()); } Ok(())
}
/// Open a volume under a name. Returns the device with its contents, or nothing if the password is wrong.
pub fn open(dev: &str, name: &str, typed: &str) -> Result<Option<String>, String> {
    if typed.is_empty() { return Ok(None); } let at = format!("/dev/mapper/{name}"); if fs::metadata(&at).is_ok() { close(name); }
    // TRIM tells the disk which parts are empty; without it SSDs get slow
    for k in ways(typed) { if tool(&["open", "--type", "luks2", "--allow-discards", "--key-file", "-", dev, name], &k)? { return Ok(Some(at)); } } Ok(None)
}
/// If something still uses it, it closes as soon as nothing does.
pub fn close(name: &str) { let _ = tool(&["close", "--deferred", name], ""); }
/// Replace the password. `old` can be the password there is, or the recovery key. The new key is in place before the old one goes.
pub fn change(dev: &str, old: &str, new: &str) -> Result<(), String> { replace(dev, old, new, 1).and_then(|k| if k { Ok(()) } else { Err("The current password is not right.".into()) }) }
/// A new recovery key; the one before it stops working.
pub fn renew(dev: &str, password: &str) -> Result<String, String> {
    let new = recovery_key(); let Some(k) = fits(dev, password)? else { return Err("That password is not right.".into()) }; if tool(&["open", "--test-passphrase", "--type", "luks2", "--key-slot", "1", "--key-file", "-", dev], &k)? { return Err("Type your password, not the recovery key.".into()); }
    let (a, b) = (Key::new(&k)?, Key::new(&new)?); let spare = spare(dev)?; let add = |slot: &str| tool(&[&["luksAddKey", "--key-slot", slot, "--key-file", &a.0], &COST[..], &[dev, &b.0]].concat(), "");
    // first beside the old one, so that there is a recovery key at every moment
    if !add(&spare)? { return Err("The new recovery key could not be stored.".into()); } let _ = tool(&["luksKillSlot", "--key-file", &a.0, dev, "1"], ""); if !add("1")? { return Err("The new recovery key could not be stored.".into()); } let _ = tool(&["luksKillSlot", "--key-file", &a.0, dev, &spare], ""); Ok(new)
}
fn slots(dev: &str) -> Result<Vec<String>, String> {
    let o = Command::new(format!("{TOOL}/ld-musl-x86_64.so.1")).args(["--library-path", TOOL, &format!("{TOOL}/cryptsetup"), "luksDump", dev]).env_clear().stderr(Stdio::null()).output().map_err(|e| e.to_string())?;
    Ok(String::from_utf8_lossy(&o.stdout).lines().filter_map(|l| l.strip_prefix("  ")?.strip_suffix(": luks2").map(|n| n.trim().to_string())).collect())
}
fn spare(dev: &str) -> Result<String, String> { let v = slots(dev)?; (0..8).filter(|i| *i != 1).map(|i| i.to_string()).find(|i| !v.contains(i)).ok_or("The disk has no room for another key.".into()) }
fn replace(dev: &str, old: &str, new: &str, keep: u32) -> Result<bool, String> {
    let Some(k) = fits(dev, old)? else { return Ok(false) }; let (a, b) = (Key::new(&k)?, Key::new(new)?); let before = slots(dev)?; let to = spare(dev)?;
    if !tool(&[&["luksAddKey", "--key-slot", &to, "--key-file", &a.0], &COST[..], &[dev, &b.0]].concat(), "")? { return Err("The new password could not be stored.".into()); }
    for s in before.iter().filter(|s| **s != keep.to_string()) { let _ = tool(&["luksKillSlot", "--key-file", &b.0, dev, s], ""); } Ok(true)
}
/// The encrypted volume with our label, if one of the disks has it.
pub fn find() -> Option<String> { crate::init::block_devs().into_iter().map(|d| format!("/dev/{d}")).find(|d| volume(d).is_some_and(|v| v.0 == DISK)) }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recovery_keys() {
        let k = recovery_key(); assert_eq!(k.len(), 34); assert_ne!(k, recovery_key()); let low = k.to_lowercase().replace('-', " "); assert_eq!(ways(&low), [low.clone(), k.clone()]); assert_eq!(ways(&k), [k.clone()]); assert_eq!(ways(&k.replace('-', "")).last(), Some(&k));
        assert!(is_recovery(&low) && !is_recovery("correct horse battery staple 12"));
        assert_eq!(ways("correct horse battery staple 12"), ["correct horse battery staple 12"]); assert_eq!(volume("/dev/null"), None);
    }
}
