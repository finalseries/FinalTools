//! What the window works on (specs/11-notes.md, 2.1, 2.4 and 2.5).

mod common;

use std::cell::Cell;
use std::rc::Rc;

use common::{ids, lines, picture};
use ft_notes_core::desk::{Choice, Desk};
use ft_notes_core::library::{Folder, FolderError, Place, TRASH_DAYS, UNFILED};
use ft_notes_core::note::{title, FolderId, Head, NoteId, Title};
use ft_notes_core::notes::Now;
use ft_notes_core::search::{Excerpt, Index};

const DAY: u64 = 86_400_000;

fn at(tick: u64) -> Now {
    Now {
        date: 1_000_000 + tick,
        tick,
    }
}

fn new_id() -> impl Fn() -> [u8; 16] + Clone {
    let next = Rc::new(Cell::new(1 << 40));
    move || {
        next.set(next.get() + 1);
        ids(next.get())()
    }
}

const WORK: FolderId = FolderId([1; 16]);
const HOME: FolderId = FolderId([2; 16]);

fn note(n: u8) -> NoteId {
    NoteId([n; 16])
}

/// Notes 1 to 5, the newest first in the list: 1 and 2 in 工作, 3 in 家, 4 and 5 in none, 6 in 最近删除.
fn desk() -> Desk {
    desk_with(None)
}

fn desk_with(last: Option<NoteId>) -> Desk {
    let mut desk = Desk::new(new_id(), last);
    load(&mut desk);
    desk
}

fn load(desk: &mut Desk) {
    let folder = |id, name: &str| Folder {
        id,
        name: name.to_owned(),
        also: vec![],
    };
    let made = |n: u8, folder, trashed, entries: &[&str]| {
        let head = Head {
            id: note(n),
            folder,
            pinned: false,
            created: u64::from(n),
            modified: 100 - u64::from(n),
            trashed,
            with_folder: false,
        };
        let lines = lines(entries);
        let index = Index::new(&lines);
        (head, lines, index)
    };
    desk.load(
        Some(vec![folder(WORK, "工作"), folder(HOME, "家")]),
        vec![
            made(1, Some(WORK), None, &["会议", "下周一"]),
            made(2, Some(WORK), None, &["预算", "牛奶不算"]),
            made(3, Some(HOME), None, &["购物", "- 牛奶", "- 面包"]),
            made(4, None, None, &["牛奶", "很好"]),
            made(5, None, None, &["<7>"]),
            made(6, Some(HOME), Some(1_000_000), &["旧的牛奶"]),
        ],
        at(0),
    );
}

fn numbers(ids: &[NoteId]) -> Vec<u8> {
    ids.iter().map(|id| id.0[0]).collect()
}

fn list(desk: &Desk) -> Vec<u8> {
    numbers(&desk.list())
}

fn shown(desk: &Desk) -> Option<u8> {
    desk.shown().map(|id| id.0[0])
}

fn write(desk: &mut Desk, now: Now, text: &str) {
    let done = desk.edit(now, |e| e.type_text(text));
    done.expect("a note is shown").expect("there is room");
}

/// REQ-1101.
#[test]
fn it_opens_with_the_note_shown_last() {
    let mut desk = desk_with(Some(note(3)));
    assert_eq!(shown(&desk), None);
    desk.open();
    assert_eq!((shown(&desk), desk.place()), (Some(3), Place::All));
    desk.go_to(Place::Folder(WORK));
    assert_eq!(shown(&desk), Some(1));
    desk.choose(note(2), Choice::Only);
    desk.close();
    assert_eq!((shown(&desk), desk.last()), (None, Some(note(2))));
    desk.open();
    assert_eq!(shown(&desk), Some(2));
    assert_eq!(desk.place(), Place::Folder(WORK), "and where it was");

    // One that is gone or deleted is not shown.
    for last in [note(6), note(99)] {
        let mut desk = desk_with(Some(last));
        desk.open();
        assert_eq!((shown(&desk), desk.place()), (Some(1), Place::All));
    }
}

