//! The process ([`run`]): the thread that reads what the host says, the loop that hands it to the
//! [`Plugin`], and the way back that any thread may use.

use std::any::Any;
use std::convert::Infallible;
use std::fs::File;
use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
use std::io::{self, Write};
use std::os::windows::io::FromRawHandle;
use std::os::windows::process::CommandExt;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::process::{exit, Command};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{mpsc, Arc, Mutex, PoisonError};

use ft_plugin_core::process::{last_word, prefix_for_len, read_frame, FromProcess, ToProcess};
use ft_plugin_core::protocol::ToPlugin;
use ft_plugin_core::{wire, API};

use crate::{core, hand, Host, Plugin, Remote, Shown, Way};

/// The longest error text that is written, in bytes: the host reads 16 KB, and its last line is to be among them.
const CRASH_TEXT: usize = 12 * 1024;

/// The last line of an error text the process did not end with, as far as it could say: whatever the text itself ends with, it is not taken
/// for a [`last_word`].
const WENT_ON: &str = "(the process went on, or did not get to say that it ended)\n";

/// [`Link::stays`] where the host never said.
const NOT_ASKED: u8 = 2;

/// The process's side of the two pipes, and what the host said about it.
#[derive(Debug)]
pub(crate) struct Link {
    out: Mutex<File>,
    data_dir: PathBuf,
    dark: AtomicBool,
    language: Mutex<String>,
    gauges: bool,
    strip: bool,
    blocks: bool,
    stacks: bool,
    six: bool,
    settings: bool,
    moving: bool,
    previews: bool,
    rings: bool,
    answers: bool,
    pastes: bool,
    hosted: bool,
    /// Whether it is kept running: [`NOT_ASKED`], or 0 or 1.
    stays: AtomicU8,
    /// The host's process.
    host: u32,
    quitting: Arc<AtomicBool>,
    crash: Crash,
}

/// The error text, `crash.txt` in the plug-in's folder, as standard error goes nowhere.
#[derive(Debug)]
struct Crash {
    file: PathBuf,
    /// Held while a text is written: one thread's is never mixed with another's. Whether what the process ends with was written: nothing
    /// takes its place.
    over: Mutex<bool>,
}

impl Crash {
    /// Where the process `ends` with this, the text says so, and is written whole with that: what another thread wrote meanwhile is never
    /// taken for it.
    fn write(&self, why: &str, ends: bool) {
        let end = if ends { last_word(std::process::id()) } else { WENT_ON.to_string() };
        let mut over = self.over.lock().unwrap_or_else(PoisonError::into_inner);
        if !*over {
            *over = ends;
            let _ = std::fs::write(&self.file, format!("{}\n{end}", &why[..why.floor_char_boundary(CRASH_TEXT)]));
        }
    }
}

/// The words of a panic: where they stand in memory, and a digest.
type Words = (usize, usize, u64);

/// The panics of every thread, as far as they tell where the one the process ends with was.
#[derive(Default)]
struct Panics {
    /// The last of the thread [`run`] is on, which alone ends the process with one: its words and where it was. None where another has the
    /// very same words: either may have been caught and thrown on.
    last: Option<(Words, String)>,
    /// Words that are part of the program: every panic with them has the same.
    fixed: Vec<Words>,
}

static PANICS: Mutex<Panics> = Mutex::new(Panics { last: None, fixed: Vec::new() });

impl Panics {
    /// One more, at `place`, `here` on the thread of [`run`] or on another.
    fn take(&mut self, payload: &(dyn Any + Send), place: String, here: bool) {
        let words = said_by(payload).filter(|said| !said.is_empty()).map(words_of);
        let again = words.is_some_and(|words| {
            let again = self.fixed.contains(&words);
            if !again && payload.is::<&str>() {
                self.fixed.push(words);
            }
            again
        });
        if here {
            self.last = words.filter(|_| !again).map(|words| (words, place));
        } else if self.last.as_ref().map(|(words, _)| *words) == words {
            self.last = None;
        }
    }
}

fn words_of(said: &str) -> Words {
    (said.as_ptr() as usize, said.len(), BuildHasherDefault::<DefaultHasher>::default().hash_one(said))
}

