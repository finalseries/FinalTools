//! The popup menus of the screenshot tool, in the look of its windows. Windows
//! shows and runs them; the lines, and the frame around them, are drawn here.
//! In a high contrast theme they stay as Windows draws them.
use crate::{
    platform::draw_pixels,
    result_window::message_font,
    theme::{colour, Theme, DARK},
};
use ft_screenshot::glass::{icon, Canvas, Icon, Rect, Rgb, WHITE};
use ft_shot_core::notice::Notice;
use std::{cell::RefCell, pin::Pin};
use windows::{
    core::{Owned, BOOL, PCWSTR, PWSTR},
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::{Dwm::*, Gdi::*},
        System::Threading::GetCurrentThreadId,
        UI::{
            Accessibility::{MSAAMENUINFO, MSAA_MENU_SIG},
            Controls::{DRAWITEMSTRUCT, MEASUREITEMSTRUCT, ODS_NOACCEL, ODS_SELECTED, ODT_MENU},
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
};

/// One line of a menu. In a label an ampersand marks the key that chooses it,
/// and a tab goes before the keys that do the same without the menu.
pub enum Item<T> {
    Line,
    /// Nothing to choose, only to read.
    Note(String),
    Choice {
        label: String,
        act: T,
        checked: bool,
        enabled: bool,
    },
    Sub(String, Vec<Self>),
}

/// In logical units: beside a text, above and below it, and a line at least.
const SIDE: i32 = 14;
const ABOVE: i32 = 7;
const HIGH: i32 = 32;
const LINE: i32 = 9;
const WIDE: i32 = 150;
/// Before the texts when one of them is checked, and after one that opens more.
const MARK: i32 = 24;
/// Between a text and its keys.
const GAP: i32 = 28;
const BORDER: Rgb = [58, 65, 82];
/// What can not be chosen.
const DIM: Rgb = [112, 119, 134];

/// What Windows keeps of a line. What a screen reader is told comes first.
// https://learn.microsoft.com/en-us/windows/win32/api/oleacc/ns-oleacc-msaamenuinfo
#[repr(C)]
struct Row {
    said: MSAAMENUINFO,
    /// Ends with a zero.
    text: Vec<u16>,
    /// With its ampersands.
    label: Vec<u16>,
    keys: Vec<u16>,
    /// What chooses it: the letter that is marked, or else its first one.
    letter: (Option<char>, bool),
    enabled: bool,
    checked: bool,
    more: bool,
    /// It is only there between two parts.
    line: bool,
    /// There is room for marks in this menu.
    marks: bool,
}

/// Without the marks, and the letter that has one.
fn plain(label: &str) -> (String, Option<char>) {
    let (mut text, mut letter) = (String::new(), None);
    let mut chars = label.chars();
    while let Some(c) = chars.next() {
        let c = match c {
            '&' => match chars.next() {
                Some('&') => '&',
                Some(c) => {
                    letter = Some(c);
                    c
                }
                None => break,
            },
            c => c,
        };
        text.push(c);
    }
    (text, letter)
}

fn lower(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

impl Row {
    fn new(text: &str, flags: MENU_ITEM_FLAGS, marks: bool) -> Pin<Box<Self>> {
        let (label, keys) = text.split_once('\t').unwrap_or((text, ""));
        let (said, letter) = plain(label);
        let mut row = Box::new(Self {
            said: MSAAMENUINFO::default(),
            text: said.encode_utf16().chain([0]).collect(),
            label: label.encode_utf16().collect(),
            keys: keys.encode_utf16().collect(),
            letter: (letter.or(said.chars().next()).map(lower), letter.is_some()),
            enabled: flags.0 & MF_GRAYED.0 == 0,
            checked: flags.0 & MF_CHECKED.0 != 0,
            more: flags.0 & MF_POPUP.0 != 0,
            line: flags.0 & MF_SEPARATOR.0 != 0,
            marks,
        });
        row.said = MSAAMENUINFO {
            dwMSAASignature: MSAA_MENU_SIG as u32,
            cchWText: row.text.len() as u32 - 1,
            pszWText: PWSTR(row.text.as_mut_ptr()),
        };
        row.into()
    }
}

struct Popup(HMENU);

impl Drop for Popup {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyMenu(self.0);
        }
    }
}

