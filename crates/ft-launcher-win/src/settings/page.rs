//! The pages of the settings window: which exist and in what order, what they show, and the one shown now. A page is
//! a variant, so a new page makes the compiler list every match that must learn it.

use ft_launcher_core::settings::Settings;
use ft_prefs_core::fields::{LauncherField, LimitField};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::HFONT;

use super::appearance::{self, AppearanceNow, AppearanceSaid};
use super::commands::{self, CommandsSaid};
use super::general::{self, GeneralEdit, GeneralNow};
use super::hotkeys::{self, HotkeysNow, HotkeysSaid};
use super::launcher::{self, Reason, Said};
use super::quiet::{self, QuietNow, QuietSaid};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageId {
    /// 04's own general page (REQ-403): 开机启动 and 托盘图标.
    General,
    Launcher,
    /// 04's 外观 page (REQ-412, REQ-413).
    Appearance,
    /// 04's 快捷键 page (REQ-414 to REQ-416).
    Hotkeys,
    /// 04's 指令 page (REQ-424 to REQ-427).
    Commands,
    /// 04's 免打扰 page (REQ-420 to REQ-422), sixth, after 指令 (decisions.md, page order: each PR appends its pages).
    Quiet,
}

impl PageId {
    /// The page list's order; the first shows when the window opens (REQ-403). The window lists 常规 only when the
    /// app installed its hooks ([`super::pages_shown`]).
    pub const ALL: &'static [PageId] = &[PageId::General, PageId::Launcher, PageId::Appearance, PageId::Hotkeys, PageId::Commands, PageId::Quiet];

    pub fn title(self) -> &'static str {
        match self {
            PageId::General => "常规",
            PageId::Launcher => "输入窗",
            PageId::Appearance => "外观",
            PageId::Hotkeys => "快捷键",
            PageId::Commands => ft_prefs_core::commands::text::TITLE,
            PageId::Quiet => quiet::text::TITLE,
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
    General(general::Page),
    Launcher(launcher::Page),
    Appearance(appearance::Page),
    Hotkeys(hotkeys::Page),
    Commands(commands::Page),
    Quiet(quiet::Page),
}

impl Page {
    /// `general` is what the 常规 page shows; `None` when the app installed no hooks, and then that page is not made.
    pub fn create(
        id: PageId,
        host: HWND,
        now: &Current,
        general: Option<&GeneralNow>,
        appearance: Option<&AppearanceNow>,
        hotkeys: Option<&HotkeysNow>,
        quiet: Option<&QuietNow>,
    ) -> Option<Page> {
        match id {
            PageId::Quiet => quiet::Page::create(host, quiet?).map(Page::Quiet),
            PageId::Hotkeys => hotkeys::Page::create(host, hotkeys?).map(Page::Hotkeys),
            PageId::Commands => commands::Page::create(host).map(Page::Commands),
            PageId::General => general::Page::create(host, general?).map(Page::General),
            PageId::Appearance => appearance::Page::create(host, appearance?).map(Page::Appearance),
            PageId::Launcher => launcher::Page::create(host, &now.launcher).map(Page::Launcher),
        }
    }

    pub fn id(&self) -> PageId {
        match self {
            Page::General(_) => PageId::General,
            Page::Launcher(_) => PageId::Launcher,
            Page::Appearance(_) => PageId::Appearance,
            Page::Hotkeys(_) => PageId::Hotkeys,
            Page::Commands(_) => PageId::Commands,
            Page::Quiet(_) => PageId::Quiet,
        }
    }

    pub fn all(&self) -> Vec<HWND> {
        match self {
            Page::General(p) => p.all().to_vec(),
            Page::Launcher(p) => p.all().to_vec(),
            Page::Appearance(p) => p.all().to_vec(),
            Page::Hotkeys(p) => p.all().to_vec(),
            Page::Commands(p) => p.all().to_vec(),
            Page::Quiet(p) => p.all().to_vec(),
        }
    }

    pub fn framed(&self) -> Vec<HWND> {
        match self {
            Page::General(_) => Vec::new(),
            Page::Launcher(p) => p.framed().to_vec(),
            Page::Appearance(p) => p.framed().to_vec(),
            Page::Hotkeys(p) => p.framed().to_vec(),
            Page::Commands(p) => p.framed().to_vec(),
            Page::Quiet(p) => p.framed().to_vec(),
        }
    }

    pub fn set_font(&self, font: HFONT, dpi: u32) {
        match self {
            Page::General(p) => p.set_font(font),
            Page::Launcher(p) => p.set_font(font, dpi),
            Page::Appearance(p) => p.set_font(font, dpi),
            Page::Hotkeys(p) => p.set_font(font, dpi),
            Page::Commands(p) => p.set_font(font, dpi),
            Page::Quiet(p) => p.set_font(font, dpi),
        }
    }

    pub fn layout(&self, dpi: u32, width: i32, scroll: i32) -> i32 {
        match self {
            Page::General(p) => p.layout(dpi, width, scroll),
            Page::Launcher(p) => p.layout(dpi, width, scroll),
            Page::Appearance(p) => p.layout(dpi, width, scroll),
            Page::Hotkeys(p) => p.layout(dpi, width, scroll),
            Page::Commands(p) => p.layout(dpi, width, scroll),
            Page::Quiet(p) => p.layout(dpi, width, scroll),
        }
    }

    /// What a notification means for the 输入窗 page's waiting changes; nothing from the 常规 page.
    pub fn command(&self, id: u16, code: u32) -> Said {
        match self {
            Page::General(_) | Page::Appearance(_) | Page::Hotkeys(_) | Page::Commands(_) | Page::Quiet(_) => Said::Nothing,
            Page::Launcher(p) => p.command(id, code),
        }
    }

