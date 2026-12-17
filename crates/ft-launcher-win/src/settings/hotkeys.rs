//! The 快捷键 page (REQ-414, REQ-415, REQ-416): the summon and history hotkeys, each a recording field, 恢复默认 and a
//! reason line; under them PR 8's command hotkeys ([`super::command_hotkeys`]). The page records; the app's table
//! registers, saves and releases.

use ft_common::summon::Hotkey;
use ft_prefs_core::hotkey::FormError;
use ft_prefs_core::recorder::{Recorder, Refused};
use ft_prefs_core::table::{Refusal, Row, SaveRefused, Slot, Status};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{InvalidateRect, HFONT};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, SetWindowPos, BN_CLICKED, BN_DOUBLECLICKED, BN_KILLFOCUS, SWP_NOACTIVATE, SWP_NOZORDER,
};

use super::command_hotkeys;
use super::controls;
use super::general::text::{FILE_CHANGED, NOT_SAVED};
use super::launcher::Role;
use super::layout::{flow, scale as s, INSET_DIP, ITEM_GAP_DIP};

const ID_HINT: u16 = 160;
const ID_SUMMON_LABEL: u16 = 161;
const ID_SUMMON: u16 = 162;
const ID_SUMMON_DEFAULT: u16 = 163;
const ID_SUMMON_REASON: u16 = 164;
const ID_HISTORY_LABEL: u16 = 165;
const ID_HISTORY: u16 = 166;
const ID_HISTORY_DEFAULT: u16 = 167;
const ID_HISTORY_REASON: u16 = 168;

const LABEL_DIP: i32 = 20;
const FIELD_DIP: i32 = 28;
const FIELD_WIDTH_DIP: i32 = 220;
/// 恢复默认, four characters of 15 DIP, with 10 DIP on each side; the rest of the column goes to the field, so the
/// prompt and a name such as `Ctrl+Alt+Shift+F16` fit it at the default width (fix 1, R3).
const BUTTON_WIDTH_DIP: i32 = 80;
const BUTTON_GAP_DIP: i32 = 8;
/// One line of the page's font (Microsoft YaHei UI, 15 DIP): GDI gives 20 px at 96 DPI and 30 px at 144 DPI.
const LINE_STEP_DIP: i32 = 20;
/// Estimates of an advance in the page's font, for counting lines, with a margin: a CJK or full-width character is one
/// em; an ASCII character is taken at 9 DIP, above the 7.7 to 8 DIP average measured for hotkey names in that font. 9
/// DIP is not an upper bound for every ASCII character (a `W` is about 15 DIP), only a margin over the average of the
/// texts a row shows (fix 2, S6).
const WIDE_DIP: i32 = 15;
const NARROW_DIP: i32 = 9;

/// What the page shows: each slot's row from the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HotkeysNow {
    pub summon: Row,
    pub history: Row,
}

impl HotkeysNow {
    /// A slot's row; a command row's as the app published it last, and the 新增 row (which has none) as nothing held.
    pub fn row(&self, slot: Slot) -> Row {
        match slot {
            Slot::Summon => self.summon,
            Slot::History => self.history,
            Slot::Command(b) => command_hotkeys::row_of(b).unwrap_or(Row {
                stored: Hotkey { ctrl: false, alt: false, shift: false, win: false, virtual_key: 0 },
                status: Status::Unavailable(ft_prefs_core::table::Why::Taken),
            }),
        }
    }

