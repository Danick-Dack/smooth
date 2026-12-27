//! The windows on the desk: which were closed, where they were with other screens, and scenes.
use crate::app::{file, App, Tick};
use crate::jobs;
use crate::state::*;
use crate::views::topic;
use smooth_core::i18n::{plural, tr};
use smooth_core::scenes::{seated, Place, Scene, Seat};
use smooth_core::store;
use smooth_core::tasks::EXPLORER;
use smooth_platform::{apps, util, wins};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Something that was closed and can be opened again.
#[derive(Clone, Debug, PartialEq)]
pub struct Closed {
    pub app: String,
    pub folder: Option<String>,
    pub name: String,
}
/// How many of them are remembered.
const CLOSED: usize = 10;
/// How many arrangements of screens.
const DESKS: usize = 8;

#[derive(Default)]
pub struct Desk {
    /// Windows that are not to be seen any more, with their app and folder. They are hidden first and end later, or never.
    gone: Vec<(isize, String, Option<String>)>,
    /// The screens the windows were last seen on, and where they were with those and with others.
    screens: String,
    places: Vec<(String, HashMap<isize, Place>)>,
    /// A scene that waits for its programs: their seats, the windows from before, and how long.
    waiting: Vec<Seat>,
    known: Vec<isize>,
    until: Option<Instant>,
    /// Programs like to go to where they were last, right after they have opened.
    again: Vec<(isize, Place)>,
    /// Is a terminal open?
    pub terminal: bool,
}

fn screens() -> String {
    util::monitors().iter().map(|m| format!("{} {} {} {};", m.x, m.y, m.w, m.h)).collect()
}
fn base(path: &str) -> String {
    std::path::Path::new(path).file_name().map_or(path.into(), |n| n.to_string_lossy().into_owned())
}

impl App {
    /// The list of windows is a new one.
    pub fn windows_changed(&mut self, was: Vec<wins::Win>, owner: HashMap<isize, String>) {
        for w in &was {
            if let Some(app) = owner.get(&w.hwnd).filter(|_| !self.st.wins.iter().any(|x| x.hwnd == w.hwnd)) {
                self.went(w.hwnd, app.clone());
            }
        }
        self.sweep();
        let files = |wins: &[wins::Win], owner: &HashMap<isize, String>| {
            let mut v: Vec<_> = wins.iter().filter(|w| owner.get(&w.hwnd).is_some_and(|o| o == EXPLORER)).map(|w| (w.hwnd, w.title.clone())).collect();
            v.sort();
            v
        };
        let now = files(&self.st.wins, &self.st.owner);
        if !now.is_empty() && now != files(&was, &owner) {
            jobs::folders(&self.link);
        }
        self.take_seats();
        let terminal = self.st.cfg.alerts.commands && self.st.wins.iter().any(|w| smooth_core::commands::is_terminal(&w.exe));
        if terminal != self.desk.terminal {
            self.desk.terminal = terminal;
            let _ = self.commands.send(terminal);
        }
    }

    // What was closed.

    pub fn went(&mut self, h: isize, app: String) {
        if !self.desk.gone.iter().any(|g| g.0 == h) {
            self.desk.gone.push((h, app, self.st.folders.get(&h).cloned()));
        }
    }
    /// Which of them have ended by now?
    pub fn sweep(&mut self) {
        for (h, app, folder) in std::mem::take(&mut self.desk.gone) {
            if self.st.wins.iter().any(|w| w.hwnd == h) {
                continue;
            }
            if wins::exists(h) {
                self.desk.gone.push((h, app, folder));
            } else {
                self.closed(app, folder);
            }
        }
    }
    fn closed(&mut self, app: String, folder: Option<String>) {
        // As long as another window is open, the program is.
        if if app == EXPLORER { folder.is_none() } else { self.st.owner.values().any(|o| *o == app) } {
            return;
        }
        let name = folder.as_deref().map_or_else(|| self.st.app_name(&app), base);
        let c = Closed { app, folder, name };
        self.st.closed.retain(|o| *o != c);
        self.st.closed.insert(0, c);
        self.st.closed.truncate(CLOSED);
    }
    pub fn reopen(&mut self, n: usize) {
        if n < self.st.closed.len() {
            let c = self.st.closed.remove(n);
            self.close(false);
            self.expect();
            self.start_seat(c.app, c.folder);
        }
    }
    fn start_seat(&mut self, app: String, folder: Option<String>) {
        self.starts(&app);
        util::thread("launch", move || {
            match folder {
                Some(f) => util::open(&f),
                None => apps::launch(&app, false),
            };
        });
    }

    // Other screens, other places.

