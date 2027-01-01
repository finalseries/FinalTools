//! The plug-in that shows the selected file beside the results (`docs/14-files/design.md`, section 14): which one it is, its
//! process while something is to be seen, and what came of the file it was given last.
//!
//! The file goes to the process the plug-in has, or to one started for it. Such a process ends [`LINGERS`] after the preview,
//! unless something else keeps it. The person's next file always tries again, whatever became of the one before; by itself
//! nothing is started for a preview after a crash, but for a file the crashed process never was handed. No path is written to
//! the log (SAFE-1404).

// The plug-in with this id goes before any other that shows files.
use crate::app::preview::ID;

use super::*;
use std::sync::atomic::AtomicU32;

/// How long a plug-in has for something to be seen of a file, its start included, before the place says that it does not answer.
const ANSWERS: Duration = Duration::from_secs(10);
/// How long it has, once the preview is over, to be done with that: one that hangs has the file still, and is stopped (PERF-1408).
const LETS_GO: Duration = Duration::from_millis(1_800);
/// How long one that nothing else keeps is there for the next file.
const LINGERS: Duration = Duration::from_secs(30);
/// How long after it could not be seen the same file is tried again, when it is asked for again: each time, and then no more.
const SAME_AGAIN: [Duration; 3] = [Duration::from_secs(1), Duration::from_secs(10), Duration::from_secs(60)];
/// How often a window that shows is looked at.
const LOOKS: Duration = Duration::from_millis(500);

const CRASHED: Text = Text::new("预览扩展意外退出。选择其他文件会再试一次", "The preview extension quit unexpectedly. Select another file to try again");
const NO_ANSWER: Text = Text::new("预览扩展没有响应（已等待 10 秒）。选择其他文件会再试一次", "The preview extension didn’t respond within 10 seconds. Select another file to try again");
const NO_START: Text = Text::new("预览扩展无法启动。选择其他文件会再试一次；仍然不行时，请在「我的扩展」里更新或重新安装它", "The preview extension couldn’t start. Select another file to try again. If that doesn’t help, update or reinstall it in My Extensions");
const STOPPED: Text = Text::new("预览扩展已停止。选择其他文件会重新启动它", "The preview extension was stopped. Select another file to start it again");
const NOT_ITS_OWN: Text = Text::new("预览扩展给出的窗口无法显示。选择其他文件会再试一次；仍然不行时，请更新它", "The preview extension’s window can’t be shown. Select another file to try again. If that doesn’t help, update the extension");
const WINDOW_GONE: Text = Text::new("预览窗口意外关闭。选择其他文件会再试一次", "The preview closed unexpectedly. Select another file to try again");
const NOT_SHOWN: Text = Text::new("无法预览这个文件", "This file can’t be previewed");

/// Whether there is a plug-in that shows files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Previewer {
    Here,
    /// Installed and switched off.
    Off(String),
    /// Installed, and made for another FinalTools or from before it could.
    Old(String),
    Missing,
}

/// What came of the file that is wanted now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shows {
    /// None is wanted.
    Nothing,
    /// There is nothing of it yet, since then.
    Waits(Instant),
    /// This window shows it.
    Window(Hosted),
    /// It is not to be seen, for this reason.
    Trouble(String),
}

/// A file as the plug-in is given it.
#[derive(Clone, PartialEq, Eq)]
pub struct File {
    pub(super) number: u32,
    pub(super) folder: bool,
    /// In UTF-16, as Windows has it.
    pub(super) path: Vec<u16>,
}

/// Without the path, which no log is to have.
impl std::fmt::Debug for File {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "File({}, {})", self.number, self.folder)
    }
}

/// What the plug-in's loop and the window share of it.
#[derive(Debug, Default)]
pub(super) struct Shared {
    /// It is there for a preview, or was a moment ago: it goes on for that, panel or not.
    pub(super) wanted: AtomicBool,
    /// It has been ready for something once.
    pub(super) ready: AtomicBool,
    /// The number of the file it was handed last.
    pub(super) handed: AtomicU32,
    /// It was handed a file, and is not done yet with letting go of it.
    pub(super) has: AtomicBool,
    /// The last it was handed of this is that nothing is to be seen any more.
    lets_go: AtomicBool,
    /// When it was handed the last thing of any kind, or woke for something of its own.
    since: Mutex<Option<Instant>>,
    /// What it said last, of which file, until the window took it.
    pub(super) said: Mutex<Option<(u32, Said)>>,
}

/// The window that shows the file, or why none does.
pub(super) type Said = Result<Hosted, String>;

impl Shared {
    /// It is at the next thing, and so done with the one before.
    pub(super) fn begins(&self) {
        if self.lets_go.swap(false, Ordering::AcqRel) {
            self.has.store(false, Ordering::Release);
        }
        *self.since.lock().unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
    }

    /// It is handed file `number` now; none: nothing is to be seen any more.
    pub(super) fn hands(&self, number: Option<u32>) {
        match number {
            Some(number) => {
                self.handed.store(number, Ordering::Release);
                self.has.store(true, Ordering::Release);
            }
            None => self.lets_go.store(true, Ordering::Release),
        }
    }

    /// How long it has been at that, if it is not done.
    pub(super) fn at_it(&self) -> Duration {
        self.since.lock().unwrap_or_else(PoisonError::into_inner).map_or(Duration::ZERO, |since| since.elapsed())
    }

    /// What is late, of a file before the one it was handed last, takes nothing from that. Whether the window is to be woken for it:
    /// it took what was said before.
    pub(super) fn say(&self, number: u32, said: impl FnOnce() -> Said) -> bool {
        let mut last = self.said.lock().unwrap_or_else(PoisonError::into_inner);
        number == self.handed.load(Ordering::Acquire) && last.replace((number, said())).is_none()
    }

