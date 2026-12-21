//! One UI-thread selection, one borderless window per physical monitor.
//! WndProc never destroys the windows. The outer message loop owns the
//! last strong reference and consumes cancellation after dispatch.
mod frame;
#[cfg(feature = "shot-test-actions")]
mod probe;
#[cfg(test)]
mod tests;

use crate::{
    capture::{self, Frozen},
    pin_window::enumerate_displays,
};
use frame::Frame;
use ft_shot_core::{
    notice::Notice,
    region::{
        DesktopRect, Direction, Effect, Hit, Input, Layout, Marks, Monitor, Point, Purpose, Region,
    },
    settings::Selection,
    wire::State,
};
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
    sync::OnceLock,
};
use windows::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
        Graphics::{Dwm::DwmFlush, Gdi::*},
        System::{
            LibraryLoader::GetModuleHandleW,
            RemoteDesktop::{
                WTSRegisterSessionNotification, WTSUnRegisterSessionNotification,
                NOTIFY_FOR_THIS_SESSION,
            },
        },
        UI::{HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};

const CLASS: PCWSTR = w!("FinalTools.Screenshot.Region");
// https://learn.microsoft.com/windows/win32/inputdev/wm-mousemove
const MK_LBUTTON: usize = 0x0001;
thread_local! {
    static ACTIVE: RefCell<Weak<Overlay>> = const {RefCell::new(Weak::new())};
}

struct Window(HWND);
impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}

struct Pane {
    window: Window,
    monitor: Monitor,
    frame: RefCell<Frame>,
}

pub(crate) struct Overlay {
    panes: Vec<Pane>,
    frozen: Frozen,
    region: RefCell<Region>,
    trigger: HWND,
    primary: HWND,
    close: Cell<bool>,
    error: Cell<Option<Notice>>,
    check_layout: Cell<bool>,
    #[cfg(feature = "shot-test-actions")]
    simulate_change: Cell<bool>,
    #[cfg(feature = "shot-test-actions")]
    frozen_at: u64,
}

fn snapshot() -> Result<Layout, Notice> {
    let displays = enumerate_displays()?;
    let monitors = displays
        .monitors()
        .iter()
        .map(|m| Monitor {
            rect: m.monitor,
            dpi: m.dpi,
        })
        .collect();
    Layout::new(monitors).ok_or(Notice::CaptureFailed)
}

