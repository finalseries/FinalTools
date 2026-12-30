//! Match and rank launcher entries (REQ-40 to REQ-58).

use std::cmp::{Ordering, Reverse};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use ft_actions_core::offer::ContentAction;
use ft_actions_core::registry::Named;

use crate::catalog::{user_entry, CatalogSnapshot, Entry, EntryKey};
use crate::matcher::{Match, Matcher, Tier};
use crate::name::IndexedName;
use crate::text::Query;
use crate::user::{History, UserData};

#[derive(Clone, Debug)]
pub struct Alias {
    pub text: Box<str>,
    pub name: IndexedName,
}

fn indexed_aliases(user: &UserData, key: &EntryKey) -> Vec<Alias> {
    user.aliases
        .get(key)
        .map(|list| list.iter().map(|a| Alias { text: a.as_str().into(), name: IndexedName::new(a) }).collect())
        .unwrap_or_default()
}

#[derive(Clone, Debug)]
pub struct SearchItem {
    pub entry: Arc<Entry>,
    pub aliases: Vec<Alias>,
}

impl SearchItem {
    fn names(&self) -> impl Iterator<Item = &IndexedName> {
        std::iter::once(&self.entry.name).chain(self.aliases.iter().map(|a| &a.name)).chain(&self.entry.synonyms)
    }

    /// Possible first characters of a query across all names. A literal can start anywhere in
    /// the folded text. Initials and mixed forms start at the first unit (REQ-82), so the only
    /// extra characters are the starts of *all* its Han readings, including uncommon ones.
    fn starts(&self) -> u64 {
        let mut mask = 0;
        for name in self.names() {
            for c in name.flat.chars() {
                mask |= bit(c);
            }
            if let Some(readings) = name.chars.first().and_then(|c| c.readings()) {
                for syllable in &readings.syllables {
                    let Some(c) = syllable.chars().next() else { return u64::MAX };
                    mask |= bit(c);
                    if c == 'ü' {
                        mask |= bit('u') | bit('v');
                    }
                }
            }
        }
        mask
    }
}

// Keep letters distinct for English and pinyin. Collisions only send more items to the matcher.
fn bit(c: char) -> u64 {
    let index = match c {
        'a'..='z' => c as u32 - 'a' as u32,
        '0'..='9' => 26 + c as u32 - '0' as u32,
        _ => 36 + c as u32 % 28,
    };
    1 << index
}

/// Everything a query can find: the catalog snapshot's entries, then the user items, each with its aliases.
#[derive(Clone, Debug, Default)]
pub struct SearchSet {
    pub items: Vec<SearchItem>,
    by_key: HashMap<EntryKey, usize>,
}

impl SearchSet {
    /// `missing` holds the user items whose path was found gone (REQ-32).
    pub fn new(catalog: &CatalogSnapshot, user: &UserData, missing: &HashSet<EntryKey>) -> SearchSet {
        let count = catalog.entries.len() + user.user_items.len();
        let mut set = SearchSet { items: Vec::with_capacity(count), by_key: HashMap::with_capacity(count) };
        for entry in &catalog.entries {
            set.insert(entry.clone(), user);
        }
        set.append_user_items(user, 0, missing);
        set
    }

    fn insert(&mut self, entry: Arc<Entry>, user: &UserData) {
        if self.by_key.contains_key(&entry.key) {
            return;
        }
        let aliases = indexed_aliases(user, &entry.key);
        self.by_key.insert(entry.key.clone(), self.items.len());
        self.items.push(SearchItem { entry, aliases });
    }

    fn append_user_items(&mut self, user: &UserData, start: usize, missing: &HashSet<EntryKey>) {
        for u in &user.user_items[start..] {
            let mut entry = user_entry(&u.path, u.is_dir, true);
            entry.broken = missing.contains(&entry.key);
            self.insert(Arc::new(entry), user);
        }
    }

    pub fn get(&self, key: &EntryKey) -> Option<&SearchItem> {
        self.by_key.get(key).map(|&i| &self.items[i])
    }
}

