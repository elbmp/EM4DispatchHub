//! Links that open the hub with a host's code. Chats only make web addresses clickable, so a link
//! goes to a page on elbmp.de, and that page opens the hub.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use winreg::RegKey;
use winreg::enums::HKEY_CURRENT_USER;

use crate::adapter::log_error;
use crate::window;

/// The code comes after the "#", so the browser doesn't tell it to the web server.
pub const PAGE: &str = "https://elbmp.de/mitspielen#";
/// The page opens `em4hub://mitspielen/<code>`.
const SCHEME: &str = "em4hub";

/// Tells Windows to open such links with this exe. For this user only, that takes no rights.
pub fn register() {
    // A dev build would take the links away from the installed hub.
    if cfg!(debug_assertions) {
        return;
    }
    let classes = RegKey::predef(HKEY_CURRENT_USER).create_subkey(r"Software\Classes");
    if let Err(e) = classes.and_then(|(classes, _)| enter(&classes, &std::env::current_exe()?)) {
        log_error(&format!("Einladungslinks nicht eingerichtet: {e}"));
    }
}

fn enter(classes: &RegKey, exe: &Path) -> io::Result<()> {
    let command = format!("\"{}\" \"%1\"", exe.display());
    let place = format!(r"{SCHEME}\shell\open\command");
    if classes.open_subkey(&place).and_then(|key| key.get_value::<String, _>("")).is_ok_and(|now| now == command) {
        return Ok(());
    }
    let (scheme, _) = classes.create_subkey(SCHEME)?;
    scheme.set_value("", &"URL:EM4 Dispatch Hub")?;
    scheme.set_value("URL Protocol", &"")?;
    classes.create_subkey(place)?.0.set_value("", &command)
}

/// The link Windows started the hub with.
pub fn from_args(args: &[String]) -> Option<&str> {
    let first = args.first()?;
    let scheme = first.split_once(':')?.0;
    scheme.eq_ignore_ascii_case(SCHEME).then_some(first)
}

fn file() -> PathBuf {
    window::data_dir().join("Einladung.txt")
}

/// Leaves the link to a hub that is already open. False if there is none.
pub fn hand_over(link: &str) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
    // SAFETY: takes a number only. Without it the open hub may not come to the front.
    unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    leave(&file(), link, Duration::from_secs(3))
}

fn leave(file: &Path, link: &str, patience: Duration) -> bool {
    // Moved into place whole, so the other hub never reads half of it.
    let new = file.with_extension("new");
    if file.parent().is_some_and(|dir| fs::create_dir_all(dir).is_err()) || fs::write(&new, link).and_then(|_| fs::rename(&new, file)).is_err() {
        return false;
    }
    let until = Instant::now() + patience;
    while file.exists() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(50));
    }
    fs::remove_file(file).is_err()
}

/// A link that came while this hub was open.
pub fn take() -> Option<String> {
    pick_up(&file())
}

fn pick_up(file: &Path) -> Option<String> {
    let link = fs::read_to_string(file).ok()?;
    fs::remove_file(file).ok().map(|_| link)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_opens_the_link_with_this_exe() {
        let root = RegKey::predef(HKEY_CURRENT_USER);
        let place = format!(r"Software\aublst-invite-test-{}", std::process::id());
        let (classes, _) = root.create_subkey(&place).unwrap();
        let command = || classes.open_subkey(r"em4hub\shell\open\command").unwrap().get_value::<String, _>("").unwrap();
        enter(&classes, Path::new(r"C:\Alte Spiele\Hub.exe")).unwrap();
        enter(&classes, Path::new(r"D:\EM4\Hub.exe")).unwrap();
        let (now, marked) = (command(), classes.open_subkey("em4hub").unwrap().get_value::<String, _>("URL Protocol"));
        root.delete_subkey_all(&place).unwrap();
        assert_eq!(now, r#""D:\EM4\Hub.exe" "%1""#);
        assert!(marked.is_ok());
    }

    #[test]
    fn only_a_link_counts_as_one() {
        let args = |list: &[&str]| list.iter().map(|a| a.to_string()).collect::<Vec<_>>();
        assert_eq!(from_args(&args(&["EM4HUB://mitspielen/ab", "--publish"])), Some("EM4HUB://mitspielen/ab"));
        for other in [&[][..], &["--window", "em4hub://x"], &["https://elbmp.de"], &["--publish"]] {
            assert_eq!(from_args(&args(other)), None);
        }
    }

    #[test]
    fn an_open_hub_takes_the_link_over() {
        let dir = std::env::temp_dir().join(format!("aublst-invite-{}", std::process::id()));
        let file = dir.join("Einladung.txt");
        assert!(!leave(&file, "link", Duration::from_millis(100)), "no hub open");
        assert!(!file.exists(), "or the next start finds an old one");
        let other = file.clone();
        let hub = std::thread::spawn(move || {
            loop {
                if let Some(link) = pick_up(&other) {
                    return link;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        });
        assert!(leave(&file, "link", Duration::from_secs(10)));
        assert_eq!(hub.join().unwrap(), "link");
        fs::remove_dir_all(&dir).unwrap();
    }
}
