//! 窗口置顶 (REQ-361, REQ-363, REQ-366, REQ-367, SAFE-313): which windows are asked what, and what is made of their answers.

use ft_actions_core::action::Failure;
use ft_actions_core::on_top::{Answer, Desk, OnTop, Target, To};

struct Window {
    target: Target,
    owner: Option<isize>,
    on_top: bool,
    /// Its thread does what its windows were asked only when [`Fake::wakes`] says so.
    busy: bool,
    refuses: Option<Failure>,
}

#[derive(Default)]
struct Fake {
    windows: Vec<Window>,
    asked: Vec<(isize, bool)>,
    /// What a busy thread has yet to do, in turn.
    later: Vec<(Target, To)>,
    /// What was looked at and asked, in turn.
    seen: std::cell::RefCell<Vec<(&'static str, isize)>>,
    /// What a window owns is not told.
    blind: bool,
    /// The one that has the handle from when its owner is looked for.
    next_one: Option<Target>,
    changed_hands: std::cell::Cell<bool>,
}

impl Fake {
    fn opens(&mut self, window: isize, process: u32) {
        let target = Target { window, process, thread: process * 10, started: u64::from(process) };
        self.windows.push(Window { target, owner: None, on_top: false, busy: false, refuses: None });
    }

    fn closes(&mut self, window: isize) {
        self.windows.retain(|w| w.target.window != window);
    }

    fn window(&mut self, window: isize) -> &mut Window {
        self.windows.iter_mut().find(|w| w.target.window == window).expect("it is open")
    }

    fn wakes(&mut self, window: isize) {
        let w = self.window(window);
        w.busy = false;
        let thread = w.target.thread;
        for (t, to) in std::mem::take(&mut self.later) {
            if t.thread != thread {
                self.later.push((t, to));
            } else if self.target(t.window) == Some(t) {
                self.goes(t.window, to);
            }
        }
    }

    /// A window of the same program that `owner` owns, over it as the system has it.
    fn owns(&mut self, owner: isize, window: isize) {
        let (process, on_top) = (self.window(owner).target.process, self.window(owner).on_top);
        self.opens(window, process);
        let w = self.window(window);
        (w.owner, w.on_top) = (Some(owner), on_top);
    }

    fn owners(&self, window: isize) -> Vec<isize> {
        std::iter::successors(self.owner(window), |w| self.owner(*w)).collect()
    }

    /// What Windows was measured to do.
    fn goes(&mut self, window: isize, to: To) {
        let mut all = vec![window];
        if to == To::UnderWithOwners {
            all.extend(self.owners(window));
            for o in all.clone() {
                all.extend(self.owned(o).iter().map(|(t, _)| t.window));
            }
        }
        for w in all {
            self.window(w).on_top = to == To::Over;
        }
    }

    fn owned(&self, window: isize) -> Vec<(Target, isize)> {
        // One is opened after its owner.
        let owned = self.windows.iter().filter(|w| self.owners(w.target.window).contains(&window));
        owned.map(|w| (w.target, w.owner.unwrap())).collect()
    }

    /// Its own program puts it on top, and with it what it owns.
    fn puts_on_top(&mut self, window: isize) {
        self.goes(window, To::Over);
        for (t, _) in self.owned(window) {
            self.goes(t.window, To::Over);
        }
    }

    fn on_top(&self) -> Vec<isize> {
        self.windows.iter().filter(|w| w.on_top).map(|w| w.target.window).collect()
    }
}

impl Desk for Fake {
    fn target(&self, window: isize) -> Option<Target> {
        self.seen.borrow_mut().push(("look", window));
        self.windows.iter().find(|w| w.target.window == window).map(|w| self.next_one.filter(|t| self.changed_hands.get() && t.window == window).unwrap_or(w.target))
    }

    fn is_on_top(&self, window: isize) -> bool {
        self.windows.iter().any(|w| w.target.window == window && w.on_top)
    }

    fn owner(&self, window: isize) -> Option<isize> {
        self.changed_hands.set(true);
        self.windows.iter().find(|w| w.target.window == window).and_then(|w| w.owner)
    }

    fn family(&self, window: isize) -> Result<Vec<(Target, isize)>, Failure> {
        if self.blind { Err(Failure::Refused) } else { Ok(self.owned(window)) }
    }

