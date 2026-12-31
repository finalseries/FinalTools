//! What the user has in front of them, and the content rules of spec 2.2 as data.

use std::fmt;
use std::ops::RangeInclusive;

use crate::recognize::{recognize_path, recognize_url, PathForm};
use crate::sum::{reckon, Sum};

/// One attached file or folder. The caller reads its kind if it knows it; this crate never touches the disk
/// (REQ-310). Its `Debug` shows the kind, never the path.
#[derive(Clone, PartialEq, Eq)]
pub struct FileRef {
    pub path: String,
    pub kind: ItemKind,
}

impl fmt::Debug for FileRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "FileRef({:?})", self.kind)
    }
}

/// What an attached item is. `Unknown` is read only when an action runs; it satisfies [`FileKind::Any`] only
/// (spec 2.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemKind {
    File,
    Folder,
    Unknown,
}

/// Why a file manager window gave no folder (REQ-331).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unread {
    /// It shows a place with no file-system path, or its view could not be read.
    NoPath,
    /// It has several tabs, and which one is in front cannot be told.
    SeveralTabs,
    /// File Explorer did not answer in time.
    NoAnswer,
    /// The window closed, or was handed to another thread, while it was read.
    Gone,
}

/// 附带内容: shown as a chip in the input (REQ-325, REQ-328). `Files` with an empty list counts as nothing
/// attached.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Attached {
    Text(String),
    Files(Vec<FileRef>),
}

/// 呼出前窗口: the window in front at summon.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrontWindow {
    /// The program's file name, such as `explorer.exe`.
    pub program: String,
    pub kind: WindowKind,
}

/// Its `Debug` shows whether a folder was read, never the folder.
#[derive(Clone, PartialEq, Eq)]
pub enum WindowKind {
    /// A file manager window and the folder it showed when read (REQ-331).
    FileManager { folder: Result<String, Unread> },
    Other,
}

impl fmt::Debug for WindowKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WindowKind::FileManager { folder: Ok(_) } => write!(f, "FileManager(folder)"),
            WindowKind::FileManager { folder: Err(u) } => write!(f, "FileManager({u:?})"),
            WindowKind::Other => write!(f, "Other"),
        }
    }
}

/// Everything the rules can look at, gathered by the caller at summon and on each keystroke.
#[derive(Clone, Copy, Debug)]
pub struct Context<'a> {
    pub attached: Option<&'a Attached>,
    /// The text in the input box, as typed.
    pub typed: &'a str,
    pub window: Option<&'a FrontWindow>,
}

/// What a content action accepts (spec 2.2). An action appears when any one of its rules holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Rule {
    /// Text trimmed of white space (REQ-310), with its length in characters (Unicode scalar values).
    Text { chars: RangeInclusive<usize>, form: TextForm },
    /// Attached files: their number, and what every one of them must be.
    Files { count: RangeInclusive<usize>, kind: FileKind, extensions: &'static [&'static str] },
    /// Text as it is, with the white space around it, of at most so many bytes, each line break counted as one (11's
    /// REQ-1104). White space alone is no text.
    Whole { bytes: usize },
    /// The front window. `programs` empty means any program.
    Window { file_manager: bool, programs: &'static [&'static str] },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextForm {
    Any,
    /// REQ-316.
    Url,
    /// REQ-318.
    Path,
    /// REQ-338.
    Sum,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    Any,
    Files,
    Folders,
}

/// The content each kind of rule sees once REQ-309 has decided which content counts.
#[derive(Clone, Copy, Default)]
pub(crate) struct Facts<'a> {
    pub text: Option<&'a str>,
    /// `text` before it was trimmed.
    pub whole: Option<&'a str>,
    pub files: Option<&'a [FileRef]>,
    pub window: Option<&'a FrontWindow>,
}

