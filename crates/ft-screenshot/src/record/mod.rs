//! 錄屏: the region becomes a film. The screen stays live and the program the
//! user works in keeps the focus, so the border and the bar are windows of
//! their own, which the film leaves out. It sends no input and hooks nothing.
mod annotate;
mod bar;
mod encode;
mod files;
mod grab;
mod hear;
mod input;
mod job;
mod over;
#[cfg(test)]
mod tests;

pub use job::leave;

use crate::{
    annotate_win::discard_confirm::{DiscardConfirm, Words},
    capture,
    escape::{self, Escape},
    overlay::{snapshot, toolbar::room_for_film},
    pin_window::{monitor_work_at_cursor, Class, Window},
    scroll::{
        bar::{border, monitor, sized},
        can_leave_out, show,
    },
};
use annotate::Annotate;
use bar::{Button, Drawn, Look, Plan, Switch, Tools};
use encode::Film;
use ft_common::{summon::Hotkey, tr};
use ft_shot_core::{
    annotate::{AnnotatePrefs, AnnotateSession},
    notice::Notice,
    record::{
        filmed, left_text, level, refusal, silent, Deaf, Ended, Refusal, Source, Switches,
        COUNTDOWN, LEAST_FREE, SECOND,
    },
    region::{DesktopRect, Layout, Monitor, Point},
    settings::Settings,
    watch::Choice,
    wire::State,
};
use hear::{Ear, State as Hearing};
use input::{Input, Wanted};
use job::{now, Job, Order, Stage};
use over::{Layers, Over};
use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    sync::{
        mpsc::{channel, Receiver},
        Arc,
    },
};
use windows::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Dwm::DwmFlush,
        System::{
            Com::{CoInitializeEx, COINIT_MULTITHREADED},
            RemoteDesktop::{
                WTSRegisterSessionNotification, WTSUnRegisterSessionNotification,
                NOTIFY_FOR_THIS_SESSION,
            },
        },
        UI::{
            Input::KeyboardAndMouse::{ReleaseCapture, SetCapture},
            WindowsAndMessaging::*,
        },
    },
};

const CLASS: PCWSTR = w!("FinalTools.Screenshot.Record");
const TIMER: usize = 1;
/// Between two looks at the recording, in milliseconds.
const EVERY: u32 = 100;
/// How long the end is told.
const TOLD: u64 = 10 * SECOND;

/// The one bar there is. Its window procedure only leaves notes here.
#[derive(Default)]
struct Notes {
    plan: RefCell<Option<Plan>>,
    down: Cell<Option<Button>>,
    choice: Cell<Option<Button>>,
    /// Where on the bar it is being dragged.
    drag: Cell<Option<Point>>,
    /// Where the user has put it.
    moved: Cell<Option<Point>>,
    /// Whether the user can.
    movable: Cell<bool>,
    /// Windows was locked, or the session went elsewhere.
    locked: Cell<bool>,
}

thread_local! {
    static NOTES: Notes = Notes::default();
}

/// A bar that is on the screen.
struct Strip {
    window: Window,
    monitor: Monitor,
    region: DesktopRect,
    /// What the tools for marks need next to it, if there are any.
    tools: Option<i32>,
    look: Option<Look>,
    at: Point,
}

impl Drop for Strip {
    fn drop(&mut self) {
        NOTES.with(|n| n.plan.take());
    }
}

impl Strip {
    fn new(monitor: Monitor, region: DesktopRect) -> Result<Self, Notice> {
        static REGISTERED: Class = Class::new();
        REGISTERED.register(CLASS, Some(proc))?;
        let window = Window::new(CLASS, WS_EX_TOPMOST)?;
        NOTES.with(|n| {
            n.plan.take();
            n.down.take();
            n.choice.take();
            n.drag.take();
            n.moved.take();
            n.locked.take();
            n.movable.set(can_leave_out() && left_out(&window));
        });
        if unsafe { SetTimer(Some(window.hwnd()), TIMER, EVERY, None) } == 0 {
            return Err(Notice::OutOfMemory);
        }
        Ok(Self {
            window,
            monitor,
            region,
            tools: None,
            look: None,
            at: Point { x: 0, y: 0 },
        })
    }

