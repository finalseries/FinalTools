//! The hotkey hub, command shortcuts and presses.

use super::*;

thread_local! {
    /// Rows changed through `adopt` (`Adopted::Held`), so the hub knows an edit came during its apply (V2).
    pub(super) static HOTKEY_EDITS: Cell<u64> = const { Cell::new(0) };
    /// The rows as last read, for the hub's answer while the app state is in use.
    static LAST_HOTKEYS: Cell<Option<settings::HotkeysNow>> = const { Cell::new(None) };
}

/// What came of the start's registrations, said as today (REQ-05, REQ-249, REQ-416 ③): the summon's row through the
/// launcher's session, then the history's through its own.
pub(super) fn announce_hotkeys() {
    let Some(now) = hotkeys_current() else { return };
    announce(HotkeySlot::Summon, now.summon);
    announce(HotkeySlot::History, now.history);
    for (b, row) in with(|a| a.table.commands().iter().map(|c| (c.binding, c.row)).collect::<Vec<_>>()).unwrap_or_default() {
        announce(HotkeySlot::Command(b), row);
    }
    let _ = with(|a| a.table.take_retried());
}

/// Each first failure to release an id, with the system's code (S10): after `adopt`, after `change` whatever its
/// outcome, and at close.
pub(super) fn log_failed(failed: &[table::Failed]) {
    for f in failed {
        log(&format!("hotkeys: id {} could not be released ({}); kept aside", f.id.get(), f.error.code));
    }
}

/// One row's state after the table changed it outside the page: the notices and session events of today's
/// `RegisterHotkey` arm and `register_history_hotkey`.
fn announce(slot: HotkeySlot, row: table::Row) {
    let name = hotkey_text(row.stored);
    match (slot, row.status) {
        (HotkeySlot::Summon, RowStatus::Unavailable(Why::Form(e))) => {
            log(&format!("hotkey {name} cannot be registered ({e:?}); not registered"));
            hold_or_show_linked(&launcher_bad_form_text(row.stored));
        }
        (HotkeySlot::Summon, status) => {
            // The summon always wins an equal pair, so its row is held or taken.
            let ok = matches!(status, RowStatus::Registered(_));
            log(&format!("hotkey {name} registered: {ok}"));
            key_hook_follow();
            // Taken back from the program that holds it: it works, so nothing is said.
            dispatch(Event::HotkeyRegistered { ok: ok || with(|a| taking(a)).unwrap_or(false) });
        }
        (HotkeySlot::History, RowStatus::Unavailable(Why::Form(e))) => {
            log(&format!("history hotkey {name} cannot be registered ({e:?}); not registered"));
            hold_or_show_linked(&history_bad_form_text(row.stored));
        }
        (HotkeySlot::History, RowStatus::Unavailable(Why::SameAs(_))) => {
            log(&format!("history hotkey {name} equals the launcher's; not registered"));
            show_linked_notice(&equal_at_start_text(row.stored));
        }
        (HotkeySlot::History, status) => {
            let ok = matches!(status, RowStatus::Registered(_));
            log(&format!("history hotkey {name} registered: {ok}"));
            history_dispatch(clip::Event::HotkeyRegistered { ok });
        }
        // A command row has no notice of its own (REQ-416 ③ asks for the summon's and the history's); its row on the
        // 应用与动作 page says it.
        (HotkeySlot::Plugin(_), status) => log(&format!("screenshot hotkey {name}: {status:?}")),
        (HotkeySlot::Command(b), status) => log(&format!("command hotkey {} {name}: {status:?}", b.get())),
    }
}

/// A value the settings file now holds for `slot` (the file wins, REQ-416 ③), and any row that waited on it. Only
/// `Adopted::Held` counts in `HOTKEY_EDITS` and reaches `settings::hotkeys_edited`, which ends a recording first (V2);
/// `Same` and `RefusedSameAs`, an unrelated edit of `clipboard.json` included, reach neither.
pub(super) fn adopt(slot: HotkeySlot, hk: Hotkey) {
    let h = handles();
    let Some((adopted, failed)) = with(|a| {
        let adopted = a.table.adopt(slot, hk, &mut crate::hotkeys::System { hwnd: h.hwnd });
        (adopted, a.table.take_failed())
    }) else {
        return;
    };
    log_failed(&failed);
    // PR 6: the table changed (a row adopted, or one that waited retried): rows are judged against the foreground
    // again before anything else reads them (A1).
    guard_evaluate("adopt");
    let table::Adopted::Held { now, retried, .. } = adopted else { return };
    HOTKEY_EDITS.with(|c| c.set(c.get().wrapping_add(1)));
    announce(slot, table::Row { stored: hk, status: now });
    announce_retried(retried);
    // D11: a summon or history now equal to a command row took it from that row.
    announce_all_retried();
    cmd_hotkeys_publish();
    if let Some(now) = hotkeys_current() {
        settings::hotkeys_edited(&now);
    }
}

/// The command rows a change tried again or took from (D11), each said in the log; the fixed slots among them were
/// said by [`announce_retried`].
pub(super) fn announce_all_retried() {
    for r in with(|a| a.table.take_retried()).unwrap_or_default() {
        if let HotkeySlot::Command(b) = r.slot {
            log(&format!("hotkeys: command {} tried again: {:?}", b.get(), r.status));
        }
    }
}

/// The command list was saved by the page: the app's copy of `preferences.json` takes it, so a later save of another
/// preference writes it as it is, and the page shows it.
fn command_list_saved() {
    with(|a| a.prefs.command_hotkeys = a.table.command_list());
    cmd_hotkeys_publish();
    // Each hotkey shows beside its command on the 应用与动作 page too.
    settings::commands_changed();
}

/// The command rows the 应用与动作 page shows: each row's hotkey and state, and its target's name. A target the session no
/// longer knows is named from its key.
pub(super) fn cmd_hotkeys_current() -> Option<Vec<settings::command_hotkeys::CommandLine>> {
    with(|a| {
        a.table
            .commands()
            .iter()
            .map(|c| {
                let key = c.target.key();
                let target = a.session.target_label(key).map_or_else(|| ft_launcher_core::session::key_name(key), |(name, _)| name);
                settings::command_hotkeys::CommandLine { binding: c.binding, row: c.row, target_key: key.clone(), target }
            })
            .collect()
    })
}

