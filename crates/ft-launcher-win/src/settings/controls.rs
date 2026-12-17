//! The settings window's controls: classic user32 controls created with no position (the layout moves them), what
//! the window writes into them, and how its owner-drawn rows are painted.

use std::cell::Cell;

use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreatePen, CreateSolidBrush, DeleteObject, DrawFocusRect, DrawTextW, Ellipse, FillRect, FrameRect, InvalidateRect, RoundRect,
    SelectObject, SetBkMode, SetTextColor, DT_CALCRECT, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, HDC,
    HFONT,
    PS_SOLID, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, ODS_FOCUS, ODS_SELECTED};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, GetWindowLongPtrW, SendMessageW, SetWindowLongPtrW, SetWindowTextW, BS_NOTIFY, BS_OWNERDRAW, ES_AUTOHSCROLL,
    GWLP_USERDATA, HMENU,
    LBS_HASSTRINGS, LBS_NOTIFY, LBS_OWNERDRAWFIXED, LB_ADDSTRING, LB_GETCURSEL, LB_GETTEXT, LB_GETTEXTLEN, LB_SETCURSEL,
    LB_SETITEMHEIGHT, LB_RESETCONTENT, LBS_NOINTEGRALHEIGHT, WINDOW_EX_STYLE, WINDOW_STYLE, WM_SETFONT, WS_CHILD, WS_GROUP, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
};

use super::layout::scale;
use crate::theme::{Palette, Rgb};

thread_local! {
    /// Set while the window writes a field's text itself: the `EN_CHANGE` that write causes is not the user's.
    static OWN_TEXT: Cell<bool> = const { Cell::new(false) };
}

/// Whether the text change being reported is the window's own write.
pub fn own_text() -> bool {
    OWN_TEXT.with(|o| o.get())
}

/// A control of `parent`, created at no size: the layout places it.
pub fn child(parent: HWND, class: PCWSTR, text: &str, style: WINDOW_STYLE, id: u16) -> Option<HWND> {
    // SAFETY: creating a child of our own window; the strings outlive the call.
    unsafe {
        let module = GetModuleHandleW(None).ok()?;
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            &HSTRING::from(text),
            WS_CHILD | WS_VISIBLE | style,
            0,
            0,
            0,
            0,
            Some(parent),
            Some(HMENU(usize::from(id) as *mut _)),
            Some(module.into()),
            None,
        )
        .ok()
    }
}

/// A line of text that takes no focus. Its text is written as [`set_label`] writes it.
pub fn label(parent: HWND, text: &str, id: u16) -> Option<HWND> {
    child(parent, w!("STATIC"), &escaped(text), WINDOW_STYLE(0), id)
}

/// A label's text with each `&` doubled: a label shows `&&` as `&` and would take a single one for an access key.
/// A reason line quotes what the user typed, which may hold one.
fn escaped(text: &str) -> String {
    text.replace('&', "&&")
}

/// A label's text as it shows.
pub fn label_text(ctl: HWND) -> String {
    crate::dialogs::text_of(ctl).replace("&&", "&")
}

/// A list that shows every choice, painted by the window (`LBS_OWNERDRAWFIXED`), one tab stop.
pub fn choice_list(parent: HWND, rows: &[&str], id: u16) -> Option<HWND> {
    let style = WS_TABSTOP | WS_GROUP | WINDOW_STYLE((LBS_OWNERDRAWFIXED | LBS_HASSTRINGS | LBS_NOTIFY) as u32);
    let list = child(parent, w!("LISTBOX"), "", style, id)?;
    for r in rows {
        let text = HSTRING::from(*r);
        // SAFETY: a string the list copies during the call.
        unsafe {
            SendMessageW(list, LB_ADDSTRING, None, Some(LPARAM(text.as_ptr() as isize)));
        }
    }
    Some(list)
}

