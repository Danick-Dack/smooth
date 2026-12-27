//! Which programs keep a file or a folder in use, so that it cannot be deleted or moved.
use crate::util::process_path;
use crate::wins::describe;
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::RestartManager::*;
use windows::Win32::System::IO::IO_STATUS_BLOCK;

#[derive(Clone, Debug, PartialEq)]
pub struct Holder {
    pub pid: u32,
    pub name: String,
}
/// shortcut: of a big folder only this many files are asked about, raise it when somebody misses one.
const FILES: usize = 3000;

pub fn holders(path: &str) -> Vec<Holder> {
    let path = Path::new(path);
    let mut files = vec![];
    if path.is_dir() {
        inside(path, &mut files);
    } else {
        files.push(path.to_path_buf());
    }
    let mut out = using(&files);
    out.extend(open(path).into_iter().map(|pid| Holder { pid, name: String::new() }));
    out.retain(|h| h.pid > 4 && h.pid != std::process::id());
    out.sort_by_key(|h| (h.pid, h.name.is_empty()));
    out.dedup_by_key(|h| h.pid);
    for h in &mut out {
        if let Some(p) = process_path(h.pid) {
            h.name = describe(&p);
        }
    }
    out.retain(|h| !h.name.is_empty());
    out
}
fn inside(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if out.len() >= FILES {
            return;
        }
        match e.file_type() {
            Ok(t) if t.is_dir() => inside(&e.path(), out),
            Ok(t) if t.is_file() => out.push(e.path()),
            _ => {}
        }
    }
}
/// The Restart Manager knows who has a file open, but nothing about folders.
fn using(files: &[PathBuf]) -> Vec<Holder> {
    let mut out = vec![];
    unsafe {
        let (mut s, mut key) = (0, [0u16; CCH_RM_SESSION_KEY as usize + 1]);
        if RmStartSession(&mut s, None, PWSTR(key.as_mut_ptr())).is_err() {
            return out;
        }
        let names: Vec<HSTRING> = files.iter().map(|f| HSTRING::from(f.as_os_str())).collect();
        let names: Vec<PCWSTR> = names.iter().map(|n| PCWSTR(n.as_ptr())).collect();
        if !names.is_empty() && RmRegisterResources(s, Some(&names), None, None).is_ok() {
            let (mut need, mut why) = (0, 0);
            // Another one may have come in between.
            for _ in 0..3 {
                let mut n = need;
                let mut v = vec![RM_PROCESS_INFO::default(); n as usize];
                let r = RmGetList(s, &mut need, &mut n, Some(v.as_mut_ptr()), &mut why);
                if r == ERROR_SUCCESS {
                    out = v[..n as usize].iter().map(|p| Holder { pid: p.Process.dwProcessId, name: crate::util::text(&p.strAppName) }).collect();
                }
                if r != ERROR_MORE_DATA {
                    break;
                }
            }
        }
        let _ = RmEndSession(s);
    }
    out
}
/// Who has this very file or folder open: a terminal stays in its folder.
fn open(path: &Path) -> Vec<u32> {
    windows_core::link!("ntdll.dll" "system" fn NtQueryInformationFile(file: HANDLE, status: *mut IO_STATUS_BLOCK, out: *mut core::ffi::c_void, len: u32, what: u32) -> NTSTATUS);
    const PROCESS_IDS_USING_FILE: u32 = 47;
    unsafe {
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
        let Ok(h) = CreateFileW(&HSTRING::from(path.as_os_str()), FILE_READ_ATTRIBUTES.0, share, None, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, None) else { return vec![] };
        // How many there are, then their numbers.
        let mut v = vec![0usize; 512];
        let mut status = IO_STATUS_BLOCK::default();
        let r = NtQueryInformationFile(h, &mut status, v.as_mut_ptr().cast(), size_of_val(&v[..]) as u32, PROCESS_IDS_USING_FILE);
        let _ = CloseHandle(h);
        if r.is_err() {
            return vec![];
        }
        let n = v[0] as u32 as usize;
        v[1..].iter().take(n).map(|p| *p as u32).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};
    #[test]
    fn a_shell_holds_its_folder() {
        let dir = std::env::temp_dir().join(format!("smooth-held-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("in")).unwrap();
        std::fs::write(dir.join("in").join("a.txt"), "a").unwrap();
        assert_eq!(holders(&dir.to_string_lossy()), []);
        let mut c = Command::new("cmd.exe").current_dir(&dir).stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(300));
        let found = holders(&dir.to_string_lossy());
        let _ = c.kill();
        let _ = c.wait();
        assert!(found.iter().any(|h| h.pid == c.id()), "{found:?}");
        // This program itself is never named, but Windows sees that the file is open.
        let f = std::fs::File::open(dir.join("in").join("a.txt")).unwrap();
        let mut files = vec![];
        inside(&dir, &mut files);
        assert!(using(&files).iter().any(|h| h.pid == std::process::id()));
        drop(f);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
