//! The pinned area as icons side by side on result lines (01's REQ-61 to REQ-63, REQ-66, REQ-68; K-07 to K-10), and
//! pinning, unpinning and moving in the input window.

use crate::common::*;
use ft_launcher_core::placement::{Dpi, MonitorInfo, PointPx, RectPx};
use ft_launcher_core::session::{Command, Effect, Event, Key, Line, MenuItem, Notice, Section};
use ft_launcher_core::settings::{PinLook, Settings};
use ft_launcher_core::user::UserData;
use std::collections::HashSet;

/// CAT-A with these pinned in order and these in the recent area, first one on top; summoned with an empty box.
fn with(pinned: &[&str], recent: &[&str]) -> Harness {
    let mut h = Harness::cat_a();
    for id in recent.iter().rev() {
        let name = cat_a()
            .into_iter()
            .find(|r| r.id == *id)
            .expect("a CAT-A row")
            .name;
        h.open(&name, id);
    }
    for id in pinned {
        let key = h.key_of(id);
        h.ev(Event::Command(Command::Pin(key)));
    }
    h.empty_view();
    h
}

/// The catalog id of the selected pick.
fn on(h: &Harness) -> String {
    let v = h.s.view();
    h.label(&v.rows[v.selected.expect("a pick is selected")])
}

fn press(h: &mut Harness, keys: &[Key]) -> String {
    for &key in keys {
        h.key(key);
    }
    on(h)
}

fn work(width: i32) -> MonitorInfo {
    let b = RectPx {
        left: 0,
        top: 0,
        right: width,
        bottom: 1000,
    };
    MonitorInfo {
        primary: true,
        bounds: b,
        work: b,
        dpi: Dpi(96),
    }
}

/// Eighteen files `报表10` to `报表27`, all pinned, in windows on `monitors`; every one shows.
fn eighteen(monitors: Vec<MonitorInfo>) -> Harness {
    let rows = cat_a();
    let mut user = UserData::default();
    for n in 10..28 {
        let path = format!("D:\\资料\\报表{n}.txt");
        user.add_user_item(&path, false);
        user.pin(&ft_launcher_core::catalog::EntryKey::for_user_item(&path));
    }
    let settings = Settings {
        pinned_limit: 50,
        ..Settings::default()
    };
    let mut h = Harness::new(
        rows.clone(),
        snapshot(raw_items(&rows)),
        settings,
        user,
        monitors,
    );
    h.empty_view();
    h
}

/// 简洁: the recent ones stand two to a line, and the arrows move among them and the icons as in one grid.
#[test]
fn the_plain_look_has_the_recent_area_in_two_columns() {
    let mut h = with(&["A08", "A03", "A02"], &["A01", "A05", "A04"]);
    h.ev(Event::PinLookChanged(PinLook::Plain));
    let v = h.s.view();
    assert_eq!(
        v.lines,
        [
            Line::Pins { from: 0, len: 3 },
            Line::Header(Section::Recent),
            Line::Recents { from: 0, len: 2 },
            Line::Recents { from: 2, len: 1 }
        ]
    );
    assert_eq!(v.pick_count(), 6);
    let recent = v.rows[4].entry.key.clone();
    assert_eq!((v.recent_pick(&recent), v.pinned_pick(&recent)), (Some(4), None));
    assert_eq!(on(&h), "A08");
    assert_eq!(press(&mut h, &[Key::Down]), "A01");
    assert_eq!(press(&mut h, &[Key::Right]), "A05");
    assert_eq!(press(&mut h, &[Key::Down]), "A04", "the line's last");
    assert_eq!(press(&mut h, &[Key::Up, Key::Right, Key::Up]), "A03");
    // The look alone goes: what is pinned and in the recent area does not.
    h.ev(Event::PinLookChanged(PinLook::Tray));
    assert_eq!(
        h.s.view().lines[1..],
        [
            Line::Header(Section::Recent),
            Line::Row(3),
            Line::Row(4),
            Line::Row(5)
        ]
    );
}

#[test]
fn a_narrow_window_has_one_column() {
    let mut h = Harness::new(cat_a(), snapshot(raw_items(&cat_a())), Settings::default(), UserData::default(), vec![work(380)]);
    for id in ["A01", "A05"] {
        let name = cat_a().into_iter().find(|r| r.id == id).expect("a CAT-A row").name;
        h.open(&name, id);
    }
    h.ev(Event::PinLookChanged(PinLook::Plain));
    h.empty_view();
    assert_eq!(h.s.view().lines, [Line::Header(Section::Recent), Line::Recents { from: 0, len: 1 }, Line::Recents { from: 1, len: 1 }]);
}

