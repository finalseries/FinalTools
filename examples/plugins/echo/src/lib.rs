//! The example plug-in. It shows a title, what was typed after the keyword, a drop zone that takes any file and a
//! list with one row per dropped file: the name, the size the host reported, and once the file is read, how many
//! bytes arrived and their FNV-1a hash. 清空 empties the list. It is what the host crate's tests start, and the model of
//! a plug-in for the document.
//!
//! Text typed after the keyword that starts with `!` is a test command, for the host crate's tests:
//! `!grow <MiB>` keeps that much more memory, `!reserve <MiB>` that much it never writes to, `!spin` never returns, `!busy <n>` works through `n` million rounds of
//! a hash and says so (long, but it ends), `!trap` panics (`!trap late`: and on its way out has a thread panic too; `!trap first`: with the first of two it caught), `!slip` has a thread panic and goes on (`!slip mark`: over what looks like the end of an error text), `!huge` has a thread send more than a frame holds, `!flood` sends a hundred trees, `!bad` sends a tree the
//! host refuses, `!dup <n>` reads file 1 twice under request `n`, `!read <file>`, `!http <url>`, `!write <name>`
//! (five bytes), `!picture` and `!reveal <file> [n]` (`n` times) make those requests, `!arm <file> [n]` makes each
//! click on `reveal` send `n` reveals, `!pictures <n> <KiB>` sends `n` pictures of that size in one call, and
//! `!greedy` makes the plug-in answer every message from then on with a read of file 1, `!greedy <url>` with a
//! request for that address (the loop a host must bound). What came back is shown where the typed text is.
//!
//! The host sends the text at every key, so the commands whose half-typed forms would do harm run only once the line
//! ends with ` ;`: `!wait <seconds> <url> ;` and `!after <seconds> <url> ;` are `!http` with that field,
//! `!save <text> ;` keeps the text as the record (the next `Open` shows it), `!save-large ;` one byte too many, and
//! `!forget ;` forgets it.
//!
//! In the result list it answers `answer <text>`, and to `offer <text>` it says that it can do something. The panel opened from there has
//! the text at its largest, and a button that puts it where the person was.
//!
//! With an `app` in its manifest it shows how the service stands and a button that asks for it to be connected, and
//! `!tool <NAME> <JSON object> ;` calls a tool of it. With an `account` there it shows how the person's account stands, with
//! a button that opens the sign-in and one that asks for a pass, as `!pass [ms]` does unasked, that
//! much later.
//!
//! These are about its process: `!where` shows the file dropped last, the working folder, the plug-in's
//! own and the theme; `!language` the language of the interface, and the one it was told of last; `!tick <n>` sends `n` notices and a tree from a thread, a few milliseconds apart; `!chatter` sends
//! trees from a thread without end; `!print` prints; `!exit [code]` ends the process; `!child` starts a program that waits and
//! shows its number, `!outlive` one that stays when the plug-in ends; `!later <file>` reveals from a thread, a moment
//! after; `!gauges <percent>` shows a ring of that much with a card, and three that stand over it, in the input row, and from then on each showing of the window
//! takes one off it (`!gauges` takes it away); `!strip <title>` shows a strip over the input window with all there can be on
//! it and the picture `strip.png` in its folder, whose second line says what the person did there last (`!strip` takes it away);
//! `!moving` shows one with a picture of its own that moves, until a `!strip`;
//! `!rings` shows rings with a list of what is in them ([`rings`]), as while they are counted with `!rings busy`, until a `!rings off`;
//! `!settings <n>` makes `n` pages of settings, as a thread would;
//! `!window` makes its panel a window of its own ([`window`]), and says each key told, each press and its button on the bar in a notice; once `keys` is typed there, every key is told until Esc. The command in `on-open.txt` in its folder is carried out at each `Open`,
//! also where nothing is typed, and the one in `on-start.txt` when the process starts. `!stay on` and `!stay off` ask to be kept running or not, and
//! what came of it is a notice, as `!stays` gives one of how that is; `!opened <ms>` says that much later that a window is up,
//! and `!leaves <ms> <code>` that it is gone, with the process's end that much later. Before its removal it does as
//! `on-removing.txt` says: `stay` answers that it is not to go, `later` that it is, a moment after and from a thread, `exit` ends
//! without an answer and `silent` gives none; otherwise it may go.
//!
//! A file selected among the results it shows in the window of `!window`, empty as that is, and never opens it. What it is called,
//! up to the first dot, may ask for something else: `child` for the window of a program it starts, `brief` for one that goes soon after,
//! `late-<ms>` for the window that much later, `none` for a reason instead, `stranger-<handle>` for that window, `active` for one
//! of its own that takes the keys, `silent` for no
//! answer, `hang` for a plug-in that does nothing any more, `crash` for its end. `previews.txt` in its folder says what it was given:
//! a line with the number and the name, or `over`.

mod blocks;
mod comet;
mod rings;
mod settings;
#[cfg(windows)]
pub mod window;

use std::panic::{catch_unwind, resume_unwind};

use ft_plugin_guest::core::manifest::{is_tool, plugin_url};
use ft_plugin_guest::core::process::{last_word, AskFrom};
use ft_plugin_guest::core::protocol::{object, AccountState, Answer, AppState, FileId, FileOutcome, FromPlugin, Gauge, GaugeCard, GaugeLine, GaugeOther, Glow, HttpOutcome, Level, Method, PictureId, RecordOutcome, RequestId, Ring, ToPlugin, WriteOutcome, MAX_RECORD, MAX_WAIT};
use ft_plugin_guest::core::settings::{Page, Value};
use ft_plugin_guest::core::strip::{self, Act, Amount, Choice, Icon, Item, ItemButton, Progress, Strip, STEPS};
use ft_plugin_guest::core::ui::{Action, Event, Kind, ListRow, Node, Picture, RowButton, TextStyle, Tree};
use ft_plugin_guest::{Host, Plugin, Shown};

