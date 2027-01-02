//! 錄屏: the region becomes a film. The screen stays live and the program the
//! user works in keeps the focus, so the border and the bar are windows of
//! their own, which the film leaves out. It sends no input and hooks nothing.
mod annotate;
mod bar;
mod controls;
pub(crate) mod encode;
mod files;
mod gif;
mod grab;
mod hear;
mod input;
mod job;
mod mouse;
mod over;
#[cfg(test)]
mod tests;
mod told;

pub use told::{Leftovers, Next, Saved, Told};

use crate::{
    annotate_win::discard_confirm::{DiscardConfirm, Words},
    ask::Part,
    capture,
    escape::{self, Escape},
    overlay::{
        snapshot,
        toolbar::{self, Texts},
    },
    pin_window::{Class, Window},
    scroll::{
        bar::{border, monitor, sized},
        can_leave_out, show,
    },
};
use annotate::Annotate;
use controls::{
    fits_beside, Button, Choice as Listed, Common, Drawn, Face, GifPanel, Loud, Panel, Plan,
    SoundPanel, Switch, Tools, LISTED,
};
use encode::Film;
use ft_common::{summon::Hotkey, tr};
use ft_screenshot::glass::Icon;
use ft_shot_core::{
    annotate::{AnnotatePrefs, AnnotateSession},
    notice::Notice,
    record::{
        filmed, level, refusal, silent, Choices, Deaf, Ended, Format, Quiet, Refusal, Shown,
        Sounds, Source, Switches, Volume, COUNTDOWN, LEAST_FREE, SECOND,
    },
    region::{DesktopRect, Layout, Monitor, Point},
    settings::Settings,
    watch::Choice,
    wire::{Kind, ProgramName, State, Taken},
};
use hear::{Ear, Found, Microphones, State as Hearing};
use input::{Input, Wanted};
use job::{now, Job, Order, Stage};
use mouse::{point, Heard, On};
use over::{Layers, Over};
use std::{
    cell::Cell,
    path::{Path, PathBuf},
    sync::{
        mpsc::{channel, Receiver},
        Arc,
    },
};
use windows::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        Graphics::Dwm::DwmFlush,
        System::{
            Com::{CoInitializeEx, COINIT_MULTITHREADED},
            RemoteDesktop::{
                WTSRegisterSessionNotification, WTSUnRegisterSessionNotification,
                NOTIFY_FOR_THIS_SESSION,
            },
        },
        UI::WindowsAndMessaging::*,
    },
};

const CLASS: PCWSTR = w!("FinalTools.Screenshot.Record");
const TIMER: usize = 1;
/// Between two looks at the recording, in milliseconds. The levels follow the
/// sound within 200 (SC-REQ-1140).
const EVERY: u32 = 50;
/// What is left of a level after each of these, so that a short one is seen.
const FALL: f32 = 0.7;
/// How long each note is there, where there is room for only one.
const NOTE: u64 = 4 * SECOND;

/// What the window procedure of the bar leaves for it, besides the mouse.
#[derive(Default)]
struct Notes {
    /// Esc, while it is wanted.
    escape: Cell<bool>,
    /// Windows was locked, or the session went elsewhere.
    locked: Cell<bool>,
}

thread_local! {
    static NOTES: Notes = Notes::default();
}

/// What the mouse did on the bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Press(Button),
    /// It is held, and follows the pointer.
    Slide(Button, Point),
    Release,
    Click(Button),
    Lost,
    Wheel(i32),
}

/// The bar that is on the screen, with all that is beside it. There is one at a
/// time.
struct Strip {
    window: Window,
    monitor: Monitor,
    region: DesktopRect,
    /// It is not in the film, so the user can put it anywhere.
    free: bool,
    /// Where the user has put its upper right corner.
    anchor: Option<Point>,
    face: Option<Face>,
    plan: Option<Plan>,
    /// Without the levels, which change more often than all else.
    pixels: Vec<u8>,
    levels: [u8; 2],
    texts: Texts,
    hover: Option<Button>,
    pressed: Option<Button>,
    /// Where on the bar it is being dragged.
    held: Option<Point>,
    /// The picture is not that of what is known now.
    stale: bool,
}

impl Strip {
    fn new(monitor: Monitor, region: DesktopRect) -> Result<Self, Notice> {
        static REGISTERED: Class = Class::new();
        REGISTERED.register(CLASS, Some(proc))?;
        let window = Window::new(CLASS, WS_EX_TOPMOST)?;
        mouse::forget();
        NOTES.with(|n| {
            n.escape.take();
            n.locked.take();
        });
        let free = can_leave_out() && left_out(&window);
        if unsafe { SetTimer(Some(window.hwnd()), TIMER, EVERY, None) } == 0 {
            return Err(Notice::OutOfMemory);
        }
        Ok(Self {
            window,
            monitor,
            region,
            free,
            anchor: None,
            face: None,
            plan: None,
            pixels: Vec::new(),
            levels: [0; 2],
            texts: Texts::new(),
            hover: None,
            pressed: None,
            held: None,
            stale: true,
        })
    }

