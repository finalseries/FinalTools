//! The names the page, the notices and the log give a hotkey. Modifiers in the fixed order Ctrl, Alt, Shift, Win
//! (REQ-414), then the main key. A key with no name prints as `0x..` as today, so every text today's tests pin is
//! unchanged.

use ft_common::summon::Hotkey;

/// The OEM keys whose character depends on the layout (Virtual-Key Codes: "It can vary by keyboard"), in the order
/// that settles a character two keys give: the earlier keeps it. 0xDC (the US ANSI backslash key) comes before 0xE2
/// (the European ISO one), so Ctrl with the backslash key reads `Ctrl+` and the backslash on the US and Chinese layouts.
pub const OEM_KEYS: [u16; 13] = [0xBA, 0xBB, 0xBC, 0xBD, 0xBE, 0xBF, 0xC0, 0xDB, 0xDC, 0xDD, 0xDE, 0xDF, 0xE2];

/// The characters the current layout gives the OEM keys, kept only where they cannot be read as another name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OemNames([Option<char>; OEM_KEYS.len()]);

impl OemNames {
    pub const NONE: OemNames = OemNames([None; OEM_KEYS.len()]);

    /// `raw(vk)` is what `MapVirtualKeyExW(vk, MAPVK_VK_TO_CHAR, layout)` returned: 0 for no translation, the
    /// unshifted character in the low word, the top bit set for a dead key. A character is kept if it is printable,
    /// is not an ASCII letter or digit (those name the letter and digit keys) and no earlier key in `OEM_KEYS` gives
    /// it.
    pub fn from_layout(raw: impl Fn(u16) -> u32) -> OemNames {
        let mut chars = [None; OEM_KEYS.len()];
        for (i, vk) in OEM_KEYS.into_iter().enumerate() {
            let low = raw(vk) & 0xFFFF;
            let c = char::from_u32(low).filter(|c| !c.is_control() && !c.is_whitespace() && !c.is_ascii_alphanumeric());
            chars[i] = c.filter(|c| !chars[..i].contains(&Some(*c)));
        }
        OemNames(chars)
    }

    fn get(&self, vk: u16) -> Option<char> {
        OEM_KEYS.iter().position(|k| *k == vk).and_then(|i| self.0[i])
    }
}

/// English keycap names for the keys a person can press and read on the keycap.
fn named(vk: u16) -> Option<&'static str> {
    Some(match vk {
        0x03 => "Break",
        0x08 => "Backspace",
        0x09 => "Tab",
        0x0C => "Clear",
        0x0D => "Enter",
        0x13 => "Pause",
        0x14 => "CapsLock",
        0x1B => "Esc",
        0x20 => "Space",
        0x21 => "PageUp",
        0x22 => "PageDown",
        0x23 => "End",
        0x24 => "Home",
        0x25 => "Left",
        0x26 => "Up",
        0x27 => "Right",
        0x28 => "Down",
        0x2C => "PrintScreen",
        0x2D => "Insert",
        0x2E => "Delete",
        0x5D => "Menu",
        0x60 => "Num 0",
        0x61 => "Num 1",
        0x62 => "Num 2",
        0x63 => "Num 3",
        0x64 => "Num 4",
        0x65 => "Num 5",
        0x66 => "Num 6",
        0x67 => "Num 7",
        0x68 => "Num 8",
        0x69 => "Num 9",
        0x6A => "Num *",
        0x6B => "Num +",
        0x6D => "Num -",
        0x6E => "Num .",
        0x6F => "Num /",
        0x90 => "NumLock",
        0x91 => "ScrollLock",
        0xAD => "VolumeMute",
        0xAE => "VolumeDown",
        0xAF => "VolumeUp",
        0xB0 => "NextTrack",
        0xB1 => "PrevTrack",
        0xB2 => "Stop",
        0xB3 => "PlayPause",
        _ => return None,
    })
}

const F1: u16 = 0x70;
const F24: u16 = 0x87;

