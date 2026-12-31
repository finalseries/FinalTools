//! 更新 in the input window's bar (`docs/06-update/design.md`, "In the input window"): what there is of an update of the
//! program or of its plug-ins, what one press does, and what says that it is in.
//!
//! One press brings in all there is: the plug-ins first, as 全部更新 does and with no restart, then the program, whose
//! installer starts the new version. Once it is in, the input window comes up, with an effect and the words for it. That is
//! for what the person asked for here (and for 重新启动以更新, whose new version shows its window too). The window comes up without
//! the foreground, for the person may be typing elsewhere by then, and goes again if nobody takes it.
//!
//! An update that came in on its own brings nothing up. The next time the person has the window, the bar says it where the
//! button was, with no effect ([`Unasked`]): else a button they saw would be gone, and nothing would say why.
//!
//! Nothing here reaches a network or changes a file: `update.rs` and `plugins.rs` do, by their own rules.

use std::cell::{Cell, RefCell};

use ft_common::trf;
use ft_plugin_core::version::Version;
use ft_ui::footer::{Renewal, TELLS};
use ft_update_core::text;

use super::*;
#[cfg(test)]
use tests::stand_in::{bar, failure, install};
#[cfg(not(test))]
use update::{bar, failure};

#[cfg(not(test))]
fn install() {
    update::act(settings::more::UpdateAct::Install);
}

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

/// What the button named when it was pressed: the program's version, and the plug-ins by id. Nothing else is brought in for
/// that press, nor what was found since, nor when it is tried again.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Agreed {
    program: Option<String>,
    plugins: Vec<(String, Version)>,
}

impl Agreed {
    /// The number a press brings back for it.
    fn asks(&self) -> u64 {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut h = DefaultHasher::new();
        self.program.hash(&mut h);
        for (id, version) in &self.plugins {
            (id, version.to_string()).hash(&mut h);
        }
        h.finish()
    }

    fn if_any(self) -> Option<Agreed> {
        (self.program.is_some() || !self.plugins.is_empty()).then_some(self)
    }
}

/// An update that is in, and not told for long enough yet.
struct Fresh {
    says: String,
    since: Instant,
    /// When the window first showed it.
    seen: Option<Instant>,
}

/// What came in on its own, for the next window the person calls up, however late that is.
struct Unasked {
    /// The version of the program that runs now.
    program: Option<String>,
    /// Each with its id and its name.
    plugins: Vec<(String, String, Version)>,
    /// The first and the latest frame that said it.
    seen: Option<(Instant, Instant)>,
}

impl Unasked {
    const NOTHING: Unasked = Unasked { program: None, plugins: Vec::new(), seen: None };

    /// It was up for long enough.
    fn is_read(&self) -> bool {
        self.seen.is_some_and(|(since, last)| last.saturating_duration_since(since) >= READ)
    }
}

/// Words that were up for this long were read. A window that went sooner says them again the next time.
const READ: Duration = Duration::from_secs(2);
/// Frames that say it are never this far apart, unless the bar had no place for it in between.
const APART: Duration = Duration::from_secs(1);

/// What the ring shows: it goes only forwards, and never faster than [`FILLS`].
struct Ring {
    says: String,
    part: f32,
    at: Instant,
}

thread_local! {
    static ASKED: Cell<Option<Asked>> = const { Cell::new(None) };
    static AGREED: RefCell<Agreed> = const { RefCell::new(Agreed { program: None, plugins: Vec::new() }) };
    /// The plug-ins this press has brought in, while the program is still to come: told should it not come.
    static CAME_IN: RefCell<Vec<(String, Version)>> = const { RefCell::new(Vec::new()) };
    /// The program's part begins just now: [`program`] itself says what comes of that.
    static BEGINS: Cell<bool> = const { Cell::new(false) };
    static FRESH: RefCell<Option<Fresh>> = const { RefCell::new(None) };
    static UNASKED: RefCell<Unasked> = const { RefCell::new(Unasked::NOTHING) };
    static FAILURE: RefCell<Option<(String, Instant)>> = const { RefCell::new(None) };
    static RING: RefCell<Option<Ring>> = const { RefCell::new(None) };
    /// The bytes of the plug-ins this press has brought in: the ring goes on from there with the program's.
    static BEFORE: Cell<u64> = const { Cell::new(0) };
    /// The program's file was still to come, at least in part, when the button was pressed: then the ring counts it.
    static COUNTS: Cell<bool> = const { Cell::new(false) };
    /// Where the pointer was when the window came up by itself.
    static CAME_UP: Cell<Option<POINT>> = const { Cell::new(None) };
}