/// REQ-1101: without any note it is empty.
/// What was searched for before the notes were read is searched for in them.
#[test]
fn a_search_does_not_wait_for_the_notes() {
    let searched = |last, text: &str| {
        let mut desk = Desk::new(new_id(), Some(last));
        desk.open();
        desk.search(text);
        load(&mut desk);
        (list(&desk), shown(&desk), numbers(&desk.chosen()))
    };
    assert_eq!(searched(note(4), "牛奶"), (vec![2, 3, 4], Some(4), vec![4]));
    assert_eq!(searched(note(1), "牛奶"), (vec![2, 3, 4], Some(2), vec![2]));
    assert_eq!(searched(note(1), "没有这个"), (vec![], None, vec![]));
}

/// Also one that was edited while they were read, and does not match any more.
#[test]
fn a_note_in_the_hands_stays_when_the_others_are_read() {
    let mut desk = Desk::new(new_id(), None);
    desk.open();
    let new = desk.create(false, at(1));
    write(&mut desk, at(2), "牛奶");
    desk.search("牛奶");
    desk.edit(at(3), |e| {
        e.select_all();
        e.type_text("面包")
    });
    load(&mut desk);
    assert_eq!((desk.shown(), desk.chosen()), (Some(new), vec![new]));
    assert_eq!(desk.list().len(), 4);
    // The same when a deletion is undone, and when a folder goes.
    desk.trash(&[note(4)], at(4));
    desk.delete_folder(HOME, at(5)).unwrap();
    assert_eq!((desk.shown(), desk.list().len()), (Some(new), 2));
    desk.trash(&[note(2)], at(6));
    desk.take_back(at(7));
    assert_eq!(desk.list().len(), 2);
}

/// REQ-1127: a folder that could not be deleted leaves what 撤销 brings back.
#[test]
fn a_folder_that_stays_leaves_the_last_deletion_to_be_undone() {
    let mut desk = Desk::new(new_id(), None);
    desk.load(None, vec![], at(0));
    desk.open();
    let new = desk.create(false, at(1));
    write(&mut desk, at(2), "一");
    assert_eq!(desk.trash(&[new], at(3)), 1);
    assert!(desk.delete_folder(WORK, at(4)).is_err());
    desk.take_back(at(5));
    assert_eq!(desk.list(), [new]);
}

#[test]
fn it_opens_without_notes() {
    let mut desk = Desk::new(new_id(), None);
    desk.load(Some(vec![]), vec![], at(0));
    desk.open();
    assert_eq!((desk.list().len(), desk.shown()), (0, None));
    assert!(!desk.editable());
    assert!(desk.read(|_| ()).is_none());
    desk.step(1, false);
    desk.close();
}

/// PERF-1101: a new note does not wait for the others.
#[test]
fn a_note_is_written_before_the_others_are_read() {
    let mut desk = Desk::new(new_id(), Some(note(3)));
    desk.open();
    let new = desk.create(false, at(1));
    write(&mut desk, at(2), "快");
    load(&mut desk);
    assert_eq!(desk.shown(), Some(new));
    assert_eq!(desk.list().len(), 6);

    let mut desk = Desk::new(new_id(), Some(note(3)));
    desk.open();
    assert!(!desk.is_loaded() && desk.shown().is_none());
    load(&mut desk);
    assert_eq!(shown(&desk), Some(3), "it was waited for");
}

/// REQ-1102.
#[test]
fn a_new_note_is_in_the_folder_looked_at() {
    let folder = |desk: &Desk, id| desk.library().head(id).unwrap().folder;
    let mut desk = desk();
    desk.open();
    desk.go_to(Place::Folder(HOME));
    let here = desk.create(true, at(1));
    assert_eq!(folder(&desk, here), Some(HOME));
    assert_eq!(desk.place(), Place::Folder(HOME));
    write(&mut desk, at(2), "新");
    // By the action it is in 未分类, and in sight.
    let new = desk.create(false, at(3));
    assert_eq!(folder(&desk, new), None);
    assert_eq!((desk.place(), desk.shown()), (Place::All, Some(new)));
    desk.go_to(Place::Trash);
    let new = desk.create(true, at(4));
    assert_eq!((desk.place(), folder(&desk, new)), (Place::All, None));
    // A search would hide it.
    write(&mut desk, at(5), "x");
    desk.search("牛奶");
    let new = desk.create(true, at(6));
    assert_eq!((desk.searched(), desk.shown()), ("", Some(new)));
    assert!(desk.list().contains(&new));
}

