//! Do not disturb and the full-screen rule.

use super::*;

thread_local! {
    /// The take-back hook was wanted and could not be put in.
    pub(super) static KEY_HOOK_FAILED: Cell<bool> = const { Cell::new(false) };
    /// A hotkey field records, as [`key_hook_recording`] heard last.
    static RECORDS: Cell<bool> = const { Cell::new(false) };
}

/// PR 6: one evaluation after a change of the table or of the two settings (not posted).
pub(super) fn guard_evaluate(why: &str) -> Option<ft_prefs_core::dnd::Block> {
    guard_run(why)
}

/// PR 6: one evaluation, its log line, and one notice for each row lost while it was handed over: a posted WM_GUARD,
/// or the evaluation that follows a change. What the program in front asks for; `None`: that could not be told.
pub(super) fn guard_run(why: &str) -> Option<ft_prefs_core::dnd::Block> {
    let h = handles();
    let Some(done) = with(|a| crate::guard::evaluate(&a.prefs, &mut a.table, &mut crate::hotkeys::System { hwnd: h.hwnd })).flatten() else {
        // The app state or the guard is in use (this runs inside a nested loop of a `with`): nothing was evaluated.
        // Only noted, without a borrow; the next borrow of the guard asks again once (sketch v4 section 3.5). No post
        // here: it would run in the same loop (R4).
        crate::guard::not_evaluated();
        log(&format!("guard: {why}: not evaluated (state in use)"));
        return None;
    };
    // Test builds only (finding 15): every evaluation that ran counts, changed or not, so a desktop test sees a
    // trigger even when no row changed (no log line is written then).
    #[cfg(feature = "desktop-tests")]
    GUARD_RUNS.with(|c| c.set(c.get() + 1));
    let mut blocks = None;
    if let ft_prefs_core::dnd::Evaluated::Done { block, reconciled } = &done {
        blocks = Some(*block);
        // Every change of the summon's row is followed by an evaluation.
        key_hook_follow();
        key_hook_aim(*block);
        for (slot, e) in &reconciled.lost {
            log(&format!("hotkeys: {} lost on return ({why}): error {}", slot_name(*slot), e.code));
            // Cause-neutral (B12): the refusal says nothing about who holds the combination. Not through
            // `announce`, whose HotkeyRegistered notices say another program took it.
            let back = *slot == HotkeySlot::Summon && with(|a| taking(a)).unwrap_or(false);
            if let Some(row) = with(|a| a.table.row(*slot)).filter(|_| !back) {
                hold_or_show_linked(&lost_text(row.stored));
            }
        }
        let quiet = reconciled.yielded.is_empty()
            && reconciled.returned.is_empty()
            && reconciled.recovered.is_empty()
            && reconciled.lost.is_empty()
            && reconciled.yield_failed.is_empty();
        if quiet {
            // Cost: an evaluation that changed nothing writes nothing (no log line while typing or dragging).
            return blocks;
        }
        if let Some(now) = hotkeys_current() {
            settings::hotkeys_changed(&now);
        }
    }
    log(&format!("guard: {why}: {done:?}"));
    write_test_state();
    blocks
}

/// The hook takes the summon's combination back now: it works although another program holds it.
pub(super) fn taking(a: &App) -> bool {
    a.key_hook.as_ref().is_some_and(|h| h.takes)
}

/// 抢回呼出快捷键: the hook takes the summon's combination while the program in front leaves it to us (REQ-420, REQ-422);
/// while it does not, the key is that program's, as for a yielded row.
fn key_hook_aim(block: ft_prefs_core::dnd::Block) {
    with(|a| {
        let hk = a.table.row(HotkeySlot::Summon).stored;
        if let Some(h) = &mut a.key_hook {
            h.want(Some(hk).filter(|hk| h.takes && !block.blocks(HotkeySlot::Summon.class()) && ft_prefs_core::hotkey::form(*hk).is_ok()));
        }
    });
}

