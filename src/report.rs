//! "Problem melden": one text file with what one asks a player for first. It ends up on Discord,
//! so nothing in it may name the player or open a session.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use winreg::RegKey;
use winreg::enums::HKEY_LOCAL_MACHINE;

use crate::{adapter, window};

/// The end of each log: Discord takes files up to 10 MB.
const TAIL: usize = 1024 * 1024;

pub struct Report {
    /// Name and value, one per line at the top.
    pub facts: Vec<(&'static str, String)>,
    /// Heading and text.
    pub logs: Vec<(&'static str, Vec<u8>)>,
    /// Names and codes that must not go out.
    pub secrets: Vec<String>,
}

fn is_word(c: Option<char>) -> bool {
    c.is_some_and(char::is_alphanumeric)
}

/// Only whole words: a player called "Tor" must not cut up "Motor".
fn hide(text: &str, secret: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find(secret) {
        let (before, after) = (&rest[..at], &rest[at + secret.len()..]);
        out.push_str(before);
        let inside = is_word(before.chars().next_back().or(out.chars().next_back())) || is_word(after.chars().next());
        out.push_str(if inside { secret } else { "<entfernt>" });
        rest = after;
    }
    out + rest
}

impl Report {
    pub fn text(&self) -> String {
        let mut secrets: Vec<&str> = self.secrets.iter().map(|s| s.trim()).filter(|s| s.chars().count() > 2).collect();
        // A name that holds another one first.
        secrets.sort_by_key(|s| std::cmp::Reverse(s.len()));
        let clean = |text: &str| secrets.iter().fold(adapter::scrub(text), |text, secret| hide(&text, secret));
        let mut out = String::from("Problembericht vom EM4 Companion\r\nOhne Spielernamen, IP-Adressen und Codes. Schau trotzdem kurz drüber, bevor du ihn verschickst.\r\n\r\n");
        for (name, value) in &self.facts {
            out += &format!("{name}: {}\r\n", clean(value));
        }
        for (name, log) in &self.logs {
            out += &format!("\r\n===== {name} =====\r\n");
            let log = adapter::log_to_share(log, TAIL);
            if log.is_empty() {
                out += "(leer)\r\n";
            }
            for line in log.lines() {
                out += &secrets.iter().fold(line.to_string(), |text, secret| hide(&text, secret));
                out += "\r\n";
            }
        }
        out
    }

    /// Replaces the last one, they would only pile up.
    pub fn save(&self) -> Result<PathBuf, String> {
        let file = window::data_dir().join("Problembericht.txt");
        // With a mark at the start every editor reads the umlauts right.
        let text = format!("\u{feff}{}", self.text());
        fs::create_dir_all(window::data_dir()).and_then(|()| fs::write(&file, text)).map_err(|e| format!("Problembericht nicht gespeichert: {e}"))?;
        Ok(file)
    }
}

/// The end of a file, empty if there is none.
pub fn tail(file: &Path) -> Vec<u8> {
    use std::io::{Seek, SeekFrom};
    let read = || {
        let mut file = fs::File::open(file)?;
        let from = file.metadata()?.len().saturating_sub(TAIL as u64 + 4096);
        file.seek(SeekFrom::Start(from))?;
        let mut text = Vec::new();
        file.read_to_end(&mut text).map(|_| text)
    };
    read().unwrap_or_default()
}

/// "Windows 11 Pro, Build 26300"
pub fn windows() -> String {
    let key = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
    let value = |name: &str| key.as_ref().ok().and_then(|k| k.get_value::<String, _>(name).ok());
    let build = value("CurrentBuildNumber").unwrap_or_default();
    let name = value("ProductName").unwrap_or_else(|| "Windows".into());
    // Windows 11 still calls itself 10 there.
    let name = if build.parse::<u32>().is_ok_and(|b| b >= 22000) { name.replace("Windows 10", "Windows 11") } else { name };
    format!("{name}, Build {build}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_names_nobody_and_opens_nothing() {
        let log = "start C:\\Users\\Erika Muster\\EM4\nadvertising game info: players=Tor,Anna\nMotor an, Tor tritt bei (192.168.178.20)\nneuer Code: K7QX2M\nTor\n";
        let report = Report {
            facts: vec![("Spielordner", r"C:\Users\Erika Muster\Spiele\EM4".into()), ("Mod", "Elbstadt 0.7.2".into())],
            logs: vec![("logfile.txt", log.as_bytes().to_vec()), ("error.log", Vec::new())],
            secrets: vec!["Tor".into(), "K7QX2M".into(), " ".into(), "an".into()],
        };
        let text = report.text();
        for gone in ["Erika", "Anna", "192.168", "K7QX2M", " Tor ", "\nTor"] {
            assert!(!text.contains(gone), "{gone}: {text}");
        }
        assert!(text.contains("Motor an, <entfernt> tritt bei (<IP>)") && text.contains("Mod: Elbstadt 0.7.2") && text.contains("(leer)"), "{text}");
        assert!(windows().starts_with("Windows "));
    }

    #[test]
    fn a_long_log_keeps_its_end() {
        let file = std::env::temp_dir().join(format!("aublst-report-{}.txt", std::process::id()));
        fs::write(&file, format!("{}last\n", "0123456789 line\n".repeat(200_000))).unwrap();
        let report = Report { facts: Vec::new(), logs: vec![("logfile.txt", tail(&file))], secrets: Vec::new() };
        fs::remove_file(&file).unwrap();
        let text = report.text();
        assert!(text.ends_with("line\r\nlast\r\n") && text.len() < TAIL * 5 / 4, "{}", text.len());
        assert!(tail(&file).is_empty());
    }
}
