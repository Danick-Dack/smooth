//! What happens on GitHub to one's own pull requests, and to the main branches of one's repositories.
use serde_json::Value;

pub const QUERY: &str = "query{viewer{pullRequests(first:20,orderBy:{field:UPDATED_AT,direction:DESC}){nodes{title url state commits(last:1){nodes{commit{statusCheckRollup{state}}}}}}repositories(first:15,ownerAffiliations:OWNER,orderBy:{field:PUSHED_AT,direction:DESC}){nodes{name url defaultBranchRef{target{... on Commit{statusCheckRollup{state}}}}}}}}";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Open,
    Merged,
    Closed,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Build {
    pub title: String,
    pub url: String,
    pub state: State,
    /// The checks have failed.
    pub failed: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum News {
    Failed,
    Merged,
    Closed,
}

/// `None` for anything that is not an answer to `QUERY`.
pub fn read(json: &str) -> Option<Vec<Build>> {
    let v: Value = serde_json::from_str(json).ok()?;
    let me = v.pointer("/data/viewer")?;
    let list = |of: &str| me.pointer(&format!("/{of}/nodes")).and_then(Value::as_array);
    let text = |v: &Value, k: &str| v[k].as_str().map(str::to_string);
    let failed = |v: &Value, at: &str| v.pointer(at).and_then(Value::as_str).is_some_and(|s| matches!(s, "FAILURE" | "ERROR"));
    let mut out = vec![];
    for p in list("pullRequests")? {
        let state = match p["state"].as_str() {
            Some("MERGED") => State::Merged,
            Some("CLOSED") => State::Closed,
            _ => State::Open,
        };
        out.push(Build { title: text(p, "title")?, url: text(p, "url")?, state, failed: failed(p, "/commits/nodes/0/commit/statusCheckRollup/state") });
    }
    for r in list("repositories")? {
        out.push(Build { title: text(r, "name")?, url: text(r, "url")? + "/actions", state: State::Open, failed: failed(r, "/defaultBranchRef/target/statusCheckRollup/state") });
    }
    // Opened by a click, so nothing but GitHub.
    out.retain(|b| b.url.starts_with("https://github.com/"));
    Some(out)
}
/// What has changed since the last look. What was not there then is no news.
pub fn news<'a>(was: &[Build], now: &'a [Build]) -> Vec<(News, &'a Build)> {
    let mut out = vec![];
    for n in now {
        let Some(w) = was.iter().find(|w| w.url == n.url) else { continue };
        match n.state {
            State::Merged if w.state != State::Merged => out.push((News::Merged, n)),
            State::Closed if w.state == State::Open => out.push((News::Closed, n)),
            State::Open if n.failed && !w.failed => out.push((News::Failed, n)),
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_and_compares() {
        let answer = |state: &str, checks: &str, main: &str| {
            format!(
                r#"{{"data":{{"viewer":{{"pullRequests":{{"nodes":[{{"title":"Fix","url":"https://github.com/a/b/pull/1","state":"{state}","commits":{{"nodes":[{{"commit":{{"statusCheckRollup":{checks}}}}}]}}}}]}},"repositories":{{"nodes":[{{"name":"b","url":"https://github.com/a/b","defaultBranchRef":{{"target":{{"statusCheckRollup":{main}}}}}}},{{"name":"empty","url":"https://github.com/a/empty","defaultBranchRef":null}}]}}}}}}}}"#
            )
        };
        let (bad, good) = (r#"{"state":"FAILURE"}"#, r#"{"state":"SUCCESS"}"#);
        let of = |s: &str, c: &str, m: &str| read(&answer(s, c, m)).unwrap();
        let start = of("OPEN", "null", good);
        assert_eq!(start.len(), 3);
        let told = |was: &[Build], now: &[Build]| news(was, now).iter().map(|n| (n.0, n.1.title.clone())).collect::<Vec<_>>();
        assert_eq!(told(&start, &of("OPEN", bad, bad)), [(News::Failed, "Fix".into()), (News::Failed, "b".into())]);
        assert_eq!(told(&start, &of("MERGED", good, good)), [(News::Merged, "Fix".into())]);
        assert_eq!(told(&start, &of("CLOSED", bad, good)), [(News::Closed, "Fix".into())]);
        assert!(told(&of("OPEN", bad, good), &of("OPEN", bad, good)).is_empty() && told(&[], &of("MERGED", bad, bad)).is_empty());
        assert!(read("{}").is_none() && read("<html>").is_none());
    }
}
