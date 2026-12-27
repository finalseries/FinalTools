//! Shared command availability for keyboard and menu dispatch.

use ft_common::lang::Text;
use ft_common::tr;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Copy,
    Save,
    SaveAs,
    ResetZoom,
    ToggleTopmost,
    Close,
    /// Opens the window that lists every pin.
    Manage,
    Extension(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MenuExtension {
    pub id: u32,
    pub label: Text,
    pub enabled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuItem {
    Action {
        command: Command,
        label: &'static str,
        enabled: bool,
        checked: bool,
    },
    Separator,
}

/// Supplied per pin by the output controller. Copy stays disabled until
/// the controller has a clipboard committer. Save As is a recovery action.
#[derive(Clone, Copy, Debug, Default)]
pub struct MenuOptions<'a> {
    pub copy_available: bool,
    pub save_as_recovery: bool,
    pub extensions: &'a [MenuExtension],
}

impl MenuOptions<'_> {
    pub fn enabled(self, command: Command) -> bool {
        match command {
            Command::Copy => self.copy_available,
            Command::SaveAs => self.save_as_recovery,
            Command::Extension(id) => self.extensions.iter().any(|e| e.id == id && e.enabled),
            _ => true,
        }
    }
}

pub fn menu_items(topmost: bool, options: MenuOptions<'_>) -> Vec<MenuItem> {
    let item = |command, label| MenuItem::Action {
        command,
        label,
        enabled: options.enabled(command),
        checked: command == Command::ToggleTopmost && topmost,
    };
    let mut menu = vec![
        item(Command::Copy, tr!("复制 (Ctrl+C)", "Copy (Ctrl+C)")),
        item(Command::Save, tr!("保存 (Ctrl+S)", "Save (Ctrl+S)")),
    ];
    if options.save_as_recovery {
        menu.push(item(Command::SaveAs, tr!("另存为…", "Save as…")));
    }
    menu.extend(
        options
            .extensions
            .iter()
            .map(|e| item(Command::Extension(e.id), e.label.s())),
    );
    menu.extend([
        MenuItem::Separator,
        item(Command::ResetZoom, tr!("恢复 100% (Ctrl+0)", "Reset to 100% (Ctrl+0)")),
        item(Command::ToggleTopmost, tr!("保持在最上层", "Keep on top")),
        MenuItem::Separator,
        item(Command::Manage, tr!("管理贴图…", "Manage pins…")),
        item(Command::Close, tr!("关闭 (Esc)", "Close (Esc)")),
    ]);
    menu
}
