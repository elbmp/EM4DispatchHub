//! Replaces the running exe with the one from the latest GitHub release.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use base64::prelude::*;
use serde_json::Value;
use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, KEY_SET_VALUE};

use crate::adapter::{Level, Shared, log_error};
use crate::mods::{Release, sha256_reader};

const LATEST: &str = "https://api.github.com/repos/elbmp/EM4DispatchHub/releases/latest";
const RELEASES: &str = "https://api.github.com/repos/elbmp/EM4DispatchHub/releases?per_page=50";
const CHANGELOG: &str = include_str!("../CHANGELOG.md");
/// Belongs to the secret UPDATE_KEY that release.yml signs with. Without the matching key no hub
/// takes an update any more, so a new one has to go out in a version signed with the old one.
const UPDATE_KEY: &str = include_str!("../assets/update-key.pem");
/// The version that didn't start here. It isn't tried again, the next one is.
const REG_FAILED: &str = "FailedUpdate";
/// Windows errors for a file the virus scanner blocks or has removed.
const VIRUS: [i32; 2] = [225, 226];
pub const EXE_NAME: &str = "EM4DispatchHub.exe";
/// Names the hub had before; a self-update keeps the file name, so the new version renames itself.
const OLD_NAMES: [&str; 5] = ["EMLstHub.exe", "AUBPlusHub.exe", "AUBLstHub.exe", "AUBLstAdapter.exe", "emlst-adapter.exe"];

#[derive(Clone)]
pub struct Ready {
    pub version: String,
    pub file: PathBuf,
}

fn version(tag: &str) -> Option<Vec<u32>> {
    tag.trim_start_matches('v').split('.').map(|part| part.parse().ok()).collect()
}

pub fn newer(tag: &str, current: &str) -> bool {
    matches!((version(tag), version(current)), (Some(tag), Some(current)) if tag > current)
}

/// Runs at startup and every 15 minutes: tidies up after the last update, then downloads a newer
/// release next to the exe. Failures only go to error.log, offline is normal.
pub fn fetch(shared: &Mutex<Shared>) -> Option<Ready> {
    let exe = std::env::current_exe().ok()?;
    if remove_old(&exe) {
        let text = format!("Auf Version {} aktualisiert", env!("CARGO_PKG_VERSION"));
        shared.lock().unwrap().push(Level::Good, text);
    }
    // A dev build would swap itself for the release.
    if cfg!(debug_assertions) {
        return None;
    }
    download(&exe, shared).map_err(|e| log_error(&format!("Update: {e}"))).ok().flatten()
}

fn download(exe: &Path, shared: &Mutex<Shared>) -> Result<Option<Ready>, String> {
    let http: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(300))).build().into();
    let release: Value = http
        .get(LATEST)
        .header("User-Agent", "EM4DispatchHub")
        .header("Accept", "application/vnd.github+json")
        .call()
        .and_then(|mut res| res.body_mut().read_json())
        .map_err(|e| format!("{LATEST}: {e}"))?;
    let tag = release["tag_name"].as_str().unwrap_or_default();
    let version = tag.trim_start_matches('v').to_string();
    if !newer(tag, env!("CARGO_PKG_VERSION")) || crate::read_setting(REG_FAILED, "") == version {
        return Ok(None);
    }
    let asset = |name: &str| release["assets"].as_array()?.iter().find(|a| a["name"] == name);
    let get = |asset: &Value| {
        let url = asset["browser_download_url"].as_str().ok_or("Datei ohne Download-Link")?;
        http.get(url).header("User-Agent", "EM4DispatchHub").call().map(|res| res.into_body()).map_err(|e| format!("{url}: {e}"))
    };
    let program = asset(EXE_NAME).ok_or(format!("Release {tag} hat keine Exe"))?;
    let signature = asset(&format!("{EXE_NAME}.sig")).ok_or(format!("Release {tag} hat keine Signatur"))?;
    shared.lock().unwrap().push(Level::Info, format!("Version {version} gefunden, wird geladen"));

    let file = exe.with_extension("new");
    let checked = (|| {
        let signature = get(signature)?.read_to_string().map_err(|e| format!("Signatur: {e}"))?;
        let mut body = get(program)?.into_reader();
        // Read back from the disk, so a virus scanner speaks up before the exe takes the hub's place.
        let sha256 = fs::File::create(&file)
            .and_then(|mut out| io::copy(&mut body, &mut out))
            .and_then(|_| sha256_reader(fs::File::open(&file)?))
            .map_err(|e| {
                if e.raw_os_error().is_some_and(|code| VIRUS.contains(&code)) {
                    crate::write_setting(REG_FAILED, &version);
                }
                format!("{}: {e}", file.display())
            })?;
        verify(&version, &sha256, program["digest"].as_str(), &signature, &public_key(UPDATE_KEY))
    })();
    if let Err(e) = checked {
        let _ = fs::remove_file(&file);
        shared.lock().unwrap().push(Level::Warn, format!("Update auf {version} nicht geladen, Version {} läuft weiter", env!("CARGO_PKG_VERSION")));
        return Err(e);
    }
    Ok(Some(Ready { version, file }))
}