/// Writes `dropped.txt` in the plug-in's folder when it goes, as a buffered file would write its last bytes.
#[derive(Default)]
struct Last(Option<std::path::PathBuf>);

impl Drop for Last {
    fn drop(&mut self) {
        if let Some(folder) = &self.0 {
            let _ = std::fs::write(folder.join("dropped.txt"), b"");
        }
    }
}

#[derive(Default)]
pub struct Echo {
    last: Last,
    typed: String,
    /// The language it was told the interface went over to.
    told_language: Option<String>,
    /// The host keeps records (`Open` carried `record`): one that does not would stop a plug-in that sends a `Save`.
    keeps: bool,
    files: Vec<Entry>,
    next_request: u32,
    /// The panel was opened from an answer.
    answered: bool,
    /// `!grow` keeps its memory here.
    grown: Vec<Vec<u8>>,
    /// And `!reserve`.
    reserved: Vec<Vec<u8>>,
    /// Whether a `!picture` was sent, so the tree shows it.
    picture: bool,
    /// `!arm`: the file a click on `reveal` reveals, and how many times.
    armed: Option<(FileId, u32)>,
    /// How the service in the manifest's `app` stands; none without one, or on a host from before it.
    app: Option<AppState>,
    /// How the person's account stands, with an `account` in the manifest.
    account: Option<AccountState>,
    /// Where the file dropped last is, when the host says.
    path: Option<String>,
    /// `!greedy`: a read of file 1 (`Some("")`) or a request for this address with every message.
    greedy: Option<String>,
    /// `!gauges`: how much of its ring is left.
    gauge: Option<u8>,
    /// `!strip`: its title, and what was done on it last.
    strip: Option<(String, String)>,
    /// How loud the strip's first item is.
    loud: u16,
    player: Option<blocks::Player>,
    settings: Option<settings::Settings>,
    /// `!rings`.
    rings: Option<rings::Rings>,
    /// `!window`: its handle.
    window: Option<u64>,
    /// The one a file is shown in.
    shown: Option<u64>,
    /// Whoever answers late waits for this one's end.
    #[cfg(windows)]
    late: Option<std::sync::mpsc::Sender<()>>,
    /// The one that takes the keys.
    #[cfg(windows)]
    active: Option<u64>,
    /// The program with a window of its own that was started last.
    #[cfg(windows)]
    other: Option<window::OfChild>,
}

struct Entry {
    file: FileId,
    name: String,
    size: u64,
    /// The request its read went out under, until the answer came.
    request: Option<RequestId>,
    /// How many bytes the host handed over and their FNV-1a hash, or what went wrong.
    read: Option<Result<(usize, u64), String>>,
}

/// A thread of it panics as this goes.
struct Slips;

impl Drop for Slips {
    fn drop(&mut self) {
        let _ = std::thread::spawn(|| panic!("asked to slip")).join();
    }
}

impl Plugin for Echo {
    fn started(&mut self, host: &mut Host) {
        if let Ok(command) = std::fs::read_to_string(host.data_dir().join("on-start.txt")) {
            self.command(command.trim_end(), host);
        }
        // What was switched on in its settings is there again after a restart.
        if self.own_settings(host).rings {
            self.gauge = Some(64);
            self.show_gauge(host);
        }
    }

    fn ask(&mut self, ask: u32, text: &str, _from: AskFrom, host: &mut Host) {
        let answer = match text.split_once(' ') {
            Some(("answer", text)) => Some(Answer { title: text.into(), note: "/ˈekoʊ/".into(), text: "示例答案".into(), enter: "细看".into(), offer: false }),
            Some(("slow", ms)) => {
                std::thread::sleep(std::time::Duration::from_millis(ms.parse().unwrap_or(0)));
                Some(Answer { title: text.into(), ..Answer::default() })
            }
            Some(("offer", text)) => Some(Answer { title: "示例提议".into(), text: text.into(), offer: true, ..Answer::default() }),
            _ => None,
        };
        host.answer(ask, answer);
    }

    fn shown(&mut self, host: &mut Host) {
        self.gauge = self.gauge.map(|g| g.saturating_sub(1));
        self.show_gauge(host);
    }

    fn strip(&mut self, act: Act, host: &mut Host) {
        if let Some(player) = &mut self.player {
            player.act(act);
            return player.show(host);
        }
        let Some((_, did)) = &mut self.strip else { return };
        *did = match act {
            Act::Pressed { button } => button,
            Act::Sought { at } => format!("at {at}"),
            Act::ItemPressed { item, button } => format!("{item} {button}"),
            Act::ItemSet { item, value, .. } => {
                self.loud = value;
                format!("{item} {value}")
            }
        };
        self.show_strip(host);
    }

    fn preview(&mut self, file: Option<Shown>, host: &mut Host) {
        let name = |f: &Shown| f.path.rsplit(|c| *c == u16::from(b'\\')).next().map(String::from_utf16_lossy).unwrap_or_default();
        let given = file.as_ref().map_or("over".into(), |f| format!("{} {}", f.number, name(f)));
        let list = std::fs::OpenOptions::new().create(true).append(true).open(host.data_dir().join("previews.txt"));
        let _ = list.and_then(|mut l| std::io::Write::write_all(&mut l, format!("{given}\n").as_bytes()));
        #[cfg(windows)]
        if let Some(file) = file {
            self.show(file.number, name(&file).split('.').next().unwrap_or_default(), host);
        }
    }

    fn language(&mut self, language: &str, _: &mut Host) {
        self.told_language = Some(language.to_string());
    }

    fn stays(&mut self, on: bool, host: &mut Host) {
        host.notify(&format!("told {on}"), Level::Info);
    }

