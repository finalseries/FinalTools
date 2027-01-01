use super::Notice;
use crate::menu::{self, Item};
use ft_shot_core::pin::{Command, MenuItem};
use windows::Win32::{
    Foundation::{HWND, LPARAM, POINT, WPARAM},
    UI::WindowsAndMessaging::*,
};

fn items(of: &[MenuItem]) -> Vec<Item<Command>> {
    let item = |item: &MenuItem| match *item {
        MenuItem::Separator => Item::Line,
        MenuItem::Action {
            command,
            label,
            enabled,
            checked,
        } => Item::Choice {
            label: label.to_owned(),
            act: command,
            checked,
            enabled,
        },
    };
    of.iter().map(item).collect()
}

pub(super) fn track(hwnd: HWND, pt: POINT, of: &[MenuItem]) -> Result<Option<Command>, Notice> {
    unsafe {
        let _ = SetForegroundWindow(hwnd);
        let chosen = menu::track(hwnd, pt, TPM_RIGHTBUTTON, items(of));
        // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-trackpopupmenuex
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        chosen
    }
}

#[cfg(test)]
#[test]
fn every_item_of_a_pin_keeps_its_command() {
    use ft_shot_core::pin::{menu_items, MenuExtension, MenuOptions};
    let of = menu_items(
        true,
        MenuOptions {
            extensions: &[MenuExtension {
                id: 0,
                label: ft_common::lang::Text::same("OCR"),
                enabled: true,
            }],
            ..Default::default()
        },
    );
    let seen: Vec<_> = (items(&of).into_iter())
        .map(|i| match i {
            Item::Choice {
                act,
                checked,
                enabled,
                ..
            } => Some((act, checked, enabled)),
            _ => None,
        })
        .collect();
    assert_eq!(seen.len(), of.len());
    assert!(matches!(seen[0], Some((_, false, false))));
    assert_eq!(seen[2], Some((Command::SaveAs, false, true)));
    assert_eq!(seen[3], Some((Command::Extension(0), false, true)));
    assert_eq!(seen[4], None);
    assert!(matches!(seen[6], Some((_, true, true))));
}
