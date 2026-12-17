//! The clipboard hold: 04-preferences' REQ-429 and SAFE-404 for 最大条数, 保留天数 and 图片总量上限, on every path.
//!
//! - H1: the engine's limits go down only through its one step (`set_settings_if`), which applies when the change
//!   removes nothing or exactly the count the person confirmed; another count is asked again.
//! - H2: stored limits that would remove items and arrive by any other path (a reset at start, an outside edit, a
//!   save of another field) are held: the file keeps them, the engine keeps what it ran on (raised where the file
//!   raises it), and the hold is kept in `clipboard-hold.json` so it survives a restart. It ends only by H1's step or
//!   when the stored limits remove nothing.
//! - H3: an unknown count, no engine or a refusal lowers nothing; success is said only after the engine took it.
//! - H4: a save is made under the generation of the snapshot it was checked against; a stale one is declined.
//!
//! The decisions are here, over a [`Host`], so a test can force any order of events; the app is the real host.

use ft_clip_core::settings::ClipSettings;
use serde::{Deserialize, Serialize};

/// The hold's file in the data folder. It is 04's own: not a settings file, not in a backup (REQ-433).
pub const FILE: &str = "clipboard-hold.json";

const FORMAT_VERSION: u32 = 1;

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

#[derive(Serialize, Deserialize)]
struct Stored {
    v: u32,
    held: Limits,
}

/// The file's text for a hold on `l`.
pub fn encode(l: Limits) -> String {
    serde_json::to_string_pretty(&Stored { v: FORMAT_VERSION, held: l }).expect("plain data serializes")
}

/// The hold a read of the file gives: `None` for no file, which is the normal start (nothing pending, the stored
/// settings pass through unchanged). A file that is there but cannot be read, is not this format or holds a value
/// out of range never lowers anything: it reads as a hold at the range maxima, since what the engine last ran on is
/// not known.
pub fn kept(read: Option<Result<String, ()>>) -> Option<Limits> {
    let text = match read? {
        Ok(t) => t,
        Err(()) => return Some(Limits::MAX),
    };
    let held = serde_json::from_str::<Stored>(&text).ok().filter(|s| s.v == FORMAT_VERSION).map(|s| s.held).filter(|l| l.in_range());
    Some(held.unwrap_or(Limits::MAX))
}

/// What the engine runs on for stored settings `stored` under hold `kept`: the stored settings, with each limit
/// raised to the held one. With no hold, `stored` unchanged.
pub fn view(stored: ClipSettings, kept: Option<Limits>) -> ClipSettings {
    match kept {
        None => stored,
        Some(k) => k.raise(Limits::of(&stored)).on(stored),
    }
}

/// How a save went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Saved {
    Done,
    /// A value was accepted after the generation the save was made under.
    Stale,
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
    fn save(&mut self, s: ClipSettings, generation: u64) -> Saved;
    fn kept(&self) -> Option<Limits>;
    /// Keeps the hold (`Some`, written to [`FILE`]) or ends it (`None`, the file removed).
    fn keep(&mut self, k: Option<Limits>);
    /// A hold began on a path the person did not take part in: they are told.
    fn tell(&mut self, n: usize);
}

/// What came of stored settings reaching the engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrival {
    /// The engine runs on them; no hold.
    Applied,
    /// They would remove `n` items: held.
    Held(usize),
    /// No engine: nothing applied; the attachment applies them.
    NoEngine,
    /// The engine refused: nothing changed.
    Refused,
}

/// Stored settings `stored` reached the app by a path that is not the confirmed step (H2): applied when they remove
/// nothing, else held. The hold is written before the engine is touched, so a restart in between still holds.
pub fn arrive(host: &mut impl Host, stored: ClipSettings) -> Arrival {
    let Some(running) = host.running() else { return Arrival::NoEngine };
    let kept = host.kept();
    match host.apply_if(stored, 0) {
        Some(Ok(())) => {
            if kept.is_some() {
                host.keep(None);
            }
            Arrival::Applied
        }
        Some(Err(n)) => {
            let hold = Limits::of(&running).raise(Limits::of(&stored));
            if kept != Some(hold) {
                host.keep(Some(hold));
            }
            if kept.is_none() {
                host.tell(n);
            }
            // At or above every limit it runs on: this step removes nothing (items already due went by 02's own
            // rule, as at every read). Should it count something, it does not apply and the engine keeps its limits.
            let _ = host.apply_if(hold.on(stored), 0);
            Arrival::Held(n)
        }
        None => Arrival::Refused,
    }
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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Applied(ClipSettings),
    /// Nothing to change.
    Same,
    Cancelled,
    /// The stored settings were no longer the ones the change was made on: declined, nothing written (H4).
    Stale,
    NotDone(NotDone),
}