/// 焦点: the name of the selected icon has room under the icons, in the heading's line where there is one.
#[test]
fn the_focus_look_has_room_for_a_name_under_the_icons() {
    let mut h = with(&["A08", "A03"], &["A01"]);
    h.ev(Event::PinLookChanged(PinLook::Focus));
    let icons = Line::Pins { from: 0, len: 2 };
    assert_eq!(h.s.view().lines, [icons, Line::Header(Section::Recent), Line::Row(2)]);
    let mut h = with(&["A08", "A03"], &[]);
    h.ev(Event::PinLookChanged(PinLook::Focus));
    assert_eq!(h.s.view().lines, [icons, Line::PinName]);
    assert_eq!(press(&mut h, &[Key::Down]), "A08", "the name is nothing to go to");
    h.ev(Event::PinLookChanged(PinLook::Tray));
    assert_eq!(h.s.view().lines, [icons]);
}

/// 焦点 in a window too low for all of it: the line the name stands on scrolls into sight with the icon, the heading's too,
/// where both have room.
#[test]
fn a_low_window_scrolls_to_the_name_under_the_icons() {
    let low = |lines: usize| {
        let height = (100..=1000).find(|h| {
            let area = MonitorInfo { bounds: RectPx { bottom: *h, ..work(1000).bounds }, work: RectPx { bottom: *h, ..work(1000).work }, ..work(1000) };
            eighteen(vec![area]).s.placement().is_some_and(|p| p.max_lines as usize == lines)
        });
        let bottom = height.expect("a height for the lines");
        let area = MonitorInfo { bounds: RectPx { bottom, ..work(1000).bounds }, work: RectPx { bottom, ..work(1000).work }, ..work(1000) };
        eighteen(vec![area])
    };
    for recent in [false, true] {
        for (lines, top) in [(1, 1), (2, 1), (3, 0)] {
            let mut h = low(lines);
            if recent {
                let name = cat_a().into_iter().find(|r| r.id == "A01").expect("a CAT-A row").name;
                h.open(&name, "A01");
                h.empty_view();
            }
            h.ev(Event::PinLookChanged(PinLook::Focus));
            let under = if recent { Line::Header(Section::Recent) } else { Line::PinName };
            assert_eq!(h.s.view().lines[..3], [Line::Pins { from: 0, len: 15 }, Line::Pins { from: 15, len: 3 }, under]);
            h.key(Key::Down);
            assert_eq!((h.s.view().selected, h.s.view().top), (Some(15), top), "{lines} lines, recent {recent}");
        }
    }
}

/// K-07 to K-10: three pinned on one line, two recent rows under it.
#[test]
fn the_arrows_move_as_in_a_grid() {
    let start = || with(&["A08", "A03", "A02"], &["A01", "A05"]);
    assert_eq!(
        start().s.view().lines,
        [
            Line::Pins { from: 0, len: 3 },
            Line::Header(Section::Recent),
            Line::Row(3),
            Line::Row(4)
        ]
    );
    assert_eq!(
        press(&mut start(), &[Key::Right, Key::Right]),
        "A02",
        "K-07"
    );
    assert_eq!(press(&mut start(), &[Key::Down]), "A01", "K-08");
    // The recent area is one column here, so its first row's last pick is N1 (REQ-68).
    assert_eq!(
        press(&mut start(), &[Key::Right, Key::Right, Key::Down]),
        "A01",
        "K-09"
    );
    assert_eq!(press(&mut start(), &[Key::Down, Key::Up]), "A08", "K-10");
    // Round the ends, along the line and from top to bottom.
    assert_eq!(press(&mut start(), &[Key::Left]), "A02");
    assert_eq!(
        press(&mut start(), &[Key::Right, Key::Right, Key::Right]),
        "A08"
    );
    assert_eq!(press(&mut start(), &[Key::Up]), "A05");
    assert_eq!(press(&mut start(), &[Key::Up, Key::Down]), "A08");
    // Along a line of one there is nowhere to go.
    assert_eq!(
        press(&mut start(), &[Key::Down, Key::Right, Key::Left]),
        "A01"
    );
}

