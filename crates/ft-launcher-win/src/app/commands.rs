// ------------------------------------------------------------------------------------------ 04's 应用与动作 page

use super::*;

/// What the 应用与动作 page shows (REQ-424, REQ-427): every command from 01's session (its entries, disabled ones included,
/// its user data and 03's settings as it runs them) and 04's preferences, and every alias with its entry.
pub(super) fn commands_current() -> Option<settings::CommandsNow> {
    with(|a| {
        let name = |hk: ft_common::summon::Hotkey| crate::hotkeys::text(hk);
        let inputs = ft_prefs_core::commands::Inputs {
            entries: a.session.entries(),
            user: a.session.user(),
            actions: a.session.action_settings(),
            prefs: &a.prefs,
            runs: ft_launcher_core::session::runs,
            scanned: a.session.catalog().all_scanned(),
            hotkey_name: &name,
        };
        settings::CommandsNow {
            rows: ft_prefs_core::commands::rows(&inputs),
            aliases: ft_prefs_core::commands::alias_rows(a.session.entries(), a.session.user(), a.session.catalog().all_scanned()),
        }
    })
}

/// What the shell is asked for to get the icon of the entry `key`; `None` when there is no such entry.
pub(super) fn icon_source(key: &EntryKey) -> Option<String> {
    with(|a| a.session.entries().get(key).map(|i| icons::source_of(&i.entry))).flatten()
}

