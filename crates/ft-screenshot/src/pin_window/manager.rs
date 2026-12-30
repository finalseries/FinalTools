//! The window that lists every pin, also the hidden ones and those that got
//! lost behind something. Like the pins it only records what the user wants;
//! the board acts on it after dispatch and hands back what there is now.
use super::{confirm, monitor_work_at_cursor, Class, Notice, Window};
use crate::{annotate_win::gdi_text, labels::keep, platform::draw_pixels};
use ft_common::{tr, trf, wtr};
use ft_screenshot::{
    annotate::GlyphMask,
    glass::{Canvas, Rect, Rgb, ACCENT, WHITE},
    pin::{render_viewport, PinImage},
};
use ft_shot_core::{
    pin::{Borders, Command, PinId, PinView, Viewport},
    region::DesktopRect,
};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, VecDeque},
    rc::Rc,
};
use windows::{
    core::{w, BOOL, PCWSTR},
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::{
            Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE},
            Gdi::*,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Controls::WM_MOUSELEAVE, HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::*,
            WindowsAndMessaging::*,
        },
    },
};

const CLASS: PCWSTR = w!("FinalTools.Screenshot.PinManager");
pub(super) const GROUND: Rgb = [24, 28, 38];
pub(super) const DANGER: Rgb = [196, 43, 48];

// Logical pixels.
const SIZE: (i32, i32) = (800, 560);
const LEAST: (i32, i32) = (740, 300);
const HEAD: i32 = 60;
const FOOT: i32 = 32;
const ROW: i32 = 88;
const SIDE: i32 = 16;
const THUMB: (i32, i32) = (112, 68);
const BUTTON: (i32, i32) = (54, 32);
const WIDE: i32 = 92;
const GAP: i32 = 6;
/// From the edge of a row to its text, and the room of the text.
const TEXT: (i32, i32) = (8 + THUMB.0 + 14, 170);
/// Between the buttons of a row and its edge.
const EDGE: i32 = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Event {
    Close,
    /// This pin, or every one.
    Hide(Option<PinId>, bool),
    CloseAll,
    /// Show it, in front of everything.
    Locate(PinId),
    Command(PinId, Command),
}

/// What can be pressed. Rows count from the top of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    ShowAll,
    HideAll,
    CloseAll,
    Row(usize),
    Act(usize, Act),
    Scroll,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Visible,
    Locate,
    Topmost,
    Copy,
    Save,
    Close,
}

const ACTS: [Act; 6] = [
    Act::Visible,
    Act::Locate,
    Act::Topmost,
    Act::Copy,
    Act::Save,
    Act::Close,
];

/// Where the thumb was taken, and where the list was then.
#[derive(Clone, Copy, Debug, Default)]
struct Grab {
    y: i32,
    scroll: i32,
}

/// Where everything is, in physical pixels of the client area.
#[derive(Clone, Copy, Debug)]
struct Layout {
    width: i32,
    height: i32,
    dpi: i32,
    rows: usize,
    scroll: i32,
}

fn rect(left: i32, top: i32, width: i32, height: i32) -> RECT {
    RECT {
        left,
        top,
        right: left + width,
        bottom: top + height,
    }
}

impl Layout {
    fn px(&self, n: i32) -> i32 {
        (n * self.dpi + 48) / 96
    }

    /// The part between head and foot, where the rows are.
    fn list(&self) -> RECT {
        let top = self.px(HEAD);
        rect(
            0,
            top,
            self.width,
            (self.height - top - self.px(FOOT)).max(0),
        )
    }

    fn page(&self) -> i32 {
        let r = self.list();
        r.bottom - r.top
    }

    /// Too narrow for the buttons of a pin beside its text: they lie below it.
    fn narrow(&self) -> bool {
        let buttons = ACTS.len() as i32 * (BUTTON.0 + GAP) - GAP;
        self.width < self.px(2 * SIDE + TEXT.0 + TEXT.1 + buttons + EDGE)
    }

    /// From one row to the next.
    fn step(&self) -> i32 {
        let below = if self.narrow() { BUTTON.1 + 2 * GAP } else { 0 };
        self.px(ROW + below)
    }

    /// The part of a row with the picture and the text.
    fn about(&self, i: usize) -> RECT {
        let row = self.row(i);
        RECT {
            bottom: row.top + self.px(ROW) - self.px(GAP),
            ..row
        }
    }

    fn longest(&self) -> i32 {
        (self.rows as i32 * self.step() - self.page()).max(0)
    }

    fn row(&self, i: usize) -> RECT {
        let top = self.px(HEAD) - self.scroll + i as i32 * self.step();
        let side = self.px(SIDE);
        rect(side, top, self.width - 2 * side, self.step() - self.px(GAP))
    }

