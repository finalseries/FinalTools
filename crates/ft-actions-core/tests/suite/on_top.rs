//! 窗口置顶 (REQ-361, REQ-363, REQ-366, REQ-367, SAFE-313): which windows are asked what, and what is made of their answers.

use ft_actions_core::action::Failure;
use ft_actions_core::on_top::{Answer, Desk, OnTop, Target};

struct Window {
    target: Target,
    on_top: bool,
    /// It does what it was asked only when [`Fake::wakes`] says so.
    busy: bool,
    later: Option<bool>,
    refuses: Option<Failure>,
}

#[derive(Default)]
struct Fake {
    windows: Vec<Window>,
    asked: Vec<(isize, bool)>,
}

impl Fake {
    fn opens(&mut self, window: isize, process: u32) {
        let target = Target { window, process, thread: process * 10, started: u64::from(process) };
        self.windows.push(Window { target, on_top: false, busy: false, later: None, refuses: None });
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
        w.on_top = w.later.take().unwrap_or(w.on_top);
    }

    fn on_top(&self) -> Vec<isize> {
        self.windows.iter().filter(|w| w.on_top).map(|w| w.target.window).collect()
    }
}

impl Desk for Fake {
    fn target(&self, window: isize) -> Option<Target> {
        self.windows.iter().find(|w| w.target.window == window).map(|w| w.target)
    }

    fn is_on_top(&self, window: isize) -> bool {
        self.windows.iter().any(|w| w.target.window == window && w.on_top)
    }

    fn ask(&mut self, window: isize, on: bool) -> Result<(), Failure> {
        self.asked.push((window, on));
        let w = self.window(window);
        if let Some(failure) = w.refuses {
            return Err(failure);
        }
        if w.busy {
            w.later = Some(on);
        } else {
            w.on_top = on;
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

fn kept(top: &OnTop) -> Vec<isize> {
    top.windows().map(|t| t.window).collect()
}

fn toggled(top: &mut OnTop, desk: &mut Fake, ticket: u64, window: isize) -> Option<Answer> {
    top.toggle(desk, ticket, window).unwrap();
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
    assert_eq!(top.toggle(&mut desk, 2, 2), Ok(true));
    top.release(&mut desk);
    desk.wakes(2);
    assert_eq!((desk.on_top(), kept(&top)), (vec![3], vec![]));
}

#[test]
fn req_367_what_cannot_be_put_on_top_says_why_and_is_not_kept() {
    let (mut desk, mut top) = (desk(), OnTop::default());
    assert_eq!(top.toggle(&mut desk, 1, 7), Err(Failure::NoWindow));
    desk.window(1).refuses = Some(Failure::Elevated);
    assert_eq!(top.toggle(&mut desk, 2, 1), Err(Failure::Elevated));
    desk.closes(2);
    desk.opens(2, 2);
    desk.window(2).busy = true;
    assert_eq!(top.toggle(&mut desk, 3, 2), Ok(true));
    desk.closes(2);
    assert_eq!(top.answer(&mut desk, 3), Some(Answer::Failed(Failure::NoWindow)), "closed meanwhile");
    assert!(kept(&top).is_empty() && desk.on_top().is_empty());
}

/// How the window is decides, not what the call said; and one that comes to it too late ends as it was.
#[test]
fn req_367_a_window_that_does_not_do_it_stays_as_it_was() {
    let (mut desk, mut top) = (desk(), OnTop::default());
    desk.window(1).busy = true;
    assert_eq!(top.toggle(&mut desk, 1, 1), Ok(true));
    assert_eq!(top.answer(&mut desk, 1), Some(Answer::Failed(Failure::Refused)));
    desk.wakes(1);
    assert_eq!((desk.on_top(), kept(&top)), (vec![], vec![]));

    toggled(&mut top, &mut desk, 2, 1);
    desk.window(1).busy = true;
    assert_eq!(top.toggle(&mut desk, 3, 1), Ok(false));
    assert_eq!(top.answer(&mut desk, 3), Some(Answer::Failed(Failure::Refused)));
    desk.wakes(1);
    assert_eq!((desk.on_top(), kept(&top)), (vec![1], vec![1]), "it is still this program's to let go");
}

/// K-54, as fast as the keys go: the second press takes the first back though the window has answered neither.
#[test]
fn k_54_a_second_press_before_the_answer_takes_the_first_back() {
    let (mut desk, mut top) = (desk(), OnTop::default());
    desk.window(1).busy = true;
    assert_eq!(top.toggle(&mut desk, 1, 1), Ok(true));
    assert_eq!(top.toggle(&mut desk, 2, 1), Ok(false));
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
    assert_eq!(top.toggle(&mut desk, 2, 2), Ok(true));
    assert!(!top.reordered(&desk), "one is on top, the other has yet to answer");
    desk.window(1).on_top = false;
    assert!(top.reordered(&desk));
    assert_eq!(kept(&top), [2]);
    desk.window(1).on_top = true;
    assert_eq!(kept(&top), [2], "nor when its program puts it there again");
}
