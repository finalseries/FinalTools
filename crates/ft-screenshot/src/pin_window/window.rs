use super::{menu, surface::present, Notice, Window};
use ft_screenshot::pin::{render_viewport, PinImage, BORDER_PX};
use ft_shot_core::{
    pin::{
        menu_items, Command, DisplayLayout, MenuOptions, PinId, PinInput, PinView, Viewport,
        WheelMode,
    },
    region::{Direction, Point},
};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};
use windows::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
        Graphics::Gdi::ClientToScreen,
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};

const CLASS: PCWSTR = w!("FinalTools.Screenshot.PinWindow");
type Input = PinInput<'static>;

struct State {
    view: Cell<PinView>,
    viewport: Cell<Viewport>,
    drag: Cell<Option<Point>>,
    locked: Cell<bool>,
    options: Cell<MenuOptions<'static>>,
    sink: Box<dyn Fn(PinId, Input)>,
}

impl State {
    fn send(&self, input: Input) {
        (self.sink)(self.view.get().id, input)
    }
}

// A popup runs a nested message loop. Clone the state and release the
// registry borrow before any callback or Win32 call that can reenter us.
thread_local! {
    static WINDOWS: RefCell<HashMap<usize, Rc<State>>> = RefCell::new(HashMap::new());
}

pub struct PinWindow {
    window: Window,
    state: Rc<State>,
    image: PinImage,
}

fn viewport(view: PinView, layout: &DisplayLayout) -> Result<Viewport, Notice> {
    view.viewport(layout.bounds(), BORDER_PX)
        .ok_or(Notice::OutOfMemory)
}

#[cfg(test)]
thread_local! {
    pub(super) static FAIL_UPLOAD: Cell<bool> = const { Cell::new(false) };
}

fn upload(hwnd: HWND, image: &PinImage, view: PinView, v: &Viewport) -> Result<(), Notice> {
    #[cfg(test)]
    if FAIL_UPLOAD.replace(false) {
        return Err(Notice::OutOfMemory);
    }
    let surface = render_viewport(image, v)?;
    present(
        hwnd,
        &surface,
        POINT {
            x: v.window.left,
            y: v.window.top,
        },
        view.source_constant_alpha(),
    )
}

impl PinWindow {
    /// Callbacks should enqueue work for the board, including close commands.
    pub fn new(
        image: PinImage,
        view: PinView,
        layout: &DisplayLayout,
        sink: impl Fn(PinId, PinInput<'static>) + 'static,
    ) -> Result<Self, Notice> {
        let original = image.as_output_image();
        if (original.width, original.height) != (view.image_width, view.image_height) {
            return Err(Notice::OutOfMemory);
        }
        let v = viewport(view, layout)?;
        static REGISTERED: super::Class = super::Class::new();
        REGISTERED.register(CLASS, Some(proc))?;
        let window = Window::new(
            CLASS,
            if view.topmost {
                WS_EX_TOPMOST
            } else {
                WINDOW_EX_STYLE::default()
            },
        )?;
        upload(window.0, &image, view, &v)?;
        let state = Rc::new(State {
            view: Cell::new(view),
            viewport: Cell::new(v),
            drag: Cell::new(None),
            locked: Cell::new(false),
            options: Cell::default(),
            sink: Box::new(sink),
        });
        let hwnd = window.0;
        WINDOWS.with_borrow_mut(|windows| {
            windows.try_reserve(1).map_err(|_| Notice::OutOfMemory)?;
            windows.insert(hwnd.0 as usize, state.clone());
            Ok::<_, Notice>(())
        })?;
        let pin = Self {
            window,
            state,
            image,
        };
        if view.visible() {
            pin.show()?
        }
        Ok(pin)
    }

    pub fn hwnd(&self) -> HWND {
        self.window.0
    }
    pub fn image(&self) -> &PinImage {
        &self.image
    }
    pub fn set_menu_options(&self, options: MenuOptions<'static>) {
        self.state.options.set(options)
    }
    pub fn show(&self) -> Result<(), Notice> {
        self.window.show(self.state.view.get().topmost)
    }

    // A temporary hide preserves Z order. Raising the restored windows as
    // for TogglePins would cover a new pin created over the same selection.
    // https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-setwindowpos
    pub(super) fn restore_after_capture(&self) -> Result<(), Notice> {
        unsafe {
            SetWindowPos(
                self.hwnd(),
                None,
                0,
                0,
                0,
                0,
                SWP_SHOWWINDOW | SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOMOVE | SWP_NOSIZE,
            )
        }
        .map_err(|_| Notice::OutOfMemory)
    }

    pub fn hide(&self) {
        self.end_drag();
        self.window.hide()
    }

    /// Works while this process is in the foreground.
    pub fn activate(&self) {
        unsafe {
            let _ = SetForegroundWindow(self.hwnd());
        }
    }

    fn end_drag(&self) {
        self.state.drag.set(None);
        unsafe {
            if GetCapture() == self.hwnd() {
                let _ = ReleaseCapture();
            }
        }
    }

    pub(super) fn lock_input(&self, locked: bool) {
        self.state.locked.set(locked);
        if locked {
            self.end_drag();
        }
    }

    pub(super) fn menu_options(&self) -> MenuOptions<'static> {
        self.state.options.get()
    }