/// The hook in or out. It takes the summon back while that switch is on and the summon's combination is ours or another
/// program's. Ours too: a program that takes it by a hook of its own leaves the registration here as it is. It is in for the Win
/// key as well, while that switch is on or a hotkey field records. When it is to take the combination is the next evaluation's
/// to say, that it is not to any more is settled here at once; a tap of the Win key is kept over every program, and [`win_tapped`] asks which it is, so that is settled here as well.
pub(super) fn key_hook_follow() {
    key_hook_in_or_out();
    with(|a| {
        if let Some(h) = &mut a.key_hook {
            if !h.takes {
                // In for the Win key alone: the combination is its holder's again.
                h.want(None);
            }
            h.keep_taps(crate::takeback::Taps::when(RECORDS.get(), a.prefs.win_tap_summon));
        }
    });
}

fn key_hook_in_or_out() {
    let Some((takes, on, has)) = with(|a| {
        // Refused for any other cause, the row keeps its notice and is not taken back.
        let taken = a.table.refusal(HotkeySlot::Summon).is_some_and(|e| e.code == windows::Win32::Foundation::ERROR_HOTKEY_ALREADY_REGISTERED.0);
        let ours = matches!(a.table.row(HotkeySlot::Summon).status, RowStatus::Registered(_));
        let takes = a.prefs.take_back_summon && (ours || taken);
        if let Some(h) = &mut a.key_hook {
            h.takes = takes;
        }
        (takes, takes || a.prefs.win_tap_summon || RECORDS.get(), a.key_hook.is_some())
    }) else {
        return;
    };
    if !on {
        KEY_HOOK_FAILED.set(false);
    }
    // One that could not be put in is not tried at every evaluation.
    if on == has || KEY_HOOK_FAILED.get() {
        return;
    }
    let hook = if on {
        match crate::takeback::KeyHook::start(handles().hwnd) {
            Ok(mut h) => {
                h.takes = takes;
                Some(h)
            }
            Err(e) => {
                log(&format!("hotkeys: the keyboard hook could not be put in ({e})"));
                KEY_HOOK_FAILED.set(true);
                return;
            }
        }
    } else {
        None
    };
    log(&format!("hotkeys: the keyboard hook is {}", if on { "in" } else { "out" }));
    // The old hook's thread ends outside the borrow.
    let old = with(|a| std::mem::replace(&mut a.key_hook, hook));
    drop(old);
}

/// A hotkey field begins to record, or is done, its last key-ups included: meanwhile a tap of Win does not open Start, which
/// would take the foreground and end the recording before the field could answer (REQ-414).
pub(super) fn key_hook_recording(on: bool) {
    if RECORDS.replace(on) == on {
        return;
    }
    key_hook_follow();
    if !on {
        guard_evaluate("recording ended");
    }
}

/// PR 6 (REQ-422 way ①): the origin window's program on the list. A closed origin is `NoWindow`; a live one whose
/// program cannot be read is `Refused`; a frame host whose app is not found, or whose app's file cannot be read, is
/// `Unsupported` (D12, finding 8 of review round 3): three notices (B6). The save is the page's own hub,
/// [`quiet_apply`] (B7).
pub(super) fn no_summon_add(origin: Option<HWND>) -> ActionOutcome {
    use ft_prefs_core::prefs::{NameError, ProgramName};
    let Some(w) = origin.filter(|w| crate::guard::alive(*w)) else { return ActionOutcome::Failed(Failure::NoWindow) };
    // A window of FinalTools is never the origin (02's REQ-287, 03). D9 lets an open settings window be the origin the
    // input window hands back to; the action's target is checked by process, whatever the file is called (finding 13).
    if crate::dialogs::ours(w) {
        return ActionOutcome::Failed(Failure::NoWindow);
    }
    let file_name = match lookup_outcome(ft_prefs_core::dnd::listed(&crate::guard::hosted(w)), || !crate::guard::alive(w)) {
        Ok(n) => n,
        Err(f) => return ActionOutcome::Failed(f),
    };
    let name = match ProgramName::new(&file_name) {
        Ok(n) => n,
        Err(NameError::Ours) => {
            show_notice(no_summon_text::OURS.s());
            return ActionOutcome::Cancelled;
        }
        Err(_) => return ActionOutcome::Failed(Failure::Refused),
    };
    let Some(base) = quiet_current() else { return ActionOutcome::Failed(Failure::Unsaved) };
    match quiet_apply(settings::QuietEdit::Add(name.clone()), &base) {
        settings::QuietDone::Applied(_) => {
            show_notice(&no_summon_text::added(&name.short()));
            ActionOutcome::Done
        }
        settings::QuietDone::Already(_) => {
            show_notice(&no_summon_text::already(&name.short()));
            ActionOutcome::Done
        }
        settings::QuietDone::Stale(_) | settings::QuietDone::Refused { .. } => ActionOutcome::Failed(Failure::Unsaved),
    }
}