    /// A row holds `hk` now (T1): the recorder's `ours`, read at each key-down. Command rows count (PR 8): their
    /// combination comes as WM_HOTKEY.
    pub fn holds(&self, hk: Hotkey) -> bool {
        self.summon.holds(hk) || self.history.holds(hk) || command_hotkeys::holds(hk)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotkeysEdit {
    Record(Slot, Hotkey),
    /// 恢复默认.
    Default(Slot),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HotkeysDone {
    /// Held, saved, the old one released; or held again (a row the system had refused).
    Applied(HotkeysNow),
    /// The slot already has and holds it.
    Same(HotkeysNow),
    /// Nothing changed; the reason goes on the slot's line.
    Refused { reason: String, now: HotkeysNow },
    /// A Record dropped because a row changed by hand during the apply (V2): nothing saved, registered or armed. Its
    /// own case, not a refusal, so the page's rule that arms a refused recording again cannot reach it (W3); the line
    /// shows the file-changed text, as `GeneralDone::Stale` does.
    Dropped(HotkeysNow),
}

#[derive(Clone, Copy)]
pub struct HotkeysHooks {
    /// The rows the page shows now; `None` if the app state is in use.
    pub current: fn() -> Option<HotkeysNow>,
    /// Applies one edit against the stored value the page showed for its slot (the table's `change`).
    pub apply: fn(HotkeysEdit, Hotkey) -> HotkeysDone,
    /// Page entry, or the window active again on the page: rows the system refused are tried again.
    pub retry: fn() -> Option<HotkeysNow>,
}

/// What a notification on the page means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotkeysSaid {
    Nothing,
    /// A click on a field (or Space): record, or start the attempt over if it records.
    Arm(Slot),
    Default(Slot),
    /// BN_KILLFOCUS on a field: recording ends.
    LostFocus(Slot),
    /// PR 8: the command block's list, buttons or 查找指令.
    Command(command_hotkeys::CommandSaid),
}

/// The page's texts (section 15).
pub mod text {
    pub const HINT: &str = "点击快捷键栏或按 Enter 开始录制，按下组合键后松开即录入；按 Esc 取消。";
    pub const SUMMON: &str = "呼出快捷键";
    pub const HISTORY: &str = "剪贴板历史快捷键";
    pub const DEFAULT: &str = "恢复默认";
    pub const RECORDING: &str = "请按下新的快捷键…";
    pub const MODIFIERS_ONLY: &str = "只按了修饰键。请再按一个主键，例如 Ctrl+Alt+K。若已按了主键仍看到这句，该组合可能已被系统或其他程序占用。";
    pub const F12_ALONE: &str = "F12 保留给调试器，不能单独使用。";
    pub const NOT_A_KEY: &str = "这个按键不能用作快捷键。";
    /// Q8 (a): a second main key went down before any key-up.
    pub const TWO_MAIN_KEYS: &str = "只能有一个主键。";

    /// `「K」需要配合 Ctrl、Alt、Shift 或 Win 使用；只有 F1～F24（F12 除外）可以单独使用。`
    pub fn no_modifier(key: &str) -> String {
        format!("「{key}」需要配合 Ctrl、Alt、Shift 或 Win 使用；只有 F1～F24（F12 除外）可以单独使用。")
    }

    /// The label of a slot, as the other texts name it: a command row is 指令快捷键「target」 (PR 8).
    pub fn label(slot: ft_prefs_core::table::Slot) -> String {
        match slot {
            ft_prefs_core::table::Slot::Summon => SUMMON.to_string(),
            ft_prefs_core::table::Slot::History => HISTORY.to_string(),
            ft_prefs_core::table::Slot::Command(b) => super::command_hotkeys::label_of(b),
        }
    }
    /// `X 已被呼出快捷键占用。` and the history's.
    pub fn same_as(hotkey: &str, other: ft_prefs_core::table::Slot) -> String {
        format!("{hotkey} 已被{}占用。", label(other))
    }
    /// `X 已被系统或其他程序占用，未更改。`
    pub fn taken(hotkey: &str) -> String {
        format!("{hotkey} 已被系统或其他程序占用，未更改。")
    }
    /// The row's line when its stored hotkey is not held (REQ-416 ③).
    pub fn unavailable(hotkey: &str, why: ft_prefs_core::table::Why) -> String {
        use ft_prefs_core::table::Why;
        match why {
            Why::Taken => format!("{hotkey} 已被系统或其他程序占用，现在不可用。请录制另一个快捷键。"),
            Why::Form(_) => format!("{hotkey} 不是可用的组合，现在不可用。请录制新的快捷键。"),
            Why::SameAs(other) => format!("与{}相同，现在不可用。请录制另一个快捷键。", label(other)),
            Why::Lost => format!("{hotkey} 暂时无法重新启用。打开快捷键页时会重试，也可以录制其他快捷键。"),
        }
    }
}

/// The 恢复默认 target: Alt+Space and Alt+Shift+V (`Hotkey::DEFAULT`, `ClipSettings::HOTKEY`).
#[cfg(not(feature = "desktop-tests"))]
pub fn default_of(slot: Slot) -> Hotkey {
    match slot {
        // A command row has no 恢复默认; the app never asks for its default.
        Slot::Summon | Slot::Command(_) => Hotkey::DEFAULT,
        Slot::History => ft_clip_core::settings::ClipSettings::HOTKEY,
    }
}

/// Desktop-test builds: Ctrl+Alt+Shift+F16 and F17, so no test can register Alt+Space or Alt+Shift+V (R13). Product
/// code that differs by build; section 0 says so.
#[cfg(feature = "desktop-tests")]
pub fn default_of(slot: Slot) -> Hotkey {
    let key = match slot {
        Slot::Summon | Slot::Command(_) => 0x7F, // F16
        Slot::History => 0x80,                   // F17
    };
    Hotkey { ctrl: true, alt: true, shift: true, win: false, virtual_key: key }
}

/// What the recorder's refusal says on the slot's line: modifiers only, a form refusal (which carries the combination
/// as pressed, so the text names the key the person pressed), or two main keys. Nothing else is refused (S1).
pub fn refused_text(r: Refused) -> String {
    match r {
        Refused::ModifiersOnly => text::MODIFIERS_ONLY.to_string(),
        Refused::Form { error, pressed } => form_text(error, pressed),
        Refused::TwoMainKeys => text::TWO_MAIN_KEYS.to_string(),
    }
}

/// A form refusal's text, naming the main key of `pressed` where the text names one.
fn form_text(error: FormError, pressed: Hotkey) -> String {
    match error {
        // The key alone: the name of the combination with no modifier.
        FormError::NoModifier => text::no_modifier(&crate::hotkeys::text(Hotkey { ctrl: false, alt: false, shift: false, win: false, ..pressed })),
        FormError::F12Alone => text::F12_ALONE.to_string(),
        // The recorder never takes a modifier as the main key; a value from elsewhere that does is not a key either.
        FormError::NotAKey | FormError::ModifierAsMainKey => text::NOT_A_KEY.to_string(),
    }
}

/// What the table's refusal says on the slot's line.
pub fn refusal_text(r: Refusal, hotkey_name: &str) -> String {
    match r {
        Refusal::Form(FormError::NoModifier) => text::no_modifier(hotkey_name),
        Refusal::Form(FormError::F12Alone) => text::F12_ALONE.to_string(),
        Refusal::Form(FormError::NotAKey | FormError::ModifierAsMainKey) => text::NOT_A_KEY.to_string(),
        Refusal::SameAs(other) => text::same_as(hotkey_name, other),
        Refusal::Taken(_) => text::taken(hotkey_name),
        Refusal::FileChanged | Refusal::NotSaved(SaveRefused::Stale { .. }) => FILE_CHANGED.to_string(),
        Refusal::NotSaved(SaveRefused::Refused) => NOT_SAVED.to_string(),
        Refusal::Full => command_hotkeys::text::full(),
    }
}

/// The field's window text, which a screen reader reads as the button's name: the system sends
/// EVENT_OBJECT_NAMECHANGE for a push button, not for the static reason line (R4). Section 15's four forms:
/// `呼出快捷键：Ctrl+Alt+K`; `呼出快捷键：Ctrl+Alt+K。<unavailable line>`; `呼出快捷键：请按下新的快捷键…`;
/// `呼出快捷键：请按下新的快捷键…<reason>`.
pub fn field_text(label: &str, row: Row, recording: bool, said: Option<&str>, name: &str) -> String {
    if recording {
        return format!("{label}：{}{}", text::RECORDING, said.unwrap_or(""));
    }
    let line = line_for(row, said, name);
    if line.is_empty() { format!("{label}：{name}") } else { format!("{label}：{name}。{line}") }
}

/// What the field draws: the prompt while recording, else the stored name. The window text adds the label and the
/// line for a screen reader; the paint never parses it back.
pub fn field_part(row: Row, recording: bool, name: &str) -> String {
    let _ = row;
    if recording { text::RECORDING.to_string() } else { name.to_string() }
}

/// The line under a row: a refusal said now, else whether the stored hotkey is unavailable.
pub fn line_for(row: Row, said: Option<&str>, name: &str) -> String {
    match (said, row.status) {
        (Some(said), _) => said.to_string(),
        (None, Status::Unavailable(why)) => text::unavailable(name, why),
        (None, Status::Registered(_)) => String::new(),
        // PR 6: handed to the foreground program for now; the page shows it as held.
        (None, Status::Yielded) => String::new(),
    }
}

/// The recorder of the field being recorded; at most one at a time.
#[derive(Clone, Copy, Debug, Default)]
pub struct Recording {
    pub slot: Option<Slot>,
    pub recorder: Recorder,
}

#[derive(Clone, Copy, Debug)]
pub struct Page {
    pub hint: HWND,
    pub summon_label: HWND,
    /// An owner-drawn push button (BS_NOTIFY): BN_CLICKED arms it, BN_KILLFOCUS ends recording.
    pub summon: HWND,
    pub summon_default: HWND,
    pub summon_reason: HWND,
    pub history_label: HWND,
    pub history: HWND,
    pub history_default: HWND,
    pub history_reason: HWND,
    /// PR 8: the command hotkeys, under the two slots.
    pub cmd: command_hotkeys::Block,
}

impl Page {
    /// Creates the page's controls in `host`, showing `now`. On any failure the ones made go and `None` returns.
    pub fn create(host: HWND, now: &HotkeysNow) -> Option<Page> {
        let mut made: Vec<HWND> = Vec::new();
        let mut add = |h: Option<HWND>| -> Option<HWND> {
            let h = h?;
            made.push(h);
            Some(h)
        };
        let build = |add: &mut dyn FnMut(Option<HWND>) -> Option<HWND>| -> Option<Page> {
            Some(Page {
                hint: add(controls::label(host, text::HINT, ID_HINT))?,
                summon_label: add(controls::label(host, text::SUMMON, ID_SUMMON_LABEL))?,
                summon: add(controls::push_button(host, "", ID_SUMMON))?,
                summon_default: add(controls::push_button(host, text::DEFAULT, ID_SUMMON_DEFAULT))?,
                summon_reason: add(controls::label(host, "", ID_SUMMON_REASON))?,
                history_label: add(controls::label(host, text::HISTORY, ID_HISTORY_LABEL))?,
                history: add(controls::push_button(host, "", ID_HISTORY))?,
                history_default: add(controls::push_button(host, text::DEFAULT, ID_HISTORY_DEFAULT))?,
                history_reason: add(controls::label(host, "", ID_HISTORY_REASON))?,
                cmd: command_hotkeys::Block::create(host, add)?,
            })
        };
        let Some(page) = build(&mut add) else {
            destroy_all(&made);
            return None;
        };
        // No composition window over the field: keys reach the recorder as virtual keys (3.2).
        crate::hotkeys::without_input_method(page.summon);
        crate::hotkeys::without_input_method(page.history);
        page.cmd.enter();
        page.refresh(now, None, None);
        Some(page)
    }

    pub fn all(&self) -> Vec<HWND> {
        let mut all = vec![
            self.hint,
            self.summon_label,
            self.summon,
            self.summon_default,
            self.summon_reason,
            self.history_label,
            self.history,
            self.history_default,
            self.history_reason,
        ];
        all.extend(self.cmd.all());
        all
    }

    /// The controls whose frame the page host paints: the two fields, as the 输入窗 page's fields, and the command
    /// block's field and lists.
    pub fn framed(&self) -> Vec<HWND> {
        let mut framed = vec![self.summon, self.history];
        framed.extend(self.cmd.framed());
        framed
    }

    pub fn set_font(&self, font: HFONT, dpi: u32) {
        let _ = dpi;
        for c in self.all() {
            controls::set_font(c, font);
        }
    }

    /// Places the controls in a page `width` wide, scrolled down by `scroll`: the hint across the page, then one
    /// block for each slot (label, the field with 恢复默认 beside it, the reason line), side by side when two columns
    /// fit. Returns the content's height.
    pub fn layout(&self, dpi: u32, width: i32, scroll: i32) -> i32 {
        let (items, height) = places(dpi, width);
        let at = |r: RECT| RECT { left: r.left, top: r.top - scroll, right: r.right, bottom: r.bottom - scroll };
        let inset = |r: RECT| RECT { left: r.left + 1, top: r.top + 1, right: r.right - 1, bottom: r.bottom - 1 };
        let [hint, sl, sf, sr, hl, hf, hr] = items.map(at);
        place(self.hint, hint);
        for (label, field, default, reason, l, f, r) in [
            (self.summon_label, self.summon, self.summon_default, self.summon_reason, sl, sf, sr),
            (self.history_label, self.history, self.history_default, self.history_reason, hl, hf, hr),
        ] {
            place(label, l);
            let (fr, br) = field_and_button(f, dpi);
            place(field, inset(fr));
            place(default, br);
            place(reason, r);
        }
        // PR 8: the command block below the two slots.
        self.cmd.layout(dpi, width, height, scroll)
    }

    pub fn command(&self, id: u16, code: u32) -> HotkeysSaid {
        if let Some(said) = self.cmd.command(id, code) {
            return HotkeysSaid::Command(said);
        }
        match command_hotkeys::Block::field_command(id, code) {
            Some(true) => return HotkeysSaid::Arm(command_hotkeys::field_slot()),
            Some(false) => return HotkeysSaid::LostFocus(command_hotkeys::field_slot()),
            None => {}
        }
        let field = match id {
            ID_SUMMON => Some(Slot::Summon),
            ID_HISTORY => Some(Slot::History),
            _ => None,
        };
        let default = match id {
            ID_SUMMON_DEFAULT => Some(Slot::Summon),
            ID_HISTORY_DEFAULT => Some(Slot::History),
            _ => None,
        };
        match (field, default, code) {
            (Some(slot), _, BN_CLICKED | BN_DOUBLECLICKED) => HotkeysSaid::Arm(slot),
            (Some(slot), _, BN_KILLFOCUS) => HotkeysSaid::LostFocus(slot),
            (_, Some(slot), BN_CLICKED | BN_DOUBLECLICKED) => HotkeysSaid::Default(slot),
            _ => HotkeysSaid::Nothing,
        }
    }

    pub fn role(&self, h: HWND) -> Role {
        if let Some(role) = self.cmd.role(h) {
            return role;
        }
        if h == self.summon_reason || h == self.history_reason {
            Role::Warning
        } else if h == self.hint {
            Role::Secondary
        } else {
            Role::Text
        }
    }

    pub fn first_focus(&self) -> HWND {
        self.summon
    }

    /// The slot whose field `h` is; the command field's is the selected row's, or the 新增 row's.
    pub fn field_slot(&self, h: HWND) -> Option<Slot> {
        if h == self.cmd.field {
            return Some(command_hotkeys::field_slot());
        }
        Slot::ALL.into_iter().find(|s| self.field(*s) == h)
    }

    /// The slot whose 恢复默认 `h` is (Enter on it, R16).
    pub fn default_slot(&self, h: HWND) -> Option<Slot> {
        Slot::ALL.into_iter().find(|s| self.default_button(*s) == h)
    }

    pub fn field(&self, slot: Slot) -> HWND {
        match slot {
            Slot::Summon => self.summon,
            Slot::History => self.history,
            Slot::Command(_) => self.cmd.field,
        }
    }

    fn default_button(&self, slot: Slot) -> HWND {
        match slot {
            Slot::Summon => self.summon_default,
            Slot::History => self.history_default,
            Slot::Command(_) => HWND::default(),
        }
    }

    pub fn reason(&self, slot: Slot) -> HWND {
        match slot {
            Slot::Summon => self.summon_reason,
            Slot::History => self.history_reason,
            Slot::Command(_) => self.cmd.reason,
        }
    }

    /// Shows `now`, with the recording prompt in `recording`'s field and `said` on its slot's line and in its field's
    /// window text.
    pub fn refresh(&self, now: &HotkeysNow, recording: Option<Slot>, said: Option<(Slot, &str)>) {
        for slot in Slot::ALL {
            let row = now.row(slot);
            let name = crate::hotkeys::text(row.stored);
            let said = said.filter(|(s, _)| *s == slot).map(|(_, t)| t);
            let field = self.field(slot);
            controls::set_own_text(field, &field_text(&text::label(slot), row, recording == Some(slot), said, &name));
            controls::set_label(self.reason(slot), &line_for(row, said, &name));
            // SAFETY: repainting our own control: the field draws its part from the row and the recording.
            unsafe {
                let _ = InvalidateRect(Some(field), None, false);
            }
        }
        // PR 8: the command field, for the selected row or the 新增 row.
        let slot = command_hotkeys::field_slot();
        let said = said.filter(|(s, _)| *s == slot).map(|(_, t)| t);
        self.cmd.refresh_field(recording == Some(slot), said);
    }

    pub fn reason_text(&self, slot: Slot) -> String {
        controls::label_text(self.reason(slot))
    }

    pub fn destroy(&self) {
        destroy_all(&self.all());
    }
}

/// The lines `text` takes in a column `column` DIP wide, counted as a word break wraps: a CJK or full-width character
/// is a unit of its own; an ASCII run between spaces is a word, moved whole to the next line when it does not fit and
/// broken by character when it is wider than the column. Advances are the estimates above.
pub(super) fn wrapped_lines(text: &str, column: i32) -> i32 {
    let column = column.max(WIDE_DIP);
    let (mut lines, mut x) = (1, 0);
    let mut word = String::new();
    let put = |w: &str, lines: &mut i32, x: &mut i32| {
        let width: i32 = w.chars().map(|c| if c.is_ascii() { NARROW_DIP } else { WIDE_DIP }).sum();
        if *x + width <= column {
            *x += width;
        } else if width <= column {
            *lines += 1;
            *x = width;
        } else {
            for c in w.chars() {
                let a = if c.is_ascii() { NARROW_DIP } else { WIDE_DIP };
                if *x + a > column {
                    *lines += 1;
                    *x = 0;
                }
                *x += a;
            }
        }
    };
    for c in text.chars() {
        if c == ' ' {
            put(&std::mem::take(&mut word), &mut lines, &mut x);
            // A space at the end of a line hangs; otherwise it takes its room.
            if x + NARROW_DIP <= column {
                x += NARROW_DIP;
            }
        } else if c.is_ascii() {
            word.push(c);
        } else {
            put(&std::mem::take(&mut word), &mut lines, &mut x);
            put(&c.to_string(), &mut lines, &mut x);
        }
    }
    put(&word, &mut lines, &mut x);
    lines
}

/// The height, in DIP, that `text` needs in a column `column` DIP wide: its lines, and one line more as the margin for
/// where the system's line breaking differs from the count.
pub(super) fn text_height_dip(text: &str, column: i32) -> i32 {
    (wrapped_lines(text, column) + 1) * LINE_STEP_DIP
}

/// Every text a reason line can show, each with the longest name a hotkey can have (every modifier and the longest
/// key name), and the longest key name alone where the text names a key.
fn reason_texts() -> &'static [String] {
    static TEXTS: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    TEXTS.get_or_init(|| {
        use ft_prefs_core::keyname;
        use ft_prefs_core::table::Why;
        let none = keyname::OemNames::NONE;
        let key = (0..=255u16).map(|vk| keyname::key_text(vk, &none)).max_by_key(|k| k.chars().count()).unwrap_or_default();
        let name = keyname::text(Hotkey { ctrl: true, alt: true, shift: true, win: true, virtual_key: 0 }, &none).replace("0x00", &key);
        let mut v = vec![
            text::MODIFIERS_ONLY.to_string(),
            text::no_modifier(&key),
            text::F12_ALONE.to_string(),
            text::NOT_A_KEY.to_string(),
            text::TWO_MAIN_KEYS.to_string(),
            text::taken(&name),
            FILE_CHANGED.to_string(),
            NOT_SAVED.to_string(),
            text::unavailable(&name, Why::Taken),
            text::unavailable(&name, Why::Form(FormError::NotAKey)),
            text::unavailable(&name, Why::Lost),
        ];
        for slot in Slot::ALL {
            v.push(text::same_as(&name, slot));
            v.push(text::unavailable(&name, Why::SameAs(slot)));
        }
        v
    })
}

/// The width of one column of the page's blocks, in physical pixels, as `flow` places them.
fn column_px(dpi: u32, width: i32) -> i32 {
    let one: &[i32] = &[0];
    let f = flow(width, dpi, &[(one, one)]);
    f.items.first().map_or(0, |r| r.right - r.left)
}

/// Physical pixels to DIP, rounded down, so a column counted in DIP is never wider than the one placed.
fn dip_of(px: i32, dpi: u32) -> i32 {
    (i64::from(px) * 96 / i64::from(dpi.max(1))) as i32
}

/// The field and 恢复默认 in a field row `f`: 恢复默认 at its width (at most half the row), the field at its width
/// or what is left.
fn field_and_button(f: RECT, dpi: u32) -> (RECT, RECT) {
    let room = f.right - f.left;
    let bw = s(BUTTON_WIDTH_DIP, dpi).min(room / 2);
    let gap = s(BUTTON_GAP_DIP, dpi);
    let fw = s(FIELD_WIDTH_DIP, dpi).min((room - bw - gap).max(0));
    let bl = f.left + fw + gap;
    (RECT { right: f.left + fw, ..f }, RECT { left: bl, right: (bl + bw).min(f.right.max(bl)), ..f })
}

/// Where the page's items go in a page `width` wide, before scrolling, and the content's height: the hint, then the
/// summon's label, field row and reason line, then the history's. The hint and the reason lines are as high as their
/// longest text needs at the column's width (fix 1, R3).
fn places(dpi: u32, width: i32) -> ([RECT; 7], i32) {
    let inset = s(INSET_DIP, dpi);
    let label = s(LABEL_DIP, dpi);
    let field = s(FIELD_DIP, dpi);
    let column = dip_of(column_px(dpi, width), dpi);
    let reason = s(reason_texts().iter().map(|t| text_height_dip(t, column)).max().unwrap_or(LINE_STEP_DIP), dpi);
    let hint_width = (width - 2 * inset).max(0);
    let hint_height = s(text_height_dip(text::HINT, dip_of(hint_width, dpi)), dpi);
    let below = hint_height + s(ITEM_GAP_DIP, dpi);
    let block: &[i32] = &[label, field, reason];
    let f = flow(width, dpi, &[(block, block)]);
    let hint = RECT { left: inset, top: inset, right: (width - inset).max(inset), bottom: inset + hint_height };
    let down = |r: RECT| RECT { top: r.top + below, bottom: r.bottom + below, ..r };
    let mut items = [hint; 7];
    for (i, r) in f.items.iter().take(6).enumerate() {
        items[i + 1] = down(*r);
    }
    (items, f.height + below)
}

fn place(h: HWND, r: RECT) {
    // SAFETY: moving our own control.
    unsafe {
        let _ = SetWindowPos(h, None, r.left, r.top, (r.right - r.left).max(0), (r.bottom - r.top).max(0), SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

fn destroy_all(controls: &[HWND]) {
    for c in controls {
        // SAFETY: destroying our own controls.
        unsafe {
            let _ = DestroyWindow(*c);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_prefs_core::table::{HotkeyId, RegisterError, Why};

    /// What GDI gave for the page's font, Microsoft YaHei UI at 15 DIP, measured in a memory device context
    /// (`DrawTextW` with `DT_CALCRECT | DT_WORDBREAK`) for fix 1: at each DPI, for page widths (physical pixels) whose
    /// column is 240 (the narrowest two-column page), 256 (the default size), 296 (the smallest window) and 279 DIP
    /// (the smallest window with its scroll bar), the height of `MODIFIERS_ONLY`, the tallest reason text there, and
    /// of the hint across the page; then the widths of the field's two longest texts that must not be cut.
    ///
    /// PR 6 (finding 16): measured again with the Lost line in `reason_texts`, through GDI's word-break measure in a
    /// memory context (`TextRenderer.MeasureText`, `WordBreak | NoPadding | NoPrefix`, the same font and widths).
    /// `Ctrl+Alt+Shift+Win+PrintScreen 暂时无法重新启用。…` takes 80 / 60 / 60 / 60 px at 96 DPI and 120 / 90 / 90 / 90
    /// at 144 DPI (240, 256, 296, 279 DIP columns): at no width taller than `MODIFIERS_ONLY`, so the minima below are
    /// unchanged. That measure gave `MODIFIERS_ONLY` 80 px at 279 DIP and 96 DPI where PR 5's `DrawTextW` gave 60; the
    /// table keeps PR 5's reading.
    struct Measured {
        dpi: u32,
        pages: [(i32, i32, i32, i32); 4],
        prompt: i32,
        f16_name: i32,
    }

    const MEASURED: [Measured; 2] = [
        Measured { dpi: 96, pages: [(512, 240, 80, 20), (544, 256, 80, 20), (304, 296, 60, 40), (287, 279, 60, 40)], prompt: 132, f16_name: 139 },
        Measured { dpi: 144, pages: [(768, 360, 120, 30), (816, 384, 120, 30), (456, 444, 90, 60), (430, 418, 90, 60)], prompt: 203, f16_name: 209 },
    ];

    #[test]
    fn fix1_the_reason_line_and_the_hint_hold_their_longest_text_at_every_width() {
        for m in MEASURED {
            for (width, column, reason, hint) in m.pages {
                let (items, height) = places(m.dpi, width);
                assert_eq!(column_px(m.dpi, width), column, "the column at page width {width}, DPI {}", m.dpi);
                for r in [items[3], items[6]] {
                    assert!(r.bottom - r.top >= reason, "a reason line {} px high at column {column}, DPI {}: needs {reason}", r.bottom - r.top, m.dpi);
                }
                assert!(items[0].bottom - items[0].top >= hint, "the hint at page width {width}, DPI {}: needs {hint}", m.dpi);
                assert!(items[0].bottom <= items[1].top, "the hint stays above the first block");
                assert!(height >= items[3].bottom.max(items[6].bottom), "the content height holds both blocks");
            }
        }
    }

    #[test]
    fn fix1_the_field_holds_the_prompt_and_a_name_at_the_default_width() {
        for m in MEASURED {
            let (width, ..) = m.pages[1];
            let (items, _) = places(m.dpi, width);
            let (field, button) = field_and_button(items[2], m.dpi);
            // The field is placed 1 px inside its rectangle on each side, and draws its text 6 DIP inside that.
            let room = field.right - field.left - 2 - 2 * s(6, m.dpi);
            assert!(room >= m.prompt && room >= m.f16_name, "the field's text room {room} px at DPI {}: the prompt needs {}, Ctrl+Alt+Shift+F16 {}", m.dpi, m.prompt, m.f16_name);
            assert!(button.right <= items[2].right && button.left > field.right, "恢复默认 beside the field, inside the column");
        }
    }

    #[test]
    fn fix1_lines_are_counted_as_a_word_break_wraps() {
        assert_eq!(wrapped_lines("", 100), 1);
        assert_eq!(wrapped_lines("恢复默认", 60), 1);
        assert_eq!(wrapped_lines("恢复默认", 59), 2);
        // A word that does not fit moves whole; one wider than the column breaks by character.
        assert_eq!(wrapped_lines("ab cd", 4 * NARROW_DIP), 2);
        // Fix 2, S6: whole words take three lines here; a per-character wrap would take two.
        assert_eq!(wrapped_lines("aa aa aa", 4 * NARROW_DIP), 3);
        assert_eq!(wrapped_lines("abcdefgh", 4 * NARROW_DIP), 2);
        let name = reason_texts().iter().find(|t| t.starts_with("Ctrl+Alt+Shift+Win+PrintScreen ")).cloned();
        assert!(name.is_some(), "the reason texts carry the longest name: {:?}", reason_texts());
    }

    const K: Hotkey = Hotkey { ctrl: true, alt: true, shift: false, win: false, virtual_key: 0x4B };

    fn held() -> Row {
        Row { stored: K, status: Status::Registered(HotkeyId::from_message(1).expect("an id")) }
    }

    fn unavailable(why: Why) -> Row {
        Row { stored: K, status: Status::Unavailable(why) }
    }

    /// Section 15's page texts, verbatim.
    #[test]
    fn the_page_texts_are_section_15s() {
        assert_eq!(text::HINT, "点击快捷键栏或按 Enter 开始录制，按下组合键后松开即录入；按 Esc 取消。");
        assert_eq!((text::SUMMON, text::HISTORY, text::DEFAULT), ("呼出快捷键", "剪贴板历史快捷键", "恢复默认"));
        assert_eq!(text::RECORDING, "请按下新的快捷键…");
        assert_eq!(text::same_as("Ctrl+Alt+K", Slot::Summon), "Ctrl+Alt+K 已被呼出快捷键占用。");
        assert_eq!(text::same_as("Ctrl+Alt+K", Slot::History), "Ctrl+Alt+K 已被剪贴板历史快捷键占用。");
        assert_eq!(text::taken("Ctrl+Alt+K"), "Ctrl+Alt+K 已被系统或其他程序占用，未更改。");
        assert_eq!(text::unavailable("Ctrl+Alt+K", Why::Taken), "Ctrl+Alt+K 已被系统或其他程序占用，现在不可用。请录制另一个快捷键。");
        assert_eq!(
            text::unavailable("Ctrl+Alt+Shift+0x07", Why::Form(FormError::NotAKey)),
            "Ctrl+Alt+Shift+0x07 不是可用的组合，现在不可用。请录制新的快捷键。"
        );
        assert_eq!(text::unavailable("Ctrl+Alt+K", Why::SameAs(Slot::Summon)), "与呼出快捷键相同，现在不可用。请录制另一个快捷键。");
    }

    /// The recorder's three refusals, and the no-modifier text naming the key as pressed, without its modifiers
    /// (X-C1).
    #[test]
    fn refused_text_says_each_recorder_refusal() {
        assert_eq!(
            refused_text(Refused::ModifiersOnly),
            "只按了修饰键。请再按一个主键，例如 Ctrl+Alt+K。若已按了主键仍看到这句，该组合可能已被系统或其他程序占用。"
        );
        assert_eq!(refused_text(Refused::TwoMainKeys), "只能有一个主键。");
        let bare_k = Hotkey { ctrl: false, alt: false, shift: false, win: false, virtual_key: 0x4B };
        assert_eq!(
            refused_text(Refused::Form { error: FormError::NoModifier, pressed: bare_k }),
            "「K」需要配合 Ctrl、Alt、Shift 或 Win 使用；只有 F1～F24（F12 除外）可以单独使用。"
        );
        let f12 = Hotkey { virtual_key: 0x7B, ..bare_k };
        assert_eq!(refused_text(Refused::Form { error: FormError::F12Alone, pressed: f12 }), "F12 保留给调试器，不能单独使用。");
        for e in [FormError::NotAKey, FormError::ModifierAsMainKey] {
            assert_eq!(refused_text(Refused::Form { error: e, pressed: bare_k }), "这个按键不能用作快捷键。");
        }
    }

    /// Every refusal of the table has its line: form, equal, taken, file changed and not saved.
    #[test]
    fn refusal_text_says_each_table_refusal() {
        assert_eq!(refusal_text(Refusal::SameAs(Slot::History), "Ctrl+Alt+K"), "Ctrl+Alt+K 已被剪贴板历史快捷键占用。");
        assert_eq!(refusal_text(Refusal::Taken(RegisterError { code: 1409 }), "Ctrl+Alt+K"), "Ctrl+Alt+K 已被系统或其他程序占用，未更改。");
        assert_eq!(refusal_text(Refusal::FileChanged, "Ctrl+Alt+K"), FILE_CHANGED);
        assert_eq!(refusal_text(Refusal::NotSaved(SaveRefused::Stale { now: 3 }), "Ctrl+Alt+K"), FILE_CHANGED);
        assert_eq!(refusal_text(Refusal::NotSaved(SaveRefused::Refused), "Ctrl+Alt+K"), NOT_SAVED);
        assert_eq!(refusal_text(Refusal::Form(FormError::F12Alone), "F12"), text::F12_ALONE);
        assert_eq!(refusal_text(Refusal::Form(FormError::NotAKey), "0x07"), text::NOT_A_KEY);
        assert_eq!(refusal_text(Refusal::Form(FormError::NoModifier), "K"), text::no_modifier("K"));
    }

    /// Section 15's four window-text forms (R4), and what the field draws in each.
    #[test]
    fn the_field_has_section_15s_four_window_texts() {
        let name = "Ctrl+Alt+K";
        assert_eq!(field_text(text::SUMMON, held(), false, None, name), "呼出快捷键：Ctrl+Alt+K");
        assert_eq!(
            field_text(text::SUMMON, unavailable(Why::Taken), false, None, name),
            "呼出快捷键：Ctrl+Alt+K。Ctrl+Alt+K 已被系统或其他程序占用，现在不可用。请录制另一个快捷键。"
        );
        assert_eq!(field_text(text::SUMMON, held(), true, None, name), "呼出快捷键：请按下新的快捷键…");
        assert_eq!(
            field_text(text::SUMMON, held(), true, Some(text::MODIFIERS_ONLY), name),
            format!("呼出快捷键：请按下新的快捷键…{}", text::MODIFIERS_ONLY)
        );
        // A refused 恢复默认's reason, said on an idle field, goes after the name.
        assert_eq!(field_text(text::HISTORY, held(), false, Some("Ctrl+Alt+Shift+F17 已被系统或其他程序占用，未更改。"), name), "剪贴板历史快捷键：Ctrl+Alt+K。Ctrl+Alt+Shift+F17 已被系统或其他程序占用，未更改。");
        assert_eq!(field_part(held(), false, name), name);
        assert_eq!(field_part(unavailable(Why::Taken), false, name), name, "the line is not drawn in the field");
        assert_eq!(field_part(held(), true, name), text::RECORDING);
    }

    /// PR 6 (B12): the Lost line names the combination and says what will happen; a Yielded row has no line.
    #[test]
    fn the_lost_line_names_the_combination() {
        let text = "Ctrl+Alt+K 暂时无法重新启用。打开快捷键页时会重试，也可以录制其他快捷键。";
        assert_eq!(text::unavailable("Ctrl+Alt+K", Why::Lost), text);
        assert_eq!(line_for(unavailable(Why::Lost), None, "Ctrl+Alt+K"), text);
        assert_eq!(field_text(text::SUMMON, unavailable(Why::Lost), false, None, "Ctrl+Alt+K"), format!("呼出快捷键：Ctrl+Alt+K。{text}"));
        assert_eq!(line_for(Row { stored: K, status: Status::Yielded }, None, "Ctrl+Alt+K"), "", "handed to the program in front: shown as held");
        assert!(reason_texts().iter().any(|t| t.starts_with("Ctrl+Alt+Shift+Win+PrintScreen 暂时无法重新启用")), "the height counts the Lost line");
    }

    /// The line under a row: a said reason first, else the unavailable line, else nothing.
    #[test]
    fn the_line_is_the_said_reason_then_the_unavailable_state() {
        assert_eq!(line_for(held(), None, "Ctrl+Alt+K"), "");
        assert_eq!(line_for(unavailable(Why::SameAs(Slot::Summon)), None, "Ctrl+Alt+K"), "与呼出快捷键相同，现在不可用。请录制另一个快捷键。");
        assert_eq!(line_for(unavailable(Why::Taken), Some("x"), "Ctrl+Alt+K"), "x");
    }

    /// The release build's 恢复默认 targets are Alt+Space and Alt+Shift+V (R13). Listed (`--list`), not run, by `release-proof-pr5.ps1`.
    #[cfg(not(feature = "desktop-tests"))]
    #[test]
    fn the_release_build_restores_alt_space_and_alt_shift_v() {
        let alt_space = Hotkey { ctrl: false, alt: true, shift: false, win: false, virtual_key: 0x20 };
        let alt_shift_v = Hotkey { ctrl: false, alt: true, shift: true, win: false, virtual_key: 0x56 };
        assert_eq!(default_of(Slot::Summon), Hotkey::DEFAULT);
        assert_eq!(default_of(Slot::History), ft_clip_core::settings::ClipSettings::HOTKEY);
        assert_eq!((default_of(Slot::Summon), default_of(Slot::History)), (alt_space, alt_shift_v));
    }

    /// Desktop-test builds restore Ctrl+Alt+Shift+F16 and F17, so no test registers the release defaults (R13).
    #[cfg(feature = "desktop-tests")]
    #[test]
    fn the_desktop_test_build_restores_f16_and_f17() {
        let f = |vk| Hotkey { ctrl: true, alt: true, shift: true, win: false, virtual_key: vk };
        assert_eq!((default_of(Slot::Summon), default_of(Slot::History)), (f(0x7F), f(0x80)));
    }
}
