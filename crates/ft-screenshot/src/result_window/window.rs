//! One result: the picture on the left, on the right a system edit control
//! with its document and a button. The line between them can be moved. The
//! window procedures record what the user wants. `poll` acts on it after dispatch.
use super::{
    confirm::Confirm,
    copy::{Commit, Writing},
    focus,
    picture::{self, Picture},
    Class, Notice, Origin, Window,
};
use ft_screenshot::pin::PinImage;
use ft_shot_core::{
    ocr::{Document, OutOfMemory},
    region::{DesktopRect, Point},
    watch::Choice,
};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    ops::Range,
    rc::Rc,
};
use windows::{
    core::{w, Owned, PCWSTR},
    Win32::{
        Foundation::{HLOCAL, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::*,
        System::{
            DataExchange::IsClipboardFormatAvailable,
            LibraryLoader::GetModuleHandleW,
            Memory::{LocalLock, LocalUnlock},
        },
        UI::{
            Controls::*,
            HiDpi::{
                GetDpiForMonitor, GetDpiForWindow, SystemParametersInfoForDpi, MDT_EFFECTIVE_DPI,
            },
            Input::{Ime::*, KeyboardAndMouse::*},
            WindowsAndMessaging::*,
        },
    },
};

const CLASS: PCWSTR = w!("FinalTools.Screenshot.OcrResult");
const TITLE: PCWSTR = w!("文字识别结果");
const COPY: usize = 100;
/// The gap between the sides, in logical pixels, and the least of the text's.
const DIVIDER: i32 = 7;
const LEAST: i32 = 180;
// https://learn.microsoft.com/windows/win32/dataxchg/standard-clipboard-formats
const CF_UNICODETEXT: u32 = 13;

enum Event {
    Close,
    Copy(Writing),
    Notice(Notice),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Take {
    All,
    Selection,
    Cut,
}

pub(super) struct ResultWindow {
    // Before the window it locks, and both before the state they point to.
    confirm: Option<Confirm>,
    window: Window,
    state: Rc<State>,
    writing: Option<Writing>,
    back: HWND,
}

struct State {
    frame: HWND,
    /// The windows go before this, and with them what they paint.
    picture: Picture,
    pane: Cell<HWND>,
    /// The part of the width that the picture has.
    share: Cell<f32>,
    /// While the divider is dragged: from its left edge to the pointer.
    dividing: Cell<Option<i32>>,
    label: HWND,
    edit: HWND,
    button: HWND,
    edit_proc: Cell<WNDPROC>,
    button_proc: Cell<WNDPROC>,
    font: RefCell<Owned<HFONT>>,
    document: RefCell<Document>,
    dirty: Cell<bool>,
    /// The control has text that the document has not seen.
    touched: Cell<bool>,
    /// Inside the control's own procedure, or while several messages make up one edit.
    depth: Cell<u32>,
    composing: Cell<bool>,
    focus: Cell<HWND>,
    /// From the request until the clipboard has answered for good.
    copying: Cell<bool>,
    events: RefCell<VecDeque<Event>>,
}

/// The size and position on the picture's screen, in physical pixels.
pub(super) fn place(work: DesktopRect, dpi: u32) -> DesktopRect {
    let px = |n: i32| (n * dpi as i32 + 48) / 96;
    let width = px(960).min(work.width());
    let height = px(560).min(work.height());
    let left = work.left + (work.width() - width) / 2;
    let top = work.top + (work.height() - height) / 2;
    DesktopRect {
        left,
        top,
        right: left + width,
        bottom: top + height,
    }
}

/// The work area and scale of the screen with this point. A gap between
/// screens counts as the primary one.
/// https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-monitorfrompoint
pub(super) fn screen(center: Point) -> Result<(DesktopRect, u32), Notice> {
    unsafe {
        let at = POINT {
            x: center.x,
            y: center.y,
        };
        let monitor = MonitorFromPoint(at, MONITOR_DEFAULTTOPRIMARY);
        let work = work_area(monitor).ok_or(Notice::OcrFailed)?;
        let (mut dpi, mut y) = (0, 0);
        GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut y)
            .map_err(|_| Notice::OcrFailed)?;
        Ok((work, dpi))
    }
}

pub(super) fn work_area(monitor: HMONITOR) -> Option<DesktopRect> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let RECT {
        left,
        top,
        right,
        bottom,
    } = unsafe { GetMonitorInfoW(monitor, &mut info) }
        .as_bool()
        .then_some(info.rcWork)?;
    Some(DesktopRect {
        left,
        top,
        right,
        bottom,
    })
}

