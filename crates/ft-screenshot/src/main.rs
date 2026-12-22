#![windows_subsystem = "windows"]

#[cfg(feature = "shot-test-actions")]
mod acceptance;
pub mod annotate_win;
pub mod capture;
#[cfg(not(feature = "shot-test-actions"))]
mod image_clipboard;
mod ocr;
mod overlay;
pub mod pin_window;
mod platform;
mod protocol;
// Unit tests never show a window, so there they leave that part unused.
#[cfg(any(test, feature = "shot-test-actions"))]
#[cfg_attr(not(feature = "shot-test-actions"), allow(dead_code))]
mod result_window;
pub mod save;
mod session;

use ft_shot_core::annotate::AnnotatePrefs;
use ft_shot_core::wire::{Action, FromHelper, State, ToHelper};
use pin_window::PinBoard;
use platform::{now, report};
use session::Session;
use std::{cell::Cell, fs::File, sync::mpsc};
use windows::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        System::{
            LibraryLoader::GetModuleHandleW,
            Threading::{ExitProcess, SetProcessShutdownParameters},
        },
        UI::WindowsAndMessaging::*,
    },
};

const CONTROL: PCWSTR = w!("FinalTools.Screenshot");
const RUN: u32 = WM_APP + 1;
const TICK_TIMER: usize = 1;
const COPY_TIMER: usize = 2;

thread_local! {
    static DISPLAY_CHANGED: Cell<bool> = const { Cell::new(false) };
    static NESTED_RUN: Cell<bool> = const { Cell::new(false) };
}

fn main() {
    let Some((mut input, mut output)) = platform::install() else {
        return;
    };
    // https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-setprocessshutdownparameters
    if unsafe { SetProcessShutdownParameters(0x27f, 0) }.is_err() {
        return;
    }
    #[cfg(feature = "shot-test-actions")]
    if acceptance::init().is_err() {
        return;
    }
    let Ok(control) = control_window() else {
        return;
    };
    if !matches!(protocol::greet(&mut input, &mut output), Ok(true)) {
        return;
    }
    let (tx, rx) = mpsc::channel();
    let address = control.0 as usize;
    std::thread::spawn(move || heartbeat(input, address, tx));
    event_loop(control, rx);
}

fn heartbeat(mut input: File, control: usize, tx: mpsc::Sender<ToHelper>) {
    while let Ok(message) = protocol::receive(&mut input) {
        match message {
            ToHelper::Ping {} => {
                #[cfg(feature = "shot-test-actions")]
                if acceptance::heartbeat_stopped() {
                    continue;
                }
                report(FromHelper::Pong {});
            }
            ToHelper::SaveContext {
                id,
                previous,
                options,
            } => {
                save::receive(id, previous, options);
            }
            ToHelper::Languages {} => ocr::report_languages(),
            ToHelper::Run { .. } | ToHelper::AnnotatePrefs(_) => {
                if tx.send(message).is_err()
                    || unsafe {
                        PostMessageW(Some(HWND(control as *mut _)), RUN, WPARAM(0), LPARAM(0))
                    }
                    .is_err()
                {
                    break;
                }
            }
            ToHelper::Quit { .. } | ToHelper::Hello { .. } => break,
        }
    }
    // EOF also has to work while the overlay thread cannot pump messages.
    unsafe { ExitProcess(0) }
}

