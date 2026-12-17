//! 04-preferences' command hotkeys in the session (REQ-417 to REQ-419, D8): one test for each kind of target, with
//! the window hidden and shown, the confirm-only showing, and targets that are gone, disabled and back.

use std::collections::BTreeSet;
use std::sync::Arc;

use ft_actions_core::registry::{Builtin, Named};
use ft_actions_core::settings::BringIn;
use ft_launcher_core::catalog::{CatalogBuilder, EntryKey, RawItem, RawTarget, ScanOutcome, SourceId, SOURCES};
use ft_launcher_core::placement::{Dpi, MonitorInfo, PlaceInput, RectPx};
use ft_launcher_core::session::{
    Action, ActionOutcome, ActionSettings, Attachment, Choice, Command, Copied, Effect, Event, Key, LaunchOutcome, Notice, PastedPaths,
    Session, TargetKind, TargetState,
};
use ft_launcher_core::settings::{Hotkey, InputRetention, Settings};
use ft_launcher_core::user::UserData;

const AT: PlaceInput = PlaceInput { pointer_monitor: 0, foreground_monitor: 0 };
const HK: Hotkey = Hotkey { ctrl: true, alt: true, shift: true, win: false, virtual_key: 0x75 };

fn monitors() -> Vec<MonitorInfo> {
    let b = RectPx { left: 0, top: 0, right: 1920, bottom: 1080 };
    let second = RectPx { left: 1920, top: 0, right: 3840, bottom: 1080 };
    vec![
        MonitorInfo { primary: true, bounds: b, work: RectPx { bottom: 1032, ..b }, dpi: Dpi(96) },
        MonitorInfo { primary: false, bounds: second, work: second, dpi: Dpi(144) },
    ]
}

fn app(name: &str) -> RawItem {
    RawItem {
        source: SourceId::StartMenuUser,
        file: Some(format!(r"C:\Menu\{name}.lnk")),
        display_name: name.into(),
        target: RawTarget::File { path: format!(r"C:\Apps\{name}.exe"), arguments: String::new(), working_dir: String::new() },
    }
}

struct H {
    s: Session,
    now: u64,
}

impl H {
    /// A session with the apps scanned, hidden after one showing.
    fn new(settings: Settings, actions: ActionSettings, apps: &[&str]) -> H {
        let mut h = H { s: Session::with_actions(settings, UserData::default(), monitors(), actions), now: 1_000 };
        let mut b = CatalogBuilder::new();
        for src in SOURCES {
            let items = if src == SourceId::StartMenuUser { apps.iter().map(|a| app(a)).collect() } else { Vec::new() };
            b.apply(src, ScanOutcome::Ok(items));
        }
        h.ev(Event::CatalogReady(Arc::new(b.build())));
        h.ev(Event::Hotkey { focused: false, at: AT });
        h.ev(Event::Hotkey { focused: true, at: AT });
        assert!(!h.s.visible());
        h
    }

    fn plain(apps: &[&str]) -> H {
        H::new(Settings::default(), ActionSettings::default(), apps)
    }

    fn ev(&mut self, e: Event) -> Vec<Effect> {
        self.now += 1;
        self.s.handle(self.now, e)
    }

    fn at(&mut self, now: u64, e: Event) -> Vec<Effect> {
        self.now = now;
        self.s.handle(now, e)
    }

    fn press(&mut self, key: &EntryKey) -> Vec<Effect> {
        self.ev(Event::CommandHotkey { key: key.clone(), hotkey: HK, at: AT })
    }

    fn key_of(&self, name: &str) -> EntryKey {
        self.s.entries().items.iter().find(|i| &*i.entry.name.display == name).map(|i| i.entry.key.clone()).expect(name)
    }
}

fn hides(fx: &[Effect]) -> usize {
    fx.iter().filter(|e| matches!(e, Effect::Hide { .. })).count()
}

