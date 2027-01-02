// -------------------------------------------------------------------------------------------- 04's tray

use super::*;

/// While the tray icon is wanted and the shell has not taken it: try again (04's PR 3, 1.3).
pub(super) const TRAY_RETRY_TIMER: usize = 4;
const TRAY_RETRY_MS: u32 = 5_000;

thread_local! {
    /// The launcher's window is gone: this thread's message loop is to end.
    pub(super) static ENDS: Cell<bool> = const { Cell::new(false) };
    /// Test builds only: the tray menu's labels after a context-menu seam call.
    #[cfg(feature = "desktop-tests")]
    pub(super) static TRAY_MENU: RefCell<Option<Vec<String>>> = const { RefCell::new(None) };
}

/// The tray icon as 托盘图标 says, through the tray module's one rule (which logs every change), then the retry timer.
pub(super) fn tray_sync() {
    let wanted = with(|a| a.prefs.tray).unwrap_or(true);
    tray::sync(wanted);
    settle_tray_timer();
}

/// While the shell has not taken a wanted icon, a timer tries again every 5 s (sketch 1.3); it stops once the icon is
/// there or unwanted. Run after every call into the tray; only the outermost one decides, once whatever its shell call
/// let in has run, from the tray as it is then (`tray::retry`); nothing is decided once a close has started.
pub(super) fn settle_tray_timer() {
    let h = handles();
    // SAFETY: a timer on our own window.
    unsafe {
        match tray::retry() {
            Some(true) => {
                SetTimer(Some(h.hwnd), TRAY_RETRY_TIMER, TRAY_RETRY_MS, None);
            }
            Some(false) => {
                let _ = KillTimer(Some(h.hwnd), TRAY_RETRY_TIMER);
            }
            None => {}
        }
    }
}

/// The two checks every tray event and every seam command passes first, in this order: 2 while a nested loop of ours
/// runs (logged), 0 while the icon may not act (not shown, not wanted, or a close started: `tray::may_act`); `None`
/// lets it through.
fn tray_gate(hwnd: HWND, what: &dyn std::fmt::Debug) -> Option<isize> {
    if nested_loop_running(hwnd) {
        log(&format!("tray: {what:?} ignored, a menu, prompt or dialog of ours is open"));
        return Some(2);
    }
    if !tray::may_act() {
        return Some(0);
    }
    None
}

/// Whether a nested message loop of ours runs: a tracked menu, the file picker, a prompt, 02's clear dialog, or the
/// settings window's own menu, move or size loop, which the system runs on this thread. Read at the tray's first
/// line and the quit's, nowhere else.
pub(super) fn nested_loop_running(hwnd: HWND) -> bool {
    modal_open() || gui_thread_in_loop(hwnd)
}

/// The UI thread is in a menu, a pop-up menu, the system menu or a move-size loop, as the system reports it.
fn gui_thread_in_loop(hwnd: HWND) -> bool {
    let mut info = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    // SAFETY: the structure is sized as the page requires and outlives the call.
    let ok = unsafe { GetGUIThreadInfo(GetWindowThreadProcessId(hwnd, None), &mut info) }.is_ok();
    ok && (info.flags & (GUI_INMENUMODE | GUI_INMOVESIZE | GUI_POPUPMENUMODE | GUI_SYSTEMMENUMODE)).0 != 0
}

/// A hide asked from outside the window (the tray): the path a deactivation runs, so a shown surface hides with its
/// text kept and its retention stamp moved, and nothing happens when nothing is shown.
pub(super) fn hide_from_outside() {
    match with(|a| a.surface.shown()).flatten() {
        Some(Mode::Launcher) => dispatch(Event::Deactivated),
        Some(Mode::History) => history_dispatch(clip::Event::Deactivated),
        None => {}
    }
}

/// A summon from the tray (REQ-411): the second start's path, at the pointer's monitor, asking no gate and never a
/// focused hotkey; the history through the same summon with its mode.
pub(super) fn summon_from_tray(mode: Mode) {
    gui::message_taken();
    refresh_monitors();
    let pointer = Monitors::pointer_now();
    match with(|a| (!a.monitors.infos.is_empty()).then(|| a.monitors.place_input(pointer))).flatten() {
        Some(at) => {
            let ending = (picker::take_for_summon(), info::take_for_summon());
            surface_step(surface::Event::Summon { mode }, Some(at));
            surface_step(surface::Event::StepEnded, Some(at));
            drop(ending);
        }
        None => log("tray: no monitor is known; the window is not shown"),
    }
}

