//! What the log of a crashed game leaves out, collected while a beta is installed: how the game
//! ended, what Windows noted, and its memory. Em4.exe is a 32-bit program and dies without a
//! word once its address space is full.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::{adapter, mods};

/// Without news a row every half minute, a jump shows at once.
const QUIET: Duration = Duration::from_secs(30);
const JUMP: u64 = 16;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Sample {
    private_mb: u64,
    address_mb: u64,
}

#[derive(Default)]
pub struct Track {
    pid: u32,
    beta: bool,
    started: Option<Instant>,
    exit: Option<u32>,
    rows: Vec<(String, Sample)>,
    last: Option<Instant>,
}

impl Track {
    fn add(&mut self, time: String, now: Instant, sample: Sample) {
        let quiet = self.last.is_some_and(|at| now - at < QUIET)
            && self.rows.last().is_some_and(|(_, old)| old.address_mb.abs_diff(sample.address_mb) < JUMP);
        if !quiet {
            self.rows.push((time, sample));
            self.last = Some(now);
        }
    }

    /// Empty if nothing was measured.
    fn report(&self) -> String {
        let Some((_, last)) = self.rows.last() else { return String::new() };
        let most = self.rows.iter().map(|(_, s)| s.address_mb).max().unwrap_or_default();
        let mut out = format!(
            "\r\n--- EM4DispatchHub: Speicher, Adressraum zuletzt {} MB, hoechstens {most} MB (Grenze 4096 MB mit 4-GB-Patch, sonst 2048 MB)\r\n\
             Zeit;Belegt MB;Adressraum MB\r\n",
            last.address_mb
        );
        for (time, s) in &self.rows {
            out.push_str(&format!("{time};{};{}\r\n", s.private_mb, s.address_mb));
        }
        out
    }
}

/// The log doesn't name the running mod, so an installed beta has to do.
fn beta_installed(mods_dir: &Path) -> bool {
    std::fs::read_dir(mods_dir).into_iter().flatten().flatten().any(|dir| {
        mods::installed(&dir.path()).is_some_and(|i| mods::channel_label(&i.channel) == "Beta")
    })
}

/// A thread of its own: the window stops drawing, and with it checking the game, while minimized.
pub fn watch(game_dir: fn() -> String) -> Arc<Mutex<Track>> {
    let track = Arc::new(Mutex::new(Track::default()));
    let shared = track.clone();
    std::thread::spawn(move || {
        let mut process: Option<Process> = None;
        loop {
            std::thread::sleep(Duration::from_secs(1));
            if let Some(p) = &process {
                if let Some(code) = p.exit_code() {
                    shared.lock().unwrap().exit = Some(code);
                    process = None;
                } else if let Some(sample) = p.sample() {
                    let time = chrono::Local::now().format("%H:%M:%S").to_string();
                    shared.lock().unwrap().add(time, Instant::now(), sample);
                }
                continue;
            }
            let Some(pid) = adapter::game_pids().and_then(|pids| pids.first().copied()) else { continue };
            if shared.lock().unwrap().pid != pid {
                let beta = beta_installed(&Path::new(&game_dir()).join("Mods"));
                *shared.lock().unwrap() = Track { pid, beta, started: Some(Instant::now()), ..Default::default() };
            }
            if shared.lock().unwrap().beta {
                process = Process::open(pid);
            }
        }
    });
    track
}

/// What a beta adds to the log of a crashed game: how it ended, what Windows noted about it and
/// its memory. Waits, because Windows writes its entry some seconds after the crash.
pub fn crash_report(track: &Mutex<Track>) -> String {
    let (pid, started) = {
        let t = track.lock().unwrap();
        match t.started {
            Some(started) if t.beta => (t.pid, started),
            _ => return String::new(),
        }
    };
    let mut noted = Vec::new();
    for _ in 0..10 {
        std::thread::sleep(Duration::from_secs(1));
        noted = windows_log(started.elapsed());
        // 1001 can also be a warning from long before the crash.
        if noted.iter().any(|line| !line.contains("Windows 1001:")) {
            break;
        }
    }
    let t = track.lock().unwrap();
    if t.pid != pid {
        return String::new(); // the next game already runs
    }
    let mut out = String::from("\r\n--- EM4DispatchHub: Absturzgrund\r\n");
    match t.exit {
        Some(code) => out.push_str(&format!("EM4 endete mit Code {code:#010X}{}\r\n", meaning(code))),
        None => out.push_str("Rueckgabecode von EM4 unbekannt\r\n"),
    }
    if noted.is_empty() {
        out.push_str("Windows hat keinen Fehler zu EM4 vermerkt\r\n");
    }
    for line in noted {
        out.push_str(&line);
        out.push_str("\r\n");
    }
    out + &t.report()
}

