//! Starts the game, sets its compatibility mode and takes the frame off its window.

use std::io;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GWL_STYLE, GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindowVisible, SWP_FRAMECHANGED,
    SWP_NOACTIVATE, SWP_NOZORDER, SetWindowLongW, SetWindowPos, WS_CAPTION, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_SYSMENU, WS_THICKFRAME,
};
use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

use crate::settings::{read_setting, write_setting};

/// What the XP mode gives EM4, without the administrator rights it asks for. Players have it in
/// their registry: under another text the hub no longer knows its entry and can't take it back.
const XP_WITHOUT_ADMIN: &str = "HIGHDPIAWARE WINSRV03SP1 WINXPSP3VERSIONLIE DXMAXIMIZEDWINDOWEDMODE FIXDISPLAYCHANGEREFRESHRATE";
/// The compatibility settings Windows stores for an exe, named by its full path.
const LAYERS: &str = r"Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers";
/// Those of them that make Windows ask for administrator rights.
const ASKING: [&str; 5] = ["WIN95", "WIN98", "WINXPSP2", "WINXPSP3", "RUNASADMIN"];
const ELEVATION_REQUIRED: i32 = 740;
/// The smallest screen EM4 has is 1024 wide, its message boxes stay as they are.
const GAME_WIDTH: i32 = 1000;

/// EMERGENCY 4 Deluxe.
const STEAM_APP: &str = "757210";

/// Starts `folder`, a mod, without administrator rights if the game folder allows it, else Windows asks for them.
/// Steam counts only the time of a game it started: the 4 GB patch takes Steam's own part out of the exe.
/// True if Steam starts it, which takes a while.
pub fn start(exe: &Path, folder: &str, dir: &Path) -> io::Result<bool> {
    // The folder is quoted only where needed, the game parses its command line itself.
    let args = if folder.contains(' ') { format!("-mod \"{folder}\"") } else { format!("-mod {folder}") };
    // Steam can't set the XP mode's administrator rights aside, started there Windows would ask each time.
    let asks = matches!(compat(exe), Compat::Asks | Compat::AsksAllUsers);
    // Steam itself adds the "-game".
    let steam = running_steam().filter(|_| !asks && steam_starts(exe));
    let direct = format!("-game {args}");
    let Some(steam) = steam else { return start_directly(exe, &direct, dir).map(|()| false) };
    let (exe, dir) = (exe.to_path_buf(), dir.to_path_buf());
    // In a thread: on some computers another program holds up every start of a steam.exe for 15 seconds.
    std::thread::spawn(move || {
        if Command::new(steam).raw_arg(format!("-applaunch {STEAM_APP} {args}")).spawn().is_err()
            && let Err(e) = start_directly(&exe, &direct, &dir)
        {
            crate::adapter::log_error(&format!("{} lässt sich nicht starten: {e}", exe.display()));
        }
    });
    Ok(true)
}

/// Where Steam's exe is, if it runs and somebody is signed in.
fn running_steam() -> Option<PathBuf> {
    let key = RegKey::predef(HKEY_CURRENT_USER).open_subkey(r"Software\Valve\Steam").ok()?;
    let user: u32 = key.open_subkey("ActiveProcess").and_then(|k| k.get_value("ActiveUser")).ok()?;
    let exe: String = key.get_value("SteamExe").ok()?;
    (user != 0).then(|| PathBuf::from(exe))
}

/// Whether Steam's installation is the one in this folder. Players also keep copies and the retail version.
fn steam_starts(exe: &Path) -> bool {
    let library = exe.ancestors().nth(3).filter(|dir| dir.join(format!("appmanifest_{STEAM_APP}.acf")).is_file());
    library.is_some() && exe.file_name().is_some_and(|name| name.eq_ignore_ascii_case("Em4.exe"))
}

