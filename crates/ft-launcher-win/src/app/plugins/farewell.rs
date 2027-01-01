//! What stands before the removal of a plug-in that has something to say about it (`docs/08-plugins/store.md`, section 5): its
//! own program is started, says what stays behind and asks what there is to ask in a window of its own, and answers whether it
//! is to go. A plug-in that runs is not ended for that: the person closes it first. One that cannot be asked is not in the way
//! of its removal: the person is told what its manifest has for this, and decides without it.
//!
//! The uninstaller of FinalTools goes the same way for every plug-in, before it takes any file away ([`before_uninstall`]).

use ft_prefs_core::groups::{Group, Value};
use windows::core::{w, HRESULT, HSTRING, PCWSTR};
use windows::Win32::Foundation::S_OK;
use windows::Win32::UI::Controls::{TaskDialogIndirect, TASKDIALOGCONFIG, TASKDIALOG_BUTTON, TDCBF_CANCEL_BUTTON, TDF_ALLOW_DIALOG_CANCELLATION, TDF_CALLBACK_TIMER, TDM_CLICK_BUTTON, TDN_TIMER};
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, PostMessageW, IDCANCEL, IDOK, IDRETRY, MB_DEFBUTTON2, MB_ICONWARNING, MB_OKCANCEL, MB_RETRYCANCEL, MB_SETFOREGROUND, MESSAGEBOX_RESULT, MESSAGEBOX_STYLE};

use super::*;
use crate::app::{appearance, setup};
use crate::centre::plugins::{Leaving, LeavingNow};

/// One that is to be removed, until it is known whether it goes.
pub(super) struct Farewell {
    id: String,
    name: String,
    /// What its manifest had when it was begun.
    told: String,
    asking: Asking,
    stop: Stop,
    step: Leaving,
}

/// One time a plug-in is asked, told from every other by its number: what the program of one taken back still says is nobody's
/// answer to the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Asking(u64);

impl Asking {
    fn new() -> Asking {
        static LAST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        Asking(LAST.fetch_add(1, Ordering::Relaxed))
    }
}

impl Farewell {
    #[cfg(test)]
    pub(super) fn of(id: &str) -> Farewell {
        Farewell { id: id.into(), name: id.into(), told: String::new(), asking: Asking::new(), stop: Stop::default(), step: Leaving::Asked }
    }

    pub(super) fn is_of(&self, id: &str) -> bool {
        self.id == id
    }

    pub(super) fn now(&self) -> LeavingNow {
        LeavingNow { id: self.id.clone(), step: self.step.clone() }
    }

    /// It gave no answer, or the person waits for none: they decide.
    fn unheard(&mut self) {
        self.step = Leaving::Unheard(text::unheard(&self.name, &self.told));
    }
}

/// What came of asking a plug-in.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Said {
    Goes,
    Stays,
    /// It gave no answer: it did not start, hung, or ended without one.
    Nothing(String),
}

/// Whether the program of plug-in `id` runs, if it is one that is not ended for the store's sake: to update it, or to remove it.
pub(super) fn is_kept_by_running(id: &str, removal: bool) -> bool {
    let holds = with_live(|l| {
        let found = l.found.iter().find(|f| f.id == id)?;
        Some(found.plugin.as_ref().is_ok_and(|p| p.close_first) || removal && found.removal.is_some())
    });
    holds.flatten().unwrap_or(false) && runs(id)
}

#[cfg(not(test))]
fn runs(id: &str) -> bool {
    crate::app::with(|a| a.plugins.runs(id)).unwrap_or(true)
}

#[cfg(not(test))]
fn dark() -> bool {
    crate::app::with(|a| a.plugins.dark).unwrap_or(false)
}

#[cfg(test)]
thread_local! {
    /// The plug-in that runs.
    pub(super) static RUNS: std::cell::Cell<&'static str> = const { std::cell::Cell::new("") };
}

#[cfg(test)]
fn runs(id: &str) -> bool {
    RUNS.with(|r| r.get() == id)
}

#[cfg(test)]
fn dark() -> bool {
    true
}

