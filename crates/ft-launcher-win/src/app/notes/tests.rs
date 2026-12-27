//! The host without its window: the notes on real files, and what the window would be given to draw.

use super::*;

const WITHIN: Duration = Duration::from_secs(20);

/// A data folder of its own, with the notes of it on this test's thread.
struct Run(PathBuf);

impl Run {
    fn new(name: &str) -> Run {
        let dir = std::env::temp_dir().join(format!("ft-notes-host-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Run(dir)
    }

    /// The program starts and has read the notes.
    fn begin(self) -> Run {
        start(&self.0);
        let until = Instant::now() + WITHIN;
        while !on(|n| n.desk.is_loaded()).unwrap() {
            assert!(Instant::now() < until, "the notes were not read");
            let _ = take_news();
            std::thread::sleep(Duration::from_millis(5));
        }
        change(|n| n.desk.open());
        self
    }

    /// The program ends and starts again.
    fn again(self) -> Run {
        change(|n| n.desk.close());
        keep_place();
        assert!(stop());
        self.begin()
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        drop(STATE.with(|s| s.borrow_mut().take()));
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn write(text: &str) -> NoteId {
    let note = desk(|d, now| d.create(true, now)).unwrap();
    add(text);
    note
}

fn add(text: &str) {
    NoteShown.edit(&mut |note| note.type_text(text).unwrap());
}

fn names() -> Vec<String> {
    let scene = Host.scene();
    scene.notes.iter().map(|id| Host.row(*id).unwrap().name).collect()
}

fn says() -> Vec<String> {
    dirty();
    Host.scene().said.iter().map(|s| s.text.clone()).collect()
}

/// REQ-1101, REQ-1135.
#[test]
fn what_was_written_is_there_at_the_next_start_and_the_same_note_is_shown() {
    let run = Run::new("again").begin();
    assert!(Host.scene().notes.is_empty() && Host.scene().shown.is_none());
    let first = write("第一条");
    write("第二条");
    desk(|d, _| d.choose(first, Choice::Only));
    let run = run.again();
    assert_eq!(Host.scene().shown, Some(first));
    let mut there = names();
    there.sort();
    assert_eq!(there, ["第一条", "第二条"]);
    assert!(says().is_empty());
    drop(run);
}

/// REQ-1135: also what was typed while an older state was on its way to the disk.
#[test]
fn everything_is_on_the_disk_after_a_flush() {
    let run = Run::new("flush").begin();
    let note = write("一");
    on(|n| {
        n.desk.saving().save_all();
        assert!(n.hand_out());
    });
    add("二");
    assert!(unsaved());
    assert!(flush(WITHIN) && !unsaved());
    let text = std::fs::read_to_string(files::notes_dir(&run.0).join(format!("{note}.json"))).unwrap();
    assert!(text.contains("一二"));
}

/// REQ-1136, SAFE-1107.
#[test]
fn a_note_that_cannot_be_saved_is_said_and_holds_the_update() {
    let run = Run::new("blocked").begin();
    // A file stands where the folder of the notes is to be.
    let dir = files::notes_dir(&run.0);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::write(&dir, "").unwrap();
    write("不能丢");
    assert!(!flush(WITHIN));
    assert!(unsaved() && holds_update());
    assert_eq!(says(), [words::FAILING]);
    assert_eq!(names(), ["不能丢"]);
    std::fs::remove_file(&dir).unwrap();
    assert!(flush(WITHIN));
    assert!(says().is_empty() && !holds_update());
}

/// SAFE-1102.
#[test]
fn a_file_that_cannot_be_read_is_said_and_stays() {
    let run = Run::new("damaged");
    let dir = files::notes_dir(&run.0);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join(format!("{}.json", NoteId([5; 16])));
    std::fs::write(&file, "{ not a note").unwrap();
    let run = run.begin();
    assert!(names().is_empty());
    let said = says();
    assert!(said.len() == 1 && said[0].contains("1 个已损坏"), "{said:?}");
    let run = run.again();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "{ not a note");
    drop(run);
}

/// REQ-1125.
#[test]
fn a_name_that_is_refused_can_be_typed_again() {
    let _run = Run::new("folders").begin();
    name_folder(None);
    let first = Host.scene().naming.clone().unwrap().number;
    named("最近删除");
    let naming = Host.scene().naming.clone().unwrap();
    assert!(naming.number == first && !naming.refused.is_empty());
    named("工作");
    assert!(Host.scene().naming.is_none());
    let rows: Vec<String> = Host.scene().folders.iter().map(|f| f.name.clone()).collect();
    assert_eq!(rows, ["全部笔记", "未分类", "工作", "最近删除"]);
    let Place::Folder(id) = Host.scene().place else { panic!("the new folder is looked at") };
    name_folder(Some(id));
    let naming = Host.scene().naming.clone().unwrap();
    assert!(naming.name == "工作" && naming.number != first);
}

/// REQ-1126, REQ-1132, REQ-1133.
#[test]
fn notes_go_to_the_bin_and_out_of_it_into_a_folder() {
    let _run = Run::new("bin").begin();
    named_folder("工作");
    let Place::Folder(work) = Host.scene().place else { panic!() };
    let note = write("报告");
    let count = |place| Host.scene().folders.iter().find(|f| f.place == place).unwrap().count;
    assert_eq!((count(Place::All), count(Place::Folder(work)), count(Place::Trash)), (1, 1, 0));
    delete();
    assert_eq!((count(Place::All), count(Place::Folder(work)), count(Place::Trash)), (0, 0, 1));
    assert_eq!(says(), [words::trashed(1)]);
    desk(|d, now| d.take_back(now));
    assert!(says().is_empty() && count(Place::Folder(work)) == 1);
    put_in(&[note], Place::Trash);
    desk(|d, _| d.go_to(Place::Trash));
    let row = Host.row(note).unwrap();
    assert_eq!((row.name.as_str(), row.time.as_str()), ("报告", "还剩 30 天"));
    assert!(!Host.scene().editable);
    put_in(&[note], Place::Unfiled);
    assert_eq!((count(Place::Unfiled), count(Place::Folder(work)), count(Place::Trash)), (1, 0, 0));
}

fn named_folder(name: &str) {
    name_folder(None);
    named(name);
}

/// REQ-1129.
#[test]
fn the_pin_goes_when_all_chosen_notes_have_one() {
    let _run = Run::new("pin").begin();
    write("一");
    write("二");
    pin();
    assert_eq!(names()[0], "二");
    desk(|d, _| d.choose_all());
    let pins = || Host.scene().notes.iter().filter(|id| Host.row(**id).unwrap().pinned).count();
    pin();
    assert_eq!(pins(), 2);
    pin();
    assert_eq!(pins(), 0);
}

/// The box follows when a new note ends the search, and keeps what the person types.
#[test]
fn the_search_box_is_emptied_by_a_new_note() {
    let _run = Run::new("search").begin();
    write("苹果");
    write("香蕉");
    change(|n| {
        n.boxed.0 = "苹果".into();
        n.desk.search("苹果");
    });
    let (text, times) = Host.scene().searched.clone();
    assert_eq!((names(), text.as_str()), (vec!["苹果".to_string()], "苹果"));
    desk(|d, now| d.create(true, now));
    let scene = Host.scene();
    assert_eq!((scene.searched.0.as_str(), scene.notes.len()), ("", 3));
    assert_ne!(scene.searched.1, times);
}

#[test]
fn a_very_long_line_gives_a_short_row() {
    let _run = Run::new("long").begin();
    let note = write(&"长".repeat(5000));
    assert_eq!(Host.row(note).unwrap().name.chars().count(), ROW_TEXT + 1);
}

/// REQ-1132: 撤销 says how many it brings back, also when some are back already.
#[test]
fn what_the_undoing_of_a_deletion_says_is_what_it_does() {
    let _run = Run::new("some").begin();
    let (first, second) = (write("一"), write("二"));
    trash(&[first, second]);
    assert_eq!(says(), [words::trashed(2)]);
    desk(|d, now| d.restore(&[first], now));
    assert_eq!(says(), [words::trashed(1)]);
    desk(|d, now| d.restore(&[second], now));
    assert!(says().is_empty());
}

/// REQ-1136 and REQ-1121 without the thread that writes: nothing is lost in silence.
#[test]
fn without_a_keeper_the_window_says_what_does_not_work() {
    let _run = Run::new("keeperless").begin();
    on(|n| n.keeper = None);
    write("只在这里");
    assert!(!flush(Duration::from_millis(1)) && unsaved());
    assert_eq!(says(), [words::FAILING]);
    let taken = not_kept(vec![Source::File(r"C:\a\b.png".into()), Source::Pasted(Vec::new())]);
    let said = words::refused(&taken.refused).unwrap();
    assert!(said.contains("「b.png」") && said.contains("剪贴板里的图片"), "{said}");
}

/// A file that 另存为 is still writing is waited for, and one that failed meanwhile is not passed over.
#[test]
fn a_picture_on_its_way_to_a_file_holds_the_end() {
    let _run = Run::new("export").begin();
    let export = |done: bool| {
        let (go, wait) = std::sync::mpsc::channel::<()>();
        on(|n| {
            let (number, mailbox) = (n.next_number(), n.mailbox.clone());
            let file = std::thread::spawn(move || {
                let saved = wait.recv().is_ok() && done;
                mailbox.lock().unwrap().push_back(News::SavedAs(number, saved));
                saved
            });
            n.saving_as.push((number, file));
        });
        go
    };
    let ends = || while !on(|n| n.saving_as[0].1.is_finished()).unwrap() {
        std::thread::sleep(Duration::from_millis(5));
    };
    let slow = export(true);
    assert!(!flush(Duration::from_millis(20)) && !unsaved() && holds_update());
    slow.send(()).unwrap();
    assert!(flush(WITHIN) && !holds_update());
    let bad = export(false);
    let later = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        bad.send(()).unwrap();
    });
    assert!(!flush(WITHIN), "it failed");
    later.join().unwrap();
    // The window does not show, so nobody knows: an update that nobody asked for does not start, however often it tries.
    assert!(holds_update() && !flush(WITHIN));
    assert_eq!(says(), [words::NOT_SAVED_AS]);
    // An action that ends the session says that something is not saved, once.
    assert!(!may_end_session());
    assert!(may_end_session() && !holds_update());
    // It has failed, and its news were not taken yet.
    export(false).send(()).unwrap();
    ends();
    assert!(holds_update() && !flush(WITHIN) && holds_update());
    on(|n| n.untold = Untold::default());
    // One that ended without a word failed.
    on(|n| n.saving_as.push((0, std::thread::spawn(|| true))));
    ends();
    assert!(!flush(WITHIN));
    on(|n| n.untold = Untold::default());
    // One that is done is not kept.
    export(true).send(()).unwrap();
    assert!(flush(WITHIN) && on(|n| n.saving_as.is_empty()).unwrap());
}

/// REQ-1136: a picture that did not come into its note as the program ends is not passed over.
#[test]
fn a_picture_that_was_refused_unseen_holds_the_end() {
    let _run = Run::new("refused").begin();
    write("有图");
    not_put_in("", &[]);
    assert!(flush(WITHIN) && !holds_update());
    not_put_in("", &[(None, Refused::NotKept)]);
    let done = flush_each(WITHIN);
    assert_eq!(done, Flushed { pictures: false, ..Flushed::ALL });
    assert!(!unsaved() && holds_update(), "nobody knows yet");
    // Both are said when the window comes up.
    failed(words::NOT_SAVED_AS.s(), Untold { files: true, ..Untold::default() });
    let said = says();
    assert!(said.len() == 1 && said[0].contains("剪贴板里的图片") && said[0].contains(words::NOT_SAVED_AS.s()), "{said:?}");
}

/// REQ-1131.
#[test]
fn the_input_window_is_given_the_notes_that_match() {
    let _run = Run::new("found").begin();
    write("购物\n要买牛奶");
    let first = on(|n| n.desk.shown()).flatten().unwrap();
    write("别的");
    let found = find("牛奶");
    assert_eq!(found.len(), 1);
    assert_eq!((found[0].note, found[0].name.as_str(), found[0].text.as_str()), (first.0, "购物", "要买牛奶"));
    assert_eq!((found[0].name_marks.len(), found[0].text_marks.as_slice()), (0, &[2, 3][..]));
    trash(&[first]);
    assert!(find("牛奶").is_empty());
    assert_eq!(Host.scene().searched.0, "", "the window's own search is another one");
}

/// REQ-1104, K-1114: the action has its answer when the note is on the disk, or could not be written.
#[test]
fn a_text_that_is_saved_is_told_when_it_is_on_the_disk() {
    let run = Run::new("text").begin();
    // Nothing takes the answers here: they stay where the action's would be taken from.
    let told = |within: Duration| {
        let until = Instant::now() + within;
        while on(|n| n.texts.len()).unwrap() > 0 && Instant::now() < until {
            on(State::hand_out);
            while let Some(News::Keeper(Told::Done(task, done))) = on(|n| n.mailbox.lock().unwrap().pop_front()).flatten() {
                on(|n| n.done(task, done));
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        on(|n| std::mem::take(&mut n.told)).unwrap()
    };
    let add = |ticket, text: &str| {
        on(|n| {
            let now = n.now();
            let note = n.desk.add_text(text, now).unwrap();
            n.texts.push((note, ticket));
            note
        })
        .unwrap()
    };
    let note = add(7, "hello\r\n  world");
    assert_eq!(told(WITHIN), [(7, true)]);
    let text = std::fs::read_to_string(files::notes_dir(&run.0).join(format!("{note}.json"))).unwrap();
    assert!(text.contains("hello") && text.contains("  world"));
    // The empty window goes on with it, and nothing waits any more.
    dirty();
    assert_eq!(Host.scene().shown, Some(note));
    assert!(on(|n| n.texts.is_empty()).unwrap());
    // A file stands where the folder of the notes is to be: the note stays, and it is said that it is not saved.
    let dir = files::notes_dir(&run.0);
    std::fs::remove_dir_all(&dir).unwrap();
    std::fs::write(&dir, "").unwrap();
    add(8, "不能丢");
    assert_eq!(told(WITHIN), [(8, false)]);
    dirty();
    assert!(unsaved() && names().contains(&"不能丢".to_string()));
    std::fs::remove_file(&dir).unwrap();
    assert!(flush(WITHIN));
}

/// REQ-1137, REQ-1138: what is exported, and where that is said.
#[test]
fn an_export_goes_by_folder_and_is_said_when_it_ends() {
    let run = Run::new("exports").begin();
    named_folder("工作");
    let place = Host.scene().place;
    write("报告");
    desk(|d, now| d.create(false, now));
    add("零散");
    let to = run.0.join("out");
    std::fs::create_dir(&to).unwrap();
    let there = |name: &str| to.join(name).is_file();
    let export = |what| {
        export_to(to.clone(), what, true).unwrap();
        assert!(holds_update(), "it runs, or its news wait");
        assert!(flush(WITHIN));
        assert!(on(|n| n.exporting.is_none()).unwrap());
    };
    export(Export::Chosen);
    export(Export::Folder(place));
    export(Export::All);
    assert!(there("零散.md") && there("工作/报告.md"));
    assert!(there("FinalTools 笔记/未分类/零散.md") && there("FinalTools 笔记/工作/报告.md"));
    // One that fails as the program is about to end is not passed over.
    export_to(run.0.join("none"), Export::All, false).unwrap();
    let done = flush_each(WITHIN);
    assert_eq!(done, Flushed { exported: false, ..Flushed::ALL });
    assert!(says()[0].contains("那个位置不见了") && holds_update());
    assert!(!may_end_session() && may_end_session());
}

/// REQ-1138.
#[test]
fn the_data_page_is_told_how_many_notes_there_are_and_their_size() {
    let _run = Run::new("facts").begin();
    let first = write("一");
    write("二");
    trash(&[first]);
    assert!(flush(WITHIN));
    let facts = || super::facts().unwrap();
    assert_eq!((facts().counts, facts().size), (NoteCounts { kept: 1, trashed: 1 }, None));
    count_size();
    assert!(flush(WITHIN));
    assert!(facts().size.unwrap() > 0 && !facts().exporting);
}

/// REQ-1127 and REQ-1132.
#[test]
fn a_folder_that_could_not_be_deleted_leaves_the_undoing() {
    let _run = Run::new("stays").begin();
    named_folder("工作");
    let Place::Folder(work) = Host.scene().place else { panic!() };
    trash(&[write("一")]);
    assert_eq!(says(), [words::trashed(1)]);
    on(|n| n.desk.saving().load(None, vec![], Now { date: 0, tick: 0 }));
    delete_folder(work);
    assert_eq!(says().len(), 1);
}

/// The Windows session ends: the place is written beside the notes, and waited for after them within the same time.
#[test]
fn the_place_is_kept_when_the_session_ends() {
    let run = Run::new("session").begin();
    let note = write("最后一条");
    let until = Instant::now() + WITHIN;
    let writing = session_ends(WITHIN).expect("the place changed");
    assert!(!unsaved() && place_kept(&writing, until));
    assert_eq!(place::read(&run.0).note, Some(note));
    // One that hangs does not hold the end of the session.
    let (go, wait) = std::sync::mpsc::channel::<()>();
    let hangs = std::thread::spawn(move || {
        let _ = wait.recv();
    });
    assert!(!place_kept(&hangs, Instant::now() + Duration::from_millis(20)));
    drop(go);
    hangs.join().unwrap();
}

/// REQ-1120: of two pictures copied one after the other the second stays, and nothing of another program is replaced.
#[test]
fn a_picture_waits_for_an_earlier_one_but_not_for_another_program() {
    assert!(is_free(5, 5, None) && !is_free(6, 5, None));
    assert!(is_free(6, 5, Some(6)), "the one before wrote it");
    assert!(!is_free(7, 5, Some(6)), "another program did");
}
