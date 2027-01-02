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

/// Where a window is asked to go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum To {
    /// Over the others. Every window it owns goes there too, for it is always over its owner.
    Over,
    /// Not over the others any more, and nothing else with it.
    Under,
    /// The same, with its owners and every window they or it own.
    UnderWithOwners,
}

/// What the system says of a window and is asked to do with it.
pub trait Desk {
    /// The window this handle names now; `None` when it names none.
    fn target(&self, window: isize) -> Option<Target>;
    /// Whether it is over the others, whoever put it there.
    fn is_on_top(&self, window: isize) -> bool;
    /// The window that owns it.
    fn owner(&self, window: isize) -> Option<isize>;
    /// Every window it owns, itself or through another, each with its owner and after it.
    fn family(&self, window: isize) -> Vec<(Target, isize)>;
    /// Asks for it to go there. Returns at once, perhaps before it has.
    fn ask(&mut self, window: isize, to: To) -> Result<(), Failure>;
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
    /// `None` when nobody waits for it any more, and the system may still do it.
    ticket: Option<u64>,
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
    /// It did not take what it was asked: what it was asked before still counts.
    Refused,
    /// It was asked for something else, and only that counts, whichever wait ends first.
    AskedAgain,
    /// It closed. Whatever has its handle now was asked nothing.
    Closed,
}

impl Since {
    fn open(self) -> bool {
        matches!(self, Since::Nothing | Since::Refused)
    }
}

/// A window this program put on top.
struct Kept {
    target: Target,
    /// Those it owns that were on top before it, by themselves. They stay there when it comes down (SAFE-313).
    apart: Vec<Target>,
}

/// The windows this program put on top and has not let go, oldest first, and what is being waited for.
#[derive(Default)]
pub struct OnTop {
    ours: Vec<Kept>,
    asked: Vec<Asked>,
    /// The program ends: nothing is kept any more, and what is asked is to let go.
    ended: bool,
}

impl OnTop {
    pub const fn new() -> OnTop {
        OnTop { ours: Vec::new(), asked: Vec::new(), ended: false }
    }