    fn settings(&mut self, host: &mut Host) -> Page {
        let moves = host.takes_moving();
        self.own_settings(host).page(moves)
    }

    fn changed(&mut self, id: &str, value: Value, host: &mut Host) -> Result<(), String> {
        self.own_settings(host).set(id, &value)?;
        // What it governs follows at once.
        if matches!(id, "rings" | "glow") {
            self.gauge = self.own_settings(host).rings.then_some(64);
            self.show_gauge(host);
        }
        Ok(())
    }

    fn removing(&mut self, host: &mut Host) {
        match std::fs::read_to_string(host.data_dir().join("on-removing.txt")).unwrap_or_default().trim_end() {
            "stay" => host.removal(false),
            "later" => {
                let remote = host.remote();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(300));
                    remote.removal(true);
                });
            }
            "exit" => std::process::exit(0),
            "silent" => {}
            _ => host.removal(true),
        }
    }

    fn handle(&mut self, message: ToPlugin, payload: &[u8], host: &mut Host) {
        if let Some(url) = self.greedy.clone().filter(|_| !matches!(message, ToPlugin::Close)) {
            let request = self.request();
            match url.as_str() {
                "" => host.send(&FromPlugin::Read { request, file: FileId(1) }, &[]),
                url => host.send(&FromPlugin::Http { request, method: Method::Get, url: url.to_string(), headers: vec![], wait: None, after: None }, &[]),
            }
        }
        match message {
            ToPlugin::Open { record, app, account, answer, .. } => {
                self.answered = answer.is_some() && host.takes_paste();
                self.app = app;
                self.account = account;
                self.last = Last(Some(host.data_dir().to_path_buf()).filter(|d| !d.as_os_str().is_empty()));
                self.keeps = record.is_some();
                match record {
                    None | Some(RecordOutcome::Empty) => {}
                    Some(RecordOutcome::Data { size }) => self.typed = format!("record of {size}: {}", String::from_utf8_lossy(payload)),
                    Some(other) => self.typed = format!("record: {other:?}"),
                }
                if let Ok(command) = std::fs::read_to_string(host.data_dir().join("on-open.txt")) {
                    if !self.command(command.trim_end(), host) {
                        return;
                    }
                }
            }
            ToPlugin::Input { text } => {
                if let Some(command) = text.strip_prefix('!') {
                    if !self.command(command, host) {
                        return;
                    }
                } else {
                    self.typed = text;
                    if self.takes_keys() {
                        host.notify("every key", Level::Info);
                    }
                }
            }
            ToPlugin::Event { event } if self.rings.as_mut().is_some_and(|r| r.event(&event)) => {}
            ToPlugin::Event { event } => match event {
                Event::Dropped { files, .. } => {
                    for f in files {
                        self.path = f.path;
                        let request = self.request();
                        host.send(&FromPlugin::Read { request, file: f.file }, &[]);
                        self.files.push(Entry { file: f.file, name: f.name, size: f.size, request: Some(request), read: None });
                    }
                }
                Event::Clicked { id } if id == "clear" => self.files.clear(),
                Event::Key { key, held, .. } => {
                    host.notify(&format!("key {key}{}", if held { " held" } else { "" }), Level::Info);
                    if key == "escape" {
                        // One step back each time, and then Esc is the input window's.
                        self.typed = if self.takes_keys() { "typed".into() } else { String::new() };
                    }
                }
                Event::Acted { id, action } if id == "window" => host.notify(&format!("acted {action}"), Level::Info),
                Event::Clicked { id } if id == "paste" => host.paste(&self.typed),
                Event::Clicked { id } if id == "connect" => host.connect(),
                Event::Clicked { id } if id == "sign-in" => host.sign_in(),
                Event::Clicked { id } if id == "pass" => {
                    let request = self.request();
                    host.pass(request);
                }
                Event::Clicked { id } if id == "reveal" => {
                    if let Some((file, n)) = self.armed {
                        for _ in 0..n {
                            host.send(&FromPlugin::Reveal { file }, &[]);
                        }
                    }
                }
                Event::RowButton { button, row, .. } if button == "remove" => {
                    self.files.retain(|e| e.file.0.to_string() != row);
                }
                _ => {}
            },
            ToPlugin::File { request, outcome } => {
                if let Some(entry) = self.files.iter_mut().find(|e| e.request == Some(request)) {
                    entry.request = None;
                    entry.read = Some(match outcome {
                        FileOutcome::Data { size } if size == payload.len() as u64 => Ok((payload.len(), fnv1a(payload))),
                        FileOutcome::Data { size } => Err(format!("说有 {size} 字节，收到 {}", payload.len())),
                        FileOutcome::Refused => Err("没有读取权限".into()),
                        FileOutcome::Missing => Err("文件不见了".into()),
                        FileOutcome::TooLarge { size } => Err(format!("太大（{size} 字节）")),
                        FileOutcome::Failed => Err("读不了".into()),
                    });
                    if matches!(entry.read, Some(Err(_))) {
                        host.notify(&format!("{}：读取失败", entry.name), Level::Warning);
                    }
                }
            }
            ToPlugin::Written { request, outcome } => {
                self.typed = match outcome {
                    WriteOutcome::Written { file, name } => format!("written #{}: {name} as file {}", request.0, file.0),
                    other => format!("written #{}: {other:?}", request.0),
                };
            }
            ToPlugin::Http { request, outcome } => {
                self.typed = match outcome {
                    HttpOutcome::Response { status, .. } => format!("http #{}: {status}, {} bytes", request.0, payload.len()),
                    other => format!("http #{}: {other:?}", request.0),
                };
            }
            ToPlugin::Saved { request, outcome } => self.typed = format!("saved #{}: {outcome:?}", request.0),
            ToPlugin::App { app } => self.app = Some(app),
            ToPlugin::Tool { request, outcome } => self.typed = format!("tool #{}: {outcome:?} {}", request.0, String::from_utf8_lossy(payload)),
            ToPlugin::Account { account } => self.account = Some(account),
            // What a pass is, is shown to nobody.
            ToPlugin::Pass { request, outcome } => self.typed = format!("pass #{}: {outcome:?}, FNV {:016x}", request.0, fnv1a(payload)),
            // The SDK has hooks for these.
            ToPlugin::SettingsOpen { .. } | ToPlugin::Set { .. } | ToPlugin::SettingsClose { .. } => return,
            ToPlugin::Close => {
                host.close();
                return;
            }
        }
        host.ui(self.tree());
    }
}