    fn plan_of(&self, face: &Face) -> Plan {
        let hover = self.hover.filter(|_| self.held.is_none());
        let (monitor, region) = (self.monitor, self.region);
        Plan::of(face, monitor, region, self.anchor, self.free, hover)
    }

    fn show(&mut self, face: Face, levels: [u8; 2]) -> Result<(), Notice> {
        let plan = match &self.plan {
            Some(_) if self.shows(&face) && self.levels == levels => return Ok(()),
            Some(plan) if self.shows(&face) => {
                return Self::light(&self.window, plan, &self.pixels, levels)
                    .map(|()| self.levels = levels)
            }
            _ => self.plan_of(&face),
        };
        // Until the new one is on the screen, a click is on the old one.
        self.stale = true;
        let pixels = plan.paint(&mut self.texts, self.hover, self.pressed)?;
        Self::light(&self.window, &plan, &pixels, levels)?;
        (self.face, self.plan, self.pixels) = (Some(face), Some(plan), pixels);
        (self.levels, self.stale) = (levels, false);
        Ok(())
    }

    /// It is on the screen like this, but for the levels.
    fn shows(&self, face: &Face) -> bool {
        !self.stale && self.face.as_ref() == Some(face)
    }

    fn light(window: &Window, plan: &Plan, pixels: &[u8], levels: [u8; 2]) -> Result<(), Notice> {
        let mut pixels = pixels.to_vec();
        plan.light(&mut pixels, levels)?;
        show(window, plan.area(), &pixels)
    }

    /// The panel has room beside the bar, and what is in the film stays outside
    /// the region (SC-REQ-1111).
    fn has_room(&self, face: &Face) -> bool {
        self.shows(face) || {
            let plan = self.plan_of(face);
            !plan.cramped && (self.free || !plan.inside)
        }
    }

    /// Where it, its panel and its notes are.
    fn plates(&self) -> [Option<DesktopRect>; 3] {
        let plan = self.plan.as_ref();
        let of = |r: fn(&Plan) -> Option<DesktopRect>| plan.and_then(r);
        [of(|p| Some(p.bar)), of(|p| p.panel), of(|p| p.notes)]
    }

    fn set_hover(&mut self, button: Option<Button>) {
        self.stale |= std::mem::replace(&mut self.hover, button) != button;
    }

    fn set_pressed(&mut self, button: Option<Button>) {
        self.stale |= std::mem::replace(&mut self.pressed, button) != button;
    }

    fn hear(&mut self, heard: Heard) -> Vec<Act> {
        let Some(plan) = &self.plan else {
            return Vec::new();
        };
        match heard {
            Heard::Down(at, _) => {
                let button = plan.hit(at);
                let corner = (plan.bar.right, plan.bar.top);
                self.set_pressed(button);
                match button {
                    Some(button) if button.slides() => {
                        vec![Act::Press(button), Act::Slide(button, at)]
                    }
                    Some(button) => vec![Act::Press(button)],
                    None => {
                        let held = Point {
                            x: at.x - corner.0,
                            y: at.y - corner.1,
                        };
                        self.held = self.free.then_some(held);
                        Vec::new()
                    }
                }
            }
            Heard::Move(at, _) => {
                if let Some(held) = self.held {
                    let (size, screen) = (plan.bar, self.monitor.rect);
                    let (right, top) = (at.x - held.x, at.y - held.y);
                    // All of it stays on the screen.
                    self.anchor = Some(Point {
                        x: right.min(screen.right).max(screen.left + size.width()),
                        y: top.min(screen.bottom - size.height()).max(screen.top),
                    });
                    self.stale = true;
                    return Vec::new();
                }
                if let Some(button) = self.pressed.filter(|button| button.slides()) {
                    return vec![Act::Slide(button, at)];
                }
                let slot = plan.slot(at).copied();
                point(match slot {
                    Some(slot) if slot.enabled => IDC_HAND,
                    None if self.free => IDC_SIZEALL,
                    _ => IDC_ARROW,
                });
                self.set_hover(slot.map(|slot| slot.button));
                Vec::new()
            }
            Heard::Up(at, shift) => {
                let hit = plan.hit(at);
                let pressed = self.pressed;
                // It can be further than the last move.
                let mut acts = if self.held.is_some() || pressed.is_some_and(Button::slides) {
                    self.hear(Heard::Move(at, shift))
                } else {
                    Vec::new()
                };
                self.held = None;
                self.set_pressed(None);
                let click = pressed.filter(|button| !button.slides() && hit == Some(*button));
                acts.push(Act::Release);
                acts.extend(click.map(Act::Click));
                acts
            }
            Heard::Lost => {
                self.held = None;
                self.set_pressed(None);
                vec![Act::Lost]
            }
            Heard::Left => {
                self.set_hover(None);
                Vec::new()
            }
            Heard::Wheel(delta) => vec![Act::Wheel(delta)],
            Heard::Right => Vec::new(),
        }
    }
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
        asking: Option<Asking>,
        /// It was told to end.
        ending: bool,
        /// The sources in its sound track. The others can not be added.
        heard: Vec<Source>,
        /// None if there is no memory for it. The film is there all the same.
        input: Option<Input>,
    },
}