/// 加入不呼出名单's lookup as an outcome: a name, or the failure whose notice it gets. `gone`: asked only for an
/// unreadable plain program (closed between the two reads, or live and unreadable).
fn lookup_outcome(listed: ft_prefs_core::dnd::Listed, gone: impl FnOnce() -> bool) -> Result<String, Failure> {
    use ft_prefs_core::dnd::Listed;
    match listed {
        Listed::Name(n) => Ok(n),
        Listed::Unsupported => Err(Failure::Unsupported),
        Listed::Unreadable => Err(if gone() { Failure::NoWindow } else { Failure::Refused }),
    }
}

/// What the 免打扰 page shows (its `QuietHooks::current`).
pub(super) fn quiet_current() -> Option<settings::QuietNow> {
    with(|a| settings::QuietNow { fullscreen_dnd: a.prefs.fullscreen_dnd, list: a.prefs.no_summon.clone() })
}

/// The 免打扰 page's hub (its `QuietHooks::apply`), and 加入不呼出名单's save (B7): the generation is read before the
/// drain, the edit is merged against the drained preferences, and a Stale answer drains and merges again once. Each
/// of the three edits is a set operation (the switch to a value, a name in, a name out), so a merge over an outside
/// edit never undoes it, and `base` (the values the page showed) decides nothing; the page shows the answer. After
/// a save: the open page is told, and one evaluation runs in the same message.
pub(super) fn quiet_apply(edit: settings::QuietEdit, base: &settings::QuietNow) -> settings::QuietDone {
    use settings::QuietDone;
    let refused = |now: Option<settings::QuietNow>| QuietDone::Refused {
        reason: settings::quiet::text::NOT_SAVED.to_string(),
        now: now.unwrap_or_else(|| base.clone()),
    };
    let end = quiet_run(&mut AppQuiet, &edit);
    let now = quiet_current();
    match end {
        QuietEnd::Applied => {
            let Some(now) = now else { return refused(None) };
            settings::quiet_changed(&now);
            guard_evaluate("quiet changed");
            write_test_state();
            QuietDone::Applied(now)
        }
        QuietEnd::Already => QuietDone::Already(now.unwrap_or_else(|| base.clone())),
        QuietEnd::Stale => QuietDone::Stale(now.unwrap_or_else(|| base.clone())),
        QuietEnd::Refused | QuietEnd::Busy => refused(now),
    }
}

/// What the 免打扰 hub's order needs from the app (finding 1 of review round 2), so the order runs over a real store
/// in a unit test, as `HubSide` does for the 快捷键 page: the store's generation, the mailbox drain, and one merge and
/// guarded save. `None` from a step: the app state was in use.
trait QuietSide {
    fn accepted(&mut self) -> Option<u64>;
    fn drain(&mut self);
    fn merge_save(&mut self, edit: &settings::QuietEdit, seen: u64) -> Option<QuietSaved>;
}

/// One merge and guarded save.
#[derive(Clone, Debug, PartialEq, Eq)]
enum QuietSaved {
    /// Saved, and the merged value is in force.
    Saved,
    /// The name is already on the list: nothing written.
    Already,
    /// The store accepted a newer file since the generation given; `now` is the generation as it stands.
    Stale(u64),
    /// The save boundary refused the value.
    Refused(String),
}

/// How the hub's order ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum QuietEnd {
    Applied,
    Already,
    Stale,
    Refused,
    /// The app state was in use.
    Busy,
}

