//! What is left of the old Direct2D drawing: the font and the icon size the Win32 windows that remain share. The
//! input window and the clipboard history's window are drawn by `ft-ui`.

use windows::core::{w, PCWSTR};

/// The font of every text the Win32 windows draw.
pub const FONT: PCWSTR = w!("Microsoft YaHei UI");
/// An entry's icon, in logical units.
pub const ICON_DIP: u32 = 32;