/// The question before what was recorded is deleted.
struct Asking {
    dialog: DiscardConfirm,
    /// It goes on when the question is taken back.
    resume: bool,
    /// It is recorded once more then (SC-REQ-1143).
    again: bool,
}

/// The sources of the sound, and what the user wants of them. It keeps what is
/// stored of the other switches as well.
struct Ears {
    system: Ear,
    microphone: Ear,
    /// As the settings have it. Only a click changes them, and a microphone
    /// that can not be used does not.
    stored: Switches,
    /// What the sound panel keeps.
    sounds: Sounds,
    /// Which microphones there are, as far as is known.
    microphones: Microphones,
    /// The user turned the microphone on, and it is not known yet whether it can.
    asked: bool,
    /// Why the microphone is off.
    deaf: Option<Deaf>,
    /// How loud each is in the film.
    peaks: [f32; 2],
    quiet: Quiet,
    /// Which device of the microphone that is about.
    opened: u32,
    /// The microphone is on, and nothing was heard of it (SC-REQ-1141).
    unheard: bool,
}

impl Ears {
    fn new(stored: Switches, sounds: Sounds, format: Format) -> Result<Self, Notice> {
        let heard = format == Format::Mp4;
        let chosen = sounds.microphone.as_ref().map(|one| one.id.clone());
        let ear = |source, on, device| {
            let volume = sounds.volume(source);
            Ear::new(source, on, device, volume).map_err(|_| Notice::OutOfMemory)
        };
        Ok(Self {
            system: ear(Source::System, heard && stored.system, None)?,
            microphone: ear(Source::Microphone, heard && stored.microphone, chosen)?,
            stored,
            sounds,
            microphones: Microphones::new().map_err(|_| Notice::OutOfMemory)?,
            asked: false,
            deaf: None,
            peaks: [0.; 2],
            quiet: Quiet::default(),
            opened: 0,
            unheard: false,
        })
    }

    fn both(&self) -> [&Ear; 2] {
        [&self.system, &self.microphone]
    }

    fn of(&self, source: Source) -> &Ear {
        match source {
            Source::System => &self.system,
            Source::Microphone => &self.microphone,
        }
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
        let on = self.flip(source);
        match source {
            Source::System => self.store(|switches| switches.system = on),
            Source::Microphone => {
                (self.asked, self.deaf) = (on, None);
                if !on {
                    self.store(|switches| switches.microphone = false);
                }
            }
        }
    }

    /// Only for now. True if it is on.
    fn flip(&mut self, source: Source) -> bool {
        let ear = self.of(source);
        let on = !ear.wanted();
        ear.want(on);
        if source == Source::Microphone {
            self.listen_anew();
        }
        on
    }

    /// As the settings have them, but a GIF hears nothing (SC-REQ-1145).
    fn follow(&mut self, format: Format) {
        let heard = format == Format::Mp4;
        self.system.want(heard && self.stored.system);
        self.microphone.want(heard && self.stored.microphone);
        (self.asked, self.deaf) = (false, None);
        self.listen_anew();
    }

    fn listen_anew(&mut self) {
        self.microphone.peaks();
        self.peaks[1] = 0.;
        (self.quiet, self.unheard) = (Quiet::default(), false);
    }

    /// The microphone with this place in what [`Microphones`] found, or the
    /// default of Windows (SC-REQ-1138).
    fn choose(&mut self, which: Option<usize>, found: &Found) {
        let one = which.map(|n| found.all.get(n).cloned());
        // It can be gone since the list was drawn.
        if one == Some(None) {
            return;
        }
        let one = one.flatten();
        self.microphone
            .choose(one.as_ref().map(|one| one.id.clone()));
        self.sounds.microphone = one;
        // Why the other one could not be used says nothing of this one.
        self.deaf = None;
        self.listen_anew();
    }

    fn set_volume(&mut self, source: Source, to: Volume) {
        self.of(source).set_volume(to);
        self.sounds.set_volume(source, to);
    }

    /// With each tick, how loud it was since the last one.
    fn measure(&mut self) {
        let system = self.system.peaks();
        let microphone = self.microphone.peaks();
        if std::mem::replace(&mut self.opened, microphone.opened) != microphone.opened {
            self.quiet = Quiet::default();
            // That was the level of another device.
            self.peaks[1] = 0.;
        }
        for (kept, new) in self.peaks.iter_mut().zip([system.film, microphone.film]) {
            *kept = new.max(*kept * FALL);
        }
        let hears = self.microphone.state() == Hearing::Hears;
        self.unheard = self.quiet.look(now(), hears.then_some(microphone.raw));
    }

    fn levels(&self) -> [u8; 2] {
        let [system, microphone] = self.peaks.map(level);
        let on = |ear: &Ear, level| if ear.wanted() { level } else { 0 };
        [on(&self.system, system), on(&self.microphone, microphone)]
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

    /// What is wrong before it records.
    fn wrong(&self) -> Option<&'static str> {
        if let Some(why) = self.deaf {
            return Some(Source::Microphone.why(why));
        }
        match self.system.state() {
            Hearing::Deaf(why) => Some(Source::System.why(why)),
            _ => None,
        }
    }