/// The font Windows uses for text in message boxes.
/// https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-systemparametersinfofordpi
pub fn message_font(dpi: u32) -> Result<Owned<HFONT>, Notice> {
    let mut metrics = NONCLIENTMETRICSW {
        cbSize: size_of::<NONCLIENTMETRICSW>() as u32,
        ..Default::default()
    };
    unsafe {
        SystemParametersInfoForDpi(
            SPI_GETNONCLIENTMETRICS.0,
            metrics.cbSize,
            Some(std::ptr::from_mut(&mut metrics).cast()),
            0,
            dpi,
        )
        .map_err(|_| Notice::OutOfMemory)?;
        let font = CreateFontIndirectW(&metrics.lfMessageFont);
        if font.is_invalid() {
            return Err(Notice::OutOfMemory);
        }
        Ok(Owned::new(font))
    }
}

/// The text and a terminating zero.
fn terminated(text: &[u16]) -> Result<Vec<u16>, OutOfMemory> {
    let mut out = Vec::new();
    out.try_reserve_exact(text.len() + 1)?;
    out.extend_from_slice(text);
    out.push(0);
    Ok(out)
}

impl ResultWindow {
    /// Hidden until `show`.
    // https://learn.microsoft.com/en-us/windows/win32/controls/edit-control-styles
    pub fn new(text: Vec<u16>, image: PinImage, origin: &Origin) -> Result<Self, Notice> {
        static REGISTERED: Class = Class::new();
        REGISTERED.register(CLASS, Some(frame_proc))?;
        let oom = |_| Notice::OutOfMemory;
        let shown = terminated(&text).map_err(|_| Notice::OutOfMemory)?;
        let document = Document::new(text).map_err(|_| Notice::OutOfMemory)?;
        let (work, dpi) = screen(origin.center)?;
        let at = place(work, dpi);
        let font = message_font(dpi)?;
        unsafe {
            let instance = GetModuleHandleW(None).map_err(oom)?.into();
            let frame = CreateWindowExW(
                WS_EX_APPWINDOW,
                CLASS,
                TITLE,
                WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
                at.left,
                at.top,
                at.width(),
                at.height(),
                None,
                None,
                Some(instance),
                None,
            )
            .map_err(oom)?;
            let window = Window(frame);
            Class::double_clicks(frame);
            let child = |ex, class, label, style: WINDOW_STYLE, id: usize| {
                CreateWindowExW(
                    ex,
                    class,
                    label,
                    WS_CHILD | WS_VISIBLE | style,
                    0,
                    0,
                    0,
                    0,
                    Some(frame),
                    Some(HMENU(id as *mut _)),
                    Some(instance),
                    None,
                )
                .map_err(oom)
            };
            let plain = WINDOW_EX_STYLE::default();
            // Accessibility tools name an edit control after the label before
            // it. It takes no space, and never holds recognised text.
            let label = child(
                plain,
                w!("STATIC"),
                w!("识别出的文字"),
                Default::default(),
                0,
            )?;
            let style = WS_VSCROLL
                | WS_TABSTOP
                | WINDOW_STYLE((ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN) as u32);
            let edit = child(WS_EX_CLIENTEDGE, w!("EDIT"), PCWSTR::null(), style, 0)?;
            let style = WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32);
            let button = child(plain, w!("BUTTON"), w!("复制"), style, COPY)?;
            let state = Rc::new(State {
                frame,
                picture: Picture::new(image),
                pane: Cell::default(),
                share: Cell::new(0.5),
                dividing: Cell::new(None),
                label,
                edit,
                button,
                edit_proc: Cell::new(None),
                button_proc: Cell::new(None),
                font: RefCell::new(font),
                document: RefCell::new(document),
                dirty: Cell::new(false),
                touched: Cell::new(false),
                depth: Cell::new(0),
                composing: Cell::new(false),
                focus: Cell::new(edit),
                copying: Cell::new(false),
                events: RefCell::default(),
            });
            let result = Self {
                confirm: None,
                window,
                state,
                writing: None,
                back: origin.back,
            };
            let s = &result.state;

            // The default limit is about 30,000 characters for typing.
            // https://learn.microsoft.com/en-us/windows/win32/controls/em-setlimittext
            SendMessageW(edit, EM_SETLIMITTEXT, Some(WPARAM(0)), None);
            SetWindowTextW(edit, PCWSTR(shown.as_ptr())).map_err(oom)?;
            if GetWindowTextLengthW(edit) as usize + 1 != shown.len() {
                return Err(Notice::OutOfMemory);
            }

            // SAFETY: UI thread only. The Rc allocation outlives the windows.
            // No borrow of the state's cells crosses a Win32 call that can
            // come back into these procedures.
            // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwindowlongptrw
            let data = Rc::as_ptr(s) as isize;
            for h in [frame, edit, button] {
                SetWindowLongPtrW(h, GWLP_USERDATA, data);
                if GetWindowLongPtrW(h, GWLP_USERDATA) != data {
                    return Err(Notice::OutOfMemory);
                }
            }
            for (h, proc, previous) in [
                (edit, edit_proc as *const () as isize, &s.edit_proc),
                (button, button_proc as *const () as isize, &s.button_proc),
            ] {
                let old = GetWindowLongPtrW(h, GWLP_WNDPROC);
                previous.set(std::mem::transmute::<isize, WNDPROC>(old));
                if old == 0 || SetWindowLongPtrW(h, GWLP_WNDPROC, proc) == 0 {
                    return Err(Notice::OutOfMemory);
                }
            }
            s.pane.set(s.picture.window(frame)?);
            s.set_font();
            s.layout();
            Ok(result)
        }
    }

    #[cfg(test)]
    pub fn hwnd(&self) -> HWND {
        self.window.0
    }
    #[cfg(test)]
    pub fn view(&self) -> picture::View {
        self.state.picture.view()
    }
    #[cfg(test)]
    pub fn prompt(&self) -> Option<HWND> {
        self.confirm.as_ref().map(Confirm::hwnd)
    }

    pub fn show(&self, from: HWND) {
        focus::show(self.window.0, from);
    }

    pub fn dirty(&self) -> bool {
        self.state.dirty.get()
    }

    /// None if nothing waits for the clipboard.
    pub fn turn(&self) -> Option<u64> {
        self.writing.as_ref().map(|w| w.turn)
    }

    pub fn prompt_message(&self, msg: &MSG) -> bool {
        self.confirm
            .as_ref()
            .is_some_and(|c| unsafe { IsDialogMessageW(c.hwnd(), msg) }.as_bool())
    }

    /// False once the window should go.
    pub fn poll(&mut self, notify: &mut dyn FnMut(Notice)) -> bool {
        loop {
            // The borrow ends before the event is handled.
            let event = self.state.events.borrow_mut().pop_front();
            let Some(event) = event else { break };
            match event {
                Event::Close => match self.close() {
                    Ok(true) => return false,
                    Ok(false) => {}
                    Err(notice) => notify(notice),
                },
                Event::Copy(writing) => self.writing = Some(writing),
                Event::Notice(notice) => notify(notice),
            }
        }
        if let Some(choice) = self.confirm.as_ref().and_then(Confirm::choice) {
            self.confirm = None;
            if choice == Choice::Confirm {
                focus::give_back(self.window.0, self.back);
                return false;
            }
        }
        true
    }

    /// One attempt. True if another one is due.
    pub fn write(&mut self, now: u64, commit: &mut Commit, notify: &mut dyn FnMut(Notice)) -> bool {
        let Some(writing) = self.writing.take() else {
            return false;
        };
        let (copy, cut, notice) = match writing.poll(now, commit) {
            Ok(waiting) => {
                self.writing = Some(waiting);
                return true;
            }
            Err(finished) => finished,
        };
        let s = &self.state;
        s.copying.set(false);
        if notice == Notice::Copied {
            if cut {
                // The range fits only the text that the document knows.
                s.sync();
                let range = s.document.borrow().cut(&copy);
                if let Some(range) = range.filter(|_| !s.composing.get() && !s.touched.get()) {
                    s.replace(range, &[0]);
                }
            } else {
                s.document.borrow_mut().copied(copy);
                s.judge();
            }
        }
        notify(notice);
        false
    }

    /// True if nothing would be lost.
    fn close(&mut self) -> Result<bool, Notice> {
        if let Some(confirm) = &self.confirm {
            confirm.raise();
            return Ok(false);
        }
        self.state.settle();
        if !self.dirty() {
            focus::give_back(self.window.0, self.back);
            return Ok(true);
        }
        let visible = unsafe { IsWindowVisible(self.window.0) }.as_bool();
        self.confirm = Some(Confirm::open(self.window.0, visible)?);
        Ok(false)
    }
}

