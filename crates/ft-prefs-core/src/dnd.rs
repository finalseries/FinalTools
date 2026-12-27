//! PR 6: what is read about the foreground, the full-screen rule (REQ-421), the block decision (REQ-420, REQ-422)
//! and the guard: window events in, evaluations out; a press checked against the foreground read at that moment.
//!
//! Nothing here calls the system. The platform side is two traits: [`Platform`] (the foreground, the facts about a
//! window, hooks) and the table's [`Registrar`].

use ft_common::summon::Hotkey;

use crate::prefs::NoSummonList;
use crate::table::{Class, Dropped, HotkeyTable, Reconciled, Registrar, Slot};

/// A rectangle in physical pixels of the virtual screen (the process is per-monitor aware v2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    /// `self` covers `other` with at most `slack` pixels missing on each side.
    pub fn covers(self, other: Rect, slack: i32) -> bool {
        self.left <= other.left + slack && self.top <= other.top + slack && self.right >= other.right - slack && self.bottom >= other.bottom - slack
    }
}

/// What is read about a window of another program for the full-screen rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Geometry {
    /// The client area mapped to the screen.
    pub client: Rect,
    /// DWM's extended frame bounds: the visible window, without invisible resize borders.
    pub frame: Rect,
    /// `rcMonitor` of the monitor `MonitorFromWindow` gives (largest intersection, else nearest).
    pub monitor: Rect,
    /// `WS_CAPTION` is set.
    pub caption: bool,
    /// `WS_THICKFRAME` is set.
    pub sizing_border: bool,
    pub maximized: bool,
    pub minimized: bool,
    /// `DWMWA_CLOAKED` is nonzero.
    pub cloaked: bool,
}

/// The rule's constants, fixed after the owner's P4. `slack`: pixels a covering window may miss on a side.
/// `framed_maximized_counts`: whether a maximized window with a caption or a sizing border can count (D14 says no).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rule {
    pub slack: i32,
    pub framed_maximized_counts: bool,
}

impl Rule {
    /// Before P4: exact coverage, and D14 as ruled.
    pub const BEFORE_P4: Rule = Rule { slack: 0, framed_maximized_counts: false };
}

/// REQ-421 as a pure function. Full screen: not minimized, not cloaked, the client area and the visible frame both
/// cover the whole monitor (the taskbar's area included), and not a maximized window that has a caption or a sizing
/// border (D14: such a window over an auto-hidden taskbar is a maximized window, not a full-screen one).
pub fn fullscreen(g: &Geometry, rule: Rule) -> bool {
    if g.minimized || g.cloaked {
        return false;
    }
    if !g.client.covers(g.monitor, rule.slack) || !g.frame.covers(g.monitor, rule.slack) {
        return false;
    }
    if g.maximized && (g.caption || g.sizing_border) && !rule.framed_maximized_counts {
        return false;
    }
    true
}

/// A program's file name as read (limited rights), or unreadable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Program {
    Name(String),
    Unreadable,
}

/// The foreground at one read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Front {
    /// No foreground window (REQ-421: 判断不出前台窗口时按「不是全屏」处理).
    None,
    /// A window of this process: never blocks (bar line 3).
    Ours,
    /// The desktop or a taskbar (REQ-421: 不算). The exclusion is the full-screen rule's only: the list is judged by
    /// the program alone (REQ-422), so a listed shell program still blocks the summon and the history.
    Shell { program: Program },
    /// Another program's window. `geometry` is `None` when it cannot be read: not full screen (REQ-421).
    Other { program: Program, geometry: Option<Geometry> },
}

/// 全屏免打扰 and 不呼出名单 as the guard reads them: borrowed from the preferences in force (PR 1's `Prefs`).
#[derive(Clone, Copy, Debug)]
pub struct Quiet<'a> {
    pub dnd: bool,
    pub list: &'a NoSummonList,
}

impl Quiet<'_> {
    /// REQ-422: by the program's file name, without regard to case (PR 1's `PathKey`).
    pub fn listed(&self, name: &str) -> bool {
        self.list.contains(name)
    }

    /// Whether anything can block: only then is the foreground watched at all.
    pub fn watching(&self) -> bool {
        self.dnd || self.list.iter().next().is_some()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Block {
    pub fullscreen: bool,
    pub listed: bool,
}

impl Block {
    pub const NONE: Block = Block { fullscreen: false, listed: false };

    pub fn blocks(self, class: Class) -> bool {
        self.fullscreen || (self.listed && class == Class::Summons)
    }
}

pub fn block(front: &Front, quiet: &Quiet<'_>, rule: Rule) -> Block {
    match front {
        Front::None | Front::Ours => Block::NONE,
        Front::Shell { program } => Block { fullscreen: false, listed: matches!(program, Program::Name(n) if quiet.listed(n)) },
        Front::Other { program, geometry } => Block {
            fullscreen: quiet.dnd && geometry.as_ref().is_some_and(|g| fullscreen(g, rule)),
            listed: matches!(program, Program::Name(n) if quiet.listed(n)),
        },
    }
}

pub type WindowId = u64;
pub type Pid = u32;
pub type HookId = u64;

/// GetForegroundWindow and GetWindowThreadProcessId at one moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seen {
    pub window: WindowId,
    pub pid: Pid,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HookKind {
    /// EVENT_SYSTEM_FOREGROUND from every process.
    Foreground,
    /// The foreground program's own window events (EVENT_OBJECT_LOCATIONCHANGE, and what probe run 3 adds), from
    /// that process only.
    Window(Pid),
}

/// The window thread's side. Every call can fail or change between calls; the guard assumes nothing else.
pub trait Platform {
    fn foreground(&mut self) -> Option<Seen>;
    fn front(&mut self, seen: Seen) -> Front;
    /// SetWinEventHook (out of context); `None` when it returned zero.
    fn install(&mut self, kind: HookKind) -> Option<HookId>;
    /// UnhookWinEvent.
    fn remove(&mut self, hook: HookId) -> bool;
    /// A first removal of `hook` was refused and it is kept as unresolved: the shape writes one `launcher.log` line
    /// (finding 6 of review round 3). Not called for the retries.
    fn refused(&mut self, _hook: HookId, _kind: HookKind) {}
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventKind {
    Foreground,
    /// Any event of a window hook (location, and whatever probe run 3 adds).
    Window,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Object {
    Window,
    Caret,
    Other,
}

/// A WinEventProc call: the hook it came from and the fields the filter looks at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WinEvent {
    pub hook: HookId,
    pub kind: EventKind,
    pub window: WindowId,
    pub object: Object,
    pub child_self: bool,
}

/// What a press became.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    /// The slot runs as before PR 6.
    Deliver(Slot),
    /// The table's own check dropped it (PR 5).
    Table(Dropped),
    /// The foreground read now blocks this slot: nothing shows, nothing runs (SAFE-408).
    Blocked,
    /// The foreground changed during each of the `TRIES` reads: dropped, nothing shows (named limit L1).
    Unsettled,
}

/// What an evaluation did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Evaluated {
    /// After 退出.
    Idle,
    /// The rows reconciled: against the block of a settled read, or, with no foreground hook (nothing watched, or
    /// its install failed), against no block at all without reading the foreground.
    Done { block: Block, reconciled: Reconciled },
    /// The foreground changed during each of the `TRIES` reads: nothing was registered or released. This happens
    /// only with the foreground hook installed. The changes that unsettled the read ask for the next evaluation only
    /// if they raised an event that reaches us; an elevated window whose events do not arrive, or a foreground that
    /// becomes none, raises none, and then nothing asks until the next event, press, or change of the settings or
    /// the table (L3; the model's schedule `silent_unsettled`).
    Unsettled,
}

