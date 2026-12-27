//! Saving, 最近删除 and pictures (specs/11-notes.md, 2.3, 2.5, 2.6 and chapter 3), against a disk made of two maps.

mod common;

use std::collections::{BTreeMap, BTreeSet, HashSet};

use common::{ids, picture};
use ft_notes_core::edit::{Editor, Pos, Selection};
use ft_notes_core::file::{read_folders, read_note, write_note};
use ft_notes_core::fragment::Fragment;
use ft_notes_core::library::{FolderError, Place, TRASH_DAYS};
use ft_notes_core::note::{Digest, FolderId, Head, Line, NoteId, Picture, Style};
use ft_notes_core::notes::{Job, Notes, Now, Task};
use ft_notes_core::saves::{File, Saves, LONGEST, PAUSE, RETRY};

const DAY: u64 = 86_400_000;

fn at(tick: u64) -> Now {
    Now {
        date: 1_000_000 + tick,
        tick,
    }
}

/// Files that are written whole or not at all, as the real ones are.
#[derive(Clone, Default)]
struct Disk {
    notes: BTreeMap<NoteId, String>,
    folders: Option<String>,
    pictures: BTreeSet<[u8; 32]>,
    full: bool,
}

impl Disk {
    fn run(&mut self, job: &Job) -> bool {
        if self.full {
            return false;
        }
        match job {
            Job::WriteNote { id, text } => drop(self.notes.insert(*id, text.clone())),
            Job::WriteFolders { text } => self.folders = Some(text.clone()),
            Job::DeleteNote(id) => drop(self.notes.remove(id)),
            Job::Sweep { used, .. } => self
                .pictures
                .retain(|p| used.iter().any(|used| used.0 == *p)),
        }
        true
    }

    /// Does what is due, and what comes due by that. Gives back how many jobs there were.
    fn settle(&mut self, notes: &mut Notes, now: Now) -> usize {
        let mut count = 0;
        loop {
            let jobs = notes.jobs(now);
            if jobs.is_empty() {
                return count;
            }
            for job in jobs {
                count += 1;
                let done = self.run(&job);
                notes.done(job.task(), done, now);
            }
        }
    }

    fn read(&self) -> Vec<(Head, Vec<Line>)> {
        let read = |text: &String| read_note(text).expect("every file is whole");
        self.notes.values().map(read).collect()
    }

    /// The program is started again.
    fn start(&self, now: Now) -> Notes {
        let mut notes = Notes::new(new_ids(1 << 40));
        let folders = self.folders.as_deref().map_or(Ok(vec![]), read_folders);
        notes.load(Some(folders.unwrap()), self.read(), now);
        notes
    }

    fn text(&self, id: NoteId) -> Option<String> {
        let (_, lines) = read_note(self.notes.get(&id)?).unwrap();
        Some(text(&lines))
    }
}

fn new_ids(first: u64) -> impl Fn() -> [u8; 16] {
    let next = std::cell::RefCell::new(ids(first));
    move || next.borrow_mut()()
}

