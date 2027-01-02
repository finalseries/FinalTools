//! What a plug-in's process does and uses, for 运行状态 (04-preferences' REQ-461 to REQ-466): noted on the plug-in's own thread as
//! it happens, and read by the window.
//!
//! Nothing here has a clock of its own. One that rests is judged when its rest ends, when the input window comes up and while the
//! page shows, which is enough to say how it was: what it has at rest stays what it is until it does something.

use std::io::{ErrorKind, Read};
use std::os::windows::fs::OpenOptionsExt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use ft_common::health::{self, Climb, Course, Did, Event, Growth, Has, Job, Judged, Made, Moment, Most, Name, Over, Rest, State, Step, Trouble, Wrote, MB};
use ft_plugin_core::manifest::Plugin;
use ft_plugin_core::process::last_word;
use ft_win_common::usage::{self, Anatomy, Member, Reading};
use windows::Win32::Storage::FileSystem::FILE_SHARE_READ;

use super::background::{Resident, State as Stage};
use super::*;
use crate::shots::Sha256;

pub(in crate::app) fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Which plug-in it is, as a record says it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::app) struct Of {
    pub id: String,
    pub name: Name,
    pub version: String,
    /// The file name of its own program.
    pub program: String,
    /// The most it should have for itself at rest, in MB, where its author said so.
    pub memory: Option<u32>,
    /// It was the store that put this installation there, as far as was known when its process was started: only such a one is called by
    /// its name where another is told of (REQ-465 ③).
    pub listed: bool,
}

impl Of {
    pub fn plugin(p: &Plugin) -> Of {
        let program = Path::new(&p.entry).file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        Of { id: p.id.clone(), name: Name { zh: p.name_in("zh").to_string(), en: p.name_in("en").to_string() }, version: p.version.to_string(), program, memory: p.memory, listed: false }
    }

    /// That most, in bytes (REQ-462 ②).
    pub fn limit(&self) -> u64 {
        u64::from(self.memory.unwrap_or(health::COMMON)) * MB
    }
}

/// What a plug-in's process did and uses.
#[derive(Debug, Default)]
pub(super) struct Watch {
    of: Arc<Of>,
    /// Another for each process, in this run of the program.
    number: u64,
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    stop: Stop,
    started: Option<Instant>,
    words: Option<Words>,
    /// It got as far as running, and it is over: each is told once, and no end without a start.
    ran: bool,
    over: bool,
    /// When it failed, if it did, also by the clock, and what this program had then: the window may hear of it much later.
    failed: Option<(Instant, u64, Option<Has>)>,
    /// When what it did was forgotten last ([`Watch::forget`]), or this was made: a failure of before is none of its steps, however late it is heard of.
    forgotten: Option<Instant>,
    /// So much later it is for how long it rested.
    #[cfg(test)]
    ahead: Duration,
    /// How much more of the processor it had, as a test would have it.
    #[cfg(test)]
    worked: Duration,
    /// Its memory can't be read, as a test would have it.
    #[cfg(test)]
    unreadable: bool,
    /// It got as far as having nothing to do once.
    settled: bool,
    doing: Option<(Job, Instant)>,
    panel: bool,
    window: bool,
    /// Nobody looks at anything of it, and it has nothing to do: since when, once its time of the processor could be read.
    rests: bool,
    /// What came of its last rest, until it is told of or looked into.
    untold: Vec<Facts>,
    rest: Option<Rest>,
    judged: Option<Judged>,
    /// The processes it was judged by.
    each: Each,
    unread: bool,
    /// Since when its memory and its share of the processor are more than twice what they should be.
    memory: Option<u64>,
    processor: Option<u64>,
    /// Of this rest, what was told already, and as which events.
    told: (bool, bool),
    events: (Event, Event),
    course: Course,
    growth: Growth,
    /// What it was made of when it had just started.
    first: Option<Made>,
    /// The most it had at rest, until somebody took it, and when it was read last.
    highest: Most,
    /// How what it has goes from one rest to the next.
    climb: Climb,
}

impl std::fmt::Debug for Inner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Inner({:?})", self.doing)
    }
}

/// What a record says of a plug-in's process.
#[derive(Clone, Debug)]
pub(in crate::app) struct Facts {
    pub of: Arc<Of>,
    pub trouble: Trouble,
    /// Another than what was told before, or the same seen once more.
    pub event: Event,
    /// The most it had at rest until then, where that was not told yet.
    pub highest: Most,
    /// What grew, where its memory is the trouble.
    pub growth: Growth,
    pub made: Option<Made>,
    pub first: Option<Made>,
    pub processes: Each,
    pub course: Course,
    /// When what it did was forgotten last, or its watch began: all of this is of after that.
    pub since: Option<Instant>,
    /// When this was found, also in seconds since 1970.
    pub at: Instant,
    pub when: u64,
    /// When it wrote a text of its own as it failed ([`written`]), if it did.
    pub wrote: Option<Wrote>,
}

/// What the page shows of a process that runs.
#[derive(Clone, Debug, Default)]
pub(in crate::app) struct Seen {
    pub judged: Option<Judged>,
    pub rests: bool,
    pub doing: Option<Job>,
    pub panel: bool,
    pub window: bool,
    /// It rested long enough, and what it uses could not be read.
    pub unread: bool,
}

/// The error text of a plug-in's own, written by its development kit in the folder it works in.
pub(in crate::app) const SAID: &str = "crash.txt";

/// The most it may be.
const SAID_MOST: u64 = 16 * 1024;

/// What `file` says, and by what that is known again; of one longer than [`SAID_MOST`], the start and one byte more. Nobody writes to it while it is read, or it is not read.
pub(in crate::app) fn words_in(file: &Path) -> std::io::Result<(Wrote, Vec<u8>)> {
    let file = std::fs::File::options().read(true).share_mode(FILE_SHARE_READ.0).open(file)?;
    let at = file.metadata()?.modified()?.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
    let (mut bytes, mut sum) = (Vec::new(), Sha256::new()?);
    file.take(SAID_MOST + 1).read_to_end(&mut bytes)?;
    sum.add(&bytes)?;
    Ok((Wrote { at, sum: sum.finish()? }, bytes))
}

/// The text a plug-in may write as it fails. A process that ends with what it wrote says so in the text, with its number
/// ([`last_word`]).
pub(in crate::app) struct Words {
    file: PathBuf,
    /// What is there unchanged is an earlier process's, which may have had the same number. None where the file could not be read.
    at_start: Option<Option<Wrote>>,
}

impl Words {
    /// Of a plug-in that is about to be started in `folder`.
    pub fn before(folder: &Path) -> Words {
        let file = folder.join(SAID);
        let at_start = match words_in(&file) {
            Ok((wrote, _)) => Some(Some(wrote)),
            Err(e) if e.kind() == ErrorKind::NotFound => Some(None),
            Err(_) => None,
        };
        Words { file, at_start }
    }

    /// What was written of the failure process `pid` ended with. A text that does not say so is none of it: it may be about an error
    /// the plug-in went on after, or come from a development kit that did not say it yet. Nor is one that is too long: it may go on
    /// after what looks like its end.
    pub fn wrote(&self, pid: u32) -> Option<Wrote> {
        let at_start = self.at_start?;
        let (now, text) = words_in(&self.file).ok()?;
        (text.len() as u64 <= SAID_MOST && text.ends_with(last_word(pid).as_bytes()) && at_start != Some(now)).then_some(now)
    }
}

fn made(a: Anatomy) -> Made {
    Made { large: a.large, small: a.small, code: a.code, other: a.other, largest: a.largest, threads: a.threads, handles: a.handles, objects: a.objects }
}

/// Several processes as one.
fn together(all: impl Iterator<Item = Made>) -> Option<Made> {
    all.reduce(|a, b| {
        let mut largest = [a.largest, b.largest].concat();
        largest.sort_unstable_by(|a, b| b.cmp(a));
        largest.truncate(usage::LARGEST);
        Made { large: a.large + b.large, small: a.small + b.small, code: a.code + b.code, other: a.other + b.other, largest, threads: a.threads + b.threads, handles: a.handles + b.handles, objects: a.objects + b.objects }
    })
}

/// What the memory of these processes, as they were read, is made of; none when one of them could not be looked into.
pub(in crate::app) fn made_of(each: &[(Option<String>, Reading)]) -> Option<Made> {
    let all: Option<Vec<Made>> = each.iter().map(|(_, r)| usage::anatomy(r.pid, r.began).map(made)).collect();
    together(all?.into_iter())
}

/// Processes as they were read, with the file names of their programs.
pub(in crate::app) type Each = Vec<(Option<String>, Reading)>;

pub(in crate::app) fn each_of(all: &[Member]) -> Each {
    let name = |m: &Member| Some(m.program()?.file_name()?.to_string_lossy().into_owned());
    all.iter().filter_map(|m| Some((name(m), m.read()?))).collect()
}

/// These processes, each and as one; none when one of them cannot be read.
pub(in crate::app) fn sample(all: &[Member]) -> Option<(Each, Reading)> {
    let each = each_of(all);
    let sum = sum_of(all, &each)?;
    Some((each, sum))
}