/// The page shows the command rows as they stand now.
pub(super) fn cmd_hotkeys_publish() {
    if let Some(lines) = cmd_hotkeys_current() {
        settings::command_hotkeys_changed(lines);
    }
}

/// The rows the 快捷键 page shows.
pub(super) fn hotkeys_current() -> Option<settings::HotkeysNow> {
    let now = with(|a| settings::HotkeysNow {
        summon: a.table.row(HotkeySlot::Summon),
        history: a.table.row(HotkeySlot::History),
        take_back: a.prefs.take_back_summon,
        taking: taking(a),
        failed: KEY_HOOK_FAILED.get(),
        win_tap: a.prefs.win_tap_summon,
        fullscreen_win_tap: a.prefs.fullscreen_win_tap,
        fullscreen_dnd: a.prefs.fullscreen_dnd,
    })?;
    LAST_HOTKEYS.with(|l| l.set(Some(now)));
    Some(now)
}

/// The rows as they stand, or, while the app state is in use, as last read; before any read, both rows as `base`
/// with nothing held, which only a page that never read the rows could see.
fn hotkeys_or_last(base: Hotkey) -> settings::HotkeysNow {
    hotkeys_current().or_else(|| LAST_HOTKEYS.with(|l| l.get())).unwrap_or_else(|| {
        let row = table::Row { stored: base, status: RowStatus::Unavailable(Why::Taken) };
        settings::HotkeysNow::plain(row, row)
    })
}

/// The table's slot as the log lines name it.
pub(super) fn slot_name(slot: HotkeySlot) -> &'static str {
    match slot {
        HotkeySlot::Summon => "summon",
        HotkeySlot::History => "history",
        HotkeySlot::Plugin(_) => "screenshot",
        HotkeySlot::Command(_) => "command",
    }
}

/// A row that waited on another slot and was tried again by the table (`Retried`): said as at start, so an
/// equal-at-start history that is now held says `history hotkey <name> registered: true` (section 4, step 6).
fn announce_retried(retried: Option<table::Retried>) {
    if let Some(r) = retried {
        if let Some(stored) = with(|a| a.table.row(r.slot).stored) {
            announce(r.slot, table::Row { stored, status: r.status });
        }
    }
}

/// The log line of a change the table made. A release that failed was logged once as kept aside (`log_failed`), so
/// it is not said to be released (fix 1, R6).
fn changed_line(slot: HotkeySlot, name: &str, id: HotkeyId, released: Option<HotkeyId>, failed: &[table::Failed]) -> String {
    let old = match released {
        None => ", nothing released".to_string(),
        Some(r) if failed.iter().any(|f| f.id == r) => String::new(),
        Some(r) => format!(", id {} released", r.get()),
    };
    format!("hotkeys: {} {name} held as id {}{old}", slot_name(slot), id.get())
}

/// How the hub's apply ended before its outcome is said (section 4).
#[derive(Debug, PartialEq, Eq)]
enum HubEnd {
    /// A row changed by hand in a drain of a Record's apply (V2): nothing saved, registered or armed.
    Dropped,
    Outcome(table::Outcome),
}

/// What the hub's order needs from the app, so the order runs without a window in the unit tests (N2), as
/// `without_save` does: the count of rows `adopt` changed, the mailbox drain, the slot's stored value and the
/// table's `change` under a generation. `None` from a step: the app state was in use.
trait HubSide {
    fn edits(&self) -> u64;
    fn drain(&mut self);
    fn stored(&self) -> Option<Hotkey>;
    fn change(&mut self, seen: u64) -> Option<table::Outcome>;
}

/// The hub's order (section 4, steps 2 to 4): drain, so a hand edit lands first; a Record is dropped when a row
/// changed through `adopt` in this or a later drain of the apply (V2, W3), and a 恢复默认 is not; then `change` under
/// `seen`; on a first Stale, drain again, and retry once under the fresh generation if the slot still stores `base`;
/// a second Stale is the answer.
fn hub_run(side: &mut impl HubSide, record: bool, base: Hotkey, seen: u64) -> Option<HubEnd> {
    let start = side.edits();
    side.drain();
    if record && side.edits() != start {
        return Some(HubEnd::Dropped);
    }
    let first = side.change(seen)?;
    let table::Outcome::Refused(table::Refusal::NotSaved(table::SaveRefused::Stale { now })) = first else {
        return Some(HubEnd::Outcome(first));
    };
    side.drain();
    if record && side.edits() != start {
        return Some(HubEnd::Dropped);
    }
    if side.stored()? != base {
        return Some(HubEnd::Outcome(table::Outcome::Refused(table::Refusal::FileChanged)));
    }
    side.change(now).map(HubEnd::Outcome)
}

/// The hub's side in the program: `HOTKEY_EDITS`, `drain_mailboxes`, the table, and the store's guarded save of
/// the slot's group with only the hotkey changed.
struct AppHub {
    slot: HotkeySlot,
    new: Hotkey,
    /// The stored value the page showed for the slot.
    base: Hotkey,
    /// The store's refusal of the last save, logged by the hub once the table is free.
    refused: Option<ft_prefs_core::groups::Refused>,
}

impl HubSide for AppHub {
    fn edits(&self) -> u64 {
        HOTKEY_EDITS.with(|c| c.get())
    }

    fn drain(&mut self) {
        drain_mailboxes();
    }

    fn stored(&self) -> Option<Hotkey> {
        with(|a| a.table.row(self.slot).stored)
    }