fn shows(fx: &[Effect]) -> usize {
    fx.iter().filter(|e| matches!(e, Effect::Show { .. })).count()
}

fn ticket(fx: &[Effect]) -> Option<u64> {
    fx.iter().find_map(|e| match e {
        Effect::Launch { ticket, .. } | Effect::Run { ticket, .. } | Effect::Tool { ticket, .. } => Some(*ticket),
        _ => None,
    })
}

#[test]
fn an_entry_opens_without_a_hide_and_counts_as_enter_does() {
    let mut h = H::plain(&["Alpha", "Beta"]);
    let alpha = h.key_of("Alpha");
    let fx = h.press(&alpha);
    assert!(fx.iter().any(|e| matches!(e, Effect::Launch { .. })), "{fx:?}");
    assert_eq!((hides(&fx), shows(&fx)), (0, 0), "a hidden window is neither hidden again nor shown: {fx:?}");
    assert!(!h.s.visible());
    let fx = h.ev(Event::LaunchFinished { ticket: ticket(&fx).unwrap(), outcome: LaunchOutcome::Started });
    assert!(fx.contains(&Effect::SaveUserData));
    assert_eq!(h.s.user().recents.first(), Some(&alpha), "in the recent area, as Enter puts it");
    // Shown: hidden first, as Enter hides it.
    h.ev(Event::Hotkey { focused: false, at: AT });
    let fx = h.press(&h.key_of("Beta"));
    assert_eq!(hides(&fx), 1);
    assert!(matches!(fx.iter().position(|e| matches!(e, Effect::Hide { .. })), Some(0)), "the hide comes before the launch: {fx:?}");
}

#[test]
fn a_hidden_launch_keeps_the_retained_querys_clock() {
    let settings = Settings { input_retention: InputRetention::After { seconds: 5 }, ..Settings::default() };
    let mut h = H::new(settings, ActionSettings::default(), &["Alpha"]);
    h.ev(Event::Hotkey { focused: false, at: AT });
    h.ev(Event::TextChanged("alp".into()));
    h.at(10_000, Event::Hotkey { focused: true, at: AT });
    let alpha = h.key_of("Alpha");
    h.at(13_000, Event::CommandHotkey { key: alpha, hotkey: HK, at: AT });
    // 6 s after the hide, 3 s after the press: the text is cleared, so the press did not restamp the hide.
    let fx = h.at(16_001, Event::Hotkey { focused: false, at: AT });
    assert!(fx.iter().any(|e| matches!(e, Effect::Show { text, .. } if text.is_empty())), "{fx:?}");
}

#[test]
fn a_named_action_runs_hidden_and_is_learned() {
    let mut h = H::plain(&[]);
    let lock = EntryKey::for_named(Named::Lock);
    let fx = h.press(&lock);
    assert!(fx.iter().any(|e| matches!(e, Effect::Run { action: Action::Named(Named::Lock), .. })), "{fx:?}");
    assert_eq!((hides(&fx), shows(&fx)), (0, 0));
    assert!(h.s.confirm().is_none(), "锁屏 asks nothing (K-409)");
    h.ev(Event::ActionFinished { ticket: ticket(&fx).unwrap(), outcome: ActionOutcome::Done });
    assert_eq!(h.s.user().recents.first(), Some(&lock));
    // A tool opened while hidden gets the pointer's monitor at the press as its place.
    let fx = h.ev(Event::CommandHotkey { key: EntryKey::for_named(Named::WindowInfo), hotkey: HK, at: PlaceInput { pointer_monitor: 1, foreground_monitor: 0 } });
    assert!(fx.iter().any(|e| matches!(e, Effect::Tool { .. })), "{fx:?}");
    assert_eq!(h.s.placement().map(|p| p.monitor), Some(1));
    assert_eq!(hides(&fx) + shows(&fx), 0);
}