    fn show(&mut self, look: Look) -> Result<(), Notice> {
        if self.look.as_ref() == Some(&look) {
            return Ok(());
        }
        let (plan, mut at, _) = bar::place(&look, self.monitor, self.region);
        if let Some(tools) = self.tools {
            at = bar::with_tools(at, self.monitor, self.region, tools);
        }
        let stays = self
            .look
            .as_ref()
            .is_some_and(|old| old.steady && look.steady);
        let kept = stays.then_some(self.at);
        if let Some(moved) = NOTES.with(|n| n.moved.get()).or(kept) {
            let there = within(moved, plan.size, self.monitor.rect);
            // Grown into the region it would be in the film, if Windows can not
            // leave it out.
            if NOTES.with(|n| n.movable.get()) || there.intersection(self.region).is_none() {
                at = there;
            }
        }
        let pixels = plan.paint(&look)?;
        show(&self.window, at, &pixels)?;
        self.at = Point {
            x: at.left,
            y: at.top,
        };
        NOTES.with(|n| n.plan.replace(Some(plan)));
        self.look = Some(look);
        Ok(())
    }
}

impl Strip {
    /// Where it is now, also while it is dragged.
    fn rect(&self) -> Option<DesktopRect> {
        let mut r = RECT::default();
        unsafe { GetWindowRect(self.window.hwnd(), &mut r) }.ok()?;
        Some(DesktopRect {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: r.bottom,
        })
    }
}

fn within(at: Point, size: (i32, i32), screen: DesktopRect) -> DesktopRect {
    let left = at.x.min(screen.right - size.0).max(screen.left);
    let top = at.y.min(screen.bottom - size.1).max(screen.top);
    sized(left, top, size)
}

// https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-setwindowdisplayaffinity
fn left_out(window: &Window) -> bool {
    unsafe { SetWindowDisplayAffinity(window.hwnd(), WDA_EXCLUDEFROMCAPTURE) }.is_ok()
}

/// Has a window told when Windows is locked. Without it, the change of the
/// desktop still keeps the lock screen out of the film.
// https://learn.microsoft.com/windows/win32/api/wtsapi32/nf-wtsapi32-wtsregistersessionnotification
struct Locks(Option<HWND>);

impl Locks {
    /// Drop it before the window.
    fn of(window: HWND) -> Self {
        let told = unsafe { WTSRegisterSessionNotification(window, NOTIFY_FOR_THIS_SESSION) };
        Self(told.is_ok().then_some(window))
    }
}

impl Drop for Locks {
    fn drop(&mut self) {
        if let Some(window) = self.0 {
            let _ = unsafe { WTSUnRegisterSessionNotification(window) };
        }
    }
}

enum Phase {
    Ready,
    Counting {
        until: u64,
        folder: PathBuf,
        number: Window,
        shown: u64,
    },
    Running {
        job: Job,
        /// The question after 放弃, and whether to go on when it is taken back.
        asking: Option<(DiscardConfirm, bool)>,
        /// It was told to end.
        ending: bool,
        /// The sources in its sound track. The others can not be added.
        heard: Vec<Source>,
        /// None if there is no memory for it. The film is there all the same.
        input: Option<Input>,
    },
}

/// The sources of the sound, and what the user wants of them. It keeps what is
/// stored of the other switches as well.
struct Ears {
    system: Ear,
    microphone: Ear,
    /// As the settings have it. Only a click changes them, and a microphone
    /// that can not be used does not.
    stored: Switches,
    /// The user turned the microphone on, and it is not known yet whether it can.
    asked: bool,
    /// Why the microphone is off.
    deaf: Option<Deaf>,
    /// How loud the microphone is.
    peak: f32,
}

impl Ears {
    fn new(stored: Switches) -> Result<Self, Notice> {
        let ear = |source, on| Ear::new(source, on).map_err(|_| Notice::OutOfMemory);
        Ok(Self {
            system: ear(Source::System, stored.system)?,
            microphone: ear(Source::Microphone, stored.microphone)?,
            stored,
            asked: false,
            deaf: None,
            peak: 0.,
        })
    }

    fn both(&self) -> [&Ear; 2] {
        [&self.system, &self.microphone]
    }

    fn store(&mut self, change: impl FnOnce(&mut Switches)) {
        let before = self.stored;
        change(&mut self.stored);
        if self.stored != before {
            crate::report(crate::FromHelper::RecordSwitches(self.stored));
        }
    }

