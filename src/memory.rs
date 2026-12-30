//! How much memory the game takes while a beta is installed. Em4.exe is a 32-bit program: it
//! dies without a word once its address space is full, and neither its log nor Windows says so.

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

    /// What goes to the end of a crash log, empty if nothing was measured.
    pub fn report(&self) -> String {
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
        let mut on = false;
        loop {
            std::thread::sleep(Duration::from_secs(1));
            let Some(pid) = adapter::game_pid().filter(|pid| *pid != 0) else { continue };
            if shared.lock().unwrap().pid != pid {
                on = beta_installed(&Path::new(&game_dir()).join("Mods"));
                *shared.lock().unwrap() = Track { pid, ..Default::default() };
            }
            if on && let Some(sample) = sample(pid) {
                let time = chrono::Local::now().format("%H:%M:%S").to_string();
                shared.lock().unwrap().add(time, Instant::now(), sample);
            }
        }
    });
    track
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

fn sample(pid: u32) -> Option<Sample> {
    use windows_sys::Wdk::System::Threading::{NtQueryInformationProcess, ProcessVmCounters};
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    let mut c = VmCounters::default();
    // SAFETY: the handle is ours and closed again, the size passed is that of the struct written to.
    let status = unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }
        let size = size_of::<VmCounters>() as u32;
        let status = NtQueryInformationProcess(process, ProcessVmCounters, (&raw mut c).cast(), size, std::ptr::null_mut());
        CloseHandle(process);
        status
    };
    let mb = |bytes: usize| bytes as u64 / (1024 * 1024);
    // An ending process still answers, with nothing left in it.
    (status >= 0 && c.virtual_size > 0).then(|| Sample { private_mb: mb(c.private_usage), address_mb: mb(c.virtual_size) })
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
        let running = sample(child.id());
        child.kill().unwrap();
        child.wait().unwrap();
        let s = running.expect("a running program answers");
        assert!((1..4096).contains(&s.address_mb) && s.private_mb <= s.address_mb, "{s:?}");
        assert_eq!(sample(0), None, "pid 0 stands for: can't tell");
    }
}