/// All of these processes as one, of which `each` was read: none when one that runs is missing. The time it began is the first's.
pub(in crate::app) fn sum_of(all: &[Member], each: &[(Option<String>, Reading)]) -> Option<Reading> {
    if all.iter().any(|m| each.iter().all(|(_, r)| r.pid != m.pid()) && !m.is_gone()) {
        return None;
    }
    each.iter().map(|(_, r)| *r).reduce(|a, b| Reading { claimed: a.claimed + b.claimed, used: a.used + b.used, cpu: a.cpu + b.cpu, ..a })
}

/// What `call` is to the plug-in.
fn job_of(call: &Call) -> Job {
    match call {
        Call::Input(_) => Job::Input,
        Call::Ask { .. } => Job::Answer,
        Call::Event { .. } | Call::Strip(_) => Job::Press,
        Call::Drop { .. } => Job::Drop,
        Call::FileRead { .. } | Call::Written { .. } | Call::Http { .. } | Call::Saved { .. } | Call::Tool { .. } => Job::Reply,
        Call::Preview(_) | Call::PreviewOver => Job::Preview,
        Call::OwnOpen { .. } | Call::Set { .. } | Call::OwnClose => Job::Settings,
        Call::Open { .. } => Job::Opening,
        Call::Leave | Call::Close => Job::Closing,
        _ => Job::News,
    }
}

impl Watch {
    /// Of a process about to be started, after what the plug-in's earlier ones did (`before`, in which version).
    pub(super) fn new(plugin: &Plugin, listed: bool, before: Option<(String, Course)>) -> Watch {
        static LAST: AtomicU64 = AtomicU64::new(0);
        let of = Of { listed, ..Of::plugin(plugin) };
        let mut inner = Inner { forgotten: Some(Instant::now()), ..Inner::default() };
        if let Some((version, course)) = before {
            inner.course = course;
            if version != of.version {
                inner.course.push(Step::new(now(), None, Did::Updated, None));
            }
        }
        Watch { of: Arc::new(of), number: LAST.fetch_add(1, Ordering::Relaxed) + 1, inner: Mutex::new(inner) }
    }

    pub(super) fn of(&self) -> Arc<Of> {
        self.of.clone()
    }

    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Its process is being started; `stop` is the way to it.
    pub(super) fn starts(&self, stop: &Stop, works_in: Option<PathBuf>) {
        let (now, words) = (Instant::now(), works_in.map(|folder| Words::before(&folder)));
        let mut i = self.inner();
        (i.stop, i.started, i.words, i.doing) = (stop.clone(), Some(now), words, Some((Job::Starting, now)));
    }

    /// It started, and runs from here on.
    pub(super) fn began(&self) -> Option<News> {
        let mut i = self.inner();
        if i.over {
            return None;
        }
        i.ran = true;
        let has = i.stop.has();
        i.course.push(Step::new(now(), None, Did::Started, has));
        Some(News::did(self, Did::Started))
    }

    /// It is over: as it was told to, or ([`Did::Quit`]) for a failure.
    fn is_over(&self, did: Did) -> Option<News> {
        let mut i = self.inner();
        if std::mem::replace(&mut i.over, true) || !i.ran {
            return None;
        }
        let step = i.step_over(did);
        if !i.course.ends_with(Did::Quit) && !i.failed_before() {
            i.course.push(Step { has: None, ..step.clone() });
        }
        Some(News::Did(self.of(), step))
    }

    /// It failed just now.
    pub(super) fn fails(&self) {
        let when = (Instant::now(), now(), crate::app::health::main_has());
        self.inner().failed.get_or_insert(when);
    }

    /// It is about to be handed `call`, with its panel or a window of its own open or not until now: what it rested is over, and what came
    /// of that, if it is worth a record. It may have had no rest since the last one, which is done all the same.
    pub(super) fn takes(&self, call: &Call, panel: bool, window: bool, looks: &Looks) -> Option<(Vec<Facts>, mpsc::Sender<()>)> {
        let found = self.rested(window, looks);
        let mut i = self.inner();
        i.settles(panel, window, self.of.limit());
        i.doing = Some((job_of(call), Instant::now()));
        found
    }

    /// What it rested, if it did, is over: what came of that and is worth a record, looked into, and what says that it is told once it
    /// goes. Nobody judges it by that rest any more. Where it opened a `window` by itself, what it has by now is not what it had at rest,
    /// and only its time of the processor is judged.
    pub(super) fn rested(&self, window: bool, looks: &Looks) -> Option<(Vec<Facts>, mpsc::Sender<()>)> {
        {
            let mut i = self.inner();
            if !i.rests {
                return None;
            }
            // All of it at once, with no wait for anybody: nothing of what comes after is among it.
            let new = self.judge_now(&mut i, !window);
            i.untold = self.found(&i, new);
            i.stirs();
            if i.untold.is_empty() {
                return None;
            }
        }
        // It is told once: here, or as the program ends, by whoever is first.
        let (found, look) = {
            let mut looks = looks.lock().unwrap_or_else(PoisonError::into_inner);
            let found = self.untold();
            if found.is_empty() {
                return None;
            }
            let look = begins(&mut looks, found.clone());
            (found, look)
        };
        Some((looked_into(found), look))
    }

    /// What was found and nobody told of or looks into yet. To be asked with the looks held.
    fn untold(&self) -> Vec<Facts> {
        std::mem::take(&mut self.inner().untold)
    }

    /// What is to be told of it as nobody asks it any more, which is the end of its rest too: nothing is found in between, or after by
    /// its own thread. To be asked with the looks held.
    fn last(&self) -> [Vec<Facts>; 2] {
        let mut i = self.inner();
        let untold = std::mem::take(&mut i.untold);
        let new = self.judge_now(&mut i, true);
        let found = self.found(&i, new);
        i.stirs();
        [untold, found]
    }

    /// It has nothing to do just now, with its panel or a window of its own open or not. It `rests` when nobody looks at anything of
    /// it either. This is asked often: also each time it did something by itself. What came of a rest that ended so is as in
    /// [`Watch::takes`].
    pub(super) fn idles(&self, panel: bool, window: bool, rests: bool, looks: &Looks) -> Option<(Vec<Facts>, mpsc::Sender<()>)> {
        let found = if rests { None } else { self.rested(window, looks) };
        if self.idles_now(panel, window, rests) {
            // This takes a moment, for which nobody waits who asks how it is.
            let first = sample(&self.members()).and_then(|(each, _)| made_of(&each));
            self.inner().first = first;
        }
        found
    }

    fn members(&self) -> Vec<Member> {
        self.inner().stop.members()
    }

    /// Whether this is the first time.
    fn idles_now(&self, panel: bool, window: bool, rests: bool) -> bool {
        let mut i = self.inner();
        let i = &mut *i;
        if !i.settles(panel, window, self.of.limit()) && rests == i.rests {
            return false;
        }
        let first = !std::mem::replace(&mut i.settled, true);
        if rests && !i.rests {
            i.rests = true;
            (i.told, i.processor) = ((false, false), None);
            i.lies_down();
        }
        first
    }

    /// Judges it, if it rests long enough. What is newly wrong comes back for a record, as it is at this moment; its memory is still
    /// to be looked into ([`looked_into`]).
    pub(super) fn judge(&self) -> Vec<Facts> {
        let mut i = self.inner();
        let new = self.judge_now(&mut i, true);
        self.found(&i, new)
    }

    /// The judgement itself: whether its memory, if what it has is what it has at rest, and its time of the processor are newly wrong.
    /// Its time of the processor is judged also where its memory can't be read.
    fn judge_now(&self, i: &mut Inner, memory: bool) -> (bool, bool) {
        if i.rests && i.rest.is_none() {
            i.lies_down();
        }
        let clock = i.clock();
        if !i.rest.as_ref().is_some_and(|r| r.is_long(clock)) {
            return (false, false);
        }
        // Its time of the processor is of this moment; the rest takes longer to read.
        let ((cpu, clock, read), at) = Moment::of(|| (i.cpu(), i.clock(), i.sample()));
        let Some(rest) = i.rest.as_mut() else { return (false, false) };
        // What it was before says nothing of now.
        i.unread = read.is_none();
        let memory = memory && read.is_some();
        let (each, all) = read.unwrap_or_default();
        let has = Has { claimed: all.claimed, used: all.used };
        let mut judged = cpu.and_then(|cpu| rest.judge(clock, has, cpu, self.of.limit()));
        if memory {
            i.climb.read(has.claimed, clock);
        }
        if let Some(judged) = &mut judged {
            judged.climbed = i.climb.is_over(self.of.limit());
        }
        (i.judged, i.each) = (judged, each);
        i.unread |= judged.is_none();
        let Some(judged) = judged else { return (false, false) };
        let then = now();
        if memory {
            i.highest.read(judged.has.claimed, at);
            i.memory = (judged.memory == State::Unwell).then(|| i.memory.unwrap_or(then));
        }
        i.processor = (judged.processor.0 == State::Unwell).then(|| i.processor.unwrap_or(then.saturating_sub(judged.over.as_secs())));
        let bad = (if memory { i.memory.is_some() } else { i.told.0 }, i.processor.is_some());
        let new = (bad.0 && !i.told.0, bad.1 && !i.told.1);
        i.told = bad;
        if new.0 {
            i.events.0 = Event::new();
        }
        if new.1 {
            i.events.1 = Event::new();
        }
        new
    }

