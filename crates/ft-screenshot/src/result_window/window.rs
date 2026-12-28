//! One result: the picture on the left, on the right a system edit control
//! with its document and a button. The line between them can be moved. The
//! window procedures record what the user wants. `poll` acts on it after dispatch.
use super::{
    confirm::Confirm,
    copy::{Commit, Writing},
    focus,
    picture::{self, Picture},
    theme::{Look, Theme},
    tools::Tool,
    Class, Notice, Origin, Window,
};
use crate::labels::{keep, RENEWED};
use crate::ocr::recognizer::Read;
use ft_common::{
    lang::{self, Lang},
    tr, trf, wtr,
};
use ft_screenshot::pin::PinImage;
use ft_shot_core::{
    ocr::{Document, Languages, Layout, OutOfMemory, Page, Recognition, TextSize},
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
            SystemServices::{SS_CENTERIMAGE, SS_ENDELLIPSIS, SS_NOPREFIX},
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
const COPY: usize = 100;
/// The first of the tools. The others follow in their order.
const TOOLS: usize = 110;
/// The gap between the sides, in logical pixels, and the least of the text's.
const DIVIDER: i32 = 7;
const LEAST: i32 = 180;
// https://learn.microsoft.com/windows/win32/dataxchg/standard-clipboard-formats
const CF_UNICODETEXT: u32 = 13;

pub(super) enum Event {
    Close,
    Copy(Writing),
    Notice(Notice),
    /// Read the picture again in this language.
    Language(Option<String>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Take {
    All,
    Selection,
    Cut,
}

pub(super) struct ResultWindow {
    pub(super) id: u64,
    /// The language to read the picture in again.
    pub(super) asked: Option<Option<String>>,
    // Before the window it locks, and both before the state they point to.
    confirm: Option<Confirm>,
    window: Window,
    state: Rc<State>,
    writing: Option<Writing>,
    back: HWND,
}

pub(super) struct State {
    pub(super) frame: HWND,
    /// The windows go before this, and with them what they paint.
    pub(super) picture: Picture,
    pub(super) pane: Cell<HWND>,
    /// The part of the width that the picture has.
    share: Cell<f32>,
    /// Whether the picture is there at all.
    pub(super) pictured: Cell<bool>,
    /// While the divider is dragged: from its left edge to the pointer.
    dividing: Cell<Option<i32>>,
    label: HWND,
    edit: HWND,
    button: HWND,
    tools: [HWND; 5],
    status: HWND,
    edit_proc: Cell<WNDPROC>,
    /// The same for every button.
    button_proc: Cell<WNDPROC>,
    font: RefCell<Owned<HFONT>>,
    /// The one of the text, in the size that the user has chosen.
    text_font: RefCell<Owned<HFONT>>,
    theme: Cell<Theme>,
    /// The button under the pointer.
    hot: Cell<HWND>,
    /// The one of `text_font`. Another window may have changed the settings.
    pub(super) size: Cell<TextSize>,
    pub(super) prefs: Rc<RefCell<Recognition>>,
    pub(super) page: RefCell<Page>,
    pub(super) installed: RefCell<Languages>,
    /// The language the picture was read in, and what was asked for: None is
    /// the one of the system.
    pub(super) used: RefCell<String>,
    pub(super) wanted: RefCell<Option<String>>,
    pub(super) layout_used: Cell<Layout>,
    /// Being read again.
    pub(super) reading: Cell<bool>,
    pub(super) document: RefCell<Document>,
    dirty: Cell<bool>,
    /// The control has text that the document has not seen.
    pub(super) touched: Cell<bool>,
    #[cfg(test)]
    pub(super) refuse_edit: Cell<bool>,
    /// Inside the control's own procedure, or while several messages make up one edit.
    depth: Cell<u32>,
    composing: Cell<bool>,
    focus: Cell<HWND>,
    /// From the request until the clipboard has answered for good.
    pub(super) copying: Cell<bool>,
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
pub(super) fn terminated(text: &[u16]) -> Result<Vec<u16>, OutOfMemory> {
    let mut out = Vec::new();
    out.try_reserve_exact(text.len() + 1)?;
    out.extend_from_slice(text);
    out.push(0);
    Ok(out)
}

impl ResultWindow {
    /// Hidden until `show`.
    // https://learn.microsoft.com/en-us/windows/win32/controls/edit-control-styles
    pub fn new(
        id: u64,
        read: Read,
        image: PinImage,
        origin: &Origin,
        prefs: Rc<RefCell<Recognition>>,
    ) -> Result<Self, Notice> {
        static REGISTERED: Class = Class::new();
        REGISTERED.register(CLASS, Some(frame_proc))?;
        let oom = |_| Notice::OutOfMemory;
        let stored = prefs.borrow().clone();
        let text = (read.page.text(stored.layout)).map_err(|_| Notice::OutOfMemory)?;
        let shown = terminated(&text).map_err(|_| Notice::OutOfMemory)?;
        let document = Document::new(text).map_err(|_| Notice::OutOfMemory)?;
        let (work, dpi) = screen(origin.center)?;
        let at = place(work, dpi);
        let font = message_font(dpi)?;
        let text_font = message_font(scaled(dpi, stored.size))?;
        let theme = Theme::now();
        unsafe {
            let instance = GetModuleHandleW(None).map_err(oom)?.into();
            let frame = CreateWindowExW(
                WS_EX_APPWINDOW,
                CLASS,
                wtr!("文字识别结果", "Recognized Text"),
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
            keep(frame, || tr!("文字识别结果", "Recognized Text").to_owned());
            Class::double_clicks(frame);
            crate::platform::set_icon(frame);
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
                wtr!("识别出的文字", "Recognized Text"),
                Default::default(),
                0,
            )?;
            keep(label, || tr!("识别出的文字", "Recognized Text").to_owned());
            let style = WS_VSCROLL
                | WS_TABSTOP
                | WINDOW_STYLE((ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN) as u32);
            let edit = child(plain, w!("EDIT"), PCWSTR::null(), style, 0)?;
            let style = WS_TABSTOP | WINDOW_STYLE(BS_OWNERDRAW as u32);
            let button = child(plain, w!("BUTTON"), wtr!("复制", "Copy"), style, COPY)?;
            keep(button, || tr!("复制", "Copy").to_owned());
            let mut tools = [HWND::default(); 5];
            for (i, tool) in Tool::ALL.into_iter().enumerate() {
                let label: Vec<u16> = tool.label().encode_utf16().chain([0]).collect();
                let label = PCWSTR(label.as_ptr());
                tools[i] = child(plain, w!("BUTTON"), label, style, TOOLS + i)?;
                keep(tools[i], move || tool.label().to_owned());
            }
            let style = WINDOW_STYLE(SS_CENTERIMAGE.0 | SS_ENDELLIPSIS.0 | SS_NOPREFIX.0);
            let status = child(plain, w!("STATIC"), PCWSTR::null(), style, 0)?;
            let state = Rc::new(State {
                frame,
                picture: Picture::new(image, theme),
                pane: Cell::default(),
                share: Cell::new(0.5),
                pictured: Cell::new(true),
                dividing: Cell::new(None),
                label,
                edit,
                button,
                tools,
                status,
                edit_proc: Cell::new(None),
                button_proc: Cell::new(None),
                font: RefCell::new(font),
                text_font: RefCell::new(text_font),
                theme: Cell::new(theme),
                hot: Cell::default(),
                size: Cell::new(stored.size),
                prefs,
                page: RefCell::new(read.page),
                installed: RefCell::new(read.installed),
                used: RefCell::new(read.language),
                wanted: RefCell::new(read.wanted),
                layout_used: Cell::new(stored.layout),
                reading: Cell::new(false),
                document: RefCell::new(document),
                dirty: Cell::new(false),
                touched: Cell::new(false),
                #[cfg(test)]
                refuse_edit: Cell::new(false),
                depth: Cell::new(0),
                composing: Cell::new(false),
                focus: Cell::new(edit),
                copying: Cell::new(false),
                events: RefCell::default(),
            });
            let result = Self {
                id,
                asked: None,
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
            for h in [frame, edit, button].into_iter().chain(tools) {
                SetWindowLongPtrW(h, GWLP_USERDATA, data);
                if GetWindowLongPtrW(h, GWLP_USERDATA) != data {
                    return Err(Notice::OutOfMemory);
                }
            }
            let edits = (edit, edit_proc as *const () as isize, &s.edit_proc);
            let buttons = [button].into_iter().chain(tools);
            let buttons = buttons.map(|h| (h, button_proc as *const () as isize, &s.button_proc));
            for (h, proc, previous) in [edits].into_iter().chain(buttons) {
                let old = GetWindowLongPtrW(h, GWLP_WNDPROC);
                previous.set(std::mem::transmute::<isize, WNDPROC>(old));
                if old == 0 || SetWindowLongPtrW(h, GWLP_WNDPROC, proc) == 0 {
                    return Err(Notice::OutOfMemory);
                }
            }
            s.pane.set(s.picture.window(frame)?);
            s.picture
                .set_words(s.pane.get(), s.page.borrow().areas().collect());
            s.picture.mark(s.pane.get(), stored.marks);
            theme.dress(frame, edit);
            s.set_font();
            s.show_picture(stored.picture);
            s.tell();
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

    #[cfg(test)]
    pub fn state(&self) -> &State {
        &self.state
    }

    pub fn image(&self) -> &PinImage {
        self.state.picture.image()
    }

    /// For what has just been recognised.
    pub fn copy_if_wanted(&self) {
        if self.state.prefs.borrow().copy {
            self.state.copy(Take::All);
        }
    }

    /// Whatever came of it. What was asked for counts only once it was read.
    pub fn read_ended(&mut self) {
        self.state.reading.set(false);
        self.state.tell();
    }

    /// The same picture in another language. Everything stays as it is if the
    /// new text cannot be shown.
    pub fn read(&mut self, read: Read) {
        let s = &self.state;
        if !s.show_text(&read.page, s.layout_used.get()) {
            return;
        }
        s.picture
            .set_words(s.pane.get(), read.page.areas().collect());
        s.page.replace(read.page);
        s.installed.replace(read.installed);
        s.used.replace(read.language);
        s.wanted.replace(read.wanted);
        s.tell();
        self.copy_if_wanted();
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
                Event::Language(tag) => self.asked = Some(tag),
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
    pub(super) fn event(&self, event: Event) {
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

    pub(super) fn copy_selection(&self) {
        self.copy(Take::Selection);
    }

    pub(super) fn judge(&self) {
        let dirty = self.touched.get() || self.document.borrow().dirty();
        self.dirty.set(dirty);
        self.tell();
    }

    pub(super) fn language_name(&self) -> String {
        let used = self.used.borrow();
        let installed = self.installed.borrow();
        let known = installed.iter().find(|l| l.tag == *used);
        known.map_or_else(|| used.clone(), |l| l.shown().to_owned())
    }

    /// Says how much text there is, in which language, or what is going on.
    pub(super) fn tell(&self) {
        let line = if self.reading.get() {
            tr!("正在重新识别…", "Recognizing again…").to_owned()
        } else {
            let document = self.document.borrow();
            let text = document.text();
            // The second half of a pair is no character of its own.
            let seen = |u: &&u16| {
                !(0xDC00..0xE000).contains(*u)
                    && !char::from_u32(u32::from(**u)).is_some_and(char::is_whitespace)
            };
            let count = text.iter().filter(seen).count();
            let lines = text.split(|u| *u == u16::from(b'\n')).count();
            trf!(zh: ("{count} 字 · {lines} 行 · {}", self.language_name()), en: ("{} · {} · {}", ft_common::lang::count(count, "character", "characters"), ft_common::lang::count(lines, "line", "lines"), self.language_name()))
        };
        let line: Vec<u16> = line.encode_utf16().chain([0]).collect();
        unsafe {
            let _ = SetWindowTextW(self.status, PCWSTR(line.as_ptr()));
            let _ = EnableWindow(self.tools[0], !self.reading.get());
        }
    }

    pub(super) fn show_picture(&self, on: bool) {
        unsafe {
            if !on && GetFocus() == self.pane.get() {
                let _ = SetFocus(Some(self.edit));
            }
            let _ = ShowWindow(self.pane.get(), if on { SW_SHOWNA } else { SW_HIDE });
        }
        if !on && self.focus.get() == self.pane.get() {
            self.focus.set(self.edit);
        }
        self.pictured.set(on);
        self.layout();
        unsafe {
            let _ = InvalidateRect(Some(self.frame), None, true);
        }
    }

    pub(super) fn send(&self, m: u32, w: usize, l: isize) -> isize {
        unsafe { SendMessageW(self.edit, m, Some(WPARAM(w)), Some(LPARAM(l))) }.0
    }

    fn record_edit(&self, text: &[u16]) -> Result<(), OutOfMemory> {
        #[cfg(test)]
        if self.refuse_edit.get() {
            return Err(OutOfMemory);
        }
        self.document.borrow_mut().edited(text)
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
                let result = self.record_edit(text);
                // Losing undo history alone is OK. If the text did not fit
                // either, the control's selection cannot index the document.
                let current = result.is_ok() || self.document.borrow().text() == text;
                let _ = LocalUnlock(handle);
                current.then_some(result)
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
    pub(super) fn settle(&self) {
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
    pub(super) fn selection(&self) -> Range<usize> {
        let (mut start, mut end) = (0u32, 0u32);
        let w = std::ptr::from_mut(&mut start) as usize;
        self.send(EM_GETSEL, w, std::ptr::from_mut(&mut end) as isize);
        start as usize..end as usize
    }

    /// `text` ends with a zero. The caret goes behind it.
    // https://learn.microsoft.com/en-us/windows/win32/controls/em-replacesel
    pub(super) fn replace(&self, range: Range<usize>, text: &[u16]) {
        self.edit(|| {
            self.send(EM_SETSEL, range.start, range.end as isize);
            self.send(EM_REPLACESEL, 0, text.as_ptr() as isize);
            self.send(EM_SCROLLCARET, 0, 0);
        });
    }

    pub(super) fn step(&self, undo: bool) {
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

    /// A button was pressed, whichever way.
    fn press(&self, button: HWND) {
        let tool = self.tools.iter().position(|h| *h == button);
        match tool {
            Some(i) => {
                if let Err(notice) = self.open_menu(Tool::ALL[i], button) {
                    self.event(Event::Notice(notice));
                }
            }
            None => self.copy(Take::All),
        }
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
            VK_TAB if !ctrl => self.next(self.edit, shift),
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

    /// From the text to what can be done with it, over the picture and the
    /// tools and back.
    fn next(&self, from: HWND, back: bool) {
        let pane = self.pictured.get().then_some(self.pane.get());
        let stops = [self.edit, self.button].into_iter().chain(pane);
        let enabled = |h: &HWND| unsafe { IsWindowEnabled(*h) }.as_bool();
        let stops: Vec<_> = stops.chain(self.tools).filter(enabled).collect();
        let at = stops.iter().position(|h| *h == from).unwrap_or(0);
        let by = if back { stops.len() - 1 } else { 1 };
        self.move_focus(stops[(at + by) % stops.len()]);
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
            (wtr!("撤销(&U)\tCtrl+Z", "&Undo\tCtrl+Z"), undo),
            (PCWSTR::null(), false),
            (wtr!("剪切(&T)\tCtrl+X", "Cu&t\tCtrl+X"), selected),
            (wtr!("复制(&C)\tCtrl+C", "&Copy\tCtrl+C"), selected),
            (wtr!("粘贴(&P)\tCtrl+V", "&Paste\tCtrl+V"), paste),
            (wtr!("删除(&D)\tDel", "&Delete\tDel"), selected),
            (PCWSTR::null(), false),
            (wtr!("全选(&A)\tCtrl+A", "Select &All\tCtrl+A"), text),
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
        let text = **self.text_font.borrow();
        let others = [self.button, self.status].into_iter().chain(self.tools);
        for (h, font) in [(self.edit, text)]
            .into_iter()
            .chain(others.map(|h| (h, font)))
        {
            let (font, redraw) = (WPARAM(font.0 as usize), LPARAM(1));
            unsafe { SendMessageW(h, WM_SETFONT, Some(font), Some(redraw)) };
        }
        // Away from the edges. A new font sets them back.
        // https://learn.microsoft.com/en-us/windows/win32/controls/em-setmargins
        let margin = self.area().px(10) as isize;
        let both = (EC_LEFTMARGIN | EC_RIGHTMARGIN) as usize;
        self.send(EM_SETMARGINS, both, margin << 16 | margin);
        self.picture.set_font(self.pane.get(), font);
    }

    pub(super) fn renew_font(&self) {
        let dpi = unsafe { GetDpiForWindow(self.frame) };
        let large = scaled(dpi, self.size.get());
        // Without memory the old ones stay readable, only at the old size.
        if let (Ok(font), Ok(text)) = (message_font(dpi), message_font(large)) {
            let old = (self.font.replace(font), self.text_font.replace(text));
            self.set_font();
            drop(old);
        }
    }

    fn renew_theme(&self) {
        let theme = Theme::now();
        self.theme.set(theme);
        theme.dress(self.frame, self.edit);
        self.picture.set_theme(self.pane.get(), theme);
        let flags = RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN;
        unsafe {
            let _ = RedrawWindow(Some(self.frame), None, None, flags);
        }
    }

    fn hover(&self, h: HWND) {
        let old = self.hot.replace(h);
        if old != h {
            for h in [old, h] {
                if !h.is_invalid() {
                    unsafe {
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            }
        }
    }

    // https://learn.microsoft.com/en-us/windows/win32/controls/wm-drawitem
    fn draw_button(&self, item: &DRAWITEMSTRUCT) {
        let mut text = [0; 32];
        let is = |state: ODS_FLAGS| item.itemState.0 & state.0 != 0;
        let look = Look {
            main: item.hwndItem == self.button,
            hot: item.hwndItem == self.hot.get(),
            down: is(ODS_SELECTED),
            dead: is(ODS_DISABLED),
            focus: is(ODS_FOCUS) && !is(ODS_NOFOCUSRECT),
        };
        let font = **self.font.borrow();
        let (n, dpi) = unsafe {
            let n = GetWindowTextW(item.hwndItem, &mut text) as usize;
            (n, GetDpiForWindow(self.frame) as i32)
        };
        let theme = self.theme.get();
        theme.button(item.hDC, item.rcItem, &mut text[..n], font, look, dpi);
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
        if !self.pictured.get() {
            return -area.px(DIVIDER);
        }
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
        if !self.pictured.get() {
            return None;
        }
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
            // Without the picture the bar has the edge of the window beside it.
            let edge = if self.pictured.get() { left } else { gap };
            let (tools, below) = bar(area, edge);
            for (h, r) in self.tools.into_iter().zip(tools) {
                let (w, h_) = (r.right - r.left, r.bottom - r.top);
                let _ = SetWindowPos(h, None, r.left, r.top, w, h_, flags);
            }
            for (h, x, y, w, h_) in [
                (self.label, 0, 0, 0, 0),
                (self.pane.get(), 0, 0, divider.max(0), area.height),
                (
                    self.edit,
                    left,
                    below,
                    (area.width - left).max(0),
                    (top - gap - below).max(0),
                ),
                (
                    self.status,
                    edge + px(2),
                    top,
                    (area.width - 2 * gap - width - edge).max(0),
                    height,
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

/// The tools from this edge on, and where the text begins below them. Those
/// that do not fit go on the next line.
fn bar(area: &Area, edge: i32) -> ([RECT; 5], i32) {
    let (gap, width, height) = (area.px(6), area.px(tool()), area.px(30));
    let (mut left, mut top) = (edge, area.px(8));
    let tools = Tool::ALL.map(|_| {
        if left > edge && left + width > area.width - area.px(8) {
            (left, top) = (edge, top + height + gap);
        }
        let r = RECT {
            left,
            top,
            right: left + width,
            bottom: top + height,
        };
        left = r.right + gap;
        r
    });
    (tools, top + height + area.px(8))
}

/// How wide a tool is, in logical pixels, for the names in the language.
fn tool() -> i32 {
    match lang::current() {
        Lang::Zh => 70,
        Lang::En => 84,
    }
}

/// The resolution that makes the message font as large as the user wants it.
fn scaled(dpi: u32, size: TextSize) -> u32 {
    dpi * size.percent() as u32 / 100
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
    match m {
        WM_KEYDOWN => {
            match VIRTUAL_KEY(w.0 as u16) {
                VK_ESCAPE => s.event(Event::Close),
                VK_TAB if !shortcut_ctrl() => s.next(h, GetKeyState(VK_SHIFT.0 as i32) < 0),
                VK_RETURN if !repeated(l) => s.press(h),
                VK_DOWN if h != s.button && !repeated(l) => s.press(h),
                VK_RETURN => {}
                _ => return CallWindowProcW(s.button_proc.get(), h, m, w, l),
            }
            return LRESULT(0);
        }
        // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-trackmouseevent
        WM_MOUSEMOVE if s.hot.get() != h => {
            s.hover(h);
            let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: h,
                dwHoverTime: 0,
            });
        }
        WM_MOUSELEAVE if s.hot.get() == h => s.hover(HWND::default()),
        _ => {}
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
        WM_COMMAND if l.0 != 0 && (w.0 >> 16) as u32 == BN_CLICKED => {
            s.press(HWND(l.0 as *mut _));
        }
        WM_DRAWITEM => {
            s.draw_button(&*(l.0 as *const DRAWITEMSTRUCT));
            return LRESULT(1);
        }
        // https://learn.microsoft.com/en-us/windows/win32/controls/wm-ctlcoloredit
        WM_CTLCOLOREDIT => {
            let theme = s.theme.get();
            return LRESULT(theme.control(HDC(w.0 as *mut _), theme.written, theme.field));
        }
        WM_CTLCOLORSTATIC => {
            let theme = s.theme.get();
            return LRESULT(theme.control(HDC(w.0 as *mut _), theme.quiet, theme.ground));
        }
        // The line at the bottom, and the tools' widths.
        RENEWED => {
            s.tell();
            s.layout();
        }
        // What the picture has no use for.
        picture::UNUSED_KEY => match VIRTUAL_KEY(w.0 as u16) {
            VK_ESCAPE => s.event(Event::Close),
            VK_TAB if !shortcut_ctrl() => {
                s.next(s.pane.get(), GetKeyState(VK_SHIFT.0 as i32) < 0);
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
            let mut stops = [s.edit, s.button, s.pane.get()].into_iter().chain(s.tools);
            if w.0 as u16 as u32 == WA_INACTIVE && stops.any(|h| h == focus) {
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
                y: px(300).min(work.map_or(i32::MAX, DesktopRect::height)),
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
        WM_SETTINGCHANGE if w.0 as u32 == SPI_SETHIGHCONTRAST.0 => s.renew_theme(),
        // https://learn.microsoft.com/en-us/windows/win32/gdi/wm-syscolorchange
        WM_SYSCOLORCHANGE => s.renew_theme(),
        WM_ERASEBKGND => {
            let mut rect = RECT::default();
            let _ = GetClientRect(h, &mut rect);
            let theme = s.theme.get();
            theme.fill(HDC(w.0 as *mut _), &rect, theme.ground);
            return LRESULT(1);
        }
        _ => return crate::session_message(h, m, w, l),
    }
    LRESULT(0)
}