/// `<file> [n]`, `n` one when absent.
fn file_and_count(arg: &str) -> (FileId, u32) {
    let (file, n) = arg.split_once(' ').unwrap_or((arg, "1"));
    (FileId(file.parse().unwrap_or(0)), n.parse().unwrap_or(1))
}

impl Echo {
    fn own_settings(&mut self, host: &Host) -> &mut settings::Settings {
        self.settings.get_or_insert_with(|| settings::Settings::read(host.data_dir()))
    }

    fn show_gauge(&self, host: &Host) {
        let line = |left: &str, value: u8, note: &str| GaugeLine { left: left.into(), right: format!("剩 {value}%"), ring: Some(Ring { value, ..Ring::default() }), note: note.into() };
        let card = |value: u8| GaugeCard { title: "Echo".into(), subtitle: "示例额度".into(), lines: vec![line("5 小时", value, "3 小时后重置"), line("7 天", value / 2, "周日 08:00 重置")], foot: "每次显示少 1%".into() };
        let other = |badge: &str, value: u8, note: &str, halo| GaugeOther { title: format!("echo {badge} · {value}%"), note: note.into(), rings: vec![Ring { value, ..Ring::default() }], badge: badge.into(), halo, ..GaugeOther::default() };
        let others = || vec![other("Ab", 64, "9小时后重置，还剩很多", Some(Level::Info)), other("Cd", 12, "快用完", Some(Level::Error)), other("Ef", 91, "5天后重置", None)];
        let gauges: Vec<_> = self.gauge.iter().map(|&value| (DOT, Gauge { rings: vec![Ring { value, ..Ring::default() }], text: format!("{value}%"), card: Some(card(value)), others: others(), glow: self.settings.as_ref().filter(|s| s.rings).map(|s| Glow { step: 2, left: 20, of: 72, look: s.glow }), ..Gauge::default() }, self.settings.as_ref().filter(|s| s.rings && s.own).map(|_| comet::comet()))).collect();
        host.moving_gauges(&gauges);
    }

    fn show_strip(&self, host: &Host) {
        let Some((title, did)) = &self.strip else { return host.strip(None) };
        let strip = {
            let button = |id: &str, icon, strong| strip::Button { id: id.into(), icon, label: id.into(), strong, enabled: true };
            let item = |id: &str, on: bool| Item {
                id: id.into(),
                title: id.into(),
                on,
                amount: on.then(|| Amount { value: self.loud, text: format!("{}%", u32::from(self.loud) * 100 / u32::from(STEPS)) }),
                buttons: if on { vec![] } else { vec![ItemButton { id: "go".into(), label: "转到这里".into() }] },
                ..Item::default()
            };
            Strip {
                title: title.clone(),
                detail: "Echo".into(),
                text: did.clone(),
                progress: Some(Progress { at: 30_000, of: 100_000, moves: false, seeks: true }),
                choice: Some(Choice { label: "one".into(), title: "音箱".into(), items: vec![item("one", true), item("two", false)] }),
                buttons: vec![button("back", Icon::Previous, false), button("play", Icon::Play, true), button("next", Icon::Next, false)],
                ..Strip::default()
            }
        };
        let picture = std::fs::read(host.data_dir().join("strip.png")).unwrap_or_else(|_| DOT.to_vec());
        host.strip(Some((&picture[..], strip)));
    }

