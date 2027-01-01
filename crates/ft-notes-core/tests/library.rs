//! Folders, order and 最近删除 (specs/11-notes.md, 2.4 and 2.5), and the files (chapter 3).

mod common;

use common::lines;
use ft_notes_core::file::{read_folders, read_note, write_folders, write_note, ReadError};
use ft_notes_core::library::{days_left, Folder, FolderError, Library, Place};
use ft_notes_core::note::{Digest, FolderId, Head, LineId, NoteId};

const DAY: u64 = 86_400_000;

fn note(n: u8) -> NoteId {
    NoteId([n; 16])
}

fn folder(n: u8) -> FolderId {
    FolderId([n; 16])
}

fn head(n: u8, folder: Option<FolderId>, modified: u64) -> Head {
    Head {
        id: note(n),
        folder,
        pinned: false,
        created: 1,
        modified,
        trashed: None,
        with_folder: false,
    }
}

/// Folder 1 with notes 1 and 2, folder 2 with note 3, and note 4 in none.
fn library() -> Library {
    let mut l = Library::default();
    l.create_folder(folder(1), "工作").unwrap();
    l.create_folder(folder(2), "Home").unwrap();
    for (n, f, modified) in [
        (1, Some(1), 10),
        (2, Some(1), 20),
        (3, Some(2), 30),
        (4, None, 40),
    ] {
        l.add(head(n, f.map(folder), modified));
    }
    l
}

fn list(l: &Library, place: Place) -> Vec<u8> {
    l.list(place).iter().map(|h| h.id.0[0]).collect()
}

#[test]
fn req_1128_pinned_first_then_the_last_changed() {
    let mut l = library();
    assert_eq!(list(&l, Place::All), [4, 3, 2, 1]);
    assert_eq!(l.pin(&[note(1), note(3)], true), [note(1), note(3)]);
    assert_eq!(l.pin(&[note(1)], true), [], "nothing to save");
    assert_eq!(list(&l, Place::All), [3, 1, 4, 2]);
    l.touch(note(1), 50);
    assert_eq!(list(&l, Place::All), [1, 3, 4, 2]);
    assert_eq!(
        l.head(note(3)).unwrap().modified,
        30,
        "pinning is no change of the note"
    );
}

#[test]
fn req_1129_all_pinned_uses_the_first_head_for_each_id() {
    let mut heads: Vec<_> = (1..=159).map(|n| head(n, None, 1)).collect();
    for h in &mut heads {
        h.pinned = h.id != note(159);
    }
    heads.push(head(2, None, 2)); // The first head for 2 is pinned.
    let l = Library::new(vec![], heads);

    assert!(l.all_pinned(&[]));
    assert!(l.all_pinned(&[note(2)]));
    assert!(!l.all_pinned(&[note(200)]));
    for count in [3, 63, 64, 128, 160] {
        let mut ids: Vec<_> = (1..=158).map(note).cycle().take(count).collect();
        assert!(l.all_pinned(&ids));
        for at in [0, count / 2, count - 1] {
            let original = ids[at];
            ids[at] = note(159);
            assert!(!l.all_pinned(&ids));
            ids[at] = note(200);
            assert!(!l.all_pinned(&ids));
            ids[at] = original;
        }
    }
}

#[test]
fn bulk_changes_visit_selected_heads_once_in_library_order() {
    let mut l = Library::new(vec![], (1..=160).map(|n| head(n, None, 1)).collect());
    l.trash(&[note(2), note(159)], 10);
    let mut ids: Vec<_> = (1..=128).rev().map(note).collect();
    ids.extend([note(1), note(2), note(200)]);
    let active: Vec<_> = (1..=128).filter(|&n| n != 2).map(note).collect();
    assert_eq!(l.pin(&ids, true), active);
    assert_eq!(l.pin(&ids, true), []);
    assert_eq!(l.trash(&ids, 20), active);
    assert_eq!(l.head(note(2)).unwrap().trashed, Some(10));
    l.restore(&[note(3)]);
    let gone: Vec<_> = (1..=128).filter(|&n| n != 3).map(note).collect();
    assert_eq!(l.forget(&ids), gone);
    let left: Vec<_> = l.into_heads().into_iter().map(|h| h.id).collect();
    assert_eq!(
        left,
        std::iter::once(3)
            .chain(129..=160)
            .map(note)
            .collect::<Vec<_>>()
    );
}