struct Look<'a> {
    /// Of the menu, and of what opens from it.
    rows: &'a [Pin<Box<Row>>],
    font: Owned<HFONT>,
    ground: Owned<HBRUSH>,
    dpi: i32,
}

/// The commands count from one, in the order of `acts`.
struct Menu<T> {
    /// Before the rows it points to.
    popup: Popup,
    acts: Vec<T>,
    rows: Vec<Pin<Box<Row>>>,
}

impl<T> Menu<T> {
    /// Windows draws the menu if it is `native`.
    fn new(items: Vec<Item<T>>, native: bool) -> Result<Self, Notice> {
        let popup = Popup(unsafe { CreatePopupMenu() }.map_err(|_| Notice::OutOfMemory)?);
        let (acts, rows) = (Vec::new(), Vec::new());
        let mut menu = Self { popup, acts, rows };
        menu.fill(menu.popup.0, items, native)?;
        Ok(menu)
    }

    fn fill(&mut self, menu: HMENU, items: Vec<Item<T>>, native: bool) -> Result<(), Notice> {
        let oom = |_| Notice::OutOfMemory;
        let marks = (items.iter()).any(|i| matches!(i, Item::Choice { checked: true, .. }));
        for item in items {
            let (mut flags, mut id) = (MENU_ITEM_FLAGS(0), 0);
            let mut below = None;
            let label = match item {
                Item::Line => {
                    flags |= MF_SEPARATOR;
                    String::new()
                }
                Item::Note(label) => {
                    flags |= MF_GRAYED;
                    label
                }
                Item::Choice {
                    label,
                    act,
                    checked,
                    enabled,
                } => {
                    self.acts.push(act);
                    id = self.acts.len();
                    if checked {
                        flags |= MF_CHECKED;
                    }
                    if !enabled {
                        flags |= MF_GRAYED;
                    }
                    label
                }
                Item::Sub(label, items) => {
                    let sub = Popup(unsafe { CreatePopupMenu() }.map_err(oom)?);
                    self.fill(sub.0, items, native)?;
                    flags |= MF_POPUP;
                    id = sub.0 .0 as usize;
                    below = Some(sub);
                    label
                }
            };
            let text: Vec<u16>;
            let data = if native {
                text = label.encode_utf16().chain([0]).collect();
                text.as_ptr()
            } else {
                let row = Row::new(&label, flags, marks);
                let at = std::ptr::from_ref(&*row).cast();
                self.rows.push(row);
                flags |= MF_OWNERDRAW;
                at
            };
            // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-appendmenuw
            unsafe { AppendMenuW(menu, flags, id, PCWSTR(data)) }.map_err(oom)?;
            // From here on it goes with the menu that it hangs on.
            std::mem::forget(below);
        }
        Ok(())
    }
}

/// Shows a menu and waits for what is chosen.
// https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-trackpopupmenuex
pub fn track<T>(
    owner: HWND,
    at: POINT,
    flags: TRACK_POPUP_MENU_FLAGS,
    items: Vec<Item<T>>,
) -> Result<Option<T>, Notice> {
    let native = Theme::now().plain;
    let menu = Menu::new(items, native)?;
    let flags = (flags | TPM_RETURNCMD).0;
    let show = || unsafe { TrackPopupMenuEx(menu.popup.0, flags, at.x, at.y, owner, None).0 };
    let chosen = if native {
        show()
    } else {
        let look = Look::new(at, &menu.rows)?;
        unsafe {
            let info = MENUINFO {
                cbSize: size_of::<MENUINFO>() as u32,
                fMask: MIM_BACKGROUND | MIM_APPLYTOSUBMENUS,
                hbrBack: *look.ground,
                ..Default::default()
            };
            let _ = SetMenuInfo(menu.popup.0, &info);
            let data = std::ptr::from_ref(&look) as usize;
            if !SetWindowSubclass(owner, Some(owner_proc), SUBCLASS, data).as_bool() {
                return Err(Notice::OutOfMemory);
            }
        }
        let frames = Frames;
        let chosen = show();
        drop(frames);
        // The owner may have gone with the menu open.
        let _ = unsafe { RemoveWindowSubclass(owner, Some(owner_proc), SUBCLASS) };
        chosen
    };
    let chosen = usize::try_from(chosen).ok().and_then(|n| n.checked_sub(1));
    Ok(chosen.and_then(|n| menu.acts.into_iter().nth(n)))
}

