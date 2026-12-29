//! The 应用与动作 page's confirm rows and 移除全部失效项's check before it removes anything (REQ-426, SAFE-404). Pure: the
//! page gives a [`World`] (the user items now, the removal, the check's thread and channel, the lines it shows) and
//! [`Flow`] decides, in the order the page's handlers run.
//!
//! 已失效 is 01's last check, which may be older than the row. So 全部移除 checks the confirmed paths again, off the
//! page's thread, and acts on the answer only here. The rules:
//!
//! - **One revision, advanced where things change.** The app keeps one counter for the user items and what belongs to
//!   them, advanced in the same step as every change: each step of 01's session that saves the user data (an add, a
//!   removal, the same path added again, a pin, an unpin, an alias added, renamed or removed, and the usage history)
//!   and each check that changes an item's 已失效 mark ([`advances`], [`marks_change`]).
//! - **A row acts as it was shown.** Each confirm row carries what it names and the revision it was shown at. A click
//!   on it is taken before any answer of a check; if the revision or what it names differs from the live state, the
//!   click removes nothing and the row is shown again with the live state. A drain or a refresh never puts another
//!   row in place of an open one, so a click on 移除 can never accept a 全部移除 row, nor the reverse.
//! - **The decision reads the revision live, and removal follows in the same step** (B1). When an answer is taken,
//!   the revision now is compared with the one the check started at; only if they are equal and every confirmed key
//!   was found surely absent (`try_exists` = `Ok(false)`) are the confirmed keys removed, right then. An error or a key
//!   left unanswered removes nothing and says so.
//! - **One check, and it always ends** (B2, B3). At most one check is pending; it ends when its answer is taken, when
//!   its thread cannot start or ends without an answer, and when the page goes. An empty wake changes nothing.

use std::collections::HashMap;

use ft_launcher_core::catalog::EntryKey;

/// What the check found for one path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found {
    /// The path is surely not there.
    Absent,
    Present,
    /// The system could not say (access denied to a parent, a share that does not answer, a name it refuses).
    Unknown,
}

impl Found {
    /// The answer of `Path::try_exists`: only `Ok(false)` is absent.
    pub fn of(r: std::io::Result<bool>) -> Found {
        match r {
            Ok(false) => Found::Absent,
            Ok(true) => Found::Present,
            Err(_) => Found::Unknown,
        }
    }
}

/// Whether one step of 01's session changed the user items or what belongs to them, so the revision advances: it
/// saved the user data, or it was a check that changed a mark.
pub fn advances(saves_user_data: bool, check_changes_marks: bool) -> bool {
    saves_user_data || check_changes_marks
}

/// Whether 01's check `list` (each key and whether its path exists) changes a mark, against `marked` (whether an item
/// is marked 已失效 now; `None` for a key that is not a user item now, which counts as a change).
pub fn marks_change(list: &[(EntryKey, bool)], marked: impl Fn(&EntryKey) -> Option<bool>) -> bool {
    list.iter().any(|(k, exists)| marked(k) != Some(!*exists))
}

/// A confirm row, as it was shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    /// 移除 for one user item, named `name`.
    Remove { key: EntryKey, name: String, revision: u64 },
    /// 移除全部失效项 for these items.
    Broken { keys: Vec<EntryKey>, revision: u64 },
}

/// The user items as they are now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Live {
    /// The revision; `None` when it cannot be read, and then no row opens and nothing is removed.
    pub revision: Option<u64>,
    /// Each user item and whether it is marked 已失效.
    pub items: Vec<(EntryKey, bool)>,
}

impl Live {
    pub fn has(&self, k: &EntryKey) -> bool {
        self.items.iter().any(|(i, _)| i == k)
    }

    pub fn broken(&self) -> Vec<EntryKey> {
        self.items.iter().filter(|(_, b)| *b).map(|(k, _)| k.clone()).collect()
    }
}

/// One answer of the check: its ticket, and what it found for each item.
pub type Answer = (u64, Vec<(EntryKey, Found)>);

/// The check's thread ended without an answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lost;

/// A line the flow shows; the page gives its text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    Checking,
    CheckPending,
    CheckLost,
    NoBroken,
    /// The failed items changed: the 全部移除 row is shown again with the live count.
    BrokenChanged,
    /// The item changed since its 移除 row was shown: the row is shown again.
    ItemChanged,
    Gone,
    /// A check's answer came while another confirm row is open: nothing was removed, and that row stays.
    ChangedDuringCheck,
    /// So many items could not be checked: nothing was removed.
    Unknown(usize),
}

/// What the page is to the flow.
pub trait World {
    /// The user items now, read at the moment of the call.
    fn live(&self) -> Live;
    /// Removes these user items, now.
    fn remove(&mut self, keys: Vec<EntryKey>);
    /// 01's session takes these marks (true: the path exists), as it takes its own check.
    fn mark(&mut self, marks: Vec<(EntryKey, bool)>);
    /// The pending check's answer if it has come; `Err(Lost)` if its thread ended without one; `None` while waiting.
    fn take_answer(&mut self) -> Option<Result<Answer, Lost>>;
    /// Starts check `ticket` of these items' paths; `false` if it could not start.
    fn start(&mut self, ticket: u64, keys: &[EntryKey]) -> bool;
    fn say(&mut self, line: Said);
    /// The confirm row shown now changed to `row`.
    fn show(&mut self, row: Option<&Row>);
}

