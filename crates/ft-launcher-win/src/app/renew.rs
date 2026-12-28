//! 更新 in the input window's bar (`docs/06-update/design.md`, "In the input window"): what there is of an update of the
//! program or of its plug-ins, what one press does, and what says that it is in.
//!
//! One press brings in all there is: the plug-ins first, as 全部更新 does and with no restart, then the program, whose
//! installer starts the new version. Once it is in, the input window comes up, with an effect and the words for it. That is
//! for what the person asked for here (and for 重新启动以更新, whose new version shows its window too): an update that came in
//! on its own shows nothing. The window comes up without the foreground, for the person may be typing elsewhere by then, and
//! goes again if nobody takes it.
//!
//! Nothing here reaches a network or changes a file: `update.rs` and `plugins.rs` do, by their own rules.

use std::cell::{Cell, RefCell};

use ft_common::trf;
use ft_plugin_core::version::Version;
use ft_ui::footer::{Renewal, TELLS};
use ft_update_core::text;

use super::*;

/// Where the window could not come up for it, the next one within this time still tells.
const WAITS: Duration = Duration::from_secs(10 * 60);
/// How long the bar says that it failed.
const FAILED: Duration = Duration::from_secs(6);
/// The ring takes at least this long from empty to full, also where everything is here at once.
const FILLS: f32 = 0.35;
/// The window that came up by itself is looked at when its words are gone, and as often from then on while the pointer is on it.
const LOOK_MS: u32 = 7_600;
const AGAIN_MS: u32 = 500;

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

/// What the ring shows: it goes only forwards, and never faster than [`FILLS`].
struct Ring {
    says: String,
    part: f32,
    at: Instant,
}

thread_local! {
    static ASKED: Cell<Option<Asked>> = const { Cell::new(None) };
    static FRESH: RefCell<Option<Fresh>> = const { RefCell::new(None) };
    static FAILURE: RefCell<Option<(String, Instant)>> = const { RefCell::new(None) };
    static RING: RefCell<Option<Ring>> = const { RefCell::new(None) };
    /// The bytes of the plug-ins this press has brought in: the ring goes on from there with the program's.
    static BEFORE: Cell<u64> = const { Cell::new(0) };
    /// Where the pointer was when the window came up by itself.
    static CAME_UP: Cell<Option<POINT>> = const { Cell::new(None) };
}

/// The program's own update, for the bar. Sizes are bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Program {
    /// `size` is what is still to be fetched.
    Offer { version: String, size: u64 },
    Fetching { here: u64, all: u64 },
    Restarting,
}

/// How far 全部更新 is: how many plug-ins, and how much of their packages is here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Plugins {
    pub count: usize,
    pub here: u64,
    pub all: u64,
}

fn count(n: usize) -> String {
    trf!(zh: ("{n} 个插件"), en: ("{}", ft_common::lang::count(n as u64, "plug-in", "plug-ins")))
}

fn share(here: u64, all: u64) -> Option<f32> {
    Some(here as f32 / all.max(1) as f32)
}

/// What the bar shows of these. `both`: the program comes after the plug-ins that are under way; `before`: the bytes that
/// came before the program's.
fn mark_of(program: Option<Program>, plugins: usize, under: Option<Plugins>, both: bool, before: u64) -> Option<Renewal> {
    Some(match (program, under) {
        (Some(Program::Restarting), _) => Renewal::Under { says: text::RESTARTING.to_string(), part: None },
        (Some(Program::Fetching { here, all }), _) => Renewal::Under { says: text::FETCHING.to_string(), part: share(before + here, before + all) },
        (program, Some(p)) => {
            let after = match program {
                Some(Program::Offer { size, .. }) if both => size,
                _ => 0,
            };
            Renewal::Under { says: trf!("更新 {}", "Updating {}", count(p.count)), part: share(p.here, p.all + after) }
        }
        (Some(Program::Offer { version, .. }), _) => {
            let what = if plugins > 0 { format!("{version} + {}", count(plugins)) } else { version };
            Renewal::Offer { verb: text::UPDATE_RESTARTS.to_string(), what, restarts: true }
        }
        (None, _) if plugins > 0 => Renewal::Offer { verb: text::UPDATE.to_string(), what: count(plugins), restarts: false },
        (None, _) => return None,
    })
}

fn mark() -> Option<Renewal> {
    mark_of(update::bar(), plugins::offered(), plugins::under_way(), ASKED.get() == Some(Asked::Plugins), BEFORE.get())
}