    /// Apply one P1 update. Visibility is managed separately by show/hide.
    pub fn update(&self, view: PinView, layout: &DisplayLayout) -> Result<(), Notice> {
        let old = self.state.view.get();
        if (old.id, old.image_width, old.image_height)
            != (view.id, view.image_width, view.image_height)
        {
            return Err(Notice::OutOfMemory);
        }
        let before = self.state.viewport.get();
        let v = viewport(view, layout)?;
        let hwnd = self.hwnd();
        if old.opacity_percent != view.opacity_percent || (before != v && !translation(&before, &v))
        {
            // Always resubmit the source DC for alpha changes.
            upload(hwnd, &self.image, view, &v)?;
        } else if before.window != v.window {
            unsafe {
                SetWindowPos(
                    hwnd,
                    None,
                    v.window.left,
                    v.window.top,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSIZE,
                )
            }
            .map_err(|_| Notice::OutOfMemory)?;
        }
        if old.topmost != view.topmost {
            let z = if view.topmost {
                HWND_TOPMOST
            } else {
                HWND_NOTOPMOST
            };
            unsafe {
                SetWindowPos(
                    hwnd,
                    Some(z),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
                )
            }
            .map_err(|_| Notice::OutOfMemory)?;
        }
        self.state.view.set(view);
        self.state.viewport.set(v);
        Ok(())
    }
}

fn translation(a: &Viewport, b: &Viewport) -> bool {
    let shape = |v: &Viewport| {
        (
            v.window.width(),
            v.window.height(),
            v.content.width(),
            v.content.height(),
            v.content.left - v.window.left,
            v.content.top - v.window.top,
        )
    };
    a.window == a.outer && b.window == b.outer && shape(a) == shape(b)
}

// https://learn.microsoft.com/windows/win32/inputdev/wm-mousewheel
fn point(l: LPARAM) -> Point {
    Point {
        x: l.0 as i16 as i32,
        y: (l.0 >> 16) as i16 as i32,
    }
}
fn screen(h: HWND, l: LPARAM) -> Option<POINT> {
    let Point { x, y } = point(l);
    let mut p = POINT { x, y };
    unsafe { ClientToScreen(h, &mut p) }.as_bool().then_some(p)
}

fn wheel(w: WPARAM, l: LPARAM) -> Input {
    const MK_CONTROL: usize = 0x0008;
    Input::Wheel {
        cursor: point(l),
        delta: (w.0 >> 16) as i16 as i32,
        mode: if w.0 & MK_CONTROL != 0 {
            WheelMode::Opacity
        } else {
            WheelMode::Zoom
        },
    }
}

