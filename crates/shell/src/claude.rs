//! Claude Code on this computer: what its sessions do, how much of the plan is left, and what it went to.
//! Smooth asks the program itself and reads its files; it never touches the user's sign-in.
use crate::jobs::{Link, Msg};
use smooth_core::agents::Agent;
use smooth_core::sessions::{self, News, Session};
use smooth_core::store;
use smooth_core::usage::{self, Plan};
use smooth_core::work::{self, Tally};
use smooth_platform::util::{data_dir, now, thread, to_local};
use std::collections::BTreeMap;
use std::io::{BufRead, Read, Seek, SeekFrom};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};
use windows::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW};

pub const HOOK: &str = "--claude-hook";

fn home() -> Option<PathBuf> {
    std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from).or_else(|| Some(PathBuf::from(std::env::var_os("USERPROFILE")?).join(".claude")))
}
fn written(p: &Path) -> Option<i64> {
    Some(p.metadata().ok()?.modified().ok()?.duration_since(SystemTime::UNIX_EPOCH).ok()?.as_secs() as i64)
}

// Sessions.

fn kept() -> PathBuf {
    data_dir().join("claude-sessions")
}
/// Claude Code calls this at every turn, and waits for nothing.
pub fn hook() {
    let mut json = String::new();
    let _ = std::io::stdin().read_to_string(&mut json);
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&json) else { return };
    let Some(id) = sessions::id(&v) else { return };
    let f = kept().join(id).with_extension("json");
    let was = f.exists().then(|| store::load::<Session>(&f));
    let _ = match sessions::hear(&v, was, now()) {
        Some(News::Now(s)) => store::save(&f, &s),
        Some(News::Over) => std::fs::remove_file(&f),
        None => Ok(()),
    };
}
/// Changes with every hook.
pub fn stamp() -> Option<SystemTime> {
    kept().metadata().ok()?.modified().ok()
}
pub fn agents() -> Vec<Agent> {
    let now = now();
    let files = std::fs::read_dir(kept()).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "json"));
    let one = |f: PathBuf| {
        let s = store::load::<Session>(&f);
        let a = sessions::agent(&s, written(Path::new(&s.transcript)), now);
        if a.is_none() {
            let _ = std::fs::remove_file(f);
        }
        a
    };
    files.filter_map(one).collect()
}

// Limits.

#[derive(Default)]
struct Asked {
    at: Option<Instant>,
    /// Unix seconds.
    when: i64,
    plan: Option<Plan>,
    /// It has no such command, and took the question for a request to the model. Never again.
    never: bool,
    signed_out: bool,
}
static ASKED: Mutex<Asked> = Mutex::new(Asked { at: None, when: 0, plan: None, never: false, signed_out: false });
/// Somebody is looking at the numbers.
pub static LOOKING: AtomicBool = AtomicBool::new(false);

fn program() -> Option<PathBuf> {
    let own = PathBuf::from(std::env::var_os("USERPROFILE")?).join(r".local\bin");
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::iter::once(own).chain(std::env::split_paths(&path)).map(|d| d.join("claude.exe")).find(|p| p.is_file())
}
fn transcripts(deep: u32) -> Vec<(PathBuf, i64, u64)> {
    fn walk(dir: &Path, deep: u32, out: &mut Vec<(PathBuf, i64, u64)>) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            // The folder already knows these, so no file is opened.
            let Ok(m) = e.metadata() else { continue };
            let p = e.path();
            if m.is_dir() {
                if deep > 0 {
                    walk(&p, deep - 1, out);
                }
            } else if p.extension().is_some_and(|x| x == "jsonl") {
                let at = m.modified().ok().and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64);
                out.push((p, at, m.len()));
            }
        }
    }
    let mut out = vec![];
    if let Some(h) = home() {
        walk(&h.join("projects"), deep, &mut out);
    }
    out
}

