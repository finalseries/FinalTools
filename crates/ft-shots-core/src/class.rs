//! What is a screenshot or a recording (REQ-1508 to REQ-1511): decided from where a picture comes from, never from what
//! it looks like.

use crate::record::Own;
use crate::{Place, TextKey, Time};

/// Which of the places of REQ-1503 it was found in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Folder {
    /// Only through its own record.
    Elsewhere,
    /// The Screenshots folder of Windows.
    WindowsShots,
    /// Where Windows puts screen recordings, and the Captures folder of the Game Bar.
    WindowsFilms,
    /// 保存文件夹
    Saved,
    /// 录屏文件夹
    SavedFilms,
    /// One the person added, or a folder in it.
    Added,
    /// The clipboard history.
    Clipboard,
}

/// What is known of a picture or a film before it is decided what it is.
#[derive(Clone)]
pub struct Facts {
    pub place: Place,
    pub folder: Folder,
    /// The name of the file; empty for an item of the clipboard history.
    pub name: String,
    /// When the own record says it was made; else when the file was made or the picture was copied.
    pub at: Time,
    pub film: bool,
    /// Pixels, where they are known.
    pub size: Option<(u32, u32)>,
    pub own: Option<Own>,
    /// The program that was in use.
    pub program: Option<String>,
    /// The file name of the program that wrote it to the clipboard, such as `SnippingTool.exe`.
    pub writer: Option<String>,
    /// Copied from a web page.
    pub web: bool,
    /// Marked as downloaded.
    pub downloaded: bool,
    /// Only in the cloud: never opened (REQ-1524).
    pub online_only: bool,
    pub text: TextKey,
}