    /// A click on a switch before it records (SC-REQ-1102).
    fn turn(&mut self, source: Source) {
        match source {
            Source::System => {
                let on = !self.system.wanted();
                self.system.want(on);
                self.store(|switches| switches.system = on);
            }
            Source::Microphone => {
                let on = !self.microphone.wanted();
                self.microphone.want(on);
                (self.asked, self.deaf) = (on, None);
                if !on {
                    self.store(|switches| switches.microphone = false);
                }
            }
        }
    }

    /// Before it records. False if the microphone was on and can not be used:
    /// it is off then, so that nobody records silence unknowingly (SC-EDGE-1102).
    fn look(&mut self) -> bool {
        match self.microphone.state() {
            Hearing::Deaf(why) => {
                self.microphone.want(false);
                (self.asked, self.deaf) = (false, Some(why));
                return false;
            }
            Hearing::Hears if std::mem::take(&mut self.asked) => {
                self.store(|switches| switches.microphone = true);
            }
            _ => (),
        }
        true
    }

    fn opening(&self) -> bool {
        self.both()
            .iter()
            .any(|ear| ear.state() == Hearing::Opening)
    }

    fn note(&self) -> Option<&'static str> {
        if let Some(why) = self.deaf {
            return Some(Source::Microphone.why(why));
        }
        match self.system.state() {
            Hearing::Deaf(why) => Some(Source::System.why(why)),
            _ => None,
        }
    }

    /// The switches of those that `shown` takes.
    fn switches(&self, shown: impl Fn(Source) -> bool) -> Vec<(Source, Switch)> {
        let ears = self.both().into_iter().filter(|ear| shown(ear.source()));
        let switch = |ear: &Ear| {
            let loud = match ear.source() {
                Source::Microphone => level(self.peak),
                Source::System => 0,
            };
            let on = ear.wanted();
            let level = if on { loud } else { 0 };
            (ear.source(), Switch { on, level })
        };
        ears.map(switch).collect()
    }
}

/// What comes of a recording.
pub enum Outcome {
    /// Nothing to tell.
    Over,
    Saved(Saved),
}

/// A film that is there, and what to say of it once the bar is gone.
pub struct Saved {
    monitor: Monitor,
    region: DesktopRect,
    file: PathBuf,
    text: String,
}

impl Saved {
    pub fn tell(self) -> Result<Told, Notice> {
        Told::new(self.monitor, self.region, self.file, self.text)
    }
}

pub struct Recording {
    /// Before the bar, whose key it is.
    escape: Escape,
    _locks: Locks,
    strip: Strip,
    border: Vec<(Window, DesktopRect)>,
    film: Film,
    region: DesktopRect,
    layout: Layout,
    folder: String,
    /// What can not change any more.
    refusal: Option<Refusal>,
    /// The disk was nearly full at the last look.
    full: bool,
    looked: u64,
    /// Whether the encoder takes it, as soon as that is known.
    probe: Receiver<Result<bool, Refusal>>,
    hardware: Option<bool>,
    ears: Ears,
    /// What is shown, for this film.
    drawn: Drawn,
    /// The shortcuts that end it.
    ends: Vec<Hotkey>,
    /// What the film gets over the screen.
    over: Arc<Over>,
    /// None where Windows can not leave a window out of the film.
    annotate: Option<Annotate>,
    /// As the user had them, if there is no annotating.
    prefs: AnnotatePrefs,
    /// The question before the marks are given up (SC-REQ-1108).
    leaving: Option<DiscardConfirm>,
    phase: Phase,
}