    fn change(&mut self, seen: u64) -> Option<table::Outcome> {
        let h = handles();
        let (slot, new, base) = (self.slot, self.new, self.base);
        let mut refused = None;
        let outcome = with(|a| {
            let App { table, store, session, clip, prefs, .. } = a;
            // A command row's save: `preferences.json` with that row's hotkey changed and the rest as it stands.
            let commands: Vec<ft_prefs_core::prefs::CommandHotkey> = table.command_list().iter().cloned().collect();
            let row_at = match slot {
                HotkeySlot::Command(b) => table.commands().iter().position(|c| c.binding == b),
                HotkeySlot::Summon | HotkeySlot::History | HotkeySlot::Plugin(_) => None,
            };
            let save = |hk: Hotkey| {
                let value = match slot {
                    HotkeySlot::Plugin(_) => return Err(table::SaveRefused::Refused),
                    HotkeySlot::Command(_) => {
                        let mut list = commands;
                        if let Some(i) = row_at {
                            list[i].hotkey = hk;
                        }
                        let mut p = prefs.clone();
                        p.command_hotkeys = ft_prefs_core::prefs::CommandHotkeys::new(list).map_err(|_| table::SaveRefused::Refused)?;
                        ft_prefs_core::groups::Value::Preferences(p)
                    }
                    HotkeySlot::Summon => {
                        let mut s = session.settings().clone();
                        s.hotkey = hk;
                        ft_prefs_core::groups::Value::Launcher(s)
                    }
                    HotkeySlot::History => {
                        let mut c = *clip;
                        c.hotkey = hk;
                        ft_prefs_core::groups::Value::Clipboard(c)
                    }
                };
                store.save_unless_accepted_since(value, seen).map_err(|e| match e {
                    crate::storage::SaveRefusal::Stale { now } => table::SaveRefused::Stale { now },
                    crate::storage::SaveRefusal::Refused(e) => {
                        refused = Some(e);
                        table::SaveRefused::Refused
                    }
                })
            };
            table.change(slot, new, base, &mut crate::hotkeys::System { hwnd: h.hwnd }, save)
        });
        if refused.is_some() {
            self.refused = refused;
        }
        outcome
    }
}

/// The 快捷键 page's hub: the table's `change` against the store's generation (section 4). `base` is the value the
/// page showed for the slot. A Stale answer carries the fresh generation into the one retry, as `appearance_apply`.
/// When `HOTKEY_EDITS` moved during the apply's drains, a row changed by hand under the Record: it is dropped, and
/// nothing is saved, registered or armed (V2). The answer is `HotkeysDone::Dropped`, never `Refused` (W3).
pub(super) fn hotkeys_apply(edit: settings::HotkeysEdit, base: Hotkey) -> settings::HotkeysDone {
    use settings::{HotkeysDone, HotkeysEdit};
    let (slot, new, record) = match edit {
        // A command row has no 恢复默认; the page never asks for one.
        HotkeysEdit::Default(HotkeySlot::Command(_)) => return HotkeysDone::Same(hotkeys_or_last(base)),
        HotkeysEdit::Record(slot, hk) => (slot, hk, true),
        HotkeysEdit::Default(slot) => (slot, settings::hotkeys::default_of(slot), false),
    };
    let group = match slot {
        HotkeySlot::Summon => Group::Launcher,
        HotkeySlot::History => Group::Clipboard,
        HotkeySlot::Plugin(_) => return HotkeysDone::Same(hotkeys_or_last(base)),
        HotkeySlot::Command(_) => Group::Preferences,
    };
    let not_saved = || HotkeysDone::Refused { reason: settings::general::text::NOT_SAVED.to_string(), now: hotkeys_or_last(base) };
    let Some(seen) = with(|a| a.store.accepted(group)) else { return not_saved() };
    let mut side = AppHub { slot, new, base, refused: None };
    let end = hub_run(&mut side, record, base, seen);
    if let Some(e) = side.refused {
        log(&format!("settings: 快捷键 not saved ({e:?})"));
    }
    let failed = with(|a| a.table.take_failed()).unwrap_or_default();
    log_failed(&failed);
    // PR 6: `change` may have registered a row over a blocking foreground; it is judged again before the page reads
    // the rows (A1). Every path out of the hub passes here.
    guard_evaluate("hotkeys apply");
    let Some(end) = end else { return not_saved() };
    let outcome = match end {
        HubEnd::Dropped => {
            log("settings: a 快捷键 recording was dropped; a row changed by hand during it");
            return HotkeysDone::Dropped(hotkeys_or_last(base));
        }
        HubEnd::Outcome(o) => o,
    };
    let name = hotkey_text(new);
    match outcome {
        table::Outcome::Changed { released, id, retried } => {
            log(&changed_line(slot, &name, id, released, &failed));
            match slot {
                HotkeySlot::Summon => {
                    if let Some(mut s) = with(|a| a.session.settings().clone()) {
                        s.hotkey = new;
                        dispatch_saved(Event::SettingsChanged(s));
                    }
                }
                HotkeySlot::History => {
                    if let Some(mut c) = with(|a| a.clip) {
                        c.hotkey = new;
                        history_settings_saved(c);
                    }
                }
                HotkeySlot::Plugin(_) => {}
                HotkeySlot::Command(_) => command_list_saved(),
            }
            announce_retried(retried);
            announce_all_retried();
        }
        table::Outcome::Recovered { id } => log(&format!("hotkeys: {} {name} held again as id {}", slot_name(slot), id.get())),
        table::Outcome::Unchanged | table::Outcome::Closed | table::Outcome::Refused(_) => {}
    }
    let Some(now) = hotkeys_current() else { return not_saved() };
    settings::hotkeys_changed(&now);
    match outcome {
        table::Outcome::Changed { .. } | table::Outcome::Recovered { .. } => HotkeysDone::Applied(now),
        table::Outcome::Unchanged => HotkeysDone::Same(now),
        table::Outcome::Closed => HotkeysDone::Refused { reason: settings::general::text::NOT_SAVED.to_string(), now },
        table::Outcome::Refused(r) => {
            let reason = settings::hotkeys::refusal_text(r, &name);
            HotkeysDone::Refused { reason, now }
        }
    }
}

