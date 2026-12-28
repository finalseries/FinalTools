use super::{color_picker::color_to_colorref, gdi_text, Class, Notice, Window};
use ft_shot_core::{
    annotate::{Color, Key, LocalPoint},
    region::DesktopRect,
};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    rc::Rc,
};
use windows::{
    core::{w, Owned, PCWSTR},
    Win32::{
        Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, SIZE, WPARAM},
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Controls::{EM_LINESCROLL, EM_SETMARGINS, EM_SETSEL},
            Input::{Ime::*, KeyboardAndMouse::*},
            WindowsAndMessaging::*,
        },
    },
};

const CLASS: PCWSTR = w!("FinalTools.Screenshot.TextEdit");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FinishReason {
    Commit,
    FocusLost,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Finish(FinishReason),
    Key(Key),
}

pub struct TextEdit {
    // Destroy both HWNDs while their callback state and font are still live.
    window: Window,
    state: Rc<State>,
}

#[derive(Default)]
struct History {
    snapshots: Vec<Vec<u16>>,
    cursor: usize,
}

impl History {
    fn record(&mut self, text: &[u16]) -> bool {
        if self.snapshots.get(self.cursor).is_some_and(|s| s == text) {
            return false;
        }
        self.snapshots.truncate(self.cursor + 1);
        self.cursor = self.snapshots.len();
        self.snapshots.push(text.to_vec());
        true
    }

    fn step(&mut self, undo: bool) -> Option<Vec<u16>> {
        let next = if undo {
            self.cursor.checked_sub(1)?
        } else {
            self.cursor + 1
        };
        let mut value = self.snapshots.get(next)?.clone();
        self.cursor = next;
        value.push(0);
        Some(value)
    }
}

struct State {
    popup: HWND,
    edit: HWND,
    previous: Cell<WNDPROC>,
    limit: SIZE,
    font: Owned<HFONT>,
    color: COLORREF,
    composing: Cell<bool>,
    suppress_copy: Cell<bool>,
    clipped: Cell<bool>,
    changing: Cell<bool>,
    changed: Cell<bool>,
    history: RefCell<History>,
    events: RefCell<VecDeque<Event>>,
}

impl TextEdit {
    // https://learn.microsoft.com/en-us/windows/win32/controls/edit-control-styles
    pub fn open(
        owner: HWND,
        selection: DesktopRect,
        origin: LocalPoint,
        color: Color,
        font_px: u32,
    ) -> Result<Self, Notice> {
        Self::make(owner, selection, origin, color, font_px, false)
    }

    /// The same over a screen that is filmed, where the box may not be seen.
    pub fn left_out(
        owner: HWND,
        selection: DesktopRect,
        origin: LocalPoint,
        color: Color,
        font_px: u32,
    ) -> Result<Self, Notice> {
        Self::make(owner, selection, origin, color, font_px, true)
    }

