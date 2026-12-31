//! A program that fails leaves a note (04-preferences' REQ-455). Each case runs this test program again as the one
//! that fails, since a hook and a filter are for the whole program.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use ft_common::crash::{Crash, Fault, Outcome, Program};
use ft_win_common::crash::{collect, install};

const HOW: &str = "FT_CRASH_HOW";
const WHERE: &str = "FT_CRASH_WHERE";

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ft-crash-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn fails(how: &str, dir: &Path) -> bool {
    let me = std::env::current_exe().unwrap();
    let run = Command::new(me).args(["the_one_that_fails", "--exact", "--nocapture"]).env(HOW, how).env(WHERE, dir).output().unwrap();
    run.status.success()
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
        "ended" => {
            let _ = std::panic::catch_unwind(|| panic!("{secret}"));
            std::process::exit(3);
        }
        "abort" => {
            extern "system" fn stays(secret: &String) {
                panic!("{secret}");
            }
            stays(&secret);
        }
        "fault" => {
            // SAFETY: none; it is meant to fail.
            unsafe { std::ptr::null_mut::<u32>().with_addr(8).write_volatile(1) };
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
fn a_program_that_ended_with_it_says_so() {
    let dir = folder("ended");
    assert!(!fails("ended", &dir));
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
fn a_program_that_ended_well_leaves_nothing_and_a_stranger_is_cleared_away() {
    let dir = folder("well");
    assert!(fails("well", &dir));
    assert!(collect(&dir).is_empty());
    let notes = dir.join("crashes");
    std::fs::create_dir_all(&notes).unwrap();
    std::fs::write(notes.join("a.txt"), "hello").unwrap();
    std::fs::write(notes.join("b.txt"), vec![b'x'; 100_000]).unwrap();
    assert!(collect(&dir).is_empty());
    assert_eq!(std::fs::read_dir(&notes).unwrap().count(), 0);
}