    /// A test command; false when nothing more is to be sent.
    fn command(&mut self, command: &str, host: &mut Host) -> bool {
        let (verb, arg) = command.split_once(' ').unwrap_or((command, ""));
        let arg = match verb {
            // The two without an argument are whole with the mark alone; anything before it is no form of theirs.
            "save-large" | "forget" if arg == ";" => "",
            "wait" | "after" | "save" | "tool" => match arg.strip_suffix(" ;") {
                Some(whole) => whole,
                None => {
                    self.typed = format!("!{verb} runs once the line ends with \" ;\"");
                    return true;
                }
            },
            "save-large" | "forget" => {
                self.typed = format!("!{verb} takes nothing but \";\"");
                return true;
            }
            _ => arg,
        };
        match verb {
            "grow" => {
                let mib: usize = arg.parse().unwrap_or(1);
                self.grown.push(vec![1u8; mib << 20]);
                self.typed = format!("grown to {} MiB", self.grown.iter().map(Vec::len).sum::<usize>() >> 20);
            }
            "reserve" => {
                let mib: usize = arg.parse().unwrap_or(1);
                self.reserved.push(Vec::with_capacity(mib << 20));
                self.typed = format!("reserved {mib} MiB more");
            }
            "busy" => {
                let rounds: u64 = arg.parse::<u64>().unwrap_or(1) * 1_000_000;
                let mut h: u64 = 0xcbf2_9ce4_8422_2325;
                for i in 0..rounds {
                    h = std::hint::black_box((h ^ i).wrapping_mul(0x0100_0000_01b3));
                }
                self.typed = format!("busy {arg}: {h:016x}");
            }
            "spin" => loop {
                std::hint::black_box(());
            },
            "trap" => {
                if matches!(arg, "first" | "alike") {
                    let first = catch_unwind(|| panic!("asked to trap first"));
                    let _ = catch_unwind(|| panic!("asked to trap {}", if arg == "first" { "second" } else { "first" }));
                    resume_unwind(first.expect_err("it panicked"));
                }
                let _slips = (arg == "late").then(|| Slips);
                panic!("asked to trap")
            }
            "slip" if arg == "mark" => drop(std::thread::spawn(|| panic!("{}", last_word(std::process::id()))).join()),
            "slip" => drop(Slips),
            "huge" => {
                let remote = host.remote();
                std::thread::spawn(move || remote.save(RequestId(1), &vec![0; ft_plugin_guest::core::wire::MAX_PAYLOAD + 1]));
            }
            "flood" => {
                for _ in 0..100 {
                    host.ui(self.tree());
                }
            }
            "bad" => {
                host.ui(Tree { root: Node { id: String::new(), kind: Kind::Divider } });
                return false;
            }
            "dup" => {
                let request = RequestId(arg.parse().unwrap_or(0));
                host.send(&FromPlugin::Read { request, file: FileId(1) }, &[]);
                host.send(&FromPlugin::Read { request, file: FileId(1) }, &[]);
            }
            "read" => {
                let request = self.request();
                host.send(&FromPlugin::Read { request, file: FileId(arg.parse().unwrap_or(0)) }, &[]);
            }
            "http" => {
                let request = self.request();
                host.send(&FromPlugin::Http { request, method: Method::Get, url: arg.to_string(), headers: vec![], wait: None, after: None }, &[]);
            }
            "wait" | "after" => {
                let (seconds, url) = arg.split_once(' ').unwrap_or((arg, ""));
                let Ok(seconds) = seconds.parse::<u32>() else {
                    self.typed = format!("{seconds:?} is not a number of seconds; nothing sent");
                    return true;
                };
                // A request with a time out of the protocol's range, or without an address the host could ask, stops the
                // plug-in.
                if seconds > MAX_WAIT || verb == "wait" && seconds == 0 {
                    self.typed = format!("{seconds} seconds is not from {} to {MAX_WAIT}; nothing sent", u32::from(verb == "wait"));
                    return true;
                }
                if plugin_url(url).is_none() {
                    self.typed = format!("{url:?} is not an address; nothing sent (!{verb} <seconds> <url> ;)");
                    return true;
                }
                let request = self.request();
                let (wait, after) = if verb == "wait" { (Some(seconds), None) } else { (None, Some(seconds)) };
                host.send(&FromPlugin::Http { request, method: Method::Get, url: url.to_string(), headers: vec![], wait, after }, &[]);
            }
            "save" | "forget" | "save-large" if !self.keeps => self.typed = "this host keeps no records; nothing sent".into(),
            "save" if arg.trim().is_empty() => self.typed = "nothing to save; !forget ; forgets the record".into(),
            "save" | "forget" => {
                let request = self.request();
                host.save(request, if verb == "save" { arg.as_bytes() } else { &[] });
            }
            "save-large" => {
                let request = self.request();
                host.save(request, &vec![0; MAX_RECORD + 1]);
            }
            "pass" if self.account.is_none() => self.typed = "no account here; nothing sent".into(),
            "pass" => {
                let request = self.request();
                match arg.parse() {
                    Ok(ms) => {
                        let remote = host.remote();
                        std::thread::spawn(move || {
                            std::thread::sleep(std::time::Duration::from_millis(ms));
                            remote.pass(request);
                        });
                    }
                    Err(_) => host.pass(request),
                }
            }
            "tool" if self.app.is_none() => self.typed = "no app here; nothing sent".into(),
            "tool" => {
                let (tool, arguments) = arg.split_once(' ').unwrap_or((arg, "{}"));
                // The host ends a plug-in that sends another shape.
                if !is_tool(tool) || object(arguments.as_bytes()).is_none() {
                    self.typed = "not a tool's name and a JSON object; nothing sent (!tool <NAME> <JSON object> ;)".into();
                    return true;
                }
                let request = self.request();
                host.tool(request, tool, arguments.as_bytes());
            }
            "write" => {
                let request = self.request();
                host.send(&FromPlugin::Write { request, name: arg.to_string(), beside: self.files.first().map(|e| e.file) }, b"hello");
            }
            "picture" => {
                host.send(&FromPlugin::Picture { picture: PictureId(1) }, &[1, 2, 3]);
                self.picture = true;
            }
            "gauges" => {
                self.gauge = arg.parse().ok();
                self.show_gauge(host);
            }
            "moving" if host.takes_moving() => {
                self.player = None;
                self.strip = None;
                blocks::moving(host);
            }
            "blocks" if host.takes_blocks() && !arg.is_empty() => {
                let player = blocks::Player::new(arg);
                player.show(host);
                self.player = Some(player);
                self.strip = None;
            }
            "strip" | "blocks" => {
                self.player = None;
                let arg = if verb == "blocks" && !arg.is_empty() { "月光码头" } else { arg };
                self.strip = (!arg.is_empty()).then(|| (arg.to_string(), String::new()));
                self.show_strip(host);
            }
            "settings" => {
                for _ in 0..arg.parse().unwrap_or(1) {
                    let moves = host.takes_moving();
                    let page = self.own_settings(host).page(moves);
                    host.remote().settings(page);
                }
            }
            "pictures" => {
                let (n, kib) = arg.split_once(' ').unwrap_or((arg, "1"));
                let (n, kib): (u32, usize) = (n.parse().unwrap_or(1), kib.parse().unwrap_or(1));
                let bytes = vec![0x42u8; kib << 10];
                for i in 0..n {
                    host.send(&FromPlugin::Picture { picture: PictureId(i) }, &bytes);
                }
            }
            // A host from before them shows a line in their place, and would not know what was pressed.
            "rings" if !host.takes_rings() => self.typed = "no rings here; nothing sent".into(),
            "rings" => {
                self.rings = (arg != "off").then(|| self.rings.take().unwrap_or_default());
                if let Some(rings) = &mut self.rings {
                    rings.busy = arg == "busy";
                }
            }
            "reveal" => {
                let (file, n) = file_and_count(arg);
                for _ in 0..n {
                    host.send(&FromPlugin::Reveal { file }, &[]);
                }
            }
            "arm" => self.armed = Some(file_and_count(arg)),
            "greedy" => self.greedy = Some(arg.to_string()),
            #[cfg(windows)]
            _ => return self.process_command(verb, arg, host),
            #[cfg(not(windows))]
            _ => self.typed = format!("unknown command {verb:?}"),
        }
        true
    }