/// What an answer allows, decided at the moment it is taken.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    /// Every confirmed item is surely absent and the revision is the check's: remove exactly these, now.
    Remove(Vec<EntryKey>),
    /// The revision is the check's but not every item is absent: nothing is removed; 01's session takes these marks.
    AskAgain { marks: Vec<(EntryKey, bool)> },
    /// The check could not say for `unknown` items: nothing is removed; the marks it could give are taken.
    Unknown { marks: Vec<(EntryKey, bool)>, unknown: usize },
    /// The revision moved since the check started: nothing is removed.
    Stale,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Pending {
    ticket: u64,
    revision: u64,
    keys: Vec<EntryKey>,
}

/// What `answer` allows for the check `p`, at revision `now`.
pub fn decide(keys: &[EntryKey], started_at: u64, answer: &[(EntryKey, Found)], now: Option<u64>) -> Decision {
    if now != Some(started_at) {
        return Decision::Stale;
    }
    // A stored list can contain more than one spelling of a path. Each confirmed row needs its
    // own answer, and contradictory answers for the same identity cannot establish absence.
    let mut replies = HashMap::with_capacity(answer.len());
    for (key, state) in answer {
        let (found, count) = replies.entry(key).or_insert((*state, 0usize));
        if *found != *state {
            *found = Found::Unknown;
        }
        *count += 1;
    }
    let mut marks = Vec::with_capacity(keys.len());
    let mut unknown = 0;
    for k in keys {
        let found = match replies.get_mut(k) {
            Some((state, count)) if *count > 0 => {
                *count -= 1;
                *state
            }
            _ => Found::Unknown,
        };
        match found {
            Found::Absent => marks.push((k.clone(), false)),
            Found::Present => marks.push((k.clone(), true)),
            Found::Unknown => unknown += 1,
        }
    }
    if unknown > 0 {
        Decision::Unknown { marks, unknown }
    } else if marks.iter().all(|(_, exists)| !exists) {
        Decision::Remove(marks.into_iter().map(|(key, _)| key).collect())
    } else {
        Decision::AskAgain { marks }
    }
}

/// The page's confirm row and its one pending check.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Flow {
    row: Option<Row>,
    pending: Option<Pending>,
    tickets: u64,
}

