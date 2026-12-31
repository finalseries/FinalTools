//! User data: user items, aliases, pinned and recent lists, usage history, remembered position.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::catalog::EntryKey;
use crate::placement::PointPx;
use crate::text::Query;

/// The count of successful opens with one query after which an entry is learned for it (R-04).
pub const LEARN_AFTER: u32 = 2;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserItem {
    pub path: String,
    pub is_dir: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueryUse {
    pub count: u32,
    pub last: u64,
}

/// Successful opens only (REQ-57). Not capped: dropping a pair would change the order of a query the user
/// did not touch (REQ-56).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct History {
    pub by_query: BTreeMap<String, BTreeMap<EntryKey, QueryUse>>,
    pub totals: BTreeMap<EntryKey, u32>,
    /// A logical clock: gives "more recent" without reading the time.
    pub clock: u64,
}

impl History {
    /// (count, last) for this query and entry when the entry is learned for it, else (0, 0).
    pub fn learned(&self, query_key: &str, key: &EntryKey) -> (u32, u64) {
        match self.by_query.get(query_key).and_then(|m| m.get(key)) {
            Some(u) if u.count >= LEARN_AFTER => (u.count, u.last),
            _ => (0, 0),
        }
    }
    pub fn total(&self, key: &EntryKey) -> u32 {
        self.totals.get(key).copied().unwrap_or(0)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UserData {
    pub user_items: Vec<UserItem>,
    pub aliases: BTreeMap<EntryKey, Vec<String>>,
    /// Display order (REQ-62, REQ-63).
    pub pinned: Vec<EntryKey>,
    /// Most recent first, no duplicates (REQ-64).
    pub recents: Vec<EntryKey>,
    pub history: History,
    pub remembered_position: Option<PointPx>,
    /// The pins a first install has were offered here: whoever took them away since does not get them again.
    pub offered_pins: bool,
}

impl UserData {
    /// Makes stored numbers consistent after loading: the clock is at least every recorded open.
    pub fn validate(&mut self) {
        let lasts = self.history.by_query.values().flat_map(|m| m.values()).map(|u| u.last);
        self.history.clock = lasts.fold(self.history.clock, u64::max);
    }

    /// Adds a user item; false when one with the same path identity is already there. A path added again
    /// after its removal is a new entry: it has no aliases and no usage history.
    pub fn add_user_item(&mut self, path: &str, is_dir: bool) -> bool {
        let key = EntryKey::for_user_item(path);
        if self.user_items.iter().any(|u| EntryKey::for_user_item(&u.path) == key) {
            return false;
        }
        self.user_items.push(UserItem { path: path.to_string(), is_dir });
        true
    }

    /// Removes a user item from the catalog, the pinned and the recent areas (REQ-31), and deletes its
    /// aliases and its usage history (the code owner's answer of 2026-12-04).
    pub fn remove_user_item(&mut self, key: &EntryKey) {
        self.remove_user_items(&HashSet::from([key.clone()]), std::iter::empty());
    }

    /// REQ-426: walk the paths and history once for the whole selection. Only an actual user item can
    /// take its records with it: a stale key may still have e.g. aliases from an import (REQ-427).
    /// Supply the indexed keys in stored path order, or an empty iterator to derive them here.
    pub(crate) fn remove_user_items<'a>(&mut self, keys: &HashSet<EntryKey>, mut indexed: impl Iterator<Item = &'a EntryKey>) -> HashSet<EntryKey> {
        let mut removed = HashSet::new();
        if keys.is_empty() {
            return removed;
        }
        self.user_items.retain(|u| {
            let key = indexed.next().map(Cow::Borrowed).unwrap_or_else(|| Cow::Owned(EntryKey::for_user_item(&u.path)));
            if !keys.contains(key.as_ref()) {
                return true;
            }
            removed.insert(key.into_owned());
            false
        });
        if !removed.is_empty() {
            self.pinned.retain(|k| !removed.contains(k));
            self.recents.retain(|k| !removed.contains(k));
            for key in &removed {
                self.aliases.remove(key);
                self.history.totals.remove(key);
            }
            self.history.by_query.retain(|_, m| {
                // A single removal still needs only a lookup even for a very broad query.
                if removed.len() < m.len() {
                    for key in &removed {
                        m.remove(key);
                    }
                } else {
                    m.retain(|k, _| !removed.contains(k));
                }
                !m.is_empty()
            });
        }
        removed
    }

    /// Empty or blank aliases are dropped, and so is one equal to an earlier one after REQ-41 folding (04's D4); an
    /// empty list removes the entry's aliases.
    pub fn set_aliases(&mut self, key: &EntryKey, aliases: Vec<String>) {
        let mut list: Vec<String> = Vec::new();
        for a in aliases {
            let a = a.trim();
            if !a.is_empty() && same_alias_in(&list, a).is_none() {
                list.push(a.to_string());
            }
        }
        if list.is_empty() {
            self.aliases.remove(key);
        } else {
            self.aliases.insert(key.clone(), list);
        }
    }

    /// Adds one alias (trimmed); false when it is blank or the entry already has one equal to it after REQ-41
    /// folding (04-preferences' D4). Different entries may share an alias.
    pub fn add_alias(&mut self, key: &EntryKey, alias: &str) -> bool {
        let empty: &[String] = &[];
        let list = self.aliases.get(key).map_or(empty, |l| l.as_slice());
        match check_alias(list, alias, None) {
            Ok(a) => {
                self.aliases.entry(key.clone()).or_default().push(a);
                true
            }
            Err(_) => false,
        }
    }

    /// Replaces the entry's alias `old` with `new` (trimmed), in its place; refused as [`check_alias`] refuses, with
    /// `old` itself left out of the comparison, and when the entry has no alias `old`.
    pub fn rename_alias(&mut self, key: &EntryKey, old: &str, new: &str) -> Result<(), AliasError> {
        let list = self.aliases.get_mut(key).ok_or(AliasError::NoSuchAlias)?;
        let at = list.iter().position(|a| a == old).ok_or(AliasError::NoSuchAlias)?;
        let a = check_alias(list, new, Some(at))?;
        list[at] = a;
        Ok(())
    }

    /// Removes one alias; false when the entry has no such alias.
    pub fn remove_alias(&mut self, key: &EntryKey, alias: &str) -> bool {
        let Some(list) = self.aliases.get_mut(key) else { return false };
        let before = list.len();
        list.retain(|a| a != alias);
        let removed = list.len() != before;
        if list.is_empty() {
            self.aliases.remove(key);
        }
        removed
    }

    /// Appends to the pinned list (REQ-62).
    pub fn pin(&mut self, key: &EntryKey) {
        if !self.pinned.contains(key) {
            self.pinned.push(key.clone());
        }
    }

    pub fn unpin(&mut self, key: &EntryKey) {
        self.pinned.retain(|k| k != key);
    }

    /// Moves a pinned entry to `to` (clamped to the list).
    pub fn move_pinned(&mut self, key: &EntryKey, to: usize) {
        if let Some(from) = self.pinned.iter().position(|k| k == key) {
            let k = self.pinned.remove(from);
            let to = to.min(self.pinned.len());
            self.pinned.insert(to, k);
        }
    }

    pub fn remove_recent(&mut self, key: &EntryKey) {
        self.recents.retain(|k| k != key);
    }

    /// A successful open (REQ-56, REQ-64). `query_key` is `None` when it was opened from the empty view.
    pub fn record_open(&mut self, query_key: Option<&str>, key: &EntryKey) {
        let h = &mut self.history;
        h.clock = h.clock.saturating_add(1);
        let total = h.totals.entry(key.clone()).or_default();
        *total = total.saturating_add(1);
        if let Some(q) = query_key {
            let u = h.by_query.entry(q.to_string()).or_default().entry(key.clone()).or_default();
            u.count = u.count.saturating_add(1);
            u.last = h.clock;
        }
        self.note_recent(key);
    }

    /// The most recent now, with nothing learned from it: a plug-in that was opened (REQ-92).
    pub fn note_recent(&mut self, key: &EntryKey) {
        self.recents.retain(|k| k != key);
        self.recents.insert(0, key.clone());
    }

    /// REQ-58: the recent list and every learned count go.
    pub fn clear_history(&mut self) {
        self.recents.clear();
        self.history = History::default();
    }
}

/// Why an alias is refused (04-preferences' REQ-427).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AliasError {
    /// Nothing is left after trimming.
    Empty,
    /// The entry already has this alias, equal after REQ-41 folding: the one it has, as written.
    Same(String),
    /// The alias to change is not the entry's.
    NoSuchAlias,
}