/// The content a rule held on, with what recognition found in it.
pub(crate) enum Selected<'a> {
    Text(&'a str),
    Whole(&'a str),
    Url(String),
    Path(PathForm, &'a str),
    Sum(Sum),
    Files(&'a [FileRef]),
    Window(&'a FrontWindow),
}

impl Context<'_> {
    /// What is attached. An empty list of files is nothing attached.
    pub(crate) fn attachment(&self) -> Option<&Attached> {
        self.attached.filter(|a| !matches!(a, Attached::Files(files) if files.is_empty()))
    }

    /// The typed text trimmed, or `None` when nothing but white space was typed.
    pub(crate) fn query(&self) -> Option<&str> {
        non_empty(self.typed.trim())
    }

    /// REQ-309: attached files silence text rules; attached text replaces the typed text; window rules hold
    /// only with nothing attached.
    pub(crate) fn facts(&self) -> Facts<'_> {
        match self.attachment() {
            Some(Attached::Files(files)) => Facts { files: Some(files), ..Facts::default() },
            Some(Attached::Text(text)) => Facts { text: non_empty(text.trim()), whole: Some(text), ..Facts::default() },
            None => Facts { text: self.query(), whole: Some(self.typed), files: None, window: self.window },
        }
    }
}

fn non_empty(text: &str) -> Option<&str> {
    (!text.is_empty()).then_some(text)
}

fn chars_in_range(text: &str, range: &RangeInclusive<usize>) -> bool {
    // Each Unicode scalar occupies one to four UTF-8 bytes.
    let min = text.len().div_ceil(4);
    let max = text.len();
    if min > *range.end() || max < *range.start() {
        return false;
    }
    (range.contains(&min) && range.contains(&max)) || range.contains(&text.chars().count())
}

impl Rule {
    /// Whether this rule holds for what the user has in front of them.
    pub fn holds(&self, cx: &Context) -> bool {
        self.select(&cx.facts()).is_some()
    }

    pub(crate) fn select<'a>(&self, facts: &Facts<'a>) -> Option<Selected<'a>> {
        match self {
            Rule::Text { chars, form } => {
                let text = facts.text.filter(|t| chars_in_range(t, chars))?;
                match form {
                    TextForm::Any => Some(Selected::Text(text)),
                    TextForm::Url => recognize_url(text).map(Selected::Url),
                    TextForm::Path => recognize_path(text).map(|f| Selected::Path(f, text)),
                    TextForm::Sum => reckon(text).map(Selected::Sum),
                }
            }
            Rule::Whole { bytes } => {
                facts.text?;
                let text = facts.whole?;
                // Each CRLF saves one byte, so the counted size is at least half the raw length.
                let fits = text.len() <= *bytes
                    || (text.len().div_ceil(2) <= *bytes && text.len() - text.matches("\r\n").count() <= *bytes);
                fits.then_some(Selected::Whole(text))
            }
            Rule::Files { count, kind, extensions } => {
                let files = facts.files.filter(|fs| count.contains(&fs.len()))?;
                let accepts = |f: &FileRef| {
                    let kind_ok = match kind {
                        FileKind::Any => true,
                        FileKind::Files => f.kind == ItemKind::File,
                        FileKind::Folders => f.kind == ItemKind::Folder,
                    };
                    kind_ok && (extensions.is_empty() || extension(&f.path).is_some_and(|e| in_list(e, extensions)))
                };
                files.iter().all(accepts).then_some(Selected::Files(files))
            }
            Rule::Window { file_manager, programs } => {
                let w = facts.window?;
                let kind_ok = !file_manager || matches!(w.kind, WindowKind::FileManager { .. });
                let program_ok = programs.is_empty() || in_list(&w.program, programs);
                (kind_ok && program_ok).then_some(Selected::Window(w))
            }
        }
    }
}

/// The text after the last `.` of the last path component, if any.
fn extension(path: &str) -> Option<&str> {
    let name = path.rsplit(['\\', '/']).next()?;
    name.rsplit_once('.').map(|(_, ext)| ext)
}

/// Case-insensitive membership (spec 2.2).
fn in_list(value: &str, list: &[&str]) -> bool {
    let value = value.to_lowercase();
    list.iter().any(|item| item.to_lowercase() == value)
}