/// The program's own update, for the bar. Sizes are bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Program {
    /// A check is under way.
    Checking,
    /// `all` is the size of its file, and `here` what has come of it unasked.
    Offer { version: String, here: u64, all: u64 },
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
    trf!(zh: ("{n} 个扩展"), en: ("{}", ft_common::lang::count(n as u64, "extension", "extensions")))
}

fn share(here: u64, all: u64) -> Option<f32> {
    Some(here as f32 / all.max(1) as f32)
}

/// What the bar shows of these. `both`: the program's file counts with the plug-ins that are under way; `before`: the bytes that
/// came before the program's.
fn mark_of(program: Option<Program>, plugins: usize, under: Option<Plugins>, both: bool, before: u64) -> Option<Renewal> {
    Some(match (program, under) {
        (Some(Program::Restarting), _) => Renewal::Under { says: text::RESTARTING.to_string(), part: None },
        (Some(Program::Fetching { here, all }), _) => Renewal::Under { says: text::FETCHING.to_string(), part: share(before + here, before + all) },
        (program, Some(p)) => {
            let (here, all) = match program {
                Some(Program::Offer { here, all, .. }) if both => (here, all),
                _ => (0, 0),
            };
            Renewal::Under { says: trf!("更新 {}", "Updating {}", count(p.count)), part: share(p.here + here, p.all + all) }
        }
        (Some(Program::Offer { version, .. }), _) => {
            let what = if plugins > 0 { format!("{version} + {}", count(plugins)) } else { version };
            Renewal::Offer { verb: text::UPDATE_RESTARTS.to_string(), what, restarts: true }
        }
        // What it finds may be the program's, so nothing is offered before that.
        (Some(Program::Checking), _) => return None,
        (None, _) if plugins > 0 => Renewal::Offer { verb: text::UPDATE.to_string(), what: count(plugins), restarts: false },
        (None, _) => return None,
    })
}

/// What there is, read once for a frame or a press.
struct Now {
    program: Option<Program>,
    plugins: Vec<(String, Version)>,
    /// A step of the store is under way.
    stepping: bool,
}

impl Now {
    fn read() -> Now {
        Now { program: bar(), plugins: plugins::offered(), stepping: plugins::stepping() }
    }

    fn mark(&self) -> Option<Renewal> {
        let both = ASKED.get() == Some(Asked::Plugins) && COUNTS.get() && agreed(self.program.as_ref());
        let mark = mark_of(self.program.clone(), self.plugins.len(), plugins::under_way(), both, BEFORE.get());
        mark.filter(|m| !(matches!(m, Renewal::Offer { .. }) && self.stepping))
    }

    /// What a press on the offer asks for: all there is, while a press can begin something.
    fn offered(&self) -> Option<Agreed> {
        if ASKED.get().is_some() || self.stepping || self.program == Some(Program::Checking) {
            return None;
        }
        let program = match &self.program {
            Some(Program::Offer { version, .. }) => Some(version.clone()),
            _ => None,
        };
        Agreed { program, plugins: self.plugins.clone() }.if_any()
    }

    /// What 重试 asks for: what the last press named, as far as that can still be brought in.
    fn again(&self) -> Option<Agreed> {
        let now = self.offered()?;
        AGREED.with(|a| {
            let named = a.borrow();
            let plugins = now.plugins.into_iter().filter(|p| named.plugins.contains(p)).collect();
            Agreed { program: now.program.filter(|v| named.program.as_ref() == Some(v)), plugins }.if_any()
        })
    }
}

/// Whether the press named this very release.
fn agreed(program: Option<&Program>) -> bool {
    matches!(program, Some(Program::Offer { version, .. }) if AGREED.with(|a| a.borrow().program.as_ref() == Some(version)))
}