#[test]
fn d8_a_confirm_step_shows_alone_on_the_pointers_monitor_and_keeps_the_query() {
    let settings = Settings { input_retention: InputRetention::After { seconds: 5 }, ..Settings::default() };
    let mut h = H::new(settings, ActionSettings::default(), &["Alpha"]);
    h.ev(Event::Hotkey { focused: false, at: AT });
    h.ev(Event::TextChanged("alp".into()));
    h.at(10_000, Event::Hotkey { focused: true, at: AT });
    let shut = EntryKey::for_named(Named::ShutDown);
    let at = PlaceInput { pointer_monitor: 1, foreground_monitor: 0 };
    let fx = h.at(11_000, Event::CommandHotkey { key: shut.clone(), hotkey: HK, at });
    let shown = fx.iter().find_map(|e| match e {
        Effect::Show { placement, text } => Some((placement.monitor, text.clone())),
        _ => None,
    });
    assert_eq!(shown, Some((1, String::new())), "on the pointer's monitor, with an empty box: {fx:?}");
    assert_eq!(h.s.confirm().map(|c| (c.action, c.choice)), Some((Named::ShutDown, Choice::Cancel)), "取消 selected (K-410)");
    assert!(h.s.confirm_only());
    assert_eq!(h.s.text(), "alp", "the retained query is left alone");
    assert!(!fx.iter().any(|e| matches!(e, Effect::Run { .. })));
    // Esc: hidden again, the focus given back, the query kept, nothing run.
    let fx = h.at(11_500, Event::KeyMade { key: Key::Escape, composing: false, held: false, made: 1 });
    assert_eq!(fx.iter().filter(|e| matches!(e, Effect::Hide { restore_previous: true })).count(), 1, "{fx:?}");
    assert!(!fx.iter().any(|e| matches!(e, Effect::Run { .. } | Effect::SetText(_))));
    assert!(!h.s.visible() && !h.s.confirm_only());
    assert_eq!(h.s.text(), "alp");
    // The hide time is the one before the showing: 5.2 s after it (3.7 s after the step went) the query is gone, as
    // if nothing had shown.
    let fx = h.at(15_200, Event::Hotkey { focused: false, at: AT });
    assert!(fx.iter().any(|e| matches!(e, Effect::Show { text, .. } if text.is_empty())), "{fx:?}");
}

