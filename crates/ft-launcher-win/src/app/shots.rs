//! Screenshots and recordings among the results (15-shots): what the session asks goes to the thread that finds them, and
//! what that says comes back here.

use ft_shots_core::{Class, Place};
use ft_ui::picture::Picture;

/// What the screenshot extension just made (15's REQ-1505).
#[allow(dead_code)]
pub(super) struct Made {
    pub class: Class,
    pub at: ft_shots_core::Time,
    /// The program that was in use.
    pub program: Option<String>,
    pub length_ms: Option<u32>,
    pub out: Out,
}

#[allow(dead_code)]
pub(super) enum Out {
    /// The full path of the file.
    Saved(Vec<u16>),
    /// Copied: the sequence number of the clipboard right after.
    Copied { seq: u32 },
}

#[allow(dead_code)]
pub(super) fn made(_: Made) {}

pub(super) fn find(_id: u64, _text: String, _all: bool) {}

pub(super) fn gone(_: Place) {}

/// The thumbnail at a size in pixels, where it is ready. When it is not, it is made, and the window is drawn again then.
#[allow(dead_code)]
pub(super) fn thumb(_: &Place, _width: u32, _height: u32) -> Option<Picture> {
    None
}
