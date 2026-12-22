//! The host over the example plug-in, built for wasm32 by this test (`docs/08-plugins/design.md`, section 5).

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use ft_plugin_core::manifest::{self, Plugin};
use ft_plugin_core::protocol::{FileId, FileOutcome, HttpOutcome, Level, Method, PictureId, RequestId, SaveOutcome, WriteOutcome};
use ft_plugin_core::ui::{Event, Kind};
use ft_plugin_host::{Action, Dropped, Engine, Fault, LoadError, Limits, Record, Session, Stop, Trap};

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

/// The echo module, built once per test run.
fn echo_wasm() -> &'static [u8] {
    static WASM: OnceLock<Vec<u8>> = OnceLock::new();
    WASM.get_or_init(|| {
        let ws = workspace();
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let status = std::process::Command::new(cargo)
            .args(["build", "-p", "ft-plugin-echo", "--release", "--target", "wasm32-unknown-unknown", "--target-dir", "target/plugins"])
            .current_dir(&ws)
            .status()
            .expect("cargo runs");
        assert!(status.success(), "the echo plug-in builds for wasm32-unknown-unknown (rustup target add wasm32-unknown-unknown)");
        std::fs::read(ws.join("target/plugins/wasm32-unknown-unknown/release/ft_plugin_echo.wasm")).expect("the built module")
    })
}

fn echo_plugin() -> Plugin {
    let text = std::fs::read_to_string(workspace().join("examples/plugins/echo/plugin.json")).unwrap();
    manifest::decode(&text).unwrap()
}

fn engines() -> Vec<Engine> {
    vec![Engine::new()]
}

fn open(engine: &Engine, plugin: Plugin, limits: Limits) -> (Session, Vec<Action>) {
    Session::open(engine, plugin, echo_wasm(), limits).unwrap()
}

fn ui(actions: &[Action]) -> &ft_plugin_core::ui::Tree {
    match actions.last() {
        Some(Action::Ui(tree)) => tree,
        other => panic!("{other:?}"),
    }
}

fn typed(actions: &[Action]) -> String {
    match &ui(actions).find("typed").unwrap().kind {
        Kind::Text { text, .. } => text.clone(),
        other => panic!("{other:?}"),
    }
}

fn dropped(name: &str, size: u64) -> Dropped {
    Dropped { path: PathBuf::from(format!("C:/fake/{name}")), name: name.into(), size }
}

#[test]
fn the_echo_plug_in_opens_takes_files_reads_them_and_closes() {
    for engine in engines() {
        let (mut s, actions) = open(&engine, echo_plugin(), Limits::default());
        assert_eq!(actions.len(), 1);
        assert!(ui(&actions).find("drop").is_some());
        assert_eq!(s.tree(), Some(ui(&actions)));

        let actions = s.input("你好").unwrap();
        assert_eq!(typed(&actions), "你好");

        let files = vec![dropped("a.png", 3), dropped("b.txt", 5)];
        let actions = s.drop_files("drop", files).unwrap();
        assert_eq!(actions[0], Action::Read { request: RequestId(0), file: FileId(1), path: PathBuf::from("C:/fake/a.png") });
        assert_eq!(actions[1], Action::Read { request: RequestId(1), file: FileId(2), path: PathBuf::from("C:/fake/b.txt") });
        let Kind::List { rows } = &ui(&actions).find("files").unwrap().kind else { panic!() };
        assert_eq!(rows.len(), 2);
        assert_eq!(s.file(FileId(2)).unwrap().name, "b.txt");

        let actions = s.file_read(RequestId(0), FileOutcome::Data { size: 3 }, vec![1, 2, 3]).unwrap();
        let Kind::List { rows } = &ui(&actions).find("files").unwrap().kind else { panic!() };
        assert!(rows[0].subtitle.starts_with("读到 3 字节，FNV "), "{}", rows[0].subtitle);
        assert!(s.file_read(RequestId(0), FileOutcome::Data { size: 3 }, vec![1, 2, 3]).unwrap().is_empty(), "an answered request is not open");
        let actions = s.file_read(RequestId(1), FileOutcome::Missing, Vec::new()).unwrap();
        assert_eq!(actions[0], Action::Notify { text: "b.txt：读取失败".into(), level: Level::Warning });

        let actions = s.event(Event::RowButton { list: "files".into(), row: "1".into(), button: "remove".into() }).unwrap();
        let Kind::List { rows } = &ui(&actions).find("files").unwrap().kind else { panic!() };
        assert_eq!(rows.len(), 1);
        let actions = s.event(Event::Clicked { id: "clear".into() }).unwrap();
        assert!(ui(&actions).find("files").is_none());

        let actions = s.close().unwrap();
        assert_eq!(actions, vec![Action::Close]);
        assert!(!s.is_open());
        assert_eq!(s.input("x"), Err(Fault::Stopped));
    }
}