/// The command hotkeys' edits (REQ-417): 新增, 更改目标 and 删除, each saved in `preferences.json` under the
/// store's generation, as [`hotkeys_apply`]: the mailboxes drain first, so a hand edit lands before; a Stale answer
/// drains again and the edit is made once more under the fresh generation, if the row it names is still there. A
/// 新增 recorded while a row changed by hand is dropped (V2).
pub(super) fn cmd_hotkeys_apply(edit: settings::command_hotkeys::CommandEdit) -> settings::command_hotkeys::CommandDone {
    use settings::command_hotkeys::{text, CommandDone, CommandEdit};
    let not_saved = || CommandDone::Refused(settings::general::text::NOT_SAVED.to_string());
    let Some(mut seen) = with(|a| a.store.accepted(Group::Preferences)) else { return not_saved() };
    let start = HOTKEY_EDITS.with(|c| c.get());
    let h = handles();
    // G2-3: a removed row's combination, read before it goes.
    let removed = match &edit {
        CommandEdit::Remove(b) => with(|a| a.table.command(*b).map(|c| hotkey_text(c.row.stored))).flatten(),
        _ => None,
    };
    for attempt in 0..2 {
        drain_mailboxes();
        if matches!(edit, CommandEdit::Add(..)) && HOTKEY_EDITS.with(|c| c.get()) != start {
            log("settings: a command hotkey recording was dropped; a row changed by hand during it");
            return CommandDone::Dropped(settings::general::text::FILE_CHANGED.to_string());
        }
        let mut refused = None;
        let done = with(|a| {
            let App { table, store, prefs, .. } = a;
            let save = |list: ft_prefs_core::prefs::CommandHotkeys| {
                let mut p = prefs.clone();
                p.command_hotkeys = list;
                store.save_unless_accepted_since(ft_prefs_core::groups::Value::Preferences(p), seen).map_err(|e| match e {
                    crate::storage::SaveRefusal::Stale { now } => table::SaveRefused::Stale { now },
                    crate::storage::SaveRefusal::Refused(e) => {
                        refused = Some(e);
                        table::SaveRefused::Refused
                    }
                })
            };
            let mut reg = crate::hotkeys::System { hwnd: h.hwnd };
            match &edit {
                CommandEdit::Add(key, hk) => match ft_prefs_core::prefs::CommandTarget::new(key.clone()) {
                    Ok(target) => match table.add(target, *hk, &mut reg, save) {
                        table::Added::Added { binding, .. } => Ok(Some(binding)),
                        table::Added::Refused(r) => Err(Some(r)),
                        table::Added::Closed => Err(None),
                    },
                    Err(_) => Err(None),
                },
                CommandEdit::Retarget(b, key) => match ft_prefs_core::prefs::CommandTarget::new(key.clone()) {
                    Ok(target) => edited(table.retarget(*b, target, save)),
                    Err(_) => Err(None),
                },
                CommandEdit::Remove(b) => edited(table.remove(*b, &mut reg, save)),
            }
        });
        if let Some(e) = refused {
            log(&format!("settings: command hotkey not saved ({e:?})"));
        }
        let failed = with(|a| a.table.take_failed()).unwrap_or_default();
        log_failed(&failed);
        let Some(done) = done else { return not_saved() };
        match done {
            Err(Some(table::Refusal::NotSaved(table::SaveRefused::Stale { now }))) if attempt == 0 => {
                seen = now;
                continue;
            }
            Err(r) => {
                cmd_hotkeys_publish();
                let name = match &edit {
                    CommandEdit::Add(_, hk) => hotkey_text(*hk),
                    CommandEdit::Retarget(b, _) | CommandEdit::Remove(b) => {
                        with(|a| a.table.command(*b).map(|c| hotkey_text(c.row.stored))).flatten().unwrap_or_default()
                    }
                };
                let reason = match r {
                    Some(r) => settings::hotkeys::refusal_text(r, &name),
                    None => settings::general::text::NOT_SAVED.to_string(),
                };
                log(&format!("settings: command hotkey change not made: {reason}"));
                return CommandDone::Refused(reason);
            }
            Ok(added) => {
                command_list_saved();
                announce_all_retried();
                // Every row the edit tried again, the fixed slots included (a removed row's value is free again).
                if let Some(now) = hotkeys_current() {
                    settings::hotkeys_changed(&now);
                }
                let said = match &edit {
                    CommandEdit::Add(key, hk) => {
                        log(&format!("hotkeys: command {} added", hotkey_text(*hk)));
                        text::added(&target_name(key), &hotkey_text(*hk))
                    }
                    CommandEdit::Retarget(b, key) => {
                        let hk = with(|a| a.table.command(*b).map(|c| c.row.stored)).flatten();
                        log(&format!("hotkeys: command {} retargeted", b.get()));
                        text::retargeted(&hk.map(hotkey_text).unwrap_or_default(), &target_name(key))
                    }
                    CommandEdit::Remove(b) => {
                        log(&format!("hotkeys: command {} removed", b.get()));
                        text::removed(removed.as_deref().unwrap_or_default())
                    }
                };
                write_test_state();
                return CommandDone::Done { said, added };
            }
        }
    }
    not_saved()
}

/// A retarget or remove's answer as the hub reads it: done, or the refusal (`None` after 退出).
fn edited(e: table::Edited) -> Result<Option<table::Binding>, Option<table::Refusal>> {
    match e {
        table::Edited::Done => Ok(None),
        table::Edited::Refused(r) => Err(Some(r)),
        table::Edited::Closed => Err(None),
    }
}

/// A target's name as the page and the status line say it.
fn target_name(key: &EntryKey) -> String {
    with(|a| a.session.target_label(key).map(|(n, _)| n)).flatten().unwrap_or_else(|| ft_launcher_core::session::key_name(key))
}

/// The picker's matches for `text` (REQ-417: 01's own search, entries and named actions; no content action). With no text,
/// every one: the entries by name, then the actions.
pub(super) fn cmd_hotkeys_find(text: &str) -> Vec<settings::command_hotkeys::Pick> {
    with(|a| {
        let mut keys = a.session.targets(text);
        if text.trim().is_empty() {
            let mut entries: Vec<_> = a.session.entries().items.iter().map(|i| (i.entry.name.display.to_string(), i.entry.key.clone())).collect();
            entries.sort();
            keys.splice(0..0, entries.into_iter().map(|(_, key)| key));
        }
        keys.into_iter()
            .filter_map(|key| {
                let (name, kind) = a.session.target_label(&key)?;
                Some(settings::command_hotkeys::Pick { key, name, kind })
            })
            .collect()
    })
    .unwrap_or_default()
}

/// A switch or choice of the 快捷键 page: saved on the preferences as accepted, once more on newer ones after a stale save, as
/// 详细日志 is; then the hook follows.
pub(super) fn hotkeys_switch(edit: settings::HotkeysSwitch) -> Result<settings::HotkeysNow, String> {
    let not_saved = || settings::general::text::NOT_SAVED.to_string();
    let mut seen = with(|a| a.store.accepted(Group::Preferences)).ok_or_else(not_saved)?;
    drain_mailboxes();
    for attempt in 0..2 {
        let saved = with(|a| {
            let p = edit.on(&a.prefs);
            a.store.save_unless_accepted_since(ft_prefs_core::groups::Value::Preferences(p.clone()), seen).map(|()| a.prefs = p)
        })
        .ok_or_else(not_saved)?;
        match saved {
            Ok(()) => break,
            Err(crate::storage::SaveRefusal::Stale { now }) if attempt == 0 => {
                seen = now;
                drain_mailboxes();
            }
            Err(crate::storage::SaveRefusal::Stale { .. }) => {
                drain_mailboxes();
                return Err(settings::general::text::FILE_CHANGED.to_string());
            }
            Err(crate::storage::SaveRefusal::Refused(e)) => {
                log(&format!("settings: preferences not saved ({e:?})"));
                return Err(not_saved());
            }
        }
    }
    // The person asks again: a hook that could not be put in is tried once more.
    KEY_HOOK_FAILED.set(false);
    // At once, also when the program in front cannot be told now.
    key_hook_follow();
    guard_evaluate("hotkey switch changed");
    write_test_state();
    hotkeys_current().ok_or_else(not_saved)
}

