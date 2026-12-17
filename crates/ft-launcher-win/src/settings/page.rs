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
use super::more;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageId {
    /// 04's own general page (REQ-403): 开机启动 and 托盘图标.
    General,
    Launcher,
    /// 04's 外观 page (REQ-412, REQ-413).
    Appearance,
    /// 04's 快捷键 page (REQ-414 to REQ-416).
    Hotkeys,
    /// 02's settings (REQ-428, REQ-429), on [`super::more`].
    Clipboard,
    /// 03's settings (REQ-430), on [`super::more`].
    Actions,
    /// 数据 (REQ-431, REQ-432, REQ-437), on [`super::more`].
    Data,
    /// 关于 (REQ-436), on [`super::more`].
    About,
    /// 04's 指令 page (REQ-424 to REQ-427).
    Commands,
}

impl PageId {
    /// The page list's order; the first shows when the window opens (REQ-403). The window lists 常规 only when the
    /// app installed its hooks ([`super::pages_shown`]).
    /// Main's four pages first and in their order; the pages the PRs in flight add after them (owner's ruling).
    pub const ALL: &'static [PageId] = &[
        PageId::General,
        PageId::Launcher,
        PageId::Appearance,
        PageId::Hotkeys,
        // PR 9's pages come after the earlier ones, as PR 6's 免打扰 does (its Q6), so no page's row moves.
        PageId::Clipboard,
        PageId::Actions,
        PageId::Data,
        PageId::About,
        PageId::Commands,
    ];

    pub fn title(self) -> &'static str {
        match self {
            PageId::General => "常规",
            PageId::Launcher => "输入窗",
            PageId::Appearance => "外观",
            PageId::Hotkeys => "快捷键",
            PageId::Clipboard => "剪贴板历史",
            PageId::Actions => "动作",
            PageId::Data => "数据",
            PageId::About => "关于",
            PageId::Commands => ft_prefs_core::commands::text::TITLE,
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
    /// One of PR 9's pages; its controls are [`super::more`]'s.
    Form(PageId),
    Commands(commands::Page),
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
    ) -> Option<Page> {
        match id {
            PageId::Hotkeys => hotkeys::Page::create(host, hotkeys?).map(Page::Hotkeys),
            PageId::Commands => commands::Page::create(host).map(Page::Commands),
            PageId::General => general::Page::create(host, general?).map(Page::General),
            PageId::Appearance => appearance::Page::create(host, appearance?).map(Page::Appearance),
            PageId::Launcher => launcher::Page::create(host, &now.launcher).map(Page::Launcher),
            PageId::Clipboard | PageId::Actions | PageId::Data | PageId::About => more::create(id, host).then_some(Page::Form(id)),
        }
    }

    pub fn id(&self) -> PageId {
        match self {
            Page::General(_) => PageId::General,
            Page::Launcher(_) => PageId::Launcher,
            Page::Appearance(_) => PageId::Appearance,
            Page::Hotkeys(_) => PageId::Hotkeys,
            Page::Form(id) => *id,
            Page::Commands(_) => PageId::Commands,
        }
    }

    pub fn all(&self) -> Vec<HWND> {
        match self {
            Page::General(p) => p.all().to_vec(),
            Page::Launcher(p) => p.all().to_vec(),
            Page::Appearance(p) => p.all().to_vec(),
            Page::Hotkeys(p) => p.all().to_vec(),
            Page::Form(_) => more::form_of(|f| f.all()).unwrap_or_default(),
            Page::Commands(p) => p.all().to_vec(),
        }
    }

    pub fn framed(&self) -> Vec<HWND> {
        match self {
            Page::General(_) => Vec::new(),
            Page::Launcher(p) => p.framed().to_vec(),
            Page::Appearance(p) => p.framed().to_vec(),
            Page::Hotkeys(p) => p.framed().to_vec(),
            Page::Form(_) => more::form_of(|f| f.framed()).unwrap_or_default(),
            Page::Commands(p) => p.framed().to_vec(),
        }
    }

    pub fn set_font(&self, font: HFONT, dpi: u32) {
        match self {
            Page::General(p) => p.set_font(font),
            Page::Launcher(p) => p.set_font(font, dpi),
            Page::Appearance(p) => p.set_font(font, dpi),
            Page::Hotkeys(p) => p.set_font(font, dpi),
            Page::Form(_) => {
                let _ = more::form_of(|f| f.set_font(font, dpi));
            }
            Page::Commands(p) => p.set_font(font, dpi),
        }
    }

    pub fn layout(&self, dpi: u32, width: i32, scroll: i32) -> i32 {
        match self {
            Page::General(p) => p.layout(dpi, width, scroll),
            Page::Launcher(p) => p.layout(dpi, width, scroll),
            Page::Appearance(p) => p.layout(dpi, width, scroll),
            Page::Hotkeys(p) => p.layout(dpi, width, scroll),
            Page::Form(_) => more::form_of(|f| f.layout(dpi, width, scroll)).unwrap_or(0),
            Page::Commands(p) => p.layout(dpi, width, scroll),
        }
    }

    /// What a notification means for the 输入窗 page's waiting changes; nothing from the 常规 page.
    pub fn command(&self, id: u16, code: u32) -> Said {
        match self {
            Page::General(_) | Page::Appearance(_) | Page::Hotkeys(_) | Page::Form(_) | Page::Commands(_) => Said::Nothing,
            Page::Launcher(p) => p.command(id, code),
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
            Page::Launcher(_) | Page::Appearance(_) | Page::Hotkeys(_) | Page::Form(_) | Page::Commands(_) => None,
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
            Page::General(_) | Page::Appearance(_) | Page::Hotkeys(_) | Page::Form(_) | Page::Commands(_) => None,
            Page::Launcher(p) => p.number_field(hwnd),
        }
    }

    pub fn field_control(&self, f: LimitField) -> HWND {
        match self {
            Page::General(_) | Page::Appearance(_) | Page::Hotkeys(_) | Page::Form(_) | Page::Commands(_) => HWND::default(),
            Page::Launcher(p) => p.field_control(f),
        }
    }

    pub fn text(&self, f: LimitField) -> String {
        match self {
            Page::General(_) | Page::Appearance(_) | Page::Hotkeys(_) | Page::Form(_) | Page::Commands(_) => String::new(),
            Page::Launcher(p) => p.text(f),
        }
    }

    pub fn role(&self, h: HWND) -> launcher::Role {
        match self {
            Page::General(p) => p.role(h),
            Page::Appearance(p) => p.role(h),
            Page::Hotkeys(p) => p.role(h),
            Page::Commands(p) => p.role(h),
            Page::Launcher(p) => p.role(h),
            Page::Form(_) => more::form_of(|f| f.role(h)).unwrap_or(launcher::Role::Text),
        }
    }

    pub fn first_focus(&self) -> HWND {
        match self {
            Page::General(p) => p.first_focus(),
            Page::Appearance(p) => p.first_focus(),
            Page::Hotkeys(p) => p.first_focus(),
            Page::Commands(p) => p.first_focus(),
            Page::Launcher(p) => p.first_focus(),
            Page::Form(_) => more::form_of(|f| f.first_focus()).unwrap_or_default(),
        }
    }

    pub fn refresh(&self, before: &Current, now: &Current, keep: impl Fn(LauncherField) -> bool) {
        match self {
            Page::General(_) | Page::Appearance(_) | Page::Hotkeys(_) | Page::Form(_) | Page::Commands(_) => {}
            Page::Launcher(p) => p.refresh(&before.launcher, &now.launcher, keep),
        }
    }

    pub fn show(&self, f: LauncherField, now: &Current, reason: Reason) {
        match self {
            Page::General(_) | Page::Appearance(_) | Page::Hotkeys(_) | Page::Form(_) | Page::Commands(_) => {}
            Page::Launcher(p) => p.show(f, &now.launcher, reason),
        }
    }

    pub fn shows_reason(&self, f: LauncherField) -> bool {
        match self {
            Page::General(_) | Page::Appearance(_) | Page::Hotkeys(_) | Page::Form(_) | Page::Commands(_) => false,
            Page::Launcher(p) => p.shows_reason(f),
        }
    }

    pub fn control(&self, f: LauncherField) -> HWND {
        match self {
            Page::General(_) | Page::Appearance(_) | Page::Hotkeys(_) | Page::Form(_) | Page::Commands(_) => HWND::default(),
            Page::Launcher(p) => p.control(f),
        }
    }

    pub fn reason_line(&self, f: LauncherField) -> HWND {
        match self {
            Page::General(_) | Page::Appearance(_) | Page::Hotkeys(_) | Page::Form(_) | Page::Commands(_) => HWND::default(),
            Page::Launcher(p) => p.reason_line(f),
        }
    }

    pub fn destroy(&self) {
        match self {
            Page::General(p) => p.destroy(),
            Page::Appearance(p) => p.destroy(),
            Page::Hotkeys(p) => p.destroy(),
            Page::Commands(p) => p.destroy(),
            Page::Launcher(p) => p.destroy(),
            Page::Form(_) => more::destroy(),
        }
    }
}
