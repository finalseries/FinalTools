//! Command hotkeys (REQ-417 to REQ-419) as plain data: which kept command hotkey equals the summon or history hotkey
//! (D11), and which is equal to an earlier one. The table registers them; this module only compares.

use ft_common::summon::Hotkey;

use crate::prefs::CommandHotkeys;
use crate::table::Slot;

/// A command hotkey equal to the summon or the history hotkey: the entry at `index` of the list, and the slot it
/// equals. The summon and history win (D11, the owner's ruling for restore defaults): the command hotkey is kept,
/// stays in the list and is not registered while it clashes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clash {
    pub index: usize,
    pub with: Slot,
}

/// Every command hotkey of `commands` equal to `summon` or `history`, in the list's order; the summon is named when
/// both are equal. Nothing is changed or dropped: the caller marks each as unavailable and says so.
pub fn clashes(commands: &CommandHotkeys, summon: Hotkey, history: Hotkey) -> Vec<Clash> {
    commands
        .iter()
        .enumerate()
        .filter_map(|(index, c)| {
            let with = if c.hotkey == summon {
                Slot::Summon
            } else if c.hotkey == history {
                Slot::History
            } else {
                return None;
            };
            Some(Clash { index, with })
        })
        .collect()
}

/// The first earlier entry whose hotkey equals the entry at `index`: one hotkey runs one command (REQ-417), so the
/// later one waits, unregistered, until the earlier one moves.
pub fn earlier_equal(commands: &CommandHotkeys, index: usize) -> Option<usize> {
    let list: Vec<_> = commands.iter().collect();
    let hk = list.get(index)?.hotkey;
    list[..index].iter().position(|c| c.hotkey == hk)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prefs::{CommandHotkey, CommandTarget};
    use ft_launcher_core::catalog::EntryKey;

    fn k(vk: u16) -> Hotkey {
        Hotkey { ctrl: true, alt: true, shift: false, win: false, virtual_key: vk }
    }

    fn list(keys: &[(u16, &str)]) -> CommandHotkeys {
        CommandHotkeys::new(
            keys.iter().map(|(vk, t)| CommandHotkey { hotkey: k(*vk), target: CommandTarget::new(EntryKey::new(*t)).unwrap() }).collect(),
        )
        .unwrap()
    }

    #[test]
    fn d11_names_each_command_hotkey_equal_to_the_summon_or_history() {
        let l = list(&[(0x4C, "action|lock"), (0x20, "item|a"), (0x56, "action|sleep"), (0x20, "item|b"), (0x58, "item|x")]);
        assert_eq!(
            clashes(&l, k(0x20), k(0x56)),
            [Clash { index: 1, with: Slot::Summon }, Clash { index: 2, with: Slot::History }, Clash { index: 3, with: Slot::Summon }]
        );
        assert_eq!(clashes(&l, k(0x41), k(0x42)), [], "no clash: nothing named");
        assert_eq!(clashes(&CommandHotkeys::default(), k(0x20), k(0x56)), []);
        // Summon and history equal (a broken file): the summon is named.
        assert_eq!(clashes(&l, k(0x4C), k(0x4C)), [Clash { index: 0, with: Slot::Summon }]);
        // Equal means every modifier and the key: Ctrl+Alt+Shift+L is not Ctrl+Alt+L.
        assert_eq!(clashes(&l, Hotkey { shift: true, ..k(0x4C) }, k(0x99)), []);
    }

    #[test]
    fn a_later_equal_command_hotkey_names_the_earlier_one() {
        let l = list(&[(0x4C, "action|lock"), (0x58, "item|x"), (0x4C, "item|y"), (0x4C, "item|z")]);
        assert_eq!(earlier_equal(&l, 0), None);
        assert_eq!(earlier_equal(&l, 1), None);
        assert_eq!(earlier_equal(&l, 2), Some(0));
        assert_eq!(earlier_equal(&l, 3), Some(0));
        assert_eq!(earlier_equal(&l, 9), None, "out of the list");
    }
}
