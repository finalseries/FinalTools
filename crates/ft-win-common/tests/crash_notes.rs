//! A program that fails leaves a note (04-preferences' REQ-455). Each case runs this test program again as the one
//! that fails, since a hook and a filter are for the whole program.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use ft_common::crash::{Crash, Fault, Outcome, Program};
use ft_win_common::crash::{clear, ends_well, forget, tidy, install, install_as_told, tells, tells_line};

const HOW: &str = "FT_CRASH_HOW";
const WHERE: &str = "FT_CRASH_WHERE";

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ft-crash-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The notes there are, taken for good.
fn collect(dir: &Path) -> Vec<Crash> {
    let all = ft_win_common::crash::collect(dir);
    let again = ft_win_common::crash::collect(dir);
    assert_eq!(all, again, "a note stays until it is forgotten");
    all.into_iter()
        .map(|(name, crash)| {
            assert!(forget(dir, &name) && forget(dir, &name));
            crash
        })
        .collect()
}

fn fails(how: &str, dir: &Path) -> bool {
    let me = std::env::current_exe().unwrap();
    let run = Command::new(me).args(["the_one_that_fails", "--exact", "--nocapture"]).env(HOW, how).env(WHERE, dir).output().unwrap();
    run.status.success()
}

/// An exception as Windows raises it, which nobody handles.
fn access_violation() {
    const NONCONTINUABLE: u32 = 1;
    // SAFETY: it takes numbers alone, and does not come back.
    unsafe { windows::Win32::System::Diagnostics::Debug::RaiseException(0xC000_0005, NONCONTINUABLE, None) };
}

/// Not a case of its own: what the cases start.
#[test]
fn the_one_that_fails() {
    let (Ok(how), Ok(dir)) = (std::env::var(HOW), std::env::var(WHERE)) else { return };
    install(Path::new(&dir), "9.8.7", Program::Main);
    let secret = String::from("secret-原文");
    match how.as_str() {
        "caught" => {
            for _ in 0..2 {
                let _ = std::panic::catch_unwind(|| panic!("{secret}"));
            }
            std::thread::sleep(Duration::from_secs(5));
        }
        // Cleared before the note could settle: it does not come back when it does.
        "cleared" => {
            let _ = std::panic::catch_unwind(|| panic!("{secret}"));
            assert!(clear(Path::new(&dir)));
            std::thread::sleep(Duration::from_secs(4));
        }
        "caught, then fault" => {
            let _ = std::panic::catch_unwind(|| panic!("{secret}"));
            access_violation();
        }
        // Again and again, and then it ends with one.
        "many" => {
            for _ in 0..130 {
                let _ = std::panic::catch_unwind(|| panic!("{secret}"));
            }
            let count = || std::fs::read_dir(Path::new(&dir).join("crashes")).unwrap().count();
            assert!((100..=110).contains(&count()), "{}", count());
            // Those beyond the hundred go once it is clear that it went on.
            let from = std::time::Instant::now();
            while count() > 100 {
                assert!(from.elapsed() < Duration::from_secs(60), "{}", count());
                std::thread::sleep(Duration::from_millis(100));
            }
            access_violation();
        }
        // Before the note could settle.
        "well after all" => {
            let _ = std::panic::catch_unwind(|| panic!("{secret}"));
            let (dir, from) = (Path::new(&dir), std::time::Instant::now());
            let all = ft_win_common::crash::collect(dir);
            // On a slow computer it may be settled by now.
            assert!(all.is_empty() || from.elapsed() > Duration::from_millis(1500), "it is still here");
            // One of an earlier run is not, though that one had the same number.
            let note = std::fs::read_dir(dir.join("crashes")).unwrap().next().unwrap().unwrap().path();
            let earlier = format!("5-{}-0.txt", std::process::id());
            std::fs::copy(&note, note.with_file_name(&earlier)).unwrap();
            assert!(ft_win_common::crash::collect(dir).iter().any(|(name, _)| *name == earlier) && forget(dir, &earlier));
            ends_well();
        }
        "ended" => {
            let from = std::time::Instant::now();
            let _ = std::panic::catch_unwind(|| panic!("{secret}"));
            // Well: on a slow computer the note may be settled by now, and says nothing about the case.
            std::process::exit(if from.elapsed() < Duration::from_millis(1500) { 3 } else { 0 });
        }
        "abort" => {
            extern "system" fn stays(secret: &String) {
                panic!("{secret}");
            }
            stays(&secret);
        }
        "fault" => {
            access_violation();
        }
        _ => {}
    }
}

