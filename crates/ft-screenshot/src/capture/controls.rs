//! Where the controls of other programs are, asked through UI Automation on a
//! thread of its own (SC-REQ-717, 720, 721). Only rectangles are read, and
//! only of what is on screen: no names, texts, values or types.
//!
//! A program answers when it likes, and some take many seconds. Nothing here
//! can break off such a call, so the thread is left behind with it, and the
//! program is not asked again for as long as it runs.
use super::{
    windows::{frame, Snapshot},
    DesktopRect,
};
use ft_shot_core::region::{exposed, Kind, Layout, Point, TopLevel};
use std::{
    ops::ControlFlow,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc, Arc, Mutex, MutexGuard,
    },
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::{CloseHandle, FILETIME, HWND, LPARAM, WPARAM},
    System::{
        Com::{
            CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
            COINIT_MULTITHREADED,
        },
        Threading::{
            GetCurrentProcessId, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        },
        Variant::VARIANT,
    },
    UI::{
        Accessibility::{
            AutomationElementMode_None, CUIAutomation8, IUIAutomation2, TreeScope_Descendants,
            UIA_BoundingRectanglePropertyId, UIA_IsOffscreenPropertyId,
        },
        WindowsAndMessaging::{GetWindowThreadProcessId, IsHungAppWindow, PostMessageW, WM_NULL},
    },
};

#[cfg(test)]
mod tests;

/// For everything since the trigger, and for a single window.
const LIMIT: Duration = Duration::from_secs(1);
/// Some programs prepare what they tell only when they are first asked.
const AGAIN: Duration = Duration::from_millis(300);

/// A process. Its number alone can come back for another one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Program {
    id: u32,
    started: u64,
}

// https://learn.microsoft.com/windows/win32/api/processthreadsapi/nf-processthreadsapi-getprocesstimes
fn program(h: HWND) -> Option<Program> {
    let mut id = 0;
    // SAFETY: plain queries. The handle is closed right after its one use.
    unsafe {
        if GetWindowThreadProcessId(h, Some(&mut id)) == 0 {
            return None;
        }
        let mut started = FILETIME::default();
        if let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id) {
            let [mut a, mut b, mut c] = [FILETIME::default(); 3];
            let _ = GetProcessTimes(process, &mut started, &mut a, &mut b, &mut c);
            let _ = CloseHandle(process);
        }
        let started = u64::from(started.dwHighDateTime) << 32 | u64::from(started.dwLowDateTime);
        Some(Program { id, started })
    }
}

#[derive(Default)]
struct Memory {
    /// Took too long once.
    slow: Vec<Program>,
    /// Answered before.
    known: Vec<Program>,
    /// Calls that have not come back, also those of earlier captures.
    open: Vec<(u64, Program, Instant)>,
    last: u64,
}

fn lock(memory: &Mutex<Memory>) -> MutexGuard<'_, Memory> {
    memory.lock().unwrap_or_else(|e| e.into_inner())
}

/// One window to ask about.
#[derive(Clone, Copy)]
struct Source {
    /// Its place in the list of the capture.
    index: usize,
    window: usize,
    program: Program,
    frame: DesktopRect,
}

enum Answer {
    Told(Vec<DesktopRect>),
    /// Gone, moved or unreadable.
    Nothing,
    /// Does not answer anyone at the moment.
    Hung,
}

#[derive(Default)]
struct Signals {
    stop: AtomicBool,
    /// Gets an empty message for every answer.
    wake: AtomicUsize,
}

/// Lives as long as the helper.
#[derive(Default)]
pub struct Reader {
    memory: Arc<Mutex<Memory>>,
}

/// The answers for one capture. Later ones are dropped with it.
pub struct Reading {
    answers: mpsc::Receiver<(usize, Vec<DesktopRect>)>,
    signals: Arc<Signals>,
}

impl Reading {
    /// Answers that a test gives.
    #[cfg(test)]
    pub fn given() -> (mpsc::Sender<(usize, Vec<DesktopRect>)>, Self) {
        let (sender, answers) = mpsc::channel();
        let signals = Arc::default();
        (sender, Self { answers, signals })
    }

    #[cfg(test)]
    pub fn stopped(&self) -> bool {
        self.signals.stop.load(Ordering::Acquire)
    }

