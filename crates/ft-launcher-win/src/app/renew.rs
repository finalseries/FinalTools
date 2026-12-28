//! 立即更新 in the input window's bar (`docs/06-update/design.md`, "In the input window"): what there is of an update of the
//! program or of its plug-ins, what one press does, and what says that it is in.
//!
//! One press brings in all there is: the plug-ins first, as 全部更新 does and with no restart, then the program, whose
//! installer starts the new version. Once it is in, the input window comes up, with an effect and the words for it. That is
//! for what the person asked for here (and for 重新启动以更新, whose new version shows its window too): an update that came in
//! on its own shows nothing.
//!
//! Nothing here reaches a network or changes a file: `update.rs` and `plugins.rs` do, by their own rules.

use std::cell::{Cell, RefCell};

use ft_common::trf;
use ft_plugin_core::version::Version;
use ft_ui::footer::Renewal;

use super::*;

/// The words that it is in stay this long after the window first showed them.
const TELLS: Duration = Duration::from_secs(7);
/// Where the window could not come up for it, the next one within this time still tells.
const WAITS: Duration = Duration::from_secs(10 * 60);

/// What a press is waiting for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asked {
    Plugins,
    Program,
}

/// An update that is in, and not told for long enough yet.
struct Fresh {
    says: String,
    since: Instant,
    /// When the window first showed it.
    seen: Option<Instant>,
}

thread_local! {
    static ASKED: Cell<Option<Asked>> = const { Cell::new(None) };
    static FRESH: RefCell<Option<Fresh>> = const { RefCell::new(None) };
}

/// The program's own update, for the bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Program {
    Offer(String),
    /// With how much of it is here, in hundredths.
    Fetching(u8),
    Restarting,
}

/// How far 全部更新 is: the how-manieth of how many.
pub(super) type Place = (usize, usize);

/// What the bar shows of these.
fn mark_of(program: Option<Program>, plugins: usize, under: Option<Place>) -> Option<Renewal> {
    let count = |n: usize| trf!(zh: ("{n} 个插件"), en: ("{}", ft_common::lang::count(n as u64, "plug-in", "plug-ins")));
    Some(match (program, under) {
        (Some(Program::Restarting), _) => Renewal::Under { says: ft_update_core::text::RESTARTING.to_string(), part: 100 },
        (Some(Program::Fetching(part)), _) => Renewal::Under { says: ft_update_core::text::fetching(part), part },
        (_, Some((at, of))) => Renewal::Under { says: trf!("正在更新插件 {at}/{of}", "Updating plug-ins {at}/{of}"), part: (at.saturating_sub(1) * 100 / of.max(1)) as u8 },
        (Some(Program::Offer(v)), _) if plugins > 0 => Renewal::Offer { what: trf!("{v} 和 {}", "{v} and {}", count(plugins)) },
        (Some(Program::Offer(v)), _) => Renewal::Offer { what: v },
        (None, _) if plugins > 0 => Renewal::Offer { what: count(plugins) },
        (None, _) => return None,
    })
}

/// The update's part of a frame: what the bar says, and since when the window shows that one is in. `a` is the app's state.
pub(super) fn draw(a: &App, scene: &mut ft_ui::input_window::Scene) {
    let shown = a.surface.shown() == Some(Mode::Launcher);
    if let Some((says, at)) = told(shown, Instant::now()) {
        scene.fresh = Some(at);
        scene.footer.renewal = Some(Renewal::Done { says });
    } else if !a.plugins.is_open() && a.session.confirm().is_none() {
        scene.footer.renewal = mark_of(update::bar(), plugins::offered(), plugins::under_way());
    }
}

/// What is told now, and for how long already, in seconds. The time begins with the first frame of a window that shows.
pub(super) fn told(shown: bool, now: Instant) -> Option<(String, f32)> {
    FRESH.with(|f| {
        let mut f = f.borrow_mut();
        let fresh = f.as_mut()?;
        let over = match fresh.seen {
            Some(at) => now.saturating_duration_since(at) >= TELLS,
            None => now.saturating_duration_since(fresh.since) >= WAITS,
        };
        if over {
            *f = None;
            return None;
        }
        if !shown {
            return None;
        }
        let at = *fresh.seen.get_or_insert(now);
        Some((fresh.says.clone(), now.saturating_duration_since(at).as_secs_f32()))
    })
}

/// 立即更新 pressed.
pub(super) fn pressed() {
    if ASKED.get().is_some() {
        return;
    }
    let plugins = plugins::offered();
    log(&format!("update: 立即更新 clicked ({plugins} plug-in(s))"));
    if plugins == 0 {
        return program();
    }
    ASKED.set(Some(Asked::Plugins));
    plugins::act(settings::plugins::PluginsAct::UpdateAll);
    // Not begun after all: the folders were read again, or another step came first.
    if ASKED.get() == Some(Asked::Plugins) && plugins::under_way().is_none() {
        ASKED.set(None);
        show_notice(&plugins::said());
        program();
    }
}

/// The program's part of the press, if there is one.
fn program() {
    if !matches!(update::bar(), Some(Program::Offer(_))) {
        return;
    }
    ASKED.set(Some(Asked::Program));
    update::act(settings::more::UpdateAct::Install);
    program_moved();
}