/// The next ring begins empty.
pub(super) fn ring_gone() {
    RING.with(|r| *r.borrow_mut() = None);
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
    } else {
        let free = !a.plugins.is_open() && a.session.confirm().is_none();
        (scene.footer.renewal, scene.footer.asks) = shows(free, now);
        // It stands before an offer for its few seconds, and never before what is under way or has failed.
        if shown && free && scene.footer.says.is_none() && matches!(scene.footer.renewal, None | Some(Renewal::Offer { .. })) {
            if let Some((says, at)) = told_unasked(now, plugins::has) {
                (scene.footer.renewal, scene.footer.asks) = (Some(Renewal::Done { says, at }), 0);
            }
        }
    }
}

/// What the next window will say of what came in on its own.
#[cfg(test)]
pub(super) fn unasked() -> Option<String> {
    UNASKED.with(|u| unasked_say(&u.borrow()))
}

/// As a frame drawn now would have it.
#[cfg(test)]
pub(super) fn asks() -> u64 {
    shows(true, Instant::now()).1
}

/// What failed, what is under way or what there is, where the bar is `free` for it; and the number for what a press on that
/// asks for.
fn shows(free: bool, at: Instant) -> (Option<Renewal>, u64) {
    let (shown, asks) = if free {
        let now = Now::read();
        let shown = failed(at, &now).or_else(|| now.mark().map(|m| filled(m, at)));
        let asks = match shown {
            Some(Renewal::Offer { .. }) => now.offered(),
            Some(Renewal::Failed { .. }) => now.again(),
            _ => None,
        };
        (shown, asks.map_or(0, |a| a.asks()))
    } else {
        (None, 0)
    };
    if !matches!(shown, Some(Renewal::Under { part: Some(_), .. })) {
        ring_gone();
    }
    (shown, asks)
}

