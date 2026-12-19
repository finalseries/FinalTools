//! The sandbox's bounds, each the formal form of a finding of the security review of pull request 59: what a
//! plug-in could make the host spend without limit, now stopped. Most run the echo plug-in's test commands; two
//! need a module the echo plug-in cannot be (a start function; a table that grows), written here byte by byte.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use ft_plugin_core::manifest;
use ft_plugin_core::protocol::{FileId, PictureId};
use ft_plugin_core::API;
use ft_plugin_host::{Action, Dropped, Engine, Fault, LoadError, Limits, Session, Stop, Trap};

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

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
        assert!(status.success(), "the echo plug-in builds for wasm32-unknown-unknown");
        std::fs::read(ws.join("target/plugins/wasm32-unknown-unknown/release/ft_plugin_echo.wasm")).expect("the built module")
    })
}

fn echo_manifest() -> manifest::Manifest {
    let text = std::fs::read_to_string(workspace().join("examples/plugins/echo/plugin.json")).unwrap();
    manifest::decode(&text).unwrap().to_manifest()
}

fn open(limits: Limits) -> Session {
    Session::open(&Engine::new(), manifest::check(&echo_manifest()).unwrap(), echo_wasm(), limits).unwrap().0
}

fn dropped(name: &str) -> Dropped {
    Dropped { path: PathBuf::from(format!("C:/fake/{name}")), name: name.into(), size: 3 }
}

/// A few megabytes of plug-in memory: enough for the echo plug-in, little enough that the host's budgets are what
/// the tests see.
fn small() -> Limits {
    Limits { memory_bytes: 8 << 20, ..Limits::default() }
}

// M1: a plug-in that answers each of the session's own answers with another request.

#[test]
fn a_plug_in_that_reads_on_every_refusal_is_stopped_after_the_reply_budget() {
    let mut no_read = echo_manifest();
    no_read.permissions.files.clear();
    let (mut s, _) = Session::open(&Engine::new(), manifest::check(&no_read).unwrap(), echo_wasm(), Limits { replies_per_message: 10, ..small() }).unwrap();
    s.input("!greedy").unwrap_or_else(|f| panic!("{f:?}"));
    // The next message makes a read, the session answers `refused`, the plug-in reads again, and so on.
    let t = std::time::Instant::now();
    assert_eq!(s.input("x"), Err(Fault::Replies));
    assert!(t.elapsed() < std::time::Duration::from_secs(30), "{:?}", t.elapsed());
    assert_eq!(s.input("y"), Err(Fault::Stopped));
}

#[test]
fn a_plug_in_that_reads_a_missing_file_on_every_answer_is_stopped_too_and_so_is_one_that_closes_greedily() {
    let mut s = open(Limits { replies_per_message: 5, ..small() });
    s.input("!greedy").unwrap();
    assert_eq!(s.input("x"), Err(Fault::Replies), "file 1 was never dropped: `missing` each time");

    let mut s = open(Limits { replies_per_message: 5, ..small() });
    s.input("!greedy https://unlisted.example.com/").unwrap();
    assert_eq!(s.input("x"), Err(Fault::Replies), "the manifest lists no host: `refused` each time");

    let mut s = open(Limits { replies_per_message: 5, ..small() });
    s.input("!greedy").unwrap();
    s.drop_files("drop", vec![dropped("a.png")]).unwrap_or_else(|f| panic!("{f:?}"));
    // With the file there, each read is an action for the program, not a loop: the greedy read is just one more.
    let actions = s.input("x").unwrap();
    assert!(actions.iter().any(|a| matches!(a, Action::Read { file: FileId(1), .. })));
    // Closing a greedy plug-in: its read while closing is dropped, not answered, and the loop ends.
    let actions = s.close().unwrap();
    assert_eq!(actions, vec![Action::Close]);
}

// M2: the bytes a plug-in sends in one call are bounded before they are copied.

#[test]
fn frames_sent_in_one_call_are_bounded_in_total_not_only_each() {
    // 64 pictures of 1 MiB each from a plug-in with 8 MiB of memory: the sum is what the budget stops.
    let mut s = open(Limits { bytes_per_message: 4 << 20, picture_bytes: 1 << 30, ..small() });
    assert!(matches!(s.input("!pictures 64 1024"), Err(Fault::Trap(Trap::Send(_)))));
    assert_eq!(s.input("x"), Err(Fault::Stopped));
    // Under the budget the same pictures pass.
    let mut s = open(Limits { bytes_per_message: 4 << 20, picture_bytes: 1 << 30, ..small() });
    let actions = s.input("!pictures 3 1024").unwrap();
    assert_eq!(actions.iter().filter(|a| matches!(a, Action::Picture(_))).count(), 3);
}