#[test]
fn a_drop_zone_filters_by_its_accept_list_and_an_unknown_zone_takes_nothing() {
    for engine in engines() {
        let (mut s, _) = open(&engine, echo_plugin(), Limits::default());
        assert!(s.drop_files("nowhere", vec![dropped("a.png", 1)]).unwrap().is_empty());
        assert!(s.drop_files("title", vec![dropped("a.png", 1)]).unwrap().is_empty(), "not a drop zone");
        // The echo zone takes any file and several at once; the session's filter is checked through the tree's own
        // rules on another zone in the unit tests of has_extension, and here by what reaches the plug-in.
        let actions = s.drop_files("drop", vec![dropped("a.png", 1), dropped("b", 2)]).unwrap();
        assert_eq!(actions.iter().filter(|a| matches!(a, Action::Read { .. })).count(), 2);
        assert!(s.drop_files("drop", vec![]).unwrap().is_empty());
    }
}

#[test]
fn permissions_the_manifest_does_not_grant_are_refused_by_the_session_itself() {
    for engine in engines() {
        let mut no_read = echo_plugin().to_manifest();
        no_read.permissions.files.clear();
        let (mut s, _) = open(&engine, manifest::check(&no_read).unwrap(), Limits::default());
        let actions = s.drop_files("drop", vec![dropped("a.png", 3)]).unwrap();
        assert!(!actions.iter().any(|a| matches!(a, Action::Read { .. })), "{actions:?}");
        assert!(actions.contains(&Action::Notify { text: "a.png：读取失败".into(), level: Level::Warning }), "{actions:?}");
        let Kind::List { rows } = &ui(&actions).find("files").unwrap().kind else { panic!() };
        assert_eq!(rows[0].subtitle, "没有读取权限");

        let actions = s.input("!write out.txt").unwrap();
        assert_eq!(typed(&actions), "written #1: Refused");
        let actions = s.input("!http https://api.example.com/x").unwrap();
        assert_eq!(typed(&actions), "http #2: Refused");

        let mut all = echo_plugin().to_manifest();
        all.permissions.files = vec![manifest::FileAccess::Read, manifest::FileAccess::Write];
        all.permissions.net = vec!["api.example.com".into()];
        let (mut s, _) = open(&engine, manifest::check(&all).unwrap(), Limits::default());
        s.drop_files("drop", vec![dropped("a.png", 3)]).unwrap();
        let actions = s.input("!write out.txt").unwrap();
        assert_eq!(actions[0], Action::Write { request: RequestId(1), name: "out.txt".into(), bytes: b"hello".to_vec(), beside: Some(PathBuf::from("C:/fake/a.png")) });
        let actions = s.written(RequestId(1), Ok(PathBuf::from("C:/fake/out (2).txt"))).unwrap();
        assert_eq!(typed(&actions), "written #1: out (2).txt as file 2");
        assert!(s.file(FileId(2)).is_none(), "a written file is not a dropped one");
        let file = typed(&actions).rsplit_once("as file ").map(|(_, n)| n.to_string()).unwrap();
        s.input(&format!("!arm {file}")).unwrap();
        let actions = s.event(Event::Clicked { id: "reveal".into() }).unwrap();
        assert_eq!(actions[0], Action::Reveal { path: PathBuf::from("C:/fake/out (2).txt") });
        let actions = s.input("!http https://api.example.com/x").unwrap();
        let target = ft_plugin_core::url::parse("https://api.example.com/x").unwrap();
        assert_eq!(actions[0], Action::Http { request: RequestId(2), method: Method::Get, url: "https://api.example.com/x".into(), target, headers: vec![], body: vec![], wait: Duration::from_secs(15), after: Duration::ZERO });
        let actions = s.http(RequestId(2), HttpOutcome::Response { status: 200, headers: vec![] }, vec![0; 10]).unwrap();
        assert_eq!(typed(&actions), "http #2: 200, 10 bytes");
        let actions = s.input("!http https://other.example.com/x").unwrap();
        assert_eq!(typed(&actions), "http #3: Refused");
        let actions = s.written(RequestId(1), Ok(PathBuf::from("C:/fake/late.txt"))).unwrap();
        assert!(actions.is_empty(), "an answered request is not open");
        let actions = s.input("!write out.txt").unwrap();
        assert!(matches!(actions[0], Action::Write { request: RequestId(4), .. }));
        let actions = s.written(RequestId(4), Err(WriteOutcome::Declined)).unwrap();
        assert_eq!(typed(&actions), "written #4: Declined");
        let actions = s.input("!http http://api.example.com/x");
        assert!(matches!(actions, Err(Fault::Message(ft_plugin_core::protocol::Fault::Url))), "a non-https address is a fault, not a refusal: {actions:?}");
    }
}

