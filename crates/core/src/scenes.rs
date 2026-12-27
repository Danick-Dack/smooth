//! Scenes: programs that are opened together, each window in its place. And which window goes where.
use serde::{Deserialize, Serialize};

/// Where a window is on the desktop, in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub maximized: bool,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Seat {
    pub app: String,
    /// What a window of Explorer shows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    pub place: Place,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Scene {
    pub name: String,
    /// Front to back.
    pub seats: Vec<Seat>,
}

/// `scene Study` → `Study`; `scene` alone → an empty name.
pub fn asked(query: &str) -> Option<&str> {
    let q = query.trim();
    let word = q.split_whitespace().next()?;
    ["scene", "сцена", "сахна"].contains(&word.to_lowercase().as_str()).then(|| q[word.len()..].trim())
}
/// A window for each seat, as far as there are any: the window's number in the list. Windows of Explorer
/// that show the right folder come first.
pub fn seated(seats: &[Seat], windows: &[(String, Option<String>)]) -> Vec<Option<usize>> {
    let mut out = vec![None; seats.len()];
    for exact in [true, false] {
        for (s, seat) in seats.iter().enumerate() {
            if out[s].is_none() {
                // Another folder is another thing.
                let fits = |w: &(String, Option<String>)| w.0 == seat.app && if exact { w.1 == seat.folder } else { seat.folder.is_none() };
                out[s] = (0..windows.len()).find(|n| fits(&windows[*n]) && !out.contains(&Some(*n)));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names() {
        assert_eq!((asked("scene Study"), asked(" Сцена  Моя учёба "), asked("сцена")), (Some("Study"), Some("Моя учёба"), Some("")));
        assert_eq!((asked("scenery"), asked("")), (None, None));
    }
    #[test]
    fn every_window_once() {
        let seat = |app: &str, folder: Option<&str>| Seat { app: app.into(), folder: folder.map(Into::into), place: Place { x: 0, y: 0, w: 1, h: 1, maximized: false } };
        let win = |app: &str, folder: Option<&str>| (app.to_string(), folder.map(str::to_string));
        let seats = [seat("code", None), seat("files", Some("C:\\a")), seat("code", None), seat("files", Some("C:\\b"))];
        let open = [win("files", Some("C:\\b")), win("code", None), win("chat", None), win("files", Some("C:\\c"))];
        assert_eq!(seated(&seats, &open), [Some(1), None, None, Some(0)]);
    }
}
