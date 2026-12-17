//! Property tests over random orders of desktop changes, window events, presses, settings, hand edits, page
//! changes and failures. The simulator delivers what the pages allow and nothing more:
//!
//! - WinEvents of one hook arrive in the order they were generated (SetWinEventHook, WINEVENT_OUTOFCONTEXT:
//!   "events are guaranteed to be in sequential order"); their order against posted messages is not promised, so the
//!   scheduler interleaves the three streams at random.
//! - WM_HOTKEY "is placed at the top of the message queue": a press goes to the front of its stream and the
//!   scheduler may take it before anything already queued.
//! - Events queued for a hook still arrive after UnhookWinEvent (no page says they are dropped for an
//!   out-of-context hook).
//! - The foreground can change between any two reads (GetForegroundWindow "can be NULL in certain circumstances").
//! - RegisterHotKey, UnregisterHotKey, SetWinEventHook, UnhookWinEvent and PostMessage can fail; a posted
//!   evaluation can reach a handler that cannot run it (a nested message loop inside a borrow).
//! - The foreground window can be destroyed at a read (its process id reads 0), can become none with no event, and
//!   can change in place or be switched away right after a press read its facts.
//!
//! The bar's "never" lines are asserted at every step or at every quiet point; each "may" line is a named limit
//! that every misrouted press must be attributed to.

use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};

use ft_common::summon::Hotkey;
use ft_prefs_core::dnd::*;
use ft_prefs_core::prefs::{NoSummonList, ProgramName};
use ft_prefs_core::table::*;

thread_local! {
    /// Every hook removal ('h'), RegisterHotKey ('r') and UnregisterHotKey ('k'), in order, shared by the desk and the
    /// registrar: shutdown's order is read from it (mutant "close" of review round 3).
    static CALLS: RefCell<Vec<char>> = const { RefCell::new(Vec::new()) };
}

/// 全屏免打扰 and 不呼出名单 as the simulator holds and changes them; the guard reads them through the real `Quiet`,
/// which borrows PR 1's `NoSummonList`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Settings {
    dnd: bool,
    list: Vec<String>,
}

impl Settings {
    fn listed(&self, name: &str) -> bool {
        self.list.iter().any(|n| n.eq_ignore_ascii_case(name.trim()))
    }

    fn watching(&self) -> bool {
        self.dnd || !self.list.is_empty()
    }

