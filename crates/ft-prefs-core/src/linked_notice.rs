//! PR 5's `LinkedHeld` (S4, T2): `Held` with each notice's 快捷键 entry flag, in its own module so that
//! `notice.rs` is unchanged. It uses only `Held`'s public items.

use crate::notice::Held;

/// A hold of notices that also knows, notice by notice, which carry the 快捷键 entry (04's REQ-401 ③). It wraps
/// [`Held`] so each flag moves with its text: a notice placed during the hold and hidden since takes its own flag
/// with it, and the joined notice carries the entry when any part that survives does. Outside a hold the app keeps
/// the flag of the notice on screen beside its text, set by each placement and cleared when it hides.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LinkedHeld {
    held: Held,
    /// The flag of each notice placed during the hold and not hidden since, in step with `held`'s placed texts.
    placed: Vec<bool>,
    /// A held text carries the entry. Held texts are never hidden one by one: all of them go into the join.
    texts: bool,
}

impl LinkedHeld {
    pub fn new() -> LinkedHeld {
        LinkedHeld::default()
    }

    /// [`Held::place`], with whether this notice carries the entry.
    pub fn place(&mut self, text: &str, showing: &str, linked: bool) {
        if showing.is_empty() {
            self.placed.pop();
        }
        self.placed.push(linked);
        self.held.place(text, showing);
    }

    /// [`Held::push`], with whether this notice carries the entry.
    pub fn push(&mut self, text: String, linked: bool) {
        self.texts |= linked;
        self.held.push(text);
    }

    /// [`Held::release`], and whether the joined notice carries the entry: some notice placed and not hidden, or
    /// some held text, does. `None`: nothing new is placed, and the notice on screen keeps its own flag.
    pub fn release(mut self, showing: &str, report: Option<&str>) -> Option<(String, bool)> {
        if showing.is_empty() {
            self.placed.pop();
        }
        let linked = self.texts || self.placed.iter().any(|l| *l);
        self.held.release(showing, report).map(|text| (text, linked))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_entry_belongs_to_the_notice_placed() {
        // X's v2 `joined`: a linked notice placed during a hold and hidden, an ordinary one held, the hold released.
        let mut h = LinkedHeld::new();
        h.place("linked", "", true);
        h.push("ordinary".to_string(), false);
        assert_eq!(h.release("", None), Some(("ordinary".to_string(), false)), "the hidden notice took its entry with it");
        // Not hidden: both are joined, and the entry with them.
        let mut h = LinkedHeld::new();
        h.place("linked", "", true);
        h.push("ordinary".to_string(), false);
        assert_eq!(h.release("linked", None), Some(("linked ordinary".to_string(), true)));
        // A linked notice held, an ordinary one placed: the join carries the entry.
        let mut h = LinkedHeld::new();
        h.push("linked".to_string(), true);
        h.place("ordinary", "", false);
        assert_eq!(h.release("ordinary", None), Some(("ordinary linked".to_string(), true)));
        // A linked notice replaced by an ordinary one, both still to be read: joined, with the entry.
        let mut h = LinkedHeld::new();
        h.place("linked", "", true);
        h.place("ordinary", "linked", false);
        assert_eq!(h.release("ordinary", None), Some(("linked ordinary".to_string(), true)));
        // An ordinary notice placed and hidden, then a linked one: only the linked one is on screen, nothing new is
        // placed, and the notice on screen keeps its own flag.
        let mut h = LinkedHeld::new();
        h.place("ordinary", "", false);
        h.place("linked", "", true);
        assert_eq!(h.release("linked", None), None);
        // Nothing linked: no entry.
        let mut h = LinkedHeld::new();
        h.place("a", "", false);
        h.push("b".to_string(), false);
        assert_eq!(h.release("a", None), Some(("a b".to_string(), false)));
    }
}