    /// Of the two that are wrong, those of `which`.
    fn found(&self, i: &Inner, which: (bool, bool)) -> Vec<Facts> {
        let event = |t: &Trouble| if matches!(t, Trouble::Memory { .. }) { &i.events.0 } else { &i.events.1 };
        i.troubles(which, self.of.limit()).into_iter().map(|t| Facts { processes: i.each.clone(), ..self.facts(i, t, event(&t).clone()) }).collect()
    }

    /// What it did until `then` is forgotten, and what stayed each time.
    fn forget(&self, then: Instant) {
        let mut i = self.inner();
        (i.course, i.growth, i.highest) = (i.course.since(then), i.growth.since(then), i.highest.since(then));
        i.forgotten = Some(then);
    }

    /// What is wrong with it just now, whether or not that was told (REQ-464 ①, before it is restarted).
    fn unwell(&self) -> Vec<Facts> {
        let found = {
            let mut i = self.inner();
            self.judge_now(&mut i, true);
            self.found(&i, (true, true))
        };
        looked_into(found)
    }

    /// It ended for `fault`, the `row`th time in a row.
    pub(super) fn ended(&self, fault: &Fault, row: u32) -> Option<Facts> {
        let mut i = self.inner();
        let code = i.stop.exit_code();
        let (at, when) = i.failed.map_or_else(|| (Instant::now(), now()), |(at, when, _)| (at, when));
        let ran = i.started.map_or(0, |s| at.saturating_duration_since(s).as_secs());
        let trouble = match fault {
            Fault::Cancelled => return None,
            Fault::Time => Trouble::Hung { job: i.doing.map(|(job, _)| job), ms: i.doing.map_or(0, |(_, since)| at.saturating_duration_since(since).as_millis() as u64) },
            // The host ended it otherwise, and that code is the host's.
            Fault::Launch(why) => Trouble::NotStarted { code: code.filter(|_| why == "Exited"), row },
            Fault::Exited => Trouble::Quit { code, ran, row, sent: false },
            Fault::Host(_) => Trouble::Quit { code: None, ran, row, sent: true },
        };
        if i.ran && !i.failed_before() {
            let step = i.step_over(Did::Quit);
            i.course.push(Step { has: None, ..step });
        }
        // One that was ended by the host wrote nothing about that.
        let itself = matches!(trouble, Trouble::Quit { sent: false, .. } | Trouble::NotStarted { code: Some(_), .. });
        let wrote = i.stop.pid().filter(|_| itself).zip(i.words.as_ref()).and_then(|(pid, words)| words.wrote(pid));
        Some(Facts { wrote, at, when, ..self.facts(&i, trouble, Event::new()) })
    }

    /// How long it ran since `then`, which is until it failed if it did.
    pub(super) fn ran_since(&self, then: Instant) -> Duration {
        self.inner().failed.map_or_else(Instant::now, |(at, ..)| at).saturating_duration_since(then)
    }

    fn facts(&self, i: &Inner, trouble: Trouble, event: Event) -> Facts {
        // What grows says nothing of why it ended.
        let growth = if matches!(trouble, Trouble::Memory { .. }) { i.growth.clone() } else { Growth::default() };
        Facts { of: self.of.clone(), trouble, event, highest: i.highest.clone(), growth, made: None, first: i.first.clone(), processes: Vec::new(), course: i.course.clone(), since: i.forgotten, at: Instant::now(), when: now(), wrote: None }
    }

    /// The most it had at rest since this was asked last.
    fn take_highest(&self) -> Option<(u64, Instant)> {
        std::mem::take(&mut self.inner().highest).get()
    }

    fn seen(&self) -> Seen {
        let i = self.inner();
        // Without its memory it is only known to be wrong.
        let judged = i.judged.filter(|j| !i.unread || j.processor.0 > State::Well);
        Seen { judged, rests: i.rests, doing: i.doing.map(|(job, _)| job), panel: i.panel, window: i.window, unread: i.unread }
    }

    /// What it did, each with how many times in a row.
    #[cfg(test)]
    pub(super) fn jobs(&self) -> Vec<(Job, u32)> {
        let steps = self.inner().course.with(&Course::default());
        steps.iter().filter_map(|s| if let Did::Done { job, times, .. } = s.did { Some((job, times)) } else { None }).collect()
    }

    #[cfg(test)]
    pub(super) fn rested_for(&self, long: Duration) {
        let mut i = self.inner();
        i.ahead += long;
    }
}

impl Inner {
    /// What it was doing is done, with its panel or a window of its own open or not now: whether anything of that is new.
    fn settles(&mut self, panel: bool, window: bool, limit: u64) -> bool {
        // What is read after that is none of its work.
        let over = self.doing.take().map(|(job, since)| (job, since.elapsed()));
        if over.is_none() && panel == self.panel && window == self.window {
            return false;
        }
        let (has, moment) = Moment::of(|| self.stop.has());
        let at = now();
        let mut add = |did| self.course.push(Step { at, who: None, did, has, moment });
        match (self.panel, panel) {
            (false, true) => add(Did::PanelOpened),
            (true, false) => add(Did::PanelClosed),
            _ => {}
        }
        match (self.window, window) {
            (false, true) => add(Did::WindowOpened),
            (true, false) => add(Did::WindowClosed),
            _ => {}
        }
        let done = over.filter(|(job, _)| !matches!(job, Job::Starting | Job::Opening | Job::Closing));
        if let Some((job, took)) = done {
            add(Did::Done { job, times: 1, ms: took.as_millis() as u64 });
        }
        if let Some((job, _)) = done.filter(|(job, _)| *job != Job::News) {
            self.growth.did(Over::Job(job), has.map(|has| has.claimed), moment);
        }
        if self.panel && !panel {
            self.growth.did(Over::Panel, has.map(|has| has.claimed), moment);
        }
        if self.window && !window {
            self.growth.did(Over::Window, has.map(|has| has.claimed), moment);
        }
        if let Some(has) = has {
            self.memory = (health::of_memory(has.used, limit) == State::Unwell).then(|| self.memory.unwrap_or(at));
        }
        (self.panel, self.window) = (panel, window);
        true
    }

    /// What it is for how long it rested.
    fn clock(&self) -> Instant {
        let now = Instant::now();
        #[cfg(test)]
        let now = now + self.ahead;
        now
    }

    fn cpu(&self) -> Option<Duration> {
        let cpu = self.stop.cpu();
        #[cfg(test)]
        let cpu = cpu.map(|cpu| cpu + self.worked);
        cpu
    }

    fn sample(&self) -> Option<(Each, Reading)> {
        #[cfg(test)]
        if self.unreadable {
            return None;
        }
        sample(&self.stop.members())
    }

    /// It failed before what it did was forgotten.
    fn failed_before(&self) -> bool {
        self.failed.zip(self.forgotten).is_some_and(|((at, ..), forgotten)| at <= forgotten)
    }

    /// That it is over, which was as it failed if it did, with what this program had then.
    fn step_over(&self, did: Did) -> Step {
        match self.failed {
            Some((at, when, has)) => Step { moment: at.into(), ..Step::new(when, None, did, has) },
            None => Step::new(now(), None, did, crate::app::health::main_has()),
        }
    }

    /// It rests from now on, if its time of the processor can be read; that is tried again otherwise.
    fn lies_down(&mut self) {
        let clock = self.clock();
        self.rest = self.cpu().map(|cpu| Rest::new(clock, cpu));
        self.unread = self.rest.is_none();
    }

    fn stirs(&mut self) {
        (self.rests, self.rest, self.judged, self.unread) = (false, None, None, false);
        self.each.clear();
    }

    fn troubles(&self, (memory, processor): (bool, bool), limit: u64) -> Vec<Trouble> {
        let Some(judged) = self.judged else { return Vec::new() };
        let mut all = Vec::new();
        if let Some(since) = self.memory.filter(|_| memory && judged.memory == State::Unwell) {
            all.push(Trouble::Memory { used: judged.has.used, limit, since });
        }
        if let Some(since) = self.processor.filter(|_| processor) {
            all.push(Trouble::Processor { share: judged.processor.1, over: judged.over.as_secs(), since });
        }
        all
    }
}

/// The same with what the memory of its processes is made of. This takes a moment, and nobody is to wait for it who only asks how the
/// plug-in is.
fn looked_into(found: Vec<Facts>) -> Vec<Facts> {
    // All of them are of one moment, and of the same processes.
    let Some(f) = found.first() else { return found };
    let made = made_of(&f.processes);
    found.into_iter().map(|f| Facts { made: made.clone(), ..f }).collect()
}

/// The looks into plug-ins' memory under way: each ends once what it found is told, as its sender goes. With what is told of one that
/// does not end in time.
pub(super) type Looks = Mutex<Vec<(mpsc::Receiver<()>, Vec<Facts>)>>;

fn begins(looks: &mut Vec<(mpsc::Receiver<()>, Vec<Facts>)>, plain: Vec<Facts>) -> mpsc::Sender<()> {
    let (look, ends) = mpsc::channel();
    looks.retain(|(l, _)| l.try_recv() == Err(mpsc::TryRecvError::Empty));
    looks.push((ends, plain));
    look
}