impl Recording {
    /// Call when the capture screen is gone and the pins are back. `marks` are
    /// those that were on it.
    pub fn open(
        selected: DesktopRect,
        marks: AnnotateSession,
        settings: &Settings,
        ends: Vec<Hotkey>,
    ) -> Result<Self, Notice> {
        let layout = snapshot()?;
        let region = filmed(selected);
        let on = monitor(&layout, selected).ok_or(Notice::RecordFailed)?;
        let mut refusal = refusal(&layout, selected);
        if !can_leave_out() && !bar::fits_beside(&layout, selected, settings.record_shown) {
            refusal = refusal.or(Some(Refusal::NoRoom));
        }
        let film = Film {
            width: region.width() as u32,
            height: region.height() as u32,
            rate: settings.record_rate,
            // Whether it has one is known when it begins.
            sound: true,
        };
        let (found, probe) = channel();
        if refusal.is_none() {
            // It can take half a second.
            let spawned = std::thread::Builder::new().spawn(move || {
                // SAFETY: once for this thread.
                let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
                let _ = found.send(encode::probe(film));
            });
            spawned.map_err(|_| Notice::OutOfMemory)?;
        }
        let mut strip = Strip::new(on, selected)?;
        let locks = Locks::of(strip.window.hwnd());
        let mut edges = Vec::new();
        for r in border(selected, on.dpi) {
            let window = Window::new(CLASS, WS_EX_TOPMOST | WS_EX_TRANSPARENT)?;
            left_out(&window);
            edges.push((window, r));
        }
        let (over, prefs) = (Arc::new(Over::default()), marks.prefs());
        let bar = strip.window.hwnd();
        let annotate = can_leave_out()
            .then(|| Annotate::new(region, on, marks, over.clone(), bar))
            .transpose()?;
        strip.tools = annotate.as_ref().map(|_| room_for_film(on));
        let mut this = Self {
            escape: Escape::new(strip.window.hwnd()),
            _locks: locks,
            strip,
            border: edges,
            film,
            region,
            layout,
            folder: settings.record_folder.clone(),
            refusal,
            full: false,
            looked: 0,
            probe,
            hardware: None,
            ears: Ears::new(settings.switches())?,
            drawn: Drawn {
                keys: settings.record_keys,
                shown: settings.record_shown,
                pointer: settings.record_pointer,
            },
            ends,
            over,
            annotate,
            prefs,
            leaving: None,
            phase: Phase::Ready,
        };
        this.color_border(false)?;
        this.escape.follow(true);
        this.look_at_disk();
        this.show()?;
        Ok(this)
    }

    fn color_border(&self, red: bool) -> Result<(), Notice> {
        // BGRA. Blue as the selection had it.
        let color = if red {
            [58, 62, 232, 255]
        } else {
            [240, 200, 40, 255]
        };
        for (window, r) in &self.border {
            let pixels = color.repeat(r.width() as usize * r.height() as usize);
            show(window, *r, &pixels)?;
        }
        Ok(())
    }

    fn look_at_disk(&mut self) {
        self.looked = now();
        // A folder that is not there is told when it is needed.
        let free = files::free(Path::new(&self.folder));
        self.full = free.is_some_and(|free| free < LEAST_FREE);
    }

    fn why_not(&self) -> Option<Refusal> {
        self.refusal.or(self.full.then_some(Refusal::DiskLow))
    }

    pub fn merge_state(&self, mut state: State) -> State {
        if matches!(self.phase, Phase::Ready) {
            // As a capture screen: nothing is lost, and no action runs.
            state.overlay = true;
            state.overlay_window = Some(self.strip.window.hwnd().0 as u64);
            // They are lost if the program closes, and nothing else is.
            state.unexported_marks = self.annotate.as_ref().is_some_and(Annotate::unexported);
        } else {
            // The same action has to come through, to end it.
            state.recording = true;
        }
        state
    }

    pub fn confirm_hwnd(&self) -> Option<HWND> {
        match &self.phase {
            Phase::Running {
                asking: Some((dialog, _)),
                ..
            } => Some(dialog.hwnd()),
            _ => self.leaving.as_ref().map(DiscardConfirm::hwnd),
        }
    }

    /// The colour and the size, which screenshots have in common with this.
    pub fn prefs(&self) -> AnnotatePrefs {
        self.annotate.as_ref().map_or(self.prefs, Annotate::prefs)
    }

    /// 錄屏 was run again (SC-REQ-1106).
    pub fn again(&mut self) {
        match &mut self.phase {
            Phase::Ready => (),
            Phase::Counting { .. } => self.phase = Phase::Ready,
            Phase::Running { .. } => self.end(Ended::Finished),
        }
    }

    fn end(&mut self, ended: Ended) {
        if let Phase::Running {
            job,
            asking,
            ending,
            ..
        } = &mut self.phase
        {
            if !std::mem::replace(ending, true) {
                asking.take();
                job.order(Order::Finish(ended));
                if let Some(annotate) = &mut self.annotate {
                    annotate.leave();
                }
            }
        }
    }

    /// 標注 (SC-REQ-1120, 1122).
    fn turn_tools(&mut self) {
        if let Some((annotate, strip)) = self.annotate.as_mut().zip(self.strip.rect()) {
            if annotate.is_open() {
                annotate.close();
            } else if let Err(n) = annotate.open(strip) {
                annotate.close();
                crate::report(crate::FromHelper::Notice(n));
            }
        }
    }