    pub fn wake(&self, window: HWND) {
        self.signals
            .wake
            .store(window.0 as usize, Ordering::Release);
    }

    pub fn take(&self) -> impl Iterator<Item = (usize, Vec<DesktopRect>)> + '_ {
        self.answers.try_iter()
    }

    /// No window is begun after this.
    pub fn stop(&self) {
        self.signals.stop.store(true, Ordering::Release);
    }
}

impl Drop for Reading {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Reader {
    /// `began` is when the capture was triggered. Programs that are `ours` are
    /// left out. None if there is nobody to ask.
    pub fn start(
        &mut self,
        layout: &Layout,
        windows: &Snapshot,
        cursor: Option<Point>,
        began: Instant,
        ours: impl Fn(u32) -> bool,
    ) -> Option<Reading> {
        let Snapshot { list, handles } = windows;
        let own = unsafe { GetCurrentProcessId() };
        let sources = order(layout, list, cursor).into_iter().filter_map(|index| {
            let window = *handles.get(index)?;
            let program = program(window).filter(|p| p.id != own && !ours(p.id))?;
            Some(Source {
                index,
                window: window.0 as usize,
                program,
                frame: list[index].frame,
            })
        });
        self.ask(sources.collect(), began, System::connect)
    }

    fn ask<A: FnMut(&Source) -> Answer>(
        &mut self,
        mut sources: Vec<Source>,
        began: Instant,
        connect: impl FnOnce() -> Option<A> + Send + 'static,
    ) -> Option<Reading> {
        {
            let memory = &mut *lock(&self.memory);
            for (_, program, since) in &memory.open {
                if since.elapsed() > LIMIT && !memory.slow.contains(program) {
                    memory.slow.push(*program);
                }
            }
            sources.retain(|s| {
                let busy = memory
                    .open
                    .iter()
                    .any(|(_, program, _)| *program == s.program);
                !busy && !memory.slow.contains(&s.program)
            });
        }
        if sources.is_empty() {
            return None;
        }
        let (sender, answers) = mpsc::channel();
        let signals = Arc::new(Signals::default());
        let job = Job {
            began,
            memory: self.memory.clone(),
            signals: signals.clone(),
            sender,
        };
        let work = move || {
            if let Some(mut ask) = connect() {
                job.run(&sources, &mut ask);
            }
        };
        std::thread::Builder::new().spawn(work).ok()?;
        Some(Reading { answers, signals })
    }
}

/// The places of the windows that can be seen, the one under the cursor first.
fn order(layout: &Layout, windows: &[TopLevel], cursor: Option<Point>) -> Vec<usize> {
    let seen = exposed(layout, windows);
    let ordinary = |i: &usize| seen[*i] && matches!(windows[*i].kind, Kind::Window { .. });
    let mut order: Vec<_> = (0..windows.len()).filter(ordinary).collect();
    let under = cursor.and_then(|p| windows.iter().position(|w| w.frame.contains(p)));
    if let Some(at) = order.iter().position(|i| Some(*i) == under) {
        order[..=at].rotate_right(1);
    }
    order
}

struct Job {
    began: Instant,
    memory: Arc<Mutex<Memory>>,
    signals: Arc<Signals>,
    sender: mpsc::Sender<(usize, Vec<DesktopRect>)>,
}

impl Job {
    fn run(&self, sources: &[Source], ask: &mut impl FnMut(&Source) -> Answer) {
        let known = lock(&self.memory).known.clone();
        let mut again = Vec::new();
        for source in sources {
            let asked = Instant::now();
            match self.read(source, ask) {
                ControlFlow::Break(()) => return,
                ControlFlow::Continue(true) if !known.contains(&source.program) => {
                    again.push((source, asked, asked.elapsed()));
                }
                ControlFlow::Continue(_) => (),
            }
        }
        for (source, asked, took) in again {
            std::thread::sleep(AGAIN.saturating_sub(asked.elapsed()));
            // Not if it could not be used any more.
            if self.began.elapsed() + took < LIMIT && self.read(source, ask).is_break() {
                return;
            }
        }
    }

