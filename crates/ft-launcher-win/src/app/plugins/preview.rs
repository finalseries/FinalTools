//! The plug-in that shows the selected file beside the results (`docs/14-files/design.md`, section 14): which one it is, its
//! process while something is to be seen, and what came of the file it was given last.

use super::*;

/// Whether there is a plug-in that shows files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Previewer {
    Here,
    /// Installed and switched off.
    Off(String),
    /// Installed, and made for another FinalTools or from before it could.
    Old(String),
    Missing,
}

/// What came of the file that is wanted now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shows {
    /// None is wanted.
    Nothing,
    /// There is nothing of it yet, since then.
    Waits(Instant),
    /// This window shows it.
    Window(Hosted),
    /// It is not to be seen, for this reason.
    Trouble(String),
}

impl Plugins {
    pub fn previewer(&self) -> Previewer {
        Previewer::Missing
    }

    /// The file, or the folder, at this path is to be seen now; none: nothing is any more.
    pub fn preview(&mut self, _file: Option<(bool, Vec<u16>)>) {}

    pub fn preview_shows(&self) -> Shows {
        Shows::Nothing
    }
}
