#![windows_subsystem = "windows"]

#[cfg(feature = "shot-test-actions")]
mod acceptance;
pub mod annotate_win;
mod ask;
pub mod capture;
mod escape;
#[cfg(not(feature = "shot-test-actions"))]
mod file_clipboard;
#[cfg(not(feature = "shot-test-actions"))]
mod image_clipboard;
mod labels;
mod made;
mod menu;
mod ocr;
mod overlay;
pub mod pin_window;
mod platform;
mod protocol;
mod reader;
mod record;
mod result_window;
pub mod save;
mod scroll;
mod session;
mod source;
mod theme;

use ft_shot_core::annotate::AnnotatePrefs;
use ft_shot_core::notice::Notice;
use ft_shot_core::pin::glow::FRAME_MS;
use ft_shot_core::region::Purpose;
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
const GLOW_TIMER: usize = 3;

thread_local! {
    static DISPLAY_CHANGED: Cell<bool> = const { Cell::new(false) };
    static NESTED_RUN: Cell<bool> = const { Cell::new(false) };
}

fn main() {
    if reader::requested() {
        reader::run();
    }
    #[cfg(not(feature = "shot-test-actions"))]
    if source::reader::requested() {
        return source::reader::run();
    }
    let Some((mut input, mut output)) = platform::install() else {
        return;
    };
    // Before what `platform` does then, which ends the program.
    ft_win_common::crash::install_as_told(ft_common::crash::Program::Screenshot);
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
            ToHelper::Run { .. }
            | ToHelper::PinPicture { .. }
            | ToHelper::AnnotatePrefs(_)
            | ToHelper::Recognition(_)
            | ToHelper::Sounds(_)
            | ToHelper::Choices(_)
            | ToHelper::Interface { .. } => {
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
    record::leave();
    // EOF also has to work while the overlay thread cannot pump messages.
    end()
}

/// Whatever panicked before was caught: its note must not say that the program
/// ended with it.
fn end() -> ! {
    ft_win_common::crash::ends_well();
    unsafe { ExitProcess(0) }
}

fn event_loop(control: HWND, rx: mpsc::Receiver<ToHelper>) {
    let mut session = Session::default();
    let mut board = PinBoard::default();
    #[cfg(not(feature = "shot-test-actions"))]
    board.set_clipboard(
        image_clipboard::adapter(control),
        image_clipboard::number(control),
    );
    #[cfg(not(feature = "shot-test-actions"))]
    let mut recognition = {
        let engine = std::sync::Arc::new(ocr::winrt::System);
        let entries = ocr::pins::Entries::new(engine, result_window::adapter(control), control);
        board.set_menu_provider(entries.provider());
        entries
    };
    #[cfg(feature = "shot-test-actions")]
    let mut recognition = acceptance::entries(control, &mut board);
    let mut recognition_prefs = recognition.prefs();
    let mut capture: Option<std::rc::Rc<overlay::Overlay>> = None;
    let mut scrolling: Option<scroll::Scrolling> = None;
    let mut recording: Option<record::Recording> = None;
    let mut told: Option<record::Told> = None;
    // What came of a GIF while it was hidden, if a recording began before it
    // could be seen. It is told after that of the recording.
    let mut untold: Vec<record::Told> = Vec::new();
    let mut leftovers = record::Leftovers::default();
    // Of the capture that is open, for a recording that comes of it.
    let mut chosen = None;
    let mut annotate_prefs = AnnotatePrefs::default();
    let mut sounds = ft_shot_core::record::Sounds::default();
    let mut choices = ft_shot_core::record::Choices::default();
    let mut custom_colors = [0u32; 16];
    let mut hidden = None;
    let mut output = overlay::Output::default();
    let mut controls = capture::controls::Reader::default();
    #[cfg(not(feature = "shot-test-actions"))]
    let clipboard = source::system();
    #[cfg(feature = "shot-test-actions")]
    let clipboard = acceptance::clipboard();
    #[cfg(not(feature = "shot-test-actions"))]
    let dialog = source::dialog::Setup::default();
    #[cfg(feature = "shot-test-actions")]
    let dialog = acceptance::file_dialog();
    let mut desk = source::Desk::new(clipboard, dialog, ocr::wake(control));
    let mut last_tick = now();
    session.observe(now(), State::default());
    #[cfg(feature = "shot-test-actions")]
    let mut screen = acceptance::Screen::default();
    #[cfg(feature = "shot-test-actions")]
    screen.install(control);
    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
        let run = msg.hwnd == control && msg.message == RUN;
        let prompt = !run && recognition.prompt_message(&msg);
        #[cfg(feature = "shot-test-actions")]
        let prompt = prompt || !run && screen.prompt_message(&msg);
        if !run
            && !prompt
            && !capture
                .as_ref()
                .and_then(|o| o.confirm_hwnd())
                .is_some_and(|h| unsafe { IsDialogMessageW(h, &msg).as_bool() })
            && !recording
                .as_ref()
                .and_then(|r| r.confirm_hwnd())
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
        let mut unanswered = false;
        if NESTED_RUN.replace(false) || run {
            while let Ok(command) = rx.try_recv() {
                let (action, trigger_window, settings, ends, program) = match command {
                    ToHelper::AnnotatePrefs(prefs) => {
                        annotate_prefs = prefs;
                        continue;
                    }
                    ToHelper::Recognition(prefs) => {
                        recognition_prefs = prefs.clone();
                        recognition.set_prefs(prefs);
                        continue;
                    }
                    ToHelper::Sounds(kept) => {
                        sounds = kept;
                        continue;
                    }
                    ToHelper::Choices(kept) => {
                        choices = kept;
                        continue;
                    }
                    ToHelper::Interface { language } => {
                        ft_common::lang::set(language);
                        labels::renew();
                        continue;
                    }
                    ToHelper::PinPicture {
                        picture,
                        taken,
                        topmost,
                        ..
                    } => {
                        // As a Run of 贴图 from a file.
                        unanswered = true;
                        #[cfg(feature = "shot-test-actions")]
                        let testing = screen.state().overlay;
                        #[cfg(not(feature = "shot-test-actions"))]
                        let testing = false;
                        let busy = capture.is_some() || scrolling.is_some() || recording.is_some();
                        if busy || testing {
                            continue;
                        }
                        let pinned = if board.dialog_open() {
                            Err(Notice::DialogOpen)
                        } else {
                            desk.pin_picture(picture, taken, topmost, now())
                        };
                        if let Err(notice) = pinned {
                            report(FromHelper::Notice(notice));
                        }
                        continue;
                    }
                    ToHelper::Run {
                        action,
                        trigger_window,
                        settings,
                        ends,
                        program,
                    } => (action, trigger_window, settings, ends, program),
                    _ => continue,
                };
                // Also when nothing comes of it, or not yet.
                unanswered |= matches!(action, Action::PinClipboard | Action::PinFile);
                #[cfg(feature = "shot-test-actions")]
                let testing = screen.state().overlay;
                #[cfg(not(feature = "shot-test-actions"))]
                let testing = false;
                leftovers.look(&settings.record_folder);
                if let Some(active) = &mut recording {
                    if action == Action::Record {
                        active.again();
                    }
                    // The host waits for an answer, or the next press is lost.
                    unanswered = true;
                    continue;
                }
                if capture.is_some() || scrolling.is_some() || testing {
                    continue;
                }
                if action == Action::Record && told.as_ref().is_some_and(record::Told::at_work) {
                    unanswered = true;
                    report(FromHelper::Notice(Notice::MakingGif));
                    continue;
                }
                let purpose = match action {
                    Action::Capture => Some(Purpose::Capture(settings.selection)),
                    Action::Ocr => Some(Purpose::Ocr),
                    Action::Record => Some(Purpose::Record),
                    _ => None,
                };
                #[cfg(feature = "shot-test-actions")]
                let purpose = purpose.filter(|_| !screen.replaces(action));
                if matches!(
                    action,
                    Action::TogglePins | Action::ClosePins | Action::ManagePins
                ) {
                    // A press that changes nothing needs an answer as well.
                    unanswered = true;
                    board.handle_run(action, trigger_window, false);
                } else if board.dialog_open() {
                    unanswered = true;
                    report(FromHelper::Notice(Notice::DialogOpen));
                    continue;
                } else if let Some(purpose) = purpose {
                    unanswered = true;
                    if !capture::input_desktop() {
                        continue;
                    }
                    // Reported once the picture is taken, to stay out of it.
                    let mut notices = Vec::new();
                    let wanted = purpose != Purpose::Ocr
                        || recognition.begin_capture(&mut |n| notices.push(n));
                    if !wanted {
                        for n in notices {
                            report(FromHelper::Notice(n));
                        }
                        continue;
                    }
                    told.take_if(|shown| !shown.hide());
                    output.reset();
                    board.put_out_glows();
                    if settings.hide_pins {
                        hidden = Some(board.hide_visible_for_capture());
                        recognition.follow(&board);
                        #[cfg(feature = "shot-test-actions")]
                        screen.hide_for_capture();
                    }
                    // Empty if the pins were just hidden for this capture.
                    let shown = board.visible_content_rects();
                    let opened = overlay::Overlay::open(
                        trigger_window,
                        purpose,
                        &settings,
                        annotate_prefs,
                        &shown,
                        program,
                        &mut controls,
                    );
                    #[cfg(feature = "shot-test-actions")]
                    let opened = screen.opened(opened);
                    match opened {
                        Ok(opened) => capture = opened,
                        Err(n) => notices.push(n),
                    }
                    for n in notices {
                        report(FromHelper::Notice(n));
                    }
                    chosen = Some((settings, ends));
                    if capture.is_none() {
                        recognition.end_capture();
                        if let Some(ids) = hidden.take() {
                            board.restore_after_capture(&ids);
                        }
                        #[cfg(feature = "shot-test-actions")]
                        screen.restore_after_capture();
                    }
                } else if action == Action::PinClipboard {
                    if let Err(n) = desk.pin_clipboard(settings.topmost, now()) {
                        report(FromHelper::Notice(n));
                    }
                } else if action == Action::PinFile {
                    let back = HWND(trigger_window as usize as *mut _);
                    if let Err(n) = desk.pin_file(settings.topmost, back) {
                        report(FromHelper::Notice(n));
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
        let mut notify = |notice| report(FromHelper::Notice(notice));
        if tick {
            let notices = told.iter_mut().chain(&mut untold);
            notices.for_each(record::Told::look_at_screens);
        }
        let mut ended = false;
        if let Some(active) = &capture {
            active
                .making
                .set(told.as_ref().is_some_and(record::Told::at_work));
            let mut result = active.finished(tick, &mut output, &mut board, &mut custom_colors);
            if result == Ok(false) && !active.paused() {
                result = recognition.capture(active, time, &mut notify);
            }
            let prefs = active.prefs();
            if prefs != annotate_prefs {
                annotate_prefs = prefs;
                report(FromHelper::AnnotatePrefs(prefs));
            }
            if result != Ok(false) {
                let long = active.scroll().filter(|_| result == Ok(true));
                let film = active.record().filter(|_| result == Ok(true));
                let film = film.map(|region| (region, active.take_marks()));
                let program = active.program();
                capture = None;
                recognition.end_capture();
                if let Some((region, topmost)) = long {
                    // A pin over the region would be in every frame.
                    hidden.get_or_insert_with(|| board.hide_visible_for_capture());
                    recognition.follow(&board);
                    match scroll::Scrolling::open(region, topmost, program.clone()) {
                        Ok(opened) => scrolling = Some(opened),
                        Err(notice) => result = Err(notice),
                    }
                }
                if let Some(((region, marks), (settings, ends))) = film.zip(chosen.take()) {
                    // The film has the pins in it that are not hidden.
                    if let Some(ids) = hidden.take() {
                        board.restore_after_capture(&ids);
                    }
                    let start = record::Start {
                        region,
                        marks,
                        settings: *settings,
                        ends,
                        program,
                    };
                    match record::Recording::open(start, sounds.clone(), choices) {
                        Ok(opened) => recording = Some(opened),
                        Err(notice) => result = Err(notice),
                    }
                }
                ended = scrolling.is_none();
                if let Err(notice) = result {
                    report(FromHelper::Notice(notice));
                }
            }
        } else if let Some(active) = &mut scrolling {
            let result = active.poll(tick, &mut board);
            if result != Ok(false) {
                scrolling = None;
                ended = true;
                if let Err(notice) = result {
                    report(FromHelper::Notice(notice));
                }
            }
        } else if let Some(active) = &mut recording {
            let result = active.poll(tick, &mut custom_colors);
            let prefs = active.prefs();
            if prefs != annotate_prefs {
                annotate_prefs = prefs;
                report(FromHelper::AnnotatePrefs(prefs));
            }
            if *active.sounds() != sounds {
                sounds.clone_from(active.sounds());
                report(FromHelper::Sounds(sounds.clone()));
            }
            if active.choices() != choices {
                choices = active.choices();
                report(FromHelper::Choices(choices));
            }
            match result {
                Ok(None) => (),
                Ok(Some(outcome)) => {
                    // First, for there is one bar at a time.
                    recording = None;
                    if let record::Outcome::Saved(film) = outcome {
                        match film.tell(report) {
                            Ok(shown) => untold.extend(told.replace(shown)),
                            Err(notice) => report(FromHelper::Notice(notice)),
                        }
                    }
                }
                Err(notice) => {
                    recording = None;
                    report(FromHelper::Notice(notice));
                }
            }
        } else if let Some(shown) = &mut told {
            let before = choices;
            let next = shown.poll(&mut choices);
            if choices != before {
                report(FromHelper::Choices(choices));
            }
            // First, for there is one bar at a time.
            let over = told.take_if(|_| next != record::Next::Stay);
            let again = over.filter(|_| next == record::Next::Again);
            if let Some(start) = again.and_then(record::Told::again) {
                match record::Recording::open(start, sounds.clone(), choices) {
                    Ok(opened) => recording = Some(opened),
                    Err(notice) => report(FromHelper::Notice(notice)),
                }
            }
        } else {
            told = untold.pop().or_else(|| leftovers.poll(choices));
        }
        if ended {
            if let Some(ids) = hidden.take() {
                board.restore_after_capture(&ids);
            }
            #[cfg(feature = "shot-test-actions")]
            screen.restore_after_capture();
        }
        output.after_dispatch();
        // The answer to a press goes out before anything that comes of it.
        if unanswered {
            desk.poll_again();
        } else {
            let busy = capture.is_some() || scrolling.is_some() || recording.is_some();
            desk.poll(&mut board, busy, time, &mut notify);
        }
        let copying = board.poll_copies(time);
        let copying = recognition.poll(&board, time, &mut notify) || copying;
        let prefs = recognition.prefs();
        if prefs != recognition_prefs {
            recognition_prefs = prefs.clone();
            report(FromHelper::Recognition(prefs));
        }
        #[cfg(feature = "shot-test-actions")]
        let copying = screen.poll(time) || copying;
        if copying {
            unsafe {
                SetTimer(Some(control), COPY_TIMER, USER_TIMER_MINIMUM, None);
            }
        }
        if board.glow(time) {
            unsafe {
                SetTimer(Some(control), GLOW_TIMER, FRAME_MS as u32, None);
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
        let state = desk.merge_state(recognition.merge_state(state));
        let state = capture
            .as_ref()
            .map_or(state, |active| active.merge_state(state));
        let state = scrolling
            .as_ref()
            .map_or(state, |active| active.merge_state(state));
        let state = recording
            .as_ref()
            .map_or(state, |active| active.merge_state(state));
        let notices = told.iter().chain(&untold);
        let state = notices.fold(state, |state, shown| shown.merge_state(state));
        let state = output.merge_state(board.merge_state(state));
        // Until the host hears of a state, it takes every further press of the
        // key for a repeat. Nothing changed if no capture opened, for example.
        let answer = unanswered.then_some(FromHelper::State(state));
        if let Some(message) = session.observe(now(), state).or(answer) {
            let done = matches!(message, FromHelper::IdleExit {});
            report(message);
            if done {
                end()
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
        WM_CLOSE => {
            record::leave();
            end()
        }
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
        // One shot. The outer loop starts it again while a copy waits or a
        // light changes.
        WM_TIMER if matches!(w.0, COPY_TIMER | GLOW_TIMER) => {
            let _ = KillTimer(Some(h), w.0);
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
        WM_ENDSESSION if w.0 != 0 => {
            record::leave();
            end()
        }
        _ => DefWindowProcW(h, m, w, l),
    }
}

#[cfg(all(test, not(feature = "shot-test-actions")))]
#[test]
fn no_acceptance_actions_in_release_protocol() {
    assert!(ft_shot_core::wire::TEST_ACTIONS.is_empty());
}
