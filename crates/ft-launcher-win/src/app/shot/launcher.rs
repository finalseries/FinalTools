//! Runtime launcher registrations and the per-data-folder switch.
use ft_common::{lang::Text, summon::Hotkey};
use ft_common::trf;
use super::{submit, Command, Event, EventSource, Status, ToHelper};
use ft_launcher_core::{
    catalog::EntryKey,
    session::{Extension, Session},
};
use ft_shot_core::wire::Action;
use ft_ui::gauge::Stickers;
use std::{cell::Cell, io, path::Path};

struct Row {
    id: &'static str,
    display: Text,
    /// The display in both languages is among them, so the row is found by either (04's REQ-442).
    aliases: &'static [&'static str],
    glyph: char,
    action: Option<Action>,
}

/// Not to be taken for the tools of Windows and of others.
const CAPTURE: Text = Text::new("FinalTools 截图", "FinalTools Screenshot");

/// The window that lists every pin.
pub(crate) const MANAGE: &str = "shot|manage";

const ROWS: &[Row] = &[
    Row { id: "shot|capture", display: CAPTURE, aliases: &["FinalTools 截图", "FinalTools Screenshot", "截图", "截屏", "Screenshot", "截圖", "螢幕截圖"], glyph: '\u{E722}', action: Some(Action::Capture) },
    Row { id: "shot|ocr", display: Text::new("文字识别", "Recognize Text"), aliases: &["文字识别", "Recognize Text", "识别文字", "OCR", "文字辨識", "辨識文字"], glyph: '\u{E8D2}', action: Some(Action::Ocr) },
    Row { id: "shot|clipboard", display: Text::new("从剪贴板贴图", "Pin from Clipboard"), aliases: &["从剪贴板贴图", "贴图", "Pin from Clipboard", "從剪貼簿貼圖"], glyph: '\u{E77F}', action: Some(Action::PinClipboard) },
    Row { id: "shot|file", display: Text::new("从文件贴图", "Pin from File"), aliases: &["从文件贴图", "打开图片贴图", "Pin from File", "從檔案貼圖"], glyph: '\u{E8E5}', action: Some(Action::PinFile) },
    Row { id: "shot|toggle", display: Text::new("收起或显示所有贴图", "Show or Hide All Pins"), aliases: &["收起或显示所有贴图", "Show or Hide All Pins", "隐藏贴图", "显示贴图", "Toggle Pins", "收起貼圖"], glyph: '\u{E7B3}', action: Some(Action::TogglePins) },
    Row { id: "shot|close", display: Text::new("关闭所有贴图", "Close All Pins"), aliases: &["关闭所有贴图", "清除贴图", "Close All Pins", "關閉所有貼圖"], glyph: '\u{E894}', action: Some(Action::ClosePins) },
    Row { id: MANAGE, display: Text::new("贴图管理", "Manage Pins"), aliases: &["贴图管理", "管理贴图", "Manage Pins", "貼圖管理", "管理貼圖"], glyph: '\u{E8A9}', action: Some(Action::ManagePins) },
    Row { id: "shot|record", display: Text::new("录屏", "Record Screen"), aliases: &["录屏", "屏幕录制", "录制屏幕", "Record Screen", "Screen Recording", "錄屏", "螢幕錄影"], glyph: '\u{E714}', action: Some(Action::Record) },
    Row { id: "shot|end", display: Text::new("结束截图扩展", "Force Quit Screenshot Extension"), aliases: &["结束截图扩展", "Force Quit Screenshot Extension", "结束截图插件", "Force Quit Screenshot Plug-in", "强制结束截图", "Kill Screenshot Plug-in", "結束截圖插件"], glyph: '\u{E71A}', action: None },
    #[cfg(feature = "shot-test-actions")]
    Row { id: "shot|overlay", display: Text::new("测试：画面", "Test: overlay"), aliases: &["测试：画面", "Test: overlay"], glyph: '\u{E722}', action: Some(Action::TestOverlay) },
    #[cfg(feature = "shot-test-actions")]
    Row { id: "shot|hang", display: Text::new("测试：卡住", "Test: hang"), aliases: &["测试：卡住", "Test: hang"], glyph: '\u{E722}', action: Some(Action::TestHangUi) },
    #[cfg(feature = "shot-test-actions")]
    Row { id: "shot|crash", display: Text::new("测试：崩溃", "Test: crash"), aliases: &["测试：崩溃", "Test: crash"], glyph: '\u{E722}', action: Some(Action::TestCrash) },
];