/// `digest` is what GitHub says about the file and only tells a broken download apart. What counts
/// is the signature. It names the version too, so an old exe can't come back as a new one.
fn verify(version: &str, sha256: &str, digest: Option<&str>, signature: &str, key: &[u8]) -> Result<(), String> {
    if digest.and_then(|d| d.strip_prefix("sha256:")).is_some_and(|d| d != sha256) {
        return Err("Download unvollständig oder beschädigt".into());
    }
    let signature = BASE64_STANDARD.decode(signature.trim()).unwrap_or_default();
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key)
        .verify(format!("EM4DispatchHub {version} {sha256}").as_bytes(), &signature)
        .map_err(|_| "Signatur passt nicht zur Datei".into())
}

/// The key is the last 32 bytes of what a PEM file holds for Ed25519.
fn public_key(pem: &str) -> Vec<u8> {
    let body: String = pem.lines().filter(|l| !l.starts_with("---")).map(str::trim).collect();
    let der = BASE64_STANDARD.decode(body).unwrap_or_default();
    der[der.len().saturating_sub(32)..].to_vec()
}

/// The previous exe stays locked until its process ends, and that watches this one for
/// `TRIAL` first.
fn remove_old(exe: &Path) -> bool {
    let _ = fs::remove_file(exe.with_extension("older"));
    let old = exe.with_extension("old");
    for _ in 0..60 {
        match fs::remove_file(&old) {
            Ok(()) => return true,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return false,
            Err(_) => std::thread::sleep(Duration::from_millis(250)),
        }
    }
    false
}

/// The hub's last releases for the news page, newest first. The first ones have no notes.
pub fn history() -> Result<Vec<Release>, String> {
    let http: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(15))).build().into();
    let list: Value = http
        .get(RELEASES)
        .header("User-Agent", "EM4DispatchHub")
        .header("Accept", "application/vnd.github+json")
        .call()
        .and_then(|mut res| res.body_mut().read_json())
        .map_err(|e| format!("{RELEASES}: {e}"))?;
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    Ok(list
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| r["draft"] != true && r["prerelease"] != true)
        .map(|r| {
            let version = text(&r["tag_name"]).trim_start_matches('v').to_string();
            let notes = section(CHANGELOG, &version).unwrap_or_else(|| changelog(r["body"].as_str().unwrap_or_default()));
            Release { version, notes, published_at: text(&r["published_at"]), from: String::new() }
        })
        .filter(|r| !r.notes.is_empty())
        .collect())
}

/// What CHANGELOG.md says about a version. Releases up to 2.12.0 list their commits on
/// GitHub, so the file goes before the release's own text.
fn section(changelog: &str, version: &str) -> Option<String> {
    let mut lines = changelog.lines().skip_while(|l| l.strip_prefix("## ") != Some(version));
    lines.next()?;
    let text: Vec<&str> = lines.take_while(|l| !l.starts_with("## ")).collect();
    Some(text.join("\n").trim().to_string())
}

/// release.yml puts the changelog above the download check, which is no news.
fn changelog(body: &str) -> String {
    body.split("## Download prüfen").next().unwrap_or_default().trim().to_string()
}

/// Windows lets a running exe be renamed but not overwritten, so it moves aside first.
fn swap(exe: &Path, new: &Path) -> io::Result<()> {
    let old = exe.with_extension("old");
    let older = exe.with_extension("older");
    let _ = fs::remove_file(&older);
    // A dispatch window left open since the last update still runs from it. It can't be
    // deleted then, but renamed.
    // shortcut: room for one such leftover, count up once windows outlive two updates.
    if fs::remove_file(&old).is_err() && old.exists() {
        fs::rename(&old, &older)?;
    }
    fs::rename(exe, &old)?;
    fs::rename(new, exe).inspect_err(|_| {
        let _ = fs::rename(&old, exe);
    })
}

/// Under an old name: renames the exe to EXE_NAME and starts it there, true when the caller
/// should exit. Windows keeps reporting the old path to a renamed running exe, hence the restart.
pub fn take_new_name() -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    if cfg!(debug_assertions) {
        return false;
    }
    let Some(new) = renamed(&exe) else { return false };
    // The previous version's leftover moves along, so the restarted hub still cleans it up.
    let _ = fs::rename(exe.with_extension("old"), new.with_extension("old"));
    if fs::rename(&exe, &new).is_err() {
        return false;
    }
    let started = std::process::Command::new(&new).args(std::env::args_os().skip(1)).spawn().is_ok();
    if !started {
        let _ = fs::rename(&new, &exe);
    }
    started
}

