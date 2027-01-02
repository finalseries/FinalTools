//! The host may swap its action source while the launcher is already visible.
use ft_actions_core::registry::Named;
use ft_common::lang::Text;
use ft_launcher_core::{
    catalog::EntryKey,
    placement::{Dpi, MonitorInfo, PlaceInput, RectPx},
    session::{Action, ActionOutcome, Asked, Choice, Command, Confirm, Effect, EndPlugin, Event, Extension, Key, MenuItem, Notice, Pick, Section, Session, PIN_PLACE},
    settings::Settings,
    user::UserData,
};

fn summon(s: &mut Session) {
    let at = PlaceInput { pointer_monitor: 0, foreground_monitor: 0 };
    s.handle(1, Event::Hotkey { focused: false, at });
    s.handle(2, Event::TextChanged(String::new()));
}

fn session() -> Session {
    session_of(Default::default())
}

fn session_of(user: UserData) -> Session {
    let bounds = RectPx { left: 0, top: 0, right: 1920, bottom: 1080 };
    let screen = MonitorInfo { primary: true, bounds, work: bounds, dpi: Dpi(96) };
    let mut s = Session::with_actions(Default::default(), user, vec![screen], Default::default());
    summon(&mut s);
    s
}

fn capture() -> Extension {
    Extension { key: EntryKey::new("shot|capture"), display: "FinalTools 截图".into(), aliases: &["畫面", "Screenshot", "截圖"], glyph: 'x', leads: &["截图", "screenshot"] }
}

#[test]
fn replacing_results_retains_builtin_identity_and_aliases() {
    let mut s = session();
    let key = EntryKey::for_named(Named::Screenshot);
    s.handle(3, Event::TextChanged("截图".into()));
    s.replace_extensions([capture()], Some(Text::new("系统截图工具", "Windows screenshot tool")));
    assert_eq!(s.named_display(Named::Screenshot), "系统截图工具");
    assert_eq!(s.target_label(&key).unwrap().0, "系统截图工具");
    assert_eq!(s.view().extensions[0].extension.display, "FinalTools 截图");
    let builtin = |s: &Session| s.view().actions.iter().any(|a| a.action == Action::Named(Named::Screenshot));
    assert!(builtin(&s));
    for query in ["系统截图工具", "截图", "截屏", "截圖", "螢幕截圖", "Screenshot"] {
        s.handle(4, Event::TextChanged(query.into()));
        assert!(builtin(&s), "{query}");
    }
    s.handle(5, Event::TextChanged("jietu".into()));
    assert_eq!(s.view().extensions.len(), 1);
    s.handle(6, Event::TextChanged("畫面".into()));
    assert_eq!(s.view().extensions[0].matched.as_deref(), Some("畫面"));
    s.replace_extensions([Extension { key: EntryKey::new("other"), display: "画面".into(), aliases: &[], glyph: 'y', leads: &[] }], None);
    assert!(s.view().extensions.is_empty());
    s.handle(7, Event::TextChanged("画面".into()));
    assert_eq!(s.view().extensions[0].extension.key.as_str(), "other");
    s.replace_extensions([], None);
    assert!(s.view().extensions.is_empty());
    assert_eq!(s.named_display(Named::Screenshot), "截图");
    s.handle(8, Event::TextChanged("截图".into()));
    assert!(builtin(&s));
    assert!(s.view().extensions.is_empty());
}

#[test]
fn extension_hides_first_learns_on_dispatch_and_keeps_pins_while_disabled() {
    let mut s = session();
    s.replace_extensions([capture()], None);
    s.handle(3, Event::TextChanged("畫面".into()));
    let effects = s.handle(4, Event::Key { key: Key::Enter, composing: false });
    let [Effect::HideForExtension, Effect::RunExtension { ticket, key }] = &effects[..] else {
        panic!("{effects:?}");
    };
    assert_eq!(*key, capture().key);
    assert!(s.user().recents.is_empty());
    s.handle(5, Event::ActionFinished { ticket: *ticket, outcome: ActionOutcome::Done });
    assert_eq!(s.user().history.total(key), 1);
    summon(&mut s);
    assert_eq!(s.view().extensions[0].section, Section::Recent);
    let menu = s.handle(6, Event::RowMenu(0));
    assert!(matches!(menu.last(), Some(Effect::ShowMenu { items, .. }) if items == &[MenuItem::Pin, MenuItem::RemoveFromRecents]));
    s.handle(7, Event::MenuChosen { key: key.clone(), item: MenuItem::Pin });
    assert_eq!(s.view().extensions[0].section, Section::Pinned);
    let stamp = s.pins_stamp();
    s.replace_extensions([], None);
    assert!(s.view().extensions.is_empty());
    assert!(s.user().pinned.contains(key));
    // What the next frame shows has its own stamp, which an event that changes no pin leaves.
    let next = s.pins_stamp();
    s.handle(7, Event::Scrolled(1));
    assert!(next > stamp && s.pins_stamp() == next);
    s.replace_extensions([capture()], None);
    assert_eq!(s.view().extensions[0].section, Section::Pinned);
    s.handle(8, Event::RowMenu(0));
    s.handle(9, Event::MenuChosen { key: key.clone(), item: MenuItem::Unpin });
    assert_eq!(s.view().extensions[0].section, Section::Recent);
}