/// 移除 for plug-in `id`: at once for one that has nothing to say, else as this module tells. Unless `confirmed` the page asked
/// nothing, since this one asks itself.
pub(super) fn begin(id: &str, confirmed: bool) {
    let found = with_live(|l| {
        let found = l.found.iter().find(|f| f.id == id)?;
        Some((found.removal.clone()?, name_of(found)))
    });
    let Some((told, name)) = found.flatten() else {
        // It has nothing to say any more: the page, drawn anew, asks before anything goes.
        return if confirmed { remove(id) } else { changed() };
    };
    if with_live(|l| l.job.is_some() || l.is_getting(id) || l.farewell.is_some()).unwrap_or(true) {
        with_live(|l| l.say_of(id, false, text::BUSY));
        return;
    }
    if runs(id) {
        with_live(|l| l.say_of(id, false, to_close(found_in(l, id), text::close_to_remove(&name))));
        return;
    }
    let started = with_live(|l| {
        l.unsaid(Some(id));
        let mut farewell = Farewell { id: id.to_string(), name, told, asking: Asking::new(), stop: Stop::default(), step: Leaving::Asked };
        if !ask(l, &farewell) {
            farewell.unheard();
        }
        l.farewell = Some(farewell);
    });
    if started.is_some() {
        changed();
    }
}

fn found_in<'a>(l: &'a Live, id: &str) -> Option<&'a Found> {
    l.found.iter().find(|f| f.id == id)
}

/// `line` asks the person to close the plug-in `found`: where it may be running, too, if that is not a window.
fn to_close(found: Option<&Found>, line: String) -> String {
    if found.is_some_and(|f| f.plugin.as_ref().is_ok_and(|p| p.may_stay)) { text::or_in_the_taskbar(&line) } else { line }
}

/// What is said where plug-in `id`, called `name`, is not updated because it runs.
pub(super) fn close_to_update(l: &Live, id: &str, name: &str) -> String {
    to_close(found_in(l, id), text::close_to_update(name))
}

fn name_of(found: &Found) -> String {
    found.plugin.as_ref().map_or_else(|_| found.id.clone(), |p| super::name_of(p).to_string())
}

/// Has the plug-in asked on a thread of its own. False when it cannot be: it does not load, or it may not run.
fn ask(l: &Live, farewell: &Farewell) -> bool {
    let (id, asking) = (&farewell.id, farewell.asking);
    let Some(launch) = Launch::of(l, id) else {
        log(&format!("plugins: {id} cannot say anything before its removal: it does not load or may not run"));
        return false;
    };
    let (stop, mailbox, cancel, hwnd) = (farewell.stop.clone(), l.mailbox.clone(), l.cancel.clone(), l.hwnd);
    log(&format!("plugins: {id} is asked before its removal"));
    let work = move || deliver(&mailbox, &cancel, hwnd, Arrived::Farewell(asking, launch.ask(&stop)));
    std::thread::Builder::new().name("ft-plugins-farewell".into()).spawn(work).map_err(|e| log(&format!("plugins: a thread to ask {id} could not start ({e})"))).is_ok()
}

/// The program to ask.
struct Launch {
    exe: PathBuf,
    folder: PathBuf,
    dark: bool,
}

impl Launch {
    fn of(l: &Live, id: &str) -> Option<Launch> {
        let found = l.found.iter().find(|f| f.id == id).filter(|f| l.record_known && f.may_run(&l.record))?;
        Launch::in_folders(&l.plugins_dir, found, dark())
    }

    fn in_folders(plugins_dir: &Path, found: &Found, dark: bool) -> Option<Launch> {
        let entry = &found.plugin.as_ref().ok()?.entry;
        Some(Launch { exe: install::plugin_dir(plugins_dir, &found.id).join(entry), folder: kept::folder_of(plugins_dir.parent()?, &found.id), dark })
    }

    /// Starts the program and waits for its answer, as long as the person takes: only [`Stop`] ends that. It is gone when this
    /// returns.
    fn ask(&self, stop: &Stop) -> Said {
        let said = self.answer(stop).unwrap_or_else(|fault| if stop.is_stopped() { Said::Stays } else { Said::Nothing(format!("{fault:?}")) });
        stop.stop();
        if !stop.is_gone(STOP_WITHIN) {
            log(&format!("plugins: {} has not ended after its answer", self.exe.display()));
        }
        said
    }

    /// The same with the person told meanwhile where the question is, so that they need not wait for one that says nothing.
    fn ask_beside(&self, name: &str, person: &mut dyn Person) -> Option<Said> {
        let stop = Stop::default();
        let (tell, said) = mpsc::channel();
        std::thread::scope(|s| {
            let work = || tell.send(self.ask(&stop));
            std::thread::Builder::new().name("ft-plugins-farewell".into()).spawn_scoped(s, work).ok()?;
            // What it said before the person gave up on it stands.
            let said = person.waits(text::asked_there(name), &said).or_else(|| said.try_recv().ok());
            stop.stop();
            said
        })
    }

