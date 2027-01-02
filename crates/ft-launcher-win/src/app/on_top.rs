//! 窗口置顶 and 取消全部置顶 (03's 2.11): what the two actions do with [`crate::on_top`], and what is said of it. The title
//! of a window is shown and never logged (SAFE-312).

use super::*;
use crate::on_top;
use crate::on_top::Chosen;
use ft_actions_core::on_top::{Answer, Target};

/// The surface goes back to `origin` after `event`. That window is followed from the event that made it so (SAFE-313), and no
/// longer when the launcher hides.
pub(super) fn follow_origin(event: &surface::Event<HWND>, origin: Option<HWND>) {
    match (event, origin) {
        (_, None) => on_top::choose(Chosen::AtSummon, None),
        (surface::Event::Shown { foreground: Foreground::Other(front), .. }, Some(w)) if *front == w => on_top::choose(Chosen::AtSummon, Some(w)),
        // It is the same one as before.
        _ => {}
    }
}

/// The window in front at a command hotkey's press, followed for as long as this lives.
pub(super) struct Pressed;

impl Pressed {
    pub(super) fn new(origin: Option<HWND>) -> Pressed {
        on_top::choose(Chosen::AtPress, origin);
        Pressed
    }
}

impl Drop for Pressed {
    fn drop(&mut self) {
        on_top::choose(Chosen::AtPress, None);
    }
}

/// The window 窗口置顶 is for, or why there is none (REQ-367). One that closed since is none, whatever has its handle now
/// (SAFE-313).
fn target(from: Chosen) -> Result<Target, Failure> {
    let target = on_top::chosen(from).filter(|t| !counts_as_ours(hwnd(t.window))).ok_or(Failure::NoWindow)?;
    // The desktop or a taskbar.
    if crate::guard::shell(hwnd(target.window)) == Some(true) {
        return Err(Failure::Unsupported);
    }
    Ok(target)
}

/// REQ-361. For a command hotkey it is for the window in front at its press, and otherwise for the one at the summon (C1).
/// The input window goes first, and the focus is where it was.
pub(super) fn toggle(ticket: u64, by_hotkey: bool) {
    on_top::run_for(if by_hotkey { Chosen::AtPress } else { Chosen::AtSummon });
    dispatch(Event::ToolOpened { hand_back: true });
    on_top::hear();
    let asked = target(Chosen::ToRun).and_then(|t| on_top::toggle(ticket, t));
    on_top::choose(Chosen::ToRun, None);
    match asked {
        Ok(asked) => answers(ticket, asked),
        Err(failure) => action_finished(ticket, ActionOutcome::Failed(failure)),
    }
}

/// REQ-363.
pub(super) fn unpin_all(ticket: u64) {
    match on_top::unpin_all(ticket) {
        Some(asked) => answers(ticket, asked),
        None => {
            show_notice(tr!("没有置顶的窗口", "No windows are pinned"));
            action_finished(ticket, ActionOutcome::Done);
        }
    }
}

/// The windows have their time to do it, and [`answered`] comes after.
fn answers(ticket: u64, (windows, on): (Vec<isize>, bool)) {
    on_action_thread(ticket, move |_| {
        on_top::wait(&windows, on);
        ActionOutcome::Done
    });
}

/// The wait with `ticket` is over, when it was one of these: what became of it, said in a notice where it went well.
pub(super) fn answered(ticket: u64, outcome: ActionOutcome) -> ActionOutcome {
    match on_top::answer(ticket) {
        None => outcome,
        Some(Answer::Changed { window, on }) => {
            log(if on { "notice: a window is kept on top" } else { "notice: a window is no longer kept on top" });
            place_notice(&changed_text(&on_top::title_of(hwnd(window)), on));
            ActionOutcome::Done
        }
        Some(Answer::Unpinned { done: 0, stuck: 1.. }) => ActionOutcome::Failed(Failure::Refused),
        Some(Answer::Unpinned { done: 0, stuck: 0 }) => {
            show_notice(tr!("没有置顶的窗口", "No windows are pinned"));
            ActionOutcome::Done
        }
        Some(Answer::Unpinned { done, stuck }) => {
            show_notice(&unpinned_text(done, stuck));
            ActionOutcome::Done
        }
        Some(Answer::TakenBack) => ActionOutcome::Cancelled,
        Some(Answer::Failed(failure)) => ActionOutcome::Failed(failure),
    }
}

fn hwnd(window: isize) -> HWND {
    HWND(window as *mut _)
}

/// A title on one line, or what stands for none.
fn named(title: &str) -> String {
    match title.trim() {
        "" => tr!("没有标题的窗口", "Untitled window").into(),
        title => shown_target(title.into(), true),
    }
}

fn changed_text(title: &str, on: bool) -> String {
    let title = clipped(&named(title));
    if on {
        trf!("已置顶「{title}」", "“{title}” is now always on top")
    } else {
        trf!("已取消置顶「{title}」", "“{title}” is no longer always on top")
    }
}

fn unpinned_text(done: usize, stuck: usize) -> String {
    let says = trf!(zh: ("已取消 {done} 个窗口的置顶"), en: ("Unpinned {}", lang::count(done, "window", "windows")));
    if stuck == 0 {
        return says;
    }
    let says = says + tr!("。", ".");
    let others = trf!(zh: ("另外 {stuck} 个没有响应，仍然置顶。"), en: ("{} still on top", lang::count(stuck, "window isn’t responding, so it’s", "windows aren’t responding, so they’re")));
    lang::sentences([says, others])
}

