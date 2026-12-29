//! Screenshot page. All values and registration states come from the launcher.
use ft_common::{lang::Text, tr, trf};
use super::{
    hotkeys,
    kit::{self, Event, FieldText, Id, Item},
};
use ft_common::summon::Hotkey;
use ft_prefs_core::table::{Row, Slot, Status, Why};
use ft_shot_core::{
    ocr::{Languages as Installed, Layout, TextSize},
    record::{Rate, Shown},
    settings::{ColorFormat, Format, Key, SaveMode, Selection, Settings},
    wire::Action,
};
use crate::snip::Standing;
use std::cell::{Cell, RefCell};

pub const ACTIONS: [(Key, Action); 6] = [
    (Key::CaptureKey, Action::Capture),
    (Key::OcrKey, Action::Ocr),
    (Key::ClipboardKey, Action::PinClipboard),
    (Key::FileKey, Action::PinFile),
    (Key::ToggleKey, Action::TogglePins),
    (Key::CloseKey, Action::ClosePins),
];

#[derive(Clone)]
pub struct View {
    pub values: Settings,
    pub names: [String; 6],
    pub enabled: bool,
    pub rows: [Option<Row>; 6],
    /// FinalTools as the system's screenshot program.
    pub standing: Standing,
    /// Why the capture's own combination is not used, while it is not.
    pub suspended: Option<String>,
}

pub enum Edit {
    Record(u8, Hotkey),
    Value(Key, Box<Settings>),
    Reset(Key),
    /// 清除 on one of the six keys.
    Clear(u8),
}

#[derive(Clone, Copy)]
struct Hooks {
    current: fn() -> Option<View>,
    apply: fn(Edit) -> Result<(), String>,
}

const READS_KEYS: Text = Text::new(
    "录屏时会读取你在其他程序里按下的键，只用来在画面上显示，不会保存或传送。",
    "While recording, this reads the keys you press in other apps. They only appear in the video and on your display, and are never stored or sent.",
);
const SHOWS_PASSWORDS: Text = Text::new(
    "选择“全部按键”时，输入的密码也会被录进视频。",
    "With “All keys” selected, passwords you type also appear in the video.",
);

/// What the page knows about the installed recognition languages.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Languages {
    /// Not asked, because the plugin is off.
    Unknown,
    Paused,
    Reading,
    Listed(Installed),
    Failed,
}

/// Asks for the default program to be read again, and opens the Settings page where it is chosen (false when that failed).
type DefaultHooks = (fn(), fn() -> bool);

thread_local! {
    static LANGUAGES: RefCell<Languages> = const { RefCell::new(Languages::Unknown) };
    static ASK: Cell<Option<fn() -> Languages>> = const { Cell::new(None) };
    static SHOWN: RefCell<Option<View>> = const { RefCell::new(None) };
    static HOOKS: Cell<Option<Hooks>> = const { Cell::new(None) };
    static DEFAULT_HOOKS: Cell<Option<DefaultHooks>> = const { Cell::new(None) };
    /// The Settings page could not be opened.
    static DEFAULT_FAILED: Cell<bool> = const { Cell::new(false) };
    static QUALITY: RefCell<FieldText> = const { RefCell::new(FieldText::new()) };
    static WARNING: RefCell<Option<(Key, String)>> = const { RefCell::new(None) };
}

const CONTROL: Id = 8000;
const RESET: Id = 8100;
const CLEAR: Id = 8200;
const PICK: Id = 8300;
const PICK_RECORDINGS: Id = 8301;
const DEFAULT: Id = 8400;

/// A shortcut's line when it works.
const REGISTERED: ft_common::lang::Text = ft_common::lang::Text::new("已注册", "Registered");

/// The block at the top of the page: which program Windows takes screenshots with.
pub(super) mod default_text {
    use ft_common::lang::Text;