/// The host's own button for one runs it as its row does; it is no recent one for that.
#[test]
fn an_extension_asked_for_by_its_button_hides_and_runs() {
    let mut s = session();
    let ask = || Event::ExtensionAsked(capture().key);
    assert!(s.handle(3, ask()).is_empty(), "it is not there");
    s.replace_extensions([capture()], None);
    let effects = s.handle(4, ask());
    let [Effect::HideForExtension, Effect::RunExtension { ticket, key }] = &effects[..] else {
        panic!("{effects:?}");
    };
    assert_eq!(*key, capture().key);
    assert!(!s.visible());
    s.handle(5, Event::ActionFinished { ticket: *ticket, outcome: ActionOutcome::Done });
    assert!(s.user().recents.is_empty() && s.user().history.total(key) == 0);
    assert!(s.handle(6, ask()).is_empty(), "the window is hidden");
}

/// Two of one name, which are nowhere, are told apart by their numbers; one of another name needs none.
#[test]
fn pinned_extensions_of_one_name_have_numbers() {
    let mut s = session();
    let of = |key: &str, display: &'static str| Extension { key: EntryKey::new(key), display: display.into(), aliases: &[], glyph: 'x', leads: &[] };
    let all = [of("a", "翻译"), of("b", "截图"), of("c", "翻译")];
    s.replace_extensions(all.clone(), None);
    for e in &all {
        s.handle(3, Event::Command(Command::Pin(e.key.clone())));
    }
    assert_eq!(s.view().pins.len(), 3);
    assert_eq!([0, 1, 2].map(|n| s.view().pinned_detail(n)), [Some("(1)"), None, Some("(3)")]);
}

/// REQ-66: one pinned from its menu where the pinned area is full is kept, and the notice says why it does not show.
#[test]
fn an_extension_pinned_past_the_limit_is_told() {
    let mut s = session();
    let of = |key: &str, display: &'static str| Extension { key: EntryKey::new(key), display: display.into(), aliases: &[], glyph: 'x', leads: &[] };
    s.replace_extensions([of("a", "翻译"), of("b", "取色")], None);
    s.handle(3, Event::SettingsChanged(Settings { pinned_limit: 1, ..Settings::default() }));
    s.handle(3, Event::Command(Command::Pin(EntryKey::new("a"))));
    s.handle(4, Event::TextChanged("取色".into()));
    let at = s.view().picks().position(|(_, p)| matches!(p, Pick::Extension(_))).unwrap();
    s.handle(5, Event::RowMenu(at));
    let told = |effects: &[Effect]| effects.iter().any(|e| *e == Effect::Notify(Notice::PinnedPastLimit { name: "取色".into(), limit: 1 }));
    let effects = s.handle(6, Event::MenuChosen { key: EntryKey::new("b"), item: MenuItem::Pin });
    assert!(told(&effects), "{effects:?}");
    assert!(s.user().pinned.contains(&EntryKey::new("b")));
}