/// Only the session controls edits to this set. Expose it read-only so that items and their
/// masks stay in step. Public callers of search can freely edit SearchSet::items.
pub(crate) struct SessionSearch {
    set: SearchSet,
    starts: Vec<u64>,
}

impl std::ops::Deref for SessionSearch {
    type Target = SearchSet;

    fn deref(&self) -> &SearchSet {
        &self.set
    }
}

impl SessionSearch {
    pub(crate) fn new(catalog: &CatalogSnapshot, user: &UserData, missing: &HashSet<EntryKey>) -> Self {
        let set = SearchSet::new(catalog, user, missing);
        let starts = set.items.iter().map(SearchItem::starts).collect();
        Self { set, starts }
    }

    pub(crate) fn search(&self, q: &Query, history: &History, include_apps: bool, matcher: &mut Matcher) -> Vec<Hit> {
        debug_assert_eq!(self.items.len(), self.starts.len());
        let first = bit(q.chars[0]);
        // A shared extension, for example, can leave every item in play. In that case
        // keep the ordinary matching loop. Otherwise this check stops at the first miss.
        if self.starts.iter().all(|mask| mask & first != 0) {
            return search(q, &self.set, history, include_apps, matcher);
        }
        let candidates = self.items.iter().zip(&self.starts).filter_map(|(item, mask)| (mask & first != 0).then_some(item));
        search_items(q, candidates, history, include_apps, matcher)
    }

    #[cfg(test)]
    pub(crate) fn check_masks(&self) {
        assert!(self.starts.iter().copied().eq(self.items.iter().map(SearchItem::starts)));
    }

    pub(crate) fn append_user_items(&mut self, user: &UserData, start: usize, missing: &HashSet<EntryKey>) {
        self.set.append_user_items(user, start, missing);
        self.starts.extend(self.set.items[self.starts.len()..].iter().map(SearchItem::starts));
    }

    /// Only when no key was hidden. A collision could leave a catalog item whose aliases changed.
    pub(crate) fn remove_user_items(&mut self, removed: &HashSet<EntryKey>) {
        for key in removed {
            self.set.by_key.remove(key);
        }
        // Retain in input order and fix each surviving lookup as its item moves.
        let mut next = 0;
        self.set.items.retain(|item| {
            let Some(index) = self.set.by_key.get_mut(&item.entry.key) else { return false };
            self.starts[next] = self.starts[*index];
            *index = next;
            next += 1;
            true
        });
        self.starts.truncate(next);
    }

    /// Catalog entries come first. Only when no duplicate was skipped does the suffix
    /// correspond one-for-one, in order, to the stored paths.
    pub(crate) fn indexed_user_items(&self, catalog: &CatalogSnapshot, user: &UserData) -> Option<&[SearchItem]> {
        let start = catalog.entries.len();
        (self.items.len() == start + user.user_items.len()).then(|| &self.items[start..])
    }

    /// Only the catalog changed. The session keeps the user items, missing flags and aliases up to date
    /// as they change. Reuse that entire suffix only if no input was hidden by a duplicate key.
    pub(crate) fn replace_catalog(&mut self, previous: &CatalogSnapshot, catalog: &CatalogSnapshot, user: &UserData, missing: &HashSet<EntryKey>) {
        let old = previous.entries.len();
        if user.user_items.is_empty() || self.indexed_user_items(previous, user).is_none() {
            *self = Self::new(catalog, user, missing);
            return;
        }

        for item in &self.set.items[..old] {
            self.set.by_key.remove(&item.entry.key);
        }
        if old != catalog.entries.len() {
            for index in self.set.by_key.values_mut() {
                *index = *index - old + catalog.entries.len();
            }
        }
        for (index, entry) in catalog.entries.iter().enumerate() {
            if self.set.by_key.insert(entry.key.clone(), index).is_some() {
                // A new catalog key hides a user item or duplicates an earlier catalog key.
                *self = Self::new(catalog, user, missing);
                return;
            }
        }
        self.set.items.splice(..old, catalog.entries.iter().map(|entry| SearchItem {
            entry: entry.clone(),
            aliases: indexed_aliases(user, &entry.key),
        }));
        self.starts.splice(..old, self.set.items[..catalog.entries.len()].iter().map(SearchItem::starts));
    }