// AltGr layouts report both Ctrl and Alt while producing ordinary text.
fn shortcut_ctrl() -> bool {
    unsafe { GetKeyState(VK_CONTROL.0 as i32) < 0 && GetKeyState(VK_MENU.0 as i32) >= 0 }
}

/// Bit 30 of a key message: the key was already down.
fn repeated(l: LPARAM) -> bool {
    l.0 & (1 << 30) != 0
}

impl State {
    fn event(&self, event: Event) {
        self.events.borrow_mut().push_back(event);
    }

    /// Takes the text as it is now, because a menu or a window being moved can
    /// hold up `poll` while the text or the selection changes. A second
    /// request while one waits is dropped.
    fn copy(&self, take: Take) {
        if self.copying.get() {
            return;
        }
        self.settle();
        if self.touched.get() {
            return self.event(Event::Notice(Notice::OutOfMemory));
        }
        let range = match take {
            Take::All => 0..usize::MAX,
            _ => self.selection(),
        };
        let copy = self.document.borrow().copy(range);
        match copy {
            Ok(Some(copy)) => {
                self.copying.set(true);
                self.event(Event::Copy(Writing::new(copy, take == Take::Cut)));
            }
            Ok(None) if take == Take::All => self.event(Event::Notice(Notice::OcrNothingToCopy)),
            Ok(None) => {}
            Err(_) => self.event(Event::Notice(Notice::OutOfMemory)),
        }
    }