/// REQ-1106.
#[test]
fn a_blank_note_goes_when_it_is_left() {
    let mut desk = desk();
    desk.open();
    let blank = desk.create(true, at(1));
    assert!(desk.list().contains(&blank));
    desk.choose(note(2), Choice::Only);
    assert!(desk.library().head(blank).is_none());

    let blank = desk.create(true, at(2));
    desk.choose(note(1), Choice::Toggle);
    assert!(desk.library().head(blank).is_none());
    assert_eq!(numbers(&desk.chosen()), [1]);

    let blank = desk.create(true, at(2));
    assert_eq!(desk.trash(&[blank], at(3)), 0);
    assert!(desk.to_take_back() == 0 && desk.shown().is_some());

    desk.choose(note(4), Choice::Only);
    let blank = desk.create(true, at(3));
    desk.close();
    assert!(desk.library().head(blank).is_none());
    assert_eq!(desk.last(), Some(note(4)), "the one before it");
}

#[test]
fn several_are_chosen() {
    let mut desk = desk();
    desk.open();
    assert_eq!((list(&desk), shown(&desk)), (vec![1, 2, 3, 4, 5], Some(1)));
    desk.choose(note(3), Choice::Through);
    assert_eq!(
        (numbers(&desk.chosen()), shown(&desk)),
        (vec![1, 2, 3], Some(3))
    );
    desk.choose(note(2), Choice::Toggle);
    desk.choose(note(5), Choice::Toggle);
    assert_eq!(
        (numbers(&desk.chosen()), shown(&desk)),
        (vec![1, 3, 5], Some(5))
    );
    desk.choose(note(5), Choice::Toggle);
    assert_eq!(
        (numbers(&desk.chosen()), shown(&desk)),
        (vec![1, 3], Some(1))
    );
    desk.choose(note(3), Choice::Toggle);
    desk.choose(note(1), Choice::Toggle);
    assert_eq!(numbers(&desk.chosen()), [1], "one stays");

    desk.choose(note(2), Choice::Only);
    desk.step(1, true);
    desk.step(1, true);
    desk.step(-1, true);
    assert_eq!(
        (numbers(&desk.chosen()), shown(&desk)),
        (vec![2, 3], Some(3))
    );
    desk.step(100, false);
    assert_eq!((numbers(&desk.chosen()), shown(&desk)), (vec![5], Some(5)));
    desk.choose_all();
    assert_eq!(desk.chosen().len(), 5);
    desk.go_to(Place::Folder(WORK));
    assert_eq!(numbers(&desk.chosen()), [1], "not what is out of sight");
}

/// REQ-1130.
#[test]
fn a_search_is_in_the_folder_or_in_all() {
    let mut desk = desk();
    desk.open();
    desk.search("牛奶");
    assert_eq!((list(&desk), shown(&desk)), (vec![2, 3, 4], Some(2)));
    let marks = desk.marks();
    assert_eq!((marks[0].line, marks[0].range.clone()), (1, 0..6));
    desk.search("ＮＡＩ");
    assert_eq!(list(&desk), [] as [u8; 0], "a reading is of a name's start");
    desk.search("niunai");
    assert_eq!(list(&desk), [4]);

    desk.search("牛奶");
    desk.go_to(Place::Folder(HOME));
    assert_eq!((list(&desk), shown(&desk)), (vec![3], Some(3)));
    desk.search_everywhere(true);
    assert_eq!(
        (list(&desk), shown(&desk)),
        (vec![2, 3, 4], Some(3)),
        "it stays"
    );
    desk.go_to(Place::Trash);
    assert_eq!((list(&desk), desk.editable()), (vec![6], false));
    assert_eq!(desk.marks().len(), 1);

    desk.search("");
    desk.go_to(Place::Folder(WORK));
    assert_eq!(list(&desk), [1, 2], "all is for searching only");
    assert!(desk.marks().is_empty());
}