    /// What there is to say of a microphone that is on.
    fn said(&self) -> impl Iterator<Item = &'static str> {
        let on = self.microphone.wanted();
        let instead = self.microphone.instead().then(bar::instead);
        let unheard = (on && self.unheard).then(bar::unheard);
        instead.into_iter().chain(unheard)
    }

    /// `enabled` is whether it can be turned and adjusted.
    fn switch(&self, source: Source, enabled: bool) -> Switch {
        Switch {
            on: self.of(source).wanted() && enabled,
            enabled,
        }
    }

    /// The list in the panel, from this page on, and how many pages there are.
    fn list(&self, found: &Found, page: usize, enabled: bool) -> (Vec<Listed>, usize) {
        let chosen = self.sounds.microphone.as_ref();
        let button = |which| enabled.then_some(Button::Microphone(which));
        let mut all = vec![Listed {
            button: button(None),
            name: tr!("跟随 Windows 默认", "Windows Default").to_owned(),
            detail: found.default.clone().unwrap_or_default(),
            chosen: chosen.is_none(),
        }];
        all.extend(found.all.iter().enumerate().map(|(n, one)| Listed {
            button: button(Some(n)),
            name: one.name.clone(),
            detail: String::new(),
            chosen: chosen.is_some_and(|chosen| chosen.id == one.id),
        }));
        // It stays chosen, and comes back when it does (SC-EDGE-1117).
        if let Some(gone) = chosen.filter(|_| all.iter().all(|one| !one.chosen)) {
            all.push(Listed {
                button: None,
                name: gone.name.clone(),
                detail: tr!("没有接上", "Not connected").to_owned(),
                chosen: true,
            });
        }
        if all.len() <= LISTED {
            return (all, 1);
        }
        let pages = all.len().div_ceil(LISTED - 1);
        let from = (page % pages) * (LISTED - 1);
        let mut some: Vec<_> = all.into_iter().skip(from).take(LISTED - 1).collect();
        some.push(Listed {
            button: Some(Button::Next),
            name: tr!("其他麦克风…", "Other Microphones…").to_owned(),
            detail: String::new(),
            chosen: false,
        });
        (some, pages)
    }
}

/// The panel that is open. There is one at most (SC-REQ-1137).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Open {
    Sounds,
    Keys,
    Style,
    Gif,
}

/// What comes of a recording.
pub enum Outcome {
    /// Nothing to tell.
    Over,
    Saved(Box<Saved>),
}

/// What it takes to record a region.
pub struct Start {
    pub region: DesktopRect,
    /// Those that are on it already.
    pub marks: AnnotateSession,
    pub settings: Settings,
    /// The shortcuts that end it.
    pub ends: Vec<Hotkey>,
    /// Was in use when its part of the screen was chosen.
    pub program: Option<ProgramName>,
}

/// Before the process ends. There is a recording or a GIF, never both.
pub fn leave() {
    job::leave();
    gif::leave();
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
    settings: Settings,
    /// What can not change any more.
    refusal: Option<Refusal>,
    /// The bar with all it has to say is beside the region, where that is needed.
    /// More of the keys takes a line more.
    fits: bool,
    /// The disk was nearly full at the last look.
    full: bool,
    looked: u64,
    /// Whether the encoder takes it, as soon as that is known.
    probe: Receiver<Result<bool, Refusal>>,
    hardware: Option<bool>,
    ears: Ears,
    /// What is shown, for this film.
    drawn: Drawn,
    /// The format, and what a GIF is like.
    choices: Choices,
    /// What was recorded is given up for another try, which has the switches of
    /// the last one. Until that begins.
    retaken: bool,
    ends: Vec<Hotkey>,
    program: Option<ProgramName>,
    /// What the film gets over the screen.
    over: Arc<Over>,
    /// None where Windows can not leave a window out of the film.
    annotate: Option<Annotate>,
    /// As the user had them, if there is no annotating.
    prefs: AnnotatePrefs,
    panel: Option<Open>,
    /// The microphones in it when it was drawn.
    listed: Found,
    /// The one in the list that was pressed, for another one can take its place
    /// before the button is up.
    aimed: Option<Option<String>>,
    /// Which part of the list of microphones is shown.
    page: usize,
    /// The panel was asked for, and there is no room for it (SC-REQ-1111).
    cramped: bool,
    /// What the host is to store of the sound panel.
    settled: Sounds,
    /// The question before the marks are given up (SC-REQ-1108).
    leaving: Option<DiscardConfirm>,
    phase: Phase,
}

impl Recording {
    /// Call when the capture screen is gone and the pins are back. `sounds` is
    /// what the sound panel has kept, and `choices` what else was chosen.
    pub fn open(start: Start, sounds: Sounds, choices: Choices) -> Result<Self, Notice> {
        Self::on(snapshot()?, start, sounds, choices)
    }