/// REQ-362: what 窗口置顶 would do now, and to which window; `None` where there is no window it could be for.
pub(super) fn row_says() -> Option<String> {
    let target = target(Chosen::AtSummon).ok()?;
    Some(row_text(&on_top::title_of(hwnd(target.window)), !on_top::next(target)))
}

fn row_text(title: &str, lets_go: bool) -> String {
    let title = named(title);
    if lets_go {
        trf!("取消置顶「{title}」", "Unpin “{title}”")
    } else {
        trf!("置顶「{title}」", "Pin “{title}”")
    }
}

/// The second line of the row, marked where it holds the name the row was found by.
pub(super) fn second_line(row: &ActionRow, says: String) -> Marked {
    let at = row.matched.as_deref().filter(|m| !row.action.display().contains(*m)).and_then(|m| says.find(m));
    let Some(at) = at else { return Marked::plain(says) };
    let shift = says[..at].chars().count() as u32;
    Marked { marks: row.highlights.iter().map(|i| i + shift).collect(), text: says }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_common::lang::{with, Lang};

    #[test]
    fn req_362_the_row_says_what_it_will_do_and_to_which_window() {
        let says = |lang, title: &str, on| with(lang, || row_text(title, on));
        assert_eq!(says(Lang::Zh, "无标题 - 记事本", false), "置顶「无标题 - 记事本」");
        assert_eq!(says(Lang::Zh, "无标题 - 记事本", true), "取消置顶「无标题 - 记事本」");
        assert_eq!(says(Lang::En, "Untitled - Notepad", false), "Pin “Untitled - Notepad”");
        assert_eq!(says(Lang::En, "Untitled - Notepad", true), "Unpin “Untitled - Notepad”");
        assert_eq!(says(Lang::En, " \r\n", false), "Pin “Untitled window”");
        let long = says(Lang::En, &"a title\nof two lines ".repeat(40), false);
        assert!(long.ends_with("…”") && !long.contains('\n'), "{long}");
        assert_eq!(row_says(), None, "no window, no title");
    }

    /// What has its handle later is not it, though nothing else tells them apart.
    #[test]
    fn safe_313_the_window_is_followed_from_when_it_was_chosen() {
        use windows::core::w;
        use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_EX_NOACTIVATE, WS_POPUP};
        // SAFETY: windows of this thread that never show, and are destroyed here.
        let window = || unsafe { CreateWindowExW(WS_EX_NOACTIVATE, w!("STATIC"), None, WS_POPUP, 0, 0, 9, 9, None, None, None, None) }.unwrap();
        let close = |w| unsafe { DestroyWindow(w) }.unwrap();
        let shown = |foreground| surface::Event::Shown { mode: Mode::Launcher, foreground };
        let is = |from| on_top::chosen(from).map(|t| hwnd(t.window));

        let first = window();
        follow_origin(&shown(Foreground::Other(first)), Some(first));
        // A switch of modes, or a summon from a window of FinalTools, keeps it.
        for event in [shown(Foreground::Ours(HWND(0x20 as _))), surface::Event::StepEnded] {
            follow_origin(&event, Some(first));
            assert_eq!(is(Chosen::AtSummon), Some(first));
        }
        // It runs for it, and the launcher hides before it does.
        on_top::run_for(Chosen::AtSummon);
        follow_origin(&surface::Event::Hidden { mode: Mode::Launcher, restore: true }, None);
        assert_eq!((is(Chosen::AtSummon), is(Chosen::ToRun)), (None, Some(first)));
        close(first);
        on_top::hear();
        assert_eq!(is(Chosen::ToRun), None);
        assert_eq!(target(Chosen::ToRun), Err(Failure::NoWindow));

        let second = window();
        let press = Pressed::new(Some(second));
        on_top::run_for(Chosen::AtPress);
        drop(press);
        assert_eq!((is(Chosen::AtPress), is(Chosen::ToRun)), (None, Some(second)));
        on_top::run_for(Chosen::AtPress);
        assert_eq!(is(Chosen::ToRun), None, "no window in front at the press");
        close(second);
    }

    #[test]
    fn req_362_the_name_it_was_found_by_is_marked_in_either_line() {
        let row = |m: &str| ActionRow {
            action: Action::Named(Named::AlwaysOnTop),
            section: Section::Results,
            matched: Some(m.into()),
            highlights: (0..m.chars().count() as u32).collect(),
        };
        let line = |m: &str, on| second_line(&row(m), row_text("置顶", on));
        assert_eq!(line("取消置顶", true).marks, [0, 1, 2, 3]);
        assert!(line("取消置顶", false).marks.is_empty(), "it does not say so now");
        assert!(line("置顶", true).marks.is_empty(), "the name over it is marked");
    }

    #[test]
    fn req_361_req_363_what_is_said_when_it_went_well() {
        let both = |f: &dyn Fn() -> String| [Lang::Zh, Lang::En].map(|l| with(l, f));
        assert_eq!(both(&|| changed_text("记事本", true)), ["已置顶「记事本」", "“记事本” is now always on top"]);
        assert_eq!(both(&|| changed_text("记事本", false)), ["已取消置顶「记事本」", "“记事本” is no longer always on top"]);
        assert_eq!(both(&|| unpinned_text(2, 0)), ["已取消 2 个窗口的置顶", "Unpinned 2 windows"]);
        assert_eq!(both(&|| unpinned_text(1, 1)), ["已取消 1 个窗口的置顶。另外 1 个没有响应，仍然置顶。", "Unpinned 1 window. 1 window isn’t responding, so it’s still on top"]);
        assert!(both(&|| changed_text(&"长".repeat(200), true)).iter().all(|t| t.chars().count() < 100));
    }
}