fn one(dir: &Path) -> Crash {
    let mut all = collect(dir);
    assert_eq!(all.len(), 1, "{all:?}");
    assert!(collect(dir).is_empty(), "a note is taken once");
    let c = all.remove(0);
    let text = c.encode();
    assert!(!text.contains("secret") && !text.contains('\\'), "{text}");
    assert_eq!((c.version.as_str(), c.program), ("9.8.7", Program::Main));
    assert!(c.windows[0] >= 10 && c.at > 1_700_000_000 && c.calls.len() > 3, "{text}");
    c
}

#[test]
fn a_failure_that_was_caught_went_on() {
    let dir = folder("caught");
    assert!(fails("caught", &dir));
    let all = collect(&dir);
    assert_eq!(all.len(), 2, "each time it comes: {all:?}");
    assert!(all.iter().all(|c| c.outcome == Outcome::WentOn && c.fault == Fault::Panic), "{all:?}");
    assert!(all[0].encode().contains("crash_notes.rs:"));
}

#[test]
fn what_it_caught_just_before_it_ended_with_another_went_on() {
    let dir = folder("caught-fault");
    assert!(!fails("caught, then fault", &dir));
    let all = collect(&dir);
    let how: Vec<_> = all.iter().map(|c| (c.fault == Fault::Panic, c.outcome)).collect();
    assert!(how.len() == 2 && how.contains(&(true, Outcome::WentOn)) && how.contains(&(false, Outcome::Ended)), "{how:?}");
}

#[test]
fn one_that_fails_again_and_again_notes_so_many_and_what_it_ends_with() {
    let dir = folder("many");
    assert!(!fails("many", &dir));
    let all = collect(&dir);
    let ended: Vec<_> = all.iter().filter(|c| c.outcome == Outcome::Ended).map(|c| c.fault).collect();
    assert_eq!((all.len(), ended), (101, vec![Fault::Exception(0xC000_0005)]), "a hundred and the end");
}

#[test]
fn those_of_one_second_come_as_they_were_written() {
    let dir = folder("order");
    std::fs::create_dir_all(dir.join("crashes")).unwrap();
    let names = ["100-7-9.txt", "100-7-10.txt", "200-7-1.txt"];
    for (n, name) in names.iter().enumerate().rev() {
        let at = 5;
        std::fs::write(dir.join("crashes").join(name), format!("ft-crash 1\nversion 1\nprogram main\nwindows 10.0.1.1\nat {at}\noutcome ended\nfault panic\nplace a.exe\ta.rs:{n}\n")).unwrap();
    }
    assert_eq!(ft_win_common::crash::collect(&dir).into_iter().map(|(name, _)| name).collect::<Vec<_>>(), names);
}

#[test]
fn what_was_cleared_stays_away() {
    let dir = folder("cleared");
    assert!(clear(&dir), "nothing there yet");
    assert!(fails("cleared", &dir));
    assert_eq!(std::fs::read_dir(dir.join("crashes")).unwrap().count(), 0);
    // A folder in a note's place cannot be removed as a file.
    std::fs::create_dir(dir.join("crashes").join("1-2-3.txt")).unwrap();
    assert!(!clear(&dir));
}

#[test]
fn a_program_that_ended_well_soon_after_went_on() {
    let dir = folder("well-after");
    assert!(fails("well after all", &dir));
    assert_eq!(one(&dir).outcome, Outcome::WentOn);
}