#[test]
fn a_request_waits_and_is_held_as_long_as_it_says() {
    let mut all = echo_plugin().to_manifest();
    all.permissions.net = vec!["api.example.com".into()];
    let (mut s, _) = open(&Engine::new(), manifest::check(&all).unwrap(), Limits::default());
    let actions = s.input("!wait 180 https://api.example.com/x ;").unwrap();
    assert!(matches!(&actions[0], Action::Http { wait, .. } if *wait == Duration::from_secs(180)), "{actions:?}");
    let actions = s.input("!after 20 https://api.example.com/x ;").unwrap();
    assert!(matches!(&actions[0], Action::Http { after, .. } if *after == Duration::from_secs(20)), "{actions:?}");
    // Typed key by key, nothing is asked for before the line is whole; nor with something that is no number of
    // seconds the protocol takes.
    let line = "!after 20 https://api.example.com/x;y ;";
    for (end, _) in line.char_indices() {
        assert!(matches!(s.input(&line[..end]).unwrap()[..], [Action::Ui(_)]), "{:?}", &line[..end]);
    }
    for bad in ["!after abc https://api.example.com/x ;", "!wait -1 https://api.example.com/x ;", "!wait 5 ;", "!after 5 ;", "!wait 5  ;", "!after 5 api.example.com ;", "!wait 0 https://api.example.com/x ;", "!wait 301 https://api.example.com/x ;", "!after 301 https://api.example.com/x ;"] {
        assert!(matches!(s.input(bad).unwrap()[..], [Action::Ui(_)]), "{bad:?}");
    }
    let usual = u64::from(ft_plugin_core::protocol::DEFAULT_WAIT);
    for (command, waits, held) in [("!wait 300", 300, 0), ("!after 300", usual, 300), ("!after 0", usual, 0)] {
        let actions = s.input(&format!("{command} https://api.example.com/x ;")).unwrap();
        let Action::Http { wait, after, .. } = &actions[0] else { panic!("{command}: {actions:?}") };
        assert_eq!((wait.as_secs(), after.as_secs()), (waits, held), "{command}");
    }
}

#[test]
fn a_record_is_handed_over_at_open_and_saved_through_the_program() {
    let engine = Engine::new();
    let open = |record| Session::open_with_record(&engine, echo_plugin(), echo_wasm(), Limits::default(), Stop::new(), record).unwrap();
    let (_, actions) = open(Record::Data("旧的".into()));
    assert_eq!(typed(&actions), "record of 6: 旧的");

    let (mut s, _) = open(Record::Empty);
    let actions = s.input("!save 新的 ;").unwrap();
    assert_eq!(actions[0], Action::Save { request: RequestId(0), bytes: "新的".into() });
    assert_eq!(typed(&s.saved(RequestId(0), SaveOutcome::Saved).unwrap()), "saved #0: Saved");
    assert!(s.saved(RequestId(0), SaveOutcome::Saved).unwrap().is_empty(), "an answered request is not open");
    // Typed key by key, nothing is saved or forgotten before the line is whole, nor by a line of another form.
    for line in ["!save-large ;", "!save a;b ;"] {
        for (end, _) in line.char_indices() {
            assert!(matches!(s.input(&line[..end]).unwrap()[..], [Action::Ui(_)]), "typed so far: {:?}", &line[..end]);
        }
    }
    for other in ["!forget abc ;", "!forget", "!save ;", "!save  ;", "!save   ;", "!save-large x ;"] {
        assert!(matches!(s.input(other).unwrap()[..], [Action::Ui(_)]), "{other:?}");
    }
    let actions = s.input("!forget ;").unwrap();
    assert_eq!(actions[0], Action::Save { request: RequestId(1), bytes: vec![] }, "nothing in it forgets it");
    let actions = s.input("!save-large ;").unwrap();
    assert!(!actions.iter().any(|a| matches!(a, Action::Save { .. })), "{actions:?}");
    assert_eq!(typed(&actions), "saved #2: TooLarge");

    let (mut s, actions) = open(Record::Unreadable);
    assert_eq!(typed(&actions), "record: Unreadable");
    assert!(matches!(s.input("!save x ;").unwrap()[0], Action::Save { .. }), "a damaged record can be replaced");
}

