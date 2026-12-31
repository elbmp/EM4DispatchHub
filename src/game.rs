//! Starts the game and takes the frame off its window.

use std::io;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GWL_STYLE, GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindowVisible, SWP_FRAMECHANGED,
    SWP_NOACTIVATE, SWP_NOZORDER, SetWindowLongW, SetWindowPos, WS_CAPTION, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_SYSMENU, WS_THICKFRAME,
};

/// What the XP mode gives EM4, without the administrator rights it asks for. The "!" sets aside
/// what Windows has stored for the exe.
const XP_WITHOUT_ADMIN: &str = "! HIGHDPIAWARE WINSRV03SP1 WINXPSP3VERSIONLIE DXMAXIMIZEDWINDOWEDMODE FIXDISPLAYCHANGEREFRESHRATE";
const ELEVATION_REQUIRED: i32 = 740;
/// The smallest screen EM4 has is 1024 wide, its message boxes stay as they are.
const GAME_WIDTH: i32 = 1000;

/// Without administrator rights if the game folder allows it, else Windows asks for them.
pub fn start(exe: &Path, args: &str, dir: &Path) -> io::Result<()> {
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
        result = run(Some(XP_WITHOUT_ADMIN));
    }
    if refused(&result) {
        return crate::shell_run(&exe.display().to_string(), args, &dir.display().to_string());
    }
    result
}

/// In "C:\Program Files" Windows would put the game's files elsewhere, where the hub doesn't find them.
fn writable(dir: &Path) -> bool {
    let probe = dir.join(format!("em4dispatchhub-{}.tmp", std::process::id()));
    let ok = std::fs::write(&probe, b"").is_ok();
    let _ = std::fs::remove_file(&probe);
    ok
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
}
