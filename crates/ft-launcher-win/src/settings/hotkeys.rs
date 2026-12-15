//! The 快捷键 page (REQ-414, REQ-415, REQ-416): the summon and history hotkeys, each a recording field, 恢复默认 and a
//! reason line. The page records; the app's table registers, saves and releases.

use ft_common::summon::Hotkey;
use ft_prefs_core::hotkey::FormError;
use ft_prefs_core::recorder::{Recorder, Refused};
use ft_prefs_core::table::{Refusal, Row, SaveRefused, Slot, Status};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{InvalidateRect, HFONT};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, SetWindowPos, BN_CLICKED, BN_DOUBLECLICKED, BN_KILLFOCUS, SWP_NOACTIVATE, SWP_NOZORDER,
};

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

/// Two lines: the hint and each reason line wrap in a narrow column, as the 输入窗 page's reason lines do.
const LINE_DIP: i32 = 40;
const LABEL_DIP: i32 = 20;
const FIELD_DIP: i32 = 28;
const FIELD_WIDTH_DIP: i32 = 220;
const BUTTON_WIDTH_DIP: i32 = 96;
const BUTTON_GAP_DIP: i32 = 8;

/// What the page shows: each slot's row from the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HotkeysNow {
    pub summon: Row,
    pub history: Row,
}

impl HotkeysNow {
    pub fn row(&self, slot: Slot) -> Row {
        match slot {
            Slot::Summon => self.summon,
            Slot::History => self.history,
        }
    }

    /// A row holds `hk` now (T1): the recorder's `ours`, read at each key-down.
    pub fn holds(&self, hk: Hotkey) -> bool {
        self.summon.holds(hk) || self.history.holds(hk)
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

    /// The label of a slot, as the other texts name it.
    pub fn label(slot: ft_prefs_core::table::Slot) -> &'static str {
        match slot {
            ft_prefs_core::table::Slot::Summon => SUMMON,
            ft_prefs_core::table::Slot::History => HISTORY,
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
        }
    }
}

/// The 恢复默认 target: Alt+Space and Alt+Shift+V (`Hotkey::DEFAULT`, `ClipSettings::HOTKEY`).
#[cfg(not(feature = "desktop-tests"))]
pub fn default_of(slot: Slot) -> Hotkey {
    match slot {
        Slot::Summon => Hotkey::DEFAULT,
        Slot::History => ft_clip_core::settings::ClipSettings::HOTKEY,
    }
}

/// Desktop-test builds: Ctrl+Alt+Shift+F16 and F17, so no test can register Alt+Space or Alt+Shift+V (R13). Product
/// code that differs by build; section 0 says so.
#[cfg(feature = "desktop-tests")]
pub fn default_of(slot: Slot) -> Hotkey {
    let key = match slot {
        Slot::Summon => 0x7F,  // F16
        Slot::History => 0x80, // F17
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
            })
        };
        let Some(page) = build(&mut add) else {
            destroy_all(&made);
            return None;
        };
        // No composition window over the field: keys reach the recorder as virtual keys (3.2).
        crate::hotkeys::without_input_method(page.summon);
        crate::hotkeys::without_input_method(page.history);
        page.refresh(now, None, None);
        Some(page)
    }

    pub fn all(&self) -> [HWND; 9] {
        [
            self.hint,
            self.summon_label,
            self.summon,
            self.summon_default,
            self.summon_reason,
            self.history_label,
            self.history,
            self.history_default,
            self.history_reason,
        ]
    }

    /// The controls whose frame the page host paints: the two fields, as the 输入窗 page's fields.
    pub fn framed(&self) -> [HWND; 2] {
        [self.summon, self.history]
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
            let room = f.right - f.left;
            let bw = s(BUTTON_WIDTH_DIP, dpi).min(room / 2);
            let gap = s(BUTTON_GAP_DIP, dpi);
            let fw = s(FIELD_WIDTH_DIP, dpi).min((room - bw - gap).max(0));
            place(field, inset(RECT { right: f.left + fw, ..f }));
            let bl = f.left + fw + gap;
            place(default, RECT { left: bl, right: (bl + bw).min(f.right.max(bl)), ..f });
            place(reason, r);
        }
        height
    }

    pub fn command(&self, id: u16, code: u32) -> HotkeysSaid {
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

    /// The slot whose field `h` is.
    pub fn field_slot(&self, h: HWND) -> Option<Slot> {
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
        }
    }

    fn default_button(&self, slot: Slot) -> HWND {
        match slot {
            Slot::Summon => self.summon_default,
            Slot::History => self.history_default,
        }
    }

    fn reason(&self, slot: Slot) -> HWND {
        match slot {
            Slot::Summon => self.summon_reason,
            Slot::History => self.history_reason,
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
            controls::set_own_text(field, &field_text(text::label(slot), row, recording == Some(slot), said, &name));
            controls::set_label(self.reason(slot), &line_for(row, said, &name));
            // SAFETY: repainting our own control: the field draws its part from the row and the recording.
            unsafe {
                let _ = InvalidateRect(Some(field), None, false);
            }
        }
    }

    pub fn reason_text(&self, slot: Slot) -> String {
        controls::label_text(self.reason(slot))
    }

    pub fn destroy(&self) {
        destroy_all(&self.all());
    }
}

/// Where the page's items go in a page `width` wide, before scrolling, and the content's height: the hint, then the
/// summon's label, field row and reason line, then the history's.
fn places(dpi: u32, width: i32) -> ([RECT; 7], i32) {
    let inset = s(INSET_DIP, dpi);
    let line = s(LINE_DIP, dpi);
    let label = s(LABEL_DIP, dpi);
    let field = s(FIELD_DIP, dpi);
    let below = line + s(ITEM_GAP_DIP, dpi);
    let block: &[i32] = &[label, field, line];
    let f = flow(width, dpi, &[(block, block)]);
    let hint = RECT { left: inset, top: inset, right: (width - inset).max(inset), bottom: inset + line };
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

    /// The line under a row: a said reason first, else the unavailable line, else nothing.
    #[test]
    fn the_line_is_the_said_reason_then_the_unavailable_state() {
        assert_eq!(line_for(held(), None, "Ctrl+Alt+K"), "");
        assert_eq!(line_for(unavailable(Why::SameAs(Slot::Summon)), None, "Ctrl+Alt+K"), "与呼出快捷键相同，现在不可用。请录制另一个快捷键。");
        assert_eq!(line_for(unavailable(Why::Taken), Some("x"), "Ctrl+Alt+K"), "x");
    }

    /// The release build's 恢复默认 targets are Alt+Space and Alt+Shift+V (R13). Run by `release-proof-pr5.ps1`.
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
