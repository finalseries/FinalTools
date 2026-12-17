//! Windows adapters for the launcher.

pub mod app;
mod backup_dialogs;
/// Compile-time base64, for the committed brand assets.
pub mod base64;
mod backup_disk;
pub mod copy;
pub mod dialogs;
pub mod front;
pub mod guard;
pub mod hotkeys;
pub mod history;
pub mod icons;
pub mod indexer;
pub mod info;
pub mod instance;
pub mod launch;
pub mod live;
pub mod logo;
pub mod paste_slot;
pub mod picker;
/// Test builds only: where the process's private bytes are, for the memory measurement.
#[cfg(feature = "desktop-tests")]
pub mod memprobe;
pub mod monitors;
pub mod render;
pub mod settings;
pub mod sources;
pub mod startup;
pub mod storage;
pub mod theme;
pub mod tool;
pub mod tray;
pub mod tray_icon;

pub use ft_win_common::util;

/// Test builds only: the `windows` crate, for the probe and the desktop tests.
#[cfg(feature = "desktop-tests")]
pub use windows;
