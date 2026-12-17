//! 移除全部失效项's check before it removes anything (REQ-426): at most one check at a time, and what its answer allows.
//!
//! 已失效 is 01's last check, which may be older than the confirm row. So the page checks the confirmed items' paths
//! again, off its thread, and acts on the answer only through [`Bulk::answer`]. The rules (B1 to B3):
//!
//! - an item is removed only if the check positively found its path absent, and only if nothing about the user items
//!   or their 已失效 marks changed since the check was started (the page's generation, bumped at every such change);
//! - an answer that cannot say (an error, an item not answered) removes nothing;
//! - at most one check is pending; it ends when its answer is taken, and when it is abandoned (the thread could not
//!   start, it ended without an answer, the page went).
//!
//! Pure: the page owns the thread, the channel and the generation; this decides.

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

/// What an answer allows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    /// Every confirmed item is surely absent and nothing changed since the check started: remove exactly these.
    Remove(Vec<EntryKey>),
    /// The check is current but not every item is absent: nothing is removed; 01's session takes these marks (true:
    /// the path exists) and the row asks again with the items failed then.
    AskAgain { marks: Vec<(EntryKey, bool)> },
    /// The check could not say for `unknown` items: nothing is removed; the marks it could give are taken.
    Unknown { marks: Vec<(EntryKey, bool)>, unknown: usize },
    /// The user items or their marks changed since the check started: the answer is dropped, nothing is removed, and
    /// the row asks again with the items failed now.
    Stale,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Pending {
    ticket: u64,
    generation: u64,
    keys: Vec<EntryKey>,
}

/// The one check 移除全部失效项 may have pending.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bulk {
    pending: Option<Pending>,
    tickets: u64,
}

impl Bulk {
    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }

    /// Starts a check of `keys` at `generation`; its ticket, or `None` when one is already pending (B2).
    pub fn start(&mut self, generation: u64, keys: Vec<EntryKey>) -> Option<u64> {
        if self.pending.is_some() {
            return None;
        }
        self.tickets += 1;
        self.pending = Some(Pending { ticket: self.tickets, generation, keys });
        Some(self.tickets)
    }

    /// Ends the pending check without an answer: nothing is removed.
    pub fn abandon(&mut self) {
        self.pending = None;
    }

    /// The answer of check `ticket`, taken at `generation_now`. `None` when it is not the pending check's (left
    /// alone); otherwise the pending check ends here and the decision says what may be done (B1).
    pub fn answer(&mut self, ticket: u64, answer: &[(EntryKey, Found)], generation_now: u64) -> Option<Decision> {
        if self.pending.as_ref().map(|p| p.ticket) != Some(ticket) {
            return None;
        }
        let p = self.pending.take()?;
        if p.generation != generation_now {
            return Some(Decision::Stale);
        }
        let found = |k: &EntryKey| answer.iter().find(|(a, _)| a == k).map_or(Found::Unknown, |(_, f)| *f);
        let mut marks = Vec::new();
        let mut unknown = 0;
        for k in &p.keys {
            match found(k) {
                Found::Absent => marks.push((k.clone(), false)),
                Found::Present => marks.push((k.clone(), true)),
                Found::Unknown => unknown += 1,
            }
        }
        Some(if unknown > 0 {
            Decision::Unknown { marks, unknown }
        } else if marks.iter().all(|(_, exists)| !exists) {
            Decision::Remove(p.keys)
        } else {
            Decision::AskAgain { marks }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn k(s: &str) -> EntryKey {
        EntryKey::new(format!("item|c:\\{s}"))
    }

    #[test]
    fn only_surely_absent_items_are_removed_and_only_those_confirmed() {
        let mut b = Bulk::default();
        let t = b.start(7, vec![k("a"), k("b")]).unwrap();
        let answer = [(k("a"), Found::Absent), (k("b"), Found::Absent), (k("other"), Found::Absent)];
        assert_eq!(b.answer(t, &answer, 7), Some(Decision::Remove(vec![k("a"), k("b")])));
        assert!(!b.pending(), "the answer ends the check");
    }

    #[test]
    fn an_item_that_came_back_removes_nothing_and_asks_again() {
        let mut b = Bulk::default();
        let t = b.start(1, vec![k("a"), k("b")]).unwrap();
        let d = b.answer(t, &[(k("a"), Found::Present), (k("b"), Found::Absent)], 1);
        assert_eq!(d, Some(Decision::AskAgain { marks: vec![(k("a"), true), (k("b"), false)] }));
    }

    /// The review's schedule: A and B confirmed; A restored, removed and added again with a pin and an alias before B's
    /// answer. Every one of those steps bumps the generation, so the answer, even one that says both absent, is stale
    /// and removes nothing: the replacement and its data survive.
    #[test]
    fn a_change_since_the_start_makes_the_answer_stale() {
        let mut b = Bulk::default();
        let t = b.start(10, vec![k("a"), k("b")]).unwrap();
        let generation_at_arrival = 10 + 3;
        assert_eq!(b.answer(t, &[(k("a"), Found::Absent), (k("b"), Found::Absent)], generation_at_arrival), Some(Decision::Stale));
        assert!(!b.pending());
    }

    /// An unreadable parent (or any error) is not absence: nothing is removed and the count is said.
    #[test]
    fn an_answer_that_cannot_say_removes_nothing() {
        let mut b = Bulk::default();
        let t = b.start(2, vec![k("a"), k("b"), k("c")]).unwrap();
        let d = b.answer(t, &[(k("a"), Found::Absent), (k("b"), Found::Unknown)], 2);
        assert_eq!(d, Some(Decision::Unknown { marks: vec![(k("a"), false)], unknown: 2 }), "b unknown, c not answered");
        assert_eq!(Found::of(Ok(false)), Found::Absent);
        assert_eq!(Found::of(Ok(true)), Found::Present);
        assert_eq!(Found::of(Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied))), Found::Unknown);
    }

    #[test]
    fn one_check_at_a_time_and_a_late_or_foreign_answer_is_left_alone() {
        let mut b = Bulk::default();
        let t = b.start(1, vec![k("a")]).unwrap();
        assert_eq!(b.start(1, vec![k("b")]), None, "a second start while one is pending is refused");
        assert_eq!(b.answer(t + 1, &[(k("a"), Found::Absent)], 1), None, "another ticket's answer is not this check's");
        assert!(b.pending(), "and leaves the pending check alone");
        b.abandon();
        assert!(!b.pending());
        assert_eq!(b.answer(t, &[(k("a"), Found::Absent)], 1), None, "an answer after the check was abandoned does nothing");
        let t2 = b.start(1, vec![k("a")]).unwrap();
        assert_ne!(t2, t, "a new check has a new ticket");
    }
}