impl<'a> Look<'a> {
    fn new(at: POINT, rows: &'a [Pin<Box<Row>>]) -> Result<Self, Notice> {
        unsafe {
            let (mut dpi, mut same) = (96, 96);
            let monitor = MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST);
            let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut same);
            let ground = CreateSolidBrush(colour(DARK.ground));
            if ground.is_invalid() {
                return Err(Notice::OutOfMemory);
            }
            Ok(Self {
                rows,
                ground: Owned::new(ground),
                font: message_font(dpi)?,
                dpi: dpi as i32,
            })
        }
    }

    fn px(&self, n: i32) -> i32 {
        (n * self.dpi + 48) / 96
    }

    /// None for a line of another menu: what that one keeps is not ours.
    fn row(&self, data: usize) -> Option<&Row> {
        let mut rows = self.rows.iter().map(|r| &**r);
        rows.find(|r| std::ptr::from_ref(*r).addr() == data)
    }

    fn size(&self, row: &Row) -> (i32, i32) {
        if row.line {
            return (0, self.px(LINE));
        }
        let (width, height) = self.extent(&row.label);
        let mut wide = width + self.px(2 * SIDE);
        if !row.keys.is_empty() {
            wide += self.px(GAP) + self.extent(&row.keys).0;
        }
        if row.marks {
            wide += self.px(MARK);
        }
        if row.more {
            wide += self.px(MARK);
        }
        (
            wide.max(self.px(WIDE)),
            (height + self.px(2 * ABOVE)).max(self.px(HIGH)),
        )
    }

    fn extent(&self, text: &[u16]) -> (i32, i32) {
        let (mut text, mut r) = (text.to_vec(), RECT::default());
        unsafe {
            let dc = GetDC(None);
            let old = SelectObject(dc, (*self.font).into());
            DrawTextW(dc, &mut text, &mut r, DT_SINGLELINE | DT_CALCRECT);
            SelectObject(dc, old);
            ReleaseDC(None, dc);
        }
        (r.right, r.bottom)
    }

    fn draw(&self, d: &DRAWITEMSTRUCT, row: &Row) {
        let all = d.rcItem;
        let (width, height) = (all.right - all.left, all.bottom - all.top);
        let chosen = d.itemState.0 & ODS_SELECTED.0 != 0;
        let [r, g, b] = DARK.ground;
        let mut pixels = [b, g, r, 255].repeat((width.max(0) * height.max(0)) as usize);
        let Some(mut canvas) = Canvas::new(width as usize, height as usize, &mut pixels) else {
            return;
        };
        let (wide, high) = (width as f32, height as f32);
        let px = |n: i32| self.px(n) as f32;
        let ink = if row.enabled { DARK.text } else { DIM };
        if row.line {
            let line = Rect::new(px(SIDE), (high / 2.).floor(), wide - px(2 * SIDE), px(1));
            canvas.fill(line, 0., BORDER, 1.);
        } else {
            if chosen && row.enabled {
                let shape = Rect::new(px(4), px(1), wide - px(8), high - px(2));
                canvas.fill(shape, px(6), WHITE, 0.12);
            }
            let mark = |x: f32| Rect::new(x, (high - px(16)) / 2., px(16), px(16));
            if row.checked {
                icon(&mut canvas, Icon::Check, mark(px(SIDE - 2)), ink, 1.);
            }
            if row.more {
                let at = mark(wide - px(SIDE) - px(14));
                icon(&mut canvas, Icon::More, at, DARK.quiet, 1.);
            }
        }
        unsafe {
            let saved = SaveDC(d.hDC);
            let _ = OffsetViewportOrgEx(d.hDC, all.left, all.top, None);
            draw_pixels(d.hDC, width, height, &pixels);
            if !row.line {
                SelectObject(d.hDC, (*self.font).into());
                SetBkMode(d.hDC, TRANSPARENT);
                let before = if row.marks { SIDE + MARK } else { SIDE };
                let mut at = RECT {
                    left: self.px(before),
                    top: 0,
                    right: width - self.px(SIDE),
                    bottom: height,
                };
                let flags = DT_SINGLELINE | DT_VCENTER;
                // Windows says when the letters are to be marked.
                let hidden = if d.itemState.0 & ODS_NOACCEL.0 != 0 {
                    DT_HIDEPREFIX
                } else {
                    DRAW_TEXT_FORMAT(0)
                };
                SetTextColor(d.hDC, colour(ink));
                DrawTextW(d.hDC, &mut row.label.clone(), &mut at, flags | hidden);
                if !row.keys.is_empty() {
                    SetTextColor(d.hDC, colour(if row.enabled { DARK.quiet } else { DIM }));
                    let flags = flags | DT_RIGHT | DT_NOPREFIX;
                    DrawTextW(d.hDC, &mut row.keys.clone(), &mut at, flags);
                }
            }
            let _ = RestoreDC(d.hDC, saved);
            // Windows would draw an arrow of its own over this.
            ExcludeClipRect(d.hDC, all.left, all.top, all.right, all.bottom);
        }
    }
}

