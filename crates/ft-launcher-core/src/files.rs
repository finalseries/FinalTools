//! Files among the results (14-files): what the session keeps of them. The host finds them and opens them.

use std::collections::HashSet;
use std::fmt;

use ft_common::name::IndexedName;
use ft_shots_core::index::Hit;
use ft_shots_core::Place;

use crate::catalog::{class_of, LaunchTarget, TargetClass};
use crate::pathkey::PathKey;
use crate::session::Row;

/// How many files show before 显示更多文件 is chosen, and at most after that (14's REQ-1417).
pub const FEW_FILES: usize = 8;
pub const MAX_FILES: usize = 200;

/// The full path of a file as Windows has it, in UTF-16: a name need not be text. `Debug` shows nothing of it (14's
/// SAFE-1404).
#[derive(Clone, PartialEq, Eq)]
pub struct FilePath(pub Vec<u16>);

impl FilePath {
    /// To show or to copy.
    pub fn text(&self) -> String {
        String::from_utf16_lossy(&self.0)
    }
}

impl fmt::Debug for FilePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "FilePath({})", self.0.len())
    }
}

/// A file or folder among the results. It is no entry: it is never pinned, recent or learned (14's REQ-1423).
#[derive(Clone, PartialEq, Eq)]
pub struct FileRow {
    pub name: String,
    /// Character indices of the name to mark.
    pub name_marks: Vec<u32>,
    /// The path of the folder it is in.
    pub folder: String,
    pub is_folder: bool,
    /// When it changed last, in seconds since 1601, where it is among the results for that (14's REQ-1451).
    pub changed: Option<u64>,
    pub path: FilePath,
}

impl fmt::Debug for FileRow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "FileRow({} chars)", self.name.chars().count())
    }
}

/// The menu of a file (14's REQ-1422), in this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileItem {
    OpenLocation,
    RunAsAdmin,
    CopyPath,
    AddUserItem,
    /// 预览文件 (REQ-1441), for all of them: shown beside the results from now on, or no more.
    Preview(bool),
    /// 信息, for all of them as well: right of the preview from now on, or no more. Not without a preview.
    Info(bool),
}

impl FileRow {
    /// What the file itself has.
    pub fn menu(&self) -> Vec<FileItem> {
        let exe = !self.is_folder && class_of(&self.name) == TargetClass::Exe;
        // A path that is no text would be another one when copied or stored.
        let text = String::from_utf16(&self.path.0).is_ok();
        let offered = |i: &FileItem| match i {
            FileItem::OpenLocation => true,
            FileItem::RunAsAdmin => exe,
            FileItem::CopyPath | FileItem::AddUserItem => text,
            FileItem::Preview(_) | FileItem::Info(_) => false,
        };
        [FileItem::OpenLocation, FileItem::RunAsAdmin, FileItem::CopyPath, FileItem::AddUserItem].into_iter().filter(offered).collect()
    }
}

/// What to do with a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileUse {
    Open,
    RunAsAdmin,
    OpenLocation,
}

/// The files that were found for the text in the box.
#[derive(Clone, Debug)]
pub(crate) struct FilesFound {
    /// They were asked for after 显示更多文件.
    pub all: bool,
    pub total: u64,
    pub files: Vec<FileRow>,
}

/// What of them shows.
#[derive(Default)]
pub(crate) struct FilesShown {
    pub files: Vec<FileRow>,
    /// How many were found, also those that show as entries: of the ones not given here nobody could tell.
    pub total: u64,
    pub more: bool,
    /// How many of those that were found show above them as something of 15 (its 1.3).
    pub as_shots: usize,
}

impl FilesFound {
    /// Those that no entry and none of `shots` shows already, without those that turned out to be gone.
    pub fn beside<'a>(&self, entries: &[Row], shots: impl Iterator<Item = &'a Hit>, gone: impl Fn(&FilePath) -> bool) -> FilesShown {
        let mut known = HashSet::new();
        for e in entries.iter().map(|r| &r.entry) {
            known.extend(e.location.as_deref().map(PathKey::from_windows_path));
            if let LaunchTarget::ShellFile { file, .. } = &e.launch {
                known.insert(PathKey::from_windows_path(file));
            }
        }
        // An entry's path is text, so a path that is none is another one.
        let shows = |f: &FileRow| String::from_utf16(&f.path.0).is_ok_and(|p| known.contains(&PathKey::from_windows_path(&p)));
        let there: Vec<&FileRow> = self.files.iter().filter(|f| !gone(&f.path)).collect();
        let total = self.total.saturating_sub((self.files.len() - there.len()) as u64);
        let shot = Shown::of(shots);
        let (as_shots, others): (Vec<&FileRow>, Vec<&FileRow>) = there.iter().partition(|f| shot.has(f));
        let as_shots = as_shots.len();
        let mut files: Vec<FileRow> = others.into_iter().filter(|f| known.is_empty() || !shows(f)).cloned().collect();
        let others = total.saturating_sub((there.len() - files.len()) as u64);
        files.truncate(if self.all { MAX_FILES } else { FEW_FILES });
        let more = !self.all && others > files.len() as u64;
        FilesShown { files, total, more, as_shots }
    }
}

/// Whether both are the same file: as Windows compares paths where they are text, as they are elsewhere.
pub(crate) fn same_path(a: &[u16], b: &[u16]) -> bool {
    let key = |p: &[u16]| String::from_utf16(p).ok().map(|p| PathKey::from_windows_path(&p));
    a == b || key(a).is_some_and(|a| Some(a) == key(b))
}

/// The paths of those of 15 that show: as they are, and as Windows compares them where they are text.
#[derive(Default)]
struct Shown<'a> {
    exact: HashSet<&'a [u16]>,
    texts: HashSet<PathKey>,
}

impl<'a> Shown<'a> {
    fn of(shots: impl Iterator<Item = &'a Hit>) -> Shown<'a> {
        let mut shown = Shown::default();
        for h in shots {
            if let Place::File(path) = &h.place {
                shown.exact.insert(path);
                shown.texts.extend(String::from_utf16(path).ok().map(|p| PathKey::from_windows_path(&p)));
            }
        }
        shown
    }

    fn has(&self, f: &FileRow) -> bool {
        !self.exact.is_empty()
            && (self.exact.contains(&*f.path.0) || String::from_utf16(&f.path.0).is_ok_and(|p| self.texts.contains(&PathKey::from_windows_path(&p))))
    }
}

/// How many are asked for beside this many entries, each of which may be one of the files (14's REQ-1420). Among the first
/// there is one more than shows, so that 显示更多文件 stands only where it has something to show.
pub(crate) fn wanted(all: bool, entries: usize) -> usize {
    entries + if all { MAX_FILES } else { FEW_FILES + 1 }
}

/// Files are looked for from two characters on, or for one with a reading (14's REQ-1413).
pub(crate) fn is_enough(text: &str) -> bool {
    let text = text.trim();
    text.chars().nth(1).is_some() || IndexedName::new(text).chars.iter().any(|c| c.is_han())
}