/// An alias as REQ-41 compares it: case and full-width letters and digits folded, white space at both ends removed;
/// `None` when nothing is left.
pub fn alias_key(alias: &str) -> Option<Box<[char]>> {
    Query::parse(alias).map(|q| q.trimmed)
}

/// The alias of `list` equal to `alias` after REQ-41 folding, if any.
fn same_alias_in<'a>(list: &'a [String], alias: &str) -> Option<&'a String> {
    let key = alias_key(alias)?;
    list.iter().find(|a| alias_key(a).as_deref() == Some(&*key))
}

/// The rule for one more alias of an entry whose aliases are `list` (REQ-427, D4): trimmed, not empty, and not equal
/// after REQ-41 folding to another of them; `replacing` is the index of the one it replaces, left out of the
/// comparison. Gives the alias as it will be kept.
pub fn check_alias(list: &[String], alias: &str, replacing: Option<usize>) -> Result<String, AliasError> {
    let a = alias.trim();
    let Some(key) = alias_key(a) else { return Err(AliasError::Empty) };
    let same = list.iter().enumerate().find(|(i, x)| Some(*i) != replacing && alias_key(x).as_deref() == Some(&*key));
    match same {
        Some((_, x)) => Err(AliasError::Same(x.clone())),
        None => Ok(a.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key() -> EntryKey {
        EntryKey::new("item|c:\\a.exe")
    }

    #[test]
    fn d4_an_alias_equal_after_folding_is_not_added_twice() {
        let mut u = UserData::default();
        assert!(u.add_alias(&key(), "Foo"));
        assert!(!u.add_alias(&key(), "  ｆＯｏ "), "full-width, case and white space fold to the same alias");
        assert!(!u.add_alias(&key(), "   "));
        assert!(u.add_alias(&key(), "foo bar"), "inner white space is kept: another alias");
        assert_eq!(u.aliases[&key()], vec!["Foo".to_string(), "foo bar".to_string()]);
        let other = EntryKey::new("item|c:\\b.exe");
        assert!(u.add_alias(&other, "foo"), "different entries may share an alias");
        assert!(!u.aliases.contains_key(&EntryKey::new("item|none")));
        assert!(!u.add_alias(&EntryKey::new("item|none"), " "));
        assert!(!u.aliases.contains_key(&EntryKey::new("item|none")), "a refused alias leaves no empty list behind");
    }

    #[test]
    fn d4_check_alias_names_the_alias_it_equals() {
        let list = vec!["Edge".to_string(), "browser".to_string()];
        assert_eq!(check_alias(&list, " ＥＤＧＥ ", None), Err(AliasError::Same("Edge".to_string())));
        assert_eq!(check_alias(&list, "\u{3000}", None), Err(AliasError::Empty));
        assert_eq!(check_alias(&list, " web ", None), Ok("web".to_string()));
        assert_eq!(check_alias(&list, "EDGE", Some(0)), Ok("EDGE".to_string()), "the alias replaced is not compared");
        assert_eq!(check_alias(&list, "Browser", Some(0)), Err(AliasError::Same("browser".to_string())));
    }

    #[test]
    fn d4_rename_alias_keeps_the_place_and_the_rule() {
        let mut u = UserData::default();
        u.set_aliases(&key(), vec!["a".into(), "b".into(), " A ".into(), "".into()]);
        assert_eq!(u.aliases[&key()], vec!["a".to_string(), "b".to_string()], "set_aliases drops a folded duplicate");
        assert_eq!(u.rename_alias(&key(), "a", "c"), Ok(()));
        assert_eq!(u.aliases[&key()], vec!["c".to_string(), "b".to_string()]);
        assert_eq!(u.rename_alias(&key(), "c", "Ｂ"), Err(AliasError::Same("b".to_string())));
        assert_eq!(u.rename_alias(&key(), "c", " "), Err(AliasError::Empty));
        assert_eq!(u.rename_alias(&key(), "zz", "y"), Err(AliasError::NoSuchAlias));
        assert_eq!(u.rename_alias(&EntryKey::new("item|none"), "a", "y"), Err(AliasError::NoSuchAlias));
        assert_eq!(u.aliases[&key()], vec!["c".to_string(), "b".to_string()], "a refusal changes nothing");
    }
}