/// More than a line holds goes on the next one; up and down keep the place, or take the line's last.
#[test]
fn more_pins_than_a_line_holds_take_another_line() {
    let mut h = eighteen(vec![work(1920)]);
    assert_eq!(
        h.s.view().lines,
        [
            Line::Pins { from: 0, len: 15 },
            Line::Pins { from: 15, len: 3 }
        ]
    );
    let last = h.s.user().pinned[17].clone();
    assert_eq!(h.s.view().pinned_pick(&last), Some(17));
    let at = |h: &Harness| h.s.view().selected.unwrap();
    h.key(Key::Right);
    h.key(Key::Down);
    assert_eq!(at(&h), 16);
    h.key(Key::Up);
    assert_eq!(at(&h), 1);
    h.key(Key::Left);
    h.key(Key::Left);
    assert_eq!(at(&h), 14, "round the end of its own line");
    h.key(Key::Down);
    assert_eq!(at(&h), 17, "the shorter line's last");
}

/// WIN-06: a window moved to where it is narrower lays the icons out for its width, the same one selected.
#[test]
fn a_narrower_window_lays_the_pins_out_again() {
    let narrow = MonitorInfo {
        primary: false,
        bounds: RectPx {
            left: 1920,
            top: 0,
            right: 2320,
            bottom: 1000,
        },
        work: RectPx {
            left: 1920,
            top: 0,
            right: 2320,
            bottom: 1000,
        },
        dpi: Dpi(96),
    };
    let mut h = eighteen(vec![work(1920), narrow]);
    h.key(Key::Left);
    h.ev(Event::DragEnded {
        top_left: PointPx { x: 1920, y: 100 },
        monitor: 1,
        moved: true,
    });
    assert_eq!(h.s.placement().unwrap().width, 400);
    assert_eq!(
        h.s.view().lines,
        [
            Line::Pins { from: 0, len: 9 },
            Line::Pins { from: 9, len: 9 }
        ]
    );
    assert_eq!(h.s.view().selected, Some(14));
}

/// REQ-62: the key pins the selected row where it is, and the same key takes it back; the selection stays on it.
#[test]
fn the_pin_key_pins_and_unpins_the_selected_pick() {
    let mut h = with(&["A08"], &["A01", "A05"]);
    h.key(Key::Down);
    h.key(Key::Down);
    let fx = h.ev(Event::PinToggled);
    assert!(fx.contains(&Effect::SaveUserData));
    assert_eq!(h.empty_view().0, ["A08", "A05"]);
    h.key(Key::Right);
    assert_eq!(on(&h), "A05");
    h.ev(Event::PinToggled);
    assert_eq!(on(&h), "A05", "back in the recent area, still selected");
    assert_eq!(
        (h.labels(Section::Pinned), h.labels(Section::Recent)),
        (vec!["A08".into()], vec!["A01".into(), "A05".into()])
    );
    // Found by name: the results stay as they are and so does the selection.
    let found = h.search("e");
    h.key(Key::Down);
    let second = on(&h);
    h.ev(Event::PinToggled);
    assert_eq!(
        (h.labels(Section::Results), on(&h)),
        (found, second.clone())
    );
    assert!(h.s.user().pinned.contains(&h.key_of(&second)));
}

/// What cannot be pinned (03's REQ-305) is left alone, and so is everything while the window is hidden.
#[test]
fn the_pin_key_leaves_other_picks_alone() {
    let mut h = with(&[], &[]);
    assert_eq!(h.s.view().selected, None);
    assert!(h.ev(Event::PinToggled).is_empty());
    let mut h = with(&["A08"], &[]);
    h.ev(Event::Deactivated);
    assert!(h.ev(Event::PinToggled).is_empty());
    assert!(drag(&mut h, "A08", "A08").is_empty());
    assert_eq!(h.s.user().pinned.len(), 1);
}

fn drag(h: &mut Harness, name: &str, to: &str) -> Vec<Effect> {
    let (key, to, stamp) = (h.key_of(name), h.key_of(to), h.s.pins_stamp());
    h.ev(Event::PinDragged { key, to, stamp })
}