    /// The windows kept on top, those among them that have yet to answer.
    pub fn windows(&self) -> impl Iterator<Item = Target> + '_ {
        self.ours.iter().filter(|_| !self.ended).map(|k| k.target)
    }

    /// Every window that something was asked of, with what it is to be.
    fn asked_of(&self) -> impl Iterator<Item = (Target, bool, Since)> + '_ {
        self.asked.iter().flat_map(|a| {
            let (one, all) = match &a.what {
                What::One(t, on, since) => (Some((*t, *on, *since)), &[][..]),
                What::All(all) => (None, &all[..]),
            };
            one.into_iter().chain(all.iter().map(|(t, since)| (*t, false, *since)))
        })
    }

    /// The windows whose closing matters: those kept on top with what is apart from them, and those that have yet to answer.
    pub fn followed(&self) -> impl Iterator<Item = Target> + '_ {
        let kept = self.ours.iter().filter(|_| !self.ended).flat_map(|k| std::iter::once(k.target).chain(k.apart.iter().copied()));
        kept.chain(self.asked_of().filter(|(.., since)| since.open()).map(|(t, ..)| t))
    }

    /// What `target` is to be, while its answer is waited for.
    fn awaited(&self, target: Target) -> Option<bool> {
        self.asked_of().find(|(t, _, since)| *t == target && *since == Since::Nothing).map(|(_, on, _)| on)
    }

    /// What is still waited for from each window that `is` becomes `since`.
    fn mark(&mut self, is: impl Fn(&Target) -> bool, since: Since) {
        let mark = |t: &Target, was: &mut Since| {
            if was.open() && is(t) {
                *was = since;
            }
        };
        for a in &mut self.asked {
            match &mut a.what {
                What::One(t, _, was) => mark(t, was),
                What::All(all) => all.iter_mut().for_each(|(t, was)| mark(t, was)),
            }
        }
        self.asked.retain(|a| a.ticket.is_some() || matches!(a.what, What::One(_, _, since) if since.open()));
    }

    fn kept(&self, target: Target) -> Option<&Kept> {
        self.ours.iter().find(|k| k.target == target)
    }

    fn drop_it(&mut self, target: Target) {
        self.ours.retain(|k| k.target != target);
    }

    /// Those that `target` owns and that are on top though it is not.
    fn apart(desk: &impl Desk, target: Target) -> Vec<Target> {
        let (mut apart, mut with) = (Vec::new(), Vec::new());
        for (t, owner) in desk.family(target.window) {
            if with.contains(&owner) {
                with.push(t.window);
            } else if desk.is_on_top(t.window) {
                with.push(t.window);
                apart.push(t);
            }
        }
        apart
    }

    /// Asks `target` to come down, and with it those it owns that are on top because of it. Those it asked besides.
    /// `sure`: it may not be on top yet, so neither are those.
    fn lower(&self, desk: &mut impl Desk, target: Target, sure: bool) -> Result<Vec<Target>, Failure> {
        let family = desk.family(target.window);
        if desk.target(target.window) != Some(target) {
            return Err(Failure::NoWindow);
        }
        desk.ask(target.window, To::Under)?;
        let apart = self.kept(target).map_or(&[][..], |k| &k.apart);
        let (mut stay, mut lowered) = (Vec::new(), Vec::new());
        for (t, owner) in family {
            if stay.contains(&owner) || apart.contains(&t) || self.kept(t).is_some() {
                stay.push(t.window);
            } else if (sure || desk.is_on_top(t.window)) && desk.target(t.window) == Some(t) && desk.ask(t.window, To::Under).is_ok() {
                lowered.push(t);
            }
        }
        Ok(lowered)
    }

    /// The owners of `window` that are on top, the nearest first. They keep it there as well.
    fn owners_on_top(desk: &impl Desk, window: isize) -> Vec<Target> {
        let owners = std::iter::successors(desk.owner(window), |w| desk.owner(*w)).take(100);
        owners.filter(|w| desk.is_on_top(*w)).filter_map(|w| desk.target(w)).collect()
    }

    /// REQ-361 and REQ-362: whether 窗口置顶 would put `target` on top now, or let it go.
    pub fn next(&self, desk: &impl Desk, target: Target) -> bool {
        // A second press before the first was answered takes that back.
        !self.awaited(target).unwrap_or_else(|| desk.is_on_top(target.window))
    }

    /// REQ-361: asks for `target` to be over the others, or not when it is already, whoever put it there. What was
    /// asked; `answer` with this ticket says what became of it. `target` is the window as it was when the person chose it:
    /// nothing is asked of another one that has its handle by now.
    pub fn toggle(&mut self, desk: &mut impl Desk, ticket: u64, target: Target) -> Result<bool, Failure> {
        if desk.target(target.window) != Some(target) {
            return Err(Failure::NoWindow);
        }
        let on = self.next(desk, target);
        if on {
            let apart = match self.kept(target) {
                // On its way down, it is not known any more which of them are on top by themselves.
                Some(k) if self.awaited(target).is_some() => k.apart.clone(),
                _ => Self::apart(desk, target),
            };
            if desk.target(target.window) != Some(target) {
                return Err(Failure::NoWindow);
            }
            desk.ask(target.window, To::Over)?;
            // From here, so that a program that ends before the answer lets it go as well. One that is gone had this handle.
            self.ours.retain(|k| k.target.window != target.window);
            self.ours.push(Kept { target, apart });
        } else {
            let owners = Self::owners_on_top(desk, target.window);
            if owners.iter().any(|o| self.kept(*o).is_none()) {
                // It cannot be under while its owner is over: they go together, as the system has it (REQ-365).
                desk.ask(target.window, To::UnderWithOwners)?;
            } else {
                for o in owners {
                    self.lower(desk, o, false)?;
                }
                self.lower(desk, target, self.awaited(target).is_some())?;
            }
        }
        self.mark(|t| *t == target, Since::AskedAgain);
        self.asked.push(Asked { ticket: Some(ticket), what: What::One(target, on, Since::Nothing) });
        Ok(on)
    }

    /// REQ-363: asks for every window this program keeps on top to be let go. False when there is none.
    pub fn unpin_all(&mut self, desk: &mut impl Desk, ticket: u64) -> bool {
        let (held, _) = self.ask_held(desk);
        let is = |t: &Target, since: Option<Since>| held.iter().any(|(h, s)| h == t && since.is_none_or(|since| since == *s));
        self.ours.retain(|k| is(&k.target, None));
        let any = !held.is_empty();
        if any {
            // What one that refused was asked before is still to come.
            self.mark(|t| is(t, Some(Since::Nothing)), Since::AskedAgain);
            self.asked.push(Asked { ticket: Some(ticket), what: What::All(held) });
        }
        any
    }

    /// Whether one of its windows is still the same window, and on top or yet to answer.
    fn holds(&self, desk: &impl Desk, t: Target) -> bool {
        desk.target(t.window) == Some(t) && (self.awaited(t).is_some() || desk.is_on_top(t.window))
    }

    /// Asks all it holds to come down, each as soon as it was looked at: the next may take its time, and this one's handle
    /// could be another's by then. Those it holds and how they took it; and those asked besides.
    fn ask_held(&self, desk: &mut impl Desk) -> (Vec<(Target, Since)>, Vec<Target>) {
        let (mut held, mut besides) = (Vec::new(), Vec::new());
        for t in self.ours.iter().map(|k| k.target) {
            // One whose owner somebody else put on top is there because of that by now, and goes when that goes.
            if !self.holds(desk, t) || Self::owners_on_top(desk, t.window).iter().any(|o| self.kept(*o).is_none()) {
                continue;
            }
            match self.lower(desk, t, self.awaited(t).is_some()) {
                Ok(lowered) => {
                    held.push((t, Since::Nothing));
                    besides.extend(lowered);
                }
                Err(Failure::NoWindow) => {}
                Err(_) => held.push((t, Since::Refused)),
            }
        }
        (held, besides)
    }

    /// The windows that `ticket` waits for, and what they are to be.
    pub fn waits_for(&self, ticket: u64) -> Option<(Vec<isize>, bool)> {
        self.asked.iter().find(|a| a.ticket == Some(ticket)).map(|a| match &a.what {
            What::One(t, on, _) => (vec![t.window], *on),
            What::All(all) => (all.iter().filter(|(_, since)| *since == Since::Nothing).map(|(t, _)| t.window).collect(), false),
        })
    }

    /// What became of what was asked with `ticket`, by how the windows are now (REQ-367). One that did not do it is asked
    /// to stay as it was: the system may still come to what it was asked before. `None` for any other ticket.
    pub fn answer(&mut self, desk: &mut impl Desk, ticket: u64) -> Option<Answer> {
        let at = self.asked.iter().position(|a| a.ticket == Some(ticket))?;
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
                match (on, now) {
                    (true, false) => match self.lower(desk, target, true) {
                        Ok(_) | Err(Failure::NoWindow) => self.drop_it(target),
                        // It may still go there, and is then to be let go of like the others.
                        Err(_) => self.asked.push(Asked { ticket: None, what: What::One(target, true, Since::Nothing) }),
                    },
                    (false, true) => {
                        let _ = desk.ask(window, To::Over);
                    }
                    (true, true) => {}
                    (false, false) => self.drop_it(target),
                }
                if now == on { Answer::Changed { window, on } } else { Answer::Failed(Failure::Refused) }
            }
            What::All(all) => {
                let (mut done, mut stuck) = (0, 0);
                let again = all.iter().any(|(_, since)| *since == Since::AskedAgain);
                for (t, since) in all.into_iter().filter(|(_, since)| since.open()) {
                    let same = desk.target(t.window) == Some(t);
                    if same && (desk.is_on_top(t.window) || since == Since::Refused && self.awaited(t).is_some()) {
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
        self.ours.retain(|k| k.target.window != window);
        for k in &mut self.ours {
            k.apart.retain(|t| t.window != window);
        }
        self.mark(|t| t.window == window, Since::Closed);
    }

    /// The order of the windows changed: one that is not on top any more, with nothing waited for, was let go by
    /// somebody else. Whether there was one.
    pub fn reordered(&mut self, desk: &impl Desk) -> bool {
        if self.ended {
            return false;
        }
        // One that nobody waited for any more came to it: it is like the others from here.
        self.asked.retain(|a| a.ticket.is_some() || matches!(a.what, What::One(t, ..) if !desk.is_on_top(t.window)));
        let held: Vec<Target> = self.windows().filter(|t| self.holds(desk, *t)).collect();
        let lost = held.len() != self.ours.len();
        self.ours.retain(|k| held.contains(&k.target));
        lost
    }

    /// REQ-366: the program ends, and lets go of every window it keeps on top. [`OnTop::still_there`] and
    /// [`OnTop::release_again`] look after those.
    pub fn release(&mut self, desk: &mut impl Desk) {
        let (held, besides) = self.ask_held(desk);
        let asked = held.into_iter().chain(besides.into_iter().map(|t| (t, Since::Nothing)));
        self.asked = asked.map(|(t, since)| Asked { ticket: None, what: What::One(t, false, since) }).collect();
        self.ended = true;
    }

    /// Whether a window is still on top after [`OnTop::release`]. One that came down, closed or is another one is left alone
    /// from then on: who puts it on top later is somebody else.
    pub fn still_there(&mut self, desk: &impl Desk) -> bool {
        self.asked.retain(|a| is_there(desk, a).is_some());
        !self.asked.is_empty()
    }

    /// Asks those that are still there once more, each as soon as it was looked at.
    pub fn release_again(&mut self, desk: &mut impl Desk) {
        for a in std::mem::take(&mut self.asked) {
            let Some((t, since)) = is_there(desk, &a) else { continue };
            let asked = |t, since| Asked { ticket: None, what: What::One(t, false, since) };
            // Those it owns were asked when it took it, and not before.
            let took = if since == Since::Refused { self.lower(desk, t, true) } else { desk.ask(t.window, To::Under).map(|()| Vec::new()) };
            self.asked.push(asked(t, if took.is_ok() { Since::Nothing } else { since }));
            self.asked.extend(took.into_iter().flatten().map(|t| asked(t, Since::Nothing)));
        }
    }
}

/// The window of `asked` while it has not done what the end of the program asked of it. One that refused may be on top yet.
fn is_there(desk: &impl Desk, asked: &Asked) -> Option<(Target, Since)> {
    match asked.what {
        What::One(t, _, since) if since.open() && desk.target(t.window) == Some(t) && (since == Since::Refused || desk.is_on_top(t.window)) => Some((t, since)),
        _ => None,
    }
}
