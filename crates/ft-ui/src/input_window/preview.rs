//! The place beside the lines where the selected file is shown (14, section 2.6). What a file looks like is drawn by a plug-in, in a
//! window of its own that the host puts over [`place`]; here is what is under that window, and what stands there without one.

use ft_common::placement::LAUNCHER_SURFACE;
use ft_common::tr;
use gpui::{div, point, prelude::*, px, size, Bounds, Div, FontWeight, Hsla, Pixels, SharedString};

use super::{entry_icon, question};
use crate::footer;
use crate::glass;
use crate::picture::Picture;
use crate::theme::Theme;

/// How far the place stands off the window's edges, the bar and the lines.
const MARGIN: f32 = 8.0;
/// The space inside it left and right, and the widest that what is said under the file gets.
const PAD: f32 = 20.0;
const WIDEST: f32 = 380.0;
const ICON: f32 = 48.0;
const UNDER_ICON: f32 = 12.0;
/// Over the folder and over the line after it.
const FOLDER_OVER: f32 = 6.0;
const DETAIL_OVER: f32 = 2.0;
/// Between the file, what is said of it and the buttons.
const APART: f32 = 16.0;
/// The font of each text and its line.
const NAME: (f32, f32) = (15.0, 21.0);
const SAYS: (f32, f32) = (13.0, 19.0);
const SMALL: (f32, f32) = (12.0, 17.0);

/// What stands in the place beside the lines. While there is one the lines keep the width the launcher has without it.
#[derive(Clone, Debug, PartialEq)]
pub enum Preview {
    /// No file is selected, only something else since the place came.
    Nothing,
    /// A plug-in's window is over it.
    Window,
    /// The file is being read, and that takes longer than one waits for.
    Reading(FileCard),
    /// It cannot be shown, for this reason.
    Trouble(FileCard, String),
    /// The plug-in that shows files is not here, is switched off or is too old.
    Offer(FileCard, Offer),
}

/// What is known of a file without opening it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FileCard {
    pub name: String,
    pub folder: String,
    /// Its size and when it was changed, as far as they are known.
    pub detail: String,
    pub icon: Option<Picture>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Offer {
    /// 安装 and 不用了.
    Install,
    /// It is on its way, so much of it when that is known: 0 to 1.
    Getting(Option<f32>),
    /// It did not come, for this reason: 重试 and 不用了.
    Failed(String),
    /// 启用 and 不用了.
    Enable,
    /// 更新 and 不用了.
    Update,
}

/// What the person did there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewAct {
    /// Alt+P.
    Toggle,
    /// The first button of an [`Offer`]: 安装, 重试, 启用 or 更新.
    Take,
    /// 不用了.
    Decline,
}

/// Where the plug-in's window stands in an input window `width` by `height` whose bar and question take `foot` at the bottom
/// ([`super::foot`]), in logical units. Inside the window's own edges, with a margin.
pub fn place(width: f32, height: f32, foot: f32) -> Bounds<Pixels> {
    let left = LAUNCHER_SURFACE.width_dip as f32 + MARGIN;
    let (wide, high) = ((width - left - MARGIN).max(0.0), (height - foot - 2.0 * MARGIN).max(0.0));
    Bounds::new(point(px(left), px(MARGIN)), size(px(wide), px(high)))
}

/// A text of up to `lines` lines in the middle.
fn words(text: &str, (font, line): (f32, f32), lines: usize, colour: Hsla) -> Div {
    let text: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    div().w_full().flex_none().line_clamp(lines).text_ellipsis().text_size(px(font)).line_height(px(line)).text_color(colour).child(SharedString::from(text))
}

/// How much of a file there is room for over a line of what is said of it, in `room`: its name, its icon as well, and all.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Shown {
    Name,
    Icon,
    All,
}

impl Shown {
    fn in_room(room: f32) -> Shown {
        let name = NAME.1 + APART + SAYS.1;
        let icon = name + ICON + UNDER_ICON;
        if room < icon {
            Shown::Name
        } else if room < icon + FOLDER_OVER + DETAIL_OVER + 2.0 * SMALL.1 {
            Shown::Icon
        } else {
            Shown::All
        }
    }
}

/// The file: its icon and name and, with `all`, where it is and what else is known; less in a low window.
fn card(file: &FileCard, all: bool, shown: Shown, t: &Theme, scale: f32) -> Vec<Div> {
    // The end of a name tells its kind, the end of a folder which one it is: what is too long is cut in the middle.
    let icon = (shown >= Shown::Icon).then(|| div().flex_none().mb(px(UNDER_ICON)).child(entry_icon(file.icon.as_ref(), ICON, t, scale)));
    let mut parts: Vec<Div> = icon.into_iter().collect();
    parts.push(words(&file.name, NAME, 1, t.text.into()).text_ellipsis_middle().font_weight(FontWeight::SEMIBOLD).debug_selector(|| "ft-preview-name".into()));
    let more = [(&file.folder, "ft-preview-folder", FOLDER_OVER), (&file.detail, "ft-preview-detail", DETAIL_OVER)];
    parts.extend(more.into_iter().filter(|(text, ..)| all && shown == Shown::All && !text.is_empty()).map(|(text, name, over)| {
        words(text, SMALL, 1, t.secondary.into()).text_ellipsis_middle().mt(px(over)).debug_selector(move || name.into())
    }));
    parts
}

