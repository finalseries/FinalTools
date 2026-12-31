//! The clipboard history window (02-clipboard): the search box with the four filter chips, the list of history
//! items, the preview pane to its right, and the status line.
//!
//! Like the input window, it draws what its host says and decides nothing: each frame asks the host for the
//! [`Scene`], and what the person does is told to the host as a [`HistoryEvent`]. The host owns the session and the
//! history, places the native window, and shows and hides it; the window is made hidden once and kept for the life
//! of the program. Only the preview's scroll position lives here: it starts at the top for every text the host
//! hands over.

use ft_common::lang::Text;
use ft_common::trf;
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use ft_clip_core::session::layout::{CHIP_DIP, INPUT_ROW_DIP, LIST_DIP, MAX_ROWS, ROW_DIP, STATUS_DIP, THUMB_BOX_DIP, WIDTH_DIP};
use ft_clip_core::session::{Key, Mods};
use gpui::{
    canvas, div, img, list, point, prelude::*, px, size, AnyElement, App, AsyncApp, Bounds, Context, DispatchPhase, Entity, FontWeight,
    Focusable, HighlightStyle, Hsla, ImageSource, KeyDownEvent, ListAlignment, ListState, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, RenderImage, ScrollEvent, SharedString, StyledText, Subscription, TextRun, Window, WindowBounds, WindowControlArea, WindowHandle,
    WindowKind, WindowOptions,
};
use image::{Frame, RgbaImage};
use unicode_segmentation::UnicodeSegmentation;

pub use crate::input_window::Marked;
use crate::glass::{self, Backdrop, Glassy};
use crate::listing::{self, Extent, Pointer, Wheel};
use crate::picture::Picture;
use crate::scenery::{self, Around};
use crate::text_field::{TextField, TextFieldEvent};
use crate::theme::{Theme, UI_FONT};

/// The preview pane's margin, and the height of its line of source, time and size, in logical units. The host
/// sizes a preview picture by them.
pub const PREVIEW_MARGIN: f32 = 8.0;
pub const PREVIEW_INFO: f32 = 36.0;
/// How far the preview's card starts under the input row's line, and how much further in than a picture its text is:
/// clear of the card's round corners.
const CARD_TOP: f32 = 6.0;
const CARD_TEXT: f32 = 8.0;
/// The space left and right of the search box, the list's texts and the status line.
const MARGIN: f32 = 16.0;
/// A row: where its type mark and its texts start, and the gap after a thumbnail.
const KIND_LEFT: f32 = 14.0;
const ROW_TEXT_LEFT: f32 = 52.0;
const THUMB_GAP: f32 = 8.0;
/// The search box: its height and font, as the input window's.
const FIELD_HEIGHT: f32 = 32.0;
const FIELD_FONT: f32 = 18.0;
/// What the empty search box says.
const PLACEHOLDER: Text = Text::new("搜索剪贴板历史", "Search clipboard history");
/// The space between two key hints of the status line, and between the line's text and the first of them.
const HINT_GAP: f32 = 14.0;
const NAME_FONT: f32 = 14.0;
const SMALL_FONT: f32 = 12.0;
/// The preview's text: its font and the height of one of its lines.
const BODY_FONT: f32 = 13.0;
const BODY_LINE: f32 = 19.0;
/// How far above and below the pane the preview's lines are laid out ahead of a scroll.
const PREVIEW_AHEAD: f32 = 400.0;
/// A tab in the preview takes this many spaces (the text system gives a tab no width of its own).
const TAB: &str = "    ";

impl Picture {
    /// From straight-alpha BGRA rows, top row first: what the clipboard history keeps of a picture (a row's
    /// thumbnail, the preview scaled to the pane), and what GPUI draws. `None` when the bytes are not
    /// `width` x `height` pixels.
    pub fn from_straight_bgra(width: u32, height: u32, pixels: &[u8]) -> Option<Picture> {
        if width == 0 || height == 0 || pixels.len() != width as usize * height as usize * 4 {
            return None;
        }
        let buffer = RgbaImage::from_raw(width, height, pixels.to_vec())?;
        Some(Picture(Arc::new(RenderImage::new(vec![Frame::new(buffer)]))))
    }
}

/// One visible row of the list (REQ-259 to REQ-262).
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// The host's name for the item: a press on the row tells it back, whatever the host's list has become since
    /// the row was drawn.
    pub id: u64,
    pub selected: bool,
    /// The type mark.
    pub kind: &'static str,
    /// The summary, or the piece the search matched, with the matched characters (REQ-260, REQ-270).
    pub text: Marked,
    /// An image row's thumbnail and the size, in logical units, it is drawn at (REQ-261).
    pub thumb: Option<(Picture, f32, f32)>,
    /// Source application and time of last use.
    pub detail: String,
    pub pinned: bool,
    /// The first row of the normal zone after pinned rows: a rule above it (REQ-259).
    pub rule_above: bool,
}

/// A text for the preview pane, as lines: `pieces` are byte ranges of `body`, each drawn as a paragraph of its own.
/// `token` changes when the text does: the pane then starts over at the first line.
#[derive(Clone, Debug, PartialEq)]
pub struct Lines {
    pub token: u64,
    pub body: Arc<str>,
    pub pieces: Arc<[Range<usize>]>,
}

