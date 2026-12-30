//! Screenshots and screen recordings among the results of the input window (`specs/15-shots.md`), without any call to
//! the operating system. `docs/15-shots/design.md` says how the parts fit together.
//!
//! Types with names of files, programs or text from pictures print nothing of them (SAFE-1505).
#![forbid(unsafe_code)]

pub mod class;
pub mod index;
pub mod query;
pub mod record;
pub mod texts;
pub mod wire;

use serde::{Deserialize, Serialize};
use std::fmt;

/// Milliseconds since the Unix epoch.
pub type Time = i64;

/// Where a picture or a film is.
#[derive(Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Place {
    /// The full path as Windows has it, in UTF-16.
    File(Vec<u16>),
    /// An item of the clipboard history.
    Clip(u64),
}

impl fmt::Debug for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Place::File(p) => write!(f, "File({})", p.len()),
            Place::Clip(id) => write!(f, "Clip({id})"),
        }
    }
}

/// What it is (2.2 of the spec).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Class {
    Shot,
    LongShot,
    Film,
    Picture,
}

/// A file that keeps its number when it is renamed or moved on its drive.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct FileId {
    pub volume: u64,
    pub file: u128,
}

/// Whose text it is. The text of a file that was changed is not that of the file any more.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TextKey {
    Clip(u64),
    File { id: FileId, size: u64, modified: Time },
}

/// Makes room for one more without the half-empty space a growing list usually has: these lists are always in memory
/// (PERF-1504).
fn room<T>(list: &mut Vec<T>) {
    if list.len() == list.capacity() {
        list.reserve_exact(list.len() / 16 + 8);
    }
}

/// What the tests of the parts share.
#[cfg(test)]
mod tests {
    use crate::class::{Facts, Folder};
    use crate::query::{Calendar, Day};
    use crate::record::Own;
    use crate::{Class, FileId, Place, TextKey, Time};

    pub const HOUR: Time = 3_600_000;
    pub const DAY: Time = 24 * HOUR;

    pub fn day(year: i32, month: u8, day: u8) -> Day {
        Day { year, month, day }
    }

    /// Eight hours ahead of Greenwich. One day can have 23 hours and one 25.
    #[derive(Clone, Copy)]
    pub struct Fake {
        pub today: Day,
        pub shorter: Option<Day>,
        pub longer: Option<Day>,
    }

    impl Fake {
        pub fn new(year: i32, month: u8, date: u8) -> Fake {
            Fake { today: day(year, month, date), shorter: None, longer: None }
        }

        pub fn day_of(&self, start: Time) -> Day {
            // A day too many in a month is the first one of the next, which comes later here.
            let year = 1970 + (start / DAY * 400 / 146_097) as i32;
            let mut days = (year - 1..year + 2).flat_map(|y| (1..=12).flat_map(move |m| (1..=31).map(move |d| day(y, m, d))));
            days.rfind(|d| self.start(*d) == start).unwrap()
        }
    }

    impl Calendar for Fake {
        fn today(&self) -> Day {
            self.today
        }

        fn start(&self, d: Day) -> Time {
            let leap = |y: i32| y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
            let years: i64 = if d.year >= 1970 {
                (1970..d.year).map(|y| 365 + i64::from(leap(y))).sum()
            } else {
                -(d.year..1970).map(|y| 365 + i64::from(leap(y))).sum::<i64>()
            };
            let lengths = [31, 28 + i64::from(leap(d.year)), 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
            let days = years + lengths[..usize::from(d.month) - 1].iter().sum::<i64>() + i64::from(d.day) - 1;
            let after = |day: Option<Day>| Time::from(day.is_some_and(|s| d > s)) * HOUR;
            days * DAY - 8 * HOUR - after(self.shorter) + after(self.longer)
        }
    }

    pub fn own(class: Class, at: Time) -> Own {
        Own { class, at, program: None, length_ms: None, file: None }
    }

    pub fn utf16(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    /// A picture. Its text key comes from its path.
    pub fn file(folder: Folder, path: &str, at: Time) -> Facts {
        let number = path.bytes().fold(7u128, |n, b| n.wrapping_mul(257) ^ u128::from(b));
        Facts {
            place: Place::File(utf16(path)),
            folder,
            name: path.rsplit('\\').next().unwrap().into(),
            at,
            film: false,
            size: None,
            own: None,
            program: None,
            writer: None,
            web: false,
            downloaded: false,
            online_only: false,
            text: TextKey::File { id: FileId { volume: 1, file: number }, size: 5, modified: at },
        }
    }

    pub fn clip(id: u64, at: Time) -> Facts {
        let mut f = file(Folder::Clipboard, "", at);
        (f.place, f.text) = (Place::Clip(id), TextKey::Clip(id));
        f
    }
}