/// How many times a settled read is tried. Not part of the bar: the bar holds with any number (sketch 1.1, N1);
/// the number is chosen from probe run 1's tries per press.
pub const TRIES: usize = 3;

#[derive(Debug, Default)]
pub struct Guard {
    foreground_hook: Option<HookId>,
    window_hook: Option<(HookId, Pid)>,
    /// The foreground window of the last settled read: window events about any other window are not passed on.
    tracked: Option<WindowId>,
    /// An evaluation is posted and has not run, or one that could not run is noted (outside the guard) and not yet
    /// asked again.
    pending: bool,
    /// The foreground window the rows were last reconciled for.
    last_front: Option<Option<WindowId>>,
    /// Hooks whose UnhookWinEvent returned FALSE: no longer current (their events fail the filter), kept and removed
    /// again at the next evaluation and at close.
    unresolved: Vec<HookId>,
    closed: bool,
    /// Counts for the log and the measurements.
    pub install_failures: u32,
}

impl Guard {
    pub fn new() -> Guard {
        Guard::default()
    }

    pub fn foreground_hook(&self) -> Option<HookId> {
        self.foreground_hook
    }

    pub fn window_hook(&self) -> Option<(HookId, Pid)> {
        self.window_hook
    }

    pub fn pending(&self) -> bool {
        self.pending
    }

    /// After 退出: nothing is asked, installed, registered or released any more.
    pub fn closed(&self) -> bool {
        self.closed
    }

    /// Hooks whose removal the system refused and which are tried again.
    pub fn unresolved(&self) -> &[HookId] {
        &self.unresolved
    }

    /// A first removal: refused, the hook is kept as unresolved and reported once (`Platform::refused`); its retries
    /// are not reported again. So the list grows only by first refusals of distinct removals.
    fn remove_hook(&mut self, h: HookId, kind: HookKind, p: &mut impl Platform) {
        if !p.remove(h) {
            p.refused(h, kind);
            self.unresolved.push(h);
        }
    }

    fn retry_unresolved(&mut self, p: &mut impl Platform) {
        self.unresolved.retain(|h| !p.remove(*h));
    }

    /// The whole of WinEventProc's work: whether the caller posts an evaluation now. A foreground event of the
    /// current foreground hook passes; a window event passes only from the current window hook, about the tracked
    /// window itself (OBJID_WINDOW, CHILDID_SELF). Nothing else is read and no row changes here: an event carries no
    /// facts, it only asks for an evaluation, which reads the foreground fresh (bar line 5).
    pub fn event(&mut self, e: &WinEvent) -> bool {
        if self.closed {
            return false;
        }
        let passes = match e.kind {
            EventKind::Foreground => Some(e.hook) == self.foreground_hook,
            EventKind::Window => {
                self.window_hook.map(|w| w.0) == Some(e.hook) && Some(e.window) == self.tracked && e.object == Object::Window && e.child_self
            }
        };
        passes && self.request()
    }

    /// Asks for an evaluation: true when the caller must post one (none is pending).
    pub fn request(&mut self) -> bool {
        if self.closed || self.pending {
            return false;
        }
        self.pending = true;
        true
    }

    /// PostMessage failed: nothing is pending, so the next event or press asks again (named limit L5).
    pub fn post_failed(&mut self) {
        self.pending = false;
    }

    /// The end of every borrow of the guard by an entry point (a press, an evaluation, an event, a request). `dropped`:
    /// a WM_GUARD could not run since the last borrow (the flag kept outside the guard, `guard.rs::DROPPED`): the bit is
    /// cleared and one evaluation asked for again, together with the entry point's own request (`wants`), so a
    /// blocked or unsettled press always leaves one request (R2) and a drop never cancels anyone's request (R3). True:
    /// post one evaluation. Sketch v4 section 3.5, candidate B.
    pub fn finish(&mut self, dropped: bool, wants: bool) -> bool {
        if dropped {
            self.pending = false;
        }
        (wants || dropped) && self.request()
    }