#[test]
fn the_leading_extension_is_first_whatever_was_learned() {
    let mut s = session();
    s.replace_extensions([capture()], None);
    let first = |s: &Session| matches!(s.view().pick(0), Some(Pick::Extension(e)) if e.extension.key == capture().key);
    // The built-in one is chosen again and again.
    for i in 0..9 {
        s.handle(3, Event::TextChanged("截图".into()));
        let at = s.view().picks().position(|(_, p)| matches!(p, Pick::Action(_))).unwrap();
        for _ in 0..at {
            s.handle(4, Event::Key { key: Key::Down, composing: false });
        }
        let effects = s.handle(5 + i, Event::Key { key: Key::Enter, composing: false });
        for e in effects {
            if let Effect::Run { ticket, .. } = e {
                s.handle(6, Event::ActionFinished { ticket, outcome: ActionOutcome::Done });
            }
        }
        summon(&mut s);
    }
    for query in ["截图", "截圖", "截", " 截图 ", "screenshot", "Screenshot", "screens"] {
        s.handle(9, Event::TextChanged(query.into()));
        assert!(first(&s), "{query}");
        assert_eq!(s.view().selected, Some(0));
        assert!(s.view().first_is_settled, "{query}");
    }
    // A few letters say too little.
    s.handle(9, Event::TextChanged("scr".into()));
    assert!(!first(&s));
    assert!(!s.view().first_is_settled);
}

fn plugin(id: &str, name: &'static str) -> Extension {
    Extension { key: EntryKey::new(format!("plugin|{id}")), display: name.into(), aliases: &[], glyph: 'p', leads: &[] }
}

/// The host shows a plug-in's row and finds it; the session keeps its pin, shows it among the pinned ones and has it opened
/// without hiding, since a panel is in this window.
#[test]
fn a_plugin_is_pinned_from_its_row_and_opened_from_its_pin() {
    let mut s = session();
    let volume = plugin("volume", "音量");
    s.replace_plugins(vec![volume.clone()]);
    s.handle(3, Event::TextChanged("音量".into()));
    assert!(s.view().extensions.is_empty(), "its row is the host's");
    let menu = s.handle(4, Event::PluginMenu(volume.key.clone()));
    assert!(matches!(menu.last(), Some(Effect::ShowMenu { key, items }) if *key == volume.key && items == &[MenuItem::Pin]));
    let saved = s.handle(5, Event::MenuChosen { key: volume.key.clone(), item: MenuItem::Pin });
    assert!(saved.contains(&Effect::SaveUserData));
    let menu = s.handle(6, Event::PluginMenu(volume.key.clone()));
    assert!(matches!(menu.last(), Some(Effect::ShowMenu { items, .. }) if items == &[MenuItem::Unpin]));

    s.handle(7, Event::TextChanged(String::new()));
    assert_eq!(s.view().pins.len(), 1);
    assert_eq!(s.view().extensions[0].extension.display, "音量");
    assert_eq!(s.handle(8, Event::Key { key: Key::Enter, composing: false }), [Effect::OpenPlugin(volume.key.clone())]);
    assert!(s.visible() && s.user().recents.is_empty());

    // Switched off, or being updated: its pin is kept for when it is there again.
    s.replace_plugins(Vec::new());
    assert!(s.view().pins.is_empty() && s.user().pinned == [volume.key.clone()]);
    assert!(s.handle(9, Event::PluginMenu(volume.key.clone())).is_empty());
    s.replace_plugins(vec![volume.clone()]);
    assert_eq!(s.view().pins.len(), 1);

    s.handle(10, Event::PluginPinToggled(volume.key.clone()));
    assert!(s.view().pins.is_empty() && s.user().pinned.is_empty());
    s.handle(11, Event::PluginPinToggled(volume.key.clone()));
    assert_eq!(s.user().pinned, [volume.key]);
}

