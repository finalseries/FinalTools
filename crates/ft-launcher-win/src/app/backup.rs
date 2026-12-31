//! Settings backup, export, import and restoring defaults.

use super::*;

/// What a backup holds now (REQ-433): the values in effect, the startup entry as the 常规 page shows it (D2), and the
/// command data. A startup entry that cannot be read, or a build with no startup entry, refuses the export rather
/// than writing it as off.
fn backup_now() -> Result<ft_prefs_core::backup::Backup, String> {
    use ft_prefs_core::backup;
    let seam = with(|a| a.startup).ok_or_else(|| backup::text::NOT_WRITTEN.to_string())?;
    let autostart = match read_startup(seam) {
        Ok(s) => entry_on(&s),
        Err(e) => {
            log(&format!("backup: the startup entry cannot be read ({e:?}); not exported"));
            return Err(backup::text::EXPORT_STARTUP_UNREAD.to_string());
        }
    };
    with(|a| backup::Backup {
        launcher: a.session.settings().clone(),
        clipboard: a.clip,
        actions: a.session.action_settings().clone(),
        prefs: a.prefs.clone(),
        autostart,
        commands: backup::CommandData::of(a.session.user()),
    })
    .ok_or_else(|| backup::text::NOT_WRITTEN.to_string())
}

/// Writes the backup to `path` (REQ-433). `warn` is asked first when what it would write breaks a rule import holds
/// it to, with the reason (PR 1's Q2), and the export stops unless it answers true. A file import would refuse as too
/// large is not written. The answer is the notice to show.
fn export_backup(path: &std::path::Path, warn: impl FnOnce(&str) -> bool) -> Result<String, String> {
    use ft_prefs_core::backup;
    let b = backup_now()?;
    let dir = with(|a| a.store.dir().to_path_buf()).ok_or_else(|| backup::text::NOT_WRITTEN.to_string())?;
    if let Err(e) = backup::check(&b) {
        log(&format!("backup: what it would write breaks a rule: {e:?}"));
        if !warn(&backup::text::export_warning(&e, &crate::hotkeys::layout_names())) {
            return Err(String::new());
        }
    }
    let screenshot = with(|a| a.screenshot.values.backup().ok()).flatten().ok_or_else(|| backup::text::NOT_WRITTEN.to_string())?;
    let Some(text) = backup::export_with_screenshot(&b, &screenshot) else {
        log("backup: larger than import takes; not exported");
        return Err(backup::text::EXPORT_TOO_LARGE.to_string());
    };
    match crate::backup_disk::write_backup(path, &dir, text.as_bytes()) {
        Ok(()) => {
            log("backup: exported");
            Ok(backup::text::exported(&path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()))
        }
        Err(crate::backup_disk::WriteRefused::InDataFolder) => {
            log("backup: the chosen file is in the data folder; not exported");
            Err(backup::text::EXPORT_IN_DATA_FOLDER.to_string())
        }
        Err(crate::backup_disk::WriteRefused::Unresolved(e)) => {
            log(&format!("backup: the folders could not be resolved ({e}); not exported"));
            Err(backup::text::EXPORT_PLACE_UNKNOWN.to_string())
        }
        Err(crate::backup_disk::WriteRefused::Failed(e)) => {
            log(&format!("backup: export failed: {e}"));
            Err(backup::text::export_failed(&e.to_string()))
        }
    }
}