/// What the window hears of the plug-ins' processes.
#[derive(Clone, Debug)]
pub(in crate::app) enum News {
    /// Something a record about another part says too, as it was when it happened.
    Did(Arc<Of>, Step),
    /// Worth a record.
    Trouble(Box<Facts>),
    /// The most it had at rest since the last of these.
    Rested(Arc<Of>, u64, Instant),
}

impl News {
    /// The plug-in of `watch` did this just now.
    pub(super) fn did(watch: &Watch, did: Did) -> News {
        News::Did(watch.of(), Step::new(now(), None, did, crate::app::health::main_has()))
    }
}

/// How a plug-in stands that runs, or is to.
#[derive(Clone, Debug)]
pub(in crate::app) struct Stand {
    pub of: Arc<Of>,
    pub stage: Standing,
    /// The person is asked before it is ended or started again (REQ-463).
    pub asks: bool,
}

#[derive(Clone, Debug)]
pub(in crate::app) enum Standing {
    /// `number` is another for each process.
    Runs { number: u64, seen: Seen, members: Vec<Member>, cpu: Option<(Duration, Instant)> },
    /// It went wrong then, and is started again in a moment if it `waits`.
    Failed { trouble: Trouble, at: u64, waits: bool },
}

/// It is done with what it was asked, and has no window of its own.
fn rests(status: &Status) -> bool {
    status.is_idle() && !status.windows.load(Ordering::Acquire)
}

impl Plugins {
    /// The process of every plug-in that has one.
    fn watches(&self) -> impl Iterator<Item = (&Watch, &Plugin)> {
        let kept = self.background.list.iter().filter_map(|r| match &r.state {
            Stage::Runs { status, .. } => Some((&status.watch, &r.plugin)),
            _ => None,
        });
        kept.chain(self.panels_own())
    }

    /// That of the open panel, where it is nobody else's.
    fn panels_own(&self) -> Option<(&Watch, &Plugin)> {
        let open = self.open.as_ref().filter(|o| o.run == 0)?;
        Some((&open.calls.as_ref()?.status.watch, self.open_plugin()?))
    }

    /// What happened since this was asked last.
    pub(in crate::app) fn take_news(&mut self) -> Vec<News> {
        let mut news = std::mem::take(&mut *self.told.lock().unwrap_or_else(PoisonError::into_inner));
        news.append(&mut self.news);
        news
    }

    /// What the plug-ins did until `then` is in no record after this.
    pub(in crate::app) fn forget_done(&mut self, then: Instant) {
        self.courses.values_mut().for_each(|(_, course)| *course = course.since(then));
        self.watches().for_each(|(watch, _)| watch.forget(then));
    }

    /// The most each had at rest, where that was not told yet.
    fn most(&self) -> Vec<News> {
        self.watches().filter_map(|(watch, _)| watch.take_highest().map(|(most, at)| News::Rested(watch.of.clone(), most, at))).collect()
    }

    /// The same as the program ends: what is being looked into is waited for, up to `limit`, and told as it is where that takes longer.
    /// What failed by now and nobody saw yet is told of too.
    pub(in crate::app) fn last_news(&mut self, limit: Duration) -> Vec<News> {
        let until = Instant::now() + limit;
        let shared = self.looks.clone();
        loop {
            let (looks, untold) = {
                let mut looks = shared.lock().unwrap_or_else(PoisonError::into_inner);
                let untold: Vec<Facts> = self.watches().flat_map(|(watch, _)| watch.untold()).collect();
                (std::mem::take(&mut *looks), untold)
            };
            self.tell(untold);
            if looks.is_empty() {
                break;
            }
            for (look, plain) in looks {
                // Nothing is ever sent: it ends with the look. Should that end yet, it tells of the same event.
                if look.recv_timeout(until.saturating_duration_since(Instant::now())) == Err(mpsc::RecvTimeoutError::Timeout) {
                    self.tell(plain);
                }
            }
            // Another may have begun meanwhile.
        }
        // The rest stays as it came.
        for back in self.results.try_iter().collect::<Vec<_>>() {
            match back {
                Back::Troubles(troubles) => self.tell(troubles),
                // The window goes: what this does to it is of no account any more.
                Back::Over { run, fault } => drop(self.over(run, fault)),
                back @ Back::Plugin { result: Err(_), .. } => drop(self.take(back)),
                other => drop(self.results_to.send(other)),
            }
        }
        let most = self.most();
        self.news.extend(most);
        self.take_news()
    }

    /// Each of these is for a record.
    pub(super) fn tell(&mut self, troubles: impl IntoIterator<Item = Facts>) {
        self.news.extend(troubles.into_iter().map(|f| News::Trouble(Box::new(f))));
    }

    /// Judges those that rest. A record looks into the memory of one, which is done beside the window.
    pub(in crate::app) fn judge(&mut self) {
        let mut found = Vec::new();
        let shared = self.looks.clone();
        let mut looks = shared.lock().unwrap_or_else(PoisonError::into_inner);
        for (watch, _) in self.watches() {
            let new = watch.judge();
            if !new.is_empty() {
                found.push(new);
            }
        }
        let most = self.most();
        self.news.extend(most);
        if found.is_empty() {
            return;
        }
        let (back, wake) = (self.results_to.clone(), self.wake.clone());
        let look = begins(&mut looks, found.iter().flatten().cloned().collect());
        drop(looks);
        // They are told once: where nobody can look into them they are told as they are.
        let found = Arc::new(Mutex::new(found));
        let held = found.clone();
        let take = |held: &Mutex<Vec<Vec<Facts>>>| std::mem::take(&mut *held.lock().unwrap_or_else(PoisonError::into_inner));
        let started = self.runner.run("plugin health".into(), move |_| {
            // Each plug-in's are of its own processes.
            let troubles: Vec<Facts> = take(&held).into_iter().flat_map(looked_into).collect();
            if !troubles.is_empty() && back.send(Back::Troubles(troubles)).is_ok() {
                wake();
            }
            // Whoever waits for this waits no more.
            let _ = &look;
            Turn::Ended
        });
        if !started {
            self.tell(take(&found).into_iter().flatten());
        }
    }

    /// Those that run, and those kept in the background that stopped over something and do not run again yet.
    pub(in crate::app) fn standing(&self) -> Vec<Stand> {
        let runs = |watch: &Watch, stop: &Stop, plugin: &Plugin, rests: bool| {
            let asks = self.asks(plugin, rests);
            Stand { of: watch.of.clone(), stage: Standing::Runs { number: watch.number, seen: watch.seen(), members: stop.members(), cpu: stop.cpu().map(|cpu| (cpu, Instant::now())) }, asks }
        };
        let kept = self.background.list.iter().filter_map(|r| match &r.state {
            Stage::Runs { status, stop, .. } => Some(runs(&status.watch, stop, &r.plugin, rests(status))),
            state => {
                let (trouble, at) = r.trouble?;
                Some(Stand { of: Arc::new(Of::plugin(&r.plugin)), stage: Standing::Failed { trouble, at, waits: matches!(state, Stage::Waits) }, asks: false })
            }
        });
        let panel = self.panels_own().zip(self.open.as_ref()).map(|((watch, plugin), o)| runs(watch, &o.stop, plugin, false));
        kept.chain(panel).collect()
    }

    /// Whether the person is asked before `plugin` is ended or started again (REQ-463). `rests`: as [`rests`] says.
    fn asks(&self, plugin: &Plugin, rests: bool) -> bool {
        plugin.close_first || !rests || self.open_plugin().is_some_and(|p| p.id == plugin.id)
    }

    /// The process plug-in `id` runs in, by the number [`Standing::Runs`] has, and whether the person is asked before that is ended
    /// or started again; none where it does not run.
    pub(in crate::app) fn ending(&self, id: &str) -> Option<(u64, bool)> {
        let kept = self.background.list.iter().filter(|r| r.plugin.id == id).find_map(|r| match &r.state {
            Stage::Runs { status, .. } => Some((status.watch.number, self.asks(&r.plugin, rests(status)))),
            _ => None,
        });
        kept.or_else(|| self.panels_own().filter(|(_, p)| p.id == id).map(|(watch, p)| (watch.number, self.asks(p, false))))
    }

    /// Whether the open panel's plug-in goes on once the panel closes, or is started again then to stay.
    pub(in crate::app) fn outlives_panel(&self) -> bool {
        self.stays_open() || self.open_plugin().is_some_and(|p| p.background)
    }

    /// Plug-in `id` is about to be ended by the person: what is wrong with it is written down as it is now.
    pub(in crate::app) fn note_unwell(&mut self, id: &str) {
        let found: Vec<Facts> = self.watches().filter(|(_, p)| p.id == id).flat_map(|(watch, _)| watch.unwell()).collect();
        self.tell(found);
    }

    /// Whether `id` is one that is kept running without a panel.
    pub(in crate::app) fn keeps(&self, id: &str) -> bool {
        self.runtime.plugins().iter().any(|p| p.id == id && p.background)
    }