/// What the preview pane holds (REQ-263).
#[derive(Clone, Debug, PartialEq)]
pub enum PreviewBody {
    /// A text or a list of paths; the wheel scrolls it.
    Lines(Lines),
    /// A picture, drawn at this size in logical units.
    Picture(Picture, f32, f32),
    /// The preview is being read.
    Waiting,
    Unavailable(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Preview {
    /// Source, time and size.
    pub info: String,
    pub body: PreviewBody,
}

/// Everything one frame draws around the search box.
#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    /// 全部, 文本, 图片, 文件, and whether each is the filter in effect (REQ-269).
    pub chips: Vec<(&'static str, bool)>,
    pub rows: Vec<Row>,
    /// Which rows of the whole list `rows` are.
    pub extent: Extent,
    /// What the list area says when it has no row (REQ-256, REQ-271).
    pub empty: Option<String>,
    /// `None` on a work area narrower than the window: the list takes the width (WIN-203).
    pub preview: Option<Preview>,
    pub status: String,
    /// The keys that act on the list now, each with what it does, at the right end of the status line. The ones that do
    /// not fit are left out from the last on.
    pub hints: Vec<(&'static str, &'static str)>,
}

impl Default for Scene {
    fn default() -> Scene {
        Scene { chips: Vec::new(), rows: Vec::new(), extent: Extent::default(), empty: None, preview: Some(Preview { info: String::new(), body: PreviewBody::Waiting }), status: String::new(), hints: Vec::new() }
    }
}

/// What the person did. Points are physical pixels from the window's top left; `row` is the [`Row::id`] of the row
/// drawn under the point when it happened, which is what the person pressed on (REQ-258, REQ-276, REQ-278).
#[derive(Clone, Debug, PartialEq)]
pub enum HistoryEvent {
    /// The committed text of the search box changed by the person's hand.
    TextChanged(String),
    /// A key the window acts on instead of the search box (REQ-253, REQ-269, REQ-274 to REQ-277). `composing` is set
    /// while an input method holds uncommitted text: the key is then the input method's too (REQ-272).
    Key { key: Key, mods: Mods, composing: bool },
    /// Alt+F4, which the host takes as it sees fit; the window is never closed by it.
    CloseKey,
    LeftDown { x: i32, y: i32, row: Option<u64>, double: bool },
    LeftUp { x: i32, y: i32, row: Option<u64> },
    RightUp { x: i32, y: i32, row: Option<u64> },
    /// The wheel turned anywhere but over the preview, which scrolls itself: the list is to move this many rows, down
    /// when above 0. Told only while there are rows that do not show.
    Scrolled(i32),
}

/// The other side of the window: the session, the history and the system services.
pub trait HistoryHost {
    /// What to draw now, for a client area of this many physical pixels at this scale.
    fn scene(&self, width_px: i32, height_px: i32, scale: f32) -> Scene;
    /// Called from inside GPUI's handling of an input message: the host must not show, hide, move, size or
    /// activate a window before it returns (queue the event and act on it from its own message).
    fn event(&self, event: HistoryEvent);
}

/// What the host and the window both see, without either borrowing GPUI's state.
#[derive(Default)]
struct Shared {
    /// The committed text, as the window last had it.
    text: RefCell<String>,
    composing: Cell<bool>,
    /// A text the host wants in the box.
    pending_text: RefCell<Option<String>>,
    /// The system rounds the native window's corners.
    rounded: Cell<bool>,
    pointer: Pointer,
    wheel: Wheel,
}

impl Shared {
    /// The window comes up now: nothing of how the pointer and the wheel were left counts in this showing.
    fn comes_up(&self) {
        self.pointer.comes_up();
        self.wheel.comes_up();
    }
}

pub struct HistoryWindow {
    host: Rc<dyn HistoryHost>,
    shared: Rc<Shared>,
    field: Entity<TextField>,
    /// The preview's text now shown: its token and where it is scrolled to.
    lines: Option<(u64, ListState)>,
    backdrop: Backdrop,
    _field_changes: Subscription,
}

/// The host's hold on the window. Main thread only.
#[derive(Clone)]
pub struct HistoryHandle {
    shared: Rc<Shared>,
    window: WindowHandle<HistoryWindow>,
    cx: AsyncApp,
    hwnd: isize,
}

impl HistoryHandle {
    /// The native window, for the host's placing, showing and hiding.
    pub fn hwnd(&self) -> isize {
        self.hwnd
    }

    /// The committed text of the search box.
    pub fn text(&self) -> String {
        self.shared.text.borrow().clone()
    }

    /// An input method holds uncommitted text in the box (REQ-272).
    pub fn composing(&self) -> bool {
        self.shared.composing.get()
    }

    /// Puts `text` in the box, caret at its end; no [`HistoryEvent::TextChanged`] comes back for it.
    pub fn set_text(&self, text: &str) {
        *self.shared.text.borrow_mut() = text.to_string();
        *self.shared.pending_text.borrow_mut() = Some(text.to_string());
        self.refresh();
    }

    /// The window comes up now: no row lights up under the pointer until the person moves it.
    pub fn comes_up(&self) {
        self.shared.comes_up();
        self.refresh();
    }

    /// Whether the system rounds the native window's corners: the edge drawn inside it goes along.
    pub fn set_rounded(&self, rounded: bool) {
        self.shared.rounded.set(rounded);
        self.refresh();
    }

    /// Draws the window again: the host's scene changed. Safe from anywhere on the main thread: when GPUI is in the
    /// middle of a message, the redraw is asked for right after it.
    pub fn refresh(&self) {
        let window = self.window;
        let apply = move |cx: &mut AsyncApp| window.update(cx, |view, window, cx| view.apply_pending(window, cx)).is_ok();
        let mut cx = self.cx.clone();
        if !apply(&mut cx) {
            self.cx.spawn(async move |cx| {
                apply(cx);
            })
            .detach();
        }
    }
}

/// Makes the history window, hidden: a borderless tool window that stays on top and has no taskbar button
/// (REQ-254). GPUI opens windows from its own queue, so the window exists a moment later: `ready` gets the handle
/// then, from outside GPUI's state, and the host shows the window with the native handle whenever it is summoned.
pub fn open(cx: &mut App, host: Rc<dyn HistoryHost>, ready: impl FnOnce(gpui::Result<HistoryHandle>) + 'static) {
    let shared = Rc::new(Shared::default());
    let height = INPUT_ROW_DIP + MAX_ROWS * ROW_DIP + STATUS_DIP;
    let bounds = Bounds::new(point(px(0.0), px(0.0)), size(px(WIDTH_DIP as f32), px(height as f32)));
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: None,
        focus: false,
        show: false,
        kind: WindowKind::PopUp,
        is_movable: true,
        is_resizable: false,
        is_minimizable: false,
        ..crate::pace::options()
    };
    let for_view = shared.clone();
    let opening = cx.open_window(options, move |window, cx| cx.new(|cx| HistoryWindow::new(host, for_view, window, cx)));
    cx.spawn(async move |cx| {
        let opened = opening.await.and_then(|window| {
            let hwnd = window.update(cx, |_, window, _| crate::native::hwnd(window))?;
            let hwnd = hwnd.ok_or_else(|| gpui::private::anyhow::anyhow!("the history window has no native handle"))?;
            Ok(HistoryHandle { shared, window, cx: cx.clone(), hwnd })
        });
        ready(opened);
    })
    .detach();
}

impl HistoryWindow {
    fn new(host: Rc<dyn HistoryHost>, shared: Rc<Shared>, window: &mut Window, cx: &mut Context<Self>) -> HistoryWindow {
        let field = cx.new(|cx| TextField::new(PLACEHOLDER.s(), px(FIELD_FONT), cx).moves_window());
        window.focus(&field.focus_handle(cx), cx);
        let changes = cx.subscribe(&field, |this: &mut HistoryWindow, field, _: &TextFieldEvent, cx| {
            let (text, composing) = {
                let f = field.read(cx);
                (f.committed(), f.composing())
            };
            this.shared.composing.set(composing);
            if this.shared.pointer.rest() {
                cx.notify();
            }
            let changed = *this.shared.text.borrow() != text;
            if changed {
                *this.shared.text.borrow_mut() = text.clone();
                this.host.event(HistoryEvent::TextChanged(text));
            }
        });
        HistoryWindow { host, shared, field, lines: None, backdrop: Backdrop::default(), _field_changes: changes }
    }

    /// Takes what the host left in the shared state, then draws again. The keyboard stays in the search box
    /// whatever was clicked (REQ-274).
    fn apply_pending(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = self.shared.pending_text.borrow_mut().take() {
            self.field.update(cx, |f, cx| f.set_text(&text, cx));
            self.shared.composing.set(false);
        }
        self.field.update(cx, |f, cx| f.set_placeholder(PLACEHOLDER.s(), cx));
        window.focus(&self.field.focus_handle(cx), cx);
        cx.notify();
    }

    fn on_key(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let composing = self.field.read(cx).composing();
        self.shared.composing.set(composing);
        if self.shared.pointer.rest() {
            cx.notify();
        }
        let m = event.keystroke.modifiers;
        if event.keystroke.key.as_str() == "f4" && m.alt {
            self.host.event(HistoryEvent::CloseKey);
            cx.stop_propagation();
            return;
        }
        let Some(key) = window_key(event.keystroke.key.as_str(), m.control, m.alt) else { return };
        // A held Enter's repeat never takes; during a composition it is the input method's.
        if key == Key::Enter && event.is_held && !composing {
            cx.stop_propagation();
            return;
        }
        // Alt is no part of a chord: Enter with Alt still held from the summon takes as Enter does (REQ-284).
        let mods = Mods { ctrl: m.control, shift: m.shift, alt: false };
        self.host.event(HistoryEvent::Key { key, mods, composing });
        // During a composition the input method keeps its keys (REQ-272).
        if !composing {
            cx.stop_propagation();
        }
    }