#[test]
fn bytes_out_of_the_plug_in_are_counted_over_a_whole_program_call() {
    // Each `ft_handle` call stays under the engine's per-call budget; the session adds them up across the answers
    // it carries in one program call.
    let mut no_read = echo_manifest();
    no_read.permissions.files.clear();
    let (mut s, _) = Session::open(&Engine::new(), manifest::check(&no_read).unwrap(), echo_wasm(), Limits { bytes_per_message: 6 << 10, replies_per_message: 1000, ..small() }).unwrap();
    s.input("!greedy").unwrap_or_else(|f| panic!("{f:?}"));
    // Each round sends a read and a tree (a few hundred bytes); the rounds together pass six KiB before the replies do.
    assert_eq!(s.input("x"), Err(Fault::Bytes));
}

// M3: pictures kept by the host are bounded in bytes, not only in number.

#[test]
fn pictures_kept_are_bounded_in_bytes_together() {
    let mut s = open(Limits { picture_bytes: 3 << 20, ..small() });
    let actions = s.input("!pictures 2 1024").unwrap();
    assert_eq!(actions.len(), 3);
    assert_eq!(s.picture_bytes(), 2 << 20);
    // Replacing a picture counts the difference, not the sum.
    s.input("!pictures 2 1024").unwrap();
    assert_eq!(s.picture_bytes(), 2 << 20);
    assert_eq!(s.input("!pictures 4 1024"), Err(Fault::Pictures));
    let mut s = open(Limits { picture_bytes: 3 << 20, frames_per_message: 100, ..small() });
    assert_eq!(s.input("!pictures 65 1"), Err(Fault::Pictures), "the count still holds");
    let mut s = open(Limits { picture_bytes: 3 << 20, frames_per_message: 100, ..small() });
    assert_eq!(s.input("!pictures 64 1").unwrap().len(), 65, "64 pictures and the tree");
    assert_eq!(s.picture(PictureId(63)).map(<[u8]>::len), Some(1024));
}

// S4: the manifest is checked again at open.

#[test]
fn open_checks_the_manifest_again() {
    let mut p = manifest::check(&echo_manifest()).unwrap();
    p.api = API + 1;
    let bad = Session::open(&Engine::new(), p, echo_wasm(), small()).err();
    assert_eq!(bad, Some(Fault::Manifest(manifest::Refusal::Api(API + 1))));
    let mut p = manifest::check(&echo_manifest()).unwrap();
    p.net.push("Evil.Example".into());
    assert_eq!(Session::open(&Engine::new(), p, echo_wasm(), small()).err(), Some(Fault::Manifest(manifest::Refusal::Domain("Evil.Example".into()))));
}

// S6: nothing but `Close` comes out of a closing plug-in.

#[test]
fn while_closing_only_close_is_heard() {
    let mut all = echo_manifest();
    all.permissions.files = vec![manifest::FileAccess::Read, manifest::FileAccess::Write];
    let (mut s, _) = Session::open(&Engine::new(), manifest::check(&all).unwrap(), echo_wasm(), small()).unwrap();
    s.drop_files("drop", vec![dropped("a.png")]).unwrap();
    s.input("!greedy").unwrap();
    let actions = s.close().unwrap();
    assert_eq!(actions, vec![Action::Close], "the greedy read while closing is not an action");
    assert!(!s.is_open());
}

// 打开所在文件夹: only a file this plug-in wrote.

fn click(id: &str) -> ft_plugin_core::ui::Event {
    ft_plugin_core::ui::Event::Clicked { id: id.into() }
}

/// A session under a manifest with read and write, a dropped file (number 1) and a written one; the written file's
/// number as the `written` answer told it.
fn with_a_written_file() -> (Session, u32) {
    let mut all = echo_manifest();
    all.permissions.files = vec![manifest::FileAccess::Read, manifest::FileAccess::Write];
    let (mut s, _) = Session::open(&Engine::new(), manifest::check(&all).unwrap(), echo_wasm(), small()).unwrap();
    s.drop_files("drop", vec![dropped("a.png")]).unwrap();
    let actions = s.input("!write out.txt").unwrap();
    let Action::Write { request, .. } = &actions[0] else { panic!("{actions:?}") };
    let said = typed(&s.written(*request, Ok(PathBuf::from("C:/fake/out/out.txt"))).unwrap());
    let file: u32 = said.rsplit_once("as file ").and_then(|(_, n)| n.parse().ok()).unwrap_or_else(|| panic!("{said:?}"));
    assert_ne!(file, 1, "not the dropped file's number");
    (s, file)
}