    fn act(&self, i: usize, act: Act) -> RECT {
        let row = self.row(i);
        let (count, gap, edge) = (ACTS.len() as i32, self.px(GAP), self.px(EDGE));
        let room = row.right - row.left - 2 * edge - (count - 1) * gap;
        let (width, height) = (
            self.px(BUTTON.0).min(room / count).max(1),
            self.px(BUTTON.1),
        );
        let from_right = count - act as i32;
        let left = row.right - edge - from_right * width - (from_right - 1) * gap;
        let top = if self.narrow() {
            row.bottom - self.px(8) - height
        } else {
            (row.top + row.bottom - height) / 2
        };
        rect(left, top, width, height)
    }

    fn head(&self, target: Target) -> RECT {
        let from_right = match target {
            Target::ShowAll => 3,
            Target::HideAll => 2,
            _ => 1,
        };
        // Room is left for the number of pins.
        let room = (self.width - self.px(2 * SIDE + 2 * GAP + 90)) / 3;
        let (width, height) = (self.px(WIDE).min(room).max(1), self.px(BUTTON.1));
        let step = width + self.px(GAP);
        let left = self.width - self.px(SIDE) - from_right * step + self.px(GAP);
        rect(left, (self.px(HEAD) - height) / 2, width, height)
    }

    /// The thumb of the scroll bar. None if everything is in sight.
    fn thumb(&self) -> Option<RECT> {
        let (list, longest) = (self.list(), self.longest());
        (longest > 0).then(|| {
            let page = self.page();
            let height = (page * page / (page + longest)).max(self.px(28)).min(page);
            let top = list.top + (page - height) * self.scroll / longest;
            rect(self.width - self.px(9), top, self.px(5), height)
        })
    }

    fn on_thumb(&self, y: i32) -> bool {
        (self.thumb()).is_some_and(|thumb| (thumb.top..thumb.bottom).contains(&y))
    }

    /// How far the thumb can go.
    fn room(&self, thumb: RECT) -> i32 {
        (self.page() - (thumb.bottom - thumb.top)).max(1)
    }

    /// The thumb is taken here. Beside it, on the track, its middle comes here
    /// first.
    fn grab(&self, y: i32) -> Grab {
        let scroll = match self.thumb() {
            Some(thumb) if !self.on_thumb(y) => {
                let room = self.room(thumb);
                let half = (thumb.bottom - thumb.top) / 2;
                (y - self.list().top - half).clamp(0, room) * self.longest() / room
            }
            _ => self.scroll,
        };
        Grab { y, scroll }
    }

    /// Where the list is when the thumb, taken there, is dragged here.
    fn dragged(&self, y: i32, from: Grab) -> i32 {
        let Some(thumb) = self.thumb() else { return 0 };
        let (room, longest) = (self.room(thumb), self.longest());
        let by = y - from.y;
        // The ends of the track are the ends of the list, however the steps
        // between are rounded.
        match room * from.scroll / longest + by {
            _ if by == 0 => from.scroll,
            ..=0 => 0,
            top if top >= room => longest,
            _ => (from.scroll + by * longest / room).clamp(0, longest),
        }
    }

    /// The least scrolling that brings a whole row into sight.
    fn reach(&self, i: usize) -> i32 {
        let top = i as i32 * self.step();
        let least = (top + self.step() - self.page()).max(0);
        self.scroll.max(least).min(top)
    }

    fn at(&self, p: POINT) -> Option<Target> {
        let inside = |r: RECT| unsafe { PtInRect(&r, p) }.as_bool();
        let head = [Target::ShowAll, Target::HideAll, Target::CloseAll];
        if let Some(t) = head.into_iter().find(|t| inside(self.head(*t))) {
            return (self.rows > 0).then_some(t);
        }
        if !inside(self.list()) {
            return None;
        }
        if self.thumb().is_some() && p.x >= self.width - self.px(SIDE) {
            return Some(Target::Scroll);
        }
        let i = (0..self.rows).find(|&i| inside(self.row(i)))?;
        let act = ACTS.into_iter().find(|a| inside(self.act(i, *a)));
        Some(act.map_or(Target::Row(i), |act| Target::Act(i, act)))
    }
}

struct Row {
    view: PinView,
    image: PinImage,
}

/// Premultiplied pixels, their width, and the resolution they were made for.
type Thumb = (Vec<u8>, usize, i32);

struct State {
    frame: HWND,
    rows: RefCell<Vec<Row>>,
    thumbs: RefCell<HashMap<PinId, Thumb>>,
    texts: RefCell<HashMap<(String, u32), GlyphMask>>,
    copies: Cell<bool>,
    scroll: Cell<i32>,
    selected: Cell<usize>,
    hover: Cell<Option<Target>>,
    pressed: Cell<Option<Target>>,
    grab: Cell<Grab>,
    wheel: Cell<i32>,
    events: RefCell<VecDeque<Event>>,
}

pub(super) struct Manager {
    // Before the state it points to.
    window: Window,
    state: Rc<State>,
    trigger: u64,
}