    fn make(
        owner: HWND,
        selection: DesktopRect,
        origin: LocalPoint,
        color: Color,
        font_px: u32,
        left_out: bool,
    ) -> Result<Self, Notice> {
        static REGISTERED: Class = Class(std::sync::Mutex::new(false));
        REGISTERED.register(CLASS, Some(popup_proc))?;
        let x = selection
            .left
            .checked_add(origin.x)
            .ok_or(Notice::CaptureFailed)?;
        let y = selection
            .top
            .checked_add(origin.y)
            .ok_or(Notice::CaptureFailed)?;
        if origin.x < 0 || origin.y < 0 || x >= selection.right || y >= selection.bottom {
            return Err(Notice::CaptureFailed);
        }
        let limit = SIZE {
            cx: selection.right.saturating_sub(x),
            cy: selection.bottom.saturating_sub(y),
        };
        let oom = |_| Notice::OutOfMemory;
        let font = gdi_text::font(font_px)?;
        unsafe {
            let instance = GetModuleHandleW(None).map_err(oom)?.into();
            let popup = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                CLASS,
                None,
                WS_POPUP | WS_CLIPCHILDREN,
                x,
                y,
                1,
                1,
                Some(owner),
                None,
                Some(instance),
                None,
            )
            .map_err(oom)?;
            let window = Window(popup);
            if left_out {
                // Before it is shown for the first time.
                SetWindowDisplayAffinity(popup, WDA_EXCLUDEFROMCAPTURE)
                    .map_err(|_| Notice::RecordFailed)?;
            }
            let style = WS_CHILD
                | WS_VISIBLE
                | WINDOW_STYLE((ES_MULTILINE | ES_AUTOHSCROLL | ES_AUTOVSCROLL | ES_LEFT) as u32);
            let edit = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("EDIT"),
                None,
                style,
                1,
                1,
                1,
                1,
                Some(popup),
                None,
                Some(instance),
                None,
            )
            .map_err(oom)?;
            let state = Rc::new(State {
                popup,
                edit,
                previous: Cell::new(None),
                limit,
                font,
                color: COLORREF(color_to_colorref(color)),
                composing: Cell::new(false),
                suppress_copy: Cell::new(false),
                clipped: Cell::new(false),
                changing: Cell::new(false),
                changed: Cell::new(false),
                history: RefCell::default(),
                events: RefCell::default(),
            });
            let editor = Self { window, state };
            let s = &editor.state;
            // SAFETY: UI thread only. The Rc allocation is stable through both
            // WM_NCDESTROY callbacks. No exclusive borrow crosses a Win32 call.
            // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwindowlongptrw
            let data = Rc::as_ptr(s) as isize;
            for h in [popup, edit] {
                SetWindowLongPtrW(h, GWLP_USERDATA, data);
                if GetWindowLongPtrW(h, GWLP_USERDATA) != data {
                    return Err(Notice::OutOfMemory);
                }
            }
            let old = SetWindowLongPtrW(edit, GWLP_WNDPROC, edit_proc as *const () as isize);
            if old == 0 {
                return Err(Notice::OutOfMemory);
            }
            s.previous.set(std::mem::transmute::<isize, WNDPROC>(old));
            SendMessageW(edit, WM_SETFONT, Some(WPARAM(s.font.0 as usize)), None);
            SendMessageW(
                edit,
                EM_SETMARGINS,
                Some(WPARAM((EC_LEFTMARGIN | EC_RIGHTMARGIN) as usize)),
                None,
            );
            s.history.borrow_mut().record(&[]);
            s.resize(&[])?;
            let _ = ShowWindow(popup, SW_SHOW);
            let _ = SetForegroundWindow(popup);
            let _ = SetFocus(Some(edit));
            Ok(editor)
        }
    }

    pub fn hwnd(&self) -> HWND {
        self.window.0
    }
    pub fn is_composing(&self) -> bool {
        self.state.composing.get()
    }
    /// Consume the dirty bit. Read finalized input with text() after dispatch.
    pub fn text_changed(&self) -> bool {
        self.state.changed.replace(false)
    }
    pub fn text(&self) -> String {
        String::from_utf16_lossy(&self.state.read())
    }
    pub fn take_event(&self) -> Option<Event> {
        self.state.events.borrow_mut().pop_front()
    }

    /// Complete residual preedit before output. The caller drops the popup
    /// after consuming this value, outside the window procedure.
    pub fn finish_and_read(&mut self) -> String {
        if self.is_composing() {
            // https://learn.microsoft.com/en-us/windows/win32/api/imm/nf-imm-immnotifyime
            self.state.with_ime(|imc| unsafe {
                let _ = ImmNotifyIME(imc, NI_COMPOSITIONSTR, CPS_COMPLETE, 0);
            });
        }
        let result = self.text();
        self.state.composing.set(false);
        self.state.changed.set(false);
        self.state.events.borrow_mut().clear();
        self.state.history.borrow_mut().snapshots.clear();
        result
    }
}

// AltGr layouts report both Ctrl and Alt while producing ordinary text.
fn shortcut_ctrl() -> bool {
    unsafe { GetKeyState(VK_CONTROL.0 as i32) < 0 && GetKeyState(VK_MENU.0 as i32) >= 0 }
}

impl State {
    // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getwindowtextw
    fn read(&self) -> Vec<u16> {
        unsafe {
            let mut buf = vec![0; GetWindowTextLengthW(self.edit) as usize + 1];
            let n = GetWindowTextW(self.edit, &mut buf);
            buf.truncate(n as usize);
            buf
        }
    }