fn meaning(code: u32) -> &'static str {
    match code {
        0 => " (selbst beendet, ohne Fehler)",
        1 => " (selbst beendet oder von aussen geschlossen)",
        3 => " (vom Spiel selbst abgebrochen)",
        0xC000_0005 => " (Zugriff auf ungueltigen Speicher)",
        0xC000_0017 => " (kein Speicher mehr frei)",
        0xC000_00FD => " (Stapelueberlauf)",
        0xC000_0374 => " (beschaedigter Speicher)",
        0xE06D_7363 => " (nicht abgefangener Fehler im Spiel)",
        _ => "",
    }
}

/// Windows' own entries about the game: 1000 crash, 1001 error report, 1002 hang.
fn windows_log(since: Duration) -> Vec<String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let query = format!(
        "/q:*[System[(EventID=1000 or EventID=1001 or EventID=1002) and TimeCreated[timediff(@SystemTime) <= {}]]]",
        since.as_millis() + 5000
    );
    let output = std::process::Command::new("wevtutil")
        .args(["qe", "Application", &query, "/f:xml"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    output.map(|o| entries(&String::from_utf8_lossy(&o.stdout))).unwrap_or_default()
}

/// One line per entry that names the game. The fields have names only on newer Windows, so all
/// of them go along except paths, which could hold the player's name.
fn entries(xml: &str) -> Vec<String> {
    let between = |s: &str, from: &str, to: &str| {
        let s = &s[s.find(from)? + from.len()..];
        Some(s[..s.find(to)?].to_string())
    };
    let mut out = Vec::new();
    for event in xml.split("<Event ").skip(1) {
        let data: Vec<String> = event.split("<Data").skip(1).filter_map(|d| between(d, ">", "</Data>")).collect();
        if !data.iter().any(|d| crate::setup::GAME_EXES.iter().any(|exe| d.eq_ignore_ascii_case(exe))) {
            continue;
        }
        let id = between(event, "<EventID", "</EventID>").and_then(|s| s.split_once('>').map(|(_, id)| id.to_string()));
        let time = between(event, "SystemTime='", "'").and_then(|t| chrono::DateTime::parse_from_rfc3339(&t).ok());
        let time = time.map(|t| t.with_timezone(&chrono::Local).format("%H:%M:%S").to_string());
        let fields: Vec<&str> = data.iter().map(|d| d.trim()).filter(|d| !d.is_empty() && !d.contains(['\\', '\n'])).collect();
        out.push(format!("{} Windows {}: {}", time.unwrap_or_default(), id.unwrap_or_default(), fields.join(", ")));
    }
    out
}

/// VM_COUNTERS_EX of the Windows driver kit, windows-sys doesn't have it.
#[repr(C)]
#[derive(Default)]
struct VmCounters {
    peak_virtual_size: usize,
    virtual_size: usize,
    page_fault_count: u32,
    working_set_and_pools: [usize; 6],
    pagefile_usage: usize,
    peak_pagefile_usage: usize,
    private_usage: usize,
}

/// The running game. Held open, so its exit code is still there once it is gone.
struct Process(windows_sys::Win32::Foundation::HANDLE);

impl Process {
    fn open(pid: u32) -> Option<Self> {
        use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
        // SAFETY: a plain call, the handle is closed on drop.
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        (!handle.is_null()).then_some(Self(handle))
    }

    /// None while it runs.
    fn exit_code(&self) -> Option<u32> {
        use windows_sys::Win32::{Foundation::STILL_ACTIVE, System::Threading::GetExitCodeProcess};
        let mut code = 0;
        // SAFETY: the handle is open and `code` outlives the call.
        let ok = unsafe { GetExitCodeProcess(self.0, &mut code) } != 0;
        (ok && code != STILL_ACTIVE as u32).then_some(code)
    }

    fn sample(&self) -> Option<Sample> {
        use windows_sys::Wdk::System::Threading::{NtQueryInformationProcess, ProcessVmCounters};
        let mut c = VmCounters::default();
        let size = size_of::<VmCounters>() as u32;
        // SAFETY: the handle is open and the size passed is that of the struct written to.
        let status = unsafe { NtQueryInformationProcess(self.0, ProcessVmCounters, (&raw mut c).cast(), size, std::ptr::null_mut()) };
        let mb = |bytes: usize| bytes as u64 / (1024 * 1024);
        // An ending process still answers, with nothing left in it.
        (status >= 0 && c.virtual_size > 0).then(|| Sample { private_mb: mb(c.private_usage), address_mb: mb(c.virtual_size) })
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: opened in `open`, closed only here.
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_comes_with_a_jump_or_after_half_a_minute() {
        let (start, mut t) = (Instant::now(), Track::default());
        assert_eq!(t.report(), "", "nothing measured, nothing added to the log");
        for (s, address_mb) in [(0, 1000), (1, 1010), (2, 1020), (3, 1025), (32, 1026), (33, 900)] {
            t.add(format!("{s}"), start + Duration::from_secs(s), Sample { private_mb: 700, address_mb });
        }
        let times: Vec<&str> = t.rows.iter().map(|(time, _)| time.as_str()).collect();
        assert_eq!(times, ["0", "2", "32", "33"]);
        let report = t.report();
        assert!(report.contains("zuletzt 900 MB, hoechstens 1026 MB"), "{report}");
        assert!(report.ends_with("33;700;900\r\n") && report.is_ascii(), "{report}");
    }

    #[test]
    fn only_an_installed_beta_is_watched() {
        let dir = std::env::temp_dir().join(format!("aublst-memory-{}", std::process::id()));
        let marker = |name: &str, channel: &str| {
            std::fs::create_dir_all(dir.join(name)).unwrap();
            std::fs::write(dir.join(name).join(mods::MARKER), format!(r#"{{"version":"1","channel":"{channel}"}}"#)).unwrap();
        };
        assert!(!beta_installed(&dir), "no Mods folder");
        std::fs::create_dir_all(dir.join("AUBMP")).unwrap();
        marker("AUBPlus", "Stabil");
        assert!(!beta_installed(&dir));
        marker("AUBPlus", "Testing");
        assert!(beta_installed(&dir));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_32_bit_program_is_measured() {
        let ping = Path::new(&std::env::var("WINDIR").unwrap()).join("SysWOW64/ping.exe");
        let mut child = std::process::Command::new(ping).args(["-n", "4", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        std::thread::sleep(Duration::from_millis(500));
        let process = Process::open(child.id()).unwrap();
        assert_eq!(process.exit_code(), None);
        let s = process.sample().expect("a running program answers");
        child.kill().unwrap();
        child.wait().unwrap();
        assert_eq!(process.exit_code(), Some(1), "still there after its end");
        assert!((1..4096).contains(&s.address_mb) && s.private_mb <= s.address_mb, "{s:?}");
    }

    #[test]
    fn windows_entries_about_the_game_lose_their_paths() {
        let event = |id: &str, data: &str| {
            format!("<Event xmlns='x'><System><EventID{id}</EventID><TimeCreated SystemTime='2026-12-29T19:51:14.5Z'/></System><EventData>{data}</EventData></Event>")
        };
        let xml = [
            event(">1000", "<Data Name='AppName'>em4.exe</Data><Data Name='ModuleName'>vision71.dll</Data><Data Name='ExceptionCode'>c0000005</Data><Data Name='AppPath'>C:\\Users\\Max\\Em4.exe</Data><Data Name='X'></Data>"),
            event(" Qualifiers='0'>1001", "<Data>RADAR_PRE_LEAK_WOW64</Data><Data>Em4.exe</Data>"),
            event(">1000", "<Data Name='AppName'>openem4.exe</Data>"),
        ]
        .concat();
        let lines = entries(&xml);
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(lines[0].ends_with(":51:14 Windows 1000: em4.exe, vision71.dll, c0000005"), "{lines:?}");
        assert!(lines[1].ends_with(" Windows 1001: RADAR_PRE_LEAK_WOW64, Em4.exe"), "{lines:?}");
        assert!(entries("").is_empty());
    }
}