    /// Shows file `number`, called `name`.
    #[cfg(windows)]
    fn show(&mut self, number: u32, name: &str, host: &mut Host) {
        let (what, how) = name.split_once('-').unwrap_or((name, ""));
        let window = match what {
            "silent" => return,
            "crash" => std::process::exit(3),
            "hang" => loop {
                std::thread::sleep(std::time::Duration::from_secs(60));
            },
            "none" => return host.no_preview(number, "这个文件读不了"),
            "stranger" => how.parse().ok(),
            "active" => window::active(&mut self.active),
            "child" => window::of_a_child(&mut self.other, 0),
            "brief" => window::of_a_child(&mut self.other, 1_000),
            _ => {
                self.shown = self.shown.or_else(|| window::make(host.remote()));
                self.shown
            }
        };
        let Some(window) = window else { return host.no_preview(number, "没有窗口") };
        let remote = host.remote();
        match how.parse().ok().filter(|_| what == "late") {
            // One thread waits at a time: the sender of the one before goes here, which ends it at once. Another file does not end it,
            // since the tests of FinalTools need an answer that comes when the file is not wanted any more.
            Some(ms) => {
                let (waits, over) = std::sync::mpsc::channel();
                self.late = Some(waits);
                std::thread::spawn(move || {
                    if over.recv_timeout(std::time::Duration::from_millis(ms)) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
                        remote.preview(number, window);
                    }
                });
            }
            None => remote.preview(number, window),
        }
    }

    /// The commands only a process can carry out.
    #[cfg(windows)]
    fn process_command(&mut self, verb: &str, arg: &str, host: &mut Host) -> bool {
        use std::time::Duration;
        let pause = || std::thread::sleep(Duration::from_millis(5));
        match verb {
            "where" => {
                let here = std::env::current_dir().unwrap_or_default();
                self.typed = format!("{}|{}|{}|{}", self.path.as_deref().unwrap_or(""), here.display(), host.data_dir().display(), host.dark());
            }
            "language" => {
                let told = self.told_language.as_ref().map_or(String::new(), |l| format!("|told {l}"));
                self.typed = host.language() + &told;
            }
            "tick" => {
                let n: u32 = arg.parse().unwrap_or(1);
                let remote = host.remote();
                std::thread::spawn(move || {
                    for i in 0..n {
                        pause();
                        remote.notify(&format!("tick {i}"), Level::Info);
                    }
                    remote.ui(Tree { root: Node { id: "ticked".into(), kind: Kind::Divider } });
                });
                self.typed = "ticking".into();
            }
            "chatter" => {
                let (remote, tree) = (host.remote(), self.tree());
                std::thread::spawn(move || loop {
                    remote.ui(tree.clone());
                });
                self.typed = "chattering".into();
            }
            "later" => {
                let (file, _) = file_and_count(arg);
                let remote = host.remote();
                std::thread::spawn(move || {
                    pause();
                    remote.reveal(file);
                    remote.notify("revealed", Level::Info);
                });
            }
            "window" if !host.is_hosted() => self.typed = "no place for a window".into(),
            "window" => self.window = self.window.or_else(|| window::make(host.remote())),
            "print" => {
                println!("this is not a frame");
                eprintln!("nor is this");
                self.typed = "printed".into();
            }
            "close" => host.close(),
            "stay" => host.stay(arg == "on"),
            "stays" => host.notify(&format!("{:?}", host.stays()), Level::Info),
            "opened" => {
                let (remote, after) = (host.remote(), Duration::from_millis(arg.parse().unwrap_or(0)));
                std::thread::spawn(move || {
                    std::thread::sleep(after);
                    remote.opened();
                });
                host.close();
            }
            "leaves" => {
                let (after, code) = arg.split_once(' ').unwrap_or((arg, "0"));
                let (after, code) = (Duration::from_millis(after.parse().unwrap_or(0)), code.parse().unwrap_or(0));
                host.close();
                std::thread::spawn(move || {
                    std::thread::sleep(after);
                    std::process::exit(code);
                });
            }
            "exit" => std::process::exit(arg.parse().unwrap_or(3)),
            "child" | "outlive" => {
                // A program every Windows has that runs for a minute.
                let mut command = std::process::Command::new("ping");
                command.args(["-n", "60", "127.0.0.1"]).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null());
                if verb == "outlive" {
                    ft_plugin_guest::outlive(&mut command, 0);
                }
                self.typed = match command.spawn() {
                    Ok(child) => format!("child {}", child.id()),
                    Err(e) => format!("no child: {e}"),
                };
            }
            _ => self.typed = format!("unknown command {verb:?}"),
        }
        true
    }

    fn request(&mut self) -> RequestId {
        let request = RequestId(self.next_request);
        self.next_request = self.next_request.wrapping_add(1);
        request
    }

    /// On its own window, every key is told while what is typed ends so.
    fn takes_keys(&self) -> bool {
        self.window.is_some() && self.typed.ends_with("keys")
    }

    fn tree(&self) -> Tree {
        if let Some(window) = self.window {
            // There is something to go back from while something is typed.
            let action = Action { id: "say".into(), label: "说一声".into(), shortcut: String::new(), enabled: true, danger: false };
            return Tree { root: Node { id: "window".into(), kind: Kind::Window { window, height: 240, back: !self.typed.is_empty(), keys: self.takes_keys(), action: Some(action) } } };
        }
        // From an answer the panel is about the text alone.
        let answered = self.answered && !self.typed.is_empty();
        let said = if self.typed.is_empty() { "在关键字后面输入文字，这里会原样显示。".into() } else { self.typed.clone() };
        let mut children = vec![
            Node { id: "title".into(), kind: Kind::Text { text: "Echo".into(), style: TextStyle::Title } },
            Node { id: "typed".into(), kind: Kind::Text { text: said, style: if answered { TextStyle::Display } else { TextStyle::Hint } } },
            Node { id: "drop".into(), kind: Kind::DropZone { label: "把文件拖到这里".into(), accept: vec![], multiple: true, slim: false } },
        ];
        if let Some(rings) = &self.rings {
            // In place of the drop zone, or it is a long way down.
            children.pop();
            children.push(rings.node());
            children.extend(rings.out());
        }
        if answered {
            children.push(Node { id: "paste".into(), kind: Kind::Button { label: "贴回".into(), enabled: true, strong: true } });
        }
        if let Some(app) = self.app {
            children.push(Node { id: "app".into(), kind: Kind::Text { text: format!("app: {app:?}"), style: TextStyle::Hint } });
            children.push(Node { id: "connect".into(), kind: Kind::Button { label: "接入".into(), enabled: app != AppState::Ready, strong: false } });
        }
        if let Some(account) = self.account {
            children.push(Node { id: "account".into(), kind: Kind::Text { text: format!("account: {account:?}"), style: TextStyle::Hint } });
            children.push(Node { id: "sign-in".into(), kind: Kind::Button { label: "登录".into(), enabled: true, strong: false } });
            children.push(Node { id: "pass".into(), kind: Kind::Button { label: "取通行证".into(), enabled: true, strong: true } });
        }
        if !self.files.is_empty() {
            let rows = self
                .files
                .iter()
                .map(|e| ListRow {
                    id: e.file.0.to_string(),
                    icon: None,
                    title: e.name.clone(),
                    subtitle: match &e.read {
                        None => "正在读取…".into(),
                        Some(Ok((n, hash))) => format!("读到 {n} 字节，FNV {hash:016x}"),
                        Some(Err(why)) => why.clone(),
                    },
                    right: size_text(e.size),
                    buttons: vec![RowButton { id: "remove".into(), label: "移除".into() }],
                })
                .collect();
            children.push(Node { id: "files".into(), kind: Kind::List { rows } });
            children.push(Node { id: "clear".into(), kind: Kind::Button { label: "清空".into(), enabled: true, strong: false } });
        }
        if self.picture {
            children.push(Node { id: "picture".into(), kind: Kind::Picture { picture: Picture::Sent { picture: PictureId(1) }, caption: "sent".into(), large: false, spots: vec![] } });
        }
        Tree { root: Node { id: "root".into(), kind: Kind::Column { children } } }
    }
}