    fn answer(&self, stop: &Stop) -> Result<Said, Fault> {
        let (woken, wake) = mpsc::channel();
        let wake_up: Wake = Arc::new(move || {
            let _ = woken.send(());
        });
        let mut plugin = Native::start(&self.exe, &self.folder, self.dark, None, Limits::default(), stop.clone(), wake_up)?;
        let mut came = plugin.removing()?;
        let go = loop {
            if let Some(go) = came.iter().find_map(|a| if let Action::Removal { go } = a { Some(*go) } else { None }) {
                break go;
            }
            wait(&wake, plugin.due());
            came = plugin.more()?;
        };
        // It answered: what it still writes on its way out is waited for, and however it ends, the answer stands.
        let mut last = plugin.close();
        while last.is_ok() && plugin.at_work() {
            wait(&wake, plugin.due());
            last = plugin.more();
        }
        Ok(if go { Said::Goes } else { Said::Stays })
    }
}

/// Until the plug-in sent something, or it is time to look.
fn wait(wake: &mpsc::Receiver<()>, due: Option<Instant>) {
    // The sender is the plug-in's own reader, which stays for as long as it is asked.
    let _ = match due {
        Some(at) => wake.recv_timeout(at.saturating_duration_since(Instant::now())),
        None => wake.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected),
    };
}

/// The plug-in gave its answer, or none.
pub(super) fn came(asking: Asking, said: Said) {
    with_live(|l| {
        // Taken back meanwhile.
        let Some(farewell) = l.farewell.as_mut().filter(|f| f.asking == asking && f.step == Leaving::Asked) else { return };
        log(&format!("plugins: {} before its removal: {said:?}", farewell.id));
        match said {
            Said::Goes => farewell.step = Leaving::Goes,
            Said::Stays => stays(l),
            Said::Nothing(_) => farewell.unheard(),
        }
    });
}

/// It is not removed after all.
fn stays(l: &mut Live) {
    if let Some(f) = l.farewell.take() {
        f.stop.stop();
        l.say_of(&f.id, true, text::not_removed(&f.name));
    }
}

/// The person does not wait for plug-in `id`: its program is ended, and they decide without it.
pub(super) fn wait_no_longer(id: &str) {
    with_live(|l| {
        let Some(farewell) = l.farewell.as_mut().filter(|f| f.is_of(id) && f.step == Leaving::Asked) else { return };
        farewell.stop.stop();
        farewell.unheard();
    });
    changed();
}

/// The person decided without plug-in `id`: to remove it though it could not be asked, or to let it be.
pub(super) fn decide(id: &str, go: bool) {
    with_live(|l| {
        let Some(farewell) = l.farewell.as_mut().filter(|f| f.is_of(id)) else { return };
        match farewell.step {
            Leaving::Unheard(_) if go => farewell.step = Leaving::Goes,
            // Its data may be gone already: taking it back would come too late, and the page has no 取消 for it.
            Leaving::Goes => {}
            _ if !go => stays(l),
            _ => {}
        }
    });
    go_on();
}

/// The one that is to go does, once no step of the store is under way.
pub(super) fn go_on() {
    let goes = with_live(|l| l.farewell.take_if(|f| f.step == Leaving::Goes && l.job.is_none()));
    let Some(Farewell { id, name, .. }) = goes.flatten() else { return };
    // Opened while it was asked.
    if runs(&id) {
        with_live(|l| l.say_of(&id, false, to_close(found_in(l, &id), text::close_to_remove(&name))));
        return;
    }
    remove(&id);
}

/// The program ends: nobody is asked any more.
pub(super) fn stop(l: &mut Live) {
    if let Some(f) = l.farewell.take() {
        f.stop.stop();
    }
}

/// `finaltools.exe --before-uninstall`, from the uninstaller while every file is still there: whether FinalTools is to go. No
/// running copy is asked and no log written: a FinalTools that runs has both.
pub fn before_uninstall(data_dir: &Path) -> bool {
    // SAFETY: set once, before any window exists.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let Ok(data_dir) = std::path::absolute(data_dir) else { return true };
    crate::language::apply(setup::language_to_come(&data_dir));
    let dark = matches!(setup::group(&data_dir, Group::Preferences), Value::Preferences(p) if appearance::dark(&p, crate::theme::system(), None));
    all_go(&data_dir, dark, &crate::front::any_runs_from, &mut Boxes)
}

