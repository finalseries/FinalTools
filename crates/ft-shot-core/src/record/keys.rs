//! 按鍵提示 (SC-REQ-1129 to 1131): which keys are shown, by what name, and for
//! how long. Nothing of what is typed is kept longer than its hint.
use super::SECOND;
use ft_common::{summon::Hotkey, tr};
use serde::{Deserialize, Serialize};

/// 顯示哪些按鍵.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shown {
    #[default]
    Shortcuts,
    All,
}

impl Shown {
    pub const ALL: [Self; 2] = [Self::Shortcuts, Self::All];

    pub fn label(self) -> &'static str {
        match self {
            Self::Shortcuts => tr!("快捷键与功能键", "Shortcuts and function keys"),
            Self::All => tr!("全部按键", "All keys"),
        }
    }
}

/// How long a hint stays when its key is up, and how long it then takes to go.
const STAYS: u64 = SECOND * 3 / 2;
const FADES: u64 = SECOND * 3 / 10;

const SHIFT: u16 = 0x10;
const CTRL: u16 = 0x11;
const ALT: u16 = 0x12;
const WIN: [u16; 2] = [0x5B, 0x5C];

/// A key that goes down or up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    /// Windows virtual-key code, one for both sides of Shift, Ctrl and Alt.
    code: u16,
    /// The one of two with the same code that is on the right or away from the
    /// numeric keypad.
    second: bool,
}

impl Key {
    pub fn new(code: u16, second: bool) -> Self {
        let code = match code {
            0xA0 | 0xA1 => SHIFT,
            0xA2 | 0xA3 => CTRL,
            0xA4 | 0xA5 => ALT,
            code => code,
        };
        Self { code, second }
    }

    /// The code Windows has for this one alone.
    fn own_code(self) -> u16 {
        match self.code {
            SHIFT => 0xA0 + u16::from(self.second),
            CTRL => 0xA2 + u16::from(self.second),
            ALT => 0xA4 + u16::from(self.second),
            code => code,
        }
    }

    fn modifier(self) -> bool {
        matches!(self.code, SHIFT | CTRL | ALT) || WIN.contains(&self.code)
    }

    /// On the numeric keypad, where digits with Alt type a character by its number.
    fn digit(self) -> bool {
        matches!(self.code, 0x60..=0x69) || (!self.second && matches!(self.code, 0x0C | 0x21..=0x28 | 0x2D))
    }

    /// Shown alone as well (SC-REQ-1130).
    fn alone(self) -> bool {
        // Enter, Tab, Esc, Backspace, Page Up to the arrows, Insert, Delete, F1 to F24.
        matches!(self.code, 0x0D | 0x09 | 0x1B | 0x08 | 0x21..=0x28 | 0x2D | 0x2E | 0x70..=0x87)
    }
}

/// What only the keyboard layout knows.
pub struct Keyboard<'a> {
    /// Whether a key types a character with Ctrl and Alt, which is the same as
    /// with AltGr, and with Shift or not.
    pub types: &'a dyn Fn(u16, bool) -> bool,
    /// The character on a key.
    pub letter: &'a dyn Fn(u16) -> Option<char>,
}

#[derive(Debug)]
struct Hint {
    combination: Hotkey,
    key: Key,
    names: Vec<String>,
    times: u32,
    /// When its key went up.
    released: Option<u64>,
}

/// What is to be seen now.
#[derive(Clone, Debug, PartialEq)]
pub struct Seen<'a> {
    pub names: &'a [String],
    pub times: u32,
    /// From 1 to 0 as it goes.
    pub strength: f32,
}

#[derive(Debug)]
pub struct Keys {
    shown: Shown,
    /// They end the recording, and are not shown (SC-REQ-1135).
    ends: Vec<Hotkey>,
    down: Vec<Key>,
    /// A modifier went down, and no other key since.
    only: bool,
    hint: Option<Hint>,
    /// Nothing else was pressed since the hint.
    same: bool,
}

impl Keys {
    pub fn new(shown: Shown, ends: Vec<Hotkey>) -> Self {
        Self { shown, ends, down: Vec::new(), only: false, hint: None, same: false }
    }

    fn holds(&self, codes: &[u16]) -> bool {
        self.down.iter().any(|key| codes.contains(&key.code))
    }

    fn combination(&self, key: u16) -> Hotkey {
        Hotkey {
            ctrl: self.holds(&[CTRL]),
            alt: self.holds(&[ALT]),
            shift: self.holds(&[SHIFT]),
            win: self.holds(&WIN),
            virtual_key: key,
        }
    }

    pub fn press(&mut self, key: Key, now: u64, keyboard: &Keyboard<'_>) {
        if self.down.contains(&key) {
            return; // It repeats while it is held.
        }
        self.down.push(key);
        self.only = key.modifier();
        if self.only {
            return;
        }
        let combination = self.combination(key.code);
        if self.ends.contains(&combination) || !self.shows(key, combination, keyboard) {
            self.same = false;
        } else if let Some(name) = name(key.code, keyboard) {
            self.show(key, combination, Some(name), now);
        }
    }

