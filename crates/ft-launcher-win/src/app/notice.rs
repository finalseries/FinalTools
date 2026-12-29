//! The notice window, reminders and clicks.

use super::*;

/// How a notice about a command hotkey begins ([`notice_page`]).
pub(super) const COMMAND_NOTICE: Text = Text::new("FinalTools：应用与动作的快捷键", "FinalTools: App or action shortcut");
pub(super) const NOTICE_CLASS: &str = "FinalTools.Notice";
const NOTICE_TIMER: usize = 1;

const NOTICE_MS: u32 = 8000;

/// What a click on the notice does once it has hidden it (N1 b).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NoticeClick {
    /// The notice carried no entry: nothing more.
    Nothing,
    /// The settings window opens on 快捷键.
    Open,
    /// It carried the entry, but a nested loop of ours runs or the colour dialog is open: one log line, nothing opens.
    Blocked,
}

/// N1 (b): a notice with the entry opens 快捷键 unless a nested loop of ours runs or the colour dialog is open.
fn notice_click(entry: bool, nested_loop: bool, colour_dialog: bool) -> NoticeClick {
    match (entry, nested_loop || colour_dialog) {
        (false, _) => NoticeClick::Nothing,
        (true, false) => NoticeClick::Open,
        (true, true) => NoticeClick::Blocked,
    }
}

/// Repaints the notice window if it shows.
pub(super) fn invalidate_notice() {
    let h = handles();
    // SAFETY: plain query and repaint of our own window.
    unsafe {
        if IsWindowVisible(h.notice).as_bool() {
            let _ = InvalidateRect(Some(h.notice), None, true);
        }
    }
}

// ------------------------------------------------------------------------------------------------ notice

/// A notice (REQ-05, REQ-74): a small window that does not take the focus, near the bottom of the monitor
/// under the pointer, gone after a few seconds or on a click.
pub(super) fn show_notice(text: &str) {
    log(&format!("notice: {text}"));
    place_notice(text);
}