/// The settings groups replaced together through the store's journal, then applied at once through their links
/// (REQ-434, REQ-435, SAFE-405). `expect`: the generations the values were taken at (a group accepted since refuses
/// with [`backup::text::STALE`]). `committed` runs right after the files are in place, before anything is applied, so
/// the session takes the command data before any of its effects could save the old. The summon and history hotkeys
/// reach the program in the order that works; exchanged, both keep the values in effect (`backup::HotkeyOrder`). The
/// answer is the lines to add to the notice.
fn replace_settings(
    mut values: Vec<ft_prefs_core::groups::Value>,
    user: Option<&ft_launcher_core::user::UserData>,
    autostart: Option<bool>,
    mut expect: Vec<(Group, u64)>,
    screenshot: Option<ft_shot_core::settings::Settings>,
    committed: impl FnOnce(),
) -> Result<String, String> {
    use crate::storage::{Replacement, ReplaceError};
    use ft_prefs_core::backup::{self, HotkeyOrder};
    use ft_prefs_core::groups::Value;
    let not_written = || backup::text::NOT_WRITTEN.to_string();
    // PR 9's hold (04's integration): the journal writes `clipboard.json` with the three limits as stored now; the
    // run applies the wanted ones afterwards, once, through the engine's confirmed step ([`LimitsStep`]). Fix round 4,
    // M1: the clipboard file is guarded by the generation taken before the drain, so a value accepted from outside
    // after the copy below refuses the replacement (STALE) instead of being written over.
    let Some(clip_seen) = with(|a| a.store.accepted(Group::Clipboard)) else { return Err(not_written()) };
    expect.push((Group::Clipboard, clip_seen));
    drain_mailboxes();
    let Some(stored) = with(|a| a.clip) else { return Err(not_written()) };
    for v in &mut values {
        if let Value::Clipboard(c) = v {
            *c = ft_prefs_core::cliphold::Limits::of(&stored).on(*c);
        }
    }
    let Some((seam, summon_now, history_now)) = with(|a| (a.startup, a.table.row(HotkeySlot::Summon).stored, a.table.row(HotkeySlot::History).stored)) else {
        return Err(not_written());
    };
    let new_of = |values: &[Value]| {
        let summon = values.iter().find_map(|v| if let Value::Launcher(s) = v { Some(s.hotkey) } else { None }).unwrap_or(summon_now);
        let history = values.iter().find_map(|v| if let Value::Clipboard(c) = v { Some(c.hotkey) } else { None }).unwrap_or(history_now);
        (summon, history)
    };
    let (summon_new, history_new) = new_of(&values);
    let order = backup::hotkey_order(summon_now, history_now, summon_new, history_new);
    if order == HotkeyOrder::Swapped {
        log("settings replace: the summon and history hotkeys are exchanged; both keep the values in effect");
        for v in &mut values {
            match v {
                Value::Launcher(s) => s.hotkey = summon_now,
                Value::Clipboard(c) => c.hotkey = history_now,
                _ => {}
            }
        }
    }
    // J5a: applied once by the run, after its files; why it was not is told (J5b).
    let intent = autostart.map(|on| ft_prefs_core::journal::Intent { on });
    let mut why = None;
    let mut apply = |i: ft_prefs_core::journal::Intent| match apply_startup(seam, i.on) {
        Ok(()) => true,
        Err(w) => {
            why = Some(w);
            false
        }
    };
    let done = with(|a| {
        let replacement = Replacement { values, user, autostart: intent, expect };
        if let Some(next) = &screenshot {
            let text = a.screenshot.merge(a.store.dir(), next).map_err(ReplaceError::NotWritten)?;
            a.store.replace_with_shot(replacement, text, &mut apply)
        } else {
            a.store.replace(replacement, &mut apply)
        }
    });
    let result = match done {
        Some(Ok(c)) => {
            // L4: this flow wrote the record; it closes it after its result is reported ([`with_notices_held`]).
            FLOW.with(|f| f.set(Flow { wrote: true, ..f.get() }));
            c
        }
        Some(Err(e)) => {
            log(&format!("settings replace: {e:?}"));
            return Err(match e {
                ReplaceError::Refused(_) | ReplaceError::NotWritten(_) => not_written(),
                ReplaceError::InTheWay(name) => backup::text::in_the_way(&name),
                ReplaceError::Stale => backup::text::STALE.to_string(),
                ReplaceError::Unfinished => backup::text::UNFINISHED.to_string(),
                ReplaceError::Pending => backup::text::PENDING.to_string(),
                ReplaceError::Earlier(on) => backup::text::earlier_startup(on),
            });
        }
        None => return Err(not_written()),
    };
    let has_shot = screenshot.is_some();
    if let Some(next) = screenshot {
        shot_settings::imported(next);
    }
    committed();
    if order == HotkeyOrder::HistoryFirst {
        if let Some(c) = with(|a| a.clip_link.take()).flatten() {
            apply_clip_settings(c);
        }
    }
    // The links were posted to: applied now, so what follows sees the new values.
    drain_mailboxes();
    if has_shot {
        shot_settings::register();
    }
    // Review 13: a value the replacement left as it was is not adopted again (the table answers Same), so a row the
    // system refused earlier, such as a default another program held, is tried again here.
    retry_unavailable("settings replaced");
    if let Some(now) = general_current() {
        settings::general_changed(&now);
    }
    // Only now: what was replaced may have changed the language.
    let mut lines = String::new();
    if order == HotkeyOrder::Swapped {
        lines = backup::text::swapped(&hotkey_text(summon_new), &hotkey_text(history_new));
    }
    if let (Some(on), Some(false)) = (autostart, result.autostart) {
        lines = lang::sentences([lines, backup::text::autostart_not_applied(on, why == Some(backup::StartupNotApplied::Disabled))]);
    }
    Ok(lines)
}