#[test]
fn req_1126_a_note_is_in_one_folder() {
    let mut l = library();
    assert_eq!(list(&l, Place::Folder(folder(1))), [2, 1]);
    assert_eq!(list(&l, Place::Unfiled), [4]);
    assert_eq!(
        l.move_to(&[note(1), note(3), note(4)], Some(folder(2))),
        [note(1), note(4)]
    );
    assert_eq!(list(&l, Place::Folder(folder(2))), [4, 3, 1]);
    assert_eq!(l.move_to(&[note(1)], None), [note(1)]);
    assert_eq!(list(&l, Place::Unfiled), [1]);
    assert_eq!(l.move_to(&[note(1)], Some(folder(9))), [], "no such folder");
    // The same note again is not a second one.
    l.add(head(1, Some(folder(1)), 11));
    assert_eq!(list(&l, Place::All), [4, 3, 2, 1]);
    l.add(head(1, None, 10));
    // A note whose folder was lost is not lost with it.
    l.add(head(5, Some(folder(9)), 5));
    assert_eq!(list(&l, Place::Unfiled), [1, 5]);
}

#[test]
fn folder_membership_follows_the_folders_even_with_missing_or_repeated_ids() {
    let mut folders: Vec<_> = (1..=64)
        .map(|n| Folder {
            id: folder(n),
            name: n.to_string(),
            also: vec![],
        })
        .collect();
    folders.push(folders[0].clone());
    let missing = folder(99);
    let mut l = Library::new(
        folders,
        vec![
            head(1, Some(folder(1)), 10),
            head(2, Some(folder(1)), 20),
            head(2, Some(folder(1)), 20),
            head(3, Some(missing), 30),
        ],
    );
    assert!(list(&l, Place::Folder(missing)).is_empty());
    assert_eq!(list(&l, Place::Unfiled), [3]);
    assert_eq!(list(&l, Place::Folder(folder(1))), [2, 2, 1]);
    l.create_folder(missing, "New").unwrap();
    l.rename_folder(missing, "Renamed").unwrap();
    l.move_folder(missing, 0);
    assert_eq!(l.folders()[0].name, "Renamed");
    assert_eq!(list(&l, Place::Folder(missing)), [3]);
    assert!(list(&l, Place::Unfiled).is_empty());

    l.trash(&[note(1)], 40);
    assert_eq!(list(&l, Place::Folder(folder(1))), [2, 2]);
    assert_eq!(l.delete_folder(folder(1), 50), [note(2), note(2)]);
    assert_eq!(l.folder_of(l.head(note(1)).unwrap()), None);
    assert_eq!(list(&l, Place::Trash), [2, 2, 1]);
    assert_eq!(list(&l, Place::Folder(missing)), [3]);
}

#[test]
fn req_1125_folder_names() {
    let mut l = library();
    for name in ["", " \u{3000}"] {
        assert_eq!(
            l.create_folder(folder(3), name),
            Err(FolderError::EmptyName)
        );
    }
    for name in [
        "工作",
        " HOME ",
        "全部笔记",
        "未分类",
        "最近删除",
        "All Notes",
        "uncategorized",
        "Recently Deleted",
    ] {
        assert_eq!(
            l.create_folder(folder(3), name),
            Err(FolderError::NameTaken),
            "{name}"
        );
    }
    assert_eq!(
        l.rename_folder(folder(2), " HOME "),
        Ok(()),
        "its own name in other letters"
    );
    assert_eq!(
        l.rename_folder(folder(2), "工作"),
        Err(FolderError::NameTaken)
    );
    assert_eq!(
        l.create_folder(folder(1), "旅行"),
        Err(FolderError::IdTaken)
    );
    l.create_folder(folder(3), "旅行").unwrap();
    let names = |l: &Library| {
        l.folders()
            .iter()
            .map(|f| f.name.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&l), ["工作", "HOME", "旅行"]);
    l.move_folder(folder(3), 0);
    assert_eq!(names(&l), ["旅行", "工作", "HOME"]);
    l.move_folder(folder(3), 9);
    assert_eq!(names(&l), ["工作", "HOME", "旅行"]);
}

