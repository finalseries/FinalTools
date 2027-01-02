//! Windows adapters for the launcher.

mod account;
pub mod app;
mod backup_dialogs;
/// Compile-time base64, for the committed brand assets.
pub mod base64;
pub mod centre;
pub mod composio;
mod backup_disk;
pub mod copy;
pub mod dialogs;
pub mod files;
pub mod front;
pub mod give;
pub mod guard;
pub mod hotkeys;
pub mod history;
pub mod icons;
pub mod indexer;
mod language;
pub mod info;
pub mod instance;
pub mod launch;
pub mod live;
pub mod logo;
mod menu_frame;
pub mod paste_slot;
pub mod picker;
pub mod monitors;
pub mod on_top;
mod sealed;
pub mod shots;
pub mod snip;
pub mod sources;
pub mod startup;
pub mod storage;
pub mod takeback;
pub mod wintap;
pub mod theme;
pub mod tool;
pub mod tray;
pub mod tray_icon;

pub use ft_win_common::util;

/// Test builds only: the `windows` crate, for the probe and the desktop tests.
#[cfg(feature = "desktop-tests")]
pub use windows;