fn start_directly(exe: &Path, args: &str, dir: &Path) -> io::Result<()> {
    let run = |layer: Option<&str>| {
        let mut command = Command::new(exe);
        command.raw_arg(args).current_dir(dir);
        if let Some(layer) = layer {
            command.env("__COMPAT_LAYER", layer);
        }
        command.spawn().map(drop)
    };
    let refused = |r: &io::Result<()>| matches!(r, Err(e) if e.raw_os_error() == Some(ELEVATION_REQUIRED));
    let mut result = run(None);
    if refused(&result) && writable(dir) {
        // The "!" sets aside what Windows has stored for the exe.
        result = run(Some(&format!("! {XP_WITHOUT_ADMIN}")));
    }
    if refused(&result) {
        return crate::shell_run(&exe.display().to_string(), args, &dir.display().to_string());
    }
    result
}

/// In "C:\Program Files" Windows would put the game's files elsewhere, where the hub doesn't find them.
pub fn writable(dir: &Path) -> bool {
    let probe = dir.join(format!("em4dispatchhub-{}.tmp", std::process::id()));
    let ok = std::fs::write(&probe, b"").is_ok();
    let _ = std::fs::remove_file(&probe);
    ok
}

/// How the game starts outside the hub, from Steam or a shortcut.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Compat {
    WithoutAdmin,
    Asks,
    /// Asks because of a setting for all users, which only an administrator can change.
    AsksAllUsers,
    NoXp,
}

pub fn compat(exe: &Path) -> Compat {
    let stored = |root| RegKey::predef(root).open_subkey(LAYERS).ok().and_then(|key| layers(&key, exe));
    compat_of(stored(HKEY_CURRENT_USER).as_deref(), stored(HKEY_LOCAL_MACHINE).as_deref())
}

fn compat_of(user: Option<&str>, all_users: Option<&str>) -> Compat {
    let asks = |value: Option<&str>| value.is_some_and(|v| v.split_whitespace().any(|layer| ASKING.contains(&layer)));
    if asks(all_users) {
        Compat::AsksAllUsers
    } else if user == Some(&entry()) {
        Compat::WithoutAdmin
    } else if asks(user) {
        Compat::Asks
    } else {
        Compat::NoXp
    }
}

fn entry() -> String {
    format!("~ {XP_WITHOUT_ADMIN}")
}

/// Steam gives its own folder with forward slashes, Windows looks the exe up with backslashes.
fn value_name(exe: &Path) -> PathBuf {
    std::path::absolute(exe).unwrap_or_else(|_| exe.into())
}

fn layers(key: &RegKey, exe: &Path) -> Option<String> {
    key.get_value(value_name(exe)).ok()
}

/// Stores the XP mode without administrator rights for the exe, or puts back what was there before.
pub fn set_compat(exe: &Path, on: bool) -> io::Result<()> {
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(LAYERS)?;
    let setting = format!("CompatBefore {}", value_name(exe).display().to_string().to_lowercase());
    if !on {
        return restore(&key, exe, &read_setting(&setting, ""));
    }
    let before = layers(&key, exe).unwrap_or_default();
    if before == entry() {
        return Ok(());
    }
    write_setting(&setting, &before);
    if read_setting(&setting, "") != before {
        return Err(io::Error::other("die bisherige Einstellung ließ sich nicht sichern"));
    }
    key.set_value(value_name(exe), &entry())
}

/// Leaves an entry alone that someone has changed in Windows since.
fn restore(key: &RegKey, exe: &Path, before: &str) -> io::Result<()> {
    if layers(key, exe) != Some(entry()) {
        Ok(())
    } else if before.is_empty() {
        key.delete_value(value_name(exe))
    } else {
        key.set_value(value_name(exe), &before)
    }
}

/// Whether the windowed game is to fill its screen without a frame.
pub static FRAMELESS: AtomicBool = AtomicBool::new(false);

/// In a thread of its own, a minimized hub no longer draws. Again and again, because the game
/// may bring the frame back.
pub fn keep_frameless() {
    std::thread::spawn(|| {
        loop {
            std::thread::sleep(Duration::from_secs(1));
            if FRAMELESS.load(Ordering::Relaxed) && let Some(pids) = crate::adapter::game_pids() && !pids.is_empty() {
                let pids = pids.as_slice();
                // SAFETY: the callback only runs during the call, so the slice behind the pointer is alive.
                unsafe { EnumWindows(Some(strip), &raw const pids as LPARAM) };
            }
        }
    });
}

