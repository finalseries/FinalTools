//! The clipboard hold: 04-preferences' REQ-429 and SAFE-404 for 最大条数, 保留天数 and 图片总量上限, on every path.
//!
//! Two records, never mixed:
//!
//! - **asked**: the limits in `clipboard.json` (02's file): what the person or an outside edit asks for;
//! - **applied**: the limits the engine runs with, kept by 04 in [`FILE`] (outside 02's file and outside any backup),
//!   written whenever they change.
//!
//! A hold is not a third thing: it is "asked is lower than applied in some bound" ([`held`]). The rules:
//!
//! - T1: applied goes down only through the engine's one step (`set_settings_if`), with count 0 or the count the
//!   person just confirmed. The engine starts on the recorded applied bounds ([`start`]), never lower. A raise is
//!   recorded before the engine runs on it, a lowering after, so the file never holds less than the engine ran on.
//! - T2: an unknown record (missing, unreadable, damaged, another format, out of range) is the range maxima.
//! - T3: [`reconcile`] makes asked and applied agree where that removes nothing, and holds otherwise. A failed write
//!   of the record is tried again at the next reconcile.
//! - T4: a change is stored before anything is lowered ([`change`]): a refused, stale or failed save removes nothing.
//!   After any failure the state is either unchanged or a hold.
//! - T5: asked equal to the recorded applied bounds starts as 02 always did: ordinary expiry, no question, no notice.
//!
//! The decisions are here, over a [`Host`], so a test can force any order of events; the app is the real host.

use ft_clip_core::settings::ClipSettings;
use serde::{Deserialize, Serialize};

/// The record's file in the data folder. It is 04's own: not a settings file, not in a backup (REQ-433).
pub const FILE: &str = "clipboard-hold.json";

const FORMAT_VERSION: u32 = 2;

/// The three settings whose lowering removes recorded items.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limits {
    pub max_items: u32,
    pub retention_days: u32,
    pub image_total: u64,
}

impl Limits {
    /// The range maxima: what the engine runs on while what it last ran on is not known.
    pub const MAX: Limits =
        Limits { max_items: *ClipSettings::MAX_ITEMS.end(), retention_days: *ClipSettings::RETENTION_DAYS.end(), image_total: *ClipSettings::IMAGE_TOTAL.end() };

    pub fn of(s: &ClipSettings) -> Limits {
        Limits { max_items: s.max_items, retention_days: s.retention_days, image_total: s.image_total }
    }

    /// `s` with these limits; every other value is `s`'s.
    pub fn on(self, s: ClipSettings) -> ClipSettings {
        ClipSettings { max_items: self.max_items, retention_days: self.retention_days, image_total: self.image_total, ..s }
    }

    /// Each limit at the larger of the two.
    pub fn raise(self, o: Limits) -> Limits {
        Limits { max_items: self.max_items.max(o.max_items), retention_days: self.retention_days.max(o.retention_days), image_total: self.image_total.max(o.image_total) }
    }

    /// No limit lower than `o`'s.
    pub fn at_least(self, o: Limits) -> bool {
        self.raise(o) == self
    }

    fn in_range(self) -> bool {
        ClipSettings::MAX_ITEMS.contains(&self.max_items)
            && ClipSettings::RETENTION_DAYS.contains(&self.retention_days)
            && ClipSettings::IMAGE_TOTAL.contains(&self.image_total)
    }
}

/// What [`FILE`] keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Record {
    /// The limits the engine runs with.
    pub applied: Limits,
    /// The asked limits the person was told are held, so a restart does not tell them again; `None` while nothing is
    /// held.
    pub told: Option<Limits>,
}

impl Record {
    /// What an unknown record reads as (T2).
    pub const UNKNOWN: Record = Record { applied: Limits::MAX, told: None };
}

#[derive(Serialize, Deserialize)]
struct Stored {
    v: u32,
    applied: Limits,
    told: Option<Limits>,
}

/// The file's text for `r`.
pub fn encode(r: Record) -> String {
    serde_json::to_string_pretty(&Stored { v: FORMAT_VERSION, applied: r.applied, told: r.told }).expect("plain data serializes")
}

/// The record a read of [`FILE`] gives: `None` when it is not known (no file, a file that could not be read, damaged,
/// another format, a value out of range). The caller runs [`Record::UNKNOWN`] then (T2).
pub fn decode(text: Option<&str>) -> Option<Record> {
    let s = serde_json::from_str::<Stored>(text?).ok().filter(|s| s.v == FORMAT_VERSION)?;
    let ok = s.applied.in_range() && s.told.is_none_or(Limits::in_range);
    ok.then_some(Record { applied: s.applied, told: s.told })
}