    pub(crate) fn set_user_broken(&mut self, catalog: &CatalogSnapshot, key: &EntryKey, broken: bool) {
        let Some(&i) = self.by_key.get(key) else { return };
        let entry = &mut self.set.items[i].entry;
        // A catalog entry can hide this path. Its original position is i or later if duplicates
        // were skipped. For ordinary user items the catalog iterator is already empty at i.
        if !catalog.entries.iter().skip(i).any(|e| Arc::ptr_eq(e, entry)) {
            Arc::make_mut(entry).broken = broken;
        }
    }

    /// An imported alias may still belong to an entry that is gone (REQ-427).
    pub(crate) fn refresh_aliases(&mut self, user: &UserData, key: &EntryKey) {
        if let Some(&i) = self.by_key.get(key) {
            self.set.items[i].aliases = indexed_aliases(user, key);
            self.starts[i] = self.set.items[i].starts();
        }
    }
}

#[derive(Clone, Debug)]
#[cfg_attr(test, derive(PartialEq, Eq))]
pub struct Hit {
    pub entry: Arc<Entry>,
    /// The user alias the best match went through (REQ-34).
    pub alias: Option<Box<str>>,
    /// The system synonym, distinct from editable aliases.
    pub matched: Option<Box<str>>,
    /// Highlights index the winning alias, synonym or display name.
    pub m: Match,
    /// The REQ-55 level used for sorting: 0 exact, 1 prefix, 2 word initials, 3 inner.
    pub class: u8,
    pub learned: (u32, u64),
    pub total: u32,
}

/// The REQ-55 level used for sorting: 0 exact, 1 prefix, 2 word initials, 3 inner. A query that equals the
/// whole name only after removing spaces, or only through readings, is at the prefix level (the code owner's
/// answer of 2026-12-04).
fn class(m: &Match) -> u8 {
    match m.tier {
        Tier::Exact => 0,
        Tier::Prefix => 1,
        Tier::InitialsFromStart => 2,
        Tier::Inner => 3,
    }
}

/// The winning name of an entry or a named action: lowest level, then fewest word jumps, earliest start, fewest
/// uncommon readings, the display name before aliases and synonyms.
fn winner<'a>(q: &Query, names: impl Iterator<Item = &'a IndexedName>, matcher: &mut Matcher) -> Option<(usize, Match)> {
    names
        .enumerate()
        .filter_map(|(i, n)| matcher.match_name(q, n).map(|m| (i, m)))
        .min_by_key(|(i, m)| (class(m), m.jumps, m.start, m.alt, *i))
}

/// Ranks the entries that match `q`. `include_apps` is the "search local apps" setting (REQ-29).
pub fn search(q: &Query, set: &SearchSet, history: &History, include_apps: bool, matcher: &mut Matcher) -> Vec<Hit> {
    search_items(q, set.items.iter(), history, include_apps, matcher)
}

fn search_items<'a>(q: &Query, items: impl Iterator<Item = &'a SearchItem>, history: &History, include_apps: bool, matcher: &mut Matcher) -> Vec<Hit> {
    let mut hits = Vec::new();
    for item in items.filter(|i| include_apps || !i.entry.is_system()) {
        if let Some((w, m)) = winner(q, item.names(), matcher) {
            hits.push(Hit {
                entry: item.entry.clone(),
                alias: (1..=item.aliases.len()).contains(&w).then(|| item.aliases[w - 1].text.clone()),
                matched: (w > item.aliases.len()).then(|| item.entry.synonyms[w - 1 - item.aliases.len()].display.clone()),
                class: class(&m),
                m,
                learned: history.learned(&q.key, &item.entry.key),
                total: history.total(&item.entry.key),
            });
        }
    }
    hits.sort_by(compare);
    hits
}

/// The order of hits: learned entries first (REQ-56), the REQ-55 level, word jumps, start, total opens and
/// name length; then common readings before others (REQ-47; R-09: same level, same name length); then name
/// and key, so the same inputs always give the same order (REQ-55).
pub fn compare(a: &Hit, b: &Hit) -> Ordering {
    a.rank().cmp(&b.rank())
}