fn text(lines: &[Line]) -> String {
    let words = lines.iter().filter_map(|l| l.words());
    words
        .map(|w| w.text.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

fn started() -> (Notes, Disk) {
    let mut disk = Disk::default();
    let mut notes = disk.start(at(0));
    disk.settle(&mut notes, at(0));
    (notes, disk)
}

fn type_text(notes: &mut Notes, id: NoteId, text: &str, now: Now) {
    notes.edit(id, now, |e| e.type_text(text).unwrap()).unwrap();
}

fn list(notes: &Notes, place: Place) -> Vec<NoteId> {
    notes.library().list(place).iter().map(|h| h.id).collect()
}

// ---- When ----

const A: File = File::Note(NoteId([1; 16]));

#[test]
fn bulk_jobs_keep_file_order_and_retry_only_due_changes() {
    // The folders file adds one job. Exercise both sides of the 64-file cutoff and a full batch.
    for due in [62, 63, 64, 128] {
        check_due_jobs(due);
    }
}

fn check_due_jobs(due: usize) {
    let (mut notes, mut disk) = started();
    let mut ids: Vec<_> = (1..=128).map(|n| NoteId([n; 16])).collect();
    let entry = |id, modified| {
        let head = Head {
            id,
            folder: None,
            pinned: false,
            created: 1,
            modified,
            trashed: None,
            with_folder: false,
        };
        (head, common::lines(&["text"]))
    };
    let mut entries: Vec<_> = ids.iter().rev().map(|&id| entry(id, 1)).collect();
    // Like a single save, a batch must use the first head for this id.
    entries.push(entry(ids[2], 2));
    ids.truncate(due);
    notes.load(Some(vec![]), entries, at(0));
    let later = notes.create(None, at(0));
    type_text(&mut notes, later, "later", at(0));
    let mut selected = ids.clone();
    selected.extend([ids[2], NoteId([200; 16])]); // A duplicate and a stale id add no jobs.
    notes.pin(&selected, true, at(0));
    notes.trash(&ids[..2], at(0));
    notes.delete(&ids[..1], at(0));
    notes.create_folder("work", at(0)).unwrap();

    let jobs = notes.jobs(at(0));
    assert_eq!(jobs.len(), ids.len() + 1);
    assert!(matches!(jobs.last(), Some(Job::WriteFolders { .. })));
    for (&id, job) in ids.iter().zip(&jobs) {
        assert_eq!(job.task(), Task::File(File::Note(id)));
        if id == ids[0] {
            assert!(matches!(job, Job::DeleteNote(_)));
        } else {
            let Job::WriteNote { text, .. } = job else {
                panic!()
            };
            let head = notes.library().head(id).unwrap();
            assert_eq!(*text, write_note(head, notes.lines(id).unwrap()));
        }
    }
    assert!(notes.jobs(at(0)).is_empty());
    for job in jobs {
        notes.done(job.task(), false, at(0));
    }
    assert_eq!(disk.settle(&mut notes, at(PAUSE)), 1);
    assert_eq!(disk.text(later).as_deref(), Some("later"));
    assert!(notes.failing() && notes.jobs(at(RETRY - 1)).is_empty());
    disk.settle(&mut notes, at(RETRY));
    assert!(notes.all_saved() && !notes.failing());
    assert_eq!(disk.notes.len(), ids.len());
    assert!(!disk.notes.contains_key(&ids[0]));
    assert_eq!(
        read_note(&disk.notes[&ids[1]]).unwrap().0.trashed,
        Some(at(0).date)
    );
}

#[test]
fn req_1135_saved_after_a_pause_and_at_the_latest_every_five_seconds() {
    let mut saves = Saves::default();
    saves.changed(A, 100);
    assert_eq!(saves.next(), Some(100 + PAUSE));
    assert_eq!(saves.take(99 + PAUSE), []);
    assert_eq!(saves.take(100 + PAUSE), [A]);
    saves.done(A, true, 100 + PAUSE);
    assert!(saves.all_saved());

    // Typing without a pause, for a minute.
    let mut written = vec![0];
    for now in (0..60_000).step_by(100) {
        saves.changed(A, now);
        for file in saves.take(now) {
            saves.done(file, true, now);
            written.push(now);
        }
    }
    assert!(written.windows(2).all(|w| w[1] - w[0] <= LONGEST + 100));
    const { assert!(PAUSE < 1_000 && LONGEST < 5_000) };
}

#[test]
fn a_change_while_the_file_is_written_is_written_after_it() {
    let mut saves = Saves::default();
    saves.changed_at_once(A, 0);
    assert_eq!(saves.take(0), [A]);
    saves.changed_at_once(A, 1);
    assert_eq!(saves.take(9_999), [], "one writing at a time");
    assert_eq!(saves.next(), None, "nothing to wait for but the answer");
    saves.done(A, true, 2);
    assert!(!saves.saved(A));
    assert_eq!(saves.take(2), [A]);
    saves.done(A, true, 3);
    assert!(saves.saved(A));
}

#[test]
fn req_1136_a_failure_is_shown_until_a_try_succeeds() {
    let mut saves = Saves::default();
    saves.changed_at_once(A, 0);
    saves.take(0);
    saves.done(A, false, 10);
    assert!(saves.failing() && !saves.all_saved());
    saves.changed(A, 20);
    assert_eq!(saves.next(), Some(10 + RETRY), "typing does not try sooner");
    // Leaving the note tries at once, but only once.
    saves.hurry(A);
    assert_eq!(saves.take(30), [A]);
    assert!(saves.failing(), "not known yet");
    saves.done(A, false, 40);
    assert_eq!(saves.next(), Some(40 + RETRY));
    assert_eq!(saves.take(40 + RETRY), [A]);
    saves.done(A, true, 41 + RETRY);
    assert!(!saves.failing() && saves.all_saved());
}

// ---- Notes ----

#[test]
fn req_1106_a_note_nothing_was_written_in_leaves_nothing() {
    let (mut notes, mut disk) = started();
    let id = notes.create(None, at(0));
    assert_eq!(list(&notes, Place::All), [id]);
    notes.edit(id, at(1), |e| {
        e.switch_style(Style::Todo);
        e.enter().unwrap();
    });
    notes.pin(&[id], true, at(1));
    assert_eq!(disk.settle(&mut notes, at(9_999)), 0);
    notes.leave(id);
    assert_eq!(list(&notes, Place::All), []);

    let id = notes.create(None, at(0));
    assert_eq!(notes.trash(&[id], at(0)), [], "nor in 最近删除");
    assert_eq!(list(&notes, Place::Trash), []);
    notes.create(None, at(0));
    notes.close();
    assert_eq!(list(&notes, Place::All), []);
    disk.settle(&mut notes, at(99_999));
    assert!(disk.notes.is_empty());

    // One whose words were deleted again is kept.
    let id = notes.create(None, at(0));
    type_text(&mut notes, id, "a", at(0));
    notes.edit(id, at(1), |e| e.backspace(0));
    notes.leave(id);
    disk.settle(&mut notes, at(1));
    assert_eq!(disk.text(id).as_deref(), Some(""));
}

#[test]
fn req_1135_leaving_closing_and_ending_save_at_once() {
    let (mut notes, mut disk) = started();
    let id = notes.create(None, at(0));
    type Act = fn(&mut Notes, NoteId);
    let steps: [(&str, Act); 3] = [
        ("a", Notes::leave),
        ("ab", |n, _| n.close()),
        ("abc", |n, _| n.save_all()),
    ];
    for (whole, act) in steps {
        notes.edit(id, at(5), |e| e.select_all());
        type_text(&mut notes, id, whole, at(5));
        assert_eq!(disk.settle(&mut notes, at(5)), 0, "not yet");
        act(&mut notes, id);
        assert!(!notes.all_saved());
        disk.settle(&mut notes, at(5));
        assert_eq!(disk.text(id).as_deref(), Some(whole));
        assert!(notes.all_saved());
    }
}

#[test]
fn moving_the_caret_changes_nothing() {
    let (mut notes, mut disk) = started();
    let id = notes.add_text("a\nb", at(0)).unwrap();
    disk.settle(&mut notes, at(0));
    notes.edit(id, at(50), |e| e.select_all()).unwrap();
    notes.leave(id);
    assert!(notes.all_saved());
    assert_eq!(notes.library().head(id).unwrap().modified, at(0).date);
}

#[test]
fn req_1104_a_text_becomes_a_note_in_no_folder_as_it_is() {
    let (mut notes, mut disk) = started();
    let id = notes.add_text("  - a\r\n\r\n# b", at(7)).unwrap();
    disk.settle(&mut notes, at(7));
    assert_eq!(disk.text(id).as_deref(), Some("  - a\n\n# b"));
    let (head, lines) = disk.read().remove(0);
    assert_eq!((head.folder, head.modified), (None, at(7).date));
    assert!(lines
        .iter()
        .all(|l| l.words().unwrap().mark.style == Style::Body));
    assert!(notes.add_text(" \n\t", at(8)).is_none());
    assert!(notes.add_text(&"a".repeat(1_048_577), at(8)).is_none());
    assert!(notes.add_text(&"a".repeat(1_048_576), at(8)).is_some());
}

#[test]
fn req_1113_undo_is_there_until_the_window_closes() {
    let (mut notes, _) = started();
    let (a, b) = (notes.create(None, at(0)), notes.create(None, at(0)));
    type_text(&mut notes, a, "a", at(0));
    notes.leave(a);
    type_text(&mut notes, b, "b", at(0));
    notes.leave(b);
    assert!(notes.open(a).unwrap().can_undo());
    notes.close();
    assert!(!notes.open(a).unwrap().can_undo());
    assert_eq!(text(notes.lines(a).unwrap()), "a");
}

#[test]
fn k_1111_what_could_not_be_saved_stays_and_is_saved_later() {
    let (mut notes, mut disk) = started();
    let id = notes.add_text("old", at(0)).unwrap();
    disk.settle(&mut notes, at(0));
    disk.full = true;
    type_text(&mut notes, id, "new ", at(0));
    disk.settle(&mut notes, at(PAUSE));
    assert!(notes.failing());
    notes.close();
    notes.save_all();
    disk.settle(&mut notes, at(PAUSE));
    // K-1116: this is what the program looks at before it ends.
    assert!(!notes.all_saved());
    assert_eq!(disk.text(id).as_deref(), Some("old"));
    assert_eq!(text(notes.lines(id).unwrap()), "new old");
    disk.full = false;
    let next = notes.next_job().unwrap();
    assert_eq!(next, PAUSE + RETRY);
    disk.settle(&mut notes, at(next));
    assert_eq!(disk.text(id).as_deref(), Some("new old"));
    assert!(!notes.failing() && notes.all_saved());
}

// ---- Before the files are read ----

#[test]
fn a_note_can_be_written_while_the_others_are_read() {
    let (mut old, mut disk) = started();
    let kept = old.add_text("kept", at(0)).unwrap();
    let folder = old.create_folder("工作", at(0)).unwrap();
    disk.settle(&mut old, at(0));
    disk.pictures.insert([9; 32]);

    let mut notes = Notes::new(new_ids(1 << 30));
    let new = notes.create(None, at(0));
    type_text(&mut notes, new, "new", at(0));
    assert_eq!(
        notes.create_folder("a", at(0)),
        Err(FolderError::Unreadable),
        "it would take the place of the folders on the disk"
    );
    disk.settle(&mut notes, at(PAUSE));
    assert_eq!(disk.text(new).as_deref(), Some("new"));
    assert!(disk.pictures.contains(&[9; 32]), "it may be used");

    let read = disk.clone().read();
    let folders = read_folders(disk.folders.as_deref().unwrap()).unwrap();
    type_text(&mut notes, new, "er", at(PAUSE));
    notes.load(Some(folders), read, at(PAUSE));
    assert_eq!(text(notes.lines(new).unwrap()), "newer");
    assert_eq!(text(notes.lines(kept).unwrap()), "kept");
    assert_eq!(list(&notes, Place::All).len(), 2);
    assert_eq!(notes.library().folders()[0].id, folder);
    disk.settle(&mut notes, at(2 * PAUSE));
    assert!(disk.pictures.is_empty());
}

#[test]
fn safe_1103_folders_of_a_newer_version_are_not_changed() {
    let mut notes = Notes::new(new_ids(0));
    let (mut old, mut disk) = started();
    let id = old.add_text("a", at(0)).unwrap();
    disk.settle(&mut old, at(0));
    notes.load(None, disk.read(), at(0));
    let folder = FolderId([1; 16]);
    let refused = Err(FolderError::Unreadable);
    assert_eq!(notes.create_folder("a", at(0)).map(drop), refused);
    assert_eq!(notes.rename_folder(folder, "a", at(0)), refused);
    assert_eq!(notes.move_folder(folder, 0, at(0)), refused);
    assert_eq!(notes.delete_folder(folder, at(0)), refused);
    // The notes work.
    type_text(&mut notes, id, "b", at(0));
    disk.settle(&mut notes, at(PAUSE));
    assert_eq!(disk.text(id).as_deref(), Some("ba"));
    assert!(disk.folders.is_none());
}

// ---- 最近删除 ----

#[test]
fn k_1107_a_deleted_folder_then_one_note_restored() {
    let (mut notes, mut disk) = started();
    let folder = notes.create_folder("工作", at(0)).unwrap();
    let made: Vec<NoteId> = (0..3).map(|_| notes.create(Some(folder), at(0))).collect();
    for id in &made {
        type_text(&mut notes, *id, "a", at(0));
    }
    let blank = notes.create(Some(folder), at(0));
    disk.pictures.insert([1; 32]);
    notes.edit(made[0], at(0), |e| {
        let spot = e.spot();
        e.insert_pictures(spot, vec![picture(1)]).unwrap()
    });
    notes.delete_folder(folder, at(1)).unwrap();
    // The program ends between any two of the files: no note is outside 最近删除 without its folder.
    let mut partly = disk.clone();
    let mut folders_written = false;
    loop {
        let jobs = notes.jobs(at(1));
        if jobs.is_empty() {
            break;
        }
        for job in jobs {
            partly.run(&job);
            folders_written |= matches!(job, Job::WriteFolders { .. });
            let seen = partly.start(at(1));
            assert!(!folders_written || list(&seen, Place::All).is_empty());
            notes.done(job.task(), disk.run(&job), at(1));
        }
    }
    assert!(folders_written);
    disk.settle(&mut notes, at(1));
    assert!(notes.lines(blank).is_none());

    let mut notes = disk.start(at(2));
    assert_eq!(list(&notes, Place::Trash).len(), 3);
    assert!(notes.open(made[0]).is_none(), "it cannot be edited");
    assert!(notes.edit(made[0], at(2), |_| ()).is_none());
    notes.restore(&[made[0]], at(2));
    disk.settle(&mut notes, at(2));
    let notes = disk.start(at(3));
    assert_eq!(list(&notes, Place::Unfiled), [made[0]]);
    assert_eq!(
        notes.lines(made[0]).unwrap()[1].picture(),
        Some(&picture(1))
    );
    assert!(disk.pictures.contains(&[1; 32]));
}

/// The folders are written last, whatever happens to the notes: one is being written as the folder is deleted, and then
/// fails.
#[test]
fn req_1127_a_folder_goes_only_after_its_notes() {
    let (mut notes, mut disk) = started();
    let folder = notes.create_folder("工作", at(0)).unwrap();
    let id = notes.create(Some(folder), at(0));
    type_text(&mut notes, id, "a", at(0));
    disk.settle(&mut notes, at(PAUSE));
    type_text(&mut notes, id, "b", at(PAUSE));
    notes.leave(id);
    let older = notes.jobs(at(PAUSE)).remove(0);
    notes.delete_folder(folder, at(PAUSE)).unwrap();
    assert!(
        notes.jobs(at(PAUSE)).is_empty(),
        "the note is being written"
    );
    assert_eq!(notes.next_job(), None);
    answer(&mut notes, &mut disk, older, PAUSE);
    let newer = notes.jobs(at(PAUSE));
    assert!(matches!(newer[..], [Job::WriteNote { .. }]));
    notes.done(newer[0].task(), false, at(PAUSE));
    notes.save_all();
    let again = notes.jobs(at(PAUSE)).remove(0);
    assert!(matches!(again, Job::WriteNote { .. }));
    assert!(notes.jobs(at(PAUSE)).is_empty());
    answer(&mut notes, &mut disk, again, PAUSE);
    let last = notes.jobs(at(PAUSE));
    assert!(matches!(last[..], [Job::WriteFolders { .. }]));
}

#[test]
fn req_1132_undoing_a_deletion_brings_back_the_note_and_its_undo_steps() {
    let (mut notes, mut disk) = started();
    let id = notes.create(None, at(0));
    type_text(&mut notes, id, "a", at(0));
    let trashed = notes.trash(&[id], at(1));
    disk.settle(&mut notes, at(1));
    assert!(disk.read()[0].0.trashed.is_some());
    notes.restore(&trashed, at(2));
    disk.settle(&mut notes, at(2));
    assert!(disk.read()[0].0.trashed.is_none());
    assert!(notes.open(id).unwrap().can_undo());
}

#[test]
fn req_1133_a_note_goes_after_30_days_also_while_the_program_runs() {
    let (mut notes, mut disk) = started();
    disk.pictures.insert([1; 32]);
    let id = notes.create(None, at(0));
    notes.edit(id, at(0), |e| {
        let spot = e.spot();
        e.insert_pictures(spot, vec![picture(1)]).unwrap()
    });
    notes.trash(&[id], at(0));
    disk.settle(&mut notes, at(0));
    let over = TRASH_DAYS * DAY;
    notes.expire(at(over - 1));
    disk.settle(&mut notes, at(over - 1));
    assert_eq!((disk.notes.len(), disk.pictures.len()), (1, 1));

    let mut again = disk.clone();
    let mut later = again.start(at(over));
    again.settle(&mut later, at(over));
    notes.expire(at(over));
    disk.settle(&mut notes, at(over));
    for disk in [again, disk] {
        assert_eq!((disk.notes.len(), disk.pictures.len()), (0, 0));
    }
}

#[test]
fn req_1134_a_note_deleted_for_good_takes_only_its_own_pictures() {
    let (mut notes, mut disk) = started();
    let make = |notes: &mut Notes, pictures: &[u8]| {
        let id = notes.create(None, at(0));
        let pictures: Vec<Picture> = pictures.iter().map(|n| picture(*n)).collect();
        notes.edit(id, at(0), |e| {
            let spot = e.spot();
            e.insert_pictures(spot, pictures).unwrap()
        });
        id
    };
    disk.pictures.extend([[1; 32], [2; 32], [3; 32]]);
    let (a, b) = (make(&mut notes, &[1, 2]), make(&mut notes, &[2, 3]));
    notes.delete(&[a], at(0));
    assert!(notes.lines(a).is_some(), "only from 最近删除");
    // Picture 3 is only in an undo step of a note in 最近删除.
    notes.edit(b, at(0), |e| {
        e.select_all();
        e.delete_selection();
    });
    notes.edit(b, at(0), |e| e.paste(Fragment::from_text("x")).unwrap());
    notes.trash(&[a], at(0));
    disk.settle(&mut notes, at(PAUSE));
    assert_eq!(disk.pictures.len(), 3);

    notes.delete(&[a], at(PAUSE));
    let jobs = notes.jobs(at(PAUSE));
    assert!(matches!(jobs[..], [Job::DeleteNote(id)] if id == a));
    assert!(notes.next_job().is_none(), "the pictures wait for the file");
    disk.run(&jobs[0]);
    notes.done(jobs[0].task(), true, at(PAUSE));
    let jobs = notes.jobs(at(PAUSE));
    let [Job::Sweep { used, chosen }] = &jobs[..] else {
        panic!("a sweep");
    };
    let numbers = |set: &HashSet<Digest>| set.iter().map(|d| d.0[0]).collect::<BTreeSet<_>>();
    assert_eq!(numbers(used), BTreeSet::from([2, 3]));
    assert_eq!(numbers(chosen), BTreeSet::from([1, 2]));
    // A failure is tried again, with the same choice, and is no reason to keep the user from leaving.
    notes.done(Task::Sweep, false, at(PAUSE));
    assert!(notes.all_saved() && !notes.failing());
    assert_eq!(notes.next_job(), Some(PAUSE + RETRY));
    let jobs = notes.jobs(at(PAUSE + RETRY));
    assert!(matches!(&jobs[..], [Job::Sweep { chosen, .. }] if chosen.len() == 2));
    disk.run(&jobs[0]);
    notes.done(Task::Sweep, true, at(PAUSE + RETRY));
    assert_eq!(disk.pictures, BTreeSet::from([[2; 32], [3; 32]]));
    // The undo steps go with the window.
    notes.close();
    disk.settle(&mut notes, at(PAUSE + RETRY));
    assert_eq!(disk.pictures, BTreeSet::new());
}

#[test]
fn no_picture_is_deleted_while_one_is_on_its_way() {
    let (mut notes, mut disk) = started();
    let id = notes.create(None, at(0));
    notes.picture_arriving();
    disk.pictures.insert([1; 32]);
    notes.close();
    let other = notes.add_text("a", at(0)).unwrap();
    notes.trash(&[other], at(0));
    notes.delete(&[other], at(0));
    disk.settle(&mut notes, at(0));
    assert!(disk.pictures.contains(&[1; 32]));
    // The note is gone meanwhile, so nothing uses the picture.
    assert!(notes
        .edit(id, at(1), |e| {
            let spot = e.spot();
            e.insert_pictures(spot, vec![picture(1)])
        })
        .is_none());
    notes.picture_arrived();
    disk.settle(&mut notes, at(1));
    assert!(disk.pictures.is_empty());
}

/// The user pastes two into a new note and closes the window before they are there.
#[test]
fn req_1116_pictures_come_into_a_note_that_was_left() {
    let (mut notes, mut disk) = started();
    disk.pictures.extend([[1; 32], [2; 32]]);
    let id = notes.create(None, at(0));
    let spots = notes.edit(id, at(0), |e| [e.spot(), e.spot()]).unwrap();
    notes.leave(id);
    notes.close();
    for (spot, n) in spots.into_iter().zip([1, 2]) {
        let new = vec![picture(n)];
        let line = usize::from(n);
        let done = notes.insert_pictures(id, at(1), spot, new);
        assert_eq!(done, Some(Ok(line..line + 1)));
    }
    // REQ-1113: the window was closed when they came.
    let open = notes.open(id).unwrap();
    assert!(!open.can_undo() && !open.waits());
    disk.settle(&mut notes, at(1));
    let shown = |notes: &Notes| {
        let lines = notes.lines(id).unwrap().iter();
        lines
            .filter_map(|l| l.picture().copied())
            .collect::<Vec<_>>()
    };
    assert_eq!(shown(&notes), [picture(1), picture(2)]);

    // It is put in 最近删除 before the third is there. That one is in it when it is restored, also from the disk.
    disk.pictures.insert([3; 32]);
    let spot = notes.edit(id, at(2), |e| e.spot_after(9)).unwrap();
    assert_eq!(notes.trash(&[id], at(2)), [id]);
    let third = vec![picture(3)];
    assert_eq!(
        notes.insert_pictures(id, at(2), spot, third),
        Some(Ok(3..4))
    );
    notes.close();
    notes.restore(&[id], at(2));
    let three = [picture(1), picture(2), picture(3)];
    assert_eq!(shown(&notes), three);
    assert!(!notes.open(id).unwrap().waits());
    disk.settle(&mut notes, at(2));
    assert_eq!(shown(&disk.start(at(2))), three);

    // Another one, whose picture is refused, goes then.
    let id = notes.create(None, at(2));
    let spot = notes.edit(id, at(2), |e| e.spot()).unwrap();
    notes.leave(id);
    assert!(notes.lines(id).is_some());
    notes.close();
    assert_eq!(
        notes.insert_pictures(id, at(2), spot, vec![]),
        Some(Ok(1..1))
    );
    assert!(notes.lines(id).is_none() && notes.library().head(id).is_none());
}

#[test]
fn req_1123_a_copied_picture_stays_until_something_else_is_copied() {
    let digest = |n: u8| picture(n).sha256;
    let (mut notes, mut disk) = started();
    let id = notes.create(None, at(0));
    disk.pictures.extend([[1; 32], [2; 32]]);
    let both = vec![picture(1), picture(2)];
    notes.edit(id, at(0), |e| {
        let spot = e.spot();
        e.insert_pictures(spot, both).unwrap()
    });
    notes.copied([digest(1)]);
    notes.edit(id, at(0), |e| {
        e.select_all();
        e.delete_selection();
    });
    notes.close();
    disk.settle(&mut notes, at(0));
    assert_eq!(disk.pictures, BTreeSet::from([[1; 32]]));
    assert!(notes.can_paste(digest(1)) && !notes.can_paste(digest(2)));
    notes.copied([]);
    disk.settle(&mut notes, at(0));
    assert!(disk.pictures.is_empty() && !notes.can_paste(digest(1)));
}

/// Another note is shown when the picture comes: what was selected is still selected when the user is back.
#[test]
fn req_1116_a_picture_for_a_note_that_is_not_shown_leaves_what_is_selected() {
    let (mut notes, _) = started();
    let id = notes.create(None, at(0));
    let edit = |e: &mut Editor| {
        e.type_text("abc").unwrap();
        e.select_all();
        (e.spot(), e.selection())
    };
    let (spot, selected) = notes.edit(id, at(0), edit).unwrap();
    notes.leave(id);
    let new = vec![picture(1)];
    assert_eq!(notes.insert_pictures(id, at(1), spot, new), Some(Ok(1..2)));
    assert_eq!(notes.open(id).unwrap().selection(), selected);
}

/// REQ-1113: the window is closed and opened again before the picture comes. It comes in while the user works in the note, so
/// it is a step like the others, and all of them can be undone in turn.
#[test]
fn a_picture_that_comes_after_the_window_was_opened_again_can_be_undone() {
    let (mut notes, _) = started();
    let id = notes.create(None, at(0));
    let edit = |e: &mut Editor| {
        e.type_text("a").unwrap();
        e.spot()
    };
    let spot = notes.edit(id, at(0), edit).unwrap();
    notes.close();
    assert!(!notes.open(id).unwrap().can_undo());
    notes.edit(id, at(1), |e| e.type_text("b").unwrap());
    let new = vec![picture(1)];
    assert_eq!(notes.insert_pictures(id, at(1), spot, new), Some(Ok(1..2)));
    notes.edit(id, at(1), |e| e.type_text("c").unwrap());
    let words = |e: &Editor| e.lines()[0].words().unwrap().text.clone();
    notes.edit(id, at(1), |e| {
        assert_eq!((words(e).as_str(), e.lines().len()), ("bca", 2));
        assert!(e.undo());
        assert_eq!((words(e).as_str(), e.lines().len()), ("ba", 2));
        assert!(e.undo());
        assert_eq!((words(e).as_str(), e.lines().len()), ("ba", 1));
        assert!(e.undo() && !e.can_undo());
        assert_eq!(words(e), "a");
    });
}

/// Another note had it too, and can only have it back by undoing.
#[test]
fn req_1134_an_undo_step_does_not_keep_what_was_copied() {
    let digest = picture(1).sha256;
    let (mut notes, mut disk) = started();
    disk.pictures.insert([1; 32]);
    let ids = [0, 1].map(|_| notes.create(None, at(0)));
    for id in ids {
        notes.edit(id, at(0), |e| {
            e.type_text("a").unwrap();
            let spot = e.spot();
            e.insert_pictures(spot, vec![picture(1)]).unwrap();
        });
    }
    notes.copied([digest]);
    notes.edit(ids[1], at(0), |e| {
        e.select_all();
        e.delete_selection();
    });
    notes.trash(&[ids[0]], at(0));
    notes.delete(&[ids[0]], at(0));
    assert!(!notes.can_paste(digest));
    disk.settle(&mut notes, at(0));
    assert!(disk.pictures.contains(&[1; 32]), "it can be undone");
    notes.close();
    disk.settle(&mut notes, at(0));
    assert!(disk.pictures.is_empty());
}

/// The note that is deleted for good only could have had it back. What was cut from the other one can still be pasted.
#[test]
fn req_1134_what_was_cut_outlives_a_note_that_had_it_once() {
    let digest = picture(1).sha256;
    let (mut notes, mut disk) = started();
    disk.pictures.insert([1; 32]);
    let ids = [0, 1].map(|_| notes.create(None, at(0)));
    for id in ids {
        notes.edit(id, at(0), |e| {
            e.type_text("a").unwrap();
            let spot = e.spot();
            e.insert_pictures(spot, vec![picture(1)]).unwrap();
        });
    }
    let cut = |notes: &mut Notes, id| {
        notes.edit(id, at(0), |e| {
            e.select(Selection::new(Pos::new(1, 0), Pos::new(1, 1)));
            e.delete_selection();
        })
    };
    cut(&mut notes, ids[1]);
    notes.trash(&[ids[1]], at(0));
    notes.copied([digest]);
    cut(&mut notes, ids[0]);
    notes.delete(&[ids[1]], at(0));
    disk.settle(&mut notes, at(0));
    assert!(notes.can_paste(digest));
    notes.close();
    disk.settle(&mut notes, at(0));
    assert!(notes.can_paste(digest) && disk.pictures.contains(&[1; 32]));

    // Something else is copied. That it was of a note deleted for good is still known, for the disk to go by.
    notes.copied([]);
    let jobs = notes.jobs(at(0));
    assert!(matches!(&jobs[..], [Job::Sweep { used, chosen }]
        if used.is_empty() && *chosen == HashSet::from([digest])));
}

/// What the user deletes for good does not stay for the clipboard.
#[test]
fn req_1134_a_copied_picture_goes_with_its_last_note() {
    let digest = picture(1).sha256;
    let (mut notes, mut disk) = started();
    disk.pictures.insert([1; 32]);
    let ids = [0, 1].map(|_| notes.create(None, at(0)));
    for id in ids {
        notes.edit(id, at(0), |e| {
            let spot = e.spot();
            e.insert_pictures(spot, vec![picture(1)]).unwrap()
        });
    }
    notes.copied([digest]);
    notes.trash(&ids, at(0));
    notes.delete(&ids[..1], at(0));
    disk.settle(&mut notes, at(0));
    assert!(notes.can_paste(digest) && disk.pictures.contains(&[1; 32]));
    notes.delete(&ids[1..], at(0));
    disk.settle(&mut notes, at(0));
    assert!(!notes.can_paste(digest) && disk.pictures.is_empty());
}

// ---- Everything at once ----

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) % n
    }
}