/// `mark` with its ring as far as it is.
fn filled(mark: Renewal, now: Instant) -> Renewal {
    let Renewal::Under { says, part: Some(part) } = mark else { return mark };
    RING.with(|r| {
        let mut r = r.borrow_mut();
        let ring = r.get_or_insert_with(|| Ring { says: String::new(), part: 0.0, at: now });
        ring.says.clone_from(&says);
        Renewal::Under { says, part: Some(fills(ring, part, now)) }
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
fn failed(at: Instant, now: &Now) -> Option<Renewal> {
    FAILURE.with(|f| {
        let mut f = f.borrow_mut();
        f.take_if(|(_, since)| at.saturating_duration_since(*since) >= FAILED);
        f.as_ref().map(|(why, _)| Renewal::Failed { says: text::FAILED.to_string(), verb: now.again().map(|_| text::AGAIN.to_string()), why: why.clone() })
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

/// 立即更新 pressed, or 重试 on one that failed: `asks` is what the frame under the press named.
pub(super) fn pressed(asks: u64) {
    let now = Now::read();
    let Some(named) = [now.again(), now.offered()].into_iter().flatten().find(|a| a.asks() == asks) else {
        // Something else is there by now: the next frame names it, for a press of its own.
        return gui::refresh();
    };
    let plugins = named.plugins.clone();
    COUNTS.set(matches!(now.program, Some(Program::Offer { here, all, .. }) if here < all));
    AGREED.with(|a| *a.borrow_mut() = named);
    FAILURE.with(|f| *f.borrow_mut() = None);
    ring_gone();
    BEFORE.set(0);
    CAME_IN.with(|c| c.borrow_mut().clear());
    log(&format!("update: 立即更新 clicked ({} plug-in(s))", plugins.len()));
    if plugins.is_empty() {
        if let After::Failed(why) = program() {
            fail(&why);
        }
        return gui::refresh();
    }
    ASKED.set(Some(Asked::Plugins));
    plugins::update_these(&plugins);
    // Not begun after all: the folders were read again, or another step came first.
    if ASKED.get() == Some(Asked::Plugins) && plugins::under_way().is_none() {
        ASKED.set(None);
        let said = plugins::said();
        match program() {
            After::GoesOn => show_notice(&said),
            After::Nothing => fail(&said),
            After::Failed(why) => fail(&ft_common::lang::sentences([said.as_str(), &why])),
        }
    }
}

/// What came of the program's part of a press.
enum After {
    /// The press named none, it is not there any more, or the person chose not to now.
    Nothing,
    GoesOn,
    /// At once, with why.
    Failed(String),
}

/// The program's part of the press, if there is one.
fn program() -> After {
    if !agreed(bar().as_ref()) {
        return After::Nothing;
    }
    ASKED.set(Some(Asked::Program));
    BEGINS.set(true);
    install();
    BEGINS.set(false);
    if ASKED.get() != Some(Asked::Program) {
        return After::Nothing;
    }
    if on_its_way() {
        return After::GoesOn;
    }
    over();
    failure().map_or(After::Nothing, After::Failed)
}

fn on_its_way() -> bool {
    matches!(bar(), Some(Program::Fetching { .. } | Program::Restarting))
}

/// 全部更新 has ended, whoever pressed it: what went in with `bytes` of packages, and what is said of those that did not.
pub(super) fn plugins_came(done: &[(String, Version)], bytes: u64, failed: Option<&str>) {
    if ASKED.get() != Some(Asked::Plugins) {
        return;
    }
    ASKED.set(None);
    BEFORE.set(bytes);
    // The new version's own window tells of the end.
    let after = program();
    if let After::GoesOn = after {
        CAME_IN.with(|c| *c.borrow_mut() = done.to_vec());
        // The bar has something else to say.
        return failed.map_or((), show_notice);
    }
    let why = match (failed, after) {
        (Some(one), After::Failed(two)) => Some(ft_common::lang::sentences([one, &two])),
        (None, After::Failed(why)) => Some(why),
        (one, _) => one.map(str::to_string),
    };
    over();
    ends(done, why.as_deref());
}

/// The press has come to its end here, without the program: what is in is told, and `why` the rest is not.
fn ends(done: &[(String, Version)], why: Option<&str>) {
    let Some(says) = plugins_say(done) else { return why.map_or((), fail) };
    // The bar has the good news to say.
    if let Some(why) = why {
        show_notice(why);
    }
    came(says);
    come_up();
}

fn plugins_say(done: &[(String, Version)]) -> Option<String> {
    Some(match done {
        [] => return None,
        [(name, v)] => trf!("「{name}」已更新到 {v}", "“{name}” updated to {v}"),
        all => trf!("已更新 {} 个扩展", "{} extensions updated", all.len()),
    })
}

/// Nothing is waited for any more: a download that begins elsewhere fills a ring of its own.
fn over() {
    ASKED.set(None);
    BEFORE.set(0);
}

/// The program's update went on, or did not: one the person asked for that came to nothing is said.
pub(super) fn program_moved() {
    if BEGINS.get() || on_its_way() {
        return;
    }
    if ASKED.get().is_none() && plugins::under_way().is_none() {
        // One pressed on the pages has ended.
        ring_gone();
    }
    if ASKED.get() != Some(Asked::Program) {
        return;
    }
    over();
    ends(&CAME_IN.take(), failure().as_deref());
}

/// The person was asked about a note that is not saved, and chose not to update now.
pub(super) fn called_off() {
    if ASKED.get() == Some(Asked::Program) {
        over();
        ends(&CAME_IN.take(), None);
    }
}

/// An update the person asked for is in. The window tells it when it is next up.
pub(super) fn came(says: String) {
    FRESH.with(|f| *f.borrow_mut() = Some(Fresh { says, since: Instant::now(), seen: None }));
}

/// Plug-in `id` was updated on its own, while no window was up: what the last one said for long enough is not said again with it.
pub(super) fn plugin_came_unasked(id: &str, name: &str, version: Version) {
    UNASKED.with(|u| {
        let mut u = u.borrow_mut();
        if u.is_read() {
            *u = Unasked::NOTHING;
        }
        u.plugins.retain(|(of, ..)| of != id);
        u.plugins.push((id.to_string(), name.to_string(), version));
        u.seen = None;
    });
}

/// This version of the program was installed on its own.
pub(super) fn program_came_unasked(version: &str) {
    UNASKED.with(|u| u.borrow_mut().program = Some(version.to_string()));
}

/// What the bar says now of what came in on its own, and for how long already, in seconds. `has`: the plug-in is still here in
/// that version.
fn told_unasked(now: Instant, has: impl Fn(&str, &Version) -> bool) -> Option<(String, f32)> {
    UNASKED.with(|u| {
        let mut u = u.borrow_mut();
        u.plugins.retain(|(id, _, version)| has(id, version));
        let says = unasked_say(&u)?;
        let since = match u.seen {
            Some((since, last)) if now.saturating_duration_since(last) < APART => since,
            // It was gone meanwhile.
            Some(_) if u.is_read() => {
                *u = Unasked::NOTHING;
                return None;
            }
            _ => now,
        };
        let at = now.saturating_duration_since(since).as_secs_f32();
        if at >= TELLS {
            *u = Unasked::NOTHING;
            return None;
        }
        u.seen = Some((since, now));
        Some((says, at))
    })
}

fn unasked_say(u: &Unasked) -> Option<String> {
    Some(match (&u.program, u.plugins.as_slice()) {
        (None, []) => return None,
        (Some(v), []) => trf!("已自动更新到 {v}", "Updated automatically to {v}"),
        (None, [(_, name, v)]) => trf!("「{name}」已自动更新到 {v}", "“{name}” updated automatically to {v}"),
        (None, all) => trf!("已自动更新 {}", "Updated automatically: {}", count(all.len())),
        (Some(v), all) => trf!("已自动更新到 {v} + {}", "Updated automatically to {v} + {}", count(all.len())),
    })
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
    let now = Now::read();
    let (kind, says) = match fresh.map(|says| Renewal::Done { says, at: 0.0 }).or_else(|| failed(Instant::now(), &now)).or_else(|| now.mark()) {
        None => ("none", String::new()),
        Some(Renewal::Offer { verb, what, .. }) => ("offer", format!("{verb} {what}")),
        Some(Renewal::Under { says, .. }) => ("under", says),
        Some(Renewal::Done { says, .. }) => ("done", says),
        Some(Renewal::Failed { says, why, .. }) => ("failed", format!("{says} {why}")),
        Some(Renewal::Tells { says, verb }) => ("tells", format!("{says} {verb}")),
    };
    let unasked = UNASKED.with(|u| unasked_say(&u.borrow())).filter(|_| matches!(kind, "none" | "offer"));
    let (kind, says) = unasked.map_or((kind, says), |says| ("done", says));
    format!("renewal\t{kind}\t{says}\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The program's update, played: what the bar has of it, and what a start of the install makes of that.
    pub(in super::super) mod stand_in {
        use super::*;

        #[derive(Default)]
        pub(in super::super::super) struct Played {
            pub now: Option<Program>,
            pub then: Option<Program>,
            pub why: Option<String>,
            pub installs: u32,
        }

        thread_local!(static PLAYED: RefCell<Option<Played>> = const { RefCell::new(None) });

        pub(in super::super::super) fn play(p: Option<Played>) -> Option<Played> {
            PLAYED.with(|l| std::mem::replace(&mut *l.borrow_mut(), p))
        }

        pub(in super::super) fn bar() -> Option<Program> {
            PLAYED.with(|l| l.borrow().as_ref().map(|p| p.now.clone())).unwrap_or_else(update::bar)
        }

        pub(in super::super) fn failure() -> Option<String> {
            PLAYED.with(|l| l.borrow().as_ref().map(|p| p.why.clone())).unwrap_or_else(update::failure)
        }

        pub(in super::super) fn install() {
            let played = PLAYED.with(|l| l.borrow_mut().as_mut().map(|p| (p.now, p.installs) = (p.then.clone(), p.installs + 1)));
            if played.is_none() {
                update::act(settings::more::UpdateAct::Install);
            }
            // As `update.rs` does with every step.
            program_moved();
        }
    }

    use stand_in::{play, Played};

    fn offer(verb: &str, what: &str) -> Option<Renewal> {
        Some(Renewal::Offer { verb: verb.into(), what: what.into(), restarts: verb != "更新" })
    }

    fn program(size: u64) -> Option<Program> {
        Some(Program::Offer { version: "0.14.0".into(), here: 0, all: size })
    }

    fn under(says: &str, part: Option<f32>) -> Option<Renewal> {
        Some(Renewal::Under { says: says.into(), part })
    }

    #[test]
    fn the_bar_offers_what_there_is_and_says_when_it_restarts() {
        assert_eq!(mark_of(None, 0, None, false, 0), None);
        assert_eq!(mark_of(program(9), 0, None, false, 0), offer("更新并重启", "0.14.0"));
        assert_eq!(mark_of(None, 2, None, false, 0), offer("更新", "2 个扩展"));
        assert_eq!(mark_of(program(9), 1, None, false, 0), offer("更新并重启", "0.14.0 + 1 个扩展"));
        assert_eq!(mark_of(Some(Program::Checking), 2, None, false, 0), None, "it may find one of the program");
        let half = Some(Plugins { count: 2, here: 1, all: 2 });
        assert_eq!(mark_of(Some(Program::Checking), 0, half, true, 0), under("更新 2 个扩展", Some(0.5)), "what is under way stays");
    }

    fn echo() -> Vec<(String, Version)> {
        vec![("Echo".into(), Version::parse("0.2.0").unwrap())]
    }

    fn names(program: Option<&str>, plugins: &[(String, Version)]) {
        AGREED.with(|a| *a.borrow_mut() = Agreed { program: program.map(Into::into), plugins: plugins.to_vec() });
    }

    /// A press that named `named` of the program, at the end of its plug-ins; the program has `now`, and its install comes to `then`.
    fn after_plugins(named: Option<&str>, now: Option<Program>, then: Option<Program>, why: Option<&str>) -> (u32, Option<Asked>, Option<String>) {
        names(named, &[]);
        ASKED.set(Some(Asked::Plugins));
        play(Some(Played { now, then, why: why.map(Into::into), installs: 0 }));
        plugins_came(&echo(), 7, None);
        let says = told(true, Instant::now()).map(|t| t.0);
        FRESH.with(|f| *f.borrow_mut() = None);
        (play(None).unwrap().installs, ASKED.take(), says)
    }

    #[test]
    fn the_program_follows_only_where_the_press_named_that_version() {
        let echo = Some("「Echo」已更新到 0.2.0".to_string());
        assert_eq!(after_plugins(Some("0.14.0"), program(9), Some(Program::Restarting), None), (1, Some(Asked::Program), None));
        assert_eq!(after_plugins(None, program(9), Some(Program::Restarting), None), (0, None, echo.clone()), "found since the press: no restart was asked for");
        assert_eq!(after_plugins(Some("0.13.9"), program(9), Some(Program::Restarting), None), (0, None, echo.clone()));
        assert_eq!(BEFORE.get(), 0);
        // It does not start: the plug-ins are told all the same, and why is not left to a bar that says something else.
        assert_eq!(after_plugins(Some("0.14.0"), program(9), program(0), Some("安装程序没有启动")), (1, None, echo));
        assert!(FAILURE.with(|f| f.borrow().is_none()));
    }

    #[test]
    fn trying_again_is_for_what_the_first_press_named() {
        play(Some(Played { now: program(9), then: Some(Program::Restarting), ..Played::default() }));
        names(None, &echo());
        FAILURE.with(|f| *f.borrow_mut() = Some(("下载扩展包失败。".into(), Instant::now())));
        assert!(matches!(shows(true, Instant::now()), (Some(Renewal::Failed { verb: None, .. }), 0)), "the plug-ins failed, and are not there any more");
        pressed(asks());
        assert_eq!((play(None).unwrap().installs, ASKED.get()), (0, None), "no restart was asked for");
        FAILURE.with(|f| *f.borrow_mut() = None);
        play(Some(Played { now: program(9), then: Some(Program::Restarting), ..Played::default() }));
        let drawn = asks();
        play(Some(Played { now: Some(Program::Offer { version: "0.14.1".into(), here: 0, all: 9 }), then: Some(Program::Restarting), ..Played::default() }));
        pressed(drawn);
        assert_eq!((play(None).unwrap().installs, ASKED.get()), (0, None), "another version by the time the press is heard");
        play(Some(Played { now: program(9), then: Some(Program::Restarting), ..Played::default() }));
        pressed(drawn);
        assert_eq!((play(None).unwrap().installs, ASKED.take()), (1, Some(Asked::Program)), "a press on what the bar offers");
        assert!(COUNTS.get(), "its file is still to come");
        play(Some(Played { now: Some(Program::Offer { version: "0.14.0".into(), here: 9, all: 9 }), then: Some(Program::Restarting), ..Played::default() }));
        pressed(drawn);
        assert_eq!((play(None).unwrap().installs, ASKED.take(), COUNTS.get()), (1, Some(Asked::Program), false));
    }

    #[test]
    fn plug_ins_that_are_in_are_told_also_where_the_program_fails_later_or_is_called_off() {
        for late in [true, false] {
            let fetching = Some(Program::Fetching { here: 0, all: 9 });
            names(Some("0.14.0"), &[]);
            ASKED.set(Some(Asked::Plugins));
            play(Some(Played { now: program(9), then: fetching, ..Played::default() }));
            plugins_came(&echo(), 7, None);
            assert_eq!((told(true, Instant::now()), ASKED.get(), BEFORE.get()), (None, Some(Asked::Program), 7));
            play(Some(Played { now: program(9), why: late.then(|| "下载失败".into()), ..Played::default() }));
            if late { program_moved() } else { called_off() }
            play(None);
            assert_eq!(told(true, Instant::now()).map(|t| t.0).as_deref(), Some("「Echo」已更新到 0.2.0"));
            assert_eq!((told(true, Instant::now() + Duration::from_secs(60)), ASKED.get(), BEFORE.get()), (None, None, 0));
            assert!(FAILURE.with(|f| f.borrow().is_none()), "a notice says it");
        }
    }

    #[test]
    fn one_that_failed_is_tried_again_only_while_something_can_begin() {
        let now = Instant::now();
        FAILURE.with(|f| *f.borrow_mut() = Some(("下载失败".into(), now)));
        names(Some("0.14.0"), &[]);
        play(Some(Played { now: program(9), ..Played::default() }));
        let failed = |at| super::failed(at, &Now::read());
        let verb = |at| match failed(at) {
            Some(Renewal::Failed { verb, .. }) => verb,
            other => panic!("{other:?}"),
        };
        assert_eq!(verb(now).as_deref(), Some("重试"));
        play(Some(Played { now: Some(Program::Checking), ..Played::default() }));
        assert_eq!(verb(now), None, "a check is under way");
        pressed(asks());
        assert!(failed(now).is_some(), "and why stays");
        play(None);
        assert_eq!(failed(now + FAILED), None);
    }

    #[test]
    fn a_ring_that_is_gone_from_the_bar_leaves_nothing_to_the_next() {
        let start = Instant::now();
        let whole = |ms| filled(under("更新 2 个扩展", Some(1.0)).unwrap(), start + Duration::from_millis(ms));
        whole(0);
        assert_eq!(whole(500), under("更新 2 个扩展", Some(1.0)).unwrap());
        assert_eq!(shows(true, start + Duration::from_millis(510)), (None, 0));
        assert_eq!(whole(520), under("更新 2 个扩展", Some(0.0)).unwrap());
        assert_eq!(whole(900), under("更新 2 个扩展", Some(1.0)).unwrap());
        program_moved();
        assert_eq!(whole(910), under("更新 2 个扩展", Some(0.0)).unwrap(), "also where the window was not up when it ended");
        ring_gone();
    }

    #[test]
    fn one_ring_fills_over_the_plug_ins_and_the_program() {
        let half = Some(Plugins { count: 2, here: 50, all: 100 });
        assert_eq!(mark_of(None, 0, half, true, 0), under("更新 2 个扩展", Some(0.5)));
        assert_eq!(mark_of(program(300), 0, half, true, 0), under("更新 2 个扩展", Some(0.125)), "the program is still to come");
        let whole = Some(Program::Offer { version: "0.14.0".into(), here: 300, all: 300 });
        assert_eq!(mark_of(whole, 0, half, true, 0), under("更新 2 个扩展", Some(0.875)), "it came while the extensions do");
        let comes = Some(Program::Offer { version: "0.14.0".into(), here: 250, all: 300 });
        assert_eq!(mark_of(comes, 0, half, true, 0), under("更新 2 个扩展", Some(0.75)), "as much of it as has come unasked");
        assert_eq!(mark_of(program(300), 0, half, false, 0), under("更新 2 个扩展", Some(0.5)), "pressed on the page, or its file was here before: it does not count");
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
        let shows = |to: f32, ms| part(filled(under("更新 2 个扩展", Some(to)).unwrap(), at(ms)));
        assert_eq!(shows(1.0, 0), 0.0, "also where all of it is here at once");
        assert!((shows(1.0, 175) - 0.5).abs() < 0.01);
        assert!((shows(0.2, 180) - 0.5).abs() < 0.01, "not back");
        came("已更新 2 个扩展".into());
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
        assert_eq!(plugins_say(&[("Echo".into(), v("0.2.0")), ("Unit".into(), v("1.0.0"))]).as_deref(), Some("已更新 2 个扩展"));
    }

    #[test]
    fn what_was_updated_from_the_pages_is_not_told_here() {
        plugins_came(&[("Echo".into(), Version::parse("0.2.0").unwrap())], 0, None);
        assert_eq!(told(true, Instant::now()), None);
    }

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    #[test]
    fn what_came_in_on_its_own_is_said_once_in_the_next_window_however_late() {
        let start = Instant::now() + 6 * WAITS;
        let at = |ms| told_unasked(start + Duration::from_millis(ms), |_, _| true);
        assert_eq!(at(0), None, "nothing came");
        plugin_came_unasked("echo", "Echo", v("0.2.0"));
        assert_eq!(told(true, start), None, "not as what the person asked for");
        assert_eq!(at(0), Some(("「Echo」已自动更新到 0.2.0".into(), 0.0)));
        assert!((1..17).all(|k| at(k * 400).is_some_and(|t| (t.1 - k as f32 * 0.4).abs() < 0.01)));
        assert_eq!(at(7_000), None);
        assert_eq!(at(7_100), None, "once");
    }

    #[test]
    fn a_window_that_goes_at_once_leaves_it_to_the_next_one() {
        let start = Instant::now();
        let at = |ms| told_unasked(start + Duration::from_millis(ms), |_, _| true).map(|t| t.1);
        plugin_came_unasked("echo", "Echo", v("0.2.0"));
        assert_eq!((at(0), at(900)), (Some(0.0), Some(0.9)));
        assert_eq!(at(60_000), Some(0.0), "from the beginning");
        assert!((1..=5).all(|k| at(60_000 + k * 400).is_some()));
        assert_eq!(at(120_000), None, "it was there to be read");
        assert_eq!(at(120_100), None);
    }

    #[test]
    fn what_was_read_is_not_said_again_with_what_comes_later() {
        let start = Instant::now();
        let at = |ms| told_unasked(start + Duration::from_millis(ms), |_, _| true).map(|t| t.0);
        program_came_unasked("0.15.0");
        plugin_came_unasked("echo", "Echo", v("0.2.0"));
        assert!(at(0).is_some() && at(900).is_some(), "gone before it was read");
        plugin_came_unasked("unit", "Unit", v("1.0.0"));
        assert_eq!(at(60_000).as_deref(), Some("已自动更新到 0.15.0 + 2 个扩展"));
        assert!((1..=5).all(|k| at(60_000 + k * 400).is_some()), "read, and gone before its time");
        plugin_came_unasked("unit", "Unit", v("1.1.0"));
        assert_eq!(at(120_000).as_deref(), Some("「Unit」已自动更新到 1.1.0"));
    }

    #[test]
    fn it_says_all_that_came_in_on_its_own_and_only_what_is_still_so() {
        let now = Instant::now();
        let says = |has: fn(&str, &Version) -> bool| told_unasked(now, has).map(|t| t.0);
        plugin_came_unasked("echo", "Echo", v("0.2.0"));
        plugin_came_unasked("echo", "Echo", v("0.3.0"));
        assert_eq!(says(|_, _| true).as_deref(), Some("「Echo」已自动更新到 0.3.0"), "the later one");
        plugin_came_unasked("unit", "Unit", v("1.0.0"));
        assert_eq!(says(|_, _| true).as_deref(), Some("已自动更新 2 个扩展"));
        program_came_unasked("0.15.0");
        assert_eq!(says(|_, _| true).as_deref(), Some("已自动更新到 0.15.0 + 2 个扩展"));
        let en = ft_common::lang::with(ft_common::lang::Lang::En, || says(|_, _| true));
        assert_eq!(en.as_deref(), Some("Updated automatically to 0.15.0 + 2 extensions"));
        assert_eq!(says(|_, _| false).as_deref(), Some("已自动更新到 0.15.0"), "the extensions are gone, or were updated again by hand");
    }

    #[test]
    fn a_failure_is_said_for_a_while() {
        let now = Instant::now();
        FAILURE.with(|f| *f.borrow_mut() = Some(("下载失败".into(), now)));
        let failed = |at| super::failed(at, &Now::read());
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