/// A list that scrolls when its rows do not fit (PR 9's engine list), painted by the window, one tab stop.
pub fn scroll_list(parent: HWND, id: u16) -> Option<HWND> {
    let style = WS_TABSTOP | WS_GROUP | WS_VSCROLL | WINDOW_STYLE((LBS_OWNERDRAWFIXED | LBS_HASSTRINGS | LBS_NOTIFY | LBS_NOINTEGRALHEIGHT) as u32);
    child(parent, w!("LISTBOX"), "", style, id)
}

/// Replaces a list's rows; the selection goes. It sends no notice.
pub fn set_rows(list: HWND, rows: &[String]) {
    // SAFETY: messages to our own list; each string is copied during its call.
    unsafe {
        SendMessageW(list, LB_RESETCONTENT, None, None);
        for r in rows {
            let text = HSTRING::from(r.as_str());
            SendMessageW(list, LB_ADDSTRING, None, Some(LPARAM(text.as_ptr() as isize)));
        }
    }
}

/// An on-off switch the window paints (Q4 b): a classic check box keeps a light box in a dark palette, measured by
/// `tests/settings_window.rs`. An owner-drawn button keeps no state, so the switch keeps it in its user data; a
/// click or Space reports `BN_CLICKED`, and `BS_NOTIFY` reports its focus.
pub fn check_box(parent: HWND, text: &str, id: u16) -> Option<HWND> {
    child(parent, w!("BUTTON"), text, WS_TABSTOP | WS_GROUP | WINDOW_STYLE((BS_OWNERDRAW | BS_NOTIFY) as u32), id)
}

/// A one-line number field (4.2): no `ES_NUMBER`, since a paste gets past it anyway, and the whole text is read at
/// commit. The text limit is raised to the largest a one-line edit takes, so no insertion is cut short of it.
pub fn number_field(parent: HWND, id: u16) -> Option<HWND> {
    let edit = child(parent, w!("EDIT"), "", WS_TABSTOP | WS_GROUP | WINDOW_STYLE(ES_AUTOHSCROLL as u32), id)?;
    // SAFETY: a message to our own control.
    unsafe {
        SendMessageW(edit, windows::Win32::UI::Controls::EM_SETLIMITTEXT, Some(WPARAM(0)), Some(LPARAM(0)));
    }
    Some(edit)
}