    /// 取消 before it records. True if it can go at once.
    fn cancel(&mut self) -> bool {
        let Some(annotate) = &mut self.annotate else {
            return true;
        };
        annotate.finish_text(false);
        if !annotate.unexported() {
            return true;
        }
        let (bar, back) = (self.strip.window.hwnd(), unsafe { GetForegroundWindow() });
        match DiscardConfirm::ask(bar, back, self.strip.monitor.rect, GIVE_UP) {
            Ok(dialog) => self.leaving = Some(dialog),
            Err(n) => crate::report(crate::FromHelper::Notice(n)),
        }
        false
    }

    /// An error ends it as well. A film that was begun is kept in every case.
    pub fn poll(&mut self, tick: bool, colors: &mut [u32; 16]) -> Result<Option<Outcome>, Notice> {
        let (choice, locked) = NOTES.with(|n| (n.choice.take(), n.locked.take()));
        // The lock screen can have other screens. What counts is what is there
        // when the user is back (SC-EDGE-1108).
        if tick && capture::input_desktop() && snapshot().is_ok_and(|now| now != self.layout) {
            if !matches!(self.phase, Phase::Running { .. }) {
                return Err(Notice::RecordDisplayChanged);
            }
            self.end(Ended::Displays);
        }
        if let Ok(found) = self.probe.try_recv() {
            match found {
                Ok(hardware) => self.hardware = Some(hardware),
                Err(why) => self.refusal = Some(why),
            }
        }
        if tick {
            self.ears.peak = self.ears.microphone.peak().max(self.ears.peak * 0.7);
        }
        let hears = matches!(self.phase, Phase::Running { .. }) || self.ears.look();
        let busy = self.confirm_hwnd().is_some();
        if let Some((annotate, strip)) = self.annotate.as_mut().zip(self.strip.rect()) {
            annotate.follow(strip, NOTES.with(|n| n.moved.get()));
        }
        if let Some(annotate) = &mut self.annotate {
            // The film goes on without the last change.
            if let Err(n) = annotate.poll(busy, colors) {
                crate::report(crate::FromHelper::Notice(n));
            }
        }
        match &self.phase {
            Phase::Ready if self.leaving.is_some() => {
                match self.leaving.as_ref().and_then(DiscardConfirm::choice) {
                    Some(Choice::Confirm) => return Ok(Some(Outcome::Over)),
                    Some(Choice::Cancel) => self.leaving = None,
                    None => (),
                }
            }
            Phase::Ready => match choice {
                Some(Button::Sound(source)) => self.ears.turn(source),
                Some(Button::Keys) => {
                    self.drawn.keys = !self.drawn.keys;
                    self.ears.store(|switches| switches.keys = self.drawn.keys);
                }
                Some(Button::Pointer) => {
                    self.drawn.pointer = !self.drawn.pointer;
                    let on = self.drawn.pointer;
                    self.ears.store(|switches| switches.pointer = on);
                }
                Some(Button::Annotate) => self.turn_tools(),
                Some(Button::Cancel) => {
                    if self.cancel() {
                        return Ok(Some(Outcome::Over));
                    }
                }
                Some(Button::Start) if self.why_not().is_none() && hears => {
                    if let Err(n) = self.count() {
                        crate::report(crate::FromHelper::Notice(n));
                    }
                }
                _ if now() - self.looked > 2 * SECOND => self.look_at_disk(),
                _ => (),
            },
            Phase::Counting { .. } => {
                if choice == Some(Button::Cancel) || locked || self.refusal.is_some() || !hears {
                    self.phase = Phase::Ready;
                } else {
                    self.count_down()?;
                }
            }
            Phase::Running { .. } => {
                if let Some(outcome) = self.run(choice, locked)? {
                    return Ok(Some(outcome));
                }
            }
        }
        self.show_input();
        let before = !matches!(self.phase, Phase::Running { .. });
        // A box or a dialog of this program has it for itself (SC-REQ-1109).
        let own = self.leaving.is_some() || self.annotate.as_ref().is_some_and(Annotate::types);
        self.escape.follow(before && !own);
        // The film is worth more than what the bar says. It tries again.
        let _ = self.show();
        Ok(None)
    }