/// What the engine starts on for stored settings `stored` and record `r`: the stored settings with the recorded
/// applied limits (T1, T5). A stored limit above them reaches the engine at the first [`reconcile`], once recorded.
pub fn start(stored: ClipSettings, r: Record) -> ClipSettings {
    r.applied.on(stored)
}

/// Whether `asked` is held under `applied`: lower in some bound.
pub fn held(asked: &ClipSettings, applied: Limits) -> bool {
    !Limits::of(asked).at_least(applied)
}

/// How a save went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Saved {
    Done,
    /// A value was accepted after the generation the save was made under.
    Stale,
    /// Refused, or the file could not be written.
    Refused,
}

/// What the decisions need from the app.
pub trait Host {
    /// The latest accepted stored settings and the generation they were accepted under, the generation read before
    /// outside changes are taken in, so a save under it cannot overwrite one taken in after.
    fn latest(&mut self) -> Option<(ClipSettings, u64)>;
    /// What the engine runs on now; `None` with no engine.
    fn running(&mut self) -> Option<ClipSettings>;
    /// How many items the engine would remove for `s` now; `None` when that cannot be had.
    fn count(&mut self, s: ClipSettings) -> Option<usize>;
    /// The confirm naming `n` items, 取消 the default; true when confirmed.
    fn ask(&mut self, n: usize) -> bool;
    /// The engine's one step; `None` when the engine is gone or refused.
    fn apply_if(&mut self, s: ClipSettings, agreed: usize) -> Option<Result<(), usize>>;
    /// Stores `s` in `clipboard.json` under `generation`. It does not reach the engine: the caller reconciles.
    fn save(&mut self, s: ClipSettings, generation: u64) -> Saved;
    /// The record as this run last set it (as read from [`FILE`] at start).
    fn record(&self) -> Record;
    /// Whether [`FILE`] holds [`Host::record`] now (read again: a file changed or deleted by hand is written again).
    fn written(&self) -> bool;
    /// Sets the record and writes [`FILE`]; false when the write failed ([`Host::written`] is false until a later
    /// write succeeds).
    fn store_record(&mut self, r: Record) -> bool;
    /// A hold began that the person has not been told of: they are told.
    fn tell(&mut self, n: usize);
}

/// What came of a [`reconcile`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrival {
    /// The engine runs on the asked limits; nothing held.
    Applied,
    /// The asked limits would remove `n` items: held.
    Held(usize),
    /// No engine: nothing applied; the attachment reconciles.
    NoEngine,
    /// The engine refused: it keeps what it runs on.
    Refused,
    /// A raise could not be recorded, so the engine was not raised; the next reconcile tries again.
    NotRecorded,
}

/// One go of the engine's step for `s`.
enum Step {
    Done,
    Moved(usize),
    Refused,
    NotRecorded,
}

/// Keeps the record at `r`, writing it if it differs or the last write failed.
fn note(host: &mut impl Host, r: Record) {
    if host.record() != r || !host.written() {
        let _ = host.store_record(r);
    }
}

/// The engine's step for `s` with `agreed`: a raise is recorded first, a lowering after (T1).
fn step(host: &mut impl Host, s: ClipSettings, agreed: usize) -> Step {
    let Some(running) = host.running() else { return Step::Refused };
    let now = Limits::of(&running);
    let up = now.raise(Limits::of(&s));
    if up != now && !(host.written() && host.record().applied.at_least(up)) {
        let told = host.record().told;
        if !host.store_record(Record { applied: up, told }) {
            return Step::NotRecorded;
        }
    }
    match host.apply_if(s, agreed) {
        None => Step::Refused,
        Some(Err(n)) => Step::Moved(n),
        Some(Ok(())) => {
            let told = host.record().told;
            note(host, Record { applied: Limits::of(&s), told });
            Step::Done
        }
    }
}

/// T3: the asked settings reach the engine. Equal: nothing but the record. Removing nothing: applied through the
/// zero-count step and recorded. Otherwise held: the engine keeps its limits (raised where asked raises them, and
/// every other value asked's), and the person is told unless `quiet` or already told of these limits.
pub fn reconcile(host: &mut impl Host, asked: ClipSettings, quiet: bool) -> Arrival {
    let Some(running) = host.running() else { return Arrival::NoEngine };
    let want = Limits::of(&asked);
    let mut hold = None;
    if asked != running {
        match step(host, asked, 0) {
            Step::Done => {}
            Step::Moved(n) => {
                hold = Some(n);
                // At or above every limit it runs on, and recorded by `step`: this removes nothing (items already due
                // went by 02's own rule, as at every read). Should it count something, it does not apply.
                let target = Limits::of(&running).raise(want).on(asked);
                if target != running {
                    let _ = host.apply_if(target, 0);
                }
            }
            Step::Refused => return Arrival::Refused,
            Step::NotRecorded => return Arrival::NotRecorded,
        }
    }
    let Some(now) = host.running() else { return Arrival::NoEngine };
    let told = hold.map(|n| {
        if host.record().told != Some(want) && !quiet {
            host.tell(n);
        }
        want
    });
    note(host, Record { applied: Limits::of(&now), told });
    hold.map_or(Arrival::Applied, Arrival::Held)
}