/// The person at the uninstaller's run itself.
trait Person {
    /// To close a plug-in: whether to try again.
    fn closes(&mut self, line: String) -> bool;
    /// Whether to go on though a plug-in could not be asked.
    fn goes_on(&mut self, line: String) -> bool;
    /// While the plug-in is asked, until `said` has its answer: that, or what the person would rather; none when they wait no
    /// longer.
    fn waits(&mut self, line: String, said: &mpsc::Receiver<Said>) -> Option<Said>;
}

struct Boxes;

impl Boxes {
    fn shows(line: String, buttons: MESSAGEBOX_STYLE) -> MESSAGEBOX_RESULT {
        // SAFETY: a message box with no owner; the string outlives the call.
        unsafe { MessageBoxW(None, &HSTRING::from(line), w!("FinalTools"), buttons | MB_ICONWARNING | MB_SETFOREGROUND) }
    }
}

impl Person for Boxes {
    fn closes(&mut self, line: String) -> bool {
        Boxes::shows(line, MB_RETRYCANCEL) == IDRETRY
    }

    fn goes_on(&mut self, line: String) -> bool {
        Boxes::shows(line, MB_OKCANCEL | MB_DEFBUTTON2) == IDOK
    }

    fn waits(&mut self, line: String, said: &mpsc::Receiver<Said>) -> Option<Said> {
        /// 不再等待, which the box also presses itself once the answer is there.
        const NO_LONGER: i32 = 100;
        struct Wait<'a> {
            said: &'a mpsc::Receiver<Said>,
            answer: Option<Said>,
        }
        unsafe extern "system" fn look(hwnd: HWND, what: u32, _: WPARAM, _: LPARAM, data: isize) -> HRESULT {
            if what == TDN_TIMER.0 as u32 {
                // SAFETY: the `Wait` below, which outlives the box and is touched by nothing else while it is up.
                let wait = unsafe { &mut *(data as *mut Wait) };
                if wait.answer.is_none() {
                    // A thread that is gone without a word gave none.
                    wait.answer = match wait.said.try_recv() {
                        Ok(said) => Some(said),
                        Err(mpsc::TryRecvError::Empty) => None,
                        Err(mpsc::TryRecvError::Disconnected) => Some(Said::Nothing("gone".into())),
                    };
                    if wait.answer.is_some() {
                        // SAFETY: a message to the box itself, with no pointers.
                        let _ = unsafe { PostMessageW(Some(hwnd), TDM_CLICK_BUTTON.0 as u32, WPARAM(NO_LONGER as usize), LPARAM(0)) };
                    }
                }
            }
            S_OK
        }
        let (line, no_longer) = (HSTRING::from(line), HSTRING::from(text::WAIT_NO_LONGER.s()));
        let buttons = [TASKDIALOG_BUTTON { nButtonID: NO_LONGER, pszButtonText: PCWSTR(no_longer.as_ptr()) }];
        let mut wait = Wait { said, answer: None };
        let config = TASKDIALOGCONFIG {
            cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
            dwFlags: TDF_CALLBACK_TIMER | TDF_ALLOW_DIALOG_CANCELLATION,
            dwCommonButtons: TDCBF_CANCEL_BUTTON,
            pszWindowTitle: w!("FinalTools"),
            pszContent: PCWSTR(line.as_ptr()),
            cButtons: buttons.len() as u32,
            pButtons: buttons.as_ptr(),
            nDefaultButton: IDCANCEL.0,
            pfCallback: Some(look),
            lpCallbackData: &raw mut wait as isize,
            ..Default::default()
        };
        let mut pressed = 0;
        // SAFETY: everything the structure points to outlives the call, which returns once the box is gone.
        let shown = unsafe { TaskDialogIndirect(&config, Some(&mut pressed), None, None) };
        if shown.is_ok() && pressed != NO_LONGER {
            return Some(Said::Stays);
        }
        wait.answer
    }
}

