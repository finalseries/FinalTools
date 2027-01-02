//! Screenshot page. All values and registration states come from the launcher.
use ft_common::{lang::{sentences, Text}, tr, trf};
use super::{
    hotkeys,
    kit::{self, Event, FieldText, Group, Id, Item, Says, Set, Setting},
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
    /// What 恢复默认 comes to.
    defaults: fn() -> Option<Settings>,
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
    static DEFAULTS: RefCell<Option<Settings>> = const { RefCell::new(None) };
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

/// The row of the program Windows takes screenshots with.
pub(super) mod default_text {
    use ft_common::lang::Text;

    pub const TITLE: Text = Text::new("Windows 默认截图程序", "Default screenshot app in Windows");
    pub const YES: Text = Text::new("现在是 FinalTools。", "It’s FinalTools.");
    pub const NO: Text = Text::new("现在不是 FinalTools。", "It isn’t FinalTools.");
    pub const CHOOSE: Text = Text::new("在 Windows 设置中选择…", "Choose in Windows Settings…");
    pub const HOW: Text = Text::new("Windows 只允许由你本人更改默认程序：在打开的页面里找到 MS-SCREENCLIP，把它改为 FinalTools，再回到这里。", "Windows requires you to change default apps yourself. On the page that opens, find MS-SCREENCLIP, change it to FinalTools, then come back here.");
    pub const NOT_LISTED: Text = Text::new("Windows 的列表里没有这份 FinalTools，请先用安装程序安装。", "This copy isn’t in the Windows list. Install FinalTools with the installer first.");
    pub const FAILED: Text = Text::new("无法打开 Windows 设置。请手动打开「设置 → 应用 → 默认应用」。", "Windows Settings couldn’t be opened. Go to Settings › Apps › Default apps.");
}

const OFF: Text = Text::new("启用后才能更改下面的设置。", "Turn this on to change the settings below.");
const DEFAULT_KEY: Text = Text::new("截图快捷键默认是 Ctrl+1；FinalTools 是 Windows 默认截图程序时，默认是 Alt+Shift+S。", "The default screenshot shortcut is Ctrl+1, or Alt+Shift+S while FinalTools is the default screenshot app in Windows.");
const ASKED: Text = Text::new("每次选择位置时，文件夹和格式只是预先选好的，保存时可以更改。", "If you’re asked each time, this folder and format are only the starting choice. You can change them as you save.");

/// The settings under their names, what is said under each card, and each [`Key`] once.
const GROUPS: [(Text, Option<Text>, &[Key]); 6] = [
    (Text::new("快捷键", "Shortcuts"), Some(DEFAULT_KEY), &[Key::CaptureKey, Key::OcrKey, Key::ClipboardKey, Key::FileKey, Key::ToggleKey, Key::CloseKey]),
    (Text::new("框选", "Selecting an area"), None, &[Key::Selection, Key::DetectWindows, Key::DetectControls, Key::Loupe, Key::ColorFormat, Key::HidePins]),
    (Text::new("保存", "Saving"), Some(ASKED), &[Key::SaveMode, Key::Folder, Key::Format, Key::Quality]),
    (Text::new("贴图", "Pins"), None, &[Key::Topmost]),
    (Text::new("文字识别", "Text recognition"), None, &[Key::Language, Key::OcrLayout, Key::OcrSize, Key::OcrCopy, Key::OcrPicture, Key::OcrMarks]),
    (Text::new("录屏", "Screen recording"), None, &[Key::RecordSystem, Key::RecordMicrophone, Key::RecordKeys, Key::RecordShown, Key::RecordPointer, Key::RecordRate, Key::RecordFolder]),
];

/// What the search finds the page by: its rows and the names over them.
pub(super) fn words() -> Vec<&'static str> {
    let rows = GROUPS.into_iter().flat_map(|(title, _, keys)| [title.s()].into_iter().chain(keys.iter().map(|k| k.label())));
    [default_text::TITLE.s(), super::plugins::SHOT_SWITCH.s()].into_iter().chain(rows).collect()
}

