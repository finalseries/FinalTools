//! Where the notes' window was, and on which note, from one run to the next: `notes-window.json` in the data folder
//! (REQ-1101, REQ-1105). It holds numbers and an id, never a word of a note (SAFE-1105).

use std::path::Path;

use ft_notes_core::note::NoteId;
use ft_ui::notes_window::{DEFAULT_SIZE, MIN_SIZE};
use ft_win_common::files::write_replace;
use serde_json::{json, Value};
use windows::Win32::Foundation::RECT;

const FILE: &str = "notes-window.json";

/// The part of the window that is drawn, in pixels of the screen, while the window is neither maximised nor minimised.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Spot {
    pub rect: RECT,
    /// The scale it had there.
    pub dpi: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Kept {
    pub spot: Option<Spot>,
    pub maximised: bool,
    pub note: Option<NoteId>,
}

/// What the last run left. A file that is not there or cannot be read is as if the window had never been open.
pub(super) fn read(data_dir: &Path) -> Kept {
    let text = std::fs::read_to_string(data_dir.join(FILE)).unwrap_or_default();
    parse(&text)
}

pub(super) fn write(data_dir: &Path, kept: &Kept) -> std::io::Result<()> {
    write_replace(&data_dir.join(FILE), &text(kept))
}

fn parse(text: &str) -> Kept {
    let value: Value = serde_json::from_str(text).unwrap_or_default();
    let number = |name: &str| i32::try_from(value[name].as_i64()?).ok();
    let spot = || {
        let (left, top) = (number("left")?, number("top")?);
        let (width, height) = (number("width")?, number("height")?);
        let dpi = u32::try_from(number("dpi")?).ok()?;
        let rect = RECT { left, top, right: left.checked_add(width)?, bottom: top.checked_add(height)? };
        (width > 0 && height > 0 && (48..=960).contains(&dpi)).then_some(Spot { rect, dpi })
    };
    Kept {
        spot: spot(),
        maximised: value["maximised"].as_bool().unwrap_or(false),
        note: value["note"].as_str().and_then(NoteId::parse),
    }
}

fn text(kept: &Kept) -> String {
    let mut value = json!({ "maximised": kept.maximised });
    if let Some(Spot { rect, dpi }) = kept.spot {
        value["left"] = rect.left.into();
        value["top"] = rect.top.into();
        value["width"] = (rect.right - rect.left).into();
        value["height"] = (rect.bottom - rect.top).into();
        value["dpi"] = dpi.into();
    }
    if let Some(note) = kept.note {
        value["note"] = note.to_string().into();
    }
    value.to_string()
}

/// Where the window goes on a screen with this work area and scale: as large as it was, for the eye, and where it was, but
/// wholly inside. The first time it is in the middle.
pub(super) fn fit(spot: Option<Spot>, work: RECT, dpi: u32) -> RECT {
    let scaled = |v: f32| (v * dpi as f32 / 96.0).round() as i32;
    let (work_width, work_height) = (work.right - work.left, work.bottom - work.top);
    let size = |wanted: i32, least: f32, room: i32| wanted.max(scaled(least)).min(room);
    let (wanted, at) = match spot {
        Some(Spot { rect, dpi: was }) => {
            let now = |v: i32| (i64::from(v) * i64::from(dpi) / i64::from(was)).clamp(0, 100_000) as i32;
            ((now(rect.right - rect.left), now(rect.bottom - rect.top)), Some((rect.left, rect.top)))
        }
        None => ((scaled(DEFAULT_SIZE.0), scaled(DEFAULT_SIZE.1)), None),
    };
    let width = size(wanted.0, MIN_SIZE.0, work_width);
    let height = size(wanted.1, MIN_SIZE.1, work_height);
    let (left, top) = at.unwrap_or((work.left + (work_width - width) / 2, work.top + (work_height - height) / 2));
    let left = left.clamp(work.left, work.right - width);
    let top = top.clamp(work.top, work.bottom - height);
    RECT { left, top, right: left + width, bottom: top + height }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORK: RECT = RECT { left: 0, top: 0, right: 1920, bottom: 1040 };

    fn rect(left: i32, top: i32, width: i32, height: i32) -> RECT {
        RECT { left, top, right: left + width, bottom: top + height }
    }

    #[test]
    fn what_is_kept_comes_back() {
        let spot = Spot { rect: rect(-1500, 40, 1200, 800), dpi: 144 };
        let all = Kept { spot: Some(spot), maximised: true, note: Some(NoteId([7; 16])) };
        assert_eq!(parse(&text(&all)), all);
        assert_eq!(parse(&text(&Kept::default())), Kept::default());
    }

    #[test]
    fn a_file_that_makes_no_sense_is_no_place() {
        for text in ["", "{", "[]", "7", r#"{"left":1,"top":2,"width":0,"height":5,"dpi":96}"#] {
            assert_eq!(parse(text), Kept::default(), "{text}");
        }
        let far = r#"{"left":2147483647,"top":0,"width":10,"height":10,"dpi":96}"#;
        assert_eq!(parse(far).spot, None);
        let scale = r#"{"left":0,"top":0,"width":10,"height":10,"dpi":0}"#;
        assert_eq!(parse(scale).spot, None);
    }

    #[test]
    fn the_first_time_it_is_in_the_middle() {
        assert_eq!(fit(None, WORK, 96), rect(480, 200, 960, 640));
    }

    /// REQ-1105.
    #[test]
    fn it_comes_back_where_it_was() {
        let was = rect(100, 50, 1000, 700);
        assert_eq!(fit(Some(Spot { rect: was, dpi: 96 }), WORK, 96), was);
    }

    /// REQ-1105: a screen that is gone, a smaller one, one with another scale.
    #[test]
    fn it_is_wholly_inside_the_work_area() {
        let inside = |r: RECT, work: RECT| r.left >= work.left && r.top >= work.top && r.right <= work.right && r.bottom <= work.bottom;
        let small = RECT { left: 0, top: 48, right: 800, bottom: 600 };
        let left = RECT { left: -2880, top: -300, right: 0, bottom: 1320 };
        for was in [rect(3000, 900, 1000, 700), rect(-4000, -4000, 960, 640), rect(0, 0, 9000, 9000), rect(1900, 1030, 700, 420)] {
            for (work, dpi) in [(WORK, 96), (small, 96), (left, 144), (small, 288)] {
                let now = fit(Some(Spot { rect: was, dpi: 96 }), work, dpi);
                assert!(inside(now, work), "{was:?} on {work:?} at {dpi}: {now:?}");
            }
        }
    }

    #[test]
    fn it_looks_as_large_on_a_screen_with_another_scale() {
        let spot = Spot { rect: rect(10, 10, 960, 640), dpi: 96 };
        let work = RECT { left: 0, top: 0, right: 3840, bottom: 2080 };
        assert_eq!(fit(Some(spot), work, 192), rect(10, 10, 1920, 1280));
    }
}