/// What a button of the 数据 page asks for (REQ-433 to REQ-435).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackupAsk {
    Export,
    Import,
    Restore,
}

/// One backup flow's state (fix round 3, L1 and L4).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Flow {
    /// A flow is open, from its first dialog to its last result.
    pub(super) open: bool,
    /// The open flow's journal finished: the record is this flow's to close.
    pub(super) wrote: bool,
    /// A record an earlier flow of this run left: what it saved was not confirmed on disk then.
    pub(super) left_open: bool,
}

thread_local! {
    pub(super) static FLOW: Cell<Flow> = const { Cell::new(Flow { open: false, wrote: false, left_open: false }) };
}

/// The open flow (L4); dropping it ends it.
struct FlowOpen;

impl FlowOpen {
    /// `None` while another flow is open: the caller does nothing, no dialog and no text.
    fn begin() -> Option<FlowOpen> {
        let f = FLOW.with(|c| c.get());
        if f.open {
            log("backup: another backup flow is open; this one does not start");
            return None;
        }
        FLOW.with(|c| c.set(Flow { open: true, wrote: false, ..f }));
        Some(FlowOpen)
    }
}

impl Drop for FlowOpen {
    fn drop(&mut self) {
        FLOW.with(|c| c.set(Flow { open: false, wrote: false, ..c.get() }));
    }
}

/// L1: a record an earlier flow of this run left open is closed once what that flow saved is on disk (the store's
/// flush asked again, at the start of the next flow; no timer). While it still is not, an import or a restore
/// (`replaces`) is refused as after an earlier run that is not finished; an export goes on.
fn earlier_record(replaces: bool) -> Result<(), String> {
    if !FLOW.with(|c| c.get().left_open) {
        return Ok(());
    }
    if with(|a| a.store.close_journal_on_disk(FLUSH_WITHIN)).unwrap_or(false) {
        log("backup: a record an earlier flow or the start of this run left is closed now");
        FLOW.with(|c| c.set(Flow { left_open: false, ..c.get() }));
        return Ok(());
    }
    if replaces {
        return Err(ft_prefs_core::backup::text::PENDING.to_string());
    }
    Ok(())
}

/// Runs one backup flow with the notices held (G2-2): whatever is announced meanwhile (a hotkey that is unavailable,
/// a file kept under another name) is joined with the flow's own line and placed once. The answer is the line;
/// empty when the user cancelled.
fn with_notices_held(flow: impl FnOnce() -> Result<String, String>) -> Result<String, String> {
    let held = hold_notices();
    let r = guarded("backup", flow).unwrap_or_else(|| Err(ft_prefs_core::backup::text::NOT_WRITTEN.to_string()));
    let line = match &r {
        Ok(t) | Err(t) => t.as_str(),
    };
    if held {
        release_notices((!line.is_empty()).then_some(line));
    } else if !line.is_empty() {
        show_notice(line);
    }
    // J5, L1, L4: what became of the startup entry is placed in the notice; only now does the journal this flow
    // finished go, and only once what the flow saved (the clipboard limits among it) is on disk. Not confirmed, it
    // stays: the next flow asks again ([`earlier_record`]), and a start before then says the limits may not have been
    // applied. A flow that wrote no record (a refusal, an export, a cancellation) closes nothing.
    if FLOW.with(|c| c.get().wrote) {
        let closed = with(|a| a.store.close_journal_on_disk(FLUSH_WITHIN)).unwrap_or(false);
        FLOW.with(|c| c.set(Flow { wrote: false, left_open: !closed, ..c.get() }));
    }
    r
}

