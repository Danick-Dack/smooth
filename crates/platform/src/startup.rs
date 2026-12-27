//! Programs that start with Windows by themselves.
//! shortcut: scheduled tasks and services are not looked at, add them when something hides there.
use crate::apps::{known_dir, wait_loop, Source};
use crate::util::reg_values;
use crate::Post;
use std::time::Duration;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::{FOLDERID_CommonStartup, FOLDERID_Startup};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const KEYS: [(HKEY, &str); 3] = [(HKEY_CURRENT_USER, RUN), (HKEY_LOCAL_MACHINE, RUN), (HKEY_LOCAL_MACHINE, r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run")];

fn dirs() -> Vec<std::path::PathBuf> {
    [&FOLDERID_Startup, &FOLDERID_CommonStartup].into_iter().filter_map(known_dir).collect()
}
pub fn names() -> Vec<String> {
    let mut v: Vec<String> = KEYS.iter().flat_map(|(root, path)| reg_values(*root, path)).collect();
    let files = dirs().into_iter().flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten());
    v.extend(files.map(|e| e.path()).filter(|p| !p.ends_with("desktop.ini")).map(|p| crate::util::file_stem(&p.to_string_lossy())));
    v.retain(|n| !n.is_empty() && n != smooth_core::APP);
    v.sort();
    v.dedup();
    v
}
/// Tells the names now and after every change; sleeps in between.
pub fn watch(post: Post<Vec<String>>) {
    crate::util::thread("startup", move || {
        let values = REG_NOTIFY_CHANGE_NAME | REG_NOTIFY_CHANGE_LAST_SET;
        let mut sources: Vec<Source> = KEYS.iter().filter_map(|(root, path)| Source::reg(*root, path, values)).collect();
        sources.extend(dirs().iter().filter_map(|d| Source::dir(d, false)));
        post(names());
        let tell = std::sync::Arc::new(move |()| {
            // Updates take their entry out and put it back.
            std::thread::sleep(Duration::from_secs(2));
            post(names());
        });
        wait_loop(sources, None, tell);
    });
}