    pub fn release(&mut self, key: Key, now: u64) {
        // Alone it is no combination, and it types nothing.
        let held = self.down.contains(&key);
        if held && key.modifier() && std::mem::take(&mut self.only) && self.shown == Shown::All {
            self.show(key, self.combination(0), None, now);
        }
        self.down.retain(|other| *other != key);
        self.let_go(now);
    }

    fn let_go(&mut self, now: u64) {
        if let Some(hint) = &mut self.hint {
            if !self.down.contains(&hint.key) {
                hint.released.get_or_insert(now);
            }
        }
    }

    fn shows(&self, key: Key, with: Hotkey, keyboard: &Keyboard<'_>) -> bool {
        if self.shown == Shown::All {
            return true;
        }
        let right_alt = self.down.contains(&Key { code: ALT, second: true });
        let types = with.alt && !with.win && ((with.ctrl || right_alt) && (keyboard.types)(key.code, with.shift) || !with.ctrl && key.digit());
        if with.ctrl || with.alt || with.win {
            !types
        } else {
            !with.shift && key.alone()
        }
    }

    fn show(&mut self, key: Key, combination: Hotkey, name: Option<String>, now: u64) {
        let again = self.same && self.seen(now).is_some();
        self.same = true;
        match &mut self.hint {
            Some(hint) if again && hint.combination == combination => {
                hint.times += 1;
                (hint.key, hint.released) = (key, None);
            }
            hint => {
                let held = [(combination.ctrl, "Ctrl"), (combination.alt, "Alt"), (combination.shift, "Shift"), (combination.win, "Win")];
                let held = held.into_iter().filter(|(on, _)| *on).map(|(_, name)| name.to_owned());
                *hint = Some(Hint { combination, key, names: held.chain(name).collect(), times: 1, released: None });
            }
        }
    }

    /// A key can go up or down unseen, as in a program with more rights. Call it
    /// when nothing came for a while, with what the system says of a code. The
    /// two sides of a modifier are asked for on their own: one that stayed behind
    /// would make shortcuts of all that is typed.
    pub fn sync(&mut self, now: u64, is_down: impl Fn(u16) -> bool) {
        let before = self.down.len();
        self.down.retain(|key| is_down(key.own_code()));
        let mut changed = self.down.len() != before;
        let sides = [CTRL, ALT, SHIFT].into_iter().flat_map(|code| [false, true].map(|second| Key { code, second }));
        // As they come from the keyboard, both Windows keys are the second of two.
        for key in sides.chain(WIN.map(|code| Key { code, second: true })) {
            if is_down(key.own_code()) && !self.down.iter().any(|held| held.own_code() == key.own_code()) {
                self.down.push(key);
                changed = true;
            }
        }
        self.only &= !changed;
        self.let_go(now);
    }

    pub fn seen(&self, now: u64) -> Option<Seen<'_>> {
        let hint = self.hint.as_ref()?;
        let gone = now.saturating_sub(hint.released.unwrap_or(now));
        let strength = 1. - gone.saturating_sub(STAYS) as f32 / FADES as f32;
        (strength > 0.).then_some(Seen { names: &hint.names, times: hint.times, strength })
    }
}

/// As it is on the key, whatever an input method makes of it (SC-REQ-1131).
fn name(code: u16, keyboard: &Keyboard<'_>) -> Option<String> {
    let name = match code {
        0x03 => "Break",
        0x08 => "Backspace",
        0x09 => "Tab",
        0x0C => "Clear",
        0x0D => "Enter",
        0x13 => "Pause",
        0x14 => "Caps Lock",
        0x1B => "Esc",
        0x20 => "Space",
        0x21 => "Page Up",
        0x22 => "Page Down",
        0x23 => "End",
        0x24 => "Home",
        0x25 => "←",
        0x26 => "↑",
        0x27 => "→",
        0x28 => "↓",
        0x2C => "Print Screen",
        0x2D => "Insert",
        0x2E => "Delete",
        0x5D => "Menu",
        0x6A => "Num *",
        0x6B => "Num +",
        0x6D => "Num -",
        0x6E => "Num .",
        0x6F => "Num /",
        0x90 => "Num Lock",
        0x91 => "Scroll Lock",
        0x30..=0x39 | 0x41..=0x5A => return Some(char::from(code as u8).to_string()),
        0x60..=0x69 => return Some(format!("Num {}", code - 0x60)),
        0x70..=0x87 => return Some(format!("F{}", code - 0x6F)),
        _ => {
            let letter = (keyboard.letter)(code).filter(|c| !c.is_control() && !c.is_whitespace())?;
            return Some(letter.to_uppercase().to_string());
        }
    };
    Some(name.to_owned())
}