/// Whether every plug-in may go with FinalTools: the ones not to be ended are closed first, all of them before any is asked,
/// and then each with something to say has its word. The first that is to stay ends it.
fn all_go(data_dir: &Path, dark: bool, runs: &dyn Fn(&Path) -> bool, person: &mut dyn Person) -> bool {
    let plugins_dir = install::folder(data_dir);
    let found = install::scan(&StdFs, &plugins_dir).unwrap_or_default();
    let closed = |f: &Found, person: &mut dyn Person| {
        while runs(&install::plugin_dir(&plugins_dir, &f.id)) {
            if !person.closes(to_close(Some(f), text::close_to_uninstall(&name_of(f)))) {
                return false;
            }
        }
        true
    };
    let holds = |f: &&Found| f.removal.is_some() || f.plugin.as_ref().is_ok_and(|p| p.close_first);
    if !found.iter().filter(holds).all(|f| closed(f, person)) {
        return false;
    }
    let (record, known) = read_record(&data_dir.join(record::FILE));
    found.iter().all(|f| {
        let Some(told) = &f.removal else { return true };
        if !closed(f, person) {
            return false;
        }
        let launch = Launch::in_folders(&plugins_dir, f, dark).filter(|_| known && f.may_run(&record));
        let name = name_of(f);
        match launch.and_then(|l| l.ask_beside(&name, person)) {
            Some(Said::Goes) => true,
            Some(Said::Stays) => false,
            Some(Said::Nothing(_)) | None => person.goes_on(text::unheard_uninstall(&name, told)),
        }
    })
}

#[cfg(test)]
mod tests {
    use ft_plugin_core::manifest;

    use super::super::panel_tests::{echo_program, install_kind, store_over, temp_dir};
    use super::super::tests::wait_and_drain;
    use super::*;

    const TOLD: &str = "停用的项目会保持停用。";
    const ASKS: &str = r#","close_first":true,"removal":"停用的项目会保持停用。""#;

    /// `echo`, which asks before its removal and does then as `how` says, on 我的扩展.
    fn installed(name: &str, how: &str) -> PathBuf {
        let data = temp_dir(name);
        store_over(&data);
        put(&data, "echo", how, ASKS);
        RUNS.set("");
        read_again(&data);
        data
    }

