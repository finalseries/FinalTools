//! 重新启动扩展 and 结束扩展 in the menus of the input window: what 运行状态 does with a plug-in that runs, by the same rule of what
//! is asked first (04-preferences' REQ-463), asked in the window's own confirm step.

use super::health::act;
use super::*;
use crate::centre::running::{Acted, RunningAct};
use ft_launcher_core::session::EndPlugin;

/// An item of a row's menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum RowItem {
    Session(MenuItem),
    /// For the plug-in of the row, which runs in this process.
    End { again: bool, process: u64 },
}

/// The glyph and the label of each.
pub(super) fn face(again: bool) -> (char, &'static str) {
    if again { ('\u{E72C}', tr!("重新启动扩展", "Restart Extension")) } else { ('\u{E71A}', tr!("结束扩展", "Quit Extension")) }
}

pub(super) fn row_look(item: &RowItem) -> (u8, char, String) {
    match item {
        RowItem::Session(item) => item_look(item),
        RowItem::End { again, .. } => {
            let (glyph, label) = face(*again);
            (3, glyph, label.into())
        }
    }
}

/// The session's `items`, and after them those of a plug-in that runs in `process`.
pub(super) fn row_items(items: Vec<MenuItem>, process: Option<u64>) -> Vec<RowItem> {
    let ends = process.into_iter().flat_map(|process| [true, false].map(|again| RowItem::End { again, process }));
    items.into_iter().map(RowItem::Session).chain(ends).collect()
}

/// The process the plug-in of `key` runs in; none for what is no plug-in, or does not run.
pub(super) fn process_of(key: &EntryKey) -> Option<u64> {
    let id = plugins::id_of(key)?;
    with(|a| a.plugins.ending(id)).flatten().map(|(process, _)| process)
}

/// What the confirm step says will happen.
pub(super) fn prompt(what: &EndPlugin) -> String {
    let name = &what.name;
    if what.again {
        trf!("重新启动「{name}」：还没有做完或保存的会丢失。确定吗？", "Restart “{name}”: Anything unfinished or unsaved will be lost. Continue?")
    } else {
        trf!("结束「{name}」：还没有做完或保存的会丢失。确定吗？", "Quit “{name}”: Anything unfinished or unsaved will be lost. Continue?")
    }
}

/// Whether the person is asked: something could be lost, or it is another process than the one the menu was shown for.
fn is_asked(now: (u64, bool), process: u64) -> bool {
    now.1 || now.0 != process
}

/// One of the two was chosen in a menu that was shown for `process`.
pub(super) fn chosen(id: &str, again: bool, process: u64) {
    // Over by itself meanwhile, there is nothing to end, and nobody wants it started for that.
    let Some((now, what, over_panel)) = with(|a| {
        let now = a.plugins.ending(id).filter(|_| a.session.visible())?;
        let what = EndPlugin { key: ft_launcher_core::session::plugin_key(id), name: a.plugins.name_of(id)?, again, process: now.0 };
        Some((now, what, a.plugins.is_open()))
    })
    .flatten() else {
        return;
    };
    if is_asked(now, process) {
        dispatch(Event::EndPluginAsked { what, over_panel });
    } else {
        end(id, &what);
    }
}

/// The person agreed to `what`, which holds for the process it was asked about: about another they are asked as well.
pub(super) fn agreed(what: &EndPlugin) {
    let Some(id) = plugins::id_of(&what.key) else { return };
    match process_of(&what.key) {
        Some(process) if process == what.process => end(id, what),
        Some(_) => chosen(id, what.again, what.process),
        None => {}
    }
}

fn end(id: &str, what: &EndPlugin) {
    let (name, again) = (&what.name, what.again);
    // Started again from its own panel, it has that again.
    let shows = with(|a| a.plugins.open_plugin().is_some_and(|p| p.id == id)).unwrap_or(false);
    match act(if again { RunningAct::Restart(id.into()) } else { RunningAct::End(id.into()) }) {
        Acted::Opens => gui::open_plugin(id, ""),
        Acted::Done if again && shows => gui::open_plugin(id, ""),
        Acted::Done if again => show_notice(&trf!("已重新启动「{name}」", "“{name}” restarted")),
        Acted::Done => show_notice(&trf!("已结束「{name}」", "“{name}” quit")),
        Acted::Failed => show_notice(&trf!("「{name}」没有启动成功。", "“{name}” couldn’t be started.")),
        Acted::Newer(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A plug-in that runs has both after what the session offers, parted by a line; one that does not has the session's alone.
    #[test]
    fn the_menu_of_a_plugin_that_runs_ends_it() {
        let labels = |items: Vec<RowItem>| items.iter().map(|i| row_look(i).2).collect::<Vec<_>>();
        let offered = || vec![MenuItem::Unpin, MenuItem::RemoveFromRecents];
        assert_eq!(labels(row_items(offered(), None)), ["取消固定", "从最近区移除"]);
        assert_eq!(labels(row_items(offered(), Some(7))), ["取消固定", "从最近区移除", "重新启动扩展", "结束扩展"]);
        let (entries, stands_for) = menu_entries(row_items(offered(), Some(7)), row_look);
        assert!(matches!(entries[3], MenuEntry::Separator) && stands_for[3].is_none());
        assert_eq!(stands_for[4], Some(RowItem::End { again: true, process: 7 }));
    }

    /// REQ-463: asked where something could be lost, and about a process that came in the place of the one the menu was for.
    #[test]
    fn what_could_be_lost_is_asked_about() {
        assert!(is_asked((7, true), 7) && is_asked((8, false), 7) && is_asked((8, true), 7));
        assert!(!is_asked((7, false), 7));
    }

    #[test]
    fn the_step_says_what_is_lost_and_of_which() {
        for (again, begins) in [(true, "重新启动「音乐」"), (false, "结束「音乐」")] {
            let what = EndPlugin { key: ft_launcher_core::session::plugin_key("music"), name: "音乐".into(), again, process: 1 };
            assert!(prompt(&what).starts_with(begins) && prompt(&what).contains("丢失"));
        }
    }
}