    pub(super) fn take(&self) -> Option<(u32, Said)> {
        self.said.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

/// What a plug-in's process said of file `number`: `window` shows it, if that is one of its own. `trouble` says why none does.
pub(super) fn said(running: &dyn Running, id: &str, window: u64, trouble: String) -> Said {
    if window == 0 {
        return Err(if trouble.trim().is_empty() { NOT_SHOWN.to_string() } else { trouble });
    }
    running.preview_window(window).ok_or_else(|| {
        log(&format!("plugin {id}: names a window for a preview that is none of its own; not shown"));
        NOT_ITS_OWN.to_string()
    })
}

/// How long the things here take; the tests are shorter.
struct Times {
    answers: Duration,
    lets_go: Duration,
    lingers: Duration,
    again: [Duration; 3],
}

pub(super) struct Preview {
    /// Of the last file given to a plug-in.
    number: u32,
    wanted: Option<Wanted>,
    /// The process that was given it, or the one before the preview was over; 0 while there is none.
    run: u64,
    /// The preview is over since then.
    over: Option<Instant>,
    /// When the process is looked at next, whether it hangs.
    check: Option<Instant>,
    /// When the next [`Back::Preview`] comes, if one is to.
    armed: Option<Instant>,
    /// The turn of the thread that looks after the window that shows.
    watched: Arc<AtomicU32>,
    /// Something changed that no answer of a plug-in's brought.
    news: bool,
    times: Times,
}

impl Default for Preview {
    fn default() -> Preview {
        let times = Times { answers: ANSWERS, lets_go: LETS_GO, lingers: LINGERS, again: SAME_AGAIN };
        Preview { number: 0, wanted: None, run: 0, over: None, check: None, armed: None, watched: Arc::default(), news: false, times }
    }
}

struct Wanted {
    folder: bool,
    path: Vec<u16>,
    /// The plug-in it was given to; empty while none was.
    id: String,
    now: Now,
    /// How often it was asked for again after trouble.
    tries: usize,
    /// The process it was meant for had crashed over another file, and it was given to a new one.
    moved: bool,
}

enum Now {
    /// No plug-in was given it: there is none, or its files are being changed.
    Unasked(Instant),
    Waits(Instant),
    Window(Hosted),
    Trouble(String, Instant),
}

/// What a moment that was waited for is about ([`Back::Preview`]).
pub(super) enum Moment {
    /// Something is late, or over for long enough.
    Due(Instant),
    /// The window that was looked after in this turn is gone.
    Gone(u32),
}

impl Plugins {
    /// The plug-in that is given the files: one that may run.
    fn shows_files(&self) -> Option<usize> {
        let plugins = self.runtime.plugins().iter().enumerate().filter(|(_, p)| p.previews);
        plugins.min_by_key(|(_, p)| (p.id != ID, &p.id)).map(|(index, _)| index)
    }

    /// The name of the plug-in that is given the files, if it is not 文件预览.
    pub fn other_previewer(&self) -> Option<String> {
        self.shows_files().map(|i| &self.runtime.plugins()[i]).filter(|p| p.id != ID).map(|p| super::name_of(p).to_string())
    }

    /// Whether there is a plug-in for the preview. Of those that may not run only 文件预览 is offered: its name is on the button. One that is only allowed to run on the 我的扩展 page counts as none.
    pub fn previewer(&self) -> Previewer {
        if self.shows_files().is_some() {
            return Previewer::Here;
        }
        let of = |l: &mut Live| {
            let one = |f: &Found| {
                let Ok(p) = &f.plugin else {
                    // Also where only its files are damaged: another version of it is the way out of both.
                    return (f.id == ID).then(|| Previewer::Old(f.id.clone()));
                };
                if !p.previews {
                    return (f.id == ID).then(|| Previewer::Old(f.id.clone()));
                }
                if l.disabled.as_ref().is_some_and(|d| d.contains(&f.id)) {
                    return (f.id == ID).then(|| Previewer::Off(f.id.clone()));
                }
                // The input window's list has it in a moment.
                f.may_run(&l.record).then_some(Previewer::Here)
            };
            let all = l.found.iter().filter_map(|f| Some(((f.id != ID, &f.id), one(f)?)));
            all.min_by_key(|(place, now)| (*now != Previewer::Here, *place)).map(|(_, now)| now)
        };
        with_live(of).flatten().unwrap_or(Previewer::Missing)
    }

    /// The file, or the folder, at this path is to be seen now; none: nothing is any more. The same again is passed over, but
    /// for one that could not be seen, and that not at once each time ([`SAME_AGAIN`]).
    pub fn preview(&mut self, file: Option<(bool, Vec<u16>)>) {
        let Some((folder, path)) = file else { return self.preview_over() };
        let mut tries = 0;
        if let Some(w) = self.preview.wanted.as_ref().filter(|w| w.folder == folder && w.path == path) {
            let Now::Trouble(_, since) = &w.now else { return };
            if self.preview.times.again.get(w.tries).is_none_or(|wait| since.elapsed() < *wait) {
                return;
            }
            tries = w.tries + 1;
        }
        self.preview.over = None;
        // Another file is no more time for a process that hangs over the one before: the first of the moments stays.
        self.check_preview(Instant::now() + self.preview.times.answers);
        self.preview.wanted = Some(Wanted { folder, path, id: String::new(), now: Now::Unasked(Instant::now()), tries, moved: false });
        self.watch(None);
        self.ask_preview();
    }

    /// Looks at the process then, or when it was to be looked at before.
    fn check_preview(&mut self, at: Instant) {
        self.preview.check = Some(self.preview.check.map_or(at, |before| before.min(at)));
    }

    /// The plug-in the file was given to.
    pub fn preview_plugin(&self) -> Option<&str> {
        self.preview.wanted.as_ref().map(|w| w.id.as_str()).filter(|id| !id.is_empty())
    }

    pub fn preview_shows(&self) -> Shows {
        let Some(w) = &self.preview.wanted else { return Shows::Nothing };
        match &w.now {
            Now::Unasked(_) if self.previewer() != Previewer::Here => Shows::Nothing,
            Now::Unasked(since) | Now::Waits(since) => Shows::Waits(*since),
            Now::Window(window) if window.is_there() => Shows::Window(*window),
            Now::Window(_) => Shows::Trouble(WINDOW_GONE.to_string()),
            Now::Trouble(why, _) => Shows::Trouble(why.clone()),
        }
    }

    /// Gives the file that is wanted to the plug-in, if there is one that may be started now.
    fn ask_preview(&mut self) {
        let Some(index) = self.shows_files() else { return };
        let id = self.runtime.plugins()[index].id.clone();
        if self.is_withheld(&id) || self.background.is_over() {
            return;
        }
        let number = self.preview.number.wrapping_add(1).max(1);
        self.preview.number = number;
        let Some(w) = self.preview.wanted.as_mut() else { return };
        (w.id, w.now) = (id, Now::Waits(Instant::now()));
        let file = File { number, folder: w.folder, path: w.path.clone() };
        let before = std::mem::take(&mut self.preview.run);
        match self.give_preview(index, file) {
            Some(run) => self.preview.run = run,
            None => self.preview_fails(NO_START.to_string()),
        }
        // The files were another plug-in's until now.
        if before != 0 && before != self.preview.run {
            self.background.tell_one(before, Call::PreviewOver);
            self.leave_preview(before);
        }
        self.arm_preview();
    }

    /// One that no plug-in was given yet is, once there is one: the plug-ins were read again, or the process it was meant for is
    /// over.
    pub(super) fn follow_preview(&mut self) {
        if self.preview.wanted.as_ref().is_some_and(|w| matches!(w.now, Now::Unasked(_))) {
            self.ask_preview();
        }
    }

    fn preview_fails(&mut self, why: String) {
        if let Some(w) = self.preview.wanted.as_mut() {
            w.now = Now::Trouble(why, Instant::now());
            self.preview_changed();
        }
    }

    /// The window is told, whoever finds out: at the latest with the wake.
    fn preview_changed(&mut self) {
        self.preview.news = true;
        (self.wake)();
    }

    fn preview_over(&mut self) {
        if self.preview.wanted.take().is_none() {
            return;
        }
        self.watch(None);
        if self.preview.run != 0 {
            self.background.preview_over(self.preview.run);
            let now = Instant::now();
            self.preview.over = Some(now);
            // Nor is this: a file now and then would put it off for good.
            self.check_preview(now + self.preview.times.lets_go);
            self.arm_preview();
        }
    }

    /// Plug-in `id` is changed, taken out, or has another process from now on: what it was given goes to the one that comes.
    pub(super) fn reset_preview(&mut self, id: &str) {
        if self.background.plugin(self.preview.run).is_none_or(|p| p.id == id) {
            (self.preview.run, self.preview.over) = (0, None);
        }
        if let Some(w) = self.preview.wanted.as_mut().filter(|w| w.id == id) {
            (w.id, w.now) = (String::new(), Now::Unasked(Instant::now()));
            self.watch(None);
            self.preview_changed();
        }
    }

    /// No plug-in runs any more, for now.
    pub(super) fn forget_preview_process(&mut self) {
        if let Some(id) = self.preview.wanted.as_ref().map(|w| w.id.clone()) {
            self.reset_preview(&id);
        }
        (self.preview.run, self.preview.over) = (0, None);
    }

    /// Process `run` is over. Whether it was the preview's: the place says so then, and nobody else has to.
    pub(super) fn preview_ended(&mut self, run: u64, fault: Option<&Fault>) -> bool {
        if run == 0 || self.preview.run != run {
            return false;
        }
        (self.preview.run, self.preview.over) = (0, None);
        self.watch(None);
        let (ready, handed) = self.background.preview_handed(run);
        let Some(w) = self.preview.wanted.as_mut() else { return true };
        // It never came to this file, late as it may be by now: the one before did it. Nor did one stopped for hanging, or the file
        // would say so by now.
        let crashed = matches!(fault, Some(Fault::Time | Fault::Exited | Fault::Host(_))) || ready && matches!(fault, Some(Fault::Launch(_)));
        let never = handed != self.preview.number && matches!(w.now, Now::Waits(_) | Now::Trouble(..));
        if crashed && (never || fault == Some(&Fault::Time) && matches!(w.now, Now::Waits(_))) && !w.moved {
            (w.moved, w.now) = (true, Now::Unasked(Instant::now()));
            return true;
        }
        let why = match fault {
            Some(Fault::Time) => NO_ANSWER,
            Some(Fault::Launch(_)) if !ready => NO_START,
            Some(Fault::Launch(_) | Fault::Exited | Fault::Host(_)) => CRASHED,
            Some(Fault::Cancelled) | None => STOPPED,
        };
        self.preview_fails(why.to_string());
        true
    }

    /// Takes what the plug-in said since the last time; whether the place beside the results is another now.
    pub(super) fn take_preview(&mut self) -> bool {
        let mut any = std::mem::take(&mut self.preview.news);
        let Some((number, said)) = self.background.preview_said(self.preview.run) else { return any };
        let Some(w) = self.preview.wanted.as_mut().filter(|w| number == self.preview.number && !matches!(w.now, Now::Unasked(_))) else { return any };
        any = true;
        match said {
            Ok(window) => {
                w.now = Now::Window(window);
                self.watch(Some(window));
            }
            Err(why) => {
                w.now = Now::Trouble(why, Instant::now());
                self.watch(None);
            }
        }
        any
    }

    /// `window` shows the file now, and is looked at from time to time: a program the plug-in started may go with nobody
    /// saying so.
    fn watch(&mut self, window: Option<Hosted>) {
        let turn = self.preview.watched.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        let Some(window) = window else { return };
        let (watched, back, wake) = (self.preview.watched.clone(), self.results_to.clone(), self.wake.clone());
        self.runner.run("plugin preview".into(), move |block| {
            if block {
                std::thread::sleep(LOOKS);
            }
            if watched.load(Ordering::Acquire) != turn {
                return Turn::Ended;
            }
            if window.is_there() {
                return if block { Turn::Did } else { Turn::Idle };
            }
            if back.send(Back::Preview(Moment::Gone(turn))).is_ok() {
                wake();
            }
            Turn::Ended
        });
    }

    /// The next moment something is late or over: a [`Back::Preview`] comes then, unless one comes before.
    fn arm_preview(&mut self) {
        let p = &self.preview;
        let late = p.wanted.as_ref().and_then(|w| if let Now::Waits(since) = &w.now { Some(*since + p.times.answers) } else { None });
        let over = p.over.map(|since| since + p.times.lingers);
        let Some(at) = late.into_iter().chain(over).chain(p.check).min().filter(|at| p.armed.is_none_or(|armed| *at < armed)) else { return };
        let (back, wake) = (self.results_to.clone(), self.wake.clone());
        let started = self.runner.run("plugin preview".into(), move |block| {
            if block {
                std::thread::sleep(at.saturating_duration_since(Instant::now()));
            }
            if back.send(Back::Preview(Moment::Due(at))).is_ok() {
                wake();
            }
            Turn::Ended
        });
        self.preview.armed = started.then_some(at).or(self.preview.armed);
    }

    pub(super) fn preview_moment(&mut self, moment: Moment) {
        let at = match moment {
            Moment::Gone(turn) => {
                if self.preview.watched.load(Ordering::Acquire) == turn {
                    self.preview_fails(WINDOW_GONE.to_string());
                    self.watch(None);
                }
                return;
            }
            Moment::Due(at) => at,
        };
        if self.preview.armed == Some(at) {
            self.preview.armed = None;
        }
        let (run, now) = (self.preview.run, Instant::now());
        // It may still answer: that counts, as long as the file is wanted.
        if self.preview.wanted.as_ref().is_some_and(|w| matches!(&w.now, Now::Waits(since) if now >= *since + self.preview.times.answers)) {
            log(&format!("plugin {}: nothing of a preview after {:?}", self.background.plugin(run).map_or("", |p| &p.id), self.preview.times.answers));
            self.preview_fails(NO_ANSWER.to_string());
            self.preview.check = Some(now);
        }
        // What it is at may be of no preview at all, such as a question of the input window: that has its own time.
        let owes = match &self.preview.wanted {
            Some(w) => matches!(&w.now, Now::Waits(_)) || matches!(&w.now, Now::Trouble(why, _) if why == NO_ANSWER.s()),
            None => self.background.preview_has(run),
        };
        if self.preview.check.take_if(|at| *at <= now).is_some() && owes {
            // It has a moment to let go of the file, however long it was at it.
            let lets_go = self.preview.over.map(|since| since + self.preview.times.lets_go);
            let limit = if lets_go.is_some_and(|at| at <= now) { self.preview.times.lets_go } else { self.preview.times.answers };
            self.preview.check = self.stop_hung(run, limit).map(|left| lets_go.filter(|at| *at > now).map_or(now + left, |at| at.min(now + left)));
        }
        if self.preview.over.is_some_and(|since| now >= since + self.preview.times.lingers) {
            (self.preview.run, self.preview.over) = (0, None);
            self.leave_preview(run);
        }
        self.arm_preview();
    }
}

#[cfg(test)]
mod tests {
    use super::super::panel_tests::{app_scan, echo_program, gone, install_kind, native, quiet, rescanned, store_over, temp_dir};
    use super::*;

    const PREVIEWS: &str = r#","previews":true"#;
    const KEPT: &str = r#","previews":true,"background":true"#;

    fn echo(name: &str, kind: &str) -> PathBuf {
        let data = temp_dir(name);
        install_kind(&data, "echo", &std::fs::read(echo_program()).unwrap(), kind);
        data
    }

    fn begun(data: &Path) -> Plugins {
        let mut p = native(data, Limits::default());
        p.replace(Box::new(Installed::scan(data, Limits::default())), HashMap::new());
        p
    }

    fn file(name: &str) -> Option<(bool, Vec<u16>)> {
        Some((false, format!(r"X:\not there\{name}").encode_utf16().collect()))
    }

    /// As the window does with each wake.
    fn seen(p: &mut Plugins, what: &str, done: impl Fn(&Plugins) -> bool) {
        let t = Instant::now();
        loop {
            p.poll();
            if done(p) {
                return;
            }
            assert!(t.elapsed() < Duration::from_secs(20), "{what}: {:?}", p.preview_shows());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn shows(p: &mut Plugins, name: &str) -> Hosted {
        p.preview(file(name));
        seen(p, name, |p| matches!(p.preview_shows(), Shows::Window(_)));
        let Shows::Window(window) = p.preview_shows() else { unreachable!() };
        window
    }

    fn fails(p: &mut Plugins, name: &str, why: &str) {
        p.preview(file(name));
        seen(p, name, |p| p.preview_shows() == Shows::Trouble(why.to_string()));
    }

    /// What the plug-in was told, in order: the names, and `over`.
    fn told(data: &Path) -> Vec<String> {
        let list = std::fs::read_to_string(kept::folder_of(data, "echo").join("previews.txt")).unwrap_or_default();
        list.lines().map(|l| l.split_once(' ').map_or(l, |(_, name)| name).to_string()).collect()
    }

    fn soon(what: &str, done: impl Fn() -> bool) {
        let t = Instant::now();
        while !done() {
            assert!(t.elapsed() < Duration::from_secs(20), "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn the_plug_in_is_found_as_it_is() {
        let data = temp_dir("preview-which");
        let manifest = |id: &str, api: u32, more: &str| {
            install_kind(&data, id, b"MZ", "");
            let text = format!(r#"{{"api":{api},"id":"{id}","name":"{id}","version":"0.1.0","author":"t","keywords":["{id}"],"entry":"p.exe"{more}}}"#);
            std::fs::write(data.join("plugins").join(id).join("plugin.json"), text).unwrap();
        };
        let off = |ids: &str| std::fs::write(data.join("plugins").join(DISABLED_FILE), ids).unwrap();
        let which = || {
            store_over(&data);
            let p = native(&data, Limits::default());
            (p.previewer(), p.shows_files().map(|i| p.runtime.plugins()[i].id.clone()))
        };
        assert_eq!(which(), (Previewer::Missing, None));
        manifest("other", 2, "");
        assert_eq!(which(), (Previewer::Missing, None));
        manifest("preview", 2, "");
        assert_eq!(which(), (Previewer::Old("preview".into()), None), "from before it could");
        manifest("preview", 3, PREVIEWS);
        assert_eq!(which(), (Previewer::Old("preview".into()), None), "for a later FinalTools");
        manifest("preview", 2, PREVIEWS);
        assert_eq!(which(), (Previewer::Here, Some("preview".into())));
        off("preview");
        assert_eq!(which(), (Previewer::Off("preview".into()), None));
        manifest("b-view", 2, PREVIEWS);
        manifest("a-view", 2, PREVIEWS);
        assert_eq!(which(), (Previewer::Here, Some("a-view".into())), "one that may run goes before one that is off");
        assert_eq!(native(&data, Limits::default()).other_previewer().as_deref(), Some("a-view"));
        off("");
        assert_eq!(which(), (Previewer::Here, Some("preview".into())), "of several this one");
        assert_eq!(native(&data, Limits::default()).other_previewer(), None);
        off("a-view\nb-view\npreview");
        assert_eq!(which(), (Previewer::Off("preview".into()), None));
        std::fs::remove_dir_all(data.join("plugins").join("preview")).unwrap();
        assert_eq!(which(), (Previewer::Missing, None), "another is not switched on under this one's name");
        LIVE.with(|l| *l.borrow_mut() = None);
        gone(&data);
    }

    #[test]
    fn what_is_late_takes_nothing_from_the_file_handed_last() {
        let shared = Shared::default();
        let says = |number, why: &str| shared.say(number, || Err(why.to_string()));
        shared.handed.store(1, Ordering::Release);
        assert!(says(1, "a"), "the window is woken");
        shared.handed.store(2, Ordering::Release);
        assert!(!says(2, "b") && !says(1, "a, late"));
        assert_eq!(shared.take(), Some((2, Err("b".to_string()))));
        assert!(!says(1, "a, later still"));
        assert_eq!(shared.take(), None);
        assert!(says(2, "b again"));
    }

    /// While the plug-in starts only the newest file waits, an answer about one before counts for nothing, and the same file again
    /// is not asked for again.
    #[test]
    fn only_the_file_that_is_wanted_now_counts() {
        let data = echo("preview-newest", PREVIEWS);
        let woken = Arc::new(AtomicUsize::new(0));
        let count = woken.clone();
        let wake: Wake = Arc::new(move || {
            count.fetch_add(1, Ordering::AcqRel);
        });
        let mut p = Plugins::new(Box::new(Installed::scan(&data, Limits::default())), wake);
        assert_eq!((p.previewer(), p.preview_shows()), (Previewer::Here, Shows::Nothing));
        p.preview(file("a.txt"));
        p.preview(file("b.txt"));
        assert!(matches!(p.preview_shows(), Shows::Waits(_)));
        let window = shows(&mut p, "c.txt");
        // The process may have been quick enough for one before.
        let first = told(&data);
        assert!(first.is_sorted() && first.last().is_some_and(|t| t == "c.txt"), "{first:?}");
        assert!(woken.load(Ordering::Acquire) > 0);
        assert!(p.in_use("echo") && !p.is_open(), "it is not changed unasked meanwhile");
        p.preview(file("late-300.txt"));
        soon("it was handed that", || told(&data).len() == first.len() + 1);
        assert!(matches!(p.preview_shows(), Shows::Waits(_)), "what was of the file before is not of this one");
        p.preview(file("none"));
        seen(&mut p, "its reason", |p| p.preview_shows() == Shows::Trouble("这个文件读不了".into()));
        std::thread::sleep(Duration::from_millis(500));
        p.poll();
        assert!(matches!(p.preview_shows(), Shows::Trouble(_)), "the late answer is of another file");
        assert_eq!(shows(&mut p, "d.txt"), window);
        p.preview(file("d.txt"));
        assert_eq!((p.preview_shows(), p.running().len()), (Shows::Window(window), 1));
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(told(&data)[first.len()..], ["late-300.txt", "none", "d.txt"]);
        drop(p);
        gone(&data);
    }

    /// The plug-in shows a window of its own or of a program it started, and no other; one that goes is not shown on.
    #[test]
    fn a_window_that_is_not_the_plug_in_s_is_not_shown() {
        use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_POPUP};
        // SAFETY: a class of Windows' own, and a window that is destroyed below, on this thread.
        let strange = unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), windows::core::w!("STATIC"), None, WS_POPUP, 0, 0, 10, 10, None, None, None, None) }.unwrap();
        let data = echo("preview-windows", PREVIEWS);
        let mut p = begun(&data);
        let own = shows(&mut p, "a.txt");
        assert_eq!(p.preview_plugin(), Some("echo"));
        fails(&mut p, &format!("stranger-{}", strange.0 as usize), NOT_ITS_OWN.s());
        fails(&mut p, "stranger-1", NOT_ITS_OWN.s());
        fails(&mut p, "active", NOT_ITS_OWN.s());
        assert_ne!(shows(&mut p, "child"), own);
        shows(&mut p, "brief");
        seen(&mut p, "its program ended", |p| p.preview.news || matches!(p.preview_shows(), Shows::Trouble(_)));
        assert_eq!(p.preview_shows(), Shows::Trouble(WINDOW_GONE.to_string()));
        seen(&mut p, "the window is told so", |p| p.preview.wanted.as_ref().is_some_and(|w| matches!(w.now, Now::Trouble(..))));
        assert_eq!(shows(&mut p, "b.txt"), own);
        drop(p);
        // SAFETY: made above.
        unsafe { DestroyWindow(strange) }.unwrap();
        gone(&data);
    }

    /// However often it crashes, the next file starts it again, and only that: nothing else is told, and the file it crashed over is
    /// not tried in a loop.
    #[test]
    fn a_crash_is_over_with_the_next_file() {
        for kind in [PREVIEWS, KEPT] {
            let data = echo(&format!("preview-crash-{}", kind.len()), kind);
            let mut p = begun(&data);
            p.background.slow_restarts();
            for _ in 0..5 {
                p.preview(None);
                fails(&mut p, "crash", CRASHED.s());
                p.preview(file("crash"));
                assert!(p.running().is_empty(), "not at once");
            }
            shows(&mut p, "a.txt");
            assert_eq!(told(&data), ["crash", "crash", "crash", "crash", "crash", "a.txt"]);
            assert!(p.take_said().is_empty());
            // The next is given to it before anyone knows that it is gone.
            p.preview(file("crash"));
            soon("it was handed that", || told(&data).len() == 7);
            shows(&mut p, "b.txt");
            assert!(p.running().len() == 1 && p.take_said().is_empty());
            drop(p);
            gone(&data);
        }
    }

    #[test]
    fn the_same_file_is_tried_again_a_few_times_when_it_is_asked_for() {
        let data = echo("preview-again", PREVIEWS);
        let mut p = begun(&data);
        p.preview.times.again = [Duration::ZERO, Duration::from_millis(50), Duration::ZERO];
        for _ in 0..20 {
            p.preview(file("none"));
            seen(&mut p, "it said why", |p| matches!(p.preview_shows(), Shows::Trouble(_)));
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(told(&data), ["none"; 4]);
        drop(p);
        gone(&data);
    }

    /// A process that hangs over a file is found out when that one is late, however many are selected after it, and the last of
    /// them is shown by another process.
    #[test]
    fn one_that_hangs_is_found_out_though_other_files_are_selected() {
        let data = echo("preview-hangs", KEPT);
        let mut p = begun(&data);
        p.background.slow_restarts();
        shows(&mut p, "a.txt");
        let first = p.preview.run;
        p.preview.times.answers = Duration::from_secs(2);
        p.preview(None);
        p.preview(file("b.txt"));
        seen(&mut p, "b.txt", |p| matches!(p.preview_shows(), Shows::Window(_)));
        p.preview(file("hang"));
        soon("it was handed that", || told(&data).last().is_some_and(|t| t == "hang"));
        let since = Instant::now();
        for n in 0..12 {
            let until = since + Duration::from_millis(150 * (n + 1));
            p.preview(file(&format!("c{n}.txt")));
            while Instant::now() < until {
                p.poll();
                assert!(!matches!(p.preview_shows(), Shows::Trouble(_)), "it was never handed that");
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        seen(&mut p, "it is stopped", |p| p.preview.run != first);
        p.preview.times.answers = ANSWERS;
        seen(&mut p, "another shows it", |p| matches!(p.preview_shows(), Shows::Window(_)));
        assert!(since.elapsed() < Duration::from_secs(8), "{:?}", since.elapsed());
        assert_ne!(p.preview.run, first);
        assert_eq!(told(&data).last().map(String::as_str), Some("c11.txt"));
        drop(p);
        gone(&data);
    }

    /// Nor does it help one that hangs that no file is selected now and then: it has the time for one file, all in all.
    #[test]
    fn one_that_hangs_is_found_out_though_the_preview_is_over_again_and_again() {
        let data = echo("preview-hangs-on", KEPT);
        let mut p = begun(&data);
        p.background.slow_restarts();
        shows(&mut p, "a.txt");
        let first = p.preview.run;
        p.preview.times.answers = Duration::from_secs(2);
        p.preview.times.lets_go = Duration::from_millis(700);
        p.preview(file("hang"));
        soon("it was handed that", || told(&data).last().is_some_and(|t| t == "hang"));
        let since = Instant::now();
        for n in 0.. {
            p.preview(if n % 2 == 0 { None } else { file(&format!("c{n}.txt")) });
            let until = Instant::now() + Duration::from_millis(200);
            while Instant::now() < until {
                p.poll();
                std::thread::sleep(Duration::from_millis(5));
            }
            if p.preview.run != first && p.preview.run != 0 {
                break;
            }
            assert!(since.elapsed() < Duration::from_secs(8), "it hangs on");
        }
        p.preview.times.answers = ANSWERS;
        shows(&mut p, "b.txt");
        drop(p);
        gone(&data);
    }

    /// One that let go of the file has its time for whatever else it is at, however long that takes.
    #[test]
    fn what_is_done_after_the_preview_is_not_cut_short() {
        let data = echo("preview-then-asked", r#","previews":true,"answers":{"attached":2000}"#);
        let mut p = begun(&data);
        shows(&mut p, "a.txt");
        let run = p.preview.run;
        p.preview.times.lets_go = Duration::from_millis(300);
        p.preview(None);
        let look = answers::Look { visible: true, free: true, text: "", attached: Some("slow 1200"), bare: false, recognized: false, sum: false };
        // Ahead of the clock its answers are timed by.
        p.answers_settle(&look, Instant::now() + Duration::from_secs(60));
        seen(&mut p, "its answer", |p| p.rows("", 8).shown == 1);
        assert_eq!((p.preview.run, p.running().len()), (run, 1), "the same process");
        assert_eq!(told(&data), ["a.txt", "over"]);
        drop(p);
        gone(&data);
    }

    /// One late look finds both: the process hangs, and the file after that is late too. It was never handed that, and another
    /// process shows it.
    #[test]
    fn a_file_that_was_never_handed_on_is_shown_though_it_is_late() {
        let data = echo("preview-late-look", KEPT);
        let mut p = begun(&data);
        p.background.slow_restarts();
        shows(&mut p, "a.txt");
        let first = p.preview.run;
        p.preview.times.answers = Duration::from_millis(500);
        p.preview(file("hang"));
        soon("it was handed that", || told(&data).last().is_some_and(|t| t == "hang"));
        p.preview(file("b.txt"));
        std::thread::sleep(Duration::from_millis(1_200));
        p.poll();
        p.preview.times.answers = ANSWERS;
        seen(&mut p, "another shows it", |p| matches!(p.preview_shows(), Shows::Window(_)));
        assert_ne!(p.preview.run, first);
        drop(p);
        gone(&data);
    }

    /// A call for a file gives way to a later one and to the end of the preview, whatever else waits between them.
    #[test]
    fn of_the_files_that_wait_the_last_is_handed_on() {
        let of = |number| Call::Preview(File { number, folder: false, path: Vec::new() });
        let mut waiting = VecDeque::from([of(1), Call::Input("x".into()), of(2), Call::PreviewOver, of(3), Call::Shown]);
        let mut handed = Vec::new();
        while let Some(call) = waiting.pop_front() {
            if !gives_way(&call, &waiting) {
                handed.push(match call {
                    Call::Preview(f) => f.number.to_string(),
                    Call::Input(text) => text,
                    Call::Shown => "shown".into(),
                    _ => "over".into(),
                });
            }
        }
        assert_eq!(handed, ["x", "3", "shown"]);
    }

    /// One that only says nothing goes on, one that hangs is stopped; the next file is shown either way.
    #[test]
    fn no_answer_is_trouble_until_the_next_file() {
        let data = echo("preview-silent", KEPT);
        let mut p = begun(&data);
        p.background.slow_restarts();
        let run = |p: &Plugins| p.preview.run;
        shows(&mut p, "a.txt");
        let first = run(&p);
        p.preview.times.answers = Duration::from_secs(1);
        fails(&mut p, "silent", NO_ANSWER.s());
        fails(&mut p, "hang", NO_ANSWER.s());
        seen(&mut p, "it is stopped", |p| p.running().is_empty());
        assert_eq!(p.preview_shows(), Shows::Trouble(NO_ANSWER.to_string()));
        // The first window of a program may take its time.
        p.preview.times.answers = ANSWERS;
        shows(&mut p, "b.txt");
        assert_ne!(run(&p), first);
        p.preview.times.answers = Duration::from_secs(2);
        // An answer that comes late is one all the same.
        shows(&mut p, "late-4000");
        // Nor does one that hangs hold a file once the preview is over.
        p.preview.times.lets_go = Duration::from_millis(100);
        p.preview(file("hang"));
        soon("it was handed that", || told(&data).last().is_some_and(|t| t == "hang"));
        p.preview(None);
        seen(&mut p, "it is stopped", |p| p.running().is_empty());
        assert_eq!((p.preview_shows(), p.take_said()), (Shows::Nothing, vec![]));
        drop(p);
        gone(&data);
    }

    /// It hears once that the preview is over. One kept in the background goes on, and one that is not is there for the next file for
    /// a while; then it ends by itself, but not under an open panel.
    #[test]
    fn a_preview_that_is_over_leaves_nothing_behind() {
        let data = echo("preview-over", KEPT);
        let mut p = begun(&data);
        p.preview.times.lingers = Duration::from_millis(200);
        shows(&mut p, "a.txt");
        p.preview(None);
        p.preview(None);
        seen(&mut p, "it is left", |p| p.preview.run == 0);
        soon("it holds up nothing", || !p.busy());
        assert_eq!((told(&data), p.running().len()), (vec!["a.txt".to_string(), "over".into()], 1));
        drop(p);
        gone(&data);

        let data = echo("preview-over-ends", PREVIEWS);
        let mut p = begun(&data);
        assert!(p.running().is_empty(), "it is started for the first file");
        shows(&mut p, "a.txt");
        let run = p.preview.run;
        p.preview(None);
        assert_eq!(p.preview_shows(), Shows::Nothing);
        soon("it holds up nothing", || !p.busy());
        shows(&mut p, "b.txt");
        assert_eq!(p.preview.run, run, "the same process");
        p.preview.times.lingers = Duration::from_millis(200);
        // Its panel is in the same process, which is not ended under it.
        assert!(p.open_row(0, "echo").is_some());
        p.preview(None);
        seen(&mut p, "it is left", |p| p.preview.run == 0);
        assert_eq!((p.is_open(), p.running().len()), (true, 1));
        p.close();
        soon("it ends with that", || !p.runs("echo"));
        shows(&mut p, "c.txt");
        p.preview(None);
        seen(&mut p, "it ends", |p| p.running().is_empty());
        soon("by itself", || !p.runs("echo"));
        assert_eq!(told(&data), ["a.txt", "over", "b.txt", "over", "c.txt", "over"]);
        assert!(kept::folder_of(&data, "echo").is_dir() && p.take_said().is_empty());
        drop(p);
        gone(&data);
    }

    /// One that shows files and is asked about the text as well does both in one process, which goes on until neither needs it.
    #[test]
    fn a_process_that_is_asked_as_well_ends_when_neither_needs_it() {
        let data = echo("preview-asked", r#","previews":true,"answers":{"attached":2000,"typed":"latin"}"#);
        let mut p = begun(&data);
        p.preview.times.lingers = Duration::from_millis(200);
        let look = |visible| answers::Look { visible, free: true, text: "answer love", attached: None, bare: true, recognized: false, sum: false };
        // Ahead of the clock its answers are timed by, however long the program takes to start.
        let (now, later) = (Instant::now() + Duration::from_secs(60), Duration::from_secs);
        let asked = |p: &mut Plugins| {
            p.text_changed("answer love");
            p.answers_settle(&look(true), now);
            p.answers_settle(&look(true), now + later(1));
            seen(p, "an answer", |p| p.rows("answer love", 8).shown == 1);
        };
        shows(&mut p, "a.txt");
        let run = p.preview.run;
        asked(&mut p);
        assert_eq!((p.preview.run, p.running().len()), (run, 1), "the same process");
        // Nobody asks any more, and it still shows the file.
        p.answers_settle(&look(false), now + later(2));
        p.answers_settle(&look(false), now + later(60));
        assert!(matches!(p.preview_shows(), Shows::Window(_)) && p.running().len() == 1);
        // The other way round: the next question may come, and the preview is over.
        asked(&mut p);
        p.preview(None);
        seen(&mut p, "it is left", |p| p.preview.run == 0);
        assert_eq!(p.running().len(), 1);
        shows(&mut p, "b.txt");
        assert_eq!(p.preview.run, run, "the same process");
        p.preview(None);
        seen(&mut p, "it is left again", |p| p.preview.run == 0);
        p.answers_settle(&look(false), now + later(61));
        assert_eq!(p.running().len(), 1);
        p.answers_settle(&look(false), now + later(120));
        assert!(p.running().is_empty());
        soon("by itself", || !p.runs("echo"));
        assert_eq!(told(&data), ["a.txt", "over", "b.txt", "over"]);
        assert!(p.take_said().is_empty());
        drop(p);
        gone(&data);
    }

    /// While the store changes the plug-in the file waits, and the new one is given it; without any there is nothing to be seen.
    #[test]
    fn the_file_goes_to_the_plug_in_that_is_there_after_a_change() {
        let data = echo("preview-update", PREVIEWS);
        let mut p = Plugins::scanned_with(app_scan(&data), quiet(), System::real());
        shows(&mut p, "a.txt");
        assert!(p.withdraw("echo").1, "nothing of it is left");
        assert!(matches!(p.preview_shows(), Shows::Waits(_)) && p.running().is_empty());
        p.preview(file("b.txt"));
        assert!(p.running().is_empty(), "not before it is changed");
        assert!(p.rescan());
        rescanned(&mut p);
        shows(&mut p, "b.txt");
        // The person ends it: that holds until the next file.
        let _ = p.end_plugin("echo");
        seen(&mut p, "it ends", |p| !p.runs("echo"));
        assert_eq!(p.preview_shows(), Shows::Trouble(STOPPED.to_string()));
        shows(&mut p, "c.txt");
        // Switched off.
        assert!(p.withdraw("echo").1);
        std::fs::write(data.join("plugins").join(DISABLED_FILE), "echo").unwrap();
        assert!(p.rescan());
        rescanned(&mut p);
        assert_eq!((p.preview_shows(), p.running().len()), (Shows::Nothing, 0));
        // And on again, with the file still selected.
        std::fs::write(data.join("plugins").join(DISABLED_FILE), "").unwrap();
        assert!(p.rescan());
        rescanned(&mut p);
        shows(&mut p, "c.txt");
        assert_eq!(told(&data), ["a.txt", "b.txt", "c.txt", "c.txt"]);
        drop(p);
        gone(&data);
    }

    #[test]
    fn a_file_in_the_log_has_no_name() {
        let f = File { number: 7, folder: false, path: "secret".encode_utf16().collect() };
        assert_eq!(format!("{:?} {:?}", f, Call::Preview(f.clone())), "File(7, false) Preview(File(7, false))");
    }
}