unsafe extern "system" fn strip(window: HWND, pids: LPARAM) -> i32 {
    // SAFETY: `pids` comes from keep_frameless(), the rest are plain Win32 calls on a window that may be gone, which they report.
    unsafe {
        let pids = *(pids as *const &[u32]);
        let mut pid = 0;
        GetWindowThreadProcessId(window, &mut pid);
        let style = GetWindowLongW(window, GWL_STYLE) as u32;
        if !pids.contains(&pid) || IsWindowVisible(window) == 0 || IsIconic(window) != 0 || style & WS_CAPTION != WS_CAPTION {
            return 1;
        }
        let mut now = RECT::default();
        let mut screen = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetWindowRect(window, &mut now) == 0
            || now.right - now.left < GAME_WIDTH
            || GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), &mut screen) == 0
        {
            return 1;
        }
        let frame = WS_CAPTION | WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_SYSMENU;
        SetWindowLongW(window, GWL_STYLE, (style & !frame) as i32);
        let RECT { left, top, right, bottom } = screen.rcMonitor;
        SetWindowPos(window, std::ptr::null_mut(), left, top, right - left, bottom - top, SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
        1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_write_check_leaves_nothing_behind() {
        let dir = std::env::temp_dir().join("em4dispatchhub-game-test");
        std::fs::create_dir_all(&dir).unwrap();
        assert!(writable(&dir));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        std::fs::remove_dir(&dir).unwrap();
        assert!(!writable(&dir), "a folder that isn't there can't be written to");
    }

    #[test]
    fn the_compat_state_follows_what_windows_has_stored() {
        let ours = entry();
        assert_eq!(compat_of(None, None), Compat::NoXp);
        assert_eq!(compat_of(Some("~ HIGHDPIAWARE"), None), Compat::NoXp);
        assert_eq!(compat_of(Some("~ HIGHDPIAWARE WINXPSP3"), None), Compat::Asks);
        assert_eq!(compat_of(Some("RUNASADMIN"), None), Compat::Asks);
        assert_eq!(compat_of(Some(&ours), None), Compat::WithoutAdmin, "WINXPSP3VERSIONLIE doesn't ask");
        assert_eq!(compat_of(Some(&ours), Some("~ WINXPSP3")), Compat::AsksAllUsers);
    }

    #[test]
    fn steam_starts_only_its_own_installation() {
        let dir = std::env::temp_dir().join(format!("em4dispatchhub-steam-{}", std::process::id()));
        let game = dir.join(r"steamapps\common\EMERGENCY 4 Deluxe");
        std::fs::create_dir_all(&game).unwrap();
        assert!(!steam_starts(&game.join("Em4.exe")), "a copy in a folder Steam doesn't know");
        std::fs::write(dir.join(r"steamapps\appmanifest_757210.acf"), "").unwrap();
        assert!(steam_starts(&game.join("em4.exe")));
        assert!(!steam_starts(&game.join("Em4_BigMap.exe")), "Steam would start Em4.exe");
        assert!(!steam_starts(Path::new(r"C:\Em4.exe")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn taking_the_compat_entry_back_restores_what_was_there() {
        let dir = std::env::temp_dir().join(format!("em4dispatchhub-compat-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // A registry of its own in a file, so the test stays out of the user's.
        let key = RegKey::load_app_key(dir.join("test.dat"), false).unwrap();
        let (steam, exe) = (Path::new("g:/Spiele/EM4/Em4.exe"), Path::new(r"G:\Spiele\EM4\Em4.exe"));
        let set = |value: &str| key.set_value(exe, &value).unwrap();

        set(&entry());
        assert_eq!(layers(&key, steam), Some(entry()), "slashes and case don't matter");
        restore(&key, steam, "~ HIGHDPIAWARE WINXPSP3").unwrap();
        assert_eq!(layers(&key, exe).as_deref(), Some("~ HIGHDPIAWARE WINXPSP3"));

        set(&entry());
        restore(&key, exe, "").unwrap();
        assert_eq!(layers(&key, exe), None);

        set("~ WIN7RTM");
        restore(&key, exe, "").unwrap();
        assert_eq!(layers(&key, exe).as_deref(), Some("~ WIN7RTM"), "changed in Windows since");
        drop(key);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