/// The main key's name.
pub fn key_text(vk: u16, oem: &OemNames) -> String {
    match vk {
        0x30..=0x39 | 0x41..=0x5A => char::from(vk as u8).to_string(),
        F1..=F24 => format!("F{}", vk - F1 + 1),
        _ => match (named(vk), oem.get(vk)) {
            (Some(n), _) => n.to_string(),
            (None, Some(c)) => c.to_string(),
            (None, None) => format!("0x{vk:02X}"),
        },
    }
}

/// The hotkey's name, for example `Ctrl+Alt+K`.
pub fn text(hk: Hotkey, oem: &OemNames) -> String {
    let mut s = String::new();
    for (on, m) in [(hk.ctrl, "Ctrl+"), (hk.alt, "Alt+"), (hk.shift, "Shift+"), (hk.win, "Win+")] {
        if on {
            s.push_str(m);
        }
    }
    s.push_str(&key_text(hk.virtual_key, oem));
    s
}

/// Test only: the inverse of `text`. The modifiers are taken as prefixes in their fixed order, so a main key named
/// `+` reads back.
#[cfg(test)]
pub fn parse(s: &str, oem: &OemNames) -> Option<Hotkey> {
    let mut rest = s;
    let mut take = |p: &str| match rest.strip_prefix(p) {
        Some(r) if !r.is_empty() => {
            rest = r;
            true
        }
        _ => false,
    };
    let (ctrl, alt, shift, win) = (take("Ctrl+"), take("Alt+"), take("Shift+"), take("Win+"));
    let vk = (0..=0xFFu16)
        .find(|vk| key_text(*vk, oem) == rest)
        .or_else(|| rest.strip_prefix("0x").and_then(|h| u16::from_str_radix(h, 16).ok()).filter(|vk| key_text(*vk, oem) == rest))?;
    Some(Hotkey { ctrl, alt, shift, win, virtual_key: vk })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// app.rs `hotkey_text` at 6e618f0 (3154), copied to pin that every name it gave is unchanged.
    fn today(hk: Hotkey) -> String {
        let mut s = String::new();
        if hk.ctrl { s.push_str("Ctrl+"); }
        if hk.alt { s.push_str("Alt+"); }
        if hk.shift { s.push_str("Shift+"); }
        if hk.win { s.push_str("Win+"); }
        match hk.virtual_key {
            0x20 => s.push_str("Space"),
            vk @ (0x30..=0x39 | 0x41..=0x5A) => s.push(char::from(vk as u8)),
            vk @ 0x70..=0x87 => s.push_str(&format!("F{}", vk - 0x70 + 1)),
            vk => s.push_str(&format!("0x{vk:02X}")),
        }
        s
    }

    /// What `MapVirtualKeyExW(vk, MAPVK_VK_TO_CHAR, hkl)` returned for 0x04090409 (US) on this machine
    /// (review-pr5/neon/check_layout.ps1, output in pr5-proto/layout-query.txt). 0xDF gives nothing; 0xE2 repeats
    /// 0xDC's backslash (0x5C).
    fn us() -> OemNames {
        OemNames::from_layout(|vk| match vk {
            0xBA => 0x3B, 0xBB => 0x3D, 0xBC => 0x2C, 0xBD => 0x2D, 0xBE => 0x2E, 0xBF => 0x2F,
            0xC0 => 0x60, 0xDB => 0x5B, 0xDC => 0x5C, 0xDD => 0x5D, 0xDE => 0x27, 0xE2 => 0x5C,
            _ => 0,
        })
    }

    /// The same query for 0x08040804 (Chinese, Simplified, US keyboard), kept as a table of its own: all thirteen
    /// values equal the US layout's (pr5-proto/layout-query.txt).
    fn chinese() -> OemNames {
        OemNames::from_layout(|vk| match vk {
            0xBA => 0x3B, 0xBB => 0x3D, 0xBC => 0x2C, 0xBD => 0x2D, 0xBE => 0x2E, 0xBF => 0x2F,
            0xC0 => 0x60, 0xDB => 0x5B, 0xDC => 0x5C, 0xDD => 0x5D, 0xDE => 0x27, 0xDF => 0, 0xE2 => 0x5C,
            _ => 0,
        })
    }

    /// A layout where 0xDF has a character (a UK-like backquote), and 0xE2 a backslash no earlier key gives.
    fn uk_like() -> OemNames {
        OemNames::from_layout(|vk| match vk {
            0xDF => 0x60, 0xE2 => 0x5C, 0xDE => '#' as u32, _ => 0,
        })
    }

    fn german_like() -> OemNames {
        // A dead circumflex (top bit), a plus, an umlaut, a key that gives a digit, and no translation.
        OemNames::from_layout(|vk| match vk {
            0xDC => 0x8000_0000 | '^' as u32, 0xBB => '+' as u32, 0xBA => 'ü' as u32, 0xC0 => '7' as u32, _ => 0,
        })
    }

    fn all_hotkeys() -> impl Iterator<Item = Hotkey> {
        (0..16u8).flat_map(|m| {
            (0..=0x1FFu16).chain([0x7FFF, 0xFFFF]).map(move |vk| Hotkey {
                ctrl: m & 1 != 0, alt: m & 2 != 0, shift: m & 4 != 0, win: m & 8 != 0, virtual_key: vk,
            })
        })
    }

    #[test]
    fn every_name_today_gives_is_unchanged() {
        for oem in [OemNames::NONE, us(), german_like()] {
            for hk in all_hotkeys() {
                let was = today(hk);
                if !was.contains("0x") {
                    assert_eq!(text(hk, &oem), was);
                }
            }
        }
        let bad = Hotkey { ctrl: true, alt: true, shift: true, win: false, virtual_key: 0x07 };
        assert_eq!(text(bad, &us()), "Ctrl+Alt+Shift+0x07", "the PR 1 tests' BAD_TEXT");
    }

    #[test]
    fn the_printer_is_exactly_inverted() {
        for oem in [OemNames::NONE, us(), chinese(), german_like(), uk_like()] {
            for hk in all_hotkeys() {
                assert_eq!(parse(&text(hk, &oem), &oem), Some(hk), "{}", text(hk, &oem));
            }
        }
    }

    #[test]
    fn layout_characters() {
        let k = |vk| Hotkey { ctrl: true, alt: false, shift: false, win: false, virtual_key: vk };
        assert_eq!(text(k(0xBA), &us()), "Ctrl+;");
        let backslash = format!("Ctrl+{}", char::from(0x5C_u8));
        let backslash = backslash.as_str();
        for oem in [us(), chinese()] {
            assert_eq!(text(k(0xDC), &oem), backslash, "two keys give a backslash: the earlier keeps it");
            assert_eq!(text(k(0xE2), &oem), "Ctrl+0xE2", "the later falls back");
            assert_eq!(text(k(0xDF), &oem), "Ctrl+0xDF", "no translation");
            assert_eq!(parse(backslash, &oem), Some(k(0xDC)));
            assert_eq!(parse("Ctrl+0xE2", &oem), Some(k(0xE2)));
        }
        assert_eq!(text(k(0xDF), &uk_like()), "Ctrl+`", "VK_OEM_8 is one of the thirteen");
        assert_eq!(text(k(0xE2), &uk_like()), backslash);
        assert_eq!(text(k(0x03), &us()), "Ctrl+Break");
        assert_eq!(text(k(0x0C), &us()), "Ctrl+Clear");
        assert_eq!(text(k(0xDC), &german_like()), "Ctrl+^", "a dead key is named by its character");
        assert_eq!(text(k(0xBB), &german_like()), "Ctrl++");
        assert_eq!(text(k(0xC0), &german_like()), "Ctrl+0xC0", "a digit would read as the digit key");
        assert_eq!(text(k(0xBF), &german_like()), "Ctrl+0xBF", "no translation");
    }
}