thread_local! {
    /// The revision of the user items and of what belongs to them, for the 应用与动作 page's confirm rows and its check
    /// before 全部移除: advanced by [`dispatch`] in the same step as every change (`ft_prefs_core::bulk::advances`).
    static USER_REVISION: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// The user items now, for the 应用与动作 page: the revision, and each item's key, path and 已失效 mark, read live.
pub(super) fn commands_live() -> Option<settings::UserItemsNow> {
    with(|a| {
        let items = a
            .session
            .user()
            .user_items
            .iter()
            .map(|u| {
                let key = EntryKey::for_user_item(&u.path);
                let broken = a.session.entries().get(&key).is_some_and(|i| i.entry.broken);
                (key, u.path.clone(), broken)
            })
            .collect();
        (USER_REVISION.with(|r| r.get()), items)
    })
}

/// Whether `event`, about to go to the session, is a check that changes a user item's 已失效 mark.
pub(super) fn changes_marks(a: &App, event: &Event) -> bool {
    match event {
        Event::UserItemsChecked(list) => ft_prefs_core::bulk::marks_change(list, |k| a.session.entries().get(k).map(|i| i.entry.broken)),
        _ => false,
    }
}

/// Advances the user items' revision if the step that gave `effects` changed them (or panicked, which may have).
pub(super) fn advance_revision(marks: bool, effects: Option<&[Effect]>) {
    let saves = effects.is_none_or(|e| e.iter().any(|e| matches!(e, Effect::SaveUserData)));
    if ft_prefs_core::bulk::advances(saves, marks) {
        USER_REVISION.with(|r| r.set(r.get() + 1));
    }
}

/// The hub of the 应用与动作 page: one edit, through 01's session for the user data, `preferences.json` for a disabled
/// entry and 03's `actions.json` for a disabled action (REQ-425), each under its store generation as the other pages'
/// saves; the answer is the line to show and the values after it.
pub(super) fn commands_apply(edit: settings::CommandsEdit) -> settings::CommandsDone {
    use ft_prefs_core::commands::{alias_refusal, text, CommandId};
    use settings::CommandsEdit;
    let line = match edit {
        CommandsEdit::Pin(key, on) => {
            dispatch(Event::Command(if on { Command::Pin(key) } else { Command::Unpin(key) }));
            None
        }
        CommandsEdit::Disable(CommandId::Entry(key), on) => disable_entries(|d| d.set(&key, on).ok()),
        CommandsEdit::Disable(CommandId::Named(Named::Settings), _) => Some(text::NO_DISABLE_SETTINGS.to_string()),
        CommandsEdit::Disable(id, on) => match id.builtin() {
            Some(b) => disable_action(b, on),
            None => None,
        },
        CommandsEdit::Add(paths) => Some(add_user_items(paths, dispatch_counted)),
        CommandsEdit::Remove(keys) => Some(remove_user_items(keys, dispatch_counted)),
        // The check 全部移除 makes first: 01's session takes it as it takes its own check (01's REQ-32).
        CommandsEdit::Checked(list) => {
            log(&format!("settings: user items checked before removal {}, failed {}", list.len(), list.iter().filter(|(_, e)| !e).count()));
            dispatch(Event::UserItemsChecked(list));
            None
        }
        CommandsEdit::AddAlias(key, alias) => {
            let list = with(|a| a.session.entries().get(&key).map(|_| a.session.user().aliases.get(&key).cloned().unwrap_or_default())).flatten();
            match list.map(|l| ft_launcher_core::user::check_alias(&l, &alias, None)) {
                None => Some(text::GONE.to_string()),
                Some(Err(e)) => Some(alias_refusal(&e)),
                Some(Ok(a)) => {
                    dispatch(Event::Command(Command::AddAlias { key, alias: a }));
                    Some(String::new())
                }
            }
        }
        CommandsEdit::RenameAlias { key, old, new } => {
            let list = with(|a| a.session.user().aliases.get(&key).cloned()).flatten().unwrap_or_default();
            match list.iter().position(|x| *x == old).map(|at| ft_launcher_core::user::check_alias(&list, &new, Some(at))) {
                None => Some(text::NO_SUCH_ALIAS.to_string()),
                Some(Err(e)) => Some(alias_refusal(&e)),
                Some(Ok(_)) => {
                    dispatch(Event::Command(Command::RenameAlias { key, old, new }));
                    Some(String::new())
                }
            }
        }
        CommandsEdit::RemoveAlias(key, alias) => {
            dispatch(Event::Command(Command::RemoveAlias { key, alias }));
            Some(String::new())
        }
    };
    write_test_state();
    settings::CommandsDone { line, now: commands_current() }
}

/// K-421: name the duplicate for a single path. A batch counts duplicates within the pick too.
fn add_user_items(paths: Vec<(String, bool)>, send: impl FnOnce(Event) -> Option<usize>) -> String {
    use ft_prefs_core::commands::text;
    let total = paths.len();
    let single = (total == 1).then(|| ft_launcher_core::pathkey::file_name(&paths[0].0).to_string());
    let items = paths.into_iter().map(|(path, is_dir)| UserItem { path, is_dir }).collect();
    let Some(added) = send(Event::Command(Command::AddUserItems(items))) else {
        return settings::general::text::NOT_SAVED.to_string();
    };
    let existing = total - added;
    log(&format!("settings: user items added {added}, already there {existing}"));
    match single {
        Some(name) if added == 0 => text::exists(&name),
        _ => text::added(added, existing),
    }
}

fn remove_user_items(keys: Vec<EntryKey>, send: impl FnOnce(Event) -> Option<usize>) -> String {
    let confirmed = keys.len();
    let keys: HashSet<_> = keys.into_iter().collect();
    let Some(removed) = send(Event::Command(Command::RemoveUserItems(keys.clone()))) else {
        return settings::general::text::NOT_SAVED.to_string();
    };
    // A removed item's place in the disabled set goes with it (01's REQ-31).
    if removed > 0 && with(|a| keys.iter().any(|k| a.prefs.disabled_entries.contains(k))).unwrap_or(false) {
        if let Some(why) = disable_entries(|d| {
            ft_prefs_core::prefs::DisabledEntries::new(d.iter().filter(|k| !keys.contains(*k)).cloned()).ok()
        }) {
            log(&format!("settings: the disabled set kept a removed item ({why})"));
        }
    }
    // A single confirmation names one visible item even when several stored paths share its key.
    // The bulk confirmation counts each checked path. A no-op must still report zero.
    let n = removed.min(confirmed);
    log(&format!("settings: user items removed {n}"));
    ft_prefs_core::commands::text::removed(n)
}

/// Saves 停用的条目 as `change` makes it from the stored set, under the generation of `preferences.json` read before
/// the outside edits are taken (as [`general_apply`]): a Stale answer takes them and merges once more. `None` when
/// saved (or nothing changed); otherwise the line to show.
fn disable_entries(change: impl Fn(&ft_prefs_core::prefs::DisabledEntries) -> Option<ft_prefs_core::prefs::DisabledEntries>) -> Option<String> {
    use settings::general::text::{FILE_CHANGED, NOT_SAVED};
    let Some(mut seen) = with(|a| a.store.accepted(Group::Preferences)) else { return Some(NOT_SAVED.to_string()) };
    drain_mailboxes();
    for attempt in 0..2 {
        let saved = with(|a| {
            let set = change(&a.prefs.disabled_entries)?;
            if set == a.prefs.disabled_entries {
                return Some(Ok(None));
            }
            let mut p = a.prefs.clone();
            p.disabled_entries = set;
            Some(a.store.save_unless_accepted_since(ft_prefs_core::groups::Value::Preferences(p.clone()), seen).map(|()| Some(p)))
        })
        .flatten();
        match saved {
            None => return Some(NOT_SAVED.to_string()),
            Some(Ok(None)) => return None,
            Some(Ok(Some(p))) => {
                let disabled = disabled_set(&p);
                with(|a| a.prefs = p);
                dispatch(Event::DisabledEntries(disabled));
                return None;
            }
            Some(Err(crate::storage::SaveRefusal::Stale { now })) if attempt == 0 => {
                log("settings: preferences.json changed under the 应用与动作 edit; merged again");
                seen = now;
                drain_mailboxes();
            }
            Some(Err(crate::storage::SaveRefusal::Stale { .. })) => {
                drain_mailboxes();
                return Some(FILE_CHANGED.to_string());
            }
            Some(Err(crate::storage::SaveRefusal::Refused(e))) => {
                log(&format!("settings: preferences not saved ({e:?})"));
                return Some(NOT_SAVED.to_string());
            }
        }
    }
    Some(FILE_CHANGED.to_string())
}

/// Switches a built-in action off or on in 03's `actions.json` (REQ-425: the same setting as 03's switches), under its
/// generation as [`disable_entries`]; then applied as a hand edit of the file would be. 设置 never reaches here.
fn disable_action(b: ft_actions_core::registry::Builtin, off: bool) -> Option<String> {
    use settings::general::text::{FILE_CHANGED, NOT_SAVED};
    let Some(mut seen) = with(|a| a.store.accepted(Group::Actions)) else { return Some(NOT_SAVED.to_string()) };
    drain_mailboxes();
    for attempt in 0..2 {
        let saved = with(|a| {
            let mut s = a.session.action_settings().clone();
            if off {
                s.disabled.insert(b);
            } else {
                s.disabled.remove(&b);
            }
            // 设置 stays out of the file (SAFE-401).
            let s = s.with_settings_on();
            if s == *a.session.action_settings() {
                return Ok(None);
            }
            a.store.save_unless_accepted_since(ft_prefs_core::groups::Value::Actions(s.clone()), seen).map(|()| Some(s))
        });
        match saved {
            None => return Some(NOT_SAVED.to_string()),
            Some(Ok(None)) => return None,
            Some(Ok(Some(s))) => {
                apply_action_settings(s);
                return None;
            }
            Some(Err(crate::storage::SaveRefusal::Stale { now })) if attempt == 0 => {
                log("settings: actions.json changed under the 应用与动作 edit; merged again");
                seen = now;
                drain_mailboxes();
            }
            Some(Err(crate::storage::SaveRefusal::Stale { .. })) => {
                drain_mailboxes();
                return Some(FILE_CHANGED.to_string());
            }
            Some(Err(crate::storage::SaveRefusal::Refused(e))) => {
                log(&format!("settings: actions not saved ({e:?})"));
                return Some(NOT_SAVED.to_string());
            }
        }
    }
    Some(FILE_CHANGED.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_drop_counts_both_kinds_of_duplicates_and_a_failed_dispatch_claims_no_additions() {
        use ft_prefs_core::commands::text;
        let mut session = Session::new(Default::default(), Default::default(), vec![]);
        let mut send = |event| {
            let before = session.user().user_items.len();
            let effects = session.handle(1, event);
            let added = session.user().user_items.len() - before;
            assert_eq!(effects, if added == 0 { vec![] } else { vec![Effect::SaveUserData] });
            Some(added)
        };
        let file = (r"C:\Work\Report.txt".to_string(), false);
        assert_eq!(add_user_items(vec![file.clone()], &mut send), text::added(1, 0));
        assert_eq!(add_user_items(vec![file.clone()], &mut send), text::exists("Report.txt"));
        let drop = vec![file.clone(), ("C:/Work/Folder".into(), true), ("c:/work/folder".into(), false)];
        assert_eq!(add_user_items(drop, &mut send), text::added(1, 2));
        assert_eq!(add_user_items(vec![file], |_| None), settings::general::text::NOT_SAVED);
    }

    #[test]
    fn removing_one_visible_item_counts_it_once_even_with_two_stored_spellings() {
        use ft_launcher_core::user::UserData;
        use ft_prefs_core::commands::text;
        let paths = [r"C:\Work\a.txt", "c:/work/A.TXT"];
        let user = UserData {
            user_items: paths.iter().map(|p| UserItem { path: p.to_string(), is_dir: false }).collect(),
            ..Default::default()
        };
        let key = EntryKey::for_user_item(paths[0]);
        for confirmed in 1..=2 {
            let mut session = Session::new(Default::default(), user.clone(), vec![]);
            let line = remove_user_items(vec![key.clone(); confirmed], |event| {
                let before = session.user().user_items.len();
                assert_eq!(session.handle(1, event), [Effect::SaveUserData]);
                Some(before - session.user().user_items.len())
            });
            assert_eq!(line, text::removed(confirmed));
            assert!(session.user().user_items.is_empty());
        }
        assert_eq!(remove_user_items(vec![key.clone(), key.clone()], |_| Some(1)), text::removed(1));
        assert_eq!(remove_user_items(vec![key.clone()], |_| Some(0)), text::removed(0));
        assert_eq!(remove_user_items(vec![key], |_| None), settings::general::text::NOT_SAVED);
    }
}