/// What the tray does with an event: 1 handled, 2 refused because a nested loop of ours runs, 0 when the tray is not
/// shown. `menu` shows the menu and runs the chosen command; the test seam passes `false` and only records the labels.
pub(super) fn on_tray(ev: TrayEvent, menu: bool) -> isize {
    let h = handles();
    if let Some(answer) = tray_gate(h.hwnd, &ev) {
        return answer;
    }
    let shown_now = with(|a| a.surface.shown()).flatten();
    tray::note(ev, shown_now);
    match ev {
        TrayEvent::Hover | TrayEvent::Press | TrayEvent::Other(_) => {}
        TrayEvent::Select { keyboard, .. } => {
            let mark = tray::take_mark();
            let action = tray::on_select(mark, keyboard, shown_now);
            trace(|| format!("tray: select (keyboard {keyboard}), mark {mark:?}, shown {shown_now:?}: {action:?}"));
            match action {
                SelectAction::Hide(_) => hide_from_outside(),
                SelectAction::Summon => summon_from_tray(Mode::Launcher),
                SelectAction::Nothing => {}
            }
        }
        TrayEvent::ContextMenu { .. } => {
            let entries = tray::menu_items();
            #[cfg(feature = "desktop-tests")]
            TRAY_MENU.with(|m| {
                *m.borrow_mut() = Some(entries.iter().filter_map(|e| e.label().map(str::to_string)).collect());
            });
            if !menu {
                return 1;
            }
            let at = tray::anchor();
            settle_tray_timer();
            let Some(at) = at else {
                log("tray: menu not shown, the program is closing or the icon went");
                return 1;
            };
            match track_menu_entries(h.hwnd, &entries, at) {
                MenuResult::Chosen(i) => {
                    if let Some(c) = tray::command_of(i) {
                        run_tray_command(c);
                    }
                }
                MenuResult::Dismissed | MenuResult::ForegroundRefused => {}
            }
        }
    }
    write_test_state();
    1
}

/// A command chosen in the tray menu, run on the UI thread once the menu's loop has ended.
fn run_tray_command(c: TrayCommand) {
    log(&format!("tray: {c:?}"));
    match c {
        TrayCommand::ShowInput => summon_from_tray(Mode::Launcher),
        TrayCommand::ClipboardHistory => summon_from_tray(Mode::History),
        TrayCommand::Settings => open_settings_at(|h| settings::Entry::Tray { launcher: h }, None),
        TrayCommand::Quit => request_quit(),
    }
}

/// 退出 (REQ-407): posts `WM_CLOSE` to the launcher window, whose arm is the one close path. While a nested loop of
/// ours runs nothing is posted; a failed post closes nothing, and the program keeps running.
pub(super) fn request_quit() {
    let h = handles();
    if nested_loop_running(h.hwnd) {
        log("quit: ignored, a menu, prompt or dialog of ours is open");
        return;
    }
    // SAFETY: posting to our own window.
    match unsafe { PostMessageW(Some(h.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) } {
        Ok(()) => log("quit: asked"),
        Err(e) => log(&format!("quit: the close could not be posted ({}); the program keeps running", e.code().0)),
    }
}

/// `WM_CLOSE`'s body (REQ-407): the icon goes and its remakes are destroyed, then [`finish_close`]. A close asked
/// while a shell call is in flight runs whole once the call has returned, so the icon is deleted from a window that
/// still exists. The close is terminal in the tray: a second close, before or during [`finish_close`], is ignored, so
/// [`finish_close`] runs once.
pub(super) fn close_all() {
    tray::close(finish_close);
}

/// The rest of the close, after the icon: the retry timer stopped, the hot keys freed, then the notice and the launcher
/// window destroyed; the loop then ends.
fn finish_close() {
    let h = handles();
    // PR 6: the guard first, so no event or posted evaluation changes a row after the release (N8); its hooks go
    // before the windows. WM_DESTROY closes it again, which does nothing more.
    crate::guard::close();
    // 03's REQ-366, before anything that takes its time.
    crate::on_top::release();
    // The keyboard hook goes with it.
    drop(with(|a| a.key_hook.take()));
    with(|a| a.plugins.end_all());
    // PR B: the person's 退出 installs a downloaded update as FinalTools exits (decision 20); then a download under
    // way is stopped and its partial file removed before the windows go.
    // Not when a note is not saved, though the person has said that the program may end (11-notes' SAFE-1107).
    if notes::stop() {
        update::at_exit();
    }
    update::stop();
    plugins::stop();
    if let Some((_, unresolved)) = crate::guard::hooks() {
        log(&format!("guard: closed; {unresolved} hooks unresolved"));
    }
    let (failed, held) = with(|a| {
        a.table.release_all(&mut crate::hotkeys::System { hwnd: h.hwnd });
        (a.table.take_failed(), a.table.aside().len())
    })
    .unwrap_or_default();
    log_failed(&failed);
    log(&format!("hotkeys: closed; {held} ids still held"));
    // SAFETY: destroying our own windows.
    unsafe {
        let _ = KillTimer(Some(h.hwnd), TRAY_RETRY_TIMER);
        // GPUI destroys the input window as it ends; hidden here, it never outlives the program's other windows.
        let _ = ShowWindow(h.input, SW_HIDE);
        let _ = DestroyWindow(h.notice);
        let _ = DestroyWindow(h.hwnd);
    }
}

/// A system dialog that was open as the program ended may have taken the quit message for itself, and the program would stay
/// with nothing to show. True when the program ends.
pub(crate) fn quit_again() -> bool {
    let ends = ENDS.with(|e| e.get());
    if ends {
        // SAFETY: ends this thread's message loop.
        unsafe { PostQuitMessage(0) };
    }
    ends
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A system dialog's own loop takes the quit message without handing it on.
    #[test]
    fn the_program_ends_though_a_dialog_took_the_quit_message() {
        use windows::Win32::UI::WindowsAndMessaging::{PeekMessageW, MSG, PM_REMOVE, WM_QUIT};
        let quits = || {
            let mut msg = MSG::default();
            // SAFETY: this thread's own queue.
            unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() && msg.message == WM_QUIT }
        };
        assert!(!quit_again() && !quits());
        ENDS.with(|e| e.set(true));
        modal_ended();
        assert!(quits());
    }
}
