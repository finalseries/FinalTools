//! The input window with a plug-in's panel open, once another window has the activation (`docs/08-plugins/panel.md`, section 5):
//! it goes, as without a panel, and the panel is there again the next time the window is. Two things are not the person going
//! elsewhere, and are looked at from when the activation left until it is settled: the plug-in's own windows (its panel can
//! be one, and it can ask for a file), and files taken from another window with the button held down, on their way to a panel
//! that takes them.
//!
//! The window in which a plug-in shows the selected file is looked at in the same way (14's REQ-1438): a press in it is not going
//! elsewhere. The keys stay the input box's, so the activation comes back.

use std::path::PathBuf;

use ft_plugin_core::ui::{Kind, Node};
use ft_plugin_store::install;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
use windows::Win32::UI::WindowsAndMessaging::SM_SWAPBUTTON;

use super::*;

/// The first look is as soon as the activation has arrived somewhere, the others while it is not settled.
const FIRST_MS: u32 = 10;
const NEXT_MS: u32 = 30;
/// Windows may refuse the activation for a moment after a press; not for longer than this many looks.
const ASKS: u32 = 20;

/// Whose window is in front.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Front {
    /// Nobody's yet: the activation is on its way.
    Nobody,
    Ours,
    /// The open plug-in's own.
    Plugin,
    Other(isize),
}

/// What one look finds.
#[derive(Clone, Copy, Debug)]
struct Seen {
    front: Front,
    /// The main button is down.
    held: bool,
    /// The pointer is over the input window.
    over: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Next {
    /// The window has the activation again: nothing to look for.
    Settled,
    Look,
    Hide,
}

/// What the looks before this one found of files on their way.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Drag {
    held: bool,
    /// The button was let go over the window while this other window was in front: the panel has the files, and the person
    /// may bring more.
    dropped: Option<isize>,
}

/// `takes_files`: the panel takes files dropped on it, now. Once it has them it may show something else, so what was dropped
/// counts without it.
fn next(drag: &mut Drag, takes_files: bool, seen: Seen) -> Next {
    match seen.front {
        Front::Ours => Next::Settled,
        Front::Nobody | Front::Plugin => Next::Look,
        Front::Other(_) if seen.held && !takes_files => Next::Hide,
        Front::Other(_) if seen.held => {
            drag.held = true;
            Next::Look
        }
        Front::Other(front) => {
            if std::mem::take(&mut drag.held) {
                drag.dropped = seen.over.then_some(front);
            }
            if drag.dropped == Some(front) { Next::Look } else { Next::Hide }
        }
    }
}

struct Watch {
    drag: Drag,
    /// The folder of the open plug-in's program, or of the one that shows the selected file.
    folder: Option<PathBuf>,
    /// The process whose window shows that file. It may be of a program the plug-in started, which is anywhere.
    previewer: Option<u32>,
    /// How often the activation may still be asked back from it.
    asks: u32,
}

thread_local! {
    static WATCH: RefCell<Option<Watch>> = const { RefCell::new(None) };
}

fn timer(every: Option<u32>) {
    // SAFETY: our own timer.
    unsafe {
        match every {
            Some(ms) => drop(SetTimer(Some(handles().hwnd), AWAY_TIMER, ms, None)),
            None => drop(KillTimer(Some(handles().hwnd), AWAY_TIMER)),
        }
    }
}

/// The input window, with a panel open or a plug-in's window beside its lines, lost the activation.
pub(super) fn begin() {
    let previewer = hosted::previewer();
    let folder = with(|a| {
        let id = if previewer.is_some() { a.plugins.preview_plugin()? } else { &a.plugins.open_plugin()?.id };
        Some(install::plugin_dir(&install::folder(a.store.dir()), id))
    });
    let folder = folder.flatten().and_then(|f| f.canonicalize().ok());
    WATCH.with(|w| *w.borrow_mut() = Some(Watch { drag: Drag::default(), folder, previewer, asks: ASKS }));
    timer(Some(FIRST_MS));
}

fn end() {
    WATCH.with(|w| *w.borrow_mut() = None);
    timer(None);
}

/// One look.
pub(super) fn look() {
    let Some((mut drag, folder, previewer)) = WATCH.with(|w| w.borrow().as_ref().map(|w| (w.drag, w.folder.clone(), w.previewer))) else { return timer(None) };
    // The window went, its panel closed ([`leave_panel`] looks for itself then), or a menu or dialog of ours is up
    // ([`after_modal`] does).
    let here = with(|a| (a.surface.shown() == Some(Mode::Launcher) && (panel_shows(a) || previewer.is_some())).then(|| panel_shows(a) && (a.plugins.window().is_some() || a.plugins.open_tree().is_some_and(|t| takes_files(&t.root))))).flatten();
    let Some(takes_files) = here.filter(|_| !modal_open()) else { return end() };
    // SAFETY: plain queries.
    let (fg, active) = unsafe { (GetForegroundWindow(), GetActiveWindow()) };
    let front = if counts_as_ours(fg) || active == handles().input {
        Front::Ours
    } else if fg.is_invalid() {
        Front::Nobody
    } else if previewer == Some(hosted::process_of(fg)) || folder.is_some_and(|f| crate::front::runs_from(hosted::process_of(fg), &f)) {
        Front::Plugin
    } else {
        Front::Other(fg.0 as isize)
    };
    // Another window of the plug-in's is the person's to type in.
    if front == Front::Plugin && hosted::is_preview(fg) && !button_held() {
        ask_back();
    }
    let next = next(&mut drag, takes_files, Seen { front, held: button_held(), over: over_input() });
    match next {
        Next::Look => {
            WATCH.with(|w| {
                if let Some(w) = w.borrow_mut().as_mut() {
                    w.drag = drag;
                }
            });
            timer(Some(NEXT_MS));
        }
        Next::Settled => end(),
        Next::Hide => {
            end();
            trace(|| format!("deactivated with a plug-in's panel open: the window goes, the panel stays open; foreground {}", describe(fg)));
            dispatch(Event::Deactivated);
        }
    }
}