    pub const YES: Text = Text::new("Windows 的默认截图程序：FinalTools", "The default screenshot app in Windows is FinalTools");
    pub const NO: Text = Text::new("Windows 的默认截图程序：不是 FinalTools", "The default screenshot app in Windows isn’t FinalTools");
    pub const CHOOSE: Text = Text::new("在 Windows 设置中选择…", "Choose in Windows Settings…");
    pub const HOW: Text = Text::new("Windows 只允许由你本人更改默认程序：在打开的页面里找到 MS-SCREENCLIP，把它改为 FinalTools，再回到这里。", "Windows requires you to change default apps yourself. On the page that opens, find MS-SCREENCLIP, change it to FinalTools, then come back here.");
    pub const NOT_LISTED: Text = Text::new("这份 FinalTools 不是用安装程序安装的，Windows 的列表里没有它。请先用安装程序安装。", "This copy of FinalTools wasn’t installed with the installer, so it isn’t in the Windows list. Install FinalTools with the installer first.");
    pub const FAILED: Text = Text::new("无法打开 Windows 设置。请手动打开「设置 → 应用 → 默认应用」。", "Windows Settings couldn’t be opened. Go to Settings › Apps › Default apps.");
    pub const KEY: Text = Text::new("未自行设置截图快捷键时：FinalTools 是默认截图程序则用 Alt+Shift+S，否则用 Ctrl+1。", "If you haven’t set a screenshot shortcut, it’s Alt+Shift+S when FinalTools is the default screenshot app, and Ctrl+1 otherwise.");
}

/// The capture's combination is the system's own, and another program takes Windows' screenshots.
pub(super) fn held_by_system(hotkey: &str) -> String {
    trf!("{hotkey} {}。", "{hotkey}: {}.", crate::snip::KEY_HELD)
}

/// The capture's own combination is one the person gave to action `i`.
pub fn suspended(hotkey: &str, i: u8) -> String {
    trf!("默认的 {hotkey} 已用于{0}，截图现在没有快捷键。请录制另一个，或更改{0}。", "The default shortcut {hotkey} is already used for {0}, so there’s no screenshot shortcut right now. Record another one, or change the shortcut for {0}.", label(i))
}

pub fn install(current: fn() -> Option<View>, apply: fn(Edit) -> Result<(), String>) {
    HOOKS.with(|h| h.set(Some(Hooks { current, apply })));
}

/// `follow` reads again which program the system uses; `choose` opens the Settings page.
pub fn install_default(follow: fn(), choose: fn() -> bool) {
    DEFAULT_HOOKS.with(|h| h.set(Some((follow, choose))));
}

/// The window is active again on the page: the person may come back from Settings.
pub fn active_again() {
    if let Some((follow, _)) = DEFAULT_HOOKS.with(Cell::get) {
        follow();
        pull();
    }
}

pub fn install_languages(ask: fn() -> Languages) {
    ASK.with(|a| a.set(Some(ask)));
}

/// The list is read again each time the page is entered (SC-REQ-802) and when
/// the plugin becomes available or unavailable while the page is shown.
pub fn ask_languages() {
    if super::shows(super::PageId::Screenshot) {
        read_languages();
        super::dirty();
    }
}

fn read_languages() {
    if let Some(ask) = ASK.with(Cell::get) {
        LANGUAGES.with(|l| l.replace(ask()));
    }
}

pub fn answer_languages(list: Option<Installed>) {
    LANGUAGES.with(|l| l.replace(list.map_or(Languages::Failed, Languages::Listed)));
    if super::shows(super::PageId::Screenshot) {
        super::dirty();
    }
}

/// The options, the selected one, and what to say below them.
fn language_row(stored: Option<&str>, languages: &Languages) -> (Vec<String>, usize, Option<Item>) {
    let mut options = vec![tr!("同系统语言", "Same as Windows").to_owned()];
    let mut selected = 0;
    if let Languages::Listed(list) = languages {
        options.extend(list.iter().map(|l| l.shown().to_owned()));
        let at = stored.and_then(|tag| list.iter().position(|l| l.tag.eq_ignore_ascii_case(tag)));
        selected = at.map_or(0, |i| i + 1);
    }
    let missing = stored.filter(|_| selected == 0);
    let listed = matches!(languages, Languages::Listed(_));
    if let Some(tag) = missing {
        selected = options.len();
        options.push(if listed {
            trf!("{tag}（不可用）", "{tag} (unavailable)")
        } else {
            tag.to_owned()
        });
    }
    let line = match languages {
        Languages::Unknown => None,
        Languages::Paused => Some(kit::note(tr!("重新启用扩展后可读取语言", "To see the available languages, turn on the extension"))),
        Languages::Reading => Some(kit::note(tr!("正在读取可用语言…", "Loading available languages…"))),
        Languages::Failed => Some(kit::warn(tr!("无法读取可用语言", "The available languages couldn’t be loaded"))),
        Languages::Listed(list) if list.iter().len() == 0 => {
            Some(kit::warn(tr!("没有可用的识别语言，请在 Windows 设置中安装", "No recognition languages are available. Install one in Windows Settings")))
        }
        Languages::Listed(_) => missing.map(|_| kit::warn(tr!("所选语言不可用，将使用系统语言", "The selected language isn’t available, so the Windows language is used"))),
    };
    (options, selected, line)
}

