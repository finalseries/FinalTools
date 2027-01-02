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
    One(Target, bool, Since),
    All(Vec<(Target, Since)>),
}

/// What happened to a window between what was asked of it and the answer.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Since {
    Nothing,
    /// It was asked for something else, and only that counts, whichever wait ends first.
    AskedAgain,
    /// It closed. Whatever has its handle now was asked nothing.
    Closed,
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

    /// Every window that an answer is still to come from, with what it is to be.
    fn live(&self) -> impl Iterator<Item = (Target, bool)> + '_ {
        self.asked.iter().flat_map(|a| {
            let (one, all) = match &a.what {
                What::One(t, on, since) => (Some((*t, *on, *since)), &[][..]),
                What::All(all) => (None, &all[..]),
            };
            one.into_iter().chain(all.iter().map(|(t, since)| (*t, false, *since)))
        })
        .filter(|(_, _, since)| *since == Since::Nothing)
        .map(|(t, on, _)| (t, on))
    }

    /// The windows whose closing matters: those kept on top, and those that have yet to answer.
    pub fn followed(&self) -> impl Iterator<Item = Target> + '_ {
        self.windows().chain(self.live().map(|(t, _)| t))
    }

    /// What `target` is to be, while its answer is waited for.
    fn awaited(&self, target: Target) -> Option<bool> {
        self.live().find(|(t, _)| *t == target).map(|(_, on)| on)
    }

    /// What is still waited for from each window that `is` becomes `since`.
    fn mark(&mut self, is: impl Fn(&Target) -> bool, since: Since) {
        let mark = |t: &Target, was: &mut Since| {
            if *was == Since::Nothing && is(t) {
                *was = since;
            }
        };
        for a in &mut self.asked {
            match &mut a.what {
                What::One(t, _, was) => mark(t, was),
                What::All(all) => all.iter_mut().for_each(|(t, was)| mark(t, was)),
            }
        }
    }

    fn keep(&mut self, target: Target) {
        // A window that is gone had this handle before.
        self.ours.retain(|t| t.window != target.window);
        self.ours.push(target);
    }

    fn drop_it(&mut self, target: Target) {
        self.ours.retain(|t| *t != target);
    }

    /// REQ-361: asks for `target` to be over the others, or not when it is already, whoever put it there. What was
    /// asked; `answer` with this ticket says what became of it. `target` is the window as it was when the person chose it:
    /// nothing is asked of another one that has its handle by now.
    pub fn toggle(&mut self, desk: &mut impl Desk, ticket: u64, target: Target) -> Result<bool, Failure> {
        let window = target.window;
        if desk.target(window) != Some(target) {
            return Err(Failure::NoWindow);
        }
        // A second press before the first was answered takes that back.
        let on = !self.awaited(target).unwrap_or_else(|| desk.is_on_top(window));
        desk.ask(window, on)?;
        self.mark(|t| *t == target, Since::AskedAgain);
        if on {
            // From here, so that a program that ends before the answer lets it go as well.
            self.keep(target);
        }
        self.asked.push(Asked { ticket, what: What::One(target, on, Since::Nothing) });
        Ok(on)
    }

    /// REQ-363: asks for every window this program keeps on top to be let go. False when there is none.
    pub fn unpin_all(&mut self, desk: &mut impl Desk, ticket: u64) -> bool {
        let held = self.ask_held(desk);
        self.ours.clone_from(&held);
        let any = !held.is_empty();
        if any {
            self.mark(|t| held.contains(t), Since::AskedAgain);
            let what = What::All(held.into_iter().map(|t| (t, Since::Nothing)).collect());
            self.asked.push(Asked { ticket, what });
        }
        any
    }

    /// Whether one of its windows is still the same window, and on top or yet to answer.
    fn holds(&self, desk: &impl Desk, t: Target) -> bool {
        desk.target(t.window) == Some(t) && (self.awaited(t).is_some() || desk.is_on_top(t.window))
    }

    /// Asks all it holds to come down, each as soon as it was looked at: the next may take its time, and this one's handle
    /// could be another's by then. Those it asked; one that refuses stays there, and is told of with the answer.
    fn ask_held(&self, desk: &mut impl Desk) -> Vec<Target> {
        let mut held = self.ours.clone();
        held.retain(|t| {
            let holds = self.holds(desk, *t);
            if holds {
                let _ = desk.ask(t.window, false);
            }
            holds
        });
        held
    }

    /// The windows that `ticket` waits for, and what they are to be.
    pub fn waits_for(&self, ticket: u64) -> Option<(Vec<isize>, bool)> {
        self.asked.iter().find(|a| a.ticket == ticket).map(|a| match &a.what {
            What::One(t, on, _) => (vec![t.window], *on),
            What::All(all) => (all.iter().map(|(t, _)| t.window).collect(), false),
        })
    }

    /// What became of what was asked with `ticket`, by how the windows are now (REQ-367). One that did not do it is asked
    /// to stay as it was: the system may still come to what it was asked before. `None` for any other ticket.
    pub fn answer(&mut self, desk: &mut impl Desk, ticket: u64) -> Option<Answer> {
        let at = self.asked.iter().position(|a| a.ticket == ticket)?;
        let what = self.asked.remove(at).what;
        Some(match what {
            What::One(_, _, Since::AskedAgain) => Answer::TakenBack,
            // Forgotten when it closed. The same program may have a window with its handle again, which is not to be forgotten.
            What::One(_, _, Since::Closed) => Answer::Failed(Failure::NoWindow),
            What::One(target, ..) if desk.target(target.window) != Some(target) => {
                self.drop_it(target);
                Answer::Failed(Failure::NoWindow)
            }
            What::One(target, on, _) => {
                let window = target.window;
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
                let again = all.iter().any(|(_, since)| *since == Since::AskedAgain);
                for (t, _) in all.into_iter().filter(|(_, since)| *since == Since::Nothing) {
                    let same = desk.target(t.window) == Some(t);
                    if same && desk.is_on_top(t.window) {
                        stuck += 1;
                        continue;
                    }
                    done += usize::from(same);
                    self.drop_it(t);
                }
                if again && done + stuck == 0 { Answer::TakenBack } else { Answer::Unpinned { done, stuck } }
            }
        })
    }

    /// The system says that `window` was closed: whatever has its handle next is another one.
    pub fn closed(&mut self, window: isize) {
        self.ours.retain(|t| t.window != window);
        self.mark(|t| t.window == window, Since::Closed);
    }

    /// The order of the windows changed: one that is not on top any more, with nothing waited for, was let go by
    /// somebody else. Whether there was one.
    pub fn reordered(&mut self, desk: &impl Desk) -> bool {
        let held: Vec<Target> = self.windows().filter(|t| self.holds(desk, *t)).collect();
        let lost = held.len() != self.ours.len();
        self.ours = held;
        lost
    }

    /// REQ-366: the program ends, and lets go of every window it keeps on top. [`OnTop::still_there`] and
    /// [`OnTop::release_again`] look after those.
    pub fn release(&mut self, desk: &mut impl Desk) {
        let held = self.ask_held(desk);
        *self = OnTop { ours: Vec::new(), asked: held.into_iter().map(|t| Asked { ticket: 0, what: What::One(t, false, Since::Nothing) }).collect() };
    }

    /// Whether a window is still on top after [`OnTop::release`]. One that came down, closed or is another one is left alone
    /// from then on: who puts it on top later is somebody else.
    pub fn still_there(&mut self, desk: &impl Desk) -> bool {
        self.asked.retain(|a| is_there(desk, a).is_some());
        !self.asked.is_empty()
    }

    /// Asks those that are still there once more, each as soon as it was looked at.
    pub fn release_again(&mut self, desk: &mut impl Desk) {
        self.asked.retain(|a| {
            let there = is_there(desk, a);
            if let Some(t) = there {
                let _ = desk.ask(t.window, false);
            }
            there.is_some()
        });
    }
}

/// The window of `asked` while it has not done what the end of the program asked of it.
fn is_there(desk: &impl Desk, asked: &Asked) -> Option<Target> {
    match asked.what {
        What::One(t, _, Since::Nothing) if desk.target(t.window) == Some(t) && desk.is_on_top(t.window) => Some(t),
        _ => None,
    }
}