/// Windows remembers what an exe calls itself by its path and doesn't look again after an update, so
/// the firewall and browsers went on asking about "aublst-adapter".
pub fn forget_shown_name() {
    let names = r"Software\Classes\Local Settings\Software\Microsoft\Windows\Shell\MuiCache";
    let names = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(names, KEY_SET_VALUE);
    if let (Ok(names), Ok(exe)) = (names, std::env::current_exe()) {
        let _ = names.delete_value(format!("{}.FriendlyAppName", exe.display()));
    }
}

/// Where an exe under an old name should go: beside it, unless something already sits there.
fn renamed(exe: &Path) -> Option<PathBuf> {
    let name = exe.file_name()?.to_str()?;
    let new = exe.with_file_name(EXE_NAME);
    (OLD_NAMES.iter().any(|old| old.eq_ignore_ascii_case(name)) && !new.exists()).then_some(new)
}

/// How long the new hub has to stay up before this one leaves.
const TRIAL: Duration = Duration::from_secs(5);

/// Puts the new exe in place and starts it; the caller exits right after. If it doesn't come up,
/// this version goes back in its place and the hub runs on.
pub fn install(ready: &Ready) -> io::Result<()> {
    let exe = std::env::current_exe()?;
    swap(&exe, &ready.file)?;
    start(&exe, &[], TRIAL).inspect_err(|_| {
        crate::write_setting(REG_FAILED, &ready.version);
        if let Err(e) = undo(&exe) {
            log_error(&format!("Vorherige Version nicht zurückgeholt: {e}"));
        }
    })
}

/// An exit without an error is fine: someone closed the hub, or it went on under its new name.
fn start(exe: &Path, args: &[&str], trial: Duration) -> io::Result<()> {
    let mut hub = std::process::Command::new(exe).args(args).spawn()?;
    let until = Instant::now() + trial;
    while Instant::now() < until {
        match hub.try_wait()? {
            Some(status) if status.success() => return Ok(()),
            Some(status) => return Err(io::Error::other(format!("beendet sich gleich wieder ({status})"))),
            None => std::thread::sleep(Duration::from_millis(100)),
        }
    }
    Ok(())
}