/// A picture of one pixel (PNG).
const DOT: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4, 0x89,
    0x00, 0x00, 0x00, 0x0b, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0xf8, 0x0f, 0x04, 0x00, 0x09, 0xfb, 0x03, 0xfd, 0xfb, 0x5e, 0x6b, 0x2b,
    0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

/// FNV-1a over the bytes, 64-bit.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3))
}

/// `1.2 MB`, `340 KB`, `12 B`.
fn size_text(size: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = KB * 1024;
    if size >= MB {
        format!("{:.1} MB", size as f64 / MB as f64)
    } else if size >= KB {
        format!("{} KB", size / KB)
    } else {
        format!("{size} B")
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use ft_plugin_guest::core::ui::DroppedFile;
    use ft_plugin_guest::{deliver, sent};

    fn ui(out: &[(FromPlugin, Vec<u8>)]) -> &Tree {
        match &out.last().unwrap().0 {
            FromPlugin::Ui { tree } => tree,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn nothing_is_saved_with_a_host_that_keeps_no_records() {
        for (record, sends) in [(None, false), (Some(RecordOutcome::Empty), true)] {
            let mut echo = Echo::default();
            deliver(&mut echo, ToPlugin::Open { api: 2, record, app: None, account: None, answer: None }, &[]);
            sent();
            for line in ["!save x ;", "!forget ;", "!save-large ;"] {
                deliver(&mut echo, ToPlugin::Input { text: line.into() }, &[]);
                assert_eq!(sent().iter().any(|(m, _)| matches!(m, FromPlugin::Save { .. })), sends, "{line}");
            }
        }
    }

    #[test]
    fn open_shows_the_panel_and_a_drop_asks_to_read_each_file() {
        let mut echo = Echo::default();
        deliver(&mut echo, ToPlugin::Open { api: 2, record: None, app: None, account: None, answer: None }, &[]);
        let out = sent();
        assert_eq!(out.len(), 1);
        assert!(ui(&out).find("drop").is_some());
        assert!(ui(&out).find("files").is_none());
        let files = vec![DroppedFile { file: FileId(1), name: "a.png".into(), size: 1200, path: None }, DroppedFile { file: FileId(2), name: "b.txt".into(), size: 3 * 1024 * 1024, path: None }];
        deliver(&mut echo, ToPlugin::Event { event: Event::Dropped { id: "drop".into(), files } }, &[]);
        let out = sent();
        assert_eq!(out[0].0, FromPlugin::Read { request: RequestId(0), file: FileId(1) });
        assert_eq!(out[1].0, FromPlugin::Read { request: RequestId(1), file: FileId(2) });
        let tree = ui(&out);
        assert_eq!(tree.check(), Ok(()));
        let Kind::List { rows } = &tree.find("files").unwrap().kind else { panic!() };
        assert_eq!((rows[0].title.as_str(), rows[0].right.as_str(), rows[0].subtitle.as_str()), ("a.png", "1 KB", "正在读取…"));
        assert_eq!(rows[1].right, "3.0 MB");
        deliver(&mut echo, ToPlugin::File { request: RequestId(0), outcome: FileOutcome::Data { size: 1200 } }, &[7u8; 1200]);
        let out = sent();
        let Kind::List { rows } = &ui(&out).find("files").unwrap().kind else { panic!() };
        assert_eq!(rows[0].subtitle, format!("读到 1200 字节，FNV {:016x}", fnv1a(&[7u8; 1200])));
        deliver(&mut echo, ToPlugin::File { request: RequestId(1), outcome: FileOutcome::Refused }, &[]);
        let out = sent();
        assert_eq!(out[0].0, FromPlugin::Notify { text: "b.txt：读取失败".into(), level: Level::Warning });
        deliver(&mut echo, ToPlugin::Event { event: Event::RowButton { list: "files".into(), row: "1".into(), button: "remove".into() } }, &[]);
        let out = sent();
        let Kind::List { rows } = &ui(&out).find("files").unwrap().kind else { panic!() };
        assert_eq!(rows.len(), 1);
        deliver(&mut echo, ToPlugin::Event { event: Event::Clicked { id: "clear".into() } }, &[]);
        let out = sent();
        assert!(ui(&out).find("files").is_none());
        deliver(&mut echo, ToPlugin::Close, &[]);
        assert_eq!(sent().last().unwrap().0, FromPlugin::Close);
    }

    #[test]
    fn typed_text_is_echoed() {
        let mut echo = Echo::default();
        deliver(&mut echo, ToPlugin::Input { text: "你好".into() }, &[]);
        let out = sent();
        assert_eq!(ui(&out).find("typed").unwrap().kind, Kind::Text { text: "你好".into(), style: TextStyle::Hint });
        assert_eq!(size_text(12), "12 B");
        assert_eq!(fnv1a(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
    }

    #[test]
    fn test_commands_send_what_they_say() {
        let mut echo = Echo::default();
        deliver(&mut echo, ToPlugin::Input { text: "!http https://a.b/c".into() }, &[]);
        let out = sent();
        assert_eq!(out[0].0, FromPlugin::Http { request: RequestId(0), method: Method::Get, url: "https://a.b/c".into(), headers: vec![], wait: None, after: None });
        deliver(&mut echo, ToPlugin::Http { request: RequestId(0), outcome: HttpOutcome::Refused }, &[]);
        let out = sent();
        assert_eq!(ui(&out).find("typed").unwrap().kind, Kind::Text { text: "http #0: Refused".into(), style: TextStyle::Hint });
        deliver(&mut echo, ToPlugin::Input { text: "!write out.txt".into() }, &[]);
        let out = sent();
        assert_eq!(out[0], (FromPlugin::Write { request: RequestId(1), name: "out.txt".into(), beside: None }, b"hello".to_vec()));
        deliver(&mut echo, ToPlugin::Written { request: RequestId(1), outcome: WriteOutcome::Written { file: FileId(3), name: "out.txt".into() } }, &[]);
        let out = sent();
        assert_eq!(ui(&out).find("typed").unwrap().kind, Kind::Text { text: "written #1: out.txt as file 3".into(), style: TextStyle::Hint });
        deliver(&mut echo, ToPlugin::Input { text: "!reveal 3".into() }, &[]);
        assert_eq!(sent()[0].0, FromPlugin::Reveal { file: FileId(3) });
        deliver(&mut echo, ToPlugin::Input { text: "!pictures 3 2".into() }, &[]);
        let out = sent();
        assert_eq!(out.len(), 4);
        assert_eq!(out[2], (FromPlugin::Picture { picture: PictureId(2) }, vec![0x42u8; 2048]));
        deliver(&mut echo, ToPlugin::Input { text: "!picture".into() }, &[]);
        let out = sent();
        assert_eq!(out[0], (FromPlugin::Picture { picture: PictureId(1) }, vec![1, 2, 3]));
        assert!(ui(&out).find("picture").is_some());
        deliver(&mut echo, ToPlugin::Input { text: "!bad".into() }, &[]);
        let out = sent();
        assert_eq!(out.len(), 1);
        assert!(matches!(&out[0].0, FromPlugin::Ui { tree } if tree.check().is_err()));
        deliver(&mut echo, ToPlugin::Input { text: "!grow 1".into() }, &[]);
        let out = sent();
        assert_eq!(ui(&out).find("typed").unwrap().kind, Kind::Text { text: "grown to 1 MiB".into(), style: TextStyle::Hint });
        deliver(&mut echo, ToPlugin::Input { text: "!greedy".into() }, &[]);
        sent();
        deliver(&mut echo, ToPlugin::File { request: RequestId(9), outcome: FileOutcome::Refused }, &[]);
        let out = sent();
        assert!(matches!(out[0].0, FromPlugin::Read { file: FileId(1), .. }), "{out:?}");
        deliver(&mut echo, ToPlugin::Input { text: "!greedy https://x.example.com/".into() }, &[]);
        sent();
        deliver(&mut echo, ToPlugin::Http { request: RequestId(9), outcome: HttpOutcome::Refused }, &[]);
        let out = sent();
        assert!(matches!(&out[0].0, FromPlugin::Http { url, .. } if url == "https://x.example.com/"), "{out:?}");
    }
}