impl Manager {
    /// Hidden until `raise`. Over the pins, which are over everything else.
    pub fn new(trigger: u64) -> Result<Self, Notice> {
        static REGISTERED: Class = Class::new();
        REGISTERED.register(CLASS, Some(proc))?;
        let work = monitor_work_at_cursor()?;
        let oom = |_| Notice::OutOfMemory;
        unsafe {
            let instance = GetModuleHandleW(None).map_err(oom)?;
            let h = CreateWindowExW(
                WS_EX_APPWINDOW | WS_EX_TOPMOST,
                CLASS,
                wtr!("贴图管理", "Manage Pins"),
                WS_OVERLAPPEDWINDOW,
                work.left.midpoint(work.right),
                work.top.midpoint(work.bottom),
                1,
                1,
                None,
                None,
                Some(instance.into()),
                None,
            )
            .map_err(oom)?;
            let window = Window(h);
            keep(h, || tr!("贴图管理", "Manage Pins").to_owned());
            crate::platform::set_icon(h);
            // Not on every Windows 10. The bar is light there.
            // https://learn.microsoft.com/en-us/windows/win32/api/dwmapi/ne-dwmapi-dwmwindowattribute
            let dark = BOOL::from(true);
            let _ = DwmSetWindowAttribute(
                h,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                std::ptr::from_ref(&dark).cast(),
                size_of::<BOOL>() as u32,
            );
            let dpi = GetDpiForWindow(h) as i32;
            let px = |n: i32| (n * dpi + 48) / 96;
            let (width, height) = (px(SIZE.0).min(work.width()), px(SIZE.1).min(work.height()));
            SetWindowPos(
                h,
                None,
                work.left + (work.width() - width) / 2,
                work.top + (work.height() - height) / 2,
                width,
                height,
                SWP_NOZORDER | SWP_NOACTIVATE,
            )
            .map_err(oom)?;
            let state = Rc::new(State {
                frame: h,
                rows: RefCell::default(),
                thumbs: RefCell::default(),
                texts: RefCell::default(),
                copies: Cell::new(false),
                scroll: Cell::new(0),
                selected: Cell::new(0),
                hover: Cell::new(None),
                pressed: Cell::new(None),
                grab: Cell::default(),
                wheel: Cell::new(0),
                events: RefCell::default(),
            });
            // SAFETY: UI thread only. The allocation outlives the window.
            let data = Rc::as_ptr(&state) as isize;
            SetWindowLongPtrW(h, GWLP_USERDATA, data);
            if GetWindowLongPtrW(h, GWLP_USERDATA) != data {
                return Err(Notice::OutOfMemory);
            }
            Ok(Self {
                window,
                state,
                trigger,
            })
        }
    }

    pub fn hwnd(&self) -> HWND {
        self.window.0
    }

    pub fn raise(&self) {
        unsafe {
            let show = if IsIconic(self.hwnd()).as_bool() {
                SW_RESTORE
            } else {
                SW_SHOW
            };
            let _ = ShowWindow(self.hwnd(), show);
            let _ = SetForegroundWindow(self.hwnd());
        }
    }

    /// Lets a pin that is not kept on top come over this window. It is on top
    /// again once it is active.
    pub fn yield_top(&self) {
        self.state.keep_on_top(false);
    }

    pub fn event(&self) -> Option<Event> {
        self.state.events.borrow_mut().pop_front()
    }

    /// The pins as they are now. Cheap if nothing has changed.
    pub fn follow<'a>(
        &self,
        views: Vec<PinView>,
        copies: bool,
        image: impl Fn(PinId) -> Option<&'a PinImage>,
    ) {
        let s = &self.state;
        let same = {
            let rows = s.rows.borrow();
            rows.iter().map(|r| &r.view).eq(&views) && s.copies.get() == copies
        };
        if same {
            return;
        }
        let row = |view: PinView| {
            let bgra = image(view.id)?.clone_bgra();
            let image = PinImage::from_arc(view.image_width, view.image_height, bgra).ok()?;
            Some(Row { view, image })
        };
        let rows: Vec<_> = views.into_iter().filter_map(row).collect();
        // Stay with the same pin. A closed one makes room for its neighbour.
        let old = s.rows.replace(rows);
        let rows = s.rows.borrow();
        let kept = old.get(s.selected.get()).map(|r| r.view.id);
        let at = rows.iter().position(|r| Some(r.view.id) == kept);
        let last = rows.len().saturating_sub(1);
        s.selected.set(at.unwrap_or(s.selected.get()).min(last));
        (s.thumbs.borrow_mut()).retain(|id, _| rows.iter().any(|r| r.view.id == *id));
        s.copies.set(copies);
        // What was pressed may be another row by now.
        if old.len() != rows.len() {
            s.pressed.set(None);
            s.hover.set(None);
        }
        drop(rows);
        s.scroll_to(s.scroll.get());
    }
}

impl Drop for Manager {
    fn drop(&mut self) {
        if unsafe { GetForegroundWindow() } == self.hwnd() {
            confirm::restore(self.trigger);
        }
    }
}