/// The line of a menu that a letter chooses, and whether it is done at once:
/// else the next one with this letter is only gone to.
fn find(rows: &[Option<&Row>], now: Option<usize>, letter: char) -> Option<(usize, bool)> {
    let of = |marked: bool| {
        let fits = move |r: &Row| r.enabled && r.letter == (Some(lower(letter)), marked);
        (rows.iter().enumerate()).filter_map(move |(i, r)| r.filter(|r| fits(r)).map(|_| i))
    };
    let marked: Vec<usize> = of(true).collect();
    let found = if marked.is_empty() {
        of(false).collect()
    } else {
        marked
    };
    let next = found.iter().find(|&&i| now.is_none_or(|now| i > now));
    let first = next.or(found.first())?;
    Some((*first, found.len() == 1))
}

/// Of the menu on which a letter was pressed.
// https://learn.microsoft.com/en-us/windows/win32/menurc/wm-menuchar
unsafe fn letter(look: &Look, menu: HMENU, letter: char) -> Option<LRESULT> {
    let count = GetMenuItemCount(Some(menu)).max(0) as u32;
    let rows: Vec<Option<&Row>> = (0..count)
        .map(|i| {
            let mut info = MENUITEMINFOW {
                cbSize: size_of::<MENUITEMINFOW>() as u32,
                fMask: MIIM_DATA,
                ..Default::default()
            };
            GetMenuItemInfoW(menu, i, true, &mut info).ok()?;
            look.row(info.dwItemData)
        })
        .collect();
    let now = (0..count).find(|&i| {
        let state = GetMenuState(menu, i, MF_BYPOSITION);
        state != u32::MAX && state & MF_HILITE.0 != 0
    });
    let (at, done) = find(&rows, now.map(|i| i as usize), letter)?;
    let what = if done { MNC_EXECUTE } else { MNC_SELECT };
    Some(LRESULT((what << 16) as isize | at as isize))
}

const SUBCLASS: usize = 0x4d65_6e75;