    fn judge(&self) {
        let dirty = self.touched.get() || self.document.borrow().dirty();
        self.dirty.set(dirty);
    }

    fn send(&self, m: u32, w: usize, l: isize) -> isize {
        unsafe { SendMessageW(self.edit, m, Some(WPARAM(w)), Some(LPARAM(l))) }.0
    }

    /// Lets the document see the control's text after a finished edit. Reads
    /// the control's own memory, so a large text needs no second copy here.
    // https://learn.microsoft.com/en-us/windows/win32/controls/em-gethandle
    fn sync(&self) {
        if self.depth.get() != 0 || self.composing.get() || !self.touched.get() {
            return;
        }
        // The messages below come back through this procedure.
        self.depth.set(1);
        let result = unsafe {
            let len = GetWindowTextLengthW(self.edit) as usize;
            let handle = HLOCAL(self.send(EM_GETHANDLE, 0, 0) as *mut _);
            let at = LocalLock(handle).cast::<u16>();
            if at.is_null() {
                None
            } else {
                // SAFETY: a Unicode control keeps `len` units and a zero
                // here. Nothing below sends it a message.
                let text = std::slice::from_raw_parts(at, len);
                let result = self.document.borrow_mut().edited(text);
                let _ = LocalUnlock(handle);
                Some(result)
            }
        };
        self.depth.set(0);
        match result {
            Some(result) => {
                self.touched.set(false);
                self.judge();
                if result.is_err() {
                    self.event(Event::Notice(Notice::OutOfMemory));
                }
            }
            // Never lose track of an edit. The next message tries again.
            None => self.dirty.set(true),
        }
    }

    /// Runs several messages as one edit.
    fn edit(&self, f: impl FnOnce()) {
        self.depth.set(self.depth.get() + 1);
        f();
        self.depth.set(self.depth.get() - 1);
        self.sync();
    }