/// 全部更新 has ended, whoever pressed it: what went in, and what is said of those that did not.
pub(super) fn plugins_came(done: &[(String, Version)], failed: Option<&str>) {
    if ASKED.get() != Some(Asked::Plugins) {
        return;
    }
    ASKED.set(None);
    if let Some(why) = failed {
        show_notice(why);
    }
    if matches!(update::bar(), Some(Program::Offer(_))) {
        // The new version's own window tells of the end.
        return program();
    }
    if let Some(says) = plugins_say(done) {
        came(says);
        come_up();
    }
}

fn plugins_say(done: &[(String, Version)]) -> Option<String> {
    Some(match done {
        [] => return None,
        [(name, v)] => trf!("「{name}」已更新到 {v}", "“{name}” updated to {v}"),
        all => trf!("已更新 {} 个插件", "{} plug-ins updated", all.len()),
    })
}

/// The program's update went on, or did not: one the person asked for that came to nothing is said.
pub(super) fn program_moved() {
    if ASKED.get() != Some(Asked::Program) || matches!(update::bar(), Some(Program::Fetching(_) | Program::Restarting)) {
        return;
    }
    ASKED.set(None);
    if let Some(why) = update::failure() {
        show_notice(&why);
    }
}

/// The person was asked about a note that is not saved, and chose not to update now.
pub(super) fn called_off() {
    if ASKED.get() == Some(Asked::Program) {
        ASKED.set(None);
    }
}

/// An update the person asked for is in. The window tells it when it is next up.
pub(super) fn came(says: String) {
    FRESH.with(|f| *f.borrow_mut() = Some(Fresh { says, since: Instant::now(), seen: None }));
}

/// The input window comes up to tell it, where a summon would bring it up; over a full-screen program, over the history or
/// under a question of ours it waits for the next one.
fn come_up() {
    match with(|a| (a.surface.shown(), a.gate.allows_summon())) {
        Some((Some(Mode::Launcher), _)) => gui::refresh(),
        Some((None, true)) if !modal_open() => summon_from_tray(Mode::Launcher),
        _ => log("update: the input window does not come up now; the next one tells it"),
    }
}

/// Test builds only: `renewal\t<offer, under, done or none>\t<words>`.
#[cfg(feature = "desktop-tests")]
pub(super) fn test_line() -> String {
    let fresh = FRESH.with(|f| f.borrow().as_ref().map(|f| f.says.clone()));
    let (kind, says) = match fresh.map(|says| Renewal::Done { says }).or_else(|| mark_of(update::bar(), plugins::offered(), plugins::under_way())) {
        None => ("none", String::new()),
        Some(Renewal::Offer { what }) => ("offer", what),
        Some(Renewal::Under { says, .. }) => ("under", says),
        Some(Renewal::Done { says }) => ("done", says),
    };
    format!("renewal\t{kind}\t{says}\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offer(what: &str) -> Option<Renewal> {
        Some(Renewal::Offer { what: what.into() })
    }

    #[test]
    fn the_bar_offers_what_there_is() {
        assert_eq!(mark_of(None, 0, None), None);
        assert_eq!(mark_of(Some(Program::Offer("0.14.0".into())), 0, None), offer("0.14.0"));
        assert_eq!(mark_of(None, 2, None), offer("2 个插件"));
        assert_eq!(mark_of(Some(Program::Offer("0.14.0".into())), 1, None), offer("0.14.0 和 1 个插件"));
    }

    #[test]
    fn what_is_under_way_goes_before_what_is_offered() {
        let under = |says: &str, part| Some(Renewal::Under { says: says.into(), part });
        assert_eq!(mark_of(Some(Program::Offer("0.14.0".into())), 1, Some((2, 4))), under("正在更新插件 2/4", 25));
        assert_eq!(mark_of(Some(Program::Fetching(40)), 1, None), under("正在下载更新 40%", 40));
        assert_eq!(mark_of(Some(Program::Restarting), 1, None), under("正在重新启动…", 100));
    }

    #[test]
    fn it_is_told_from_the_first_frame_of_a_window_that_shows() {
        let start = Instant::now();
        let at = |secs| start + Duration::from_secs(secs);
        came("已更新到 0.14.0".into());
        assert_eq!(told(false, at(60)), None, "nobody sees it");
        assert_eq!(told(true, at(100)), Some(("已更新到 0.14.0".into(), 0.0)));
        assert_eq!(told(true, at(102)).unwrap().1, 2.0);
        assert_eq!(told(false, at(103)), None);
        assert_eq!(told(true, at(100) + TELLS), None);
        assert_eq!(told(true, at(101)), None, "once");
        came("已更新到 0.14.0".into());
        assert_eq!(told(true, Instant::now() + WAITS), None, "too long ago to be news");
    }

    #[test]
    fn the_words_name_one_plug_in_and_count_more() {
        let v = |s: &str| Version::parse(s).unwrap();
        assert_eq!(plugins_say(&[]), None);
        assert_eq!(plugins_say(&[("Echo".into(), v("0.2.0"))]).as_deref(), Some("「Echo」已更新到 0.2.0"));
        assert_eq!(plugins_say(&[("Echo".into(), v("0.2.0")), ("Unit".into(), v("1.0.0"))]).as_deref(), Some("已更新 2 个插件"));
    }

    #[test]
    fn what_was_updated_on_its_own_or_from_the_pages_is_not_told_here() {
        plugins_came(&[("Echo".into(), Version::parse("0.2.0").unwrap())], None);
        assert_eq!(told(true, Instant::now()), None);
    }
}