    fn count(&mut self) -> Result<(), Notice> {
        let folder =
            files::prepare(&self.folder).map_err(|reason| Notice::RecordFolder { reason })?;
        let number = Window::new(CLASS, WS_EX_TOPMOST | WS_EX_TRANSPARENT)?;
        left_out(&number);
        self.phase = Phase::Counting {
            until: now() + COUNTDOWN,
            folder,
            number,
            shown: 0,
        };
        self.count_down()
    }

    fn count_down(&mut self) -> Result<(), Notice> {
        let Phase::Counting {
            until,
            folder,
            number,
            shown,
        } = &mut self.phase
        else {
            return Ok(());
        };
        let left = until.saturating_sub(now()).div_ceil(SECOND).max(1);
        if now() < *until || self.hardware.is_none() || self.ears.opening() {
            if left != *shown {
                *shown = left;
                let (size, pixels) = bar::number(left, self.strip.monitor.dpi)?;
                let (x, y) = (
                    self.region.left.midpoint(self.region.right) - size.0 / 2,
                    self.region.top.midpoint(self.region.bottom) - size.1 / 2,
                );
                show(number, sized(x, y, size), &pixels)?;
            }
            return Ok(());
        }
        // It can have failed since the last look, or be there only now.
        if !self.ears.look() {
            self.phase = Phase::Ready;
            return Ok(());
        }
        let ears = self.ears.both().into_iter().filter(|ear| ear.wanted());
        let ears: Vec<_> = ears.cloned().collect();
        let heard = ears.iter().map(Ear::source).collect();
        let plan = job::Plan {
            folder: std::mem::take(folder),
            film: Film {
                sound: !ears.is_empty(),
                ..self.film
            },
            hardware: self.hardware == Some(true),
            ears,
        };
        // The number goes with this, and one frame later it is off the screen.
        self.phase = Phase::Ready;
        self.color_border(true)?;
        unsafe { DwmFlush() }.map_err(|_| Notice::RecordFailed)?;
        let region = self.region;
        // The marks are there before the first picture is (SC-REQ-1126).
        let over = can_leave_out().then(|| self.over.clone());
        let input = Input::new(region, self.strip.monitor, self.ends.clone(), over).ok();
        let over = self.over.clone();
        let screen = move || grab::Monitor::new(region, Layers::new(over, region));
        self.phase = Phase::Running {
            job: Job::start(plan, screen)?,
            asking: None,
            ending: false,
            heard,
            input,
        };
        Ok(())
    }

    fn run(&mut self, choice: Option<Button>, locked: bool) -> Result<Option<Outcome>, Notice> {
        let Phase::Running {
            job,
            asking,
            ending,
            ..
        } = &mut self.phase
        else {
            return Ok(None);
        };
        let view = job.view();
        match view.stage {
            Stage::Nothing => return Ok(Some(Outcome::Over)),
            Stage::Failed(n) => return Err(n),
            Stage::Saved { file, ended } => {
                let text = files::said(&file, ended);
                return Ok(Some(Outcome::Saved(Saved {
                    monitor: self.strip.monitor,
                    region: self.strip.region,
                    file,
                    text,
                })));
            }
            Stage::Saving => {
                asking.take();
                if let Some(annotate) = &mut self.annotate {
                    annotate.leave();
                }
                return Ok(None);
            }
            Stage::Starting | Stage::Running | Stage::Paused => (),
        }
        if *ending {
            return Ok(None);
        }
        let running = view.stage != Stage::Paused;
        if locked && running {
            job.order(Order::Pause);
        }
        if let Some((dialog, resume)) = asking {
            *resume &= !locked;
            let (choice, resume) = (dialog.choice(), *resume);
            if choice.is_none() {
                return Ok(None);
            }
            // Off the screen before the film goes on.
            asking.take();
            if choice == Some(Choice::Confirm) {
                *ending = true;
                job.order(Order::Discard);
            } else if resume {
                let _ = unsafe { DwmFlush() };
                job.order(Order::Resume);
            }
            return Ok(None);
        }
        match choice {
            Some(Button::Pause) if running => job.order(Order::Pause),
            Some(Button::Resume) if !running => job.order(Order::Resume),
            // Silence for as long as it is off (SC-REQ-1117). It is for this film,
            // so the setting stays.
            Some(Button::Sound(source)) => {
                for ear in self.ears.both() {
                    if ear.source() == source {
                        ear.want(!ear.wanted());
                    }
                }
            }
            // As with the sound, for this film.
            Some(Button::Keys) => self.drawn.keys = !self.drawn.keys,
            Some(Button::Pointer) => self.drawn.pointer = !self.drawn.pointer,
            Some(Button::Annotate) => self.turn_tools(),
            Some(Button::Finish) => self.end(Ended::Finished),
            Some(Button::Abandon) => {
                job.order(Order::Pause);
                let (bar, back) = (self.strip.window.hwnd(), unsafe { GetForegroundWindow() });
                match DiscardConfirm::ask(bar, back, self.strip.monitor.rect, DISCARD) {
                    Ok(dialog) => {
                        *asking = Some((dialog, running));
                    }
                    Err(n) => {
                        if running {
                            job.order(Order::Resume);
                        }
                        crate::report(crate::FromHelper::Notice(n));
                    }
                }
            }
            _ => (),
        }
        Ok(None)
    }

