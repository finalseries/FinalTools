//! The plug-ins that run with no panel open (`docs/08-plugins/native.md`, sections 1 and 4): the ones kept in the
//! background, which start once FinalTools has and are started again when they crash, and the ones with windows of their
//! own, which run until they end themselves. Their process is a [`PluginLoop`]'s as any plug-in's; what is different is
//! that a panel comes and goes ([`Call::Open`], [`Call::Leave`]) while it goes on.

use ft_common::health::{self, Did};
use ft_common::lang::Text;
use ft_common::trf;
use super::watch::News;
use super::*;
use crate::centre::plugins::OwnPage;

/// How long after each crash in a row a plug-in is started again. After one more it is left until the person starts it.
const RESTART_AFTER: [Duration; 3] = [Duration::from_secs(1), Duration::from_secs(10), Duration::from_secs(60)];
/// One that ran this long before a crash starts the count anew.
const RAN_WELL: Duration = Duration::from_secs(10 * 60);
/// It crashed once more than that.
pub const LEFT_STOPPED: Text = Text::new("多次意外退出，已停止运行。再次打开它会重新启动", "It quit unexpectedly several times and was stopped. Open it to start it again");

pub(super) struct Background {
    pub(super) list: Vec<Resident>,
    /// Processes started, for their numbers.
    runs: u64,
    /// The plug-ins were read since the program's start was over: from then on they are kept running.
    pub(super) read: bool,
    /// The program ends, or an installer is about to end it: none is started any more.
    over: bool,
    /// What the person set in the plug-ins' own windows, not looked at yet.
    asks: Vec<Ask>,
    /// The number of the list read last ([`Back::Scanned`]).
    pub(super) scan: u64,
    /// The notices of plug-ins with no panel to show them in, for the notice window.
    said: Vec<String>,
    waits: [Duration; 3],
    /// [`RAN_WELL`]
    pub(super) ran_well: Duration,
}

impl Default for Background {
    fn default() -> Background {
        Background { list: Vec::new(), runs: 0, read: false, over: false, asks: Vec::new(), scan: 0, said: Vec::new(), waits: RESTART_AFTER, ran_well: RAN_WELL }
    }
}

/// Whether the plug-in in process `run`, which may be gone by now, is to be kept running: the last it asked, its `asked`th.
struct Ask {
    run: u64,
    asked: u64,
    what: Asked,
}

/// Which plug-in that is, by its manifest and its installation's mark.
pub(in crate::app) struct Asked {
    pub(super) plugin: Plugin,
    pub(super) mark: Option<String>,
    pub(super) on: bool,
}

pub(super) struct Resident {
    /// As it was when it was started.
    pub(super) plugin: Plugin,
    /// Of its installation then.
    mark: Option<String>,
    /// Which of its processes this is.
    pub(super) run: u64,
    /// It is kept in the background; otherwise it has windows of its own, or was kept until the person turned that off.
    kept: bool,
    /// What it was told last of that, for one the person may have kept.
    told: Option<bool>,
    /// Which of its askings the list numbered so answers, or one read after that; none yet while nobody looked at it. Until then
    /// the lists before do not end it, nor is it forgotten when it ends itself: it is not to be started for what it asked.
    owed: Option<(u64, u64)>,
    /// The person chose it, and is waiting for its window.
    chosen: bool,
    /// In a row, the ones it was started again after.
    pub(super) crashes: usize,
    /// What it shows in the input row while it runs.
    gauges: Vec<Gauge>,
    /// And over the input window.
    strip: Option<Shown>,
    /// A file is to be seen beside the results, and this shows it ([`preview`]).
    previews: bool,
    /// It was stopped for doing nothing any more, which counts as a crash.
    hung: bool,
    /// What it stopped over, and when, until it runs again.
    pub(super) trouble: Option<(health::Trouble, u64)>,
    pub(super) state: State,
}

/// The process a plug-in has, for its settings ([`own`]).
pub(super) enum Process {
    /// They open in it.
    Runs(u64),
    /// It crashed, and is started again in a moment.
    Waits,
    /// The person ended it, or it is not started again on its own.
    Ended,
    None,
}

/// What a process is started for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum For {
    /// The person opened the plug-in, or it is kept running.
    Itself,
    Own,
    /// The questions of the input window ([`answers`]).
    Answers,
    /// The file beside the results ([`preview`]).
    Preview,
}

pub(super) enum State {
    Runs { calls: Calls, stop: Stop, status: Arc<Status>, since: Instant },
    /// Crashed, and to be started again in a moment ([`Back::Due`]).
    Waits,
    /// Not started again until the person does.
    Down,
}

impl Resident {
    /// Whether it has nothing to do; `None` when it does not run.
    fn rests(&self) -> Option<bool> {
        let State::Runs { status, .. } = &self.state else { return None };
        Some(status.stays() && !status.is_edited() && !self.previews && status.is_idle() && !status.windows.load(Ordering::Acquire))
    }
}

impl Background {
    /// How many of the running ones have nothing to do and are nothing the person would miss: they hold up no update.
    pub(super) fn resting(&self) -> usize {
        self.list.iter().filter(|r| r.rests() == Some(true)).count()
    }

    /// Whether plug-in `id` runs here and is not one of those.
    pub(super) fn works(&self, id: &str) -> bool {
        self.list.iter().any(|r| r.plugin.id == id && r.rests() == Some(false))
    }

    /// Takes what the plug-ins sent for the input row and over it since the last time; whether there was any.
    pub(super) fn take_shows(&mut self) -> bool {
        let mut any = false;
        for r in &mut self.list {
            let State::Runs { status, .. } = &r.state else { continue };
            if let Some(gauges) = status.gauges.lock().unwrap_or_else(PoisonError::into_inner).take() {
                (r.gauges, any) = (gauges, true);
            }
            if let Some(strip) = status.strip.lock().unwrap_or_else(PoisonError::into_inner).take() {
                (r.strip, any) = (strip, true);
            }
        }
        any
    }

    /// Whether process `run` goes on when its panel closes.
    pub(super) fn stays(&self, run: u64) -> bool {
        self.list.iter().any(|r| r.run == run && matches!(&r.state, State::Runs { status, .. } if status.stays()))
    }

    /// Process `run` is being ended with its panel.
    pub(super) fn forget(&mut self, run: u64) {
        self.list.retain(|r| r.run != run);
    }

    /// Process `run` asked to be kept running, or not to be.
    pub(super) fn asked(&mut self, run: u64, on: bool, asked: u64) {
        self.asks.retain(|a| a.run != run);
        if let Some(r) = self.list.iter_mut().find(|r| r.run == run) {
            r.owed = Some((asked, u64::MAX));
            self.asks.push(Ask { run, asked, what: Asked { plugin: r.plugin.clone(), mark: r.mark.clone(), on } });
        }
    }

    /// The process plug-in `id` has for a question ([`answers`]), which goes on for the next one from now on.
    pub(super) fn answers_process(&self, id: &str) -> Process {
        let Some(r) = self.list.iter().find(|r| r.plugin.id == id) else { return Process::None };
        match &r.state {
            State::Runs { status, .. } => {
                status.asked.store(true, Ordering::Release);
                Process::Runs(r.run)
            }
            State::Waits => Process::Waits,
            State::Down => Process::Ended,
        }
    }

    /// The plug-ins whose processes go on for the questions, each with whether something else needs it, or the input window is there.
    pub(super) fn answering(&self, visible: bool, open: u64) -> Vec<(String, bool)> {
        let needed = |r: &Resident, status: &Status| visible || r.run == open || status.is_edited() || keeps(status);
        let all = self.list.iter().filter_map(|r| match &r.state {
            State::Runs { status, .. } if status.is_asked() => Some((r.plugin.id.clone(), needed(r, status))),
            _ => None,
        });
        all.collect()
    }

    /// The plug-in process `run` is.
    pub(super) fn plugin(&self, run: u64) -> Option<&Plugin> {
        self.list.iter().find(|r| r.run == run).map(|r| &r.plugin)
    }

    /// Tells process `run`.
    pub(super) fn tell_one(&self, run: u64, call: Call) {
        if let Some(State::Runs { calls, .. }) = self.list.iter().find(|r| r.run == run).map(|r| &r.state) {
            let _ = calls.send(call);
        }
    }

    /// The settings of plug-in `id` open for the time `session`, in the process it has.
    pub(super) fn own_process(&mut self, id: &str, session: u32) -> Process {
        let Some(at) = self.list.iter().position(|r| r.plugin.id == id) else { return Process::None };
        match &self.list[at].state {
            State::Runs { calls, status, .. } => {
                // Before it is told: it does not end in between.
                status.edited.store(true, Ordering::Release);
                // One of an earlier time that nobody took: the new one would come after it without a wake.
                status.own.lock().unwrap_or_else(PoisonError::into_inner).take();
                if calls.send(Call::OwnOpen { session }).is_ok() {
                    return Process::Runs(self.list[at].run);
                }
                self.list.remove(at);
                Process::None
            }
            State::Waits => Process::Waits,
            State::Down => Process::Ended,
        }
    }

    /// The page process `run` sent for them since the last time.
    pub(super) fn own_page(&self, run: u64) -> Option<(u32, Arc<OwnPage>)> {
        let State::Runs { status, .. } = &self.list.iter().find(|r| r.run == run)?.state else { return None };
        status.own.lock().unwrap_or_else(PoisonError::into_inner).take()
    }

    /// The preview in process `run` is over: it is told, once.
    pub(super) fn preview_over(&mut self, run: u64) {
        if let Some(r) = self.list.iter_mut().find(|r| r.run == run) {
            r.previews = false;
        }
        self.tell_one(run, Call::PreviewOver);
    }

    fn previewing(&self, run: u64) -> Option<&preview::Shared> {
        let State::Runs { status, .. } = &self.list.iter().find(|r| r.run == run)?.state else { return None };
        Some(&status.preview)
    }

    /// What process `run` said of its preview since the last time.
    pub(super) fn preview_said(&self, run: u64) -> Option<(u32, preview::Said)> {
        self.previewing(run)?.take()
    }

    /// Whether process `run` was ready for something once, and the number of the file it was handed last; 0 for none.
    pub(super) fn preview_handed(&self, run: u64) -> (bool, u32) {
        self.previewing(run).map_or((false, 0), |p| (p.ready.load(Ordering::Acquire), p.handed.load(Ordering::Acquire)))
    }

    /// Whether process `run` was handed a file and has not let go of it yet.
    pub(super) fn preview_has(&self, run: u64) -> bool {
        self.previewing(run).is_some_and(|p| p.has.load(Ordering::Acquire))
    }

    /// None is started again by itself within a test.
    #[cfg(test)]
    pub(super) fn slow_restarts(&mut self) {
        self.waits = [Duration::from_secs(3_600); 3];
    }

    /// Nothing is started any more.
    pub(super) fn is_over(&self) -> bool {
        self.over
    }

    /// Whether plug-in `id` runs for its settings alone, as nobody but the page that shows them has to know, or for the questions of
    /// the input window.
    pub(super) fn runs_for_own(&self, id: &str, open: u64) -> bool {
        self.list.iter().any(|r| r.plugin.id == id && r.run != open && matches!(&r.state, State::Runs { status, .. } if (status.is_edited() || status.is_asked()) && !keeps(status)))
    }

    /// The plug-ins whose processes run, but for the open panel's, by those.
    pub(super) fn others(&self, open: u64) -> Vec<(u64, String)> {
        self.list.iter().filter(|r| r.run != open && matches!(r.state, State::Runs { .. })).map(|r| (r.run, r.plugin.id.clone())).collect()
    }