    /// The scroll state for the preview's text: a new one, at the top, for a text not shown before.
    fn lines_state(&mut self, lines: &Lines) -> ListState {
        match &self.lines {
            Some((token, state)) if *token == lines.token && state.item_count() == lines.pieces.len() => state.clone(),
            _ => {
                let state = ListState::new(lines.pieces.len(), ListAlignment::Top, px(PREVIEW_AHEAD)).with_uniform_item_height(px(BODY_LINE));
                self.lines = Some((lines.token, state.clone()));
                state
            }
        }
    }
}

/// The key of the session a key press is, if any: none of them is a single key that edits the search box (REQ-277).
/// The arrows, Esc, Tab and the three letters are not taken with Alt, which is the system's.
fn window_key(key: &str, ctrl: bool, alt: bool) -> Option<Key> {
    match key {
        "up" if !alt => Some(Key::Up),
        "down" if !alt => Some(Key::Down),
        "escape" if !alt => Some(Key::Escape),
        "tab" if !alt => Some(Key::Tab),
        "enter" => Some(Key::Enter),
        "menu" => Some(Key::Apps),
        "f10" => Some(Key::F10),
        "p" if ctrl && !alt => Some(Key::P),
        "d" if ctrl && !alt => Some(Key::D),
        "m" if ctrl && !alt => Some(Key::M),
        _ => None,
    }
}

/// Which of the `rows` rows drawn is under a point of the window, when the list is `list_width` wide.
fn slot_at(p: gpui::Point<Pixels>, list_width: Pixels, rows: usize) -> Option<usize> {
    let (x, y) = (f32::from(p.x), f32::from(p.y) - INPUT_ROW_DIP as f32);
    if x < 0.0 || x >= f32::from(list_width) || y < 0.0 {
        return None;
    }
    let slot = (y / ROW_DIP as f32) as usize;
    (slot < rows).then_some(slot)
}

/// Byte ranges of the marked characters, neighbours joined.
fn mark_ranges(text: &str, marks: &[u32]) -> Vec<Range<usize>> {
    let mut ranges: Vec<Range<usize>> = Vec::new();
    for (i, (at, c)) in text.char_indices().enumerate() {
        if marks.contains(&(i as u32)) {
            match ranges.last_mut() {
                Some(last) if last.end == at => last.end = at + c.len_utf8(),
                _ => ranges.push(at..at + c.len_utf8()),
            }
        }
    }
    ranges
}

/// The text as a row shows it: every line break and tab as a space (REQ-260); each takes one character, so the
/// marks stay where they are.
fn one_line(text: &str) -> String {
    text.chars().map(|c| if matches!(c, '\r' | '\n' | '\t' | '\u{0B}' | '\u{0C}' | '\u{85}' | '\u{2028}' | '\u{2029}') { ' ' } else { c }).collect()
}

/// A one-line text with its marked characters bold and in `mark`.
fn marked_text(m: &Marked, mark: Hsla) -> StyledText {
    let style = HighlightStyle { color: Some(mark), font_weight: Some(FontWeight::BOLD), ..Default::default() };
    let shown = one_line(&m.text);
    let ranges = mark_ranges(&shown, &m.marks);
    StyledText::new(SharedString::from(shown)).with_highlights(ranges.into_iter().map(|r| (r, style)))
}

/// The ellipsis mark a row is cut with, at either end.
const ELLIPSIS: &str = "…";
/// How much of a row's width the text before a far match may take once the row is moved to the match (REQ-270):
/// the match then stands in the first third, with what leads up to it before it.
const LEAD_SHARE: f32 = 1.0 / 3.0;

/// Where each grapheme cluster of `text` (a one-line text) begins, and where the last ends, in logical units when
/// the row draws it: the clusters `bold` says are drawn bold, as the row draws its marks.
fn boundaries(window: &Window, text: &str, graphemes: &[Range<usize>], bold: &[bool]) -> Vec<f32> {
    let (plain, heavy) = (gpui::font(UI_FONT), gpui::Font { weight: FontWeight::BOLD, ..gpui::font(UI_FONT) });
    let run = |len: usize, font: &gpui::Font| TextRun { len, font: font.clone(), color: gpui::black(), background_color: None, underline: None, strikethrough: None };
    let mut runs: Vec<TextRun> = Vec::new();
    for (g, &is_bold) in graphemes.iter().zip(bold) {
        let font = if is_bold { &heavy } else { &plain };
        match runs.last_mut() {
            Some(last) if last.font == *font => last.len += g.len(),
            _ => runs.push(run(g.len(), font)),
        }
    }
    let line = window.text_system().shape_line(SharedString::from(text.to_string()), px(NAME_FONT), &runs, None);
    graphemes.iter().map(|g| g.start).chain([text.len()]).map(|i| f32::from(line.x_for_index(i))).collect()
}

/// The width of the ellipsis mark, as the row draws it.
fn ellipsis_width(window: &Window) -> f32 {
    let whole = 0..ELLIPSIS.len();
    boundaries(window, ELLIPSIS, std::slice::from_ref(&whole), &[false]).last().copied().unwrap_or(0.0)
}

/// REQ-270: the grapheme cluster a row of `width` units starts showing from, so that the first matched cluster is
/// seen and not lost behind the row's closing ellipsis. `x` are the cluster boundaries ([`boundaries`]), `first`
/// the first marked cluster and `run_end` one past the last of the marked run it begins, `ellipsis` the width of
/// the mark that stands for what is cut. 0 leaves the row as it is: the text fits, or the match is in view already,
/// or it begins the text.
fn fragment_start(x: &[f32], first: usize, run_end: usize, width: f32, ellipsis: f32) -> usize {
    let Some(&total) = x.last() else { return 0 };
    let run_end = run_end.clamp(first, x.len() - 1);
    if first == 0 || first >= x.len() - 1 || total <= width || x[run_end] <= width - ellipsis {
        return 0;
    }
    // As much of what leads up to the match as the lead share holds, the opening ellipsis included.
    let lead = width * LEAD_SHARE;
    let mut start = (0..=first).find(|&s| x[first] - x[s] + ellipsis <= lead).unwrap_or(first);
    // Then, when the matched run itself would still be cut, less of the lead, down to none.
    while start < first && x[run_end] - x[start] + ellipsis > width - ellipsis {
        start += 1;
    }
    start
}

/// REQ-270: one past the last cluster a row of `width` units shows when it starts at cluster `start`: the rest
/// of the text when it fits (an opening ellipsis counted when `start` is not 0), else as many clusters as leave
/// room for the closing ellipsis, and never fewer than through the first marked cluster `first`.
fn fragment_end(x: &[f32], start: usize, first: usize, width: f32, ellipsis: f32) -> usize {
    let n = x.len().saturating_sub(1);
    let lead = if start > 0 { ellipsis } else { 0.0 };
    if n <= start || x[n] - x[start] + lead <= width {
        return n;
    }
    let mut end = n - 1;
    while end > start + 1 && x[end] - x[start] + lead + ellipsis > width {
        end -= 1;
    }
    end.max(first + 1).min(n)
}

/// A row's text as the row draws it (REQ-260, REQ-270): the one-line text cut to `width` units at grapheme
/// cluster boundaries, an ellipsis mark at either end that is cut, the marks moved with the text, the first match
/// in view. `None` for a row with no match: it is drawn as it is and closed by GPUI's own truncation. The cut is
/// the window's own, so what is measured here is what is drawn: GPUI's truncation would trim punctuation before
/// its ellipsis and could take a matched character with it.
fn fitted_for(window: &Window, m: &Marked, width: f32) -> Option<Marked> {
    if m.marks.is_empty() {
        return None;
    }
    let text = one_line(&m.text);
    let byte_of_char: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
    let marked_bytes: HashSet<usize> = m.marks.iter().filter_map(|&i| byte_of_char.get(i as usize).copied()).collect();
    let graphemes: Vec<Range<usize>> = text.grapheme_indices(true).map(|(i, g)| i..i + g.len()).collect();
    let bold: Vec<bool> = graphemes.iter().map(|g| text[g.clone()].char_indices().any(|(i, _)| marked_bytes.contains(&(g.start + i)))).collect();
    let first = bold.iter().position(|&b| b)?;
    let run_end = (first..bold.len()).take_while(|&i| bold[i]).last().map_or(first + 1, |i| i + 1);
    let x = boundaries(window, &text, &graphemes, &bold);
    let ellipsis = ellipsis_width(window);
    let start = fragment_start(&x, first, run_end, width, ellipsis);
    let end = fragment_end(&x, start, first, width, ellipsis);
    Some(cut(&text, &graphemes, &marked_bytes, start, end))
}

/// Clusters `start..end` of `text` as one [`Marked`]: an ellipsis mark where the text goes on before or after
/// them, the marks (`marked_bytes`, byte offsets of marked characters) as character indices of the result.
fn cut(text: &str, graphemes: &[Range<usize>], marked_bytes: &HashSet<usize>, start: usize, end: usize) -> Marked {
    let n = graphemes.len();
    let (start, end) = (start.min(n), end.clamp(start.min(n), n));
    let from = graphemes.get(start).map_or(text.len(), |g| g.start);
    let to = if end > start { graphemes[end - 1].end } else { from };
    let shown = &text[from..to];
    let lead = usize::from(start > 0);
    let mut out = String::with_capacity(shown.len() + 6);
    if start > 0 {
        out.push_str(ELLIPSIS);
    }
    out.push_str(shown);
    if end < n {
        out.push_str(ELLIPSIS);
    }
    let marks = shown.char_indices().enumerate().filter(|(_, (i, _))| marked_bytes.contains(&(from + i))).map(|(k, _)| (k + lead) as u32).collect();
    Marked { text: out, marks }
}

/// One paragraph of the preview's text as it is drawn: its tabs as spaces, so indentation stays (REQ-263).
fn shown_piece(piece: &str) -> SharedString {
    if piece.contains('\t') {
        SharedString::from(piece.replace('\t', TAB))
    } else {
        SharedString::from(piece.to_string())
    }
}

/// One row of the list, its text fitted to `text_width` logical units (REQ-270). `lights`: it lights up under the
/// pointer.
fn row(r: &Row, t: &Theme, window: &Window, text_width: f32, lights: bool) -> AnyElement {
    let (fg, mark, sec): (Hsla, Hsla, Hsla) = if r.selected {
        (t.selected_text.into(), t.selected_text.into(), t.selected_text.into())
    } else {
        (t.text.into(), t.mark.into(), t.secondary.into())
    };
    let detail = if r.pinned { trf!("置顶  ·  {}", "Pinned  ·  {}", r.detail) } else { r.detail.clone() };
    let small = || div().text_size(px(SMALL_FONT)).line_height(px(17.0)).text_color(sec).whitespace_nowrap().overflow_hidden();
    div()
        .relative()
        .w_full()
        .h(px(ROW_DIP as f32))
        .flex_none()
        .flex()
        .flex_row()
        .items_center()
        .overflow_hidden()
        .pr(px(MARGIN))
        .when(r.rule_above, |d| d.child(glass::hairline(t, MARGIN).top_0()))
        .when(r.selected, |d| d.child(glass::row_mark(t)))
        .when(lights && !r.selected, |d| listing::lights_up(d, t))
        .child(div().w(px(ROW_TEXT_LEFT - KIND_LEFT)).ml(px(KIND_LEFT)).flex_none().child(small().child(SharedString::from(r.kind))))
        .children(r.thumb.as_ref().map(|(p, w, h)| {
            div()
                .w(px(THUMB_BOX_DIP.0 as f32))
                .h(px(THUMB_BOX_DIP.1 as f32))
                .mr(px(THUMB_GAP))
                .flex_none()
                .flex()
                .items_center()
                .child(img(ImageSource::Render(p.0.clone())).w(px(*w)).h(px(*h)).flex_none())
        }))
        .child(
            div()
                .flex()
                .flex_col()
                .justify_center()
                .flex_1()
                .min_w_0()
                .h_full()
                .overflow_hidden()
                .child(match fitted_for(window, &r.text, text_width) {
                    // The window's own cut: drawn whole, nothing for GPUI to truncate.
                    Some(shown) => div().text_size(px(NAME_FONT)).line_height(px(20.0)).text_color(fg).whitespace_nowrap().overflow_hidden().child(marked_text(&shown, mark)),
                    None => div().text_size(px(NAME_FONT)).line_height(px(20.0)).text_color(fg).truncate().child(marked_text(&r.text, mark)),
                })
                .child(small().child(SharedString::from(detail))),
        )
        .into_any_element()
}

/// A key and what it does, for the status line.
fn hint(key: &'static str, does: &'static str, t: &Theme) -> AnyElement {
    div()
        .flex_none()
        .h(px(STATUS_DIP as f32))
        .ml(px(HINT_GAP))
        .flex()
        .items_center()
        .gap(px(4.0))
        .child(div().text_color(t.text).child(key))
        .child(does)
        .into_any_element()
}

impl HistoryWindow {
    fn preview(&mut self, p: &Preview, t: &Theme) -> AnyElement {
        let body = match &p.body {
            PreviewBody::Lines(lines) => {
                let state = self.lines_state(lines);
                let (text, pieces, colour): (Arc<str>, Arc<[Range<usize>]>, Hsla) = (lines.body.clone(), lines.pieces.clone(), t.text.into());
                list(state, move |ix, _, _| {
                    let piece = pieces.get(ix).and_then(|r| text.get(r.clone())).unwrap_or("");
                    div()
                        .w_full()
                        .min_h(px(BODY_LINE))
                        .font_family(UI_FONT)
                        .text_size(px(BODY_FONT))
                        .line_height(px(BODY_LINE))
                        .text_color(colour)
                        .child(shown_piece(piece))
                        .into_any_element()
                })
                .size_full()
                .px(px(CARD_TEXT))
                .into_any_element()
            }
            PreviewBody::Picture(picture, w, h) => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(img(ImageSource::Render(picture.0.clone())).w(px(*w)).h(px(*h)).flex_none())
                .into_any_element(),
            PreviewBody::Waiting => div().into_any_element(),
            PreviewBody::Unavailable(text) => div()
                .h(px(32.0))
                .px(px(CARD_TEXT))
                .flex()
                .items_center()
                .text_size(px(NAME_FONT))
                .text_color(t.secondary)
                .child(SharedString::from(text.clone()))
                .into_any_element(),
        };
        div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .px(px(PREVIEW_MARGIN))
            .pb(px(PREVIEW_MARGIN))
            // The card is behind the pane's content and takes no room: the pane keeps the size the host fits its
            // picture to.
            .child(div().absolute().top(px(CARD_TOP)).bottom_0().left_0().right(px(PREVIEW_MARGIN / 2.0)).rounded(px(glass::CARD_RADIUS)).raised(t))
            .child(
                div()
                    .h(px(PREVIEW_INFO))
                    .pt(px(CARD_TOP))
                    .px(px(CARD_TEXT))
                    .flex_none()
                    .flex()
                    .items_center()
                    .text_size(px(SMALL_FONT))
                    .text_color(t.secondary)
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .child(SharedString::from(p.info.clone())),
            )
            .child(div().flex_1().min_h_0().w_full().overflow_hidden().child(body))
            .children(self.lines.as_ref().map(|(_, state)| listing::bar_of_lines(state.clone(), t)))
            .into_any_element()
    }
}

impl Render for HistoryWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Theme::of(cx);
        self.backdrop.follow(&t, window);
        let scale = window.scale_factor();
        let client = window.viewport_size();
        let to_px = move |v: Pixels| (f32::from(v) * scale).round() as i32;
        let scene = self.host.scene(to_px(client.width), to_px(client.height), scale);
        if !matches!(scene.preview, Some(Preview { body: PreviewBody::Lines(_), .. })) {
            self.lines = None;
        }