    /// Finishes a pending composition, so that no visible text is left out.
    // https://learn.microsoft.com/en-us/windows/win32/api/imm/nf-imm-immnotifyime
    fn settle(&self) {
        if self.composing.get() {
            unsafe {
                let imc = ImmGetContext(self.edit);
                if !imc.is_invalid() {
                    let _ = ImmNotifyIME(imc, NI_COMPOSITIONSTR, CPS_COMPLETE, 0);
                    let _ = ImmReleaseContext(self.edit, imc);
                }
            }
            self.composing.set(false);
        }
        self.sync();
    }

    // https://learn.microsoft.com/en-us/windows/win32/controls/em-getsel
    fn selection(&self) -> Range<usize> {
        let (mut start, mut end) = (0u32, 0u32);
        let w = std::ptr::from_mut(&mut start) as usize;
        self.send(EM_GETSEL, w, std::ptr::from_mut(&mut end) as isize);
        start as usize..end as usize
    }

    /// `text` ends with a zero. The caret goes behind it.
    // https://learn.microsoft.com/en-us/windows/win32/controls/em-replacesel
    fn replace(&self, range: Range<usize>, text: &[u16]) {
        self.edit(|| {
            self.send(EM_SETSEL, range.start, range.end as isize);
            self.send(EM_REPLACESEL, 0, text.as_ptr() as isize);
            self.send(EM_SCROLLCARET, 0, 0);
        });
    }

    fn step(&self, undo: bool) {
        self.sync();
        if self.touched.get() {
            return;
        }
        let change = {
            let mut document = self.document.borrow_mut();
            let change = if undo {
                document.undo()
            } else {
                document.redo()
            };
            change.and_then(|c| c.map(|c| Ok((c.range, terminated(c.text)?))).transpose())
        };
        match change {
            Ok(Some((range, text))) => self.replace(range, &text),
            Ok(None) => {}
            Err(_) => {
                self.event(Event::Notice(Notice::OutOfMemory));
                // The document may be a step ahead of the control.
                self.touched.set(true);
            }
        }
        self.sync();
        self.judge();
    }

    fn select_all(&self) {
        self.send(EM_SETSEL, 0, -1);
    }

    fn key(&self, vk: VIRTUAL_KEY, l: LPARAM) -> bool {
        if self.composing.get() || vk == VK_PROCESSKEY {
            return false;
        }
        let ctrl = shortcut_ctrl();
        let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
        match vk {
            VK_ESCAPE => self.event(Event::Close),
            VK_TAB if !ctrl && shift => self.move_focus(self.pane.get()),
            VK_TAB if !ctrl => self.move_focus(self.button),
            VK_A if ctrl => self.select_all(),
            VK_Z if ctrl => self.step(!shift),
            VK_Y if ctrl => self.step(false),
            VK_C if ctrl && !shift && !repeated(l) => self.copy(Take::Selection),
            VK_X if ctrl && !shift && !repeated(l) => self.copy(Take::Cut),
            VK_INSERT if ctrl && !repeated(l) => self.copy(Take::Selection),
            VK_DELETE if shift && !ctrl && !repeated(l) => self.copy(Take::Cut),
            VK_INSERT if ctrl => {}
            VK_DELETE if shift && !ctrl => {}
            _ => return false,
        }
        true
    }

    fn move_focus(&self, to: HWND) {
        unsafe {
            // Show the focus rectangle once the keyboard is in use.
            // https://learn.microsoft.com/en-us/windows/win32/menurc/wm-changeuistate
            let clear = (UISF_HIDEFOCUS << 16 | UIS_CLEAR) as usize;
            SendMessageW(self.frame, WM_CHANGEUISTATE, Some(WPARAM(clear)), None);
            let _ = SetFocus(Some(to));
        }
    }