/// [`crate::takeback::WM_TAKEN`]: the hook kept a press. A key of ours goes round through the system first, so that the
/// window may take the foreground (`takeback.rs`). `tap`: it was a tap of the Win key, kept then.
pub(super) fn relay_taken(tap: Option<Instant>) {
    use crate::takeback::{press, Relay};
    let relay = with(|a| {
        a.key_hook.as_mut().map_or(Relay::None, |t| t.relay(tap))
    });
    match relay {
        // Outside the borrow: the system asks the hooks before this returns.
        Some(Relay::Press(vk)) if !press(vk) => relayed(),
        Some(Relay::None) => on_taken(),
        _ => {}
    }
}

/// The key came round, or did not: the modifiers were up already, or the time ran out.
pub(super) fn relayed() {
    if with(|a| a.key_hook.as_mut().is_some_and(|t| t.relayed())) == Some(true) {
        on_taken();
    }
}

/// The hook kept a press of the summon's combination from the program in front, or a tap of the Win key from the system. From here
/// it is what the summon's WM_HOTKEY is: the same refusals, the recorder first, then the summon.
fn on_taken() {
    if summon_refused_by_dialog("the summon hotkey") {
        return;
    }
    let Some((kept, wanted)) = with(|a| {
        let kept = a.key_hook.as_mut().map(|h| h.take_kept()).unwrap_or_default();
        (kept, kept.wanted(taking(a), a.prefs.win_tap_summon))
    }) else {
        return;
    };
    // The hook may still be in though the switch a press was kept for went off on the way. A tap goes back to the system, before
    // the combination that came after it.
    if let Some(at) = kept.tap.filter(|_| wanted.tap.is_none()) {
        win_tapped(at);
    }
    if wanted == crate::wintap::Kept::default() {
        log("hotkeys: a kept press dropped: switched off on its way");
        return;
    }
    let Some((pressed, checked)) = with(|a| {
        let checked = a.key_hook.is_some().then(|| crate::guard::taken(&a.prefs, HotkeySlot::Summon));
        (a.table.row(HotkeySlot::Summon).stored, checked)
    }) else {
        return;
    };
    if !matches!(checked, Some(ft_prefs_core::dnd::Press::Deliver(_))) {
        log(&format!("hotkeys: {} dropped ({checked:?})", if wanted.tap.is_some() { "a tap of the Win key".to_string() } else { format!("taken back {}", hotkey_text(pressed)) }));
        if let Some(at) = wanted.tap.filter(|_| checked == Some(ft_prefs_core::dnd::Press::Blocked)) {
            // Another program came to the front on the way.
            win_tapped(at);
        }
        return;
    }
    let to = press_goes_to(settings::recording(), nested_loop_running(handles().hwnd));
    if to == PressTo::Recorder && settings::hotkey_pressed(pressed) {
        return;
    }
    summon_by(HotkeySlot::Summon);
}

/// The hook kept a tap of the Win key from the system. What becomes of it is asked now, not taken from the last evaluation: a
/// program may have come to the front, or changed its size, with none since (REQ-440, REQ-441). `at`: when the hook kept it.
pub(super) fn win_tapped(at: Instant) {
    use crate::wintap::Tap;
    if settings::swallowing() {
        // The field's (REQ-414), which knows a tap by the keys it gets.
        return;
    }
    let Some(block) = guard_evaluate("a tap of the Win key") else {
        log("hotkeys: a tap of the Win key dropped: the program in front could not be told");
        return;
    };
    // Switched off, or on its way out, since the hook kept it: the system's again. `KeyHook` may be gone by now, but its thread
    // keeps the hook in for longer than a tap may be given back, and so still minds the Win key the person may hold.
    let tap = with(|a| crate::wintap::becomes(a.prefs.win_tap_summon && a.key_hook.is_some(), a.prefs.fullscreen_win_tap, block));
    match tap {
        Some(Tap::Start) => crate::takeback::give_tap(at),
        Some(Tap::Summon) => relay_taken(Some(at)),
        Some(Tap::Nothing) | None => {}
    }
}

/// Each row the system refused, tried again outside the page (Q3 a): each opening of the settings window and a second
/// start. `why` goes in the log line. Changes nothing about the summon itself (SAFE-401).
pub(super) fn retry_unavailable(why: &str) {
    retry_each(|slot, stored, status| {
        let result = match status {
            RowStatus::Registered(id) => format!("registered {}", id.get()),
            RowStatus::Unavailable(_) => "taken".to_string(),
            // PR 6: a retry never runs on a yielded row (retry tries Taken and Lost only).
            RowStatus::Yielded => "yielded".to_string(),
        };
        log(&format!("hotkeys: retry {} {} ({why}): {result}", slot_name(slot), hotkey_text(stored)));
    });
}

pub(super) fn retry_each(mut tell: impl FnMut(HotkeySlot, Hotkey, RowStatus)) {
    let h = handles();
    let mut changed = false;
    for slot in with(|a| a.table.slots()).unwrap_or_default() {
        let Some((tried, stored)) = with(|a| (a.table.retry(slot, &mut crate::hotkeys::System { hwnd: h.hwnd }), a.table.row(slot).stored)) else { break };
        let Some(status) = tried else { continue };
        changed |= matches!(status, RowStatus::Registered(_));
        tell(slot, stored, status);
    }
    // PR 6: a row registered by the retry is judged against the foreground before the page reads it (A1).
    guard_evaluate("retry");
    if changed {
        if let Some(now) = hotkeys_current() {
            settings::hotkeys_changed(&now);
        }
    }
    write_test_state();
}