        let mouse_host = self.host.clone();
        let focus = self.field.focus_handle(cx);
        // The rows of this frame: a press is on what was drawn, not on what the host's list holds when it is told.
        let drawn: Rc<[u64]> = scene.rows.iter().map(|r| r.id).collect();
        let list_width = if scene.preview.is_some() { px(LIST_DIP as f32) } else { client.width };
        let (extent, previewed, for_wheel, shared) = (scene.extent, scene.preview.is_some(), self.shared.clone(), self.shared.clone());
        let mouse = canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                let at = move |p: gpui::Point<Pixels>| (to_px(p.x), to_px(p.y));
                let rows = drawn.clone();
                let row_at = move |p: gpui::Point<Pixels>| slot_at(p, list_width, rows.len()).map(|slot| rows[slot]);
                let (host, row_down) = (mouse_host.clone(), row_at.clone());
                window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    // Wherever the press lands, the keyboard stays in the search box (REQ-274).
                    if !focus.is_focused(window) {
                        window.focus(&focus, cx);
                    }
                    if e.button == MouseButton::Left {
                        let (x, y) = at(e.position);
                        let double = e.click_count >= 2 && e.click_count.is_multiple_of(2);
                        host.event(HistoryEvent::LeftDown { x, y, row: row_down(e.position), double });
                    }
                });
                let host = mouse_host.clone();
                window.on_mouse_event(move |e: &ScrollEvent, phase, _, _| {
                    // The preview lies between the input row and the status line, which goes over the whole width.
                    let pane = px(INPUT_ROW_DIP as f32)..client.height - px(STATUS_DIP as f32);
                    let over_preview = previewed && e.position.x >= list_width && pane.contains(&e.position.y);
                    if phase == DispatchPhase::Capture && extent.scrolls() && !over_preview {
                        let rows = for_wheel.wheel.rows(e.delta, ROW_DIP as f32, extent.shown);
                        if rows != 0 {
                            host.event(HistoryEvent::Scrolled(rows));
                        }
                    }
                });
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, _| {
                    if phase == DispatchPhase::Capture && shared.pointer.at(e.position) {
                        window.refresh();
                    }
                });
                let host = mouse_host.clone();
                window.on_mouse_event(move |e: &MouseUpEvent, phase, _, _| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    let (x, y) = at(e.position);
                    let row = row_at(e.position);
                    match e.button {
                        MouseButton::Left => host.event(HistoryEvent::LeftUp { x, y, row }),
                        MouseButton::Right => host.event(HistoryEvent::RightUp { x, y, row }),
                        _ => {}
                    }
                });
            },
        )
        .absolute()
        .size_full();

        let input_row = div()
            .relative()
            .w_full()
            .h(px(INPUT_ROW_DIP as f32))
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .pl(px(MARGIN))
            .child(glass::hairline(&t, MARGIN).bottom_0())
            // The row outside the text and the chips moves the window (REQ-257), and so does the status line.
            .child(div().absolute().top_0().left_0().size_full().window_control_area(WindowControlArea::Drag))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .mr(px(8.0))
                    .h(px(FIELD_HEIGHT))
                    .flex()
                    .items_center()
                    .occlude()
                    .text_size(px(FIELD_FONT))
                    .line_height(px(FIELD_HEIGHT - 4.0))
                    .child(TextField::element(&self.field, t.field(), cx)),
            )
            .children(scene.chips.iter().enumerate().map(|(i, (label, on))| {
                div().w(px(CHIP_DIP as f32)).h_full().flex_none().occlude().flex().items_center().justify_center().child(
                    div()
                        .id(("ft-filter", i))
                        .cursor_pointer()
                        .w(px(CHIP_DIP as f32 - 4.0))
                        .h(px(INPUT_ROW_DIP as f32 - 24.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(SMALL_FONT))
                        .rounded_full()
                        .text_color(if *on { t.selected_text } else { t.secondary })
                        .when(*on, |d| d.accented(&t))
                        .when(!*on, |d| d.hover(|s| glass::lit(s, &t, t.hover)))
                        .child(SharedString::from(*label)),
                )
            }));

        let lights = self.shared.pointer.moved();
        let rows = div()
            .relative()
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .overflow_hidden()
            .map(|d| if scene.preview.is_some() { d.w(px(LIST_DIP as f32)) } else { d.w_full() })
            .children(scene.rows.iter().map(|r| row(r, &t, window, f32::from(list_width) - ROW_TEXT_LEFT - MARGIN, lights)))
            .children(listing::bar(scene.extent, 0.0, scene.rows.len() as f32 * ROW_DIP as f32, &t))
            .children(scene.empty.as_ref().map(|text| {
                div()
                    .w_full()
                    .h(px(ROW_DIP as f32))
                    .flex_none()
                    .flex()
                    .items_center()
                    .px(px(MARGIN))
                    .text_size(px(NAME_FONT))
                    .text_color(t.secondary)
                    .whitespace_nowrap()
                    .child(SharedString::from(text.clone()))
            }));
        let preview = scene.preview.as_ref().map(|p| self.preview(p, &t));

        div()
            .id("ft-history-window")
            .key_context("FtHistoryWindow")
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .font_family(UI_FONT)
            .text_color(t.text)
            .capture_key_down(cx.listener(Self::on_key))
            .child(scenery::ground(&t, |d| d.history.as_ref(), Around { row: INPUT_ROW_DIP as f32, foot: STATUS_DIP as f32, tallest: scenery::TALLEST, by: scenery::CHARACTER_BY, wide: None }, cx))
            .child(mouse)
            .child(input_row)
            .child(div().flex_1().min_h_0().w_full().flex().flex_row().overflow_hidden().child(rows).children(preview))
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(px(STATUS_DIP as f32))
                    .flex_none()
                    .flex()
                    .items_center()
                    .px(px(MARGIN))
                    .text_size(px(SMALL_FONT))
                    .text_color(t.secondary)
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .child(div().absolute().top_0().left_0().size_full().window_control_area(WindowControlArea::Drag))
                    .child(div().flex_none().child(SharedString::from(scene.status.clone())))
                    // What does not fit goes to a second line, which the status line's height cuts off.
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .flex_wrap()
                            .justify_end()
                            .overflow_hidden()
                            .children(scene.hints.iter().map(|(key, does)| hint(key, does, &t))),
                    ),
            )
            // The window's edge, drawn over its parts so that none of them loses a unit to it.
            .child(glass::rim(&t, glass::window_radius(self.shared.rounded.get())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A host that shows one row for each of its ids and keeps what it is told.
    struct Recorder {
        ids: RefCell<Vec<u64>>,
        /// How many rows the whole list has.
        total: Cell<usize>,
        events: RefCell<Vec<HistoryEvent>>,
    }

    impl HistoryHost for Recorder {
        fn scene(&self, _: i32, _: i32, _: f32) -> Scene {
            let lines = Lines { token: 1, body: "one\n\ttwo".into(), pieces: vec![0..3, 4..8].into() };
            let row = |id: &u64| Row {
                id: *id,
                selected: *id == 7,
                kind: "文本",
                text: Marked { text: "one two".into(), marks: vec![0] },
                thumb: Picture::from_straight_bgra(2, 1, &[0; 8]).map(|p| (p, 2.0, 1.0)),
                detail: "记事本  ·  刚刚".into(),
                pinned: true,
                rule_above: false,
            };
            Scene {
                chips: vec![("全部", true), ("文本", false), ("图片", false), ("文件", false)],
                rows: self.ids.borrow().iter().map(row).collect(),
                empty: None,
                preview: Some(Preview { info: "记事本".into(), body: PreviewBody::Lines(lines) }),
                extent: Extent { top: 0, shown: self.ids.borrow().len(), total: self.total.get() },
                status: "共 1 条".into(),
                hints: vec![("Enter", "粘贴")],
            }
        }

        fn event(&self, event: HistoryEvent) {
            self.events.borrow_mut().push(event);
        }
    }

    /// The window over a host with these rows, drawn once, without a display.
    fn opened(ids: &[u64], cx: &mut gpui::TestAppContext) -> (Rc<Recorder>, WindowHandle<HistoryWindow>) {
        cx.update(crate::theme::install);
        let host = Rc::new(Recorder { ids: RefCell::new(ids.to_vec()), total: Cell::new(ids.len()), events: RefCell::default() });
        let for_view: Rc<dyn HistoryHost> = host.clone();
        let window = cx.add_window(move |window, cx| HistoryWindow::new(for_view, Rc::new(Shared::default()), window, cx));
        cx.run_until_parked();
        (host, window)
    }

    fn wheel(x: f32, y: f32, lines: f32) -> ScrollEvent {
        ScrollEvent { position: point(px(x), px(y)), delta: gpui::ScrollDelta::Lines(point(0.0, lines)), ..Default::default() }
    }

    /// The wheel asks for the list to move from anywhere but the preview, which scrolls itself, and only when there is
    /// more than what shows.
    #[gpui::test]
    fn the_wheel_moves_the_list_and_not_from_over_the_preview(cx: &mut gpui::TestAppContext) {
        let (host, window) = opened(&[7, 8, 9], cx);
        let mut cx = gpui::VisualTestContext::from_window(window.into(), cx);
        cx.simulate_event(wheel(100.0, 100.0, -3.0));
        assert!(host.events.borrow().is_empty(), "every row shows");
        assert!(cx.debug_bounds("ft-bar").is_none());

        host.total.set(40);
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        cx.simulate_event(wheel(100.0, 100.0, -3.0));
        cx.simulate_event(wheel(600.0, 200.0, -3.0));
        cx.simulate_event(wheel(100.0, 20.0, 1.0));
        // The status line under the preview is not the preview.
        let bottom = cx.update(|window, _| f32::from(window.viewport_size().height));
        cx.simulate_event(wheel(600.0, bottom - STATUS_DIP as f32 / 2.0, -2.0));
        cx.simulate_event(wheel(600.0, bottom - STATUS_DIP as f32 - 1.0, -2.0));
        assert_eq!(std::mem::take(&mut *host.events.borrow_mut()), [HistoryEvent::Scrolled(3), HistoryEvent::Scrolled(-1), HistoryEvent::Scrolled(2)]);
        let bar = cx.debug_bounds("ft-bar").expect("the bar is drawn");
        assert_eq!(f32::from(bar.origin.y), INPUT_ROW_DIP as f32, "the list is at its start");
        assert!(f32::from(bar.right()) <= LIST_DIP as f32, "inside the list, not on the preview");
    }

    /// A window that comes up under a pointer at rest lights no row; the person's first move does, and the next showing
    /// starts over.
    #[gpui::test]
    fn no_row_lights_up_until_the_pointer_was_moved(cx: &mut gpui::TestAppContext) {
        let (_, window) = opened(&[7, 8], cx);
        let shared = window.update(cx, |w, _, _| w.shared.clone()).unwrap();
        let mut cx = gpui::VisualTestContext::from_window(window.into(), cx);
        let to = |cx: &mut gpui::VisualTestContext, x: f32| cx.simulate_mouse_move(point(px(x), px(120.0)), None, gpui::Modifiers::default());
        to(&mut cx, 50.0);
        to(&mut cx, 50.0);
        assert!(!shared.pointer.moved());
        to(&mut cx, 52.0);
        assert!(shared.pointer.moved());
        // Typing puts it at rest where it is, and so does what an input method commits without a key press.
        cx.simulate_keystrokes("a");
        to(&mut cx, 52.0);
        assert!(!shared.pointer.moved());
        to(&mut cx, 54.0);
        assert!(shared.pointer.moved());
        // The field's own word that its text changed, with no key press before it.
        window.update(&mut cx, |w, _, cx| w.field.update(cx, |_, cx| cx.emit(TextFieldEvent::Changed))).unwrap();
        cx.run_until_parked();
        assert!(!shared.pointer.moved());
        to(&mut cx, 56.0);
        shared.wheel.rows(gpui::ScrollDelta::Lines(point(0.0, -0.75)), 44.0, 9);
        shared.comes_up();
        to(&mut cx, 56.0);
        assert!(!shared.pointer.moved());
        assert_eq!(shared.wheel.rows(gpui::ScrollDelta::Lines(point(0.0, -0.25)), 44.0, 9), 0, "nor is a part of a row kept");
    }

    /// Without a display: the window draws a full scene, the keys of REQ-274 to REQ-277 go to the host and not into
    /// the search box, and what is typed goes into the box and is told as its text (REQ-265).
    #[gpui::test]
    fn the_window_takes_its_keys_and_tells_what_is_typed(cx: &mut gpui::TestAppContext) {
        let (host, window) = opened(&[7], cx);
        let mut cx = gpui::VisualTestContext::from_window(window.into(), cx);

        cx.simulate_keystrokes("down ctrl-enter tab ctrl-p escape");
        let key = |key, mods| HistoryEvent::Key { key, mods, composing: false };
        assert_eq!(
            *host.events.borrow(),
            vec![key(Key::Down, Mods::NONE), key(Key::Enter, Mods::CTRL), key(Key::Tab, Mods::NONE), key(Key::P, Mods::CTRL), key(Key::Escape, Mods::NONE)]
        );
        host.events.borrow_mut().clear();

        cx.simulate_input("ab");
        cx.simulate_keystrokes("backspace alt-f4");
        assert_eq!(
            *host.events.borrow(),
            vec![HistoryEvent::TextChanged("a".into()), HistoryEvent::TextChanged("ab".into()), HistoryEvent::TextChanged("a".into()), HistoryEvent::CloseKey]
        );
        let text = window.update(&mut cx, |view, _, cx| view.field.read(cx).text().to_string()).unwrap();
        assert_eq!(text, "a", "the window's keys never reached the box");
    }

    /// REQ-279: Enter held down takes once: its repeats are not told. The keys that move the highlight repeat.
    #[gpui::test]
    fn a_held_enter_is_told_once(cx: &mut gpui::TestAppContext) {
        let (host, window) = opened(&[7], cx);
        let mut cx = gpui::VisualTestContext::from_window(window.into(), cx);
        let press = |name: &'static str, is_held| KeyDownEvent { keystroke: gpui::Keystroke::parse(name).unwrap(), is_held, prefer_character_input: false };
        cx.simulate_event(press("enter", false));
        cx.simulate_event(press("enter", true));
        cx.simulate_event(press("enter", true));
        cx.simulate_event(press("ctrl-enter", true));
        cx.simulate_event(press("down", true));
        let key = |key| HistoryEvent::Key { key, mods: Mods::NONE, composing: false };
        assert_eq!(*host.events.borrow(), vec![key(Key::Enter), key(Key::Down)]);
        let text = window.update(&mut cx, |view, _, cx| view.field.read(cx).text().to_string()).unwrap();
        assert_eq!(text, "", "a repeat of Enter is not typed either");
    }

    /// REQ-258, REQ-276, REQ-278: a press is on the row that was drawn under it. When the host's list has changed and
    /// no frame of the new list is drawn yet, the press still names the item the person saw there.
    #[gpui::test]
    fn a_press_names_the_row_drawn_under_it_whatever_the_list_has_become(cx: &mut gpui::TestAppContext) {
        let (host, window) = opened(&[7, 8], cx);
        let mut cx = gpui::VisualTestContext::from_window(window.into(), cx);
        let none = gpui::Modifiers::default();
        let in_row = |slot: u32| point(px(100.0), px((INPUT_ROW_DIP + slot * ROW_DIP) as f32 + 10.0));
        let take = || std::mem::take(&mut *host.events.borrow_mut());

        // A new item arrives at the top of the host's list; the window still shows the frame before it.
        *host.ids.borrow_mut() = vec![9, 7, 8];
        cx.simulate_mouse_down(in_row(0), MouseButton::Left, none);
        assert!(matches!(take()[..], [HistoryEvent::LeftDown { row: Some(7), double: false, .. }]), "the row drawn there, not the list's first");
        cx.simulate_mouse_up(in_row(0), MouseButton::Left, none);
        take();

        // The new list drawn: the same point is the new item's row.
        window.update(&mut cx, |_, _, cx| cx.notify()).unwrap();
        cx.run_until_parked();
        cx.simulate_click(in_row(0), none);
        assert!(matches!(take()[..], [HistoryEvent::LeftDown { row: Some(9), .. }, HistoryEvent::LeftUp { row: Some(9), .. }]));
        cx.simulate_mouse_down(in_row(2), MouseButton::Right, none);
        cx.simulate_mouse_up(in_row(2), MouseButton::Right, none);
        assert!(matches!(take()[..], [HistoryEvent::RightUp { row: Some(8), .. }]));

        // Under the last row, in the preview pane and in the input row there is no row.
        for nowhere in [in_row(3), point(px(LIST_DIP as f32 + 20.0), in_row(0).y), point(px(100.0), px(20.0))] {
            cx.simulate_click(nowhere, none);
            assert!(matches!(take()[..], [HistoryEvent::LeftDown { row: None, .. }, HistoryEvent::LeftUp { row: None, .. }]), "{nowhere:?}");
        }
    }

    #[test]
    fn the_rows_under_a_point_are_the_list_s_alone() {
        let at = |x: f32, y: f32| slot_at(point(px(x), px(y)), px(LIST_DIP as f32), 2);
        let top = INPUT_ROW_DIP as f32;
        assert_eq!(at(0.0, top), Some(0));
        assert_eq!(at(411.9, top + 43.9), Some(0));
        assert_eq!(at(0.0, top + 44.0), Some(1));
        assert_eq!(at(0.0, top + 88.0), None, "no row is drawn there");
        assert_eq!(at(412.0, top), None, "the preview pane");
        assert_eq!(at(10.0, top - 0.1), None, "the input row");
        assert_eq!(at(-1.0, top), None);
    }

    #[test]
    fn req_277_the_keys_the_window_takes_leave_the_search_box_its_editing_keys() {
        assert_eq!(window_key("up", false, false), Some(Key::Up));
        assert_eq!(window_key("down", false, false), Some(Key::Down));
        assert_eq!(window_key("escape", false, false), Some(Key::Escape));
        assert_eq!(window_key("tab", false, false), Some(Key::Tab));
        assert_eq!(window_key("menu", false, false), Some(Key::Apps));
        assert_eq!(window_key("f10", false, false), Some(Key::F10));
        // Enter with Alt still held from the summon takes as Enter does (REQ-284).
        assert_eq!(window_key("enter", false, true), Some(Key::Enter));
        assert_eq!(window_key("enter", true, false), Some(Key::Enter));
        // The three letters only with Ctrl: alone they are typed into the box.
        for (name, key) in [("p", Key::P), ("d", Key::D), ("m", Key::M)] {
            assert_eq!(window_key(name, true, false), Some(key));
            assert_eq!(window_key(name, false, false), None);
            assert_eq!(window_key(name, true, true), None, "AltGr types a character");
        }
        // Keys that edit the box are never the window's.
        for name in ["left", "right", "home", "end", "backspace", "delete", "a", "c", "v", "x", "space"] {
            assert_eq!(window_key(name, false, false), None);
            assert_eq!(window_key(name, true, false), None);
        }
    }

    #[test]
    fn req_260_a_row_shows_line_breaks_and_tabs_as_spaces_and_keeps_its_marks() {
        assert_eq!(mark_ranges("a b", &[0, 2]), vec![0..1, 2..3]);
        assert_eq!(mark_ranges("…剪贴板", &[1, 2]), vec![3..9]);
        assert_eq!(mark_ranges("abc", &[7]), Vec::<Range<usize>>::new());
        assert_eq!(one_line("a\r\nb\tc\u{2028}d"), "a  b c d");
    }

    /// REQ-270 on a row of 100 units whose clusters are 10 wide and whose ellipsis is 10: a match that would be
    /// cut moves the row to it, with up to a third of the row leading up to it; a match in view, a text that fits,
    /// or a match at the very start leave the row as it is; a long matched run gives up its lead. The end of the
    /// row leaves room for the closing ellipsis unless the rest fits.
    #[test]
    fn req_270_a_far_match_moves_the_row_to_itself() {
        let x: Vec<f32> = (0..=30).map(|i| i as f32 * 10.0).collect();
        // 30 clusters, 300 wide; the match is clusters 20 to 22.
        assert_eq!(fragment_start(&x, 20, 23, 100.0, 10.0), 18, "18 clusters cut: the ellipsis and two clusters lead");
        assert_eq!(fragment_start(&x, 8, 9, 100.0, 10.0), 0, "the match ends at 90, before the closing ellipsis");
        assert_eq!(fragment_start(&x, 9, 10, 100.0, 10.0), 7, "the match would end under the closing ellipsis");
        assert_eq!(fragment_start(&x, 0, 3, 100.0, 10.0), 0, "a match at the start cannot be brought nearer");
        assert_eq!(fragment_start(&x[..=8], 5, 6, 100.0, 10.0), 0, "the whole text fits");
        assert_eq!(fragment_start(&x, 20, 31, 100.0, 10.0), 20, "a run to the end: no lead, the run itself is cut");
        assert_eq!(fragment_start(&x, 29, 30, 100.0, 10.0), 27, "the last cluster");
        assert_eq!(fragment_start(&[0.0], 0, 1, 100.0, 10.0), 0, "no text");
        assert_eq!(fragment_end(&x, 18, 20, 100.0, 10.0), 26, "from 18: the ellipsis, clusters 18 to 25, the ellipsis");
        assert_eq!(fragment_end(&x, 0, 5, 100.0, 10.0), 9, "from the start: nine clusters and the ellipsis");
        assert_eq!(fragment_end(&x, 22, 25, 100.0, 10.0), 30, "the rest fits: 80 and the opening ellipsis");
        assert_eq!(fragment_end(&x[..=8], 0, 5, 100.0, 10.0), 8, "the whole text fits");
        assert_eq!(fragment_end(&x, 20, 29, 100.0, 10.0), 30, "never before the first marked cluster");
        let text = "abcdefghijklmnopqrstuvwxyz0123";
        let graphemes: Vec<Range<usize>> = text.grapheme_indices(true).map(|(i, g)| i..i + g.len()).collect();
        let marked: HashSet<usize> = [3usize, 20, 21, 22].into_iter().collect();
        assert_eq!(cut(text, &graphemes, &marked, 18, 26), Marked { text: "…stuvwxyz…".into(), marks: vec![3, 4, 5] }, "a mark before the cut goes; the rest move");
        assert_eq!(cut(text, &graphemes, &marked, 0, 30), Marked { text: text.into(), marks: vec![3, 20, 21, 22] });
        assert_eq!(cut(text, &graphemes, &marked, 22, 30), Marked { text: "…wxyz0123".into(), marks: vec![1] });
    }

    /// REQ-270 with the window's own measuring: a row whose match lies far into a long text is moved so that the
    /// match is inside the row, the opening ellipsis before it; the text is cut by the window itself, so what is
    /// measured is what is drawn; a match near the start keeps the row's start.
    #[gpui::test]
    fn req_270_the_row_drawn_shows_its_far_match(cx: &mut gpui::TestAppContext) {
        let (_host, window) = opened(&[7], cx);
        let mut cx = gpui::VisualTestContext::from_window(window.into(), cx);
        let width = LIST_DIP as f32 - ROW_TEXT_LEFT - MARGIN;
        let text: String = (0..120).map(|i| char::from(b'a' + (i % 26) as u8)).collect();
        let far = Marked { text: text.clone(), marks: vec![90, 91, 92] };
        let (shown, drawn) = cx.update(|window, _| {
            let shown = fitted_for(window, &far, width).expect("a marked row is fitted");
            let drawn = width_of(window, &shown);
            (shown, drawn)
        });
        assert!(shown.text.starts_with(ELLIPSIS) && shown.text.ends_with(ELLIPSIS), "{}", shown.text);
        assert!(drawn <= width, "what is drawn fits the row: {drawn} of {width}");
        assert_eq!(shown.marks.len(), 3);
        let first = shown.marks[0] as usize;
        assert_eq!(shown.text.chars().nth(first), text.chars().nth(90), "the mark is on the same character");
        let lead = cx.update(|window, _| width_of(window, &Marked { text: shown.text.chars().take(first).collect(), marks: vec![] }));
        assert!(lead < width * LEAD_SHARE, "the match stands in the first third: {lead} of {width}");

        let near = Marked { text, marks: vec![2, 3] };
        let shown = cx.update(|window, _| fitted_for(window, &near, width)).expect("a marked row is fitted");
        assert!(!shown.text.starts_with(ELLIPSIS) && shown.text.ends_with(ELLIPSIS) && shown.marks == vec![2, 3], "{shown:?}");
        assert_eq!(cx.update(|window, _| fitted_for(window, &Marked::plain("x"), width)), None, "a row with no match is left to GPUI");
    }

    /// Review round, item 4: a match followed by sixty hyphens. GPUI's own truncation trims punctuation before its
    /// ellipsis and would take the matched `!` with it; the window's cut keeps it drawn.
    #[gpui::test]
    fn req_270_a_match_before_a_run_of_punctuation_stays_drawn(cx: &mut gpui::TestAppContext) {
        let (_host, window) = opened(&[7], cx);
        let mut cx = gpui::VisualTestContext::from_window(window.into(), cx);
        let width = LIST_DIP as f32 - ROW_TEXT_LEFT - MARGIN;
        let text = format!("{}!{}", "W".repeat(35), "-".repeat(60));
        let m = Marked { text, marks: vec![35] };
        let (shown, drawn) = cx.update(|window, _| {
            let shown = fitted_for(window, &m, width).expect("a marked row is fitted");
            (shown.clone(), width_of(window, &shown))
        });
        assert!(drawn <= width, "{drawn} of {width}: {}", shown.text);
        assert_eq!(shown.marks.len(), 1);
        assert_eq!(shown.text.chars().nth(shown.marks[0] as usize), Some('!'), "{shown:?}");
        assert!(shown.text.ends_with(ELLIPSIS), "the hyphens are cut by the window, after the match: {}", shown.text);
    }

    /// Review round, item 3: the cut falls on grapheme cluster boundaries. A base letter with a combining acute,
    /// repeated, before a far match: the row never starts with a lone accent after its ellipsis, and never ends
    /// between a base and its accent.
    #[gpui::test]
    fn req_270_the_cut_keeps_grapheme_clusters_whole(cx: &mut gpui::TestAppContext) {
        let (_host, window) = opened(&[7], cx);
        let mut cx = gpui::VisualTestContext::from_window(window.into(), cx);
        let width = LIST_DIP as f32 - ROW_TEXT_LEFT - MARGIN;
        let text = format!("a{}X{}", "e\u{301}".repeat(40), "e\u{301}".repeat(40));
        let m = Marked { text, marks: vec![81] };
        let shown = cx.update(|window, _| fitted_for(window, &m, width)).expect("a marked row is fitted");
        let chars: Vec<char> = shown.text.chars().collect();
        assert_eq!(chars[0], '…');
        assert_ne!(chars[1], '\u{301}', "no lone accent after the opening ellipsis: {}", shown.text);
        assert_eq!(chars.last(), Some(&'…'));
        assert_eq!(chars[chars.len() - 2], '\u{301}', "the last cluster is whole: {}", shown.text);
        assert_eq!(chars[shown.marks[0] as usize], 'X');
    }

    /// The width of a row text as the row draws it, in logical units.
    fn width_of(window: &Window, m: &Marked) -> f32 {
        let text = one_line(&m.text);
        let graphemes: Vec<Range<usize>> = text.grapheme_indices(true).map(|(i, g)| i..i + g.len()).collect();
        let byte_of_char: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
        let marked: HashSet<usize> = m.marks.iter().filter_map(|&i| byte_of_char.get(i as usize).copied()).collect();
        let bold: Vec<bool> = graphemes.iter().map(|g| marked.contains(&g.start)).collect();
        boundaries(window, &text, &graphemes, &bold).last().copied().unwrap_or(0.0)
    }

    #[test]
    fn req_263_the_preview_keeps_indentation() {
        assert_eq!(shown_piece("\tx\ty").as_ref(), "    x    y");
        assert_eq!(shown_piece("  x").as_ref(), "  x");
        assert_eq!(shown_piece("").as_ref(), "");
    }

    #[test]
    fn pictures_of_the_wrong_size_are_refused() {
        assert!(Picture::from_straight_bgra(2, 1, &[0; 8]).is_some());
        assert!(Picture::from_straight_bgra(2, 1, &[0; 7]).is_none());
        assert!(Picture::from_straight_bgra(0, 1, &[]).is_none());
    }
}