/// How much of the ring is filled `now`, on its way to `part`.
fn fills(ring: &mut Ring, part: f32, now: Instant) -> f32 {
    let most = ring.part + now.saturating_duration_since(ring.at).as_secs_f32() / FILLS;
    ring.part = part.min(most).max(ring.part).min(1.0);
    ring.at = now;
    ring.part
}

/// The update's part of a frame: what the bar says, and since when the window shows that one is in. `a` is the app's state.
pub(super) fn draw(a: &App, scene: &mut ft_ui::input_window::Scene) {
    let shown = a.surface.shown() == Some(Mode::Launcher);
    let now = Instant::now();
    if let Some(under) = still_fills(shown, now) {
        scene.footer.renewal = Some(under);
    } else if let Some((says, at)) = told(shown, now) {
        scene.fresh = Some(at);
        scene.footer.renewal = Some(Renewal::Done { says, at });
    } else if !a.plugins.is_open() && a.session.confirm().is_none() {
        scene.footer.renewal = failed(now).or_else(|| mark().map(|m| filled(m, now)));
    }
}

/// `mark` with its ring as far as it is.
fn filled(mark: Renewal, now: Instant) -> Renewal {
    RING.with(|r| {
        let mut r = r.borrow_mut();
        match mark {
            Renewal::Under { says, part: Some(part) } => {
                let ring = r.get_or_insert_with(|| Ring { says: String::new(), part: 0.0, at: now });
                ring.says.clone_from(&says);
                Renewal::Under { says, part: Some(fills(ring, part, now)) }
            }
            other => {
                *r = None;
                other
            }
        }
    })
}

/// It is in, but the ring the person looks at is not full yet: that comes first.
fn still_fills(shown: bool, now: Instant) -> Option<Renewal> {
    let news = FRESH.with(|f| f.borrow().as_ref().is_some_and(|f| f.seen.is_none()));
    if !shown || !news {
        return None;
    }
    RING.with(|r| {
        let mut r = r.borrow_mut();
        let ring = r.as_mut()?;
        let part = fills(ring, 1.0, now);
        if part >= 1.0 {
            *r = None;
            return None;
        }
        Some(Renewal::Under { says: ring.says.clone(), part: Some(part) })
    })
}