/// The input window asks for the activation, or the next key goes where the press was.
fn ask_back() {
    let asks = WATCH.with(|w| w.borrow_mut().as_mut().is_some_and(|w| {
        let left = w.asks;
        w.asks = left.saturating_sub(1);
        left > 0
    }));
    if asks {
        // SAFETY: activating our own window, which is shown; no borrow is held.
        let back = unsafe { SetForegroundWindow(handles().input) }.as_bool();
        trace(|| format!("the window with the selected file was activated; the input window came back: {back}"));
    }
}

fn takes_files(node: &Node) -> bool {
    match &node.kind {
        Kind::Column { children } | Kind::Row { children } => children.iter().any(takes_files),
        Kind::DropZone { .. } => true,
        _ => false,
    }
}

fn button_held() -> bool {
    // SAFETY: plain queries. The state is the physical button's, whichever of them is the main one.
    unsafe {
        let main = if GetSystemMetrics(SM_SWAPBUTTON) != 0 { VK_RBUTTON } else { VK_LBUTTON };
        GetAsyncKeyState(i32::from(main.0)) < 0
    }
}

pub(super) fn over_input() -> bool {
    let (mut r, at) = (RECT::default(), pointer());
    // SAFETY: a plain query of our own window.
    unsafe { GetWindowRect(handles().input, &mut r) }.is_ok() && (r.left..r.right).contains(&at.x) && (r.top..r.bottom).contains(&at.y)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Looks one after another, of which none but the last settles anything.
    fn after(takes_files: bool, looks: &[(Front, bool, bool)]) -> Next {
        let mut drag = Drag::default();
        let mut found = Next::Look;
        for (at, &(front, held, over)) in looks.iter().enumerate() {
            assert_eq!(found, Next::Look, "settled before look {at}");
            found = next(&mut drag, takes_files, Seen { front, held, over });
        }
        found
    }

    const EXPLORER: Front = Front::Other(1);

    #[test]
    fn another_programs_window_in_front_hides_the_window() {
        assert_eq!(after(false, &[(EXPLORER, true, false)]), Next::Hide, "at the press");
        assert_eq!(after(false, &[(Front::Nobody, false, false), (EXPLORER, false, true)]), Next::Hide, "once it is there");
        assert_eq!(after(false, &[(Front::Nobody, false, false), (Front::Ours, false, false)]), Next::Settled);
    }

    #[test]
    fn the_plug_ins_own_window_does_not() {
        assert_eq!(after(true, &[(Front::Plugin, true, false), (Front::Plugin, false, false)]), Next::Look);
        assert_eq!(after(false, &[(Front::Plugin, false, false), (Front::Ours, false, false)]), Next::Settled);
        assert_eq!(after(false, &[(Front::Plugin, false, false), (EXPLORER, false, false)]), Next::Hide, "from there elsewhere");
    }

    /// A press on another window may be files on their way to a panel that takes them: where it ends says so.
    #[test]
    fn files_can_be_dragged_into_a_panel_that_takes_them() {
        let (down, dropped) = ((EXPLORER, true, false), (EXPLORER, false, true));
        assert_eq!(after(true, &[down, (EXPLORER, true, true), dropped, dropped]), Next::Look, "dropped: it stays");
        assert_eq!(after(true, &[down, dropped, down, dropped]), Next::Look, "and more of them");
        assert_eq!(after(true, &[down, (EXPLORER, false, false)]), Next::Hide, "a click");
        assert_eq!(after(true, &[(EXPLORER, false, true)]), Next::Hide, "no press: Alt+Tab with the pointer over the window");
        assert_eq!(after(true, &[down, dropped, down, (EXPLORER, false, false)]), Next::Hide, "a click after a drop");
        assert_eq!(after(true, &[down, dropped, (Front::Other(2), false, true)]), Next::Hide, "another window after a drop");
        assert_eq!(after(true, &[down, dropped, (Front::Ours, false, true)]), Next::Settled);
    }

    /// The panel shows what it does with the files, and no place for more, as soon as it has them.
    #[test]
    fn a_panel_that_took_the_files_stays_though_it_takes_no_more() {
        let seen = |held, over| Seen { front: EXPLORER, held, over };
        // Changed after the look that found the drop, and before it.
        for at_the_drop in [true, false] {
            let mut drag = Drag::default();
            assert_eq!(next(&mut drag, true, seen(true, false)), Next::Look);
            assert_eq!(next(&mut drag, at_the_drop, seen(false, true)), Next::Look, "dropped");
            assert_eq!(next(&mut drag, false, seen(false, true)), Next::Look, "no place for more: it stays");
            assert_eq!(next(&mut drag, false, seen(false, false)), Next::Look, "wherever the pointer goes");
            assert_eq!(next(&mut drag, false, seen(true, false)), Next::Hide, "a press elsewhere is no drag to it");
        }
    }
}