/// REQ-92: one that opened is the most recent, whether or not the window is still there, and nothing is learned from it.
#[test]
fn an_opened_plugin_is_the_most_recent_one() {
    let mut s = session();
    let (volume, disk) = (plugin("volume", "音量"), plugin("disk", "磁盘空间"));
    s.replace_extensions([capture()], None);
    s.replace_plugins(vec![volume.clone(), disk.clone()]);
    let recent = |s: &Session| -> Vec<String> {
        s.view().extensions.iter().filter(|e| e.section == Section::Recent).map(|e| e.extension.display.to_string()).collect()
    };
    s.handle(3, Event::TextChanged("畫面".into()));
    let Some(Effect::RunExtension { ticket, .. }) = s.handle(4, Event::Key { key: Key::Enter, composing: false }).pop() else { panic!() };
    s.handle(5, Event::ActionFinished { ticket, outcome: ActionOutcome::Done });
    let learned = s.user().history.clone();

    assert_eq!(s.handle(6, Event::PluginOpened(disk.key.clone())), [Effect::SaveUserData], "the window is hidden");
    summon(&mut s);
    assert_eq!(recent(&s), ["磁盘空间", "FinalTools 截图"]);
    assert_eq!(s.handle(7, Event::PluginOpened(volume.key.clone())), [Effect::SaveUserData, Effect::Redraw]);
    s.handle(8, Event::PluginOpened(disk.key.clone()));
    assert_eq!(recent(&s), ["磁盘空间", "音量", "FinalTools 截图"], "each once");
    assert_eq!(s.user().history, learned);
    assert_eq!(s.handle(9, Event::Key { key: Key::Enter, composing: false }), [Effect::OpenPlugin(disk.key.clone())]);

    // A pinned one is not there twice, and still counts as opened.
    s.handle(10, Event::Command(Command::Pin(volume.key.clone())));
    s.handle(11, Event::PluginOpened(volume.key.clone()));
    assert_eq!(recent(&s), ["磁盘空间", "FinalTools 截图"]);
    s.handle(12, Event::Command(Command::Unpin(volume.key.clone())));
    assert_eq!(recent(&s), ["音量", "磁盘空间", "FinalTools 截图"]);

    // One that is gone does not show, and is where it was once it is back.
    s.replace_plugins(vec![disk.clone()]);
    assert_eq!(recent(&s), ["磁盘空间", "FinalTools 截图"]);
    s.replace_plugins(vec![volume.clone(), disk.clone()]);
    assert_eq!(recent(&s), ["音量", "磁盘空间", "FinalTools 截图"]);
    // It was switched off before the window heard that it had opened.
    s.replace_plugins(vec![volume.clone()]);
    assert!(s.handle(13, Event::PluginOpened(disk.key.clone())).contains(&Effect::SaveUserData));
    assert_eq!(recent(&s), ["音量", "FinalTools 截图"]);
    s.replace_plugins(vec![volume.clone(), disk.clone()]);
    assert_eq!(recent(&s), ["磁盘空间", "音量", "FinalTools 截图"]);
    s.handle(13, Event::PluginOpened(volume.key.clone()));

    let menu = s.handle(14, Event::RowMenu(0));
    assert!(matches!(menu.last(), Some(Effect::ShowMenu { items, .. }) if items == &[MenuItem::Pin, MenuItem::RemoveFromRecents]));
    s.handle(15, Event::MenuChosen { key: volume.key, item: MenuItem::RemoveFromRecents });
    assert_eq!(recent(&s), ["磁盘空间", "FinalTools 截图"]);
}

#[test]
fn recent_plugins_follow_saved_order_and_the_first_matching_name_after_replacement() {
    let (a, z, other) = (plugin("a", "A"), plugin("z", "Z"), plugin("z", "Other"));
    let recents = vec![plugin("missing", "").key, z.key.clone(), a.key.clone()];
    let mut s = session_of(UserData { recents: recents.clone(), ..UserData::default() });
    let shown = |s: &Session| s.view().extensions.iter().map(|r| r.extension.display.clone()).collect::<Vec<_>>();

    s.replace_plugins(vec![z.clone(), a.clone(), other.clone()]);
    assert_eq!(shown(&s), ["Z", "A"]);
    s.replace_plugins(vec![other, a.clone(), z.clone()]);
    assert_eq!(shown(&s), ["Other", "A"]);
    s.replace_extensions([plugin("z", "Named")], None);
    s.replace_plugins(vec![a.clone(), z]);
    assert_eq!(shown(&s), ["Named", "A"]);
    s.replace_extensions([], None);
    assert_eq!(shown(&s), ["Z", "A"]);
    s.replace_plugins(vec![a.clone()]);
    assert_eq!(shown(&s), ["A"]);
    s.replace_plugins(vec![a, plugin("z", "Back")]);
    assert_eq!(shown(&s), ["Back", "A"]);
    assert_eq!(s.user().recents, recents);
}

