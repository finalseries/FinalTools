//! Screenshot page. All values and registration states come from the launcher.
use super::{
    hotkeys,
    kit::{self, Event, FieldText, Id, Item},
};
use ft_common::summon::Hotkey;
use ft_prefs_core::table::{Row, Slot, Status};
use ft_shot_core::{
    settings::{ColorFormat, Format, Key, SaveMode, Selection, Settings},
    wire::Action,
};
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
}

pub enum Edit {
    Record(u8, Hotkey),
    Value(Key, Box<Settings>),
    Reset(Key),
}

#[derive(Clone, Copy)]
struct Hooks {
    current: fn() -> Option<View>,
    apply: fn(Edit) -> Result<(), String>,
}

thread_local! {
    static SHOWN: RefCell<Option<View>> = const { RefCell::new(None) };
    static HOOKS: Cell<Option<Hooks>> = const { Cell::new(None) };
    static QUALITY: RefCell<FieldText> = const { RefCell::new(FieldText::new()) };
    static WARNING: RefCell<Option<(Key, String)>> = const { RefCell::new(None) };
}

const CONTROL: Id = 8000;
const RESET: Id = 8100;
const CLEAR: Id = 8200;
const PICK: Id = 8300;

pub fn install(current: fn() -> Option<View>, apply: fn(Edit) -> Result<(), String>) {
    HOOKS.with(|h| h.set(Some(Hooks { current, apply })));
}

pub fn installed() -> bool {
    HOOKS.with(Cell::get).is_some()
}

fn current() -> Option<View> {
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
    ACTIONS.get(i as usize).map_or("截图与贴图", |(k, _)| k.label())
}

pub fn holds(hk: Hotkey) -> bool {
    SHOWN.with(|v| v.borrow().as_ref().is_some_and(|v| v.rows.iter().flatten().any(|r| r.holds(hk))))
}

pub fn enter() {
    pull();
    WARNING.with(|w| w.take());
    QUALITY.with(|q| q.replace(FieldText::new()));
}

pub fn refresh() {
    pull();
    if super::shows(super::PageId::Screenshot) {
        super::cancel_recording("screenshot settings changed");
        WARNING.with(|w| w.take());
        QUALITY.with(|q| q.replace(FieldText::new()));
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
        WARNING.with(|w| w.replace(Some((Key::Quality, "请输入 1 到 100 之间的整数。".into()))));
        super::dirty();
        return false;
    };
    view.values.quality = n;
    apply(Key::Quality, Edit::Value(Key::Quality, Box::new(view.values)))
}

fn key(id: Id, base: Id) -> Option<Key> {
    Key::ALL.get(id.checked_sub(base)? as usize).copied()
}

pub fn event(event: &Event) {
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
            let k = ACTIONS[i as usize].0;
            apply(k, Edit::Reset(k));
            return;
        }
        Event::Click(PICK) => {
            let Some(path) = super::open_window().and_then(|w| crate::dialogs::pick_path(w, true)) else {
                return;
            };
            next.folder = path;
            Key::Folder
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
                Key::Language if n == 0 => next.language = None,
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
    #[cfg(feature = "shot-test-actions")]
    out.push(kit::warn("验收版本：含测试动作"));
    if !enabled {
        out.push(kit::note("插件已停用"));
    }
    let rec = super::RECORDING.with(Cell::get);
    let said = super::HOTKEY_SAID.with(|s| s.borrow().clone());
    for (i, &k) in Key::ALL.iter().enumerate() {
        let id = CONTROL + i as Id;
        let name = k.label();
        let readout = |value: &str| kit::note(&format!("{name}：{value}"));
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
                readout(if value { "开" } else { "关" })
            }
        };
        let mut buttons = Vec::new();
        let mut line = String::new();
        let item = match k {
            Key::Selection => choice(&["显示工具栏", "复制", "保存", "贴图"], s.selection as usize),
            Key::HidePins => switch(s.hide_pins),
            Key::SaveMode => choice(&["每次选择位置", "自动保存到文件夹"], s.save_mode as usize),
            Key::Folder => {
                buttons.push(kit::button_if(PICK, "选择…", enabled));
                readout(&s.folder)
            }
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
            Key::ColorFormat => choice(&["十六进制", "RGB", "纯数字"], s.color_format as usize),
            Key::DetectWindows => switch(s.detect_windows),
            Key::Language => match &s.language {
                Some(code) => choice(&["同系统语言", code], 1),
                None => choice(&["同系统语言"], 0),
            },
            _ => {
                buttons.push(kit::button_if(CLEAR + i as Id, "清除", enabled));
                let slot = Slot::Plugin(i as u8);
                let recording = rec.slot == Some(slot) && rec.recorder.recording();
                let text = view.names[i].clone();
                if let Some((_, reason)) = said.as_ref().filter(|(other, _)| *other == slot) {
                    line.clone_from(reason);
                } else if let Some(row) = view.rows[i] {
                    line = match row.status {
                        Status::Registered(_) | Status::Yielded => "已注册".into(),
                        Status::Unavailable(why) => hotkeys::text::unavailable(&text, why),
                    };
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
        buttons.push(kit::button_if(RESET + i as Id, "恢复默认", enabled));
        out.push(kit::buttons(buttons));
        if let Some((_, msg)) = WARNING.with(|w| w.borrow().clone()).filter(|(key, _)| *key == k) {
            out.push(kit::warn(&msg));
        } else if !line.is_empty() {
            out.push(if line == "已注册" { kit::note(&line) } else { kit::warn(&line) });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_shot_core::settings::Context;

    fn view(enabled: bool) -> View {
        let mut values = Settings::defaults(&Context {
            pictures: r"C:\Pictures",
            installed: &|_| false,
        });
        values.language = Some("zh-Hans".into());
        View {
            enabled,
            values,
            names: Default::default(),
            rows: [None; 6],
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
                assert_eq!(reset, (RESET..RESET + 17).collect::<Vec<_>>());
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
                    assert!(out.contains(&kit::note("插件已停用")));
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
}