/// A button of the 数据 page: the dialog for the file over `owner`, the confirm step through `confirm` (title, question,
/// confirming button; default 取消), then the flow. The answer is what the page and the notice say; nothing at all
/// while another flow is open (L4).
pub fn backup_ui(ask: BackupAsk, owner: HWND, confirm: fn(&str, &str, &str) -> bool) -> settings::more::BackupLine {
    let Some(_open) = FlowOpen::begin() else { return settings::more::BackupLine::Busy };
    settings::more::BackupLine::Done(backup_ui_open(ask, owner, confirm))
}

fn backup_ui_open(ask: BackupAsk, owner: HWND, confirm: fn(&str, &str, &str) -> bool) -> settings::more::Went {
    use ft_prefs_core::backup::text;
    let cancelled = Ok(String::new());
    let Some(dir) = with(|a| a.store.dir().to_path_buf()) else { return cancelled };
    if let Err(t) = earlier_record(ask != BackupAsk::Export) {
        let _ = with_notices_held(|| Err(t.clone()));
        return Err(t);
    }
    let confirm = |title: &'static str, ok: &'static str| move |q: &str| confirm(title, q, ok);
    let path = match ask {
        BackupAsk::Export => crate::backup_dialogs::save_path(owner, &dir),
        BackupAsk::Import => crate::backup_dialogs::open_path(owner, &dir),
        BackupAsk::Restore => None,
    };
    if path.is_none() && ask != BackupAsk::Restore {
        return cancelled;
    }
    with_notices_held(|| match (ask, &path) {
        (BackupAsk::Export, Some(p)) => export_backup(p, confirm(tr!("导出备份", "Export Backup"), text::EXPORT_ANYWAY.s())),
        (BackupAsk::Import, Some(p)) => import_backup(p, confirm(tr!("导入备份", "Import Backup"), text::IMPORT_YES.s())),
        _ => restore_defaults(confirm(tr!("恢复默认设置", "Restore Default Settings"), text::RESTORE_YES.s())),
    })
}

/// A command's name in a notice: a named action's display text, an entry's name, else its key.
fn command_name(key: &ft_launcher_core::catalog::EntryKey) -> String {
    if let Some(n) = key.named() {
        return n.row().display.to_string();
    }
    with(|a| a.session.entries().get(key).map(|i| i.entry.name.display.to_string())).flatten().unwrap_or_else(|| key.as_str().to_string())
}

/// Test builds only: [`WM_TEST_BACKUP`]. The low byte is the flow (1 export, 2 import, 3 restore); bit 8 answers the
/// confirm step with 取消 instead of the confirming button; 5 answers that another flow is open and nothing was done
/// (L4). An import changes the current directory to the backup's folder first, as the system's Open dialog may
/// (finding 6).
#[cfg(feature = "desktop-tests")]
pub(super) fn test_backup(wp: usize) -> isize {
    // L4: another flow open, nothing at all; no result file is written.
    let Some(_open) = FlowOpen::begin() else { return 5 };
    let Some(dir) = with(|a| a.store.dir().to_path_buf()) else { return 0 };
    let path = std::fs::read_to_string(dir.join(crate::backup_dialogs::PATH_FILE)).map(|p| std::path::PathBuf::from(p.trim())).unwrap_or_else(|_| dir.join("backup.json"));
    let answer = wp & 0x100 == 0;
    let asked = std::cell::RefCell::new(String::new());
    let confirm = |q: &str| {
        *asked.borrow_mut() = q.to_string();
        answer
    };
    let r = match earlier_record(matches!(wp & 0xFF, 2 | 3)) {
        Err(t) => with_notices_held(|| Err(t)),
        Ok(()) => match wp & 0xFF {
            1 => with_notices_held(|| export_backup(&path, confirm)),
            2 => {
                // The change must happen for the test to say anything: one that fails is answered as such.
                if path.parent().is_none_or(|folder| std::env::set_current_dir(folder).is_err()) {
                    let _ = std::fs::write(dir.join("backup-result.txt"), "no-directory-change		");
                    return 4;
                }
                with_notices_held(|| import_backup(&path, confirm))
            }
            3 => with_notices_held(|| restore_defaults(confirm)),
            _ => return 0,
        },
    };
    let (code, word, text) = match &r {
        Ok(t) => (1, "ok", t.as_str()),
        Err(t) if t.is_empty() => (3, "cancelled", ""),
        Err(t) => (2, "refused", t.as_str()),
    };
    let _ = std::fs::write(dir.join("backup-result.txt"), format!("{word}	{text}	{}", asked.borrow()));
    code
}