/// The error text of the panic with `payload`. Where it was is said only if the last of that thread is that very one: it has not
/// only the same words, they are the same piece of memory. One that was caught before, or comes from another thread, is none of it.
fn text_of(panics: &Panics, payload: &(dyn Any + Send)) -> String {
    let Some(said) = said_by(payload) else { return "panicked with something that is no text".into() };
    match panics.last.as_ref().filter(|(words, _)| *words == words_of(said)) {
        Some((_, place)) => format!("panicked at {place}:\n{said}"),
        None => format!("panicked:\n{said}"),
    }
}

fn said_by(payload: &(dyn Any + Send)) -> Option<&str> {
    payload.downcast_ref::<&str>().copied().or_else(|| payload.downcast_ref::<String>().map(String::as_str))
}

/// The message is encoded with an empty payload. Borrow the rest of the frame from the caller.
fn send_frame(out: &Mutex<impl Write>, message: &[u8], payload: &[u8]) -> io::Result<()> {
    let len = message.len() + payload.len();
    if !wire::fits(message) || payload.len() > wire::MAX_PAYLOAD {
        return Err(io::Error::other(format!("a message of {len} bytes is longer than FinalTools takes")));
    }
    let prefix = prefix_for_len(len)?;
    let mut writer = out.lock().unwrap_or_else(PoisonError::into_inner);
    writer.write_all(&prefix)?;
    writer.write_all(message)?;
    writer.write_all(payload)?;
    writer.flush()
}

impl Link {
    /// One frame, whole, whichever thread sends it. One the host does not take is a mistake in the plug-in, and one that
    /// did not go out was meant for a host that is gone: either way nobody would answer, so the process ends, and says
    /// why. Not once it was told to end: it does what it does for that, and nothing it sends counts any more.
    pub(crate) fn send(&self, message: &[u8], payload: &[u8]) {
        let sent = send_frame(&self.out, message, payload);
        if let Err(e) = sent.or_else(|e| if self.quitting() { Ok(()) } else { Err(e) }) {
            self.crash.write(&e.to_string(), true);
            exit(1);
        }
    }

    pub(crate) fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub(crate) fn dark(&self) -> bool {
        self.dark.load(Ordering::Relaxed)
    }

    pub(crate) fn language(&self) -> String {
        self.language.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub(crate) fn takes_gauges(&self) -> bool {
        self.gauges
    }

    pub(crate) fn takes_blocks(&self) -> bool {
        self.blocks
    }

    pub(crate) fn takes_stacks(&self) -> bool {
        self.stacks
    }

    pub(crate) fn takes_six(&self) -> bool {
        self.six
    }

    pub(crate) fn takes_settings(&self) -> bool {
        self.settings
    }

    pub(crate) fn takes_moving(&self) -> bool {
        self.moving
    }

    pub(crate) fn takes_previews(&self) -> bool {
        self.previews
    }

    pub(crate) fn takes_rings(&self) -> bool {
        self.rings
    }

    pub(crate) fn takes_answers(&self) -> bool {
        self.answers
    }

    pub(crate) fn takes_paste(&self) -> bool {
        self.pastes
    }

    pub(crate) fn takes_strip(&self) -> bool {
        self.strip
    }

    pub(crate) fn is_hosted(&self) -> bool {
        self.hosted
    }

    pub(crate) fn stays(&self) -> Option<bool> {
        let stays = self.stays.load(Ordering::Relaxed);
        (stays != NOT_ASKED).then_some(stays == 1)
    }

    /// The one that is in front, or was pressed last, has this to give, here to the host alone. Until the person does something else.
    pub(crate) fn let_come_forward(&self) {
        // Neither no number nor the one that means every process.
        if !matches!(self.host, 0 | u32::MAX) {
            // SAFETY: a call by value. Refused, the host's window stays behind, and nothing depends on it.
            unsafe {
                AllowSetForegroundWindow(self.host);
            }
        }
    }

    pub(crate) fn quitting(&self) -> bool {
        self.quitting.load(Ordering::Relaxed)
    }
}

type Handle = *mut std::ffi::c_void;

#[link(name = "kernel32")]
extern "system" {
    fn GetStdHandle(which: u32) -> Handle;
    fn SetStdHandle(which: u32, handle: Handle) -> i32;
    fn SetHandleInformation(handle: Handle, mask: u32, flags: u32) -> i32;
}

#[link(name = "user32")]
extern "system" {
    fn AllowSetForegroundWindow(process: u32) -> i32;
}

/// Takes one of the two pipes for this module alone: what the plug-in or a crate of its prints goes nowhere instead of
/// between two frames, and a program the plug-in starts does not hold the pipe open.
fn take(which: u32) -> Option<File> {
    const HANDLE_FLAG_INHERIT: u32 = 1;
    // SAFETY: the handle is the process's own standard one, valid unless null or -1. It is taken out of its place
    // before the one `File` that closes it is made, so nothing else uses it.
    unsafe {
        let handle = GetStdHandle(which);
        if handle.is_null() || handle as isize == -1 || SetStdHandle(which, std::ptr::null_mut()) == 0 {
            return None;
        }
        SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0);
        Some(File::from_raw_handle(handle))
    }
}