    /// A read of the foreground whose process id is 0 (the window is already gone) has no facts and gets no hook: a
    /// hook for process 0 would take every process's events. It still counts as a read of that window when two reads
    /// are compared, so two different windows that are both gone never compare equal.
    fn live(seen: Option<Seen>) -> Option<Seen> {
        seen.filter(|s| s.pid != 0)
    }

    /// Reads the foreground, its facts, and the foreground again, at most three times, until the two reads of the
    /// foreground agree. `hooks`: install or move the window hook for the window read before its facts are read
    /// again (the subscription handoff), so a change after the read is an event.
    fn settled(&mut self, quiet: &Quiet<'_>, p: &mut impl Platform, hooks: bool) -> Option<(Option<Seen>, Front)> {
        for _ in 0..TRIES {
            let raw = p.foreground();
            let seen = Self::live(raw);
            let mut front = seen.map_or(Front::None, |s| p.front(s));
            if hooks && self.place_window_hook(quiet, seen, &front, p) {
                front = seen.map_or(Front::None, |s| p.front(s));
            }
            if p.foreground() == raw {
                return Some((seen, front));
            }
        }
        None
    }

    /// The window hook follows the foreground program while full-screen do-not-disturb is on and the foreground is
    /// another program's window; otherwise there is none. True when a hook was installed in this call.
    fn place_window_hook(&mut self, quiet: &Quiet<'_>, seen: Option<Seen>, front: &Front, p: &mut impl Platform) -> bool {
        let want = match (seen, front) {
            (Some(s), Front::Other { .. }) if quiet.dnd && s.pid != 0 => Some(s.pid),
            _ => None,
        };
        self.tracked = seen.map(|s| s.window);
        if self.window_hook.map(|w| w.1) == want && (want.is_none() || self.window_hook.is_some()) {
            return false;
        }
        if let Some((h, pid)) = self.window_hook.take() {
            self.remove_hook(h, HookKind::Window(pid), p);
        }
        let Some(pid) = want else { return false };
        match p.install(HookKind::Window(pid)) {
            Some(h) => {
                self.window_hook = Some((h, pid));
                true
            }
            None => {
                self.install_failures += 1;
                false
            }
        }
    }

    fn place_foreground_hook(&mut self, quiet: &Quiet<'_>, p: &mut impl Platform) {
        match (quiet.watching(), self.foreground_hook) {
            (true, None) => match p.install(HookKind::Foreground) {
                Some(h) => self.foreground_hook = Some(h),
                None => self.install_failures += 1,
            },
            (false, Some(h)) => {
                self.remove_hook(h, HookKind::Foreground, p);
                self.foreground_hook = None;
            }
            _ => {}
        }
    }

    /// The posted evaluation, and the one that follows every change of the table or of the two settings. Rows are
    /// yielded only while the foreground hook is installed: without it nothing would bring them back (bar line 2).
    pub fn evaluate(&mut self, quiet: &Quiet<'_>, rule: Rule, table: &mut HotkeyTable, p: &mut impl Platform, reg: &mut impl Registrar) -> Evaluated {
        self.pending = false;
        self.retry_unresolved(p);
        if self.closed {
            return Evaluated::Idle;
        }
        self.place_foreground_hook(quiet, p);
        if self.foreground_hook.is_none() {
            // Nothing is watched, or the foreground hook could not be installed (L7): nothing would bring a released
            // row back, so the foreground is not read at all and every row is wanted.
            if let Some((h, pid)) = self.window_hook.take() {
                self.remove_hook(h, HookKind::Window(pid), p);
            }
            self.tracked = None;
            self.last_front = None;
            let reconciled = table.reconcile(|_| true, false, reg);
            return Evaluated::Done { block: Block::NONE, reconciled };
        }
        let Some((seen, front)) = self.settled(quiet, p, true) else {
            return Evaluated::Unsettled;
        };
        let b = block(&front, quiet, rule);
        let window = seen.map(|s| s.window);
        let fresh = self.last_front != Some(window);
        self.last_front = Some(window);
        let reconciled = table.reconcile(|s| !b.blocks(s.class()), fresh, reg);
        Evaluated::Done { block: b, reconciled }
    }

    /// WM_HOTKEY: PR 5's check first, then the foreground read now. A blocked or unsettled press is dropped and wants
    /// an evaluation (`(_, true)`): the caller asks for it through `finish`, so the row is yielded after it.
    pub fn press(&mut self, quiet: &Quiet<'_>, rule: Rule, table: &HotkeyTable, p: &mut impl Platform, wparam: i32, hk: Hotkey) -> (Press, bool) {
        let slot = match table.pressed(wparam, hk) {
            Ok(s) => s,
            Err(d) => return (Press::Table(d), false),
        };
        self.check(quiet, rule, slot, p)
    }

    /// The second half of [`Guard::press`], for a press of `slot` that came without WM_HOTKEY (抢回呼出快捷键).
    pub fn check(&mut self, quiet: &Quiet<'_>, rule: Rule, slot: Slot, p: &mut impl Platform) -> (Press, bool) {
        if !quiet.watching() {
            return (Press::Deliver(slot), false);
        }
        let Some((_, front)) = self.settled(quiet, p, false) else {
            return (Press::Unsettled, true);
        };
        if block(&front, quiet, rule).blocks(slot.class()) {
            return (Press::Blocked, true);
        }
        (Press::Deliver(slot), false)
    }

    /// 退出: every hook removed; nothing is installed or evaluated after it.
    pub fn close(&mut self, p: &mut impl Platform) {
        self.closed = true;
        if let Some(h) = self.foreground_hook.take() {
            self.remove_hook(h, HookKind::Foreground, p);
        }
        if let Some((h, pid)) = self.window_hook.take() {
            self.remove_hook(h, HookKind::Window(pid), p);
        }
        self.retry_unresolved(p);
        self.pending = false;
    }
}