/// The buttons for all pins.
fn heads() -> [(Target, &'static str); 3] {
    [
        (Target::ShowAll, tr!("全部显示", "Show All")),
        (Target::HideAll, tr!("全部隐藏", "Hide All")),
        (Target::CloseAll, tr!("全部关闭", "Close All")),
    ]
}

fn label(act: Act, hidden: bool) -> &'static str {
    match act {
        Act::Visible if hidden => tr!("显示", "Show"),
        Act::Visible => tr!("隐藏", "Hide"),
        Act::Locate => tr!("定位", "Locate"),
        Act::Topmost => tr!("置顶", "On Top"),
        Act::Copy => tr!("复制", "Copy"),
        Act::Save => tr!("保存", "Save"),
        Act::Close => tr!("关闭", "Close"),
    }
}

impl State {
    fn layout(&self) -> Layout {
        let mut r = RECT::default();
        let dpi = unsafe {
            let _ = GetClientRect(self.frame, &mut r);
            GetDpiForWindow(self.frame)
        };
        Layout {
            width: r.right,
            height: r.bottom,
            dpi: dpi as i32,
            rows: self.rows.borrow().len(),
            scroll: self.scroll.get(),
        }
    }

    fn keep_on_top(&self, on: bool) {
        let after = if on { HWND_TOPMOST } else { HWND_NOTOPMOST };
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        unsafe {
            let _ = SetWindowPos(self.frame, Some(after), 0, 0, 0, 0, flags);
        }
    }

    fn repaint(&self) {
        unsafe {
            let _ = InvalidateRect(Some(self.frame), None, false);
        }
    }

    fn send(&self, event: Event) {
        self.events.borrow_mut().push_back(event);
    }

    fn scroll_to(&self, to: i32) {
        self.scroll.set(to.clamp(0, self.layout().longest()));
        self.repaint();
    }

    fn select(&self, i: usize) {
        self.selected.set(i);
        self.scroll_to(self.layout().reach(i));
    }

    fn view(&self, i: usize) -> Option<PinView> {
        self.rows.borrow().get(i).map(|r| r.view)
    }

    fn act(&self, i: usize, act: Act) {
        let Some(PinView {
            id, user_hidden, ..
        }) = self.view(i)
        else {
            return;
        };
        self.send(match act {
            Act::Visible => Event::Hide(Some(id), !user_hidden),
            Act::Locate => Event::Locate(id),
            Act::Topmost => Event::Command(id, Command::ToggleTopmost),
            Act::Copy => Event::Command(id, Command::Copy),
            Act::Save => Event::Command(id, Command::Save),
            Act::Close => Event::Command(id, Command::Close),
        });
    }

    fn press(&self, target: Target) {
        match target {
            Target::ShowAll => self.send(Event::Hide(None, false)),
            Target::HideAll => self.send(Event::Hide(None, true)),
            Target::CloseAll => self.send(Event::CloseAll),
            Target::Act(i, act) => self.act(i, act),
            Target::Row(_) | Target::Scroll => (),
        }
    }

    /// `repeat`: the key is held down. That walks the list, and does nothing to a pin: the one selected now is another.
    fn key(&self, vk: VIRTUAL_KEY, repeat: bool) -> bool {
        let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
        let (at, last) = (
            self.selected.get(),
            self.rows.borrow().len().saturating_sub(1),
        );
        let layout = self.layout();
        let page = (layout.page() / layout.step()).max(1) as usize;
        match vk {
            VK_ESCAPE => self.send(Event::Close),
            VK_UP => self.select(at.saturating_sub(1)),
            VK_DOWN => self.select((at + 1).min(last)),
            VK_PRIOR => self.select(at.saturating_sub(page)),
            VK_NEXT => self.select((at + page).min(last)),
            VK_HOME => self.select(0),
            VK_END => self.select(last),
            VK_RETURN | VK_SPACE | VK_DELETE | VK_T | VK_C | VK_S if repeat => (),
            VK_RETURN => self.act(at, Act::Locate),
            VK_SPACE => self.act(at, Act::Visible),
            VK_DELETE => self.act(at, Act::Close),
            VK_T if !ctrl => self.act(at, Act::Topmost),
            VK_C if ctrl => self.act(at, Act::Copy),
            VK_S if ctrl => self.act(at, Act::Save),
            _ => return false,
        }
        true
    }

    fn hover(&self, target: Option<Target>) {
        if self.hover.replace(target) != target {
            self.repaint();
        }
    }

    // https://learn.microsoft.com/en-us/windows/win32/gdi/using-the-wm-paint-message
    fn paint(&self) {
        let l = self.layout();
        unsafe {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(self.frame, &mut ps);
            if dc.is_invalid() {
                return;
            }
            if let Ok(pixels) = self.draw(&l) {
                draw_pixels(dc, l.width, l.height, &pixels);
            }
            let _ = EndPaint(self.frame, &ps);
        }
    }