#[test]
fn a_note_edited_while_searched_for_stays_and_is_searched_as_it_is() {
    let mut desk = desk();
    desk.open();
    desk.search("很好");
    assert_eq!(list(&desk), [4]);
    desk.edit(at(1), |e| {
        e.select_all();
        e.type_text("不好")
    });
    assert_eq!(list(&desk), [4], "it does not go under the hands");
    desk.search("不好");
    assert_eq!(list(&desk), [4]);
    desk.search("很好");
    assert_eq!(list(&desk), [] as [u8; 0]);
    assert_eq!(desk.shown(), None);
}

/// REQ-1132.
#[test]
fn what_was_deleted_can_be_taken_back_once() {
    let mut desk = desk();
    desk.open();
    desk.choose(note(2), Choice::Only);
    write(&mut desk, at(1), "写");
    desk.choose(note(3), Choice::Only);
    assert_eq!(list(&desk), [2, 1, 3, 4, 5]);
    assert_eq!(desk.trash(&[note(1), note(3)], at(2)), 2);
    assert_eq!((list(&desk), shown(&desk)), (vec![2, 4, 5], Some(4)));
    desk.take_back(at(3));
    assert_eq!((list(&desk), shown(&desk)), (vec![2, 1, 3, 4, 5], Some(1)));
    assert!(desk.editable() && desk.to_take_back() == 0);
    desk.take_back(at(4));
    assert_eq!(desk.list().len(), 5);

    // The last one: the one above it is shown.
    desk.choose(note(5), Choice::Only);
    desk.trash(&[note(5)], at(5));
    assert_eq!(shown(&desk), Some(4));
    desk.search("购");
    desk.trash(&[note(3)], at(6));
    assert_eq!((desk.list().len(), desk.shown()), (0, None));
    desk.take_back(at(7));
    assert_eq!((list(&desk), shown(&desk)), (vec![3], Some(3)));
}

/// REQ-1132 to REQ-1134. Undo shows the first remaining note in list order.
#[test]
fn undo_after_partly_restoring_and_deleting_a_batch() {
    let mut desk = Desk::new(new_id(), None);
    desk.load(Some(vec![]), vec![], at(0));
    let mut ids: Vec<_> = (1..=160)
        .map(|i| desk.add_text("Note", at(i)).unwrap())
        .collect();
    desk.open();
    assert_eq!(desk.trash(&ids[..144], at(161)), 144);
    desk.go_to(Place::Trash);

    let mut restore = ids[80..144].to_vec();
    restore.extend([ids[80], note(255)]);
    desk.restore(&restore, at(162));
    assert_eq!(desk.to_take_back(), 80);
    desk.delete(&[ids[79], ids[79], note(255)], at(163));
    desk.expire(at(164));
    assert_eq!(desk.to_take_back(), 79);

    desk.go_to(Place::All);
    desk.take_back(at(165));
    assert_eq!(desk.shown(), Some(ids[78]));
    assert_eq!(desk.chosen(), [ids[78]]);
    assert_eq!(desk.to_take_back(), 0);
    ids.remove(79);
    ids.reverse();
    assert_eq!(desk.list(), ids);
}