/// The hub's order (B7): the generation is read first, then the mailboxes are drained (an outside edit the store
/// accepted lands in the preferences in force), then the edit is merged into them and saved unless the store
/// accepted a newer file since; on a first Stale, drained and merged once more under the fresh generation; a second
/// Stale is the answer.
fn quiet_run(side: &mut impl QuietSide, edit: &settings::QuietEdit) -> QuietEnd {
    let Some(mut seen) = side.accepted() else { return QuietEnd::Busy };
    side.drain();
    for attempt in 0..2 {
        match side.merge_save(edit, seen) {
            None => return QuietEnd::Busy,
            Some(QuietSaved::Saved) => return QuietEnd::Applied,
            Some(QuietSaved::Already) => return QuietEnd::Already,
            Some(QuietSaved::Stale(fresh)) if attempt == 0 => {
                seen = fresh;
                side.drain();
            }
            Some(QuietSaved::Stale(_)) => {
                side.drain();
                return QuietEnd::Stale;
            }
            Some(QuietSaved::Refused(_)) => return QuietEnd::Refused,
        }
    }
    QuietEnd::Stale
}

/// The merge and the guarded save, shared by the program's side and the unit test's: each of the three edits is a set
/// operation (the switch to a value, a name in, a name out), so a merge over an outside edit never undoes it.
fn quiet_save(store: &crate::storage::Store, prefs: &mut Prefs, edit: &settings::QuietEdit, seen: u64) -> QuietSaved {
    use ft_prefs_core::prefs::Listed;
    use settings::QuietEdit;
    let mut p = prefs.clone();
    match edit {
        QuietEdit::Fullscreen(on) => p.fullscreen_dnd = *on,
        QuietEdit::Add(name) => {
            let (list, listed) = p.no_summon.with(name.clone());
            if listed == Listed::Already {
                return QuietSaved::Already;
            }
            p.no_summon = list;
        }
        QuietEdit::Remove(name) => p.no_summon = p.no_summon.without(name.as_str()),
    }
    match store.save_unless_accepted_since(ft_prefs_core::groups::Value::Preferences(p.clone()), seen) {
        Ok(()) => {
            *prefs = p;
            QuietSaved::Saved
        }
        Err(crate::storage::SaveRefusal::Stale { now }) => QuietSaved::Stale(now),
        Err(crate::storage::SaveRefusal::Refused(e)) => QuietSaved::Refused(format!("{e:?}")),
    }
}

/// The hub's side in the program: the store, `drain_mailboxes`, and the preferences in force.
struct AppQuiet;

impl QuietSide for AppQuiet {
    fn accepted(&mut self) -> Option<u64> {
        with(|a| a.store.accepted(Group::Preferences))
    }

    fn drain(&mut self) {
        drain_mailboxes();
    }