    /// Plug-in `id` is started again after it was ended, or stopped by itself. Whether it was; one that is not kept running is to
    /// be opened otherwise.
    pub(in crate::app) fn start_kept(&mut self, id: &str) -> bool {
        let Some(index) = self.runtime.plugins().iter().position(|p| p.id == id && p.background) else { return false };
        if self.is_withheld(id) || self.background.is_over() {
            return false;
        }
        let at = self.background.list.iter().position(|r| r.plugin.id == id);
        if at.is_some_and(|at| matches!(self.background.list[at].state, Stage::Runs { .. })) {
            return true;
        }
        let stopped = at.map(|at| (at, self.background.list.remove(at)));
        let started = self.start_background(index, 0, &Arc::default(), 0, background::For::Itself).is_some();
        if let Some((at, mut was)) = stopped.filter(|_| !started) {
            // What it waits for still comes. What it stands for is this now.
            let now = self.background.list.iter().position(|r| r.plugin.id == id).map(|at| self.background.list.remove(at));
            was.trouble = now.map_or(was.trouble, |now| now.trouble);
            self.background.list.insert(at, was);
        }
        self.own_again(id);
        started
    }

    /// The process that was the open panel's alone is over for `fault`: no other word of it comes.
    pub(super) fn panel_ended(&mut self, fault: &Fault) {
        let Some(open) = self.open.as_ref().filter(|o| o.run == 0) else { return };
        let Some(status) = open.calls.as_ref().map(|c| c.status.clone()) else { return };
        let facts = status.watch.ended(fault, 1);
        self.let_go_of(&status, if facts.is_some() { Did::Quit } else { Did::Ended });
        self.tell(facts);
    }

    /// No process came to be for `status`, for the `row`th time in a row: what that is and when it was, for its place. It is told of once.
    pub(super) fn could_not_start(&mut self, status: &Status, row: u32) -> Option<(Trouble, u64)> {
        let facts = status.watch.ended(&Fault::Launch("no thread".into()), row)?;
        let trouble = (facts.trouble, facts.when);
        self.tell([facts]);
        Some(trouble)
    }

    /// The watch of a process about to be started for `plugin`. What the one before did is taken over once it is ([`Plugins::start_loop`]).
    pub(super) fn watch_for(&self, plugin: &Plugin) -> Watch {
        Watch::new(plugin, self.runtime.listed(&plugin.id), self.courses.get(&plugin.id).cloned())
    }

    /// Process `status` is none the window knows from here on, for a failure or as it was told to (`did`): what it had at rest is kept, and what it did, for a record about the
    /// next one.
    pub(super) fn let_go_of(&mut self, status: &Status, did: Did) {
        let (watch, of) = (&status.watch, &status.watch.of);
        // Nobody asks it for what it did not tell yet once it is none of these.
        let found = {
            let _looks = self.looks.lock().unwrap_or_else(PoisonError::into_inner);
            watch.last()
        };
        self.tell(found.into_iter().flat_map(looked_into));
        self.news.extend(watch.take_highest().map(|(most, at)| News::Rested(of.clone(), most, at)));
        self.news.extend(watch.is_over(did));
        let course = watch.inner().course.clone();
        self.courses.insert(of.id.clone(), (of.version.clone(), course));
    }
}

impl Resident {
    /// What process it was stopped over is written down.
    pub(super) fn went_wrong(&mut self, facts: Option<&Facts>) {
        self.trouble = facts.map(|f| (f.trouble, f.when));
    }
}

#[cfg(test)]
mod tests {
    use super::super::panel_tests::{echo_program, gone, install_kind, native, temp_dir, until};
    use super::*;
    use ft_common::health::Clue;

    const KEPT: &str = r#","background":true"#;
    const LONG: Duration = Duration::from_secs(61);

    /// The echo plug-in, kept running, with this more in its manifest.
    fn begun(name: &str, more: &str) -> (PathBuf, Plugins) {
        let data = temp_dir(name);
        install_kind(&data, "echo", &std::fs::read(echo_program()).unwrap(), &format!("{KEPT}{more}"));
        let mut p = native(&data, Limits::default());
        p.background.slow_restarts();
        p.replace(Box::new(Installed::scan(&data, Limits::default())), HashMap::new());
        rests(&mut p);
        (data, p)
    }

    fn watch(p: &Plugins) -> &Watch {
        p.watches().next().expect("it runs").0
    }