/// REQ-63: by the keys one place at a time, stopping at the ends, and by a drag to any place.
#[test]
fn pins_move_by_key_and_by_drag() {
    let mut h = with(&["A08", "A03", "A02"], &["A01"]);
    h.ev(Event::PinShifted { back: false });
    assert_eq!(
        (h.labels(Section::Pinned), on(&h)),
        (strs(&["A03", "A08", "A02"]), "A08".into())
    );
    h.ev(Event::PinShifted { back: false });
    assert!(
        h.ev(Event::PinShifted { back: false }).is_empty(),
        "already last"
    );
    assert_eq!(h.labels(Section::Pinned), ["A03", "A02", "A08"]);
    drag(&mut h, "A08", "A03");
    assert_eq!(
        (h.labels(Section::Pinned), on(&h)),
        (strs(&["A08", "A03", "A02"]), "A08".into())
    );
    assert!(
        h.ev(Event::PinShifted { back: true }).is_empty(),
        "already first"
    );
    // Neither a place that is not there nor a recent row moves anything.
    assert!(drag(&mut h, "A08", "A01").is_empty());
    h.key(Key::Down);
    assert!(h.ev(Event::PinShifted { back: true }).is_empty());
    assert_eq!(h.labels(Section::Pinned), ["A08", "A03", "A02"]);
}

/// What is pinned and does not show keeps its place among the rest when another is moved past it.
#[test]
fn a_move_counts_what_shows() {
    let mut h = with(&["A08", "A03", "A02"], &[]);
    let hidden = h.key_of("A03");
    h.ev(Event::DisabledEntries([hidden.clone()].into()));
    assert_eq!(h.labels(Section::Pinned), ["A08", "A02"]);
    drag(&mut h, "A08", "A02");
    assert_eq!(h.labels(Section::Pinned), ["A02", "A08"]);
    assert_eq!(
        h.s.user().pinned,
        [hidden, h.key_of("A02"), h.key_of("A08")]
    );
}

/// REQ-66: a pin past the limit is kept and told, by the key and from the menu; within it nothing is said.
#[test]
fn a_pin_past_the_limit_is_told() {
    let mut h = with(&["A08"], &["A01", "A05"]);
    h.set(|s| s.pinned_limit = 2);
    let told = |fx: &[Effect]| {
        fx.iter().find_map(|e| {
            if let Effect::Notify(n) = e {
                Some(n.clone())
            } else {
                None
            }
        })
    };
    assert_eq!(told(&h.choose("A01", MenuItem::Pin)), None);
    let name = h.entry("A05").name.display.to_string();
    assert_eq!(
        told(&h.choose("A05", MenuItem::Pin)),
        Some(Notice::PinnedPastLimit { name, limit: 2 })
    );
    assert_eq!(h.s.user().pinned.len(), 3);
    assert_eq!(
        told(&h.ev(Event::PinToggled)),
        None,
        "unpinning says nothing"
    );
}

