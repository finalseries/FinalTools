//! 窗口置顶 and 取消全部置顶 (03's 2.11): what the two actions do with [`crate::on_top`], and what is said of it. The title
//! of a window is shown and never logged (SAFE-312).

use super::*;
use crate::on_top;
use ft_actions_core::on_top::{Answer, Target};

/// What 窗口置顶 acts on: for a command hotkey the window in front at its press, and otherwise the one at the summon (C1).
pub(super) fn chosen(press: Option<Press>, at_summon: Option<Target>) -> Option<Target> {
    press.map_or(at_summon, |p| p.known)
}

/// The window the surface goes back to, after `event`: as it was when that made it so, and not as it is later.
pub(super) fn known_after(event: &surface::Event<HWND>, origin: Option<HWND>, before: Option<Target>) -> Option<Target> {
    match (event, origin?) {
        (surface::Event::Shown { foreground: Foreground::Other(front), .. }, w) if *front == w => on_top::known(w),
        (_, w) => before.filter(|t| hwnd(t.window) == w),
    }
}

/// The window 窗口置顶 is for, or why there is none (REQ-367). One that closed since is none, whatever has its handle now
/// (SAFE-313).
fn target(chosen: Option<Target>) -> Result<Target, Failure> {
    let target = chosen.filter(|t| on_top::known(hwnd(t.window)) == Some(*t) && !counts_as_ours(hwnd(t.window))).ok_or(Failure::NoWindow)?;
    // The desktop or a taskbar.
    if crate::guard::shell(hwnd(target.window)) == Some(true) {
        return Err(Failure::Unsupported);
    }
    Ok(target)
}

/// REQ-361. The input window is gone by now, and the focus is where it was.
pub(super) fn toggle(ticket: u64, chosen: Option<Target>) {
    match target(chosen).and_then(|t| on_top::toggle(ticket, t)) {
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
pub(super) fn row_says(chosen: Option<Target>) -> Option<String> {
    let window = hwnd(target(chosen).ok()?.window);
    Some(row_text(&on_top::title_of(window), on_top::is_on_top(window)))
}

fn row_text(title: &str, on_top: bool) -> String {
    let title = named(title);
    if on_top {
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
        assert_eq!(row_says(None), None, "no window, no title");
    }

    /// The foreground is known once, when it is chosen. What has its handle later is not it.
    #[test]
    fn safe_313_the_window_is_known_from_when_it_was_chosen() {
        let was = Target { window: 0x10, process: 1, thread: 2, started: 3 };
        let w = hwnd(was.window);
        let shown = |foreground| surface::Event::Shown { mode: Mode::Launcher, foreground };
        // A switch of modes, or a summon from a window of FinalTools, keeps it.
        for event in [shown(Foreground::Ours(HWND(0x20 as _))), surface::Event::StepEnded] {
            assert_eq!(known_after(&event, Some(w), Some(was)), Some(was));
            assert_eq!(known_after(&event, None, Some(was)), None, "hidden");
            assert_eq!(known_after(&event, Some(HWND(0x30 as _)), Some(was)), None, "another window");
        }
        assert_eq!(known_after(&shown(Foreground::Other(w)), Some(w), Some(was)), None, "no window has that handle now");

        let press = Press { front: w, origin: Some(w), known: Some(was) };
        assert_eq!(chosen(Some(press), None), Some(was));
        assert_eq!(chosen(Some(Press { known: None, ..press }), Some(was)), None, "no window in front at the press");
        assert_eq!(chosen(None, Some(was)), Some(was));
        assert_eq!(target(Some(was)), Err(Failure::NoWindow));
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
