//! The place beside the lines where the selected file is shown (14, section 2.6). What a file looks like is drawn by a plug-in, in a
//! window of its own that the host puts over [`place`]; here is what is under that window, and what stands there without one.

use gpui::{Bounds, Pixels};

use crate::picture::Picture;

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

/// Where the plug-in's window stands in an input window `width` by `height` whose bar and question take `foot` at the bottom, in
/// logical units. Inside the window's own edges, with a margin.
pub fn place(width: f32, height: f32, foot: f32) -> Bounds<Pixels> {
    let _ = (width, height, foot);
    todo!("the interface's part")
}