/// On the window that the menu belongs to, while it is open.
// https://learn.microsoft.com/en-us/windows/win32/controls/wm-drawitem
// https://learn.microsoft.com/en-us/windows/win32/controls/wm-measureitem
unsafe extern "system" fn owner_proc(
    h: HWND,
    m: u32,
    w: WPARAM,
    l: LPARAM,
    _id: usize,
    look: usize,
) -> LRESULT {
    // SAFETY: the look, and the rows of its menu, outlive the subclass.
    let look = &*(look as *const Look);
    match m {
        WM_INITMENUPOPUP => measure_again(HMENU(w.0 as *mut _)),
        WM_MEASUREITEM => {
            let item = &mut *(l.0 as *mut MEASUREITEMSTRUCT);
            let row = look.row(item.itemData);
            if let Some(row) = row.filter(|_| item.CtlType == ODT_MENU) {
                // The window of this menu is there by now, and not seen yet.
                Frames::find();
                let (width, height) = look.size(row);
                // Windows adds the room of a check mark by itself.
                let mark = GetSystemMetrics(SM_CXMENUCHECK);
                item.itemWidth = (width - mark).max(0) as u32;
                item.itemHeight = height as u32;
                return LRESULT(1);
            }
        }
        WM_DRAWITEM => {
            let item = &*(l.0 as *const DRAWITEMSTRUCT);
            let row = look.row(item.itemData);
            if let Some(row) = row.filter(|_| item.CtlType == ODT_MENU) {
                Frames::find();
                look.draw(item, row);
                return LRESULT(1);
            }
        }
        WM_MENUCHAR => {
            let pressed = char::from_u32(w.0 as u32 & 0xffff);
            if let Some(found) = pressed.and_then(|c| letter(look, HMENU(l.0 as *mut _), c)) {
                return found;
            }
        }
        WM_NCDESTROY => {
            let _ = RemoveWindowSubclass(h, Some(owner_proc), SUBCLASS);
        }
        _ => (),
    }
    DefSubclassProc(h, m, w, l)
}

/// Windows asks for the sizes in a menu only the first time that it opens, and
/// each time it opens in a new window. A line that is changed, even to what it
/// was, makes it ask again.
unsafe fn measure_again(menu: HMENU) {
    let mut info = MENUITEMINFOW {
        cbSize: size_of::<MENUITEMINFOW>() as u32,
        fMask: MIIM_BITMAP,
        ..Default::default()
    };
    if GetMenuItemInfoW(menu, 0, true, &mut info).is_ok() {
        let _ = SetMenuItemInfoW(menu, 0, true, &info);
    }
}

/// The window of an open menu. Windows makes it and draws a light edge around
/// the lines; here it gets round corners and the ground of the menu.
struct Frame(HWND);

thread_local! {
    /// Of the menu that is open, and of what opens from it.
    static FRAMES: RefCell<Vec<Frame>> = const { RefCell::new(Vec::new()) };
}

#[cfg(test)]
thread_local! {
    /// Of each frame, whether the window was seen without it.
    static LATE: RefCell<Vec<bool>> = const { RefCell::new(Vec::new()) };
}

/// While a menu is open, each window of it gets its frame before it is seen.
/// Around one that gets round corners later stays a square shadow.
struct Frames;

impl Frames {
    fn find() {
        unsafe extern "system" fn open(h: HWND, _: LPARAM) -> BOOL {
            Frames::add(h);
            true.into()
        }
        unsafe {
            let _ = EnumThreadWindows(GetCurrentThreadId(), Some(open), LPARAM(0));
        }
    }

    fn add(h: HWND) {
        let mut name = [0; 16];
        let len = unsafe { GetClassNameW(h, &mut name) } as usize;
        // The system's class of every popup menu.
        let menu = String::from_utf16_lossy(&name[..len]) == "#32768";
        if menu && !FRAMES.with_borrow(|all| all.iter().any(|f| f.0 == h)) {
            let frame = Frame::new(h);
            FRAMES.with_borrow_mut(|all| all.extend(frame));
        }
    }

    /// Windows made away with it. The next one may have the same handle.
    fn forget(h: HWND) {
        let gone = FRAMES.with_borrow_mut(|all| {
            let at = all.iter().position(|f| f.0 == h)?;
            Some(all.swap_remove(at))
        });
        drop(gone);
    }
}

impl Drop for Frames {
    fn drop(&mut self) {
        drop(FRAMES.take());
    }
}

/// Whether this Windows took it.
fn set<T>(h: HWND, what: DWMWINDOWATTRIBUTE, value: &T) -> bool {
    let size = size_of::<T>() as u32;
    unsafe { DwmSetWindowAttribute(h, what, std::ptr::from_ref(value).cast(), size) }.is_ok()
}