    /// Replaces the control's own menu, which copies without retries and may
    /// offer a web search.
    // https://learn.microsoft.com/en-us/windows/win32/menurc/wm-contextmenu
    fn menu(&self, l: LPARAM) -> Result<(), Notice> {
        self.settle();
        let selected = !self.selection().is_empty();
        let text = !self.document.borrow().text().is_empty();
        let undo = self.document.borrow().can_undo();
        let paste = unsafe { IsClipboardFormatAvailable(CF_UNICODETEXT) }.is_ok();
        let items = [
            (w!("撤销(&U)\tCtrl+Z"), undo),
            (PCWSTR::null(), false),
            (w!("剪切(&T)\tCtrl+X"), selected),
            (w!("复制(&C)\tCtrl+C"), selected),
            (w!("粘贴(&P)\tCtrl+V"), paste),
            (w!("删除(&D)\tDel"), selected),
            (PCWSTR::null(), false),
            (w!("全选(&A)\tCtrl+A"), text),
        ];
        let mut at = POINT {
            x: l.0 as i16 as i32,
            y: (l.0 >> 16) as i16 as i32,
        };
        unsafe {
            let _ = SetFocus(Some(self.edit));
            if l.0 as i32 == -1 {
                // From the keyboard. The caret may be scrolled out of sight.
                let mut area = RECT::default();
                let _ = GetClientRect(self.edit, &mut area);
                if GetCaretPos(&mut at).is_err() || !PtInRect(&area, at).as_bool() {
                    at = POINT::default();
                }
                let _ = ClientToScreen(self.edit, &mut at);
            }
            let menu = Menu(CreatePopupMenu().map_err(|_| Notice::OutOfMemory)?);
            for (i, (label, enabled)) in items.into_iter().enumerate() {
                let flags = match (label.is_null(), enabled) {
                    (true, _) => MF_SEPARATOR,
                    (_, true) => MF_STRING,
                    (_, false) => MF_STRING | MF_GRAYED,
                };
                AppendMenuW(menu.0, flags, i + 1, label).map_err(|_| Notice::OutOfMemory)?;
            }
            let flags = (TPM_RETURNCMD | TPM_RIGHTBUTTON).0;
            match TrackPopupMenuEx(menu.0, flags, at.x, at.y, self.frame, None).0 {
                1 => self.step(true),
                3 => self.copy(Take::Cut),
                4 => self.copy(Take::Selection),
                5 => _ = self.send(WM_PASTE, 0, 0),
                6 => _ = self.send(WM_CLEAR, 0, 0),
                8 => self.select_all(),
                _ => {}
            }
        }
        Ok(())
    }

    fn set_font(&self) {
        let font = **self.font.borrow();
        for h in [self.edit, self.button] {
            let (font, redraw) = (WPARAM(font.0 as usize), LPARAM(1));
            unsafe { SendMessageW(h, WM_SETFONT, Some(font), Some(redraw)) };
        }
        self.picture.set_font(self.pane.get(), font);
    }

    fn renew_font(&self) {
        // Without memory the old one stays readable, only at the old size.
        if let Ok(font) = message_font(unsafe { GetDpiForWindow(self.frame) }) {
            let old = self.font.replace(font);
            self.set_font();
            drop(old);
        }
    }

    fn area(&self) -> Area {
        let mut r = RECT::default();
        let dpi = unsafe {
            let _ = GetClientRect(self.frame, &mut r);
            GetDpiForWindow(self.frame)
        };
        Area {
            width: r.right,
            height: r.bottom,
            dpi: dpi as i32,
        }
    }

    /// The left edge of the divider. Neither side goes below its least width.
    fn divider(&self, area: &Area) -> i32 {
        let least = area.px(picture::LEAST);
        let most = (area.width - area.px(DIVIDER) - area.px(LEAST)).max(0);
        ((area.width as f32 * self.share.get()) as i32).clamp(least.min(most), most)
    }

    fn divide(&self, left: i32) {
        let area = self.area();
        self.share
            .set((left as f32 + 0.5) / area.width.max(1) as f32);
        self.layout_in(&area);
    }

    /// How far right of the divider's left edge the pointer is, when it is between the two sides.
    fn on_divider(&self, x: i32) -> Option<i32> {
        let area = self.area();
        let offset = x - self.divider(&area);
        (0..area.px(DIVIDER)).contains(&offset).then_some(offset)
    }

    fn layout(&self) {
        self.layout_in(&self.area());
    }