    /// Whether there was an answer. Breaks when the time is over or nobody
    /// waits any more.
    fn read(
        &self,
        source: &Source,
        ask: &mut impl FnMut(&Source) -> Answer,
    ) -> ControlFlow<(), bool> {
        if self.began.elapsed() >= LIMIT || self.signals.stop.load(Ordering::Acquire) {
            return ControlFlow::Break(());
        }
        let asked = Instant::now();
        let id = {
            let memory = &mut *lock(&self.memory);
            if memory.slow.contains(&source.program) {
                return ControlFlow::Continue(false);
            }
            memory.last += 1;
            memory.open.push((memory.last, source.program, asked));
            memory.last
        };
        let answer = ask(source);
        {
            let memory = &mut *lock(&self.memory);
            memory.open.retain(|(other, ..)| *other != id);
            if asked.elapsed() > LIMIT || matches!(answer, Answer::Hung) {
                if !memory.slow.contains(&source.program) {
                    memory.slow.push(source.program);
                }
                return ControlFlow::Continue(false);
            }
        }
        let Answer::Told(told) = answer else {
            return ControlFlow::Continue(false);
        };
        {
            let known = &mut lock(&self.memory).known;
            if !known.contains(&source.program) {
                known.push(source.program);
            }
        }
        if self.began.elapsed() >= LIMIT {
            return ControlFlow::Break(());
        }
        // An empty second answer does not take back the first.
        if !told.is_empty() {
            if self.sender.send((source.index, told)).is_err() {
                return ControlFlow::Break(());
            }
            let wake = self.signals.wake.load(Ordering::Acquire);
            if wake != 0 {
                // SAFETY: posts an empty message. A stale handle only fails.
                let _ = unsafe {
                    PostMessageW(Some(HWND(wake as *mut _)), WM_NULL, WPARAM(0), LPARAM(0))
                };
            }
        }
        ControlFlow::Continue(true)
    }
}

struct Com;
impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: made on this thread, after everything that needs it is gone.
        unsafe { CoUninitialize() };
    }
}

/// UI Automation itself. The fields are dropped in this order.
struct System {
    automation: IUIAutomation2,
    _com: Com,
}

impl System {
    // https://learn.microsoft.com/windows/win32/winauto/uiauto-threading
    fn connect() -> Option<impl FnMut(&Source) -> Answer> {
        // SAFETY: a thread that is used for nothing else.
        let system = unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().ok()?;
            let com = Com;
            let automation: IUIAutomation2 =
                CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok()?;
            // They end some calls early, but not one with many short steps.
            let _ = automation.SetConnectionTimeout(LIMIT.as_millis() as u32);
            let _ = automation.SetTransactionTimeout(LIMIT.as_millis() as u32);
            Self {
                automation,
                _com: com,
            }
        };
        Some(move |source: &Source| system.look(source))
    }

    fn look(&self, source: &Source) -> Answer {
        let window = HWND(source.window as *mut _);
        // SAFETY: a plain query.
        if unsafe { IsHungAppWindow(window) }.as_bool() {
            return Answer::Hung;
        }
        let there = || frame(window) == Some(source.frame);
        if !there() {
            return Answer::Nothing;
        }
        match self.controls(window) {
            Ok(told) if there() => Answer::Told(told),
            _ => Answer::Nothing,
        }
    }

    // https://learn.microsoft.com/windows/win32/winauto/uiauto-cachingforclients
    // https://learn.microsoft.com/windows/win32/api/uiautomationclient/nf-uiautomationclient-iuiautomationelement-findallbuildcache
    fn controls(&self, window: HWND) -> windows::core::Result<Vec<DesktopRect>> {
        // SAFETY: COM calls on the thread that made the object. Every result
        // is owned here and released before the thread ends.
        unsafe {
            let request = self.automation.CreateCacheRequest()?;
            request.AddProperty(UIA_BoundingRectanglePropertyId)?;
            request.SetAutomationElementMode(AutomationElementMode_None)?;
            let shown = self
                .automation
                .CreatePropertyCondition(UIA_IsOffscreenPropertyId, &VARIANT::from(false))?;
            let root = self.automation.ElementFromHandle(window)?;
            let found = root.FindAllBuildCache(TreeScope_Descendants, &shown, &request)?;
            let count = found.Length()?;
            let mut told = Vec::new();
            for i in 0..count {
                let r = found.GetElement(i)?.CachedBoundingRectangle()?;
                told.push(DesktopRect {
                    left: r.left,
                    top: r.top,
                    right: r.right,
                    bottom: r.bottom,
                });
            }
            Ok(told)
        }
    }
}