thread_local! {
    static STATUS: Cell<Status> = const { Cell::new(Status::Disabled) };
    /// All pins and the hidden ones among them.
    static PINS: Cell<(u32, u32)> = const { Cell::new((0, 0)) };
}

/// What the input row shows of the pins: nothing without any, or where the window that lists them could not be opened.
pub(crate) fn stickers() -> Option<Stickers> {
    let (count, hidden) = PINS.get();
    (count > 0 && status().actions_and_hotkeys()).then(|| Stickers { count, text: says(count, hidden) })
}

fn says(count: u32, hidden: u32) -> String {
    let hidden = if hidden > 0 { trf!("（{hidden} 张已隐藏）", " ({hidden} hidden)") } else { String::new() };
    trf!(zh: ("{count} 张贴图{hidden}，点击管理"), en: ("{}{hidden}. Click to manage", ft_common::lang::count(count, "pin", "pins")))
}

/// Pins came, went, or were hidden or shown.
pub(super) fn pins_changed(now: (u32, u32)) {
    PINS.set(now);
    super::super::gui::refresh();
    super::super::write_test_state();
}

pub(crate) fn status() -> Status {
    STATUS.get()
}

pub(crate) fn switch(on: bool) {
    let event = if on { Event::Enable } else { Event::Request(EventSource::Disable) };
    submit(Command::Control(event));
}

fn install(session: &mut Session, on: bool) {
    let rows = ROWS.iter().filter(|_| on).map(|r| Extension {
        key: EntryKey::new(r.id),
        display: r.display.s().into(),
        aliases: r.aliases,
        glyph: r.glyph,
        leads: if r.id == "shot|capture" { &["截图", "screenshot"] } else { &[] },
    });
    session.replace_extensions(rows, on.then_some(Text::new("系统截图工具", "Windows screenshot tool")));
}

const MARKER: &str = "screenshot-enabled";

// Sample before Store::open and the log thread create evidence of this launch.
pub(crate) fn fresh(dir: &Path) -> bool {
    ["launcher.log", "launcher.log.1", "settings.json", "clipboard.json", "actions.json", "preferences.json", "userdata.json"]
        .iter()
        .all(|file| matches!(dir.join(file).try_exists(), Ok(false)))
}

fn save(dir: &Path, on: bool) {
    if ft_win_common::files::write_replace(&dir.join(MARKER), if on { "1" } else { "0" }).is_err() {
        super::super::log("shot.switch_write_failed");
    }
}

fn initial(dir: &Path, fresh: bool) -> bool {
    use std::io::Read;
    let mut bytes = Vec::with_capacity(2);
    let read = std::fs::File::open(dir.join(MARKER))
        .and_then(|file| file.take(2).read_to_end(&mut bytes));
    match read {
        Ok(1) if bytes[0] == b'1' => true,
        Ok(1) if bytes[0] == b'0' => false,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            save(dir, fresh);
            fresh
        }
        _ => {
            super::super::log("shot.switch_unreadable");
            false
        }
    }
}

pub(crate) fn init(session: &mut Session, dir: &Path, fresh: bool) {
    let on = initial(dir, fresh);
    STATUS.set(if on { Status::Enabled } else { Status::Disabled });
    install(session, on);
}

/// Its rows have their names in the language now.
pub(crate) fn language_changed(session: &mut Session) {
    install(session, status().actions_and_hotkeys());
}