/// The session takes the command data of an import, keeping recents and usage history (D3); then the user items'
/// paths are checked again, so one missing on this machine shows as invalid (01's REQ-32).
fn session_takes_command_data(c: ft_prefs_core::backup::CommandData) {
    dispatch(Event::Command(ft_launcher_core::session::Command::ReplaceCommandData { user_items: c.user_items, aliases: c.aliases, pinned: c.pinned }));
    let user_items = user_item_paths();
    with(|a| a.indexer.send(ToIndexer::Summoned { user_items }));
}

/// 导入备份 (REQ-434): the file read (at most the size cap and one byte) and checked whole, then `confirm` asked with
/// the question (default 取消), then replaced through the journal. The answer is the notice; an empty refusal means
/// the user cancelled.
fn import_backup(path: &std::path::Path, mut confirm: impl FnMut(&str) -> bool) -> Result<String, String> {
    use ft_launcher_core::settings::{FileRange, ReadPictures};
    use ft_prefs_core::backup::{self, ImportError};
    use ft_prefs_core::groups::Value;
    use std::io::Read;
    let oem = crate::hotkeys::layout_names();
    let refused = |e: ImportError| {
        log(&format!("backup: import refused: {e:?}"));
        backup::text::refused(&e, &oem)
    };
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(backup::SIZE_CAP + 1).read_to_end(&mut bytes))
        .map_err(|e| refused(ImportError::Unread(e.to_string())))?;
    let (b, section) = backup::decode_with_screenshot(&bytes).map_err(refused)?;
    let screenshot = section.as_deref().map(|s| shot_settings::validate_import(&b, s, &shot_settings::Folders::known())).transpose().map_err(refused)?;
    let Some(limits) = LimitsStep::of(&b.clipboard) else { return Err(backup::text::NOT_WRITTEN.to_string()) };
    let base = if limits.removes() { backup::text::IMPORT_ASK_REMOVING } else { backup::text::IMPORT_ASK };
    if !confirm(&lang::sentences([base.s(), &limits.ask_line()])) {
        return Err(String::new());
    }
    let Some(live) = with(|a| a.session.user().clone()) else { return Err(backup::text::NOT_WRITTEN.to_string()) };
    let user = b.commands.apply_to(&live);
    let mut launcher = b.launcher.clone();
    if launcher.files.range == FileRange::Unasked {
        // From before files were searched, or from a computer where nobody chose: the choice made here stays.
        launcher.files = with(|a| a.session.settings().files.clone()).unwrap_or_default();
    }
    if launcher.shots.read == ReadPictures::Unasked {
        // The same: an old backup neither ends the recognition nor deletes the text it found (15's REQ-1530).
        launcher.shots.read = with(|a| a.session.settings().shots.read).unwrap_or_default();
    }
    let values = vec![Value::Launcher(launcher), Value::Clipboard(b.clipboard), Value::Actions(b.actions.clone()), Value::Preferences(b.prefs.clone())];
    let commands = b.commands.clone();
    // M1: refused when the clipboard settings were accepted from outside after the replacement read them.
    let lines = replace_settings(values, Some(&user), Some(b.autostart), Vec::new(), screenshot, move || session_takes_command_data(commands))
        .map_err(|t| if t == backup::text::STALE { backup::text::IMPORT_STALE.to_string() } else { t })?;
    let kept = limits.apply(&mut confirm);
    log("backup: imported");
    Ok(lang::sentences([backup::text::IMPORTED.s(), &lines, &kept]))
}