    fn draw(&self, l: &Layout) -> Result<Vec<u8>, Notice> {
        let (width, height) = (l.width.max(0) as usize, l.height.max(0) as usize);
        let len = width * height * 4;
        let mut pixels = Vec::new();
        pixels
            .try_reserve_exact(len)
            .map_err(|_| Notice::OutOfMemory)?;
        let [r, g, b] = GROUND;
        pixels.extend([b, g, r, 255].iter().cycle().take(len));
        let canvas = Canvas::new(width, height, &mut pixels).ok_or(Notice::OutOfMemory)?;
        let mut brush = Brush {
            canvas,
            texts: &mut self.texts.borrow_mut(),
            scale: l.dpi as f32 / 96.,
        };
        let rows = self.rows.borrow();
        let list = l.list();
        for (i, row) in rows.iter().enumerate() {
            let at = l.row(i);
            if at.bottom > list.top && at.top < list.bottom {
                self.draw_row(&mut brush, l, i, row)?;
            }
        }
        if rows.is_empty() {
            let mut at = list;
            at.bottom -= l.px(28);
            brush.text(at, tr!("还没有贴图", "No Pins"), 17., true, 1., true)?;
            at.top += l.px(56);
            let hint = tr!(
                "截图后点工具栏上的图钉，贴图就会列在这里",
                "To pin a screenshot, click the pin in the toolbar after you take it"
            );
            brush.text(at, hint, 13., false, 0.75, true)?;
        }
        if let Some(thumb) = l.thumb() {
            let hot = [self.hover.get(), self.pressed.get()].contains(&Some(Target::Scroll));
            brush.fill(thumb, 3., WHITE, if hot { 0.55 } else { 0.3 });
        }

        // Over what has been scrolled below them.
        brush.fill(rect(0, 0, l.width, list.top), 0., GROUND, 1.);
        let foot = rect(0, list.bottom, l.width, l.height - list.bottom);
        brush.fill(foot, 0., GROUND, 1.);
        let hidden = rows.iter().filter(|r| r.view.user_hidden).count();
        let count = match (rows.len(), hidden) {
            (0, _) => tr!("贴图", "Pins").to_owned(),
            (n, hidden) if hidden == 0 || l.narrow() => {
                trf!(zh: ("{n} 张贴图"), en: ("{}", ft_common::lang::count(n, "pin", "pins")))
            }
            (n, hidden) => {
                trf!(zh: ("{n} 张贴图，{hidden} 张已隐藏"), en: ("{}, {hidden} hidden", ft_common::lang::count(n, "pin", "pins")))
            }
        };
        let title = rect(l.px(SIDE), 0, l.width, list.top);
        brush.text(title, &count, 16., true, 1., false)?;
        if !rows.is_empty() {
            for (target, text) in heads() {
                self.button(&mut brush, l.head(target), target, text, false)?;
            }
            let keys = tr!(
                "↑↓ 选择    Enter 定位    空格 显示或隐藏    T 置顶    Delete 关闭",
                "↑↓ Select    Enter Locate    Space Show or Hide    T Keep on Top    Delete Close"
            );
            let foot = RECT {
                left: l.px(SIDE),
                ..foot
            };
            brush.text(foot, keys, 12., false, 0.7, false)?;
        }
        Ok(pixels)
    }

    fn draw_row(&self, brush: &mut Brush, l: &Layout, i: usize, row: &Row) -> Result<(), Notice> {
        let (at, view) = (l.row(i), &row.view);
        let selected = self.selected.get() == i;
        let hot = matches!(self.hover.get(), Some(Target::Row(n) | Target::Act(n, _)) if n == i);
        brush.fill(at, 12., WHITE, if hot { 0.1 } else { 0.06 });
        if selected {
            brush.outline(at, 12., ACCENT);
        }
        let seen = if view.user_hidden { 0.4 } else { 1. };
        let (w, h) = (l.px(THUMB.0), l.px(THUMB.1));
        let mut thumbs = self.thumbs.borrow_mut();
        if thumbs.get(&view.id).is_none_or(|t| t.2 != l.dpi) {
            let (pixels, width) = shrink(&row.image, w, h)?;
            thumbs.insert(view.id, (pixels, width, l.dpi));
        }
        let (pixels, width, _) = &thumbs[&view.id];
        let height = pixels.len() / 4 / width;
        let left = at.left + l.px(8);
        let x = left + (w - *width as i32) / 2;
        let about = l.about(i);
        let y = (about.top + about.bottom - height as i32) / 2;
        brush.canvas.picture(x, y, *width, pixels, seen);

        let left = at.left + l.px(TEXT.0);
        let line = |top: i32, height: i32| {
            let top = at.top + l.px(top);
            rect(left, top, l.width, l.px(height))
        };
        let state = if view.user_hidden {
            tr!("（已隐藏）", " (hidden)")
        } else {
            ""
        };
        let title = trf!("贴图 {}{state}", "Pin {}{state}", view.id.0);
        brush.text(line(11, 22), &title, 15., true, 1., false)?;
        let size = trf!(
            "{} × {} 像素",
            "{} × {} pixels",
            view.image_width,
            view.image_height
        );
        brush.text(line(34, 18), &size, 12.5, false, 0.78, false)?;
        let percent = (view.scale * 100.).round();
        let look = trf!(
            "缩放 {percent}%  不透明度 {}%",
            "{percent}%  Opacity {}%",
            view.opacity_percent
        );
        brush.text(line(53, 18), &look, 12.5, false, 0.78, false)?;
        for act in ACTS {
            let on = act == Act::Topmost && view.topmost;
            let target = Target::Act(i, act);
            self.button(
                brush,
                l.act(i, act),
                target,
                label(act, view.user_hidden),
                on,
            )?;
        }
        Ok(())
    }

