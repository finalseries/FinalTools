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
//!   person just confirmed. The engine starts on the higher of asked and the recorded applied bounds ([`start`]), so a
//!   start never lowers anything; the record is written first when the start is above it. A raise is recorded before
//!   the engine runs on it, a lowering after. A write of the record that fails removes the file (S1): absent is the
//!   safe state, so a failed write never leaves an older, lower record to be believed at the next start.
//! - T2: an unknown record (missing, unreadable, damaged, another format, out of range) is the range maxima when a
//!   history is there; with the history folder verified absent (a first run, S2) the start is asked, whatever record
//!   survives.
//! - T3: [`reconcile`] makes asked and applied agree where that removes nothing, and holds otherwise. A failed write
//!   of the record is tried again at the next reconcile.
//! - T4: no item is removed unless the count was zero or the person confirmed that count, and no lowering reaches the
//!   engine when the save was refused or stale at the call ([`change`] stores before it lowers). After a change that
//!   did not apply, asked is as before or held, or (a raise whose record write failed and whose put-back was refused)
//!   stored and not in force, the engine's limits unchanged. A save the store accepted and its writer later failed to
//!   put on disk is the writer's limit: the confirmed removal stands, and the next start runs the older, higher value.
//! - T5: asked equal to the recorded applied bounds starts as 02 always did: ordinary expiry, no question, no notice.
//!
//! The record's fault model (S1, final): a start never runs the engine below what it last ran on, and nothing is
//! removed without a zero count or a confirmed count, across any order of stops, outside edits of `clipboard.json`,
//! failed reads and failed writes of the record. Excluded, the one named limit: a record file that can be neither
//! written nor removed for the rest of a run in which the engine ran above it, and that is readable again at a later
//! start. Also outside the model: `clipboard-hold.json` edited by hand.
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

/// The start (R1, S2): what the engine starts on for stored settings `stored`, the record as read at this start
/// (`None`: not known), and whether a history store is there; and the record to write before the engine starts
/// whenever it differs from the one read. With no history store (verified absent: a first run, whatever record
/// survives from a run that stopped before the store was made) the start is asked and nothing is told, so copies taken
/// before the first reconcile cannot make a false hold. Otherwise the engine starts on the higher of asked and applied
/// in each bound, so a start never lowers anything and a raise stored but not yet in force comes into force; an
/// unknown record is the range maxima (T2).
pub fn start(stored: ClipSettings, read: Option<Record>, history: bool) -> (ClipSettings, Record) {
    if !history {
        return (stored, Record { applied: Limits::of(&stored), told: None });
    }
    let applied = read.map_or(Limits::MAX, |r| r.applied);
    let l = applied.raise(Limits::of(&stored));
    (l.on(stored), Record { applied: l, told: read.and_then(|r| r.told) })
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
    /// Sets the record and writes [`FILE`]; false when the write failed, and then the file is removed (S1)
    /// ([`Host::written`] is false until a later write succeeds).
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
    // Stored first: no lowering reaches the engine when the save was refused or stale (T4).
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
mod tests;