/// What a window's program lookup found (D12): a plain window's own program, a frame host's hosted app, or a frame
/// host with no child of another process.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hosted {
    /// Not a frame host's window: the program is the window's own.
    Plain(Program),
    /// A frame host's window, and the hosted app's process was found.
    App(Program),
    /// A frame host's window with no child of another process.
    NotFound,
}

/// What 加入不呼出名单 and the menu take from a lookup (finding 8 of review round 3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Listed {
    Name(String),
    /// A plain window whose program cannot be read: the action's `Refused` (or `NoWindow` once it is gone).
    Unreadable,
    /// D12's "not supported": a frame host whose app was not found, or whose app was found and its file cannot be
    /// read. Both get the same notice.
    Unsupported,
}

impl Listed {
    /// The menu's name, if any: only a readable program is offered.
    pub fn name(&self) -> Option<&str> {
        match self {
            Listed::Name(n) => Some(n),
            _ => None,
        }
    }
}

pub fn listed(h: &Hosted) -> Listed {
    match h {
        Hosted::Plain(Program::Name(n)) | Hosted::App(Program::Name(n)) => Listed::Name(n.clone()),
        Hosted::Plain(Program::Unreadable) => Listed::Unreadable,
        Hosted::App(Program::Unreadable) | Hosted::NotFound => Listed::Unsupported,
    }
}

/// One top-level window as the pick menu's provider reads it (REQ-422: 从「当前有窗口的程序」里选; B11, Q10). Each
/// fact is as read; `None` is a read that failed ("not known"), kept apart from a known value (finding 12 of review
/// round 2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub visible: bool,
    /// `DWMWA_CLOAKED` read as non-zero; `None`: the read failed.
    pub cloaked: Option<bool>,
    /// The desktop's thread or a taskbar class; `None`: the class read failed and the thread did not match.
    pub shell: Option<bool>,
    /// 0: the window is gone.
    pub pid: Pid,
    /// The process is ours.
    pub ours: bool,
    /// Owned by another window. Read for the log only: owned windows count (Q10 a).
    pub owned: bool,
    /// The program's file name (a frame host's hosted app, D12); `None`: unreadable, or a frame host whose app was
    /// not found.
    pub program: Option<String>,
}