/// REQ-1133 and REQ-1134.
#[test]
fn a_deleted_note_is_read_and_restored() {
    let mut desk = desk();
    desk.open();
    desk.trash(&[note(2)], at(1));
    desk.go_to(Place::Trash);
    assert_eq!((desk.list().len(), desk.editable()), (2, false));
    desk.choose(note(6), Choice::Only);
    let before = desk.lines(note(6)).unwrap().to_vec();
    desk.edit(at(2), |e| e.select_all());
    let picked = desk.read(|e| e.selection().is_empty());
    assert_eq!(picked, Some(false), "it can be copied");
    assert!(desk.lines(note(6)).unwrap() == before);

    desk.restore(&[note(6)], at(3));
    assert_eq!((list(&desk), shown(&desk)), (vec![2], Some(2)));
    desk.go_to(Place::Folder(HOME));
    assert_eq!(list(&desk), [3, 6]);
    desk.choose(note(6), Choice::Only);
    assert!(desk.editable());

    desk.go_to(Place::Trash);
    desk.delete(&[note(2)], at(4));
    assert_eq!((desk.list().len(), desk.shown()), (0, None));
    assert!(desk.to_take_back() == 0, "it is gone for good");
    desk.go_to(Place::All);
    assert_eq!(list(&desk), [1, 3, 4, 5, 6]);

    desk.trash(&[note(1)], at(5));
    desk.expire(at(5 + TRASH_DAYS * DAY));
    assert!(desk.library().head(note(1)).is_none());
    assert!(desk.to_take_back() == 0);
}

/// REQ-1134: the one that took its place is shown, also when its days were over.
#[test]
fn the_next_one_is_shown_when_a_note_is_gone_for_good() {
    let mut desk = desk();
    desk.open();
    desk.trash(&[note(1), note(3), note(4)], at(1));
    desk.go_to(Place::Trash);
    let all = list(&desk);
    assert_eq!(all.len(), 4);
    desk.choose(note(all[2]), Choice::Only);
    desk.delete(&[note(all[2])], at(2));
    assert_eq!(shown(&desk), Some(all[3]));
    desk.delete(&[note(all[3])], at(3));
    assert_eq!(shown(&desk), Some(all[1]), "the last one: the one above it");
}

/// REQ-1127 and REQ-1130.
#[test]
fn a_search_in_the_trash_finds_what_a_deleted_folder_had() {
    let mut desk = desk();
    desk.open();
    desk.go_to(Place::Trash);
    desk.search("牛奶");
    assert_eq!(list(&desk), [6]);
    desk.delete_folder(HOME, at(1)).unwrap();
    let mut found = list(&desk);
    found.sort_unstable();
    assert_eq!((found, shown(&desk)), (vec![3, 6], Some(6)));
}

/// REQ-1126.
#[test]
fn a_note_moved_out_of_the_folder_is_not_shown_there() {
    let mut desk = desk();
    desk.open();
    desk.move_to(&[note(1)], Some(HOME), at(1));
    assert_eq!(shown(&desk), Some(1), "it is still in all of them");
    desk.go_to(Place::Folder(HOME));
    assert_eq!((list(&desk), shown(&desk)), (vec![1, 3], Some(1)));
    desk.move_to(&[note(1)], None, at(2));
    assert_eq!((list(&desk), shown(&desk)), (vec![3], Some(3)));
}

/// REQ-1125 and REQ-1127.
#[test]
fn folders_come_and_go() {
    let mut desk = desk();
    desk.open();
    desk.search("牛奶");
    let new = desk.create_folder(" 旅行 ", at(1)).unwrap();
    assert_eq!((desk.place(), desk.searched()), (Place::Folder(new), ""));
    assert_eq!(desk.shown(), None);
    assert_eq!(desk.create_folder("家", at(1)), Err(FolderError::NameTaken));
    assert_eq!(desk.place(), Place::Folder(new));
    desk.delete_folder(new, at(2)).unwrap();
    assert_eq!((desk.place(), shown(&desk)), (Place::All, Some(1)));

    desk.delete_folder(WORK, at(3)).unwrap();
    assert_eq!((list(&desk), shown(&desk)), (vec![3, 4, 5], Some(3)));
    desk.go_to(Place::Trash);
    assert_eq!(desk.list().len(), 3);
    desk.restore(&[note(2)], at(4));
    desk.go_to(Place::Unfiled);
    assert_eq!(list(&desk), [2, 4, 5]);
    desk.go_to(Place::Folder(WORK));
    assert_eq!(desk.place(), Place::Unfiled, "there is no such folder");
}