/// 恢复默认设置 (REQ-435): every setting to its default, the startup entry on (D2); kept: the disabled set,
/// command hotkeys, search engines and the do-not-summon list (D11). `confirm` is asked first (default 取消). The kept
/// values are taken after it, from the values in effect, with the generations they were accepted at, and the
/// replacement is refused if one was accepted since (finding 11): then they are taken again, once. The D11 lines come
/// from the hotkey table after the replacement (review 13). The clipboard history's limits go to their defaults through PR 9's confirmed step after the
/// files, with the count the confirm step names ([`LimitsStep`]). The answer is the notice; an empty refusal means
/// the user cancelled.
fn restore_defaults(mut confirm: impl FnMut(&str) -> bool) -> Result<String, String> {
    use ft_prefs_core::backup;
    use ft_prefs_core::groups::Value;
    // The defaults' clipboard limits, for the count the confirm step names.
    let Some((actions, prefs)) = with(|a| (a.session.action_settings().clone(), a.prefs.clone())) else { return Err(backup::text::NOT_WRITTEN.to_string()) };
    let defaults = backup::restore_defaults(&actions, &prefs, settings::hotkeys::default_of(HotkeySlot::Summon), settings::hotkeys::default_of(HotkeySlot::History));
    let Some(limits) = LimitsStep::of(&defaults.clipboard) else { return Err(backup::text::NOT_WRITTEN.to_string()) };
    let base = if limits.removes() { backup::text::RESTORE_ASK_REMOVING } else { backup::text::RESTORE_ASK };
    if !confirm(&lang::sentences([base.s(), &limits.ask_line()])) {
        return Err(String::new());
    }
    for attempt in 0..2 {
        // The generations first, then the values: a value accepted after the generations were read refuses.
        let Some(expect) = with(|a| vec![(Group::Actions, a.store.accepted(Group::Actions)), (Group::Preferences, a.store.accepted(Group::Preferences))]) else {
            return Err(backup::text::NOT_WRITTEN.to_string());
        };
        drain_mailboxes();
        let Some((actions, prefs)) = with(|a| (a.session.action_settings().clone(), a.prefs.clone())) else { return Err(backup::text::NOT_WRITTEN.to_string()) };
        let r = backup::restore_defaults(&actions, &prefs, settings::hotkeys::default_of(HotkeySlot::Summon), settings::hotkeys::default_of(HotkeySlot::History));
        let values = vec![Value::Launcher(r.launcher), Value::Clipboard(r.clipboard), Value::Actions(r.actions), Value::Preferences(r.prefs)];
        match replace_settings(values, None, Some(r.autostart), expect, None, || {}) {
            Err(t) if t == backup::text::STALE && attempt == 0 => log("restore defaults: a kept value changed meanwhile; taken again"),
            Err(t) => return Err(t),
            Ok(lines) => {
                // D11 (the owner's main plan, review 13): the restored summon and history were adopted before the
                // command list, each taking its value from a command row that held it; that row stays in the list,
                // unregistered and shown unavailable. The notice names the rows the table holds so, read from it.
                let clashes: Vec<String> = with(|a| {
                    backup::taken_by_globals(&a.table)
                        .into_iter()
                        .filter_map(|(i, of_history)| a.table.commands().get(i).map(|c| (c.row.stored, c.target.key().clone(), of_history)))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
                .into_iter()
                .map(|(hk, key, of_history)| backup::text::restore_clash(&hotkey_text(hk), &command_name(&key), of_history))
                .collect();
                let kept = limits.apply(&mut confirm);
                log(&format!("restore defaults: done; {} command hotkeys clash", clashes.len()));
                return Ok(lang::sentences([backup::text::RESTORED.s(), &lines, &lang::sentences(&clashes), &kept]));
            }
        }
    }
    Err(backup::text::STALE.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// L4: while a flow is open no other starts; the open flow's end lets the next one start. A record another flow
    /// wrote is not this one's: only `wrote`, set by the flow's own journal, closes one.
    #[test]
    fn l4_one_backup_flow_at_a_time() {
        let first = FlowOpen::begin().expect("the first flow starts");
        assert!(FlowOpen::begin().is_none(), "a second flow during the first does not start");
        FLOW.with(|c| c.set(Flow { wrote: true, ..c.get() }));
        assert!(FlowOpen::begin().is_none(), "nor during its recount, its record written");
        assert!(FLOW.with(|c| c.get().wrote), "the refused flow touched nothing");
        drop(first);
        assert_eq!(FLOW.with(|c| c.get()), Flow::default(), "ended");
        let second = FlowOpen::begin().expect("the next flow starts");
        assert!(!FLOW.with(|c| c.get().wrote), "it has written nothing yet");
        drop(second);
    }
}