/// The place a first install keeps for a plug-in becomes its pin when it comes. From then on it is as every pin is: gone
/// with the plug-in, and not a place again.
#[test]
fn a_kept_place_becomes_the_plugins_pin() {
    let (volume, waits) = (plugin("volume", "音量"), plugin("+volume", "音量 · 按一下安装"));
    let place = Extension { key: EntryKey::new(PIN_PLACE), ..plugin("+", "固定") };
    let mut user = UserData::default();
    [&waits.key, &place.key].into_iter().for_each(|k| user.pin(k));
    let mut s = session_of(user);
    assert!(!s.replace_plugins(vec![waits.clone(), place.clone()]), "nothing to save");
    s.handle(3, Event::TextChanged(String::new()));
    assert_eq!(s.view().pins.len(), 2);

    assert!(s.replace_plugins(vec![volume.clone(), place.clone()]), "to be saved");
    assert_eq!(s.user().pinned, [volume.key.clone(), place.key.clone()]);
    assert_eq!(s.view().extensions[0].extension.display, "音量");
    assert!(!s.replace_plugins(vec![volume.clone(), place.clone()]));

    assert!(!s.replace_plugins(vec![waits, place.clone()]));
    assert_eq!((s.view().pins.len(), s.user().pinned.len()), (1, 2), "removed: its pin does not show");
}

/// 04-preferences' REQ-463: the end of a plug-in is asked about in the confirm step, Cancel chosen, and what is agreed to is what was
/// asked about. Only keys made once the step was on the screen choose.
#[test]
fn the_end_of_a_plugin_is_asked_about_and_handed_back() {
    let volume = plugin("volume", "音量");
    let end = |again| EndPlugin { key: volume.key.clone(), name: "音量".into(), again, process: 7 };
    let key = |key, made| Event::KeyMade { key, composing: false, held: false, made };
    for again in [false, true] {
        let mut s = session();
        s.replace_plugins(vec![volume.clone()]);
        let asked = Some(Confirm { action: Asked::EndPlugin(end(again)), choice: Choice::Cancel });
        assert_eq!(s.handle(3, Event::EndPluginAsked { what: end(again), over_panel: false }), [Effect::Redraw]);
        assert_eq!(s.confirm(), asked);
        let step = s.confirm_unshown().unwrap();
        s.handle(4, Event::StepShown { step, at: 100 });
        // Enter takes what is chosen, which is Cancel.
        assert_eq!(s.handle(5, key(Key::Enter, 110)), [Effect::Redraw]);
        assert!(s.confirm().is_none() && s.visible());

        s.handle(6, Event::EndPluginAsked { what: end(again), over_panel: false });
        let step = s.confirm_unshown().unwrap();
        s.handle(7, Event::StepShown { step, at: 200 });
        s.handle(8, key(Key::Down, 210));
        assert_eq!(s.handle(9, key(Key::Enter, 220)), [Effect::Redraw, Effect::EndPlugin(end(again))]);
        assert!(s.confirm().is_none() && s.visible());
        // Switching an action off is nothing to it, and one that is gone is not asked about.
        s.handle(10, Event::EndPluginAsked { what: end(again), over_panel: false });
        s.handle(11, Event::ActionSettingsChanged(Default::default()));
        assert_eq!(s.confirm(), asked);
        s.handle(12, key(Key::Enter, 230));
        s.handle(13, Event::WindowMenu);
        s.replace_plugins(Vec::new());
        assert!(s.handle(14, Event::EndPluginAsked { what: end(again), over_panel: false }).is_empty() && s.confirm().is_none());
    }
}

/// Over a panel, what cancels the step does nothing to the text the panel was opened with, nor hides the window.
#[test]
fn a_step_over_a_panel_leaves_what_is_under_it() {
    let volume = plugin("volume", "音量");
    let what = EndPlugin { key: volume.key.clone(), name: "音量".into(), again: true, process: 7 };
    let escape = Event::Key { key: Key::Escape, composing: false };
    for (cancels, over_panel, text) in [
        (escape.clone(), true, "vol"),
        (escape, false, ""),
        (Event::TextChanged("x".into()), true, "vol"),
        (Event::TextChanged("x".into()), false, "x"),
        (Event::Key { key: Key::Backspace, composing: false }, true, "vol"),
    ] {
        let mut s = session();
        s.replace_plugins(vec![volume.clone()]);
        s.handle(3, Event::TextChanged("vol".into()));
        s.handle(4, Event::EndPluginAsked { what: what.clone(), over_panel });
        assert!(s.confirm().is_some());
        let effects = s.handle(5, cancels.clone());
        assert!(s.confirm().is_none() && s.visible(), "{cancels:?}");
        // The box has that text again where the panel closed meanwhile.
        assert_eq!(effects == [Effect::SetText("vol".into()), Effect::Redraw], over_panel, "{effects:?}");
        assert_eq!(s.text(), text, "{cancels:?} {over_panel}");
    }
}