    /// Remember where everything is, unless Windows is moving it about.
    pub fn note_places(&mut self) {
        if !self.st.cfg.general.places || self.waiting(Tick::Places) || self.waiting(Tick::Display) {
            return;
        }
        let now = screens();
        if self.desk.screens.is_empty() {
            self.desk.screens.clone_from(&now);
        }
        if now != self.desk.screens {
            return;
        }
        let seen: Vec<_> = self.st.wins.iter().filter_map(|w| Some((w.hwnd, wins::place(w.hwnd)?))).collect();
        let d = &mut self.desk;
        let mut of = match d.places.iter().position(|p| p.0 == now) {
            Some(i) => d.places.remove(i).1,
            None => HashMap::new(),
        };
        of.retain(|h, _| wins::exists(*h));
        of.extend(seen);
        // The ones used last are at the end.
        d.places.push((now, of));
        if d.places.len() > DESKS {
            d.places.remove(0);
        }
    }
    /// Screens may have come or gone. Windows moves things about by itself for a moment.
    pub fn screens_changed(&mut self) {
        if screens() != self.desk.screens {
            self.later(Tick::Places, 1500);
        }
    }
    pub fn return_places(&mut self) {
        let now = screens();
        let of = self.desk.places.iter().find(|p| p.0 == now).map(|p| p.1.clone()).filter(|_| self.st.cfg.general.places && now != self.desk.screens);
        for (h, p) in of.into_iter().flatten() {
            // One that is minimised stays so.
            if wins::place(h).is_some_and(|q| q != p) {
                wins::put(h, &p);
            }
        }
        self.desk.screens = now;
    }

    // Scenes.

    pub fn save_scene(&mut self, name: String) {
        let st = &self.st;
        // Only what can be started again.
        let can = |id: &str| st.app(id).is_some() || id.contains(":\\") || id == EXPLORER;
        let seat = |w: &wins::Win| Some(Seat { app: st.owner.get(&w.hwnd).filter(|id| can(id))?.clone(), folder: st.folders.get(&w.hwnd).cloned(), place: wins::place(w.hwnd)? });
        let seats: Vec<Seat> = st.wins.iter().filter_map(seat).collect();
        let n = seats.len() as u64;
        self.close(true);
        if n == 0 {
            return self.say(tr("No windows are open"), "");
        }
        self.st.scenes.retain(|s| s.name.to_lowercase() != name.to_lowercase());
        self.st.scenes.push(Scene { name: name.clone(), seats });
        self.keep_scenes();
        self.say(&tr("Scene saved: {}").replace("{}", &name), &plural(n, "window", "windows"));
    }
    pub fn delete_scene(&mut self, name: &str) {
        self.st.scenes.retain(|s| s.name != name);
        self.keep_scenes();
        let q = self.st.draft(Field::Search).to_string();
        self.st.results = crate::search::refresh(&self.st, &q, &self.st.results);
        self.dirty |= topic::SEARCH;
    }
    fn keep_scenes(&mut self) {
        if let Err(e) = store::save(&file("scenes.json"), &self.st.scenes) {
            self.say(tr("That did not work"), &e.to_string());
        }
    }
    pub fn play_scene(&mut self, name: &str) {
        let Some(seats) = self.st.scenes.iter().find(|s| s.name == name).map(|s| s.seats.clone()) else { return };
        self.close(false);
        let open: Vec<_> = self.st.wins.iter().map(|w| (self.st.owner.get(&w.hwnd).cloned().unwrap_or_default(), self.st.folders.get(&w.hwnd).cloned())).collect();
        let at: Vec<Option<isize>> = seated(&seats, &open).into_iter().map(|n| Some(self.st.wins[n?].hwnd)).collect();
        self.desk.known = self.st.wins.iter().map(|w| w.hwnd).collect();
        self.desk.waiting.clear();
        self.desk.until = Some(Instant::now() + Duration::from_secs(90));
        // The one in front comes last.
        for (seat, h) in seats.into_iter().zip(&at).rev() {
            match h {
                Some(h) => {
                    wins::put(*h, &seat.place);
                    wins::raise(*h);
                }
                None => {
                    self.start_seat(seat.app.clone(), seat.folder.clone());
                    self.desk.waiting.push(seat);
                }
            }
        }
        if let Some(Some(h)) = at.first() {
            wins::activate(*h);
        }
    }
    /// New windows go to the seats of the scene that wait for them.
    fn take_seats(&mut self) {
        let d = &mut self.desk;
        if d.waiting.is_empty() {
            return;
        }
        if d.until.is_none_or(|t| t < Instant::now()) {
            return d.waiting.clear();
        }
        for w in &self.st.wins {
            if d.known.contains(&w.hwnd) {
                continue;
            }
            d.known.push(w.hwnd);
            let Some(app) = self.st.owner.get(&w.hwnd) else { continue };
            let its = |s: &Seat, sure: bool| s.app == *app && (!sure || s.folder.as_deref().is_some_and(|f| w.title.starts_with(&base(f))));
            if let Some(i) = [true, false].into_iter().find_map(|sure| d.waiting.iter().position(|s| its(s, sure))) {
                let seat = d.waiting.remove(i);
                wins::put(w.hwnd, &seat.place);
                d.again.push((w.hwnd, seat.place));
            }
        }
        if !d.again.is_empty() {
            self.after(Tick::Scene, 1200);
        }
    }
    pub fn settle_scene(&mut self) {
        for (h, p) in std::mem::take(&mut self.desk.again) {
            if wins::place(h).is_some_and(|q| q != p) {
                wins::put(h, &p);
            }
        }
    }
}