fn register() -> Result<(), Notice> {
    static REGISTERED: OnceLock<()> = OnceLock::new();
    if REGISTERED.get().is_none() {
        unsafe {
            let class = WNDCLASSW {
                style: CS_DBLCLKS,
                hInstance: GetModuleHandleW(None)
                    .map_err(|_| Notice::CaptureFailed)?
                    .into(),
                lpszClassName: CLASS,
                lpfnWndProc: Some(proc),
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 {
                return Err(Notice::OutOfMemory);
            }
        }
        let _ = REGISTERED.set(());
    }
    Ok(())
}

fn changed() -> Notice {
    Notice::DisplayChanged {
        discarded_marks: false,
    }
}

impl Overlay {
    pub fn open(trigger: u64, selection: Selection) -> Result<Option<Rc<Self>>, Notice> {
        if !capture::input_desktop() {
            return Ok(None);
        }
        let layout = snapshot()?;
        let Some(frozen) = capture::freeze()? else {
            return Ok(None);
        };
        #[cfg(feature = "shot-test-actions")]
        let frozen_at = crate::platform::now();
        if !frozen
            .screens()
            .map(|(r, _)| r)
            .eq(layout.monitors().iter().map(|m| m.rect))
        {
            return Err(changed());
        }
        register()?;
        let trigger = HWND(trigger as *mut _);
        let mut panes = Vec::new();
        panes
            .try_reserve_exact(layout.monitors().len())
            .map_err(|_| Notice::OutOfMemory)?;
        let mut primary = None;
        // All windows stay hidden until every allocation and first frame
        // succeeds. Dropping a partial set rolls back without activation.
        unsafe {
            let instance = GetModuleHandleW(None).map_err(|_| Notice::CaptureFailed)?;
            let target = MonitorFromWindow(trigger, MONITOR_DEFAULTTOPRIMARY);
            for (&monitor, (r, src)) in layout.monitors().iter().zip(frozen.screens()) {
                let frame = Frame::new(monitor, src)?;
                let window = Window(
                    CreateWindowExW(
                        WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                        CLASS,
                        None,
                        WS_POPUP,
                        r.left,
                        r.top,
                        r.width(),
                        r.height(),
                        None,
                        None,
                        Some(instance.into()),
                        None,
                    )
                    .map_err(|_| Notice::OutOfMemory)?,
                );
                if MonitorFromWindow(window.0, MONITOR_DEFAULTTONULL) == target {
                    primary = Some(window.0);
                }
                panes.push(Pane {
                    window,
                    monitor,
                    frame: RefCell::new(frame),
                });
            }
        }
        let primary = primary.unwrap_or(panes[0].window.0);
        // https://learn.microsoft.com/windows/win32/api/wtsapi32/nf-wtsapi32-wtsregistersessionnotification
        unsafe { WTSRegisterSessionNotification(primary, NOTIFY_FOR_THIS_SESSION) }
            .map_err(|_| Notice::CaptureFailed)?;
        let overlay = Rc::new(Self {
            primary,
            trigger,
            panes,
            frozen,
            region: RefCell::new(Region::new(layout, Purpose::Capture(selection))),
            close: Cell::new(false),
            error: Cell::new(None),
            check_layout: Cell::new(false),
            #[cfg(feature = "shot-test-actions")]
            simulate_change: Cell::new(false),
            #[cfg(feature = "shot-test-actions")]
            frozen_at,
        });
        if !capture::input_desktop() {
            return Ok(None);
        }
        if overlay.layout_changed()? {
            return Err(changed());
        }
        ACTIVE.with_borrow_mut(|slot| *slot = Rc::downgrade(&overlay));
        unsafe {
            for pane in &overlay.panes {
                let h = pane.window.0;
                let _ = ShowWindow(h, SW_SHOWNA);
                if !InvalidateRect(Some(h), None, false).as_bool() || !UpdateWindow(h).as_bool() {
                    return Err(Notice::CaptureFailed);
                }
            }
            let _ = SetForegroundWindow(overlay.primary);
            // Report State.overlay only after the first complete composition.
            DwmFlush().map_err(|_| Notice::CaptureFailed)?;
        }
        if !capture::input_desktop() {
            return Ok(None);
        }
        if let Some(n) = overlay.error.take() {
            return Err(n);
        }
        Ok(Some(overlay))
    }

    pub fn merge_state(&self, mut state: State) -> State {
        let fg = unsafe { GetForegroundWindow() };
        let active = self
            .panes
            .iter()
            .find(|p| p.window.0 == fg)
            .map_or(self.primary, |p| p.window.0);
        state.overlay = true;
        state.overlay_window = Some(active.0 as u64);
        state
    }

    fn layout_changed(&self) -> Result<bool, Notice> {
        let latest = snapshot()?;
        #[cfg(feature = "shot-test-actions")]
        let latest = if self.simulate_change.get() {
            let mut monitors = latest.monitors().to_vec();
            monitors[0].dpi += 1;
            Layout::new(monitors).unwrap()
        } else {
            latest
        };
        Ok(self.region.borrow().layout() != &latest
            || self
                .panes
                .iter()
                .any(|p| unsafe { GetDpiForWindow(p.window.0) } != p.monitor.dpi))
    }

    pub fn finished(&self, tick: bool) -> Result<bool, Notice> {
        if self.close.get() {
            return Ok(true);
        }
        if let Some(n) = self.error.take() {
            return Err(n);
        }
        if (self.check_layout.replace(false) || tick) && capture::input_desktop() {
            match self.layout_changed() {
                Ok(true) => return Err(changed()),
                // Enumeration can straddle a topology change. The next
                // timer compares a fresh snapshot, never a partial one.
                Ok(false) | Err(Notice::CaptureFailed) => (),
                Err(n) => return Err(n),
            }
        }
        Ok(false)
    }

    fn input(&self, input: Input) {
        if self.close.get() {
            return;
        }
        let (old, new, effect, dragging) = {
            let mut region = self.region.borrow_mut();
            let old = region.rect();
            let effect = region.input(input, Marks::default());
            (old, region.rect(), effect, region.dragging())
        };
        // R4 consumes Selected. R3 never publishes an output or closes
        // an otherwise valid selection when an output isn't connected.
        if effect == Effect::Close {
            self.close.set(true);
            return;
        }
        if !dragging {
            unsafe {
                let captured = GetCapture();
                if self.panes.iter().any(|p| p.window.0 == captured) {
                    let _ = ReleaseCapture();
                }
            }
        }
        if old == new {
            return;
        }
        for (pane, (_, src)) in self.panes.iter().zip(self.frozen.screens()) {
            let update =
                pane.frame
                    .borrow_mut()
                    .update(src, self.region.borrow().layout(), old, new);
            match update {
                Ok(Some(rect)) => unsafe {
                    if !InvalidateRect(Some(pane.window.0), Some(&rect), false).as_bool() {
                        self.error.set(Some(Notice::CaptureFailed));
                        return;
                    }
                },
                Ok(None) => (),
                Err(n) => {
                    self.error.set(Some(n));
                    return;
                }
            }
        }
    }

    fn key(&self, key: VIRTUAL_KEY, ctrl: bool, shift: bool) {
        let input = match key {
            VK_ESCAPE => Input::Escape,
            VK_RETURN => Input::Enter,
            VK_A if ctrl => {
                let Some(p) = cursor() else { return };
                Input::SelectAll(p)
            }
            _ if ctrl => return,
            _ => Input::Arrow {
                shift,
                direction: match key {
                    VK_LEFT => Direction::Left,
                    VK_RIGHT => Direction::Right,
                    VK_UP => Direction::Up,
                    VK_DOWN => Direction::Down,
                    _ => return,
                },
            },
        };
        self.input(input);
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        // https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-setforegroundwindow
        unsafe {
            let _ = WTSUnRegisterSessionNotification(self.primary);
            let foreground = GetForegroundWindow();
            if self.panes.iter().any(|p| p.window.0 == foreground)
                && IsWindow(Some(self.trigger)).as_bool()
            {
                let _ = SetForegroundWindow(self.trigger);
            }
        }
    }
}

fn cursor() -> Option<Point> {
    let mut p = POINT::default();
    unsafe { GetCursorPos(&mut p) }.ok()?;
    Some(Point { x: p.x, y: p.y })
}

fn shape(hit: Hit) -> PCWSTR {
    match hit {
        Hit::Outside => IDC_CROSS,
        Hit::Interior => IDC_SIZEALL,
        Hit::Left | Hit::Right => IDC_SIZEWE,
        Hit::Top | Hit::Bottom => IDC_SIZENS,
        Hit::TopLeft | Hit::BottomRight => IDC_SIZENWSE,
        Hit::TopRight | Hit::BottomLeft => IDC_SIZENESW,
    }
}

// https://learn.microsoft.com/windows/win32/inputdev/wm-mousemove
fn point(screen: DesktopRect, l: LPARAM) -> Point {
    screen.desktop(Point {
        x: l.0 as i16 as i32,
        y: (l.0 >> 16) as i16 as i32,
    })
}

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let Some(overlay) = ACTIVE.with_borrow(Weak::upgrade) else {
        return crate::session_message(h, m, w, l);
    };
    let Some(pane) = overlay.panes.iter().find(|p| p.window.0 == h) else {
        return crate::session_message(h, m, w, l);
    };
    let at = || point(pane.monitor.rect, l);
    match m {
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut ps);
            if dc.is_invalid() || !pane.frame.borrow().present(dc, ps.rcPaint) {
                overlay.error.set(Some(Notice::CaptureFailed));
            }
            let _ = EndPaint(h, &ps);
        }
        WM_SETCURSOR => {
            let hit = cursor().map_or(Hit::Outside, |p| overlay.region.borrow().hit(p));
            if let Ok(c) = LoadCursorW(None, shape(hit)) {
                SetCursor(Some(c));
            }
            return LRESULT(1);
        }
        // https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-setcapture
        WM_LBUTTONDOWN => {
            SetCapture(h);
            if GetCapture() == h {
                overlay.input(Input::Down(at()));
            }
        }
        WM_MOUSEMOVE if w.0 & MK_LBUTTON != 0 && GetCapture() == h => {
            overlay.input(Input::Move(at()))
        }
        WM_LBUTTONUP => overlay.input(Input::Up(at())),
        WM_LBUTTONDBLCLK => overlay.input(Input::DoubleClick(at())),
        WM_CANCELMODE | WM_CAPTURECHANGED => overlay.input(Input::CaptureLost),
        WM_KEYDOWN => overlay.key(
            VIRTUAL_KEY(w.0 as u16),
            GetKeyState(VK_CONTROL.0 as i32) < 0,
            GetKeyState(VK_SHIFT.0 as i32) < 0,
        ),
        WM_CLOSE => overlay.input(Input::Cancel),
        WM_WTSSESSION_CHANGE if w.0 as u32 == WTS_SESSION_LOCK => overlay.close.set(true),
        WM_DISPLAYCHANGE | WM_DPICHANGED | WM_SETTINGCHANGE => overlay.check_layout.set(true),
        #[cfg(feature = "shot-test-actions")]
        probe::QUERY | probe::KEY | probe::CHANGE => return probe::handle(&overlay, m, w, l),
        _ => return crate::session_message(h, m, w, l),
    }
    LRESULT(0)
}
