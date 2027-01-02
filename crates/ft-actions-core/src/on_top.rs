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
    /// Over the others, and nothing else with it: what it owns is under it until that is asked too.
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
    /// Every window it owns, itself or through another, each with its owner and after it, and otherwise the lowest first. All
    /// of them, or why that is not known.
    fn family(&self, window: isize) -> Result<Vec<(Target, isize)>, Failure>;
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
    /// 取消全部置顶, and not one window.
    all: bool,
    of: Vec<One>,
}

/// A window that was asked.
struct One {
    target: Target,
    on: bool,
    since: Since,
    /// Those that were asked to come down with it, because this program put them there with their owner, and how they took it.
    besides: Vec<(Target, Since)>,
    /// What was known to be on top by itself then.
    apart: Vec<Target>,
}

impl One {
    fn new(target: Target, on: bool, since: Since) -> One {
        One { target, on, since, besides: Vec::new(), apart: Vec::new() }
    }

    /// Each that was asked, with what it is to be.
    fn each(&self) -> impl Iterator<Item = (Target, bool, Since)> + '_ {
        std::iter::once((self.target, self.on, self.since)).chain(self.besides.iter().map(|(t, since)| (*t, false, *since)))
    }
}

impl Asked {
    /// Nobody waits for it, and the system may still do it.
    fn unwaited(target: Target, on: bool, since: Since) -> Asked {
        Asked { ticket: None, all: false, of: vec![One::new(target, on, since)] }
    }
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
        self.asked.iter().flat_map(|a| &a.of).flat_map(One::each)
    }

    /// The windows whose closing matters: those kept on top with what is apart from them, and those that have yet to answer.
    pub fn followed(&self) -> impl Iterator<Item = Target> + '_ {
        let kept = self.ours.iter().filter(|_| !self.ended).flat_map(|k| std::iter::once(k.target).chain(k.apart.iter().copied()));
        let asked = self.asked_of().filter(|(.., since)| since.open()).map(|(t, ..)| t);
        kept.chain(asked).chain(self.asked.iter().flat_map(|a| &a.of).flat_map(|one| one.apart.iter().copied()))
    }

    /// What `target` is to be, while its answer is waited for.
    fn awaited(&self, target: Target) -> Option<bool> {
        self.asked_of().find(|(t, _, since)| *t == target && *since == Since::Nothing).map(|(_, on, _)| on)
    }

    /// What is still waited for from each window that `is` becomes `since`, and from those asked besides.
    fn mark(&mut self, is: impl Fn(&Target) -> bool, since: Since) {
        for one in self.asked.iter_mut().flat_map(|a| &mut a.of) {
            let whole = is(&one.target);
            if whole && one.since.open() {
                one.since = since;
            }
            for (_, was) in one.besides.iter_mut().filter(|(t, was)| was.open() && (whole || is(t))) {
                *was = since;
            }
        }
        self.asked.retain(|a| a.ticket.is_some() || a.of.iter().any(|one| one.since.open()));
    }

    fn kept(&self, target: Target) -> Option<&Kept> {
        self.ours.iter().find(|k| k.target == target)
    }

    fn drop_it(&mut self, target: Target) {
        self.ours.retain(|k| k.target != target);
    }

    /// Those of its `family` that are on top though it is not.
    fn apart(desk: &impl Desk, family: &[(Target, isize)]) -> Vec<Target> {
        let (mut apart, mut with) = (Vec::new(), Vec::new());
        for (t, owner) in family {
            if with.contains(owner) {
                with.push(t.window);
            } else if desk.is_on_top(t.window) {
                with.push(t.window);
                apart.push(*t);
            }
        }
        apart
    }

    /// All that is known to be on top by itself.
    fn all_apart(&self) -> Vec<Target> {
        self.ours.iter().flat_map(|k| k.apart.iter().copied()).collect()
    }

    /// Asks `target` to go over the others, and then each of its `family`, so that those stay over it.
    fn raise(desk: &mut impl Desk, target: Target, family: &[(Target, isize)]) -> Result<(), Failure> {
        if desk.target(target.window) != Some(target) {
            return Err(Failure::NoWindow);
        }
        desk.ask(target.window, To::Over)?;
        for (t, _) in family {
            if desk.target(t.window) == Some(*t) {
                // One that refuses is where it was, as if it had been there before.
                let _ = desk.ask(t.window, To::Over);
            }
        }
        Ok(())
    }

    /// Asks `target` to come down, and with it those it owns that are on top because of it, or may still come to that. It is
    /// nothing to one that is not. Those it asked besides, and how they took it.
    fn lower(&self, desk: &mut impl Desk, target: Target) -> Result<Vec<(Target, Since)>, Failure> {
        let family = desk.family(target.window)?;
        if desk.target(target.window) != Some(target) {
            return Err(Failure::NoWindow);
        }
        desk.ask(target.window, To::Under)?;
        let (mut stay, mut asked) = (Vec::new(), Vec::new());
        for (t, owner) in family {
            // One may be known from the pin of a window over `target`, that owns both.
            if stay.contains(&owner) || self.ours.iter().any(|k| k.target == t || k.apart.contains(&t)) {
                stay.push(t.window);
            } else if desk.target(t.window) == Some(t) {
                let took = desk.ask(t.window, To::Under).is_ok();
                // What it owns is over it, wherever it is.
                if !took && desk.is_on_top(t.window) {
                    stay.push(t.window);
                }
                asked.push((t, if took { Since::Nothing } else { Since::Refused }));
            }
        }
        Ok(asked)
    }

    /// Those asked besides that stayed on top though their owner came down are this program's own windows from here, for it put
    /// them there. What they own of `apart` still is. How many.
    fn left(&mut self, desk: &impl Desk, besides: &[(Target, Since)], apart: &[Target]) -> usize {
        let was = self.ours.len();
        for (t, since) in besides {
            // One whose owner is on top goes when that does.
            if since.open() && self.kept(*t).is_none() && desk.target(t.window) == Some(*t) && desk.is_on_top(t.window) && Self::owners_on_top(desk, t.window).is_empty() {
                let its = |a: &&Target| Self::owners(desk, a.window).any(|o| o == t.window);
                self.ours.push(Kept { target: *t, apart: apart.iter().filter(its).copied().collect() });
            }
        }
        self.ours.len() - was
    }

    /// The owners of `window`, the nearest first.
    fn owners(desk: &impl Desk, window: isize) -> impl Iterator<Item = isize> + '_ {
        std::iter::successors(desk.owner(window), |w| desk.owner(*w)).take(100)
    }

    /// Those of them that are on top. They keep it there as well.
    fn owners_on_top(desk: &impl Desk, window: isize) -> Vec<Target> {
        Self::owners(desk, window).filter(|w| desk.is_on_top(*w)).filter_map(|w| desk.target(w)).collect()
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
        let mut one = One::new(target, on, Since::Nothing);
        if on {
            let family = desk.family(target.window)?;
            let apart = match self.kept(target) {
                // On its way down, it is not known any more which of them are on top by themselves.
                Some(k) if self.awaited(target).is_some() => k.apart.clone(),
                _ => Self::apart(desk, &family),
            };
            Self::raise(desk, target, &family)?;
            // From here, so that a program that ends before the answer lets it go as well. One that is gone had this handle.
            self.ours.retain(|k| k.target.window != target.window);
            self.ours.push(Kept { target, apart });
        } else {
            let owners = Self::owners_on_top(desk, target.window);
            if owners.iter().any(|o| self.kept(*o).is_none()) {
                // It cannot be under while its owner is over: they go together, as the system has it (REQ-365).
                if desk.target(target.window) != Some(target) {
                    return Err(Failure::NoWindow);
                }
                desk.ask(target.window, To::UnderWithOwners)?;
            } else {
                one.apart = self.all_apart();
                for t in owners.into_iter().chain([target]) {
                    let besides = self.lower(desk, t)?;
                    // Of a window that somebody else put on top, those are somebody else's too.
                    if self.kept(t).is_some() {
                        one.besides.extend(besides.into_iter().filter(|(t, _)| *t != target));
                    }
                }
            }
        }
        self.mark(|t| *t == target, Since::AskedAgain);
        self.asked.push(Asked { ticket: Some(ticket), all: false, of: vec![one] });
        Ok(on)
    }

    /// REQ-363: asks for every window this program keeps on top to be let go. False when there is none.
    pub fn unpin_all(&mut self, desk: &mut impl Desk, ticket: u64) -> bool {
        let held = self.ask_held(desk);
        let is = |t: &Target, since: Option<Since>| held.iter().any(|one| one.target == *t && since.is_none_or(|since| since == one.since));
        self.ours.retain(|k| is(&k.target, None));
        let any = !held.is_empty();
        if any {
            // What one that refused was asked before is still to come.
            self.mark(|t| is(t, Some(Since::Nothing)), Since::AskedAgain);
            self.asked.push(Asked { ticket: Some(ticket), all: true, of: held });
        }
        any
    }

    /// Whether one of its windows is still the same window, and on top or yet to answer.
    fn holds(&self, desk: &impl Desk, t: Target) -> bool {
        desk.target(t.window) == Some(t) && (self.awaited(t).is_some() || desk.is_on_top(t.window))
    }

    /// Asks all it holds to come down, each as soon as it was looked at: the next may take its time, and this one's handle
    /// could be another's by then. Those it holds, and how they took it.
    fn ask_held(&self, desk: &mut impl Desk) -> Vec<One> {
        let mut held = Vec::new();
        for t in self.ours.iter().map(|k| k.target) {
            // One whose owner somebody else put on top is there because of that by now, and goes when that goes.
            if !self.holds(desk, t) || Self::owners_on_top(desk, t.window).iter().any(|o| self.kept(*o).is_none()) {
                continue;
            }
            match self.lower(desk, t) {
                Ok(besides) => held.push(One { target: t, on: false, since: Since::Nothing, besides, apart: self.all_apart() }),
                Err(Failure::NoWindow) => {}
                Err(_) => held.push(One::new(t, false, Since::Refused)),
            }
        }
        held
    }

    /// The windows that `ticket` waits for, and what they are to be.
    pub fn waits_for(&self, ticket: u64) -> Option<(Vec<isize>, bool)> {
        let a = self.asked.iter().find(|a| a.ticket == Some(ticket))?;
        let windows = a.of.iter().flat_map(One::each).filter(|(.., since)| *since == Since::Nothing).map(|(t, ..)| t.window);
        Some((windows.collect(), a.of.iter().any(|one| one.on)))
    }

    /// What became of what was asked with `ticket`, by how the windows are now (REQ-367). One that did not do it is asked
    /// to stay as it was: the system may still come to what it was asked before. `None` for any other ticket.
    pub fn answer(&mut self, desk: &mut impl Desk, ticket: u64) -> Option<Answer> {
        let at = self.asked.iter().position(|a| a.ticket == Some(ticket))?;
        let asked = self.asked.remove(at);
        if asked.all {
            return Some(self.unpinned(desk, asked.of));
        }
        let One { target, on, since, besides, apart } = asked.of.into_iter().next()?;
        let window = target.window;
        Some(match since {
            Since::AskedAgain => Answer::TakenBack,
            // Forgotten when it closed. The same program may have a window with its handle again, which is not to be forgotten.
            Since::Closed => Answer::Failed(Failure::NoWindow),
            _ if desk.target(window) != Some(target) => {
                self.drop_it(target);
                Answer::Failed(Failure::NoWindow)
            }
            _ => {
                let now = desk.is_on_top(window);
                match (on, now) {
                    (true, false) => match self.lower(desk, target) {
                        Ok(besides) => {
                            let apart = self.all_apart();
                            self.drop_it(target);
                            let refused: Vec<_> = besides.into_iter().filter(|(_, since)| *since == Since::Refused).collect();
                            self.left(desk, &refused, &apart);
                        }
                        Err(Failure::NoWindow) => self.drop_it(target),
                        // It may still go there, and is then to be let go of like the others.
                        Err(_) => self.asked.push(Asked::unwaited(target, true, Since::Nothing)),
                    },
                    (false, true) => {
                        let _ = desk.family(window).and_then(|family| Self::raise(desk, target, &family));
                    }
                    (true, true) => {}
                    (false, false) => {
                        self.drop_it(target);
                        self.left(desk, &besides, &apart);
                    }
                }
                if now == on { Answer::Changed { window, on } } else { Answer::Failed(Failure::Refused) }
            }
        })
    }

    /// The same for 取消全部置顶.
    fn unpinned(&mut self, desk: &impl Desk, of: Vec<One>) -> Answer {
        let (mut done, mut stuck) = (0, 0);
        let again = of.iter().any(|one| one.since == Since::AskedAgain);
        for One { target: t, since, besides, apart, .. } in of.into_iter().filter(|one| one.since.open()) {
            let same = desk.target(t.window) == Some(t);
            if same && (desk.is_on_top(t.window) || since == Since::Refused && self.awaited(t).is_some()) {
                stuck += 1;
                continue;
            }
            done += usize::from(same);
            self.drop_it(t);
            stuck += self.left(desk, &besides, &apart);
        }
        if again && done + stuck == 0 { Answer::TakenBack } else { Answer::Unpinned { done, stuck } }
    }

    /// The system says that `window` was closed: whatever has its handle next is another one.
    pub fn closed(&mut self, window: isize) {
        self.ours.retain(|k| k.target.window != window);
        let known = self.ours.iter_mut().map(|k| &mut k.apart).chain(self.asked.iter_mut().flat_map(|a| &mut a.of).map(|one| &mut one.apart));
        for apart in known {
            apart.retain(|t| t.window != window);
        }
        self.mark(|t| t.window == window, Since::Closed);
    }

    /// The order of the windows changed: one that is not on top any more, with nothing waited for, was let go by
    /// somebody else. Whether there was one.
    pub fn reordered(&mut self, desk: &impl Desk) -> bool {
        if self.ended {
            return false;
        }
        // What was on top by itself and came down is there because of its owner the next time.
        for k in &mut self.ours {
            k.apart.retain(|t| desk.is_on_top(t.window));
        }
        // One that nobody waited for any more came to it: it is like the others from here.
        self.asked.retain(|a| a.ticket.is_some() || a.of.iter().any(|one| !desk.is_on_top(one.target.window)));
        let held: Vec<Target> = self.windows().filter(|t| self.holds(desk, *t)).collect();
        let lost = held.len() != self.ours.len();
        self.ours.retain(|k| held.contains(&k.target));
        lost
    }

    /// REQ-366: the program ends, and lets go of every window it keeps on top. [`OnTop::still_there`] and
    /// [`OnTop::release_again`] look after those.
    pub fn release(&mut self, desk: &mut impl Desk) {
        let asked: Vec<(Target, Since)> = self.ask_held(desk).iter().flat_map(One::each).map(|(t, _, since)| (t, since)).collect();
        self.asked = asked.into_iter().map(|(t, since)| Asked::unwaited(t, false, since)).collect();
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
            // Those it owns were asked when it took it, and not before.
            let took = if since == Since::Refused { self.lower(desk, t) } else { desk.ask(t.window, To::Under).map(|()| Vec::new()) };
            self.asked.push(Asked::unwaited(t, false, if took.is_ok() { Since::Nothing } else { since }));
            self.asked.extend(took.into_iter().flatten().map(|(t, since)| Asked::unwaited(t, false, since)));
        }
    }
}

/// The window of `asked` while it has not done what the end of the program asked of it. One that refused may be on top yet.
fn is_there(desk: &impl Desk, asked: &Asked) -> Option<(Target, Since)> {
    let One { target: t, since, .. } = *asked.of.first()?;
    let there = since.open() && desk.target(t.window) == Some(t) && (since == Since::Refused || desk.is_on_top(t.window));
    there.then_some((t, since))
}
