//! The hub's settings, in a file beside its browser data. Secrets are not among them, see cred.rs.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::{Map, Value};
use winreg::RegKey;
use winreg::enums::HKEY_CURRENT_USER;

use crate::adapter::log_error;
use crate::window;

/// Up to 2.16.8 the settings were here, under the same names as in the C# adapter.
const REG_KEY: &str = r"Software\EMLst";
/// AUBMP's own EmLst.exe keeps its config here. The hub used to write it too, which pointed
/// EmLst at the submod's config, so it is only read to take over a player's old choice.
const EMLST_CONFIG: &str = "SelectedConfigPath";
/// Not the hub's, or a secret it no longer uses.
const LEFT_BEHIND: [&str; 2] = [EMLST_CONFIG, "PublishWebhook"];

fn file() -> PathBuf {
    window::data_dir().join("Einstellungen.json")
}

/// Without a readable file the old values count, so nobody has to set up the hub again.
fn load(file: &Path, old: impl FnOnce() -> Map<String, Value>) -> Map<String, Value> {
    fs::read(file).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_else(old)
}

/// Moved into place whole: a crash halfway must not cost all settings.
fn save(file: &Path, settings: &Map<String, Value>) -> io::Result<()> {
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir)?;
    }
    let new = file.with_extension("new");
    fs::write(&new, serde_json::to_vec_pretty(settings)?)?;
    fs::rename(&new, file)
}

/// The registry keeps its values, so an older hub still finds them.
fn from_registry() -> Map<String, Value> {
    let Ok(key) = RegKey::predef(HKEY_CURRENT_USER).open_subkey(REG_KEY) else { return Map::new() };
    let names = key.enum_values().flatten().map(|(name, _)| name).filter(|name| !LEFT_BEHIND.contains(&name.as_str()));
    names.filter_map(|name| Some((name.clone(), key.get_value::<String, _>(&name).ok()?.into()))).collect()
}

/// Once at startup, so that the registry is out of it from then on.
pub fn move_in() {
    let file = file();
    if !file.exists()
        && let Err(e) = save(&file, &from_registry())
    {
        log_error(&format!("Einstellungen nicht übernommen: {e}"));
    }
}

pub fn read_setting(name: &str, default: &str) -> String {
    let settings = load(&file(), from_registry);
    settings.get(name).and_then(Value::as_str).filter(|v| !v.is_empty()).unwrap_or(default).to_string()
}

pub fn write_setting(name: &str, value: &str) {
    static WRITING: Mutex<()> = Mutex::new(());
    let _one_at_a_time = WRITING.lock();
    let file = file();
    let mut settings = load(&file, from_registry);
    settings.insert(name.into(), value.into());
    if let Err(e) = save(&file, &settings) {
        log_error(&format!("Einstellung {name} nicht gespeichert: {e}"));
    }
}

pub fn emlst_config() -> Option<String> {
    let key = RegKey::predef(HKEY_CURRENT_USER).open_subkey(REG_KEY).ok()?;
    key.get_value::<String, _>(EMLST_CONFIG).ok().filter(|v| !v.is_empty())
}

pub fn set_emlst_config(path: &str) {
    let result = RegKey::predef(HKEY_CURRENT_USER).create_subkey(REG_KEY).and_then(|(key, _)| key.set_value(EMLST_CONFIG, &path.to_string()));
    if let Err(e) = result {
        log_error(&format!("Einstellung {EMLST_CONFIG} nicht gespeichert: {e}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_come_from_the_file_and_before_it_from_the_registry() {
        let dir = std::env::temp_dir().join(format!("aublst-settings-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let file = dir.join("EM4 Dispatch Hub").join("Einstellungen.json");
        let old = || Map::from_iter([("SelectedFolderPath".to_string(), Value::from(r"G:\Spiele\EM4"))]);

        let mut settings = load(&file, old);
        assert_eq!(settings["SelectedFolderPath"], r"G:\Spiele\EM4");
        settings.insert("ModAccessCodes".into(), "a\nb ü".into());
        save(&file, &settings).unwrap();
        settings.insert("NarrowRail".into(), "1".into());
        save(&file, &settings).unwrap();
        assert_eq!(load(&file, || panic!("the file is there")), settings);
        assert!(!file.with_extension("new").exists());

        fs::write(&file, "{\"Sel").unwrap();
        assert_eq!(load(&file, old), old(), "a broken file");
        fs::remove_dir_all(&dir).unwrap();
    }
}