#[test]
fn k_1107_a_deleted_folder_sends_its_notes_to_the_trash() {
    let mut l = library();
    l.trash(&[note(1)], 100);
    assert_eq!(
        l.delete_folder(folder(1), 200),
        [note(2)],
        "note 1 was there already"
    );
    assert_eq!(l.head(note(1)).unwrap().trashed, Some(100));
    assert_eq!(list(&l, Place::Trash), [2, 1]);
    assert_eq!(list(&l, Place::All), [4, 3]);
    assert_eq!(l.restore(&[note(1), note(2)]), [note(1), note(2)]);
    assert_eq!(list(&l, Place::Unfiled), [4, 2, 1]);
}

#[test]
fn req_1132_deleting_and_taking_it_back() {
    let mut l = library();
    l.pin(&[note(1)], true);
    let before = l.head(note(1)).cloned();
    assert_eq!(l.trash(&[note(1)], 100), [note(1)]);
    assert_eq!(l.trash(&[note(1)], 200), []);
    // Nothing but restoring and deleting for good is done to a note that is there.
    assert_eq!(l.pin(&[note(1)], false), []);
    assert_eq!(l.move_to(&[note(1)], None), []);
    l.touch(note(1), 300);
    assert_eq!(l.restore(&[note(1)]), [note(1)]);
    assert_eq!(l.head(note(1)).cloned(), before);
    assert_eq!(l.restore(&[note(1)]), []);
}

#[test]
fn bulk_restore_matches_individual_restores_in_library_order() {
    let heads: Vec<_> = (1..=130)
        .map(|n| {
            let original = match n % 4 {
                0 => Some(folder(1)),
                1 => Some(folder(200)), // An alias of folder 1.
                2 => Some(folder(201)), // Deleted with the folder.
                _ => None,
            };
            Head {
                trashed: (n != 4).then_some(10),
                with_folder: n % 4 == 2,
                ..head(n, original, 1)
            }
        })
        .collect();
    for count in [1, 63, 80] {
        let mut folders: Vec<_> = (1..=count)
            .map(|n| Folder {
                id: folder(n),
                name: n.to_string(),
                also: vec![],
            })
            .collect();
        folders[0].also.push(folder(200));
        for size in [63, 64, 128] {
            let mut ids: Vec<_> = (1..=size - 2).rev().map(note).collect();
            ids.extend([note(1), note(250)]);
            let mut bulk = Library::new(folders.clone(), heads.clone());
            let mut single = Library::new(folders.clone(), heads.clone());
            let expected: Vec<_> = heads
                .iter()
                .filter(|h| ids.contains(&h.id))
                .flat_map(|h| single.restore(&[h.id]))
                .collect();
            assert_eq!(bulk.restore(&ids), expected);
            assert_eq!(bulk.into_heads(), single.into_heads());
        }
    }
}

#[test]
fn req_1133_thirty_days() {
    let mut l = library();
    l.trash(&[note(1)], 5 * DAY);
    l.trash(&[note(2)], 6 * DAY);
    let left = |l: &Library, now| days_left(l.head(note(1)).unwrap(), now);
    assert_eq!(left(&l, 5 * DAY), Some(30));
    assert_eq!(left(&l, 5 * DAY + 1), Some(30));
    assert_eq!(left(&l, 6 * DAY), Some(29));
    assert_eq!(left(&l, 0), Some(30), "the clock was put back");
    assert_eq!(left(&l, 35 * DAY - 1), Some(1));
    assert_eq!(l.expired(35 * DAY - 1), []);
    assert_eq!(l.expired(35 * DAY), [note(1)]);
    assert_eq!(days_left(l.head(note(3)).unwrap(), 0), None);
    // Only what is in the trash can be deleted for good.
    assert_eq!(l.forget(&[note(1), note(3)]), [note(1)]);
    assert!(l.head(note(1)).is_none() && l.head(note(3)).is_some());
}