/// Page entry, or the window active again on the page: each row the system refused is tried again.
pub(super) fn hotkeys_retry() -> Option<settings::HotkeysNow> {
    retry_unavailable("page shown");
    hotkeys_current()
}

/// WM_HOTKEY (R14), in this order: the colour-dialog rule first, as today; then `table.pressed(wp, pressed_of(lp))`,
/// which drops an unknown, negative, released or mismatched message with `hotkeys: WM_HOTKEY <wp> <name> dropped
/// (<why>)`; then, if a field records and no nested loop of ours runs (`nested_loop_running`, S3), the combination
/// is its result (`settings::hotkey_pressed`); otherwise the slot is pressed (`summon_by`), today's path unchanged. No field can record inside a
/// nested loop, since entering one takes the focus from the field (BN_KILLFOCUS) or deactivates the settings window
/// (WA_INACTIVE), and either cancels; the guard is kept anyway.
pub(super) fn on_hotkey(wp: WPARAM, lp: LPARAM) {
    let h = handles();
    let id = wp.0 as i32;
    let pressed = crate::hotkeys::pressed_of(lp);
    let named = HotkeyId::from_message(id).and_then(|i| with(|a| a.table.slot_of(i)).flatten());
    let what = match named {
        Some(HotkeySlot::History) => "the history hotkey",
        Some(HotkeySlot::Plugin(_)) => "a screenshot hotkey",
        Some(HotkeySlot::Command(_)) => "a command hotkey",
        Some(HotkeySlot::Summon) | None => "the summon hotkey",
    };
    if summon_refused_by_dialog(what) {
        return;
    }
    // PR 6: PR 5's check, then the foreground read now (SAFE-408): a blocked press shows nothing and runs nothing.
    let Some(checked) = with(|a| crate::guard::press(&a.prefs, &a.table, id, pressed)) else { return };
    let slot = match checked {
        ft_prefs_core::dnd::Press::Deliver(slot) => slot,
        ft_prefs_core::dnd::Press::Table(why) => {
            let why = match why {
                table::Dropped::NotOurs(_) => "not ours",
                table::Dropped::Released(_) => "released",
                table::Dropped::Mismatch { .. } => "mismatch",
            };
            log(&format!("hotkeys: WM_HOTKEY {id} {} dropped ({why})", hotkey_text(pressed)));
            return;
        }
        ft_prefs_core::dnd::Press::Blocked | ft_prefs_core::dnd::Press::Unsettled => {
            log(&format!("hotkeys: WM_HOTKEY {id} {} dropped ({checked:?})", hotkey_text(pressed)));
            return;
        }
    };
    let to = press_goes_to(settings::recording(), nested_loop_running(h.hwnd));
    if to == PressTo::Recorder && settings::hotkey_pressed(pressed) {
        return;
    }
    match slot {
        HotkeySlot::Plugin(key) => shot_settings::press(key),
        HotkeySlot::Command(b) => command_press(b, pressed),
        HotkeySlot::Summon | HotkeySlot::History => summon_by(slot),
    }
}

/// A command hotkey's press, checked by the table and let through by PR 6's guard in [`on_hotkey`] (REQ-418): the
/// effect of Enter on its target, the launcher shown or not. While something of ours asks for an answer or holds the
/// screen, the press starts nothing (C3). The window in front at the press is read here, before anything changes,
/// and gives the origin of what the command runs as a summon from it would (C1). A confirm step shows on the
/// pointer's monitor as it was at the press (D8).
fn command_press(b: table::Binding, pressed: Hotkey) {
    let step = with(|a| a.session.confirm().is_some()).unwrap_or(false);
    if let Some(why) = press_dropped(step, picker::overlay().is_some()) {
        log(&format!("hotkeys: command {} {} dropped ({why})", b.get(), hotkey_text(pressed)));
        #[cfg(feature = "desktop-tests")]
        PRESSES_DROPPED.with(|c| c.set(c.get() + 1));
        return;
    }
    let Some(key) = with(|a| a.table.command(b).map(|c| c.target.key().clone())).flatten() else { return };
    // The one reading of the window in front a summon makes, classified the same way (D9 included).
    let fg = foreground();
    let press = press_at(fg);
    let Press { front: fg, origin, .. } = press;
    let press = Press { known: origin.and_then(crate::on_top::known), ..press };
    refresh_monitors();
    let pointer = gui::message_pointer();
    let Some((at, known, visible)) = with(|a| (a.monitors.place_input(pointer), !a.monitors.infos.is_empty(), a.surface.shown() == Some(Mode::Launcher))) else {
        return;
    };
    if !known {
        log("hotkey: no monitor is known; the command is not run");
        return;
    }
    if !visible {
        // D9's focus return after a failed run: a hidden launcher's last origin is not this press's.
        with(|a| a.hidden_origin = origin);
    }
    log(&format!("hotkeys: command {} {} pressed, window visible {visible}, foreground {}", b.get(), hotkey_text(pressed), describe(fg)));
    // C1: what this press acts on lives exactly as long as the dispatch of its own event; a confirm step's later
    // effects, a summon and the next command never see it.
    with(|a| a.press = Some(press));
    dispatch(Event::CommandHotkey { key, hotkey: pressed, at });
    with(|a| a.press = None);
}

/// C3: why a command hotkey press starts nothing, if it does not: a confirm step shows (a command's or an ordinary
/// one), or the picker's overlay holds the screen. Nobody can press Enter on a second command then, so the press
/// cannot either (REQ-418).
fn press_dropped(confirm_step: bool, picker_up: bool) -> Option<&'static str> {
    if confirm_step {
        Some("a confirm step shows")
    } else if picker_up {
        Some("the picker is live")
    } else {
        None
    }
}

/// C1: the press for the window in front as [`foreground`] classifies it. Its origin is the one a summon from hidden
/// would take from the same window (`ft_common::surface`'s `origin_of`): another program's window, or the settings
/// window, which D9 counts as another window; none for a window of FinalTools or no window.
pub(super) fn press_at(fg: Foreground<HWND>) -> Press {
    match fg {
        Foreground::None => Press { front: HWND::default(), origin: None, known: None },
        Foreground::Ours(w) => Press { front: w, origin: None, known: None },
        Foreground::Other(w) => Press { front: w, origin: Some(w), known: None },
    }
}