/// None for the entry of a stored language that is not in the list.
fn chosen_language(n: usize, languages: &Languages) -> Option<Option<String>> {
    match (n.checked_sub(1), languages) {
        (None, _) => Some(None),
        (Some(i), Languages::Listed(list)) => Some(Some(list.iter().nth(i)?.tag.clone())),
        _ => None,
    }
}

pub fn installed() -> bool {
    HOOKS.with(Cell::get).is_some()
}

pub(super) fn current() -> Option<View> {
    SHOWN.with(|v| v.borrow().clone())
}

pub fn pull() {
    if let Some(view) = HOOKS.with(Cell::get).and_then(|hooks| (hooks.current)()) {
        SHOWN.with(|v| v.replace(Some(view)));
    }
}

pub fn row(i: u8) -> Option<Row> {
    SHOWN.with(|v| v.borrow().as_ref()?.rows.get(i as usize).copied().flatten())
}

pub fn label(i: u8) -> &'static str {
    ACTIONS.get(i as usize).map_or(tr!("截图与贴图", "Screenshots & Pins"), |(k, _)| k.label())
}

pub fn holds(hk: Hotkey) -> bool {
    SHOWN.with(|v| v.borrow().as_ref().is_some_and(|v| v.rows.iter().flatten().any(|r| r.holds(hk))))
}

pub fn enter() {
    DEFAULT_FAILED.with(|f| f.set(false));
    if let Some((follow, _)) = DEFAULT_HOOKS.with(Cell::get) {
        follow();
    }
    pull();
    read_languages();
    WARNING.with(|w| w.take());
    QUALITY.with(|q| q.replace(FieldText::new()));
}

/// Which program the system uses is another: what is being recorded or typed stays.
pub fn standing_changed() {
    pull();
    if super::shows(super::PageId::Screenshot) || super::shows(super::PageId::Guide) {
        super::dirty();
    }
}

/// What was said is in the language from before: it goes, and what is being recorded or typed stays.
pub fn language_changed() {
    WARNING.with(|w| w.take());
    pull();
}

pub fn refresh() {
    pull();
    if super::shows(super::PageId::Screenshot) {
        super::cancel_recording("screenshot settings changed");
        WARNING.with(|w| w.take());
        QUALITY.with(|q| q.replace(FieldText::new()));
        super::dirty();
    } else if super::shows(super::PageId::Guide) {
        super::dirty();
    }
}

fn apply(key: Key, edit: Edit) -> bool {
    let Some(hooks) = HOOKS.with(Cell::get) else { return false };
    let result = (hooks.apply)(edit);
    pull();
    let ok = result.is_ok();
    WARNING.with(|w| w.replace(result.err().map(|s| (key, s))));
    if key == Key::Quality && ok {
        QUALITY.with(|q| q.borrow_mut().show(""));
    }
    super::dirty();
    ok
}

pub fn record(i: u8, hk: Hotkey) {
    let slot = Slot::Plugin(i);
    super::hotkeys_say(slot, None);
    if !apply(ACTIONS[i as usize].0, Edit::Record(i, hk)) {
        super::rearm(slot);
    }
}

pub fn commit() -> bool {
    let Some(text) = QUALITY.with(|q| q.borrow().is_typed().then(|| q.borrow().text().to_string())) else {
        return true;
    };
    let Some(mut view) = current().filter(|v| v.enabled) else {
        return true;
    };
    let Some(n) = text.trim().parse::<u8>().ok().filter(|n| (1..=100).contains(n)) else {
        WARNING.with(|w| w.replace(Some((Key::Quality, tr!("请输入 1 到 100 之间的整数。", "Enter a whole number from 1 to 100.").into()))));
        super::dirty();
        return false;
    };
    view.values.quality = n;
    apply(Key::Quality, Edit::Value(Key::Quality, Box::new(view.values)))
}

fn key(id: Id, base: Id) -> Option<Key> {
    Key::ALL.get(id.checked_sub(base)? as usize).copied()
}

