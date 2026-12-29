//! A shortcut on the desktop that starts the game with a mod. Picked inside the game, a
//! mod only gets its own main menu after the first round.

use std::path::{Path, PathBuf};

use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, IPersistFile};
use windows::Win32::UI::Shell::{FOLDERID_Desktop, IShellLinkW, KF_FLAG_DEFAULT, SHGetKnownFolderPath, ShellLink};
use windows::core::{HSTRING, Interface};

const START: &str = "-game -mod ";

/// OneDrive may have moved the desktop, so Windows has to say where it is.
fn desktop() -> Result<PathBuf, String> {
    // SAFETY: the string is read before it is freed, and freed once.
    unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_Desktop, KF_FLAG_DEFAULT, None::<HANDLE>).map_err(|e| e.message())?;
        let desktop = path.to_string();
        CoTaskMemFree(Some(path.0.cast()));
        desktop.map(PathBuf::from).map_err(|e| e.to_string())
    }
}

/// The name comes from the catalog and may hold what a file name can't.
fn file(desktop: &Path, name: &str) -> PathBuf {
    let name: String = name.chars().filter(|c| !c.is_control() && !r#"\/:*?"<>|"#.contains(*c)).collect();
    desktop.join(format!("{}.lnk", name.trim()))
}

fn write(link: &Path, exe: &Path, folder: &str, icon: Option<&Path>) -> windows::core::Result<()> {
    let text = |p: &Path| HSTRING::from(p.as_os_str());
    // SAFETY: plain COM calls, every string outlives its call.
    unsafe {
        // Already done on the window's thread, then this changes nothing.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        shell.SetPath(&text(exe))?;
        shell.SetArguments(&HSTRING::from(format!("{START}\"{folder}\"")))?;
        shell.SetWorkingDirectory(&text(exe.parent().unwrap_or(exe)))?;
        shell.SetIconLocation(&text(icon.unwrap_or(exe)), 0)?;
        shell.cast::<IPersistFile>()?.Save(&text(link), true)
    }
}

/// Elbstadt's picture as an icon file. The shortcut needs one that stays on the disk.
fn icon(dir: &Path) -> Option<PathBuf> {
    let mut png = Vec::new();
    let picture = image::load_from_memory(include_bytes!("../assets/elbstadt/icon.png")).ok()?.into_rgba8();
    picture.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).ok()?;
    // One picture of 256 by 256, which an icon file writes as 0, with 32 bits per pixel.
    let mut ico = vec![0, 0, 1, 0, 1, 0, 0, 0, 0, 0, 1, 0, 32, 0];
    ico.extend(u32::try_from(png.len()).ok()?.to_le_bytes());
    ico.extend(22u32.to_le_bytes());
    ico.extend(png);
    let path = dir.join("elbstadt.ico");
    std::fs::create_dir_all(dir).and_then(|()| std::fs::write(&path, ico)).ok()?;
    Some(path)
}

pub fn create(name: &str, exe: &Path, folder: &str, elbstadt: bool) -> Result<(), String> {
    let icon = if elbstadt { icon(&crate::window::data_dir()) } else { None };
    write(&file(&desktop()?, name), exe, folder, icon.as_deref()).map_err(|e| e.message())
}

/// Whether the hub's shortcut for this mod is there. Another one of that name is not ours.
pub fn exists(name: &str) -> bool {
    desktop().is_ok_and(|d| is_ours(&file(&d, name)))
}

fn is_ours(link: &Path) -> bool {
    let start: Vec<u8> = START.encode_utf16().flat_map(u16::to_le_bytes).collect();
    std::fs::read(link).is_ok_and(|b| b.windows(start.len()).any(|w| w == start))
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::STGM_READ;

    #[test]
    fn a_shortcut_starts_the_game_with_the_mod() {
        let root = std::env::temp_dir().join(format!("aublst-shortcut-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let exe = root.join("Em4.exe");
        std::fs::write(&exe, "").unwrap();
        let link = file(&root, "Elb: \"Stadt\"?");
        assert_eq!(link, root.join("Elb Stadt.lnk"));
        assert!(!is_ours(&link));
        std::fs::write(&link, "someone else's").unwrap();
        assert!(!is_ours(&link));

        let picture = icon(&root).unwrap();
        write(&link, &exe, "AUBPlus", Some(&picture)).unwrap();
        write(&link, &exe, "AUBPlus WIP", Some(&picture)).unwrap();
        assert!(is_ours(&link));
        let (mut args, mut dir, mut image, mut index) = ([0u16; 260], [0u16; 260], [0u16; 260], 1);
        // SAFETY: the buffers outlive the calls.
        unsafe {
            let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            shell.cast::<IPersistFile>().unwrap().Load(&HSTRING::from(link.as_os_str()), STGM_READ).unwrap();
            shell.GetArguments(&mut args).unwrap();
            shell.GetWorkingDirectory(&mut dir).unwrap();
            shell.GetIconLocation(&mut image, &mut index).unwrap();
        }
        let text = |b: &[u16]| String::from_utf16_lossy(b).trim_end_matches('\0').to_string();
        assert_eq!(text(&args), "-game -mod \"AUBPlus WIP\"");
        assert_eq!(PathBuf::from(text(&dir)), root);
        assert_eq!((PathBuf::from(text(&image)), index), (picture, 0));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
