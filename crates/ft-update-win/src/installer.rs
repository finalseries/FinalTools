//! Starting the downloaded installer: a plain process start with the silent command line of
//! [`ft_update_core::installer::args`]. Nothing is waited for: the installer closes FinalTools itself (its `[Code]`
//! posts `WM_CLOSE` to the launcher window) and starts the new version at its end, unless it was started as
//! FinalTools exits ([`start_at_exit`]), when it is told not to.

use std::path::Path;
use std::process::{Child, Command};

/// Starts `setup` with its log at `log`; the new process, which goes on when this is dropped.
pub fn start(setup: &Path, log: &Path) -> std::io::Result<Child> {
    Command::new(setup).args(ft_update_core::installer::args(log)).spawn()
}

/// Starts `setup` as FinalTools exits: silent, and with `/NOSTART=1`, so the new version is not started afterwards.
pub fn start_at_exit(setup: &Path, log: &Path) -> std::io::Result<u32> {
    Command::new(setup).args(ft_update_core::installer::args_at_exit(log)).spawn().map(|child| child.id())
}