/// Opens the page of Windows' settings where the default is chosen.
pub(super) fn choose_default() {
    if let Some((_, choose)) = DEFAULT_HOOKS.with(Cell::get) {
        DEFAULT_FAILED.with(|f| f.set(!choose()));
        super::dirty();
    }
}

pub(super) fn default_failed() -> bool {
    DEFAULT_FAILED.with(Cell::get)
}

pub fn event(event: &Event) {
    if *event == Event::Click(DEFAULT) {
        choose_default();
        return;
    }
    if super::plugins::shot_event(event) {
        return pull();
    }
    let Some(view) = current().filter(|v| v.enabled) else { return };
    let mut next = view.values;
    if matches!(event, Event::Click(_) | Event::Choose(..) | Event::Focus(_)) {
        super::cancel_recording("focus lost");
    }
    let changed = match *event {
        Event::Click(id) if key(id, RESET).is_some() => {
            if let Some(k) = key(id, RESET) {
                super::hotkeys_say(Slot::Plugin((id - RESET) as u8), None);
                apply(k, Edit::Reset(k));
            }
            return;
        }
        Event::Click(id) if (CLEAR..CLEAR + 6).contains(&id) => {
            let i = (id - CLEAR) as u8;
            super::hotkeys_say(Slot::Plugin(i), None);
            apply(ACTIONS[i as usize].0, Edit::Clear(i));
            return;
        }
        Event::Click(id @ (PICK | PICK_RECORDINGS)) => {
            let Some(path) = super::open_window().and_then(|w| crate::dialogs::pick_path(w, true)) else {
                return;
            };
            let (key, folder) = if id == PICK { (Key::Folder, &mut next.folder) } else { (Key::RecordFolder, &mut next.record_folder) };
            *folder = path;
            key
        }
        Event::Click(id) if (CONTROL..CONTROL + 6).contains(&id) => {
            WARNING.with(|w| w.take());
            super::hotkeys_arm(Slot::Plugin((id - CONTROL) as u8));
            return;
        }
        Event::Click(id) => {
            let Some(k) = key(id, CONTROL) else { return };
            let b = match k {
                Key::HidePins => &mut next.hide_pins,
                Key::Topmost => &mut next.topmost,
                Key::Loupe => &mut next.loupe,
                Key::DetectWindows => &mut next.detect_windows,
                Key::OcrCopy => &mut next.ocr_copy,
                Key::OcrPicture => &mut next.ocr_picture,
                Key::OcrMarks => &mut next.ocr_marks,
                Key::RecordSystem => &mut next.record_system,
                Key::RecordMicrophone => &mut next.record_microphone,
                Key::RecordKeys => &mut next.record_keys,
                Key::RecordPointer => &mut next.record_pointer,
                _ => return,
            };
            *b = !*b;
            k
        }
        Event::Choose(id, n) => {
            let Some(k) = key(id, CONTROL) else { return };
            match k {
                Key::Selection if n < 4 => next.selection = [Selection::Toolbar, Selection::Copy, Selection::Save, Selection::Pin][n],
                Key::SaveMode if n < 2 => next.save_mode = [SaveMode::Ask, SaveMode::Automatic][n],
                Key::Format if n < 2 => next.format = [Format::Png, Format::Jpeg][n],
                Key::ColorFormat if n < 3 => next.color_format = [ColorFormat::Hex, ColorFormat::Rgb, ColorFormat::Numbers][n],
                Key::OcrLayout if n < Layout::ALL.len() => next.ocr_layout = Layout::ALL[n],
                Key::OcrSize if n < TextSize::ALL.len() => next.ocr_size = TextSize::ALL[n],
                Key::RecordShown if n < Shown::ALL.len() => next.record_shown = Shown::ALL[n],
                Key::RecordRate if n < Rate::ALL.len() => next.record_rate = Rate::ALL[n],
                Key::Language => match LANGUAGES.with(|l| chosen_language(n, &l.borrow())) {
                    Some(language) => next.language = language,
                    None => return,
                },
                _ => return,
            }
            k
        }
        Event::Typed(id, ref s) if key(id, CONTROL) == Some(Key::Quality) => {
            QUALITY.with(|q| q.borrow_mut().typed(s.clone()));
            return;
        }
        Event::Enter(id) | Event::Blur(id) if key(id, CONTROL) == Some(Key::Quality) => {
            commit();
            return;
        }
        Event::Escape(id) if key(id, CONTROL) == Some(Key::Quality) => {
            enter();
            return;
        }
        _ => return,
    };
    apply(changed, Edit::Value(changed, Box::new(next)));
}

