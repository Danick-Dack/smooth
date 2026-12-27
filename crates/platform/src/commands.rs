//! Commands in a terminal that take their time, and how they end.
use crate::util::process_path;
use crate::Post;
use smooth_core::commands::{typed, Command, Process, LONG};
use std::collections::HashSet;
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::*;

#[derive(Clone, Debug, PartialEq)]
pub struct Ended {
    pub name: String,
    /// The process with the window it ran in.
    pub terminal: u32,
    pub secs: i64,
    pub code: u32,
}
/// How often to look for new ones. Whatever ends sooner nobody waits for.
const LOOK: Duration = Duration::from_secs(10);

fn processes() -> Vec<Process> {
    let mut out = vec![];
    unsafe {
        let Ok(s) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(s, &mut e);
        while more.is_ok() {
            out.push(Process { pid: e.th32ProcessID, parent: e.th32ParentProcessID, name: crate::util::text(&e.szExeFile) });
            more = Process32NextW(s, &mut e);
        }
        let _ = CloseHandle(s);
    }
    out
}
/// A program for the console, and not one with a window that was started from there.
fn console(pid: u32) -> bool {
    let Some(p) = process_path(pid) else { return false };
    let kind = unsafe { SHGetFileInfoW(&HSTRING::from(p), Default::default(), None, 0, SHGFI_EXETYPE) };
    kind & 0xffff == 0x4550 && kind >> 16 & 0xffff == 0
}
struct Running(HANDLE, Command);
impl Drop for Running {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}
impl Running {
    fn ended(&self) -> Option<Ended> {
        unsafe {
            if WaitForSingleObject(self.0, 0) != WAIT_OBJECT_0 {
                return None;
            }
            let (mut code, mut t) = (0, [FILETIME::default(); 4]);
            let _ = GetExitCodeProcess(self.0, &mut code);
            let [start, end, kernel, user] = &mut t;
            let _ = GetProcessTimes(self.0, start, end, kernel, user);
            let at = |t: FILETIME| (t.dwHighDateTime as i64) << 32 | t.dwLowDateTime as i64;
            Some(Ended { name: self.1.name.clone(), terminal: self.1.terminal, secs: (at(t[1]) - at(t[0])) / 10_000_000, code })
        }
    }
}

/// Send `true` when a terminal is open and `false` when there is none: then nothing is looked at.
pub fn start(post: Post<Ended>) -> Sender<bool> {
    let (tx, rx) = channel();
    crate::util::thread("commands", move || {
        let mut all: Vec<Running> = vec![];
        let mut known = HashSet::new();
        let mut next = Instant::now();
        let mut on = false;
        loop {
            if !on {
                all.clear();
                match rx.recv() {
                    Ok(o) => on = o,
                    Err(_) => return,
                }
                continue;
            }
            if Instant::now() >= next {
                next = Instant::now() + LOOK;
                let now = typed(&processes());
                known.retain(|p| now.iter().any(|c| c.pid == *p));
                for c in now {
                    // Windows waits for 64 at most.
                    if known.insert(c.pid) && all.len() < 60 && console(c.pid) {
                        if let Ok(h) = unsafe { OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, false, c.pid) } {
                            all.push(Running(h, c));
                        }
                    }
                }
            }
            let rest = next.saturating_duration_since(Instant::now());
            if all.is_empty() {
                match rx.recv_timeout(rest) {
                    Ok(o) => on = o,
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(_) => return,
                }
            } else {
                let handles: Vec<HANDLE> = all.iter().map(|r| r.0).collect();
                unsafe { WaitForMultipleObjects(&handles, false, rest.as_millis() as u32 + 1) };
                all.retain(|r| match r.ended() {
                    Some(e) => {
                        if e.secs >= LONG {
                            post(e);
                        }
                        false
                    }
                    None => true,
                });
                while let Ok(o) = rx.try_recv() {
                    on = o;
                }
            }
        }
    });
    tx
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sees_processes_and_how_they_end() {
        let me = std::process::id();
        let mut c = std::process::Command::new("cmd.exe").args(["/c", "exit 3"]).spawn().unwrap();
        let h = unsafe { OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, false, c.id()) }.unwrap();
        let r = Running(h, Command { pid: c.id(), shell: 1, terminal: 2, name: "cmd".into() });
        c.wait().unwrap();
        assert_eq!(r.ended(), Some(Ended { name: "cmd".into(), terminal: 2, secs: 0, code: 3 }));
        assert!(processes().iter().any(|p| p.pid == me));
        assert!(console(me), "tests are console programs");
    }
}