/// REQ-1116: the note they were for may be another one by now, or deleted.
#[test]
fn pictures_come_into_a_note_that_is_not_shown() {
    let mut desk = desk();
    desk.open();
    let blank = desk.create(true, at(1));
    let spot = desk.edit(at(1), |e| e.spot()).unwrap();
    desk.choose(note(1), Choice::Only);
    assert!(desk.library().head(blank).is_some(), "it waits for them");
    let (done, again) = desk.insert_pictures(blank, at(2), spot, vec![picture(1)]);
    assert!(done.unwrap().is_ok() && !again);
    assert!(title(desk.lines(blank).unwrap()) == Title::Picture);

    desk.choose(blank, Choice::Only);
    let spot = desk.edit(at(3), |e| e.spot()).unwrap();
    desk.trash(&[blank], at(3));
    desk.go_to(Place::Trash);
    desk.choose(blank, Choice::Only);
    let (done, again) = desk.insert_pictures(blank, at(4), spot, vec![picture(2)]);
    assert!(done.unwrap().is_ok() && again);
    let seen = desk.read(|e| e.lines().iter().filter(|l| l.picture().is_some()).count());
    assert_eq!(seen, Some(2));

    let (done, again) = desk.insert_pictures(note(99), at(5), spot, vec![]);
    assert!(done.is_none() && !again);
}

fn found(desk: &mut Desk, text: &str) -> Vec<(u8, String, String)> {
    let marked = |e: &Excerpt| {
        let mut out = String::new();
        for (i, c) in e.text.chars().enumerate() {
            if e.marks.contains(&(i as u32)) {
                out.extend(['[', c, ']']);
            } else {
                out.push(c);
            }
        }
        out
    };
    let hits = desk.find(text, 3).into_iter();
    hits.map(|h| {
        let name = h.name.as_ref().map_or("图片".to_owned(), marked);
        (h.id.0[0], name, marked(&h.text))
    })
    .collect()
}

/// REQ-1131: the first three in the order of the list, none of 最近删除, and where they match.
#[test]
fn the_input_window_finds_notes() {
    let mut desk = desk();
    let hit = |n: u8, name: &str, text: &str| (n, name.to_owned(), text.to_owned());
    assert_eq!(
        found(&mut desk, "牛奶"),
        [
            hit(2, "预算", "[牛][奶]不算"),
            hit(3, "购物", "[牛][奶]"),
            hit(4, "[牛][奶]", "很好"),
        ]
    );
    assert_eq!(found(&mut desk, "hy"), [hit(1, "[会][议]", "下周一")]);
    assert!(found(&mut desk, "旧的").is_empty(), "in 最近删除");
    assert!(found(&mut desk, "  ").is_empty());
    assert!(!desk.is_open(), "nothing is opened by it");

    // The newest first, and no more than were asked for.
    desk.open();
    desk.create(false, at(1));
    write(&mut desk, at(2), "牛奶又来了");
    let ids: Vec<u8> = found(&mut desk, "牛奶").iter().map(|h| h.0).collect();
    assert_eq!((ids.len(), &ids[1..]), (3, &[2, 3][..]));
    assert_eq!(desk.searched(), "", "the window's own search is left alone");
}

/// A hit far into a long line is seen, and a long text is cut.
#[test]
fn what_is_shown_of_a_long_line_has_the_hit() {
    let mut desk = desk();
    desk.open();
    desk.create(false, at(1));
    let long = format!(
        "\t{}\n {}牛奶\t{}",
        "长".repeat(200),
        "前".repeat(50),
        "后".repeat(200)
    );
    write(&mut desk, at(2), &long);
    let (_, name, text) = found(&mut desk, "牛奶").remove(0);
    assert_eq!(name, format!("{}…", "长".repeat(120)));
    let after = 120 - 10 - 2 - 1;
    assert_eq!(
        text,
        format!("…{}[牛][奶] {}…", "前".repeat(10), "后".repeat(after))
    );
}