/// What is said of an [`Offer`], and its first button; both its buttons are there or none.
fn offer(offer: &Offer, still: bool, t: &Theme) -> (Vec<Div>, Option<&'static str>) {
    let says = |text: &str| words(text, SAYS, 3, t.text.into());
    match offer {
        Offer::Install => (vec![says(tr!("安装「文件预览」扩展，就能在这里看到文件的内容。", "Install the “File Preview” extension to see what’s in a file here."))], Some(tr!("安装", "Install"))),
        Offer::Enable => (vec![says(tr!("「文件预览」扩展已停用。启用后，就能在这里看到文件的内容。", "The “File Preview” extension is off. Turn it on to see what’s in a file here."))], Some(tr!("启用", "Turn On"))),
        Offer::Update => (vec![says(tr!("「文件预览」扩展的版本太旧。更新后，就能在这里看到文件的内容。", "The “File Preview” extension is too old. Update it to see what’s in a file here."))], Some(tr!("更新", "Update"))),
        Offer::Getting(part) => {
            let line = div()
                .debug_selector(|| "ft-preview-getting".into())
                .max_w_full()
                .flex_none()
                .flex()
                .items_center()
                .gap(px(6.0))
                .text_size(px(SAYS.0))
                .line_height(px(SAYS.1))
                .child(footer::on_its_way(*part, t, still))
                .child(div().min_w_0().truncate().child(tr!("正在安装「文件预览」扩展", "Installing the “File Preview” extension")))
                .children(part.map(|part| div().flex_none().text_color(t.secondary).child(footer::percent(part))));
            (vec![line, words(tr!("装好后，这里会直接显示文件的内容。", "What’s in the file shows here once it’s installed."), SMALL, 2, t.secondary.into()).mt(px(4.0))], None)
        }
        Offer::Failed(why) => {
            let failed = words(tr!("「文件预览」扩展没有装好，还不能显示文件的内容。", "The “File Preview” extension wasn’t installed, so what’s in a file can’t be shown yet."), SAYS, 3, t.warning.into());
            let why = words(why, SMALL, 4, t.secondary.into()).mt(px(4.0)).debug_selector(|| "ft-preview-why".into());
            (vec![failed, why], Some(tr!("重试", "Try Again")))
        }
    }
}

/// The place `at`, which is [`place`], and the line between it and the lines. Nothing in it takes the focus.
pub(super) fn draw(p: &Preview, at: Bounds<Pixels>, still: bool, t: &Theme, scale: f32, told: impl Fn(PreviewAct) + Clone + 'static) -> Div {
    let buttons = matches!(p, Preview::Offer(_, of) if !matches!(of, Offer::Getting(_)));
    let shown = Shown::in_room(f32::from(at.size.height) - 2.0 * MARGIN - if buttons { APART + question::BUTTON } else { 0.0 });
    let (file, says, first): (Vec<Div>, Vec<Div>, _) = match p {
        Preview::Window => (vec![], vec![], None),
        Preview::Nothing => (vec![], vec![words(tr!("选中文件时在这里预览", "Select a file to preview it here"), SAYS, 2, t.secondary.into()).debug_selector(|| "ft-preview-nothing".into())], None),
        Preview::Reading(file) => (card(file, false, shown, t, scale), vec![words(tr!("正在读取", "Loading"), SAYS, 1, t.secondary.into()).debug_selector(|| "ft-preview-reading".into())], None),
        Preview::Trouble(file, why) => (card(file, true, shown, t, scale), vec![words(why, SAYS, 6, t.text.into()).debug_selector(|| "ft-preview-why".into())], None),
        Preview::Offer(file, of) => {
            let (says, first) = offer(of, still, t);
            (card(file, true, shown, t, scale), says, first)
        }
    };
    let apart = !file.is_empty() && !says.is_empty();
    let buttons = first.map(|first| {
        let press = |act: PreviewAct| {
            let told = told.clone();
            move |_: &gpui::ClickEvent, _: &mut gpui::Window, _: &mut gpui::App| told(act)
        };
        div()
            .flex_none()
            .mt(px(APART))
            .flex()
            .gap(px(6.0))
            .child(question::button("ft-preview-decline", tr!("不用了", "No Thanks"), false, t).debug_selector(|| "ft-preview-decline".into()).on_click(press(PreviewAct::Decline)))
            .child(question::button("ft-preview-take", first, true, t).debug_selector(|| "ft-preview-take".into()).on_click(press(PreviewAct::Take)))
    });
    let column = || div().w_full().flex().flex_col().items_center();
    let pane = div()
        .debug_selector(|| "ft-preview".into())
        .absolute()
        .left(at.left())
        .top(at.top())
        .w(at.size.width)
        .h(at.size.height)
        .overflow_hidden()
        .rounded(px(glass::ROW_RADIUS))
        .bg(t.raised)
        .px(px(PAD))
        .py(px(MARGIN))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .text_center()
        // In a low window the words are cut, and the buttons are there.
        .child(column().min_h_0().overflow_hidden().children(file).child(column().max_w(px(WIDEST)).flex_none().when(apart, |d| d.mt(px(APART))).children(says)))
        .children(buttons);
    let line = div().absolute().left(at.left() - px(MARGIN)).top_0().w(px(1.0)).h(at.bottom() + px(MARGIN)).bg(t.line);
    div().absolute().top_0().left_0().size_full().overflow_hidden().child(line).child(pane)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_place_has_what_the_lines_and_the_bar_leave() {
        assert_eq!(place(1120.0, 568.0, 40.0), Bounds::new(point(px(648.0), px(8.0)), size(px(464.0), px(512.0))));
        assert_eq!(place(1120.0, 568.0, 120.0).size, size(px(464.0), px(432.0)));
        for (w, h) in [(0.0, 0.0), (640.0, 48.0), (655.0, 55.0), (1120.0, 40.0), (300.0, 568.0)] {
            let at = place(w, h, 40.0).size;
            assert!(at.width >= px(0.0) && at.height >= px(0.0) && (at.width == px(0.0) || at.height == px(0.0)), "{w} by {h}: {at:?}");
        }
    }
}