/// Every way the confirm-only step ends without the action, and the one that runs it.
#[test]
fn d8_every_end_of_the_confirm_only_step() {
    let shut = EntryKey::for_named(Named::ShutDown);
    let open = |h: &mut H| -> u64 {
        let fx = h.press(&shut);
        assert_eq!(shows(&fx), 1);
        h.ev(Event::StepShown { step: h.s.confirm_unshown().unwrap(), at: 100 });
        h.s.confirm_unshown().map_or(0, |_| 1)
    };
    // Enter on 取消, a held Enter, typing, a click elsewhere, a deactivation.
    let mut h = H::plain(&[]);
    open(&mut h);
    assert!(h.ev(Event::KeyMade { key: Key::Enter, composing: false, held: true, made: 200 }).is_empty(), "a held Enter does nothing");
    assert!(h.s.confirm().is_some());
    let fx = h.ev(Event::KeyMade { key: Key::Enter, composing: false, held: false, made: 300 });
    assert_eq!(hides(&fx), 1);
    assert!(!fx.iter().any(|e| matches!(e, Effect::Run { .. })), "取消 runs nothing: {fx:?}");
    open(&mut h);
    let fx = h.ev(Event::TextChanged("x".into()));
    assert_eq!(hides(&fx), 1);
    assert_eq!(h.s.text(), "", "typed text never becomes the query");
    open(&mut h);
    let fx = h.ev(Event::Deactivated);
    assert!(fx.contains(&Effect::Hide { restore_previous: false }), "no focus given back to where the user did not go: {fx:?}");
    open(&mut h);
    let fx = h.ev(Event::Pressed { spot: ft_launcher_core::session::Spot::Elsewhere, double: false, double_click_ms: 500, made: 900 });
    assert_eq!(hides(&fx), 1);
    // The summon hotkey during it: a summon from hidden, no hide in between.
    open(&mut h);
    let fx = h.ev(Event::Hotkey { focused: true, at: AT });
    assert_eq!((hides(&fx), shows(&fx)), (0, 1), "{fx:?}");
    assert!(h.s.visible() && h.s.confirm().is_none() && !h.s.confirm_only());
    h.ev(Event::Hotkey { focused: true, at: AT });
    // 确定: run and hidden.
    open(&mut h);
    h.ev(Event::KeyMade { key: Key::Down, composing: false, held: false, made: 200 });
    let fx = h.ev(Event::KeyMade { key: Key::Enter, composing: false, held: false, made: 300 });
    assert!(fx.iter().any(|e| matches!(e, Effect::Run { action: Action::Named(Named::ShutDown), .. })), "{fx:?}");
    assert_eq!(hides(&fx), 1);
    assert!(!h.s.visible());
    // C3: a command hotkey press that reaches the session during the step is the step's, which does nothing with it
    // (the app drops it before this); the step stays as it is, 取消 selected.
    open(&mut h);
    for other in [Named::Lock, Named::Settings, Named::ColorPicker, Named::NoSummonAdd, Named::ShutDown] {
        let fx = h.press(&EntryKey::for_named(other));
        assert!(fx.is_empty(), "{other:?}: {fx:?}");
        assert_eq!(h.s.confirm().map(|c| (c.action, c.choice)), Some((Named::ShutDown, Choice::Cancel)), "{other:?}");
        assert!(h.s.visible() && h.s.confirm_only(), "{other:?}");
    }
    let fx = h.ev(Event::KeyMade { key: Key::Escape, composing: false, held: false, made: 990 });
    assert_eq!(hides(&fx), 1);
}

/// G2 1 of the second review, a known limit: a summon over a confirm-only step that opened from hidden is a summon
/// from hidden for the query and its clock, but the window still shows while the app asks whether to bring a copy
/// in, so none is brought in.
#[test]
fn d8_a_summon_over_a_hidden_origin_step_brings_no_copy_in() {
    let actions = ActionSettings { bring_in: BringIn::TenSeconds, ..ActionSettings::default() };
    let mut h = H::new(Settings::default(), actions, &[]);
    assert!(h.s.may_bring_in(), "hidden, bring-in on");
    h.press(&EntryKey::for_named(Named::ShutDown));
    assert!(h.s.confirm_only());
    assert!(!h.s.may_bring_in(), "the step shows, so the app offers no copy");
    let fx = h.ev(Event::Hotkey { focused: true, at: AT });
    assert_eq!((hides(&fx), shows(&fx)), (0, 1), "{fx:?}");
    assert!(h.s.visible() && h.s.confirm().is_none() && h.s.attachment().is_none());
    // The next summon from hidden brings one in as usual.
    h.ev(Event::Hotkey { focused: true, at: AT });
    assert!(h.s.may_bring_in());
    h.ev(Event::LastCopy(Copied { age_ms: 10, content: Attachment::text("copied".to_string()) }));
    h.ev(Event::Hotkey { focused: false, at: AT });
    assert!(h.s.attachment().is_some());
}