/// An answer that comes twice does not close a request of another kind that has its number by then.
#[test]
fn an_answer_closes_only_a_request_of_its_own_kind() {
    let mut all = echo_plugin().to_manifest();
    all.permissions.files.push(manifest::FileAccess::Write);
    let (mut s, _) = Session::open_with_record(&Engine::new(), manifest::check(&all).unwrap(), echo_wasm(), Limits::default(), Stop::new(), Record::Empty).unwrap();
    s.input("!save x ;").unwrap();
    assert!(s.http(RequestId(0), HttpOutcome::Unreachable, vec![]).unwrap().is_empty());
    assert!(s.file_read(RequestId(0), FileOutcome::Failed, vec![]).unwrap().is_empty());
    assert!(s.written(RequestId(0), Err(WriteOutcome::Failed)).unwrap().is_empty());
    assert_eq!(typed(&s.saved(RequestId(0), SaveOutcome::Saved).unwrap()), "saved #0: Saved", "still open");
    s.input("!write a.txt").unwrap();
    assert!(s.saved(RequestId(1), SaveOutcome::Saved).unwrap().is_empty());
    assert_eq!(typed(&s.written(RequestId(1), Err(WriteOutcome::Failed)).unwrap()), "written #1: Failed");
}

#[test]
fn a_record_nobody_could_read_is_not_written_over() {
    let engine = Engine::new();
    let (mut s, actions) = Session::open_with_record(&engine, echo_plugin(), echo_wasm(), Limits::default(), Stop::new(), Record::Failed).unwrap();
    assert_eq!(typed(&actions), "record: Failed");
    for (n, line) in ["!save x ;", "!save-large ;"].into_iter().enumerate() {
        let actions = s.input(line).unwrap();
        assert!(!actions.iter().any(|a| matches!(a, Action::Save { .. })), "{actions:?}");
        assert_eq!(typed(&actions), format!("saved #{n}: Failed"), "whatever its length");
    }
    // A caller that keeps no records says so at `Open` by leaving `record` out, and the plug-in sends nothing.
    let (mut s, _) = open(&engine, echo_plugin(), Limits::default());
    for line in ["!save x ;", "!save-large ;", "!forget ;"] {
        let actions = s.input(line).unwrap();
        assert!(!actions.iter().any(|a| matches!(a, Action::Save { .. })), "{actions:?}");
        assert_eq!(typed(&actions), "this host keeps no records; nothing sent");
    }
}

#[test]
fn pictures_are_kept_by_the_session() {
    for engine in engines() {
        let (mut s, _) = open(&engine, echo_plugin(), Limits::default());
        let actions = s.input("!picture").unwrap();
        assert_eq!(actions[0], Action::Picture(PictureId(1)));
        assert_eq!(s.picture(PictureId(1)), Some(&[1u8, 2, 3][..]));
        assert!(ui(&actions).find("picture").is_some());
    }
}

