//! News from the computer and from GitHub that the pill passes on.
use crate::app::{file, App, Tick};
use crate::jobs;
use crate::state::*;
use crate::views::topic;
use smooth_core::builds::{self, Build, News};
use smooth_core::i18n::tr;
use smooth_core::store;
use smooth_platform::{audio, commands, util, wins};

/// How often to ask GitHub, and when to look whether it is time to look at the disk, in milliseconds.
const BUILDS: u64 = 5 * 60_000;
const SPACE: u64 = 60 * 60_000;
/// What a program ends with that was stopped with Ctrl+C or with its terminal.
const STOPPED: u32 = 0xC000_013A;

impl App {
    /// A command that took a while is done.
    pub fn command_ended(&mut self, e: commands::Ended) {
        let front = wins::pid(util::hwnd(wins::foreground()));
        if e.code == STOPPED || front == e.terminal || !self.st.cfg.alerts.commands || self.quiet() || self.game {
            return;
        }
        let app = self.st.wins.iter().find(|w| w.pid == e.terminal).and_then(|w| self.st.owner.get(&w.hwnd)).cloned().unwrap_or_default();
        let how = if e.code == 0 { tr("Finished").to_string() } else { tr("Failed with code {}").replace("{}", &(e.code as i32).to_string()) };
        self.say(&e.name, &format!("{how} · {}", smooth_core::i18n::exact(e.secs)));
        if let Some(t) = &mut self.st.toast {
            // A click brings the terminal forward.
            (t.note.app, t.note.aumid) = (self.st.names.get(&app).cloned().unwrap_or_default(), app);
        }
    }
    /// What starts with Windows, now and after each change. The first list is taken as it is.
    pub fn startup(&mut self, now: Vec<String>) {
        let known = file("autostart.json");
        if known.exists() {
            let was: Vec<String> = store::load(&known);
            if was == now {
                return;
            }
            let new: Vec<_> = now.iter().filter(|n| !was.contains(n)).cloned().collect();
            if !new.is_empty() && self.st.cfg.alerts.startup {
                self.say(tr("New in autostart"), &new.join(", "));
                if let Some(t) = &mut self.st.toast {
                    t.to = To::Link("ms-settings:startupapps".into());
                }
            }
        }
        let _ = store::save(&known, &now);
    }
    pub fn ask_builds(&mut self) {
        if self.st.cfg.alerts.builds {
            if self.at_work() {
                jobs::builds(&self.link);
            }
            self.after(Tick::Builds, BUILDS);
        } else {
            self.builds = None;
        }
    }
    pub fn builds(&mut self, now: Vec<Build>) {
        // Told once it is quiet no more.
        if self.quiet() || self.game {
            return;
        }
        let Some(was) = self.builds.replace(now) else { return };
        let news = builds::news(&was, self.builds.as_ref().unwrap());
        let Some((what, b)) = news.first().map(|n| (n.0, n.1.clone())) else { return };
        let more = if news.len() > 1 { format!(" · +{}", news.len() - 1) } else { String::new() };
        let what = match what {
            News::Failed => tr("The checks have failed"),
            News::Merged => tr("The pull request is merged"),
            News::Closed => tr("The pull request was closed"),
        };
        self.say(&b.title, &format!("{what}{more}"));
        if let Some(t) = &mut self.st.toast {
            t.to = To::Link(b.url);
        }
    }
    /// Once a day, when nobody needs the computer for a game and it does not run on its last battery.
    pub fn look_at_space(&mut self) {
        if self.st.cfg.general.space {
            jobs::space(&self.link, self.at_work() && !self.game && !self.st.saving());
            self.after(Tick::Space, SPACE);
        } else {
            self.st.space = None;
        }
    }
    /// Music goes down while whoever has the microphone plays something too.
    pub fn hush(&mut self) {
        // Two copies would turn it down twice.
        if self.run.trial || self.run.hands_off {
            return;
        }
        let talkers = if self.st.cfg.general.hush { self.st.in_use.microphone.clone() } else { vec![] };
        let players = if talkers.is_empty() { vec![] } else { self.st.players.iter().map(|p| p.app.clone()).collect() };
        if self.hushed != (talkers.clone(), players.clone()) {
            self.hushed = (talkers.clone(), players.clone());
            let _ = self.to.audio.send(audio::Cmd::Hush(talkers, players));
        }
    }
    /// Nobody else would turn it up again.
    pub fn end_hush(&self) {
        let _ = self.to.audio.send(audio::Cmd::Hush(vec![], vec![]));
        for _ in 0..30 {
            if self.run.trial || !audio::hushed_file().exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
    /// Who holds a file or folder is known.
    pub fn holders(&mut self, path: String, all: Vec<smooth_platform::holders::Holder>, at: crate::acts::At) {
        if all.is_empty() {
            let name = std::path::Path::new(&path).file_name().unwrap_or_default().to_string_lossy().into_owned();
            return self.say(tr("No program is using it"), &name);
        }
        self.st.holders = all;
        self.dirty |= topic::VIEW;
        self.open_menu(What::Menu(Menu::Holders(path)), at.monitor, at.x, at.y);
    }
}
