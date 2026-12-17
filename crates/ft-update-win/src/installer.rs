//! Starting the downloaded installer: a plain process start with the silent command line of
//! [`ft_update_core::installer::args`]. Nothing is waited for: the installer closes FinalTools itself (its `[Code]`
//! posts `WM_CLOSE` to the launcher window) and starts the new version at its end.

use std::path::Path;
use std::process::Command;

/// Starts `setup` with its log at `log`; the new process's id.
pub fn start(setup: &Path, log: &Path) -> std::io::Result<u32> {
    Command::new(setup).args(ft_update_core::installer::args(log)).spawn().map(|child| child.id())
}