/// The limits as Claude Code itself tells them, and whether it is signed out. It is asked while it is being used, when
/// somebody looks, and now and then in between.
pub fn limits() -> (Option<Plan>, bool) {
    let mut a = ASKED.lock().unwrap();
    let looking = LOOKING.swap(false, Relaxed);
    let since = a.at.map_or(u64::MAX, |t| t.elapsed().as_secs());
    let due = since > 900 || looking && since > 40 || since > 110 && transcripts(1).iter().any(|t| t.1 > a.when);
    if due && !a.never {
        if let Some(exe) = program() {
            (a.at, a.when) = (Some(Instant::now()), now());
            match ask(&exe) {
                Answer::Plan(p) => (a.plan, a.signed_out) = (Some(p), false),
                Answer::SignedOut => a.signed_out = true,
                Answer::Unknown => a.never = true,
                Answer::Silence => {}
            }
        }
    }
    (a.plan.clone(), a.signed_out)
}
enum Answer {
    Plan(Plan),
    SignedOut,
    Unknown,
    Silence,
}
/// `/usage` is answered by the program itself: no request goes to a model, so it costs nothing of the plan.
fn ask(exe: &Path) -> Answer {
    let mut c = Command::new(exe);
    c.args(["-p", "/usage", "--output-format", "json", "--no-session-persistence", "--strict-mcp-config", "--setting-sources", ""]);
    // An empty place, where no project has anything to add.
    let dir = data_dir().join("empty");
    let _ = std::fs::create_dir_all(&dir);
    c.current_dir(dir).env("DISABLE_AUTOUPDATER", "1").env_remove("CLAUDECODE");
    c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(CREATE_NO_WINDOW.0 | BELOW_NORMAL_PRIORITY_CLASS.0);
    let Ok(mut p) = c.spawn() else { return Answer::Silence };
    let Some(mut out) = p.stdout.take() else { return Answer::Silence };
    let text = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = out.read_to_string(&mut s);
        s
    });
    let start = Instant::now();
    while matches!(p.try_wait(), Ok(None)) {
        if start.elapsed() > Duration::from_secs(30) {
            let _ = p.kill();
            let _ = p.wait();
            return Answer::Silence;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let text = text.join().unwrap_or_default();
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else { return Answer::Silence };
    let said = v["result"].as_str().unwrap_or_default();
    let t = now();
    match usage::claude_report(said, t, to_local(t) - t) {
        Some(p) => Answer::Plan(p),
        None if said.contains("/login") || said.contains("auth login") => Answer::SignedOut,
        None if v["num_turns"].as_i64().unwrap_or(0) > 0 => Answer::Unknown,
        None => Answer::Silence,
    }
}

// What it went to.

fn tallies() -> PathBuf {
    data_dir().join("claude-work.json")
}
/// Adds up what is new in the transcripts of the last week. The first time takes a few seconds.
pub fn work(link: &Link) {
    static BUSY: AtomicBool = AtomicBool::new(false);
    if BUSY.swap(true, Relaxed) {
        return;
    }
    let link = link.clone();
    thread("work", move || {
        let was: BTreeMap<String, Tally> = store::load(&tallies());
        let week_ago = now() - 7 * 86400;
        let mut all = BTreeMap::new();
        // shortcut: a forked session copies its past, which then counts twice; tell answers apart across files if that shows.
        for (p, at, len) in transcripts(4) {
            if at < week_ago {
                continue;
            }
            let key = p.to_string_lossy().into_owned();
            let mut t = was.get(&key).filter(|t| t.read <= len && t.rule == work::RULE).cloned().unwrap_or(Tally { rule: work::RULE, ..Default::default() });
            if t.read < len {
                let _ = go_on(&p, &mut t);
            }
            all.insert(key, t);
        }
        if all != was {
            let _ = store::save(&tallies(), &all);
        }
        BUSY.store(false, Relaxed);
        link.send(Msg::Work(work::week(all.values(), to_local(now()).div_euclid(86400))));
    });
}
fn go_on(p: &Path, t: &mut Tally) -> std::io::Result<()> {
    let mut f = std::fs::File::open(p)?;
    f.seek(SeekFrom::Start(t.read))?;
    let mut r = std::io::BufReader::with_capacity(1 << 18, f);
    let mut line = vec![];
    loop {
        line.clear();
        let n = r.read_until(b'\n', &mut line)?;
        // The last line may still be being written.
        if n == 0 || line.last() != Some(&b'\n') {
            return Ok(());
        }
        t.read += n as u64;
        t.add(&String::from_utf8_lossy(&line), to_local);
    }
}

#[cfg(test)]
mod tests {
    /// Asks the Claude Code of this computer: `cargo test -p smooth-shell live -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_limits_and_work() {
        let t = std::time::Instant::now();
        println!("{:?} {:?}", super::limits(), t.elapsed());
        let (t, mut all) = (std::time::Instant::now(), vec![]);
        for (p, at, _) in super::transcripts(4) {
            if at > super::now() - 7 * 86400 {
                let mut t = super::Tally::default();
                super::go_on(&p, &mut t).unwrap();
                all.push(t);
            }
        }
        println!("{} files {:?}\n{:?}", all.len(), t.elapsed(), super::work::week(all.iter(), super::to_local(super::now()).div_euclid(86400)));
    }
}