#[test]
fn a_trap_a_bad_tree_a_flood_or_a_repeated_request_stops_the_plug_in() {
    for engine in engines() {
        let (mut s, _) = open(&engine, echo_plugin(), Limits::default());
        assert!(matches!(s.input("!trap"), Err(Fault::Trap(Trap::Other(_)))));
        assert_eq!(s.input("x"), Err(Fault::Stopped));

        let (mut s, _) = open(&engine, echo_plugin(), Limits::default());
        assert_eq!(s.input("!bad"), Err(Fault::Message(ft_plugin_core::protocol::Fault::Tree(ft_plugin_core::ui::Fault::Id(String::new())))));

        let (mut s, _) = open(&engine, echo_plugin(), Limits::default());
        assert!(matches!(s.input("!flood"), Err(Fault::Trap(Trap::Send(_)))));
        let (mut s, _) = open(&engine, echo_plugin(), Limits { frames_per_message: 101, ..Limits::default() });
        assert_eq!(s.input("!flood").unwrap().len(), 101, "a hundred trees and the one after");

        let (mut s, _) = open(&engine, echo_plugin(), Limits::default());
        s.drop_files("drop", vec![dropped("a.png", 3)]).unwrap();
        assert_eq!(s.input("!dup 7"), Err(Fault::Request(RequestId(7))));
    }
}

#[test]
fn time_and_memory_are_limited_and_memory_comes_back_on_drop() {
    for engine in engines() {
        // A spin is looked at after each slice of a million fuel units and ended when the message's two seconds
        // are up.
        let limits = Limits { fuel_per_slice: 1_000_000, time_per_message: std::time::Duration::from_secs(2), ..Limits::default() };
        let (mut s, _) = open(&engine, echo_plugin(), limits);
        let t = std::time::Instant::now();
        assert_eq!(s.input("!spin"), Err(Fault::Trap(Trap::Time)));
        assert!(t.elapsed() >= std::time::Duration::from_secs(2) && t.elapsed() < std::time::Duration::from_secs(30), "{:?}", t.elapsed());
        assert_eq!(s.input("x"), Err(Fault::Stopped));

        let limits = Limits { memory_bytes: 64 << 20, ..Limits::default() };
        let (mut s, _) = open(&engine, echo_plugin(), limits);
        let before = s.memory_bytes();
        assert_eq!(typed(&s.input("!grow 16").unwrap()), "grown to 16 MiB");
        assert!(s.memory_bytes() >= before + (16 << 20), "{} -> {}", before, s.memory_bytes());
        assert!(matches!(s.input("!grow 100"), Err(Fault::Trap(Trap::Memory)) | Err(Fault::Trap(Trap::Other(_)))));
        assert_eq!(s.input("x"), Err(Fault::Stopped));
        drop(s);
    }
}

#[test]
fn a_module_that_is_not_a_plug_in_is_refused_at_load() {
    for engine in engines() {
        let bad = Session::open(&engine, echo_plugin(), b"not wasm", Limits::default()).err();
        assert!(matches!(bad, Some(Fault::Load(LoadError::Invalid(_)))), "{bad:?}");
        // A valid module without the exports: the smallest module there is.
        let empty = [0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00];
        let bad = Session::open(&engine, echo_plugin(), &empty, Limits::default()).err();
        assert_eq!(bad, Some(Fault::Load(LoadError::Export("memory"))));
    }
}

#[test]
fn a_large_file_is_handed_over_whole_and_too_large_is_said_when_it_is_not() {
    for engine in engines() {
        let (mut s, _) = open(&engine, echo_plugin(), Limits::default());
        s.drop_files("drop", vec![dropped("big.bin", 4 << 20)]).unwrap();
        let bytes = vec![0xabu8; 4 << 20];
        let actions = s.file_read(RequestId(0), FileOutcome::Data { size: bytes.len() as u64 }, bytes).unwrap();
        let Kind::List { rows } = &ui(&actions).find("files").unwrap().kind else { panic!() };
        assert!(rows[0].subtitle.starts_with(&format!("读到 {} 字节", 4 << 20)), "{}", rows[0].subtitle);

        let small = Limits { frame_bytes: ft_plugin_core::wire::HEADER + ft_plugin_core::wire::MAX_JSON + 1024, ..Limits::default() };
        let (mut s, _) = open(&engine, echo_plugin(), small);
        s.drop_files("drop", vec![dropped("big.bin", 4096)]).unwrap();
        let actions = s.file_read(RequestId(0), FileOutcome::Data { size: 4096 }, vec![0; 4096]).unwrap();
        let Kind::List { rows } = &ui(&actions).find("files").unwrap().kind else { panic!() };
        assert_eq!(rows[0].subtitle, "太大（4096 字节）");
    }
}