/// D8 over a shown window with a query and an attachment: the step is confirm-only on the pointer's monitor, the box
/// emptied and the chip gone before the window moves; a cancel brings back the query, the attachment, the placement
/// and the hide time exactly; a second command press leaves the step as it is (C3); a confirmed step hides as from
/// hidden, the hide time as it was before the step.
#[test]
fn d8_a_confirm_step_over_a_shown_window_is_confirm_only_and_a_cancel_puts_everything_back() {
    let settings = Settings { input_retention: InputRetention::After { seconds: 5 }, ..Settings::default() };
    let mut h = H::new(settings, ActionSettings::default(), &["Alpha"]);
    h.at(10_000, Event::Hotkey { focused: false, at: AT });
    h.ev(Event::Pasted(PastedPaths(vec![r"C:\Docs\private.txt".into()])));
    h.ev(Event::TextChanged("alp".into()));
    let attached = h.s.attachment().cloned();
    assert!(attached.is_some(), "a file attached");
    let before = *h.s.placement().unwrap();
    assert_eq!(before.monitor, 0);
    let restart = EntryKey::for_named(Named::Restart);
    let on_b = PlaceInput { pointer_monitor: 1, foreground_monitor: 0 };
    let open = |h: &mut H| {
        let fx = h.ev(Event::CommandHotkey { key: restart.clone(), hotkey: HK, at: on_b });
        assert_eq!((hides(&fx), shows(&fx)), (0, 0), "{fx:?}");
        let moved = fx.iter().find_map(|e| match e {
            Effect::Move(p) => Some(p.monitor),
            _ => None,
        });
        assert_eq!(moved, Some(1), "on the pointer's monitor: {fx:?}");
        let emptied = fx.iter().position(|e| *e == Effect::SetText(String::new()));
        let move_at = fx.iter().position(|e| matches!(e, Effect::Move(_)));
        assert!(emptied.is_some() && emptied < move_at, "the box is emptied before the window moves: {fx:?}");
        assert!(h.s.attachment().is_none(), "no chip in a confirm-only step");
        assert_eq!(h.s.confirm().map(|c| (c.action, c.choice)), Some((Named::Restart, Choice::Cancel)));
        assert!(h.s.confirm_only());
        assert_eq!(h.s.text(), "alp", "the query stays the session's");
        assert_eq!(h.s.placement().map(|p| p.monitor), Some(1));
    };
    let back = |h: &mut H, fx: &[Effect], why: &str| {
        assert!(fx.contains(&Effect::Move(before)), "{why}: the place it had: {fx:?}");
        assert!(fx.contains(&Effect::SetText("alp".into())), "{why}: the query: {fx:?}");
        assert_eq!(hides(fx) + shows(fx), 0, "{why}: {fx:?}");
        assert!(!fx.iter().any(|e| matches!(e, Effect::Run { .. })), "{why}: nothing runs");
        assert!(h.s.visible() && h.s.confirm().is_none() && !h.s.confirm_only(), "{why}");
        assert_eq!((h.s.text(), h.s.placement().copied()), ("alp", Some(before)), "{why}");
        assert_eq!(h.s.attachment(), attached.as_ref(), "{why}: the attachment");
    };
    // Esc: everything back; Esc does not clear the query.
    open(&mut h);
    let fx = h.ev(Event::KeyMade { key: Key::Escape, composing: false, held: false, made: 1 });
    back(&mut h, &fx, "Esc");
    // Typing during the step: the typed text is dropped and the query comes back.
    open(&mut h);
    let fx = h.ev(Event::TextChanged("x".into()));
    back(&mut h, &fx, "typing");
    // Enter on 取消, and a click elsewhere.
    open(&mut h);
    h.ev(Event::StepShown { step: h.s.confirm_unshown().unwrap(), at: 100 });
    let fx = h.ev(Event::KeyMade { key: Key::Enter, composing: false, held: false, made: 300 });
    back(&mut h, &fx, "取消");
    open(&mut h);
    h.ev(Event::StepShown { step: h.s.confirm_unshown().unwrap(), at: 100 });
    let fx = h.ev(Event::Pressed { spot: ft_launcher_core::session::Spot::Elsewhere, double: false, double_click_ms: 500, made: 900 });
    back(&mut h, &fx, "a click elsewhere");
    // C3: a second command press during the step changes nothing; Esc then puts everything back.
    open(&mut h);
    let fx = h.press(&h.key_of("Alpha"));
    assert!(fx.is_empty(), "{fx:?}");
    assert!(h.s.confirm_only() && h.s.confirm().map(|c| c.choice) == Some(Choice::Cancel));
    let fx = h.ev(Event::KeyMade { key: Key::Escape, composing: false, held: false, made: 1 });
    back(&mut h, &fx, "Esc after a second press");
    // 确定 from a shown window: run and hidden, and the hide time is the one from before the step (as from hidden): the
    // toggle hid it at 10.1 s, so a summon at 20.5 s, 0.5 s after the step, finds the query gone (5 s retention).
    h.at(10_100, Event::Hotkey { focused: true, at: AT });
    assert!(!h.s.visible());
    h.at(20_000, Event::Hotkey { focused: false, at: AT });
    h.ev(Event::TextChanged("alp".into()));
    open(&mut h);
    h.ev(Event::StepShown { step: h.s.confirm_unshown().unwrap(), at: 100 });
    h.ev(Event::KeyMade { key: Key::Down, composing: false, held: false, made: 200 });
    let fx = h.ev(Event::KeyMade { key: Key::Enter, composing: false, held: false, made: 300 });
    assert!(fx.iter().any(|e| matches!(e, Effect::Run { action: Action::Named(Named::Restart), .. })), "{fx:?}");
    assert_eq!(hides(&fx), 1);
    assert!(!h.s.visible() && !h.s.confirm_only());
    let fx = h.at(20_500, Event::Hotkey { focused: false, at: AT });
    assert!(fx.iter().any(|e| matches!(e, Effect::Show { text, .. } if text.is_empty())), "no new hide time: {fx:?}");
    // No room: 03's notice, nothing asked.
    let small = vec![MonitorInfo {
        primary: true,
        bounds: RectPx { left: 0, top: 0, right: 640, bottom: 120 },
        work: RectPx { left: 0, top: 0, right: 640, bottom: 120 },
        dpi: Dpi(96),
    }];
    let mut h = H::plain(&[]);
    h.ev(Event::MonitorsChanged(small));
    let fx = h.press(&EntryKey::for_named(Named::Restart));
    assert!(fx.contains(&Effect::Notify(Notice::NoRoomToConfirm(Named::Restart))), "{fx:?}");
    assert!(!h.s.visible());
}