#[test]
fn reveal_names_a_written_file_and_nothing_else() {
    let (mut s, file) = with_a_written_file();
    s.input(&format!("!arm {file}")).unwrap();
    let actions = s.event(click("reveal")).unwrap();
    assert_eq!(actions[0], Action::Reveal { path: PathBuf::from("C:/fake/out/out.txt") });
    // A written file's number is for `reveal` alone: reading it back is `missing`, not the file.
    let actions = s.input(&format!("!read {file}")).unwrap();
    assert!(!actions.iter().any(|a| matches!(a, Action::Read { .. })), "{actions:?}");
    s.input("!arm 1").unwrap();
    assert_eq!(s.event(click("reveal")), Err(Fault::Reveal(FileId(1))), "a dropped file is not the plug-in's to reveal");
    let (mut s, _) = with_a_written_file();
    s.input("!arm 7").unwrap();
    assert_eq!(s.event(click("reveal")), Err(Fault::Reveal(FileId(7))));
}

#[test]
fn reveal_answers_a_persons_action_once() {
    // R1 of the second review: three typed messages made 192 reveals. Now a reveal outside an event is a fault.
    let (mut s, file) = with_a_written_file();
    assert_eq!(s.input(&format!("!reveal {file}")), Err(Fault::Reveal(FileId(file))), "typing is not asking for a window");
    // One click, one reveal; each click again is one more.
    let (mut s, file) = with_a_written_file();
    s.input(&format!("!arm {file}")).unwrap();
    for _ in 0..3 {
        let actions = s.event(click("reveal")).unwrap();
        assert_eq!(actions.iter().filter(|a| matches!(a, Action::Reveal { .. })).count(), 1);
    }
    // Two in answer to one click: the second is a fault.
    let (mut s, file) = with_a_written_file();
    s.input(&format!("!arm {file} 2")).unwrap();
    assert_eq!(s.event(click("reveal")), Err(Fault::Reveal(FileId(file))));
    assert_eq!(s.input("x"), Err(Fault::Stopped));
}

// R2 of the second review: compiling is bounded by the module's size and not started for a stopped plug-in.

#[test]
fn a_module_over_the_size_limit_is_not_compiled() {
    let size = echo_wasm().len();
    let bad = Session::open(&Engine::new(), manifest::check(&echo_manifest()).unwrap(), echo_wasm(), Limits { wasm_bytes: size - 1, ..small() }).err();
    assert_eq!(bad, Some(Fault::Load(LoadError::TooLarge(size))));
    assert!(Session::open(&Engine::new(), manifest::check(&echo_manifest()).unwrap(), echo_wasm(), Limits { wasm_bytes: size, ..small() }).is_ok());
    assert_eq!(Limits::default().wasm_bytes, 32 << 20);
}

#[test]
fn a_stopped_plug_in_is_not_compiled() {
    // Bytes that are not WebAssembly: compiled, they would be `Invalid`; with the `Stop` used first they are never
    // looked at.
    let stop = Stop::new();
    stop.stop();
    let bad = Session::open_with(&Engine::new(), manifest::check(&echo_manifest()).unwrap(), b"not a module", small(), stop).err();
    assert_eq!(bad, Some(Fault::Trap(Trap::Cancelled)));
}

// Long work: fuel comes in slices, so a long piece of work finishes; time and the program's `Stop` end a spin.