/// What the order of results compares, for an entry and a named action alike: the display name gives the length,
/// the name and the key.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Rank<'a> {
    learned: Reverse<(u32, u64)>,
    class: u8,
    jumps: u16,
    start: u32,
    total: Reverse<u32>,
    chars: u32,
    alt: u16,
    folded: &'a [char],
    tie: Tie<'a>,
}

/// The last word of the order: an entry or a named action by its key; a content action, which has no key and is
/// never learned (03's REQ-305), after them by the order it was offered in.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Tie<'a> {
    Entry(&'a EntryKey),
    Named(&'a EntryKey),
    Offered(usize),
}

fn rank<'a>(m: &Match, class: u8, learned: (u32, u64), total: u32, name: &'a IndexedName, tie: Tie<'a>) -> Rank<'a> {
    Rank { learned: Reverse(learned), class, jumps: m.jumps, start: m.start, total: Reverse(total), chars: name.char_count, alt: m.alt, folded: &name.folded, tie }
}

impl Hit {
    fn rank(&self) -> Rank<'_> {
        rank(&self.m, self.class, self.learned, self.total, &self.entry.name, Tie::Entry(&self.entry.key))
    }
}

/// A named action as the name search sees it (03's REQ-308): its key and every lookup name, the display name first.
#[derive(Clone, Debug)]
pub struct NamedItem<T = Named> {
    pub action: T,
    pub key: EntryKey,
    pub names: Vec<IndexedName>,
}

impl NamedItem {
    pub fn new(action: Named) -> NamedItem {
        NamedItem { action, key: EntryKey::for_named(action), names: action.row().lookup().map(IndexedName::new).collect() }
    }
}

#[derive(Clone, Debug)]
pub struct NamedHit<T = Named> {
    pub item: Arc<NamedItem<T>>,
    /// The lookup name the best match went through when it is not the display name.
    pub matched: Option<Box<str>>,
    /// Highlights index the characters of `matched` when it is set, else of the display name.
    pub m: Match,
    pub class: u8,
    pub learned: (u32, u64),
    pub total: u32,
}

impl<T> NamedHit<T> {
    fn rank(&self) -> Rank<'_> {
        rank(&self.m, self.class, self.learned, self.total, &self.item.names[0], Tie::Named(&self.item.key))
    }
}

/// The named actions among `items` that match `q`, in the order of [`compare`].
pub fn search_named<T>(q: &Query, items: &[Arc<NamedItem<T>>], history: &History, matcher: &mut Matcher) -> Vec<NamedHit<T>> {
    let mut hits: Vec<NamedHit<T>> = items
        .iter()
        .filter_map(|item| {
            let (w, m) = winner(q, item.names.iter(), matcher)?;
            Some(NamedHit {
                matched: (w > 0).then(|| item.names[w].display.clone()),
                class: class(&m),
                m,
                learned: history.learned(&q.key, &item.key),
                total: history.total(&item.key),
                item: item.clone(),
            })
        })
        .collect();
    hits.sort_by(|a, b| a.rank().cmp(&b.rank()));
    hits
}

/// A content action offered for what is attached, as the name search sees it (03's REQ-302): every name it is
/// found by, the display name first.
#[derive(Clone, Debug)]
pub struct ContentItem {
    pub action: ContentAction,
    pub names: Vec<IndexedName>,
}

impl ContentItem {
    pub fn new(action: ContentAction) -> ContentItem {
        let names = action.names().iter().map(|n| IndexedName::new(n)).collect();
        ContentItem { action, names }
    }
}

#[derive(Clone, Debug)]
pub struct ContentHit {
    pub action: ContentAction,
    /// The name the best match went through when it is not the display name.
    pub matched: Option<Box<str>>,
    /// Highlights index the characters of `matched` when it is set, else of the display name.
    pub m: Match,
    pub class: u8,
    /// Where it was offered: the last word of the order.
    offered: usize,
    display: IndexedName,
}