pub fn set_font(ctl: HWND, font: HFONT) {
    // SAFETY: a message to our own control; the font outlives it (deleted only after the window is gone).
    unsafe {
        SendMessageW(ctl, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
    }
}

/// Writes a field's text as the window's own: its `EN_CHANGE` is not taken for the user's.
pub fn set_own_text(ctl: HWND, text: &str) {
    OWN_TEXT.with(|o| o.set(true));
    // SAFETY: setting the text of our own control.
    unsafe {
        let _ = SetWindowTextW(ctl, &HSTRING::from(text));
    }
    OWN_TEXT.with(|o| o.set(false));
}

/// A label's text; a label sends no change notice.
pub fn set_label(ctl: HWND, text: &str) {
    // SAFETY: setting the text of our own control.
    unsafe {
        let _ = SetWindowTextW(ctl, &HSTRING::from(escaped(text)));
    }
}

pub fn select_row(list: HWND, row: Option<usize>) {
    let wp = row.unwrap_or(usize::MAX);
    // SAFETY: a message to our own list; it sends no notice for a selection made this way.
    unsafe {
        SendMessageW(list, LB_SETCURSEL, Some(WPARAM(wp)), None);
    }
}

pub fn selected_row(list: HWND) -> Option<usize> {
    // SAFETY: a query to our own list.
    let r = unsafe { SendMessageW(list, LB_GETCURSEL, None, None) }.0;
    usize::try_from(r).ok()
}

/// How many rows a list has.
#[cfg(feature = "desktop-tests")]
pub fn row_count(list: HWND) -> usize {
    // SAFETY: a query to our own list.
    let r = unsafe { SendMessageW(list, windows::Win32::UI::WindowsAndMessaging::LB_GETCOUNT, None, None) }.0;
    usize::try_from(r).unwrap_or(0)
}

/// Row `i`'s text in a list that keeps its strings.
pub fn row_text(list: HWND, i: usize) -> String {
    // SAFETY: the buffer is sized from the list's own length for the row.
    unsafe {
        let n = SendMessageW(list, LB_GETTEXTLEN, Some(WPARAM(i)), None).0;
        let Ok(n) = usize::try_from(n) else { return String::new() };
        let mut buf = vec![0u16; n + 1];
        let got = SendMessageW(list, LB_GETTEXT, Some(WPARAM(i)), Some(LPARAM(buf.as_mut_ptr() as isize))).0;
        String::from_utf16_lossy(&buf[..usize::try_from(got).unwrap_or(0).min(n)])
    }
}

/// The rows a list holds (the test state's lines).
#[cfg(feature = "desktop-tests")]
pub fn rows(list: HWND) -> usize {
    // SAFETY: a query to our own list.
    let n = unsafe { SendMessageW(list, windows::Win32::UI::WindowsAndMessaging::LB_GETCOUNT, None, None) }.0;
    usize::try_from(n).unwrap_or(0)
}

pub fn set_row_height(list: HWND, px: i32) {
    // SAFETY: a message to our own list.
    unsafe {
        SendMessageW(list, LB_SETITEMHEIGHT, Some(WPARAM(0)), Some(LPARAM(px as isize)));
    }
}

/// Sets a switch, which repaints; it sends no notice.
pub fn set_checked(check: HWND, on: bool) {
    // SAFETY: our own control's user data, then its repaint.
    unsafe {
        SetWindowLongPtrW(check, GWLP_USERDATA, isize::from(on));
        let _ = InvalidateRect(Some(check), None, false);
    }
}

pub fn checked(check: HWND) -> bool {
    // SAFETY: a query of our own control.
    unsafe { GetWindowLongPtrW(check, GWLP_USERDATA) != 0 }
}

/// A click on a switch: it turns over and says what it is now.
pub fn toggle(check: HWND) -> bool {
    let on = !checked(check);
    set_checked(check, on);
    on
}

fn fill(hdc: HDC, r: &RECT, c: Rgb) {
    // SAFETY: a brush made, used and deleted here, on a device context we were handed.
    unsafe {
        let b = CreateSolidBrush(c.colorref());
        FillRect(hdc, r, b);
        let _ = DeleteObject(b.into());
    }
}

/// A one-pixel frame of colour `c` just inside `r`.
pub fn frame(hdc: HDC, r: &RECT, c: Rgb) {
    // SAFETY: as `fill`.
    unsafe {
        let b = CreateSolidBrush(c.colorref());
        FrameRect(hdc, r, b);
        let _ = DeleteObject(b.into());
    }
}

/// A switch: a rounded track with its knob at the right when on, in the palette's accent, and its text beside it;
/// the keyboard focus as a focus rectangle around the text.
pub fn draw_switch(d: &DRAWITEMSTRUCT, text: &str, on: bool, palette: &Palette, font: HFONT, dpi: u32) {
    let s = |v: i32| scale(v, dpi);
    let r = d.rcItem;
    fill(d.hDC, &r, palette.background);
    let (tw, th) = (s(36), s(18));
    let top = r.top + (r.bottom - r.top - th) / 2;
    let left = r.left + s(2);
    let (track, edge, knob) = if on { (palette.mark, palette.mark, palette.background) } else { (palette.background, palette.secondary, palette.secondary) };
    let pad = s(4);
    let k = th - 2 * pad;
    let kx = if on { left + tw - pad - k } else { left + pad };
    let mut tr = RECT { left: left + tw + s(8), top: r.top, right: r.right, bottom: r.bottom };
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    // SAFETY: a pen and brushes made, selected, restored and deleted here, on the device context we were handed.
    unsafe {
        let pen = CreatePen(PS_SOLID, s(1).max(1), edge.colorref());
        let brush = CreateSolidBrush(track.colorref());
        let old_pen = SelectObject(d.hDC, pen.into());
        let old_brush = SelectObject(d.hDC, brush.into());
        let _ = RoundRect(d.hDC, left, top, left + tw, top + th, th, th);
        let knob_brush = CreateSolidBrush(knob.colorref());
        let knob_pen = CreatePen(PS_SOLID, 1, knob.colorref());
        SelectObject(d.hDC, knob_brush.into());
        SelectObject(d.hDC, knob_pen.into());
        let _ = Ellipse(d.hDC, kx, top + pad, kx + k, top + pad + k);
        SelectObject(d.hDC, old_pen);
        SelectObject(d.hDC, old_brush);
        let _ = DeleteObject(pen.into());
        let _ = DeleteObject(brush.into());
        let _ = DeleteObject(knob_brush.into());
        let _ = DeleteObject(knob_pen.into());
        let old_font = SelectObject(d.hDC, font.into());
        SetBkMode(d.hDC, TRANSPARENT);
        SetTextColor(d.hDC, palette.text.colorref());
        let mut measured = tr;
        // No text, no text call: an empty buffer is never handed to DrawTextW (see `draw_row`).
        if !wide.is_empty() {
            DrawTextW(d.hDC, &mut wide, &mut measured, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_CALCRECT);
            DrawTextW(d.hDC, &mut wide, &mut tr, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
        }
        if d.itemState.0 & ODS_FOCUS.0 != 0 {
            let h = measured.bottom - measured.top;
            let ft = r.top + (r.bottom - r.top - h) / 2 - 1;
            let f = RECT { left: tr.left - 2, top: ft, right: (measured.right + 2).min(r.right), bottom: ft + h + 2 };
            let _ = DrawFocusRect(d.hDC, &f);
        }
        SelectObject(d.hDC, old_font);
    }
}

/// One row of an owner-drawn list: the selection in the palette's selected colours, the keyboard focus as a frame.
pub fn draw_row(d: &DRAWITEMSTRUCT, text: &str, palette: &Palette, font: HFONT, pad: i32) {
    let selected = d.itemState.0 & ODS_SELECTED.0 != 0;
    let focused = d.itemState.0 & ODS_FOCUS.0 != 0;
    let (back, fore) = if selected { (palette.selected_background, palette.selected_text) } else { (palette.background, palette.text) };
    fill(d.hDC, &d.rcItem, back);
    // Q1 (a): on a selected row the fill is the accent, so the frame takes the row's own text colour to stay visible.
    if focused {
        frame(d.hDC, &d.rcItem, fore);
    }
    let mut r = RECT { left: d.rcItem.left + pad, top: d.rcItem.top, right: d.rcItem.right - pad, bottom: d.rcItem.bottom };
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    // SAFETY: drawing into the device context the list handed us, with our own font.
    unsafe {
        let old = SelectObject(d.hDC, font.into());
        SetBkMode(d.hDC, TRANSPARENT);
        SetTextColor(d.hDC, fore.colorref());
        // No text, no text call: an empty buffer is never handed to DrawTextW. Inside WM_DRAWITEM such a call ended the
        // process with 0xC000041D, an exception in a window callback.
        if !wide.is_empty() {
            DrawTextW(d.hDC, &mut wide, &mut r, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
        }
        SelectObject(d.hDC, old);
    }
}

/// An owner-drawn push button (选择颜色…): a classic push button keeps the system's light face in dark mode.
pub fn push_button(parent: HWND, text: &str, id: u16) -> Option<HWND> {
    child(parent, w!("BUTTON"), text, WS_TABSTOP | WS_GROUP | WINDOW_STYLE((BS_OWNERDRAW | BS_NOTIFY) as u32), id)
}

/// The hotkey field: the hotkey or the recording prompt on `background`; while recording, a two-pixel frame in the
/// accent (`mark`) inside the outer frame the page host paints in `secondary`; the focus frame when focused. No new
/// colour.
pub fn draw_hotkey_field(d: &DRAWITEMSTRUCT, text: &str, recording: bool, palette: &Palette, font: HFONT, dpi: u32) {
    let r = d.rcItem;
    fill(d.hDC, &r, palette.background);
    if recording {
        frame(d.hDC, &r, palette.mark);
        frame(d.hDC, &RECT { left: r.left + 1, top: r.top + 1, right: r.right - 1, bottom: r.bottom - 1 }, palette.mark);
    }
    let mut tr = RECT { left: r.left + scale(6, dpi), top: r.top, right: r.right - scale(6, dpi), bottom: r.bottom };
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    // SAFETY: drawing into the device context the button handed us, with our own font.
    unsafe {
        let old = SelectObject(d.hDC, font.into());
        SetBkMode(d.hDC, TRANSPARENT);
        SetTextColor(d.hDC, palette.text.colorref());
        // No text, no text call (see `draw_row`).
        if !wide.is_empty() {
            DrawTextW(d.hDC, &mut wide, &mut tr, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
        }
        if d.itemState.0 & ODS_FOCUS.0 != 0 {
            let inset = scale(3, dpi);
            let f = RECT { left: r.left + inset, top: r.top + inset, right: r.right - inset, bottom: r.bottom - inset };
            let _ = DrawFocusRect(d.hDC, &f);
        }
        SelectObject(d.hDC, old);
    }
}

/// Draws a push button in `palette` from the guaranteed pairs (R16): normal, `text` on `background` with an edge in
/// `secondary` under Q2 (a) (`border` under Q2 b); pressed (`ODS_SELECTED`), `selected_text` on `selected_background`;
/// the focus by `DrawFocusRect`, as `draw_switch` does.
pub fn draw_button(d: &DRAWITEMSTRUCT, text: &str, palette: &Palette, font: HFONT, dpi: u32) {
    let pressed = d.itemState.0 & ODS_SELECTED.0 != 0;
    let (back, fore) = if pressed { (palette.selected_background, palette.selected_text) } else { (palette.background, palette.text) };
    let r = d.rcItem;
    fill(d.hDC, &r, back);
    frame(d.hDC, &r, if pressed { palette.selected_text } else { palette.secondary });
    let mut tr = RECT { left: r.left + scale(6, dpi), top: r.top, right: r.right - scale(6, dpi), bottom: r.bottom };
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    // SAFETY: drawing into the device context the button handed us, with our own font.
    unsafe {
        let old = SelectObject(d.hDC, font.into());
        SetBkMode(d.hDC, TRANSPARENT);
        SetTextColor(d.hDC, fore.colorref());
        // No text, no text call (see `draw_row`).
        if !wide.is_empty() {
            DrawTextW(d.hDC, &mut wide, &mut tr, DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
        }
        if d.itemState.0 & ODS_FOCUS.0 != 0 {
            let inset = scale(3, dpi);
            let f = RECT { left: r.left + inset, top: r.top + inset, right: r.right - inset, bottom: r.bottom - inset };
            let _ = DrawFocusRect(d.hDC, &f);
        }
        SelectObject(d.hDC, old);
    }
}

/// A list row with a colour square before its text: [`draw_row`]'s colours and focus frame, the square edged in the
/// row's foreground (R16: `selected_text` on a selected row, `text` otherwise) so a colour equal to the fill shows.
pub fn draw_swatch_row(d: &DRAWITEMSTRUCT, text: &str, swatch: Option<Rgb>, palette: &Palette, font: HFONT, pad: i32, dpi: u32) {
    let selected = d.itemState.0 & ODS_SELECTED.0 != 0;
    let fore = if selected { palette.selected_text } else { palette.text };
    let side = scale(SWATCH_DIP, dpi);
    let gap = scale(8, dpi);
    let text_pad = pad + side + gap;
    draw_row(d, text, palette, font, text_pad);
    if let Some(c) = swatch {
        let r = d.rcItem;
        let top = r.top + (r.bottom - r.top - side) / 2;
        let sq = RECT { left: r.left + pad, top, right: r.left + pad + side, bottom: top + side };
        fill(d.hDC, &sq, c);
        frame(d.hDC, &sq, fore);
    }
}

/// The colour square before an accent row's text, in logical pixels (8.1).
const SWATCH_DIP: i32 = 14;