/// What a command hotkey acts on (04's REQ-418, rule C1), taken in its press.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Press {
    /// The window in front at the press, whatever it was: a tool that needs the foreground starts only while it still
    /// is.
    pub(super) front: HWND,
    /// The origin a summon from that window would have had; `None` is "no outside window", a value of its own.
    pub(super) origin: Option<HWND>,
    /// That window as it was at the press, for what must not act on a later one with its handle (03's SAFE-313).
    /// [`command_press`] fills it in.
    pub(super) known: Option<Target>,
}

/// Where a checked WM_HOTKEY goes (N1 a).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PressTo {
    /// The field being recorded takes it as its result.
    Recorder,
    /// The slot's summon, today's path.
    Summon,
}

/// N1 (a): a press goes to the recorder only while a field records and no nested loop of ours runs (S3); in every
/// other case it summons.
fn press_goes_to(recording: bool, nested_loop: bool) -> PressTo {
    if recording && !nested_loop {
        PressTo::Recorder
    } else {
        PressTo::Summon
    }
}

/// A slot's hotkey pressed, or the 剪贴板历史 action's switch (REQ-335).
pub(super) fn summon_by(slot: HotkeySlot) {
    if summon_refused_by_dialog(if slot == HotkeySlot::History { "the history hotkey" } else { "the summon hotkey" }) {
        return;
    }
    refresh_monitors();
    let mode = if slot == HotkeySlot::History { Mode::History } else { Mode::Launcher };
    let shown = with(|a| a.surface.shown()).flatten();
    let visible = shown.is_some();
    // SAFETY: plain query.
    let fg = unsafe { GetForegroundWindow() };
    let focused = match mode {
        // The launcher as 01 built it: any window of FinalTools in front.
        Mode::Launcher => visible && counts_as_ours(fg),
        // The history: the window itself in front. Another window of FinalTools in front leaves it without the
        // focus, so its hotkey brings it back (CW-13).
        Mode::History => shown == Some(Mode::History) && fg == handles().history,
    };
    trace(|| format!("hotkey: {mode:?} received, window visible {visible}, foreground {}", describe(fg)));
    // The pointer where it was when the hotkey was pressed, not where it is now (WIN-09).
    let pointer = gui::message_pointer();
    let Some((at, allowed, known)) = with(|a| (a.monitors.place_input(pointer), a.gate.allows_summon(), !a.monitors.infos.is_empty())) else { return };
    if !known {
        log("hotkey: no monitor is known; the window is not shown");
        return;
    }
    // 03: an allowed summon ends a tool; its window goes once the launcher or the history took the foreground.
    let ending = if allowed { (picker::take_for_summon(), info::take_for_summon()) } else { (None, None) };
    // 管理中心 went under another program's window and was the last of the two in use: it is what comes back, not the input
    // window over it. The next press, with it in front, is the input window's.
    if mode == Mode::Launcher && allowed && !visible && !counts_as_ours(fg) && !settings::holds(fg) && settings::come_back() {
        trace(|| "hotkey: the management centre comes back".to_string());
        return;
    }
    surface_step(surface::Event::Hotkey { mode, focused, allowed }, Some(at));
    surface_step(surface::Event::StepEnded, Some(at));
    drop(ending);
}

#[cfg(test)]
pub(super) const OLD: Hotkey = Hotkey { ctrl: true, alt: true, shift: false, win: false, virtual_key: 0x4B };

#[cfg(test)]
mod tests {
    use super::*;

    /// The hub's side without a window (N2): each drain may change a row by hand (`adopt`'s `Held`, which moves
    /// `edits`) and may change the slot's stored value; each `change` answers from a script and records the
    /// generation it was given.
    struct FakeHub {
        edits: u64,
        stored: Hotkey,
        /// For each drain in turn: whether a row changed by hand in it, and the slot's stored value after it.
        drains: Vec<(bool, Hotkey)>,
        answers: Vec<table::Outcome>,
        drained: u32,
        changes: Vec<u64>,
    }

    impl FakeHub {
        fn new(drains: Vec<(bool, Hotkey)>, answers: Vec<table::Outcome>) -> FakeHub {
            FakeHub { edits: 7, stored: OLD, drains, answers, drained: 0, changes: vec![] }
        }
    }

    impl HubSide for FakeHub {
        fn edits(&self) -> u64 {
            self.edits
        }
        fn drain(&mut self) {
            let (edited, stored) = self.drains.remove(0);
            if edited {
                self.edits += 1;
            }
            self.stored = stored;
            self.drained += 1;
        }
        fn stored(&self) -> Option<Hotkey> {
            Some(self.stored)
        }
        fn change(&mut self, seen: u64) -> Option<table::Outcome> {
            self.changes.push(seen);
            Some(self.answers.remove(0))
        }
    }

    const OTHER: Hotkey = Hotkey { ctrl: true, alt: true, shift: false, win: false, virtual_key: 0x4C };
    const STALE: table::Outcome = table::Outcome::Refused(table::Refusal::NotSaved(table::SaveRefused::Stale { now: 12 }));

    fn changed() -> table::Outcome {
        table::Outcome::Changed { released: None, id: HotkeyId::from_message(3).expect("an id"), retried: None }
    }

    /// N2: a row changed by hand in the first drain drops a Record before anything is changed, whichever row it was
    /// (the count does not say which, and the hub needs no more); a 恢复默认 goes on to the table.
    #[test]
    fn n2_a_hand_edit_in_the_first_drain_drops_a_record() {
        // The other row edited: the slot's stored value is as the page showed it.
        let mut hub = FakeHub::new(vec![(true, OLD)], vec![]);
        assert_eq!(hub_run(&mut hub, true, OLD, 5), Some(HubEnd::Dropped));
        assert!(hub.changes.is_empty(), "nothing saved, registered or armed");
        // The slot's own row edited.
        let mut hub = FakeHub::new(vec![(true, OTHER)], vec![]);
        assert_eq!(hub_run(&mut hub, true, OLD, 5), Some(HubEnd::Dropped));
        assert!(hub.changes.is_empty());
        // 恢复默认 is not dropped: the table decides against `base`.
        let mut hub = FakeHub::new(vec![(true, OTHER)], vec![table::Outcome::Refused(table::Refusal::FileChanged)]);
        assert_eq!(hub_run(&mut hub, false, OLD, 5), Some(HubEnd::Outcome(table::Outcome::Refused(table::Refusal::FileChanged))));
        assert_eq!(hub.changes, [5]);
    }