thread_local! {
    /// PR 10's L5 (fix round 3): the start's report as it was placed (the startup-entry warning, kept files, the
    /// clipboard limits), or that report with a hold reminder after it; `None` when the start told nothing.
    pub(super) static START_NOTICE: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// PR 9's hold reminder (`cliphold`'s tell). While the start's report is still the notice on screen, the reminder goes
/// after it, so what the start had to tell is not replaced; otherwise it shows as any notice.
pub(crate) fn show_reminder(text: &str) {
    let start = START_NOTICE.with(|s| s.borrow().clone());
    let h = handles();
    // SAFETY: a plain query on our notice window.
    let shown = unsafe { IsWindowVisible(h.notice).as_bool() };
    let current = with(|a| a.notice.clone()).unwrap_or_default();
    match joined_notice(start.as_deref(), &current, shown, text) {
        Some(joined) => {
            START_NOTICE.with(|s| *s.borrow_mut() = Some(joined.clone()));
            // The start's notice keeps its click (a hotkey notice opens 快捷键).
            let linked = with(|a| a.notice_entry).unwrap_or(false);
            log(&format!("notice: {joined}"));
            place_entry(&joined, linked);
        }
        None => show_notice(text),
    }
}

/// L5's rule: the notice to place for `reminder` when the start placed `start` and `current` is the notice now
/// (`shown`: on screen). `None`: the reminder alone. A reminder the joined text already ends with is not added again.
fn joined_notice(start: Option<&str>, current: &str, shown: bool, reminder: &str) -> Option<String> {
    let start = start.filter(|s| shown && *s == current)?;
    if start.ends_with(reminder) {
        return Some(start.to_string());
    }
    Some(lang::sentences([start, reminder]))
}

/// Shows a notice without logging it.
pub(super) fn place_notice(text: &str) {
    place_entry(text, false);
}

/// The height of the notice window at `width` for all of `text`. Both count the window's border, which the text and
/// its margins ([`on_notice`]'s paint) do not get.
fn notice_height(hwnd: HWND, font: HFONT, text: &str, dpi: u32, width: i32) -> i32 {
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    // SAFETY: plain queries and measuring on our own window, with a font the app owns.
    unsafe {
        let (mut outer, mut client) = (RECT::default(), RECT::default());
        let _ = GetWindowRect(hwnd, &mut outer);
        let _ = GetClientRect(hwnd, &mut client);
        let border = (outer.right - outer.left - client.right, outer.bottom - outer.top - client.bottom);
        let mut rc = RECT { left: 0, top: 0, right: width - border.0 - 2 * px(dpi, 16), bottom: 0 };
        let hdc = windows::Win32::Graphics::Gdi::GetDC(Some(hwnd));
        let old = SelectObject(hdc, font.into());
        DrawTextW(hdc, &mut wide, &mut rc, DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX);
        SelectObject(hdc, old);
        windows::Win32::Graphics::Gdi::ReleaseDC(Some(hwnd), hdc);
        rc.bottom + 2 * px(dpi, 12) + border.1
    }
}

/// Shows a notice, `linked` if a click on it opens 快捷键. Text and flag are published in one borrow, before the test
/// state is written (S4).
fn place_entry(text: &str, linked: bool) {
    let h = handles();
    let (mons, font) = match with(|a| {
        if let Some(held) = &mut a.held { held.place(text, &a.notice, linked) }
        a.notice = text.to_string();
        a.notice_entry = linked;
        (a.monitors.clone(), a.font)
    }) {
        Some(v) => v,
        None => return,
    };
    let at = mons.place_input(Monitors::pointer_now());
    let Some(m) = mons.infos.get(at.pointer_monitor).or(mons.infos.first()) else { return };
    let dpi = m.dpi.0;
    let width = px(dpi, 480).min(m.work.width());
    let height = notice_height(h.notice, font, text, dpi, width);
    // SAFETY: showing our own notice window.
    unsafe {
        let x = m.work.left + (m.work.width() - width) / 2;
        let y = m.work.bottom - height - px(dpi, 24);
        // During a pick the notice goes right under the overlay: it never covers it or takes its clicks (03).
        let after = picker::overlay().unwrap_or(HWND_TOPMOST);
        let _ = SetWindowPos(h.notice, Some(after), x, y, width, height, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        let _ = InvalidateRect(Some(h.notice), None, true);
        SetTimer(Some(h.notice), NOTICE_TIMER, NOTICE_MS, None);
    }
    // Test builds only: every placement counts, before its state write, so two placements of one text differ.
    #[cfg(feature = "desktop-tests")]
    NOTICES.with(|c| c.set(c.get() + 1));
    write_test_state();
}

/// Begins a hold of notices; false when one is already on, and then the caller releases nothing.
pub(super) fn hold_notices() -> bool {
    with(|a| {
        if a.held.is_some() {
            return false;
        }
        a.held = Some(LinkedHeld::new());
        true
    })
    .unwrap_or(false)
}

/// Logs a notice as [`show_notice`] does; holds it while a hold is on, and shows it otherwise.
pub(super) fn hold_or_show(text: &str) {
    hold_or_show_as(text, false);
}

fn hold_or_show_as(text: &str, linked: bool) {
    log(&format!("notice: {text}"));
    let held = with(|a| match &mut a.held {
        Some(h) => {
            h.push(text.to_string(), linked);
            true
        }
        None => false,
    })
    .unwrap_or(false);
    if !held {
        place_entry(text, linked);
    }
}

/// Ends the hold: the notices placed during it and still to be read, the held ones and `report`, joined on one line,
/// are placed once. Only the notice already on screen: nothing new is placed.
pub(super) fn release_notices(report: Option<&str>) {
    if let Some((text, linked)) = with(|a| a.held.take().and_then(|h| h.release(&a.notice, report))).flatten() {
        place_entry(&text, linked);
    }
}

/// A hotkey notice (Q6): shown as any notice, and a click on it opens 快捷键.
pub(super) fn show_linked_notice(text: &str) {
    log(&format!("notice: {text}"));
    place_entry(text, true);
}

/// [`hold_or_show`] for a hotkey notice: the entry goes with it into the join.
pub(super) fn hold_or_show_linked(text: &str) {
    hold_or_show_as(text, true);
}

pub(super) unsafe extern "system" fn notice_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let handled = guarded("notice message", || on_notice(hwnd, msg)).flatten();
    match handled {
        Some(r) => r,
        // SAFETY: default handling of a message for our window.
        None => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

pub(super) fn hide_notice(hwnd: HWND) {
    log("notice: closed");
    with(|a| {
        a.notice.clear();
        a.notice_entry = false;
    });
    // SAFETY: hiding our own window and stopping its timer.
    unsafe {
        let _ = KillTimer(Some(hwnd), NOTICE_TIMER);
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
    write_test_state();
}

/// The page a notice with the entry opens: where the hotkey it names is changed. The notice may have come before the
/// language changed (04's REQ-442).
pub(super) fn notice_page(text: &str) -> settings::PageId {
    if COMMAND_NOTICE.both().iter().any(|begins| text.starts_with(begins)) {
        settings::PageId::Commands
    } else {
        settings::PageId::Hotkeys
    }
}

/// A click on the notice hides it. If the notice carried the entry (`notice_entry`), the settings window opens on 快捷键
/// (REQ-401 ③) through `open_settings_at`, unless a nested loop of ours runs or the system colour dialog is open:
/// then one log line and nothing opens (R9, as the tray and the hotkeys then). The foreground is not promised: the
/// notice never activates (WS_EX_NOACTIVATE, MA_NOACTIVATE), and no page settles whether its click counts as our last
/// input (R10). Test builds advance `notice_clicks` and write the test state after the gate and the decision to open,
/// on every return path, so a test that sees the count grow sees what the click did (T5).
fn notice_clicked(hwnd: HWND) {
    let (entry, page) = with(|a| (a.notice_entry, notice_page(&a.notice))).unwrap_or((false, settings::PageId::Hotkeys));
    hide_notice(hwnd);
    let launcher = handles().hwnd;
    let click = notice_click(entry, nested_loop_running(launcher), crate::dialogs::system_dialog_open());
    if click == NoticeClick::Blocked {
        log("notice: clicked while a dialog is open; nothing opened");
    }
    // T5: counted after the gate and the decision to open, before what the decision runs, so the count never runs
    // ahead of what the click did: for an open, the window's own start is part of this message.
    if click == NoticeClick::Open {
        open_settings_at(|h| settings::Entry::Notice { launcher: h }, Some(page));
        if page == settings::PageId::Commands {
            settings::show_command_hotkeys();
        }
    }
    #[cfg(feature = "desktop-tests")]
    NOTICE_CLICKS.with(|c| c.set(c.get() + 1));
    write_test_state();
}

fn on_notice(hwnd: HWND, msg: u32) -> Option<LRESULT> {
    match msg {
        WM_MOUSEACTIVATE => Some(LRESULT(MA_NOACTIVATE as isize)),
        WM_TIMER => {
            hide_notice(hwnd);
            Some(LRESULT(0))
        }
        // Every left press on a window of ours reaches the launcher's session while it shows: a press here voids a
        // confirm step (03's REQ-311), as one on the input window does.
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK if !history_shown() => {
            // SAFETY: plain queries; the time of the message being handled is when the press was made.
            let (double_click_ms, made) = unsafe { (GetDoubleClickTime(), GetMessageTime() as u32) };
            dispatch(Event::Pressed { spot: Spot::Elsewhere, double: msg == WM_LBUTTONDBLCLK, double_click_ms, made });
            None
        }
        WM_LBUTTONUP => {
            notice_clicked(hwnd);
            Some(LRESULT(0))
        }
        // A close from outside hides it: the default would destroy it, and every later notice would use a dead handle.
        WM_CLOSE => {
            hide_notice(hwnd);
            Some(LRESULT(0))
        }
        WM_PAINT => {
            let (text, palette, font) = with(|a| (a.notice.clone(), a.palette, a.font))?;
            let mut ps = PAINTSTRUCT::default();
            // SAFETY: the paint cycle of our window with objects the app owns.
            unsafe {
                let dpi = GetDpiForWindow(hwnd).max(96);
                let hdc = BeginPaint(hwnd, &mut ps);
                let mut rc = RECT::default();
                let _ = GetClientRect(hwnd, &mut rc);
                let brush = CreateSolidBrush(palette.background.colorref());
                FillRect(hdc, &rc, brush);
                let _ = DeleteObject(brush.into());
                let old = SelectObject(hdc, font.into());
                SetBkMode(hdc, TRANSPARENT);
                SetTextColor(hdc, palette.text.colorref());
                let mut r = RECT { left: px(dpi, 16), top: px(dpi, 12), right: rc.right - px(dpi, 16), bottom: rc.bottom - px(dpi, 12) };
                let mut wide: Vec<u16> = text.encode_utf16().collect();
                DrawTextW(hdc, &mut wide, &mut r, DT_LEFT | DT_WORDBREAK | DT_NOPREFIX);
                SelectObject(hdc, old);
                let _ = EndPaint(hwnd, &ps);
            }
            Some(LRESULT(0))
        }
        WM_ERASEBKGND => Some(LRESULT(1)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// L5: a reminder while the start's report is on screen goes after it, once; when the start told nothing, its
    /// notice was replaced or hidden, the reminder shows alone.
    #[test]
    fn l5_a_reminder_goes_after_the_start_report_on_screen() {
        let (start, reminder) = ("FinalTools：设置无法读取。", "暂未生效。");
        assert_eq!(joined_notice(Some(start), start, true, reminder), Some(lang::sentences([start, reminder])));
        let joined = lang::sentences([start, reminder]);
        assert_eq!(joined_notice(Some(&joined), &joined, true, reminder), Some(joined.clone()), "not twice");
        assert_eq!(joined_notice(None, "", true, reminder), None);
        assert_eq!(joined_notice(Some(start), "已导出备份。", true, reminder), None, "replaced meanwhile");
        assert_eq!(joined_notice(Some(start), start, false, reminder), None, "no longer on screen");
    }

    /// The room the paint gives the text holds all its lines, tails of letters included, at every length.
    #[test]
    fn a_notice_is_high_enough_for_its_text() {
        for dpi in [96, 144, 192] {
            // SAFETY: a hidden window with the notice's style and a font, both destroyed below.
            unsafe {
                let hwnd = CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!(""), WS_POPUP | WS_BORDER, 0, 0, 100, 40, None, None, None, None).unwrap();
                let font = CreateFontW(-px(dpi, 20), 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, 0, crate::tool::FONT);
                let width = px(dpi, 480);
                for n in 1..90 {
                    let text = "g ".repeat(n);
                    let height = notice_height(hwnd, font, &text, dpi, width);
                    SetWindowPos(hwnd, None, 0, 0, width, height, SWP_NOACTIVATE | SWP_NOZORDER).unwrap();
                    let mut client = RECT::default();
                    GetClientRect(hwnd, &mut client).unwrap();
                    let mut needs = RECT { right: client.right - 2 * px(dpi, 16), ..Default::default() };
                    let hdc = windows::Win32::Graphics::Gdi::GetDC(Some(hwnd));
                    let old = SelectObject(hdc, font.into());
                    let mut wide: Vec<u16> = text.encode_utf16().collect();
                    DrawTextW(hdc, &mut wide, &mut needs, DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX);
                    SelectObject(hdc, old);
                    windows::Win32::Graphics::Gdi::ReleaseDC(Some(hwnd), hdc);
                    assert_eq!(client.bottom - 2 * px(dpi, 12), needs.bottom, "{n} letters at {dpi} dpi");
                }
                DestroyWindow(hwnd).unwrap();
                let _ = DeleteObject(font.into());
            }
        }
    }

    /// N1 (b): a click on a notice with the entry opens 快捷键 unless a nested loop of ours runs or the colour dialog
    /// is open; a notice without the entry does nothing more in any case.
    #[test]
    fn n1_a_notice_click_opens_nothing_inside_a_dialog() {
        for nested in [false, true] {
            for dialog in [false, true] {
                assert_eq!(notice_click(false, nested, dialog), NoticeClick::Nothing, "no entry, nested {nested}, dialog {dialog}");
                let want = if nested || dialog { NoticeClick::Blocked } else { NoticeClick::Open };
                assert_eq!(notice_click(true, nested, dialog), want, "entry, nested {nested}, dialog {dialog}");
            }
        }
    }
}