    /// Waits until it has nothing to do.
    fn rests(p: &mut Plugins) {
        let t = Instant::now();
        while !watch(p).seen().rests {
            assert!(t.elapsed() < Duration::from_secs(20), "{:?}", watch(p).seen());
            p.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Its panel opens, it does `what`, and the panel closes.
    fn visit(p: &mut Plugins, what: &str) {
        assert!(p.open_row(0, &format!("echo {what}")).is_some());
        p.settle();
        p.close();
        rests(p);
    }

    /// A minute of rest later: how it is.
    fn later(p: &mut Plugins) -> State {
        watch(p).rested_for(LONG);
        p.judge();
        watch(p).seen().judged.expect("it rested long enough").state()
    }

    fn troubles(p: &mut Plugins) -> Vec<Facts> {
        p.take_news().into_iter().filter_map(|n| if let News::Trouble(f) = n { Some(*f) } else { None }).collect()
    }

    /// K-490, K-491: a plug-in is judged by what its author said, or by the common limit, and only at rest.
    #[test]
    fn a_plugin_is_judged_at_rest_by_its_own_limit() {
        for (more, limit, after) in [("", 10, State::High), (r#","memory":100"#, 100, State::Well), (r#","memory":0"#, 10, State::High)] {
            let (data, mut p) = begun(&format!("watch-limit-{limit}-{}", more.len()), more);
            assert_eq!(watch(&p).of().limit(), limit * MB, "{more}");
            assert!(watch(&p).seen().judged.is_none(), "it did not rest for a minute");
            assert_eq!(later(&mut p), State::Well);
            visit(&mut p, "!grow 12");
            assert!(watch(&p).seen().judged.is_none(), "it did something since");
            assert_eq!(later(&mut p), after, "{more}");
            // While its panel is open nothing is judged, however much it has.
            assert!(p.open_row(0, "echo !grow 30").is_some());
            p.settle();
            p.judge();
            let seen = watch(&p).seen();
            assert!(seen.judged.is_none() && !seen.rests && seen.panel, "{seen:?}");
            let stands = p.standing();
            assert!(matches!(&stands[..], [s] if s.asks), "{stands:?}");
            p.close();
            rests(&mut p);
            assert!(troubles(&mut p).is_empty());
            assert!(matches!(&p.standing()[..], [s] if !s.asks));
            drop(p);
            gone(&data);
        }
    }

    /// K-500, K-501: what it only reserved is no trouble, until that goes on rising; another process begins anew.
    #[test]
    fn what_is_only_reserved_is_told_of_as_it_goes_on_rising() {
        let (data, mut p) = begun("watch-climbs", "");
        visit(&mut p, "!reserve 200");
        assert_eq!(later(&mut p), State::Well);
        let judged = |p: &Plugins| watch(p).seen().judged.unwrap();
        assert!(judged(&p).has.claimed > 200 * MB && judged(&p).has.used < 10 * MB, "{:?}", judged(&p));
        for n in 1..=5 {
            assert_eq!((judged(&p).state(), judged(&p).climbed), (State::Well, None), "{n}");
            visit(&mut p, "!reserve 3");
            later(&mut p);
        }
        let climbed = judged(&p).climbed.expect("five times");
        assert!(judged(&p).state() == State::High && climbed.times == 5 && (14 * MB..18 * MB).contains(&(climbed.to - climbed.from)), "{climbed:?}");
        // Nothing of that is for a record, and it is over once it stopped.
        for n in 1..=5 {
            assert_eq!(later(&mut p), if n < 5 { State::High } else { State::Well }, "{n}");
        }
        assert!(troubles(&mut p).is_empty());
        for _ in 0..5 {
            visit(&mut p, "!reserve 3");
            later(&mut p);
        }
        assert!(judged(&p).climbed.is_some());
        let _ = p.end_plugin("echo");
        assert!(p.start_kept("echo"));
        rests(&mut p);
        assert_eq!(later(&mut p), State::Well);
        drop(p);
        gone(&data);
    }

    /// REQ-463 from the menus of the input window: asked with its panel open and not at rest without, of another process each time it is
    /// started again, and nothing to end where none runs.
    #[test]
    fn the_menus_know_what_there_is_to_end() {
        let (data, mut p) = begun("watch-ending", "");
        // It says that it is done a moment before its thread has counted the call.
        let at_rest = |p: &mut Plugins| {
            let began = Instant::now();
            loop {
                match p.ending("echo") {
                    Some((number, false)) => return number,
                    other => assert!(began.elapsed() < Duration::from_secs(20), "{other:?}"),
                }
                p.poll();
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let first = at_rest(&mut p);
        assert!(p.ending("other").is_none() && !p.outlives_panel(), "no panel is open");
        assert!(p.open_row(0, "echo").is_some());
        p.settle();
        assert_eq!((p.ending("echo"), p.outlives_panel()), (Some((first, true)), true));
        p.close();
        assert_eq!(at_rest(&mut p), first);
        let _ = p.end_plugin("echo");
        assert_eq!(p.ending("echo"), None);
        assert!(p.start_kept("echo"));
        assert_ne!(at_rest(&mut p), first);
        drop(p);
        gone(&data);
        // One the person closes themselves is asked about always; one that is its panel's alone ends with that.
        let (data, p) = begun("watch-ending-held", r#","close_first":true"#);
        assert!(p.ending("echo").is_some_and(|(_, asks)| asks));
        drop(p);
        gone(&data);
        let data = temp_dir("watch-ending-panel");
        install_kind(&data, "echo", &std::fs::read(echo_program()).unwrap(), "");
        let mut p = native(&data, Limits::default());
        assert_eq!(p.ending("echo"), None);
        assert!(p.open_row(0, "echo").is_some());
        p.settle();
        assert!(p.ending("echo").is_some_and(|(_, asks)| asks) && !p.outlives_panel());
        drop(p);
        gone(&data);
    }

    /// K-492: what stays each time its panel was open is written down once, with how much, and one started again is well.
    #[test]
    fn one_that_keeps_more_each_time_is_told_once_with_the_steps() {
        let (data, mut p) = begun("watch-grows", "");
        for _ in 0..5 {
            visit(&mut p, "!grow 5");
        }
        assert_eq!(later(&mut p), State::Unwell);
        // As the program would end now: it is waited for.
        let told: Vec<Facts> = p.last_news(Duration::from_secs(20)).into_iter().filter_map(|n| if let News::Trouble(f) = n { Some(*f) } else { None }).collect();
        let [f] = &told[..] else { panic!("{told:?}") };
        assert!(matches!(f.trouble, Trouble::Memory { used, limit, .. } if limit == 10 * MB && used > 25 * MB), "{f:?}");
        let Some(Clue::Grows { what: Over::Panel, times, each }) = f.growth.clue() else { panic!("{:?}", f.growth) };
        assert!(times >= 4 && each > 9 * MB / 2 && each < 6 * MB, "{times} {each}");
        let made = f.made.as_ref().expect("looked into");
        assert!(made.large > 25 * MB && made.threads > 0 && f.first.as_ref().is_some_and(|first| first.large < made.large), "{made:?}");
        assert!(matches!(&f.processes[..], [(Some(name), r)] if name == "p.exe" && r.claimed > 25 * MB), "{:?}", f.processes);
        let steps = f.course.with(&Course::default());
        let closed: Vec<u64> = steps.iter().filter(|s| s.did == Did::PanelClosed).filter_map(|s| s.has.map(|has| has.claimed)).collect();
        assert!(closed.len() == 5 && closed.is_sorted(), "{steps:?}");
        // Seen again, it is no other.
        assert_eq!(later(&mut p), State::Unwell);
        // What was done until 清空日志 is in none after it, also not as more of the same.
        // That was its most until then, and is not any more.
        watch(&p).inner().highest.read(99 * MB, Moment::now());
        let then = Moment::border();
        std::thread::sleep(Duration::from_millis(2));
        // What is done after that is, though it was there before this was asked for.
        watch(&p).inner().highest.read(9 * MB, Moment::now());
        watch(&p).inner().course.push(Step::new(now(), None, Did::Updated, None));
        p.forget_done(then);
        assert!(watch(&p).inner().highest.get().is_some_and(|(most, at)| most == 9 * MB && at > then));
        assert_eq!(watch(&p).inner().growth.clue(), None);
        assert!(watch(&p).inner().course.with(&Course::default()).iter().map(|s| s.did).eq([Did::Updated]));
        p.forget_done(Moment::border());
        assert_eq!(watch(&p).inner().highest.get(), None);
        assert!(watch(&p).inner().course.with(&Course::default()).is_empty());
        assert!(p.take_news().iter().all(|n| !matches!(n, News::Trouble(_))));
        // Before it is started again what it was is written once more, as the same.
        p.note_unwell("echo");
        assert!(matches!(&troubles(&mut p)[..], [more] if more.event == f.event && more.highest.get().is_some_and(|(most, _)| most >= 25 * MB)));
        let _ = p.end_plugin("echo");
        assert!(p.standing().is_empty(), "the person ended it: that is no failure");
        assert!(p.start_kept("echo"));
        rests(&mut p);
        assert_eq!(later(&mut p), State::Well);
        drop(p);
        gone(&data);
    }

    /// K-493: one that quits, and one that does nothing any more until it is ended, are each told of, and stay so until they run
    /// again.
    #[test]
    fn one_that_ended_by_itself_is_told_of_each_time() {
        let (data, mut p) = begun("watch-ends", "");
        for row in 1..=2 {
            // It wrote a text of its own, the first time about something it went on after.
            let (does, ends) = if row == 1 { ("!exit 7", 7) } else { ("!trap", 101) };
            assert!(p.open_row(0, "echo !slip").is_some());
            let said = crate::app::plugins::folder_of(&data, "echo").join(SAID);
            until(&mut p, |_| std::fs::read_to_string(&said).is_ok_and(|t| t.contains("asked to slip")));
            p.input(does);
            until(&mut p, |p| p.news.iter().any(|n| matches!(n, News::Trouble(_))));
            let told = troubles(&mut p);
            assert_eq!(told[0].wrote.is_some(), row == 2);
            assert!(matches!(&told[..], [f] if matches!(f.trouble, Trouble::Quit { code: Some(code), sent: false, row: 1, .. } if code == ends)), "{row} {told:?}");
            // What the process before did is in it too.
            let quit = told[0].course.with(&Course::default()).iter().filter(|s| s.did == Did::Quit).count();
            assert_eq!(quit, row, "{told:?}");
            let stands = p.standing();
            assert!(matches!(&stands[..], [Stand { stage: Standing::Failed { trouble: Trouble::Quit { .. }, waits: true, .. }, asks: false, .. }]), "{stands:?}");
            p.close();
            // Where it cannot be started that is told of as well, what it waits for still comes, and what it did is not forgotten.
            let runner = std::mem::replace(&mut p.runner, Runner::Fails);
            assert!(!p.start_kept("echo"));
            let stands = p.standing();
            assert!(matches!(&stands[..], [Stand { stage: Standing::Failed { trouble: Trouble::NotStarted { row: 1, .. }, waits: true, .. }, .. }]), "{stands:?}");
            assert!(matches!(&troubles(&mut p)[..], [f] if matches!(f.trouble, Trouble::NotStarted { row: 1, .. })));
            // Nor when its wait is over, after which nothing tries again.
            let run = p.background.list[0].run;
            p.start_again(run);
            let stands = p.standing();
            assert!(matches!(&stands[..], [Stand { stage: Standing::Failed { trouble: Trouble::NotStarted { row: 2, .. }, waits: false, .. }, .. }]), "{stands:?}");
            let told = troubles(&mut p);
            assert!(matches!(&told[..], [f] if matches!(f.trouble, Trouble::NotStarted { code: None, row: 2 }) && f.course.ends_with(Did::Quit)), "{told:?}");
            p.runner = runner;
            assert!(p.start_kept("echo"));
            rests(&mut p);
            assert!(matches!(&p.standing()[..], [Stand { stage: Standing::Runs { .. }, .. }]));
        }
        drop(p);
        gone(&data);
        let data = temp_dir("watch-hangs");
        install_kind(&data, "echo", &std::fs::read(echo_program()).unwrap(), "");
        let mut p = native(&data, Limits { time_per_message: Duration::from_millis(1_500), ..Limits::default() });
        assert!(p.open_row(0, "echo !spin").is_some());
        until(&mut p, |p| p.news.iter().any(|n| matches!(n, News::Trouble(_))));
        let told = troubles(&mut p);
        assert!(matches!(&told[..], [f] if matches!(f.trouble, Trouble::Hung { job: Some(Job::Input | Job::Opening), ms } if ms >= 1_000)), "{told:?}");
        assert!(p.standing().is_empty(), "nobody starts it again");
        drop(p);
        gone(&data);
    }

    /// That it started is told once it did, and not of one that could not: nor does that one end.
    #[test]
    fn only_one_that_started_is_said_to_have() {
        let did = |p: &mut Plugins| p.take_news().into_iter().filter_map(|n| if let News::Did(_, step) = n { Some(step.did) } else { None }).collect::<Vec<_>>();
        let (data, mut p) = begun("watch-starts", "");
        // Whatever else the window did not take yet.
        assert!(p.news.iter().all(|n| !matches!(n, News::Did(..))) && p.told.lock().unwrap().len() == 1);
        assert_eq!(did(&mut p), [Did::Started]);
        let first = watch(&p).inner().course.with(&Course::default());
        assert!(matches!(&first[..], [s] if s.did == Did::Started && s.has.is_some()), "{first:?}");
        let _ = p.end_plugin("echo");
        assert_eq!(did(&mut p), [Did::Ended]);
        assert!(p.courses["echo"].1.with(&Course::default()).iter().map(|s| s.did).eq([Did::Started, Did::Ended]));
        drop(p);
        gone(&data);
        let data = temp_dir("watch-starts-not");
        install_kind(&data, "echo", b"no program", "");
        let mut p = native(&data, Limits::default());
        assert!(p.open_row(0, "echo ").is_some());
        until(&mut p, |p| p.news.iter().any(|n| matches!(n, News::Trouble(_))));
        assert!(p.news.iter().any(|n| matches!(n, News::Trouble(f) if matches!(f.trouble, Trouble::NotStarted { .. }))), "{:?}", p.news);
        assert_eq!(did(&mut p), [Did::PanelOpened]);
        drop(p);
        gone(&data);
        // One that fails over the first it is handed did start.
        let data = temp_dir("watch-starts-and-quits");
        install_kind(&data, "echo", &std::fs::read(echo_program()).unwrap(), "");
        let mut p = native(&data, Limits::default());
        assert!(p.open_row(0, "echo !exit 7").is_some());
        until(&mut p, |p| p.news.iter().any(|n| matches!(n, News::Trouble(_))));
        let told = troubles(&mut p);
        let steps: Vec<Did> = told[0].course.with(&Course::default()).iter().map(|s| s.did).collect();
        assert!(steps.first() == Some(&Did::Started) && steps.last() == Some(&Did::Quit), "{steps:?}");
        drop(p);
        gone(&data);
    }

    /// Each thing it does is done once the next begins, with no rest between them or with one; so is a panel that is gone as soon.
    #[test]
    fn what_it_does_without_a_rest_between_is_all_there() {
        let (data, p) = begun("watch-busy", "");
        let w = watch(&p);
        for call in [Call::Input("a".into()), Call::Input("b".into()), Call::Shown, Call::Input("c".into())] {
            assert!(w.takes(&call, false, false, &p.looks).is_none());
        }
        w.takes(&Call::Leave, true, false, &p.looks);
        w.idles(false, false, true, &p.looks);
        assert_eq!(w.jobs(), [(Job::Input, 2), (Job::News, 1), (Job::Input, 1)]);
        let steps = w.inner().course.with(&Course::default());
        assert!(steps.iter().filter(|s| matches!(s.did, Did::PanelOpened | Did::PanelClosed)).map(|s| s.did).eq([Did::PanelOpened, Did::PanelClosed]), "{steps:?}");
        assert!(steps.iter().all(|s| s.has.is_some()), "{steps:?}");
        drop(p);
        gone(&data);
    }

    /// What is found as it stirs is looked into on its own thread: the program's end waits for that too.
    #[test]
    fn what_is_found_as_it_stirs_is_waited_for() {
        let (data, mut p) = begun("watch-stirs", "");
        visit(&mut p, "!grow 25");
        watch(&p).rested_for(LONG);
        let (found, look) = watch(&p).takes(&Call::Shown, false, false, &p.looks).expect("it has too much");
        assert!(found[0].made.is_some() && watch(&p).judge().is_empty(), "it is told once");
        // Where that takes too long it is told without what is found.
        let event = found[0].event.clone();
        let plain = p.last_news(Duration::from_millis(20));
        assert!(plain.iter().any(|n| matches!(n, News::Trouble(f) if f.event == event && f.made.is_none())), "{plain:?}");
        drop(look);
        let look = begins(&mut p.looks.lock().unwrap(), found.clone());
        let back = p.results_to.clone();
        let thread = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            back.send(Back::Troubles(found)).unwrap();
            drop(look);
        });
        let told = p.last_news(Duration::from_secs(20));
        assert!(told.iter().any(|n| matches!(n, News::Trouble(f) if matches!(f.trouble, Trouble::Memory { .. }))), "{told:?}");
        thread.join().unwrap();
        // So is one that begins while another is waited for.
        let (first, looks) = (begins(&mut p.looks.lock().unwrap(), Vec::new()), p.looks.clone());
        let thread = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            let look = begins(&mut looks.lock().unwrap(), plain.into_iter().filter_map(|n| if let News::Trouble(f) = n { Some(*f) } else { None }).collect());
            drop(first);
            look
        });
        let told = p.last_news(Duration::from_millis(500));
        assert!(told.iter().any(|n| matches!(n, News::Trouble(f) if f.event == event && f.made.is_none())), "{told:?}");
        drop(thread.join().unwrap());
        drop(p);
        gone(&data);
    }

    /// One that opens a window by itself is told of for what it did until then, and not for what the window takes: as it opens, and
    /// where something for it waits already.
    #[test]
    fn a_rest_that_ends_by_itself_is_judged_too() {
        for way in 0..3 {
            let (data, mut p) = begun(&format!("watch-stirs-itself-{way}"), "");
            visit(&mut p, "!grow 25");
            let w = watch(&p);
            w.rested_for(LONG);
            w.inner().worked += LONG;
            // That of the processor is, whether or not its memory can be read.
            w.inner().unreadable = way == 1;
            let found = match way {
                0 => w.rested(true, &p.looks),
                1 => w.idles(false, true, false, &p.looks),
                _ => w.takes(&Call::Shown, false, true, &p.looks),
            };
            let (found, _look) = found.expect("it was at work");
            assert!(matches!(&found[..], [f] if matches!(f.trouble, Trouble::Processor { .. })), "{way} {found:?}");
            // It is none of its rest any more, whoever asks.
            assert!(w.judge().is_empty() && w.rested(true, &p.looks).is_none() && w.idles(false, true, false, &p.looks).is_none());
            assert!(w.inner().highest.get().is_none() && !w.seen().rests);
            drop(p);
            gone(&data);
        }
    }

    /// Its rest is over at once, whoever else judges or tells of it while it waits for its turn to be looked into: nobody takes the
    /// window it opened for its rest, and what was found is told once.
    #[test]
    fn nobody_judges_the_window_it_opened() {
        for ends in [false, true] {
            let (data, mut p) = begun(&format!("watch-opens-and-waits-{ends}"), "");
            visit(&mut p, "!grow 25");
            watch(&p).rested_for(LONG);
            watch(&p).inner().worked += LONG;
            let Stage::Runs { status, .. } = &p.background.list[0].state else { panic!("it runs") };
            let status = status.clone();
            let looks = p.looks.clone();
            let held = looks.lock().unwrap();
            let opens = {
                let (status, looks) = (status.clone(), looks.clone());
                std::thread::spawn(move || status.watch.rested(true, &looks).map(|(found, _)| found))
            };
            let w = &status.watch;
            let t = Instant::now();
            while w.inner().untold.is_empty() {
                assert!(t.elapsed() < Duration::from_secs(20));
                std::thread::sleep(Duration::from_millis(1));
            }
            assert!(!w.seen().rests && w.judge().is_empty() && w.unwell().is_empty() && w.inner().highest.get().is_none());
            let is_it = |f: &Facts| matches!(f.trouble, Trouble::Processor { .. });
            if ends {
                // The program ends before its turn comes.
                let found = w.untold();
                drop(held);
                assert!(matches!(&found[..], [f] if is_it(f)) && opens.join().unwrap().is_none());
            } else {
                drop(held);
                assert!(matches!(&opens.join().unwrap().unwrap()[..], [f] if is_it(f)));
            }
            drop((p, status));
            gone(&data);
        }
    }

    /// Where its memory can't be read as the person ends it, only its time of the processor is told of.
    #[test]
    fn what_could_not_be_read_as_it_ends_is_not_told() {
        let (data, mut p) = begun("watch-unread-end", "");
        visit(&mut p, "!grow 25");
        assert_eq!(later(&mut p), State::Unwell);
        {
            let mut i = watch(&p).inner();
            (i.unreadable, i.ahead, i.worked) = (true, i.ahead + LONG, LONG);
        }
        let found = watch(&p).unwell();
        let is_it = |found: &[Facts]| matches!(found, [f] if matches!(f.trouble, Trouble::Processor { .. }));
        assert!(is_it(&found), "{found:?}");
        // Also where nobody asked before.
        watch(&p).inner().told.1 = false;
        troubles(&mut p);
        let _ = p.end_plugin("echo");
        let found = troubles(&mut p);
        assert!(is_it(&found), "{found:?}");
        drop(p);
        gone(&data);
    }

    /// A minute in which it was at work is one, though its memory could not be read at the end of it.
    #[test]
    fn a_minute_is_judged_where_its_memory_cannot_be_read() {
        let (data, mut p) = begun("watch-unread-minute", "");
        let judged = |unreadable, worked| {
            let w = watch(&p);
            {
                let mut i = w.inner();
                (i.unreadable, i.ahead, i.worked) = (unreadable, i.ahead + LONG, i.worked + worked);
            }
            let found = w.judge();
            (found.len(), w.seen())
        };
        let (new, seen) = judged(true, LONG * 2 / 3);
        assert!(new == 1 && seen.unread && seen.judged.is_some_and(|j| j.processor.0 == State::Unwell && j.memory == State::Well), "{seen:?}");
        let (new, seen) = judged(true, Duration::ZERO);
        assert!(new == 0 && seen.unread && seen.judged.is_none(), "{seen:?}");
        let (new, seen) = judged(false, Duration::ZERO);
        assert!(new == 0 && !seen.unread && seen.judged.is_some_and(|j| j.state() == State::Well && j.has.used > 0), "{seen:?}");
        assert!(troubles(&mut p).is_empty() && watch(&p).inner().highest.get().is_some());
        drop(p);
        gone(&data);
    }

    /// One that was found and is not looked into yet is told of as the program ends.
    #[test]
    fn what_waits_for_its_look_is_told_as_the_program_ends() {
        let (data, mut p) = begun("watch-untold", "");
        visit(&mut p, "!grow 25");
        watch(&p).rested_for(LONG);
        let found = watch(&p).judge();
        watch(&p).inner().untold = found;
        let told = |p: &mut Plugins| p.last_news(Duration::ZERO).iter().filter(|n| matches!(n, News::Trouble(_))).count();
        assert_eq!((told(&mut p), told(&mut p)), (1, 0));
        drop(p);
        gone(&data);
    }

    /// What it rested is over as the window lets go of it: its own thread finds nothing after that, which nobody would hear of.
    #[test]
    fn nothing_is_found_once_nobody_asks_any_more() {
        let (data, mut p) = begun("watch-let-go", "");
        visit(&mut p, "!grow 25");
        watch(&p).rested_for(LONG);
        let Stage::Runs { status, .. } = &p.background.list[0].state else { panic!("it runs") };
        let status = status.clone();
        p.let_go_of(&status, Did::Ended);
        assert_eq!(troubles(&mut p).len(), 1);
        let w = &status.watch;
        assert!(w.rested(false, &p.looks).is_none() && w.judge().is_empty() && w.untold().is_empty() && !w.seen().rests);
        drop(p);
        gone(&data);
    }

    /// A failure is of the moment it was noticed at, however late the window hears of it.
    #[test]
    fn a_failure_is_of_its_own_moment() {
        let (data, mut p) = begun("watch-late", "");
        let w = watch(&p);
        w.inner().doing = Some((Job::Input, Instant::now()));
        w.fails();
        std::thread::sleep(Duration::from_millis(60));
        let heard = Instant::now() - Duration::from_millis(50);
        let f = w.ended(&Fault::Time, 1).unwrap();
        assert!(f.at <= heard && matches!(f.trouble, Trouble::Hung { job: Some(Job::Input), ms } if ms < 50), "{f:?}");
        assert!(f.course.until(f.at).ends_with(Did::Quit));
        assert!(matches!(w.is_over(Did::Quit), Some(News::Did(_, step)) if step.moment.is_until(f.at) && step.has.is_some()));
        assert!(w.is_over(Did::Ended).is_none());
        let at = f.at;
        // The page says the same of it as its record.
        p.background.list[0].went_wrong(Some(&Facts { when: 5, ..f }));
        assert_eq!(p.background.list[0].trouble.map(|(_, when)| when), Some(5));
        // It had not run for long enough by then to count anew, though it has by now.
        let r = &mut p.background.list[0];
        r.crashes = 1;
        let Stage::Runs { since, .. } = &r.state else { panic!("it runs") };
        let (since, run) = (*since, r.run);
        p.background.ran_well = at.duration_since(since) + Duration::from_millis(20);
        assert!(since.elapsed() > p.background.ran_well);
        p.news.clear();
        p.over(run, Some(Fault::Time));
        assert_eq!(p.background.list[0].crashes, 2);
        drop(p);
        gone(&data);
    }

    /// One that failed before all was cleared and is heard of after it is not among what the next one's record tells.
    #[test]
    fn a_failure_of_before_is_forgotten_with_the_rest() {
        let (data, mut p) = begun("watch-before", "");
        watch(&p).fails();
        p.forget_done(Moment::border());
        let run = p.background.list[0].run;
        p.over(run, Some(Fault::Time));
        assert!(p.courses["echo"].1.with(&Course::default()).is_empty());
        drop(p);
        gone(&data);
    }

    /// As the program ends, what failed and was not looked at yet is told of, and the most one had, which was nothing bad.
    #[test]
    fn nothing_is_lost_as_the_program_ends() {
        let (data, mut p) = begun("watch-last", "");
        watch(&p).rested_for(LONG);
        assert!(watch(&p).takes(&Call::Shown, false, false, &p.looks).is_none());
        let told = p.last_news(Duration::ZERO);
        assert!(matches!(&told[..], [News::Did(..), News::Rested(_, most, _)] if *most > 0), "{told:?}");
        let failed = |told: Vec<News>| told.into_iter().filter(|n| matches!(n, News::Trouble(f) if f.trouble.is_end())).count();
        let run = p.background.list[0].run;
        p.results_to.send(Back::Over { run, fault: Some(Fault::Time) }).unwrap();
        assert_eq!(failed(p.last_news(Duration::ZERO)), 1);
        drop(p);
        gone(&data);
        // The same of a panel's own.
        let data = temp_dir("watch-last-panel");
        install_kind(&data, "echo", &std::fs::read(echo_program()).unwrap(), "");
        let mut p = native(&data, Limits::default());
        assert!(p.open_row(0, "echo").is_some());
        p.settle();
        let gen = p.open.as_ref().unwrap().gen;
        p.results_to.send(Back::Plugin { gen, calls: 0, result: Err(Fault::Time) }).unwrap();
        assert_eq!(failed(p.last_news(Duration::ZERO)), 1);
        assert_eq!(failed(p.last_news(Duration::ZERO)), 0);
        drop(p);
        gone(&data);
    }

    /// A text longer than it may be is none of the failure, also where what is read of it ends as one would.
    #[test]
    fn a_text_that_is_too_long_is_not_taken() {
        let folder = temp_dir("watch-words");
        std::fs::create_dir_all(&folder).unwrap();
        let (words, end) = (Words::before(&folder), last_word(9));
        let most = SAID_MOST as usize;
        for (len, more, taken) in [(most, "", true), (most, "more", false), (most + 1, "", false)] {
            std::fs::write(folder.join(SAID), format!("{}{end}{more}", "x".repeat(len - end.len()))).unwrap();
            assert_eq!(words.wrote(9).is_some(), taken, "{len} {more}");
        }
        // One that is there already is known as any other.
        assert!(Words::before(&folder).at_start.is_some_and(|w| w.is_some()));
        gone(&folder);
    }

    /// Two that are wrong at once: what each one's memory is made of is its own.
    #[test]
    fn two_that_are_wrong_at_once_are_each_looked_into() {
        let (data, mut p) = begun("watch-two", "");
        install_kind(&data, "other", &std::fs::read(echo_program()).unwrap(), KEPT);
        p.replace(Box::new(Installed::scan(&data, Limits::default())), HashMap::new());
        visit(&mut p, "!grow 25");
        assert!(p.open_row(0, "other !grow 60").is_some());
        p.settle();
        p.close();
        let t = Instant::now();
        while !p.watches().all(|(w, _)| w.seen().rests) {
            assert!(t.elapsed() < Duration::from_secs(20));
            p.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
        p.watches().for_each(|(w, _)| w.rested_for(LONG));
        p.judge();
        let mut told: Vec<Facts> = p.last_news(Duration::from_secs(20)).into_iter().filter_map(|n| if let News::Trouble(f) = n { Some(*f) } else { None }).collect();
        told.sort_by(|a, b| a.of.id.cmp(&b.of.id));
        let large: Vec<(&str, u64)> = told.iter().map(|f| (f.of.id.as_str(), f.made.as_ref().expect("looked into").large)).collect();
        assert!(matches!(large[..], [("echo", a), ("other", b)] if a > 25 * MB && a < 55 * MB && b > 60 * MB), "{large:?}");
        drop(p);
        gone(&data);
    }

    /// What is newly wrong is told once: also where nobody can look into it.
    #[test]
    fn a_trouble_nobody_can_look_into_is_told_as_it_is() {
        let (data, mut p) = begun("watch-plain", "");
        visit(&mut p, "!grow 25");
        p.runner = Runner::Fails;
        assert_eq!(later(&mut p), State::Unwell);
        let told = troubles(&mut p);
        assert!(matches!(&told[..], [f] if f.made.is_none() && matches!(f.trouble, Trouble::Memory { .. })), "{told:?}");
        drop(p);
        gone(&data);
    }

    /// One whose time of the processor could not be read as it began to rest is not left unjudged for good.
    #[test]
    fn a_rest_that_could_not_be_measured_is_begun_again() {
        let (data, mut p) = begun("watch-unread", "");
        {
            let mut i = watch(&p).inner();
            let stop = std::mem::take(&mut i.stop);
            i.lies_down();
            assert!(i.unread && i.rest.is_none() && i.rests);
            i.stop = stop;
        }
        p.judge();
        let seen = watch(&p).seen();
        assert!(seen.rests && !seen.unread && seen.judged.is_none(), "{seen:?}");
        assert_eq!(later(&mut p), State::Well);
        drop(p);
        gone(&data);
    }

    /// What it was at rest is known for this version after it ended.
    #[test]
    fn the_most_it_had_at_rest_comes_with_its_end() {
        let (data, mut p) = begun("watch-most", "");
        visit(&mut p, "!grow 8");
        watch(&p).rested_for(LONG);
        let _ = p.end_plugin("echo");
        let most: Vec<u64> = p.take_news().into_iter().filter_map(|n| if let News::Rested(of, most, _) = n { (of.version == "0.1.0").then_some(most) } else { None }).collect();
        assert!(matches!(most[..], [m] if m > 8 * MB), "{most:?}");
        drop(p);
        gone(&data);
    }
}