fn typed(actions: &[Action]) -> String {
    let tree = actions.iter().rev().find_map(|a| if let Action::Ui(t) = a { Some(t) } else { None }).expect("a tree");
    match &tree.find("typed").expect("the typed text").kind {
        ft_plugin_core::ui::Kind::Text { text, .. } => text.clone(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn work_longer_than_a_slice_of_fuel_finishes() {
    // Two million rounds of a few instructions each, in slices of a hundred thousand fuel units: dozens of slices,
    // each resumed where the last one ran out.
    let mut s = open(Limits { fuel_per_slice: 100_000, ..small() });
    let actions = s.input("!busy 2").unwrap_or_else(|f| panic!("{f:?}"));
    assert!(typed(&actions).starts_with("busy 2: "), "{actions:?}");
    assert!(s.is_open());
}

#[test]
fn a_spin_is_ended_by_the_time_limit() {
    // The limit holds for `open` too, which a debug build under a loaded machine (the gate runs tests in parallel)
    // sometimes took more than half a second over: so it is long enough for `open` to fit, and the spin still runs
    // into it. The spin lasts at least the limit (the time is counted from the start of the call) and ends within a
    // slice or so after it.
    let limit = std::time::Duration::from_secs(5);
    let limits = Limits { fuel_per_slice: 1_000_000, time_per_message: limit, ..small() };
    let mut s = open(limits);
    let t = std::time::Instant::now();
    assert_eq!(s.input("!spin"), Err(Fault::Trap(Trap::Time)));
    assert!(t.elapsed() >= limit, "ended by the limit, not before: {:?}", t.elapsed());
    assert!(t.elapsed() < limit + std::time::Duration::from_secs(20), "{:?}", t.elapsed());
    assert_eq!(s.input("x"), Err(Fault::Stopped));
}

#[test]
fn a_plug_in_runs_on_its_own_thread_and_the_program_stops_it_from_another() {
    fn send<T: Send>(_: &T) {}
    let stop = Stop::new();
    let (tx, rx) = std::sync::mpsc::channel();
    let plug_in_stop = stop.clone();
    let plug_in = std::thread::spawn(move || {
        let (mut s, _) = Session::open_with(&Engine::new(), manifest::check(&echo_manifest()).unwrap(), echo_wasm(), Limits { fuel_per_slice: 1_000_000, ..small() }, plug_in_stop).unwrap();
        send(&s);
        tx.send(()).unwrap();
        let spun = s.input("!spin");
        (spun, s.input("x"))
    });
    // The interface thread is free while the plug-in spins: it waits for the plug-in to start, goes on with its
    // own work, then closes the panel.
    rx.recv_timeout(std::time::Duration::from_secs(120)).expect("the plug-in opened");
    let mut frames = 0u32;
    let t = std::time::Instant::now();
    while t.elapsed() < std::time::Duration::from_millis(300) {
        frames += 1;
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(frames >= 10, "{frames}");
    assert!(!plug_in.is_finished(), "still spinning");
    let t = std::time::Instant::now();
    stop.stop();
    let (spun, after) = plug_in.join().unwrap();
    assert!(t.elapsed() < std::time::Duration::from_secs(20), "ended within a slice or so: {:?}", t.elapsed());
    assert_eq!(spun, Err(Fault::Trap(Trap::Cancelled)));
    assert_eq!(after, Err(Fault::Stopped));
}

// M4 and S3 need modules the echo plug-in cannot be. A module is written here from its sections; only what these
// two need is covered.

struct Module {
    types: Vec<Vec<u8>>,
    imports: Vec<u8>,
    import_count: u32,
    funcs: Vec<u32>,
    codes: Vec<Vec<u8>>,
    exports: Vec<u8>,
    export_count: u32,
    table: Option<u32>,
    start: Option<u32>,
}

fn leb(mut n: u32, out: &mut Vec<u8>) {
    loop {
        let b = (n & 0x7f) as u8;
        n >>= 7;
        if n == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

fn vec_u8(bytes: &[u8]) -> Vec<u8> {
    let mut v = Vec::new();
    leb(bytes.len() as u32, &mut v);
    v.extend_from_slice(bytes);
    v
}

fn section(id: u8, count: u32, body: &[u8], out: &mut Vec<u8>) {
    let mut payload = Vec::new();
    leb(count, &mut payload);
    payload.extend_from_slice(body);
    out.push(id);
    out.extend(vec_u8(&payload));
}

impl Module {
    fn new() -> Module {
        Module { types: Vec::new(), imports: Vec::new(), import_count: 0, funcs: Vec::new(), codes: Vec::new(), exports: Vec::new(), export_count: 0, table: None, start: None }
    }

    /// A function type: `params` and `results` as value type bytes (`0x7f` is i32).
    fn ty(&mut self, params: &[u8], results: &[u8]) -> u32 {
        let mut t = vec![0x60];
        leb(params.len() as u32, &mut t);
        t.extend_from_slice(params);
        leb(results.len() as u32, &mut t);
        t.extend_from_slice(results);
        self.types.push(t);
        (self.types.len() - 1) as u32
    }

    /// A function of type `ty` whose body is `code` (locals none; the `end` is added).
    fn func(&mut self, ty: u32, code: &[u8]) -> u32 {
        self.funcs.push(ty);
        let mut body = vec![0x00];
        body.extend_from_slice(code);
        body.push(0x0b);
        self.codes.push(vec_u8(&body));
        self.import_count + (self.funcs.len() - 1) as u32
    }

    fn export_func(&mut self, name: &str, index: u32) {
        self.exports.extend(vec_u8(name.as_bytes()));
        self.exports.push(0x00);
        leb(index, &mut self.exports);
        self.export_count += 1;
    }

    fn export_memory(&mut self, name: &str) {
        self.exports.extend(vec_u8(name.as_bytes()));
        self.exports.push(0x02);
        leb(0, &mut self.exports);
        self.export_count += 1;
    }

    fn bytes(&self) -> Vec<u8> {
        let mut out = vec![0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00];
        section(1, self.types.len() as u32, &self.types.concat(), &mut out);
        if self.import_count > 0 {
            section(2, self.import_count, &self.imports, &mut out);
        }
        let mut f = Vec::new();
        for t in &self.funcs {
            leb(*t, &mut f);
        }
        section(3, self.funcs.len() as u32, &f, &mut out);
        if let Some(initial) = self.table {
            let mut t = vec![0x70, 0x00];
            leb(initial, &mut t);
            section(4, 1, &t, &mut out);
        }
        section(5, 1, &[0x00, 0x01], &mut out);
        section(7, self.export_count, &self.exports, &mut out);
        if let Some(start) = self.start {
            let mut s = Vec::new();
            leb(start, &mut s);
            out.push(8);
            out.extend(vec_u8(&s));
        }
        section(10, self.codes.len() as u32, &self.codes.concat(), &mut out);
        out
    }
}

/// The four exports around `handle`: `ft_api` answers `api`, `ft_alloc` answers 1024.
fn plug_in(api: i32, handle: &[u8]) -> Module {
    let mut api_code = vec![0x41];
    leb_i32(api, &mut api_code);
    plug_in_with_api(&api_code, handle)
}

/// `ft_api` spins for ever (`loop br 0 end unreachable`).
const SPIN_API: &[u8] = &[0x03, 0x40, 0x0c, 0x00, 0x0b, 0x00];

/// The four exports, `ft_api`'s body being `api_code` (it must leave an i32).
fn plug_in_with_api(api_code: &[u8], handle: &[u8]) -> Module {
    let mut m = Module::new();
    let t_i32 = m.ty(&[], &[0x7f]);
    let t_i32_i32 = m.ty(&[0x7f], &[0x7f]);
    let t_i32_i32_none = m.ty(&[0x7f, 0x7f], &[]);
    let f_api = m.func(t_i32, api_code);
    let f_alloc = m.func(t_i32_i32, &[0x41, 0x80, 0x08]);
    let f_handle = m.func(t_i32_i32_none, handle);
    m.export_memory("memory");
    m.export_func("ft_api", f_api);
    m.export_func("ft_alloc", f_alloc);
    m.export_func("ft_handle", f_handle);
    m
}

fn leb_i32(n: i32, out: &mut Vec<u8>) {
    let mut n = n as i64;
    loop {
        let b = (n & 0x7f) as u8;
        n >>= 7;
        let done = (n == 0 && b & 0x40 == 0) || (n == -1 && b & 0x40 != 0);
        out.push(if done { b } else { b | 0x80 });
        if done {
            return;
        }
    }
}

#[test]
fn a_hand_written_module_is_a_plug_in_the_host_opens() {
    let m = plug_in(API as i32, &[]);
    let (s, actions) = Session::open(&Engine::new(), manifest::check(&echo_manifest()).unwrap(), &m.bytes(), small()).unwrap();
    assert!(actions.is_empty(), "it answers nothing");
    assert_eq!(s.memory_bytes(), 65_536);
}

#[test]
fn a_start_function_is_refused_before_it_runs() {
    // S3: a module whose start function would run before `ft_api` is checked; its `ft_api` says 2. The start
    // function never runs: the module is refused as invalid when it is read, before it is instantiated.
    let mut m = plug_in(2, &[]);
    let t_none = m.ty(&[], &[]);
    let f_start = m.func(t_none, &[]);
    m.start = Some(f_start);
    let bad = Session::open(&Engine::new(), manifest::check(&echo_manifest()).unwrap(), &m.bytes(), small()).err();
    assert!(matches!(bad, Some(Fault::Load(LoadError::Invalid(_)))), "{bad:?}");
    // The same module without the start function is refused for its API number, after nothing ran.
    m.start = None;
    let bad = Session::open(&Engine::new(), manifest::check(&echo_manifest()).unwrap(), &m.bytes(), small()).err();
    assert_eq!(bad, Some(Fault::Load(LoadError::Api(2))));
}

#[test]
fn a_table_cannot_grow_past_its_limit() {
    // M4: `ft_handle` grows the function table by forty million elements on every message (`table.grow` is
    // `0xfc 0x0f`), which the memory limit never saw; the table limit does, and with `trap_on_grow_failure` the
    // growth traps. Here the first message, `Open`, already does it.
    let mut m = plug_in(API as i32, &[0xd0, 0x70, 0x41, 0x80, 0xb4, 0x89, 0x13, 0xfc, 0x0f, 0x00, 0x1a]);
    m.table = Some(1);
    let bad = Session::open(&Engine::new(), manifest::check(&echo_manifest()).unwrap(), &m.bytes(), Limits { memory_bytes: 64 << 10, ..Limits::default() }).err();
    assert_eq!(bad, Some(Fault::Trap(Trap::Memory)));
    // A thousand elements a message: fuel is set again for every call, the table limit holds across calls.
    let mut m = plug_in(API as i32, &[0xd0, 0x70, 0x41, 0xe8, 0x07, 0xfc, 0x0f, 0x00, 0x1a]);
    m.table = Some(1);
    let (mut s, _) = Session::open(&Engine::new(), manifest::check(&echo_manifest()).unwrap(), &m.bytes(), Limits { table_elements: 2_500, ..Limits::default() }).unwrap();
    assert_eq!(s.input("x"), Ok(vec![]), "2,001 elements");
    assert_eq!(s.input("y"), Err(Fault::Trap(Trap::Memory)), "3,001 would pass 2,500");
    // A table declared past the limit is refused at load, before anything runs.
    let mut m = plug_in(API as i32, &[]);
    m.table = Some(40_000_000);
    let bad = Session::open(&Engine::new(), manifest::check(&echo_manifest()).unwrap(), &m.bytes(), Limits::default()).err();
    assert!(matches!(bad, Some(Fault::Load(LoadError::Link(_)))), "{bad:?}");
}

// Cancelled while starting: `open` is one program call, `ft_api` and `Open` under one watch, and a stop or the time
// running out in it is a trap like in any later call.

#[test]
fn a_plug_in_stopped_before_it_starts_is_cancelled_not_a_load_error() {
    let stop = Stop::new();
    stop.stop();
    let bad = Session::open_with(&Engine::new(), manifest::check(&echo_manifest()).unwrap(), echo_wasm(), small(), stop).err();
    assert_eq!(bad, Some(Fault::Trap(Trap::Cancelled)));
}

#[test]
fn a_plug_in_stopped_while_its_ft_api_spins_is_cancelled() {
    let m = plug_in_with_api(SPIN_API, &[]);
    let stop = Stop::new();
    let starting = stop.clone();
    let opening = std::thread::spawn(move || {
        Session::open_with(&Engine::new(), manifest::check(&echo_manifest()).unwrap(), &m.bytes(), Limits { fuel_per_slice: 100_000, ..small() }, starting).err()
    });
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(!opening.is_finished(), "still in ft_api");
    let t = std::time::Instant::now();
    stop.stop();
    assert_eq!(opening.join().unwrap(), Some(Fault::Trap(Trap::Cancelled)));
    assert!(t.elapsed() < std::time::Duration::from_secs(20), "{:?}", t.elapsed());
}

#[test]
fn a_spin_in_ft_api_or_in_open_runs_into_the_time_limit() {
    let limits = Limits { fuel_per_slice: 100_000, time_per_message: std::time::Duration::from_millis(300), ..small() };
    let in_api = plug_in_with_api(SPIN_API, &[]);
    let bad = Session::open(&Engine::new(), manifest::check(&echo_manifest()).unwrap(), &in_api.bytes(), limits).err();
    assert_eq!(bad, Some(Fault::Trap(Trap::Time)));
    // `ft_handle` spinning on `Open` (`loop br 0 end`).
    let in_open = plug_in(API as i32, &[0x03, 0x40, 0x0c, 0x00, 0x0b]);
    let bad = Session::open(&Engine::new(), manifest::check(&echo_manifest()).unwrap(), &in_open.bytes(), limits).err();
    assert_eq!(bad, Some(Fault::Trap(Trap::Time)));
}
