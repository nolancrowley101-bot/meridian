//! Speech to text, on this computer. The speech program and its model come in voice.img. It runs in a closed room that has
//! nothing but that image: no network, no files, no screen. Sound goes in, words come out.
use crate::jo;
use crate::json::J;
use std::io::{Read, Write};
use std::process::{Command, Stdio};

pub const LANGS: [(&str, &str); 19] = [("auto", "Find out by itself"), ("en", "English"), ("es", "Spanish"), ("fr", "French"), ("de", "German"), ("it", "Italian"), ("pt", "Portuguese"), ("nl", "Dutch"), ("pl", "Polish"), ("ru", "Russian"), ("uk", "Ukrainian"), ("tr", "Turkish"), ("ar", "Arabic"), ("hi", "Hindi"), ("zh", "Chinese"), ("ja", "Japanese"), ("ko", "Korean"), ("sv", "Swedish"), ("cs", "Czech")];
fn image() -> String { std::env::var("MERIDIAN_VOICE").unwrap_or_else(|_| "/usr/lib/voice".into()) }
pub fn there() -> bool { std::path::Path::new(&format!("{}/usr/bin/voice", image())).exists() }
/// `pcm`: 16-bit mono, 16000 samples a second.
pub fn text(pcm: &[u8], lang: &str) -> Result<String, String> {
    if !there() { return Err("Speech recognition is missing from this system.".into()); } if loud(pcm) < 60.0 { return Err("Nothing was heard. Check the microphone in Settings, under Sound.".into()); }
    let me = std::env::current_exe().map_err(|e| e.to_string())?; let j = jo! {"sealed": image(), "args": vec![J::from("/usr/bin/voice"), J::from(if LANGS.iter().any(|l| l.0 == lang) { lang } else { "auto" })]};
    let mut k = Command::new(me).arg("agent-room").env_clear().stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).current_dir("/").spawn().map_err(|e| e.to_string())?; let mut i = k.stdin.take().unwrap(); let pcm = pcm.to_vec();
    std::thread::spawn(move || { let _ = i.write_all(format!("{j}\n").as_bytes()).and_then(|_| i.write_all(&pcm)); }); let mut e = k.stderr.take().unwrap(); let err = std::thread::spawn(move || { let mut s = String::new(); let _ = e.by_ref().take(4000).read_to_string(&mut s); let _ = std::io::copy(&mut e, &mut std::io::sink()); s });
    let mut o = String::new(); let _ = k.stdout.take().unwrap().take(100_000).read_to_string(&mut o); let st = k.wait().map_err(|e| e.to_string())?; let err = err.join().unwrap_or_default();
    if !st.success() { return Err(format!("Speech could not be turned into text: {}", err.trim())); } let t = tidy(&o); if t.is_empty() { Err("No words were heard. Try again, a little closer to the microphone.".into()) } else { Ok(t) }
}
/// The model describes sounds in brackets; those are not words.
fn tidy(s: &str) -> String { let mut o = String::new(); let mut d = 0; for c in s.chars() { match c { '[' | '(' | '♪' if c != '♪' => d += 1, ']' | ')' if d > 0 => d -= 1, '♪' => {} _ if d == 0 => o.push(if c == '\n' { ' ' } else { c }), _ => {} } } o.split_whitespace().collect::<Vec<_>>().join(" ") }
/// How loud the loudest tenth of a second is.
fn loud(pcm: &[u8]) -> f64 { pcm.chunks(3200).map(|c| { let n = c.len() / 2; if n == 0 { return 0.0; } (c.chunks_exact(2).map(|b| (i16::from_le_bytes([b[0], b[1]]) as f64).powi(2)).sum::<f64>() / n as f64).sqrt() }).fold(0.0, f64::max) }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn words_only() { assert_eq!(tidy(" [Music] Open the  report\n(coughs) please. ♪"), "Open the report please."); assert_eq!(loud(&[0; 6400]), 0.0); assert!(loud(&[0, 40, 0, 40]) > 10000.0); }
}