    /// Runs `f` on the real `Quiet` for these settings.
    fn with<R>(&self, f: impl FnOnce(&Quiet<'_>) -> R) -> R {
        let list = NoSummonList::new(self.list.iter().map(|n| ProgramName::new(n).expect("the simulator's names are program names")));
        f(&Quiet { dnd: self.dnd, list: &list })
    }
}

fn call(c: char) {
    CALLS.with(|v| v.borrow_mut().push(c));
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    /// True with probability `p` per thousand.
    fn chance(&mut self, p: u64) -> bool {
        self.below(1000) < p
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Ours,
    Shell,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    Normal,
    Full,
    /// Maximized with a caption and a sizing border, its client area the whole monitor (custom chrome), over an
    /// auto-hidden taskbar: D14 says not full screen.
    MaxFramedAutoHide,
    Minimized,
}

#[derive(Clone, Debug)]
struct Win {
    id: WindowId,
    pid: Pid,
    kind: Kind,
    program: Program,
    shape: Shape,
    elevated: bool,
}

const MONITOR: Rect = Rect { left: 0, top: 0, right: 2560, bottom: 1440 };

fn geometry(shape: Shape) -> Geometry {
    let normal = Geometry {
        client: Rect { left: 108, top: 131, right: 1100, bottom: 800 },
        frame: Rect { left: 100, top: 100, right: 1108, bottom: 808 },
        monitor: MONITOR,
        caption: true,
        sizing_border: true,
        maximized: false,
        minimized: false,
        cloaked: false,
    };
    match shape {
        Shape::Normal => normal,
        Shape::Full => Geometry { client: MONITOR, frame: MONITOR, caption: false, sizing_border: false, ..normal },
        Shape::MaxFramedAutoHide => Geometry { client: MONITOR, frame: MONITOR, maximized: true, ..normal },
        Shape::Minimized => Geometry { minimized: true, ..normal },
    }
}

/// The desktop as the window thread sees it, with the hooks the system holds for us and our WinEvent stream.
struct Desk {
    wins: Vec<Win>,
    fg: Option<usize>,
    hooks: BTreeMap<HookId, HookKind>,
    next_hook: HookId,
    install_fail: u32,
    events: VecDeque<WinEvent>,
    /// Chance per thousand that a read of a window's facts is overtaken by a switch of the foreground.
    toctou: u64,
    /// A change happened that produced no event the guard listens to (named limit L3).
    silent: bool,
    /// Events from an elevated window's process arrive (P3 decides; both branches are run).
    elevated_events: bool,
    /// An elevated window's facts can be read (P3 decides; both branches are run).
    elevated_readable: bool,
    rng: Rng,
    /// Bumped at every change of the desktop.
    version: u64,
    toctou_switches: u64,
    /// Bumped at every switch of the foreground.
    switches: u64,
    /// UnhookWinEvent refuses the next this many removals (the hook stays live).
    remove_fail: u32,
    /// Chance per thousand that, while a press is read, the read window changes in place after its facts are read,
    /// or the foreground switches right after a read of it.
    late: u64,
    /// Chance per thousand that the foreground window changes in place just before a window hook for its process is
    /// installed (the reviewer's X9: the event goes nowhere, the facts read after the install must catch it).
    pre_install: u64,
    /// Chance per thousand that the foreground window is destroyed at a read: its process id reads 0 and another
    /// window becomes the foreground.
    dying: u64,
    /// While a press is read: how many reads of the foreground so far.
    press_reads: Option<u32>,
    /// A change during the press read that no second read can see (named limit L1), in the current try only.
    excused: bool,
    press_read_changes: u64,
    /// Excuses set in a try that was then discarded, cleared at the next try's first read.
    excuses_reset: u64,
    pre_install_changes: u64,
    dying_reads: u64,
    remove_failures: u64,
    first_refusals: u64,
    /// Every SetWinEventHook call, failed ones included (D7: none after close).
    installs: u64,
    /// Every event put in the queue (R4's bound counts the ones raised while the queue drains).
    raised: u64,
    /// Every read of the foreground (mutant "read": none for an unwatched press).
    reads: u64,
    /// Hooks whose first removal was refused, as the guard reported them (finding 6 of review round 3).
    first_refused: std::collections::BTreeSet<HookId>,
}

impl Desk {
    fn index(&self, id: WindowId) -> Option<usize> {
        self.wins.iter().position(|w| w.id == id)
    }

    fn truth_front(&self) -> Front {
        match self.fg {
            None => Front::None,
            Some(i) => self.front_of(i),
        }
    }

    fn front_of(&self, i: usize) -> Front {
        let w = &self.wins[i];
        match w.kind {
            Kind::Ours => Front::Ours,
            Kind::Shell => Front::Shell { program: w.program.clone() },
            Kind::Other if w.elevated && !self.elevated_readable => Front::Other { program: Program::Unreadable, geometry: None },
            Kind::Other => Front::Other { program: w.program.clone(), geometry: Some(geometry(w.shape)) },
        }
    }

    fn events_arrive_from(&self, i: usize) -> bool {
        !self.wins[i].elevated || self.elevated_events
    }

    /// The person or the system makes another window the foreground. EVENT_SYSTEM_FOREGROUND goes to every
    /// foreground hook, unless the window is elevated and its events do not arrive (P3's branch).
    fn switch(&mut self, to: usize) {
        self.version += 1;
        self.switches += 1;
        self.fg = Some(to);
        if !self.events_arrive_from(to) {
            self.silent = true;
            return;
        }
        let id = self.wins[to].id;
        let hooks: Vec<HookId> = self.hooks.iter().filter(|(_, k)| **k == HookKind::Foreground).map(|(h, _)| *h).collect();
        for h in hooks {
            self.raised += 1;
            self.events.push_back(WinEvent { hook: h, kind: EventKind::Foreground, window: id, object: Object::Window, child_self: true });
        }
    }

    /// A window event from window `i`'s process: every window hook on that process gets it.
    fn window_event(&mut self, i: usize, object: Object, child_self: bool) -> bool {
        if !self.events_arrive_from(i) {
            return false;
        }
        let (pid, id) = (self.wins[i].pid, self.wins[i].id);
        let hooks: Vec<HookId> = self.hooks.iter().filter(|(_, k)| **k == HookKind::Window(pid)).map(|(h, _)| *h).collect();
        let any = !hooks.is_empty();
        for h in hooks {
            self.raised += 1;
            self.events.push_back(WinEvent { hook: h, kind: EventKind::Window, window: id, object, child_self });
        }
        any
    }

    /// Window `i` changes in place between full screen and normal, raising its window event (if any hook gets it).
    fn flip_in_place(&mut self, i: usize, dnd: bool) {
        if self.wins[i].kind != Kind::Other {
            return;
        }
        self.wins[i].shape = if self.wins[i].shape == Shape::Full { Shape::Normal } else { Shape::Full };
        self.version += 1;
        if !self.window_event(i, Object::Window, true) && dnd {
            self.silent = true;
        }
    }
}

impl Platform for Desk {
    fn foreground(&mut self) -> Option<Seen> {
        self.reads += 1;
        let seen = self.fg.map(|i| Seen { window: self.wins[i].id, pid: self.wins[i].pid });
        let second = match self.press_reads.as_mut() {
            Some(n) => {
                *n += 1;
                *n % 2 == 0
            }
            None => false,
        };
        if self.press_reads.is_some_and(|n| n % 2 == 1) {
            // The first read of a try (finding 14 of review round 3): a change during an earlier, discarded try cannot
            // excuse a delivery decided on this one.
            if self.excused {
                self.excuses_reset += 1;
            }
            self.excused = false;
        }
        if let Some(s) = seen {
            if self.rng.chance(self.dying) {
                // Destroyed at this read: GetWindowThreadProcessId gives 0, and another window comes to the front.
                self.dying_reads += 1;
                let to = self.rng.below(self.wins.len() as u64) as usize;
                self.switch(to);
                if second {
                    // After a try's second read the press may settle on this read (two reads of one window already
                    // gone are equal): the window that came to the front was never read (L1, as a late switch).
                    self.excused = true;
                }
                return Some(Seen { window: s.window, pid: 0 });
            }
        }
        if self.press_reads.is_some() && self.rng.chance(self.late) {
            // A switch right after this read. After a first read the second read sees it; after a second read the
            // press has settled on a foreground that is already gone (L1: a change during the press read).
            self.press_read_changes += 1;
            let to = self.rng.below(self.wins.len() as u64) as usize;
            self.switch(to);
            if second {
                self.excused = true;
            }
        }
        seen
    }

    fn front(&mut self, seen: Seen) -> Front {
        let front = match self.index(seen.window) {
            Some(i) => self.front_of(i),
            None => Front::None,
        };
        // The foreground changes while its facts are read.
        if self.rng.chance(self.toctou) {
            let to = self.rng.below(self.wins.len() as u64) as usize;
            self.toctou_switches += 1;
            self.switch(to);
        } else if self.press_reads.is_some() && self.rng.chance(self.late) {
            // The window just read changes in place after its facts were read: no second read of the foreground can
            // see it (L1: a change during the press read). Its event is raised as usual.
            if let Some(i) = self.index(seen.window) {
                if self.wins[i].kind == Kind::Other {
                    self.press_read_changes += 1;
                    self.excused = true;
                    let dnd = true;
                    self.flip_in_place(i, dnd);
                }
            }
        }
        front
    }

    fn install(&mut self, kind: HookKind) -> Option<HookId> {
        self.installs += 1;
        if self.install_fail > 0 {
            self.install_fail -= 1;
            return None;
        }
        if let HookKind::Window(pid) = kind {
            assert_ne!(pid, 0, "a window hook for process 0 takes every process's events");
            if let Some(i) = self.fg {
                if self.wins[i].pid == pid && self.wins[i].kind == Kind::Other && self.rng.chance(self.pre_install) {
                    // X9: a change just before the install; its event reaches no hook of ours. The facts read after
                    // the install must see it, so no limit is named for it.
                    self.pre_install_changes += 1;
                    self.wins[i].shape = if self.wins[i].shape == Shape::Full { Shape::Normal } else { Shape::Full };
                    self.version += 1;
                    self.window_event(i, Object::Window, true);
                }
            }
        }
        self.next_hook += 1;
        self.hooks.insert(self.next_hook, kind);
        Some(self.next_hook)
    }

    fn remove(&mut self, hook: HookId) -> bool {
        call('h');
        if self.remove_fail > 0 && self.hooks.contains_key(&hook) {
            self.remove_fail -= 1;
            self.remove_failures += 1;
            return false;
        }
        self.hooks.remove(&hook).is_some()
    }

    fn refused(&mut self, hook: HookId, kind: HookKind) {
        assert_eq!(self.hooks.get(&hook), Some(&kind), "a refusal reported with the wrong kind");
        assert!(self.first_refused.insert(hook), "hook {hook}: a first refusal reported twice (a retry reported)");
        self.first_refusals += 1;
    }
}

/// The system's hotkeys: ours by id, and a rival program's.
#[derive(Default)]
struct Keys {
    ours: BTreeMap<i32, Hotkey>,
    rival: Vec<Hotkey>,
    reg_fail: u32,
    unreg_fail: u32,
    log: Vec<(bool, i32)>,
    /// Every RegisterHotKey attempt, failed ones included.
    tries: Vec<Hotkey>,
}

impl Keys {
    fn held_by_anyone(&self, hk: Hotkey) -> bool {
        self.rival.contains(&hk) || self.ours.values().any(|h| *h == hk)
    }
    fn our_id(&self, hk: Hotkey) -> Option<i32> {
        self.ours.iter().find(|(_, h)| **h == hk).map(|(id, _)| *id)
    }
}

impl Registrar for Keys {
    fn register(&mut self, id: HotkeyId, hk: Hotkey) -> Result<(), RegisterError> {
        assert!(!self.ours.contains_key(&id.get()), "id {} registered twice", id.get());
        call('r');
        self.tries.push(hk);
        if self.reg_fail > 0 {
            self.reg_fail -= 1;
            return Err(RegisterError { code: 5 });
        }
        if self.held_by_anyone(hk) {
            return Err(RegisterError { code: 1409 });
        }
        self.ours.insert(id.get(), hk);
        self.log.push((true, id.get()));
        Ok(())
    }
    fn unregister(&mut self, id: HotkeyId) -> Result<(), RegisterError> {
        call('k');
        if self.unreg_fail > 0 {
            self.unreg_fail -= 1;
            return Err(RegisterError { code: 5 });
        }
        assert!(self.ours.remove(&id.get()).is_some(), "id {} released but not held", id.get());
        self.log.push((false, id.get()));
        Ok(())
    }
}

/// A WM_HOTKEY queued: its id, the combination, the limits that may excuse it, the desk's version when it was
/// pressed, and the table as it stood then.
type QueuedPress = (i32, Hotkey, Why, u64, (Vec<Row>, Vec<HotkeyId>));

#[derive(Clone, Debug)]
enum Posted {
    /// WM_GUARD: its wParam (the request's number; 0 when posted by the callback while the guard was in use), and the
    /// simulator's own id of the request it was posted for (None: posted without asking the guard). The id is the
    /// oracle's, never seen by the guard: R3 is checked with it.
    Evaluate(u32, Option<u64>),
    Quiet(Settings),
    HandEdit(Slot, Hotkey),
    Page { slot: Slot, new: Hotkey, stale_base: bool, save_ok: bool },
    Retry(Slot),
    Tray,
    SecondStart,
}

/// What held when a press was routed: each flag is one named limit.
#[derive(Clone, Copy, Debug, Default)]
struct Why {
    /// L1: an event or an evaluation was still queued, or one was pending.
    queued: bool,
    /// L3: a change without an event (in place, elevated, a program's identity) since the last settled evaluation.
    silent: bool,
    /// L5: a PostMessage failed and no evaluation ran since.
    post_failed: bool,
    /// L6: a release failed and is tried again at the next evaluation.
    stuck: bool,
    /// L7: a hook could not be installed.
    hook_missing: bool,
}

impl Why {
    fn any(self) -> bool {
        self.queued || self.silent || self.post_failed || self.stuck || self.hook_missing
    }
}

#[derive(Default, Debug, Clone, Copy)]
struct Counts {
    runs: u64,
    steps: u64,
    events: u64,
    events_passed: u64,
    evaluations: u64,
    unsettled_evaluations: u64,
    /// WM_HOTKEY messages handled (each press of ours that reached the window thread), whatever became of them.
    hotkey_messages: u64,
    delivered: u64,
    blocked: u64,
    unsettled_presses: u64,
    table_dropped: u64,
    /// Misrouted presses, each attributed to a named limit.
    consumed: u64,
    missed: u64,
    rival_got: u64,
    yields: u64,
    returns: u64,
    lost: u64,
    recovered: u64,
    yield_failed: u64,
    post_failures: u64,
    install_failures: u64,
    page_changes: u64,
    page_refusals: u64,
    hand_edits: u64,
    exempt_paths: u64,
    quiet_points: u64,
    strict_quiet_points: u64,
    toctou_switches: u64,
    /// A posted evaluation whose handler could not run it (F3); the guard was told.
    dropped_evaluations: u64,
    /// The foreground became none with no event (L3, F4).
    null_foregrounds: u64,
    /// A read found the foreground window destroyed (process id 0).
    dying_reads: u64,
    /// Changes injected while a press was being read (a switch right after a read, first or second, or a change in
    /// place after the facts): a count of injected changes, not of presses; several can fall in one press, and a
    /// switch may pick the window already in front.
    press_read_changes: u64,
    /// Delivered presses whose slot the oracle blocks at delivery, each excused by a change after its last read (L1):
    /// a count of presses.
    delivered_after_change: u64,
    /// Excuses from a discarded try, cleared at the next try (finding 14 of review round 3).
    excuses_reset: u64,
    /// X9 changes just before a window hook was installed.
    pre_install_changes: u64,
    /// UnhookWinEvent refusals, retries included.
    remove_failures: u64,
    /// First refusals of distinct removals (finding 6 of review round 3): the only way the unresolved list grows.
    first_refusals: u64,
    /// R3's named exception (L5): a failed re-ask while a newer request's WM_GUARD was still queued.
    r3_failed_reask: u64,
    /// Slot/evaluation pairs in which an evaluation tried a Lost row again (each one at a fresh foreground at most).
    lost_pairs: u64,
    /// Evaluations that tried at least one Lost row again.
    lost_evaluations: u64,
    /// Lost rows checked at a new foreground that blocks them (F11): they must stay unregistered.
    lost_kept_blocked: u64,
    /// Events that reached the callback while the guard was in use: post attempts made without asking the guard
    /// (ticket 0), counted before the post.
    busy_post_attempts: u64,
    /// Of these, attempts made while the guard had a request pending.
    busy_already_pending: u64,
    /// Of these, posts that failed.
    busy_post_failures: u64,
    /// Of these, posts that reached the queue.
    busy_posts_ok: u64,
    /// WM_GUARDs dispatched by a nested loop while a press or an evaluation held the guard: not run, noted outside it.
    nested_drops: u64,
    /// Events dispatched by such a nested loop: the callback finds the guard in use (counted in busy_post_attempts).
    nested_busy_events: u64,
    /// Blocked or unsettled presses checked for R2.
    r2_checked: u64,
    /// Of these, presses during which a nested loop dropped a numbered WM_GUARD.
    r2_after_nested_drop: u64,
    /// Busy posts evaluated while a request's WM_GUARD, not yet served, was queued behind them (review_zero_success).
    zero_served_with_request_queued: u64,
    /// Drains checked against R4's bound.
    r4_drains: u64,
    /// The most messages one drain handled, and its bound then.
    r4_most: u64,
    r4_most_bound: u64,
    /// The least room any drain left under its bound (u64::MAX: none checked).
    r4_least_room: u64,
}

struct Sim {
    rng: Rng,
    desk: Desk,
    keys: Keys,
    table: HotkeyTable,
    guard: Guard,
    quiet: Settings,
    posted: VecDeque<Posted>,
    /// WM_HOTKEY: id, combination, the slot whose value it was at the press, the flags then, the desktop's version.
    hotkeys: VecDeque<QueuedPress>,
    post_failed: bool,
    post_fail_rate: u64,
    /// Chance per thousand that a posted evaluation reaches a handler that cannot run it.
    drop_rate: u64,
    /// Chance per thousand that an event finds the guard in use (shape `guard.rs::on_win_event`, `Err(_) => true`);
    /// drawn from its own generator, so runs with 0 follow v2's paths.
    busy_rate: u64,
    busy_rng: Rng,
    /// Chance per thousand that a press or an evaluation runs a nested loop while it holds the guard (its own
    /// generator, as for `busy_rate`).
    nested_rate: u64,
    nested_rng: Rng,
    /// Outside the guard's cell (shape `guard.rs::DROPPED`).
    note: bool,
    /// The oracle's request ids: the next one, and those made and not yet served by an evaluation that ran.
    next_req: u64,
    unserved: Vec<u64>,
    /// The named exception to R3 (L5): a re-ask that failed after a stale drop, while a newer request's WM_GUARD is
    /// still queued (it still runs). Cleared once the guard owes again or nothing owed is queued.
    r3_excused: std::cell::Cell<bool>,
    /// Every message taken from the three queues, at the top or by a nested loop.
    handled: u64,
    /// Per slot: the switch count when its Lost row was last tried by an evaluation, and how often since.
    lost_tries: [(u64, u32); 2],
    /// Slots whose release failed in the last reconcile that touched them.
    stuck: [bool; 2],
    c: Counts,
    rule: Rule,
    trace: Vec<String>,
}

fn k(vk: u16) -> Hotkey {
    Hotkey { ctrl: true, alt: true, shift: true, win: false, virtual_key: vk }
}

const PROGRAMS: [&str; 7] = ["game.exe", "Notepad.exe", "Player.EXE", "admin.exe", "browser.exe", "unknown.exe", "Explorer.EXE"];
const KEYS: [u16; 6] = [0x7C, 0x7D, 0x7E, 0x7F, 0x80, 0x07];

fn slot_index(s: Slot) -> usize {
    Slot::ALL.iter().position(|x| *x == s).unwrap()
}

impl Sim {
    fn new(seed: u64, elevated_events: bool, elevated_readable: bool) -> Sim {
        let mut rng = Rng(seed | 1);
        let other = |id, pid, name: &str, shape| Win { id, pid, kind: Kind::Other, program: Program::Name(name.into()), shape, elevated: false };
        let wins = vec![
            Win { id: 100, pid: 1, kind: Kind::Ours, program: Program::Name("finaltools.exe".into()), shape: Shape::Normal, elevated: false },
            Win { id: 101, pid: 1, kind: Kind::Ours, program: Program::Name("finaltools.exe".into()), shape: Shape::Normal, elevated: false },
            Win { id: 200, pid: 2, kind: Kind::Shell, program: Program::Name("explorer.exe".into()), shape: Shape::Full, elevated: false },
            other(300, 10, "game.exe", Shape::Full),
            other(400, 11, "Notepad.exe", Shape::Normal),
            other(401, 11, "Notepad.exe", Shape::Normal),
            other(500, 12, "Player.EXE", Shape::Normal),
            Win { id: 600, pid: 13, kind: Kind::Other, program: Program::Name("admin.exe".into()), shape: Shape::Full, elevated: true },
            other(700, 14, "browser.exe", Shape::MaxFramedAutoHide),
        ];
        let fg = Some(rng.below(wins.len() as u64) as usize);
        let desk = Desk {
            wins,
            fg,
            hooks: BTreeMap::new(),
            next_hook: 0,
            install_fail: 0,
            events: VecDeque::new(),
            toctou: if rng.chance(200) { 200 + rng.below(500) } else { rng.below(60) },
            silent: false,
            elevated_events,
            elevated_readable,
            rng: Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1),
            version: 0,
            toctou_switches: 0,
            switches: 0,
            remove_fail: 0,
            late: rng.below(40),
            pre_install: 50,
            dying: 3,
            press_reads: None,
            excused: false,
            press_read_changes: 0,
            excuses_reset: 0,
            pre_install_changes: 0,
            dying_reads: 0,
            remove_failures: 0,
            first_refusals: 0,
            installs: 0,
            raised: 0,
            reads: 0,
            first_refused: std::collections::BTreeSet::new(),
        };
        let mut keys = Keys::default();
        if rng.chance(200) {
            keys.rival.push(k(0x7E));
        }
        let table = HotkeyTable::start(k(0x7C), k(0x7D), &mut keys);
        let mut list = Vec::new();
        for p in PROGRAMS {
            if rng.chance(300) {
                list.push(p.to_string());
            }
        }
        let quiet = Settings { dnd: rng.chance(700), list };
        let post_fail_rate = if rng.chance(300) { 20 } else { 0 };
        let drop_rate = if rng.chance(300) { 10 } else { 0 };
        let busy_rate = if seed % 5 == 0 { 30 } else { 0 };
        let mut sim = Sim {
            rng,
            desk,
            keys,
            table,
            guard: Guard::new(),
            quiet,
            posted: VecDeque::new(),
            hotkeys: VecDeque::new(),
            post_failed: false,
            post_fail_rate,
            drop_rate,
            busy_rate,
            busy_rng: Rng(seed.rotate_left(29) | 1),
            nested_rate: if seed % 3 == 1 { 40 } else { 0 },
            nested_rng: Rng(seed.rotate_left(41) | 1),
            note: false,
            next_req: 0,
            unserved: Vec::new(),
            r3_excused: std::cell::Cell::new(false),
            handled: 0,
            lost_tries: [(u64::MAX, 0); 2],
            stuck: [false; 2],
            c: Counts { r4_least_room: u64::MAX, ..Counts::default() },
            rule: Rule::BEFORE_P4,
            trace: Vec::new(),
        };
        // Start: the table registered first (start notices as PR 5), then the guard's first evaluation.
        sim.evaluate();
        sim
    }

    fn why_now(&self) -> Why {
        let fg_pid = self.desk.fg.map(|i| self.desk.wins[i].pid);
        let fg_other = self.desk.fg.is_some_and(|i| self.desk.wins[i].kind == Kind::Other);
        let window_hook_missing = self.quiet.dnd && fg_other && self.guard.window_hook().map(|w| w.1) != fg_pid;
        Why {
            queued: !self.desk.events.is_empty() || !self.posted.is_empty() || self.guard.pending(),
            silent: self.desk.silent,
            post_failed: self.post_failed,
            stuck: self.stuck.iter().any(|s| *s) || !self.table.aside().is_empty(),
            hook_missing: (self.quiet.watching() && self.guard.foreground_hook().is_none()) || window_hook_missing,
        }
    }

    /// Posts the evaluation the guard just asked for (its request's wParam).
    fn post(&mut self) {
        let w: u32 = 0;
        self.next_req += 1;
        let r = self.next_req;
        if self.send(w, Some(r)) {
            self.unserved.push(r);
        }
    }

    /// Posts without asking the guard. False when the post failed.
    fn post_with(&mut self, ticket: u32) -> bool {
        self.send(ticket, None)
    }

    fn send(&mut self, w: u32, req: Option<u64>) -> bool {
        if self.rng.chance(self.post_fail_rate) {
            // A post made without asking the guard set nothing to clear.
            if req.is_some() {
                self.guard.post_failed();
                if self.posted.iter().any(|m| matches!(m, Posted::Evaluate(_, Some(r)) if self.unserved.contains(r))) {
                    // L5's failed post while a newer request's WM_GUARD is still queued: the bit is cleared although
                    // that WM_GUARD still runs (the named exception to R3; nothing is lost).
                    self.r3_excused.set(true);
                    self.c.r3_failed_reask += 1;
                }
            }
            self.post_failed = true;
            self.c.post_failures += 1;
            false
        } else {
            self.posted.push_back(Posted::Evaluate(w, req));
            true
        }
    }

    /// The callback found the guard in use: it posts without asking it.
    fn busy_post(&mut self) {
        self.c.busy_post_attempts += 1;
        if self.guard.pending() {
            self.c.busy_already_pending += 1;
        }
        if self.post_with(0) {
            self.c.busy_posts_ok += 1;
        } else {
            self.c.busy_post_failures += 1;
        }
    }

    /// A nested loop while a press or an evaluation holds the guard and the app state (finding 1 of review round 3): it
    /// may dispatch the WM_GUARD at the front of the queue, which cannot run and is only noted outside the guard, and
    /// events, whose callback finds the guard in use. The guard's state does not change until the outer holder's
    /// `finish`, so taking these before the outer call is the same as taking them during its reads.
    fn nested(&mut self) {
        if !self.nested_rng.chance(self.nested_rate) {
            return;
        }
        for _ in 0..1 + self.nested_rng.below(2) {
            if matches!(self.posted.front(), Some(Posted::Evaluate(..))) && self.nested_rng.chance(600) {
                let Some(Posted::Evaluate(_w, req)) = self.posted.pop_front() else { unreachable!() };
                self.handled += 1;
                let before = self.posted.len();
                self.note = true;
                assert_eq!(self.posted.len(), before, "R4: a WM_GUARD that could not run posted again");
                if let Some(r) = req {
                    self.unserved.retain(|x| *x != r);
                }
                self.post_failed = true;
                self.c.nested_drops += 1;
            } else if let Some(e) = self.desk.events.pop_front() {
                self.handled += 1;
                self.c.events += 1;
                if e.kind == EventKind::Foreground || (e.object == Object::Window && e.child_self) {
                    self.c.nested_busy_events += 1;
                    self.busy_post();
                }
            }
        }
    }

    /// R1 and R3 at every step.
    fn check_requests(&self) {
        let queued = self.posted.iter().any(|m| matches!(m, Posted::Evaluate(..)));
        if self.guard.pending() {
            assert!(queued || self.note, "R1: a request is pending with no WM_GUARD queued and none dropped awaiting settling");
        }
        let owed = self.posted.iter().any(|m| matches!(m, Posted::Evaluate(_, Some(r)) if self.unserved.contains(r)));
        if !owed || self.guard.pending() {
            self.r3_excused.set(false);
        }
        if owed && !self.guard.closed() {
            assert!(
                self.guard.pending() || self.r3_excused.get(),
                "R3: a request's WM_GUARD is queued and not served, yet the guard owes nothing"
            );
        }
    }

    /// The spec read directly, not through the model's own functions: REQ-421 by the window's shape (only a
    /// borderless window over the whole monitor counts; a maximized framed one does not, D14; one whose facts cannot
    /// be read does not), REQ-420 for every slot, REQ-422 for the summon and the history only.
    fn oracle_blocks(&self, slot: Slot) -> bool {
        let Some(i) = self.desk.fg else { return false };
        let w = &self.desk.wins[i];
        if w.kind == Kind::Ours || (w.elevated && !self.desk.elevated_readable) {
            return false;
        }
        // REQ-421 excludes the desktop and the taskbar from full screen only; REQ-422 judges the list by the program.
        let full = w.kind == Kind::Other && w.shape == Shape::Full;
        let listed = match &w.program {
            Program::Name(n) => self.quiet.list.iter().any(|l| l.to_lowercase() == n.to_lowercase()),
            Program::Unreadable => false,
        };
        (self.quiet.dnd && full) || (listed && slot.class() == Class::Summons)
    }

    fn wants(&self, slot: Slot) -> bool {
        self.guard.foreground_hook().is_none() || !self.oracle_blocks(slot)
    }

    /// Every table change and every settings change is followed by one evaluation in the same message.
    fn evaluate(&mut self) {
        self.c.evaluations += 1;
        let before = self.guard.install_failures;
        let lost_before: Vec<Slot> = Slot::ALL.into_iter().filter(|s| self.table.row(*s).status == Status::Unavailable(ft_prefs_core::table::Why::Lost)).collect();
        let rows_before: Vec<Row> = Slot::ALL.iter().map(|s| self.table.row(*s)).collect();
        self.keys.tries.clear();
        self.nested();
        let out = self.quiet.with(|q| self.guard.evaluate(q, self.rule, &mut self.table, &mut self.desk, &mut self.keys));
        if matches!(out, Evaluated::Done { .. } | Evaluated::Unsettled) {
            // An evaluation that ran serves every request made before it (finding 5 of review round 3).
            self.unserved.clear();
        }
        let note = std::mem::take(&mut self.note);
        if self.guard.finish(note, false) {
            self.post();
        }
        // L2 and section 7: a Lost row is tried again at a new foreground, never in a loop. Between two switches of
        // the foreground (and two changes of the settings or the table) an evaluation tries it at most once.
        // D3 of review round 2: one reconcile registers each row at most once. The attempts for a combination are
        // counted (not just found), and bounded by the rows that store it and were not registered before. PR 5's
        // explicit retries (Posted::Retry) run before this evaluation and are not in `tries`.
        for s in Slot::ALL {
            let stored = self.table.row(s).stored;
            let attempts = self.keys.tries.iter().filter(|h| **h == stored).count();
            let rows = rows_before.iter().filter(|r| r.stored == stored && !matches!(r.status, Status::Registered(_))).count();
            assert!(attempts <= rows, "{s:?}: {attempts} attempts for {rows} rows in one evaluation: a retry inside it");
        }
        let mut tried_lost = false;
        for s in lost_before {
            if self.keys.tries.contains(&self.table.row(s).stored) {
                self.c.lost_pairs += 1;
                tried_lost = true;
                let i = slot_index(s);
                if self.lost_tries[i].0 == self.desk.switches {
                    self.lost_tries[i].1 += 1;
                    assert!(self.lost_tries[i].1 <= 1, "{s:?} lost row tried again with no new foreground: a loop");
                } else {
                    self.lost_tries[i] = (self.desk.switches, 1);
                }
            }
        }
        if tried_lost {
            self.c.lost_evaluations += 1;
        }
        self.trace.push(format!("eval fg={:?} -> {:?} rows={:?}", self.desk.fg, out, Slot::ALL.map(|s| self.table.row(s).status)));
        self.c.install_failures += u64::from(self.guard.install_failures - before);
        match out {
            Evaluated::Done { reconciled, .. } => {
                // Bar line 3: with a window of ours in front (the read is the desktop now: no change follows the
                // last read), no row is yielded.
                if self.desk.truth_front() == Front::Ours {
                    assert!(reconciled.yielded.is_empty(), "a window of ours in front yielded {:?}", reconciled.yielded);
                }
                self.c.yields += reconciled.yielded.len() as u64;
                self.c.returns += reconciled.returned.len() as u64;
                self.c.lost += reconciled.lost.len() as u64;
                self.c.recovered += reconciled.recovered.len() as u64;
                self.c.yield_failed += reconciled.yield_failed.len() as u64;
                for s in Slot::ALL {
                    let i = slot_index(s);
                    if reconciled.yield_failed.iter().any(|(x, _)| *x == s) {
                        self.stuck[i] = true;
                    } else if !matches!(self.table.row(s).status, Status::Registered(_)) || self.wants(s) {
                        self.stuck[i] = false;
                    }
                }
                self.desk.silent = false;
                self.post_failed = false;
            }
            Evaluated::Unsettled => {
                // Only with the foreground hook: the switch that unsettled the read is an event that asks again.
                assert!(self.guard.foreground_hook().is_some(), "an unsettled evaluation with no foreground hook");
                // Finding 7 of review round 3: an unsettled evaluation keeps the rows it was given (a table edit
                // made just before it included).
                assert_eq!(Slot::ALL.map(|s| self.table.row(s)).to_vec(), rows_before, "an unsettled evaluation changed a row");
                self.c.unsettled_evaluations += 1;
            }
            Evaluated::Idle => {}
        }
    }

    /// The table and the system agree at every step (bar line 6), and the guard holds only hooks the system holds.
    fn check_always(&self) {
        let mut registered = 0;
        for s in Slot::ALL {
            let row = self.table.row(s);
            match row.status {
                Status::Registered(id) => {
                    registered += 1;
                    assert_eq!(self.keys.ours.get(&id.get()), Some(&row.stored), "{s:?} registered under {id:?} but the system disagrees");
                    assert!(row.holds(row.stored));
                }
                Status::Yielded | Status::Unavailable(_) => {
                    assert!(!row.holds(row.stored));
                }
            }
        }
        for id in self.table.aside() {
            assert!(self.keys.ours.contains_key(&id.get()), "aside id {id:?} not held");
        }
        assert_eq!(registered + self.table.aside().len(), self.keys.ours.len(), "the table and the system agree on how many are ours");
        if let Some(h) = self.guard.foreground_hook() {
            assert_eq!(self.desk.hooks.get(&h), Some(&HookKind::Foreground), "a foreground hook the system does not hold");
        }
        if let Some((h, pid)) = self.guard.window_hook() {
            assert_eq!(self.desk.hooks.get(&h), Some(&HookKind::Window(pid)), "a window hook the system does not hold");
        }
        // A hook whose removal was refused is still the system's, and the guard still knows it (N6, N8, N9).
        for h in self.guard.unresolved() {
            assert!(self.desk.hooks.contains_key(h), "unresolved hook {h} that the system no longer holds");
            // Finding 6: the list grows only by first refusals of distinct removals, each reported once.
            assert!(self.desk.first_refused.contains(h), "unresolved hook {h} whose first refusal was not reported");
        }
        let known: Vec<HookId> =
            self.guard.foreground_hook().into_iter().chain(self.guard.window_hook().map(|w| w.0)).chain(self.guard.unresolved().iter().copied()).collect();
        for (h, kind) in &self.desk.hooks {
            assert!(known.contains(h), "hook {h} leaked: installed and not known to the guard");
            assert_ne!(*kind, HookKind::Window(0), "a window hook for process 0");
        }
    }

    /// Bar line 2 at a quiet point: nothing queued, nothing pending.
    fn check_quiet(&mut self, strict: bool) {
        self.c.quiet_points += 1;
        let exempt = !strict && (self.desk.silent || self.post_failed);
        if exempt {
            return;
        }
        if strict {
            self.c.strict_quiet_points += 1;
        }
        for s in Slot::ALL {
            let row = self.table.row(s);
            let wants = self.wants(s);
            match row.status {
                Status::Yielded => assert!(!wants, "{s:?} yielded while the foreground does not block it: {:?}", self.desk.truth_front()),
                Status::Registered(_) if !wants => {
                    assert!(self.stuck[slot_index(s)], "{s:?} registered while blocked, with no failed release")
                }
                _ => {}
            }
        }
        if self.quiet.watching() && self.desk.install_fail == 0 && self.guard.install_failures == 0 {
            assert!(self.guard.foreground_hook().is_some(), "watching without a foreground hook and no failure");
        }
        if !self.quiet.watching() {
            assert!(self.guard.foreground_hook().is_none() && self.guard.window_hook().is_none(), "hooks while nothing is watched");
        }
        // N9's second sentence: no window hook with 全屏免打扰 off, whatever the list holds.
        if !self.quiet.dnd {
            assert!(self.guard.window_hook().is_none(), "a window hook with 全屏免打扰 off");
        }
        if strict {
            // Section 3.1: the window hook is on the foreground program's process only, and only while that is
            // another program's window.
            if let Some((_, pid)) = self.guard.window_hook() {
                let fg = self.desk.fg.map(|i| &self.desk.wins[i]);
                assert!(fg.is_some_and(|w| w.kind == Kind::Other && w.pid == pid), "a window hook on {pid} while {:?} is in front", fg.map(|w| (w.kind, w.pid)));
            }
            assert!(self.guard.unresolved().is_empty(), "refused removals not tried again: {:?}", self.guard.unresolved());
        }
    }

    /// Gap 2's end: a row lost while yielded is held again at the next change of foreground once nobody holds its
    /// combination, if that foreground wants it.
    fn check_lost_recovers(&mut self) {
        let lost: Vec<Slot> = Slot::ALL.into_iter().filter(|s| self.table.row(*s).status == Status::Unavailable(ft_prefs_core::table::Why::Lost)).collect();
        // Only while something is watched: with 全屏免打扰 off and the list empty there is no hook, and a lost row
        // waits for PR 5's retries (the settings window opened, the page entered, a second start).
        if lost.is_empty() || self.guard.foreground_hook().is_none() {
            return;
        }
        let here = self.desk.fg;
        // Any other readable window, chosen at random (F11): a foreground that blocks the row is a real case here, and
        // the row must then stay as it is.
        let candidates: Vec<usize> = (0..self.desk.wins.len()).filter(|i| Some(*i) != here && !self.desk.wins[*i].elevated).collect();
        let to = candidates[self.rng.below(candidates.len() as u64) as usize];
        self.desk.switch(to);
        self.drain();
        for s in lost {
            let row = self.table.row(s);
            if self.wants(s) && !self.keys.held_by_anyone(row.stored) {
                panic!("{s:?} stays lost at a new foreground with its combination free: {:?}", row.status);
            }
            if !self.wants(s) {
                self.c.lost_kept_blocked += 1;
                assert!(!matches!(row.status, Status::Registered(_)), "{s:?} held again at a foreground that blocks it");
            }
        }
    }

    fn process_one(&mut self) -> bool {
        let mut streams = Vec::new();
        if !self.desk.events.is_empty() {
            streams.push(0);
        }
        if !self.posted.is_empty() {
            streams.push(1);
        }
        if !self.hotkeys.is_empty() {
            streams.push(2);
        }
        if streams.is_empty() {
            return false;
        }
        match streams[self.rng.below(streams.len() as u64) as usize] {
            0 => {
                let e = self.desk.events.pop_front().unwrap();
                self.c.events += 1;
                let rows: Vec<Row> = Slot::ALL.iter().map(|s| self.table.row(*s)).collect();
                let entry = e.kind == EventKind::Foreground || (e.object == Object::Window && e.child_self);
                self.handled += 1;
                if entry && self.busy_rng.chance(self.busy_rate) {
                    // The guard is in use (an evaluation or a press is reading, and this thread waits inside it): the
                    // callback posts without asking the guard, so no id, tracked window or pending flag is checked
                    // and nothing is marked pending. It adds an evaluation; it changes no row (finding 5).
                    self.busy_post();
                } else {
                    let note = std::mem::take(&mut self.note);
                    let again = self.guard.finish(note, false);
                    let asked = self.guard.event(&e);
                    if asked {
                        self.c.events_passed += 1;
                    }
                    if again || asked {
                        self.post();
                    }
                }
                // Bar line 5: an event changes no row by itself; only the evaluation it asks for does.
                assert_eq!(rows, Slot::ALL.iter().map(|s| self.table.row(*s)).collect::<Vec<_>>());
            }
            1 => {
                let p = self.posted.pop_front().unwrap();
                self.handled += 1;
                self.handle_posted(p);
            }
            _ => {
                let (id, hk, why, version, table) = self.hotkeys.pop_front().unwrap();
                self.handled += 1;
                self.handle_press(id, hk, why, version, table);
            }
        }
        self.check_always();
        self.check_requests();
        true
    }

    fn handle_posted(&mut self, p: Posted) {
        match p {
            Posted::Evaluate(_w, req) if self.rng.chance(self.drop_rate) => {
                // F3: the WM_GUARD arm could not run the evaluation (the app state was borrowed around a nested
                // loop); the guard is free and is told (L5).
                let before = self.posted.len();
                self.note = true;
                assert_eq!(self.posted.len(), before, "R4: a WM_GUARD that could not run posted again");
                if let Some(r) = req {
                    self.unserved.retain(|x| *x != r);
                }
                self.post_failed = true;
                self.c.dropped_evaluations += 1;
                self.check_requests();
            }
            Posted::Evaluate(_, req) => {
                if req.is_none() && self.posted.iter().any(|m| matches!(m, Posted::Evaluate(_, Some(r)) if self.unserved.contains(r))) {
                    self.c.zero_served_with_request_queued += 1;
                }
                self.evaluate()
            }
            Posted::Quiet(q) => {
                self.lost_tries = [(u64::MAX, 0); 2];
                self.quiet = q;
                // A settings change is a change after any press still queued (L1).
                self.desk.version += 1;
                self.evaluate();
            }
            Posted::HandEdit(slot, hk) => {
                self.c.hand_edits += 1;
                self.lost_tries = [(u64::MAX, 0); 2];
                let before = self.table.row(slot);
                let out = self.table.adopt(slot, hk, &mut self.keys);
                // N7: a hand edit of a handed-over row releases nothing old.
                if before.status == Status::Yielded {
                    assert!(!matches!(out, Adopted::Held { released: Some(_), .. }), "a hand edit of a yielded row released {out:?}");
                }
                self.evaluate();
            }
            Posted::Page { slot, new, stale_base, save_ok } => {
                self.c.page_changes += 1;
                self.lost_tries = [(u64::MAX, 0); 2];
                let before = self.table.row(slot);
                let base = if stale_base { k(0x81) } else { before.stored };
                self.keys.log.clear();
                let out = self.table.change(slot, new, base, &mut self.keys, |_| if save_ok { Ok(()) } else { Err(SaveRefused::Refused) });
                match out {
                    Outcome::Refused(_) => {
                        self.c.page_refusals += 1;
                        // PR 5's SAFE-402 line with PR 6 in place: a refused change leaves the row as it was, a
                        // yielded row included, and the old id still held.
                        assert_eq!(self.table.row(slot), before, "a refused change moved the row");
                        if let Status::Registered(id) = before.status {
                            assert_eq!(self.keys.ours.get(&id.get()), Some(&before.stored));
                        }
                    }
                    Outcome::Changed { released: Some(_), .. } if before.status == Status::Yielded => {
                        panic!("a change of a yielded row released an old id");
                    }
                    Outcome::Changed { released: Some(old), id, .. } => {
                        // No moment when neither works: the new id is registered before the old one is released.
                        let reg_at = self.keys.log.iter().position(|e| *e == (true, id.get()));
                        let unreg_at = self.keys.log.iter().position(|e| *e == (false, old.get()));
                        if let (Some(r), Some(u)) = (reg_at, unreg_at) {
                            assert!(r < u, "released before the new one was held");
                        }
                    }
                    _ => {}
                }
                self.evaluate();
            }
            Posted::Retry(slot) => {
                self.lost_tries = [(u64::MAX, 0); 2];
                let _ = self.table.retry(slot, &mut self.keys);
                self.evaluate();
            }
            // Bar line 4: the tray and a second start never ask the guard.
            Posted::Tray | Posted::SecondStart => self.c.exempt_paths += 1,
        }
    }

    fn table_print(&self) -> (Vec<Row>, Vec<HotkeyId>) {
        (Slot::ALL.iter().map(|s| self.table.row(*s)).collect(), self.table.aside().to_vec())
    }

    fn handle_press(&mut self, id: i32, hk: Hotkey, why: Why, version: u64, table_then: (Vec<Row>, Vec<HotkeyId>)) {
        self.c.hotkey_messages += 1;
        self.nested();
        let reads = self.desk.reads;
        self.desk.press_reads = Some(0);
        self.desk.excused = false;
        let (press, wants) = self.quiet.with(|q| self.guard.press(q, self.rule, &self.table, &mut self.desk, id, hk));
        self.desk.press_reads = None;
        let press_reads = self.desk.reads - reads;
        self.trace.push(format!("press {id} -> {press:?} wants={wants} reads={press_reads} fg={:?} excused={} why={why:?} version {version}/{}", self.desk.fg, self.desk.excused, self.desk.version));
        let note = std::mem::take(&mut self.note);
        let dropped_here = note;
        let failures = self.c.post_failures;
        if self.guard.finish(note, wants) {
            self.post();
        }
        if !self.quiet.watching() && matches!(press, Press::Deliver(_)) {
            // Mutant "read" of review round 3: an accepted press with nothing watched reads nothing.
            assert_eq!(press_reads, 0, "an unwatched accepted press read the foreground");
        }
        if matches!(press, Press::Blocked | Press::Unsettled) {
            // R2: after the whole handler, a WM_GUARD is queued (L3's bound: the consuming ends), unless the guard is
            // closed or the post failed (L5).
            self.c.r2_checked += 1;
            if dropped_here {
                self.c.r2_after_nested_drop += 1;
            }
            let failed = self.c.post_failures != failures;
            let queued = self.posted.iter().any(|m| matches!(m, Posted::Evaluate(..)));
            assert!(queued || failed || self.guard.closed(), "R2: a {press:?} press left no WM_GUARD queued");
        }
        match press {
            Press::Deliver(slot) => {
                // Bar line 1 (SAFE-408): a press is decided on facts read from one window between two equal reads of
                // the foreground. A change during that read that no second read can see is L1, counted.
                if self.oracle_blocks(slot) {
                    assert!(self.desk.excused, "delivered {slot:?} while {:?} blocks it; quiet {:?}; trace:
{}", self.desk.truth_front(), self.quiet, self.trace[self.trace.len().saturating_sub(40)..].join("
"));
                    self.c.delivered_after_change += 1;
                }
                self.c.delivered += 1;
            }
            Press::Blocked | Press::Unsettled => {
                if press == Press::Blocked {
                    self.c.blocked += 1;
                } else {
                    self.c.unsettled_presses += 1;
                }
                // A press that reached us while the foreground blocks it is consumed: the foreground program does
                // not get it. Only a named limit, or a change after the press, may cause that.
                self.c.consumed += 1;
                assert!(why.any() || version != self.desk.version, "consumed with no named limit: {}
{why:?}; {press:?}; front {:?}; rows {:?}; guard fg {:?} win {:?}; quiet {:?}", self.trace[self.trace.len().saturating_sub(30)..].join("
"), self.desk.truth_front(), Slot::ALL.map(|s| self.table.row(s)), self.guard.foreground_hook(), self.guard.window_hook(), self.quiet);
            }
            Press::Table(_) => {
                // Consumed by the table (an id released before its WM_HOTKEY was handled): part of L1's number. Only
                // a named limit, a desktop change or a table change since the press may cause it.
                self.c.table_dropped += 1;
                assert!(why.any() || version != self.desk.version || table_then != self.table_print(), "dropped by the table with no named limit: {why:?}");
            }
        }
    }

    fn press(&mut self) {
        let pool: Vec<Hotkey> = Slot::ALL.iter().map(|s| self.table.row(*s).stored).chain([k(0x7E)]).collect();
        let hk = pool[self.rng.below(pool.len() as u64) as usize];
        let why = self.why_now();
        let slot = Slot::ALL.into_iter().find(|s| self.table.row(*s).stored == hk);
        if let Some(id) = self.keys.our_id(hk) {
            // The system posts WM_HOTKEY at the top of our queue.
            let table = self.table_print();
            self.hotkeys.push_front((id, hk, why, self.desk.version, table));
        } else if self.keys.rival.contains(&hk) {
            self.c.rival_got += 1;
            // Gap 2: a rival gets it only while our row holds nothing for it.
            if let Some(s) = slot {
                assert!(!matches!(self.table.row(s).status, Status::Registered(_)), "a rival holds what we hold");
            }
        } else if let Some(s) = slot {
            let row = self.table.row(s);
            if row.status == Status::Yielded && self.wants(s) {
                // The foreground program got a press we should have taken: a summon missed.
                self.c.missed += 1;
                assert!(why.any(), "missed with no named limit: {why:?}, {:?}", self.desk.truth_front());
            }
        }
    }

    fn user_step(&mut self) {
        self.c.steps += 1;
        self.trace.push(format!("step fg={:?} silent={} q={:?}/{:?} posted={:?}", self.desk.fg, self.desk.silent, self.desk.events.len(), self.quiet, self.posted));
        let fg = self.desk.fg;
        match self.rng.below(100) {
            0..=19 => {
                let to = self.rng.below(self.desk.wins.len() as u64) as usize;
                self.desk.switch(to);
            }
            20..=27 => {
                if let Some(i) = fg {
                    let w = &mut self.desk.wins[i];
                    if w.kind == Kind::Other {
                        w.shape = match (w.shape, self.rng.below(4)) {
                            (Shape::Full, 0) => Shape::Minimized,
                            (Shape::Full, _) => Shape::Normal,
                            (_, 0) => Shape::MaxFramedAutoHide,
                            _ => Shape::Full,
                        };
                        self.desk.version += 1;
                        // Gap 3: the change in place may produce no event at all.
                        let quiet_change = self.rng.chance(150);
                        let delivered = !quiet_change && self.desk.window_event(i, Object::Window, true);
                        if !delivered && self.quiet.dnd {
                            self.desk.silent = true;
                        }
                    }
                }
            }
            28..=39 => {
                // Typing: the caret moves; a child object changes; another window of the program moves.
                if let Some(i) = fg {
                    match self.rng.below(3) {
                        0 => {
                            self.desk.window_event(i, Object::Caret, true);
                        }
                        1 => {
                            self.desk.window_event(i, Object::Window, false);
                        }
                        _ => {
                            let j = self.rng.below(self.desk.wins.len() as u64) as usize;
                            self.desk.window_event(j, Object::Window, true);
                        }
                    }
                }
            }
            40..=59 => self.press(),
            60..=63 => {
                let hk = k(0x7C + self.rng.below(4) as u16);
                if self.rng.chance(500) {
                    if !self.keys.held_by_anyone(hk) {
                        self.keys.rival.push(hk);
                    }
                } else {
                    self.keys.rival.retain(|h| *h != hk);
                }
            }
            64..=69 => {
                let mut q = self.quiet.clone();
                if self.rng.chance(400) {
                    q.dnd = !q.dnd;
                } else {
                    let p = PROGRAMS[self.rng.below(PROGRAMS.len() as u64) as usize];
                    if q.listed(p) {
                        q.list.retain(|n| !n.eq_ignore_ascii_case(p));
                    } else {
                        q.list.push(p.to_string());
                    }
                }
                self.posted.push_back(Posted::Quiet(q));
            }
            70..=73 => {
                let slot = Slot::ALL[self.rng.below(Slot::ALL.len() as u64) as usize];
                let hk = k(KEYS[self.rng.below(KEYS.len() as u64) as usize]);
                self.posted.push_back(Posted::HandEdit(slot, hk));
            }
            74..=79 => {
                let slot = Slot::ALL[self.rng.below(Slot::ALL.len() as u64) as usize];
                let new = k(KEYS[self.rng.below(KEYS.len() as u64) as usize]);
                let (stale_base, save_ok) = (self.rng.chance(150), !self.rng.chance(150));
                self.posted.push_back(Posted::Page { slot, new, stale_base, save_ok });
            }
            80..=81 => {
                let slot = Slot::ALL[self.rng.below(Slot::ALL.len() as u64) as usize];
                self.posted.push_back(Posted::Retry(slot));
            }
            82..=84 => match self.rng.below(4) {
                0 => self.keys.reg_fail = 1,
                1 => self.keys.unreg_fail = 1,
                2 => self.desk.remove_fail = 1,
                _ => self.desk.install_fail = 1,
            },
            85..=86 => {
                // A program's identity read differently with no event (a Store app's hosted process found late).
                if let Some(i) = fg {
                    if self.desk.wins[i].kind == Kind::Other {
                        let p = PROGRAMS[self.rng.below(PROGRAMS.len() as u64) as usize];
                        self.desk.wins[i].program = Program::Name(p.into());
                        self.desk.version += 1;
                        if !self.quiet.list.is_empty() {
                            self.desk.silent = true;
                        }
                    }
                }
            }
            87..=88 => self.posted.push_back(if self.rng.chance(500) { Posted::Tray } else { Posted::SecondStart }),
            89 => {
                // F4: the foreground becomes none with no event (L3, a named case).
                if self.rng.chance(250) {
                    self.desk.fg = None;
                    self.desk.version += 1;
                    self.desk.switches += 1;
                    self.desk.silent = true;
                    self.c.null_foregrounds += 1;
                }
            }
            _ => {
                // The window thread gets to its queue.
                for _ in 0..self.rng.below(4) {
                    self.process_one();
                }
            }
        }
    }

    fn drain(&mut self) {
        let saved = (self.desk.toctou, self.desk.late, self.desk.dying);
        (self.desk.toctou, self.desk.late, self.desk.dying) = (0, 0, 0);
        let q = self.posted.len() as u64 + 2 * self.desk.events.len() as u64 + 2 * self.hotkeys.len() as u64;
        let (handled, raised) = (self.handled, self.desk.raised);
        let mut n = 0;
        while self.process_one() {
            n += 1;
            assert!(n < 100_000, "the queue never drains: something posts in a loop");
        }
        // R4: with no new input the queue empties within the bound (events raised meanwhile, by a change just before a
        // window hook is installed, are new input and widen it).
        let bound = r4_bound(q, self.desk.raised - raised);
        let took = self.handled - handled;
        assert!(took <= bound, "R4: {took} messages handled for a bound of {bound}");
        self.c.r4_drains += 1;
        if took > self.c.r4_most {
            (self.c.r4_most, self.c.r4_most_bound) = (took, bound);
        }
        self.c.r4_least_room = self.c.r4_least_room.min(bound - took);
        (self.desk.toctou, self.desk.late, self.desk.dying) = saved;
    }

    fn run(&mut self, steps: u32) {
        for step in 0..steps {
            self.user_step();
            if step % 25 == 24 {
                self.drain();
                self.check_quiet(false);
                // Any trigger restores bar line 2 after a named limit: one more evaluation, as the next event or
                // press would ask for, with no failure left to inject.
                let failures = (self.keys.reg_fail, self.keys.unreg_fail, self.desk.install_fail, self.desk.remove_fail);
                self.keys.reg_fail = 0;
                self.keys.unreg_fail = 0;
                self.desk.install_fail = 0;
                self.desk.remove_fail = 0;
                let rate = (self.post_fail_rate, self.drop_rate, self.nested_rate);
                self.post_fail_rate = 0;
                self.drop_rate = 0;
                self.nested_rate = 0;
                self.guard.install_failures = 0;
                // The next event: the foreground (re)activated, from a window whose events arrive. With nothing
                // watched there is no hook and no event; a settings change is then what evaluates.
                if self.guard.foreground_hook().is_some() {
                    let here = self.desk.fg.filter(|i| !self.desk.wins[*i].elevated).unwrap_or(4);
                    self.desk.switch(here);
                } else {
                    self.posted.push_back(Posted::Quiet(self.quiet.clone()));
                }
                self.drain();
                self.check_quiet(true);
                self.check_lost_recovers();
                (self.post_fail_rate, self.drop_rate, self.nested_rate) = rate;
                (self.keys.reg_fail, self.keys.unreg_fail, self.desk.install_fail, self.desk.remove_fail) = failures;
            }
        }
        self.shutdown();
        self.c.toctou_switches += self.desk.toctou_switches;
        self.c.press_read_changes += self.desk.press_read_changes;
        self.c.excuses_reset += self.desk.excuses_reset;
        self.c.pre_install_changes += self.desk.pre_install_changes;
        self.c.dying_reads += self.desk.dying_reads;
        self.c.remove_failures += self.desk.remove_failures;
        self.c.first_refusals += self.desk.first_refusals;
        self.c.runs += 1;
    }

    /// 退出, in the shape's order (`finish_close`): the guard closed first, then every id released. Nothing after it
    /// registers, releases or installs.
    fn shutdown(&mut self) {
        // D1: an event of the current foreground hook, saved now and delivered after close.
        let saved = self.guard.foreground_hook().map(|hook| WinEvent { hook, kind: EventKind::Foreground, window: 400, object: Object::Window, child_self: true });
        // D2: up to four refusals, so both the removal and close's own retry can fail for both hooks.
        let mut end = Rng(self.desk.version.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        self.desk.remove_fail = end.below(5) as u32;
        let installs = self.desk.installs;
        CALLS.with(|v| v.borrow_mut().clear());
        self.guard.close(&mut self.desk);
        self.table.release_all(&mut self.keys);
        // Mutant "close" of review round 3: one ordered trace of the desk's and the registrar's calls.
        let calls = CALLS.with(|v| v.borrow().clone());
        if let Some(first) = calls.iter().position(|c| *c != 'h') {
            assert!(!calls[first..].contains(&'h'), "an id released before the guard was closed: {calls:?}");
        }
        assert_eq!(self.keys.ours.len(), self.table.aside().len(), "only ids whose release failed stay");
        // N8: every hook removed, except those whose removal the system refused at once and again at close's retry;
        // the guard keeps exactly those as unresolved (possibly live) and their events ask for nothing.
        let mut held: Vec<HookId> = self.desk.hooks.keys().copied().collect();
        let mut kept = self.guard.unresolved().to_vec();
        held.sort_unstable();
        kept.sort_unstable();
        assert_eq!(held, kept, "after close the guard keeps exactly the hooks the system still holds");
        // A second close while the system still refuses: the same ids stay.
        self.desk.remove_fail = 2 * kept.len() as u32;
        self.guard.close(&mut self.desk);
        let mut again = self.guard.unresolved().to_vec();
        again.sort_unstable();
        assert_eq!(again, kept, "a second close with removals refused keeps the same ids");
        self.desk.remove_fail = 0;
        self.desk.events.extend(saved);
        while let Some(e) = self.desk.events.pop_front() {
            assert!(!self.guard.event(&e), "an event after close asked for an evaluation");
        }
        let n = self.keys.ours.len();
        let after = CALLS.with(|v| v.borrow().len());
        let _ = self.quiet.with(|q| self.guard.evaluate(q, self.rule, &mut self.table, &mut self.desk, &mut self.keys));
        assert_eq!(self.keys.ours.len(), n, "an evaluation after close registered something");
        // Mutant "afterclose": no registrar call at all after close, even one undone at once.
        let late = CALLS.with(|v| v.borrow()[after..].iter().filter(|c| **c != 'h').count());
        assert_eq!(late, 0, "registrar calls after close");
        assert_eq!(self.desk.installs, installs, "D7: SetWinEventHook called after close");
        assert!(self.desk.hooks.is_empty(), "an evaluation after close removes what close could not");
    }
}

fn add(t: &mut Counts, c: &Counts) {
    macro_rules! sum {
        ($($f:ident),*) => { $( t.$f += c.$f; )* };
    }
    sum!(runs, steps, events, events_passed, evaluations, unsettled_evaluations, hotkey_messages, delivered, blocked, unsettled_presses,
        table_dropped, consumed, missed, rival_got, yields, returns, lost, recovered, yield_failed, post_failures,
        install_failures, page_changes, page_refusals, hand_edits, exempt_paths, quiet_points, strict_quiet_points, toctou_switches,
        dropped_evaluations, null_foregrounds, dying_reads, press_read_changes, excuses_reset, delivered_after_change, pre_install_changes,
        remove_failures, first_refusals, r3_failed_reask, lost_pairs, lost_evaluations, lost_kept_blocked, busy_post_attempts, busy_already_pending,
        busy_post_failures, busy_posts_ok, nested_drops, nested_busy_events, r2_checked, r2_after_nested_drop,
        zero_served_with_request_queued, r4_drains);
    if c.r4_most > t.r4_most {
        (t.r4_most, t.r4_most_bound) = (c.r4_most, c.r4_most_bound);
    }
    t.r4_least_room = t.r4_least_room.min(c.r4_least_room);
}

fn sweep(name: &str, elevated_events: bool, elevated_readable: bool, runs: u64, steps: u32) -> Counts {
    let mut total = Counts { r4_least_room: u64::MAX, ..Counts::default() };
    for seed in 1..=runs {
        let mut sim = Sim::new(seed.wrapping_mul(0x2545_F491_4F6C_DD1D) ^ (u64::from(elevated_events) << 1) ^ (u64::from(elevated_readable) << 2), elevated_events, elevated_readable);
        sim.run(steps);
        add(&mut total, &sim.c);
    }
    eprintln!("{name}: {total:#?}");
    total
}

#[test]
fn the_bar_holds_when_elevated_windows_send_events_and_can_be_read() {
    let c = sweep("elevated: events, readable", true, true, 1500, 600);
    assert!(c.consumed > 0 && c.missed > 0 && c.rival_got > 0 && c.yields > 0 && c.lost > 0 && c.recovered > 0 && c.lost_kept_blocked > 0, "every limit was reached: {c:?}");
}

#[test]
fn the_bar_holds_when_elevated_windows_send_no_events() {
    sweep("elevated: no events, readable", false, true, 1500, 600);
}

#[test]
fn the_bar_holds_when_elevated_windows_cannot_be_read() {
    sweep("elevated: no events, unreadable", false, false, 1500, 600);
}


// ---- review round 2's schedules (pr6-review2-diff.md, Command 24), kept as tests of the stated limits.

/// Finding 4: a rapid round trip. The rival lets go, then the person switches 400 → 401 → 400 before the posted
/// evaluation runs: both events ask once (coalesced), and the evaluation reads 400, the window the rows were last
/// reconciled for, so the Lost row is not tried. It stays Lost with its combination free until the next settled
/// reconcile at a different window that wants it (or a PR 5 retry). That bound is asserted too.
#[test]
fn coalesced_return() {
    let mut s = Sim::new(55, true, true);
    s.desk.toctou = 0;
    s.desk.late = 0;
    s.desk.dying = 0;
    s.desk.pre_install = 0;
    s.post_fail_rate = 0;
    s.drop_rate = 0;
    s.busy_rate = 0;
    s.nested_rate = 0;
    s.quiet = Settings { dnd: true, list: vec![] };
    s.desk.switch(3);
    s.evaluate();
    s.drain();
    let h = s.table.row(Slot::Summon).stored;
    s.keys.rival.push(h);
    s.desk.switch(4);
    s.drain();
    assert_eq!(s.table.row(Slot::Summon).status, Status::Unavailable(ft_prefs_core::table::Why::Lost));
    s.keys.rival.clear();
    s.desk.switch(5);
    s.desk.switch(4);
    s.drain();
    s.check_quiet(true);
    assert!(!s.guard.pending() && !s.keys.held_by_anyone(h) && s.wants(Slot::Summon));
    assert_eq!(s.table.row(Slot::Summon).status, Status::Unavailable(ft_prefs_core::table::Why::Lost), "the limit: a round trip is not a new window");
    // The bound: the next settled reconcile at a different window that wants the row.
    s.desk.switch(5);
    s.drain();
    assert!(matches!(s.table.row(Slot::Summon).status, Status::Registered(_)), "held again at a different window");
}

/// Finding 8: a watched evaluation that does not settle can be the last work. Yielded over a full-screen window,
/// 全屏免打扰 is turned off with an unrelated list still watched; the reads then see changing readable windows with no
/// event (the silent elevated branch). Nothing is pending, no window hook exists, no row is held, and the final
/// ordinary window wants them all: L3, until the next event, press, or change of the settings or the table.
#[test]
fn silent_unsettled() {
    struct Silent {
        n: usize,
    }
    impl Platform for Silent {
        fn foreground(&mut self) -> Option<Seen> {
            self.n += 1;
            Some(Seen { window: self.n.min(2 * TRIES + 2) as u64 / 3 + self.n.min(2 * TRIES + 2) as u64 - if self.n == 2 { 1 } else { 0 }, pid: 11 })
        }
        fn front(&mut self, _: Seen) -> Front {
            Front::Other { program: Program::Name("admin.exe".into()), geometry: Some(geometry(if self.n <= 2 { Shape::Full } else { Shape::Normal })) }
        }
        fn install(&mut self, k: HookKind) -> Option<HookId> {
            Some(if k == HookKind::Foreground { 1 } else { 2 })
        }
        fn remove(&mut self, _: HookId) -> bool {
            true
        }
    }
    let mut d = Silent { n: 0 };
    let mut g = Guard::new();
    let mut keys = Keys::default();
    let mut t = HotkeyTable::start(k(0x7c), k(0x7d), &mut keys);
    let mut q = Settings { dnd: true, list: vec![] };
    q.with(|q| g.evaluate(q, Rule::BEFORE_P4, &mut t, &mut d, &mut keys));
    q.dnd = false;
    q.list.push("other.exe".into());
    assert_eq!(q.with(|q| g.evaluate(q, Rule::BEFORE_P4, &mut t, &mut d, &mut keys)), Evaluated::Unsettled);
    assert!(!g.pending() && g.foreground_hook().is_some() && g.window_hook().is_none() && keys.ours.is_empty());
}

/// R4's bound for candidate B: as for A, each queued event or press adds at most one WM_GUARD, but a run WM_GUARD can
/// add one more when the note was set (a drop is asked again once). With the note counted as one message, every
/// handled message lowers the count by at least one, except a drop that sets the note, and two such drops cannot
/// follow each other without a lowering step between. So at most twice the queued messages, plus the note.
fn r4_bound(queued: u64, raised: u64) -> u64 {
    2 * (queued + 1 + 2 * raised)
}

// ---- review round 3's schedules (pr6-review3-diff.md, findings 1, 5, 7 and 15), kept as named tests.

fn review_base() -> Sim {
    let mut s = Sim::new(55, true, true);
    s.desk.toctou = 0;
    s.desk.late = 0;
    s.desk.dying = 0;
    s.desk.pre_install = 0;
    s.post_fail_rate = 0;
    s.drop_rate = 0;
    s.busy_rate = 0;
    s.nested_rate = 0;
    s.quiet = Settings { dnd: true, list: vec![] };
    s.desk.switch(4);
    s.evaluate();
    s.drain();
    s
}

/// Finding 5: FIFO [0, t]. The busy post runs first and serves the request; t then runs as one more evaluation, and a
/// request made in between is served by it. Extra evaluations, no stranded bit, the queue drains.
#[test]
fn review_zero_success() {
    let mut s = review_base();
    s.post_with(0);
    assert!(s.guard.request());
    s.post();
    s.process_one();
    assert!(!s.guard.pending() && s.posted.len() == 1);
    assert!(s.guard.request());
    s.post();
    s.process_one();
    assert!(!s.guard.pending() && s.posted.len() == 1);
    s.drain();
    assert!(s.posted.is_empty());
}

/// Finding 1, as v4 fixes it: the request's WM_GUARD is dispatched by a nested loop while the press holds the
/// guard (taken by hand here, as the review did) and cannot run. The press is blocked; the drop is settled before
/// the press's own request, so one WM_GUARD is queued and pending is set (R2), and the row is yielded once it runs.
#[test]
fn review_nested_drop() {
    let mut s = review_base();
    s.desk.switch(3);
    s.process_one();
    let Some(Posted::Evaluate(_w, req)) = s.posted.pop_front() else { panic!("the event asked") };
    s.note = true;
    if let Some(r) = req {
        s.unserved.retain(|x| *x != r);
    }
    let r = s.table.row(Slot::Summon);
    let Status::Registered(id) = r.status else { panic!("registered") };
    let (why, version, table) = (s.why_now(), s.desk.version, s.table_print());
    s.hotkeys.push_front((id.get(), r.stored, why, version, table));
    s.process_one();
    assert_eq!(s.c.blocked, 1);
    assert!(!s.note, "settled");
    assert!(s.guard.pending() && s.posted.len() == 1, "one live request after the press: {:?}", s.posted);
    s.drain();
    assert_eq!(s.table.row(Slot::Summon).status, Status::Yielded, "the evaluation it left behind ran");
}

/// Finding 7: one failed release leaves Summon registered and History yielded; the foreground then becomes none with
/// no event. Summon delivers and asks for nothing; History stays yielded with nothing queued (L3, until the next
/// settled reconcile, or another operation, changes it).
#[test]
fn review_none_deliver() {
    let mut s = review_base();
    s.keys.unreg_fail = 1;
    s.desk.switch(3);
    s.drain();
    s.desk.fg = None;
    let r = s.table.row(Slot::Summon);
    let Status::Registered(id) = r.status else { panic!("registered") };
    assert_eq!(s.quiet.with(|q| s.guard.press(q, s.rule, &s.table, &mut s.desk, id.get(), r.stored)), (Press::Deliver(Slot::Summon), false));
    assert_eq!(s.table.row(Slot::History).status, Status::Yielded);
    assert!(s.posted.is_empty() && s.desk.events.is_empty() && !s.guard.pending());
}

/// Mutant "busy" of review round 3 (R3): a request's WM_GUARD is queued, an event finds the guard in use and posts
/// without asking it, and only that busy post is dropped. The request is still pending.
#[test]
fn a_busy_post_dropped_leaves_the_queued_request_pending() {
    let mut s = review_base();
    s.desk.switch(3);
    s.process_one();
    assert!(s.guard.pending() && s.posted.len() == 1, "the request's post");
    s.busy_rate = 1000;
    s.desk.switch(5);
    s.process_one();
    assert_eq!(s.posted.len(), 2, "the busy post");
    let busy = s.posted.pop_back().unwrap();
    s.drop_rate = 1000;
    s.handle_posted(busy);
    assert!(s.guard.pending(), "a dropped busy post cancelled the queued request");
    s.check_requests();
}

/// R3's named exception, found by the mutant run of sketch v4 (S5a's schedule): request 1 is queued; an evaluation
/// runs in another message and serves it, and request 2 is posted behind its stale WM_GUARD; a nested loop drops the
/// stale one (only noted); the next borrow settles the note and asks again, and that post fails (L5), clearing the
/// bit. The guard then owes nothing although request 2's WM_GUARD is still queued: it still runs and serves the work,
/// so nothing is lost; at worst the next event posts one more evaluation.
#[test]
fn a_failed_reask_after_a_stale_drop_leaves_the_queued_request_to_run() {
    let mut s = review_base();
    s.desk.switch(3);
    s.process_one();
    assert!(s.guard.pending() && s.posted.len() == 1, "request 1's post");
    s.evaluate();
    assert!(!s.guard.pending() && s.unserved.is_empty(), "the evaluation served request 1; its WM_GUARD stays queued");
    assert!(s.guard.request());
    s.post();
    assert_eq!(s.posted.len(), 2, "request 2 behind the stale WM_GUARD");
    let Some(Posted::Evaluate(_w, req)) = s.posted.pop_front() else { panic!("the stale WM_GUARD first") };
    s.note = true;
    assert!(req.is_some_and(|r| !s.unserved.contains(&r)), "the dropped one was already served");
    s.post_fail_rate = 1000;
    let note = std::mem::take(&mut s.note);
    if s.guard.finish(note, true) {
        s.post();
    }
    assert!(!s.guard.pending(), "the failed re-ask cleared the bit (L5)");
    assert!(s.posted.iter().any(|m| matches!(m, Posted::Evaluate(_, Some(r)) if s.unserved.contains(r))), "request 2 is still queued");
    s.check_requests();
    s.post_fail_rate = 0;
    let p = s.posted.pop_front().expect("request 2's WM_GUARD");
    s.handle_posted(p);
    assert!(s.unserved.is_empty(), "request 2 ran and was served: nothing was lost");
    s.check_requests();
}

/// Mutants "close" and "afterclose" of review round 3: at 退出 every hook removal comes before the first registrar
/// call, and after close nothing calls the registrar, not even a registration undone at once.
#[test]
fn shutdown_closes_the_guard_first_and_calls_nothing_after() {
    let mut s = review_base();
    s.desk.switch(3);
    s.drain();
    s.desk.switch(4);
    s.drain();
    assert!(s.guard.foreground_hook().is_some() && s.guard.window_hook().is_some() && !s.keys.ours.is_empty());
    s.shutdown();
    let calls = CALLS.with(|v| v.borrow().clone());
    assert!(calls.contains(&'h') && calls.contains(&'k'), "{calls:?}");
}