    /// Only while it records is anything read or shown (SC-REQ-1134, 1136).
    fn show_input(&self) {
        let Phase::Running {
            job,
            asking,
            ending,
            input: Some(input),
            ..
        } = &self.phase
        else {
            return;
        };
        let off = *ending || asking.is_some() || job.view().stage != Stage::Running;
        // What is done with the marks is not shown (SC-REQ-1135).
        let annotate = self.annotate.as_ref();
        let types = annotate.is_some_and(Annotate::types);
        let marks = annotate.is_some_and(Annotate::is_open);
        let wanted = if off {
            Wanted::default()
        } else {
            Wanted {
                keys: (self.drawn.keys && !types).then_some(self.drawn.shown),
                pointer: self.drawn.pointer && !marks,
                bars: [self.strip.rect(), annotate.and_then(Annotate::rect)],
            }
        };
        input.want(wanted);
    }

    fn show(&mut self) -> Result<(), Notice> {
        let tools = match &self.annotate {
            None => Tools::Never,
            Some(annotate) if annotate.is_open() => Tools::Open,
            Some(_) => Tools::Closed,
        };
        let unmarked = (tools == Tools::Never).then(bar::unmarked);
        let look = match &self.phase {
            Phase::Ready => {
                let size = (self.region.width(), self.region.height());
                let why = self.why_not();
                let note = why.map(Refusal::text).or(self.ears.note()).or(unmarked);
                let sounds = self.ears.switches(|_| true);
                Look::ready(
                    size,
                    &sounds,
                    self.drawn,
                    tools,
                    why.is_none(),
                    note,
                    self.escape.held(),
                )
            }
            Phase::Counting { shown, .. } => {
                Look::counting(*shown, self.ears.microphone.wanted(), self.escape.held())
            }
            Phase::Running {
                job,
                ending,
                heard,
                input,
                ..
            } => {
                let view = job.view();
                if *ending || view.stage == Stage::Saving || view.stage.over() {
                    Look::saving()
                } else {
                    let sounds = self.ears.switches(|source| heard.contains(&source));
                    let ears = self.ears.both().into_iter();
                    let deaf = ears
                        .filter(|ear| heard.contains(&ear.source()))
                        .filter(|ear| matches!(ear.state(), Hearing::Deaf(_)))
                        .map(Ear::source);
                    let note = silent(&deaf.collect::<Vec<_>>());
                    let note = note.or(view.rough.then(bar::rough));
                    let deaf = input.as_ref().is_none_or(Input::deaf);
                    let note = note.or(deaf.then(bar::unseen)).or(unmarked);
                    Look::running(
                        view.film,
                        &sounds,
                        self.drawn,
                        tools,
                        view.stage == Stage::Paused,
                        note,
                    )
                }
            }
        };
        self.strip.show(look)
    }
}

const GIVE_UP: Words = Words {
    title: || tr!("放弃标注", "Discard Annotations").to_owned(),
    body: || {
        tr!(
            "取消录屏会一起放弃已画的标注，确定要取消吗？",
            "Cancel the recording? Your annotations will be discarded too. You can’t undo this."
        )
        .to_owned()
    },
    discard: || tr!("放弃", "Discard").to_owned(),
};

const DISCARD: Words = Words {
    title: || tr!("放弃录屏", "Discard Recording").to_owned(),
    body: || {
        tr!(
            "确定要放弃这次录屏吗？已录的部分会被删除，不能恢复。",
            "Discard this recording? What was recorded will be deleted. You can’t undo this."
        )
        .to_owned()
    },
    discard: || tr!("放弃", "Discard").to_owned(),
};

/// Says where a film is, for a while. It takes no focus.
pub struct Told {
    _strip: Strip,
    file: PathBuf,
    until: u64,
}