    fn button(
        &self,
        brush: &mut Brush,
        at: RECT,
        target: Target,
        text: &str,
        on: bool,
    ) -> Result<(), Notice> {
        let hot = self.hover.get() == Some(target);
        let down = hot && self.pressed.get() == Some(target);
        let closes = matches!(target, Target::CloseAll | Target::Act(_, Act::Close));
        let dead = matches!(target, Target::Act(_, Act::Copy)) && !self.copies.get();
        match () {
            () if dead => (),
            () if hot && closes => brush.fill(at, 9., DANGER, 1.),
            () if on => brush.fill(at, 9., ACCENT, 1.),
            () => brush.fill(at, 9., WHITE, if hot { 0.2 } else { 0.09 }),
        }
        if down {
            brush.fill(at, 9., [0; 3], 0.2);
        }
        brush.text(at, text, 13., false, if dead { 0.4 } else { 1. }, true)
    }
}

/// The whole picture within these limits. A small one keeps its size.
pub(super) fn shrink(
    image: &PinImage,
    width: i32,
    height: i32,
) -> Result<(Vec<u8>, usize), Notice> {
    let of = image.as_output_image();
    let (w, h) = (f64::from(of.width), f64::from(of.height));
    let scale = (f64::from(width) / w).min(f64::from(height) / h).min(1.);
    let to = |n: f64| ((n * scale).round() as i32).max(1);
    let all = DesktopRect {
        left: 0,
        top: 0,
        right: to(w),
        bottom: to(h),
    };
    let viewport = Viewport {
        outer: all,
        window: all,
        content: all,
        destination: Some(all),
        source: None,
        borders: Borders {
            left: false,
            top: false,
            right: false,
            bottom: false,
        },
    };
    let surface = render_viewport(image, &viewport)?;
    Ok((surface.bgra().to_vec(), all.right as usize))
}

pub(super) struct Brush<'a> {
    pub canvas: Canvas<'a>,
    pub texts: &'a mut HashMap<(String, u32), GlyphMask>,
    pub scale: f32,
}

fn float(r: RECT) -> Rect {
    Rect::new(
        r.left as f32,
        r.top as f32,
        (r.right - r.left) as f32,
        (r.bottom - r.top) as f32,
    )
}

impl Brush<'_> {
    pub fn fill(&mut self, r: RECT, radius: f32, color: Rgb, alpha: f32) {
        (self.canvas).fill(float(r), radius * self.scale, color, alpha);
    }

    pub fn outline(&mut self, r: RECT, radius: f32, color: Rgb) {
        let s = self.scale;
        self.canvas.outline(float(r), radius * s, 2. * s, color, 1.);
    }

    /// Between top and bottom, from the left or in the middle.
    pub fn text(
        &mut self,
        r: RECT,
        text: &str,
        size: f32,
        bold: bool,
        alpha: f32,
        middle: bool,
    ) -> Result<(), Notice> {
        let px = ((size * self.scale + 0.5) as u32).max(1);
        let key = (text.to_owned(), 2 * px + u32::from(bold));
        if !self.texts.contains_key(&key) {
            // Every size and every percentage that was shown adds one.
            if self.texts.len() >= 512 {
                self.texts.clear();
            }
            let mask = gdi_text::label(text, px, bold)?;
            self.texts.insert(key.clone(), mask);
        }
        let mask = &self.texts[&key];
        let x = if middle {
            (r.left + r.right - mask.width as i32) / 2
        } else {
            r.left
        };
        let y = (r.top + r.bottom - mask.height as i32) / 2;
        self.canvas.text(x, y, mask, WHITE, alpha);
        Ok(())
    }
}

