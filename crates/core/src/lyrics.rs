//! The words of a song, line by line in time, as LRCLIB hands them out.
use crate::search::encode;
use serde_json::Value;

/// When a line begins, in seconds, and the line.
pub type Lines = Vec<(f64, String)>;

/// `[01:02.50] words`; one line of words can have several times.
pub fn parse(lrc: &str) -> Lines {
    let mut out: Lines = vec![];
    for l in lrc.lines() {
        let (mut rest, mut times) = (l.trim(), vec![]);
        while let Some((tag, after)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
            let time = tag.split_once(':').and_then(|(m, s)| Some(m.parse::<u32>().ok()? as f64 * 60.0 + s.parse::<f64>().ok().filter(|s| (0.0..60.0).contains(s))?));
            let Some(t) = time else { break };
            times.push(t);
            rest = after.trim_start();
        }
        out.extend(times.into_iter().map(|t| (t, rest.trim().to_string())));
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

/// The line that is sung at `t`, and when the next one begins.
pub fn at(lines: &Lines, t: f64) -> (Option<&str>, Option<f64>) {
    let n = lines.partition_point(|l| l.0 <= t);
    (n.checked_sub(1).map(|i| lines[i].1.as_str()).filter(|l| !l.is_empty()), lines.get(n).map(|l| l.0))
}

/// Artist and title without what video sites add to them.
pub fn clean(artist: &str, title: &str) -> (String, String) {
    const NOISE: [&str; 12] = ["official", "video", "audio", "lyric", "remaster", "visualizer", "клип", "премьера", "текст", "feat", "ft.", "prod"];
    let mut t = String::new();
    let mut rest = title;
    while let Some(i) = rest.find(['(', '[']) {
        let end = rest[i..].find([')', ']']).map_or(rest.len(), |e| i + e + 1);
        let inside = rest[i..end].to_lowercase();
        t += if NOISE.iter().any(|n| inside.contains(n)) { &rest[..i] } else { &rest[..end] };
        rest = &rest[end..];
    }
    t += rest;
    let channel = artist.trim().trim_end_matches(" - Topic").trim_end_matches("VEVO").trim();
    let (a, t) = match t.split_once(" - ").or_else(|| t.split_once(" — ")) {
        Some((a, t)) if !a.trim().is_empty() && !t.trim().is_empty() => (a, t.to_string()),
        _ => (channel, t.clone()),
    };
    (a.trim().into(), t.split_whitespace().collect::<Vec<_>>().join(" "))
}

pub fn url(artist: &str, title: &str) -> String {
    format!("https://lrclib.net/api/search?artist_name={}&track_name={}", encode(artist), encode(title))
}
/// The answer to a search. A recording of another length would be out of step.
pub fn choose(json: &str, duration: f64) -> Option<Lines> {
    let v: Value = serde_json::from_str(json).ok()?;
    let off = |x: &Value| (x["duration"].as_f64().unwrap_or(0.0) - duration).abs();
    let best = v.as_array()?.iter().filter(|x| x["syncedLyrics"].as_str().is_some_and(|l| !l.is_empty())).filter(|x| duration <= 0.0 || off(x) < 4.0).min_by(|a, b| off(a).total_cmp(&off(b)))?;
    Some(parse(best["syncedLyrics"].as_str()?)).filter(|l| !l.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lines_in_time() {
        let l = parse("[ti:Test]\n[00:10.50] two\n[00:01.00][00:20.00] one\n[00:15.00]\nnothing\n[xx:1] no\n[00:99] no");
        assert_eq!(l.len(), 4);
        assert_eq!(at(&l, 0.5), (None, Some(1.0)));
        assert_eq!(at(&l, 12.0), (Some("two"), Some(15.0)));
        assert_eq!(at(&l, 16.0), (None, Some(20.0)), "a pause");
        assert_eq!(at(&l, 99.0), (Some("one"), None));
        assert_eq!(at(&vec![], 1.0), (None, None));
    }
    #[test]
    fn names_from_video_sites() {
        let c = |a: &str, t: &str| clean(a, t);
        assert_eq!(c("Somebody - Topic", "A Song"), ("Somebody".into(), "A Song".into()));
        assert_eq!(c("Channel", "Band - Song (Official Video) [Lyrics]"), ("Band".into(), "Song".into()));
        assert_eq!(c("Band", "Song (Part 2)"), ("Band".into(), "Song (Part 2)".into()));
        assert_eq!(c("Band", "Song (official"), ("Band".into(), "Song".into()));
    }
    #[test]
    fn only_a_recording_of_the_same_length() {
        let j = r#"[{"duration":100,"syncedLyrics":"[00:01.00] a"},{"duration":201,"syncedLyrics":"[00:01.00] b"},{"duration":200,"syncedLyrics":null}]"#;
        assert_eq!(choose(j, 200.0).unwrap()[0].1, "b");
        assert_eq!(choose(j, 300.0), None);
        assert_eq!((choose("[]", 1.0), choose("{", 1.0), choose("{}", 1.0)), (None, None, None));
    }
}
