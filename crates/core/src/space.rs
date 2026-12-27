//! Where the space on the disk went, from one look a day.
use crate::date::Date;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Look {
    pub day: Date,
    pub free: u64,
    /// Folder → bytes in it.
    pub folders: BTreeMap<String, u64>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Story {
    /// How long ago the look was that this is compared with.
    pub days: i64,
    /// How much more is free; below zero: less.
    pub free: i64,
    /// The folder that has grown most, and by how much.
    pub most: Option<(String, u64)>,
}
/// Smaller changes happen by themselves.
const NOTABLE: u64 = 50 << 20;

/// One look a day, for five weeks.
pub fn keep(looks: &mut Vec<Look>, new: Look) {
    let oldest = new.day.add(-35);
    looks.retain(|l| l.day != new.day && l.day >= oldest);
    looks.push(new);
    looks.sort_by_key(|l| l.day.days());
}
/// The last look against the one closest to a week before it.
pub fn story(looks: &[Look]) -> Option<Story> {
    let last = looks.last()?;
    let ago = |l: &Look| last.day.days() - l.day.days();
    let then = looks.iter().filter(|l| ago(l) > 0).min_by_key(|l| (ago(l) - 7).abs())?;
    let grown = last.folders.iter().map(|(f, n)| (f.clone(), n.saturating_sub(then.folders.get(f).copied().unwrap_or(0))));
    Some(Story { days: ago(then), free: last.free as i64 - then.free as i64, most: grown.filter(|g| g.1 >= NOTABLE).max_by_key(|g| g.1) })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_week() {
        let day = Date::new(2026, 12, 20);
        let gb = |n: u64| n << 30;
        let look = |n: i64, free: u64, downloads: u64| Look { day: day.add(n), free: gb(free), folders: BTreeMap::from([("D".into(), gb(downloads)), ("W".into(), gb(9))]) };
        let mut v = vec![];
        keep(&mut v, look(0, 100, 5));
        assert_eq!(story(&v), None);
        keep(&mut v, look(1, 99, 5));
        assert_eq!(story(&v), Some(Story { days: 1, free: -(gb(1) as i64), most: None }));
        keep(&mut v, look(7, 82, 17));
        assert_eq!(story(&v), Some(Story { days: 7, free: -(gb(18) as i64), most: Some(("D".into(), gb(12))) }));
        keep(&mut v, look(7, 90, 6));
        assert_eq!((v.len(), story(&v).unwrap().most), (3, Some(("D".into(), gb(1)))), "a second look on one day replaces the first");
        keep(&mut v, look(60, 90, 6));
        assert_eq!(v.len(), 1);
    }
}