/// G1 D of the second review: the monitor the query showed on is removed during the step; Esc puts the window on a
/// monitor that exists, by the rule for a visible window after such a change, and the query back.
#[test]
fn d8_a_cancel_after_the_queries_monitor_went_shows_it_on_one_that_exists() {
    let mut h = H::plain(&["Alpha"]);
    h.ev(Event::Hotkey { focused: false, at: AT });
    h.ev(Event::TextChanged("alp".into()));
    assert_eq!(h.s.placement().map(|p| p.monitor), Some(0));
    let on_b = PlaceInput { pointer_monitor: 1, foreground_monitor: 0 };
    h.ev(Event::CommandHotkey { key: EntryKey::for_named(Named::Restart), hotkey: HK, at: on_b });
    assert!(h.s.confirm_only());
    let b = monitors()[1];
    let only_b = vec![MonitorInfo { primary: true, ..b }];
    h.ev(Event::MonitorsChanged(only_b.clone()));
    assert!(h.s.confirm_only(), "the step stays");
    let fx = h.ev(Event::KeyMade { key: Key::Escape, composing: false, held: false, made: 1 });
    let p = fx
        .iter()
        .find_map(|e| match e {
            Effect::Move(p) => Some(*p),
            _ => None,
        })
        .expect("moved back");
    assert_eq!(p.monitor, 0, "{p:?}");
    let r = p.max_rect();
    let w = only_b[0].work;
    assert!(r.left >= w.left && r.right <= w.right && r.top >= w.top && r.bottom <= w.bottom, "inside the monitor that is left: {p:?}");
    assert_eq!(h.s.placement().copied(), Some(p));
    assert!(fx.contains(&Effect::SetText("alp".into())) && h.s.visible() && !h.s.confirm_only(), "{fx:?}");
}

