//! What is a screenshot or a recording (REQ-1508 to REQ-1511): decided from where a picture comes from, never from what
//! it looks like.

use crate::record::Own;
use crate::{Class, Place, TextKey, Time};

/// Which of the places of REQ-1503 it was found in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Folder {
    /// Only through its own record.
    Elsewhere,
    /// The Screenshots folder of Windows.
    WindowsShots,
    /// Where Windows puts screen recordings.
    WindowsFilms,
    /// The Captures folder of the Game Bar, which has recordings and screenshots.
    Captures,
    /// 保存文件夹
    Saved,
    /// 录屏文件夹
    SavedFilms,
    /// One the person added, or a folder in it.
    Added,
    /// The clipboard history.
    Clipboard,
}

/// What is known of a picture or a film before it is decided what it is.
#[derive(Clone)]
pub struct Facts {
    pub place: Place,
    pub folder: Folder,
    /// The name of the file; empty for an item of the clipboard history.
    pub name: String,
    /// When the own record says it was made; else when the file was made or the picture was copied.
    pub at: Time,
    pub film: bool,
    /// Pixels, where they are known.
    pub size: Option<(u32, u32)>,
    pub own: Option<Own>,
    /// The program that was in use.
    pub program: Option<String>,
    /// The file name of the program that wrote it to the clipboard, such as `SnippingTool.exe`.
    pub writer: Option<String>,
    /// Copied from a web page.
    pub web: bool,
    /// Marked as downloaded.
    pub downloaded: bool,
    /// Only in the cloud: never opened (REQ-1524).
    pub online_only: bool,
    pub text: TextKey,
}

/// The programs whose pictures on the clipboard are screenshots (REQ-1508 ④): those of Windows. `ft-screenshot.exe` is
/// not one of them, because it also copies pinned pictures that never were on the screen; its screenshots have records.
const SHOT_PROGRAMS: [&str; 3] = ["SnippingTool.exe", "ScreenSketch.exe", "ScreenClippingHost.exe"];

/// How close in time a copy and a file of one size are the same screenshot (REQ-1508 ⑤).
pub(crate) const SAME_MS: Time = 10_000;

/// What it is; `None` for a film that is no recording, which is not shown (REQ-1510). REQ-1508 ⑤ needs the other pictures
/// too, so the index sees to it.
pub fn classify(facts: &Facts) -> Option<Class> {
    // A recording can also be a GIF, which is a picture to everyone else.
    let fits = |class| match class {
        Class::Film => facts.film || is_gif(&facts.name),
        Class::Picture => false,
        _ => !facts.film,
    };
    if let Some(own) = facts.own.as_ref().filter(|o| fits(o.class)) {
        return Some(own.class);
    }
    if facts.film {
        let recorded = match facts.folder {
            Folder::WindowsFilms | Folder::Captures => true,
            Folder::SavedFilms => is_own_name(&facts.name, true),
            _ => false,
        };
        return recorded.then_some(Class::Film);
    }
    let shot = is_kept_shot(facts) || facts.folder == Folder::Clipboard && !facts.web && by_shot_program(facts);
    Some(if shot { Class::Shot } else { Class::Picture })
}

fn is_gif(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, extension)| extension.eq_ignore_ascii_case("gif"))
}

/// REQ-1508 ② and ③, but for what was downloaded (REQ-1510).
fn is_kept_shot(facts: &Facts) -> bool {
    !facts.film
        && !facts.downloaded
        && match facts.folder {
            Folder::WindowsShots | Folder::Captures => true,
            Folder::Saved => is_own_name(&facts.name, false),
            _ => false,
        }
}

fn by_shot_program(facts: &Facts) -> bool {
    facts.writer.as_ref().is_some_and(|w| SHOT_PROGRAMS.iter().any(|p| p.eq_ignore_ascii_case(w)))
}

/// Which half of a pair of REQ-1508 ⑤ it can be, if any. A copy from a web page and a downloaded file are in none
/// (REQ-1510): as one of a pair, a picture that has nothing to do with the other would not be shown.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Half {
    Clip,
    File,
}

pub(crate) fn half(facts: &Facts) -> Option<Half> {
    facts.size?;
    if facts.folder == Folder::Clipboard {
        (!facts.web && !facts.film).then_some(Half::Clip)
    } else {
        is_kept_shot(facts).then_some(Half::File)
    }
}