    fn merge_save(&mut self, edit: &settings::QuietEdit, seen: u64) -> Option<QuietSaved> {
        let saved = with(|a| quiet_save(&a.store, &mut a.prefs, edit, seen));
        match &saved {
            Some(QuietSaved::Stale(_)) => log("settings: preferences.json changed under a 免打扰 edit"),
            Some(QuietSaved::Refused(e)) => log(&format!("settings: preferences not saved ({e})")),
            _ => {}
        }
        saved
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Finding 1 of review round 2: the 免打扰 hub's own order (`quiet_run` and `quiet_save`) over a real store on a
    /// folder. The list is empty in memory; the store accepts `[a.exe]` from the file (generation advanced, not yet
    /// drained); the action's save reads the generation, drains, merges `b.exe` and saves; a store opened again on
    /// the same folder reads both. The same schedule with the name already in the file answers Already and writes
    /// nothing.
    #[test]
    fn a_named_add_after_an_accepted_hand_edit_keeps_both_names_across_a_restart() {
        use ft_prefs_core::prefs::{self as p, ProgramName};
        struct StoreSide {
            store: crate::storage::Store,
            link: crate::live::PrefsLink,
            prefs: Prefs,
        }
        impl QuietSide for StoreSide {
            fn accepted(&mut self) -> Option<u64> {
                Some(self.store.accepted(Group::Preferences))
            }
            fn drain(&mut self) {
                if let Some(p) = self.link.take() {
                    self.prefs = p;
                }
            }
            fn merge_save(&mut self, edit: &settings::QuietEdit, seen: u64) -> Option<QuietSaved> {
                Some(quiet_save(&self.store, &mut self.prefs, edit, seen))
            }
        }
        let open = |dir: &std::path::Path| {
            let store = crate::storage::Store::open(dir).expect("a store");
            let links = crate::live::Links::new();
            store.connect(links.clone());
            let prefs = store.load_prefs();
            StoreSide { store, link: links.prefs.clone(), prefs }
        };
        let name = |n: &str| ProgramName::new(n).expect("a name");
        let listed = |prefs: &Prefs| prefs.no_summon.iter().map(|n| n.as_str().to_string()).collect::<Vec<_>>();
        for (hand, added, end, after) in [
            ("a.exe", "b.exe", QuietEnd::Applied, vec!["a.exe", "b.exe"]),
            ("a.exe", "A.EXE", QuietEnd::Already, vec!["a.exe"]),
        ] {
            let dir = std::env::temp_dir().join(format!("ft-pr6-quiet-{}-{added}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("a folder");
            let mut side = open(&dir);
            assert!(listed(&side.prefs).is_empty());
            let mut edited = side.prefs.clone();
            edited.no_summon = edited.no_summon.with(name(hand)).0;
            let text = p::encode(&edited);
            std::fs::write(dir.join(p::FILE), &text).expect("the hand edit");
            side.store.checker().check(Group::Preferences).expect("accepted from the file");
            assert!(listed(&side.prefs).is_empty(), "accepted, not yet drained");
            assert_eq!(quiet_run(&mut side, &settings::QuietEdit::Add(name(added))), end);
            assert!(side.store.flush(Duration::from_secs(5)));
            assert_eq!(listed(&side.prefs), after);
            if end == QuietEnd::Already {
                assert_eq!(std::fs::read_to_string(dir.join(p::FILE)).expect("the file"), text, "nothing written");
            }
            drop(side);
            assert_eq!(listed(&open(&dir).prefs), after, "across a restart");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// Finding 18 of review round 2: the hub's two answers that `typed` cannot give. A save the boundary refuses is
    /// Not saved; a Stale answer is drained and merged once more, and a second Stale is the answer (the page says
    /// 设置已被文件更改，请重试。).
    #[test]
    fn the_hub_says_not_saved_and_stale() {
        struct Scripted {
            answers: Vec<QuietSaved>,
            drains: u32,
            seen: Vec<u64>,
        }
        impl QuietSide for Scripted {
            fn accepted(&mut self) -> Option<u64> {
                Some(4)
            }
            fn drain(&mut self) {
                self.drains += 1;
            }
            fn merge_save(&mut self, _: &settings::QuietEdit, seen: u64) -> Option<QuietSaved> {
                self.seen.push(seen);
                Some(self.answers.remove(0))
            }
        }
        let edit = settings::QuietEdit::Fullscreen(false);
        let mut refused = Scripted { answers: vec![QuietSaved::Refused("boundary".into())], drains: 0, seen: vec![] };
        assert_eq!(quiet_run(&mut refused, &edit), QuietEnd::Refused);
        assert_eq!((refused.drains, refused.seen.as_slice()), (1, &[4][..]), "the generation read before the drain");
        let mut stale = Scripted { answers: vec![QuietSaved::Stale(5), QuietSaved::Stale(6)], drains: 0, seen: vec![] };
        assert_eq!(quiet_run(&mut stale, &edit), QuietEnd::Stale);
        assert_eq!((stale.drains, stale.seen.as_slice()), (3, &[4, 5][..]), "merged once more under the fresh generation");
        let mut once = Scripted { answers: vec![QuietSaved::Stale(5), QuietSaved::Saved], drains: 0, seen: vec![] };
        assert_eq!(quiet_run(&mut once, &edit), QuietEnd::Applied);
    }

    /// Finding 9 of review round 2 and finding 1 of round 3: a WM_GUARD dispatched by a nested loop while the app state
    /// and the guard are both borrowed is dropped without a second borrow of either (no panic). Only the handler's own
    /// notification is used (no second one by hand): the log has its line, and once the borrows end the next borrow
    /// of the guard leaves exactly one WM_GUARD in the queue, although a request was pending (it is not cancelled).
    /// TARGET is never set here, so the post goes to this thread's queue: PostMessage with hWnd NULL "behaves like a
    /// call to PostThreadMessage with the dwThreadId parameter set to the identifier of the current thread"
    /// (postmessage.txt:40-41); the queue is made first as postthreadmessagew.txt:53-57 says, and only thread messages
    /// are read back (hWnd -1, peekmessagew.txt:39).
    #[test]
    fn a_nested_guard_message_with_both_borrows_held_does_not_panic() {
        use windows::Win32::UI::WindowsAndMessaging::{PeekMessageW, MSG, PM_NOREMOVE, PM_REMOVE, WM_USER};
        let dir = std::env::temp_dir().join(format!("ft-pr6-nested-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp folder");
        open_log(&dir);
        let mut msg = MSG::default();
        let thread_only = Some(HWND(-1isize as *mut core::ffi::c_void));
        // SAFETY: plain queue calls on this thread.
        unsafe {
            let _ = PeekMessageW(&mut msg, None, WM_USER, WM_USER, PM_NOREMOVE);
            while PeekMessageW(&mut msg, thread_only, crate::guard::WM_GUARD, crate::guard::WM_GUARD, PM_REMOVE).as_bool() {}
        }
        crate::guard::GUARD.with(|g| assert!(g.borrow_mut().request()));
        APP.with(|app| {
            let _app = app.borrow_mut();
            crate::guard::GUARD.with(|g| {
                let _guard = g.borrow_mut();
                guard_run("event");
            });
        });
        assert!(crate::guard::GUARD.with(|g| g.borrow().pending()), "the drop cancelled nothing");
        crate::guard::request();
        let mut posted = 0;
        // SAFETY: as above.
        unsafe {
            while PeekMessageW(&mut msg, thread_only, crate::guard::WM_GUARD, crate::guard::WM_GUARD, PM_REMOVE).as_bool() {
                posted += 1;
            }
        }
        assert_eq!(posted, 1, "the handler's own notification makes the next borrow ask again, once");
        flush_log(std::time::Duration::from_secs(5));
        let text = std::fs::read_to_string(dir.join("launcher.log")).unwrap_or_default();
        assert!(text.contains("guard: event: not evaluated (state in use)"), "the handler's line: {text}");
    }

    /// Finding 8 of review round 3, the action's side: an unreadable hosted app's file is `Unsupported` like an app
    /// not found; an unreadable plain program is `Refused` while the window lives and `NoWindow` once it is gone.
    #[test]
    fn a_hosted_app_whose_file_cannot_be_read_gets_the_unsupported_notice() {
        use ft_prefs_core::dnd::{listed, Hosted, Program};
        assert_eq!(lookup_outcome(listed(&Hosted::App(Program::Unreadable)), || panic!("not asked")), Err(Failure::Unsupported));
        assert_eq!(lookup_outcome(listed(&Hosted::NotFound), || panic!("not asked")), Err(Failure::Unsupported));
        assert_eq!(lookup_outcome(listed(&Hosted::Plain(Program::Unreadable)), || false), Err(Failure::Refused));
        assert_eq!(lookup_outcome(listed(&Hosted::Plain(Program::Unreadable)), || true), Err(Failure::NoWindow));
        assert_eq!(lookup_outcome(listed(&Hosted::App(Program::Name("Calc.exe".into()))), || panic!("not asked")), Ok("Calc.exe".into()));
    }

    /// Finding 11 of review round 3: no origin at the action's boundary (`None`, as `origin_of` gives when the window in
    /// front was ours or there was none) is `NoWindow` before anything is read or saved.
    #[test]
    fn the_named_action_with_no_origin_is_no_window() {
        assert!(matches!(no_summon_add(None), ActionOutcome::Failed(Failure::NoWindow)));
    }
}