pub fn items(out: &mut Vec<Item>) {
    let Some(view) = current() else { return };
    let s = &view.values;
    let enabled = view.enabled;
    super::plugins::shot_items(out);
    #[cfg(feature = "shot-test-actions")]
    out.push(kit::warn(tr!("验收版本：含测试动作", "Acceptance build: includes test actions")));
    if !enabled {
        out.push(kit::note(tr!("启用后才能更改下面的设置。", "Turn this on to change the settings below.")));
    }
    let Standing { registered, chosen } = view.standing;
    out.push(kit::note(if chosen { default_text::YES.s() } else { default_text::NO.s() }));
    out.push(kit::buttons([kit::button(DEFAULT, default_text::CHOOSE.s())]));
    if DEFAULT_FAILED.with(Cell::get) {
        out.push(kit::warn(default_text::FAILED.s()));
    } else if !registered {
        out.push(kit::note(default_text::NOT_LISTED.s()));
    } else if !chosen {
        out.push(kit::note(default_text::HOW.s()));
    }
    out.push(kit::note(default_text::KEY.s()));
    out.push(Item::Gap);
    let rec = super::RECORDING.with(Cell::get);
    let said = super::HOTKEY_SAID.with(|s| s.borrow().clone());
    for (i, &k) in Key::ALL.iter().enumerate() {
        let id = CONTROL + i as Id;
        let name = k.label();
        let readout = |value: &str| kit::note(&trf!("{name}：{value}", "{name}: {value}"));
        let choice = |opts: &[&str], n: usize| {
            if enabled {
                kit::choice(id, name, opts, Some(n))
            } else {
                readout(opts[n])
            }
        };
        let switch = |value| {
            if enabled {
                kit::switch(id, name, value)
            } else {
                readout(if value { tr!("开", "On") } else { tr!("关", "Off") })
            }
        };
        let mut buttons = Vec::new();
        let mut line = String::new();
        let mut said_below = None;
        let item = match k {
            Key::Selection => choice(&[tr!("显示工具栏", "Show toolbar"), tr!("复制", "Copy"), tr!("保存", "Save"), tr!("贴图", "Pin")], s.selection as usize),
            Key::HidePins => switch(s.hide_pins),
            Key::SaveMode => choice(&[tr!("每次选择位置", "Ask where to save each time"), tr!("自动保存到文件夹", "Automatically save to folder")], s.save_mode as usize),
            Key::Folder => {
                buttons.push(kit::button_if(PICK, tr!("选择…", "Choose…"), enabled));
                readout(&s.folder)
            }
            Key::RecordFolder => {
                buttons.push(kit::button_if(PICK_RECORDINGS, tr!("选择…", "Choose…"), enabled));
                readout(&s.record_folder)
            }
            Key::RecordRate => choice(&Rate::ALL.map(Rate::label), s.record_rate as usize),
            Key::Format => choice(&["PNG", "JPEG"], s.format as usize),
            Key::Quality => QUALITY.with(|q| {
                let mut q = q.borrow_mut();
                q.show_unless_typed(&s.quality.to_string());
                if enabled {
                    q.item(id, name)
                } else {
                    readout(q.text())
                }
            }),
            Key::Topmost => switch(s.topmost),
            Key::Loupe => switch(s.loupe),
            Key::ColorFormat => choice(&[tr!("十六进制", "Hexadecimal"), "RGB", tr!("纯数字", "Numbers only")], s.color_format as usize),
            Key::DetectWindows => switch(s.detect_windows),
            Key::OcrLayout => choice(&Layout::ALL.map(Layout::label), s.ocr_layout as usize),
            Key::OcrCopy => switch(s.ocr_copy),
            Key::OcrPicture => switch(s.ocr_picture),
            Key::OcrMarks => switch(s.ocr_marks),
            Key::RecordSystem => switch(s.record_system),
            Key::RecordMicrophone => switch(s.record_microphone),
            Key::RecordKeys => {
                said_below = Some(kit::note(READS_KEYS.s()));
                switch(s.record_keys)
            }
            Key::RecordShown => {
                said_below = Some(kit::note(SHOWS_PASSWORDS.s()));
                choice(&Shown::ALL.map(Shown::label), s.record_shown as usize)
            }
            Key::RecordPointer => switch(s.record_pointer),
            Key::OcrSize => choice(&TextSize::ALL.map(TextSize::label), s.ocr_size as usize),
            Key::Language => {
                let (options, selected, below) =
                    LANGUAGES.with(|l| language_row(s.language.as_deref(), &l.borrow()));
                said_below = below.filter(|_| enabled);
                choice(
                    &options.iter().map(String::as_str).collect::<Vec<_>>(),
                    selected,
                )
            }
            _ => {
                buttons.push(kit::button_if(CLEAR + i as Id, tr!("清除", "Clear"), enabled));
                let slot = Slot::Plugin(i as u8);
                let recording = rec.slot == Some(slot) && rec.recorder.recording();
                let text = view.names[i].clone();
                if let Some((_, reason)) = said.as_ref().filter(|(other, _)| *other == slot) {
                    line.clone_from(reason);
                } else if let Some(row) = view.rows[i] {
                    line = match row.status {
                        Status::Registered(_) | Status::Yielded => REGISTERED.to_string(),
                        Status::Unavailable(Why::Taken) if i == 0 && crate::snip::frees(row.stored, view.standing) => held_by_system(&text),
                        Status::Unavailable(why) => hotkeys::text::unavailable(&text, why),
                    };
                } else if let Some(why) = view.suspended.as_ref().filter(|_| i == 0 && enabled) {
                    line.clone_from(why);
                }
                if enabled {
                    Item::Hotkey {
                        id,
                        label: name.into(),
                        text: if recording { hotkeys::text::RECORDING.into() } else { text },
                        recording,
                    }
                } else {
                    readout(&text)
                }
            }
        };
        out.push(item);
        buttons.push(kit::button_if(RESET + i as Id, tr!("恢复默认", "Restore Default"), enabled));
        out.push(kit::buttons(buttons));
        if let Some((_, msg)) = WARNING.with(|w| w.borrow().clone()).filter(|(key, _)| *key == k) {
            out.push(kit::warn(&msg));
        } else if !line.is_empty() {
            out.push(if line == REGISTERED { kit::note(&line) } else { kit::warn(&line) });
        }
        out.extend(said_below);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_shot_core::settings::Context;

    fn view(enabled: bool) -> View {
        let mut values = Settings::defaults(&Context {
            pictures: r"C:\Pictures",
            videos: r"C:\Videos",
            installed: &|_| false,
        });
        values.language = Some("zh-Hans".into());
        View {
            enabled,
            values,
            names: Default::default(),
            rows: [None; 6],
            standing: Standing::default(),
            suspended: None,
        }
    }

    #[test]
    fn every_setting_has_a_reset_and_disabled_values_are_read_only() {
        std::thread::spawn(|| {
            for enabled in [true, false] {
                install(if enabled { || Some(view(true)) } else { || Some(view(false)) }, |_| {
                    panic!("unexpected save")
                });
                enter();
                let mut out = Vec::new();
                items(&mut out);
                let mut reset = Vec::new();
                for item in &out {
                    match item {
                        Item::Buttons(buttons) if buttons[0].id == DEFAULT => assert!(buttons[0].enabled),
                        Item::Gap => {}
                        Item::Buttons(buttons) => {
                            let last = buttons.last().unwrap();
                            assert_eq!(last.label, "恢复默认");
                            assert!(buttons.iter().all(|b| b.enabled == enabled));
                            reset.push(last.id);
                        }
                        Item::Text { .. } => {}
                        _ => assert!(enabled),
                    }
                }
                assert_eq!(reset, (RESET..RESET + Key::ALL.len() as Id).collect::<Vec<_>>());
                if enabled {
                    assert_eq!(out.iter().filter(|i| matches!(i, Item::Hotkey { .. })).count(), 6);
                    assert!(out
                        .iter()
                        .any(|i| matches!(i, Item::Choice { options, selected: Some(1), .. } if options[1].label == "zh-Hans")));
                    event(&Event::Typed(CONTROL + 11, "101".into()));
                    assert!(!commit());
                    event(&Event::Escape(CONTROL + 11));
                    assert!(commit());
                } else {
                    assert!(out.contains(&kit::note("启用后才能更改下面的设置。")));
                    for id in reset {
                        event(&Event::Click(id));
                    }
                    event(&Event::Choose(CONTROL + 10, 1));
                }
            }
        })
        .join()
        .unwrap();
    }

    /// Each standing has its own words, and only a program Windows lists is explained how to choose.
    #[test]
    fn the_default_program_block_says_what_the_person_can_do() {
        std::thread::spawn(|| {
            let shown = |standing: Standing| {
                SHOWN.with(|s| s.replace(Some(View { standing, ..view(true) })));
                let mut out = Vec::new();
                items(&mut out);
                out
            };
            for (standing, has, hasnt) in [
                (Standing { registered: false, chosen: false }, [default_text::NO, default_text::NOT_LISTED], default_text::HOW),
                (Standing { registered: true, chosen: false }, [default_text::NO, default_text::HOW], default_text::NOT_LISTED),
                (Standing { registered: true, chosen: true }, [default_text::YES, default_text::KEY], default_text::HOW),
            ] {
                let out = shown(standing);
                assert!(has.iter().all(|t| out.contains(&kit::note(t))), "{standing:?}");
                assert!(!out.contains(&kit::note(hasnt.s())), "{standing:?}");
            }
            install_default(|| {}, || false);
            event(&Event::Click(DEFAULT));
            assert!(shown(Standing { registered: true, chosen: false }).contains(&kit::warn(default_text::FAILED.s())));
        })
        .join()
        .unwrap();
    }

    fn listed(languages: &[(&str, &str)]) -> Languages {
        let list = languages
            .iter()
            .map(|(tag, name)| ft_shot_core::ocr::Language {
                tag: (*tag).into(),
                name: (*name).into(),
                english: (*name).into(),
            });
        Languages::Listed(list.collect::<Vec<_>>().try_into().unwrap())
    }

    #[test]
    fn the_language_row_follows_what_is_known() {
        let known = listed(&[("en-US", "英语(美国)"), ("ja", "日语")]);
        let row = |stored, languages: &Languages| {
            let (options, selected, line) = language_row(stored, languages);
            (options.join("|"), selected, line)
        };
        assert_eq!(
            row(None, &known),
            ("同系统语言|英语(美国)|日语".into(), 0, None)
        );
        assert_eq!(
            row(Some("JA"), &known),
            ("同系统语言|英语(美国)|日语".into(), 2, None)
        );
        assert_eq!(
            row(Some("fr-FR"), &known),
            (
                "同系统语言|英语(美国)|日语|fr-FR（不可用）".into(),
                3,
                Some(kit::warn("所选语言不可用，将使用系统语言"))
            )
        );
        assert_eq!(
            row(None, &listed(&[])),
            (
                "同系统语言".into(),
                0,
                Some(kit::warn("没有可用的识别语言，请在 Windows 设置中安装"))
            )
        );
        for (state, line) in [
            (Languages::Unknown, None),
            (
                Languages::Paused,
                Some(kit::note("重新启用扩展后可读取语言")),
            ),
            (Languages::Reading, Some(kit::note("正在读取可用语言…"))),
            (Languages::Failed, Some(kit::warn("无法读取可用语言"))),
        ] {
            assert_eq!(row(None, &state), ("同系统语言".into(), 0, line.clone()));
            assert_eq!(row(Some("ja"), &state), ("同系统语言|ja".into(), 1, line));
        }
    }

    #[test]
    fn choosing_a_language_stores_its_tag() {
        let known = listed(&[("en-US", "英语(美国)"), ("ja", "日语")]);
        assert_eq!(chosen_language(0, &known), Some(None));
        assert_eq!(chosen_language(2, &known), Some(Some("ja".into())));
        // The stored language that is gone, or not yet known to be there.
        assert_eq!(chosen_language(3, &known), None);
        assert_eq!(chosen_language(1, &Languages::Reading), None);
        assert_eq!(chosen_language(0, &Languages::Failed), Some(None));
    }

    #[test]
    fn the_page_asks_on_every_visit_and_shows_the_answer() {
        std::thread::spawn(|| {
            install(|| Some(view(true)), |_| Ok(()));
            install_languages(|| Languages::Reading);
            for answer in [None, Some(vec![].try_into().unwrap())] {
                enter();
                let shown = || {
                    let mut out = Vec::new();
                    items(&mut out);
                    out
                };
                assert!(shown().contains(&kit::note("正在读取可用语言…")));
                let line = if answer.is_some() {
                    "没有可用的识别语言，请在 Windows 设置中安装"
                } else {
                    "无法读取可用语言"
                };
                answer_languages(answer);
                assert!(shown().contains(&kit::warn(line)));
            }
        })
        .join()
        .unwrap();
    }
}