/// Whether FinalTools gives this name to a screenshot, or to a recording: the time, and a number when there was such a
/// file already. Only these files count in 保存文件夹 and 录屏文件夹 (REQ-1503 ③). The names are the same in every
/// language of the interface.
pub fn is_own_name(name: &str, film: bool) -> bool {
    let (prefix, extensions): (_, &[&str]) = if film { ("錄屏 ", &["mp4"]) } else { ("截圖 ", &["png", "jpg", "jpeg"]) };
    let own = || {
        let (stem, extension) = name.rsplit_once('.')?;
        let (time, rest) = stem.strip_prefix(prefix)?.split_at_checked(15)?;
        // What is left of a recording that did not end well. While it is still written it has another name.
        let rest = if film { rest.strip_prefix("（未完成）").unwrap_or(rest) } else { rest };
        let known = extensions.iter().any(|e| e.eq_ignore_ascii_case(extension));
        (known && is_time(time) && (rest.is_empty() || is_number(rest))).then_some(())
    };
    own().is_some()
}

fn is_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// `YYYYMMDD-HHMMSS`
fn is_time(s: &str) -> bool {
    let within = |at: std::ops::Range<usize>, from: u8, to: u8| s[at].parse().is_ok_and(|n: u8| (from..=to).contains(&n));
    let last = || match (s[..4].parse::<u32>(), &s[4..6]) {
        (Ok(y), "02") if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) => 29,
        (_, "02") => 28,
        (_, "04" | "06" | "09" | "11") => 30,
        _ => 31,
    };
    s.split_once('-').is_some_and(|(day, clock)| day.len() == 8 && is_digits(day) && is_digits(clock))
        && within(4..6, 1, 12)
        && within(6..8, 1, last())
        && within(9..11, 0, 23)
        && within(11..13, 0, 59)
        && within(13..15, 0, 59)
}