    /// Tells all but the open panel's process, which its panel tells.
    pub(super) fn tell(&self, call: impl Fn() -> Call, open: u64) {
        for r in self.list.iter().filter(|r| r.run != open) {
            if let State::Runs { calls, .. } = &r.state {
                let _ = calls.send(call());
            }
        }
    }
}

/// Whether a process has something to go on for besides a panel, its settings and the questions.
fn keeps(status: &Status) -> bool {
    status.stays.load(Ordering::Acquire) || status.windows.load(Ordering::Acquire) || status.is_previewing()
}

/// The first [`MAX_GAUGES`] of what `each` shows, with whose they are; those that have no room for any are left out.
fn fitting<'a, T, G: 'a>(each: impl Iterator<Item = (T, &'a [G])>) -> impl Iterator<Item = (T, &'a [G])> {
    let mut room = MAX_GAUGES;
    each.filter_map(move |(whose, gauges)| {
        let shown = &gauges[..gauges.len().min(room)];
        room -= shown.len();
        (!shown.is_empty()).then_some((whose, shown))
    })
}

impl Plugins {
    /// The running plug-ins that show something in the input row and what each does there, in the order of the list: made to,
    /// not switched off, and only as much as there is room for.
    fn in_input_row(&self) -> impl Iterator<Item = (&Calls, &[Gauge])> {
        let listed = self.runtime.plugins().iter().filter(|p| p.gauges && !self.is_withheld(&p.id));
        fitting(listed.filter_map(|p| {
            let r = self.background.list.iter().find(|r| r.plugin.id == p.id)?;
            let State::Runs { calls, .. } = &r.state else { return None };
            Some((calls, r.gauges.as_slice()))
        }))
    }

    /// What stands at the end of the input row while its box is empty.
    pub fn gauges(&self) -> Vec<Gauge> {
        self.in_input_row().flat_map(|(_, gauges)| gauges).cloned().collect()
    }

    /// The running plug-in whose strip stands over the input window: of several, the first in the list.
    fn over_input(&self) -> Option<(&Calls, &Shown)> {
        self.runtime.plugins().iter().filter(|p| p.strip && !self.is_withheld(&p.id)).find_map(|p| {
            let r = self.background.list.iter().find(|r| r.plugin.id == p.id)?;
            let State::Runs { calls, .. } = &r.state else { return None };
            Some((calls, r.strip.as_ref()?))
        })
    }

    /// What stands over the input window. Without a picture of its own it has the plug-in's icon.
    pub fn strip(&self) -> Option<Shown> {
        let (_, shown) = self.over_input()?;
        Some(Shown { picture: shown.picture.clone().or_else(|| self.icon(&shown.plugin)), ..shown.clone() })
    }

    /// The person did this on the strip of plug-in `id`. Nothing when that is not there any more, or offers it no more.
    pub fn strip_did(&self, id: &str, act: Act) {
        if let Some((calls, _)) = self.over_input().filter(|(_, shown)| shown.plugin == id && shown.strip.offers(&act)) {
            let _ = calls.send(Call::Strip(act));
        }
    }

    /// The input window came up: the plug-ins whose gauges are in it and the one whose strip is over it may see whether they
    /// are still right.
    pub fn shown(&self) {
        let over = self.over_input().map(|(calls, _)| calls);
        let row = self.in_input_row().map(|(calls, _)| calls).filter(|c| !over.is_some_and(|o| Arc::ptr_eq(&o.status, &c.status)));
        for calls in row.chain(over) {
            let _ = calls.send(Call::Shown);
        }
    }

    /// Opens plug-in `index` for generation `gen` in the process it has, or in one started now; from what process and number `said`,
    /// if from an answer.
    pub(super) fn open_background(&mut self, index: usize, gen: u64, books: &Arc<Books>, said: Option<(u64, u32)>) -> Option<(u64, Calls, Stop)> {
        let id = self.runtime.plugins().get(index)?.id.clone();
        if let Some(Resident { run, state: State::Runs { calls, stop, .. }, .. }) = self.background.list.iter().find(|r| r.plugin.id == id) {
            // An answer of an earlier process is nothing to this one.
            let answer = said.filter(|(of, _)| of == run).map(|(_, number)| number);
            if calls.send(Call::Open { gen, books: books.clone(), answer }).is_ok() {
                return Some((*run, calls.clone(), stop.clone()));
            }
        }
        // One that waited, was left stopped or has just ended: the person starts it, and its crashes count no more.
        self.background.list.retain(|r| r.plugin.id != id);
        let started = self.start_background(index, gen, books, 0, For::Itself);
        // Settings that waited for it, or say that it is over, open in this one.
        if started.is_some() {
            self.own_again(&id);
        }
        started
    }

    /// Plug-in `index`, which has no process, is started for its settings, open for the time `session`.
    pub(super) fn start_for_own(&mut self, index: usize, session: u32) -> Option<u64> {
        let (run, calls) = self.start_for(index, For::Own)?;
        calls.send(Call::OwnOpen { session }).ok().map(|()| run)
    }

    /// Plug-in `index`, which has no process, is started to be asked.
    pub(super) fn start_for_answers(&mut self, index: usize) -> Option<Calls> {
        if self.background.over {
            return None;
        }
        self.start_for(index, For::Answers).map(|(_, calls)| calls)
    }

    fn start_for(&mut self, index: usize, what: For) -> Option<(u64, Calls)> {
        let id = self.runtime.plugins().get(index)?.id.clone();
        self.background.list.retain(|r| r.plugin.id != id);
        // What an earlier process of it still had to save may not be written over what this one reads.
        self.gens += 1;
        self.newest.entry(id).or_default().store(self.gens, Ordering::Release);
        self.start_background(index, 0, &Arc::default(), 0, what).map(|(run, calls, _)| (run, calls))
    }

    /// The process of plug-in `id` was of no use but for the questions for a while, and ends.
    pub(super) fn end_answering(&mut self, id: &str) {
        let Some(at) = self.background.list.iter().position(|r| r.plugin.id == id) else { return };
        let r = self.background.list.remove(at);
        if let State::Runs { status, .. } = &r.state {
            status.asked.store(false, Ordering::Release);
        }
        log(&format!("plugin {id}: not asked any more; ended"));
        self.let_end(id, r.state);
    }

    /// The settings that were open in process `run` are looked at no more. It ends unless it is kept, or has the open `panel` or
    /// windows of its own.
    pub(super) fn leave_own(&mut self, run: u64, panel: bool) {
        let Some(at) = self.background.list.iter().position(|r| r.run == run) else { return };
        let State::Runs { calls, status, .. } = &self.background.list[at].state else { return };
        let goes_on = panel || keeps(status) || status.is_asked();
        if status.is_asked() {
            // The window sees then how long it is of no use.
            (self.wake)();
        }
        status.edited.store(false, Ordering::Release);
        status.own.lock().unwrap_or_else(PoisonError::into_inner).take();
        if goes_on {
            let _ = calls.send(Call::OwnClose);
            return;
        }
        let r = self.background.list.remove(at);
        self.let_end(&r.plugin.id, r.state);
    }

    /// Gives plug-in `index` the file, in the process it has or in one started now, whatever it ended for; which one that is. Its
    /// crashes before this count on: they say how soon it is started again when no file asks for it.
    pub(super) fn give_preview(&mut self, index: usize, file: preview::File) -> Option<u64> {
        let id = self.runtime.plugins().get(index)?.id.clone();
        let mut crashes = 0;
        if let Some(r) = self.background.list.iter_mut().find(|r| r.plugin.id == id) {
            if let State::Runs { calls, status, .. } = &r.state {
                status.preview.wanted.store(true, Ordering::Release);
                // One of an earlier file that nobody took: the new one would come after it without a wake.
                status.preview.take();
                if calls.send(Call::Preview(file.clone())).is_ok() {
                    r.previews = true;
                    return Some(r.run);
                }
            }
            crashes = r.crashes;
        }
        self.background.list.retain(|r| r.plugin.id != id);
        // As for its settings.
        self.gens += 1;
        self.newest.entry(id.clone()).or_default().store(self.gens, Ordering::Release);
        let (run, calls, _) = self.start_background(index, 0, &Arc::default(), crashes, For::Preview)?;
        let given = calls.send(Call::Preview(file)).is_ok();
        self.own_again(&id);
        given.then_some(run)
    }

    /// Process `run` is there for no preview any more. It ends unless something else keeps it.
    pub(super) fn leave_preview(&mut self, run: u64) {
        let panel = self.open.as_ref().is_some_and(|o| o.run == run && o.calls.is_some());
        let Some(at) = self.background.list.iter().position(|r| r.run == run) else { return };
        self.background.list[at].previews = false;
        let State::Runs { status, .. } = &self.background.list[at].state else { return };
        status.preview.wanted.store(false, Ordering::Release);
        if status.is_asked() {
            // As in [`Plugins::leave_own`].
            (self.wake)();
        }
        if panel || status.is_edited() || status.is_asked() || keeps(status) {
            return;
        }
        let r = self.background.list.remove(at);
        self.let_end(&r.plugin.id, r.state);
    }

    /// Stops process `run`, which was to have done something for a preview by now, if it has been at one thing for `limit`. When to
    /// look again, if it is at it and may still be done in time. Not where the person has something else of it open, nor
    /// before it was ready once: a start may take longer.
    pub(super) fn stop_hung(&mut self, run: u64, limit: Duration) -> Option<Duration> {
        let panel = self.open.as_ref().is_some_and(|o| o.run == run && o.calls.is_some());
        let r = self.background.list.iter_mut().find(|r| r.run == run)?;
        let State::Runs { stop, status, .. } = &r.state else { return None };
        if panel || status.is_edited() || status.windows.load(Ordering::Acquire) || status.is_idle() {
            return None;
        }
        if !status.preview.ready.load(Ordering::Acquire) {
            return Some(limit);
        }
        let left = limit.saturating_sub(status.preview.at_it());
        if !left.is_zero() {
            return Some(left);
        }
        log(&format!("plugin {}: does nothing any more; stopped", r.plugin.id));
        r.hung = true;
        stop.stop();
        None
    }

    /// A plug-in whose panel closed itself while its settings were open, and those since, has nothing left to run for.
    pub(super) fn end_idle(&mut self) {
        let open = self.open.as_ref().map_or(0, |o| o.run);
        let idle = |r: &mut Resident| r.run != open && matches!(&r.state, State::Runs { status, .. } if !status.alone && !status.is_edited() && !status.is_asked() && !keeps(status));
        for r in self.background.list.extract_if(.., idle).collect::<Vec<_>>() {
            self.let_end(&r.plugin.id, r.state);
        }
    }

    pub(super) fn start_background(&mut self, index: usize, gen: u64, books: &Arc<Books>, crashes: usize, what: For) -> Option<(u64, Calls, Stop)> {
        let plugin = self.runtime.plugins().get(index)?.clone();
        let watch = self.watch_for(&plugin);
        self.background.runs += 1;
        let run = self.background.runs;
        let alone = !plugin.opens_panel();
        if what != For::Own {
            // One that was there for its settings and is on its way out saves nothing over what this one reads.
            self.edited.entry(plugin.id.clone()).or_default().store(0, Ordering::Release);
        }
        let status = Arc::new(Status { run, alone, may_stay: plugin.may_stay, stays: AtomicBool::new(plugin.background), edited: AtomicBool::new(what == For::Own), asked: AtomicBool::new(what == For::Answers), windows: AtomicBool::new(alone && gen != 0), watch, ..Status::default() });
        status.preview.wanted.store(what == For::Preview, Ordering::Release);
        let Some((calls, stop)) = self.start_loop(index, gen, books, status.clone()) else {
            let trouble = self.could_not_start(&status, crashes as u32 + 1);
            if plugin.background {
                // Nothing tries again by itself.
                let mark = self.runtime.mark(&plugin.id);
                self.background.list.push(Resident { mark, kept: true, told: plugin.may_stay.then_some(true), owed: None, plugin, run, chosen: false, crashes: crashes + 1, gauges: Vec::new(), strip: None, previews: false, hung: false, trouble, state: State::Down });
            }
            return None;
        };
        let why = match what {
            For::Own => " for its settings",
            For::Answers => " to be asked",
            For::Preview => " for a preview",
            For::Itself if plugin.background => " in the background",
            For::Itself => "",
        };
        log(&format!("plugin {}: started{why}", plugin.id));
        let state = State::Runs { calls: calls.clone(), stop: stop.clone(), status, since: Instant::now() };
        let mark = self.runtime.mark(&plugin.id);
        self.background.list.push(Resident { mark, kept: plugin.background, told: plugin.may_stay.then_some(plugin.background), owed: None, plugin, run, chosen: gen != 0, crashes, gauges: Vec::new(), strip: None, previews: what == For::Preview, hung: false, trouble: None, state });
        Some((run, calls, stop))
    }

    /// The plug-ins that are to run in the background do, and no other: as the list read last has them. One whose panel is
    /// open goes on until that closes.
    pub(super) fn tend(&mut self) {
        if !self.background.read || self.background.over {
            return;
        }
        let open = self.open.as_ref().map_or(0, |o| o.run);
        let mut ending = Vec::new();
        let (plugins, read) = (self.runtime.plugins(), self.background.scan);
        self.background.list.retain_mut(|r| {
            let now = plugins.iter().find(|p| p.id == r.plugin.id && same_installation(&r.plugin, p));
            let kept = now.is_some_and(|p| p.background);
            if let State::Runs { status, .. } = &r.state {
                status.stays.store(kept, Ordering::Release);
                fence(Ordering::SeqCst);
            }
            let edited = matches!(&r.state, State::Runs { status, .. } if status.is_edited() || status.is_previewing());
            // The person is at work in its window, and may have turned it off there: it goes on as one that was only opened.
            let shown = r.plugin.may_stay && matches!(&r.state, State::Runs { status, .. } if status.windows.load(Ordering::Acquire));
            let unread = r.owed.is_some_and(|(_, scan)| scan > read);
            let ends = now.is_none() || r.kept && !kept && !unread && r.run != open && !edited && !shown;
            let answers = r.owed.take_if(|(_, scan)| *scan <= read).map(|(asked, _)| asked);
            if let State::Runs { calls, .. } = &r.state {
                // Also one that ends for it: that is what it asked, or has to hear before it goes.
                if answers.is_some() || r.told.is_some_and(|told| told != kept) {
                    r.told = r.told.map(|_| kept);
                    let _ = calls.send(Call::Stays { on: kept, asked: answers.unwrap_or(0) });
                }
            }
            if ends {
                ending.push((r.plugin.id.clone(), std::mem::replace(&mut r.state, State::Down)));
            } else {
                r.kept = kept || r.kept && !shown;
            }
            !ends
        });
        for (id, state) in ending {
            log(&format!("plugin {id}: no longer kept in the background"));
            // One that is gone, or another by now, or that waited and is not started any more: the page asks for its settings
            // again.
            self.own_news |= self.own.take_if(|o| o.id == id).is_some();
            self.reset_preview(&id);
            self.let_end(&id, state);
        }
        let shown = self.open_plugin().map(|p| p.id.clone());
        let missing = |p: &Plugin| p.background && !self.is_withheld(&p.id) && shown.as_ref() != Some(&p.id) && !self.background.list.iter().any(|r| r.plugin.id == p.id);
        let missing: Vec<usize> = self.runtime.plugins().iter().enumerate().filter(|(_, p)| missing(p)).map(|(i, _)| i).collect();
        for index in missing {
            self.start_background(index, 0, &Arc::default(), 0, For::Itself);
        }
        self.follow_preview();
    }

    /// The process is told to end, and stopped if it has not in [`CLOSE_GRACE`].
    fn let_end(&mut self, id: &str, state: State) -> Option<Stop> {
        let State::Runs { calls, stop, status, .. } = state else { return None };
        status.stays.store(false, Ordering::Release);
        self.let_go_of(&status, Did::Ended);
        let _ = calls.send(Call::Close);
        self.stop_after(id, stop.clone(), CLOSE_GRACE);
        Some(stop)
    }

    /// The store is about to change plug-in `id`: it is told to end, and has [`CLOSE_GRACE`] to, before it is stopped as any
    /// other. It is started again with the list read next, if it is still to run.
    pub(super) fn withdraw_background(&mut self, id: &str) {
        // What it asked was for this installation: the next is not to have it. What it still sent is passed over, as its process is
        // none of these any more ([`Background::asked`]).
        self.background.asks.retain(|a| a.what.plugin.id != id);
        self.reset_preview(id);
        let Some(at) = self.background.list.iter().position(|r| r.plugin.id == id) else { return };
        let r = self.background.list.remove(at);
        self.own.take_if(|o| o.id == id);
        if let Some(stop) = self.let_end(id, r.state) {
            stop.is_gone(CLOSE_GRACE);
        }
    }

    /// Process `run` gave a notice with no panel open.
    pub(super) fn said(&mut self, run: u64, text: &str) {
        let Some(r) = self.background.list.iter().find(|r| r.run == run) else { return };
        if let State::Runs { calls, .. } = &r.state {
            let _ = calls.send(Call::Heard);
        }
        let said = trf!("{}：{text}", "{}: {text}", super::name_of(&r.plugin));
        self.background.said.push(said);
    }

    /// What the person set in the plug-ins' own windows since. After it is written down, or could not be, the list is to be read
    /// again ([`Plugins::rescan`]): each is told then how it is.
    pub(in crate::app) fn take_asks(&mut self) -> Vec<Asked> {
        let asks = std::mem::take(&mut self.background.asks);
        for a in &asks {
            if let Some(r) = self.background.list.iter_mut().find(|r| r.run == a.run) {
                r.owed = Some((a.asked, self.scans + 1));
            }
        }
        asks.into_iter().map(|a| a.what).collect()
    }

    /// What is to be said in the notice window, once.
    pub fn take_said(&mut self) -> Vec<String> {
        std::mem::take(&mut self.background.said)
    }

    /// Process `run` ended. One the program did not tell to is started again in a moment if it is kept in the background.
    pub(super) fn over(&mut self, run: u64, fault: Option<Fault>) -> Outcome {
        let mut outcome = Outcome::default();
        let hung = self.background.list.iter().any(|r| r.run == run && r.hung);
        let fault = if hung { Some(Fault::Time) } else { fault };
        // Its panel had asked for something that it did not get as far as.
        if self.open.as_ref().is_some_and(|o| o.run == run && o.calls.is_some()) {
            outcome = self.fault(fault.clone().unwrap_or(Fault::Cancelled));
        }
        let edited = self.own.as_ref().is_some_and(|o| o.run == run);
        self.own_over(run, fault.as_ref());
        let previewed = self.preview_ended(run, fault.as_ref());
        let Some(at) = self.background.list.iter().position(|r| r.run == run) else { return outcome };
        let r = &mut self.background.list[at];
        let State::Runs { stop, status, since, .. } = std::mem::replace(&mut r.state, State::Down) else { return outcome };
        let (id, name) = (r.plugin.id.clone(), super::name_of(&r.plugin).to_string());
        // The place beside the results says it, or nobody saw anything.
        let quiet = previewed && !status.windows.load(Ordering::Acquire);
        (r.previews, r.hung) = (false, false);
        if status.is_asked() || fault.as_ref().is_some_and(|f| *f != Fault::Cancelled) {
            outcome.answers |= self.answers.failed(&id, &mut self.selected);
        }
        // Nobody opened one that only answers, nor hears of it.
        let answers_only = status.is_asked() && !keeps(&status);
        let fault = fault.filter(|f| *f != Fault::Cancelled);
        // One with windows of its own is done when it says that all is well, however soon; one that is stopped never does. So is
        // one the person may have kept, which is where they end it.
        let left = (!r.kept || r.plugin.may_stay) && stop.exit_code() == Some(0);
        let seen = !r.kept || if r.plugin.may_stay { status.windows.load(Ordering::Acquire) } else { r.chosen };
        let why = fault.filter(|_| !left);
        log(&format!("plugin {id}: ended{}", why.as_ref().map(|f| format!("; {f:?}")).unwrap_or_default()));
        let mut said = why.as_ref().filter(|_| !r.plugin.opens_panel() && !edited && !answers_only && seen).map(|f| match f {
            Fault::Launch(_) => NOT_STARTED,
            Fault::Time => TIMED_OUT,
            _ => EXITED,
        });
        // That counts as the first again.
        if why.is_some() && status.watch.ran_since(since) >= self.background.ran_well {
            r.crashes = 0;
        }
        let facts = why.as_ref().and_then(|f| status.watch.ended(f, r.crashes as u32 + 1));
        r.went_wrong(facts.as_ref());
        let mut wait = None;
        // What it asked is not written down yet: once it is, it is as any that was kept and ended.
        r.kept |= r.owed.is_some();
        if !r.kept {
            self.background.list.remove(at);
        } else if why.is_some() {
            r.chosen = false;
            // One the person may have kept is not started again by itself: they do, or FinalTools' next start.
            if !r.plugin.may_stay {
                wait = self.background.waits.get(r.crashes).copied();
                match wait {
                    Some(_) => (r.state, r.crashes) = (State::Waits, r.crashes + 1),
                    None => said = Some(LEFT_STOPPED),
                }
            }
        }
        self.let_go_of(&status, if facts.is_some() { Did::Quit } else { Did::Ended });
        self.news.extend(facts.map(|f| News::Trouble(Box::new(f))));
        if let Some(said) = said.filter(|_| !quiet) {
            self.background.said.push(trf!("{name}：{said}", "{name}: {said}"));
        }
        if let Some(wait) = wait {
            self.start_after(run, wait);
        }
        if !stop.is_gone(Duration::ZERO) {
            self.closing.push((id, stop));
        }
        outcome
    }

    /// Process `run`'s plug-in is to be started again after `wait`.
    fn start_after(&mut self, run: u64, wait: Duration) {
        let (back, wake) = (self.results_to.clone(), self.wake.clone());
        let started = self.runner.run("plugin restart".into(), move |block| {
            if block {
                std::thread::sleep(wait);
            }
            if back.send(Back::Due { run }).is_ok() {
                wake();
            }
            Turn::Ended
        });
        if !started {
            if let Some(r) = self.background.list.iter_mut().find(|r| r.run == run) {
                r.state = State::Down;
            }
        }
    }

    /// The wait after process `run`'s crash is over: its plug-in is started again, unless something else came of it since.
    pub(super) fn start_again(&mut self, run: u64) {
        let Some(at) = self.background.list.iter().position(|r| r.run == run && matches!(r.state, State::Waits)) else { return };
        if self.background.over {
            return;
        }
        let r = self.background.list.remove(at);
        if let Some(index) = self.runtime.plugins().iter().position(|p| p.id == r.plugin.id) {
            let id = r.plugin.id.clone();
            log(&format!("plugin {id}: started again after {} crash(es) in a row", r.crashes));
            self.start_background(index, 0, &Arc::default(), r.crashes, For::Itself);
            self.own_again(&id);
        }
    }

    /// 结束 on the 我的扩展 page: the plug-in's process ends, with its panel if that is open. One kept in the background is
    /// started again when the person opens it, or with FinalTools.
    pub fn end_plugin(&mut self, id: &str) -> Outcome {
        let open = self.open_plugin().is_some_and(|p| p.id == id);
        match self.background.list.iter().position(|r| r.plugin.id == id && matches!(r.state, State::Runs { .. })) {
            Some(at) => {
                log(&format!("plugin {id}: ended by the person"));
                let r = &mut self.background.list[at];
                let state = std::mem::replace(&mut r.state, State::Down);
                let run = r.run;
                if !r.kept {
                    self.background.list.remove(at);
                }
                self.let_end(id, state);
                self.own_over(run, None);
                self.preview_ended(run, None);
                if open {
                    self.live.store(0, Ordering::Release);
                    self.open = None;
                }
            }
            None if open => {
                // Its panel's alone, and to be kept in the background once that closes: not now.
                if let Some(plugin) = self.open_plugin().filter(|p| p.background).cloned() {
                    self.background.runs += 1;
                    self.background.list.retain(|r| r.plugin.id != id);
                    self.background.list.push(Resident { mark: None, plugin, run: self.background.runs, kept: true, told: None, owed: None, chosen: false, crashes: 0, gauges: Vec::new(), strip: None, previews: false, hung: false, trouble: None, state: State::Down });
                }
                self.close();
            }
            None => {}
        }
        Outcome { closed: open, ..Outcome::default() }
    }

    /// Whether plug-in `id` runs only since 我的扩展 shows its settings.
    pub fn runs_for_own(&self, id: &str) -> bool {
        self.background.runs_for_own(id, self.open.as_ref().map_or(0, |o| o.run))
    }

    /// The plug-ins that run, each with the memory that is its own.
    pub fn running(&self) -> Vec<(String, Option<u64>)> {
        let background = self.background.list.iter().filter_map(|r| match &r.state {
            State::Runs { stop, .. } => Some((r.plugin.id.clone(), stop.memory())),
            _ => None,
        });
        let panel = self.open.as_ref().filter(|o| o.run == 0 && o.calls.is_some()).map(|o| (self.open_id_or_empty(), o.stop.memory()));
        background.chain(panel).collect()
    }

    /// The program ends, or is about to be ended: the plug-ins that run without a panel are told to, and none is started any
    /// more until [`Plugins::resume`]. Waits for none of them. Those left stopped stay so.
    pub fn quit_all(&mut self) -> Vec<Stop> {
        self.background.over = true;
        self.own = None;
        self.forget_preview_process();
        let (down, list): (Vec<_>, Vec<_>) = std::mem::take(&mut self.background.list).into_iter().partition(|r| matches!(r.state, State::Down));
        self.background.list = down;
        if self.open.as_ref().is_some_and(|o| o.calls.is_some() && list.iter().any(|r| r.run == o.run)) {
            self.fault(Fault::Cancelled);
        }
        list.into_iter().filter_map(|r| self.let_end(&r.plugin.id, r.state)).collect()
    }

    /// [`Plugins::quit_all`], and they have ended when this returns: after [`CLOSE_GRACE`] they are stopped.
    pub fn end_all(&mut self) {
        let stops = self.quit_all();
        all_gone(&stops, CLOSE_GRACE);
        stops.iter().for_each(Stop::stop);
        if !all_gone(&stops, STOP_WITHIN) {
            log("plugins: a process has not ended; it goes with this one");
        }
    }

    /// The program goes on after all: what is to run in the background is started again.
    pub fn resume(&mut self) {
        self.background.over = false;
        self.tend();
    }
}

#[cfg(test)]
mod tests {
    use super::super::panel_tests::{app_scan, echo_program, echoed, gone, install_kind, native, node, notice, plugin, quiet, rescanned, run_dry, silent_program, temp_dir, threads_end, turn_at, until, Rng};
    use super::*;
    use crate::centre::plugins::OwnNow;

    const KEPT: &str = r#","background":true"#;
    const OWN: &str = r#","panel":false"#;
    const MAY: &str = r#","panel":false,"may_stay":true"#;

    fn echo(name: &str, kind: &str) -> PathBuf {
        let data = temp_dir(name);
        install_kind(&data, "echo", &std::fs::read(echo_program()).unwrap(), kind);
        data
    }

    /// The program's start is over: the plug-ins are read again, and the ones that are to run do.
    fn begun(data: &Path, limits: Limits) -> Plugins {
        let mut p = native(data, limits);
        p.background.waits = [Duration::from_millis(1); 3];
        assert!(p.running().is_empty(), "none before the start is over");
        p.replace(Box::new(Installed::scan(data, limits)), HashMap::new());
        p
    }

    fn open(p: &mut Plugins, text: &str) {
        assert!(p.open_row(0, text).is_some() && p.is_open(), "{text}");
        p.settle();
    }

    /// As its manifest has it.
    fn the_plugin(data: &Path) -> Plugin {
        install::look(&StdFs, &data.join("plugins"), "echo").unwrap().plugin.unwrap()
    }

    fn folder_in(data: &Path) -> PathBuf {
        kept::folder_of(data, "echo")
    }

    fn the(p: &Plugins) -> (&Stop, bool) {
        match &p.background.list[0].state {
            State::Runs { stop, status, .. } => (stop, status.is_idle()),
            _ => panic!("it does not run"),
        }
    }

    /// A file may take longer to send than a panel is open: a plug-in that goes on gets its next pass without one, and never a
    /// question.
    #[test]
    fn a_plugin_in_the_background_gets_a_pass_with_no_panel() {
        let pass = r#"{"pass":"ysp_0123.1798761600.0123456789abcdef","seconds":60}"#;
        let (site, asked) = crate::account::Site::that_answers(&[(200, pass)]);
        let _account = settings::account::signed_in_for_tests(site);
        let data = echo("background-pass", r#","background":true,"account":"send""#);
        let mut p = begun(&data, Limits::default());
        let mut without_a_panel = |n: u32| {
            open(&mut p, "echo !pass 200");
            p.close();
            let mut told = || {
                open(&mut p, "echo");
                let said = echoed(&p);
                p.close();
                said
            };
            let t = Instant::now();
            loop {
                let said = told();
                if let Some(rest) = said.strip_prefix(&format!("pass #{n}: ")) {
                    return rest.split(',').next().unwrap_or_default().to_string();
                }
                assert!(t.elapsed() < Duration::from_secs(20), "{said}");
                std::thread::sleep(Duration::from_millis(100));
            }
        };
        assert_eq!(without_a_panel(0), "Declined");
        settings::allow_account("echo", "Echo");
        assert_eq!(without_a_panel(1), "Granted { seconds: 60 }");
        drop(p);
        gone(&data);
        assert_eq!(asked.join().unwrap().len(), 1);
    }

    /// Waits for what comes from no thread's message.
    fn soon(what: &str, done: impl Fn() -> bool) {
        let t = Instant::now();
        while !done() {
            assert!(t.elapsed() < Duration::from_secs(20), "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// One that the person closes first counts as in use for as long as it runs, idle or not.
    #[test]
    fn one_to_be_closed_first_is_in_use_while_it_runs() {
        for (kind, held) in [(KEPT.to_string(), false), (format!(r#"{KEPT},"close_first":true"#), true)] {
            let data = echo(&format!("background-close-first-{held}"), &kind);
            let mut p = begun(&data, Limits::default());
            soon("it is ready", || the(&p).1);
            assert_eq!((p.runs("echo"), p.runs("other"), p.in_use("echo"), p.busy()), (true, false, held, false));
            let _ = p.end_plugin("echo");
            soon("it has ended", || !p.runs("echo"));
            assert!(!p.in_use("echo"));
            drop(p);
            gone(&data);
        }
    }

    /// It runs from the start on, each panel opens in that process and leaves it running, and what it is asked to keep is
    /// there for the next. Nothing of it holds up an update but an open panel or work.
    #[test]
    fn a_plugin_kept_in_the_background_has_one_panel_after_the_other() {
        let data = echo("background-panels", KEPT);
        let mut p = begun(&data, Limits::default());
        soon("it is ready", || the(&p).1);
        assert!(!p.is_open() && !p.busy() && !p.in_use("echo"), "it runs, and is idle");
        let stop = the(&p).0.clone();
        assert!(p.running()[0].1.is_some_and(|m| m > 0));
        open(&mut p, "echo !save a key ;");
        assert!(echoed(&p).ends_with("Saved"), "{}", echoed(&p));
        assert!(p.busy() && p.in_use("echo") && !p.in_use("other"), "a panel is open");
        p.set_dark(true);
        p.input("!where");
        p.settle();
        assert!(echoed(&p).ends_with("|true"), "{}", echoed(&p));
        p.close();
        assert!(!p.is_open() && !stop.is_gone(Duration::from_millis(200)), "it goes on");
        soon("it is done with the close", || !p.busy());
        p.set_dark(false);
        p.set_language(Lang::En);
        open(&mut p, "echo");
        assert_eq!(echoed(&p), "record of 5: a key", "the same process, and its record");
        p.input("!where");
        p.settle();
        assert!(echoed(&p).ends_with("|false"), "told with no panel open: {}", echoed(&p));
        p.input("!language");
        p.settle();
        assert_eq!(echoed(&p), "en|told en", "so with the language");
        assert_eq!(p.running().len(), 1);
        // Closed at work, it is not stopped, and the next panel has its turn after.
        p.input("!busy 300");
        std::thread::sleep(Duration::from_millis(50));
        p.close();
        open(&mut p, "echo again");
        assert!(echoed(&p) == "again" && !stop.is_gone(Duration::ZERO));
        // What it says with no panel open is for the notice window.
        p.input("!tick 40");
        p.settle();
        p.close();
        until(&mut p, |p| !p.background.said.is_empty());
        assert!(p.take_said()[0].starts_with("echo 插件：tick "));
        p.end_all();
        assert!(stop.is_gone(Duration::ZERO) && p.running().is_empty());
        threads_end(&p, Duration::from_secs(5));
        p.resume();
        assert_eq!(p.running().len(), 1, "started again when the installer did not come to it");
        drop(p);
        gone(&data);
    }

    /// It crashes with its panel open: the panel says so, and it is started again; a summon has the new process.
    #[test]
    fn a_crash_is_shown_in_the_panel_and_the_plugin_started_again() {
        let data = echo("background-crash", KEPT);
        let mut p = begun(&data, Limits::default());
        open(&mut p, "echo !exit");
        assert_eq!(notice(&p).as_deref(), Some(EXITED.s()));
        until(&mut p, |p| p.background.list[0].crashes == 1 && p.running().len() == 1);
        assert!(p.is_open(), "the panel stays to say so");
        p.close();
        assert_eq!(p.running().len(), 1, "and closing it ends nothing");
        open(&mut p, "echo hello");
        assert_eq!(echoed(&p), "hello");
        assert!(p.take_said().is_empty());
        drop(p);
        gone(&data);
    }

    /// One that crashes each time is started again three times, then left; ten minutes of running clear the count, and so
    /// does the person.
    #[test]
    fn crashes_in_a_row_leave_a_plugin_stopped() {
        assert_eq!(RESTART_AFTER.map(|d| d.as_secs()), [1, 10, 60]);
        let data = temp_dir("background-crashes");
        install_kind(&data, "echo", &silent_program(), KEPT);
        let mut p = begun(&data, Limits { time_to_start: Duration::from_millis(20), ..Limits::default() });
        until(&mut p, |p| !p.background.said.is_empty());
        assert_eq!(p.take_said(), [format!("echo 插件：{LEFT_STOPPED}")]);
        assert_eq!((p.background.runs, p.running().len()), (4, 0));
        p.tend();
        assert_eq!(p.background.runs, 4, "nothing but the person starts it again");
        // Its thread ends a moment after it says that it is over, and counts as alive until then.
        threads_end(&p, Duration::from_secs(5));
        assert!(!p.busy());
        assert!(p.open_row(0, "echo").is_some());
        assert_eq!((p.background.runs, p.background.list[0].crashes), (5, 0));
        // As if it had run for long before it crashed.
        p.close();
        p.background.list[0].crashes = 3;
        assert_eq!(std::mem::take(&mut p.background.ran_well), RAN_WELL);
        p.take_news();
        until(&mut p, |p| p.background.runs == 6);
        assert_eq!(p.background.list[0].crashes, 1);
        // Its record says the same.
        let rows: Vec<u32> = p.take_news().into_iter().filter_map(|n| match n {
            News::Trouble(f) => match f.trouble {
                health::Trouble::Quit { row, .. } | health::Trouble::NotStarted { row, .. } => Some(row),
                _ => None,
            },
            _ => None,
        }).collect();
        assert_eq!(rows.first(), Some(&1));
        drop(p);
        gone(&data);
    }

    /// 结束 ends it, for as long as nobody opens it.
    #[test]
    fn one_ended_by_the_person_starts_when_the_person_opens_it() {
        let data = echo("background-end", KEPT);
        let mut p = begun(&data, Limits::default());
        open(&mut p, "echo");
        let stop = the(&p).0.clone();
        assert!(p.end_plugin("echo").closed && !p.is_open());
        soon("it ends by itself", || stop.is_gone(Duration::ZERO));
        assert_eq!(stop.exit_code(), Some(0));
        p.tend();
        assert!(p.running().is_empty());
        // Nor does an installer that did not start bring it back.
        p.end_all();
        p.resume();
        assert!(p.running().is_empty());
        open(&mut p, "echo hello");
        assert_eq!(echoed(&p), "hello");
        p.close();
        p.end_all();
        p.resume();
        assert_eq!(p.running().len(), 1, "one that ran is back");
        drop(p);
        gone(&data);
    }

    #[test]
    fn a_plugin_whose_gauges_have_no_room_is_not_told_of_a_showing() {
        let of = |each: &[(char, &[u8])]| fitting(each.iter().copied()).map(|(whose, g)| (whose, g.len())).collect::<Vec<_>>();
        assert_eq!(of(&[('a', &[1, 2]), ('b', &[]), ('c', &[3])]), [('a', 2), ('c', 1)]);
        assert_eq!(of(&[('a', &[0; 3]), ('b', &[0; 4]), ('c', &[0])]), [('a', 3), ('b', MAX_GAUGES - 3)]);
        assert_eq!(of(&[('a', &[0; MAX_GAUGES]), ('b', &[0])]), [('a', MAX_GAUGES)]);
    }

    /// What a plug-in shows in the input row stays when its panel closes, is made anew when the window comes up, and goes with
    /// its process, or when the person switches it off. One not made to shows nothing.
    #[test]
    fn a_gauge_stands_while_its_plugin_runs_and_is_told_of_each_showing() {
        // Gauges come with a wake and no result.
        let wait = |p: &mut Plugins, text: &str| {
            let t = Instant::now();
            while p.gauges().first().is_none_or(|g| g.text != text) {
                assert!(t.elapsed() < Duration::from_secs(20), "no {text}");
                std::thread::sleep(Duration::from_millis(5));
                p.poll();
            }
        };
        for kind in [r#","background":true,"gauges":true"#, KEPT] {
            let made_to = kind != KEPT;
            let data = echo("background-gauges", kind);
            let mut p = begun(&data, Limits::default());
            open(&mut p, "echo");
            p.input("!gauges 40");
            p.settle();
            let says = |p: &Plugins| p.gauges().iter().map(|g| (g.plugin.clone(), g.icon.is_some(), g.rings.len(), g.text.clone())).collect::<Vec<_>>();
            if !made_to {
                assert_eq!(says(&p), []);
                p.end_all();
                gone(&data);
                continue;
            }
            wait(&mut p, "40%");
            assert_eq!(says(&p), [("echo".to_string(), true, 1, "40%".to_string())]);
            p.close();
            p.shown();
            wait(&mut p, "39%");
            // Switched off, it is gone while the plug-in goes on, and back when switched on.
            let mut off = Installed::scan(&data, Limits::default());
            off.plugins[0].gauges = false;
            let run = p.background.list[0].run;
            p.replace(Box::new(off), HashMap::new());
            assert_eq!(says(&p), []);
            p.replace(Box::new(Installed::scan(&data, Limits::default())), HashMap::new());
            assert_eq!((says(&p).len(), p.background.list[0].run), (1, run), "the same process");
            p.end_plugin("echo");
            assert_eq!(says(&p), []);
            p.end_all();
            // One that was started with the program shows it before it was ever opened.
            std::fs::write(folder_in(&data).join("on-start.txt"), "gauges 7").unwrap();
            let mut p = begun(&data, Limits::default());
            wait(&mut p, "7%");
            assert!(!p.is_open());
            p.end_all();
            gone(&data);
        }
    }

    #[test]
    fn block_images_fail_individually_and_the_plugin_can_replace_them() {
        use super::super::mock::gradient_bmp;

        let data = echo("background-block-images", r#","background":true,"strip":true"#);
        let mut p = begun(&data, Limits::default());
        open(&mut p, "echo");
        for (bytes, expected) in
            [(b"not a picture".to_vec(), None), (Vec::new(), None), (gradient_bmp(MAX_STRIP_SIDE + 1, 1), None), (gradient_bmp(360, 360), Some((360, 360)))]
        {
            std::fs::write(folder_in(&data).join("strip.png"), bytes).unwrap();
            p.input("!blocks normal");
            p.settle();
            p.poll();
            let shown = p.strip().expect("the layout stays up even without a picture");
            assert!(shown.strip.layout.is_some());
            assert_eq!(shown.images[0].as_ref().map(Picture::size), expected);
            assert!(p.is_open());
        }
        p.end_all();
        gone(&data);
    }

    /// The echo program has a look of its own: around its gauge, in its settings and in a strip.
    #[test]
    fn a_picture_of_the_plugins_own_moves_where_it_was_sent_for() {
        let data = echo("own-moving", r#","settings":true,"background":true,"gauges":true,"strip":true"#);
        let mut p = begun(&data, Limits::default());
        p.open_own("echo", false);
        seen(&mut p, |p| shown(p).is_some());
        p.set_own("echo", "rings", Value::On(true));
        p.set_own("echo", "glow", Value::Chosen("dust".into()));
        seen(&mut p, |p| p.gauges().iter().any(|g| g.glow.is_some_and(|g| g.look == ft_plugin_core::protocol::GlowLook::Dust)));
        assert_eq!(p.gauges()[0].moving, None);
        p.set_own("echo", "glow", Value::Chosen("comet".into()));
        seen(&mut p, |p| p.gauges().iter().any(|g| g.moving.is_some()));
        let first = p.gauges()[0].moving.clone().unwrap();
        assert_eq!((first.light.size(), first.dark.as_ref().map(Picture::size), first.fps), ((96, 96), Some((96, 96)), 12));
        assert!(p.gauges()[0].glow.is_some(), "where it is not played");
        p.set_own("echo", "days", Value::Chosen("7".into()));
        p.shown();
        seen(&mut p, |p| p.gauges()[0].rings[0].value < 64);
        assert_eq!(p.gauges()[0].moving, Some(first), "the same picture is not made again");
        let Some((_, OwnNow::Here(page))) = p.own_now() else { panic!("they are open") };
        assert_eq!((page.page.moving().len(), page.pictures[0].as_ref().map(Picture::size)), (2, Some((96, 96))));
        open(&mut p, "echo !moving");
        seen(&mut p, |p| p.strip().is_some());
        assert_eq!(p.strip().unwrap().images.iter().map(|i| i.as_ref().map(Picture::size)).collect::<Vec<_>>(), [Some((96, 96)); 2]);
        p.end_all();
        drop(p);
        let mut p = begun(&data, Limits::default());
        seen(&mut p, |p| p.gauges().iter().any(|g| g.moving.is_some()));
        p.end_all();
        gone(&data);
    }

    #[test]
    fn pictures_are_made_once_for_each_way_they_are_cut() {
        let bmp = super::super::mock::gradient_bmp(8, 2);
        let (mut made, frames) = (Made::default(), |count| Some(Frames { count, fps: 9 }));
        made.keep(1);
        let mut of = |bytes: &[u8], frames| made.picture(0, bytes, (8, frames), "p");
        let whole = of(&bmp, None);
        assert_eq!((whole.as_ref().map(Picture::size), of(&bmp, None)), (Some((8, 2)), whole.clone()));
        let cut = of(&bmp, frames(4));
        assert_eq!((cut.as_ref().map(Picture::size), of(&bmp, frames(4))), (Some((2, 2)), cut.clone()));
        assert_eq!((of(&bmp, frames(3)), of(&[], frames(4))), (None, None));
        assert_eq!(of(&super::super::mock::gradient_bmp(9, 2), None), None, "larger than it may be");
        let moving = [Moving { index: 1, dark: None, frames: frames(4).unwrap() }];
        let sizes: Vec<_> = made.all(&[&bmp[..], &bmp[..]].concat(), &[bmp.len() as u32; 2], &moving, "p").iter().map(|p| p.as_ref().map(Picture::size)).collect();
        assert_eq!(sizes, [Some((8, 2)), Some((2, 2))]);
    }

    /// So does its strip, which is told what is done on it, as long as it still offers that.
    #[test]
    fn a_strip_stands_while_its_plugin_runs_and_tells_what_was_done_on_it() {
        let wait = |p: &mut Plugins, says: &str| {
            let t = Instant::now();
            while p.strip().is_none_or(|s| s.strip.text != says) {
                assert!(t.elapsed() < Duration::from_secs(20), "no {says}: {:?}", p.strip());
                std::thread::sleep(Duration::from_millis(5));
                p.poll();
            }
        };
        let press = |b: &str| Act::Pressed { button: b.into() };
        let data = echo("background-strip", r#","background":true,"strip":true"#);
        std::fs::create_dir_all(folder_in(&data)).unwrap();
        std::fs::write(folder_in(&data).join("on-start.txt"), "strip 歌\r\n").unwrap();
        let mut p = begun(&data, Limits::default());
        wait(&mut p, "");
        let shown = p.strip().unwrap();
        assert_eq!((shown.plugin.as_str(), shown.strip.title.as_str(), shown.picture.is_some()), ("echo", "歌", true));
        p.strip_did("echo", press("next"));
        wait(&mut p, "next");
        assert_eq!(p.strip().unwrap().picture, shown.picture, "the same picture is not made again");
        p.strip_did("other", press("back"));
        p.strip_did("echo", press("gone"));
        p.strip_did("echo", Act::ItemPressed { item: "two".into(), button: "go".into() });
        wait(&mut p, "two go");
        // With its panel open too, and not once the person switched it off.
        std::fs::write(folder_in(&data).join("on-open.txt"), "strip 另一首  \n").unwrap();
        open(&mut p, "echo");
        wait(&mut p, "");
        assert_eq!(p.strip().unwrap().strip.title, "另一首");
        p.strip_did("echo", Act::Sought { at: 7 });
        wait(&mut p, "at 7");
        p.close();
        let mut off = Installed::scan(&data, Limits::default());
        off.plugins[0].strip = false;
        p.replace(Box::new(off), HashMap::new());
        assert_eq!(p.strip(), None);
        p.replace(Box::new(Installed::scan(&data, Limits::default())), HashMap::new());
        assert!(p.strip().is_some());
        p.end_plugin("echo");
        assert_eq!(p.strip(), None);
        p.end_all();
        gone(&data);
    }

    /// 在后台运行 switched off with its panel open: it ends as that closes, and runs as any plug-in from then on. Switched on
    /// again with a panel open, it stays once that closed.
    #[test]
    fn the_switch_takes_effect_when_the_panel_closes() {
        let data = echo("background-switch", KEPT);
        let mut p = Plugins::scanned_with(app_scan(&data), quiet(), System::real());
        let switch = |p: &mut Plugins, on: bool| {
            let file = data.join(record::FILE);
            let mut record = install::read_record(&StdFs, &file).unwrap().unwrap();
            install::set_background(&StdFs, &data.join("plugins"), &mut record, &the_plugin(&data), on).unwrap();
            install::write_record(&StdFs, &file, &record).unwrap();
            assert!(p.rescan());
            assert!(!rescanned(p).closed);
        };
        assert!(p.running().is_empty());
        switch(&mut p, true);
        open(&mut p, "echo one");
        let stop = the(&p).0.clone();
        switch(&mut p, false);
        assert!(p.is_open() && !stop.is_gone(Duration::from_millis(100)), "not under the person's hands");
        p.close();
        soon("it ends with its panel", || stop.is_gone(Duration::ZERO));
        assert!(p.running().is_empty());
        open(&mut p, "echo two");
        assert_eq!((echoed(&p).as_str(), p.background.list.len()), ("two", 0), "its panel's alone");
        switch(&mut p, true);
        assert_eq!(p.running().len(), 1, "the one that has the panel");
        p.close();
        assert_eq!(p.background.list.len(), 1);
        soon("it runs", || the(&p).1);
        switch(&mut p, false);
        soon("with no panel open it ends at once", || !p.busy());
        assert!(p.running().is_empty());
        // Ended by the person while it was its panel's alone, but is to stay: not started for good either.
        open(&mut p, "echo three");
        switch(&mut p, true);
        assert!(p.end_plugin("echo").closed && p.running().is_empty());
        p.tend();
        assert!(p.running().is_empty());
        open(&mut p, "echo four");
        assert_eq!((echoed(&p).as_str(), p.background.list.len()), ("four", 1));
        drop(p);
        gone(&data);
    }

    /// The store changes nothing of one before it ended, which it does by itself, and the new one starts after.
    #[test]
    fn the_store_waits_for_one_in_the_background_to_end() {
        let data = echo("background-store", KEPT);
        let mut p = Plugins::scanned_with(app_scan(&data), quiet(), System::real());
        assert!(p.rescan());
        rescanned(&mut p);
        open(&mut p, "echo");
        let stop = the(&p).0.clone();
        let (out, ended) = p.withdraw("echo");
        assert!(out.closed && ended && stop.is_gone(Duration::ZERO));
        assert_eq!(stop.exit_code(), Some(0), "it was told, not stopped");
        p.tend();
        assert!(p.running().is_empty(), "not from the list as it was read");
        assert!(p.rescan());
        rescanned(&mut p);
        assert_eq!(p.running().len(), 1);
        // Switched off.
        std::fs::write(data.join("plugins").join(DISABLED_FILE), "echo").unwrap();
        assert!(p.rescan());
        rescanned(&mut p);
        assert!(p.running().is_empty());
        drop(p);
        gone(&data);
    }

    /// One with windows of its own opens no panel. It keeps what it saves, is told when it is chosen again, holds up an
    /// update while it runs, and is over when it says so; one that does not end well is spoken of.
    #[test]
    fn a_plugin_without_a_panel_runs_until_it_ends_itself() {
        let data = echo("own-window", OWN);
        let command = |c: &str| {
            std::fs::create_dir_all(folder_in(&data)).unwrap();
            std::fs::write(folder_in(&data).join("on-open.txt"), c).unwrap();
        };
        let mut p = begun(&data, Limits::default());
        assert!(p.running().is_empty(), "only the person starts it");
        command("save kept ;");
        assert_eq!(p.open_row(0, "echo").as_deref(), Some(""));
        assert!(!p.is_open() && p.busy() && p.panel_scene().is_none());
        let stop = the(&p).0.clone();
        let record = data.join(kept::FOLDER).join("echo.bin");
        soon("it saves", || record.exists());
        command("tick 1");
        assert!(p.open_row(0, "echo").is_some());
        until(&mut p, |p| !p.background.said.is_empty());
        assert_eq!(p.take_said(), ["echo 插件：tick 0"]);
        assert!(p.running().len() == 1 && !stop.is_gone(Duration::ZERO), "the same process");
        command("exit 0");
        assert!(p.open_row(0, "echo").is_some());
        until(&mut p, |p| p.running().is_empty());
        assert!(p.take_said().is_empty() && stop.exit_code() == Some(0));
        soon("nothing is left", || !p.busy());
        // Those that opened are the recent ones (REQ-92): not one that could not start.
        assert_eq!(p.take_opened(), [pin_key("echo"), pin_key("echo"), pin_key("echo")]);
        for (first, then, said, opened) in [("exit 0", None, None, 1), ("exit 3", None, Some(NOT_STARTED), 0), ("tick 0", Some("exit 3"), Some(EXITED), 1)] {
            command(first);
            assert!(p.open_row(0, "echo").is_some());
            if let Some(then) = then {
                soon("it is done with the first", || the(&p).1);
                command(then);
                assert!(p.open_row(0, "echo").is_some());
            }
            until(&mut p, |p| p.running().is_empty());
            assert_eq!(p.take_said(), Vec::from_iter(said.map(|s| format!("echo 插件：{s}"))), "{first} {then:?}");
            assert_eq!(p.take_opened().len(), opened, "{first} {then:?}");
        }
        command("tick 0");
        assert!(p.open_row(0, "echo").is_some());
        assert!(!p.end_plugin("echo").closed && p.running().is_empty());
        threads_end(&p, Duration::from_secs(5));
        drop(p);
        gone(&data);
    }

    /// One the person may have kept is as any with windows of its own until they say so, in its window or in 我的扩展, and says then
    /// how it is. Kept, it goes on with no window, where it holds up nothing, and with FinalTools' next start.
    #[test]
    fn one_that_may_stay_does_only_once_the_person_says_so() {
        let data = echo("may-stay", MAY);
        let command = |c: &str| {
            std::fs::create_dir_all(folder_in(&data)).unwrap();
            std::fs::write(folder_in(&data).join("on-open.txt"), c).unwrap();
        };
        let open = |p: &mut Plugins, c: &str| {
            command(c);
            assert!(p.open_row(0, "echo").is_some());
        };
        let said = |p: &mut Plugins, line: &str| {
            until(p, |p| !p.background.said.is_empty());
            assert_eq!(p.take_said(), [format!("echo 插件：{line}")]);
        };
        // What the window does with what is asked for in the plug-in.
        let asked = |p: &mut Plugins, on: bool| {
            until(p, |p| !p.background.asks.is_empty());
            assert_eq!(p.take_asks().iter().map(|a| (a.plugin.id.as_str(), a.on)).collect::<Vec<_>>(), [("echo", on)]);
        };
        let set = |p: &mut Plugins, on: bool| {
            let file = data.join(record::FILE);
            let mut record = install::read_record(&StdFs, &file).unwrap().unwrap();
            install::set_background(&StdFs, &data.join("plugins"), &mut record, &the_plugin(&data), on).unwrap();
            install::write_record(&StdFs, &file, &record).unwrap();
            assert!(p.rescan());
            assert!(!rescanned(p).closed);
        };
        let mut p = Plugins::scanned_with(app_scan(&data), quiet(), System::real());
        assert!(p.rescan());
        rescanned(&mut p);
        assert!(p.running().is_empty(), "not before they say so");
        open(&mut p, "stays");
        said(&mut p, "Some(false)");
        // It could not be written down, or is so already: it is told how it is.
        open(&mut p, "stay on");
        asked(&mut p, true);
        assert!(p.rescan());
        rescanned(&mut p);
        said(&mut p, "told false");
        open(&mut p, "stay on");
        asked(&mut p, true);
        set(&mut p, true);
        said(&mut p, "told true");
        assert!(p.busy(), "its window is up");
        open(&mut p, "close");
        soon("with no window it holds up nothing", || !p.busy());
        assert_eq!(p.running().len(), 1);
        // A window from its icon in the taskbar, which the program did not open.
        open(&mut p, "opened 200");
        soon("the first is gone", || !p.busy());
        soon("the other is up", || p.busy());
        // Turned off with that up: it ends with it, not before.
        set(&mut p, false);
        said(&mut p, "told false");
        assert_eq!(p.running().len(), 1);
        open(&mut p, "close");
        until(&mut p, |p| p.running().is_empty());
        assert!(p.take_said().is_empty());
        // Turned on in 我的扩展 while it does not run, it starts, and off again it ends at once.
        set(&mut p, true);
        assert_eq!(p.running().len(), 1);
        soon("it is at rest", || !p.busy());
        set(&mut p, false);
        assert!(p.running().is_empty());
        set(&mut p, true);
        drop(p);
        let mut p = begun(&data, Limits::default());
        assert_eq!(p.running().len(), 1, "with FinalTools, from then on");
        open(&mut p, "stays");
        said(&mut p, "Some(true)");
        drop(p);
        gone(&data);
    }

    /// The person sets it and closes the window at once: the process waits for what came of it, hears it, and goes on or ends as
    /// that says. What they set holds though the process is gone before anyone looked at it.
    #[test]
    fn what_is_set_just_before_the_window_closes_is_kept_and_answered() {
        let data = echo("may-stay-at-once", MAY);
        let file = data.join(record::FILE);
        let command = |c: &str| {
            std::fs::create_dir_all(folder_in(&data)).unwrap();
            std::fs::write(folder_in(&data).join("on-open.txt"), c).unwrap();
        };
        let write = |on: bool| {
            let mut record = install::read_record(&StdFs, &file).unwrap().unwrap();
            install::set_background(&StdFs, &data.join("plugins"), &mut record, &the_plugin(&data), on).unwrap();
            install::write_record(&StdFs, &file, &record).unwrap();
        };
        // Asked, and the window closed; what is asked is taken once both came.
        let set_and_close = |p: &mut Plugins, on: bool| {
            command(if on { "stay on" } else { "stay off" });
            assert!(p.open_row(0, "echo !close").is_some());
            until(p, |p| !p.background.asks.is_empty());
            std::thread::sleep(Duration::from_millis(300));
            assert_eq!((p.poll().is_some_and(|o| o.closed), p.running().len(), p.busy()), (false, 1, true), "it waits for the answer");
            assert_eq!(p.take_asks().iter().map(|a| a.on).collect::<Vec<_>>(), [on]);
        };
        let said = |p: &mut Plugins, line: &str| {
            until(p, |p| !p.background.said.is_empty());
            assert_eq!(p.take_said(), [format!("echo 插件：{line}")]);
        };
        let read = |p: &mut Plugins| {
            assert!(p.rescan());
            rescanned(p);
        };
        let mut p = Plugins::scanned_with(app_scan(&data), quiet(), System::real());
        read(&mut p);
        // It could not be written down.
        set_and_close(&mut p, true);
        // A look at the list from before says nothing yet.
        p.tend();
        read(&mut p);
        said(&mut p, "told false");
        until(&mut p, |p| p.running().is_empty());
        // On and at once off again: in the only list that is read it is as it was told last, and it is told all the same.
        set_and_close(&mut p, true);
        write(true);
        set_and_close(&mut p, false);
        write(false);
        read(&mut p);
        said(&mut p, "told false");
        until(&mut p, |p| p.running().is_empty());
        // It could.
        set_and_close(&mut p, true);
        write(true);
        read(&mut p);
        said(&mut p, "told true");
        soon("it goes on, at rest", || !p.busy());
        assert_eq!(p.running().len(), 1);
        // As it is already.
        set_and_close(&mut p, true);
        read(&mut p);
        said(&mut p, "told true");
        set_and_close(&mut p, false);
        write(false);
        read(&mut p);
        said(&mut p, "told false");
        until(&mut p, |p| p.running().is_empty());
        // It asks, and quits before anyone looks.
        command("stay on");
        assert!(p.open_row(0, "echo !exit 0").is_some());
        until(&mut p, |p| p.running().is_empty());
        // The list from before does not let it be forgotten.
        p.tend();
        assert_eq!(p.take_asks().iter().map(|a| (a.plugin.id.as_str(), a.on)).collect::<Vec<_>>(), [("echo", true)]);
        p.tend();
        write(true);
        read(&mut p);
        assert!(p.running().is_empty(), "it is kept from the next time it is opened, and not started for this");
        read(&mut p);
        assert!(p.running().is_empty() && p.take_said().is_empty());
        write(false);
        read(&mut p);
        // The store takes it out, or puts another in its place: what was asked goes with it.
        command("stay on");
        assert!(p.open_row(0, "echo").is_some());
        until(&mut p, |p| !p.background.asks.is_empty());
        assert!(p.withdraw("echo").1 && p.take_asks().is_empty());
        drop(p);
        gone(&data);
    }

    /// It ends itself where the person has it end, and is not started again by itself then, nor after a crash. One nobody saw goes
    /// without a word: it says so itself when it is opened next.
    #[test]
    fn one_that_may_stay_is_not_started_again_by_itself() {
        let data = echo("may-stay-ends", MAY);
        let file = data.join(record::FILE);
        let mut record = Record::default();
        install::set_background(&StdFs, &data.join("plugins"), &mut record, &the_plugin(&data), true).unwrap();
        // Of a folder made here, which the person let run.
        if let Ok(Ok(was)) = install::read_record(&StdFs, &file) {
            let mark = record.settings("echo");
            record = was;
            let s = record.plugins.entry("echo".into()).or_default();
            (s.background, s.install) = (mark.background, mark.install);
        }
        install::write_record(&StdFs, &file, &record).unwrap();
        let mut p = begun(&data, Limits::default());
        assert_eq!(p.running().len(), 1);
        std::fs::create_dir_all(folder_in(&data)).unwrap();
        for (command, said) in [("leaves 100 0", None), ("leaves 100 3", None), ("exit 0", None), ("exit 3", Some(NOT_STARTED))] {
            std::fs::write(folder_in(&data).join("on-open.txt"), command).unwrap();
            // Whether it runs or not, this opens it.
            assert!(p.open_row(0, "echo").is_some());
            assert_eq!(p.running().len(), 1);
            until(&mut p, |p| p.running().is_empty());
            assert_eq!(p.take_said(), Vec::from_iter(said.map(|s| format!("echo 插件：{s}"))), "{command}");
            p.replace(Box::new(Installed::scan(&data, Limits::default())), HashMap::new());
            assert!(p.running().is_empty(), "{command}: it stays ended");
        }
        drop(p);
        gone(&data);
    }

    /// What follows the keyword reaches one with windows of its own too, after it is opened: in the process that starts for
    /// it, and in the one that runs.
    #[test]
    fn what_is_typed_after_the_keyword_reaches_a_plugin_without_a_panel() {
        for kind in [OWN, r#","panel":false,"background":true"#] {
            let data = echo("own-window-words", kind);
            let mut p = begun(&data, Limits::default());
            for _ in 0..2 {
                assert_eq!(p.open_row(0, "echo !tick 1").as_deref(), Some("!tick 1"));
                assert!(!p.is_open());
                until(&mut p, |p| !p.background.said.is_empty());
                assert_eq!(p.take_said(), ["echo 插件：tick 0"], "{kind}");
                assert_eq!(p.running().len(), 1, "the same process");
            }
            drop(p);
            gone(&data);
        }
    }

    /// One kept in the background that has windows of its own holds up an update from when it is opened until it says that it is
    /// done, and goes on after.
    #[test]
    fn one_kept_with_windows_of_its_own_rests_when_it_says_so() {
        let data = echo("background-window", r#","panel":false,"background":true"#);
        let command = |c: &str| {
            std::fs::create_dir_all(folder_in(&data)).unwrap();
            std::fs::write(folder_in(&data).join("on-open.txt"), c).unwrap();
        };
        let mut p = begun(&data, Limits::default());
        soon("it runs, with nothing open", || !p.busy());
        let stop = the(&p).0.clone();
        command("tick 0");
        assert!(p.open_row(0, "echo").is_some());
        soon("it is done with the open", || the(&p).1);
        assert!(p.busy() && p.in_use("echo"), "the person may have work in its window");
        command("close");
        assert!(p.open_row(0, "echo").is_some());
        soon("it said that it is done", || !p.busy());
        assert!(p.running().len() == 1 && !stop.is_gone(Duration::ZERO), "the same process goes on");
        drop(p);
        gone(&data);
    }

    /// What is on its way to a plug-in counts as work from when it is sent, before its thread has taken it up.
    #[test]
    fn a_call_not_taken_up_yet_holds_up_an_update() {
        let runtime = || Box::new(Walkers(vec![Plugin { background: true, ..plugin("p", &["p"]) }], u64::MAX, Arc::default())) as Box<dyn Runtime>;
        let (mut p, tasks) = Plugins::stepped(runtime(), System::real(), Some(Arc::new(runtime)));
        p.rescan();
        run_dry(&mut p, &tasks, &mut |_, _| {});
        assert!(p.running().len() == 1 && !p.busy());
        p.set_dark(true);
        assert!(p.busy(), "its look");
        run_dry(&mut p, &tasks, &mut |_, _| {});
        assert!(!p.busy());
        assert!(p.open_row(0, "p").is_some());
        run_dry(&mut p, &tasks, &mut |_, _| {});
        p.close();
        assert!(!p.is_open() && p.busy(), "its panel's end");
        run_dry(&mut p, &tasks, &mut |_, _| {});
        assert!(!p.busy());
        p.quit_all();
        run_dry(&mut p, &tasks, &mut |_, _| {});
    }

    /// Looks at what came until `done`: a page is news that waits for the window and is in no queue.
    fn seen(p: &mut Plugins, done: impl Fn(&Plugins) -> bool) {
        let t = Instant::now();
        while !done(p) {
            assert!(t.elapsed() < Duration::from_secs(20), "{:?}", p.own_now());
            std::thread::sleep(Duration::from_millis(5));
            p.poll();
        }
    }

    fn shown(p: &Plugins) -> Option<Arc<ft_plugin_core::settings::Page>> {
        match p.own_now()?.1 {
            OwnNow::Here(own) => Some(own.page.clone()),
            _ => None,
        }
    }

    fn is_on(p: &Plugins) -> bool {
        matches!(shown(p).and_then(|page| page.row("rings").cloned()).map(|r| r.kind), Some(ft_plugin_core::settings::Kind::Switch { on: true }))
    }

    /// A process is there for the settings, which the panel comes and goes beside, and goes with the last of the two.
    #[test]
    fn settings_open_in_a_process_of_their_own_which_the_panel_shares() {
        let data = echo("own-settings", r#","settings":true"#);
        let mut p = begun(&data, Limits::default());
        assert!(p.running().is_empty(), "nobody looks at them");
        p.open_own("echo", false);
        assert_eq!(p.own_now(), Some(("echo".into(), OwnNow::Coming)));
        seen(&mut p, |p| shown(p).is_some());
        assert!(p.runs_for_own("echo") && p.in_use("echo") && p.busy());
        let stop = the(&p).0.clone();
        p.open_own("echo", false);
        p.set_own("echo", "rings", Value::On(true));
        seen(&mut p, is_on);
        assert!(p.take_opened().is_empty(), "to look at its settings is not to open it");
        open(&mut p, "echo hello");
        assert_eq!(p.take_opened(), [pin_key("echo")]);
        assert!(echoed(&p) == "hello" && !p.runs_for_own("echo"), "it has a panel too");
        p.close();
        p.set_own("echo", "days", Value::Chosen("7".into()));
        // What was set last is not lost with the page that goes right after.
        p.close_own();
        assert!(p.own_now().is_none());
        soon("it had nothing else to run for", || stop.is_gone(Duration::ZERO));
        assert!(p.running().is_empty());
        let kept = std::fs::read_to_string(folder_in(&data).join("settings.txt")).unwrap();
        assert!(kept.contains("rings=true\n") && kept.contains("days=7\n"), "{kept}");
        // The other way about: opened for its panel, it stays for the settings.
        open(&mut p, "echo");
        let stop = the(&p).0.clone();
        p.open_own("echo", false);
        p.close();
        seen(&mut p, is_on);
        assert!(!stop.is_gone(Duration::ZERO));
        p.open_own("another", false);
        soon("another plug-in's page is shown", || stop.is_gone(Duration::ZERO));
        drop(p);
        gone(&data);
    }

    /// A page that came after the person had looked away is not left lying: the next one would come without a wake, and nobody
    /// would fetch it. And one on its way out for a panel's process saves nothing any more.
    #[test]
    fn a_page_nobody_took_does_not_keep_the_next_from_being_seen() {
        let data = echo("own-stale", r#","settings":true,"background":true"#);
        let mut p = begun(&data, Limits::default());
        p.open_own("echo", false);
        seen(&mut p, |p| shown(p).is_some());
        let status = p.background.list.iter().find_map(|r| if let State::Runs { status, .. } = &r.state { Some(status.clone()) } else { None }).unwrap();
        let lies = || status.own.lock().unwrap().is_some();
        p.set_own("echo", "rings", Value::On(true));
        soon("a page nobody has taken yet", lies);
        p.close_own();
        assert!(!lies(), "it goes with them");
        *status.own.lock().unwrap() = Some((0, Arc::new(OwnPage::new(Arc::default(), Vec::new()))));
        p.open_own("echo", false);
        assert!(status.own.lock().unwrap().as_ref().is_none_or(|(session, _)| *session != 0), "one that came later goes as they open");
        seen(&mut p, |p| shown(p).is_some());
        assert_ne!(p.edited["echo"].load(Ordering::SeqCst), 0);
        p.close_own();
        let index = p.runtime.plugins().iter().position(|p| p.id == "echo").unwrap();
        p.start_background(index, 0, &Arc::default(), 0, For::Itself).unwrap();
        assert_eq!(p.edited["echo"].load(Ordering::SeqCst), 0, "another process is there for something else");
        drop(p);
        gone(&data);
    }

    #[test]
    fn settings_say_that_their_process_is_over() {
        let data = echo("own-over", r#","settings":true,"background":true"#);
        let mut p = begun(&data, Limits::default());
        p.open_own("echo", false);
        seen(&mut p, |p| shown(p).is_some());
        assert!(!p.runs_for_own("echo"), "it is kept");
        let first = the(&p).0.clone();
        // It crashes, which they say, and they are there again with the next process.
        p.background.waits = [Duration::from_millis(300); 3];
        open(&mut p, "echo !exit");
        seen(&mut p, |p| shown(p).is_none());
        assert_eq!(p.own_now(), Some(("echo".into(), OwnNow::Gone(EXITED.to_string()))));
        p.close();
        seen(&mut p, |p| shown(p).is_some());
        assert!(first.is_gone(Duration::ZERO));
        // Looked at while it waits to be started again, and then the person opens its panel, which starts it now.
        p.background.waits = [Duration::from_secs(60); 3];
        open(&mut p, "echo !exit");
        seen(&mut p, |p| shown(p).is_none());
        p.close();
        p.close_own();
        p.open_own("echo", false);
        assert_eq!(p.own_now(), Some(("echo".into(), OwnNow::Coming)));
        open(&mut p, "echo hello");
        seen(&mut p, |p| shown(p).is_some());
        p.close();
        p.end_plugin("echo");
        assert!(matches!(p.own_now(), Some((_, OwnNow::Gone(_)))));
        p.close_own();
        p.open_own("echo", false);
        assert!(matches!(p.own_now(), Some((_, OwnNow::Gone(_)))), "looking at them starts nothing the person ended");
        p.open_own("echo", true);
        seen(&mut p, |p| shown(p).is_some());
        // The store takes it away, and the page asks again once it is back.
        assert!(p.withdraw("echo").1 && p.own_now().is_none());
        p.open_own("echo", false);
        assert!(p.own_now().is_none(), "not from the list as it was read");
        drop(p);
        gone(&data);
    }

    /// One that waits to be started again is not any more once it is not kept: the page is told, and asks for its settings anew.
    #[test]
    fn settings_do_not_wait_for_one_that_is_kept_no_more() {
        let data = echo("own-switch", r#","settings":true,"background":true"#);
        let mut p = Plugins::scanned_with(app_scan(&data), quiet(), System::real());
        assert!(p.rescan());
        rescanned(&mut p);
        p.background.waits = [Duration::from_secs(60); 3];
        open(&mut p, "echo !exit");
        seen(&mut p, |p| p.background.list.iter().any(|r| matches!(r.state, State::Waits)));
        p.close();
        p.open_own("echo", false);
        assert_eq!(p.own_now(), Some(("echo".into(), OwnNow::Coming)));
        let file = data.join(record::FILE);
        let mut record = install::read_record(&StdFs, &file).unwrap().unwrap_or_default();
        install::set_background(&StdFs, &data.join("plugins"), &mut record, &the_plugin(&data), false).unwrap();
        install::write_record(&StdFs, &file, &record).unwrap();
        p.own_news = false;
        assert!(p.rescan());
        rescanned(&mut p);
        assert!(p.own_now().is_none() && p.background.list.is_empty());
        p.open_own("echo", false);
        seen(&mut p, |p| shown(p).is_some());
        drop(p);
        gone(&data);
    }

    /// What the walk's processes did wrong or have open, by their numbers.
    #[derive(Default)]
    struct Seen {
        started: usize,
        /// Told to end, or over.
        ended: usize,
    }

    /// A process of the walk: it checks that what it is told is in order, and does something at random.
    struct Walker {
        rng: Rng,
        open: bool,
        alone: bool,
        /// Which time its settings are open.
        own: Option<u32>,
        saves: Vec<RequestId>,
        next: u32,
        seen: Arc<Mutex<Seen>>,
    }

    impl Walker {
        fn does(&mut self) -> Result<Vec<Action>, Fault> {
            if self.rng.chance(6) {
                return Err([Fault::Exited, Fault::Time, Fault::Host(ft_plugin_host::Fault::Order)][self.rng.below(3) as usize].clone());
            }
            let mut out = Vec::new();
            if self.rng.chance(30) {
                out.push(Action::Notify { text: "n".into(), level: Level::Info });
            }
            if let Some(session) = self.own {
                out.push(Action::Settings { session, page: Arc::default(), pictures: Arc::from(&[][..]) });
            }
            if (self.open || self.own.is_some()) && self.rng.chance(20) {
                self.next += 1;
                self.saves.push(RequestId(self.next));
                out.push(Action::Save { request: RequestId(self.next), bytes: vec![1] });
            }
            if self.open {
                out.push(Action::Ui(Tree { root: node("root", Kind::Divider) }));
                if self.rng.chance(5) {
                    self.open = false;
                    out.push(Action::Close);
                }
            }
            Ok(out)
        }
    }

    impl Drop for Walker {
        fn drop(&mut self) {
            self.seen.lock().unwrap().ended += 1;
        }
    }

    impl Running for Walker {
        fn open(&mut self, _: Option<u32>, _: Option<ft_plugin_host::Record>) -> Result<Vec<Action>, Fault> {
            assert!(!self.open || self.alone, "a panel opened over another");
            self.open = true;
            self.does()
        }
        fn leave(&mut self) -> Result<Vec<Action>, Fault> {
            self.open = false;
            self.does()
        }
        fn input(&mut self, _: &str) -> Result<Vec<Action>, Fault> {
            // One with windows of its own may have said just now that it is done: its session passes that text over.
            assert!(self.open || self.alone, "typed into no panel");
            self.does()
        }
        fn event(&mut self, _: pui::Event) -> Result<Vec<Action>, Fault> {
            self.does()
        }
        fn drop_files(&mut self, _: &str, _: Vec<Dropped>) -> Result<Vec<Action>, Fault> {
            self.does()
        }
        fn file_read(&mut self, _: RequestId, _: FileOutcome, _: Vec<u8>) -> Result<Vec<Action>, Fault> {
            self.does()
        }
        fn written(&mut self, _: RequestId, _: Result<PathBuf, WriteOutcome>) -> Result<Vec<Action>, Fault> {
            self.does()
        }
        fn http(&mut self, _: RequestId, _: HttpOutcome, _: Vec<u8>) -> Result<Vec<Action>, Fault> {
            self.does()
        }
        fn saved(&mut self, request: RequestId, _: SaveOutcome) -> Result<Vec<Action>, Fault> {
            let at = self.saves.iter().position(|r| *r == request).expect("an answer to a save it made, once");
            self.saves.remove(at);
            self.does()
        }
        fn close(&mut self) -> Result<Vec<Action>, Fault> {
            (self.open, self.own) = (false, None);
            Ok(Vec::new())
        }
        fn open_settings(&mut self, session: u32, _: Option<ft_plugin_host::Record>) -> Result<Vec<Action>, Fault> {
            assert_eq!(self.own.replace(session), None, "opened over others");
            self.does()
        }
        fn set(&mut self, _: &str, _: Value) -> Result<Vec<Action>, Fault> {
            assert!(self.own.is_some(), "set with none open");
            self.does()
        }
        fn close_settings(&mut self) -> Result<Vec<Action>, Fault> {
            assert!(self.own.take().is_some(), "closed with none open");
            self.does()
        }
        fn picture(&self, _: PictureId) -> Option<Vec<u8>> {
            None
        }
        fn file(&self, _: FileId) -> Option<Dropped> {
            None
        }
    }

    struct Walkers(Vec<Plugin>, u64, Arc<Mutex<Seen>>);

    impl Runtime for Walkers {
        fn plugins(&self) -> &[Plugin] {
            &self.0
        }
        fn icon(&self, _: &str) -> Option<Vec<u8>> {
            None
        }
        fn opener(&self, _: &str) -> Option<Opener> {
            let (seed, seen, alone) = (self.1, self.2.clone(), !self.0[0].opens_panel());
            Some(Box::new(move |start: Start| {
                let n = {
                    let mut seen = seen.lock().unwrap();
                    seen.started += 1;
                    seen.started as u64
                };
                let mut w = Walker { rng: Rng(seed ^ (n << 32) | 1), open: false, alone, own: None, saves: Vec::new(), next: 0, seen };
                let first = if start.open { w.open(None, None)? } else { Vec::new() };
                Ok((Box::new(w) as Box<dyn Running>, first))
            }))
        }
    }

    /// Panels and settings opened and closed, crashes, 结束, the switch, the store and the turns of every loop, in an order a seeded
    /// generator picks. A process hears of one panel at a time, and of no more than it asked for; and once nothing is on its
    /// way an open panel and the settings that are open have an answer, and the plug-in runs once if it is to and not at all if it is not.
    #[test]
    fn no_interleaving_leaves_a_panel_waiting_or_a_process_too_many() {
        for trial in 0..600u64 {
            let seed = 0x9E37_79B9_7F4A_7C15 ^ (trial + 1).wrapping_mul(0x1000_0000_01B3);
            let (panel, settings) = (trial % 4 != 0, trial % 3 != 0);
            let seen: Arc<Mutex<Seen>> = Arc::default();
            let kept = Arc::new(AtomicBool::new(true));
            let runtime = {
                let (seen, kept) = (seen.clone(), kept.clone());
                move || Box::new(Walkers(vec![Plugin { panel, settings, background: kept.load(Ordering::SeqCst), ..plugin("p", &["p"]) }], seed, seen.clone())) as Box<dyn Runtime>
            };
            let (mut p, tasks) = Plugins::stepped(runtime(), System::real(), Some(Arc::new(runtime.clone())));
            let mut rng = Rng(seed);
            p.rescan();
            for _ in 0..60 {
                match rng.below(if settings { 13 } else { 10 }) {
                    0 | 1 if !p.is_open() => {
                        p.open_row(0, "p text");
                    }
                    0 | 1 => {
                        p.input("more");
                    }
                    2 => p.close(),
                    3 if rng.chance(30) => {
                        p.end_plugin("p");
                    }
                    4 if rng.chance(30) => {
                        kept.store(rng.chance(60), Ordering::SeqCst);
                        p.rescan();
                    }
                    5 if rng.chance(30) => {
                        p.withdraw("p");
                        p.rescan();
                    }
                    6 | 7 => {
                        let n = tasks.borrow().len();
                        if n > 0 {
                            turn_at(&tasks, rng.below(n as u64) as usize);
                        }
                    }
                    8 => p.set_dark(rng.chance(50)),
                    10 => p.open_own("p", rng.chance(30)),
                    11 => p.set_own("p", "row", Value::Pressed),
                    12 if rng.chance(50) => p.close_own(),
                    _ => {
                        p.poll();
                    }
                }
            }
            run_dry(&mut p, &tasks, &mut |_, _| {});
            p.tend();
            run_dry(&mut p, &tasks, &mut |_, _| {});
            p.poll();
            if let Some(o) = &p.open {
                assert!(o.busy == 0 && (o.tree.is_some() || o.notice.is_some()), "trial {trial}: a panel waits for ever");
            }
            let running = { let s = seen.lock().unwrap(); s.started - s.ended };
            assert_eq!(running, p.running().len(), "trial {trial}: a process nobody knows of, or none where one is said to be");
            assert!(running <= 1, "trial {trial}: {running} at once");
            let own = p.own_now().map(|(_, now)| now);
            assert_ne!(own, Some(OwnNow::Coming), "trial {trial}: settings wait for ever");
            assert!(!matches!(own, Some(OwnNow::Here(_))) || running == 1, "trial {trial}: settings of nobody");
            let to_run = p.runtime.plugins()[0].background;
            let left = p.background.list.iter().any(|r| matches!(r.state, State::Down));
            if to_run && !left && !p.is_open() {
                assert_eq!(running, 1, "trial {trial}: it is to run");
            }
            if panel && !to_run && !p.is_open() && own.is_none() {
                assert_eq!(running, 0, "trial {trial}: it runs for nothing");
            }
            p.quit_all();
            p.close();
            run_dry(&mut p, &tasks, &mut |_, _| {});
            assert!(p.running().is_empty() && !p.busy() && tasks.borrow().is_empty(), "trial {trial}: all of it ends");
        }
    }
}