impl ContentHit {
    fn rank(&self) -> Rank<'_> {
        rank(&self.m, self.class, (0, 0), 0, &self.display, Tie::Offered(self.offered))
    }
}

/// The content actions among `items`, in offer order, that match `q`, in the order of [`compare`]: never learned,
/// never opened before (03's REQ-305).
pub fn search_content(q: &Query, items: Vec<ContentItem>, matcher: &mut Matcher) -> Vec<ContentHit> {
    let mut hits: Vec<ContentHit> = items
        .into_iter()
        .enumerate()
        .filter_map(|(offered, mut item)| {
            let (w, m) = winner(q, item.names.iter(), matcher)?;
            let matched = (w > 0).then(|| item.names[w].display.clone());
            let display = item.names.swap_remove(0);
            Some(ContentHit { action: item.action, matched, class: class(&m), m, offered, display })
        })
        .collect();
    hits.sort_by(|a, b| a.rank().cmp(&b.rank()));
    hits
}

/// One line of 03's REQ-301 first section, or of REQ-302's name search: an entry, a named action, or a content
/// action offered for what is attached.
#[derive(Clone, Debug)]
pub enum Ranked<T = Named> {
    Entry(Hit),
    Named(NamedHit<T>),
    Content(ContentHit),
}

impl<T> Ranked<T> {
    fn rank(&self) -> Rank<'_> {
        match self {
            Ranked::Entry(h) => h.rank(),
            Ranked::Named(h) => h.rank(),
            Ranked::Content(h) => h.rank(),
        }
    }

    /// Whether the person has opened it for this query often enough to count (REQ-56). Such results come first.
    pub fn is_learned(&self) -> bool {
        self.rank().learned.0.0 > 0
    }
}

