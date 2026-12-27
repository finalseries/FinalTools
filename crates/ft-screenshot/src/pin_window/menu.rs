use super::Notice;
use ft_shot_core::pin::{Command, MenuItem};
use windows::{
    core::PCWSTR,
    Win32::{
        Foundation::{HWND, LPARAM, POINT, WPARAM},
        UI::WindowsAndMessaging::*,
    },
};

struct Popup(HMENU);
impl Drop for Popup {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyMenu(self.0);
        }
    }
}

impl Popup {
    fn build(items: &[MenuItem]) -> Result<Self, Notice> {
        let menu = Self(unsafe { CreatePopupMenu() }.map_err(|_| Notice::OutOfMemory)?);
        for (index, item) in items.iter().enumerate() {
            // IDs index this snapshot. Extension values may include 0 or
            // overlap built-ins and must never collide with cancellation.
            let result = match item {
                MenuItem::Separator => unsafe { AppendMenuW(menu.0, MF_SEPARATOR, 0, None) },
                MenuItem::Action {
                    label,
                    enabled,
                    checked,
                    ..
                } => {
                    let mut flags = MF_STRING;
                    if !enabled {
                        flags |= MF_GRAYED
                    }
                    if *checked {
                        flags |= MF_CHECKED
                    }
                    let text: Vec<_> = label.encode_utf16().chain([0]).collect();
                    unsafe { AppendMenuW(menu.0, flags, index + 1, PCWSTR(text.as_ptr())) }
                }
            };
            result.map_err(|_| Notice::OutOfMemory)?;
        }
        Ok(menu)
    }
}

fn selected(items: &[MenuItem], id: usize) -> Option<Command> {
    match items.get(id.checked_sub(1)?)? {
        MenuItem::Action {
            command,
            enabled: true,
            ..
        } => Some(*command),
        _ => None,
    }
}

// https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-trackpopupmenuex
pub(super) fn track(hwnd: HWND, pt: POINT, items: &[MenuItem]) -> Result<Option<Command>, Notice> {
    let menu = Popup::build(items)?;
    unsafe {
        let _ = SetForegroundWindow(hwnd);
        let id = TrackPopupMenuEx(
            menu.0,
            (TPM_RETURNCMD | TPM_RIGHTBUTTON).0,
            pt.x,
            pt.y,
            hwnd,
            None,
        );
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        Ok(selected(items, id.0 as usize))
    }
}

#[cfg(test)]
#[test]
fn native_flags_and_dispatch() {
    use ft_shot_core::pin::{menu_items, MenuExtension, MenuOptions};
    let items = menu_items(
        true,
        MenuOptions {
            save_as_recovery: true,
            extensions: &[MenuExtension {
                id: 0,
                label: ft_common::lang::Text::same("OCR"),
                enabled: true,
            }],
            ..Default::default()
        },
    );
    let menu = Popup::build(&items).unwrap();
    let state = |i| unsafe { GetMenuState(menu.0, i, MF_BYPOSITION) };
    assert_ne!(state(0) & MF_GRAYED.0, 0);
    assert_eq!(selected(&items, 0), None);
    assert_eq!(selected(&items, 1), None);
    assert_eq!(selected(&items, 3), Some(Command::SaveAs));
    assert_eq!(selected(&items, 4), Some(Command::Extension(0)));
    assert_ne!(state(4) & MF_SEPARATOR.0, 0);
    assert_ne!(state(6) & MF_CHECKED.0, 0);
    assert_eq!(state(3) & MF_GRAYED.0, 0);
    assert_eq!(
        unsafe { GetMenuItemCount(Some(menu.0)) },
        items.len() as i32
    );
}