/// Why a change was not made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotDone {
    /// The count cannot be had (no engine, still starting, stopped) and the change lowers a limit.
    Unknown,
    /// The engine refused the change.
    Refused,
    /// The store did not save it.
    NotSaved,
    /// The count kept moving.
    Busy,
    /// A raise could not be recorded in [`FILE`].
    NotRecorded,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Applied(ClipSettings),
    /// Nothing to change.
    Same,
    Cancelled,
    /// The stored settings were no longer the ones the change was made on: declined (H4).
    Stale,
    NotDone(NotDone),
    /// The new limits are stored but could not be put back after the change stopped: they are held, and 整理 applies
    /// them.
    Waiting,
}

/// How many times a count may move under a question before the change gives up.
const ROUNDS: usize = 4;

/// One change the person made, `edit` over the stored settings they saw (`base`). A change of the limits is asked
/// first, then stored, then applied through the engine's step with the confirmed count; a count that moved is asked
/// again, and a change that stops there puts the earlier stored settings back (T4). `agreed` is a count the person
/// already confirmed elsewhere (PR 10's import or restore): asked again only if the count moved. A change of another
/// value is stored and leaves a hold as it is; `tidy` (按当前设置整理历史) applies the stored limits as they are. Ends
/// with a [`reconcile`] of the stored settings as they are then.
pub fn change(host: &mut impl Host, base: ClipSettings, edit: impl Fn(&ClipSettings) -> ClipSettings, tidy: bool, agreed: Option<usize>) -> Outcome {
    let new = edit(&base);
    let out = attempt(host, base, new, tidy, agreed);
    if let Some((asked, _)) = host.latest() {
        let ours = asked == base || asked == new;
        let _ = reconcile(host, asked, ours);
    }
    out
}

fn attempt(host: &mut impl Host, base: ClipSettings, new: ClipSettings, tidy: bool, agreed: Option<usize>) -> Outcome {
    let Some((cur, mut generation)) = host.latest() else { return Outcome::NotDone(NotDone::NotSaved) };
    if cur != base {
        return Outcome::Stale;
    }
    if !tidy && Limits::of(&new) == Limits::of(&cur) {
        if new == cur {
            return Outcome::Same;
        }
        return saved(host.save(new, generation), new);
    }
    let applied = applied_now(host);
    if tidy && !held(&cur, applied) {
        return Outcome::Same;
    }
    let Some(n) = host.count(new) else {
        // Unknown: only a change that lowers no stored limit is made; the attachment applies it.
        if !tidy && Limits::of(&new).at_least(Limits::of(&cur)) {
            return saved(host.save(new, generation), new);
        }
        return Outcome::NotDone(NotDone::Unknown);
    };
    let mut agreed = if n == 0 || agreed == Some(n) {
        n
    } else {
        if !host.ask(n) {
            return Outcome::Cancelled;
        }
        // The question let other events in: the stored settings must still be the ones it was made on (H4).
        let Some((again, g)) = host.latest() else { return Outcome::NotDone(NotDone::NotSaved) };
        if again != cur {
            return Outcome::Stale;
        }
        generation = g;
        n
    };
    // Stored first: nothing is removed for limits that are not stored (T4).
    if new != cur {
        match host.save(new, generation) {
            Saved::Done => {}
            Saved::Stale => return Outcome::Stale,
            Saved::Refused => return Outcome::NotDone(NotDone::NotSaved),
        }
    }
    for _ in 0..ROUNDS {
        match step(host, new, agreed) {
            Step::Done => return Outcome::Applied(new),
            Step::Moved(m) => {
                // Stored and not applied: a hold, asked about again with the new count.
                if !host.ask(m) {
                    return back(host, cur, new, Outcome::Cancelled);
                }
                match host.latest() {
                    Some((again, _)) if again == new => agreed = m,
                    // Another value was accepted under the question: it stands.
                    _ => return Outcome::Stale,
                }
            }
            Step::Refused => return back(host, cur, new, Outcome::NotDone(NotDone::Refused)),
            Step::NotRecorded => return back(host, cur, new, Outcome::NotDone(NotDone::NotRecorded)),
        }
    }
    back(host, cur, new, Outcome::NotDone(NotDone::Busy))
}

/// The limits the engine runs with: the engine's, or the record's with no engine.
fn applied_now(host: &mut impl Host) -> Limits {
    host.running().map_or(host.record().applied, |r| Limits::of(&r))
}