// Only the monitor decides whether a requested disable took effect. A cancelled
// confirmation never reaches this function. Pausing is scoped to this process.
pub(super) fn changed(status: Status) {
    if status == Status::Exiting {
        return;
    }
    let on = status.actions_and_hotkeys();
    if STATUS.replace(status).actions_and_hotkeys() != on {
        let visible = super::super::with(|a| {
            save(a.store.dir(), on);
            install(&mut a.session, on);
            a.session.visible()
        });
        super::super::shot_settings::enabled(on);
        if visible == Some(true) {
            super::super::apply(ft_launcher_core::session::Effect::Redraw);
        }
    }
    crate::centre::plugins_changed();
}

/// The shortcuts of the row that starts a recording and ends it.
pub(crate) fn ends(app: &mut super::super::App) -> Vec<Hotkey> {
    let list = app.table.command_list();
    let record = list.iter().filter(|c| ROWS.iter().any(|r| r.action == Some(Action::Record) && r.id == c.target.key().as_str()));
    record.map(|c| c.hotkey).collect()
}

pub(crate) fn invoke(ticket: u64, key: &EntryKey, trigger_window: u64) -> bool {
    let Some(row) = ROWS.iter().find(|r| r.id == key.as_str()) else { return false };
    let run = if let Some(action) = row.action {
        let Some((settings, ends)) = super::super::with(|a| (a.screenshot.values.clone(), ends(a))) else { return false };
        super::tell_in_use(trigger_window);
        Some(ToHelper::Run { action, trigger_window, settings: Box::new(settings), ends, program: None })
    } else {
        None
    };
    submit(Command::Launcher { ticket, run })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn first_install_upgrade_and_explicit_choice_are_distinct() {
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("ft-shot-switch-{}-{stamp}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        assert!(fresh(&dir));
        assert!(initial(&dir, fresh(&dir)));
        fs::write(dir.join("launcher.log"), "").unwrap();
        assert!(!fresh(&dir));
        assert!(initial(&dir, fresh(&dir)));
        fs::remove_file(dir.join(MARKER)).unwrap();
        assert!(!initial(&dir, fresh(&dir)));
        fs::remove_file(dir.join("launcher.log")).unwrap();
        assert!(!initial(&dir, fresh(&dir)));
        fs::remove_file(dir.join(MARKER)).unwrap();
        fs::write(dir.join("preferences.json"), "{}").unwrap();
        assert!(!initial(&dir, fresh(&dir)));
        save(&dir, true);
        assert!(initial(&dir, false));
        fs::write(dir.join(MARKER), "invalid").unwrap();
        assert!(!initial(&dir, true));
        assert_eq!(fs::read(dir.join(MARKER)).unwrap(), b"invalid");
        fs::remove_file(dir.join(MARKER)).unwrap();
        fs::create_dir(dir.join(MARKER)).unwrap();
        assert!(!initial(&dir, true));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_input_row_tells_how_many_pins_there_are_and_how_many_are_hidden() {
        assert_eq!(says(1, 0), "1 张贴图，点击管理");
        assert_eq!(says(3, 2), "3 张贴图（2 张已隐藏），点击管理");
        STATUS.set(Status::Enabled);
        assert_eq!(stickers(), None);
        PINS.set((2, 0));
        assert_eq!(stickers().map(|s| s.count), Some(2));
        STATUS.set(Status::Disabled);
        assert_eq!(stickers(), None);
    }

    #[test]
    fn registrations_cover_every_official_run_and_end() {
        use Action::*;
        let actions: Vec<_> = ROWS.iter().take(9).map(|r| r.action).collect();
        assert_eq!(actions, [Some(Capture), Some(Ocr), Some(PinClipboard), Some(PinFile), Some(TogglePins), Some(ClosePins), Some(ManagePins), Some(Record), None]);
        #[cfg(not(feature = "shot-test-actions"))]
        assert_eq!(ROWS.len(), 9);
        for r in ROWS {
            assert!(r.display.both().iter().all(|name| r.aliases.contains(name)), "{} is found by its name in either language", r.id);
        }
    }
}