    /// A notification on the 免打扰 page; `None` from the other pages.
    pub fn quiet_command(&self, id: u16, code: u32) -> Option<QuietSaid> {
        match self {
            Page::Quiet(p) => Some(p.command(id, code)),
            _ => None,
        }
    }

    /// A notification on the 外观 page; `None` from the other pages.
    pub fn appearance_command(&self, id: u16, code: u32, now: &AppearanceNow) -> Option<AppearanceSaid> {
        match self {
            Page::Appearance(p) => Some(p.command(id, code, now)),
            _ => None,
        }
    }

    /// A notification on the 快捷键 page; `None` from the other pages.
    pub fn hotkeys_command(&self, id: u16, code: u32) -> Option<HotkeysSaid> {
        match self {
            Page::Hotkeys(p) => Some(p.command(id, code)),
            _ => None,
        }
    }

    /// A notification on the 指令 page; `None` from the other pages.
    pub fn commands_command(&self, id: u16, code: u32) -> Option<CommandsSaid> {
        match self {
            Page::Commands(p) if commands::Page::owns(id) => Some(p.command(id, code)),
            _ => None,
        }
    }

    /// A click on one of the 常规 page's switches; `None` from the 输入窗 page.
    pub fn general_command(&self, id: u16, code: u32) -> Option<GeneralEdit> {
        match self {
            Page::General(p) => p.command(id, code),
            Page::Launcher(_) | Page::Appearance(_) | Page::Hotkeys(_) | Page::Commands(_) | Page::Quiet(_) => None,
        }
    }

    /// The 常规 page shows `now`; the 输入窗 page is left alone.
    pub fn refresh_general(&self, now: &GeneralNow) {
        if let Page::General(p) = self {
            p.refresh(now);
        }
    }

    pub fn number_field(&self, hwnd: HWND) -> Option<LimitField> {
        match self {
            Page::General(_) | Page::Appearance(_) | Page::Hotkeys(_) | Page::Commands(_) | Page::Quiet(_) => None,
            Page::Launcher(p) => p.number_field(hwnd),
        }
    }

    pub fn field_control(&self, f: LimitField) -> HWND {
        match self {
            Page::General(_) | Page::Appearance(_) | Page::Hotkeys(_) | Page::Commands(_) | Page::Quiet(_) => HWND::default(),
            Page::Launcher(p) => p.field_control(f),
        }
    }

    pub fn text(&self, f: LimitField) -> String {
        match self {
            Page::General(_) | Page::Appearance(_) | Page::Hotkeys(_) | Page::Commands(_) | Page::Quiet(_) => String::new(),
            Page::Launcher(p) => p.text(f),
        }
    }

    pub fn role(&self, h: HWND) -> launcher::Role {
        match self {
            Page::General(p) => p.role(h),
            Page::Appearance(p) => p.role(h),
            Page::Hotkeys(p) => p.role(h),
            Page::Commands(p) => p.role(h),
            Page::Quiet(p) => p.role(h),
            Page::Launcher(p) => p.role(h),
        }
    }

    pub fn first_focus(&self) -> HWND {
        match self {
            Page::General(p) => p.first_focus(),
            Page::Appearance(p) => p.first_focus(),
            Page::Hotkeys(p) => p.first_focus(),
            Page::Commands(p) => p.first_focus(),
            Page::Quiet(p) => p.first_focus(),
            Page::Launcher(p) => p.first_focus(),
        }
    }

    pub fn refresh(&self, before: &Current, now: &Current, keep: impl Fn(LauncherField) -> bool) {
        match self {
            Page::General(_) | Page::Appearance(_) | Page::Hotkeys(_) | Page::Commands(_) | Page::Quiet(_) => {}
            Page::Launcher(p) => p.refresh(&before.launcher, &now.launcher, keep),
        }
    }

    pub fn show(&self, f: LauncherField, now: &Current, reason: Reason) {
        match self {
            Page::General(_) | Page::Appearance(_) | Page::Hotkeys(_) | Page::Commands(_) | Page::Quiet(_) => {}
            Page::Launcher(p) => p.show(f, &now.launcher, reason),
        }
    }

    pub fn shows_reason(&self, f: LauncherField) -> bool {
        match self {
            Page::General(_) | Page::Appearance(_) | Page::Hotkeys(_) | Page::Commands(_) | Page::Quiet(_) => false,
            Page::Launcher(p) => p.shows_reason(f),
        }
    }

    pub fn control(&self, f: LauncherField) -> HWND {
        match self {
            Page::General(_) | Page::Appearance(_) | Page::Hotkeys(_) | Page::Commands(_) | Page::Quiet(_) => HWND::default(),
            Page::Launcher(p) => p.control(f),
        }
    }

    pub fn reason_line(&self, f: LauncherField) -> HWND {
        match self {
            Page::General(_) | Page::Appearance(_) | Page::Hotkeys(_) | Page::Commands(_) | Page::Quiet(_) => HWND::default(),
            Page::Launcher(p) => p.reason_line(f),
        }
    }

    pub fn destroy(&self) {
        match self {
            Page::General(p) => p.destroy(),
            Page::Appearance(p) => p.destroy(),
            Page::Hotkeys(p) => p.destroy(),
            Page::Commands(p) => p.destroy(),
            Page::Quiet(p) => p.destroy(),
            Page::Launcher(p) => p.destroy(),
        }
    }
}