impl Frame {
    /// Before Windows 11 it has no round corners, and the border is drawn here.
    fn new(h: HWND) -> Option<Self> {
        #[cfg(test)]
        LATE.with_borrow_mut(|all| all.push(unsafe { IsWindowVisible(h) }.as_bool()));
        set(h, DWMWA_WINDOW_CORNER_PREFERENCE, &DWMWCP_ROUND);
        let border = !set(h, DWMWA_BORDER_COLOR, &colour(BORDER).0);
        unsafe {
            if !SetWindowSubclass(h, Some(frame_proc), SUBCLASS, border as usize).as_bool() {
                return None;
            }
            // For one that is seen already: its edge came before its first line.
            SendMessageW(h, WM_NCPAINT, Some(WPARAM(1)), None);
        }
        Some(Self(h))
    }
}

impl Drop for Frame {
    /// Windows may use it again, for another menu.
    fn drop(&mut self) {
        unsafe {
            if !IsWindow(Some(self.0)).as_bool() {
                return;
            }
            let _ = RemoveWindowSubclass(self.0, Some(frame_proc), SUBCLASS);
        }
        set(self.0, DWMWA_WINDOW_CORNER_PREFERENCE, &DWMWCP_DEFAULT);
        set(self.0, DWMWA_BORDER_COLOR, &DWMWA_COLOR_DEFAULT);
    }
}

unsafe extern "system" fn frame_proc(
    h: HWND,
    m: u32,
    w: WPARAM,
    l: LPARAM,
    _id: usize,
    border: usize,
) -> LRESULT {
    let done = DefSubclassProc(h, m, w, l);
    match m {
        WM_NCPAINT => {
            let dc = GetWindowDC(Some(h));
            edge(h, dc, border != 0);
            ReleaseDC(Some(h), dc);
        }
        // While it fades in.
        WM_PRINT => edge(h, HDC(w.0 as *mut _), border != 0),
        WM_NCDESTROY => {
            let _ = RemoveWindowSubclass(h, Some(frame_proc), SUBCLASS);
            Frames::forget(h);
        }
        _ => (),
    }
    done
}