impl Told {
    fn new(
        monitor: Monitor,
        region: DesktopRect,
        file: PathBuf,
        text: String,
    ) -> Result<Self, Notice> {
        let mut strip = Strip::new(monitor, region)?;
        strip.show(Look::told(text))?;
        Ok(Self {
            _strip: strip,
            file,
            until: now() + TOLD,
        })
    }

    /// About what is left of recordings that did not end.
    fn left(films: &[PathBuf]) -> Option<Self> {
        let last = films.last()?.clone();
        let work = monitor_work_at_cursor().ok()?;
        let on = monitor(&snapshot().ok()?, work)?;
        let text = left_text(&files::leaf(&last), films.len());
        // In the middle at the bottom, above the taskbar.
        let monitor = Monitor { rect: work, ..on };
        Self::new(monitor, work, last, text).ok()
    }

    /// True once it can go.
    pub fn poll(&mut self) -> bool {
        match NOTES.with(|n| n.choice.take()) {
            Some(Button::Play) => files::play(&self.file),
            Some(Button::Folder) => files::show_in_folder(&self.file),
            Some(_) => (),
            // Not while it is being used.
            None if NOTES.with(|n| n.down.get().is_some() || n.drag.get().is_some()) => {
                return false
            }
            None => return now() > self.until,
        }
        true
    }
}

/// Looks for what a crash or a shutdown has left, once for each helper
/// (SC-EDGE-1109). The disk can be slow, so not on the thread of the windows.
#[derive(Default)]
pub struct Leftovers {
    asked: bool,
    found: Option<Receiver<Vec<PathBuf>>>,
}

impl Leftovers {
    /// With the settings of the first action, for only they name the folder.
    pub fn look(&mut self, folder: &str) {
        if std::mem::replace(&mut self.asked, true) {
            return;
        }
        let (to, found) = channel();
        let folder = folder.to_owned();
        std::thread::spawn(move || {
            let mut films = files::left(&folder);
            films.sort();
            let _ = to.send(films);
        });
        self.found = Some(found);
    }

    /// Only while nothing else is on the screen.
    pub fn poll(&mut self) -> Option<Told> {
        let films = self.found.as_ref()?.try_recv().ok()?;
        self.found = None;
        Told::left(&films)
    }
}

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let at = Point {
        x: l.0 as i16 as i32,
        y: (l.0 >> 16) as i16 as i32,
    };
    NOTES.with(|n| {
        let hit = || n.plan.borrow().as_ref().and_then(|plan| plan.hit(at));
        match m {
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            WM_LBUTTONDOWN => {
                let button = hit();
                n.down.set(button);
                n.drag
                    .set((button.is_none() && n.movable.get()).then_some(at));
                // A release beside the bar has to come here as well.
                unsafe { SetCapture(h) };
            }
            WM_MOUSEMOVE => {
                if let Some(held) = n.drag.get() {
                    let mut to = POINT::default();
                    let flags = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
                    unsafe {
                        if GetCursorPos(&mut to).is_ok() {
                            let to = Point {
                                x: to.x - held.x,
                                y: to.y - held.y,
                            };
                            n.moved.set(Some(to));
                            let _ = SetWindowPos(h, None, to.x, to.y, 0, 0, flags);
                        }
                    }
                }
            }
            WM_LBUTTONUP => {
                let pressed = n.down.take();
                if pressed.is_some() && pressed == hit() {
                    n.choice.set(pressed);
                }
                n.drag.take();
                unsafe {
                    let _ = ReleaseCapture();
                }
            }
            WM_CAPTURECHANGED => {
                n.down.take();
                n.drag.take();
            }
            WM_HOTKEY if escape::pressed(w) => n.choice.set(Some(Button::Cancel)),
            WM_HOTKEY => (),
            WM_WTSSESSION_CHANGE => {
                let gone = [
                    WTS_SESSION_LOCK,
                    WTS_CONSOLE_DISCONNECT,
                    WTS_REMOTE_DISCONNECT,
                ];
                if gone.contains(&(w.0 as u32)) {
                    n.locked.set(true);
                }
            }
            // The buttons say what can be done. This is none of them.
            WM_CLOSE => (),
            // It only wakes the outer loop.
            WM_TIMER => (),
            _ => return unsafe { crate::session_message(h, m, w, l) },
        }
        LRESULT(0)
    })
}
