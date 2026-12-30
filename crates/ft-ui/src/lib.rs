//! FinalTools' windows, drawn with GPUI. This crate holds pictures only: what a window shows is asked of its host,
//! and what the person does in it is told to its host. The hosts live with the system services (`ft-launcher-win`).
//!
//! GPUI owns the main thread's message loop. [`run`] starts it; windows of other kinds made on the same thread get
//! their messages from that loop too.

pub mod album;
mod bar;
mod blocks;
mod slide;
pub mod centre;
pub mod footer;
pub mod gauge;
mod glow;
mod glass;
pub mod history_window;
pub mod input_window;
pub mod listing;
pub mod moving;
mod native;
pub mod note_editor;
pub mod notes_window;
pub mod own_picture;
pub mod pace;
pub mod picture;
pub mod picture_view;
pub mod plugin_panel;
pub mod scenery;
pub mod setup_window;
pub mod strip;
pub mod text_field;
pub mod theme;

pub use gpui;

use std::rc::Rc;

use gpui::{App, Application, QuitMode};

/// Runs GPUI on this thread until the thread's message loop ends (a quit message). `start` runs once, before the
/// first message is taken: it opens the windows. Closing every GPUI window does not end the program.
///
/// Returns `false`, without running `start`, when the Windows platform cannot be set up.
pub fn run(start: impl FnOnce(&mut App) + 'static) -> bool {
    let platform = match gpui_platform_windows::WindowsPlatform::new(false) {
        Ok(p) => Rc::new(p),
        Err(_) => return false,
    };
    Application::with_platform(platform).with_quit_mode(QuitMode::Explicit).run(move |cx| {
        theme::install(cx);
        text_field::bind_keys(cx);
        start(cx);
    });
    true
}