/// The capture's combination is the system's own, and another program takes Windows' screenshots.
pub(super) fn held_by_system(hotkey: &str) -> String {
    trf!("{hotkey} {}。", "{hotkey}: {}.", crate::snip::KEY_HELD)
}

/// The capture's own combination is one the person gave to action `i`.
pub fn suspended(hotkey: &str, i: u8) -> String {
    trf!("默认的 {hotkey} 已用于{0}，截图现在没有快捷键。请录制另一个，或更改{0}。", "The default shortcut {hotkey} is already used for {0}, so there’s no screenshot shortcut right now. Record another one, or change the shortcut for {0}.", label(i))
}

pub fn install(current: fn() -> Option<View>, defaults: fn() -> Option<Settings>, apply: fn(Edit) -> Result<(), String>) {
    HOOKS.with(|h| h.set(Some(Hooks { current, defaults, apply })));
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

/// The options, the selected one, what to say of them, and what is wrong with them.
fn language_row(stored: Option<&str>, languages: &Languages) -> (Vec<String>, usize, &'static str, &'static str) {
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
    let (says, warns) = match languages {
        Languages::Unknown => ("", ""),
        Languages::Paused => (tr!("重新启用扩展后可读取语言", "To see the available languages, turn on the extension"), ""),
        Languages::Reading => (tr!("正在读取可用语言…", "Loading available languages…"), ""),
        Languages::Failed => ("", tr!("无法读取可用语言", "The available languages couldn’t be loaded")),
        Languages::Listed(list) if list.iter().len() == 0 => {
            ("", tr!("没有可用的识别语言，请在 Windows 设置中安装", "No recognition languages are available. Install one in Windows Settings"))
        }
        Languages::Listed(_) if missing.is_some() => ("", tr!("所选语言不可用，将使用系统语言", "The selected language isn’t available, so the Windows language is used")),
        Languages::Listed(_) => ("", ""),
    };
    (options, selected, says, warns)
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
    let Some(hooks) = HOOKS.with(Cell::get) else { return };
    if let Some(view) = (hooks.current)() {
        SHOWN.with(|v| v.replace(Some(view)));
    }
    if let Some(defaults) = (hooks.defaults)() {
        DEFAULTS.with(|d| d.replace(Some(defaults)));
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

/// What a row's 恢复默认 and its cross ask for, as the buttons they were said it.
fn plainly(event: &Event) -> Event {
    match *event {
        Event::Press(id, 1) if key(id, CONTROL).is_some() => Event::Click(id - CONTROL + RESET),
        Event::Press(id, 0) if (CONTROL..CONTROL + 6).contains(&id) => Event::Click(id - CONTROL + CLEAR),
        _ => event.clone(),
    }
}

pub fn event(event: &Event) {
    let event = &plainly(event);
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
                Key::DetectControls => &mut next.detect_controls,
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

/// Which program Windows takes screenshots with; how to change it only while there is something to change.
fn default_row(standing: Standing) -> Setting {
    let failed = default_failed();
    let detail = match standing {
        Standing { chosen: true, .. } => default_text::YES.to_string(),
        _ if failed => default_text::NO.to_string(),
        Standing { registered, .. } => sentences([default_text::NO, if registered { default_text::HOW } else { default_text::NOT_LISTED }]),
    };
    kit::row(DEFAULT, default_text::TITLE.s(), kit::act(default_text::CHOOSE.s())).detail(&detail).warns(if failed { default_text::FAILED.s() } else { "" })
}

/// How the six keys are set, and why one of them does not work.
fn hotkey(i: usize, view: &View) -> (Set, String) {
    let slot = Slot::Plugin(i as u8);
    let rec = super::RECORDING.with(Cell::get);
    let recording = rec.slot == Some(slot) && rec.recorder.recording();
    let text = &view.names[i];
    let said = super::HOTKEY_SAID.with(|s| s.borrow().clone()).filter(|(other, _)| *other == slot);
    let line = if let Some((_, reason)) = said {
        reason
    } else if let Some(row) = view.rows[i] {
        match row.status {
            Status::Registered(_) | Status::Yielded => String::new(),
            Status::Unavailable(Why::Taken) if i == 0 && crate::snip::frees(row.stored, view.standing) => held_by_system(text),
            Status::Unavailable(why) => hotkeys::text::unavailable(text, why),
        }
    } else {
        view.suspended.clone().filter(|_| i == 0 && view.enabled).unwrap_or_default()
    };
    let says = if recording { hotkeys::text::RECORDING.s() } else { tr!("未设置", "Not set") };
    (kit::keys(text, says, recording, true), line)
}

fn setting(k: Key, view: &View, defaults: Option<&Settings>) -> Setting {
    let (i, s) = (k as usize, &view.values);
    let id = CONTROL + i as Id;
    let choose = |button: Id| Set::Buttons(vec![kit::button_if(button, tr!("选择…", "Choose…"), view.enabled)]);
    let (mut detail, mut warns) = (String::new(), String::new());
    let set = match k {
        Key::CaptureKey | Key::OcrKey | Key::ClipboardKey | Key::FileKey | Key::ToggleKey | Key::CloseKey => {
            let (set, line) = hotkey(i, view);
            warns = line;
            set
        }
        Key::Selection => kit::pick(&[tr!("显示工具栏", "Show toolbar"), tr!("复制", "Copy"), tr!("保存", "Save"), tr!("贴图", "Pin")], Some(s.selection as usize)),
        Key::HidePins => {
            detail = tr!("开启后，贴图不会被截进去。", "When this is on, pins don’t appear in your screenshots.").into();
            Set::Switch(s.hide_pins)
        }
        Key::SaveMode => kit::pick(&[tr!("每次选择位置", "Ask where to save each time"), tr!("自动保存到文件夹", "Automatically save to folder")], Some(s.save_mode as usize)),
        Key::Folder => {
            detail.clone_from(&s.folder);
            choose(PICK)
        }
        Key::RecordFolder => {
            detail.clone_from(&s.record_folder);
            choose(PICK_RECORDINGS)
        }
        Key::Format => kit::pick(&["PNG", "JPEG"], Some(s.format as usize)),
        Key::Quality => {
            // Whatever the format above: a name that ends in .jpg makes a JPEG too (SC-REQ-311).
            detail = tr!("1 到 100，越大越清晰，文件也越大。", "1 to 100. Higher looks better, but files are larger.").into();
            QUALITY.with(|q| {
                let mut q = q.borrow_mut();
                q.show_unless_typed(&s.quality.to_string());
                kit::number(q.item(id, ""))
            })
        }
        Key::Topmost => Set::Switch(s.topmost),
        Key::Loupe => {
            detail = tr!("放大指针旁的像素。关闭后也不能取色。", "Enlarges the pixels at the pointer. When this is off, you can’t copy colors either.").into();
            Set::Switch(s.loupe)
        }
        Key::ColorFormat => {
            detail = trf!("取色时复制成 {}", "Colors are copied like this: {}", ["#1A2B3C", "rgb(26, 43, 60)", "26, 43, 60"][s.color_format as usize]);
            kit::pick(&[tr!("十六进制", "Hexadecimal"), "RGB", tr!("纯数字", "Numbers only")], Some(s.color_format as usize))
        }
        Key::DetectWindows => {
            detail = tr!("框出指针所在的窗口，点一下就选中。", "Outlines the window at the pointer. Click to select it.").into();
            Set::Switch(s.detect_windows)
        }
        Key::DetectControls => {
            detail = if s.detect_windows {
                tr!("也框出按钮、列表这类控件。只读取它们的位置，不读取文字。", "Outlines buttons, lists and the like too. Only reads where they are, never their text.").into()
            } else {
                tr!("要先打开“窗口自动检测”。", "Turn on “Detect windows automatically” first.").into()
            };
            Set::Switch(s.detect_controls)
        }
        Key::Language => {
            // Always a menu: how many there are is known only once they are read.
            let (options, selected, says, wrong) = LANGUAGES.with(|l| language_row(s.language.as_deref(), &l.borrow()));
            if view.enabled {
                (detail, warns) = (says.into(), wrong.into());
            }
            Set::Popup(options, Some(selected))
        }
        Key::OcrLayout => kit::pick(&Layout::ALL.map(Layout::label), Some(s.ocr_layout as usize)),
        Key::OcrSize => kit::pick(&TextSize::ALL.map(TextSize::label), Some(s.ocr_size as usize)),
        Key::OcrCopy => Set::Switch(s.ocr_copy),
        Key::OcrPicture => Set::Switch(s.ocr_picture),
        Key::OcrMarks => Set::Switch(s.ocr_marks),
        Key::RecordSystem => Set::Switch(s.record_system),
        Key::RecordMicrophone => Set::Switch(s.record_microphone),
        Key::RecordKeys => {
            detail = READS_KEYS.into();
            Set::Switch(s.record_keys)
        }
        Key::RecordShown => {
            detail = SHOWS_PASSWORDS.into();
            kit::pick(&Shown::ALL.map(Shown::label), Some(s.record_shown as usize))
        }
        Key::RecordPointer => Set::Switch(s.record_pointer),
        Key::RecordRate => kit::pick(&Rate::ALL.map(Rate::label), Some(s.record_rate as usize)),
    };
    if let Some((_, why)) = WARNING.with(|w| w.borrow().clone()).filter(|(key, _)| *key == k) {
        warns = why;
    }
    let changed = defaults.is_some_and(|d| {
        let mut reset = s.clone();
        reset.copy_from(k, d);
        reset != *s
    });
    kit::row(id, k.label(), set).detail(&detail).warns(&warns).enabled(view.enabled).undo_if(changed, hotkeys::text::DEFAULT.s())
}

pub fn items(out: &mut Vec<Item>) {
    let Some(view) = current() else { return };
    let mut first = super::plugins::shot_rows();
    first.push(default_row(view.standing));
    let warns = if cfg!(feature = "shot-test-actions") { tr!("验收版本：含测试动作", "Acceptance build: includes test actions") } else { "" };
    let note = if view.enabled { "" } else { OFF.s() };
    out.push(Item::Group(Group { warns: warns.into(), note: note.into(), ..kit::group("", first) }));
    DEFAULTS.with(|d| {
        let d = d.borrow();
        for (title, note, keys) in GROUPS {
            let rows = keys.iter().map(|&k| setting(k, &view, d.as_ref()));
            out.push(Item::Group(kit::noted(kit::group(title.s(), rows), note.map_or("", Text::s))));
        }
    });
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

    fn defaults() -> Option<Settings> {
        Some(Settings { language: None, ..view(true).values })
    }

    fn groups() -> Vec<Group> {
        let mut out = Vec::new();
        items(&mut out);
        out.into_iter().map(|i| if let Item::Group(g) = i { g } else { panic!("{i:?}") }).collect()
    }

    fn row_of(k: Key) -> Setting {
        groups().into_iter().flat_map(|g| g.rows).find(|r| r.id == CONTROL + k as Id).unwrap()
    }

    /// SC-REQ-123: all of them, under a name, in their real form whether they can be set or not.
    #[test]
    fn every_setting_stands_on_the_page_once() {
        assert!(Key::ALL.iter().enumerate().all(|(i, k)| *k as usize == i));
        std::thread::spawn(|| {
            for enabled in [true, false] {
                install(if enabled { || Some(view(true)) } else { || Some(view(false)) }, defaults, |_| panic!("unexpected save"));
                enter();
                let all = groups();
                assert_eq!(all[0].note, if enabled { "" } else { OFF.s() });
                assert!(all[0].rows.iter().all(|r| !r.off), "what turns it on, and Windows' own setting");
                assert!(all[1..].iter().all(|g| !g.title.is_empty() && !g.rows.is_empty()));
                let rows: Vec<Setting> = all.into_iter().skip(1).flat_map(|g| g.rows).collect();
                for &k in Key::ALL {
                    assert_eq!(rows.iter().filter(|r| r.id == CONTROL + k as Id && r.title == k.label()).count(), 1, "{k:?}");
                }
                assert_eq!(rows.len(), Key::ALL.len());
                assert!(rows.iter().all(|r| r.off != enabled && !matches!(r.set, Set::Info(..))));
                assert_eq!(rows.iter().filter(|r| matches!(r.set, Set::Hotkey { .. })).count(), 6);
                assert!(matches!(&row_of(Key::Language).set, Set::Popup(options, Some(1)) if options[1] == "zh-Hans"));
                assert!(words().iter().all(|w| groups().iter().any(|g| g.title == *w || g.rows.iter().any(|r| r.title == *w)) || *w == super::super::plugins::SHOT_SWITCH));
                if enabled {
                    event(&Event::Typed(CONTROL + 11, "101".into()));
                    assert!(!commit());
                    assert!(row_of(Key::Quality).warns.contains("100"));
                    event(&Event::Escape(CONTROL + 11));
                    assert!(commit() && row_of(Key::Quality).warns.is_empty());
                } else {
                    for i in 0..Key::ALL.len() as Id {
                        event(&Event::Click(RESET + i));
                        event(&Event::Press(CONTROL + i, 1));
                        event(&Event::Press(CONTROL + i, 0));
                    }
                    event(&Event::Choose(CONTROL + 10, 1));
                }
            }
        })
        .join()
        .unwrap();
    }

    /// 恢复默认 stands on what is not the default, and a cross on a key that is set; both do what their old buttons did.
    #[test]
    fn only_what_was_changed_can_be_put_back() {
        thread_local! {
            static DONE: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
        }
        std::thread::spawn(|| {
            install(
                || {
                    let mut v = view(true);
                    v.values.capture_key = Some(String::new());
                    v.values.quality = 60;
                    v.names[1] = "Ctrl+Alt+K".into();
                    v.values.ocr_key = Some("Ctrl+Alt+K".into());
                    Some(v)
                },
                defaults,
                |edit| {
                    DONE.with(|d| {
                        d.borrow_mut().push(match edit {
                            Edit::Reset(k) => format!("reset {k:?}"),
                            Edit::Clear(i) => format!("clear {i}"),
                            Edit::Record(..) | Edit::Value(..) => panic!("another edit"),
                        })
                    });
                    Ok(())
                },
            );
            enter();
            let undo: Vec<Key> = Key::ALL.iter().copied().filter(|k| !row_of(*k).undo.is_empty()).collect();
            assert_eq!(undo, [Key::CaptureKey, Key::OcrKey, Key::Quality, Key::Language]);
            assert!(matches!(row_of(Key::CaptureKey).set, Set::Hotkey { keys, says, .. } if keys.is_empty() && says == "未设置"));
            assert!(matches!(row_of(Key::OcrKey).set, Set::Hotkey { keys, clears: true, .. } if keys == ["Ctrl", "Alt", "K"]));
            for e in [Event::Press(CONTROL + 11, 1), Event::Click(RESET + 11), Event::Press(CONTROL, 1), Event::Press(CONTROL + 1, 0), Event::Click(CLEAR + 1)] {
                event(&e);
            }
            // No cross on any other row.
            event(&Event::Press(CONTROL + 11, 0));
            assert_eq!(DONE.with(RefCell::take), ["reset Quality", "reset Quality", "reset CaptureKey", "clear 1", "clear 1"]);
        })
        .join()
        .unwrap();
    }

    /// A key that works says nothing; one that does not says why.
    #[test]
    fn a_key_says_only_what_is_wrong() {
        std::thread::spawn(|| {
            let held = ft_prefs_core::table::HotkeyId::from_message(1).unwrap();
            for (status, says) in [(Status::Registered(held), false), (Status::Yielded, false), (Status::Unavailable(Why::Taken), true)] {
                let mut v = view(true);
                v.names[1] = "Ctrl+Alt+K".into();
                v.rows[1] = Some(Row { stored: Hotkey::DEFAULT, status });
                SHOWN.with(|s| s.replace(Some(v)));
                assert_eq!(!row_of(Key::OcrKey).warns.is_empty(), says, "{status:?}");
            }
            SHOWN.with(|s| s.replace(Some(View { suspended: Some("why".into()), ..view(true) })));
            assert_eq!((row_of(Key::CaptureKey).warns, row_of(Key::OcrKey).warns), ("why".into(), String::new()));
        })
        .join()
        .unwrap();
    }

    /// Each standing has its own words, and only a program Windows lists is explained how to choose.
    #[test]
    fn the_default_program_row_says_what_the_person_can_do() {
        std::thread::spawn(|| {
            let shown = |standing: Standing| {
                SHOWN.with(|s| s.replace(Some(View { standing, ..view(true) })));
                groups().remove(0).rows.pop().unwrap()
            };
            for (standing, has, hasnt) in [
                (Standing { registered: false, chosen: false }, [default_text::NO, default_text::NOT_LISTED], default_text::HOW),
                (Standing { registered: true, chosen: false }, [default_text::NO, default_text::HOW], default_text::NOT_LISTED),
                (Standing { registered: true, chosen: true }, [default_text::YES; 2], default_text::HOW),
            ] {
                let row = shown(standing);
                assert!(has.iter().all(|t| row.detail.contains(t.s())), "{standing:?}");
                assert!(!row.detail.contains(hasnt.s()) && row.warns.is_empty(), "{standing:?}");
            }
            assert_eq!(groups()[1].note, DEFAULT_KEY);
            install_default(|| {}, || false);
            event(&Event::Click(DEFAULT));
            assert_eq!(shown(Standing { registered: true, chosen: false }).warns, default_text::FAILED);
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
            let (options, selected, says, warns) = language_row(stored, languages);
            (options.join("|"), selected, says, warns)
        };
        assert_eq!(
            row(None, &known),
            ("同系统语言|英语(美国)|日语".into(), 0, "", "")
        );
        assert_eq!(
            row(Some("JA"), &known),
            ("同系统语言|英语(美国)|日语".into(), 2, "", "")
        );
        assert_eq!(
            row(Some("fr-FR"), &known),
            (
                "同系统语言|英语(美国)|日语|fr-FR（不可用）".into(),
                3,
                "",
                "所选语言不可用，将使用系统语言"
            )
        );
        assert_eq!(
            row(None, &listed(&[])),
            (
                "同系统语言".into(),
                0,
                "",
                "没有可用的识别语言，请在 Windows 设置中安装"
            )
        );
        for (state, says, warns) in [
            (Languages::Unknown, "", ""),
            (Languages::Paused, "重新启用扩展后可读取语言", ""),
            (Languages::Reading, "正在读取可用语言…", ""),
            (Languages::Failed, "", "无法读取可用语言"),
        ] {
            assert_eq!(row(None, &state), ("同系统语言".into(), 0, says, warns));
            assert_eq!(row(Some("ja"), &state), ("同系统语言|ja".into(), 1, says, warns));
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
            install(|| Some(view(true)), defaults, |_| Ok(()));
            install_languages(|| Languages::Reading);
            for answer in [None, Some(vec![].try_into().unwrap())] {
                enter();
                assert_eq!(row_of(Key::Language).detail, "正在读取可用语言…");
                let line = if answer.is_some() {
                    "没有可用的识别语言，请在 Windows 设置中安装"
                } else {
                    "无法读取可用语言"
                };
                answer_languages(answer);
                assert_eq!(row_of(Key::Language).warns, line);
            }
        })
        .join()
        .unwrap();
    }
}
