//! How much is in the folders of the system disk. Slow and polite: Windows gives this thread only the time and the
//! disk nobody else wants.
use smooth_core::date::Date;
use smooth_core::space::Look;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Threading::*;

/// Folders with less are not worth a line.
const LEAST: u64 = 50 << 20;

fn folders(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir).into_iter().flatten().flatten().filter(|e| e.metadata().is_ok_and(|m| m.is_dir() && real(&m))).map(|e| e.path()).collect()
}
/// Neither a link to somewhere else nor something that is only in the cloud.
fn real(m: &std::fs::Metadata) -> bool {
    m.file_attributes() & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS).0 == 0
}
/// The folders to tell apart: those on the disk, but inside the ones everybody has.
fn units(drive: &Path, home: &Path) -> Vec<PathBuf> {
    let local = home.join("AppData");
    let split = [
        drive.join("Users"),
        home.to_path_buf(),
        local.join("Local"),
        local.join("LocalLow"),
        local.join("Roaming"),
        local,
        drive.join("Program Files"),
        drive.join("Program Files (x86)"),
        drive.join("ProgramData"),
    ];
    let (mut out, mut todo) = (vec![], folders(drive));
    // Shows the files of the whole disk once more for each program Avast has tried out.
    todo.retain(|d| !d.ends_with("avast! sandbox"));
    while let Some(d) = todo.pop() {
        if split.contains(&d) {
            todo.extend(folders(&d));
        } else {
            out.push(d);
        }
    }
    out
}
/// Works a quarter of the time: listing folders keeps Windows itself busy, whatever the priority.
struct Pace(Instant);
impl Pace {
    fn rest(&mut self) {
        let worked = self.0.elapsed();
        if worked > Duration::from_millis(20) {
            std::thread::sleep(worked * 3);
            self.0 = Instant::now();
        }
    }
}
fn size(dir: &Path, pace: &mut Pace) -> u64 {
    let (mut sum, mut todo) = (0, vec![dir.to_path_buf()]);
    while let Some(d) = todo.pop() {
        pace.rest();
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            // Known from the list itself, without opening the file.
            match e.metadata() {
                Ok(m) if !real(&m) => {}
                Ok(m) if m.is_dir() => todo.push(e.path()),
                Ok(m) if m.file_attributes() & (FILE_ATTRIBUTE_SPARSE_FILE | FILE_ATTRIBUTE_COMPRESSED).0 != 0 => sum += on_disk(&e.path()),
                Ok(m) => sum += m.len(),
                Err(_) => {}
            }
        }
    }
    sum
}
/// Some files are mostly holes: they say hundreds of gigabytes and take none.
fn on_disk(file: &Path) -> u64 {
    let mut high = 0;
    let low = unsafe { GetCompressedFileSizeW(&HSTRING::from(file.as_os_str()), Some(&mut high)) };
    if low == INVALID_FILE_SIZE {
        return 0;
    }
    (high as u64) << 32 | low as u64
}
/// How much is free on the system disk.
pub fn free() -> Option<u64> {
    let mut free = 0;
    let home = HSTRING::from(std::env::var_os("USERPROFILE")?);
    unsafe { GetDiskFreeSpaceExW(&home, Some(&mut free), None, None) }.ok().map(|()| free)
}
/// Takes many minutes, so call it on its own thread.
pub fn look(day: Date) -> Option<Look> {
    let home = PathBuf::from(std::env::var_os("USERPROFILE")?);
    let drive = home.ancestors().last()?.to_path_buf();
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
        let mut pace = Pace(Instant::now());
        let folders = units(&drive, &home).into_iter().map(|d| (d.to_string_lossy().into_owned(), size(&d, &mut pace))).filter(|f| f.1 >= LEAST).collect();
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_END);
        Some(Look { day, free: free()?, folders })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn counts_and_splits() {
        let dir = std::env::temp_dir().join(format!("smooth-space-{}", std::process::id()));
        let home = dir.join("Users").join("me");
        for (f, n) in [("Games/a/x", 10), ("Users/me/Downloads/d", 20), ("Users/me/AppData/Local/App/deep/er/y", 30)] {
            let p = dir.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, vec![0; n]).unwrap();
        }
        let mut v: Vec<_> = units(&dir, &home).iter().map(|d| (d.strip_prefix(&dir).unwrap().to_string_lossy().replace('\\', "/"), size(d, &mut Pace(Instant::now())))).collect();
        v.sort();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(v, [("Games".into(), 10), ("Users/me/AppData/Local/App".into(), 30), ("Users/me/Downloads".into(), 20)]);
    }
    #[test]
    fn holes_take_no_space() {
        let p = std::env::temp_dir().join(format!("smooth-holes-{}", std::process::id()));
        let f = std::fs::File::create(&p).unwrap();
        let made = std::process::Command::new("fsutil").args(["sparse", "setflag"]).arg(&p).output().is_ok_and(|o| o.status.success());
        f.set_len(1 << 30).unwrap();
        let n = on_disk(&p);
        drop(f);
        std::fs::remove_file(&p).unwrap();
        assert!(!made || n < 1 << 20, "{n}");
    }
    #[test]
    #[ignore = "looks through the whole disk"]
    fn live_look() {
        let t = std::time::Instant::now();
        let l = look(Date::new(2026, 1, 1)).unwrap();
        let mut v: Vec<_> = l.folders.iter().collect();
        v.sort_by_key(|f| std::cmp::Reverse(f.1));
        println!("{} folders in {:?}, {} GB free", v.len(), t.elapsed(), l.free >> 30);
        v.iter().take(12).for_each(|f| println!("{:6} MB  {}", f.1 >> 20, f.0));
    }
}
