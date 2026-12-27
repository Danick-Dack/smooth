//! What Claude Code is doing in each of its sessions, from what its hooks tell.
use crate::agents::{Agent, Phase};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Step {
    #[default]
    Idle,
    Working,
    Question,
    Approval,
    Done,
    Failed,
}

/// One session, the way it is kept in a file between two hooks.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    pub id: String,
    pub title: String,
    pub project: String,
    pub run: String,
    pub step: Step,
    /// Unix seconds.
    pub at: i64,
    /// Claude Code writes here as long as it goes on.
    pub transcript: String,
}

/// The hooks that are needed, and for which tools.
pub const HOOKS: [(&str, &str); 9] = [
    ("UserPromptSubmit", ""),
    ("PermissionRequest", ""),
    ("PreToolUse", "AskUserQuestion"),
    ("PostToolUse", "AskUserQuestion"),
    ("Interrupt", ""),
    ("Stop", ""),
    ("StopFailure", ""),
    ("SessionStart", ""),
    ("SessionEnd", ""),
];

pub enum News {
    Now(Session),
    Over,
}

/// The name of the session a hook speaks of, if it can be the name of a file.
pub fn id(v: &Value) -> Option<&str> {
    v["session_id"].as_str().filter(|s| (1..=80).contains(&s.len()) && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'))
}

/// What a hook tells. `None` if it changes nothing.
pub fn hear(v: &Value, was: Option<Session>, now: i64) -> Option<News> {
    let text = |k: &str| v[k].as_str().unwrap_or_default();
    let event = text("hook_event_name");
    let helper = !text("agent_id").is_empty();
    let step = match event {
        "SessionEnd" => return Some(News::Over),
        "UserPromptSubmit" => Step::Working,
        "PermissionRequest" | "PreToolUse" if text("tool_name") == "AskUserQuestion" => Step::Question,
        "PermissionRequest" => Step::Approval,
        "PostToolUse" => Step::Working,
        _ if helper => return None,
        "Stop" => Step::Done,
        "StopFailure" => Step::Failed,
        "Interrupt" | "SessionStart" if was.is_some() => Step::Idle,
        _ => return None,
    };
    let mut s = was.unwrap_or_default();
    s.id = id(v)?.into();
    if s.project.is_empty() {
        s.project = text("cwd").trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or_default().into();
    }
    if event == "UserPromptSubmit" {
        let name = Some(text("session_title")).filter(|t| !t.is_empty());
        let asked = text("prompt").lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with(['<', '[']));
        if let Some(t) = name.or(asked) {
            s.title = t.chars().take(80).collect();
        }
        s.run = format!("{}{now}", text("prompt_id"));
    }
    (s.step, s.at, s.transcript) = (step, now, text("transcript_path").into());
    Some(News::Now(s))
}

/// As an agent for the pill. `written`: when its transcript was last written to.
pub fn agent(s: &Session, written: Option<i64>, now: i64) -> Option<Agent> {
    if now - s.at.max(written.unwrap_or(0)) > 86400 {
        return None;
    }
    let phase = match s.step {
        // Nobody tells when the permission was given, but the work goes on.
        Step::Question | Step::Approval if written.is_some_and(|w| w > s.at + 3) => Phase::Working,
        Step::Working if now - s.at.max(written.unwrap_or(0)) > 1800 => Phase::Idle,
        Step::Working => Phase::Working,
        Step::Question => Phase::Question,
        Step::Approval => Phase::Approval,
        Step::Done => Phase::Done,
        Step::Failed => Phase::Failed,
        Step::Idle => Phase::Idle,
    };
    let title = if s.title.is_empty() { "Claude Code".into() } else { s.title.clone() };
    Some(Agent { id: format!("{CLAUDE}{}", s.id), title, project: s.project.clone(), run: s.run.clone(), phase })
}
/// Tells the sessions of Claude Code from the threads of T3 Code.
pub const CLAUDE: &str = "claude:";

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn after(events: &[Value]) -> Option<Session> {
        events.iter().fold(None, |was, v| match hear(v, was.clone(), 100) {
            Some(News::Now(s)) => Some(s),
            Some(News::Over) => None,
            None => was,
        })
    }
    fn e(name: &str) -> Value {
        json!({"session_id": "a-1", "hook_event_name": name, "cwd": "C:\\work\\site\\", "transcript_path": "t", "prompt": "\n<x>\nFix the menu\nplease", "prompt_id": "p"})
    }
    #[test]
    fn a_session_from_start_to_end() {
        let s = after(&[e("UserPromptSubmit")]).unwrap();
        assert_eq!((s.title.as_str(), s.project.as_str(), s.step), ("Fix the menu", "site", Step::Working));
        let step = |v: &[Value]| after(v).map(|s| s.step);
        assert_eq!(step(&[e("UserPromptSubmit"), e("PermissionRequest")]), Some(Step::Approval));
        assert_eq!(step(&[e("UserPromptSubmit"), e("Stop")]), Some(Step::Done));
        assert_eq!(after(&[e("UserPromptSubmit"), e("Stop")]).unwrap().title, "Fix the menu", "the title stays");
        assert_eq!(step(&[e("UserPromptSubmit"), e("SessionEnd")]), None);
        assert_eq!(step(&[e("SessionStart")]), None, "opening one is no work");
        let mut ask = e("PreToolUse");
        ask["tool_name"] = "AskUserQuestion".into();
        assert_eq!(step(&[e("UserPromptSubmit"), ask]), Some(Step::Question));
        let mut helper = e("Stop");
        helper["agent_id"] = "x".into();
        assert_eq!(step(&[e("UserPromptSubmit"), helper]), Some(Step::Working));
    }
    #[test]
    fn a_strange_name_is_no_file() {
        for bad in ["", "..\\x", "a/b", "C:x"] {
            assert_eq!(id(&json!({ "session_id": bad })), None, "{bad}");
        }
    }
    #[test]
    fn silence_and_going_on() {
        let s = Session { id: "a".into(), step: Step::Approval, at: 1000, ..Default::default() };
        let phase = |s: &Session, w, now| agent(s, w, now).map(|a| a.phase);
        assert_eq!(phase(&s, Some(1001), 1010), Some(Phase::Approval));
        assert_eq!(phase(&s, Some(1009), 1010), Some(Phase::Working));
        let w = Session { step: Step::Working, ..s };
        assert_eq!((phase(&w, Some(1000), 1500), phase(&w, Some(1000), 9000), phase(&w, None, 99_999)), (Some(Phase::Working), Some(Phase::Idle), None));
    }
}