#[test]
fn req419_a_gone_or_disabled_target_says_so_and_works_again_when_back() {
    let mut h = H::plain(&["Alpha"]);
    h.ev(Event::Command(Command::AddUserItem { path: r"C:\Tools\x.exe".into(), is_dir: false }));
    let x = EntryKey::for_user_item(r"C:\Tools\x.exe");
    assert_eq!(h.s.target_label(&x).map(|l| l.1), Some(TargetKind::UserItem));
    let gone_name = x.as_str().rsplit('\\').next().unwrap().to_string();
    h.ev(Event::Command(Command::RemoveUserItem(x.clone())));
    let fx = h.press(&x);
    assert_eq!(fx, [Effect::Notify(Notice::CommandTarget { hotkey: HK, name: gone_name, why: TargetState::Gone })], "K-411: the key's file name");
    h.ev(Event::Command(Command::AddUserItem { path: r"C:\Tools\x.exe".into(), is_dir: false }));
    assert!(h.press(&x).iter().any(|e| matches!(e, Effect::Launch { .. })), "back: works with no new binding");
    // A disabled entry, and a named action switched off in 03's settings.
    let alpha = h.key_of("Alpha");
    h.ev(Event::DisabledEntries(BTreeSet::from([alpha.clone()])));
    let fx = h.press(&alpha);
    assert_eq!(fx, [Effect::Notify(Notice::CommandTarget { hotkey: HK, name: "Alpha".into(), why: TargetState::Disabled })]);
    h.ev(Event::DisabledEntries(BTreeSet::new()));
    assert!(h.press(&alpha).iter().any(|e| matches!(e, Effect::Launch { .. })));
    let mut off = ActionSettings::default();
    off.disabled.insert(Builtin::from(Named::Lock));
    h.ev(Event::ActionSettingsChanged(off));
    let lock = EntryKey::for_named(Named::Lock);
    assert_eq!(h.press(&lock), [Effect::Notify(Notice::CommandTarget { hotkey: HK, name: "锁屏".into(), why: TargetState::Disabled })]);
    // A named action this build does not know.
    let unknown = EntryKey::new("action|from-a-newer-build");
    assert_eq!(h.s.target_state(&unknown), TargetState::Gone);
    assert_eq!(h.press(&unknown), [Effect::Notify(Notice::CommandTarget { hotkey: HK, name: "from-a-newer-build".into(), why: TargetState::Gone })]);
}

#[test]
fn the_picker_finds_entries_and_named_actions_by_01s_rule() {
    let mut h = H::plain(&["Alpha", "Lockbox"]);
    let all = h.s.targets("");
    assert!(all.contains(&EntryKey::for_named(Named::Lock)) && all.contains(&EntryKey::for_named(Named::Settings)));
    assert!(all.iter().all(|k| k.named().is_some()), "empty text: the named actions");
    let found = h.s.targets("lock");
    assert!(found.contains(&EntryKey::for_named(Named::Lock)), "{found:?}");
    assert!(found.contains(&h.key_of("Lockbox")));
    assert!(found.iter().all(|k| !k.as_str().starts_with("action|web")), "no content action");
    // Disabled targets are still found, so a hotkey can be bound before enabling.
    let alpha = h.key_of("Alpha");
    h.ev(Event::DisabledEntries(BTreeSet::from([alpha.clone()])));
    assert!(h.s.targets("alpha").contains(&alpha));
    assert_eq!(h.s.target_label(&alpha), Some(("Alpha".to_string(), TargetKind::System)));
    assert_eq!(h.s.target_label(&EntryKey::for_named(Named::Lock)).map(|l| l.1), Some(TargetKind::Named));
}