fn event_loop(control: HWND, rx: mpsc::Receiver<ToHelper>) {
    let mut session = Session::default();
    let mut board = PinBoard::default();
    #[cfg(not(feature = "shot-test-actions"))]
    board.set_clipboard(image_clipboard::adapter(control));
    let mut capture: Option<std::rc::Rc<overlay::Overlay>> = None;
    let mut annotate_prefs = AnnotatePrefs::default();
    let mut custom_colors = [0u32; 16];
    let mut hidden = None;
    let mut output = overlay::Output::default();
    let mut last_tick = now();
    session.observe(now(), State::default());
    #[cfg(feature = "shot-test-actions")]
    let mut screen = acceptance::Screen::default();
    #[cfg(feature = "shot-test-actions")]
    screen.install(control);
    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
        let run = msg.hwnd == control && msg.message == RUN;
        #[cfg(feature = "shot-test-actions")]
        let prompt = !run && screen.prompt_message(&msg);
        #[cfg(not(feature = "shot-test-actions"))]
        let prompt = false;
        if !run
            && !prompt
            && !capture
                .as_ref()
                .and_then(|o| o.confirm_hwnd())
                .is_some_and(|h| unsafe { IsDialogMessageW(h, &msg).as_bool() })
            && !board
                .confirm_hwnd()
                .is_some_and(|h| unsafe { IsDialogMessageW(h, &msg).as_bool() })
        {
            #[cfg(feature = "shot-test-actions")]
            screen.event(&msg);
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        if NESTED_RUN.replace(false) || run {
            while let Ok(command) = rx.try_recv() {
                if let ToHelper::AnnotatePrefs(prefs) = command {
                    annotate_prefs = prefs;
                    continue;
                }
                let ToHelper::Run {
                    action,
                    trigger_window,
                    settings,
                } = command
                else {
                    continue;
                };
                #[cfg(feature = "shot-test-actions")]
                let testing = screen.state().overlay;
                #[cfg(not(feature = "shot-test-actions"))]
                let testing = false;
                if capture.is_some() || testing {
                    continue;
                }
                if matches!(action, Action::TogglePins | Action::ClosePins) {
                    board.handle_run(action, trigger_window, false);
                } else if board.dialog_open() {
                    continue;
                } else if action == Action::Capture {
                    if !capture::input_desktop() {
                        continue;
                    }
                    output.reset();
                    if settings.hide_pins {
                        hidden = Some(board.hide_visible_for_capture());
                        #[cfg(feature = "shot-test-actions")]
                        screen.hide_for_capture();
                    }
                    // Empty if the pins were just hidden for this capture.
                    let pins = board.visible_content_rects();
                    match overlay::Overlay::open(trigger_window, &settings, annotate_prefs, &pins) {
                        Ok(opened) => capture = opened,
                        Err(n) => report(FromHelper::Notice(n)),
                    }
                    if capture.is_none() {
                        if let Some(ids) = hidden.take() {
                            board.restore_after_capture(&ids);
                        }
                        #[cfg(feature = "shot-test-actions")]
                        screen.restore_after_capture();
                    }
                } else {
                    #[cfg(feature = "shot-test-actions")]
                    screen.run(action, trigger_window, &settings, &mut session);
                }
            }
        }
        board.drain_inputs();
        let time = now();
        let tick = DISPLAY_CHANGED.replace(false)
            || (msg.hwnd == control && msg.message == WM_TIMER && msg.wParam.0 == TICK_TIMER)
            || time.saturating_sub(last_tick) >= 250;
        if let Some(active) = &capture {
            let result = active.finished(tick, &mut output, &mut board, &mut custom_colors);
            let prefs = active.prefs();
            if prefs != annotate_prefs {
                annotate_prefs = prefs;
                report(FromHelper::AnnotatePrefs(prefs));
            }
            if result != Ok(false) {
                capture = None;
                if let Some(ids) = hidden.take() {
                    board.restore_after_capture(&ids);
                }
                #[cfg(feature = "shot-test-actions")]
                screen.restore_after_capture();
                if let Err(notice) = result {
                    report(FromHelper::Notice(notice));
                }
            }
        }
        output.after_dispatch();
        let copying = board.poll_copies(time);
        #[cfg(feature = "shot-test-actions")]
        let copying = screen.poll(time) || copying;
        if copying {
            unsafe {
                SetTimer(Some(control), COPY_TIMER, USER_TIMER_MINIMUM, None);
            }
        }
        if tick {
            board.tick(time);
            last_tick = time;
        }
        #[cfg(feature = "shot-test-actions")]
        let state = screen.state();
        #[cfg(not(feature = "shot-test-actions"))]
        let state = State::default();
        let state = capture
            .as_ref()
            .map_or(state, |active| active.merge_state(state));
        if let Some(message) = session.observe(now(), output.merge_state(board.merge_state(state)))
        {
            let done = matches!(message, FromHelper::IdleExit {});
            report(message);
            if done {
                unsafe { ExitProcess(0) }
            }
        }
    }
}

fn register(name: PCWSTR, proc: WNDPROC) -> windows::core::Result<()> {
    unsafe {
        let class = WNDCLASSW {
            hInstance: GetModuleHandleW(None)?.into(),
            lpszClassName: name,
            lpfnWndProc: proc,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return Err(windows::core::Error::from_thread());
        }
    }
    Ok(())
}

fn control_window() -> windows::core::Result<HWND> {
    register(CONTROL, Some(control_proc))?;
    unsafe {
        // A hidden top-level window receives session broadcasts even between runs.
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            CONTROL,
            None,
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(GetModuleHandleW(None)?.into()),
            None,
        )?;
        if SetTimer(Some(hwnd), TICK_TIMER, 250, None) == 0 {
            return Err(windows::core::Error::from_thread());
        }
        Ok(hwnd)
    }
}

unsafe extern "system" fn control_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_CLOSE => ExitProcess(0),
        WM_DISPLAYCHANGE => {
            DISPLAY_CHANGED.set(true);
            // Do not wait for a popup on the removed display to be dismissed.
            let _ = EndMenu();
        }
        // TrackPopupMenuEx may dispatch a wakeup before the outer loop sees it.
        RUN => {
            NESTED_RUN.set(true);
            let _ = EndMenu();
        }
        // One shot. The outer loop starts it again while a copy waits.
        WM_TIMER if w.0 == COPY_TIMER => {
            let _ = KillTimer(Some(h), COPY_TIMER);
        }
        _ => (),
    }
    session_message(h, m, w, l)
}

// https://learn.microsoft.com/en-us/windows/win32/shutdown/wm-queryendsession
// https://learn.microsoft.com/en-us/windows/win32/shutdown/wm-endsession
unsafe fn session_message(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_QUERYENDSESSION => LRESULT(1),
        WM_ENDSESSION if w.0 != 0 => ExitProcess(0),
        _ => DefWindowProcW(h, m, w, l),
    }
}

#[cfg(all(test, not(feature = "shot-test-actions")))]
#[test]
fn no_acceptance_actions_in_release_protocol() {
    assert!(ft_shot_core::wire::TEST_ACTIONS.is_empty());
}