/// Entries, named actions and content actions in one order, the order of [`compare`] (03's 1.3 ③). Each list comes
/// sorted.
pub fn ranked<T>(entries: Vec<Hit>, named: Vec<NamedHit<T>>, content: Vec<ContentHit>) -> Vec<Ranked<T>> {
    let mut results = Vec::with_capacity(entries.len() + named.len() + content.len());
    let mut entries = entries.into_iter();
    let mut named = named.into_iter();
    let mut content = content.into_iter();
    loop {
        // Compare only competing heads. On ties prefer entries, then named actions, then content.
        match (entries.as_slice().first(), named.as_slice().first(), content.as_slice().first()) {
            (None, None, _) | (None, _, None) | (_, None, None) => break,
            (Some(e), n, c) if n.is_none_or(|n| e.rank() <= n.rank()) && c.is_none_or(|c| e.rank() <= c.rank()) => {
                results.push(Ranked::Entry(entries.next().expect("entry head")));
            }
            (_, Some(n), c) if c.is_none_or(|c| n.rank() <= c.rank()) => {
                results.push(Ranked::Named(named.next().expect("named head")));
            }
            _ => results.push(Ranked::Content(content.next().expect("content head"))),
        }
    }
    // At most one source remains, including when only one had matches to begin with.
    results.extend(entries.map(Ranked::Entry));
    results.extend(named.map(Ranked::Named));
    results.extend(content.map(Ranked::Content));
    results
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::user::UserItem;
    use ft_actions_core::content::{Attached, Context};
    use ft_actions_core::offer::{offer, Offer};

    #[test]
    fn session_candidates_preserve_exhaustive_hits_and_skip_impossible_names() {
        let mut app = user_entry(r"C:\App", false, true);
        app.source = Some(crate::catalog::SourceId::StartMenuUser);
        app.synonyms.push(IndexedName::new("合同"));
        let catalog = CatalogSnapshot { entries: vec![Arc::new(app)], ..Default::default() };
        let mut user = UserData::default();
        for name in ["行", "行-A", "A-行", "银行客户", "音乐", "绿", "Ａlpha Beta", "İtem", "File５.xlsx", "🌸花", "Book"] {
            user.add_user_item(&format!(r"C:\{name}"), false);
        }
        let key = EntryKey::for_user_item(r"C:\Book");
        user.add_alias(&key, "行程");
        user.record_open(Some("hang"), &key);
        user.record_open(Some("hang"), &key);
        let set = SessionSearch::new(&catalog, &user, &HashSet::new());
        let (mut filtered, mut exhaustive) = (Matcher::new(), Matcher::new());
        for text in [
            "hang", "xing", "h", "hc", "hang-a", "ha", "a-xing", "ax", "银 行", "行客", "客户", "yy", "yinyue",
            "lü", "lv", "lu", "ab", "ＢＥＴＡ", "\u{307}", "5", "ｘｌｓｘ", "🌸", "合同", "hetong", "missing",
        ] {
            let q = Query::parse(text).unwrap();
            for apps in [true, false] {
                let expected = search(&q, &set, &user.history, apps, &mut exhaustive);
                assert_eq!(set.search(&q, &user.history, apps, &mut filtered), expected, "{text}, apps={apps}");
            }
        }
        assert!(filtered.steps() < exhaustive.steps());
    }

    #[test]
    fn public_search_sees_replacements_and_reordering() {
        let mut user = UserData::default();
        user.add_user_item(r"C:\Alpha", false);
        let mut set = SearchSet::new(&CatalogSnapshot::default(), &user, &HashSet::new());
        let replacement = Arc::new(user_entry(r"C:\Finance", false, true));
        set.items[0].entry = replacement.clone();
        let find = |set: &SearchSet, text| search(&Query::parse(text).unwrap(), set, &user.history, true, &mut Matcher::new());
        assert!(Arc::ptr_eq(&find(&set, "finance")[0].entry, &replacement));
        set.items.push(SearchItem { entry: Arc::new(user_entry(r"C:\Finance tools", false, true)), aliases: vec![] });
        set.items.reverse();
        assert_eq!(find(&set, "finance").len(), 2);
        Arc::make_mut(&mut set.items[0].entry).name = IndexedName::new("合同");
        assert_eq!(find(&set, "finance").len(), 1);
        assert_eq!(find(&set, "hetong").len(), 1);
    }

    #[test]
    fn merging_sorted_hits_agrees_with_a_stable_sort() {
        let query = Query::parse("x").unwrap();
        let mut matcher = Matcher::new();
        let names = ["x", "xx", "xxx"];
        let user = UserData {
            user_items: names.map(|name| UserItem { path: format!(r"C:\{name}"), is_dir: false }).into(),
            ..UserData::default()
        };
        let set = SearchSet::new(&CatalogSnapshot::default(), &user, &HashSet::new());
        let entries = search(&query, &set, &user.history, true, &mut matcher);
        let actions = names.map(|name| Arc::new(NamedItem { action: (), key: EntryKey::new(name), names: vec![IndexedName::new(name)] }));
        let mut named = search_named(&query, &actions, &user.history, &mut matcher);
        named[0].learned = (3, 7);

        let text = Attached::Text("sample".into());
        let cx = Context { attached: Some(&text), typed: "", window: None };
        let Offer::Attached(offers) = offer(&cx, &Default::default()) else { panic!("expected content actions") };
        let items = ["x", "x", "xx"].map(|name| ContentItem { action: offers[0].clone(), names: vec![IndexedName::new(name)] });
        let content = search_content(&query, items.into(), &mut matcher);

        // Vary which lists run out first, including empty lists and ties on the display name.
        for e in 0..=3 {
            for n in 0..=3 {
                for c in 0..=3 {
                    let actual = ranked(entries[..e].to_vec(), named[..n].to_vec(), content[..c].to_vec());
                    let mut expected: Vec<_> = entries[..e].iter().cloned().map(Ranked::Entry)
                        .chain(named[..n].iter().cloned().map(Ranked::Named))
                        .chain(content[..c].iter().cloned().map(Ranked::Content))
                        .collect();
                    expected.sort_by(|a, b| a.rank().cmp(&b.rank()));
                    assert!(actual.iter().map(Ranked::rank).eq(expected.iter().map(Ranked::rank)));
                    assert_eq!(actual.first().is_some_and(Ranked::is_learned), n > 0);
                }
            }
        }
    }
}