fn strs(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

/// REQ-66: a pin past the display limit shows nothing new, and ends a drag that began before it all the same.
#[test]
fn a_drag_ends_with_a_pin_that_does_not_show() {
    let mut h = with(&["A08", "A03"], &[]);
    h.set(|s| s.pinned_limit = 2);
    let (key, to, stamp) = (h.key_of("A08"), h.key_of("A03"), h.s.pins_stamp());
    let past = h.key_of("A02");
    h.ev(Event::Command(Command::Pin(past)));
    assert_eq!(h.labels(Section::Pinned), ["A08", "A03"]);
    h.ev(Event::PinDragged { key, to, stamp });
    assert_eq!(h.labels(Section::Pinned), ["A08", "A03"]);
    drag(&mut h, "A08", "A03");
    assert_eq!(h.labels(Section::Pinned), ["A03", "A08"]);
}

/// Pinned and unpinned again while an icon is dragged, all is as it was, and the drag has ended.
#[test]
fn a_drag_ends_with_a_pin_that_is_gone_again() {
    let mut h = with(&["A08", "A03"], &[]);
    h.set(|s| s.pinned_limit = 2);
    let (key, to, stamp) = (h.key_of("A08"), h.key_of("A03"), h.s.pins_stamp());
    let past = h.key_of("A02");
    h.ev(Event::Command(Command::Pin(past.clone())));
    h.ev(Event::Command(Command::Unpin(past)));
    h.ev(Event::PinDragged { key, to, stamp });
    assert_eq!(h.labels(Section::Pinned), ["A08", "A03"]);
    let stamp = h.s.pins_stamp();
    h.key(Key::Right);
    assert_eq!(h.s.pins_stamp(), stamp, "nothing else is pinned");
    drag(&mut h, "A08", "A03");
    assert_eq!(h.labels(Section::Pinned), ["A03", "A08"]);
}

/// What the pinned icons of these files say beside their names.
fn told(paths: &[&str]) -> Vec<Option<String>> {
    let mut h = Harness::cat_a();
    for path in paths {
        h.ev(Event::Command(Command::AddUserItem {
            path: path.to_string(),
            is_dir: false,
        }));
        let key = ft_launcher_core::catalog::EntryKey::for_user_item(path);
        h.ev(Event::Command(Command::Pin(key)));
    }
    h.ev(Event::Deactivated);
    h.summon();
    let v = h.s.view();
    (0..paths.len())
        .map(|n| v.pinned_detail(n).map(str::to_string))
        .collect()
}

/// The mark of a file that is gone is a part of the name that shows: a file whose own name ends like it is told apart from
/// it, from when the first is found to be gone until it is back.
#[test]
fn a_pin_that_is_gone_is_told_from_one_named_like_it() {
    let paths = [r"D:\a\報表", r"D:\b\報表（已失效）"];
    let keys = paths.map(ft_launcher_core::catalog::EntryKey::for_user_item);
    let mut h = Harness::cat_a();
    for (path, key) in paths.iter().zip(&keys) {
        h.ev(Event::Command(Command::AddUserItem {
            path: path.to_string(),
            is_dir: true,
        }));
        h.ev(Event::Command(Command::Pin(key.clone())));
    }
    h.empty_view();
    let told = |h: &Harness| [0, 1].map(|n| h.s.view().pinned_detail(n).map(str::to_string));
    assert_eq!(told(&h), [None, None]);
    h.ev(Event::UserItemsChecked(vec![(keys[0].clone(), false)]));
    let gone = told(&h);
    assert!(
        gone[0].is_some() && gone[1].is_some() && gone[0] != gone[1],
        "{gone:?}"
    );
    h.ev(Event::UserItemsChecked(vec![(keys[0].clone(), true)]));
    assert_eq!(told(&h), [None, None]);
}

/// In a window too narrow for what tells two names apart, each pin has its number instead, and no longer where the window
/// is moved to a wider place.
#[test]
fn pins_have_numbers_in_a_narrow_window() {
    let wide = MonitorInfo {
        primary: false,
        bounds: RectPx {
            left: 120,
            top: 0,
            right: 2040,
            bottom: 1000,
        },
        work: RectPx {
            left: 120,
            top: 0,
            right: 2040,
            bottom: 1000,
        },
        dpi: Dpi(96),
    };
    let mut h = eighteen(vec![work(120), wide]);
    let numbers: Vec<Option<String>> = (1..=18).map(|n| Some(format!("({n})"))).collect();
    let told = |h: &Harness| {
        (0..18)
            .map(|n| h.s.view().pinned_detail(n).map(str::to_string))
            .collect::<Vec<_>>()
    };
    assert_eq!(told(&h), numbers);
    h.ev(Event::DragEnded {
        top_left: PointPx { x: 500, y: 100 },
        monitor: 1,
        moved: true,
    });
    assert_eq!(told(&h), vec![None; 18]);
}

/// Pins of one name are told apart by the folders that only one of them is in, the nearest to the file first, and by the
/// characters that differ where a folder's name is too long to show.
#[test]
fn pins_of_one_name_are_told_apart() {
    let some = |all: &[&str]| all.iter().map(|s| Some(s.to_string())).collect::<Vec<_>>();
    let mut few = some(&[r"…\a\x\…", r"…\y\…", r"…\B\…"]);
    few.push(None);
    assert_eq!(
        told(&[
            r"D:\a\x\n.txt",
            r"D:\a\y\n.txt",
            r"D:\B\x\n.txt",
            r"D:\a\m.txt"
        ]),
        few
    );
    assert_eq!(told(&[r"D:\n.txt", r"E:\n.txt"]), some(&[r"D:\…", r"E:\…"]));

    // As much as surely shows of a name is the same, and what follows is not; or the name is short enough to be told by.
    assert_eq!(
        told(&[
            r"D:\報告報告報告報告報告報告甲.txt",
            r"D:\報告報告報告報告報告報告乙.txt",
            r"D:\the same letters 1.txt",
            r"D:\the same letters 2.txt"
        ])
        .iter()
        .map(|t| t.as_ref().map(|t| t.contains(['甲', '乙'])))
        .collect::<Vec<_>>(),
        [Some(true), Some(true), None, None]
    );

    // No short part is in one alone: the two places that are.
    let same = "字".repeat(40);
    let four = [("甲", "一"), ("甲", "二"), ("乙", "一"), ("乙", "二")];
    let four = four.map(|(a, b)| (format!(r"D:\{a}{same}{b}\n.txt"), format!("…{a}…{b}…")));
    let paths: Vec<&str> = four.iter().map(|(path, _)| path.as_str()).collect();
    let parts: Vec<&str> = four.iter().map(|(_, part)| part.as_str()).collect();
    assert_eq!(told(&paths), some(&parts));

    // The nearest folders are too long to be told by; the drives are not.
    let far = |drive: &str, n: usize| {
        let (outer, inner) = ("字".repeat(42), "字".repeat(n));
        format!(r"{drive}:\{outer}\{inner}\n.txt")
    };
    let drives = told(&[&far("D", 40), &far("E", 41)])
        .into_iter()
        .flatten()
        .collect::<Vec<_>>();
    assert!(
        drives[0].starts_with(r"D:\") && drives[1].starts_with(r"E:\"),
        "{drives:?}"
    );

    // Wide letters fill the room sooner.
    let wide = ["A", "B"].map(|n| format!(r"D:\{}{n}.txt", "W".repeat(21)));
    let wide = told(&[&wide[0], &wide[1]]);
    assert!(wide[0].is_some() && wide[0] != wide[1], "{wide:?}");

    // What tells them apart is of its own for each: in a narrow window nothing of the name may show beside it.
    let files = ["甲", "乙"]
        .map(|f| ["報告一", "報告二"].map(|n| format!(r"D:\資料資料資料資料{f}\{n}.txt")));
    let files: Vec<&str> = files.iter().flatten().map(String::as_str).collect();
    let four: HashSet<String> = told(&files).into_iter().flatten().collect();
    assert_eq!(four.len(), 4, "{four:?}");

    // So are names that differ only further on than shows.
    let files = ["甲", "乙"]
        .map(|f| ["甲", "乙"].map(|n| format!(r"D:\{}\一二三四五六七八九十{n}.txt", f.repeat(12))));
    let files: Vec<&str> = files.iter().flatten().map(String::as_str).collect();
    let four: HashSet<String> = told(&files).into_iter().flatten().collect();
    assert_eq!(four.len(), 4, "{four:?}");

    let long = "the pictures of the journey ".repeat(6);
    let of = |end: &str| format!(r"D:\{long}{end}\n.txt");
    let ends = [of("1"), of("2"), of("23"), of("相簿")];
    let told = told(&ends.each_ref().map(String::as_str));
    let told: Vec<String> = told.into_iter().flatten().collect();
    for (k, t) in told.iter().enumerate() {
        assert!(t.chars().count() <= 14, "{t}");
        let shown = t.trim_matches('…');
        for (l, path) in ends.iter().enumerate() {
            assert_eq!(path.contains(shown), k == l, "{t} is in {path}");
        }
    }
    assert_eq!(told.len(), 4);
}

/// The pointer and the keys go among the pinned icons together: what it is on is selected, and the arrows go on from there.
/// It takes nothing from another area, and one that is no more there is none.
#[test]
fn the_pointer_selects_a_pinned_icon() {
    let mut h = with(&["A01", "A02", "A03"], &["A04"]);
    assert_eq!(on(&h), "A01");
    let key = h.key_of("A02");
    assert_eq!(h.ev(Event::PinPointed(key.clone())), [Effect::Redraw]);
    assert_eq!(on(&h), "A02");
    assert_eq!(h.ev(Event::PinPointed(key.clone())), []);
    assert_eq!(press(&mut h, &[Key::Right]), "A03");
    let other = h.key_of("A04");
    assert_eq!(h.ev(Event::PinPointed(other)), []);
    assert_eq!(press(&mut h, &[Key::Down]), "A04");
    assert_eq!(h.ev(Event::PinPointed(key)), []);
    assert_eq!(on(&h), "A04");
}