    /// N2: a row changed by hand in the retry's drain drops a Record after the first Stale; a 恢复默认 is retried if
    /// its slot still stores `base`.
    #[test]
    fn n2_a_hand_edit_in_the_retry_drain_drops_a_record() {
        let mut hub = FakeHub::new(vec![(false, OLD), (true, OLD)], vec![STALE]);
        assert_eq!(hub_run(&mut hub, true, OLD, 5), Some(HubEnd::Dropped));
        assert_eq!(hub.changes, [5], "only the first change ran");
        assert_eq!(hub.drained, 2);
        let mut hub = FakeHub::new(vec![(false, OLD), (true, OLD)], vec![STALE, changed()]);
        assert_eq!(hub_run(&mut hub, false, OLD, 5), Some(HubEnd::Outcome(changed())));
        assert_eq!(hub.changes, [5, 12]);
    }

    /// N2: a drain that changes no row (an unrelated edit, or `adopt`'s `Same`) leaves a Record going.
    #[test]
    fn n2_an_edit_that_changes_no_row_keeps_the_record() {
        let mut hub = FakeHub::new(vec![(false, OLD)], vec![changed()]);
        assert_eq!(hub_run(&mut hub, true, OLD, 5), Some(HubEnd::Outcome(changed())));
        assert_eq!(hub.changes, [5]);
        assert_eq!(hub.drained, 1);
    }

    /// N2: Stale once, then saved: the retry runs under the fresh generation the Stale carried, after a drain.
    #[test]
    fn n2_stale_once_then_saved() {
        let mut hub = FakeHub::new(vec![(false, OLD), (false, OLD)], vec![STALE, changed()]);
        assert_eq!(hub_run(&mut hub, true, OLD, 5), Some(HubEnd::Outcome(changed())));
        assert_eq!(hub.changes, [5, 12]);
        assert_eq!(hub.drained, 2);
        // The slot changed in the retry's drain with no row counted (as the store saw it): the file-changed answer,
        // and no second change.
        let mut hub = FakeHub::new(vec![(false, OLD), (false, OTHER)], vec![STALE]);
        assert_eq!(hub_run(&mut hub, false, OLD, 5), Some(HubEnd::Outcome(table::Outcome::Refused(table::Refusal::FileChanged))));
        assert_eq!(hub.changes, [5]);
    }

    /// N2: Stale twice: the second Stale is the answer (the file-changed text), with no third try.
    #[test]
    fn n2_stale_twice() {
        let mut hub = FakeHub::new(vec![(false, OLD), (false, OLD)], vec![STALE, STALE]);
        assert_eq!(hub_run(&mut hub, true, OLD, 5), Some(HubEnd::Outcome(STALE)));
        assert_eq!(hub.changes, [5, 12]);
        assert_eq!(hub.drained, 2);
        let table::Outcome::Refused(r) = STALE else { unreachable!() };
        assert_eq!(settings::hotkeys::refusal_text(r, "Ctrl+Alt+K"), settings::general::text::FILE_CHANGED);
    }

    /// N1 (a): a checked press goes to the recorder only while a field records and no nested loop of ours runs.
    #[test]
    fn n1_a_press_goes_to_the_recorder_only_outside_a_nested_loop() {
        assert_eq!(press_goes_to(true, false), PressTo::Recorder);
        assert_eq!(press_goes_to(true, true), PressTo::Summon);
        assert_eq!(press_goes_to(false, false), PressTo::Summon);
        assert_eq!(press_goes_to(false, true), PressTo::Summon);
    }

    #[test]
    fn fix1_a_release_that_failed_is_not_said_to_be_released() {
        let id = |n: i32| HotkeyId::from_message(n).expect("an id");
        let failed = [table::Failed { id: id(1), error: ft_prefs_core::table::RegisterError { code: 5 } }];
        assert_eq!(changed_line(HotkeySlot::Summon, "F13", id(3), Some(id(1)), &failed), "hotkeys: summon F13 held as id 3");
        assert_eq!(changed_line(HotkeySlot::Summon, "F13", id(3), Some(id(1)), &[]), "hotkeys: summon F13 held as id 3, id 1 released");
        assert_eq!(changed_line(HotkeySlot::History, "F14", id(4), None, &[]), "hotkeys: history F14 held as id 4, nothing released");
    }

    /// C1 restated: for every kind of window in front, the press's origin is the one a summon from hidden takes from
    /// it. Each window is given as [`foreground`] classifies it: `counts_as_ours` is false for the settings window
    /// once it is up (D9) and true for every other window of the process.
    #[test]
    fn a_press_takes_the_origin_an_ordinary_summon_from_the_same_window_has() {
        let (outside, launcher, settings, overlay, dialog) = (HWND(0x10 as _), HWND(0x20 as _), HWND(0x30 as _), HWND(0x40 as _), HWND(0x50 as _));
        let cases = [
            ("an outside window", Foreground::Other(outside)),
            ("the desktop or none", Foreground::None),
            ("the input window", Foreground::Ours(launcher)),
            ("the settings window", Foreground::Other(settings)),
            // The history shows in the input window's own window.
            ("the history window", Foreground::Ours(launcher)),
            ("the picker overlay", Foreground::Ours(overlay)),
            ("a dialog of ours", Foreground::Ours(dialog)),
        ];
        for (what, fg) in cases {
            for mode in [Mode::Launcher, Mode::History] {
                let mut s: Surface<HWND> = Surface::new();
                s.handle(surface::Event::Shown { mode, foreground: fg });
                assert_eq!(press_at(fg).origin, s.origin(), "{what}, summoned as {mode:?}");
            }
            let front = match fg {
                Foreground::None => HWND::default(),
                Foreground::Ours(w) | Foreground::Other(w) => w,
            };
            assert_eq!(press_at(fg).front, front, "{what}: the window in front is the one to check");
        }
    }

    /// C3: a press while any confirm step shows or while the picker is live starts nothing.
    #[test]
    fn a_press_during_a_confirm_step_or_a_live_picker_is_dropped() {
        assert_eq!(press_dropped(false, false), None);
        assert_eq!(press_dropped(true, false), Some("a confirm step shows"));
        assert_eq!(press_dropped(false, true), Some("the picker is live"));
        assert_eq!(press_dropped(true, true), Some("a confirm step shows"));
    }
}
