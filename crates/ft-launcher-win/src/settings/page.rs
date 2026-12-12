//! The pages of the settings window: which exist and in what order, what they show, and the one shown now. A page is
//! a variant, so a new page makes the compiler list every match that must learn it.

use ft_launcher_core::settings::Settings;
use ft_prefs_core::fields::{LauncherField, LimitField};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::HFONT;

use super::launcher::{self, Reason, Said};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageId {
    Launcher,
}

impl PageId {
    /// The page list's order; the first shows when the window opens (REQ-403).
    pub const ALL: &'static [PageId] = &[PageId::Launcher];

    pub fn title(self) -> &'static str {
        match self {
            PageId::Launcher => "输入窗",
        }
    }
}

/// What the pages show: the values in effect. Later groups add their own.
#[derive(Clone, Debug, PartialEq)]
pub struct Current {
    pub launcher: Settings,
}

/// The page shown now: its controls.
#[derive(Clone, Copy, Debug)]
pub enum Page {
    Launcher(launcher::Page),
}

impl Page {
    pub fn create(id: PageId, host: HWND, now: &Current) -> Option<Page> {
        match id {
            PageId::Launcher => launcher::Page::create(host, &now.launcher).map(Page::Launcher),
        }
    }

    pub fn id(&self) -> PageId {
        match self {
            Page::Launcher(_) => PageId::Launcher,
        }
    }

    pub fn all(&self) -> Vec<HWND> {
        match self {
            Page::Launcher(p) => p.all().to_vec(),
        }
    }

    pub fn framed(&self) -> Vec<HWND> {
        match self {
            Page::Launcher(p) => p.framed().to_vec(),
        }
    }

    pub fn set_font(&self, font: HFONT, dpi: u32) {
        match self {
            Page::Launcher(p) => p.set_font(font, dpi),
        }
    }

    pub fn layout(&self, dpi: u32, width: i32, scroll: i32) -> i32 {
        match self {
            Page::Launcher(p) => p.layout(dpi, width, scroll),
        }
    }

    pub fn command(&self, id: u16, code: u32) -> Said {
        match self {
            Page::Launcher(p) => p.command(id, code),
        }
    }

    pub fn number_field(&self, hwnd: HWND) -> Option<LimitField> {
        match self {
            Page::Launcher(p) => p.number_field(hwnd),
        }
    }

    pub fn field_control(&self, f: LimitField) -> HWND {
        match self {
            Page::Launcher(p) => p.field_control(f),
        }
    }

    pub fn text(&self, f: LimitField) -> String {
        match self {
            Page::Launcher(p) => p.text(f),
        }
    }

    pub fn role(&self, h: HWND) -> launcher::Role {
        match self {
            Page::Launcher(p) => p.role(h),
        }
    }

    pub fn first_focus(&self) -> HWND {
        match self {
            Page::Launcher(p) => p.first_focus(),
        }
    }

    pub fn refresh(&self, before: &Current, now: &Current, keep: impl Fn(LauncherField) -> bool) {
        match self {
            Page::Launcher(p) => p.refresh(&before.launcher, &now.launcher, keep),
        }
    }

    pub fn show(&self, f: LauncherField, now: &Current, reason: Reason) {
        match self {
            Page::Launcher(p) => p.show(f, &now.launcher, reason),
        }
    }

    pub fn shows_reason(&self, f: LauncherField) -> bool {
        match self {
            Page::Launcher(p) => p.shows_reason(f),
        }
    }

    pub fn control(&self, f: LauncherField) -> HWND {
        match self {
            Page::Launcher(p) => p.control(f),
        }
    }

    pub fn reason_line(&self, f: LauncherField) -> HWND {
        match self {
            Page::Launcher(p) => p.reason_line(f),
        }
    }

    pub fn destroy(&self) {
        match self {
            Page::Launcher(p) => p.destroy(),
        }
    }
}