#[test]
fn a_note_file_gives_the_note_back() {
    let head = Head {
        folder: Some(folder(2)),
        pinned: true,
        trashed: Some(9),
        ..head(1, None, 7)
    };
    let lines = lines(&["# \"标题\"", "\t- \u{0}\\", "[x] ", "<7>", ""]);
    assert!(read_note(&write_note(&head, &lines)) == Ok((head, lines)));
}

#[test]
fn ids_and_digests_keep_two_lowercase_hex_digits_per_byte() {
    fn check(value: impl std::fmt::Display + serde::Serialize, bytes: &[u8]) {
        let expected: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(value.to_string(), expected);
        assert_eq!(
            serde_json::to_string(&value).unwrap(),
            format!(r#""{expected}""#)
        );
    }

    // Exercise every byte at every position, including a leading zero.
    for start in 0..=u8::MAX {
        let byte = |i| start.wrapping_add(i as u8);
        let id = std::array::from_fn(byte);
        let digest = std::array::from_fn(byte);
        check(NoteId(id), &id);
        check(FolderId(id), &id);
        check(LineId(id), &id);
        check(Digest(digest), &digest);
    }
}

/// The format as version 1 of it is on users' disks: this text must stay readable.
#[test]
fn the_format_of_version_1() {
    let text = concat!(
        r#"{"v":1,"data":{"id":"01010101010101010101010101010101","folder":null,"pinned":false,"created":1,"modified":7,"trashed":null,"lines":["#,
        r#"{"id":"00000000000000000000000000000001","style":"todo","done":true,"text":"买牛奶"},"#,
        r#"{"id":"00000000000000000000000000000002","style":"body","text":""},"#,
        r#"{"id":"00000000000000000000000000000003","picture":{"sha256":"0707070707070707070707070707070707070707070707070707070707070707","format":"png","width":40,"height":30}}]}}"#
    );
    let (head, lines) = (head(1, None, 7), lines(&["[x] 买牛奶", "", "<7>"]));
    assert_eq!(write_note(&head, &lines), text);
    assert!(read_note(text) == Ok((head, lines)));
    let folders = r#"{"v":1,"data":[{"id":"01010101010101010101010101010101","name":"工作"}]}"#;
    let kept = [Folder {
        id: folder(1),
        name: "工作".into(),
        also: vec![],
    }];
    assert_eq!(write_folders(&kept), folders);
    assert_eq!(read_folders(folders).as_deref(), Ok(&kept[..]));
}

#[test]
fn safe_1102_and_1103_a_file_that_is_not_understood_whole_is_refused() {
    let good = write_note(&head(1, None, 7), &lines(&["[x] a", "b", "<7>"]));
    assert!(read_note(&good).is_ok());
    let bad = |from: &str, to: &str| {
        assert!(good.contains(from), "{from}");
        read_note(&good.replacen(from, to, 1)).err()
    };
    let damaged = Some(ReadError::Damaged);
    assert_eq!(bad(r#""v":1"#, r#""v":3"#), Some(ReadError::Newer(3)));
    assert_eq!(
        bad(r#""v":1,"data":{"#, r#""v":3,"other":{"#),
        Some(ReadError::Newer(3)),
        "whatever else a newer file holds"
    );
    assert_eq!(bad(r#""v":1"#, r#""v":0"#), damaged);
    assert_eq!(
        bad(r#""pinned":false"#, r#""pinned":false,"colour":1"#),
        damaged,
        "a field this version does not know"
    );
    assert_eq!(bad(r#""text":"b""#, r#""text":"b","colour":1"#), damaged);
    assert_eq!(bad(r#""text":"b""#, r#""text":"b\nc""#), damaged);
    assert_eq!(bad(r#""text":"b""#, r#""text":"b","done":true"#), damaged);
    assert_eq!(bad(r#""style":"body","#, r#""style":"table","#), damaged);
    assert_eq!(bad(r#""style":"body","#, ""), damaged);
    assert_eq!(bad("0002", "0001"), damaged, "one id twice");
    assert_eq!(bad("0101", "01AB"), damaged, "ids are in lower case");
    for text in ["", "{}", "乱码", "[1]", &good[..good.len() - 1]] {
        assert_eq!(read_note(text).err(), damaged);
    }
    let none = write_note(&head(1, None, 7), &[]);
    assert_eq!(read_note(&none).err(), damaged, "a note has a line");
    // Every field that is always written has to be there, and none is null that never is.
    assert_eq!(bad(r#""folder":null,"#, ""), damaged);
    assert_eq!(bad(r#""trashed":null,"#, ""), damaged);
    assert_eq!(bad(r#""pinned":false,"#, ""), damaged);
    assert_eq!(
        bad(r#""text":"b""#, r#""text":"b","picture":null"#),
        damaged
    );
}

#[test]
fn folders_that_could_not_have_been_made_are_refused() {
    let read = |folders: &[(u8, &str)]| {
        let made = |(id, name): &(u8, &str)| Folder {
            id: folder(*id),
            name: (*name).to_owned(),
            also: vec![],
        };
        read_folders(&write_folders(
            &folders.iter().map(made).collect::<Vec<_>>(),
        ))
        .map(|f| f.len())
    };
    assert_eq!(read(&[(1, "Home"), (2, "工作")]), Ok(2));
    assert_eq!(read(&[]), Ok(0));
    for folders in [
        [(1, "a"), (1, "b")],
        [(1, "Home"), (2, "HOME")],
        [(1, "a"), (2, "")],
        [(1, "a"), (2, " b")],
        [(1, "a"), (2, "未分类")],
    ] {
        assert_eq!(read(&folders), Err(ReadError::Damaged), "{folders:?}");
    }
}

#[test]
fn stored_names_follow_folder_creation_without_trimming_or_reordering() {
    for name in [
        "İ",
        "i\u{307}",
        "i",
        "工作",
        "工作\u{3000}",
        "全部笔记",
        "未分类",
        "最近删除",
        "ALL notes",
        "Uncategorized",
        "Recently DELETED",
    ] {
        let mut l = Library::default();
        l.create_folder(folder(3), "İ").unwrap();
        l.create_folder(folder(1), "Home").unwrap();
        let mut stored = l.folders().to_vec();
        stored.push(Folder {
            id: folder(2),
            name: name.into(),
            also: vec![],
        });
        let expected = if l.create_folder(folder(2), name).is_ok() && name.trim() == name {
            Ok(l.folders())
        } else {
            Err(&ReadError::Damaged)
        };
        assert_eq!(read_folders(&write_folders(&stored)).as_deref(), expected);
    }
}

#[test]
fn safe_1105_debug_output_has_no_folder_name() {
    assert!(!format!("{:?}", library().folders()).contains("工作"));
}

/// 04's REQ-442: a folder that had a fixed place's English name before there was English stays as it is.
#[test]
fn a_folder_that_already_has_a_fixed_places_name_keeps_it() {
    let mut l = Library::new(
        vec![Folder {
            id: folder(1),
            name: "All Notes".into(),
            also: vec![],
        }],
        Vec::new(),
    );
    assert_eq!(l.folders()[0].name, "All Notes");
    assert_eq!(l.rename_folder(folder(1), "工作"), Ok(()));
    assert_eq!(
        l.rename_folder(folder(1), "All Notes"),
        Err(FolderError::NameTaken)
    );
}
