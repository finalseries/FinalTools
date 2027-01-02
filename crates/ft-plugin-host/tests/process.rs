//! The host over the example plug-in as a process of its own, built by this test (`docs/08-plugins/native.md`,
//! section 10).
#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use ft_plugin_core::protocol::{self, FileOutcome, WriteOutcome};
use ft_plugin_core::process::{last_word, AskFrom, ToProcess};
use ft_plugin_core::settings::{Kind as Row, Page, Value};
use ft_plugin_core::ui::{self, Event, Kind};
use ft_plugin_core::wire;
use ft_plugin_host::{Action, Dropped, End, Fault, Host, Launch, Limits, Record, Step, QUIT_GRACE};

include!("../../../examples/plugins/echo/built.rs");

/// The echo program, built once per test run.
fn echo() -> &'static Path {
    static EXE: OnceLock<PathBuf> = OnceLock::new();
    EXE.get_or_init(|| built("echo-plugin"))
}

/// A plug-in's folder, removed with it.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let path = std::env::temp_dir().join(format!("ft-plugin-process-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        Folder(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // The process that worked in it was ended a moment ago.
        for _ in 0..100 {
            if std::fs::remove_dir_all(&self.0).is_ok() {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

struct Run {
    host: Host,
    woken: Receiver<()>,
    // After the host, which works in it.
    folder: Folder,
}

impl Run {
    fn of(exe: &Path, name: &str, limits: Limits) -> Run {
        let folder = Folder::new(name);
        let (tx, woken) = channel();
        let launch = Launch { exe: exe.into(), data_dir: folder.0.clone(), dark: true, language: "en", settings: true, stays: None };
        let host = Host::start(&launch, limits, move || tx.send(()).unwrap_or(())).unwrap();
        Run { host, woken, folder }
    }

    /// Started, opened, and done with that.
    fn open(name: &str, limits: Limits) -> Run {
        let mut run = Run::of(echo(), name, limits);
        assert!(run.host.busy(), "starting");
        run.host.open(Some(Record::Empty));
        let actions = run.done();
        assert!(matches!(&actions[..], [Action::Ui(_)]), "{actions:?}");
        assert!(!run.host.busy());
        run
    }

    /// The next step, as the program would come by it: on a wake, or when the host said to look again.
    fn next(&mut self) -> Step {
        let give_up = Instant::now() + Duration::from_secs(20);
        loop {
            if let Some(step) = self.host.next() {
                return step;
            }
            assert!(Instant::now() < give_up, "nothing came");
            let until = self.host.due().map_or(give_up, |d| d.min(give_up));
            let _ = self.woken.recv_timeout(until.saturating_duration_since(Instant::now()));
        }
    }

    /// Everything up to the plug-in being done with one message.
    fn done(&mut self) -> Vec<Action> {
        let mut actions = Vec::new();
        loop {
            match self.next() {
                Step::Action(action) => actions.push(action),
                Step::Done => return actions,
                Step::NotGone(end) | Step::Ended(end) => panic!("ended: {end:?} after {actions:?}"),
            }
        }
    }

    fn ended(&mut self) -> End {
        self.ended_after(Instant::now()).0
    }

    /// How it ended, and how long after `began`. The check that it is gone takes a while of its own.
    fn ended_after(&mut self, began: Instant) -> (End, Duration) {
        loop {
            if let Step::Ended(end) = self.next() {
                let took = began.elapsed();
                assert_eq!(self.host.next(), None, "the last step");
                assert!(!runs(self.host.pid()));
                return (end, took);
            }
        }
    }

    fn type_in(&mut self, text: &str) -> Vec<Action> {
        self.host.input(text);
        self.done()
    }

    /// What the plug-in shows where the typed text is.
    fn shown(&self) -> String {
        match &self.host.tree().unwrap().find("typed").unwrap().kind {
            Kind::Text { text, .. } => text.clone(),
            other => panic!("{other:?}"),
        }
    }
}

fn runs(pid: u32) -> bool {
    let out = Command::new("tasklist").args(["/nh", "/fo", "csv", "/fi", &format!("PID eq {pid}")]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).contains(&format!("\"{pid}\""))
}

/// Whether process `pid` still runs once given a moment to end: Windows ends the processes of a job after
/// `TerminateJobObject` returned, not before.
fn still_runs(pid: u32) -> bool {
    let give_up = Instant::now() + Duration::from_secs(5);
    while runs(pid) {
        if Instant::now() > give_up {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

fn child_of(run: &mut Run, command: &str) -> u32 {
    run.type_in(command);
    let shown = run.shown();
    let pid = shown.strip_prefix("child ").unwrap_or_else(|| panic!("{shown}")).parse().unwrap();
    assert!(runs(pid));
    pid
}

#[test]
fn a_panel_opens_takes_a_file_writes_one_and_ends_when_told() {
    let mut run = Run::open("whole", Limits::default());
    run.type_in("你好");
    assert_eq!(run.shown(), "你好");

    let file = Dropped { path: PathBuf::from(r"C:\图片\a.png"), name: "a.png".into(), size: 3 };
    run.host.drop_files("drop", vec![file.clone()]);
    let actions = run.done();
    let Action::Read { request, path, .. } = &actions[0] else { panic!("{actions:?}") };
    assert_eq!(path, &file.path);
    assert!(run.host.busy(), "a request is on its way");
    run.host.file_read(*request, FileOutcome::Data { size: 3 }, vec![1, 2, 3]);
    run.done();
    let Kind::List { rows } = &run.host.tree().unwrap().find("files").unwrap().kind else { panic!() };
    assert!(rows[0].subtitle.starts_with("读到 3 字节"), "{}", rows[0].subtitle);

    let actions = run.type_in("!write a.txt");
    let Action::Write { request, bytes, beside, .. } = &actions[0] else { panic!("{actions:?}") };
    assert_eq!((&bytes[..], beside.as_ref()), (&b"hello"[..], Some(&file.path)));
    run.host.written(*request, Ok(r"C:\图片\a (1).txt".into()));
    run.done();
    assert!(run.shown().ends_with("a (1).txt as file 2"), "{}", run.shown());
    run.type_in("!arm 2 2");
    run.host.event(Event::Clicked { id: "reveal".into() });
    let reveals = run.done().into_iter().filter(|a| matches!(a, Action::Reveal { .. })).count();
    assert_eq!(reveals, 1);

    run.type_in("!where");
    let folder = run.folder.0.display().to_string();
    assert_eq!(run.shown(), format!(r"C:\图片\a.png|{folder}|{folder}|true"));
    run.type_in("!language");
    assert_eq!(run.shown(), "en");
    run.host.language("zh-CN");
    run.done();
    run.type_in("!language");
    assert_eq!(run.shown(), "zh-CN|told zh-CN");

    let began = Instant::now();
    run.host.close();
    run.host.quit();
    let (end, took) = run.ended_after(began);
    assert_eq!(end, End::Quit);
    assert!(took < QUIT_GRACE, "it ended by itself, in {took:?}");
    assert!(run.folder.0.join("dropped.txt").exists(), "what it holds was let go first");
}

/// The pipe may close right behind a `Quit`: the plug-in still ends in its own way.
#[test]
fn a_plug_in_told_to_quit_lets_go_of_what_it_holds_though_the_pipe_closes() {
    use std::io::Write;
    for n in 0..5 {
        let folder = Folder::new(&format!("quit-{n}"));
        let mut child = Command::new(echo()).current_dir(&folder.0).stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap();
        let mut frames = Vec::new();
        let hello = ToProcess::Hello { api: ft_plugin_core::API, data_dir: folder.0.to_str().unwrap().into(), dark: false, language: "en".into(), gauges: true, strip: true, blocks: true, hosted: true, stacks: true, six: true, settings: true, moving: true, previews: true, rings: true, answers: true, pastes: true, switches: true, bar: true, host: 0, stays: None };
        let open = protocol::ToPlugin::Open { api: ft_plugin_core::API, record: None, app: None, account: None, answer: None };
        for frame in [wire::encode(&hello, &[]), wire::encode(&open, &[]), wire::encode(&ToProcess::Quit, &[])] {
            frames.extend_from_slice(&u32::try_from(frame.len()).unwrap().to_le_bytes());
            frames.extend_from_slice(&frame);
        }
        child.stdin.take().unwrap().write_all(&frames).unwrap();
        assert!(child.wait().unwrap().success());
        assert!(folder.0.join("dropped.txt").exists(), "{n}");
    }
}

#[test]
fn a_time_without_end_is_only_long() {
    let limits = Limits { time_to_start: Duration::MAX, time_per_message: Duration::MAX, ..Limits::default() };
    let mut run = Run::open("for-ever", limits);
    run.type_in("a");
    assert_eq!(run.shown(), "a");
}

#[test]
fn a_panel_opens_again_in_the_same_process() {
    let mut run = Run::open("again", Limits::default());
    let pid = run.host.pid();
    run.type_in("!write a.txt");
    run.host.close();
    assert!(run.host.tree().is_none());
    assert!(run.done().is_empty(), "Close, with nothing to show");
    assert!(run.done().is_empty(), "the write that came to nothing");
    run.host.open(Some(Record::Data(b"kept".to_vec())));
    run.done();
    assert_eq!((run.shown().as_str(), run.host.pid()), ("record of 4: kept", pid));
}

/// A process of its own for the settings alone: each change comes back with the page as it is, one that goes wrong with why, and
/// what was set is there the next time.
#[test]
fn the_settings_are_set_with_no_panel_and_beside_one() {
    let mut run = Run::of(echo(), "settings", Limits::default());
    let page = |actions: Vec<Action>| match actions.into_iter().filter(|a| !matches!(a, Action::Gauges(_))).collect::<Vec<_>>().as_slice() {
        [Action::Settings { page, .. }] => page.clone(),
        other => panic!("{other:?}"),
    };
    let is_on = |p: &Page| matches!(p.row("rings").unwrap().kind, Row::Switch { on: true });
    run.host.open_settings(0, Some(Record::Empty));
    assert!(!is_on(&page(run.done())));
    assert_eq!(run.host.set("rings", Value::On(true)), None);
    assert!(is_on(&page(run.done())));
    run.host.set("name", Value::Text(" ".into()));
    assert_eq!(page(run.done()).trouble.as_ref().unwrap().row, "name");
    run.host.open(Some(Record::Empty));
    assert!(matches!(&run.done()[..], [Action::Ui(_)]));
    run.host.set("days", Value::Chosen("7".into()));
    page(run.done());
    assert!(run.type_in("!settings 2").iter().filter(|a| matches!(a, Action::Settings { .. })).count() == 2, "unasked");
    run.host.close_settings();
    assert!(run.done().is_empty());
    assert!(run.type_in("!settings").iter().all(|a| matches!(a, Action::Ui(_))), "nobody looks at them");
    let kept = std::fs::read_to_string(run.folder.0.join("settings.txt")).unwrap();
    assert!(kept.contains("rings=true\n") && kept.contains("days=7\n"), "{kept}");
    run.host.quit();
    assert_eq!(run.ended(), End::Quit);
}

/// A plug-in that has nothing to say says so, and the process it was asked in is the one its panel opens in.
#[test]
fn a_question_needs_no_panel_and_a_panel_opens_from_its_answer() {
    let mut run = Run::of(echo(), "asked", Limits::default());
    let ask = run.host.ask("love", AskFrom::Keyword).unwrap();
    assert_eq!(run.done(), [Action::Answer { ask, answer: None }]);
    run.host.open_from(Some(ask), Some(Record::Empty));
    assert!(matches!(&run.done()[..], [Action::Ui(_)]));
    run.type_in("love");
    assert_eq!(run.shown(), "love");
}

/// The example answers, shows what it was asked about at its largest, and a press gives that to the window before.
#[test]
fn an_answer_opens_the_panel_and_a_press_pastes_what_it_is_about() {
    let mut run = Run::of(echo(), "answers", Limits::default());
    let offer = run.host.ask(" offer this ", AskFrom::Attached).unwrap();
    assert!(matches!(&run.done()[..], [Action::Answer { ask, answer: Some(a) }] if *ask == offer && a.offer && a.text == "this"));
    let ask = run.host.ask("answer love", AskFrom::Typed).unwrap();
    assert!(matches!(&run.done()[..], [Action::Answer { ask: n, answer: Some(a) }] if *n == ask && !a.offer && a.title == "love"));
    run.host.open_from(Some(ask), Some(Record::Empty));
    run.done();
    run.type_in("love");
    assert!(matches!(run.host.tree().and_then(|t| t.find("typed")).map(|n| &n.kind), Some(Kind::Text { text, style: ui::TextStyle::Display }) if text == "love"));
    run.host.event(Event::Clicked { id: "paste".into() });
    assert!(run.done().contains(&Action::Paste { text: "love".into() }));
}

#[test]
fn large_payloads_go_both_ways() {
    let mut run = Run::open("large", Limits::default());
    run.host.drop_files("drop", vec![Dropped { path: r"C:\big.bin".into(), name: "big.bin".into(), size: 0 }]);
    let actions = run.done();
    let Action::Read { request, .. } = &actions[0] else { panic!("{actions:?}") };
    let size = 20 << 20;
    run.host.file_read(*request, FileOutcome::Data { size }, vec![7; size as usize]);
    run.done();
    let Kind::List { rows } = &run.host.tree().unwrap().find("files").unwrap().kind else { panic!() };
    assert!(rows[0].subtitle.starts_with(&format!("读到 {size} 字节")), "{}", rows[0].subtitle);
    let pictures = run.type_in("!pictures 3 4096");
    assert_eq!(pictures.iter().filter(|a| matches!(a, Action::Picture(_))).count(), 3);
    assert_eq!(run.host.picture_bytes(), 3 * (4 << 20));
}

#[test]
fn what_a_thread_sends_comes_unasked_and_between_the_answers() {
    let mut run = Run::open("unasked", Limits::default());
    run.type_in("!tick 100");
    let (mut notices, mut dones, mut asked) = (0, 0, false);
    loop {
        match run.next() {
            Step::Action(Action::Notify { text, .. }) => {
                assert_eq!(text, format!("tick {notices}"));
                notices += 1;
                if notices == 10 {
                    run.host.input("meanwhile");
                    asked = true;
                }
            }
            Step::Action(Action::Ui(tree)) if tree.root.id == "ticked" => break,
            Step::Action(Action::Ui(_)) => assert_eq!(run.shown(), "meanwhile"),
            Step::Done => dones += 1,
            other => panic!("{other:?}"),
        }
    }
    assert_eq!((notices, dones, asked), (100, 1, true));
    // A reveal from a thread is for nothing the person does now.
    let actions = run.type_in("!write a.txt");
    let Action::Write { request, .. } = actions[0] else { panic!() };
    run.host.written(request, Ok(r"C:\a.txt".into()));
    run.done();
    run.type_in("!later 1");
    assert_eq!(run.next(), Step::Action(Action::Notify { text: "revealed".into(), level: protocol::Level::Info }));
}

#[test]
fn a_flood_waits_for_the_host_and_none_of_it_is_lost() {
    let mut run = Run::open("flood", Limits::default());
    run.host.input("!flood");
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(run.done().len(), 101);
}

#[test]
fn printing_does_not_reach_the_host_and_an_unknown_file_is_answered() {
    let mut run = Run::open("print", Limits::default());
    run.type_in("!print");
    assert_eq!(run.shown(), "printed");
    run.type_in("!write a.txt");
    run.type_in("!read 99");
    let failed = run.done();
    assert!(matches!(failed[..], [Action::Ui(_)]), "{failed:?}");
}

#[test]
fn a_plug_in_that_ends_on_its_own_or_panics_is_noticed() {
    let mut run = Run::open("exit", Limits::default());
    run.host.input("!exit");
    assert_eq!(run.ended(), End::Exited);
    run.host.input("late");
    run.host.quit();
    assert_eq!(run.host.next(), None);

    // What it went on after is written too, and only what it ended with says so.
    let mut run = Run::open("panic", Limits::default());
    run.host.input("!slip");
    run.done();
    let crash = std::fs::read_to_string(run.folder.0.join("crash.txt")).unwrap();
    assert!(crash.contains("asked to slip") && !crash.contains("(process "), "{crash}");
    let ends = last_word(run.host.pid());
    // Nor does one that only reads as if.
    run.host.input("!slip mark");
    run.done();
    let crash = std::fs::read_to_string(run.folder.0.join("crash.txt")).unwrap();
    assert!(crash.contains(&ends) && !crash.ends_with(&ends), "{crash}");
    run.host.input("!trap");
    assert_eq!(run.ended(), End::Exited);
    let crash = std::fs::read_to_string(run.folder.0.join("crash.txt")).unwrap();
    assert!(crash.contains("lib.rs:"), "{crash}");
    assert!(crash.contains("asked to trap") && !crash.contains("slip") && crash.ends_with(&ends), "{crash}");

    // Another thread's that comes while the process is on its way out is not taken for what it ends with.
    let mut run = Run::open("late", Limits::default());
    let ends = last_word(run.host.pid());
    run.host.input("!trap late");
    assert_eq!(run.ended(), End::Exited);
    let crash = std::fs::read_to_string(run.folder.0.join("crash.txt")).unwrap();
    assert!(crash.contains("asked to trap") && !crash.contains("slip") && crash.ends_with(&ends), "{crash}");

    // Of several it caught, the one it ends with, and where that was, unless two said the same.
    for (which, placed) in [("first", 1), ("alike", 0)] {
        let mut run = Run::open(which, Limits::default());
        let ends = last_word(run.host.pid());
        run.host.input(&format!("!trap {which}"));
        assert_eq!(run.ended(), End::Exited);
        let crash = std::fs::read_to_string(run.folder.0.join("crash.txt")).unwrap();
        assert!(crash.contains("asked to trap first") && !crash.contains("second") && crash.ends_with(&ends), "{crash}");
        assert_eq!(crash.matches("lib.rs:").count(), placed, "{crash}");
    }

    // What cannot be sent is never answered: the plug-in ends instead of waiting for it.
    let mut run = Run::open("huge", Limits::default());
    let ends = last_word(run.host.pid());
    run.host.input("!huge");
    assert_eq!(run.ended(), End::Exited);
    let crash = std::fs::read_to_string(run.folder.0.join("crash.txt")).unwrap();
    assert!(crash.contains("longer than FinalTools takes") && crash.ends_with(&ends), "{crash}");
}

#[test]
fn a_plug_in_that_breaks_the_rules_is_ended() {
    let short = Limits { time_per_message: Duration::from_secs(1), ..Limits::default() };
    for (name, command, limits, fault) in [
        ("bad", "!bad", Limits::default(), Fault::Message(protocol::Fault::Tree(ui::Fault::Id(String::new())))),
        ("spin", "!spin", short, Fault::Time),
        ("pictures", "!pictures 65 1", Limits::default(), Fault::Pictures),
    ] {
        let mut run = Run::open(name, limits);
        run.host.input(command);
        assert_eq!(run.ended(), End::Fault(fault), "{command}");
    }
}

#[test]
fn a_word_that_came_too_late_does_not_count_though_the_program_looks_later_still() {
    let late = |run: &Run| {
        run.woken.recv_timeout(Duration::from_secs(20)).unwrap();
    };
    let mut run = Run::of(echo(), "late-ready", Limits { time_to_start: Duration::ZERO, ..Limits::default() });
    late(&run);
    assert_eq!(run.ended(), End::Fault(Fault::Start));

    let mut run = Run::of(echo(), "late-done", Limits { time_per_message: Duration::ZERO, ..Limits::default() });
    late(&run);
    // The answer to it is `Done` and nothing else.
    run.host.theme(true);
    assert_eq!(run.host.next(), None, "`Ready` was taken, and the theme handed over");
    late(&run);
    assert_eq!(run.ended(), End::Fault(Fault::Time));
}

#[test]
fn a_frame_over_the_limit_of_this_host_is_not_read() {
    let mut run = Run::open("oversize", Limits { frame_bytes: 64 << 10, ..Limits::default() });
    run.host.input("!pictures 1 100");
    assert_eq!(run.ended(), End::Fault(Fault::Wire(wire::Error::Oversize)));
}

#[test]
fn a_plug_in_that_goes_on_sending_holds_up_nobody_and_is_ended() {
    let mut run = Run::open("chatter", Limits::default());
    run.type_in("!chatter");
    run.host.close();
    run.done();
    // Trees for no panel come to nothing, and there is no end of them.
    for _ in 0..20 {
        let began = Instant::now();
        assert_eq!(run.host.next(), None);
        assert!(began.elapsed() < Duration::from_secs(1));
    }
    let began = Instant::now();
    run.host.quit();
    let (end, took) = run.ended_after(began);
    assert_eq!(end, End::Quit);
    assert!(took < QUIT_GRACE + Duration::from_secs(2), "{took:?}");
}

#[test]
fn a_program_that_is_no_plug_in_or_does_not_answer_is_ended_before_it_opens() {
    let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32");
    // Prints a page of help.
    let mut run = Run::of(&system.join("where.exe"), "help", Limits::default());
    run.host.open(None);
    let end = run.ended();
    assert!(matches!(end, End::Fault(Fault::Stream) | End::Exited), "{end:?}");

    let mut run = Run::of(echo(), "slow", Limits { time_to_start: Duration::ZERO, ..Limits::default() });
    assert_eq!(run.ended(), End::Fault(Fault::Start));

    let folder = Folder::new("none");
    let missing = Launch { exe: folder.0.join("none.exe"), data_dir: folder.0.clone(), dark: false, language: "en", settings: true, stays: None };
    assert!(Host::start(&missing, Limits::default(), || {}).is_err());
}

#[test]
fn a_hung_plug_in_is_ended_after_the_grace_or_at_once_when_dropped() {
    let mut run = Run::open("hung", Limits::default());
    run.host.input("!spin");
    let began = Instant::now();
    run.host.quit();
    let (end, took) = run.ended_after(began);
    assert_eq!(end, End::Quit);
    assert!(took >= QUIT_GRACE && took < QUIT_GRACE + Duration::from_secs(2), "{took:?}");

    let mut run = Run::open("dropped", Limits::default());
    run.host.input("!spin");
    assert!(run.host.end(Duration::from_secs(10)));
}

#[test]
fn what_it_started_ends_with_it_unless_started_to_stay() {
    let mut run = Run::open("children", Limits::default());
    let (held, free) = (child_of(&mut run, "!child"), child_of(&mut run, "!outlive"));
    run.host.input("!exit");
    let end = run.ended();
    let stayed = runs(free);
    let held_still = still_runs(held);
    let _ = Command::new("taskkill").args(["/f", "/pid", &free.to_string()]).output();
    assert_eq!((end, held_still, stayed), (End::Exited, false, true));
}

#[test]
fn a_write_that_was_declined_is_said_so() {
    let mut run = Run::open("declined", Limits::default());
    let actions = run.type_in("!write a.txt");
    let Action::Write { request, .. } = actions[0] else { panic!("{actions:?}") };
    run.host.written(request, Err(WriteOutcome::Declined));
    run.done();
    assert!(run.shown().ends_with("Declined"), "{}", run.shown());
}