/// A program that comes with this one: where to and which version stand in its command line. What it had before still
/// runs, after the note.
#[test]
fn a_helper_notes_where_it_was_told() {
    if let Ok(how) = std::env::var("FT_CRASH_HELPER") {
        std::panic::set_hook(Box::new(|_| std::process::exit(7)));
        install_as_told(Program::Files);
        let quoted: Vec<String> = tells().iter().map(|w| format!(" \"{}\"", w.display())).collect();
        // Not by a panic: that is what the case is about.
        if quoted.len() != 3 || tells_line().display().to_string() != quoted.concat() || how != "panic" {
            std::process::exit(8);
        }
        panic!("secret-原文");
    }
    let dir = folder("helper 名");
    let me = std::env::current_exe().unwrap();
    // The test program takes what follows `--` as names of tests, of which only the first is one.
    let run = Command::new(me)
        .args(["a_helper_notes_where_it_was_told", "--exact", "--nocapture", "--", "--crash-notes"])
        .arg(dir.join("crashes"))
        .arg("9.8.7")
        .env("FT_CRASH_HELPER", "panic")
        .output()
        .unwrap();
    assert_eq!(run.status.code(), Some(7), "{run:?}");
    let all = collect(&dir);
    assert_eq!(all.len(), 1);
    assert_eq!((all[0].program, all[0].outcome, all[0].version.as_str()), (Program::Files, Outcome::Ended, "9.8.7"));
}

#[test]
fn a_program_that_ended_with_it_says_so() {
    let dir = (0..10).map(|n| folder(&format!("ended-{n}"))).find(|dir| !fails("ended", dir)).expect("one that was quick enough");
    assert_eq!(one(&dir).outcome, Outcome::Ended);
}

#[test]
fn a_panic_that_cannot_unwind_is_one_note() {
    let dir = folder("abort");
    assert!(!fails("abort", &dir));
    let c = one(&dir);
    assert_eq!((c.outcome, c.fault), (Outcome::Ended, Fault::Panic));
    assert!(c.encode().contains("crash_notes.rs:"), "{c:?}");
}

#[test]
fn an_exception_of_windows_is_noted_with_its_code() {
    let dir = folder("fault");
    assert!(!fails("fault", &dir));
    let c = one(&dir);
    assert_eq!((c.outcome, c.fault), (Outcome::Ended, Fault::Exception(0xC000_0005)));
}

#[test]
fn a_program_that_ended_well_leaves_nothing_and_a_strangers_file_stays() {
    let dir = folder("well");
    assert!(fails("well", &dir));
    assert!(collect(&dir).is_empty());
    let notes = dir.join("crashes");
    std::fs::create_dir_all(&notes).unwrap();
    std::fs::write(notes.join("1-2-0.part"), "ft-crash 1\nver").unwrap();
    // Even one that is named as a note is.
    let strangers = ["2026-12-31.txt", "2026-12-31.part", "2026-12-x.txt", "1-2.txt", "a.part", "todo.txt"];
    for name in strangers {
        std::fs::write(notes.join(name), if name == "2026-12-31.part" { "f" } else { "hello" }).unwrap();
    }
    // A note of another version is left for the version that knows it, until all are cleared.
    std::fs::write(notes.join("1-2-1.txt"), "ft-crash 2\nnew").unwrap();
    assert!(collect(&dir).is_empty());
    tidy(&dir);
    assert!(notes.join("1-2-1.txt").exists() && !notes.join("1-2-0.part").exists());
    assert!(clear(&dir));
    // Nothing outside the folder, and nothing that is no note, by whatever name.
    std::fs::write(dir.join("1-2-1.txt"), "ft-crash 1\n").unwrap();
    for name in [r"..\1-2-1.txt", "../1-2-1.txt", "2026-12-31.txt"] {
        assert!(forget(&dir, name));
    }
    assert!(dir.join("1-2-1.txt").exists());
    let mut left: Vec<_> = std::fs::read_dir(&notes).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    left.sort();
    let mut all = strangers.to_vec();
    all.sort();
    assert_eq!(left, all);
}