    fn layout_in(&self, area: &Area) {
        unsafe {
            let px = |n| area.px(n);
            let divider = self.divider(area);
            let left = divider + px(DIVIDER);
            let (gap, width, height) = (px(10), px(88), px(30));
            let top = (area.height - gap - height).max(0);
            let flags = SWP_NOZORDER | SWP_NOACTIVATE;
            for (h, x, y, w, h_) in [
                (self.label, 0, 0, 0, 0),
                (self.pane.get(), 0, 0, divider, area.height),
                (
                    self.edit,
                    left,
                    0,
                    (area.width - left).max(0),
                    (top - gap).max(0),
                ),
                (
                    self.button,
                    (area.width - gap - width).max(0),
                    top,
                    width,
                    height,
                ),
            ] {
                let _ = SetWindowPos(h, None, x, y, w, h_, flags);
            }
        }
    }
}

/// The client area of the window, asked for once per layout.
struct Area {
    width: i32,
    height: i32,
    dpi: i32,
}

impl Area {
    fn px(&self, n: i32) -> i32 {
        (n * self.dpi + 48) / 96
    }
}

struct Menu(HMENU);

impl Drop for Menu {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyMenu(self.0);
        }
    }
}

// https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-callwindowprocw
unsafe extern "system" fn edit_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let s = &*(GetWindowLongPtrW(h, GWLP_USERDATA) as *const State);
    match m {
        // https://learn.microsoft.com/en-us/windows/win32/intl/wm-ime-startcomposition
        WM_IME_STARTCOMPOSITION => s.composing.set(true),
        // https://learn.microsoft.com/en-us/windows/win32/intl/wm-ime-endcomposition
        WM_IME_ENDCOMPOSITION => s.composing.set(false),
        WM_KEYDOWN if s.key(VIRTUAL_KEY(w.0 as u16), l) => return LRESULT(0),
        // The control characters of the keys above, and those that the control
        // would insert as boxes. Backspace, Ctrl+V and Enter are its own.
        WM_CHAR if (w.0 < 32 && !matches!(w.0, 8 | 13 | 22)) || w.0 == 127 => return LRESULT(0),
        WM_COPY => {
            s.copy(Take::Selection);
            return LRESULT(0);
        }
        WM_CUT => {
            s.copy(Take::Cut);
            return LRESULT(0);
        }
        // The control itself remembers a single step only.
        WM_UNDO | EM_UNDO => {
            s.step(true);
            return LRESULT(1);
        }
        WM_CONTEXTMENU => {
            if let Err(notice) = s.menu(l) {
                s.event(Event::Notice(notice));
            }
            return LRESULT(0);
        }
        // A multiline control does not announce this one.
        // https://learn.microsoft.com/en-us/windows/win32/controls/en-change
        WM_SETTEXT => s.touched.set(true),
        _ => {}
    }
    let mut result = LRESULT(0);
    s.edit(|| result = CallWindowProcW(s.edit_proc.get(), h, m, w, l));
    result
}

unsafe extern "system" fn button_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let s = &*(GetWindowLongPtrW(h, GWLP_USERDATA) as *const State);
    if m == WM_KEYDOWN {
        match VIRTUAL_KEY(w.0 as u16) {
            VK_ESCAPE => s.event(Event::Close),
            VK_TAB if !shortcut_ctrl() => {
                let back = GetKeyState(VK_SHIFT.0 as i32) < 0;
                s.move_focus(if back { s.edit } else { s.pane.get() });
            }
            VK_RETURN if !repeated(l) => s.copy(Take::All),
            VK_RETURN => {}
            _ => return CallWindowProcW(s.button_proc.get(), h, m, w, l),
        }
        return LRESULT(0);
    }
    CallWindowProcW(s.button_proc.get(), h, m, w, l)
}