/// The whole of a plug-in's `main`. One `P` lives as long as the process. Ends with the host: on its `Quit`, or at once,
/// busy or not, when the pipe from it closes without one.
///
/// A panic is written to `crash.txt` in the plug-in's folder. On the thread this runs on it ends the process, which the last line of
/// that text then says ([`last_word`]). So does, on any thread, a message longer than the host takes ([`wire::fits`]).
pub fn run<P: Plugin>() -> ! {
    // STD_INPUT_HANDLE and STD_OUTPUT_HANDLE.
    let (Some(mut input), Some(output)) = (take(-10i32 as u32), take(-11i32 as u32)) else {
        eprintln!("this is a FinalTools plug-in; FinalTools starts it");
        exit(2);
    };
    let hello = read_frame(&mut input).ok().flatten().and_then(|frame| Some(wire::decode(&frame).ok()?.0));
    let Some(ToProcess::Hello { data_dir, dark, language, gauges, strip, blocks, hosted, stacks, six, settings, moving, previews, rings, answers, pastes, host: of_host, stays, .. }) = hello else { exit(2) };
    let quitting = Arc::new(AtomicBool::new(false));
    let data_dir = PathBuf::from(data_dir);
    let crash = Crash { file: data_dir.join("crash.txt"), over: Mutex::default() };
    let link = Arc::new(Link { out: Mutex::new(output), data_dir, dark: AtomicBool::new(dark), language: Mutex::new(language), gauges, strip, blocks, stacks, six, settings, moving, previews, rings, answers, pastes, hosted, stays: AtomicU8::new(stays.map_or(NOT_ASKED, u8::from)), host: of_host, quitting: quitting.clone(), crash });
    let (of, here) = (link.clone(), std::thread::current().id());
    std::panic::set_hook(Box::new(move |info| {
        let why = info.to_string();
        // Nothing is left to come after it where a panic aborts.
        of.crash.write(&why, cfg!(panic = "abort"));
        let place = info.location().map_or_else(String::new, |l| l.to_string());
        PANICS.lock().unwrap_or_else(PoisonError::into_inner).take(info.payload(), place, std::thread::current().id() == here);
    }));
    // Only a panic that nobody caught comes back from there, and the process ends with it.
    let Err(payload) = catch_unwind(AssertUnwindSafe(|| works::<P>(&link, input, quitting)));
    let why = text_of(&PANICS.lock().unwrap_or_else(PoisonError::into_inner), &*payload);
    link.crash.write(&why, true);
    resume_unwind(payload)
}