/// How many times a count may move under a question before the change gives up.
const ROUNDS: usize = 4;

/// One change the person made, `edit` over the stored settings they saw (`base`), through H1's step. `agreed` is a
/// count the person already confirmed elsewhere (PR 10's import or restore); it is asked again only if the count
/// moved. A change that leaves the three limits as they are runs on the held view, and does not end a hold;
/// `tidy` (按当前设置整理历史) applies the stored limits as they are.
pub fn change(host: &mut impl Host, base: ClipSettings, edit: impl Fn(&ClipSettings) -> ClipSettings, tidy: bool, mut agreed: Option<usize>) -> Outcome {
    for _ in 0..ROUNDS {
        let Some((cur, generation)) = host.latest() else { return Outcome::NotDone(NotDone::NotSaved) };
        if cur != base {
            return Outcome::Stale;
        }
        let new = edit(&cur);
        let kept = host.kept();
        let lowers = tidy || Limits::of(&new) != Limits::of(&cur);
        if new == cur && !(tidy && kept.is_some()) {
            return Outcome::Same;
        }
        // What the engine is to run on after the change.
        let target = if lowers { new } else { view(new, kept) };
        let n = match host.count(target) {
            Some(n) => n,
            // Unknown: only a change that lowers nothing the engine could be running on is made.
            None if Limits::of(&target).at_least(Limits::of(&view(cur, kept))) => {
                return save_then(host, cur, new, generation);
            }
            None => return Outcome::NotDone(NotDone::Unknown),
        };
        if n > 0 && agreed != Some(n) {
            if !host.ask(n) {
                return Outcome::Cancelled;
            }
            // The question let other events in: look again before applying.
            agreed = Some(n);
            continue;
        }
        match host.apply_if(target, n) {
            None => return Outcome::NotDone(NotDone::Refused),
            Some(Err(_)) => {
                agreed = None;
                continue;
            }
            Some(Ok(())) => {}
        }
        return save_then(host, cur, new, generation);
    }
    Outcome::NotDone(NotDone::Busy)
}

/// Saves `new` under `generation`, then lets it arrive. A save that does not go through puts the engine back on what
/// the stored settings give, the hold as it was (H3, H4).
fn save_then(host: &mut impl Host, cur: ClipSettings, new: ClipSettings, generation: u64) -> Outcome {
    if new != cur {
        match host.save(new, generation) {
            Saved::Done => {}
            Saved::Stale => {
                restore(host);
                return Outcome::Stale;
            }
            Saved::Refused => {
                restore(host);
                return Outcome::NotDone(NotDone::NotSaved);
            }
        }
    }
    let _ = arrive(host, new);
    Outcome::Applied(new)
}