/// What is told now, and for how long already, in seconds. The time begins with the first frame of a window that shows.
pub(super) fn told(shown: bool, now: Instant) -> Option<(String, f32)> {
    FRESH.with(|f| {
        let mut f = f.borrow_mut();
        let fresh = f.as_mut()?;
        let over = match fresh.seen {
            Some(at) => now.saturating_duration_since(at).as_secs_f32() >= TELLS,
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

/// One that failed, while the bar says so.
fn failed(now: Instant) -> Option<Renewal> {
    FAILURE.with(|f| {
        let mut f = f.borrow_mut();
        f.take_if(|(_, since)| now.saturating_duration_since(*since) >= FAILED);
        f.as_ref().map(|(why, _)| Renewal::Failed { says: text::FAILED.to_string(), verb: text::AGAIN.to_string(), why: why.clone() })
    })
}

/// Says why it failed: in the bar while the person looks at that, else in a notice.
fn fail(why: &str) {
    log(&format!("update: what 立即更新 asked for did not come in: {why}"));
    let seen = with(|a| a.surface.shown() == Some(Mode::Launcher) && !a.plugins.is_open() && a.session.confirm().is_none()).unwrap_or(false);
    if !seen {
        return show_notice(why);
    }
    FAILURE.with(|f| *f.borrow_mut() = Some((why.to_string(), Instant::now())));
    gui::refresh();
}

/// 立即更新 pressed.
pub(super) fn pressed() {
    if ASKED.get().is_some() {
        return;
    }
    FAILURE.with(|f| *f.borrow_mut() = None);
    RING.with(|r| *r.borrow_mut() = None);
    BEFORE.set(0);
    let plugins = plugins::offered();
    log(&format!("update: 立即更新 clicked ({plugins} plug-in(s))"));
    if plugins == 0 {
        program();
        // Nothing of it was there any more, or the press was on one that failed.
        return gui::refresh();
    }
    ASKED.set(Some(Asked::Plugins));
    plugins::act(settings::plugins::PluginsAct::UpdateAll);
    // Not begun after all: the folders were read again, or another step came first.
    if ASKED.get() == Some(Asked::Plugins) && plugins::under_way().is_none() {
        ASKED.set(None);
        if program() {
            show_notice(&plugins::said());
        } else {
            fail(&plugins::said());
        }
    }
}

/// The program's part of the press, if there is one: whether it goes on.
fn program() -> bool {
    if !matches!(update::bar(), Some(Program::Offer { .. })) {
        return false;
    }
    ASKED.set(Some(Asked::Program));
    update::act(settings::more::UpdateAct::Install);
    program_moved();
    ASKED.get() == Some(Asked::Program)
}

/// 全部更新 has ended, whoever pressed it: what went in with `bytes` of packages, and what is said of those that did not.
pub(super) fn plugins_came(done: &[(String, Version)], bytes: u64, failed: Option<&str>) {
    if ASKED.get() != Some(Asked::Plugins) {
        return;
    }
    ASKED.set(None);
    BEFORE.set(bytes);
    // The new version's own window tells of the end.
    let goes_on = program();
    if let Some(why) = failed {
        // The bar has something else to say.
        if goes_on || !done.is_empty() { show_notice(why) } else { fail(why) }
    }
    if goes_on {
        return;
    }
    over();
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

/// Nothing is waited for any more: a download that begins elsewhere fills a ring of its own.
fn over() {
    ASKED.set(None);
    BEFORE.set(0);
}

/// The program's update went on, or did not: one the person asked for that came to nothing is said.
pub(super) fn program_moved() {
    if ASKED.get() != Some(Asked::Program) || matches!(update::bar(), Some(Program::Fetching { .. } | Program::Restarting)) {
        return;
    }
    over();
    if let Some(why) = update::failure() {
        fail(&why);
    }
}

/// The person was asked about a note that is not saved, and chose not to update now.
pub(super) fn called_off() {
    if ASKED.get() == Some(Asked::Program) {
        over();
    }
}

/// An update the person asked for is in. The window tells it when it is next up.
pub(super) fn came(says: String) {
    FRESH.with(|f| *f.borrow_mut() = Some(Fresh { says, since: Instant::now(), seen: None }));
}

fn look_after(ms: Option<u32>) {
    // SAFETY: our own timer.
    unsafe {
        match ms {
            Some(ms) => drop(SetTimer(Some(handles().hwnd), TOLD_TIMER, ms, None)),
            None => drop(KillTimer(Some(handles().hwnd), TOLD_TIMER)),
        }
    }
}

/// The input window comes up to tell it, where a summon would bring it up; over a full-screen program, over the history or
/// under a question of ours it waits for the next one. The foreground stays where it is.
pub(super) fn come_up() {
    match with(|a| (a.surface.shown(), a.gate.allows_summon())) {
        Some((Some(Mode::Launcher), _)) => gui::refresh(),
        Some((None, true)) if !modal_open() => {
            gui::quietly(|| summon_from_tray(Mode::Launcher));
            CAME_UP.set(Some(pointer()));
            look_after(Some(LOOK_MS));
        }
        _ => log("update: the input window does not come up now; the next one tells it"),
    }
}

/// What is to become of a window that came up by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Next {
    /// It is the person's, or gone.
    Settled,
    Look,
    Hide,
}

/// `shown`, `front`: the window is up, and has the foreground. `busy`: a menu or a question of ours is up. `on`: the pointer
/// is over it and has moved since the window came up under it.
fn next(shown: bool, front: bool, busy: bool, on: bool) -> Next {
    match (shown && !front, busy || on) {
        (false, _) => Next::Settled,
        (true, true) => Next::Look,
        (true, false) => Next::Hide,
    }
}

/// The person called the window: one that came up by itself is theirs now, also where Windows left the foreground elsewhere.
pub(super) fn called() {
    if CAME_UP.take().is_some() {
        look_after(None);
    }
}

/// The window came up by itself some seconds ago: it goes unless the person has taken it.
pub(super) fn look() {
    let Some(from) = CAME_UP.get() else { return look_after(None) };
    let shown = with(|a| a.surface.shown() == Some(Mode::Launcher)).unwrap_or(false);
    // SAFETY: a plain query.
    let front = counts_as_ours(unsafe { GetForegroundWindow() });
    let at = pointer();
    match next(shown, front, modal_open(), (at.x, at.y) != (from.x, from.y) && away::over_input()) {
        Next::Look => return look_after(Some(AGAIN_MS)),
        Next::Settled => {}
        Next::Hide => {
            log("update: nobody took the input window that came up by itself; it goes");
            dispatch(Event::Deactivated);
        }
    }
    CAME_UP.set(None);
    look_after(None);
}

/// Test builds only: `renewal\t<offer, under, done, failed or none>\t<words>`.
#[cfg(feature = "desktop-tests")]
pub(super) fn test_line() -> String {
    let fresh = FRESH.with(|f| f.borrow().as_ref().map(|f| f.says.clone()));
    let (kind, says) = match fresh.map(|says| Renewal::Done { says, at: 0.0 }).or_else(|| failed(Instant::now())).or_else(mark) {
        None => ("none", String::new()),
        Some(Renewal::Offer { verb, what, .. }) => ("offer", format!("{verb} {what}")),
        Some(Renewal::Under { says, .. }) => ("under", says),
        Some(Renewal::Done { says, .. }) => ("done", says),
        Some(Renewal::Failed { says, why, .. }) => ("failed", format!("{says} {why}")),
    };
    format!("renewal\t{kind}\t{says}\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offer(verb: &str, what: &str) -> Option<Renewal> {
        Some(Renewal::Offer { verb: verb.into(), what: what.into(), restarts: verb != "更新" })
    }

    fn program(size: u64) -> Option<Program> {
        Some(Program::Offer { version: "0.14.0".into(), size })
    }

    fn under(says: &str, part: Option<f32>) -> Option<Renewal> {
        Some(Renewal::Under { says: says.into(), part })
    }

    #[test]
    fn the_bar_offers_what_there_is_and_says_when_it_restarts() {
        assert_eq!(mark_of(None, 0, None, false, 0), None);
        assert_eq!(mark_of(program(9), 0, None, false, 0), offer("更新并重启", "0.14.0"));
        assert_eq!(mark_of(None, 2, None, false, 0), offer("更新", "2 个插件"));
        assert_eq!(mark_of(program(9), 1, None, false, 0), offer("更新并重启", "0.14.0 + 1 个插件"));
    }

    #[test]
    fn one_ring_fills_over_the_plug_ins_and_the_program() {
        let half = Some(Plugins { count: 2, here: 50, all: 100 });
        assert_eq!(mark_of(None, 0, half, true, 0), under("更新 2 个插件", Some(0.5)));
        assert_eq!(mark_of(program(300), 0, half, true, 0), under("更新 2 个插件", Some(0.125)), "the program is still to come");
        assert_eq!(mark_of(program(0), 0, half, true, 0), under("更新 2 个插件", Some(0.5)), "its file is here already");
        assert_eq!(mark_of(program(300), 0, half, false, 0), under("更新 2 个插件", Some(0.5)), "pressed on the page: the program does not follow");
        let fetching = |here| Some(Program::Fetching { here, all: 300 });
        assert_eq!(mark_of(fetching(0), 1, None, false, 100), under("下载更新", Some(0.25)), "it goes on from there");
        assert_eq!(mark_of(fetching(300), 1, None, false, 100), under("下载更新", Some(1.0)));
        assert_eq!(mark_of(Some(Program::Restarting), 1, None, false, 0), under("正在重启…", None));
    }

    #[test]
    fn the_ring_goes_forwards_only_and_is_seen_to_fill() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let part = |r: Renewal| match r {
            Renewal::Under { part, .. } => part.unwrap(),
            other => panic!("{other:?}"),
        };
        let shows = |to: f32, ms| part(filled(under("更新 2 个插件", Some(to)).unwrap(), at(ms)));
        assert_eq!(shows(1.0, 0), 0.0, "also where all of it is here at once");
        assert!((shows(1.0, 175) - 0.5).abs() < 0.01);
        assert!((shows(0.2, 180) - 0.5).abs() < 0.01, "not back");
        came("已更新 2 个插件".into());
        assert_eq!(still_fills(false, at(200)), None, "nobody looks");
        assert!(part(still_fills(true, at(200)).unwrap()) < 1.0, "first the ring");
        assert_eq!(still_fills(true, at(900)), None);
        assert_eq!(told(true, at(900)).unwrap().1, 0.0, "then the words");
        assert_eq!(told(true, at(900) + Duration::from_secs(8)), None);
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
        assert_eq!(told(true, at(107)), None);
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
        plugins_came(&[("Echo".into(), Version::parse("0.2.0").unwrap())], 0, None);
        assert_eq!(told(true, Instant::now()), None);
    }

    #[test]
    fn a_failure_is_said_for_a_while() {
        let now = Instant::now();
        FAILURE.with(|f| *f.borrow_mut() = Some(("下载失败".into(), now)));
        assert!(matches!(failed(now), Some(Renewal::Failed { why, .. }) if why == "下载失败"));
        assert_eq!(failed(now + FAILED), None);
        assert_eq!(failed(now), None, "and not again");
    }

    #[test]
    fn a_window_that_came_up_by_itself_goes_unless_somebody_takes_it() {
        assert_eq!(next(true, false, false, false), Next::Hide);
        assert_eq!(next(true, false, false, true), Next::Look, "the pointer went to it");
        assert_eq!(next(true, false, true, false), Next::Look, "a question of ours is up");
        assert_eq!(next(true, true, false, false), Next::Settled);
        assert_eq!(next(false, false, false, false), Next::Settled);
    }
}