/// Edits, deletions and failures in any order, with the answers of the disk coming late. The program may end after any
/// file: every note on the disk is whole and has its pictures. In the end the disk holds what the program shows.
#[test]
fn safe_1101_the_disk_is_right_at_every_moment() {
    for seed in 1..=400 {
        let mut rng = Rng(u64::wrapping_mul(seed, 0x9E37_79B9_7F4A_7C15));
        let (mut notes, mut disk) = started();
        let mut queue: Vec<Job> = Vec::new();
        let mut now = 0;
        for _ in 0..120 {
            now += rng.below(1_500);
            let all: Vec<NoteId> = [Place::All, Place::Trash]
                .iter()
                .flat_map(|p| list(&notes, *p))
                .collect();
            let any = match all.len() as u64 {
                0 => notes.create(None, at(now)),
                n => all[rng.below(n) as usize],
            };
            let folders: Vec<FolderId> = notes.library().folders().iter().map(|f| f.id).collect();
            let folder = match folders.len() as u64 {
                0 => None,
                n => Some(folders[rng.below(n) as usize]),
            };
            match rng.below(20) {
                0 | 1 => drop(notes.create(folder, at(now))),
                2..=5 => drop(notes.edit(any, at(now), |e| e.type_text("文").unwrap())),
                6 | 7 => {
                    // The copy is written before the note names it.
                    let n = rng.below(5) as u8;
                    notes.picture_arriving();
                    queue
                        .drain(..)
                        .for_each(|job| answer(&mut notes, &mut disk, job, now));
                    disk.pictures.insert([n; 32]);
                    notes.edit(any, at(now), |e| {
                        let spot = e.spot();
                        e.insert_pictures(spot, vec![picture(n)]).unwrap()
                    });
                    notes.picture_arrived();
                }
                8 => drop(notes.edit(any, at(now), |e| {
                    e.select_all();
                    e.delete_selection();
                })),
                9 => drop(notes.edit(any, at(now), |e| e.undo())),
                10 => drop(notes.trash(&[any], at(now))),
                11 => notes.restore(&[any], at(now)),
                12 => notes.delete(&[any], at(now)),
                13 => notes.leave(any),
                14 => notes.close(),
                15 => drop(notes.create_folder(&format!("{now}"), at(now))),
                16 => notes.move_to(&[any], folder, at(now)),
                17 => {
                    if let Some(folder) = folder {
                        notes.delete_folder(folder, at(now)).unwrap();
                    }
                }
                18 => disk.full = !disk.full,
                _ => notes.expire(at(now)),
            }
            queue.extend(notes.jobs(at(now)));
            for _ in 0..rng.below(3).min(queue.len() as u64) {
                let job = queue.remove(0);
                answer(&mut notes, &mut disk, job, now);
                for (_, lines) in disk.read() {
                    for picture in lines.iter().filter_map(Line::picture) {
                        assert!(disk.pictures.contains(&picture.sha256.0), "seed {seed}");
                    }
                }
            }
        }
        disk.full = false;
        queue
            .drain(..)
            .for_each(|job| answer(&mut notes, &mut disk, job, now));
        notes.close();
        disk.settle(&mut notes, at(now + RETRY));
        assert!(notes.all_saved() && !notes.failing(), "seed {seed}");
        let shown: BTreeMap<NoteId, String> = [Place::All, Place::Trash]
            .iter()
            .flat_map(|p| notes.library().list(*p))
            .map(|h| (h.id, write_note(h, notes.lines(h.id).unwrap())))
            .collect();
        assert_eq!(disk.notes, shown, "seed {seed}");
        let named = disk.read();
        let named = named.iter().flat_map(|(_, lines)| lines);
        let named = named.filter_map(|l| Some(l.picture()?.sha256.0));
        assert_eq!(disk.pictures, named.collect(), "seed {seed}");
    }
}

fn answer(notes: &mut Notes, disk: &mut Disk, job: Job, now: u64) {
    let done = disk.run(&job);
    notes.done(job.task(), done, at(now));
}