    fn resize(&self, text: &[u16]) -> Result<(), Notice> {
        let size = gdi_text::measure(*self.font, text, self.limit)?;
        let w = size.cx.saturating_add(8).max(96).min(self.limit.cx);
        let h = size.cy.saturating_add(4).min(self.limit.cy);
        self.clipped.set(w == self.limit.cx || h == self.limit.cy);
        let flags = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOZORDER;
        unsafe {
            SetWindowPos(self.popup, None, 0, 0, w, h, flags).map_err(|_| Notice::OutOfMemory)?;
            SetWindowPos(self.edit, None, 0, 0, (w - 2).max(1), (h - 2).max(1), flags)
                .map_err(|_| Notice::OutOfMemory)?;
            let _ = InvalidateRect(Some(self.popup), None, false);
        }
        Ok(())
    }

    // ES_AUTOHSCROLL and ES_AUTOVSCROLL allow out-of-bounds input. Restore
    // the same visible origin as the output after EDIT scrolls to the caret.
    // https://learn.microsoft.com/en-us/windows/win32/controls/em-linescroll
    fn align_view(&self) {
        if self.clipped.get() {
            unsafe {
                SendMessageW(
                    self.edit,
                    EM_LINESCROLL,
                    Some(WPARAM((-32767isize) as usize)),
                    Some(LPARAM(-32767)),
                );
            }
        }
    }

    // https://learn.microsoft.com/en-us/windows/win32/controls/en-change
    fn change(&self) {
        if self.changing.get() {
            return;
        }
        let text = self.read();
        if !self.composing.get() && self.history.borrow_mut().record(&text) {
            self.changed.set(true);
        }
        let _ = self.resize(&text);
    }

    // https://learn.microsoft.com/en-us/windows/win32/api/imm/nf-imm-immgetcontext
    // https://learn.microsoft.com/en-us/windows/win32/api/imm/nf-imm-immreleasecontext
    fn with_ime(&self, f: impl FnOnce(HIMC)) {
        unsafe {
            let imc = ImmGetContext(self.edit);
            if !imc.is_invalid() {
                f(imc);
                let _ = ImmReleaseContext(self.edit, imc);
            }
        }
    }

    fn event(&self, e: Event) {
        self.events.borrow_mut().push_back(e);
    }