/// Hands the plug-in what the host says until it is over, which ends the process.
fn works<P: Plugin>(link: &Arc<Link>, mut input: File, quitting: Arc<AtomicBool>) -> Infallible {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        while let Ok(Some(frame)) = read_frame(&mut input) {
            let quit = matches!(wire::decode(&frame), Ok((ToProcess::Quit, _)));
            if quit {
                quitting.store(true, Ordering::Relaxed);
            }
            // After a `Quit` the plug-in ends in its own way, also when the pipe closes behind it.
            if tx.send(frame).is_err() || quit {
                return;
            }
        }
        exit(0);
    });
    let mut plugin = P::default();
    let mut host = Host { remote: Remote { way: Way::Process(link.clone()), settings: Arc::default() } };
    let say = |message: FromProcess| link.send(&wire::encode(&message, &[]), &[]);
    say(FromProcess::Ready { api: API });
    plugin.started(&mut host);
    for frame in rx {
        let message = wire::decode::<ToProcess>(&frame);
        if !matches!(message, Ok((ToProcess::Quit, _))) {
            say(FromProcess::Taken);
        }
        match message {
            Ok((ToProcess::Theme { dark }, _)) => {
                link.dark.store(dark, Ordering::Relaxed);
                plugin.theme(dark, &mut host);
            }
            Ok((ToProcess::Language { language }, _)) => {
                link.language.lock().unwrap_or_else(PoisonError::into_inner).clone_from(&language);
                plugin.language(&language, &mut host);
            }
            Ok((ToProcess::Stays { on }, _)) => {
                link.stays.store(on.into(), Ordering::Relaxed);
                plugin.stays(on, &mut host);
            }
            Ok((ToProcess::Shown, _)) => plugin.shown(&mut host),
            Ok((ToProcess::Strip(act), _)) => plugin.strip(act, &mut host),
            Ok((ToProcess::Preview { number, folder }, path)) => plugin.preview(Some(Shown { number, folder, path: core::preview::path(path) }), &mut host),
            Ok((ToProcess::PreviewOver, _)) => plugin.preview(None, &mut host),
            Ok((ToProcess::Ask { ask, text, from }, _)) => plugin.ask(ask, &text, from, &mut host),
            Ok((ToProcess::Removing, _)) => plugin.removing(&mut host),
            Ok((ToProcess::Quit, _)) => {
                plugin.quit(&mut host);
                // `exit` drops nothing, and what the plug-in holds may write on its way out.
                drop(plugin);
                exit(0);
            }
            Ok((ToProcess::Hello { .. }, _)) => {}
            // A message this SDK does not know is passed over, and still `Done`: the host waits for it.
            Err(_) => {
                if let Ok((message, payload)) = wire::decode::<ToPlugin>(&frame) {
                    hand(&mut plugin, message, payload, &mut host);
                }
            }
        }
        say(FromProcess::Done);
    }
    exit(0)
}