/// All around the lines, on a device context of the whole window.
unsafe fn edge(h: HWND, dc: HDC, border: bool) {
    let (mut all, mut lines, mut corner) = (RECT::default(), RECT::default(), POINT::default());
    if dc.is_invalid()
        || GetWindowRect(h, &mut all).is_err()
        || GetClientRect(h, &mut lines).is_err()
        || !ClientToScreen(h, &mut corner).as_bool()
    {
        return;
    }
    let (x, y) = (corner.x - all.left, corner.y - all.top);
    let window = RECT {
        left: 0,
        top: 0,
        right: all.right - all.left,
        bottom: all.bottom - all.top,
    };
    let saved = SaveDC(dc);
    ExcludeClipRect(dc, x, y, x + lines.right, y + lines.bottom);
    DARK.fill(dc, &window, DARK.ground);
    if border {
        SetDCBrushColor(dc, colour(BORDER));
        FrameRect(dc, &window, HBRUSH(GetStockObject(DC_BRUSH).0));
    }
    let _ = RestoreDC(dc, saved);
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::{
        core::{w, HSTRING},
        Win32::{
            System::StationsAndDesktops::{
                CreateDesktopW, SetThreadDesktop, DESKTOP_CONTROL_FLAGS, HDESK,
            },
            UI::Input::KeyboardAndMouse::*,
        },
    };

    fn item(label: &str, act: u8) -> Item<u8> {
        Item::Choice {
            label: label.into(),
            act,
            checked: act == 2,
            enabled: act != 3,
        }
    }

    fn items() -> Vec<Item<u8>> {
        vec![
            item("A && &B\tCtrl+B", 1),
            item("Checked", 2),
            Item::Line,
            item("Off", 3),
            Item::Sub("More".into(), vec![item("Copy", 4), item("Cut", 5)]),
            Item::Note("Note".into()),
        ]
    }

    #[test]
    fn the_keys_of_a_menu_still_work() {
        let menu = Menu::new(items(), false).unwrap();
        let of = |label: &str| {
            let row = |r: &&Pin<Box<Row>>| String::from_utf16_lossy(&r.text).starts_with(label);
            menu.rows.iter().find(row).map(|r| &**r)
        };
        let first = of("A & B").unwrap();
        // A screen reader is told neither the mark nor the keys.
        assert_eq!(unsafe { first.said.pszWText.to_string() }.unwrap(), "A & B");
        assert_eq!(first.said.cchWText, 5);
        assert_eq!(String::from_utf16_lossy(&first.keys), "Ctrl+B");
        let (copy, cut) = (of("Copy"), of("Cut"));
        let rows = [Some(first), None, of("Off"), copy, cut, of("Note")];
        assert_eq!(find(&rows, None, 'B'), Some((0, true)));
        // Not by its first letter: another one is marked.
        assert_eq!(find(&rows, None, 'a'), None);
        assert_eq!(find(&rows, None, 'o'), None);
        assert_eq!(find(&rows, None, 'n'), None);
        // Two of them: one after the other, and around.
        assert_eq!(find(&rows, None, 'c'), Some((3, false)));
        assert_eq!(find(&rows, Some(3), 'c'), Some((4, false)));
        assert_eq!(find(&rows, Some(4), 'c'), Some((3, false)));
    }

    #[test]
    fn a_menu_has_the_same_lines_who_ever_draws_it() {
        for native in [false, true] {
            let menu = Menu::new(items(), native).unwrap();
            let h = menu.popup.0;
            let state = |i| unsafe { GetMenuState(h, i, MF_BYPOSITION) };
            assert_eq!(menu.acts, [1, 2, 3, 4, 5]);
            assert_eq!(menu.rows.len(), if native { 0 } else { 8 });
            unsafe {
                assert_eq!(GetMenuItemCount(Some(h)), 6);
                assert_eq!([0, 1, 3].map(|i| GetMenuItemID(h, i)), [1, 2, 3]);
                let sub = GetSubMenu(h, 4);
                assert_eq!([0, 1].map(|i| GetMenuItemID(sub, i)), [4, 5]);
            }
            assert_eq!(state(0) & (MF_GRAYED | MF_CHECKED).0, 0);
            assert_ne!(state(1) & MF_CHECKED.0, 0);
            assert_ne!(state(2) & MF_SEPARATOR.0, 0);
            assert_ne!(state(3) & MF_GRAYED.0, 0);
            assert_ne!(state(5) & MF_GRAYED.0, 0);
        }
    }

    /// What another menu keeps of its lines may be anything.
    #[test]
    fn only_its_own_lines_are_taken_for_lines_of_the_menu() {
        let menu = Menu::new(items(), false).unwrap();
        let look = Look::new(POINT::default(), &menu.rows).unwrap();
        for row in &menu.rows {
            let at = std::ptr::from_ref(&**row);
            assert!(look.row(at.addr()).is_some_and(|r| std::ptr::eq(r, at)));
            assert!(look.row(at.addr() + 1).is_none());
        }
        assert!(look.row(0).is_none() && look.row(7).is_none());
    }

    #[test]
    fn only_the_windows_of_menus_get_a_frame_and_only_while_one_is_open() {
        let make = |class| unsafe {
            let (none, at) = (WINDOW_EX_STYLE(0), (0, 0, 40, 40));
            CreateWindowExW(
                none, class, None, WS_POPUP, at.0, at.1, at.2, at.3, None, None, None, None,
            )
            .unwrap()
        };
        let framed = |h| FRAMES.with_borrow(|all| all.iter().any(|f| f.0 == h));
        let frames = Frames;
        let all = [w!("#32768"), w!("#32768"), w!("STATIC")].map(make);
        Frames::find();
        assert_eq!(all.map(framed), [true, true, false]);
        unsafe { DestroyWindow(all[0]) }.unwrap();
        assert_eq!(all.map(framed), [false, true, false]);
        drop(frames);
        assert!(FRAMES.with_borrow(Vec::is_empty));
        for h in &all[1..] {
            unsafe { DestroyWindow(*h) }.unwrap();
        }
    }

    thread_local! {
        /// What is pressed next, the last one first.
        static KEYS: RefCell<Vec<VIRTUAL_KEY>> = const { RefCell::new(Vec::new()) };
    }

    /// Presses a key each time that an open menu waits for one.
    unsafe extern "system" fn press(
        h: HWND,
        m: u32,
        w: WPARAM,
        l: LPARAM,
        _id: usize,
        _: usize,
    ) -> LRESULT {
        if m == WM_ENTERIDLE {
            if let Some(key) = KEYS.with_borrow_mut(Vec::pop) {
                let _ = PostMessageW(Some(h), WM_KEYDOWN, WPARAM(key.0 as usize), LPARAM(0));
            }
        }
        DefSubclassProc(h, m, w, l)
    }

    /// Round corners that come later leave the square shadow of Windows. Shown
    /// on a desktop of its own, where nobody sees it.
    #[test]
    fn a_menu_has_its_frame_before_it_is_seen() {
        if Theme::now().plain {
            return;
        }
        let name = HSTRING::from(format!("ft-menu-{}", std::process::id()));
        let all = 0x1000_0000; // GENERIC_ALL
        let flags = DESKTOP_CONTROL_FLAGS(0);
        // Closed once the thread that is on it has ended.
        let desktop =
            unsafe { Owned::new(CreateDesktopW(&name, None, None, flags, all, None).unwrap()) };
        let at = desktop.0.addr();
        let shown = std::thread::spawn(move || unsafe {
            SetThreadDesktop(HDESK(at as *mut _)).unwrap();
            let owner = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                None,
                WS_POPUP,
                0,
                0,
                10,
                10,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            assert!(SetWindowSubclass(owner, Some(press), 1, 0).as_bool());
            // To the last line that can be chosen, twice into what it opens, and away.
            let keys = [
                VK_UP, VK_UP, VK_RIGHT, VK_LEFT, VK_RIGHT, VK_LEFT, VK_ESCAPE,
            ];
            KEYS.set(keys.into_iter().rev().collect());
            let chosen = track(owner, POINT { x: 50, y: 50 }, TPM_LEFTALIGN, items());
            assert!(matches!(chosen, Ok(None)) && KEYS.with_borrow(Vec::is_empty));
            assert!(FRAMES.with_borrow(Vec::is_empty));
            DestroyWindow(owner).unwrap();
            LATE.take()
        });
        let late = shown.join();
        drop(desktop);
        let late = late.unwrap();
        assert_eq!(late, [false; 3], "the menu, and what it opens, twice");
    }

    /// Dark all over, and what can not be chosen is not lit.
    #[test]
    fn a_line_is_drawn_in_our_colours() {
        let menu = Menu::new(items(), false).unwrap();
        let look = Look::new(POINT::default(), &menu.rows).unwrap();
        let (width, height) = (look.px(200), look.px(HIGH));
        let drawn = |row: &Row, state| unsafe {
            let screen = GetDC(None);
            let dc = CreateCompatibleDC(Some(screen));
            let picture = Owned::new(CreateCompatibleBitmap(screen, width, 2 * height));
            let old = SelectObject(dc, (*picture).into());
            let d = DRAWITEMSTRUCT {
                CtlType: ODT_MENU,
                itemState: state,
                hDC: dc,
                rcItem: RECT {
                    left: 0,
                    top: height,
                    right: width,
                    bottom: 2 * height,
                },
                ..Default::default()
            };
            look.draw(&d, row);
            // What comes after it does not reach the line.
            let all = RECT {
                right: width,
                bottom: 2 * height,
                ..Default::default()
            };
            DARK.fill(dc, &all, [255, 0, 0]);
            SelectClipRgn(dc, None);
            let of = |x, y| GetPixel(dc, x, y).0;
            let seen = [
                of(width / 2, height / 2),
                of(0, height),
                of(width - look.px(20), height + look.px(4)),
            ];
            SelectObject(dc, old);
            let _ = DeleteDC(dc);
            ReleaseDC(None, screen);
            seen
        };
        let (ground, red) = (colour(DARK.ground).0, 255);
        let none = Default::default();
        assert_eq!(drawn(&menu.rows[2], none), [red, ground, ground]);
        assert_eq!(drawn(&menu.rows[0], none), [red, ground, ground]);
        let [_, corner, lit] = drawn(&menu.rows[0], ODS_SELECTED);
        assert_eq!(corner, ground);
        assert_ne!(lit, ground);
        assert_eq!(drawn(&menu.rows[3], ODS_SELECTED), [red, ground, ground]);
    }
}