    fn ask(&mut self, window: isize, to: To) -> Result<(), Failure> {
        self.asked.push((window, to == To::Over));
        self.seen.borrow_mut().push(("ask", window));
        let w = self.window(window);
        if let Some(failure) = w.refuses {
            return Err(failure);
        }
        let target = w.target;
        if self.windows.iter().any(|w| w.busy && w.target.thread == target.thread) {
            self.later.push((target, to));
        } else {
            self.goes(window, to);
        }
        Ok(())
    }
}

/// Windows 1, 2 and 3, each of a program of its own.
fn desk() -> Fake {
    let mut desk = Fake::default();
    for n in 1..=3 {
        desk.opens(n, n as u32);
    }
    desk
}

/// 窗口置顶, for the window as it is now.
fn press(top: &mut OnTop, desk: &mut Fake, ticket: u64, window: isize) -> Result<bool, Failure> {
    let target = desk.target(window).ok_or(Failure::NoWindow)?;
    top.toggle(desk, ticket, target)
}

fn kept(top: &OnTop) -> Vec<isize> {
    top.windows().map(|t| t.window).collect()
}

fn toggled(top: &mut OnTop, desk: &mut Fake, ticket: u64, window: isize) -> Option<Answer> {
    press(top, desk, ticket, window).unwrap();
    top.answer(desk, ticket)
}

#[test]
fn req_361_a_window_goes_on_top_and_the_next_time_it_does_not_stay_there() {
    let (mut desk, mut top) = (desk(), OnTop::default());
    assert_eq!(toggled(&mut top, &mut desk, 1, 1), Some(Answer::Changed { window: 1, on: true }));
    assert_eq!((desk.on_top(), kept(&top)), (vec![1], vec![1]));
    assert_eq!(toggled(&mut top, &mut desk, 2, 1), Some(Answer::Changed { window: 1, on: false }));
    assert_eq!((desk.on_top(), kept(&top)), (vec![], vec![]));
    assert_eq!(top.answer(&mut desk, 2), None, "answered once");
}

/// 「已置顶」 is how the window is now, whoever put it there.
#[test]
fn req_361_a_window_that_put_itself_on_top_is_let_go() {
    let (mut desk, mut top) = (desk(), OnTop::default());
    desk.window(2).on_top = true;
    assert_eq!(toggled(&mut top, &mut desk, 1, 2), Some(Answer::Changed { window: 2, on: false }));
    assert!(desk.on_top().is_empty());
}

#[test]
fn req_363_only_what_this_program_put_on_top_is_let_go() {
    let (mut desk, mut top) = (desk(), OnTop::default());
    desk.window(3).on_top = true;
    for n in [1, 2] {
        toggled(&mut top, &mut desk, n as u64, n);
    }
    assert!(top.unpin_all(&mut desk, 3));
    assert_eq!(top.waits_for(3), Some((vec![1, 2], false)));
    assert_eq!(top.answer(&mut desk, 3), Some(Answer::Unpinned { done: 2, stuck: 0 }));
    assert_eq!((desk.on_top(), kept(&top)), (vec![3], vec![]));
    assert!(!top.unpin_all(&mut desk, 4), "none is left");
    assert_eq!(top.answer(&mut desk, 4), None);
}

/// One of them was let go by its own program meanwhile: it is not counted, and is not asked anything.
#[test]
fn req_363_a_window_let_go_by_somebody_else_is_not_counted() {
    let (mut desk, mut top) = (desk(), OnTop::default());
    for n in [1, 2] {
        toggled(&mut top, &mut desk, n as u64, n);
    }
    desk.window(1).on_top = false;
    desk.asked.clear();
    assert!(top.unpin_all(&mut desk, 3));
    assert_eq!(top.answer(&mut desk, 3), Some(Answer::Unpinned { done: 1, stuck: 0 }));
    assert_eq!(desk.asked, [(2, false)]);
}

#[test]
fn safe_313_a_window_with_the_handle_of_one_that_closed_is_left_alone() {
    let (mut desk, mut top) = (desk(), OnTop::default());
    for n in [1, 2] {
        toggled(&mut top, &mut desk, n as u64, n);
    }
    // Nothing said that window 1 closed. Another program's has its handle now, and put itself on top.
    desk.closes(1);
    desk.opens(1, 9);
    desk.window(1).on_top = true;
    desk.asked.clear();
    assert!(top.unpin_all(&mut desk, 3));
    assert_eq!(top.answer(&mut desk, 3), Some(Answer::Unpinned { done: 1, stuck: 0 }));
    assert_eq!((desk.asked.clone(), desk.on_top()), (vec![(2, false)], vec![1]));

    toggled(&mut top, &mut desk, 4, 2);
    desk.closes(2);
    desk.opens(2, 8);
    desk.window(2).on_top = true;
    desk.asked.clear();
    top.release(&mut desk);
    assert!(!top.still_there(&desk));
    assert!(desk.asked.is_empty(), "{:?}", desk.asked);
}

/// The same program can be given the handle again, and only that the window closed tells the two apart.
#[test]
fn safe_313_a_closed_window_is_forgotten() {
    let (mut desk, mut top) = (desk(), OnTop::default());
    toggled(&mut top, &mut desk, 1, 1);
    top.closed(1);
    assert!(kept(&top).is_empty() && !top.unpin_all(&mut desk, 2));
}

#[test]
fn req_366_the_end_lets_go_of_every_window_of_its_own() {
    let (mut desk, mut top) = (desk(), OnTop::default());
    desk.window(3).on_top = true;
    toggled(&mut top, &mut desk, 1, 1);
    // Asked, and not answered yet.
    desk.window(2).busy = true;
    assert_eq!(press(&mut top, &mut desk, 2, 2), Ok(true));
    top.release(&mut desk);
    desk.wakes(2);
    assert_eq!((desk.on_top(), kept(&top)), (vec![3], vec![]));
}

#[test]
fn req_367_what_cannot_be_put_on_top_says_why_and_is_not_kept() {
    let (mut desk, mut top) = (desk(), OnTop::default());
    assert_eq!(press(&mut top, &mut desk, 1, 7), Err(Failure::NoWindow));
    desk.window(1).refuses = Some(Failure::Elevated);
    assert_eq!(press(&mut top, &mut desk, 2, 1), Err(Failure::Elevated));
    desk.closes(2);
    desk.opens(2, 2);
    desk.window(2).busy = true;
    assert_eq!(press(&mut top, &mut desk, 3, 2), Ok(true));
    desk.closes(2);
    assert_eq!(top.answer(&mut desk, 3), Some(Answer::Failed(Failure::NoWindow)), "closed meanwhile");
    assert!(kept(&top).is_empty() && desk.on_top().is_empty());
}

/// How the window is decides, not what the call said; and one that comes to it too late ends as it was.
#[test]
fn req_367_a_window_that_does_not_do_it_stays_as_it_was() {
    let (mut desk, mut top) = (desk(), OnTop::default());
    desk.window(1).busy = true;
    assert_eq!(press(&mut top, &mut desk, 1, 1), Ok(true));
    assert_eq!(top.answer(&mut desk, 1), Some(Answer::Failed(Failure::Refused)));
    desk.wakes(1);
    assert_eq!((desk.on_top(), kept(&top)), (vec![], vec![]));

    toggled(&mut top, &mut desk, 2, 1);
    desk.window(1).busy = true;
    assert_eq!(press(&mut top, &mut desk, 3, 1), Ok(false));
    assert_eq!(top.answer(&mut desk, 3), Some(Answer::Failed(Failure::Refused)));
    desk.wakes(1);
    assert_eq!((desk.on_top(), kept(&top)), (vec![1], vec![1]), "it is still this program's to let go");
}

/// K-54, as fast as the keys go: the second press takes the first back though the window has answered neither.
#[test]
fn k_54_a_second_press_before_the_answer_takes_the_first_back() {
    let (mut desk, mut top) = (desk(), OnTop::default());
    desk.window(1).busy = true;
    assert_eq!(press(&mut top, &mut desk, 1, 1), Ok(true));
    assert_eq!(press(&mut top, &mut desk, 2, 1), Ok(false));
    desk.wakes(1);
    assert_eq!(top.answer(&mut desk, 1), Some(Answer::TakenBack), "nothing is said of it");
    assert_eq!(top.answer(&mut desk, 2), Some(Answer::Changed { window: 1, on: false }));
    assert_eq!((desk.on_top(), kept(&top)), (vec![], vec![]));
}

#[test]
fn one_that_does_not_let_go_stays_this_programs() {
    let (mut desk, mut top) = (desk(), OnTop::default());
    for n in [1, 2] {
        toggled(&mut top, &mut desk, n as u64, n);
    }
    desk.window(2).busy = true;
    assert!(top.unpin_all(&mut desk, 3));
    assert_eq!(top.answer(&mut desk, 3), Some(Answer::Unpinned { done: 1, stuck: 1 }));
    assert_eq!(kept(&top), [2]);
    desk.wakes(2);
    assert!(top.reordered(&desk), "it came to it later");
    assert!(kept(&top).is_empty());
}

#[test]
fn a_window_let_go_by_somebody_else_is_not_this_programs_any_more() {
    let (mut desk, mut top) = (desk(), OnTop::default());
    toggled(&mut top, &mut desk, 1, 1);
    desk.window(2).busy = true;
    assert_eq!(press(&mut top, &mut desk, 2, 2), Ok(true));
    assert!(!top.reordered(&desk), "one is on top, the other has yet to answer");
    desk.window(1).on_top = false;
    assert!(top.reordered(&desk));
    assert_eq!(kept(&top), [2]);
    desk.window(1).on_top = true;
    assert_eq!(kept(&top), [2], "nor when its program puts it there again");
}

/// Each wait has a thread of its own, so the later one can be over first: it is still the one that counts.
#[test]
fn k_54_the_later_press_counts_when_it_is_answered_first() {
    let (mut desk, mut top) = (desk(), OnTop::default());
    assert_eq!(press(&mut top, &mut desk, 1, 1), Ok(true));
    assert_eq!(press(&mut top, &mut desk, 2, 1), Ok(false));
    assert_eq!(top.answer(&mut desk, 2), Some(Answer::Changed { window: 1, on: false }));
    desk.asked.clear();
    assert_eq!(top.answer(&mut desk, 1), Some(Answer::TakenBack));
    assert_eq!((desk.on_top(), kept(&top), desk.asked.len()), (vec![], vec![], 0));

    // On, all off, and on again.
    assert_eq!(press(&mut top, &mut desk, 3, 1), Ok(true));
    assert!(top.unpin_all(&mut desk, 4));
    assert_eq!(press(&mut top, &mut desk, 5, 1), Ok(true));
    assert_eq!(top.answer(&mut desk, 5), Some(Answer::Changed { window: 1, on: true }));
    assert_eq!(top.answer(&mut desk, 4), Some(Answer::TakenBack), "it is not told of as one that stayed");
    assert_eq!(top.answer(&mut desk, 3), Some(Answer::TakenBack));
    assert_eq!((desk.on_top(), kept(&top)), (vec![1], vec![1]));
}

/// The window was chosen when the launcher came up, and another one has its handle when Enter is pressed.
#[test]
fn safe_313_only_the_window_that_was_chosen_is_asked() {
    let (mut desk, mut top) = (desk(), OnTop::default());
    let chosen = desk.target(1).unwrap();
    desk.closes(1);
    desk.opens(1, 9);
    assert_eq!(top.toggle(&mut desk, 1, chosen), Err(Failure::NoWindow));
    assert!(desk.asked.is_empty() && kept(&top).is_empty());
}

/// The same program can be given the handle again before the answer, and then only the closing tells.
#[test]
fn safe_313_a_window_that_closes_before_its_answer_is_asked_nothing_more() {
    let (mut desk, mut top) = (desk(), OnTop::default());
    desk.window(1).busy = true;
    assert_eq!(press(&mut top, &mut desk, 1, 1), Ok(true));
    // One that is not this program's to let go is followed for as long as it is waited for.
    desk.window(2).on_top = true;
    desk.window(2).busy = true;
    assert_eq!(press(&mut top, &mut desk, 2, 2), Ok(false));
    assert_eq!(top.followed().map(|t| t.window).collect::<Vec<_>>(), [1, 1, 2]);
    for n in [1, 2] {
        desk.closes(n);
        desk.opens(n, n as u32);
        top.closed(n);
    }
    desk.window(2).on_top = true;
    desk.asked.clear();
    assert_eq!(top.followed().count(), 0);
    for ticket in [1, 2] {
        assert_eq!(top.answer(&mut desk, ticket), Some(Answer::Failed(Failure::NoWindow)));
    }
    assert_eq!((desk.asked.len(), desk.on_top()), (0, vec![2]));

    for (ticket, n) in [(3, 1), (4, 3)] {
        toggled(&mut top, &mut desk, ticket, n);
    }
    assert!(top.unpin_all(&mut desk, 5));
    top.closed(1);
    assert_eq!(top.answer(&mut desk, 5), Some(Answer::Unpinned { done: 1, stuck: 0 }), "the closed one is not counted");
}

/// Its program opened another window with the handle, and that one was put on top before the old one was answered for.
#[test]
fn safe_313_the_answer_of_a_closed_window_forgets_no_later_one() {
    let (mut desk, mut top) = (desk(), OnTop::default());
    desk.window(1).busy = true;
    assert_eq!(press(&mut top, &mut desk, 1, 1), Ok(true));
    desk.closes(1);
    top.closed(1);
    desk.opens(1, 1);
    assert_eq!(toggled(&mut top, &mut desk, 2, 1), Some(Answer::Changed { window: 1, on: true }));
    assert_eq!(top.answer(&mut desk, 1), Some(Answer::Failed(Failure::NoWindow)));
    assert_eq!(kept(&top), [1]);
    assert!(top.unpin_all(&mut desk, 3));
}

/// The end asks again only for what never came down.
#[test]
fn req_366_the_end_asks_again_only_while_a_window_is_still_its_own() {
    let (mut desk, mut top) = (desk(), OnTop::default());
    for n in 1..=3 {
        toggled(&mut top, &mut desk, n as u64, n);
    }
    desk.window(2).busy = true;
    desk.window(3).busy = true;
    top.release(&mut desk);
    assert_eq!((kept(&top), top.followed().map(|t| t.window).collect::<Vec<_>>()), (vec![], vec![1, 2, 3]));
    desk.asked.clear();
    assert!(top.still_there(&desk));
    assert!(desk.asked.is_empty(), "only looked at");
    // Somebody else puts the first on top, and the third closes: its program opens one with its handle, on top.
    desk.window(1).on_top = true;
    desk.closes(3);
    top.closed(3);
    desk.opens(3, 3);
    desk.window(3).on_top = true;
    top.release_again(&mut desk);
    assert_eq!(desk.asked, [(2, false)], "the first had come down");
    assert!(top.still_there(&desk));
    desk.wakes(2);
    assert!(!top.still_there(&desk));
    desk.window(2).on_top = true;
    top.release_again(&mut desk);
    assert_eq!(desk.asked, [(2, false)], "done with");
    assert_eq!((desk.on_top(), top.followed().count()), (vec![1, 2, 3], 0));
}

/// Looking at one window takes its time, and another's handle can change hands meanwhile.
#[test]
fn safe_313_each_window_is_asked_right_after_it_was_looked_at() {
    let in_turn = |seen: Vec<(&str, isize)>| {
        let asked: Vec<usize> = (0..seen.len()).filter(|i| seen[*i].0 == "ask").collect();
        asked.iter().all(|i| seen[i - 1] == ("look", seen[*i].1)) && asked.iter().map(|i| seen[*i].1).eq([1, 2])
    };
    let (mut desk, mut top) = (desk(), OnTop::default());
    for end in [false, true] {
        for n in [1, 2] {
            toggled(&mut top, &mut desk, n as u64, n);
            desk.window(n).busy = true;
        }
        desk.seen.take();
        if end { top.release(&mut desk) } else { assert!(top.unpin_all(&mut desk, 3)) }
        assert!(in_turn(desk.seen.take()));
        if end {
            top.release_again(&mut desk);
            assert!(in_turn(desk.seen.take()));
        }
        for n in [1, 2] {
            desk.wakes(n);
        }
        top.answer(&mut desk, 3);
    }
}

/// A window that was put on top by its own program, and is owned by one that this program puts there.
#[test]
fn safe_313_what_was_on_top_by_itself_stays_there_when_its_owner_comes_down() {
    for (way, busy) in [(0, false), (1, false), (2, false), (0, true), (1, true), (2, true)] {
        let (mut desk, mut top) = (desk(), OnTop::default());
        desk.owns(1, 11);
        desk.owns(1, 12);
        desk.owns(12, 13);
        desk.puts_on_top(12);
        assert_eq!(desk.on_top(), [12, 13]);
        desk.window(1).busy = busy;
        assert_eq!(press(&mut top, &mut desk, 1, 1), Ok(true));
        if !busy {
            assert_eq!(top.answer(&mut desk, 1), Some(Answer::Changed { window: 1, on: true }));
            assert_eq!(desk.on_top(), [1, 11, 12, 13]);
            // One that opens over it is there because of it.
            desk.owns(11, 14);
        }
        match way {
            0 => assert_eq!(press(&mut top, &mut desk, 2, 1), Ok(false)),
            1 => assert!(top.unpin_all(&mut desk, 2)),
            _ => top.release(&mut desk),
        }
        desk.wakes(1);
        assert_eq!(desk.on_top(), [12, 13], "way {way}, busy {busy}");
        assert!(way != 2 || !top.still_there(&desk));
    }
}

#[test]
fn safe_313_a_window_kept_on_top_stays_there_when_its_owner_comes_down() {
    let (mut desk, mut top) = (desk(), OnTop::default());
    desk.owns(1, 11);
    for (ticket, n) in [(1, 11), (2, 1)] {
        assert_eq!(toggled(&mut top, &mut desk, ticket, n), Some(Answer::Changed { window: n, on: true }));
    }
    assert_eq!(toggled(&mut top, &mut desk, 3, 1), Some(Answer::Changed { window: 1, on: false }));
    assert_eq!((desk.on_top(), kept(&top)), (vec![11], vec![11]));
    toggled(&mut top, &mut desk, 4, 1);
    assert!(top.unpin_all(&mut desk, 5));
    assert_eq!(top.answer(&mut desk, 5), Some(Answer::Unpinned { done: 2, stuck: 0 }));
    assert!(desk.on_top().is_empty());
}

/// It is always over its owner (REQ-365), so it cannot come down alone.
#[test]
fn req_365_a_window_comes_down_together_with_its_owner() {
    let (mut desk, mut top) = (desk(), OnTop::default());
    desk.owns(1, 11);
    desk.owns(1, 12);
    desk.puts_on_top(12);
    toggled(&mut top, &mut desk, 1, 1);
    assert_eq!(toggled(&mut top, &mut desk, 2, 11), Some(Answer::Changed { window: 11, on: false }));
    top.reordered(&desk);
    assert_eq!((desk.on_top(), kept(&top)), (vec![12], vec![]), "the other was there by itself");

    // Its program put the owner on top: they go together when the person says so, and not when all of ours are let go.
    for by_hand in [true, false] {
        toggled(&mut top, &mut desk, 3, 11);
        desk.puts_on_top(1);
        if by_hand {
            assert_eq!(toggled(&mut top, &mut desk, 4, 11), Some(Answer::Changed { window: 11, on: false }));
            assert!(desk.on_top().is_empty());
        } else {
            desk.asked.clear();
            assert!(!top.unpin_all(&mut desk, 4) && desk.asked.is_empty());
            assert_eq!((desk.on_top(), kept(&top)), (vec![1, 11, 12], vec![]));
        }
    }
}

/// Busy at first, and then it takes nothing more: what it was asked before still comes.
#[test]
fn req_363_one_that_refuses_to_come_down_is_not_forgotten() {
    let pending = || {
        let (mut desk, mut top) = (desk(), OnTop::default());
        desk.window(1).busy = true;
        assert_eq!(press(&mut top, &mut desk, 1, 1), Ok(true));
        desk.window(1).refuses = Some(Failure::Refused);
        (desk, top)
    };
    let (mut desk, mut top) = pending();
    assert!(top.unpin_all(&mut desk, 2));
    assert_eq!(top.waits_for(2), Some((vec![], false)), "it will not come down");
    assert_eq!(top.answer(&mut desk, 2), Some(Answer::Unpinned { done: 0, stuck: 1 }));
    desk.wakes(1);
    assert_eq!(top.answer(&mut desk, 1), Some(Answer::Changed { window: 1, on: true }));
    assert_eq!((desk.on_top(), kept(&top)), (vec![1], vec![1]));

    // The wait for the first press is over before it wakes.
    let (mut desk, mut top) = pending();
    assert_eq!(top.answer(&mut desk, 1), Some(Answer::Failed(Failure::Refused)));
    assert!(!top.reordered(&desk));
    assert_eq!(kept(&top), [1]);
    desk.wakes(1);
    assert!(!top.reordered(&desk), "it is on top, and still this program's");
    desk.window(1).refuses = None;
    assert!(top.unpin_all(&mut desk, 2));
    assert_eq!(top.answer(&mut desk, 2), Some(Answer::Unpinned { done: 1, stuck: 0 }));
    assert!(desk.on_top().is_empty());

    // At the end it is asked until it takes it.
    let (mut desk, mut top) = pending();
    desk.owns(1, 11);
    top.release(&mut desk);
    assert!(top.still_there(&desk));
    top.release_again(&mut desk);
    assert!(top.still_there(&desk));
    desk.window(1).refuses = None;
    top.release_again(&mut desk);
    desk.wakes(1);
    assert!(!top.still_there(&desk) && desk.on_top().is_empty(), "{:?}", desk.on_top());
}

/// The row is drawn while the window has yet to answer.
#[test]
fn req_362_what_the_next_press_does_is_known_before_it() {
    let (mut desk, mut top) = (desk(), OnTop::default());
    let target = desk.target(1).unwrap();
    desk.window(1).busy = true;
    for (ticket, on) in [(1, true), (2, false), (3, true)] {
        assert_eq!(top.next(&desk, target), on);
        assert_eq!(top.toggle(&mut desk, ticket, target), Ok(on));
    }
    desk.window(2).on_top = true;
    assert!(!top.next(&desk, desk.target(2).unwrap()), "whoever put it there");
}

/// The system puts a window under one that goes on top, unless it is asked to go there after it.
#[test]
fn req_361_what_a_window_owns_goes_on_top_after_it() {
    let (mut desk, mut top) = (desk(), OnTop::default());
    desk.owns(1, 11);
    desk.owns(11, 12);
    toggled(&mut top, &mut desk, 1, 1);
    assert_eq!(desk.asked, [(1, true), (11, true), (12, true)]);
    // It stays as it was when it does not come down.
    desk.window(1).busy = true;
    assert_eq!(press(&mut top, &mut desk, 2, 1), Ok(false));
    assert_eq!(top.waits_for(2), Some((vec![1, 11, 12], false)));
    desk.asked.clear();
    assert_eq!(top.answer(&mut desk, 2), Some(Answer::Failed(Failure::Refused)));
    assert_eq!(desk.asked, [(1, true), (11, true), (12, true)]);
    desk.wakes(1);
    assert_eq!((desk.on_top(), kept(&top)), (vec![1, 11, 12], vec![1]));
}

/// This program put it there with its owner, so it is not forgotten when it alone stays.
#[test]
fn req_363_a_tool_window_that_refuses_to_come_down_is_still_this_programs() {
    let pinned = || {
        let (mut desk, mut top) = (desk(), OnTop::default());
        desk.owns(1, 11);
        desk.owns(11, 12);
        desk.owns(1, 13);
        toggled(&mut top, &mut desk, 1, 1);
        desk.window(11).refuses = Some(Failure::Refused);
        (desk, top)
    };
    for all in [true, false] {
        let (mut desk, mut top) = pinned();
        let says = if all {
            assert!(top.unpin_all(&mut desk, 2));
            top.answer(&mut desk, 2)
        } else {
            toggled(&mut top, &mut desk, 2, 1)
        };
        assert_eq!(says, Some(if all { Answer::Unpinned { done: 1, stuck: 1 } } else { Answer::Changed { window: 1, on: false } }));
        assert_eq!((desk.on_top(), kept(&top)), (vec![11, 12], vec![11]), "what it owns is over it");
        desk.window(11).refuses = None;
        assert!(top.unpin_all(&mut desk, 3));
        assert_eq!(top.answer(&mut desk, 3), Some(Answer::Unpinned { done: 1, stuck: 0 }));
        assert!(desk.on_top().is_empty() && kept(&top).is_empty());
    }
    let (mut desk, mut top) = pinned();
    top.release(&mut desk);
    assert!(top.still_there(&desk));
    desk.window(11).refuses = None;
    top.release_again(&mut desk);
    assert!(!top.still_there(&desk) && desk.on_top().is_empty(), "{:?}", desk.on_top());
}

/// What is there by itself is known from the pin of the window over all of them.
#[test]
fn safe_313_a_window_between_two_comes_down_without_the_one_that_was_there() {
    let (mut desk, mut top) = (desk(), OnTop::default());
    desk.owns(1, 11);
    desk.owns(11, 12);
    desk.puts_on_top(12);
    toggled(&mut top, &mut desk, 1, 1);
    assert_eq!(toggled(&mut top, &mut desk, 2, 11), Some(Answer::Changed { window: 11, on: false }));
    assert_eq!(desk.on_top(), [12]);
}

#[test]
fn safe_313_a_window_is_looked_at_again_before_it_goes_with_its_owner() {
    let (mut desk, mut top) = (desk(), OnTop::default());
    desk.owns(1, 11);
    desk.puts_on_top(1);
    let was = desk.target(11).unwrap();
    // Its handle is another window's from the moment its owner is looked at.
    desk.changed_hands.set(false);
    desk.next_one = Some(Target { process: 9, ..was });
    assert_eq!(top.toggle(&mut desk, 1, was), Err(Failure::NoWindow));
    assert!(desk.asked.is_empty());
}

/// It would not be known what is to stay when the window comes down.
#[test]
fn safe_313_nothing_is_asked_while_it_is_not_told_what_a_window_owns() {
    let (mut desk, mut top) = (desk(), OnTop::default());
    desk.owns(1, 11);
    desk.blind = true;
    assert_eq!(press(&mut top, &mut desk, 1, 1), Err(Failure::Refused));
    assert!(desk.asked.is_empty() && kept(&top).is_empty());
    desk.blind = false;
    toggled(&mut top, &mut desk, 2, 1);
    (desk.blind, desk.asked) = (true, vec![]);
    assert!(top.unpin_all(&mut desk, 3));
    assert_eq!(top.answer(&mut desk, 3), Some(Answer::Unpinned { done: 0, stuck: 1 }));
    assert_eq!((desk.asked.len(), kept(&top)), (0, vec![1]));
    top.release(&mut desk);
    desk.blind = false;
    top.release_again(&mut desk);
    assert!(!top.still_there(&desk) && desk.on_top().is_empty());
}

/// 1 owns 11, which owns 12. The one between takes nothing it is asked.
#[test]
fn safe_313_what_stays_keeps_what_was_there_by_itself() {
    let three = || {
        let (mut desk, top) = (desk(), OnTop::default());
        desk.owns(1, 11);
        desk.owns(11, 12);
        (desk, top)
    };
    // 12 was there by itself, which is still known when 11 alone is left of what this program put there.
    let (mut desk, mut top) = three();
    desk.puts_on_top(12);
    toggled(&mut top, &mut desk, 1, 1);
    desk.window(11).refuses = Some(Failure::Refused);
    assert!(top.unpin_all(&mut desk, 2));
    assert_eq!(top.answer(&mut desk, 2), Some(Answer::Unpinned { done: 1, stuck: 1 }));
    desk.window(11).refuses = None;
    assert!(top.unpin_all(&mut desk, 3));
    assert_eq!(top.answer(&mut desk, 3), Some(Answer::Unpinned { done: 1, stuck: 0 }));
    assert_eq!(desk.on_top(), [12]);

    // 11 never went there, and 12 comes down all the same.
    let (mut desk, mut top) = three();
    desk.window(11).refuses = Some(Failure::Refused);
    toggled(&mut top, &mut desk, 1, 1);
    assert_eq!(desk.on_top(), [1, 12]);
    assert!(top.unpin_all(&mut desk, 2));
    assert_eq!(top.answer(&mut desk, 2), Some(Answer::Unpinned { done: 1, stuck: 0 }));
    assert!(desk.on_top().is_empty());

    // Their own program put all of them there: what stays is not this program's.
    let (mut desk, mut top) = three();
    desk.puts_on_top(1);
    desk.window(11).refuses = Some(Failure::Refused);
    assert_eq!(toggled(&mut top, &mut desk, 1, 1), Some(Answer::Changed { window: 1, on: false }));
    assert_eq!((desk.on_top(), kept(&top)), (vec![11, 12], vec![]));
    assert!(!top.unpin_all(&mut desk, 2));
}

/// 11 stays when 1 comes down, and another program takes down the one that was there by itself. The next pin of 1 puts that
/// there, and it comes down with what it is there for.
#[test]
fn safe_313_what_was_there_by_itself_is_so_only_until_it_comes_down() {
    // One that 11 owns, and one next to it.
    for (owner, told) in [(11, true), (1, true), (1, false)] {
        let (mut desk, mut top) = (desk(), OnTop::default());
        desk.owns(1, 11);
        desk.owns(owner, 12);
        desk.puts_on_top(12);
        toggled(&mut top, &mut desk, 1, 1);
        desk.window(11).refuses = Some(Failure::Refused);
        assert!(top.unpin_all(&mut desk, 2));
        top.answer(&mut desk, 2);
        assert_eq!((desk.on_top(), kept(&top)), (vec![11, 12], vec![11]));
        desk.window(11).refuses = None;
        desk.goes(12, To::Under);
        if told {
            top.reordered(&desk);
        }
        toggled(&mut top, &mut desk, 3, 1);
        assert_eq!(desk.on_top(), [1, 11, 12]);
        assert!(top.unpin_all(&mut desk, 4));
        assert_eq!(top.answer(&mut desk, 4), Some(Answer::Unpinned { done: 2, stuck: 0 }));
        assert!(desk.on_top().is_empty(), "{owner} {told}");
    }
}