    fn put(data: &Path, id: &str, how: &str, kind: &str) {
        install_kind(data, id, &std::fs::read(echo_program()).unwrap(), kind);
        let folder = kept::folder_of(data, id);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("on-removing.txt"), how).unwrap();
    }

    fn read_again(data: &Path) {
        with_live(|l| l.record = read_record(&data.join(record::FILE)).0);
        rescan();
    }

    fn there(data: &Path) -> bool {
        data.join("plugins").join("echo").join("p.exe").exists()
    }

    fn line() -> String {
        current().unwrap().line()
    }

    fn leaving() -> Option<LeavingNow> {
        current().unwrap().leaving
    }

    fn done(data: &Path) {
        LIVE.with(|l| *l.borrow_mut() = None);
        RUNS.set("");
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn one_that_asks_goes_only_after_its_own_answer() {
        for how in ["", "later"] {
            let data = installed(&format!("farewell-goes-{how}"), how);
            assert!(current().unwrap().installed[0].asks);
            act(PluginsAct::Remove("echo".into()));
            assert_eq!(leaving(), Some(LeavingNow { id: "echo".into(), step: Leaving::Asked }));
            assert!(there(&data), "nothing is done before the answer");
            wait_and_drain();
            assert_eq!((there(&data), leaving(), line()), (false, None, text::removed("echo 插件")), "{how}");
            done(&data);
        }
    }

    #[test]
    fn one_that_is_to_stay_does() {
        let data = installed("farewell-stays", "stay");
        act(PluginsAct::Remove("echo".into()));
        wait_and_drain();
        assert_eq!((there(&data), leaving(), line()), (true, None, text::not_removed("echo 插件")));
        // Asked anew the next time.
        std::fs::write(kept::folder_of(&data, "echo").join("on-removing.txt"), "").unwrap();
        act(PluginsAct::Remove("echo".into()));
        wait_and_drain();
        assert!(!there(&data));
        done(&data);
    }

    /// Without an answer the person is told what the manifest has for it, and nothing goes until they say so.
    #[test]
    fn one_that_gives_no_answer_goes_only_when_the_person_says_so() {
        let data = installed("farewell-exits", "exit");
        let unheard = || Some(LeavingNow { id: "echo".into(), step: Leaving::Unheard(text::unheard("echo 插件", TOLD)) });
        act(PluginsAct::Remove("echo".into()));
        wait_and_drain();
        assert_eq!((there(&data), leaving()), (true, unheard()));
        act(PluginsAct::Leave("other".into(), true));
        assert_eq!((there(&data), leaving()), (true, unheard()), "another's answer");
        act(PluginsAct::Leave("echo".into(), false));
        assert_eq!((there(&data), leaving(), line()), (true, None, text::not_removed("echo 插件")));
        act(PluginsAct::Remove("echo".into()));
        wait_and_drain();
        act(PluginsAct::Leave("echo".into(), true));
        assert_eq!((there(&data), leaving()), (false, None));
        done(&data);
    }

    /// One that says nothing at all is not waited for longer than the person wants, and its late word counts for nothing.
    #[test]
    fn taking_the_removal_back_ends_the_one_that_is_asked() {
        let data = installed("farewell-silent", "silent");
        act(PluginsAct::Remove("echo".into()));
        let stop = with_live(|l| l.farewell.as_ref().unwrap().stop.clone()).unwrap();
        let until = Instant::now() + Duration::from_secs(20);
        while stop.memory().is_none() {
            assert!(Instant::now() < until, "it never started");
            std::thread::sleep(Duration::from_millis(10));
        }
        act(PluginsAct::Leave("echo".into(), true));
        assert!(there(&data) && leaving().is_some(), "it has the word: nothing to go on with");
        act(PluginsAct::Leave("echo".into(), false));
        assert_eq!((leaving(), line()), (None, text::not_removed("echo 插件")));
        wait_and_drain();
        assert!(stop.is_gone(Duration::ZERO), "its process went");
        assert_eq!((there(&data), leaving(), line()), (true, None, text::not_removed("echo 插件")));
        done(&data);
    }

    /// One that does not load or may not run is not started for it, and is not in the way.
    #[test]
    fn one_that_cannot_be_started_has_its_manifest_speak() {
        let broken = |data: &Path| {
            let file = data.join("plugins").join("echo").join(manifest::FILE);
            let text = std::fs::read_to_string(&file).unwrap().replace(r#""api":2"#, r#""api":1"#);
            std::fs::write(&file, text).unwrap();
        };
        // Another installation than the one the store put there.
        let hand = |data: &Path| std::fs::write(data.join("plugins").join("echo").join(install::MARK), b"2").unwrap();
        let gone = |data: &Path| std::fs::remove_file(data.join("plugins").join("echo").join("p.exe")).unwrap();
        for (case, spoil, name) in [("broken", &broken as &dyn Fn(&Path), "echo"), ("hand", &hand, "echo 插件"), ("gone", &gone, "echo")] {
            let data = installed(&format!("farewell-{case}"), "");
            spoil(&data);
            read_again(&data);
            act(PluginsAct::Remove("echo".into()));
            assert_eq!(leaving().map(|l| l.step), Some(Leaving::Unheard(text::unheard(name, TOLD))), "{case}");
            assert!(data.join("plugins").join("echo").exists());
            act(PluginsAct::Leave("echo".into(), true));
            assert!(!data.join("plugins").join("echo").exists(), "{case}");
            done(&data);
        }
    }

    /// Neither for its removal nor for an update is its program ended: the person closes it, and the version there goes on.
    #[test]
    fn one_that_runs_is_closed_by_the_person_first() {
        let data = installed("farewell-runs", "");
        let told: Rc<RefCell<Vec<String>>> = Rc::default();
        let of = told.clone();
        WITHDRAW.with(|w| *w.borrow_mut() = Some(Box::new(move |id| {
            of.borrow_mut().push(id.to_string());
            true
        })));
        RUNS.set("echo");
        act(PluginsAct::Remove("echo".into()));
        assert_eq!((there(&data), leaving(), line()), (true, None, text::close_to_remove("echo 插件")));
        act(PluginsAct::End("echo".into()));
        assert_eq!(line(), "", "said no longer once it is ended");
        let new = super::super::tests::package(&ft_plugin_core::manifest::Manifest { version: "0.2.0".into(), ..super::super::tests::manifest() });
        let package = package::read(&new).unwrap();
        let version = || with_live(|l| l.found[0].plugin.as_ref().unwrap().version.to_string()).unwrap();
        install_package(&package, "Echo");
        assert_eq!((version(), line()), ("0.1.0".into(), text::close_to_update("Echo")));
        assert!(told.borrow().is_empty(), "it was not told to end");
        RUNS.set("");
        install_package(&package, "Echo");
        assert_eq!(version(), "0.2.0");
        WITHDRAW.with(|w| *w.borrow_mut() = None);
        done(&data);
    }

    /// With no window to close, it is found by its icon.
    #[test]
    fn one_that_may_run_unseen_is_to_be_looked_for_in_the_taskbar() {
        let data = temp_dir("farewell-unseen");
        store_over(&data);
        put(&data, "echo", "", &format!(r#"{ASKS},"panel":false,"may_stay":true"#));
        RUNS.set("echo");
        read_again(&data);
        act(PluginsAct::Remove("echo".into()));
        assert_eq!((there(&data), line()), (true, text::or_in_the_taskbar(&text::close_to_remove("echo 插件"))));
        getting::get("echo", Version::parse("0.2.0").unwrap());
        assert_eq!(line(), text::or_in_the_taskbar(&text::close_to_update("echo 插件")));
        RUNS.set("");
        done(&data);
    }

    /// Opened again while it was asked: its answer does not end what the person does there now.
    #[test]
    fn one_opened_while_it_is_asked_is_not_ended() {
        let data = installed("farewell-opened", "");
        act(PluginsAct::Remove("echo".into()));
        RUNS.set("echo");
        wait_and_drain();
        assert_eq!((there(&data), leaving(), line()), (true, None, text::close_to_remove("echo 插件")));
        done(&data);
    }

    #[test]
    fn a_step_under_way_is_waited_for_and_one_is_asked_at_a_time() {
        let data = installed("farewell-busy", "");
        put(&data, "other", "", ASKS);
        read_again(&data);
        act(PluginsAct::Remove("echo".into()));
        act(PluginsAct::Remove("other".into()));
        assert_eq!((leaving().unwrap().id, line()), ("echo".into(), text::BUSY.to_string()));
        with_live(|l| l.job = Some(Job::Index));
        wait_and_drain();
        assert!(there(&data));
        assert_eq!(leaving().map(|l| l.step), Some(Leaving::Goes), "its answer came during another step");
        act(PluginsAct::Leave("echo".into(), false));
        assert_eq!(leaving().map(|l| l.step), Some(Leaving::Goes), "too late to take back");
        with_live(|l| l.job = None);
        go_on();
        assert!(!there(&data) && leaving().is_none() && data.join("plugins").join("other").exists());
        done(&data);
    }

    /// One that never answers is not in the way either: the person goes on without it, and is asked first.
    #[test]
    fn one_that_never_answers_is_gone_on_without() {
        let data = installed("farewell-no-longer", "silent");
        act(PluginsAct::AskToLeave("echo".into()));
        let stop = with_live(|l| l.farewell.as_ref().unwrap().stop.clone()).unwrap();
        act(PluginsAct::WaitNoLonger("echo".into()));
        let unheard = Some(LeavingNow { id: "echo".into(), step: Leaving::Unheard(text::unheard("echo 插件", TOLD)) });
        assert_eq!((there(&data), leaving()), (true, unheard.clone()));
        wait_and_drain();
        assert!(stop.is_gone(Duration::ZERO), "its process went");
        act(PluginsAct::WaitNoLonger("echo".into()));
        assert_eq!((there(&data), leaving()), (true, unheard), "nothing it says now counts");
        act(PluginsAct::Leave("echo".into(), true));
        assert_eq!((there(&data), leaving()), (false, None));
        done(&data);
    }

    /// What was said to a question that was taken back is no answer to the next one.
    #[test]
    fn a_late_answer_is_not_the_next_ones() {
        let data = installed("farewell-late", "silent");
        act(PluginsAct::AskToLeave("echo".into()));
        let first = with_live(|l| l.farewell.as_ref().unwrap().asking).unwrap();
        act(PluginsAct::Leave("echo".into(), false));
        act(PluginsAct::AskToLeave("echo".into()));
        for said in [Said::Goes, Said::Stays, Said::Nothing("ended".into())] {
            came(first, said);
            go_on();
            assert_eq!((there(&data), leaving()), (true, Some(LeavingNow { id: "echo".into(), step: Leaving::Asked })));
        }
        act(PluginsAct::Leave("echo".into(), false));
        wait_and_drain();
        done(&data);
    }

    /// Where the page asked nothing and there is nothing to be told any more, nothing goes. What the person confirmed does.
    #[test]
    fn one_that_no_longer_asks_is_asked_about_on_the_page() {
        let data = installed("farewell-no-more", "");
        let file = data.join("plugins").join("echo").join(manifest::FILE);
        std::fs::write(&file, "{").unwrap();
        read_again(&data);
        act(PluginsAct::AskToLeave("echo".into()));
        assert_eq!((file.exists(), leaving()), (true, None));
        act(PluginsAct::Remove("echo".into()));
        assert!(!file.exists());
        done(&data);
    }

    /// The person decides about the one that is there: no update puts another in its place meanwhile.
    #[test]
    fn one_that_is_asked_is_not_updated() {
        let data = installed("farewell-updates", "exit");
        act(PluginsAct::AskToLeave("echo".into()));
        wait_and_drain();
        let new = super::super::tests::package(&ft_plugin_core::manifest::Manifest { version: "0.2.0".into(), ..super::super::tests::manifest() });
        let package = package::read(&new).unwrap();
        let version = || with_live(|l| l.found[0].plugin.as_ref().unwrap().version.to_string()).unwrap();
        install_package(&package, "Echo");
        assert_eq!((version(), line()), ("0.1.0".into(), text::BUSY.to_string()));
        assert!(leaving().is_some());
        act(PluginsAct::Leave("echo".into(), false));
        install_package(&package, "Echo");
        assert_eq!(version(), "0.2.0");
        done(&data);
    }

    /// A person who answers `yes` to every box, and does not wait where `waits` is false.
    struct Told {
        yes: bool,
        waits: bool,
        seen: Vec<String>,
        left: Rc<std::cell::Cell<usize>>,
    }

    impl Person for Told {
        fn closes(&mut self, line: String) -> bool {
            self.left.set(self.left.get().saturating_sub(1));
            self.seen.push(format!("close {line}"));
            self.yes
        }

        fn goes_on(&mut self, line: String) -> bool {
            self.seen.push(format!("without {line}"));
            self.yes
        }

        fn waits(&mut self, _: String, said: &mpsc::Receiver<Said>) -> Option<Said> {
            self.waits.then(|| said.recv().unwrap())
        }
    }

    #[test]
    fn the_uninstaller_closes_all_then_asks_each_and_stops_at_the_first_that_stays() {
        let data = temp_dir("farewell-uninstall");
        let seen: RefCell<Vec<String>> = RefCell::default();
        let run_as = |running: usize, yes: bool, waits: bool| {
            let left = Rc::new(std::cell::Cell::new(running));
            let runs = |folder: &Path| folder.ends_with("b") && left.get() > 0;
            let mut person = Told { yes, waits, seen: Vec::new(), left: left.clone() };
            let goes = all_go(&data, true, &runs, &mut person);
            seen.replace(person.seen);
            goes
        };
        let run = |running: usize, yes: bool| run_as(running, yes, true);
        assert!(run(0, false), "no plug-ins at all");
        // One that has nothing to say is not looked at, running or not.
        install_kind(&data, "b", b"no program", "");
        assert!(run(9, false) && seen.borrow().is_empty());
        put(&data, "a", "", ASKS);
        put(&data, "b", "later", ASKS);
        assert!(run(0, false) && seen.borrow().is_empty(), "both may go");
        let close = format!("close {}", text::close_to_uninstall("b 插件"));
        assert!(run(2, true));
        assert_eq!(*seen.borrow(), [close.clone(), close.clone()]);
        assert!(!run(2, false));
        assert_eq!(*seen.borrow(), [close]);
        put(&data, "a", "stay", ASKS);
        assert!(!run(0, true) && seen.borrow().is_empty());
        put(&data, "a", "exit", ASKS);
        let without = format!("without {}", text::unheard_uninstall("a 插件", TOLD));
        assert!(run(0, true));
        assert_eq!(seen.borrow().join("\n"), without);
        assert!(!run(0, false));
        assert_eq!(seen.borrow().join("\n"), without);
        put(&data, "a", "silent", ASKS);
        for yes in [true, false] {
            assert_eq!(run_as(0, yes, false), yes, "not waited for, and the person decides");
            assert!(seen.borrow()[0] == without);
        }
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_program_that_runs_from_a_folder_is_found_until_it_ends() {
        let folder = temp_dir("farewell-from");
        std::fs::create_dir_all(folder.join("p")).unwrap();
        let exe = folder.join("p").join("p.exe");
        std::fs::write(&exe, super::super::panel_tests::silent_program()).unwrap();
        let of = |name: &str| crate::front::any_runs_from(&folder.join(name));
        assert!(!of("p"));
        let mut child = std::process::Command::new(&exe).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).spawn().unwrap();
        assert!(of("p") && !of("other"));
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(!of("p"));
        let _ = std::fs::remove_dir_all(&folder);
    }
}