unsafe extern "system" fn frame_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let Some(s) = (GetWindowLongPtrW(h, GWLP_USERDATA) as *const State).as_ref() else {
        return crate::session_message(h, m, w, l);
    };
    match m {
        WM_COMMAND if l.0 == s.edit.0 as isize => match (w.0 >> 16) as u32 {
            EN_CHANGE => s.touched.set(true),
            // Without a change there is no EN_CHANGE. After an undo the
            // document is then ahead of what the control still shows.
            // https://learn.microsoft.com/en-us/windows/win32/controls/en-errspace
            EN_ERRSPACE => {
                s.touched.set(true);
                s.event(Event::Notice(Notice::OutOfMemory));
            }
            _ => {}
        },
        WM_COMMAND if l.0 == s.button.0 as isize && (w.0 >> 16) as u32 == BN_CLICKED => {
            s.copy(Take::All);
        }
        // What the picture has no use for.
        picture::UNUSED_KEY => match VIRTUAL_KEY(w.0 as u16) {
            VK_ESCAPE => s.event(Event::Close),
            VK_TAB if !shortcut_ctrl() => {
                let back = GetKeyState(VK_SHIFT.0 as i32) < 0;
                s.move_focus(if back { s.button } else { s.edit });
            }
            _ => {}
        },
        WM_LBUTTONDOWN => {
            if let Some(offset) = s.on_divider(l.0 as i16 as i32) {
                s.dividing.set(Some(offset));
                SetCapture(h);
            }
        }
        WM_MOUSEMOVE => {
            if let Some(offset) = s.dividing.get() {
                s.divide(l.0 as i16 as i32 - offset);
            }
        }
        WM_LBUTTONUP if s.dividing.take().is_some() => _ = ReleaseCapture(),
        WM_CAPTURECHANGED => s.dividing.set(None),
        // Back to two halves.
        WM_LBUTTONDBLCLK if s.on_divider(l.0 as i16 as i32).is_some() => {
            s.share.set(0.5);
            s.layout();
        }
        WM_SETCURSOR if w.0 == h.0 as usize && l.0 as u32 & 0xffff == HTCLIENT => {
            let mut at = POINT::default();
            let _ = GetCursorPos(&mut at);
            let _ = ScreenToClient(h, &mut at);
            let shape = if s.on_divider(at.x).is_some() {
                IDC_SIZEWE
            } else {
                IDC_ARROW
            };
            if let Ok(cursor) = LoadCursorW(None, shape) {
                SetCursor(Some(cursor));
            }
            return LRESULT(1);
        }
        WM_CLOSE => s.event(Event::Close),
        WM_SIZE => s.layout(),
        // Activation gives the focus to the frame. Hand it on to where it was.
        WM_ACTIVATE => {
            let focus = GetFocus();
            if w.0 as u16 as u32 == WA_INACTIVE && [s.edit, s.button, s.pane.get()].contains(&focus)
            {
                s.focus.set(focus);
            }
            return crate::session_message(h, m, w, l);
        }
        WM_SETFOCUS => _ = SetFocus(Some(s.focus.get())),
        // https://learn.microsoft.com/en-us/windows/win32/api/winuser/ns-winuser-minmaxinfo
        WM_GETMINMAXINFO => {
            let dpi = GetDpiForWindow(h) as i32;
            let px = |n: i32| (n * dpi + 48) / 96;
            let work = work_area(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST));
            let limits = &mut *(l.0 as *mut MINMAXINFO);
            limits.ptMinTrackSize = POINT {
                x: px(480).min(work.map_or(i32::MAX, DesktopRect::width)),
                y: px(240).min(work.map_or(i32::MAX, DesktopRect::height)),
            };
        }
        // https://learn.microsoft.com/en-us/windows/win32/hidpi/wm-dpichanged
        WM_DPICHANGED => {
            let r = &*(l.0 as *const RECT);
            let flags = SWP_NOZORDER | SWP_NOACTIVATE;
            let (width, height) = (r.right - r.left, r.bottom - r.top);
            let _ = SetWindowPos(h, None, r.left, r.top, width, height, flags);
            s.renew_font();
            s.layout();
        }
        WM_SETTINGCHANGE if w.0 as u32 == SPI_SETNONCLIENTMETRICS.0 => s.renew_font(),
        // System colours everywhere, so a high contrast theme only needs a repaint.
        // https://learn.microsoft.com/en-us/windows/win32/gdi/wm-syscolorchange
        WM_SYSCOLORCHANGE | WM_THEMECHANGED => {
            let flags = RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN;
            let _ = RedrawWindow(Some(h), None, None, flags);
        }
        WM_ERASEBKGND => {
            let mut rect = RECT::default();
            let _ = GetClientRect(h, &mut rect);
            FillRect(HDC(w.0 as *mut _), &rect, GetSysColorBrush(COLOR_BTNFACE));
            return LRESULT(1);
        }
        _ => return crate::session_message(h, m, w, l),
    }
    LRESULT(0)
}