/// ` (2)` and on.
fn is_number(s: &str) -> bool {
    s.strip_prefix(" (").and_then(|s| s.strip_suffix(')')).is_some_and(|n| is_digits(n) && !n.starts_with('0') && n != "1")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{clip, file, own};

    fn class(change: impl FnOnce(&mut Facts), mut facts: Facts) -> Option<Class> {
        change(&mut facts);
        classify(&facts)
    }

    const SHOT: &str = "截圖 20261219-153045.png";
    const FILM: &str = "錄屏 20261219-153045.mp4";

    #[test]
    fn a_day_that_never_was_is_no_own_name() {
        for (day, is) in [("20260229", false), ("20280229", true), ("21000229", false), ("20000229", true), ("20260431", false), ("20260430", true)] {
            assert_eq!(is_own_name(&format!("截圖 {day}-153045.png"), false), is, "{day}");
        }
    }

    #[test]
    fn own_names() {
        for name in [
            SHOT,
            "截圖 20261219-153045 (2).png",
            "截圖 20261219-153045 (17).JPG",
            "截圖 20261219-153045.jpeg",
        ] {
            assert!(is_own_name(name, false), "{name}");
            assert!(!is_own_name(name, true), "{name}");
        }
        for name in [
            FILM,
            "錄屏 20261219-153045 (3).mp4",
            "錄屏 20261219-153045（未完成）.mp4",
            "錄屏 20261219-153045（未完成） (2).mp4",
        ] {
            assert!(is_own_name(name, true), "{name}");
            assert!(!is_own_name(name, false), "{name}");
        }
        for name in [
            "",
            "截圖",
            "截圖 .png",
            "截图 20261219-153045.png",
            "截圖 20261219-153045",
            "截圖 20261219-153045.bmp",
            "截圖 20261319-153045.png",
            "截圖 20261219-253045.png",
            "截圖 2026121-9153045.png",
            "截圖 20261219-15304.png",
            "截圖 20261219-15304五.png",
            "截圖 20261219-153045 (1).png",
            "截圖 20261219-153045 (02).png",
            "截圖 20261219-153045 ().png",
            "截圖 20261219-153045(2).png",
            "截圖 20261219-153045 - 副本.png",
            "截圖 20261219-153045（未完成）.png",
            "a截圖 20261219-153045.png",
        ] {
            assert!(!is_own_name(name, false), "{name}");
        }
        for name in ["錄屏 20261219-153045（未完成，錄製中）.mp4", "錄屏 20261219-153045（整理中）.tmp", "錄屏 20261219-153045.mkv"] {
            assert!(!is_own_name(name, true), "{name}");
        }
    }

    #[test]
    fn screenshots() {
        let picture = Some(Class::Picture);
        let shot = Some(Class::Shot);
        // ①: wherever it is, whatever its name is, also when it says it is from the web.
        for class_ in [Class::Shot, Class::LongShot] {
            assert_eq!(class(|f| f.own = Some(own(class_, 0)), file(Folder::Elsewhere, r"D:\a.png", 0)), Some(class_));
            assert_eq!(class(|f| (f.own, f.web) = (Some(own(class_, 0)), true), clip(1, 0)), Some(class_));
        }
        // ②
        assert_eq!(class(|_| (), file(Folder::WindowsShots, r"C:\s\a.png", 0)), shot);
        assert_eq!(class(|_| (), file(Folder::Captures, r"C:\s\a.png", 0)), shot);
        // What was downloaded is none by its folder and name, only by its record.
        for (folder, name) in [(Folder::WindowsShots, "a.png"), (Folder::Captures, "a.png"), (Folder::Saved, SHOT)] {
            let downloaded = |f: &mut Facts| f.downloaded = true;
            assert_eq!(class(downloaded, file(folder, &format!(r"C:\s\{name}"), 0)), picture);
            let both = |f: &mut Facts| (f.downloaded, f.own) = (true, Some(own(Class::Shot, 0)));
            assert_eq!(class(both, file(folder, &format!(r"C:\s\{name}"), 0)), shot);
        }
        // ③
        assert_eq!(class(|_| (), file(Folder::Saved, &format!(r"C:\p\{SHOT}"), 0)), shot);
        assert_eq!(class(|_| (), file(Folder::Saved, r"C:\p\cat.png", 0)), picture);
        assert_eq!(class(|_| (), file(Folder::Added, &format!(r"C:\p\{SHOT}"), 0)), picture);
        // ④
        for (writer, web, want) in [
            ("SnippingTool.exe", false, shot),
            ("snippingtool.EXE", false, shot),
            ("ScreenSketch.exe", false, shot),
            ("ScreenClippingHost.exe", false, shot),
            ("SnippingTool.exe", true, picture),
            ("ft-screenshot.exe", false, picture),
            ("chrome.exe", false, picture),
        ] {
            assert_eq!(class(|f| (f.writer, f.web) = (Some(writer.into()), web), clip(1, 0)), want, "{writer}");
        }
        // The writer says something of the clipboard only.
        assert_eq!(class(|f| f.writer = Some("SnippingTool.exe".into()), file(Folder::Added, r"C:\p\a.png", 0)), picture);
        // Pictures are never left out (SAFE-1508).
        for folder in [Folder::Elsewhere, Folder::WindowsFilms, Folder::SavedFilms, Folder::Added] {
            assert_eq!(class(|_| (), file(folder, r"C:\p\a.png", 0)), picture);
        }
        assert_eq!(class(|_| (), clip(1, 0)), picture);
    }

    #[test]
    fn recordings() {
        let film = |folder, name: &str| {
            let mut f = file(folder, &format!(r"C:\v\{name}"), 0);
            f.film = true;
            f
        };
        let yes = Some(Class::Film);
        assert_eq!(class(|f| f.own = Some(own(Class::Film, 0)), film(Folder::Elsewhere, "a.mp4")), yes);
        for folder in [Folder::WindowsFilms, Folder::Captures] {
            assert_eq!(classify(&film(folder, "a.mp4")), yes);
            assert_eq!(class(|f| f.downloaded = true, film(folder, "a.mp4")), yes);
        }
        assert_eq!(classify(&film(Folder::SavedFilms, FILM)), yes);
        assert_eq!(classify(&film(Folder::SavedFilms, "holiday.mp4")), None);
        for folder in [Folder::Elsewhere, Folder::Added, Folder::Saved, Folder::WindowsShots] {
            assert_eq!(classify(&film(folder, FILM)), None);
        }
        // A record that cannot be of this file decides nothing.
        assert_eq!(class(|f| f.own = Some(own(Class::Shot, 0)), film(Folder::Added, "a.mp4")), None);
        assert_eq!(class(|f| f.own = Some(own(Class::Film, 0)), file(Folder::Added, r"C:\a.png", 0)), Some(Class::Picture));
        // A recording that became a GIF (11's SC-REQ-1150), and one that is nobody's.
        let gif = || file(Folder::Elsewhere, r"C:\錄屏 20261219-153045.GIF", 0);
        assert_eq!(class(|f| f.own = Some(own(Class::Film, 0)), gif()), yes);
        assert_eq!(classify(&gif()), Some(Class::Picture));
    }
}
