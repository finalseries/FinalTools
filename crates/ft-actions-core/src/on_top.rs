//! Which windows this program keeps over the others (REQ-361 to REQ-367), decided with no call to the system: [`Desk`]
//! makes those.
//!
//! A window is asked to change and answers later, because its own program may be busy: [`OnTop::toggle`] and
//! [`OnTop::unpin_all`] ask, and [`OnTop::answer`] reads what became of it once the caller has waited.

use crate::action::Failure;

/// A window, told from a later one that the system gave the same handle (SAFE-313).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    pub window: isize,
    pub process: u32,
    pub thread: u32,
    /// When its process started, as the system counts it. A process id is given out again too.
    pub started: u64,
}

/// What the system says of a window and is asked to do with it.
pub trait Desk {
    /// The window this handle names now; `None` when it names none.
    fn target(&self, window: isize) -> Option<Target>;
    /// Whether it is over the others, whoever put it there.
    fn is_on_top(&self, window: isize) -> bool;
    /// Asks for it to be over the others, or not. Returns at once, perhaps before it is.
    fn ask(&mut self, window: isize, on: bool) -> Result<(), Failure>;
}

/// How what was asked with a ticket went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// This window is over the others now (`on`), or no longer is.
    Changed { window: isize, on: bool },
    /// So many windows are no longer kept on top, and so many still are though they were asked.
    Unpinned { done: usize, stuck: usize },
    /// The same window was asked for something else since: that one's answer counts.
    TakenBack,
    Failed(Failure),
}

struct Asked {
    ticket: u64,
    what: What,
}

enum What {
    One(Target, bool),
    All(Vec<Target>),
}

/// The windows this program put on top and has not let go, oldest first, and what is being waited for.
#[derive(Default)]
pub struct OnTop {
    ours: Vec<Target>,
    asked: Vec<Asked>,
}

impl OnTop {
    pub const fn new() -> OnTop {
        OnTop { ours: Vec::new(), asked: Vec::new() }
    }

    /// The windows kept on top, those among them that have yet to answer.
    pub fn windows(&self) -> impl Iterator<Item = Target> + '_ {
        self.ours.iter().copied()
    }

    /// What the last thing still waited for will make of `target`.
    fn awaited(&self, target: Target) -> Option<bool> {
        self.asked.iter().rev().find_map(|a| match &a.what {
            What::One(t, on) => (*t == target).then_some(*on),
            What::All(all) => all.contains(&target).then_some(false),
        })
    }

    fn keep(&mut self, target: Target) {
        // A window that is gone had this handle before.
        self.ours.retain(|t| t.window != target.window);
        self.ours.push(target);
    }

    fn drop_it(&mut self, target: Target) {
        self.ours.retain(|t| *t != target);
    }

    /// REQ-361: asks for `window` to be over the others, or not when it is already, whoever put it there. What was
    /// asked; `answer` with this ticket says what became of it.
    pub fn toggle(&mut self, desk: &mut impl Desk, ticket: u64, window: isize) -> Result<bool, Failure> {
        let target = desk.target(window).ok_or(Failure::NoWindow)?;
        // A second press before the first was answered takes that back.
        let on = !self.awaited(target).unwrap_or_else(|| desk.is_on_top(window));
        desk.ask(window, on)?;
        if on {
            // From here, so that a program that ends before the answer lets it go as well.
            self.keep(target);
        }
        self.asked.push(Asked { ticket, what: What::One(target, on) });
        Ok(on)
    }

    /// REQ-363: asks for every window this program keeps on top to be let go. False when there is none.
    pub fn unpin_all(&mut self, desk: &mut impl Desk, ticket: u64) -> bool {
        let held = self.held(desk);
        for t in &held {
            // One that refuses stays there, and is told of with the answer.
            let _ = desk.ask(t.window, false);
        }
        self.ours.clone_from(&held);
        let any = !held.is_empty();
        if any {
            self.asked.push(Asked { ticket, what: What::All(held) });
        }
        any
    }

    /// Those of its windows that are still the same windows, and on top or yet to answer.
    fn held(&self, desk: &impl Desk) -> Vec<Target> {
        let held = |t: &Target| desk.target(t.window) == Some(*t) && (self.awaited(*t).is_some() || desk.is_on_top(t.window));
        self.ours.iter().copied().filter(held).collect()
    }

    /// The windows that `ticket` waits for, and what they are to be.
    pub fn waits_for(&self, ticket: u64) -> Option<(Vec<isize>, bool)> {
        self.asked.iter().find(|a| a.ticket == ticket).map(|a| match &a.what {
            What::One(t, on) => (vec![t.window], *on),
            What::All(all) => (all.iter().map(|t| t.window).collect(), false),
        })
    }

    /// What became of what was asked with `ticket`, by how the windows are now (REQ-367). One that did not do it is asked
    /// to stay as it was: the system may still come to what it was asked before. `None` for any other ticket.
    pub fn answer(&mut self, desk: &mut impl Desk, ticket: u64) -> Option<Answer> {
        let at = self.asked.iter().position(|a| a.ticket == ticket)?;
        let what = self.asked.remove(at).what;
        Some(match what {
            What::One(target, on) => {
                let window = target.window;
                if desk.target(window) != Some(target) {
                    self.drop_it(target);
                    return Some(Answer::Failed(Failure::NoWindow));
                }
                if self.awaited(target).is_some() {
                    return Some(Answer::TakenBack);
                }
                let now = desk.is_on_top(window);
                if now != on {
                    let _ = desk.ask(window, now);
                }
                if !now {
                    self.drop_it(target);
                }
                if now == on { Answer::Changed { window, on } } else { Answer::Failed(Failure::Refused) }
            }
            What::All(all) => {
                let (mut done, mut stuck) = (0, 0);
                for t in all {
                    if desk.target(t.window) != Some(t) {
                        self.drop_it(t);
                    } else if desk.is_on_top(t.window) {
                        stuck += 1;
                    } else {
                        done += 1;
                        if self.awaited(t).is_none() {
                            self.drop_it(t);
                        }
                    }
                }
                Answer::Unpinned { done, stuck }
            }
        })
    }

    /// The system says that `window` was closed: whatever has its handle next is another one.
    pub fn closed(&mut self, window: isize) {
        self.ours.retain(|t| t.window != window);
    }

    /// The order of the windows changed: one that is not on top any more, with nothing waited for, was let go by
    /// somebody else. Whether there was one.
    pub fn reordered(&mut self, desk: &impl Desk) -> bool {
        let held = self.held(desk);
        let lost = held.len() != self.ours.len();
        self.ours = held;
        lost
    }

    /// REQ-366: the program ends, and lets go of every window it keeps on top.
    pub fn release(&mut self, desk: &mut impl Desk) {
        for t in self.held(desk) {
            let _ = desk.ask(t.window, false);
        }
        *self = OnTop::default();
    }
}