    // https://learn.microsoft.com/en-us/windows/win32/controls/em-setsel
    // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwindowtextw
    fn key(&self, vk: VIRTUAL_KEY) -> bool {
        let ctrl = shortcut_ctrl();
        let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
        // TranslateMessage can queue the control character behind Shift-up.
        if vk == VK_C {
            self.suppress_copy.set(ctrl && shift);
        }
        if self.composing.get() || vk == VK_PROCESSKEY {
            return false;
        }
        let key = match vk {
            VK_ESCAPE => Key::Escape,
            VK_RETURN if ctrl => Key::CtrlEnter,
            VK_A if ctrl => Key::CtrlA,
            VK_Z if ctrl && shift => Key::CtrlShiftZ,
            VK_Z if ctrl => Key::CtrlZ,
            VK_Y if ctrl => Key::CtrlY,
            VK_C if ctrl && shift => return true,
            _ => return false,
        };
        match key {
            Key::Escape | Key::CtrlEnter => self.event(Event::Finish(FinishReason::Commit)),
            Key::CtrlA => {
                unsafe {
                    SendMessageW(self.edit, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
                }
                self.event(Event::Key(key));
            }
            _ => {
                let value = self.history.borrow_mut().step(key == Key::CtrlZ);
                if let Some(value) = value {
                    self.changing.set(true);
                    unsafe {
                        let _ = SetWindowTextW(self.edit, PCWSTR(value.as_ptr()));
                        let end = value.len() - 1;
                        SendMessageW(
                            self.edit,
                            EM_SETSEL,
                            Some(WPARAM(end)),
                            Some(LPARAM(end as isize)),
                        );
                    }
                    self.changing.set(false);
                    self.changed.set(true);
                    self.change();
                    // Restoring a snapshot may have just changed the clip bounds.
                    self.align_view();
                }
                self.event(Event::Key(key));
            }
        }
        true
    }
}

// https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-callwindowprocw
unsafe extern "system" fn edit_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let s = &*(GetWindowLongPtrW(h, GWLP_USERDATA) as *const State);
    let forward = || CallWindowProcW(s.previous.get(), h, m, w, l);
    match m {
        // https://learn.microsoft.com/en-us/windows/win32/intl/wm-ime-startcomposition
        // https://learn.microsoft.com/en-us/windows/win32/api/imm/nf-imm-immsetcompositionfontw
        WM_IME_STARTCOMPOSITION => {
            s.composing.set(true);
            s.with_ime(|imc| {
                let mut font = LOGFONTW::default();
                if GetObjectW(
                    (*s.font).into(),
                    size_of::<LOGFONTW>() as i32,
                    Some(std::ptr::from_mut(&mut font).cast()),
                ) != 0
                {
                    let _ = ImmSetCompositionFontW(imc, &font);
                }
            });
        }
        // https://learn.microsoft.com/en-us/windows/win32/intl/wm-ime-endcomposition
        WM_IME_ENDCOMPOSITION => {
            s.composing.set(false);
            let result = forward();
            s.change();
            s.align_view();
            return result;
        }
        WM_KEYDOWN if s.key(VIRTUAL_KEY(w.0 as u16)) => return LRESULT(0),
        WM_CHAR
            if matches!(w.0, 1 | 10 | 25 | 26 | 27)
                || (w.0 == 3
                    && (s.suppress_copy.replace(false) || GetKeyState(VK_SHIFT.0 as i32) < 0))
                || (w.0 == 13 && shortcut_ctrl()) =>
        {
            return LRESULT(0)
        }
        WM_KILLFOCUS => {
            let next = HWND(w.0 as *mut _);
            if next != s.popup && !IsChild(s.popup, next).as_bool() {
                s.event(Event::Finish(FinishReason::FocusLost));
            }
        }
        // Replacing a selection may send separate deletion and insertion
        // notifications. Snapshot the complete edit once. Multiline WM_SETTEXT
        // can also finish without an EN_CHANGE notification.
        WM_CHAR | WM_PASTE | WM_SETTEXT if !s.changing.get() => {
            s.changing.set(true);
            let result = forward();
            s.changing.set(false);
            s.change();
            s.align_view();
            return result;
        }
        _ => {}
    }
    let result = forward();
    if matches!(
        m,
        WM_CHAR
            | WM_KEYDOWN
            | WM_PASTE
            | WM_CUT
            | WM_CLEAR
            | WM_UNDO
            | WM_IME_COMPOSITION
            | WM_LBUTTONUP
            | EM_SETSEL
    ) {
        s.align_view();
    }
    result
}

unsafe extern "system" fn popup_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let Some(s) = (GetWindowLongPtrW(h, GWLP_USERDATA) as *const State).as_ref() else {
        return crate::session_message(h, m, w, l);
    };
    match m {
        WM_COMMAND if w.0 >> 16 == EN_CHANGE as usize && l.0 == s.edit.0 as isize => s.change(),
        WM_CLOSE => s.event(Event::Finish(FinishReason::Commit)),
        // https://learn.microsoft.com/en-us/windows/win32/controls/wm-ctlcoloredit
        WM_CTLCOLOREDIT => {
            let dc = HDC(w.0 as *mut _);
            let [r, g, b, _] = s.color.0.to_le_bytes();
            let bg = if 299 * r as u32 + 587 * g as u32 + 114 * b as u32 > 160000 {
                BLACK_BRUSH
            } else {
                WHITE_BRUSH
            };
            SetTextColor(dc, s.color);
            SetBkColor(dc, COLORREF(if bg == BLACK_BRUSH { 0 } else { 0xffffff }));
            return LRESULT(GetStockObject(bg).0 as isize);
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut ps);
            let mut rect = RECT::default();
            let _ = GetClientRect(h, &mut rect);
            FillRect(dc, &rect, GetSysColorBrush(COLOR_WINDOW));
            let _ = DrawFocusRect(dc, &rect);
            let _ = EndPaint(h, &ps);
        }
        _ => return crate::session_message(h, m, w, l),
    }
    LRESULT(0)
}
