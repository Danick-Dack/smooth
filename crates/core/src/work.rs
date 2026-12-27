//! What the plan of Claude is spent on, by day and project, from the transcripts of Claude Code on this computer.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// What one transcript adds up to, and how far it was read.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tally {
    pub read: u64,
    /// Where it was at last.
    pub project: String,
    /// The last answer counted: it is written down once for each of its parts.
    pub last: String,
    /// By project, and by local day, counted from 1970.
    pub days: BTreeMap<String, BTreeMap<i64, f64>>,
}

impl Tally {
    /// Goes on with what was added. `text` ends with a whole line.
    pub fn add(&mut self, text: &str, local: impl Fn(i64) -> i64) {
        for l in text.lines() {
            if self.project.is_empty() && l.contains("\"cwd\"") {
                if let Some(d) = serde_json::from_str::<Value>(l).ok().as_ref().and_then(|v| v["cwd"].as_str()) {
                    self.project = d.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or_default().into();
                }
            }
            if !l.contains("\"usage\"") || !l.contains("\"assistant\"") {
                continue;
            }
            let Ok(v) = serde_json::from_str::<Value>(l) else { continue };
            if let Some(p) = touched(l) {
                self.project = p;
            }
            let m = &v["message"];
            let (Some(id), Some(at)) = (m["id"].as_str(), crate::usage::moment(&v["timestamp"])) else { continue };
            if id == self.last {
                continue;
            }
            self.last = id.into();
            *self.days.entry(self.project.clone()).or_default().entry(local(at).div_euclid(crate::date::DAY)).or_default() += weight(&m["usage"], m["model"].as_str().unwrap_or_default());
        }
    }
}

/// Many work from one folder on all they have. Then the files that are touched tell the project: `Projects/<name>/…`.
fn touched(line: &str) -> Option<String> {
    const HOMES: [&str; 3] = ["Проекты", "Projects", "projects"];
    HOMES.iter().find_map(|h| {
        line.match_indices(h).find_map(|(i, _)| {
            let before = line[..i].chars().next_back();
            let rest = &line[i + h.len()..];
            let name = rest.trim_start_matches(['/', '\\']);
            let end = name.find(['/', '\\', '"', '\'', ' ', '\n'])?;
            // A folder, not a word in a sentence, and not where Claude Code keeps its own things.
            let inside = name[end..].starts_with(['/', '\\']) && name.len() < rest.len() && before.is_none_or(|c| !c.is_alphanumeric());
            let name = &name[..end];
            (inside && !name.is_empty() && !name.contains("--") && !name.contains([':', '*', '$', '<', '{', '.'])).then(|| name.to_string())
        })
    })
}

/// Tokens by what they cost next to each other. What the plan really counts is not published, so only shares are shown.
fn weight(u: &Value, model: &str) -> f64 {
    let n = |k: &str| u[k].as_f64().unwrap_or(0.0);
    let tokens = n("input_tokens") + n("cache_creation_input_tokens") * 1.25 + n("cache_read_input_tokens") * 0.1 + n("output_tokens") * 5.0;
    tokens
        * match model {
            m if m.contains("opus") || m.contains("fable") => 5.0,
            m if m.contains("haiku") => 1.0,
            _ => 3.0,
        }
}

/// Seven days up to today, each as a share of the busiest one, and the projects by their share of it all.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Week {
    pub days: [f32; 7],
    pub projects: Vec<(String, f32)>,
}
pub fn week<'a>(all: impl Iterator<Item = &'a Tally>, today: i64) -> Week {
    let (mut days, mut projects) = ([0.0f64; 7], BTreeMap::<&str, f64>::new());
    for t in all {
        for (p, by_day) in &t.days {
            for (d, w) in by_day.range(today - 6..=today) {
                days[(d - today + 6) as usize] += w;
                *projects.entry(p).or_default() += w;
            }
        }
    }
    let (top, sum) = (days.iter().copied().fold(0.0, f64::max), days.iter().sum::<f64>());
    if sum <= 0.0 {
        return Week::default();
    }
    let mut v: Vec<_> = projects.into_iter().map(|(p, w)| (p.to_string(), (w / sum) as f32)).collect();
    v.sort_by(|a, b| b.1.total_cmp(&a.1));
    Week { days: days.map(|d| (d / top) as f32), projects: v }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn counts_each_answer_once() {
        let l = |id: &str, day: u32, out: u32| {
            format!(r#"{{"type":"assistant","cwd":"C:\\a\\shop","timestamp":"1970-01-{day:02}T01:00:00Z","message":{{"id":"{id}","model":"claude-opus-9","usage":{{"output_tokens":{out}}}}}}}"#)
        };
        let mut t = Tally::default();
        t.add(&[l("x", 9, 10), l("x", 9, 10), "broken \"usage\" \"assistant\"".into()].join("\n"), |t| t);
        assert_eq!((t.project.as_str(), t.days["shop"].get(&8)), ("shop", Some(&250.0)));
        t.add(&[l("x", 9, 10), l("y", 10, 30)].join("\n"), |t| t);
        assert_eq!(t.days["shop"].values().copied().collect::<Vec<_>>(), [250.0, 750.0]);
        let other = Tally { days: [("b".to_string(), [(9, 1000.0), (1, 5.0)].into())].into(), ..Default::default() };
        let w = week([&t, &other].into_iter(), 9);
        assert_eq!(w.projects, [("b".to_string(), 0.5), ("shop".to_string(), 0.5)]);
        assert_eq!((w.days[6], w.days[5], w.days[0]), (1.0, 250.0 / 1750.0, 0.0));
        assert_eq!(week([].into_iter(), 9), Week::default());
    }
    #[test]
    fn the_files_tell_the_project() {
        let t = |s: &str| touched(s);
        assert_eq!(t(r#"{"file_path":"C:\\\\me\\\\Проекты\\\\smooth\\\\src\\\\a.rs"}"#).as_deref(), Some("smooth"));
        assert_eq!(t(r#"{"command":"cd \"C:/me/Projects/shop/src\""}"#).as_deref(), Some("shop"));
        for no in ["my Projects are many", r"C:\\u\\.claude\\projects\\C--Users-me\\x.jsonl", "/projects/", "subprojects/a/b", "Проекты/*/x"] {
            assert_eq!(t(no), None, "{no}");
        }
    }
}