/// REQ-1131, K-1108: the note is shown, whatever the window looked at.
#[test]
fn a_note_that_was_found_is_opened() {
    let mut desk = desk();
    assert!(desk.open_on(note(3)));
    assert!(desk.is_open());
    assert_eq!((shown(&desk), desk.place()), (Some(3), Place::All));
    let marks = desk.marks_of("牛奶");
    assert_eq!((marks.len(), marks[0].line), (1, 1));

    desk.go_to(Place::Folder(WORK));
    desk.search("预算");
    assert!(desk.open_on(note(1)));
    assert_eq!((desk.searched(), desk.place()), ("", Place::Folder(WORK)));
    assert_eq!(shown(&desk), Some(1));
    assert!(desk.open_on(note(4)));
    assert_eq!((shown(&desk), desk.place()), (Some(4), Place::All));

    assert!(!desk.open_on(note(6)), "in 最近删除");
    assert!(!desk.open_on(note(99)));
    assert_eq!(shown(&desk), Some(4));
}

/// REQ-1137: what is exported.
#[test]
fn everything_is_exported_by_folder_but_what_was_deleted() {
    let mut desk = desk();
    desk.open();
    let blank = desk.create(false, at(1));
    let all = desk.all_sheets();
    let names: Vec<(&str, usize)> = all.iter().map(|(n, s)| (n.as_str(), s.len())).collect();
    assert_eq!(names, [("未分类", 2), ("工作", 2), ("家", 1)]);
    // 04's REQ-442: the names of files do not follow the language.
    assert!(ft_common::lang::with(ft_common::lang::Lang::En, || desk.all_sheets()) == all);
    assert!(all[2].1[0] == desk.lines(note(3)).unwrap());
    assert_eq!(desk.sheets(&[note(2), blank, note(5)]).len(), 2);
    assert!(desk.has_sheets(Place::All) && desk.has_sheets(Place::Folder(HOME)));
    let mut empty = Desk::new(new_id(), None);
    empty.create(false, at(1));
    assert!(empty.all_sheets().is_empty() && !empty.has_sheets(Place::All));
}

/// REQ-1128, REQ-1137: exporting all gives the same sheets, in the same order, as exporting each place.
#[test]
fn all_sheets_matches_individual_exports() {
    for count in [0, 1, 4, 32, 33, 80] {
        let folders = (1..=count)
            .rev()
            .map(|i| Folder {
                id: FolderId([i; 16]),
                name: format!("Folder {i}"),
                also: vec![],
            })
            .collect();
        let entries = (1..=240)
            .rev()
            .map(|i| {
                let head = Head {
                    id: note(i),
                    folder: match i % 7 {
                        0 => None,
                        1 => Some(FolderId([255; 16])), // No longer present.
                        2 => Some(WORK),
                        _ => Some(FolderId([i % 40 + 1; 16])),
                    },
                    pinned: i % 3 == 0,
                    created: u64::from(i % 4),
                    modified: u64::from(i % 5),
                    trashed: (i % 11 == 0).then_some(at(0).date),
                    with_folder: false,
                };
                let lines = match i % 13 {
                    0 => lines(&["  "]),
                    1 => lines(&["<7>"]),
                    _ => lines(&[&format!("Note {i}"), "[x] done"]),
                };
                let index = Index::new(&lines);
                (head, lines, index)
            })
            .collect();
        let mut desk = Desk::new(new_id(), None);
        desk.load(Some(folders), entries, at(0));
        let library = desk.library();
        let mut expected = Vec::new();
        let folders = library
            .folders()
            .iter()
            .map(|f| (Place::Folder(f.id), f.name.as_str()));
        for (place, name) in std::iter::once((Place::Unfiled, UNFILED.s())).chain(folders) {
            let ids: Vec<_> = library.list(place).iter().map(|h| h.id).collect();
            let sheets = desk.sheets(&ids);
            if !sheets.is_empty() {
                expected.push((name.to_owned(), sheets));
            }
        }
        assert!(desk.all_sheets() == expected, "{count} folders");
    }
}