impl Flow {
    pub fn row(&self) -> Option<&Row> {
        self.row.as_ref()
    }

    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }

    fn set_row(&mut self, w: &mut impl World, row: Option<Row>) {
        if self.row != row {
            self.row = row;
            w.show(self.row.as_ref());
        }
    }

    /// The person's 移除 on the user item `key`: its row, at the revision now.
    pub fn open_remove(&mut self, w: &mut impl World, key: EntryKey, name: String) {
        let live = w.live();
        match live.revision {
            Some(revision) if live.has(&key) => self.set_row(w, Some(Row::Remove { key, name, revision })),
            _ => {
                self.set_row(w, None);
                w.say(Said::Gone);
            }
        }
        self.drain(w);
    }

    /// The person's 移除全部失效项: its row for the items failed now, unless a check is pending.
    pub fn open_broken(&mut self, w: &mut impl World) {
        if self.pending.is_some() {
            // The person's click closes an open row, as any other click of theirs does.
            self.set_row(w, None);
            w.say(Said::CheckPending);
        } else {
            let live = w.live();
            let keys = live.broken();
            match live.revision {
                Some(revision) if !keys.is_empty() => self.set_row(w, Some(Row::Broken { keys, revision })),
                _ => {
                    self.set_row(w, None);
                    w.say(Said::NoBroken);
                }
            }
        }
        self.drain(w);
    }

    /// The person's 取消, or any other action of theirs that closes the row.
    pub fn close(&mut self, w: &mut impl World) {
        self.set_row(w, None);
        self.drain(w);
    }

    /// The person's click on the row's 移除 or 全部移除: it acts on the row as it was shown, before any answer is
    /// taken, and only if the live state is still the one it was shown with.
    pub fn accept(&mut self, w: &mut impl World) {
        if let Some(row) = self.row.clone() {
            self.set_row(w, None);
            let live = w.live();
            match row {
                Row::Remove { key, name, revision } => {
                    if live.revision == Some(revision) && live.has(&key) {
                        w.remove(vec![key]);
                    } else if let (Some(now), true) = (live.revision, live.has(&key)) {
                        self.set_row(w, Some(Row::Remove { key, name, revision: now }));
                        w.say(Said::ItemChanged);
                    } else {
                        w.say(Said::Gone);
                    }
                }
                Row::Broken { keys, revision } => {
                    if live.revision == Some(revision) && live.broken() == keys && self.pending.is_none() {
                        self.start(w, keys, revision);
                    } else {
                        self.ask_again(w);
                    }
                }
            }
        }
        self.drain(w);
    }

    /// Any other event of the page (a refresh, the check's wake, a notification): a 移除 row whose item is gone
    /// closes; then a waiting answer is taken. Nothing else of an open row changes here.
    pub fn refresh(&mut self, w: &mut impl World) {
        self.close_gone(w);
        self.drain(w);
    }

    /// A 移除 row whose item is gone closes.
    fn close_gone(&mut self, w: &mut impl World) {
        if let Some(Row::Remove { key, .. }) = &self.row {
            if !w.live().has(key) {
                self.set_row(w, None);
            }
        }
    }

    /// The page went: the row and the pending check go with it; a late answer finds nothing.
    pub fn dispose(&mut self) {
        self.row = None;
        self.pending = None;
    }

    fn start(&mut self, w: &mut impl World, keys: Vec<EntryKey>, revision: u64) {
        self.tickets += 1;
        let ticket = self.tickets;
        if w.start(ticket, &keys) {
            self.pending = Some(Pending { ticket, revision, keys });
            w.say(Said::Checking);
        } else {
            w.say(Said::CheckLost);
        }
    }

    /// Takes the pending check's answer, if it came, and acts on it in this same step.
    fn drain(&mut self, w: &mut impl World) {
        let Some(ticket) = self.pending.as_ref().map(|p| p.ticket) else { return };
        let Some(got) = w.take_answer() else { return };
        let (answered, answer) = match got {
            Ok(a) => a,
            Err(Lost) => {
                self.pending = None;
                w.say(Said::CheckLost);
                return;
            }
        };
        if answered != ticket {
            return;
        }
        let Some(p) = self.pending.take() else { return };
        // The revision is read here, at the decision; the removal follows with nothing in between.
        match decide(&p.keys, p.revision, &answer, w.live().revision) {
            Decision::Remove(keys) => {
                w.remove(keys);
                // An open 移除 row for one of them would ask for an item that is gone: it closes now, not at a later
                // refresh (the page's own refresh during the removal does not step the flow again).
                self.close_gone(w);
            }
            Decision::AskAgain { marks } => {
                w.mark(marks);
                self.ask_again(w);
            }
            Decision::Unknown { marks, unknown } => {
                if !marks.is_empty() {
                    w.mark(marks);
                }
                w.say(Said::Unknown(unknown));
            }
            Decision::Stale => self.ask_again(w),
        }
    }

    /// Nothing was removed: the 全部移除 row asks again with the live count, unless another row is open, which stays.
    fn ask_again(&mut self, w: &mut impl World) {
        if self.row.is_some() {
            w.say(Said::ChangedDuringCheck);
            return;
        }
        let live = w.live();
        let keys = live.broken();
        match live.revision {
            Some(revision) if !keys.is_empty() => {
                self.set_row(w, Some(Row::Broken { keys, revision }));
                w.say(Said::BrokenChanged);
            }
            _ => w.say(Said::NoBroken),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, VecDeque};

    fn k(s: &str) -> EntryKey {
        EntryKey::new(format!("item|c:\\{s}"))
    }

    #[test]
    fn only_surely_absent_items_are_removed_and_only_those_confirmed() {
        let answer = [(k("a"), Found::Absent), (k("b"), Found::Absent), (k("other"), Found::Absent)];
        assert_eq!(decide(&[k("a"), k("b")], 7, &answer, Some(7)), Decision::Remove(vec![k("a"), k("b")]));
    }

    #[test]
    fn repeated_path_identities_need_consistent_answers_for_every_confirmed_row() {
        let keys = [EntryKey::for_user_item(r"C:\Work\a.txt"), EntryKey::for_user_item("c:/work/A.TXT")];
        assert_eq!(keys[0], keys[1]);
        let mut answer = [(keys[0].clone(), Found::Absent), (keys[1].clone(), Found::Absent)];
        let check = |a: &[(EntryKey, Found)]| decide(&keys, 7, a, Some(7));
        assert_eq!(check(&answer), Decision::Remove(keys.to_vec()));
        assert_eq!(check(&answer[..1]), Decision::Unknown { marks: vec![(keys[0].clone(), false)], unknown: 1 });
        assert_eq!(decide(&keys, 7, &answer, Some(8)), Decision::Stale);
        assert_eq!(decide(&keys, 7, &answer, None), Decision::Stale);
        for state in [Found::Present, Found::Unknown] {
            answer[1].1 = state;
            for _ in 0..2 {
                assert_eq!(check(&answer), Decision::Unknown { marks: vec![], unknown: 2 });
                assert_eq!(decide(&keys[..1], 7, &answer, Some(7)), Decision::Unknown { marks: vec![], unknown: 1 });
                answer.reverse();
            }
        }
    }

    #[test]
    fn shuffled_replies_keep_confirmation_order_and_do_not_fill_other_keys() {
        let keys = [k("b"), k("a"), k("c")];
        let mut answer = [(k("c"), Found::Absent), (k("other"), Found::Unknown), (k("a"), Found::Absent), (k("b"), Found::Absent)];
        let check = |a: &[(EntryKey, Found)]| decide(&keys, 1, a, Some(1));
        assert_eq!(check(&answer), Decision::Remove(keys.to_vec()));
        answer[2].1 = Found::Present;
        assert_eq!(check(&answer), Decision::AskAgain { marks: vec![(k("b"), false), (k("a"), true), (k("c"), false)] });
        answer[0].0 = k("b");
        assert_eq!(check(&answer), Decision::Unknown { marks: vec![(k("b"), false), (k("a"), true)], unknown: 1 });
        answer[0].1 = Found::of(Err(std::io::ErrorKind::PermissionDenied.into()));
        assert_eq!(check(&answer), Decision::Unknown { marks: vec![(k("a"), true)], unknown: 2 });
    }

    #[test]
    fn an_item_that_came_back_removes_nothing_and_asks_again() {
        let d = decide(&[k("a"), k("b")], 1, &[(k("a"), Found::Present), (k("b"), Found::Absent)], Some(1));
        assert_eq!(d, Decision::AskAgain { marks: vec![(k("a"), true), (k("b"), false)] });
    }

    #[test]
    fn a_moved_or_unreadable_revision_makes_the_answer_stale() {
        let both = [(k("a"), Found::Absent), (k("b"), Found::Absent)];
        assert_eq!(decide(&[k("a"), k("b")], 10, &both, Some(13)), Decision::Stale);
        assert_eq!(decide(&[k("a"), k("b")], 10, &both, None), Decision::Stale);
    }

    /// An unreadable parent (or any error) is not absence: nothing is removed and the count is said.
    #[test]
    fn an_answer_that_cannot_say_removes_nothing() {
        let d = decide(&[k("a"), k("b"), k("c")], 2, &[(k("a"), Found::Absent), (k("b"), Found::Unknown)], Some(2));
        assert_eq!(d, Decision::Unknown { marks: vec![(k("a"), false)], unknown: 2 }, "b unknown, c not answered");
        assert_eq!(Found::of(Ok(false)), Found::Absent);
        assert_eq!(Found::of(Ok(true)), Found::Present);
        assert_eq!(Found::of(Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied))), Found::Unknown);
    }

    #[test]
    fn a_check_changes_marks_only_when_one_differs() {
        let marked = |key: &EntryKey| if *key == k("a") { Some(true) } else if *key == k("b") { Some(false) } else { None };
        assert!(!marks_change(&[(k("a"), false), (k("b"), true)], marked), "a still missing, b still there");
        assert!(marks_change(&[(k("a"), true)], marked), "a came back");
        assert!(marks_change(&[(k("b"), false)], marked), "b went");
        assert!(marks_change(&[(k("gone"), false)], marked), "a key that is no user item counts");
        assert!(advances(true, false) && advances(false, true) && !advances(false, false));
    }

    // ------------------------------------------------------------------ the model: a world the tests can see into

    #[derive(Clone, Debug)]
    struct Item {
        on_disk: bool,
        marked: bool,
        pinned: bool,
        aliases: u32,
    }

    #[derive(Clone, Debug)]
    struct Worker {
        ticket: u64,
        keys: Vec<EntryKey>,
        /// The true revision when the check started.
        truth: u64,
        answered: Option<Vec<(EntryKey, Found)>>,
    }

    /// Which kind of step the schedule is in: the person's own, or anything else.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Step {
        Person,
        Other,
    }

    /// The world: user items with their files and marks, 01's revision as the app keeps it (through [`advances`] and
    /// [`marks_change`]) and the true revision the test keeps itself, the check's thread, and what was shown.
    struct Sim {
        items: BTreeMap<EntryKey, Item>,
        revision: u64,
        truth: u64,
        worker: Option<Worker>,
        inbox: VecDeque<Result<Answer, Lost>>,
        /// The row shown, with the true revision when it was shown.
        shown: Option<(Row, u64)>,
        /// The row the person clicked, as it was shown, for the click being handled.
        clicked: Option<(Row, u64)>,
        step: Step,
        said: Vec<Said>,
        removed: Vec<EntryKey>,
        /// Mutant 1: the revision is not advanced on a mark change.
        mutant_marks: bool,
    }

    impl Sim {
        fn new(keys: &[(&str, bool, bool)]) -> Sim {
            let items = keys.iter().map(|(n, on_disk, marked)| (k(n), Item { on_disk: *on_disk, marked: *marked, pinned: false, aliases: 0 })).collect();
            Sim {
                items,
                revision: 1,
                truth: 1,
                worker: None,
                inbox: VecDeque::new(),
                shown: None,
                clicked: None,
                step: Step::Other,
                said: Vec::new(),
                removed: Vec::new(),
                mutant_marks: false,
            }
        }

        /// One change that saves the user data.
        fn saved(&mut self) {
            self.truth += 1;
            if advances(true, false) {
                self.revision += 1;
            }
        }

        fn add(&mut self, key: EntryKey, on_disk: bool) {
            if let std::collections::btree_map::Entry::Vacant(v) = self.items.entry(key) {
                v.insert(Item { on_disk, marked: false, pinned: false, aliases: 0 });
                self.saved();
            }
        }

        fn drop_item(&mut self, key: &EntryKey) {
            if self.items.remove(key).is_some() {
                self.saved();
            }
        }

        fn edit(&mut self, key: &EntryKey, f: impl FnOnce(&mut Item)) {
            if let Some(i) = self.items.get_mut(key) {
                f(i);
                self.saved();
            }
        }

        /// 01's check (its own, or the page's): each mark from the file now, or as given.
        fn check(&mut self, list: Vec<(EntryKey, bool)>) {
            let changes = marks_change(&list, |key| self.items.get(key).map(|i| i.marked));
            let mut real = false;
            for (key, exists) in list {
                if let Some(i) = self.items.get_mut(&key) {
                    if i.marked == exists {
                        i.marked = !exists;
                        real = true;
                    }
                }
            }
            if real {
                self.truth += 1;
            }
            if advances(false, changes && !self.mutant_marks) {
                self.revision += 1;
            }
        }

        fn worker_answers(&mut self, unknown_at: Option<usize>) {
            if let Some(w) = &mut self.worker {
                if w.answered.is_none() {
                    let answer: Vec<(EntryKey, Found)> = w
                        .keys
                        .iter()
                        .enumerate()
                        .map(|(i, key)| {
                            let f = match self.items.get(key) {
                                _ if unknown_at == Some(i) => Found::Unknown,
                                Some(item) if item.on_disk => Found::Present,
                                _ => Found::Absent,
                            };
                            (key.clone(), f)
                        })
                        .collect();
                    w.answered = Some(answer.clone());
                    self.inbox.push_back(Ok((w.ticket, answer)));
                }
            }
        }

        fn worker_dies(&mut self) {
            if self.worker.as_ref().is_some_and(|w| w.answered.is_none()) {
                self.worker = None;
                self.inbox.push_back(Err(Lost));
            }
        }

        fn dispose(&mut self) {
            self.worker = None;
            self.inbox.clear();
            self.shown = None;
        }
    }

    impl World for Sim {
        fn live(&self) -> Live {
            Live { revision: Some(self.revision), items: self.items.iter().map(|(key, i)| (key.clone(), i.marked)).collect() }
        }

        /// Every removal is checked here, at its moment: a 移除 click removes the one key of the row the person
        /// clicked, at the true revision it was shown at; a check removes only keys of the row the person confirmed,
        /// each answered surely absent, at the true revision the check started at.
        fn remove(&mut self, keys: Vec<EntryKey>) {
            let single = matches!(&self.clicked, Some((Row::Remove { key, .. }, truth)) if keys == [key.clone()] && *truth == self.truth);
            let bulk = self.worker.as_ref().is_some_and(|w| {
                w.truth == self.truth
                    && keys == w.keys
                    && w.answered.as_ref().is_some_and(|a| keys.iter().all(|key| a.iter().any(|(x, f)| x == key && *f == Found::Absent)))
            });
            assert!(
                single || bulk,
                "removed {keys:?} without a confirmation that allows it: clicked {:?}, check {:?}, true revision {}",
                self.clicked,
                self.worker,
                self.truth
            );
            if single {
                self.clicked = None;
            } else {
                self.worker = None;
            }
            for key in keys {
                self.removed.push(key.clone());
                self.drop_item(&key);
            }
        }

        fn mark(&mut self, marks: Vec<(EntryKey, bool)>) {
            self.check(marks);
        }

        fn take_answer(&mut self) -> Option<Result<Answer, Lost>> {
            self.inbox.pop_front()
        }

        /// A check starts only from the 全部移除 row the person clicked, for its keys, at the true revision it was
        /// shown at; and only when no other check is pending.
        fn start(&mut self, ticket: u64, keys: &[EntryKey]) -> bool {
            assert!(
                matches!(&self.clicked, Some((Row::Broken { keys: seen, .. }, truth)) if seen == keys && *truth == self.truth),
                "a check of {keys:?} started without the row the person saw: clicked {:?}, true revision {}",
                self.clicked,
                self.truth
            );
            assert!(self.inbox.is_empty(), "a second check while an answer waits: {:?}", self.inbox);
            assert!(self.worker.as_ref().is_none_or(|w| w.answered.is_some()), "a second check while one is pending: {:?}", self.worker);
            self.worker = Some(Worker { ticket, keys: keys.to_vec(), truth: self.truth, answered: None });
            true
        }

        fn say(&mut self, line: Said) {
            self.said.push(line);
        }

        /// Only the person's own steps change an open row; anything else may open the 全部移除 row when none is open,
        /// or close a 移除 row whose item is gone.
        fn show(&mut self, row: Option<&Row>) {
            if self.step == Step::Other {
                match (&self.shown, row) {
                    (None, Some(Row::Broken { .. })) => {}
                    (Some((Row::Remove { key, .. }, _)), None) => assert!(!self.items.contains_key(key), "a 移除 row closed with its item there"),
                    (before, after) => panic!("an open row changed without the person: {before:?} to {after:?}"),
                }
            }
            self.shown = row.map(|r| (r.clone(), self.truth));
        }
    }

    /// Runs a person's step: what they clicked is the row shown.
    fn person(sim: &mut Sim, f: impl FnOnce(&mut Sim)) {
        sim.step = Step::Person;
        sim.clicked = sim.shown.clone();
        f(sim);
        sim.clicked = None;
        sim.step = Step::Other;
    }

    fn accept(flow: &mut Flow, sim: &mut Sim) {
        person(sim, |sim| flow.accept(sim));
    }

    // --------------------------------------------------------------------- the review's schedules, by name

    /// Review 3, first schedule: missing A confirmed; the thread finds A absent and its answer waits; A comes back and
    /// 01's newer check marks it present before the wake; the refresh that follows takes the answer. The revision
    /// moved with the mark, so the answer is stale: nothing is removed and the row asks again (for nothing: no item
    /// is failed now).
    #[test]
    fn the_stale_answer_taken_at_the_refresh_removes_nothing() {
        let mut sim = Sim::new(&[("a", false, true)]);
        let mut flow = Flow::default();
        person(&mut sim, |sim| flow.open_broken(sim));
        accept(&mut flow, &mut sim);
        assert!(flow.pending());
        sim.worker_answers(None);
        sim.items.get_mut(&k("a")).unwrap().on_disk = true;
        sim.check(vec![(k("a"), true)]);
        flow.refresh(&mut sim);
        assert!(sim.removed.is_empty(), "nothing removed: {:?}", sim.removed);
        assert!(!flow.pending());
        assert_eq!(sim.said.last(), Some(&Said::NoBroken));
    }

    /// Review 3, second schedule: while A's check is pending B goes missing and the person opens 移除 for C; A's
    /// answer (stale now) comes just before the click on 移除. The click acts on C's row as shown and removes C only;
    /// the answer removes nothing and the 全部移除 row that asks again is not accepted by that click. With the wake
    /// first, C's row stays open and the answer only says so.
    #[test]
    fn a_click_on_remove_never_accepts_a_bulk_row() {
        for wake_first in [false, true] {
            let mut sim = Sim::new(&[("a", false, true), ("b", true, false), ("c", true, false)]);
            let mut flow = Flow::default();
            person(&mut sim, |sim| flow.open_broken(sim));
            accept(&mut flow, &mut sim);
            sim.items.get_mut(&k("b")).unwrap().on_disk = false;
            sim.check(vec![(k("b"), false)]);
            person(&mut sim, |sim| flow.open_remove(sim, k("c"), "c".into()));
            sim.worker_answers(None);
            if wake_first {
                flow.refresh(&mut sim);
                assert_eq!(sim.said.last(), Some(&Said::ChangedDuringCheck));
                assert!(matches!(flow.row(), Some(Row::Remove { key, .. }) if *key == k("c")), "C's row stays: {:?}", flow.row());
            }
            accept(&mut flow, &mut sim);
            assert_eq!(sim.removed, [k("c")], "only C, whose row was clicked");
            if !wake_first {
                assert!(matches!(flow.row(), Some(Row::Broken { keys, .. }) if *keys == [k("a"), k("b")]), "asks again: {:?}", flow.row());
            }
            assert!(!flow.pending());
        }
    }

    /// The owner's regression schedule in the model: two missing, one comes back on disk before 全部移除 (01 has not
    /// seen it). The check finds it present: nothing removed, the mark taken, the row asks again for the other one;
    /// accepted again, that one goes.
    #[test]
    fn an_item_back_on_disk_is_kept_and_the_other_removed_after_asking_again() {
        let mut sim = Sim::new(&[("back", false, true), ("gone", false, true)]);
        let mut flow = Flow::default();
        person(&mut sim, |sim| flow.open_broken(sim));
        sim.items.get_mut(&k("back")).unwrap().on_disk = true;
        accept(&mut flow, &mut sim);
        sim.worker_answers(None);
        flow.refresh(&mut sim);
        assert!(sim.removed.is_empty());
        assert_eq!(sim.said.last(), Some(&Said::BrokenChanged));
        assert!(matches!(flow.row(), Some(Row::Broken { keys, .. }) if *keys == [k("gone")]), "{:?}", flow.row());
        accept(&mut flow, &mut sim);
        sim.worker_answers(None);
        flow.refresh(&mut sim);
        assert_eq!(sim.removed, [k("gone")]);
    }

    /// Review 4: 全部移除 for missing A is pending; the person opens 移除 for A; the answer removes A. The 移除 row
    /// closes in that same step, so no row keeps asking for an item that is gone on an idle page.
    #[test]
    fn a_remove_row_for_an_item_the_check_removed_closes() {
        let mut sim = Sim::new(&[("a", false, true)]);
        let mut flow = Flow::default();
        person(&mut sim, |sim| flow.open_broken(sim));
        accept(&mut flow, &mut sim);
        person(&mut sim, |sim| flow.open_remove(sim, k("a"), "a".into()));
        assert!(matches!(flow.row(), Some(Row::Remove { .. })));
        sim.worker_answers(None);
        flow.refresh(&mut sim);
        assert_eq!(sim.removed, [k("a")]);
        assert_eq!(flow.row(), None, "the dead 移除 row closed");
        assert_eq!(sim.shown, None);
    }

    #[test]
    fn a_second_bulk_click_while_pending_is_refused_and_a_lost_check_ends() {
        let mut sim = Sim::new(&[("a", false, true)]);
        let mut flow = Flow::default();
        person(&mut sim, |sim| flow.open_broken(sim));
        accept(&mut flow, &mut sim);
        person(&mut sim, |sim| flow.open_broken(sim));
        assert_eq!(sim.said.last(), Some(&Said::CheckPending));
        assert_eq!(flow.row(), None, "no second row");
        sim.worker_dies();
        flow.refresh(&mut sim);
        assert!(!flow.pending(), "the check ended");
        assert_eq!(sim.said.last(), Some(&Said::CheckLost));
        flow.refresh(&mut sim);
        assert_eq!(sim.said.last(), Some(&Said::CheckLost), "an empty wake changes nothing");
    }

    #[test]
    fn an_error_for_one_item_removes_nothing() {
        let mut sim = Sim::new(&[("a", false, true), ("b", false, true)]);
        let mut flow = Flow::default();
        person(&mut sim, |sim| flow.open_broken(sim));
        accept(&mut flow, &mut sim);
        sim.worker_answers(Some(1));
        flow.refresh(&mut sim);
        assert!(sim.removed.is_empty());
        assert_eq!(sim.said.last(), Some(&Said::Unknown(1)));
        assert_eq!(flow.row(), None);
    }

    // --------------------------------------------------------------------------------- random schedules

    /// A small generator, so a failing schedule is found again from its seed.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }

        fn below(&mut self, n: usize) -> usize {
            (self.next() % n as u64) as usize
        }
    }

    const NAMES: [&str; 4] = ["a", "b", "c", "d"];

    /// One random step over: the person's steps (移除, 移除全部失效项, 取消 or another click, a click on the row), the
    /// thread's answer (each key absent, present or an error) or its death, every kind of change (add, remove, the same
    /// path again, pin, unpin, alias add, rename, remove), a file coming or going, 01's check, a refresh, a dispose.
    fn step(rng: &mut Rng, flow: &mut Flow, sim: &mut Sim) -> String {
        let key = k(NAMES[rng.below(NAMES.len())]);
        match rng.below(17) {
            0 => {
                person(sim, |sim| flow.open_remove(sim, key.clone(), "x".into()));
                format!("open 移除 {key:?}")
            }
            1 | 2 => {
                person(sim, |sim| flow.open_broken(sim));
                "open 移除全部失效项".into()
            }
            3 => {
                person(sim, |sim| flow.close(sim));
                "close".into()
            }
            4..=6 => {
                if sim.shown.is_some() {
                    accept(flow, sim);
                }
                "accept".into()
            }
            7 => {
                let unknown = (rng.below(5) == 0).then(|| rng.below(NAMES.len()));
                sim.worker_answers(unknown);
                format!("the thread answers (error at {unknown:?})")
            }
            8 => {
                if rng.below(4) == 0 {
                    sim.worker_dies();
                }
                "the thread may die".into()
            }
            9 => {
                let on_disk = rng.below(2) == 0;
                sim.add(key.clone(), on_disk);
                format!("add {key:?} (on disk {on_disk})")
            }
            10 => {
                sim.drop_item(&key);
                format!("remove {key:?} elsewhere")
            }
            11 => {
                let what = rng.below(5);
                sim.edit(&key, |i| match what {
                    0 => i.pinned = true,
                    1 => i.pinned = false,
                    2 => i.aliases += 1,
                    3 => i.aliases = i.aliases.max(1),
                    _ => i.aliases = i.aliases.saturating_sub(1),
                });
                format!("pin, unpin or alias edit {what} on {key:?}")
            }
            12 => {
                if let Some(i) = sim.items.get_mut(&key) {
                    i.on_disk = !i.on_disk;
                }
                format!("file of {key:?} comes or goes")
            }
            13 => {
                let list: Vec<(EntryKey, bool)> = sim.items.iter().filter(|_| rng.below(2) == 0).map(|(x, i)| (x.clone(), i.on_disk)).collect();
                sim.check(list);
                "01's check".into()
            }
            14 | 15 => {
                flow.refresh(sim);
                "refresh or wake".into()
            }
            _ => {
                if rng.below(4) == 0 {
                    flow.dispose();
                    sim.dispose();
                    "dispose".into()
                } else {
                    flow.refresh(sim);
                    "refresh".into()
                }
            }
        }
    }

    /// Runs `runs` random schedules of `len` steps each; the world asserts at every removal, every start and every
    /// row change; after each step, at most one check is pending and the flow's row is the one shown. The first
    /// failure, with its seed and its steps, or `None`.
    fn random_schedules(runs: u64, len: usize, mutant_marks: bool) -> Option<String> {
        for seed in 1..=runs {
            let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
            let mut sim = Sim::new(&[("a", false, true), ("b", false, true), ("c", true, false)]);
            sim.mutant_marks = mutant_marks;
            let mut flow = Flow::default();
            let mut log = Vec::new();
            for _ in 0..len {
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let s = step(&mut rng, &mut flow, &mut sim);
                    assert_eq!(flow.row(), sim.shown.as_ref().map(|(r, _)| r), "the row shown is the flow's");
                    // After any step of the flow, no 移除 row asks for an item that is gone.
                    if ["open", "close", "accept", "refresh", "dispose"].iter().any(|w| s.starts_with(w)) {
                        if let Some(Row::Remove { key, .. }) = flow.row() {
                            assert!(sim.items.contains_key(key), "a 移除 row left open for {key:?}, which is gone");
                        }
                    }
                    assert!(!flow.pending() || sim.worker.is_some() || !sim.inbox.is_empty(), "a pending check with no thread and no answer");
                    s
                }));
                match r {
                    Ok(s) => log.push(s),
                    Err(e) => {
                        let msg = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
                        return Some(format!("seed {seed}: {msg}\nafter {log:#?}"));
                    }
                }
            }
        }
        None
    }

    #[test]
    fn random_schedules_never_remove_without_a_confirmation_that_allows_it() {
        if let Some(failure) = random_schedules(3000, 80, false) {
            panic!("{failure}");
        }
    }

    /// Mutant 1 by hand, kept as a test: with the revision not advanced on a mark change, the random schedules find a
    /// removal that no confirmation allows.
    #[test]
    fn a_revision_not_advanced_on_a_mark_change_is_caught() {
        let failure = random_schedules(3000, 80, true).expect("the schedules must catch the mutant");
        assert!(failure.contains("without a confirmation that allows it"), "{failure}");
    }

    // ------------------------------------------------------------- the revision rule against 01's own session

    /// The user items, their 已失效 marks, and everything that belongs to them, as 01's session holds them.
    fn held(s: &ft_launcher_core::session::Session) -> (ft_launcher_core::user::UserData, Vec<(EntryKey, Option<bool>)>) {
        let user = s.user().clone();
        let marks = user.user_items.iter().map(|u| EntryKey::for_user_item(&u.path)).map(|key| (key.clone(), s.entries().get(&key).map(|i| i.entry.broken))).collect();
        (user, marks)
    }

    /// No step of 01's session changes the user items or what belongs to them without advancing the revision as the app
    /// advances it: a random schedule over every command, the input window's menu, launches and their outcome, 01's
    /// checks, catalog replacements, shows and hides; after each step, if the user data or a mark changed, the step
    /// saved the user data or was a check that [`marks_change`] says changes a mark.
    #[test]
    fn no_session_step_changes_the_user_items_without_advancing_the_revision() {
        use ft_launcher_core::catalog::CatalogSnapshot;
        use ft_launcher_core::placement::{Dpi, MonitorInfo, PlaceInput, RectPx};
        use ft_launcher_core::session::{Command, Effect, Event, Key, LaunchOutcome, MenuItem, Session};
        use ft_launcher_core::settings::Settings;
        use ft_launcher_core::user::UserData;
        use std::sync::Arc;

        const AT: PlaceInput = PlaceInput { pointer_monitor: 0, foreground_monitor: 0 };
        let b = RectPx { left: 0, top: 0, right: 1920, bottom: 1080 };
        let monitors = vec![MonitorInfo { primary: true, bounds: b, work: RectPx { bottom: 1032, ..b }, dpi: Dpi(96) }];
        let paths = [r"C:\Data\a.txt", r"C:\Data\b.txt", r"C:\Data\c"];
        let aliases = ["za", "zb", "ＺＡ"];
        for seed in 1..=300u64 {
            let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
            let mut s = Session::new(Settings::default(), UserData::default(), monitors.clone());
            let mut tickets: Vec<u64> = Vec::new();
            let mut now = 1_000;
            for n in 0..120 {
                now += 50;
                let path = paths[rng.below(paths.len())];
                let key = EntryKey::for_user_item(path);
                let alias = aliases[rng.below(aliases.len())].to_string();
                let event = match rng.below(20) {
                    0 => Event::Command(Command::AddUserItem { path: path.into(), is_dir: path.ends_with('c') }),
                    1 => Event::Command(Command::RemoveUserItem(key)),
                    2 => Event::Command(Command::SetAliases(key, vec![alias.clone(), "zz".into()])),
                    3 => Event::Command(Command::AddAlias { key, alias }),
                    4 => Event::Command(Command::RemoveAlias { key, alias }),
                    5 => Event::Command(Command::RenameAlias { key, old: alias, new: "zr".into() }),
                    6 => Event::Command(Command::Pin(key)),
                    7 => Event::Command(Command::Unpin(key)),
                    8 => Event::Command(Command::MovePinned { key, to: rng.below(3) }),
                    9 => Event::Command(Command::RemoveRecent(key)),
                    10 => Event::Command(Command::ClearHistory),
                    11 => {
                        let picks: Vec<(usize, bool)> = (0..paths.len()).map(|_| (rng.below(2), rng.below(2) == 0)).collect();
                        Event::UserItemsChecked(paths.iter().zip(picks).filter(|(_, (take, _))| *take == 0).map(|(p, (_, exists))| (EntryKey::for_user_item(p), exists)).collect())
                    }
                    12 => Event::CatalogReady(Arc::new(CatalogSnapshot::default())),
                    13 => Event::Hotkey { focused: false, at: AT },
                    14 => Event::TextChanged(["a", "b", "txt", "za", ""][rng.below(5)].to_string()),
                    15 => Event::Key { key: [Key::Enter, Key::Down, Key::Escape][rng.below(3)], composing: false },
                    16 => Event::RowMenu(rng.below(3)),
                    17 => {
                        let item = [MenuItem::Pin, MenuItem::Unpin, MenuItem::RemoveFromRecents, MenuItem::RemoveUserItem, MenuItem::RemoveAlias("za".into())][rng.below(5)].clone();
                        Event::MenuChosen { key, item }
                    }
                    18 => match tickets.pop() {
                        Some(ticket) => Event::LaunchFinished { ticket, outcome: LaunchOutcome::Started },
                        None => Event::Deactivated,
                    },
                    _ => Event::Deactivated,
                };
                let before = held(&s);
                let changes = match &event {
                    Event::UserItemsChecked(list) => marks_change(list, |k| s.entries().get(k).map(|i| i.entry.broken)),
                    _ => false,
                };
                let shown = format!("{event:?}");
                let effects = s.handle(now, event);
                for e in &effects {
                    if let Effect::Launch { ticket, .. } = e {
                        tickets.push(*ticket);
                    }
                }
                let saves = effects.iter().any(|e| matches!(e, Effect::SaveUserData));
                if held(&s) != before {
                    assert!(advances(saves, changes), "seed {seed}, step {n}: {shown} changed the user items without advancing the revision");
                }
            }
        }
    }
}