fn restore(host: &mut impl Host) {
    if let Some((stored, _)) = host.latest() {
        let _ = arrive(host, stored);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What arrives while a question is open.
    type During = Box<dyn FnOnce(&mut Fake)>;

    /// An engine of items by age in days, newest first, and a store with a generation.
    struct Fake {
        ages: Vec<u32>,
        running: Option<ClipSettings>,
        stored: ClipSettings,
        generation: u64,
        kept: Option<Limits>,
        /// The answers the person gives, in order; a question with none left panics.
        answers: Vec<bool>,
        asked: Vec<usize>,
        told: Vec<usize>,
        /// Run once, inside the next question: what arrives while it is open.
        during: Option<During>,
        save_result: Option<Saved>,
        refuse: bool,
        saves: Vec<ClipSettings>,
    }

    fn days(d: u32) -> ClipSettings {
        ClipSettings { retention_days: d, ..ClipSettings::default() }
    }

    impl Fake {
        fn new(ages: &[u32], stored: ClipSettings) -> Fake {
            Fake {
                ages: ages.to_vec(),
                running: Some(stored),
                stored,
                generation: 1,
                kept: None,
                answers: Vec::new(),
                asked: Vec::new(),
                told: Vec::new(),
                during: None,
                save_result: None,
                refuse: false,
                saves: Vec::new(),
            }
        }

        fn removals(&self, s: &ClipSettings) -> usize {
            self.ages.iter().enumerate().filter(|(i, a)| **a > s.retention_days || *i >= s.max_items as usize).count()
        }

        /// An outside edit, accepted.
        fn outside(&mut self, s: ClipSettings) -> Arrival {
            self.stored = s;
            self.generation += 1;
            arrive(self, s)
        }
    }

    impl Host for Fake {
        fn latest(&mut self) -> Option<(ClipSettings, u64)> {
            Some((self.stored, self.generation))
        }
        fn running(&mut self) -> Option<ClipSettings> {
            self.running
        }
        fn count(&mut self, s: ClipSettings) -> Option<usize> {
            self.running.map(|_| self.removals(&s))
        }
        fn ask(&mut self, n: usize) -> bool {
            self.asked.push(n);
            if let Some(f) = self.during.take() {
                f(self);
            }
            assert!(!self.answers.is_empty(), "an unexpected question naming {n}");
            self.answers.remove(0)
        }
        fn apply_if(&mut self, s: ClipSettings, agreed: usize) -> Option<Result<(), usize>> {
            self.running?;
            if self.refuse {
                return None;
            }
            let n = self.removals(&s);
            if n != 0 && n != agreed {
                return Some(Err(n));
            }
            let keep: Vec<u32> = self.ages.iter().enumerate().filter(|(i, a)| **a <= s.retention_days && *i < s.max_items as usize).map(|(_, a)| *a).collect();
            self.ages = keep;
            self.running = Some(s);
            Some(Ok(()))
        }
        fn save(&mut self, s: ClipSettings, generation: u64) -> Saved {
            if let Some(r) = self.save_result.take() {
                if r == Saved::Stale {
                    // Another value was accepted first.
                    self.stored = days(500);
                    self.generation += 1;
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
        fn kept(&self) -> Option<Limits> {
            self.kept
        }
        fn keep(&mut self, k: Option<Limits>) {
            self.kept = k;
        }
        fn tell(&mut self, n: usize) {
            self.told.push(n);
        }
    }

    const AGES: [u32; 5] = [400, 400, 400, 400, 400];

    fn set_days(d: u32) -> impl Fn(&ClipSettings) -> ClipSettings {
        move |s| ClipSettings { retention_days: d, ..*s }
    }

    #[test]
    fn a_normal_start_passes_through_and_nothing_is_kept() {
        assert_eq!(kept(None), None, "no file: nothing pending");
        let s = ClipSettings::default();
        assert_eq!(view(s, None), s);
        let mut f = Fake::new(&[1, 2], s);
        assert_eq!(arrive(&mut f, s), Arrival::Applied);
        assert_eq!(f.kept, None);
        assert!(f.told.is_empty());
    }

    #[test]
    fn a_damaged_unreadable_or_foreign_hold_file_holds_at_the_maxima() {
        assert_eq!(kept(Some(Err(()))), Some(Limits::MAX), "unreadable");
        assert_eq!(kept(Some(Ok("{not json".into()))), Some(Limits::MAX), "damaged");
        assert_eq!(kept(Some(Ok(r#"{"v":2,"held":{"max_items":5,"retention_days":5,"image_total":5}}"#.into()))), Some(Limits::MAX), "another format");
        assert_eq!(kept(Some(Ok(r#"{"v":1,"held":{"max_items":0,"retention_days":5,"image_total":5}}"#.into()))), Some(Limits::MAX), "out of range");
        let l = Limits { max_items: 100, retention_days: 3650, image_total: 1 << 30 };
        assert_eq!(kept(Some(Ok(encode(l)))), Some(l), "a good file round-trips");
        // Whatever the file says, the view never goes below the stored settings.
        let low = ClipSettings { max_items: 10, retention_days: 1, ..ClipSettings::default() };
        for k in [Limits::MAX, l] {
            assert!(Limits::of(&view(low, Some(k))).at_least(Limits::of(&low)));
            assert!(Limits::of(&view(low, Some(k))).at_least(k));
        }
    }

    #[test]
    fn an_outside_edit_to_3650_then_to_90_is_held_and_asked() {
        let mut f = Fake::new(&AGES, days(400));
        assert_eq!(f.outside(days(3650)), Arrival::Applied, "raising removes nothing");
        assert_eq!(f.kept, None);
        assert_eq!(f.outside(days(90)), Arrival::Held(5));
        assert_eq!(f.ages.len(), 5, "nothing removed");
        assert_eq!(f.kept.map(|k| k.retention_days), Some(3650), "the engine keeps what it ran on");
        assert_eq!(f.running.map(|r| r.retention_days), Some(3650));
        assert_eq!(f.stored.retention_days, 90, "the file keeps its value");
        assert_eq!(f.told, [5], "the person is told");
    }

    #[test]
    fn a_save_of_another_field_while_held_stays_held_and_survives_a_restart() {
        let mut f = Fake::new(&AGES, days(400));
        f.outside(days(90));
        let hold = f.kept;
        // A 记录 save rewrites the file with the stored limits as they are.
        let out = change(&mut f, days(90), |s| ClipSettings { record: !s.record, ..*s }, false, None);
        assert!(matches!(out, Outcome::Applied(_)), "{out:?}");
        assert!(f.asked.is_empty(), "no question for 记录");
        assert_eq!(f.kept, hold, "still held");
        assert_eq!(f.ages.len(), 5);
        // A restart: the engine starts on the view of the file under the kept hold.
        let restarted = view(f.stored, f.kept);
        assert_eq!(restarted.retention_days, 400, "the restart runs what was run on");
        f.running = Some(restarted);
        let stored = f.stored;
        assert_eq!(arrive(&mut f, stored), Arrival::Held(5));
        assert_eq!(f.ages.len(), 5, "nothing removed after the restart");
    }

    #[test]
    fn cancel_leaves_everything_and_the_hold_stays() {
        let mut f = Fake::new(&AGES, days(400));
        f.outside(days(90));
        let before = (f.kept, f.running, f.stored, f.generation);
        f.answers = vec![false];
        assert_eq!(change(&mut f, days(90), |s| *s, true, None), Outcome::Cancelled);
        assert_eq!(f.asked, [5]);
        assert_eq!((f.kept, f.running, f.stored, f.generation), before);
        assert_eq!(f.ages.len(), 5);
        // A page edit lowering a limit, cancelled: nothing saved either.
        let mut f = Fake::new(&AGES, days(400));
        f.answers = vec![false];
        assert_eq!(change(&mut f, days(400), set_days(90), false, None), Outcome::Cancelled);
        assert_eq!((f.stored.retention_days, f.kept, f.ages.len()), (400, None, 5));
    }

    #[test]
    fn the_hold_file_goes_when_the_trim_is_confirmed() {
        let mut f = Fake::new(&AGES, days(400));
        f.outside(days(90));
        f.answers = vec![true];
        assert_eq!(change(&mut f, days(90), |s| *s, true, None), Outcome::Applied(days(90)));
        assert_eq!((f.kept, f.ages.len()), (None, 0));
        assert!(f.saves.is_empty(), "整理 writes nothing");
    }

    #[test]
    fn the_hold_file_goes_when_the_limits_go_back() {
        let mut f = Fake::new(&AGES, days(400));
        f.outside(days(90));
        assert_eq!(f.outside(days(400)), Arrival::Applied);
        assert_eq!((f.kept, f.ages.len()), (None, 5));
    }

    #[test]
    fn the_hold_file_goes_when_the_pending_count_falls_to_zero() {
        let mut f = Fake::new(&AGES, days(400));
        f.outside(days(90));
        // The person cleared the history meanwhile.
        f.ages.clear();
        let stored = f.stored;
        assert_eq!(arrive(&mut f, stored), Arrival::Applied);
        assert_eq!(f.kept, None);
        assert_eq!(f.running.map(|r| r.retention_days), Some(90));
    }

    #[test]
    fn an_edit_arriving_while_the_question_is_open_is_declined() {
        let mut f = Fake::new(&AGES, days(400));
        f.answers = vec![true];
        f.during = Some(Box::new(|f: &mut Fake| {
            f.outside(days(3650));
        }));
        assert_eq!(change(&mut f, days(400), set_days(90), false, None), Outcome::Stale);
        assert_eq!(f.ages.len(), 5, "nothing removed");
        assert_eq!(f.stored.retention_days, 3650, "the outside value stands");
        assert!(f.saves.is_empty());
    }

    #[test]
    fn a_count_that_moved_under_the_question_is_asked_again() {
        // A copy during a 10 to 3 question: seven named, eight by the time it is answered.
        let s = ClipSettings { max_items: 20, ..ClipSettings::default() };
        let mut f = Fake::new(&[1; 10], s);
        f.answers = vec![true, true];
        f.during = Some(Box::new(|f: &mut Fake| f.ages.insert(0, 0)));
        let three = |s: &ClipSettings| ClipSettings { max_items: 3, ..*s };
        assert_eq!(change(&mut f, s, three, false, None), Outcome::Applied(three(&s)));
        assert_eq!(f.asked, [7, 8], "asked again with the new count");
        assert_eq!(f.ages.len(), 3);
        // Cancelled the second time: nothing.
        let mut f = Fake::new(&[1; 10], s);
        f.answers = vec![true, false];
        f.during = Some(Box::new(|f: &mut Fake| f.ages.insert(0, 0)));
        assert_eq!(change(&mut f, s, three, false, None), Outcome::Cancelled);
        assert_eq!((f.ages.len(), f.stored.max_items), (11, 20));
    }

    #[test]
    fn with_no_engine_a_lowering_is_not_done_and_a_raise_is_saved() {
        let mut f = Fake::new(&AGES, days(400));
        f.running = None;
        assert_eq!(change(&mut f, days(400), set_days(90), false, None), Outcome::NotDone(NotDone::Unknown));
        assert_eq!(f.stored.retention_days, 400);
        assert_eq!(change(&mut f, days(400), set_days(1000), false, None), Outcome::Applied(days(1000)));
        assert_eq!(f.stored.retention_days, 1000);
        assert_eq!(arrive(&mut f, days(10)), Arrival::NoEngine);
    }

    #[test]
    fn a_refused_removal_keeps_the_hold_and_the_old_values() {
        let mut f = Fake::new(&AGES, days(400));
        f.outside(days(90));
        let hold = f.kept;
        f.refuse = true;
        f.answers = vec![true];
        assert_eq!(change(&mut f, days(90), |s| *s, true, None), Outcome::NotDone(NotDone::Refused));
        assert_eq!((f.kept, f.ages.len(), f.stored.retention_days), (hold, 5, 90));
    }

    #[test]
    fn a_stale_save_is_declined_and_the_engine_follows_the_file() {
        let mut f = Fake::new(&AGES, days(400));
        f.answers = vec![true];
        f.save_result = Some(Saved::Stale);
        assert_eq!(change(&mut f, days(400), set_days(300), false, None), Outcome::Stale);
        assert_eq!(f.stored.retention_days, 500, "the newer accepted value is not overwritten");
        assert_eq!(f.running.map(|r| r.retention_days), Some(500), "the engine runs on it");
        // A store that refuses: nothing saved, the engine back on the stored value.
        let mut f = Fake::new(&[1, 2], days(400));
        f.save_result = Some(Saved::Refused);
        assert_eq!(change(&mut f, days(400), set_days(300), false, None), Outcome::NotDone(NotDone::NotSaved));
        assert_eq!((f.stored.retention_days, f.running.map(|r| r.retention_days)), (400, Some(400)));
    }

    #[test]
    fn a_save_under_an_old_generation_is_stale() {
        let mut f = Fake::new(&[1], days(400));
        // The snapshot the change was checked against is generation 1; a value accepted after it makes the save stale.
        assert_eq!(f.save(days(300), 0), Saved::Stale);
        assert_eq!(f.stored.retention_days, 400);
    }

    #[test]
    fn an_agreed_count_from_elsewhere_applies_without_asking_unless_it_moved() {
        let mut f = Fake::new(&AGES, days(400));
        assert_eq!(change(&mut f, days(400), set_days(90), false, Some(5)), Outcome::Applied(days(90)));
        assert!(f.asked.is_empty());
        let mut f = Fake::new(&AGES, days(400));
        f.answers = vec![false];
        assert_eq!(change(&mut f, days(400), set_days(90), false, Some(4)), Outcome::Cancelled);
        assert_eq!(f.asked, [5], "the count moved: asked again");
    }
}