/// The virus scanner may have taken the new exe already.
fn undo(exe: &Path) -> io::Result<()> {
    let _ = fs::remove_file(exe);
    fs::rename(exe.with_extension("old"), exe)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_higher_version_counts_as_newer() {
        assert!(newer("v1.4.0", "1.3.0"));
        assert!(newer("v1.10.0", "1.9.2"));
        assert!(newer("v2.0", "1.9.9"));
        assert!(!newer("v1.3.0", "1.3.0"));
        assert!(!newer("v1.2.9", "1.3.0"));
        assert!(!newer("v1.4.0-beta", "1.3.0"));
        assert!(!newer("", "1.3.0"));
    }

    #[test]
    fn changelog_stops_at_the_download_check() {
        let body = "- Show the news\r\n- Fix the rail\r\n\r\n## Download prüfen\r\n\r\nSHA-256: `abc`";
        assert_eq!(changelog(body), "- Show the news\r\n- Fix the rail");
        assert_eq!(changelog("## Download prüfen\n\nSHA-256: `abc`"), "");
        assert_eq!(changelog(""), "");
    }

    /// The release workflow runs the tests first, so a version without an entry never goes out.
    #[test]
    fn the_changelog_covers_this_version() {
        assert!(section(CHANGELOG, env!("CARGO_PKG_VERSION")).is_some_and(|s| s.contains("- ")));
        let text = "# Titel\r\n\r\n## 2.1.0\r\n\r\n### Neu\r\n- A\r\n\r\n## 2.0.0\r\n- B";
        assert_eq!(section(text, "2.1.0").unwrap(), "### Neu\n- A");
        assert_eq!(section(text, "2.0.0").unwrap(), "- B");
        assert_eq!(section(text, "2.1"), None);
    }

    #[test]
    fn only_a_signed_exe_of_that_version_passes() {
        // Made with openssl, as in release.yml.
        const KEY: &str = "-----BEGIN PUBLIC KEY-----\r\nMCowBQYDK2VwAyEAih0G23wr7tsZyXgaCgzARQIfR0KHWimg18T8I4tmhUQ=\r\n-----END PUBLIC KEY-----\r\n";
        const SIGNATURE: &str = "ZFqFY6mE9ytkxnlGJKFSoccx0OkM08Gc56lrQfgrvbuUhao9bCGtZCvrMvcNaKqtQhwfEyLyFRY20/n5rMEdBQ==";
        const SHA256: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let key = public_key(KEY);
        let digest = format!("sha256:{SHA256}");
        assert_eq!(verify("9.0.0", SHA256, Some(&digest), SIGNATURE, &key), Ok(()));
        assert_eq!(verify("9.0.0", SHA256, None, SIGNATURE, &key), Ok(()));
        assert!(verify("9.0.0", SHA256, Some("sha256:00"), SIGNATURE, &key).unwrap_err().contains("beschädigt"));
        assert!(verify("9.0.1", SHA256, Some(&digest), SIGNATURE, &key).is_err(), "an old exe under a new number");
        assert!(verify("9.0.0", &SHA256.replace('a', "b"), None, SIGNATURE, &key).is_err());
        assert!(verify("9.0.0", SHA256, Some(&digest), "", &key).is_err());
        assert!(verify("9.0.0", SHA256, Some(&digest), SIGNATURE, &public_key("")).is_err());
        assert_eq!(public_key(UPDATE_KEY).len(), 32);
    }

    #[test]
    #[cfg(windows)]
    fn a_hub_that_does_not_come_up_gives_way_to_the_old_one() {
        let dir = std::env::temp_dir().join("aublst-adapter-undo-test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let (exe, new) = (dir.join("Hub.exe"), dir.join("Hub.new"));
        let trial = Duration::from_secs(2);
        let run = |args: &[&str]| start(Path::new(r"C:\Windows\System32\cmd.exe"), args, trial);
        assert!(run(&["/c", "exit 0"]).is_ok());
        assert!(run(&["/c", "exit 3"]).is_err());
        assert!(run(&["/c", "ping -n 5 127.0.0.1 >nul & exit 3"]).is_ok(), "still up after the trial");

        fs::write(&exe, "old").unwrap();
        fs::write(&new, "no program").unwrap();
        swap(&exe, &new).unwrap();
        assert!(start(&exe, &[], trial).is_err());
        undo(&exe).unwrap();
        assert_eq!(fs::read_to_string(&exe).unwrap(), "old");
        assert!(!exe.with_extension("old").exists());

        // The virus scanner was faster.
        fs::write(&new, "no program").unwrap();
        swap(&exe, &new).unwrap();
        fs::remove_file(&exe).unwrap();
        undo(&exe).unwrap();
        assert_eq!(fs::read_to_string(&exe).unwrap(), "old");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    #[cfg(windows)]
    fn an_exe_still_running_from_the_last_update_does_not_stop_the_next() {
        let dir = std::env::temp_dir().join("aublst-adapter-running-test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let (exe, new) = (dir.join("Hub.exe"), dir.join("Hub.new"));
        fs::copy(r"C:\Windows\System32\PING.EXE", &exe).unwrap();
        let mut window = std::process::Command::new(&exe).args(["-n", "60", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        fs::write(&new, "1").unwrap();
        let first = swap(&exe, &new);
        let locked = fs::remove_file(exe.with_extension("old")).is_err();
        fs::write(&new, "2").unwrap();
        let second = swap(&exe, &new);
        let _ = window.kill();
        let _ = window.wait();
        assert!(first.is_ok() && locked, "the window must hold its exe for this test to mean anything");
        second.unwrap();
        assert_eq!(fs::read_to_string(&exe).unwrap(), "2");
        assert!(remove_old(&exe));
        assert!(!exe.with_extension("older").exists());
    }

    #[test]
    fn swap_moves_the_running_exe_aside() {
        let dir = std::env::temp_dir().join("aublst-adapter-update-test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let (exe, new) = (dir.join("AUBLstAdapter.exe"), dir.join("AUBLstAdapter.new"));
        fs::write(&exe, "old").unwrap();
        fs::write(&new, "new").unwrap();
        swap(&exe, &new).unwrap();
        assert_eq!(fs::read_to_string(&exe).unwrap(), "new");
        assert_eq!(fs::read_to_string(exe.with_extension("old")).unwrap(), "old");
        assert!(!new.exists());
        assert!(remove_old(&exe));
        assert!(!remove_old(&exe));

        // Without a downloaded file the current exe must stay where it is.
        assert!(swap(&exe, &new).is_err());
        assert_eq!(fs::read_to_string(&exe).unwrap(), "new");

        assert_eq!(renamed(&exe), Some(dir.join(EXE_NAME)));
        for old in ["EMLstHub.exe", "AUBPlusHub.exe", "aublsthub.exe", "emlst-adapter.exe"] {
            assert_eq!(renamed(&dir.join(old)), Some(dir.join(EXE_NAME)));
        }
        assert_eq!(renamed(&dir.join("Mein Hub.exe")), None);
        fs::write(dir.join(EXE_NAME), "").unwrap();
        assert_eq!(renamed(&exe), None, "a hub already under the new name stays untouched");
        fs::remove_dir_all(&dir).unwrap();
    }
}