/// Lets the program `command` starts go on when this plug-in ends. Without it, everything a plug-in starts ends with
/// it: right for a tool it works with, wrong for a program the person is to keep. `flags` are the creation flags it is
/// to have besides, such as `CREATE_NO_WINDOW`: a command has one set of them, and this one takes the place of any before.
pub fn outlive(command: &mut Command, flags: u32) -> &mut Command {
    const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
    command.creation_flags(flags | CREATE_BREAKAWAY_FROM_JOB)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_plugin_core::process::write_frame;
    use ft_plugin_core::protocol::{FromPlugin, RequestId};

    #[derive(Default)]
    struct ShortWriter {
        bytes: Vec<u8>,
        flushed_at: Vec<usize>,
    }

    impl Write for ShortWriter {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.bytes.write(&bytes[..bytes.len().min(3)])
        }

        fn flush(&mut self) -> io::Result<()> {
            self.flushed_at.push(self.bytes.len());
            Ok(())
        }
    }

    #[test]
    fn borrowed_payloads_give_the_same_stream_and_one_flush_per_frame() {
        let out = Mutex::new(ShortWriter::default());
        let mut expected = Vec::new();
        let mut ends = Vec::new();
        let write = FromPlugin::Write { request: RequestId(7), name: "photo.raw".into(), beside: None };
        for (message, payload) in [(&FromPlugin::Close, &[][..]), (&write, b"\0\xff\x01\x02\x03"), (&write, b"x")] {
            send_frame(&out, &wire::encode(message, &[]), payload).unwrap();
            write_frame(&mut expected, &wire::encode(message, payload)).unwrap();
            ends.push(expected.len());
        }
        let written = out.into_inner().unwrap();
        assert_eq!(written.bytes, expected);
        assert_eq!(written.flushed_at, ends);
    }

    #[test]
    fn either_part_too_long_leaves_even_the_prefix_unwritten() {
        let out = Mutex::new(ShortWriter::default());
        let message = wire::encode(&FromPlugin::Save { request: RequestId(7) }, &[]);
        let payload = vec![0; wire::MAX_PAYLOAD + 1];
        let error = send_frame(&out, &message, &payload).unwrap_err();
        assert_eq!(error.to_string(), format!("a message of {} bytes is longer than FinalTools takes", message.len() + payload.len()));
        let long = FromPlugin::Write { request: RequestId(7), name: "x".repeat(wire::MAX_JSON), beside: None };
        assert!(send_frame(&out, &wire::encode(&long, &[]), b"x").is_err());
        let written = out.into_inner().unwrap();
        assert!(written.bytes.is_empty() && written.flushed_at.is_empty());
    }

    /// What the process ends with is the last that is written, and nothing else reads like it.
    #[test]
    fn nothing_takes_the_place_of_what_it_ended_with() {
        let file = std::env::temp_dir().join(format!("ft-guest-crash-{}.txt", std::process::id()));
        let (crash, end) = (Crash { file: file.clone(), over: Mutex::default() }, last_word(std::process::id()));
        let written = || std::fs::read_to_string(&file).unwrap();
        crash.write(&end, false);
        assert!(written().starts_with(&end) && !written().ends_with(&end));
        crash.write("why", true);
        crash.write("another thread's", false);
        crash.write("another end", true);
        assert_eq!(written(), format!("why\n{end}"));
        std::fs::remove_file(&file).unwrap();
    }

    /// Where a panic was is said of that one alone: not of another with the same words, on this thread or another.
    #[test]
    fn the_text_is_of_the_panic_the_process_ended_with() {
        let mut panics = Panics::default();
        let (one, other) = (String::from("timeout"), String::from("timeout"));
        assert_eq!(text_of(&panics, &one), "panicked:\ntimeout");
        panics.take(&one, "a.rs:1".into(), true);
        assert_eq!(text_of(&panics, &other), "panicked:\ntimeout");
        assert!(!text_of(&panics, &7).contains(".rs"));
        panics.take(&String::new(), "a.rs:1".into(), true);
        assert_eq!(text_of(&panics, &String::new()), "panicked:\n");
        // Of words that are part of the program nobody can tell the second from the first.
        const FIXED: &str = "fixed";
        panics.take(&FIXED, "a.rs:1".into(), true);
        assert_eq!(text_of(&panics, &FIXED), "panicked at a.rs:1:\nfixed");
        panics.take(&"between", "b.rs:2".into(), true);
        panics.take(&FIXED, "c.rs:3".into(), true);
        assert_eq!(text_of(&panics, &FIXED), "panicked:\nfixed");
        // Nor where the other was on another thread, before or after.
        for before in [true, false] {
            let mut panics = Panics::default();
            panics.take(&FIXED, "a.rs:1".into(), !before);
            panics.take(&FIXED, "b.rs:2".into(), before);
            assert_eq!(text_of(&panics, &FIXED), "panicked:\nfixed");
        }
        // One of another thread with other words is none of its business.
        let mut panics = Panics::default();
        panics.take(&one, "a.rs:1".into(), true);
        panics.take(&other, "b.rs:2".into(), false);
        assert_eq!(text_of(&panics, &one), "panicked at a.rs:1:\ntimeout");
        // What the hook is shown is what comes back.
        static SEEN: Mutex<Panics> = Mutex::new(Panics { last: None, fixed: Vec::new() });
        let before = std::panic::take_hook();
        let me = std::thread::current().id();
        std::panic::set_hook(Box::new(move |info| {
            if std::thread::current().id() == me {
                SEEN.lock().unwrap().take(info.payload(), "b.rs:2".into(), true);
            }
        }));
        let text = |caught: Result<(), Box<dyn Any + Send>>| text_of(&SEEN.lock().unwrap(), &*caught.unwrap_err());
        let plain = catch_unwind(|| panic!("plain"));
        let plain_again = text(catch_unwind(|| panic!("other")));
        let made = catch_unwind(|| panic!("made {}", 7));
        let texts = [plain_again, text(plain), text(made)];
        std::panic::set_hook(before);
        assert_eq!(texts, ["panicked at b.rs:2:\nother", "panicked:\nplain", "panicked at b.rs:2:\nmade 7"]);
    }
}