fn saved(r: Saved, new: ClipSettings) -> Outcome {
    match r {
        Saved::Done => Outcome::Applied(new),
        Saved::Stale => Outcome::Stale,
        Saved::Refused => Outcome::NotDone(NotDone::NotSaved),
    }
}

/// A change that stored `new` and stopped: `cur` is stored again, unless another value was accepted since (it stands).
/// If that save fails, the new limits stay stored and held: [`Outcome::Waiting`].
fn back(host: &mut impl Host, cur: ClipSettings, new: ClipSettings, out: Outcome) -> Outcome {
    if new == cur {
        return out;
    }
    match host.latest() {
        Some((now, g)) if now == new => match host.save(cur, g) {
            Saved::Done | Saved::Stale => out,
            Saved::Refused if held(&new, applied_now(host)) => Outcome::Waiting,
            Saved::Refused => out,
        },
        Some(_) => out,
        None => Outcome::Waiting,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    /// What arrives while a question is open.
    type During = Box<dyn FnOnce(&mut Fake)>;

    fn days(d: u32) -> ClipSettings {
        ClipSettings { retention_days: d, ..ClipSettings::default() }
    }

    fn lim(s: &ClipSettings) -> Limits {
        Limits::of(s)
    }

    /// An engine of items by age in days (newest first), a store with a generation, the record's file, the person's
    /// answers, faults at every step, and the properties checked as it goes.
    struct Fake {
        ages: Vec<u32>,
        engine: Option<ClipSettings>,
        stored: ClipSettings,
        generation: u64,
        disk: Option<String>,
        mem: Record,
        answers: VecDeque<bool>,
        asked: Vec<usize>,
        told: Vec<usize>,
        during: Option<During>,
        /// The next saves, in order: `None` as normal, stale (another value accepted first) or refused.
        saves_planned: VecDeque<Option<Saved>>,
        /// Every write of the record fails while set.
        record_fault: bool,
        refuse: bool,
        saves: Vec<ClipSettings>,
        /// Inside a change: outside edits are taken in but not reconciled (the app defers them to the change's end).
        in_change: bool,
        outside_in_change: bool,
        /// Counts the person confirmed in the change under way.
        confirmed: Vec<usize>,
        /// Items removed by a lowering during the change under way.
        lowered_in_change: bool,
        last_running: Option<Limits>,
        violations: Vec<String>,
    }

    impl Fake {
        /// A run whose record says the engine ran on the stored limits, engine attached.
        fn new(ages: &[u32], stored: ClipSettings) -> Fake {
            let mem = Record { applied: lim(&stored), told: None };
            Fake {
                ages: ages.to_vec(),
                engine: Some(stored),
                stored,
                generation: 1,
                disk: Some(encode(mem)),
                mem,
                answers: VecDeque::new(),
                asked: Vec::new(),
                told: Vec::new(),
                during: None,
                saves_planned: VecDeque::new(),
                record_fault: false,
                refuse: false,
                saves: Vec::new(),
                in_change: false,
                outside_in_change: false,
                confirmed: Vec::new(),
                lowered_in_change: false,
                last_running: Some(lim(&stored)),
                violations: Vec::new(),
            }
        }

        fn removals(&self, s: &ClipSettings) -> usize {
            self.ages.iter().enumerate().filter(|(i, a)| **a > s.retention_days || *i >= s.max_items as usize).count()
        }

        fn keep(&mut self, s: &ClipSettings) {
            let keep: Vec<u32> = self.ages.iter().enumerate().filter(|(i, a)| **a <= s.retention_days && *i < s.max_items as usize).map(|(_, a)| *a).collect();
            self.ages = keep;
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

        /// An outside edit, accepted, then reconciled (deferred inside a change, as the app defers it).
        fn outside(&mut self, s: ClipSettings) -> Arrival {
            self.stored = s;
            self.generation += 1;
            if self.in_change {
                self.outside_in_change = true;
                return Arrival::NoEngine;
            }
            reconcile(self, s, false)
        }

        fn refresh(&mut self) -> Arrival {
            let s = self.stored;
            reconcile(self, s, false)
        }

        fn change(&mut self, base: ClipSettings, edit: impl Fn(&ClipSettings) -> ClipSettings, tidy: bool, agreed: Option<usize>) -> Outcome {
            self.in_change = true;
            self.outside_in_change = false;
            self.lowered_in_change = false;
            self.confirmed = agreed.into_iter().collect();
            let out = change(self, base, edit, tidy, agreed);
            self.in_change = false;
            self.confirmed.clear();
            out
        }

        /// The app quits and starts again: the record as the file gives it, the engine on [`start`], its first turn,
        /// then the attachment's reconcile.
        fn restart(&mut self) -> Arrival {
            self.engine = None;
            let read = decode(self.disk.as_deref());
            self.mem = read.unwrap_or(Record::UNKNOWN);
            let s = start(self.stored, self.mem);
            if let Some(before) = self.last_running {
                if !lim(&s).at_least(before) {
                    self.violations.push(format!("T1: started on {:?} after running on {before:?}", lim(&s)));
                }
            }
            self.engine = Some(s);
            self.last_running = Some(lim(&s));
            self.expire();
            self.refresh()
        }

        /// The properties that hold after every step.
        fn check(&mut self, what: &str) {
            if let Some(r) = self.engine {
                if !self.disk_applied().at_least(lim(&r)) {
                    self.violations.push(format!("{what}: the file ({:?}) holds less than the engine runs on ({:?})", self.disk_applied(), lim(&r)));
                }
            }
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
                return None;
            }
            self.expire();
            let n = self.removals(&s);
            if n != 0 && n != agreed {
                return Some(Err(n));
            }
            if !lim(&s).at_least(lim(&running)) {
                if lim(&self.stored) != lim(&s) {
                    self.violations.push(format!("T4: lowered to {:?} while {:?} is stored", lim(&s), lim(&self.stored)));
                }
                if n > 0 && !self.confirmed.contains(&n) {
                    self.violations.push(format!("T1: removed {n} unconfirmed"));
                }
                self.lowered_in_change |= self.in_change && n > 0;
            }
            if !self.disk_applied().at_least(lim(&s)) {
                self.violations.push(format!("T1: ran on {:?} with {:?} recorded", lim(&s), self.disk_applied()));
            }
            self.keep(&s);
            self.engine = Some(s);
            self.last_running = Some(lim(&s));
            Some(Ok(()))
        }
        fn save(&mut self, s: ClipSettings, generation: u64) -> Saved {
            if let Some(r) = self.saves_planned.pop_front().flatten() {
                if r == Saved::Stale {
                    // Another value was accepted first.
                    self.outside(days(500));
                }
                return r;
            }
            if generation != self.generation {
                return Saved::Stale;
            }
            self.saves.push(s);
            self.stored = s;
            self.generation += 1;
            Saved::Done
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
            }
            !self.record_fault
        }
        fn tell(&mut self, n: usize) {
            self.told.push(n);
        }
    }

    const AGES: [u32; 5] = [400, 400, 400, 400, 400];

    fn set_days(d: u32) -> impl Fn(&ClipSettings) -> ClipSettings {
        move |s| ClipSettings { retention_days: d, ..*s }
    }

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
        // Unknown starts on the maxima, never lower than anything stored.
        let low = ClipSettings { max_items: 10, retention_days: 1, ..ClipSettings::default() };
        assert_eq!(start(low, Record::UNKNOWN), Limits::MAX.on(low));
    }

    #[test]
    fn t5_a_verified_unchanged_start_expires_as_02_did() {
        let mut f = Fake::new(&[1, 2, 500], days(400));
        f.engine = None;
        assert_eq!(f.restart(), Arrival::Applied);
        assert_eq!(f.ages, [1, 2], "ordinary expiry at the first turn");
        assert!(f.asked.is_empty() && f.told.is_empty());
        assert_clean(&f);
    }

    #[test]
    fn an_offline_lowering_of_clipboard_json_is_held_at_the_restart() {
        // A, first scenario: five items at 400 days under 1000; quit; clipboard.json edited to 90; start.
        let mut f = Fake::new(&AGES, days(1000));
        f.engine = None;
        f.stored = days(90);
        assert_eq!(f.restart(), Arrival::Held(5));
        assert_eq!(f.ages.len(), 5, "nothing removed at the first turn");
        assert_eq!(f.told, [5], "the person is told");
        assert_eq!(f.engine.map(|r| r.retention_days), Some(1000));
        // A second restart does not tell again.
        assert_eq!(f.restart(), Arrival::Held(5));
        assert_eq!(f.told, [5]);
        f.check_reconciled("offline");
        assert_clean(&f);
    }

    #[test]
    fn the_record_deleted_by_hand_after_a_cancel_starts_on_the_maxima() {
        // A, second scenario: a live lowering to 90, cancelled; quit; the record deleted by hand; start.
        let mut f = Fake::new(&AGES, days(1000));
        f.answers = vec![false].into();
        assert_eq!(f.change(days(1000), set_days(90), false, None), Outcome::Cancelled);
        f.disk = None;
        f.stored = days(90);
        assert_eq!(f.restart(), Arrival::Held(5));
        assert_eq!(f.ages.len(), 5);
        assert_eq!(f.engine.map(|r| lim(&r)), Some(Limits::MAX.raise(lim(&days(90)))), "held at the maxima");
        assert_clean(&f);
    }

    #[test]
    fn a_damaged_or_unknown_record_never_lowers_the_limits() {
        for text in [None, Some("{damaged".to_string()), Some(r#"{"v":1,"held":{"max_items":5,"retention_days":5,"image_total":5}}"#.to_string())] {
            let mut f = Fake::new(&AGES, days(1000));
            f.engine = None;
            f.disk = text.clone();
            f.stored = days(90);
            assert_eq!(f.restart(), Arrival::Held(5), "{text:?}");
            assert_eq!(f.ages.len(), 5);
            assert_clean(&f);
        }
        // With no stored history the asked limits apply at once.
        let mut f = Fake::new(&[], days(1000));
        f.engine = None;
        f.disk = None;
        f.stored = days(90);
        assert_eq!(f.restart(), Arrival::Applied);
        assert_eq!(f.disk.as_deref().and_then(|t| decode(Some(t))).map(|r| r.applied), Some(lim(&days(90))));
    }

    #[test]
    fn a_failed_record_write_then_a_restart_never_starts_lower() {
        // A confirmed lowering whose record write fails: the file keeps the higher limits, the restart runs them.
        let mut f = Fake::new(&AGES, days(1000));
        f.record_fault = true;
        f.answers = vec![true].into();
        assert_eq!(f.change(days(1000), set_days(300), false, None), Outcome::Applied(days(300)));
        assert_eq!(f.ages.len(), 0, "confirmed");
        f.ages = vec![350, 350];
        f.record_fault = false;
        assert_eq!(f.disk_applied().retention_days, 1000);
        // A raise whose record write fails is not run; the earlier engine limits stand.
        let mut g = Fake::new(&AGES, days(400));
        g.record_fault = true;
        assert_eq!(g.outside(days(3650)), Arrival::NotRecorded);
        assert_eq!(g.engine.map(|r| r.retention_days), Some(400));
        g.outside(days(90));
        g.engine = None;
        g.record_fault = false;
        assert_eq!(g.restart(), Arrival::Held(5));
        assert_eq!(g.ages.len(), 5, "the restart after the failed writes removed nothing");
        assert_clean(&g);
        assert_clean(&f);
    }

    #[test]
    fn an_outside_lowering_with_no_engine_then_a_restart_is_held() {
        let mut f = Fake::new(&AGES, days(1000));
        f.engine = None;
        assert_eq!(f.outside(days(90)), Arrival::NoEngine);
        assert!(f.is_held(), "the page shows the hold from the record");
        assert_eq!(f.restart(), Arrival::Held(5));
        assert_eq!(f.ages.len(), 5);
        assert_clean(&f);
    }

    #[test]
    fn a_stale_save_and_a_refused_save_remove_nothing() {
        // C: five 400-day items, an existing hold (stored 300 from outside under applied 1000), and the person confirms
        // a lowering to 100 on the page; the save is stale, then refused.
        for fault in [Saved::Stale, Saved::Refused] {
            let mut f = Fake::new(&AGES, days(1000));
            f.outside(days(300));
            let hold = (f.engine, f.mem.applied, f.mem.told);
            f.answers = vec![true].into();
            f.saves_planned = vec![Some(fault)].into();
            let out = f.change(days(300), set_days(100), false, None);
            assert_eq!(out, if fault == Saved::Stale { Outcome::Stale } else { Outcome::NotDone(NotDone::NotSaved) });
            assert_eq!(f.ages.len(), 5, "{fault:?}: no item removed");
            if fault == Saved::Refused {
                assert_eq!((f.engine, f.mem.applied, f.mem.told), hold, "the earlier hold stands");
                assert_eq!(f.stored.retention_days, 300);
            } else {
                assert_eq!(f.stored.retention_days, 500, "the newer value stands");
            }
            assert!(!f.lowered_in_change);
            assert_clean(&f);
        }
    }

    #[test]
    fn an_offline_raise_back_to_the_applied_value_ends_the_hold_at_the_start() {
        // D, second scenario: held at 1000 with 90 stored; quit; 1000 stored again by hand; start; no page opened.
        let mut f = Fake::new(&AGES, days(1000));
        f.outside(days(90));
        assert!(f.is_held());
        f.engine = None;
        f.stored = days(1000);
        assert_eq!(f.restart(), Arrival::Applied);
        assert!(!f.is_held());
        assert_eq!(decode(f.disk.as_deref()).map(|r| r.told), Some(None), "the record no longer says held");
        f.check_reconciled("raise back");
        assert_clean(&f);
    }

    #[test]
    fn known_limit_a_history_change_alone_does_not_end_a_hold_until_the_next_reconcile() {
        // 10 lowered to 3 from outside, four items: one deleted in the history window, then a copy. Until a reconcile
        // the engine keeps four under 10: more items, never fewer.
        let ten = ClipSettings { max_items: 10, ..ClipSettings::default() };
        let three = ClipSettings { max_items: 3, ..ten };
        let mut f = Fake::new(&[1, 1, 1, 1], ten);
        assert_eq!(f.outside(three), Arrival::Held(1));
        f.ages.remove(0);
        f.ages.insert(0, 0);
        f.expire();
        assert_eq!(f.ages.len(), 4, "kept under 10 until a reconcile");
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
        assert_eq!(f.ages.len(), 5);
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
        assert_eq!(f.ages.len(), 5);
        let mut f = Fake::new(&AGES, days(400));
        f.answers = vec![false].into();
        assert_eq!(f.change(days(400), set_days(90), false, None), Outcome::Cancelled);
        assert_eq!((f.stored.retention_days, f.is_held(), f.ages.len()), (400, false, 5));
        assert!(f.saves.is_empty(), "nothing stored before the answer");
    }

    #[test]
    fn the_hold_ends_when_the_trim_is_confirmed() {
        let mut f = Fake::new(&AGES, days(400));
        f.outside(days(90));
        f.answers = vec![true].into();
        assert_eq!(f.change(days(90), |s| *s, true, None), Outcome::Applied(days(90)));
        assert_eq!((f.is_held(), f.ages.len()), (false, 0));
        assert!(f.saves.is_empty(), "整理 stores nothing");
        assert_eq!(decode(f.disk.as_deref()), Some(Record { applied: lim(&days(90)), told: None }));
        assert_clean(&f);
    }

    #[test]
    fn the_hold_ends_when_the_limits_go_back() {
        let mut f = Fake::new(&AGES, days(400));
        f.outside(days(90));
        assert_eq!(f.outside(days(400)), Arrival::Applied);
        assert_eq!((f.is_held(), f.ages.len(), f.mem.told), (false, 5, None));
        assert_clean(&f);
    }

    #[test]
    fn the_hold_ends_when_the_pending_count_falls_to_zero() {
        let mut f = Fake::new(&AGES, days(400));
        f.outside(days(90));
        f.ages.clear();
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
        assert_eq!(f.ages.len(), 5, "nothing removed");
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
        assert_eq!(f.ages.len(), 5, "nothing removed");
        assert_eq!(f.stored.retention_days, 3650, "the outside value stands");
        assert_eq!(f.engine.map(|r| r.retention_days), Some(3650), "and is reconciled at the end");
        assert!(f.saves.is_empty());
        assert_clean(&f);
    }

    #[test]
    fn a_count_that_moved_under_the_question_is_asked_again() {
        // A copy during a 10 to 3 question: seven named, eight by the time it is applied.
        let s = ClipSettings { max_items: 20, ..ClipSettings::default() };
        let three = |s: &ClipSettings| ClipSettings { max_items: 3, ..*s };
        let mut f = Fake::new(&[1; 10], s);
        f.answers = vec![true, true].into();
        f.during = Some(Box::new(|f: &mut Fake| f.ages.insert(0, 0)));
        assert_eq!(f.change(s, three, false, None), Outcome::Applied(three(&s)));
        assert_eq!(f.asked, [7, 8], "asked again with the new count");
        assert_eq!(f.ages.len(), 3);
        assert_clean(&f);
        // Cancelled the second time: the earlier stored settings are put back and nothing is removed.
        let mut f = Fake::new(&[1; 10], s);
        f.answers = vec![true, false].into();
        f.during = Some(Box::new(|f: &mut Fake| f.ages.insert(0, 0)));
        assert_eq!(f.change(s, three, false, None), Outcome::Cancelled);
        assert_eq!((f.ages.len(), f.stored.max_items, f.is_held()), (11, 20, false));
        // The put-back save fails: the new limits stay stored and held.
        let mut f = Fake::new(&[1; 10], s);
        f.answers = vec![true, false].into();
        f.during = Some(Box::new(|f: &mut Fake| f.ages.insert(0, 0)));
        f.saves_planned = vec![None, Some(Saved::Refused)].into();
        assert_eq!(f.change(s, three, false, None), Outcome::Waiting);
        assert_eq!((f.ages.len(), f.stored.max_items), (11, 3));
        assert!(f.is_held(), "held: 整理 applies it");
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
        assert_eq!((f.mem, f.engine, f.ages.len(), f.stored.retention_days), (hold.0, hold.1, 5, 90));
        // A page edit the engine refuses after it was stored: put back.
        let mut f = Fake::new(&AGES, days(400));
        f.answers = vec![true].into();
        f.refuse = false;
        f.during = Some(Box::new(|f: &mut Fake| f.refuse = true));
        assert_eq!(f.change(days(400), set_days(90), false, None), Outcome::NotDone(NotDone::Refused));
        assert_eq!((f.stored.retention_days, f.ages.len()), (400, 5));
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

    /// Runs one schedule; returns the steps taken.
    fn schedule(seed: u64, steps: usize) -> (Vec<String>, usize) {
        let mut r = Rng(seed | 1);
        let ages: Vec<u32> = {
            let mut a: Vec<u32> = (0..r.below(12)).map(|_| r.below(1500) as u32).collect();
            a.sort_unstable();
            a
        };
        let first = limits(&mut r, ClipSettings::default());
        let mut f = Fake::new(&ages, first);
        let mut log = Vec::new();
        let mut questions = 0;
        for i in 0..steps {
            // Faults for this step.
            f.record_fault = r.below(6) == 0;
            f.refuse = r.below(10) == 0;
            f.saves_planned = (0..2)
                .map(|_| match r.below(8) {
                    0 => Some(Saved::Stale),
                    1 => Some(Saved::Refused),
                    _ => None,
                })
                .collect();
            f.answers = (0..ROUNDS + 2).map(|_| r.coin()).collect();
            let during = r.below(5);
            let during_limits = limits(&mut r, f.stored);
            f.during = match during {
                0 => Some(Box::new(|f: &mut Fake| {
                    f.ages.insert(0, 0);
                    f.expire();
                })),
                1 => Some(Box::new(move |f: &mut Fake| {
                    f.outside(during_limits);
                })),
                2 => Some(Box::new(|f: &mut Fake| f.saves_planned = vec![Some(Saved::Refused)].into())),
                _ => None,
            };
            let what = r.below(13);
            let before_stored = f.stored;
            let step = match what {
                0 | 1 => {
                    let s = limits(&mut r, f.stored);
                    format!("outside {:?} -> {:?}", lim(&s), f.outside(s))
                }
                2..=4 => {
                    let s = limits(&mut r, f.stored);
                    let base = f.stored;
                    let out = f.change(base, move |b| lim(&s).on(*b), false, None);
                    questions += f.asked.len();
                    if !matches!(out, Outcome::Applied(_) | Outcome::Same) {
                        if f.lowered_in_change {
                            f.violations.push(format!("T4: {out:?} after the engine was lowered"));
                        }
                        let applied = f.applied();
                        // A raise stored and not yet in force (the engine refused or the record could not be written,
                        // and the put-back failed too) removes nothing: the next reconcile applies it.
                        let raised_only = lim(&f.stored).at_least(applied);
                        if !f.outside_in_change && f.stored != before_stored && !held(&f.stored, applied) && !raised_only {
                            f.violations.push(format!("T4: {out:?} left a third state"));
                        }
                    }
                    format!("edit {:?} -> {out:?}", lim(&s))
                }
                5 => {
                    let base = f.stored;
                    format!("tidy -> {:?}", f.change(base, |b| *b, true, None))
                }
                6 => {
                    let base = f.stored;
                    let s = limits(&mut r, base);
                    let n = f.engine.map(|_| f.removals(&s)).unwrap_or(0);
                    format!("agreed {:?} {n} -> {:?}", lim(&s), f.change(base, move |b| lim(&s).on(*b), false, Some(n)))
                }
                7 => format!("restart -> {:?}", f.restart()),
                8 => format!("refresh -> {:?}", f.refresh()),
                9 => {
                    f.ages.insert(0, 0);
                    f.expire();
                    "copy".to_string()
                }
                10 => {
                    if !f.ages.is_empty() {
                        let k = r.below(f.ages.len() as u64) as usize;
                        f.ages.remove(k);
                    }
                    "delete".to_string()
                }
                11 => {
                    let d = r.pick(&[1, 30, 400]);
                    for a in &mut f.ages {
                        *a += d;
                    }
                    f.expire();
                    format!("{d} days pass")
                }
                _ => match r.below(3) {
                    0 => {
                        f.disk = None;
                        "the record deleted by hand".to_string()
                    }
                    1 => {
                        f.disk = Some("{damaged".to_string());
                        "the record damaged".to_string()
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
            f.check(&label);
            // T3 where nothing was in the way: a fault-free reconcile.
            f.record_fault = false;
            f.refuse = false;
            if f.engine.is_some() && r.below(3) == 0 {
                f.refresh();
                f.check_reconciled(&label);
                f.check(&label);
            }
            log.push(label);
            if !f.violations.is_empty() {
                let mut out = f.violations.clone();
                out.push(format!("seed {seed}"));
                out.extend(log);
                return (out, questions);
            }
        }
        (Vec::new(), questions)
    }

    #[test]
    fn random_schedules_with_faults_keep_t1_to_t5() {
        let (runs, steps) = (3000u64, 60);
        let mut questions = 0;
        for seed in 1..=runs {
            let (bad, q) = schedule(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15), steps);
            assert!(bad.is_empty(), "{bad:#?}");
            questions += q;
        }
        assert!(questions > 1000, "the schedules asked questions ({questions})");
        println!("{runs} schedules of {steps} steps, {questions} questions");
    }
}