    fn on(layout: Layout, start: Start, sounds: Sounds, choices: Choices) -> Result<Self, Notice> {
        let Start {
            region: selected,
            marks,
            settings,
            ends,
            program,
        } = start;
        let region = filmed(selected);
        let on = monitor(&layout, selected).ok_or(Notice::RecordFailed)?;
        let refusal = refusal(&layout, selected);
        let fits = can_leave_out() || fits_beside(&layout, selected, settings.record_shown);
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
        let strip = Strip::new(on, selected)?;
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
        let mut this = Self {
            escape: Escape::new(strip.window.hwnd()),
            _locks: locks,
            strip,
            border: edges,
            film,
            region,
            layout,
            refusal,
            fits,
            full: false,
            looked: 0,
            probe,
            hardware: None,
            ears: Ears::new(settings.switches(), sounds.clone(), choices.format)?,
            drawn: drawn(settings.switches()),
            settings,
            choices,
            retaken: false,
            ends,
            program,
            over,
            annotate,
            prefs,
            panel: None,
            listed: Found::default(),
            aimed: None,
            page: 0,
            cramped: false,
            settled: sounds,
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
        let free = files::free(Path::new(&self.settings.record_folder));
        self.full = free.is_some_and(|free| free < LEAST_FREE);
    }

    fn why_not(&self) -> Option<Refusal> {
        let room = (!self.fits).then_some(Refusal::NoRoom);
        let full = self.full.then_some(Refusal::DiskLow);
        self.refusal.or(room).or(full)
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
                asking: Some(asking),
                ..
            } => Some(asking.dialog.hwnd()),
            _ => self.leaving.as_ref().map(DiscardConfirm::hwnd),
        }
    }

    /// The colour and the size, which screenshots have in common with this.
    pub fn prefs(&self) -> AnnotatePrefs {
        self.annotate.as_ref().map_or(self.prefs, Annotate::prefs)
    }

    /// What the sound panel keeps, but not while something on it is held.
    pub fn sounds(&self) -> &Sounds {
        &self.settled
    }

    pub fn choices(&self) -> Choices {
        self.choices
    }

    /// 錄屏 was run again (SC-REQ-1106).
    pub fn again(&mut self) {
        match &mut self.phase {
            Phase::Ready => (),
            Phase::Counting { .. } => self.back(),
            Phase::Running { .. } => self.end(Ended::Finished),
        }
    }

    /// From the countdown to 準備中. What was chosen for a film that was given up
    /// went with it.
    fn back(&mut self) {
        self.phase = Phase::Ready;
        self.drawn = drawn(self.ears.stored);
        if std::mem::take(&mut self.retaken) {
            self.ears.follow(self.choices.format);
        }
    }

    /// Which keys are shown (SC-REQ-1154).
    fn show_keys(&mut self, shown: Shown) {
        let region = self.strip.region;
        let fits = self.strip.free || fits_beside(&self.layout, region, shown);
        if self.fits && !fits {
            // What it then has to say would be in the film (SC-REQ-1111).
            self.cramped = true;
            return;
        }
        self.fits = fits;
        self.drawn.shown = shown;
    }

    fn choose(&mut self, format: Format) {
        if std::mem::replace(&mut self.choices.format, format) != format {
            self.ears.follow(format);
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
        if let Some(annotate) = &mut self.annotate {
            if annotate.is_open() {
                annotate.close();
            } else if let Err(n) = annotate.open() {
                annotate.close();
                crate::report(crate::FromHelper::Notice(n));
            }
        }
    }

    fn turn_panel(&mut self, which: Open) {
        self.panel = (self.panel != Some(which)).then_some(which);
        if self.panel == Some(Open::Sounds) {
            // The page with the one that is chosen.
            let (found, enabled) = (self.ears.microphones.found(), true);
            let pages = self.ears.list(&found, 0, enabled).1;
            let chosen = |page: &usize| {
                let list = self.ears.list(&found, *page, enabled).0;
                list.iter().any(|one| one.chosen)
            };
            self.page = (0..pages).find(chosen).unwrap_or(0);
        }
    }

    /// Whether this source is in the film, or can still be.
    fn can_hear(&self, source: Source) -> bool {
        match &self.phase {
            Phase::Running { heard, .. } => heard.contains(&source),
            _ => self.choices.format == Format::Mp4,
        }
    }

    /// What the mouse did, in the order it did it. The last click on a button
    /// that is for the recording as a whole.
    fn follow_mouse(&mut self, colors: [u32; 16]) -> Option<Button> {
        let mut choice = None;
        for (on, heard) in mouse::take() {
            let busy = self.confirm_hwnd().is_some();
            let mut result = Ok(());
            if on == On::Region {
                let Some(annotate) = &mut self.annotate else {
                    continue;
                };
                if !annotate.held_up(busy, heard) {
                    if matches!(heard, Heard::Down(..)) {
                        self.panel = None;
                    }
                    result = annotate.hear(heard);
                }
            } else {
                for act in self.strip.hear(heard) {
                    match self.act(act, busy, colors) {
                        Ok(clicked) => choice = clicked.or(choice),
                        Err(n) => result = Err(n),
                    }
                }
            }
            // The film goes on without the last change.
            if let Err(n) = result {
                crate::report(crate::FromHelper::Notice(n));
            }
        }
        choice
    }

    /// A click that is none of the marks, the panels or the sound is given back.
    fn act(&mut self, act: Act, busy: bool, colors: [u32; 16]) -> Result<Option<Button>, Notice> {
        let annotate = self.annotate.as_mut();
        match act {
            Act::Release | Act::Lost => {
                if self.settled != self.ears.sounds {
                    self.settled = self.ears.sounds.clone();
                }
                match annotate {
                    Some(annotate) if act == Act::Release => annotate.release(),
                    Some(annotate) => {
                        if !annotate.held_up(busy, Heard::Lost) {
                            annotate.hear(Heard::Lost)?;
                        }
                    }
                    None => (),
                }
            }
            _ if busy => (),
            Act::Press(button) => {
                self.cramped = false;
                if let Button::Microphone(which) = button {
                    let id = self.listed.at(which).ok();
                    self.aimed = id.map(|id| id.map(str::to_owned));
                }
                match (button, annotate) {
                    (Button::Mark(button), Some(annotate)) => annotate.press(button.styles()),
                    (Button::Style, Some(annotate)) => annotate.press(true),
                    _ => (),
                }
            }
            Act::Slide(button, at) => {
                let Some(plan) = &self.strip.plan else {
                    return Ok(None);
                };
                match (button, annotate) {
                    (Button::Volume(source), _) => {
                        if let Some(field) = plan.field(button) {
                            let (part, _) = toolbar::place_in(field, at);
                            self.ears.set_volume(source, Volume::at(part));
                        }
                    }
                    (Button::Mark(button), Some(annotate)) => annotate.slide(button, at, plan),
                    _ => (),
                }
            }
            Act::Wheel(delta) => {
                let heard = Heard::Wheel(delta);
                if let Some(annotate) = annotate {
                    if !annotate.held_up(busy, heard) {
                        annotate.hear(heard)?;
                    }
                }
            }
            Act::Click(button) => match button {
                Button::Mark(button) => {
                    if let Some(annotate) = annotate {
                        annotate.act(button, colors)?;
                    }
                }
                Button::Style => self.turn_panel(Open::Style),
                Button::Sounds => self.turn_panel(Open::Sounds),
                Button::KeysPanel => self.turn_panel(Open::Keys),
                Button::Next => self.page += 1,
                Button::Mp4 | Button::Gif | Button::GifSize(_) | Button::GifRate(_)
                    if !matches!(self.phase, Phase::Ready) => {}
                Button::Mp4 => {
                    self.choose(Format::Mp4);
                    self.panel = self.panel.filter(|open| *open != Open::Gif);
                }
                Button::Gif => {
                    self.choose(Format::Gif);
                    self.turn_panel(Open::Gif);
                }
                Button::GifSize(size) => self.choices.size = size,
                Button::GifRate(rate) => self.choices.rate = rate,
                Button::Microphone(which) => {
                    let aimed = self.aimed.take();
                    let now = self.listed.at(which).ok();
                    if now.is_some() && now == aimed.as_ref().map(Option::as_deref) {
                        self.ears.choose(which, &self.listed);
                        self.settled = self.ears.sounds.clone();
                    }
                }
                _ => return Ok(Some(button)),
            },
        }
        Ok(None)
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
        let locked = NOTES.with(|n| n.locked.take());
        let escape = NOTES.with(|n| n.escape.take());
        let mut choice = self.follow_mouse(*colors);
        if escape && self.confirm_hwnd().is_none() {
            choice = Some(Button::Cancel);
        }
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
            self.ears.measure();
        }
        let hears = matches!(self.phase, Phase::Running { .. }) || self.ears.look();
        if let Some(annotate) = &mut self.annotate {
            // The film goes on without the last change.
            if let Err(n) = annotate.poll(colors) {
                crate::report(crate::FromHelper::Notice(n));
            }
        }
        if !matches!(self.phase, Phase::Running { .. }) && self.leaving.is_none() {
            choice = choice.filter(|button| !self.turn(*button));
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
                    self.back();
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

    /// A click on a switch before it records. False if it is none.
    fn turn(&mut self, button: Button) -> bool {
        match button {
            Button::Sound(source) => self.ears.turn(source),
            Button::Keys => self.drawn.keys = !self.drawn.keys,
            Button::Shown(shown) => self.show_keys(shown),
            Button::Pointer => self.drawn.pointer = !self.drawn.pointer,
            Button::Annotate => self.turn_tools(),
            _ => return false,
        }
        // From the countdown on it is for this film (SC-REQ-1104).
        if matches!(self.phase, Phase::Ready) {
            let Drawn {
                keys,
                shown,
                pointer,
            } = self.drawn;
            self.ears.store(|switches| {
                (switches.keys, switches.shown, switches.pointer) = (keys, shown, pointer);
            });
        }
        true
    }

    fn count(&mut self) -> Result<(), Notice> {
        let folder = files::prepare(&self.settings.record_folder)
            .map_err(|reason| Notice::RecordFolder { reason })?;
        let number = Window::new(CLASS, WS_EX_TOPMOST | WS_EX_TRANSPARENT)?;
        left_out(&number);
        self.panel = self.panel.filter(|open| *open != Open::Gif);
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
            self.back();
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
            taken: Taken {
                kind: Kind::Film,
                program: self.program.clone(),
            },
            tell: Box::new(crate::report),
        };
        // The number goes with this, and one frame later it is off the screen.
        self.phase = Phase::Ready;
        self.retaken = false;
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
            Stage::Nothing if self.retaken => {
                self.once_more()?;
                return Ok(None);
            }
            Stage::Nothing => return Ok(Some(Outcome::Over)),
            Stage::Failed(n) => return Err(n),
            Stage::Saved { file, state, ended } => {
                let saved = self.saved(file, state, view.film, ended);
                return Ok(Some(Outcome::Saved(Box::new(saved))));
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
        if let Some(asked) = asking {
            asked.resume &= !locked;
            let (choice, resume, again) = (asked.dialog.choice(), asked.resume, asked.again);
            if choice.is_none() {
                return Ok(None);
            }
            // Off the screen before the film goes on.
            asking.take();
            if choice == Some(Choice::Confirm) {
                *ending = true;
                self.retaken = again;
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
                self.ears.flip(source);
            }
            // As with the sound, for this film.
            Some(Button::Keys) => self.drawn.keys = !self.drawn.keys,
            Some(Button::Shown(shown)) => self.show_keys(shown),
            Some(Button::Pointer) => self.drawn.pointer = !self.drawn.pointer,
            Some(Button::Annotate) => self.turn_tools(),
            Some(Button::Finish) => self.end(Ended::Finished),
            Some(button @ (Button::Abandon | Button::Again)) => {
                let again = button == Button::Again;
                let words = if again { RETAKE } else { DISCARD };
                job.order(Order::Pause);
                let (bar, back) = (self.strip.window.hwnd(), unsafe { GetForegroundWindow() });
                match DiscardConfirm::ask(bar, back, self.strip.monitor.rect, words) {
                    Ok(dialog) => {
                        *asking = Some(Asking {
                            dialog,
                            resume: running,
                            again,
                        });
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

    /// The countdown begins anew, with all there is (SC-REQ-1143).
    fn once_more(&mut self) -> Result<(), Notice> {
        self.phase = Phase::Ready;
        self.color_border(false)?;
        self.look_at_disk();
        // Windows can have been locked meanwhile, and why it can not begin is
        // said on the bar.
        if self.why_not().is_some() || !capture::input_desktop() {
            self.back();
        } else if let Err(n) = self.count() {
            self.back();
            crate::report(crate::FromHelper::Notice(n));
        }
        Ok(())
    }

    /// A film that is there, with what it takes to record the same again.
    fn saved(
        &mut self,
        file: PathBuf,
        state: Option<files::State>,
        length: u64,
        ended: Ended,
    ) -> Saved {
        self.prefs = self.prefs();
        let marks = self.annotate.take().map(Annotate::into_marks);
        let mut settings = self.settings.clone();
        settings.set_switches(self.ears.stored);
        Saved {
            monitor: self.strip.monitor,
            region: self.strip.region,
            film: gif::Film {
                file,
                state,
                length,
                size: (self.film.width, self.film.height),
                taken: Taken {
                    kind: Kind::Film,
                    program: self.program.clone(),
                },
            },
            ended,
            choices: self.choices,
            again: (
                self.layout.clone(),
                Start {
                    region: self.strip.region,
                    marks: marks.unwrap_or_else(|| AnnotateSession::new(self.prefs)),
                    settings,
                    ends: self.ends.clone(),
                    program: self.program.clone(),
                },
            ),
        }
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
                bars: self.strip.plates(),
            }
        };
        input.want(wanted);
    }

    fn show(&mut self) -> Result<(), Notice> {
        let style = self.annotate.as_ref().and_then(Annotate::style);
        if style.is_none() && self.panel == Some(Open::Style) {
            self.panel = None;
        }
        let found = self.ears.microphones.found();
        let listed = std::mem::replace(&mut self.listed, found);
        let mut face = self.face();
        if face.panel.is_some() && !self.strip.has_room(&face) {
            (self.panel, self.cramped) = (None, true);
            face = self.face();
        }
        let levels = self.ears.levels();
        let shown = self.strip.show(face, levels);
        if shown.is_err() {
            // A click is still on what was shown before.
            self.listed = listed;
        }
        shown
    }

    fn panel(&self) -> Option<Panel> {
        match self.panel? {
            Open::Style => {
                let style = self.annotate.as_ref().and_then(Annotate::style);
                style.map(Panel::Style)
            }
            Open::Keys => Some(Panel::Keys(self.drawn)),
            Open::Gif => Some(Panel::Gif(GifPanel {
                choices: self.choices,
                film: (self.film.width, self.film.height),
                make: false,
            })),
            Open::Sounds => {
                let loud = |source| Loud {
                    switch: self.ears.switch(source, self.can_hear(source)),
                    volume: self.ears.sounds.volume(source),
                };
                let enabled = self.can_hear(Source::Microphone);
                Some(Panel::Sounds(SoundPanel {
                    system: loud(Source::System),
                    microphone: loud(Source::Microphone),
                    list: self.ears.list(&self.listed, self.page, enabled).0,
                }))
            }
        }
    }

    fn face(&self) -> Face {
        let tools = match &self.annotate {
            None => Tools::Never,
            Some(annotate) => annotate.shown().map_or(Tools::Closed, Tools::Open),
        };
        let switch = |source| self.ears.switch(source, self.can_hear(source));
        let common = Common {
            system: switch(Source::System),
            microphone: switch(Source::Microphone),
            drawn: self.drawn,
            tools,
            format: self.choices.format,
        };
        let escape = self.escape.held();
        let mut notes = Vec::new();
        let mut face = match &self.phase {
            Phase::Ready => {
                let size = (self.region.width(), self.region.height());
                let why = self.why_not();
                notes.extend(why.map(Refusal::text));
                notes.extend((common.format == Format::Gif).then(bar::soundless));
                notes.extend(self.ears.wrong());
                Face::ready(size, &common, why.is_none(), escape)
            }
            Phase::Counting { shown, .. } => {
                notes.extend(self.ears.wrong());
                Face::counting(*shown, &common, escape)
            }
            Phase::Running {
                job,
                ending,
                heard,
                input,
                ..
            } => {
                let view = job.view();
                let over = *ending || view.stage == Stage::Saving || view.stage.over();
                if over && !self.retaken {
                    return Face::saving();
                }
                let paused = over || view.stage == Stage::Paused;
                let ears = self.ears.both().into_iter();
                let deaf = ears
                    .filter(|ear| heard.contains(&ear.source()))
                    .filter(|ear| matches!(ear.state(), Hearing::Deaf(_)))
                    .map(Ear::source);
                notes.extend(paused.then(bar::paused));
                notes.extend(silent(&deaf.collect::<Vec<_>>()));
                notes.extend(view.rough.then(bar::rough));
                let blind = input.as_ref().is_none_or(Input::deaf);
                notes.extend(blind.then(bar::unseen));
                Face::running(view.film, &common, paused)
            }
        };
        notes.extend(self.cramped.then(bar::cramped));
        notes.extend(self.ears.said());
        if notes.is_empty() && tools == Tools::Never {
            notes.push(bar::unmarked());
        }
        if !self.strip.free {
            // There is only known to be room for one (SC-REQ-1111). Why it can
            // not start is the first of them, and stays until it can.
            let refused = matches!(self.phase, Phase::Ready) && self.why_not().is_some();
            let at = if refused { 0 } else { now() };
            notes = one_of(&notes, at).into_iter().collect();
        }
        if self.drawn.keys && self.drawn.shown == Shown::All {
            notes.push(bar::passwords());
        }
        face.panel = self.panel();
        face.notes = notes;
        face
    }
}

fn drawn(switches: Switches) -> Drawn {
    Drawn {
        keys: switches.keys,
        shown: switches.shown,
        pointer: switches.pointer,
    }
}

/// Each of them for a while, one after the other.
fn one_of(notes: &[&'static str], at: u64) -> Option<&'static str> {
    let turn = at / NOTE % notes.len().max(1) as u64;
    notes.get(turn as usize).copied()
}

const GIVE_UP: Words = Words {
    icon: Icon::Trash,
    says: |part| match part {
        Part::Name => tr!("放弃标注", "Discard Annotations"),
        Part::Title => tr!("放弃已画的标注？", "Discard your annotations?"),
        Part::Detail => tr!(
            "录屏也会取消，标注不能恢复",
            "The recording is canceled too. This can’t be undone."
        ),
        Part::Yes => tr!("放弃", "Discard"),
    },
};

const RETAKE: Words = Words {
    icon: Icon::Again,
    says: |part| match part {
        Part::Name | Part::Yes => tr!("重新录制", "Record Again"),
        Part::Title => tr!("从头重新录制？", "Record again from the start?"),
        Part::Detail => lost(),
    },
};

const DISCARD: Words = Words {
    icon: Icon::Trash,
    says: |part| match part {
        Part::Name => tr!("放弃录屏", "Discard Recording"),
        Part::Title => tr!("放弃这次录屏？", "Discard this recording?"),
        Part::Detail => lost(),
        Part::Yes => tr!("放弃", "Discard"),
    },
};

fn lost() -> &'static str {
    tr!(
        "这次已录的部分会被删除，不能恢复",
        "What was recorded will be deleted. This can’t be undone."
    )
}

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_HOTKEY => {
            if escape::pressed(w) {
                NOTES.with(|n| n.escape.set(true));
            }
        }
        WM_WTSSESSION_CHANGE => {
            let gone = [
                WTS_SESSION_LOCK,
                WTS_CONSOLE_DISCONNECT,
                WTS_REMOTE_DISCONNECT,
            ];
            if gone.contains(&(w.0 as u32)) {
                NOTES.with(|n| n.locked.set(true));
            }
        }
        // The buttons say what can be done. This is none of them.
        WM_CLOSE => (),
        // It only wakes the outer loop.
        WM_TIMER => (),
        _ => {
            return mouse::hear(On::Bar, h, m, w, l)
                .unwrap_or_else(|| unsafe { crate::session_message(h, m, w, l) })
        }
    }
    LRESULT(0)
}