fn key(vk: VIRTUAL_KEY, ctrl: bool, options: MenuOptions<'static>) -> Option<Input> {
    let command = match (ctrl, vk) {
        (false, VK_LEFT) => return Some(Input::Arrow(Direction::Left)),
        (false, VK_RIGHT) => return Some(Input::Arrow(Direction::Right)),
        (false, VK_UP) => return Some(Input::Arrow(Direction::Up)),
        (false, VK_DOWN) => return Some(Input::Arrow(Direction::Down)),
        (false, VK_ESCAPE) => Command::Close,
        (true, VK_0 | VK_NUMPAD0) => Command::ResetZoom,
        (true, VK_C) => Command::Copy,
        (true, VK_S) => Command::Save,
        _ => return None,
    };
    options
        .enabled(command)
        .then_some(Input::Command(command, options))
}

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        // PMv2 desktop coordinates stay physical at 100% zoom.
        WM_DPICHANGED => return LRESULT(0),
        WM_NCDESTROY => {
            WINDOWS.with_borrow_mut(|map| map.remove(&(h.0 as usize)));
        }
        _ => {}
    }
    let Some(state) = WINDOWS.with_borrow(|map| map.get(&(h.0 as usize)).cloned()) else {
        return unsafe { DefWindowProcW(h, m, w, l) };
    };
    if state.locked.get()
        && matches!(
            m,
            WM_LBUTTONDOWN
                | WM_RBUTTONDOWN
                | WM_RBUTTONUP
                | WM_CONTEXTMENU
                | WM_MOUSEWHEEL
                | WM_KEYDOWN
                | WM_CLOSE
        )
    {
        return LRESULT(0);
    }
    let options = state.options.get();
    // https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-setcapture
    // https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-setforegroundwindow
    unsafe {
        match m {
            WM_LBUTTONDOWN | WM_RBUTTONDOWN => {
                let _ = SetForegroundWindow(h);
                if m == WM_LBUTTONDOWN {
                    if let Some(p) = screen(h, l) {
                        let c = state.viewport.get().content;
                        SetCapture(h);
                        if GetCapture() == h {
                            state.drag.set(Some(Point {
                                x: p.x.saturating_sub(c.left),
                                y: p.y.saturating_sub(c.top),
                            }));
                        }
                    }
                }
                state.send(Input::Raise);
            }
            WM_MOUSEMOVE => {
                if let Some(offset) = state.drag.get() {
                    if let Some(p) = screen(h, l) {
                        state.send(Input::DragTo(Point {
                            x: p.x.saturating_sub(offset.x),
                            y: p.y.saturating_sub(offset.y),
                        }));
                    }
                }
            }
            WM_CAPTURECHANGED => state.drag.set(None),
            WM_LBUTTONUP | WM_CANCELMODE => {
                state.drag.set(None);
                if GetCapture() == h {
                    let _ = ReleaseCapture();
                }
                if m == WM_CANCELMODE {
                    return DefWindowProcW(h, m, w, l);
                }
            }
            WM_MOUSEWHEEL => state.send(wheel(w, l)),
            WM_KEYDOWN => {
                if GetFocus() == h {
                    if let Some(input) = key(
                        VIRTUAL_KEY(w.0 as u16),
                        GetKeyState(VK_CONTROL.0 as i32) < 0,
                        options,
                    ) {
                        state.send(input);
                    }
                }
            }
            WM_RBUTTONUP | WM_CONTEXTMENU => {
                let pt = if m == WM_RBUTTONUP {
                    screen(h, l)
                } else if l.0 == -1 {
                    screen(h, LPARAM(0))
                } else {
                    let Point { x, y } = point(l);
                    Some(POINT { x, y })
                };
                if let Some(pt) = pt {
                    let items = menu_items(state.view.get().topmost, options);
                    if let Ok(Some(cmd)) = menu::track(h, pt, &items) {
                        state.send(Input::Command(cmd, state.options.get()));
                    }
                }
            }
            WM_CLOSE => state.send(Input::Command(Command::Close, options)),
            _ => return DefWindowProcW(h, m, w, l),
        }
    }
    LRESULT(0)
}

#[cfg(test)]
#[test]
fn signed_input_and_keyboard_availability() {
    let l = LPARAM(0xfffe_fffd_u32 as isize);
    assert!(matches!(
        wheel(WPARAM(0xff88_0008), l),
        Input::Wheel {
            delta: -120,
            cursor: Point { x: -3, y: -2 },
            mode: WheelMode::Opacity
        }
    ));
    assert!(matches!(
        wheel(WPARAM(120 << 16), l),
        Input::Wheel {
            mode: WheelMode::Zoom,
            ..
        }
    ));
    let opts = MenuOptions::default();
    assert!(key(VK_C, true, opts).is_none());
    assert!(key(VK_ESCAPE, true, opts).is_none());
    for vk in [VK_0, VK_NUMPAD0] {
        assert!(matches!(
            key(vk, true, opts),
            Some(Input::Command(Command::ResetZoom, _))
        ));
    }
    assert!(matches!(
        key(VK_S, true, opts),
        Some(Input::Command(Command::Save, _))
    ));
    assert!(matches!(
        key(VK_LEFT, false, opts),
        Some(Input::Arrow(Direction::Left))
    ));
}