fn point(l: LPARAM) -> POINT {
    POINT {
        x: l.0 as i16 as i32,
        y: (l.0 >> 16) as i16 as i32,
    }
}

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let Some(s) = (GetWindowLongPtrW(h, GWLP_USERDATA) as *const State).as_ref() else {
        return crate::session_message(h, m, w, l);
    };
    match m {
        WM_PAINT => s.paint(),
        WM_ERASEBKGND => return LRESULT(1),
        WM_SIZE => s.scroll_to(s.scroll.get()),
        WM_CLOSE => s.send(Event::Close),
        // https://learn.microsoft.com/en-us/windows/win32/inputdev/wm-activate
        WM_ACTIVATE => {
            if w.0 as u32 & 0xFFFF != WA_INACTIVE {
                s.keep_on_top(true);
            }
            return crate::session_message(h, m, w, l);
        }
        // Bit 30: the key was down before (https://learn.microsoft.com/en-us/windows/win32/inputdev/wm-keydown).
        WM_KEYDOWN if s.key(VIRTUAL_KEY(w.0 as u16), l.0 & 1 << 30 != 0) => (),
        WM_LBUTTONDOWN => {
            let at = point(l);
            let layout = s.layout();
            let target = layout.at(at);
            s.pressed.set(target);
            match target {
                Some(Target::Scroll) => {
                    let grab = layout.grab(at.y);
                    s.grab.set(grab);
                    // On the thumb itself nothing moves yet.
                    if grab.scroll != layout.scroll {
                        s.scroll_to(grab.scroll);
                    }
                }
                // Without scrolling: the button is let go where it was pressed.
                Some(Target::Row(i) | Target::Act(i, _)) => s.selected.set(i),
                _ => (),
            }
            if target.is_some() {
                SetCapture(h);
            }
            s.repaint();
        }
        WM_LBUTTONUP => {
            let pressed = s.pressed.take();
            let _ = ReleaseCapture();
            // Letting go elsewhere takes it back.
            if let Some(target) = pressed.filter(|_| s.layout().at(point(l)) == pressed) {
                s.press(target);
            }
            s.repaint();
        }
        WM_CAPTURECHANGED => s.pressed.set(None),
        WM_MOUSEMOVE => {
            let at = point(l);
            let layout = s.layout();
            if s.pressed.get() == Some(Target::Scroll) {
                s.scroll_to(layout.dragged(at.y, s.grab.get()));
            } else {
                s.hover(layout.at(at));
            }
            // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-trackmouseevent
            let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: h,
                dwHoverTime: 0,
            });
        }
        WM_MOUSELEAVE => s.hover(None),
        // https://learn.microsoft.com/en-us/windows/win32/inputdev/wm-mousewheel
        WM_MOUSEWHEEL => {
            let layout = s.layout();
            // Fine wheels send less than a full step at a time.
            let turned = s.wheel.get() + i32::from((w.0 >> 16) as i16) * layout.step();
            s.wheel.set(turned % WHEEL_DELTA as i32);
            s.scroll_to(layout.scroll - turned / WHEEL_DELTA as i32);
            let mut at = point(l);
            let _ = ScreenToClient(h, &mut at);
            s.hover(s.layout().at(at));
        }
        // https://learn.microsoft.com/en-us/windows/win32/api/winuser/ns-winuser-minmaxinfo
        WM_GETMINMAXINFO => {
            let dpi = GetDpiForWindow(h) as i32;
            let px = |n: i32| (n * dpi + 48) / 96;
            let limits = &mut *(l.0 as *mut MINMAXINFO);
            let (mut x, mut y) = (px(LEAST.0), px(LEAST.1));
            // A small screen at a high resolution: no larger than it is.
            let mut screen = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut screen)
                .as_bool()
            {
                let work = screen.rcWork;
                (x, y) = (x.min(work.right - work.left), y.min(work.bottom - work.top));
            }
            limits.ptMinTrackSize = POINT { x, y };
        }
        // https://learn.microsoft.com/en-us/windows/win32/hidpi/wm-dpichanged
        WM_DPICHANGED => {
            let r = &*(l.0 as *const RECT);
            let flags = SWP_NOZORDER | SWP_NOACTIVATE;
            let (width, height) = (r.right - r.left, r.bottom - r.top);
            let _ = SetWindowPos(h, None, r.left, r.top, width, height, flags);
        }
        _ => return crate::session_message(h, m, w, l),
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout(rows: usize, scroll: i32) -> Layout {
        Layout {
            width: 800,
            height: 560,
            dpi: 96,
            rows,
            scroll,
        }
    }

    fn middle(r: RECT) -> POINT {
        POINT {
            x: (r.left + r.right) / 2,
            y: (r.top + r.bottom) / 2,
        }
    }

    #[test]
    fn every_button_has_room_for_its_text() {
        // It makes fonts, which another test counts.
        let _guard = crate::pin_window::NATIVE_TEST
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        use ft_common::lang::{with, Lang};
        let room = |r: RECT, text: &str, dpi: i32| {
            let mask = gdi_text::label(text, (13 * dpi / 96) as u32, false).unwrap();
            assert!(mask.width as i32 + 4 <= r.right - r.left, "{text} at {dpi}");
        };
        for (lang, dpi) in [Lang::Zh, Lang::En]
            .into_iter()
            .flat_map(|l| [96, 120, 144, 192].map(|dpi| (l, dpi)))
        {
            let l = Layout {
                dpi,
                width: LEAST.0 * dpi / 96,
                height: LEAST.1 * dpi / 96,
                ..layout(1, 0)
            };
            with(lang, || {
                for hidden in [false, true] {
                    for act in ACTS {
                        room(l.act(0, act), label(act, hidden), dpi);
                    }
                }
                for (target, text) in heads() {
                    room(l.head(target), text, dpi);
                }
            });
        }
    }

    #[test]
    fn every_button_is_found_where_it_is_painted() {
        for dpi in [96, 144, 192] {
            let l = Layout {
                dpi,
                width: 800 * dpi / 96,
                height: 560 * dpi / 96,
                ..layout(3, 0)
            };
            for t in [Target::ShowAll, Target::HideAll, Target::CloseAll] {
                assert_eq!(l.at(middle(l.head(t))), Some(t));
            }
            for i in 0..3 {
                for act in ACTS {
                    let r = l.act(i, act);
                    assert_eq!(l.at(middle(r)), Some(Target::Act(i, act)));
                    // Clear of the text, also in the smallest window.
                    let text = l.px(SIDE + TEXT.0 + TEXT.1);
                    assert!(r.left - (l.width - l.px(LEAST.0 - 16)) >= text);
                }
                let r = l.row(i);
                let at = POINT {
                    x: r.left + 1,
                    y: r.top + 1,
                };
                assert_eq!(l.at(at), Some(Target::Row(i)));
            }
        }
        // Without pins there is nothing to press.
        let l = layout(0, 0);
        assert_eq!(l.at(middle(l.head(Target::ShowAll))), None);
    }

    /// An upright screen of 1080 pixels at 200 and 300 percent: nothing lies on anything else.
    #[test]
    fn a_narrow_window_has_the_buttons_below_the_text() {
        for (dpi, width) in [(192, 1064), (288, 1056)] {
            let l = Layout {
                dpi,
                width,
                height: 1800,
                ..layout(3, 0)
            };
            assert!(l.narrow() && !layout(3, 0).narrow());
            for i in 0..3 {
                let (row, about) = (l.row(i), l.about(i));
                assert!(row.bottom < l.row(i + 1).top);
                let mut left = row.left;
                for act in ACTS {
                    let r = l.act(i, act);
                    assert!(r.left > left && r.right < row.right);
                    assert!(r.top >= about.bottom && r.bottom < row.bottom);
                    assert_eq!(l.at(middle(r)), Some(Target::Act(i, act)));
                    left = r.right;
                }
            }
            let mut left = l.px(SIDE + 80);
            for t in [Target::ShowAll, Target::HideAll, Target::CloseAll] {
                let r = l.head(t);
                assert!(r.left > left && r.right - r.left >= l.px(56));
                assert_eq!(l.at(middle(r)), Some(t));
                left = r.right;
            }
        }
    }

    #[test]
    fn a_long_list_scrolls_no_further_than_its_ends() {
        let l = layout(20, 0);
        assert_eq!(layout(3, 0).longest(), 0);
        assert!(layout(3, 0).thumb().is_none());
        assert_eq!(l.longest(), 20 * ROW - l.page());
        let top = l.grab(l.thumb().unwrap().top);
        assert_eq!(
            (l.dragged(-99, top), l.dragged(9999, top)),
            (0, l.longest())
        );
        // Wherever the thumb is taken, nothing moves until the pointer does.
        for scroll in [0, 137, 700, l.longest()] {
            let l = layout(20, scroll);
            let thumb = l.thumb().unwrap();
            for y in [thumb.top, thumb.top + 5, thumb.bottom - 1] {
                let from = l.grab(y);
                assert_eq!((from.scroll, l.dragged(y, from)), (scroll, scroll));
                // The thumb goes with the pointer, there and back.
                let moved = layout(20, l.dragged(y + 40, from));
                let by = moved.thumb().unwrap().top - thumb.top;
                let room = l.list().bottom - thumb.bottom;
                assert!((by - room.min(40)).abs() <= 1, "{by}");
                assert_eq!(moved.dragged(y, from), scroll);
                // Just to the ends of the track.
                let (up, down) = (thumb.top - l.list().top, room);
                if up > 0 {
                    assert_eq!(l.dragged(y - up, from), 0);
                }
                if down > 0 {
                    assert_eq!(l.dragged(y + down, from), l.longest());
                }
            }
        }
        // Beside it, on the track, its middle comes to the pointer.
        let y = l.list().top + 300;
        let thumb = layout(20, l.grab(y).scroll).thumb().unwrap();
        assert!(((thumb.top + thumb.bottom) / 2 - y).abs() <= 1);
        // Only as far as is needed for the row to be whole.
        assert_eq!(l.reach(2), 0);
        assert_eq!(l.reach(19), l.longest());
        assert_eq!(layout(20, 500).reach(1), ROW);
        // What is scrolled below the head cannot be pressed there.
        let l = layout(20, 20);
        let r = l.row(0);
        let at = POINT {
            x: r.left + 1,
            y: r.top + 1,
        };
        assert_eq!(l.at(at), None);
    }

    #[test]
    fn a_picture_is_shown_whole_and_not_blown_up() {
        let image = |w: u32, h: u32| {
            PinImage::from_vec(w, h, [9, 8, 7, 255].repeat((w * h) as usize)).unwrap()
        };
        for ((w, h), expected) in [
            ((400, 100), (100, 25)),
            ((100, 400), (13, 50)),
            ((30, 20), (30, 20)),
            ((4000, 1), (100, 1)),
        ] {
            let (pixels, width) = shrink(&image(w, h), 100, 50).unwrap();
            assert_eq!((width, pixels.len() / 4 / width), expected);
            assert_eq!(pixels[..4], [9, 8, 7, 255]);
        }
    }
}