/// The program a window makes eligible for the menu, if any: visible, known not cloaked, known not the desktop or a
/// taskbar, of a live process other than ours, with a readable program. A failed read leaves the window out.
pub fn candidate(c: &Candidate) -> Option<&str> {
    let eligible = c.visible && c.cloaked == Some(false) && c.shell == Some(false) && c.pid != 0 && !c.ours;
    if eligible {
        c.program.as_deref()
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// R2 and R3 (sketch v4 section 3.5): a drop cancels nothing; the next borrow asks again once; a press that wants an
    /// evaluation while a drop is noted posts exactly one.
    #[test]
    fn a_dropped_evaluation_is_asked_again_once_and_cancels_nothing() {
        let mut g = Guard::new();
        assert!(g.request());
        assert!(g.finish(true, false), "a drop noted: asked again");
        assert!(g.pending());
        assert!(!g.finish(false, false), "only once");
        assert!(g.finish(true, true), "a press that wants one while a drop is noted: one post");
        assert!(!g.finish(false, true), "coalesced with the request just made");
        g.post_failed();
        assert!(!g.pending(), "a failed post clears the bit at once (L5)");
    }

    /// Finding 8 of review round 3: a frame host whose app was found but whose file cannot be read is D12's "not
    /// supported", the same as one whose app was not found, through the action's mapping and through the menu's.
    #[test]
    fn a_hosted_app_whose_file_cannot_be_read_is_unsupported_like_one_not_found() {
        let name = |n: &str| Program::Name(n.into());
        assert_eq!(listed(&Hosted::App(Program::Unreadable)), Listed::Unsupported);
        assert_eq!(listed(&Hosted::NotFound), Listed::Unsupported);
        assert_eq!(listed(&Hosted::Plain(Program::Unreadable)), Listed::Unreadable);
        assert_eq!(listed(&Hosted::App(name("Calc.exe"))), Listed::Name("Calc.exe".into()));
        assert_eq!(listed(&Hosted::Plain(name("tool.exe"))), Listed::Name("tool.exe".into()));
        let facts = |h: &Hosted| Candidate {
            visible: true,
            cloaked: Some(false),
            shell: Some(false),
            pid: 40,
            ours: false,
            owned: false,
            program: listed(h).name().map(str::to_string),
        };
        assert_eq!(candidate(&facts(&Hosted::App(Program::Unreadable))), None, "not in the menu");
        assert_eq!(candidate(&facts(&Hosted::NotFound)), None, "not in the menu");
        assert_eq!(candidate(&facts(&Hosted::App(name("Calc.exe")))), Some("Calc.exe"));
    }

    #[test]
    fn the_menu_takes_a_window_on_known_facts_only() {
        let plain = Candidate {
            visible: true,
            cloaked: Some(false),
            shell: Some(false),
            pid: 40,
            ours: false,
            owned: false,
            program: Some("tool.exe".into()),
        };
        assert_eq!(candidate(&plain), Some("tool.exe"));
        assert_eq!(candidate(&Candidate { owned: true, ..plain.clone() }), Some("tool.exe"), "an owned-only window counts (Q10 a)");
        assert_eq!(candidate(&Candidate { cloaked: None, ..plain.clone() }), None, "a failed cloak read leaves it out");
        assert_eq!(candidate(&Candidate { cloaked: Some(true), ..plain.clone() }), None, "cloaked: invisible to the user");
        assert_eq!(candidate(&Candidate { shell: None, ..plain.clone() }), None, "a failed class read is not known: left out");
        assert_eq!(candidate(&Candidate { shell: Some(true), ..plain.clone() }), None, "the desktop or a taskbar");
        assert_eq!(candidate(&Candidate { visible: false, ..plain.clone() }), None);
        assert_eq!(candidate(&Candidate { pid: 0, ..plain.clone() }), None, "gone");
        assert_eq!(candidate(&Candidate { ours: true, ..plain.clone() }), None, "ours");
        assert_eq!(candidate(&Candidate { program: None, ..plain }), None, "unreadable, or a frame host whose app was not found");
    }
}

/// The model's unit tests of the rule and the guard, ported (sketch v4 12.1).
#[cfg(test)]
mod model_tests {
    use crate::prefs::{NoSummonList, ProgramName};
    use super::*;
    use crate::table::{HotkeyTable, Registrar};

    const M: Rect = Rect { left: 0, top: 0, right: 2560, bottom: 1440 };
    const W: Rect = Rect { left: 0, top: 0, right: 2560, bottom: 1392 };

    fn borderless() -> Geometry {
        Geometry { client: M, frame: M, monitor: M, caption: false, sizing_border: false, maximized: false, minimized: false, cloaked: false }
    }

    #[test]
    fn a_borderless_window_over_the_whole_monitor_is_full_screen() {
        assert!(fullscreen(&borderless(), Rule::BEFORE_P4));
        // Larger than the monitor on every side (a window placed at -8, -8) still covers it.
        let over = Rect { left: -8, top: -8, right: 2568, bottom: 1448 };
        assert!(fullscreen(&Geometry { client: over, frame: over, ..borderless() }, Rule::BEFORE_P4));
    }

    #[test]
    fn a_maximized_window_with_the_taskbar_shown_is_not() {
        let g = Geometry { client: Rect { top: 31, ..W }, frame: W, caption: true, sizing_border: true, maximized: true, ..borderless() };
        assert!(!fullscreen(&g, Rule::BEFORE_P4));
    }

    #[test]
    fn d14_a_maximized_framed_window_over_an_auto_hidden_taskbar_is_not() {
        // Its caption is part of the client area (custom chrome), so geometry alone would call it full screen.
        let chrome = Geometry { caption: true, sizing_border: true, maximized: true, ..borderless() };
        assert!(!fullscreen(&chrome, Rule::BEFORE_P4));
        // A drawn caption below the monitor's top edge: the client does not cover.
        let drawn = Geometry { client: Rect { top: 31, ..M }, caption: true, maximized: true, ..borderless() };
        assert!(!fullscreen(&drawn, Rule::BEFORE_P4));
        // Only a sizing border, no caption: still a framed maximized window.
        assert!(!fullscreen(&Geometry { sizing_border: true, maximized: true, ..borderless() }, Rule::BEFORE_P4));
        // The fork P4 may select: such a window counts.
        assert!(fullscreen(&chrome, Rule { framed_maximized_counts: true, ..Rule::BEFORE_P4 }));
    }

    #[test]
    fn the_client_area_and_the_frame_must_both_cover() {
        // Frame covers, client does not (a drawn top bar inside the frame).
        let client_short = Geometry { client: Rect { top: 40, ..M }, ..borderless() };
        assert!(!fullscreen(&client_short, Rule::BEFORE_P4));
        // Client covers, frame does not (a frame read that misses the bottom edge).
        let frame_short = Geometry { frame: Rect { bottom: 1400, ..M }, ..borderless() };
        assert!(!fullscreen(&frame_short, Rule::BEFORE_P4));
    }

    #[test]
    fn d14_a_maximized_covering_window_with_a_caption_only_is_not() {
        // Client and frame both cover; a caption and no sizing border: still a framed maximized window (D14).
        let caption_only = Geometry { caption: true, sizing_border: false, maximized: true, ..borderless() };
        assert!(!fullscreen(&caption_only, Rule::BEFORE_P4));
    }

    #[test]
    fn a_maximized_borderless_window_is_full_screen() {
        assert!(fullscreen(&Geometry { maximized: true, ..borderless() }, Rule::BEFORE_P4));
    }

    #[test]
    fn minimized_cloaked_and_short_windows_are_not() {
        assert!(!fullscreen(&Geometry { minimized: true, ..borderless() }, Rule::BEFORE_P4));
        assert!(!fullscreen(&Geometry { cloaked: true, ..borderless() }, Rule::BEFORE_P4));
        let short = Rect { bottom: 1439, ..M };
        assert!(!fullscreen(&Geometry { client: short, frame: short, ..borderless() }, Rule::BEFORE_P4));
        assert!(fullscreen(&Geometry { client: short, frame: short, ..borderless() }, Rule { slack: 1, ..Rule::BEFORE_P4 }), "the slack fork");
        // The work area only: the taskbar's area is not covered (REQ-421).
        assert!(!fullscreen(&Geometry { client: W, frame: W, ..borderless() }, Rule::BEFORE_P4));
    }

    #[test]
    fn a_window_on_a_monitor_left_of_the_primary_uses_negative_coordinates() {
        let left = Rect { left: -1920, top: 0, right: 0, bottom: 1080 };
        assert!(fullscreen(&Geometry { client: left, frame: left, monitor: left, ..borderless() }, Rule::BEFORE_P4));
    }

    #[test]
    fn what_blocks_what() {
        let q = Quiet { dnd: true, list: &names(&["Game.exe"]) };
        let full = Front::Other { program: Program::Name("player.exe".into()), geometry: Some(borderless()) };
        let listed = Front::Other { program: Program::Name("GAME.EXE".into()), geometry: None };
        let unreadable = Front::Other { program: Program::Unreadable, geometry: None };
        assert_eq!(block(&full, &q, Rule::BEFORE_P4), Block { fullscreen: true, listed: false });
        assert!(block(&full, &q, Rule::BEFORE_P4).blocks(Class::Command), "REQ-420: every global hotkey");
        assert_eq!(block(&listed, &q, Rule::BEFORE_P4), Block { fullscreen: false, listed: true }, "REQ-422: case does not matter");
        assert!(!block(&listed, &q, Rule::BEFORE_P4).blocks(Class::Command), "REQ-422: command hotkeys are not affected");
        assert!(block(&listed, &q, Rule::BEFORE_P4).blocks(Class::Summons));
        assert_eq!(block(&unreadable, &q, Rule::BEFORE_P4), Block::NONE, "REQ-421: unknown is not full screen; unreadable is not listed");
        for f in [Front::None, Front::Ours, Front::Shell { program: Program::Name("explorer.exe".into()) }] {
            assert_eq!(block(&f, &q, Rule::BEFORE_P4), Block::NONE);
        }
        // B2: the shell's exclusion is the full-screen rule's only; the list is judged by the program alone.
        let shell_listed = Quiet { dnd: true, list: &names(&["EXPLORER.EXE"]) };
        let shell = Front::Shell { program: Program::Name("explorer.exe".into()) };
        assert_eq!(block(&shell, &shell_listed, Rule::BEFORE_P4), Block { fullscreen: false, listed: true }, "REQ-422: a listed shell program");
        assert!(!block(&shell, &shell_listed, Rule::BEFORE_P4).blocks(Class::Command));
        assert_eq!(block(&Front::Shell { program: Program::Unreadable }, &shell_listed, Rule::BEFORE_P4), Block::NONE);
        let off = Quiet { dnd: false, list: &NoSummonList::default() };
        assert_eq!(block(&full, &off, Rule::BEFORE_P4), Block::NONE, "REQ-420 off");
        assert!(!off.watching());
    }

    /// A desk with one window and hooks; `pid` is what GetWindowThreadProcessId gives for it.
    #[derive(Default)]
    struct OneWindow {
        pid: Pid,
        hooks: Vec<(HookId, HookKind)>,
        next: HookId,
        refuse_removal: u32,
        foreground_reads: u32,
        installs: u32,
        /// First refusals reported by the guard (finding 6 of review round 3).
        refused: Vec<(HookId, HookKind)>,
    }

    impl Platform for OneWindow {
        fn foreground(&mut self) -> Option<Seen> {
            self.foreground_reads += 1;
            Some(Seen { window: 7, pid: self.pid })
        }
        fn front(&mut self, _seen: Seen) -> Front {
            Front::Other { program: Program::Name("game.exe".into()), geometry: Some(borderless()) }
        }
        fn install(&mut self, kind: HookKind) -> Option<HookId> {
            self.installs += 1;
            self.next += 1;
            self.hooks.push((self.next, kind));
            Some(self.next)
        }
        fn remove(&mut self, hook: HookId) -> bool {
            if self.refuse_removal > 0 {
                self.refuse_removal -= 1;
                return false;
            }
            self.hooks.retain(|h| h.0 != hook);
            true
        }
        fn refused(&mut self, hook: HookId, kind: HookKind) {
            self.refused.push((hook, kind));
        }
    }

    #[derive(Default)]
    struct Keys(Vec<i32>);

    impl Registrar for Keys {
        fn register(&mut self, id: crate::table::HotkeyId, _hk: Hotkey) -> Result<(), crate::table::RegisterError> {
            self.0.push(id.get());
            Ok(())
        }
        fn unregister(&mut self, id: crate::table::HotkeyId) -> Result<(), crate::table::RegisterError> {
            self.0.retain(|x| *x != id.get());
            Ok(())
        }
    }

    fn names(n: &[&str]) -> NoSummonList {
        NoSummonList::new(n.iter().map(|n| ProgramName::new(n).expect("a program name")))
    }

    fn k(vk: u16) -> Hotkey {
        Hotkey { ctrl: true, alt: true, shift: true, win: false, virtual_key: vk }
    }

    #[test]
    fn a_foreground_window_that_is_gone_gets_no_window_hook() {
        let mut desk = OneWindow { pid: 0, ..OneWindow::default() };
        let mut keys = Keys::default();
        let mut t = HotkeyTable::start(k(0x7C), k(0x7D), &mut keys);
        let mut g = Guard::new();
        let q = Quiet { dnd: true, list: &NoSummonList::default() };
        let out = g.evaluate(&q, Rule::BEFORE_P4, &mut t, &mut desk, &mut keys);
        assert!(matches!(out, Evaluated::Done { block: Block::NONE, .. }), "process 0 reads as no foreground: {out:?}");
        assert!(desk.hooks.iter().all(|h| h.1 != HookKind::Window(0)), "no hook for process 0: {:?}", desk.hooks);
    }

    /// The foreground reads of a press, in order; the last one repeats.
    struct Reads(Vec<Seen>);

    impl Platform for Reads {
        fn foreground(&mut self) -> Option<Seen> {
            Some(if self.0.len() > 1 { self.0.remove(0) } else { self.0[0] })
        }
        fn front(&mut self, _seen: Seen) -> Front {
            Front::Other { program: Program::Name("game.exe".into()), geometry: Some(borderless()) }
        }
        fn install(&mut self, _kind: HookKind) -> Option<HookId> {
            None
        }
        fn remove(&mut self, _hook: HookId) -> bool {
            true
        }
    }

    #[test]
    fn two_reads_of_different_windows_already_gone_do_not_settle() {
        // A press reads window 5 (process 0: already gone), then window 6 (also gone): two different windows, so the
        // read is not settled and the press is not delivered on it. With a second try (the number is not part of the
        // bar), the full-screen window 7 is read twice and the press is blocked; with one, it is unsettled.
        let mut keys = Keys::default();
        let t = HotkeyTable::start(k(0x7C), k(0x7D), &mut keys);
        let mut g = Guard::new();
        let q = Quiet { dnd: true, list: &NoSummonList::default() };
        let mut desk = Reads(vec![Seen { window: 5, pid: 0 }, Seen { window: 6, pid: 0 }, Seen { window: 7, pid: 10 }]);
        let crate::table::Status::Registered(id) = t.row(crate::table::Slot::Summon).status else { panic!("registered") };
        let (press, _) = g.press(&q, Rule::BEFORE_P4, &t, &mut desk, id.get(), k(0x7C));
        assert!(matches!(press, Press::Blocked | Press::Unsettled), "two gone windows are not one window: {press:?}");
    }

    #[test]
    fn nothing_watched_reads_no_foreground_and_wants_every_row() {
        let mut desk = OneWindow { pid: 10, ..OneWindow::default() };
        let mut keys = Keys::default();
        let mut t = HotkeyTable::start(k(0x7C), k(0x7D), &mut keys);
        let mut g = Guard::new();
        let watched = Quiet { dnd: true, list: &NoSummonList::default() };
        g.evaluate(&watched, Rule::BEFORE_P4, &mut t, &mut desk, &mut keys);
        assert_eq!(t.row(crate::table::Slot::Summon).status, crate::table::Status::Yielded);
        desk.foreground_reads = 0;
        let off = Quiet { dnd: false, list: &NoSummonList::default() };
        let out = g.evaluate(&off, Rule::BEFORE_P4, &mut t, &mut desk, &mut keys);
        assert_eq!(desk.foreground_reads, 0, "the foreground is not read when nothing is watched");
        assert!(matches!(out, Evaluated::Done { block: Block::NONE, .. }));
        assert!(matches!(t.row(crate::table::Slot::Summon).status, crate::table::Status::Registered(_)), "every row wanted");
        assert!(desk.hooks.is_empty());
    }

    #[test]
    fn a_refused_unhook_is_kept_and_removed_again() {
        let mut desk = OneWindow { pid: 10, ..OneWindow::default() };
        let mut keys = Keys::default();
        let mut t = HotkeyTable::start(k(0x7C), k(0x7D), &mut keys);
        let mut g = Guard::new();
        g.evaluate(&Quiet { dnd: true, list: &NoSummonList::default() }, Rule::BEFORE_P4, &mut t, &mut desk, &mut keys);
        assert_eq!(desk.hooks.len(), 2);
        desk.refuse_removal = 2;
        let off = Quiet { dnd: false, list: &NoSummonList::default() };
        g.evaluate(&off, Rule::BEFORE_P4, &mut t, &mut desk, &mut keys);
        assert_eq!(g.unresolved().len(), 2, "both refused removals are kept");
        assert_eq!(desk.refused, [(1, HookKind::Foreground), (2, HookKind::Window(10))], "each first refusal reported once, with its kind");
        assert!(g.foreground_hook().is_none() && g.window_hook().is_none(), "neither is current");
        let fg = WinEvent { hook: 1, kind: EventKind::Foreground, window: 7, object: Object::Window, child_self: true };
        assert!(!g.event(&fg), "an event of an unresolved hook asks for nothing");
        g.evaluate(&off, Rule::BEFORE_P4, &mut t, &mut desk, &mut keys);
        assert!(g.unresolved().is_empty() && desk.hooks.is_empty(), "removed at the next evaluation");
        desk.refuse_removal = 0;
        g.evaluate(&Quiet { dnd: true, list: &NoSummonList::default() }, Rule::BEFORE_P4, &mut t, &mut desk, &mut keys);
        desk.refuse_removal = 1;
        g.close(&mut desk);
        assert_eq!(g.unresolved().len(), 0, "close removes again what it could not remove the first time");
        assert!(desk.hooks.is_empty());
    }

    #[test]
    fn an_event_asks_once_until_the_evaluation_runs() {
        let mut g = Guard::new();
        g.foreground_hook = Some(1);
        g.window_hook = Some((2, 10));
        g.tracked = Some(300);
        let fg = WinEvent { hook: 1, kind: EventKind::Foreground, window: 300, object: Object::Window, child_self: true };
        assert!(g.event(&fg));
        assert!(!g.event(&fg), "coalesced: one posted evaluation at a time");
        g.pending = false;
        let caret = WinEvent { hook: 2, kind: EventKind::Window, window: 300, object: Object::Caret, child_self: true };
        let child = WinEvent { object: Object::Window, child_self: false, ..caret };
        let other_window = WinEvent { window: 301, object: Object::Window, ..caret };
        let old_hook = WinEvent { hook: 9, object: Object::Window, ..caret };
        for e in [caret, child, other_window, old_hook] {
            assert!(!g.event(&e), "{e:?} is filtered at entry");
        }
        assert!(g.event(&WinEvent { object: Object::Window, ..caret }));
        g.post_failed();
        assert!(g.event(&fg), "after a failed post the next event asks again");
    }

    /// R2 and finding 1 of review round 3: a press holds the guard while a nested loop dispatches the WM_GUARD of the
    /// pending request, which cannot run and is noted outside the guard. The press is blocked; the note is settled
    /// before the press's own request, so a request is live and one evaluation is posted.
    #[test]
    fn a_press_settles_a_dropped_evaluation_before_its_own_request() {
        let mut keys = Keys::default();
        let t = HotkeyTable::start(k(0x7C), k(0x7D), &mut keys);
        let crate::table::Status::Registered(id) = t.row(crate::table::Slot::Summon).status else { panic!("registered") };
        let q = Quiet { dnd: true, list: &NoSummonList::default() };
        let mut g = Guard::new();
        assert!(g.request());
        let note = true; // a WM_GUARD dropped while the guard was in use (`guard.rs::DROPPED`)
        assert!(g.pending(), "the guard was in use: only the note is written");
        let (press, wants) = g.press(&q, Rule::BEFORE_P4, &t, &mut OneWindow { pid: 10, ..OneWindow::default() }, id.get(), k(0x7C));
        assert_eq!((press, wants), (Press::Blocked, true));
        assert!(g.finish(note, wants), "the drop settled: one request is live, post once");
        assert!(g.pending());
        // An evaluation's own borrow with a drop during it: asked again once.
        let note = true; // a WM_GUARD dropped while the guard was in use (`guard.rs::DROPPED`)
        g.pending = false; // the evaluation ran
        assert!(g.finish(note, false) && g.pending());
    }

    /// D5 and mutant "read": an accepted press with nothing watched is delivered, asks for nothing and reads nothing.
    #[test]
    fn an_unwatched_accepted_press_is_delivered_and_reads_nothing() {
        let mut keys = Keys::default();
        let t = HotkeyTable::start(k(0x7C), k(0x7D), &mut keys);
        let crate::table::Status::Registered(id) = t.row(crate::table::Slot::Summon).status else { panic!("registered") };
        let mut desk = OneWindow { pid: 10, ..OneWindow::default() };
        let mut g = Guard::new();
        let (press, wants) = g.press(&Quiet { dnd: false, list: &NoSummonList::default() }, Rule::BEFORE_P4, &t, &mut desk, id.get(), k(0x7C));
        assert_eq!((press, wants), (Press::Deliver(crate::table::Slot::Summon), false));
        assert_eq!(desk.foreground_reads, 0, "no foreground read for an unwatched press");
        assert!(!g.pending());
    }

    /// D4: one window handle read twice with two different process ids is two reads that disagree (a handle reused by
    /// another process between the reads), so the press does not settle on it.
    #[test]
    fn one_handle_read_with_two_process_ids_does_not_settle() {
        let mut keys = Keys::default();
        let t = HotkeyTable::start(k(0x7C), k(0x7D), &mut keys);
        let crate::table::Status::Registered(id) = t.row(crate::table::Slot::Summon).status else { panic!("registered") };
        let a = Seen { window: 5, pid: 10 };
        let b = Seen { window: 5, pid: 11 };
        let mut desk = Reads(vec![a, b, a, b, a, b]);
        let mut g = Guard::new();
        let (press, wants) = g.press(&Quiet { dnd: true, list: &NoSummonList::default() }, Rule::BEFORE_P4, &t, &mut desk, id.get(), k(0x7C));
        assert_eq!((press, wants), (Press::Unsettled, true), "settled on a handle whose process changed");
    }

    #[test]
    fn an_event_saved_before_close_asks_nothing_after_it() {
        // D1 of review round 2: an event that passes before close is delivered after it.
        let mut desk = OneWindow { pid: 10, ..OneWindow::default() };
        let mut keys = Keys::default();
        let mut t = HotkeyTable::start(k(0x7C), k(0x7D), &mut keys);
        let mut g = Guard::new();
        g.evaluate(&Quiet { dnd: true, list: &NoSummonList::default() }, Rule::BEFORE_P4, &mut t, &mut desk, &mut keys);
        let fg = WinEvent { hook: g.foreground_hook().expect("installed"), kind: EventKind::Foreground, window: 7, object: Object::Window, child_self: true };
        let win = WinEvent { hook: g.window_hook().expect("installed").0, kind: EventKind::Window, window: 7, object: Object::Window, child_self: true };
        assert!(g.event(&fg), "valid before close");
        g.pending = false;
        assert!(g.event(&win), "valid before close");
        g.pending = false;
        g.close(&mut desk);
        assert!(!g.event(&fg) && !g.event(&win), "nothing asks after close");
        assert!(!g.request() && !g.pending());
    }

    #[test]
    fn removals_refused_at_close_and_at_its_retry_are_kept_exactly() {
        // D2 of review round 2: the initial removal and the retry inside close both fail.
        let mut desk = OneWindow { pid: 10, ..OneWindow::default() };
        let mut keys = Keys::default();
        let mut t = HotkeyTable::start(k(0x7C), k(0x7D), &mut keys);
        let mut g = Guard::new();
        g.evaluate(&Quiet { dnd: true, list: &NoSummonList::default() }, Rule::BEFORE_P4, &mut t, &mut desk, &mut keys);
        let ids = [g.foreground_hook().expect("installed"), g.window_hook().expect("installed").0];
        desk.refuse_removal = 4;
        g.close(&mut desk);
        assert_eq!(g.unresolved(), ids, "both kept, exactly: refused at close and at close's retry");
        assert_eq!(desk.hooks.iter().map(|h| h.0).collect::<Vec<_>>(), ids, "the system still holds them");
        desk.refuse_removal = 2;
        g.close(&mut desk);
        assert_eq!(g.unresolved(), ids, "a second close with the removals still refused keeps them");
        assert_eq!(desk.refused.len(), 2, "only the two first refusals are reported, not close's retries nor the second close's");
        for (hook, kind) in [(ids[0], EventKind::Foreground), (ids[1], EventKind::Window)] {
            assert!(!g.event(&WinEvent { hook, kind, window: 7, object: Object::Window, child_self: true }), "an unresolved hook's event is inert");
        }
        let installs = desk.installs;
        let out = g.evaluate(&Quiet { dnd: true, list: &NoSummonList::default() }, Rule::BEFORE_P4, &mut t, &mut desk, &mut keys);
        assert_eq!(out, Evaluated::Idle);
        assert_eq!(desk.installs, installs, "D7: nothing is installed after close");
        assert!(g.unresolved().is_empty() && desk.hooks.is_empty(), "removed once the system accepts");
    }
}
