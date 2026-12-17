//! The model of the two records: an engine of items with identities and ages, the settings store with refusals,
//! staleness and saves accepted then written, lost or superseded, the record on disk with failed writes, deletion,
//! damage and reads that fail for one start, engine refusals, restarts with copies before the first reconcile, and
//! the person's answers. The properties are checked as it goes.

use std::collections::VecDeque;

use super::*;

/// What arrives while a question is open.
type During = Box<dyn FnOnce(&mut Fake)>;

fn days(d: u32) -> ClipSettings {
    ClipSettings { retention_days: d, ..ClipSettings::default() }
}

fn items_max(n: u32) -> ClipSettings {
    ClipSettings { max_items: n, ..ClipSettings::default() }
}

fn lim(s: &ClipSettings) -> Limits {
    Limits::of(s)
}

fn set_days(d: u32) -> impl Fn(&ClipSettings) -> ClipSettings {
    move |s| ClipSettings { retention_days: d, ..*s }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Item {
    id: u64,
    age: u32,
}

struct Fake {
    /// Newest first.
    items: Vec<Item>,
    next_id: u64,
    engine: Option<ClipSettings>,
    /// The settings the store accepted (what the app runs), under `generation`.
    stored: ClipSettings,
    generation: u64,
    /// `clipboard.json` as written on disk; a restart reads it.
    asked_disk: ClipSettings,
    /// Saves are accepted at once and written later (`flush`), so they can be lost or superseded.
    lazy: bool,
    pending: Option<ClipSettings>,
    /// The record's file.
    disk: Option<String>,
    /// The next start cannot read the record; its bytes stay and are readable again after that start.
    read_hidden: bool,
    /// Whether the history store is there.
    store_exists: bool,
    mem: Record,
    answers: VecDeque<bool>,
    asked: Vec<usize>,
    told: Vec<usize>,
    during: Option<During>,
    /// The next saves, in order: `None` as normal, stale (another value accepted first) or refused.
    saves_planned: VecDeque<Option<Saved>>,
    /// Every write of the record fails while set; S1 then removes the file.
    record_fault: bool,
    /// The removal after a failed write fails too while set: the older file stays.
    remove_fault: bool,
    /// The fake's own fault history: the last write of the record failed and so did its removal, so the file holds an
    /// older record; cleared by a later write or removal that succeeds.
    stuck: bool,
    /// The app is stopped: offline edits of `clipboard.json` and of the record happen now, before the next start.
    stopped: bool,
    refuse: bool,
    saves: Vec<ClipSettings>,
    /// Inside a change: outside edits are taken in but not reconciled (the app defers them to the change's end).
    in_change: bool,
    outside_in_change: bool,
    /// What each save in the change under way returned.
    save_results: Vec<Saved>,
    /// Counts the person confirmed in the change under way.
    confirmed: Vec<usize>,
    /// Items removed by a lowering during the change under way.
    removed_by_lowering: usize,
    /// Faults that happened during the change under way: failed record writes, engine refusals, copies.
    failed_writes: usize,
    engine_refusals: usize,
    copies_in_change: usize,
    last_running: Option<Limits>,
    /// Engine starts in the excluded class (see [`Fake::excluded_now`]), and how many of them started lower.
    excluded: usize,
    excluded_lower: usize,
    violations: Vec<String>,
}

impl Fake {
    /// A run whose record says the engine ran on the stored limits, engine attached; items of these ages.
    fn new(ages: &[u32], stored: ClipSettings) -> Fake {
        let mem = Record { applied: lim(&stored), told: None };
        let mut f = Fake {
            items: Vec::new(),
            next_id: 1,
            engine: Some(stored),
            stored,
            generation: 1,
            asked_disk: stored,
            lazy: false,
            pending: None,
            disk: Some(encode(mem)),
            read_hidden: false,
            store_exists: true,
            mem,
            answers: VecDeque::new(),
            asked: Vec::new(),
            told: Vec::new(),
            during: None,
            saves_planned: VecDeque::new(),
            record_fault: false,
            remove_fault: false,
            stuck: false,
            stopped: false,
            refuse: false,
            saves: Vec::new(),
            in_change: false,
            outside_in_change: false,
            save_results: Vec::new(),
            confirmed: Vec::new(),
            removed_by_lowering: 0,
            failed_writes: 0,
            engine_refusals: 0,
            copies_in_change: 0,
            last_running: Some(lim(&stored)),
            excluded: 0,
            excluded_lower: 0,
            violations: Vec::new(),
        };
        f.set_ages(ages);
        f
    }

    /// A first run: no history store, no record, no engine yet.
    fn first_run(stored: ClipSettings) -> Fake {
        let mut f = Fake::new(&[], stored);
        f.engine = None;
        f.disk = None;
        f.store_exists = false;
        f.last_running = None;
        f
    }

    fn set_ages(&mut self, ages: &[u32]) {
        self.items = ages.iter().map(|a| Item { id: 0, age: *a }).collect();
        for i in 0..self.items.len() {
            self.items[i].id = self.next_id;
            self.next_id += 1;
        }
    }

    fn ages(&self) -> Vec<u32> {
        self.items.iter().map(|i| i.age).collect()
    }

    fn ids(&self) -> Vec<u64> {
        self.items.iter().map(|i| i.id).collect()
    }

    fn n(&self) -> usize {
        self.items.len()
    }

    /// A copy taken now: a new item, then 02's expiry under what the engine runs on.
    fn copy(&mut self) {
        let id = self.next_id;
        self.next_id += 1;
        self.items.insert(0, Item { id, age: 0 });
        self.store_exists = true;
        if self.in_change {
            self.copies_in_change += 1;
        }
        self.expire();
    }

    fn removals(&self, s: &ClipSettings) -> usize {
        self.items.iter().enumerate().filter(|(i, it)| it.age > s.retention_days || *i >= s.max_items as usize).count()
    }

    fn keep(&mut self, s: &ClipSettings) {
        let keep: Vec<Item> = self.items.iter().enumerate().filter(|(i, it)| it.age <= s.retention_days && *i < s.max_items as usize).map(|(_, it)| *it).collect();
        self.items = keep;
    }

    /// 02's ordinary expiry at an engine turn, under the limits it runs on.
    fn expire(&mut self) {
        if let Some(r) = self.engine {
            self.keep(&r);
        }
    }

    fn disk_applied(&self) -> Limits {
        decode(self.disk.as_deref()).map_or(Limits::MAX, |r| r.applied)
    }

    fn applied(&self) -> Limits {
        self.engine.map_or(self.mem.applied, |r| lim(&r))
    }

    fn is_held(&self) -> bool {
        held(&self.stored, self.applied())
    }

    /// An outside edit of `clipboard.json`, accepted (a pending save is superseded), then reconciled (deferred inside
    /// a change, as the app defers it).
    fn outside(&mut self, s: ClipSettings) -> Arrival {
        self.stored = s;
        self.asked_disk = s;
        self.pending = None;
        self.generation += 1;
        if self.in_change {
            self.outside_in_change = true;
            return Arrival::NoEngine;
        }
        reconcile(self, s, false)
    }

    /// The settings writer gets to the pending save: written, or failed (the value stays accepted in memory only).
    fn flush(&mut self, written: bool) {
        if let Some(s) = self.pending.take() {
            if written {
                self.asked_disk = s;
            }
        }
    }

    fn refresh(&mut self) -> Arrival {
        let s = self.stored;
        reconcile(self, s, false)
    }

    fn change(&mut self, base: ClipSettings, edit: impl Fn(&ClipSettings) -> ClipSettings, tidy: bool, agreed: Option<usize>) -> Outcome {
        self.in_change = true;
        self.outside_in_change = false;
        self.removed_by_lowering = 0;
        self.failed_writes = 0;
        self.engine_refusals = 0;
        self.copies_in_change = 0;
        self.save_results.clear();
        self.confirmed = agreed.into_iter().collect();
        let out = change(self, base, edit, tidy, agreed);
        self.in_change = false;
        self.confirmed.clear();
        out
    }

    /// The app stops: the engine and any pending save go. What the engine last ran on stays known to the test
    /// (`last_running`), so offline changes after the stop cannot move the comparison.
    fn stop(&mut self) {
        self.engine = None;
        self.pending = None;
        self.stopped = true;
    }

    /// Whether a start now is in the excluded class of the fault model (S1): from the fake's own fault history, the
    /// record file could be neither written nor removed (the last write failed and so did its removal, with nothing
    /// that succeeded since), and the record it holds is readable at this start and lower than the limits the engine
    /// last ran on.
    fn excluded_now(&self) -> bool {
        let lower = !self.read_hidden && decode(self.disk.as_deref()).is_some_and(|r| self.last_running.is_some_and(|l| !r.applied.at_least(l)));
        self.stuck && lower
    }

    /// A start from what is on disk: the stored settings are the file's, the record as read (a hidden read is unknown,
    /// once), [`start`] with the record written first when it differs; then, if the engine starts, its first turn,
    /// `copies` taken before the windows attach, and with `attach` the attachment's reconcile. An engine that does not
    /// start leaves the app stopped, with no store made.
    fn boot(&mut self, copies: usize, attach: bool, engine_starts: bool) -> Option<Arrival> {
        if !self.stopped {
            self.stop();
        }
        // Read before the prewrite below changes the file; counted only once the engine starts (review 5).
        let excluded = self.excluded_now();
        // What the limits the engine last ran on keep at the items' ages now (time may have passed while stopped).
        let kept = self.kept_under(self.last_running);
        self.stored = self.asked_disk;
        self.generation += 1;
        let read = if std::mem::take(&mut self.read_hidden) { None } else { decode(self.disk.as_deref()) };
        let (s, r) = start(self.stored, read, self.store_exists);
        self.mem = r;
        if read != Some(r) {
            let _ = self.store_record(r);
        }
        if !engine_starts {
            return None;
        }
        if excluded {
            self.excluded += 1;
        }
        self.stopped = false;
        if let Some(last) = self.last_running {
            if !lim(&s).at_least(last) {
                if excluded {
                    self.excluded_lower += 1;
                } else {
                    self.violations.push(format!("S1: started on {:?} after running on {last:?}", lim(&s)));
                }
            }
        }
        self.engine = Some(s);
        self.store_exists = true;
        self.last_running = Some(lim(&s));
        self.expire();
        for _ in 0..copies {
            self.copy();
        }
        let out = attach.then(|| self.refresh());
        let ids = self.ids();
        if !excluded && copies == 0 && !kept.iter().all(|k| ids.contains(k)) {
            self.violations.push(format!("S1: the start removed items kept under the last limits: {kept:?} -> {ids:?}"));
        }
        out
    }

    /// A stop, then a start with `copies` before the windows attach and the attachment's reconcile.
    fn restart_with(&mut self, copies: usize) -> Arrival {
        self.boot(copies, true, true).expect("attached")
    }

    fn restart(&mut self) -> Arrival {
        self.restart_with(0)
    }

    /// The items that limits `l` keep now (all of them for `None`).
    fn kept_under(&self, l: Option<Limits>) -> Vec<u64> {
        let Some(l) = l else { return self.ids() };
        let s = l.on(ClipSettings::default());
        self.items.iter().enumerate().filter(|(i, it)| it.age <= s.retention_days && *i < s.max_items as usize).map(|(_, it)| it.id).collect()
    }

    /// T3 after a reconcile with no fault in the way.
    fn check_reconciled(&mut self, what: &str) {
        let Some(r) = self.engine else { return };
        let s = self.stored;
        let mut bad = Vec::new();
        if self.mem.applied != lim(&r) || self.disk != Some(encode(self.mem)) {
            bad.push("the record does not follow the engine");
        }
        let is_held = held(&s, lim(&r));
        if is_held != self.mem.told.is_some() {
            bad.push("told does not follow the hold");
        }
        if is_held && self.removals(&s) == 0 {
            bad.push("held with nothing to remove");
        }
        if !is_held && r != s {
            bad.push("not held and not running the stored settings");
        }
        for b in bad {
            self.violations.push(format!("{what}: T3: {b}"));
        }
    }
}

impl Host for Fake {
    fn latest(&mut self) -> Option<(ClipSettings, u64)> {
        Some((self.stored, self.generation))
    }
    fn running(&mut self) -> Option<ClipSettings> {
        self.engine
    }
    fn count(&mut self, s: ClipSettings) -> Option<usize> {
        self.engine?;
        self.expire();
        Some(self.removals(&s))
    }
    fn ask(&mut self, n: usize) -> bool {
        self.asked.push(n);
        if let Some(f) = self.during.take() {
            f(self);
        }
        let yes = self.answers.pop_front().unwrap_or_else(|| panic!("an unexpected question naming {n}"));
        if yes {
            self.confirmed.push(n);
        }
        yes
    }
    fn apply_if(&mut self, s: ClipSettings, agreed: usize) -> Option<Result<(), usize>> {
        let running = self.engine?;
        if self.refuse {
            if self.in_change {
                self.engine_refusals += 1;
            }
            return None;
        }
        self.expire();
        let n = self.removals(&s);
        if n != 0 && n != agreed {
            return Some(Err(n));
        }
        if !lim(&s).at_least(lim(&running)) {
            // T4 restated: a lowering reaches the engine only for limits the store accepted, and removes only a
            // confirmed count or none.
            if lim(&self.stored) != lim(&s) {
                self.violations.push(format!("T4: lowered to {:?} while {:?} is accepted", lim(&s), lim(&self.stored)));
            }
            if n > 0 && !self.confirmed.contains(&n) {
                self.violations.push(format!("T4: removed {n} unconfirmed"));
            }
            if self.in_change {
                self.removed_by_lowering += n;
            }
        }
        self.keep(&s);
        self.engine = Some(s);
        self.last_running = Some(lim(&s));
        Some(Ok(()))
    }
    fn save(&mut self, s: ClipSettings, generation: u64) -> Saved {
        let r = match self.saves_planned.pop_front().flatten() {
            Some(Saved::Stale) => {
                // Another value was accepted first.
                self.outside(days(500));
                Saved::Stale
            }
            Some(r) => r,
            None if generation != self.generation => Saved::Stale,
            None => {
                self.saves.push(s);
                self.stored = s;
                self.generation += 1;
                if self.lazy {
                    self.pending = Some(s);
                } else {
                    // A completed save supersedes an older pending one (the writer's queue is per file).
                    self.pending = None;
                    self.asked_disk = s;
                }
                Saved::Done
            }
        };
        self.save_results.push(r);
        r
    }
    fn record(&self) -> Record {
        self.mem
    }
    fn written(&self) -> bool {
        self.disk.as_deref() == Some(encode(self.mem).as_str())
    }
    fn store_record(&mut self, r: Record) -> bool {
        self.mem = r;
        if !self.record_fault {
            self.disk = Some(encode(r));
            self.stuck = false;
            return true;
        }
        if self.in_change {
            self.failed_writes += 1;
        }
        // S1: a failed write removes the record; absent is the safe state.
        if self.remove_fault {
            self.stuck = true;
        } else {
            self.disk = None;
            self.stuck = false;
        }
        false
    }
    fn tell(&mut self, n: usize) {
        self.told.push(n);
    }
}

const AGES: [u32; 5] = [400, 400, 400, 400, 400];

fn assert_clean(f: &Fake) {
    assert!(f.violations.is_empty(), "{:#?}", f.violations);
}

#[test]
fn the_record_round_trips_and_anything_else_is_unknown() {
    let r = Record { applied: Limits { max_items: 100, retention_days: 3650, image_total: 1 << 30 }, told: Some(lim(&days(90))) };
    assert_eq!(decode(Some(&encode(r))), Some(r));
    assert_eq!(decode(None), None, "missing");
    assert_eq!(decode(Some("{not json")), None, "damaged");
    assert_eq!(decode(Some(r#"{"v":1,"held":{"max_items":5,"retention_days":5,"image_total":5}}"#)), None, "the earlier format");
    assert_eq!(decode(Some(r#"{"v":2,"applied":{"max_items":0,"retention_days":5,"image_total":5},"told":null}"#)), None, "out of range");
}

#[test]
fn the_start_is_the_higher_of_asked_and_applied() {
    let low = ClipSettings { max_items: 10, retention_days: 1, ..ClipSettings::default() };
    // Unknown with a history: the maxima.
    assert_eq!(start(low, None, true).0, Limits::MAX.on(low));
    // Unknown with no history store (a first run): asked.
    assert_eq!(start(low, None, false), (low, Record { applied: lim(&low), told: None }));
    // No history store and a record that survived (S2): still asked, nothing told.
    let left = Record { applied: Limits::MAX, told: Some(lim(&low)) };
    assert_eq!(start(low, Some(left), false), (low, Record { applied: lim(&low), told: None }));
    // Known: each bound at the higher of the two.
    let r = Record { applied: Limits { max_items: 3, retention_days: 400, image_total: lim(&low).image_total }, told: None };
    let (s, w) = start(low, Some(r), true);
    assert_eq!((s.max_items, s.retention_days), (10, 400));
    assert_eq!(w.applied, lim(&s), "the record to write first follows the start");
}

#[test]
fn t5_a_verified_unchanged_start_expires_as_02_did() {
    let mut f = Fake::new(&[1, 2, 500], days(400));
    f.engine = None;
    assert_eq!(f.restart(), Arrival::Applied);
    assert_eq!(f.ages(), [1, 2], "ordinary expiry at the first turn");
    assert!(f.asked.is_empty() && f.told.is_empty());
    assert_clean(&f);
}

#[test]
fn an_offline_lowering_of_clipboard_json_is_held_at_the_restart() {
    // A, first scenario: five items at 400 days under 1000; quit; clipboard.json edited to 90; start.
    let mut f = Fake::new(&AGES, days(1000));
    f.engine = None;
    f.asked_disk = days(90);
    assert_eq!(f.restart(), Arrival::Held(5));
    assert_eq!(f.n(), 5, "nothing removed at the first turn");
    assert_eq!(f.told, [5], "the person is told");
    assert_eq!(f.engine.map(|r| r.retention_days), Some(1000));
    assert_eq!(f.restart(), Arrival::Held(5));
    assert_eq!(f.told, [5], "a second restart does not tell again");
    f.check_reconciled("offline");
    assert_clean(&f);
}

#[test]
fn the_record_deleted_by_hand_after_a_cancel_starts_on_the_maxima() {
    let mut f = Fake::new(&AGES, days(1000));
    f.answers = vec![false].into();
    assert_eq!(f.change(days(1000), set_days(90), false, None), Outcome::Cancelled);
    f.disk = None;
    f.asked_disk = days(90);
    assert_eq!(f.restart(), Arrival::Held(5));
    assert_eq!(f.n(), 5);
    assert_eq!(f.engine.map(|r| lim(&r)), Some(Limits::MAX), "held at the maxima");
    assert_clean(&f);
}

#[test]
fn a_damaged_or_unknown_record_never_lowers_the_limits() {
    for text in [None, Some("{damaged".to_string()), Some(r#"{"v":1,"held":{"max_items":5,"retention_days":5,"image_total":5}}"#.to_string())] {
        let mut f = Fake::new(&AGES, days(1000));
        f.engine = None;
        f.disk = text.clone();
        f.asked_disk = days(90);
        assert_eq!(f.restart(), Arrival::Held(5), "{text:?}");
        assert_eq!(f.n(), 5);
        assert_clean(&f);
    }
}

#[test]
fn r2_a_first_run_starts_on_asked_and_copies_before_the_first_reconcile_make_no_hold() {
    // G1 2: no history store, no record, 最大条数 1; two copies before the windows attach.
    let mut f = Fake::first_run(items_max(1));
    assert_eq!(f.restart_with(2), Arrival::Applied);
    assert_eq!(f.n(), 1, "kept under the asked limit");
    assert!(!f.is_held() && f.told.is_empty());
    assert_eq!(decode(f.disk.as_deref()), Some(Record { applied: lim(&items_max(1)), told: None }), "the record written with asked");
    assert_clean(&f);
}

#[test]
fn r1_a_stale_lower_record_that_comes_back_starts_on_asked() {
    // G1 1: applied 3, three items; 10 asked offline; the record unreadable and impossible to replace at the next
    // start; a fourth copy; quit; the record (3) readable again. All four items survive.
    let mut f = Fake::new(&[1, 1, 1], items_max(3));
    f.engine = None;
    f.asked_disk = items_max(10);
    f.read_hidden = true;
    f.record_fault = true;
    assert_eq!(f.restart(), Arrival::Applied, "unknown with a history: the maxima, then 10 with nothing to remove");
    assert_eq!(f.engine.map(|r| r.max_items), Some(10));
    assert_eq!(f.disk, None, "S1: the failed write removed the old record");
    f.copy();
    assert_eq!(f.n(), 4);
    let four = f.ids();
    f.record_fault = false;
    assert_eq!(f.restart(), Arrival::Applied);
    assert_eq!(f.ids(), four, "all four items survive");
    assert_eq!(f.engine.map(|r| r.max_items), Some(10), "no record: the maxima, then asked with nothing to remove");
    assert_eq!(f.excluded, 0);
    assert_clean(&f);
}

#[test]
fn s1_a_failed_prewrite_a_stop_before_the_retry_and_asked_back_offline_asks_before_anything_goes() {
    // G1 1 of review 4: record 3 and three items; asked 10 offline; the prewrite fails; a fourth copy before the
    // windows attach; stop before the first retry; asked back to 3 offline; start.
    let mut f = Fake::new(&[1, 1, 1], items_max(3));
    f.stop();
    f.asked_disk = items_max(10);
    f.record_fault = true;
    f.boot(1, false, true);
    assert_eq!(f.disk, None, "the failed prewrite removed the record");
    assert_eq!(f.n(), 4);
    let four = f.ids();
    f.stop();
    f.record_fault = false;
    f.asked_disk = items_max(3);
    assert_eq!(f.restart(), Arrival::Held(1), "no record: the maxima, and the fourth item is held");
    assert_eq!(f.ids(), four, "all four items survive");
    assert_eq!(f.told, [1], "the person is told");
    assert_eq!(f.excluded, 0);
    assert_clean(&f);
}

#[test]
fn s1_the_excluded_class_is_a_record_that_can_be_neither_written_nor_removed() {
    // The same sequence with the removal failing too: the file keeps 3 while the engine runs on 10, and it is
    // readable at the next start. The model counts it so the class is not empty.
    let mut f = Fake::new(&[1, 1, 1], items_max(3));
    f.stop();
    f.asked_disk = items_max(10);
    f.record_fault = true;
    f.remove_fault = true;
    f.boot(1, false, true);
    assert_eq!(f.disk_applied().max_items, 3, "neither written nor removed");
    f.stop();
    f.record_fault = false;
    f.remove_fault = false;
    f.asked_disk = items_max(3);
    assert!(f.excluded_now(), "in the excluded class");
    f.restart();
    assert_eq!((f.excluded, f.excluded_lower), (1, 1));
    assert_eq!(f.n(), 3, "the named limit: one item went unasked");
}

#[test]
fn s2_a_record_without_a_store_is_a_first_run() {
    // G1 2 of review 4: a run wrote the record (10, told) and stopped before the store was made; asked 1 offline; two
    // copies before the windows attach.
    let mut f = Fake::first_run(items_max(10));
    f.disk = Some(encode(Record { applied: lim(&items_max(10)), told: Some(lim(&items_max(5))) }));
    f.asked_disk = items_max(1);
    assert_eq!(f.restart_with(2), Arrival::Applied);
    assert_eq!(f.n(), 1);
    assert!(!f.is_held() && f.told.is_empty(), "no hold");
    assert_eq!(decode(f.disk.as_deref()), Some(Record { applied: lim(&items_max(1)), told: None }), "asked, told cleared");
    // An engine that does not start makes no store: the next start is still a first run.
    let mut g = Fake::first_run(items_max(10));
    assert_eq!(g.boot(0, true, false), None);
    assert!(!g.store_exists && g.disk.is_some(), "the record written, no store");
    g.asked_disk = items_max(1);
    assert_eq!(g.restart_with(2), Arrival::Applied);
    assert!(!g.is_held());
    assert_clean(&f);
    assert_clean(&g);
}

#[test]
fn a_completed_save_supersedes_an_older_pending_one_through_a_restart() {
    // G2 6 of review 4: A accepted and pending, B accepted and written; the writer then gets to A: B stays.
    let mut f = Fake::new(&AGES, days(400));
    f.lazy = true;
    assert!(matches!(f.change(days(400), set_days(1000), false, None), Outcome::Applied(_)));
    f.lazy = false;
    assert!(matches!(f.change(days(1000), set_days(2000), false, None), Outcome::Applied(_)));
    f.flush(true);
    assert_eq!(f.asked_disk.retention_days, 2000);
    assert_eq!(f.restart(), Arrival::Applied);
    assert_eq!(f.stored.retention_days, 2000, "B after the restart");
    assert_eq!(f.n(), 5);
    assert_clean(&f);
}

#[test]
fn r4_an_accepted_save_lost_later_keeps_the_confirmed_removal_and_starts_on_the_old_value() {
    // Five 400-day items under 1000; 90 confirmed; the save is accepted and then fails on disk; restart.
    let mut f = Fake::new(&AGES, days(1000));
    f.lazy = true;
    f.answers = vec![true].into();
    assert_eq!(f.change(days(1000), set_days(90), false, None), Outcome::Applied(days(90)));
    assert_eq!(f.n(), 0, "the confirmed removal happened");
    f.flush(false);
    f.copy();
    let after = f.ids();
    assert_eq!(f.restart(), Arrival::Applied);
    assert_eq!(f.stored.retention_days, 1000, "the setting shows the old value again");
    assert_eq!(f.engine.map(|r| r.retention_days), Some(1000), "and the engine starts on it (R1)");
    assert_eq!(f.ids(), after, "nothing more went");
    // Superseded: an outside edit replaces the pending save before it is written.
    let mut g = Fake::new(&AGES, days(1000));
    g.lazy = true;
    g.answers = vec![true].into();
    g.change(days(1000), set_days(90), false, None);
    g.outside(days(2000));
    g.flush(true);
    assert_eq!(g.asked_disk.retention_days, 2000, "the superseded save is not written");
    assert_clean(&f);
    assert_clean(&g);
}

#[test]
fn a_failed_record_write_then_a_restart_never_starts_lower() {
    let mut f = Fake::new(&AGES, days(1000));
    f.record_fault = true;
    f.answers = vec![true].into();
    assert_eq!(f.change(days(1000), set_days(300), false, None), Outcome::Applied(days(300)));
    assert_eq!(f.n(), 0, "confirmed");
    assert_eq!(f.disk, None, "S1: the failed write after the lowering removed the record");
    let mut g = Fake::new(&AGES, days(400));
    g.record_fault = true;
    assert_eq!(g.outside(days(3650)), Arrival::NotRecorded);
    assert_eq!(g.engine.map(|r| r.retention_days), Some(400), "a raise not recorded is not run");
    assert_eq!(g.disk, None, "S1: the failed write removed the record");
    g.record_fault = false;
    g.engine = None;
    assert_eq!(g.restart(), Arrival::Applied, "R1: the stored raise comes into force at the next start");
    assert_eq!(g.engine.map(|r| r.retention_days), Some(3650));
    assert_eq!(g.n(), 5);
    assert_clean(&f);
    assert_clean(&g);
}

#[test]
fn an_outside_lowering_with_no_engine_then_a_restart_is_held() {
    let mut f = Fake::new(&AGES, days(1000));
    f.engine = None;
    assert_eq!(f.outside(days(90)), Arrival::NoEngine);
    assert!(f.is_held(), "the page shows the hold from the record");
    assert_eq!(f.restart(), Arrival::Held(5));
    assert_eq!(f.n(), 5);
    assert_clean(&f);
}

#[test]
fn a_stale_save_and_a_refused_save_remove_nothing() {
    for fault in [Saved::Stale, Saved::Refused] {
        let mut f = Fake::new(&AGES, days(1000));
        f.outside(days(300));
        let hold = (f.engine, f.mem.applied, f.mem.told);
        f.answers = vec![true].into();
        f.saves_planned = vec![Some(fault)].into();
        let out = f.change(days(300), set_days(100), false, None);
        assert_eq!(out, if fault == Saved::Stale { Outcome::Stale } else { Outcome::NotDone(NotDone::NotSaved) });
        assert_eq!(f.n(), 5, "{fault:?}: no item removed");
        assert_eq!(f.removed_by_lowering, 0);
        if fault == Saved::Refused {
            assert_eq!((f.engine, f.mem.applied, f.mem.told), hold, "the earlier hold stands");
        } else {
            assert_eq!(f.stored.retention_days, 500, "the newer value stands");
        }
        assert_clean(&f);
    }
}

#[test]
fn an_offline_raise_back_to_the_applied_value_ends_the_hold_at_the_start() {
    let mut f = Fake::new(&AGES, days(1000));
    f.outside(days(90));
    assert!(f.is_held());
    f.engine = None;
    f.asked_disk = days(1000);
    assert_eq!(f.restart(), Arrival::Applied);
    assert!(!f.is_held());
    assert_eq!(decode(f.disk.as_deref()).map(|r| r.told), Some(None), "the record no longer says held");
    f.check_reconciled("raise back");
    assert_clean(&f);
}

#[test]
fn known_limit_a_history_change_alone_does_not_end_a_hold_until_the_next_reconcile() {
    let ten = items_max(10);
    let three = items_max(3);
    let mut f = Fake::new(&[1, 1, 1, 1], ten);
    assert_eq!(f.outside(three), Arrival::Held(1));
    f.items.remove(0);
    f.copy();
    assert_eq!(f.n(), 4, "kept under 10 until a reconcile");
    assert_eq!(f.refresh(), Arrival::Held(1));
    assert_clean(&f);
}

#[test]
fn a_save_of_another_field_while_held_stays_held_and_survives_a_restart() {
    let mut f = Fake::new(&AGES, days(400));
    f.outside(days(90));
    let out = f.change(days(90), |s| ClipSettings { record: !s.record, ..*s }, false, None);
    assert!(matches!(out, Outcome::Applied(_)), "{out:?}");
    assert!(f.asked.is_empty(), "no question for 记录");
    assert!(f.is_held());
    assert_eq!(f.engine.map(|r| r.record), Some(f.stored.record), "the other value is in force");
    f.engine = None;
    assert_eq!(f.restart(), Arrival::Held(5));
    assert_eq!(f.n(), 5);
    assert_eq!(f.told, [5], "told once");
    assert_clean(&f);
}

#[test]
fn cancel_leaves_everything_and_the_hold_stays() {
    let mut f = Fake::new(&AGES, days(400));
    f.outside(days(90));
    let before = (f.mem, f.engine, f.stored, f.generation);
    f.answers = vec![false].into();
    assert_eq!(f.change(days(90), |s| *s, true, None), Outcome::Cancelled);
    assert_eq!(f.asked, [5]);
    assert_eq!((f.mem, f.engine, f.stored, f.generation), before);
    assert_eq!(f.n(), 5);
    let mut f = Fake::new(&AGES, days(400));
    f.answers = vec![false].into();
    assert_eq!(f.change(days(400), set_days(90), false, None), Outcome::Cancelled);
    assert_eq!((f.stored.retention_days, f.is_held(), f.n()), (400, false, 5));
    assert!(f.saves.is_empty(), "nothing stored before the answer");
}

#[test]
fn the_hold_ends_when_the_trim_is_confirmed() {
    let mut f = Fake::new(&AGES, days(400));
    f.outside(days(90));
    f.answers = vec![true].into();
    assert_eq!(f.change(days(90), |s| *s, true, None), Outcome::Applied(days(90)));
    assert_eq!((f.is_held(), f.n()), (false, 0));
    assert!(f.saves.is_empty(), "整理 stores nothing");
    assert_eq!(decode(f.disk.as_deref()), Some(Record { applied: lim(&days(90)), told: None }));
    assert_clean(&f);
}

#[test]
fn the_hold_ends_when_the_limits_go_back() {
    let mut f = Fake::new(&AGES, days(400));
    f.outside(days(90));
    assert_eq!(f.outside(days(400)), Arrival::Applied);
    assert_eq!((f.is_held(), f.n(), f.mem.told), (false, 5, None));
    assert_clean(&f);
}

#[test]
fn the_hold_ends_when_the_pending_count_falls_to_zero() {
    let mut f = Fake::new(&AGES, days(400));
    f.outside(days(90));
    f.items.clear();
    assert_eq!(f.refresh(), Arrival::Applied);
    assert!(!f.is_held());
    assert_eq!(f.engine.map(|r| r.retention_days), Some(90));
    assert_eq!(decode(f.disk.as_deref()).map(|r| r.applied.retention_days), Some(90));
    assert_clean(&f);
}

#[test]
fn an_outside_edit_to_3650_then_to_90_is_held_and_asked() {
    let mut f = Fake::new(&AGES, days(400));
    assert_eq!(f.outside(days(3650)), Arrival::Applied, "raising removes nothing");
    assert_eq!(f.disk_applied().retention_days, 3650, "recorded");
    assert_eq!(f.outside(days(90)), Arrival::Held(5));
    assert_eq!(f.n(), 5, "nothing removed");
    assert_eq!(f.engine.map(|r| r.retention_days), Some(3650), "the engine keeps what it ran on");
    assert_eq!(f.stored.retention_days, 90, "the file keeps its value");
    assert_eq!(f.told, [5]);
    assert_clean(&f);
}

#[test]
fn an_edit_arriving_while_the_question_is_open_is_declined() {
    let mut f = Fake::new(&AGES, days(400));
    f.answers = vec![true].into();
    f.during = Some(Box::new(|f: &mut Fake| {
        f.outside(days(3650));
    }));
    assert_eq!(f.change(days(400), set_days(90), false, None), Outcome::Stale);
    assert_eq!(f.n(), 5, "nothing removed");
    assert_eq!(f.stored.retention_days, 3650, "the outside value stands");
    assert_eq!(f.engine.map(|r| r.retention_days), Some(3650), "and is reconciled at the end");
    assert!(f.saves.is_empty());
    assert_clean(&f);
}

#[test]
fn a_count_that_moved_under_the_question_is_asked_again() {
    let s = items_max(20);
    let three = |s: &ClipSettings| ClipSettings { max_items: 3, ..*s };
    let mut f = Fake::new(&[1; 10], s);
    f.answers = vec![true, true].into();
    f.during = Some(Box::new(|f: &mut Fake| f.copy()));
    assert_eq!(f.change(s, three, false, None), Outcome::Applied(three(&s)));
    assert_eq!(f.asked, [7, 8], "asked again with the new count");
    assert_eq!(f.n(), 3);
    assert_clean(&f);
    // Cancelled the second time: the earlier stored settings are put back and nothing is removed.
    let mut f = Fake::new(&[1; 10], s);
    f.answers = vec![true, false].into();
    f.during = Some(Box::new(|f: &mut Fake| f.copy()));
    assert_eq!(f.change(s, three, false, None), Outcome::Cancelled);
    assert_eq!((f.n(), f.stored.max_items, f.is_held()), (11, 20, false));
    // The put-back save fails: the new limits stay stored and held.
    let mut f = Fake::new(&[1; 10], s);
    f.answers = vec![true, false].into();
    f.during = Some(Box::new(|f: &mut Fake| f.copy()));
    f.saves_planned = vec![None, Some(Saved::Refused)].into();
    assert_eq!(f.change(s, three, false, None), Outcome::Waiting);
    assert_eq!((f.n(), f.stored.max_items), (11, 3));
    assert!(f.is_held(), "held: 整理 applies it");
    assert_clean(&f);
}

#[test]
fn a_raise_stored_but_not_in_force_removes_nothing_and_comes_into_force_at_the_next_start() {
    // R5's exact fault sequence: a raise whose record write fails, then whose put-back save is refused.
    let mut f = Fake::new(&AGES, days(400));
    f.record_fault = true;
    f.saves_planned = vec![None, Some(Saved::Refused)].into();
    let running = f.engine;
    let ids = f.ids();
    assert_eq!(f.change(days(400), set_days(3650), false, None), Outcome::NotDone(NotDone::NotRecorded));
    assert_eq!(f.save_results, [Saved::Done, Saved::Refused]);
    assert_eq!(f.stored.retention_days, 3650, "stored");
    assert_eq!(f.engine, running, "the effective limits are unchanged");
    assert_eq!(f.ids(), ids, "nothing removed");
    f.record_fault = false;
    assert_eq!(f.restart(), Arrival::Applied);
    assert_eq!(f.engine.map(|r| r.retention_days), Some(3650), "in force at the next start at the latest");
    assert_clean(&f);
}

#[test]
fn with_no_engine_a_lowering_is_not_done_and_a_raise_is_saved() {
    let mut f = Fake::new(&AGES, days(400));
    f.engine = None;
    assert_eq!(f.change(days(400), set_days(90), false, None), Outcome::NotDone(NotDone::Unknown));
    assert_eq!(f.stored.retention_days, 400);
    assert_eq!(f.change(days(400), set_days(1000), false, None), Outcome::Applied(days(1000)));
    assert_eq!(f.stored.retention_days, 1000);
    assert_eq!(f.mem.applied.retention_days, 400, "the record waits for the engine");
    assert_eq!(f.restart(), Arrival::Applied);
    assert_eq!(f.engine.map(|r| r.retention_days), Some(1000));
    assert_clean(&f);
}

#[test]
fn a_refused_removal_keeps_the_hold_and_the_old_values() {
    let mut f = Fake::new(&AGES, days(400));
    f.outside(days(90));
    let hold = (f.mem, f.engine);
    f.refuse = true;
    f.answers = vec![true].into();
    assert_eq!(f.change(days(90), |s| *s, true, None), Outcome::NotDone(NotDone::Refused));
    assert_eq!((f.mem, f.engine, f.n(), f.stored.retention_days), (hold.0, hold.1, 5, 90));
    let mut f = Fake::new(&AGES, days(400));
    f.answers = vec![true].into();
    f.during = Some(Box::new(|f: &mut Fake| f.refuse = true));
    assert_eq!(f.change(days(400), set_days(90), false, None), Outcome::NotDone(NotDone::Refused));
    assert_eq!((f.stored.retention_days, f.n()), (400, 5));
    assert_clean(&f);
}

#[test]
fn an_agreed_count_from_elsewhere_applies_without_asking_unless_it_moved() {
    let mut f = Fake::new(&AGES, days(400));
    assert_eq!(f.change(days(400), set_days(90), false, Some(5)), Outcome::Applied(days(90)));
    assert!(f.asked.is_empty());
    let mut f = Fake::new(&AGES, days(400));
    f.answers = vec![false].into();
    assert_eq!(f.change(days(400), set_days(90), false, Some(4)), Outcome::Cancelled);
    assert_eq!(f.asked, [5], "the count moved: asked again");
    assert!(f.saves.is_empty());
    assert_clean(&f);
}

/// A small deterministic generator, so a failing schedule can be run again by its seed.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn pick<T: Copy>(&mut self, v: &[T]) -> T {
        v[self.below(v.len() as u64) as usize]
    }
    fn coin(&mut self) -> bool {
        self.below(2) == 0
    }
}

fn limits(r: &mut Rng, base: ClipSettings) -> ClipSettings {
    ClipSettings { max_items: r.pick(&[1, 3, 5, 10, 20, 100]), retention_days: r.pick(&[1, 3, 10, 90, 400, 1000, 3650]), ..base }
}

#[derive(Default)]
struct Tally {
    questions: usize,
    restarts: usize,
    excluded: usize,
    excluded_schedules: usize,
    excluded_lower: usize,
    raise_only: usize,
    lost_saves: usize,
}

/// R5: a change that did not apply leaves one of the permitted states, each checked directly against the asked
/// settings, the engine's limits and the items from before the step. Either way no item went by a lowering, and every
/// item the engine's earlier limits kept is still there (unless a copy came in under a question).
/// - Unchanged: asked as before, each of the engine's limits between its earlier value and asked's (the end's
///   reconcile may apply asked where that removes nothing).
/// - A hold: asked changed and lower than the engine's limits in some bound, each of the engine's limits between its
///   earlier value and asked's.
/// - On its exact fault sequence (the save done, then a record write that failed or an engine refusal that happened,
///   then the put-back refused): the attempted value stored, strictly above the engine's limits, which are exactly as
///   before.
struct Before {
    stored: ClipSettings,
    running: Option<Limits>,
    kept: Vec<u64>,
}

fn check_failed_change(f: &mut Fake, out: Outcome, before: &Before, attempted: ClipSettings, tally: &mut Tally) {
    if matches!(out, Outcome::Applied(_) | Outcome::Same) {
        return;
    }
    if f.removed_by_lowering != 0 {
        f.violations.push(format!("R5: {out:?} after {} items went by a lowering", f.removed_by_lowering));
    }
    let ids = f.ids();
    if f.copies_in_change == 0 && !before.kept.iter().all(|k| ids.contains(k)) {
        f.violations.push(format!("R5: {out:?} removed items the earlier limits kept: {:?} -> {ids:?}", before.kept));
    }
    if f.outside_in_change {
        // Another value was taken in under the change: it stands, and the end reconciles it like any arrival.
        return;
    }
    let now = f.engine.map(|r| lim(&r));
    let asked = lim(&f.stored);
    let toward_asked = match (now, before.running) {
        (Some(n), Some(b)) => {
            let within = |n: u64, b: u64, a: u64| b.min(a) <= n && n <= b.max(a);
            within(n.max_items.into(), b.max_items.into(), asked.max_items.into())
                && within(n.retention_days.into(), b.retention_days.into(), asked.retention_days.into())
                && within(n.image_total, b.image_total, asked.image_total)
        }
        _ => true,
    };
    let unchanged = f.stored == before.stored && toward_asked;
    let hold = f.stored != before.stored && held(&f.stored, f.applied()) && toward_asked;
    let faulted = match out {
        Outcome::NotDone(NotDone::NotRecorded) => f.failed_writes > 0,
        Outcome::NotDone(NotDone::Refused) => f.engine_refusals > 0,
        _ => false,
    };
    let raise_only = f.save_results == [Saved::Done, Saved::Refused]
        && faulted
        && f.stored == attempted
        && before.running.is_some_and(|b| lim(&attempted).at_least(b) && lim(&attempted) != b)
        && now == before.running;
    if raise_only {
        tally.raise_only += 1;
    }
    if !(unchanged || hold || raise_only) {
        f.violations.push(format!(
            "R5: {out:?} left none of the permitted states: asked {:?} (before {:?}), engine {now:?} (before {:?})",
            lim(&f.stored),
            lim(&before.stored),
            before.running
        ));
    }
}

/// Runs one schedule; returns the violations with its log, if any.
fn schedule(seed: u64, steps: usize, tally: &mut Tally) -> Vec<String> {
    let mut r = Rng(seed | 1);
    let ages: Vec<u32> = {
        let mut a: Vec<u32> = (0..r.below(12)).map(|_| r.below(1500) as u32).collect();
        a.sort_unstable();
        a
    };
    let first = limits(&mut r, ClipSettings::default());
    let mut f = if r.below(8) == 0 { Fake::first_run(first) } else { Fake::new(&ages, first) };
    let mut log = Vec::new();
    for i in 0..steps {
        // Faults for this step.
        f.record_fault = r.below(6) == 0;
        f.remove_fault = f.record_fault && r.below(3) == 0;
        f.refuse = r.below(10) == 0;
        f.lazy = r.below(3) == 0;
        f.saves_planned = (0..2)
            .map(|_| match r.below(8) {
                0 => Some(Saved::Stale),
                1 => Some(Saved::Refused),
                _ => None,
            })
            .collect();
        f.answers = (0..8).map(|_| r.coin()).collect();
        let during = r.below(5);
        let during_limits = limits(&mut r, f.stored);
        f.during = match during {
            0 => Some(Box::new(|f: &mut Fake| f.copy())),
            1 => Some(Box::new(move |f: &mut Fake| {
                f.outside(during_limits);
            })),
            2 => Some(Box::new(|f: &mut Fake| f.saves_planned = vec![Some(Saved::Refused)].into())),
            _ => None,
        };
        if f.stopped {
            // Stopped: offline edits, then a start.
            let step = match r.below(8) {
                0 | 1 => {
                    let s = limits(&mut r, f.asked_disk);
                    f.asked_disk = s;
                    format!("offline: clipboard.json set to {:?}", lim(&s))
                }
                2 => {
                    f.disk = None;
                    "offline: the record deleted by hand".to_string()
                }
                3 => {
                    f.read_hidden = true;
                    "offline: the record unreadable at the next start".to_string()
                }
                4 => {
                    let d = r.pick(&[1, 30, 400]);
                    for it in &mut f.items {
                        it.age += d;
                    }
                    format!("offline: {d} days pass")
                }
                5 => {
                    f.boot(0, true, false);
                    "a start whose engine does not start".to_string()
                }
                _ => {
                    tally.restarts += 1;
                    let copies = if r.below(3) == 0 { r.below(3) as usize } else { 0 };
                    let attach = r.below(4) != 0;
                    format!("start with {copies} copies first, attached {attach} -> {:?}", f.boot(copies, attach, true))
                }
            };
            f.during = None;
            f.saves_planned.clear();
            log.push(format!("{i}: {step}"));
            if !f.violations.is_empty() {
                let mut out = f.violations.clone();
                out.push(format!("seed {seed}"));
                out.extend(log);
                return out;
            }
            continue;
        }
        let before = Before { stored: f.stored, running: f.engine.map(|r| lim(&r)), kept: f.kept_under(f.engine.map(|r| lim(&r))) };
        let step = match r.below(15) {
            0 | 1 => {
                let s = limits(&mut r, f.stored);
                format!("outside {:?} -> {:?}", lim(&s), f.outside(s))
            }
            2..=4 => {
                let s = limits(&mut r, f.stored);
                let base = f.stored;
                let out = f.change(base, move |b| lim(&s).on(*b), false, None);
                tally.questions += f.asked.len();
                check_failed_change(&mut f, out, &before, lim(&s).on(base), tally);
                format!("edit {:?} -> {out:?}", lim(&s))
            }
            5 => {
                let base = f.stored;
                let out = f.change(base, |b| *b, true, None);
                check_failed_change(&mut f, out, &before, base, tally);
                format!("tidy -> {out:?}")
            }
            6 => {
                let base = f.stored;
                let s = limits(&mut r, base);
                let n = f.engine.map(|_| f.removals(&s)).unwrap_or(0);
                let out = f.change(base, move |b| lim(&s).on(*b), false, Some(n));
                check_failed_change(&mut f, out, &before, lim(&s).on(base), tally);
                format!("agreed {:?} {n} -> {out:?}", lim(&s))
            }
            7 => {
                f.stop();
                "stop".to_string()
            }
            8 => {
                tally.restarts += 1;
                let copies = if r.below(3) == 0 { r.below(3) as usize } else { 0 };
                format!("restart with {copies} copies first -> {:?}", f.restart_with(copies))
            }
            9 => format!("refresh -> {:?}", f.refresh()),
            10 => {
                f.copy();
                "copy".to_string()
            }
            11 => {
                if f.n() > 0 {
                    let k = r.below(f.n() as u64) as usize;
                    f.items.remove(k);
                }
                "delete".to_string()
            }
            12 => {
                let d = r.pick(&[1, 30, 400]);
                for it in &mut f.items {
                    it.age += d;
                }
                f.expire();
                format!("{d} days pass")
            }
            13 => {
                let written = r.below(3) != 0;
                if f.pending.is_some() && !written {
                    tally.lost_saves += 1;
                }
                f.flush(written);
                format!("the settings writer: {}", if written { "written" } else { "failed" })
            }
            _ => match r.below(4) {
                0 => {
                    f.disk = None;
                    "the record deleted by hand".to_string()
                }
                1 => {
                    f.disk = Some("{damaged".to_string());
                    "the record damaged".to_string()
                }
                2 => {
                    f.read_hidden = true;
                    "the record unreadable at the next start".to_string()
                }
                _ => {
                    f.engine = None;
                    "the engine stops".to_string()
                }
            },
        };
        f.during = None;
        f.saves_planned.clear();
        f.asked.clear();
        let label = format!("{i}: {step}");
        // T3 where nothing was in the way: a fault-free reconcile.
        f.record_fault = false;
        f.refuse = false;
        if f.engine.is_some() && r.below(3) == 0 {
            f.refresh();
            f.check_reconciled(&label);
        }
        log.push(label);
        if !f.violations.is_empty() {
            let mut out = f.violations.clone();
            out.push(format!("seed {seed}"));
            out.extend(log);
            return out;
        }
    }
    tally.excluded += f.excluded;
    tally.excluded_schedules += usize::from(f.excluded > 0);
    tally.excluded_lower += f.excluded_lower;
    Vec::new()
}

#[test]
fn random_schedules_with_faults_keep_the_properties() {
    let (runs, steps) = (3000u64, 60);
    let mut tally = Tally::default();
    for seed in 1..=runs {
        let bad = schedule(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15), steps, &mut tally);
        assert!(bad.is_empty(), "{bad:#?}");
    }
    assert!(tally.questions > 1000, "the schedules asked questions ({})", tally.questions);
    println!(
        "{runs} schedules of {steps} steps: {} questions, {} engine starts; {} schedules ({} engine starts, {} of them lower) in the excluded class; {} raises stored and not in force; {} saves lost after acceptance",
        tally.questions, tally.restarts, tally.excluded_schedules, tally.excluded, tally.excluded_lower, tally.raise_only, tally.lost_saves
    );
}
