//! 运行状态 (04-preferences' REQ-461 to REQ-466): whether the program and its plug-ins are well, what they use with the last
//! minute of it, a page for each of them, and the 异常记录.
//!
//! What is read, and when something is unwell, is the app's ([`RunningHooks`]). Here is what of it shows, and the minute: it
//! begins as the page opens and goes with it.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime};

use ft_common::health::{self, ago, bytes, percent, Name, Part, Record, State, Trouble};
use ft_common::{tr, trf};
use ft_plugin_core::protocol::Level;
use ft_ui::centre::{Bar, Comes, Hero, Item, RowIcon, Share, Sheet, Usage, Verdict, Ware, Zones, COLOURS, SHEET};
use ft_ui::picture::Picture;

use super::kit::{self, Button, Event, Id, Says, Set};
use super::plugins::{Drawn, Way};

/// How often everything is read while the page is to be seen, and how much of it is kept.
pub const EVERY_MS: u32 = 2_000;
const SAMPLES: usize = 30;
const MINUTE: Duration = Duration::from_secs(60);
/// A longer pause between two readings (the window was minimised) begins the minute again.
const PAUSE: Duration = Duration::from_secs(10);

/// What something uses: the memory as the Task Manager counts it, and the processor time since it started.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Used {
    pub memory: u64,
    /// None where it could not be read.
    pub cpu: Option<Duration>,
    /// When that was read; with all the rest where this does not say.
    pub at: Option<Instant>,
    /// When that was: one that was started again has another.
    pub began: u64,
}

/// What it has in memory against what it may have, in bytes, and where the limit comes from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Place {
    /// As it was judged; none while it is not.
    pub used: Option<u64>,
    pub limit: u64,
    pub from: String,
}

/// One that is told of, as it is now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartNow {
    pub part: Part,
    pub name: String,
    /// The same in both languages, for when it is over and not read again.
    pub names: Option<Name>,
    /// Of a plug-in.
    pub version: String,
    pub picture: Option<Picture>,
    pub state: State,
    pub why: Vec<String>,
    /// None where it could not be read.
    pub used: Option<Used>,
    pub claimed: Option<u64>,
    pub place: Option<Place>,
    /// Each process, with what of it is in memory.
    pub processes: Vec<(String, u64)>,
    /// Whether it runs now: one that does and has no `used` could not be read.
    pub runs: bool,
    /// Which process of a plug-in's that is: another for each, whether or not anything of it can be read.
    pub process: Option<u64>,
    /// It can be ended here, and the person is asked before.
    pub ends: bool,
    pub asks: bool,
    /// What the version before had at rest, and this one.
    pub compared: Option<String>,
}

impl Default for PartNow {
    fn default() -> PartNow {
        PartNow {
            part: Part::Main,
            name: String::new(),
            names: None,
            version: String::new(),
            picture: None,
            state: State::Unjudged,
            why: Vec::new(),
            used: None,
            claimed: None,
            place: None,
            processes: Vec::new(),
            runs: false,
            process: None,
            ends: false,
            asks: false,
            compared: None,
        }
    }
}

impl PartNow {
    fn is_stopped(&self) -> bool {
        !self.runs && self.used.is_none()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RunningNow {
    pub parts: Vec<PartNow>,
    /// How many installed plug-ins do not run.
    pub idle: usize,
    /// The memory of the computer in bytes, 0 where it could not be read, and its processors.
    pub installed: u64,
    pub processors: u32,
    /// The latest first.
    pub records: Vec<Record>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RunningAct {
    End(String),
    Restart(String),
    Delete(Box<Record>),
}

/// What came of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Acted {
    Done,
    Failed,
    /// What was to be deleted is not any more what the person saw, but this.
    Newer(Box<Record>),
    /// It runs only while the input window has it up: that is where it is started.
    Opens,
}

#[derive(Clone, Copy)]
pub struct RunningHooks {
    pub current: fn() -> RunningNow,
    pub act: fn(RunningAct) -> Acted,
    /// The window comes up (`true`), or has gone.
    pub windows: fn(bool),
    /// What a plug-in wrote itself as it failed the way this record tells.
    pub said: fn(&Record) -> Option<String>,
    pub copy: fn(&str) -> bool,
}

pub(super) mod ids {
    use super::Id;

    pub const BACK: Id = 1901;
    pub const KIND: Id = 1902;
    pub const MINUTE: Id = 1903;
    pub const NOW: Id = 1904;
    pub const LIST: Id = 1905;
    pub const RECORDS: Id = 1906;
    pub const RESTART: Id = 1907;
    pub const END: Id = 1908;
    pub const CANCEL: Id = 1909;
    pub const DO: Id = 1910;
    pub const COPY: Id = 1911;
    pub const DELETE: Id = 1912;
    pub const SAID: Id = 1913;
    /// What a card says and nothing is done with.
    pub const PLAIN: Id = 1914;
    /// The records, of which there are no more than are kept, and the unhealthy ones over the list, of which there is any number.
    pub const RECORD: Id = 1920;
    pub const UNWELL: Id = 1 << 24;
}

mod text {
    use super::*;

    pub fn title() -> &'static str {
        tr!("运行状态", "Running Status")
    }

    pub fn memory() -> &'static str {
        tr!("内存", "Memory")
    }

    pub fn processor() -> &'static str {
        tr!("处理器", "Processor")
    }

    pub fn records() -> &'static str {
        tr!("异常记录", "Problem reports")
    }

    pub fn well() -> &'static str {
        tr!("一切正常", "Everything is fine")
    }

    pub fn none_found() -> &'static str {
        tr!("还没有发现问题", "No problem found so far")
    }

    pub fn unwell(n: usize) -> String {
        trf!("有 {n} 项不健康", "{n} unhealthy")
    }

    pub fn high(n: usize) -> String {
        trf!("有 {n} 项偏高", "{n} using more than usual")
    }

    pub fn high_too(n: usize) -> String {
        trf!("另有 {n} 项偏高。", "{n} more using more than usual.")
    }

    pub fn unjudged(n: usize) -> String {
        trf!("有 {n} 项现在不判断，原因写在各自的行里。", "{n} not judged right now. Each row says why.")
    }

    /// The same while the rows are those of a moment before.
    pub fn unjudged_now(n: usize) -> String {
        trf!("有 {n} 项现在不判断，回到现在可以看原因。", "{n} not judged right now. Go back to now to see why.")
    }

    pub fn restart() -> &'static str {
        tr!("重新启动", "Restart")
    }

    pub fn end() -> &'static str {
        tr!("结束", "Quit")
    }

    pub fn cancel() -> &'static str {
        tr!("取消", "Cancel")
    }

    pub fn copy() -> &'static str {
        tr!("复制", "Copy")
    }

    pub fn copied() -> &'static str {
        tr!("已复制", "Copied")
    }

    pub fn delete() -> &'static str {
        tr!("删除", "Delete")
    }

    pub fn unread() -> &'static str {
        tr!("读不到", "Not available")
    }

    pub fn reading() -> &'static str {
        tr!("正在读取", "Reading")
    }

    pub fn of_memory(share: &str, installed: u64) -> String {
        trf!("实际占用，是这台电脑 {} GB 内存的 {share}", "In use, {share} of this computer’s {} GB", installed.div_ceil(1 << 30))
    }

    pub fn used() -> &'static str {
        tr!("实际占用", "In use")
    }

    pub fn of_computer() -> &'static str {
        tr!("占整台电脑的处理器", "Of all the processors of this computer")
    }

    pub fn left_out(n: usize) -> String {
        trf!("，有 {n} 项读不到，没有算进去", ", without {n} that could not be read")
    }

    pub fn left_waiting(n: usize) -> String {
        trf!("，有 {n} 项正在读取，还没有算进去", ", without {n} still being read")
    }

    pub fn stopped() -> &'static str {
        tr!("没有运行", "Not running")
    }

    pub fn others() -> &'static str {
        tr!("其他", "Others")
    }

    pub fn peak(most: &str) -> String {
        trf!("最近 1 分钟，最高 {most}", "The last minute, {most} at most")
    }

    pub fn minute() -> &'static str {
        tr!("最近 1 分钟", "The last minute")
    }

    pub fn now() -> &'static str {
        tr!("现在。选一条柱子，可以看那一刻", "Now. Choose a bar to see that moment")
    }

    pub fn then(secs: u64) -> String {
        trf!("{secs} 秒前", "{secs} s ago")
    }

    pub fn to_now() -> &'static str {
        tr!("回到现在", "Back to Now")
    }

    pub fn idle(n: usize) -> String {
        trf!("另外安装了 {n} 个扩展，没有在运行。", "{n} more extensions are installed and not running.")
    }

    pub fn none_runs() -> &'static str {
        tr!("现在没有运行", "It is not running")
    }

    pub fn claimed() -> &'static str {
        tr!("申请的内存", "Reserved memory")
    }

    pub fn claimed_note() -> &'static str {
        tr!("包括没有放进内存条的部分，别的程序照样可以用那里。多不算问题，一直在涨才算", "It includes what is not in physical memory, which other programs can still use. A high number is fine, unless it keeps rising")
    }

    pub fn limit() -> &'static str {
        tr!("上限", "Limit")
    }

    pub fn has(claimed: Option<u64>) -> String {
        claimed.map_or_else(|| unread().into(), bytes)
    }

    pub fn processes(n: usize) -> String {
        trf!("进程（{n} 个）", "Processes ({n})")
    }

    pub fn stays() -> &'static str {
        tr!("这是 FinalTools 自己的一部分，不能在这里结束。", "This is a part of FinalTools and can’t be quit here.")
    }

    pub fn ends_note() -> &'static str {
        tr!("结束后不会自己再启动，直到你再次打开它。在后台运行的，下次打开 FinalTools 时也会启动。", "Once you quit it, it doesn’t start automatically until you open it again. One that runs in the background also starts the next time FinalTools does.")
    }

    pub fn ask(act: &Ask, name: &str) -> String {
        if act.again {
            trf!("重新启动「{name}」？", "Restart “{name}”?")
        } else {
            trf!("结束「{name}」？", "Quit “{name}”?")
        }
    }

    pub fn ask_note() -> &'static str {
        tr!("它有窗口开着、正在工作，或者要由你自己关闭。现在结束，还没有做完或保存的会丢掉。", "It has a window open, is at work, or is for you to close yourself. What is not finished or saved will be lost.")
    }

    /// It was asked about the one before, and this one has nothing to lose.
    pub fn ask_anew() -> &'static str {
        tr!("它刚才已经重新启动过，所以再问一次：还要继续吗？", "It was started again in the meantime, so you are asked once more: go on?")
    }

    pub fn no_records() -> &'static str {
        tr!("没有异常记录。", "No problem reports.")
    }

    pub fn records_note() -> &'static str {
        tr!("扩展或本程序不健康时写下，只留在这台电脑。最多保留 20 份，30 天后自动删除。", "Written when an extension or FinalTools is unhealthy, and kept on this computer only. At most 20 are kept, for 30 days.")
    }

    pub fn times(n: u32) -> String {
        trf!("{n} 次", "{n} times")
    }

    pub fn attach() -> &'static str {
        tr!("附上扩展自己写的错误文字", "Attach the extension’s own error text")
    }

    pub fn attach_note() -> &'static str {
        tr!("它最能说明原因，但里面可能有文件名等内容。先看一遍，再交给别人", "It says most about the cause, but may hold file names and the like. Read it before you pass it on")
    }

    pub fn attached() -> &'static str {
        tr!("扩展自己写的错误文字", "The extension’s own error text")
    }

    pub fn not_copied() -> &'static str {
        tr!("没有复制成功，请再试一次。", "Could not copy. Try again.")
    }

    pub fn not_deleted() -> &'static str {
        tr!("没有删除成功，请再试一次。", "Could not delete. Try again.")
    }

    pub fn newer() -> &'static str {
        tr!("刚才又有新的情况，记录已经更新。请看过再删除。", "Something new happened just now, and the report was updated. Look at it before deleting it.")
    }

    pub fn not_done(again: bool) -> &'static str {
        if again { not_started() } else { not_ended() }
    }

    pub fn not_started() -> &'static str {
        tr!("没有启动成功。", "It could not be started.")
    }

    pub fn not_ended() -> &'static str {
        tr!("没有结束成功。", "It couldn’t be quit.")
    }
}

/// What is asked before it is done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    id: String,
    name: String,
    names: Option<Name>,
    picture: Option<Picture>,
    /// It is started again after.
    again: bool,
    /// The process it is asked about ([`PartNow::process`]), and whether something of that could be lost.
    process: Option<u64>,
    asks: bool,
}

impl Ask {
    /// `p` is not what was asked about: it was started again meanwhile, or got something to lose.
    fn is_of_another(&self, p: &PartNow) -> bool {
        p.process != self.process || p.asks && !self.asks
    }

    fn new(p: PartNow, id: &str, again: bool) -> Ask {
        Ask { id: id.into(), name: p.name, names: p.names, picture: p.picture, again, process: p.process, asks: p.asks }
    }
}

/// What everything used at one moment.
struct Sample {
    at: Instant,
    parts: Vec<PartNow>,
    /// Of each, its share of all processors since the reading before; none where there is no such.
    shares: Vec<Option<f64>>,
    /// The memory of the computer, as it was read then; 0 where it was not.
    installed: u64,
    /// How many installed plug-ins did not run.
    idle: usize,
}

/// The record that is read, as it was when it was opened.
#[derive(Clone)]
struct Shown {
    record: Record,
    at: u64,
    said: Option<String>,
    attached: bool,
    copied: Option<bool>,
    /// Why it is not deleted.
    stuck: Option<Acted>,
}

impl Shown {
    /// What is shown and copied, to the letter.
    fn text(&self) -> String {
        let text = self.record.text(self.at);
        match self.said.as_ref().filter(|_| self.attached) {
            Some(said) => trf!("{text}\n【{}】\n{said}\n", "{text}\n[{}]\n{said}\n", text::attached()),
            None => text,
        }
    }
}

enum View {
    Part(Box<PartNow>),
    Records,
    Record(Box<Shown>),
}

#[derive(Default)]
struct Live {
    /// One for each bar of the minute, as the page's clock took them.
    samples: VecDeque<Rc<Sample>>,
    /// What was read last, which may be between two of those.
    latest: Option<Rc<Sample>>,
    /// What was read between two of them in the last minute.
    between: Vec<Rc<Sample>>,
    records: Vec<Record>,
    /// 0 is the memory, 1 the processor.
    kind: usize,
    chosen: Option<Instant>,
    /// What was gone to, one from the other.
    views: Vec<View>,
    comes: Comes,
    ask: Option<Ask>,
    /// That could not be done: to start it again (`true`), or to end it.
    failed: Option<bool>,
    /// Each with a colour of its own, in the order they were first seen.
    seen: Vec<Part>,
    /// What the rows of the last picture show.
    rows: Vec<PartNow>,
    /// And its bars: another reading may come before one of them is pressed.
    bars: Vec<Instant>,
    /// And which process each of those had that were there ([`PartNow::process`]).
    processes: Vec<(Part, Option<u64>)>,
    unwell: Vec<Part>,
    listed: Vec<Record>,
}

thread_local! {
    static HOOKS: Cell<Option<RunningHooks>> = const { Cell::new(None) };
    static LIVE: RefCell<Option<Live>> = const { RefCell::new(None) };
}

/// Installs the page's hooks; from then on the window lists it. Called once, before the message loop.
pub fn install(hooks: RunningHooks) {
    HOOKS.with(|h| h.set(Some(hooks)));
}

pub(super) fn installed() -> bool {
    HOOKS.with(|h| h.get().is_some())
}

/// The window comes up, or has gone.
pub(super) fn windows(up: bool) {
    if let Some(h) = HOOKS.with(|h| h.get()) {
        (h.windows)(up);
    }
}

fn with_live<R>(f: impl FnOnce(&mut Live) -> R) -> Option<R> {
    LIVE.with(|l| l.borrow_mut().as_mut().map(f))
}

pub(super) fn enter() {
    LIVE.with(|l| *l.borrow_mut() = Some(Live::default()));
    look();
}

pub(super) fn leave() {
    LIVE.with(|l| l.borrow_mut().take());
}

/// Puts `name` in the language of now.
fn here(name: &mut String, names: Option<&Name>) {
    if let Some(names) = names {
        *name = names.here().to_string();
    }
}

/// The names and reasons that were read are in the other language: they are read again.
pub(super) fn language_changed() {
    let forget = |l: &mut Live| {
        l.samples.clear();
        l.between.clear();
        l.latest = None;
        if let Some(ask) = &mut l.ask {
            here(&mut ask.name, ask.names.as_ref());
        }
        // What was copied of a record is not what it says now.
        for view in &mut l.views {
            match view {
                View::Record(s) => s.copied = None,
                // One that is over is not read again: what is only known in the other language is left out.
                View::Part(p) => {
                    here(&mut p.name, p.names.as_ref());
                    p.compared = None;
                    p.place.iter_mut().for_each(|place| place.from.clear());
                }
                View::Records => {}
            }
        }
    };
    if with_live(forget).is_some() {
        look();
    }
}

/// Reads everything, because something was pressed.
fn look() {
    read(false);
}

/// The next bar of the minute is due.
pub(super) fn tick() {
    read(true);
}

/// Nothing is held meanwhile: the app may tell this module of something.
fn read(is_bar: bool) {
    let Some(hooks) = HOOKS.with(|h| h.get()).filter(|_| LIVE.with(|l| l.borrow().is_some())) else { return };
    let now = (hooks.current)();
    with_live(|l| l.take(now, Instant::now(), is_bar));
}

impl Live {
    fn take(&mut self, now: RunningNow, at: Instant, is_bar: bool) {
        if self.samples.back().is_some_and(|s| at.saturating_duration_since(s.at) > PAUSE) {
            self.samples.clear();
            self.between.clear();
        }
        let shares = now.parts.iter().map(|p| {
            let used = p.used?;
            let (used_at, cpu) = (used.at.unwrap_or(at), used.cpu?);
            // Each was read at a time of its own, however long the others took, and not every time. One that was started again has none of
            // its own before.
            let (was, between) = self.samples.iter().rev().find_map(|s| {
                let was = s.parts.iter().find(|b| b.part == p.part)?.used.filter(|was| was.began == used.began)?;
                let between = used_at.saturating_duration_since(was.at.unwrap_or(s.at));
                // Over less than this a share says little.
                (between >= Duration::from_secs(1)).then_some((was.cpu?, between))
            })?;
            let over = between.as_secs_f64() * f64::from(now.processors.max(1));
            Some((cpu.checked_sub(was)?.as_secs_f64() / over).min(1.0))
        });
        let mut shares: Vec<Option<f64>> = shares.collect();
        // They are read one after the other, each over a time of its own: all together they had no more than there is.
        let all: f64 = shares.iter().flatten().sum();
        if all > 1.0 {
            shares.iter_mut().flatten().for_each(|share| *share /= all);
        }
        // Once it is over its page shows it as it was last: it may be another version since, or called otherwise in another language.
        for view in &mut self.views {
            let View::Part(shown) = view else { continue };
            if let Some(p) = now.parts.iter().find(|p| p.part == shown.part) {
                PartNow::clone_from(shown, p);
            }
        }
        if let Some(ask) = &mut self.ask {
            let asked = Part::Plugin(ask.id.clone());
            if let Some(p) = now.parts.iter().find(|p| p.part == asked) {
                ask.name.clone_from(&p.name);
            }
        }
        for p in &now.parts {
            if !self.seen.contains(&p.part) {
                self.seen.push(p.part.clone());
            }
        }
        let sample = Rc::new(Sample { at, parts: now.parts, shares, idle: now.idle, installed: now.installed });
        // What is read because something was pressed is no bar of its own, unless it is the first of all.
        if is_bar || self.samples.is_empty() {
            self.samples.push_back(sample.clone());
        } else {
            self.between.push(sample.clone());
        }
        self.latest = Some(sample);
        while self.samples.len() > SAMPLES || self.samples.front().is_some_and(|s| at.saturating_duration_since(s.at) > MINUTE) {
            // There are only so many bars, and a minute may have more.
            self.between.extend(self.samples.pop_front());
        }
        self.between.retain(|s| at.saturating_duration_since(s.at) <= MINUTE);
        if !self.samples.iter().any(|s| Some(s.at) == self.chosen) {
            self.chosen = None;
        }
        self.records = now.records;
    }

    fn latest(&self) -> Option<&Sample> {
        self.latest.as_deref()
    }

    /// The moment that is shown.
    fn moment(&self) -> Option<&Sample> {
        self.samples.iter().find(|s| Some(s.at) == self.chosen).map(|s| &**s).or_else(|| self.latest())
    }

    /// Whether that was before the last reading.
    fn is_past(&self) -> bool {
        self.moment().map(|m| m.at) != self.latest().map(|l| l.at)
    }

    fn find(&self, part: &Part) -> Option<&PartNow> {
        self.latest()?.parts.iter().find(|p| p.part == *part)
    }

    /// The colour of `part`: FinalTools' own three have theirs, the plug-ins the next, as they came.
    fn colour(&self, part: &Part) -> Option<usize> {
        let of = match part {
            Part::Main => 0,
            Part::Screenshot => 1,
            Part::Files => 2,
            Part::Plugin(_) => 3 + self.seen.iter().filter(|p| matches!(p, Part::Plugin(_))).position(|p| p == part)?,
        };
        (of < COLOURS).then_some(of)
    }

    fn go(&mut self, view: View) {
        self.views.push(view);
        (self.comes, self.chosen, self.failed) = (Comes::Right, None, None);
    }

    fn back(&mut self) -> bool {
        let went = self.views.pop().is_some();
        if went {
            (self.comes, self.chosen, self.failed) = (Comes::Left, None, None);
        }
        went
    }
}

impl Sample {
    /// What part `i` uses of what is looked at: in bytes, or as a share of all processors.
    fn use_of(&self, i: usize, kind: usize) -> Option<f64> {
        if kind == 0 { self.parts[i].used.map(|u| u.memory as f64) } else { self.shares[i] }
    }

    /// All of those `of` holds for; none when none of them could be read.
    fn all(&self, kind: usize, of: impl Fn(&PartNow) -> bool) -> Option<f64> {
        let all = (0..self.parts.len()).filter(|i| of(&self.parts[*i])).filter_map(|i| self.use_of(i, kind)).reduce(|a, b| a + b);
        // Divided, they may come to a little more than all of it.
        if kind == 1 { all.map(|share| share.min(1.0)) } else { all }
    }

    /// The time of the processor was read, and there is none before to go by: the next reading has one. One of a moment that is `past` never
    /// gets any.
    fn waits(&self, i: usize, kind: usize, past: bool) -> bool {
        !past && kind == 1 && self.shares[i].is_none() && self.parts[i].used.is_some_and(|u| u.cpu.is_some())
    }

    fn says(&self, i: usize, kind: usize, past: bool) -> String {
        match self.use_of(i, kind) {
            Some(u) => amount(u, kind),
            None if self.waits(i, kind, past) => text::reading().into(),
            None if self.parts[i].is_stopped() => text::stopped().into(),
            None => text::unread().into(),
        }
    }
}

fn amount(used: f64, kind: usize) -> String {
    if kind == 0 { bytes(used as u64) } else { percent((used * 1000.0).round() as u32) }
}

fn level(state: State) -> Option<Level> {
    match state {
        State::Unjudged => None,
        State::Well => Some(Level::Info),
        State::High => Some(Level::Warning),
        State::Unwell => Some(Level::Error),
    }
}

fn icon(part: &Part) -> Option<RowIcon> {
    match part {
        // Devices, Crop, FolderHorizontal.
        Part::Main => Some(RowIcon::Tile('\u{E772}')),
        Part::Screenshot => Some(RowIcon::Tile('\u{E7A8}')),
        Part::Files => Some(RowIcon::Tile('\u{F12B}')),
        Part::Plugin(_) => None,
    }
}

fn key(part: &Part) -> String {
    match part {
        Part::Main => "main".into(),
        Part::Screenshot => "screenshot".into(),
        Part::Files => "files".into(),
        Part::Plugin(id) => format!("plugin {id}"),
    }
}

/// How it stands, with why.
fn stands(p: &PartNow) -> String {
    let why = p.why.join(tr!("；", "; "));
    if why.is_empty() { p.state.name().into() } else { trf!("{}：{why}", "{}: {why}", p.state.name()) }
}

fn secs() -> u64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

// ---- what shows

/// Another number for each place of the page: each is scrolled by itself.
pub(super) fn place() -> u32 {
    with_live(|l| match l.views.last() {
        None => 0,
        Some(View::Records) => 1,
        Some(View::Record(_)) => 2,
        Some(View::Part(p)) => 3 + l.seen.iter().position(|s| *s == p.part).unwrap_or(0) as u32,
    })
    .unwrap_or(0)
}

pub(super) fn drawn() -> Drawn {
    with_live(|l| {
        let mut items = Vec::new();
        l.bars = l.samples.iter().map(|s| s.at).collect();
        l.processes = l.latest().map_or_else(Vec::new, |now| now.parts.iter().map(|p| (p.part.clone(), p.process)).collect());
        let (back, title, picture) = match l.views.last() {
            None => (None, String::new(), None),
            Some(View::Part(p)) => (Some(text::title()), p.name.clone(), p.picture.clone()),
            Some(View::Records) => (Some(text::title()), text::records().into(), None),
            Some(View::Record(s)) => {
                let from = match l.views.iter().rev().nth(1) {
                    Some(View::Part(p)) => p.name.clone(),
                    _ => text::records().into(),
                };
                let bar = Some(Bar { back: Some((ids::BACK, from)), title: text::records().into(), picture: None });
                record_items(s, &mut items);
                return Drawn { items, bar, comes: l.comes, sheet: l.ask.as_ref().map(asks), ..Drawn::default() };
            }
        };
        match l.views.last() {
            None => l.main_items(&mut items),
            Some(View::Records) => l.records_items(&mut items),
            _ => l.part_items(&mut items),
        }
        let bar = back.map(|name| Bar { back: Some((ids::BACK, name.into())), title, picture });
        Drawn { items, bar, comes: l.comes, sheet: l.ask.as_ref().map(asks), ..Drawn::default() }
    })
    .unwrap_or_default()
}

fn asks(a: &Ask) -> Sheet {
    Sheet::Ask {
        picture: a.picture.clone(),
        icon: None,
        title: text::ask(a, &a.name),
        note: String::new(),
        texts: vec![kit::text(if a.asks { text::ask_note() } else { text::ask_anew() })],
        buttons: vec![kit::button(ids::CANCEL, text::cancel()), kit::strong_if(ids::DO, if a.again { text::restart() } else { text::end() }, true)],
    }
}

/// What is to be said of `parts`, over their rows or those of a moment before (`past`).
fn verdict(parts: &[PartNow], past: bool) -> Verdict {
    let count = |state| parts.iter().filter(|p| p.state == state).count();
    let (bad, high, none) = (count(State::Unwell), count(State::High), count(State::Unjudged));
    let (level, title, mut note) = match (bad, high) {
        // Nobody said of any that it is well.
        (0, 0) if count(State::Well) == 0 => (None, text::none_found().to_string(), String::new()),
        (0, 0) => (Some(Level::Info), text::well().to_string(), String::new()),
        (0, _) => (Some(Level::Warning), text::high(high), String::new()),
        (_, 0) => (Some(Level::Error), text::unwell(bad), String::new()),
        _ => (Some(Level::Error), text::unwell(bad), text::high_too(high)),
    };
    // The screenshot program is never judged by itself.
    let none = none - parts.iter().filter(|p| p.part == Part::Screenshot && p.state == State::Unjudged).count();
    if none > 0 {
        if !note.is_empty() {
            note.push_str(tr!("", " "));
        }
        note.push_str(&if past { text::unjudged_now(none) } else { text::unjudged(none) });
    }
    Verdict { level, title, note }
}

impl Live {
    fn main_items(&mut self, items: &mut Vec<Item>) {
        let Some(latest) = self.latest() else { return };
        let past = self.is_past();
        items.push(Item::Verdict(verdict(&latest.parts, past)));
        let unwell: Vec<&PartNow> = latest.parts.iter().filter(|p| p.state == State::Unwell).collect();
        if !unwell.is_empty() {
            let rows = unwell.iter().enumerate().map(|(i, p)| {
                let set = if matches!(p.part, Part::Plugin(_)) { kit::act(text::restart()) } else { kit::info(State::Unwell.name()) };
                kit::row(ids::UNWELL + i as Id, &p.name, set).detail(&p.why.join("\n"))
            });
            items.push(Item::Group(kit::group("", rows)));
        }
        // What could not be started again may be none of them.
        items.extend(self.failed.map(|again| kit::warn(text::not_done(again))));
        let unwell = unwell.into_iter().map(|p| p.part.clone()).collect();
        items.push(Item::Usage(Box::new(self.usage(None))));
        let Some(moment) = self.moment() else { return };
        let mut order: Vec<usize> = (0..moment.parts.len()).collect();
        let bad = |i: usize| match moment.parts[i].state {
            State::Unwell => 2,
            State::High => 1,
            _ => 0,
        };
        let used = |i: usize| moment.use_of(i, self.kind).unwrap_or(-1.0);
        order.sort_by(|&a, &b| bad(b).cmp(&bad(a)).then(used(b).total_cmp(&used(a))));
        let rows = order.iter().map(|&i| {
            let p = &moment.parts[i];
            Ware {
                key: key(&p.part),
                picture: p.picture.clone(),
                icon: icon(&p.part),
                name: p.name.clone(),
                line: stands(p),
                tone: if p.state == State::Unwell { kit::Tone::Warning } else { kit::Tone::Secondary },
                level: Some(level(p.state)),
                value: (moment.says(i, self.kind, past), moment.says(i, 1 - self.kind, past)),
                end: None,
                ..Ware::default()
            }
        });
        items.push(Item::Shelf { id: ids::LIST, rows: rows.collect(), empty: Vec::new() });
        let order = order.iter().map(|&i| moment.parts[i].clone()).collect();
        if moment.idle > 0 {
            items.push(kit::note(&text::idle(moment.idle)));
        }
        let count = if self.records.is_empty() { tr!("没有", "None").to_string() } else { self.records.len().to_string() };
        items.push(Item::Group(kit::group("", [kit::row(ids::RECORDS, text::records(), kit::link(&count))])));
        (self.rows, self.unwell) = (order, unwell);
    }

    /// What is used at the moment shown and over the minute, by all of them or by one.
    fn usage(&self, one: Option<&Part>) -> Usage {
        let kind = self.kind;
        let of = |p: &PartNow| one.is_none_or(|o| p.part == *o);
        let Some(moment) = self.moment() else { return Usage::default() };
        let total = moment.all(kind, of);
        let stopped = moment.parts.iter().filter(|p| of(p)).all(PartNow::is_stopped);
        let ours = || (0..moment.parts.len()).filter(|i| of(&moment.parts[*i]));
        let past = self.is_past();
        let waits = |i: &usize| moment.waits(*i, kind, past);
        let waiting = ours().filter(waits).count();
        let missing = ours().filter(|i| moment.use_of(*i, kind).is_none() && !waits(i) && !moment.parts[*i].is_stopped()).count();
        let mut note = match (kind, total) {
            (0, Some(t)) if moment.installed > 0 => text::of_memory(&percent((t * 1000.0 / moment.installed as f64).round() as u32), moment.installed),
            (0, _) => text::used().into(),
            _ => text::of_computer().into(),
        };
        if one.is_none() && total.is_some() {
            if missing > 0 {
                note.push_str(&text::left_out(missing));
            }
            if waiting > 0 {
                note.push_str(&text::left_waiting(waiting));
            }
        }
        let mut shares: Vec<Share> = Vec::new();
        if let Some(total) = total.filter(|t| one.is_none() && *t > 0.0) {
            let part = |u: f64| (u * 1000.0 / total).round() as u32;
            let mut rest = 0.0;
            for (i, p) in moment.parts.iter().enumerate() {
                let Some(u) = moment.use_of(i, kind) else { continue };
                match self.colour(&p.part) {
                    Some(c) => shares.push(Share { colour: Some(c), name: p.name.clone(), value: amount(u, kind), part: part(u) }),
                    None => rest += u,
                }
            }
            shares.sort_by_key(|s| s.colour);
            if rest > 0.0 {
                shares.push(Share { colour: None, name: text::others().into(), value: amount(rest, kind), part: part(rest) });
            }
        }
        let all: Vec<Option<f64>> = self.samples.iter().map(|s| s.all(kind, of)).collect();
        let between = self.between.iter().filter_map(|s| s.all(kind, of));
        let peak = all.iter().flatten().copied().chain(between).reduce(f64::max);
        let most = peak.unwrap_or(0.0);
        let chosen = self.chosen.and_then(|at| self.samples.iter().position(|s| s.at == at));
        let since = self.latest().map_or(0, |l| l.at.saturating_duration_since(moment.at).as_secs_f64().round() as u64);
        Usage {
            id: ids::MINUTE,
            kinds: Some((ids::KIND, vec![text::memory().into(), text::processor().into()], kind)),
            total: total.map_or_else(|| if waiting > 0 { text::reading() } else if stopped { text::stopped() } else { text::unread() }.into(), |t| amount(t, kind)),
            note,
            shares,
            room: SAMPLES,
            bars: all.iter().map(|u| u.map(|u| if most > 0.0 { (u * 1000.0 / most).round() as u32 } else { 0 })).collect(),
            chosen,
            is_past: self.samples.back().map(|s| s.at) != self.latest().map(|l| l.at),
            peak: peak.map_or_else(|| text::minute().into(), |most| text::peak(&amount(most, kind))),
            when: if chosen.is_some() { text::then(since) } else { text::now().into() },
            back: chosen.map(|_| kit::button(ids::NOW, text::to_now())),
        }
    }

    fn part_items(&mut self, items: &mut Vec<Item>) {
        let Some(View::Part(kept)) = self.views.last() else { return };
        let here = self.find(&kept.part);
        let is_plugin = matches!(kept.part, Part::Plugin(_));
        let p = here.cloned().unwrap_or_else(|| PartNow { state: State::Unjudged, why: vec![text::none_runs().into()], used: None, claimed: None, place: kept.place.clone().map(|p| Place { used: None, ..p }), processes: Vec::new(), runs: false, ends: false, asks: false, ..PartNow::clone(kept) });
        let mut buttons: Vec<Button> = Vec::new();
        if is_plugin && here.is_some() {
            buttons.push(kit::button(ids::RESTART, text::restart()));
            if p.ends {
                buttons.push(kit::button(ids::END, text::end()));
            }
        }
        items.push(Item::Hero(Hero { picture: p.picture.clone(), icon: icon(&p.part), name: p.name.clone(), line: p.version.clone(), buttons, ..Hero::default() }));
        items.push(Item::Verdict(Verdict { level: level(p.state), title: p.state.name().into(), note: p.why.join("\n") }));
        items.extend(self.failed.map(|again| kit::warn(text::not_done(again))));
        if let Some(place) = &p.place {
            items.push(Item::Zones(Zones {
                // Three times the limit is the end of it.
                at: place.used.filter(|_| place.limit > 0).map(|c| {
                    let zone = match health::of_memory(c, place.limit) {
                        State::Unwell => 2,
                        State::High => 1,
                        _ => 0,
                    };
                    ((c as f64 * 1000.0 / (place.limit as f64 * 3.0)).round().min(1000.0) as u32, zone)
                }),
                names: [State::Well, State::High, State::Unwell].map(|s| s.name().into()),
                borders: [bytes(place.limit), bytes(place.limit * 2)],
            }));
        }
        let mut rows = Vec::new();
        if let Some(place) = &p.place {
            rows.push(kit::row(ids::PLAIN, text::limit(), kit::info(&bytes(place.limit))).detail(&place.from));
        }
        if !p.is_stopped() {
            rows.push(kit::row(ids::PLAIN, text::claimed(), kit::info(&text::has(p.claimed))).detail(text::claimed_note()));
        }
        if let Some(compared) = &p.compared {
            rows.push(kit::row(ids::PLAIN, tr!("和上一版比较", "Compared with the version before"), kit::info("")).detail(compared));
        }
        if !rows.is_empty() {
            items.push(Item::Group(kit::group("", rows)));
        }
        // One that ended has its part of the minute still.
        if here.is_some() || self.samples.iter().chain(&self.between).any(|s| s.parts.iter().any(|then| then.part == p.part)) {
            items.push(Item::Usage(Box::new(self.usage(Some(&p.part)))));
        }
        // They are of the moment the numbers over them are of.
        let then = self.moment().and_then(|m| m.parts.iter().find(|then| then.part == p.part));
        if let Some(processes) = then.map(|then| &then.processes).filter(|all| !all.is_empty()) {
            let rows = processes.iter().map(|(name, used)| kit::row(ids::PLAIN, name, kit::info(&bytes(*used))));
            items.push(Item::Group(kit::group(&text::processes(processes.len()), rows)));
        }
        let listed: Vec<Record> = self.records.iter().filter(|r| r.part == p.part).cloned().collect();
        if !listed.is_empty() {
            items.push(Item::Group(kit::group(text::records(), record_rows(&listed, false))));
        }
        self.listed = listed;
        if !is_plugin {
            items.push(kit::note(text::stays()));
        } else if p.ends {
            items.push(kit::note(text::ends_note()));
        }
    }

    fn records_items(&mut self, items: &mut Vec<Item>) {
        if self.records.is_empty() {
            items.push(kit::text(text::no_records()));
            items.push(kit::note(text::records_note()));
        } else {
            items.push(Item::Group(kit::noted(kit::group("", record_rows(&self.records, true)), text::records_note())));
        }
        self.listed = self.records.clone();
    }
}

fn record_rows(all: &[Record], named: bool) -> Vec<kit::Setting> {
    let now = secs();
    all.iter()
        .enumerate()
        .map(|(i, r)| {
            let what = r.trouble.short();
            let when = if r.times > 1 { format!("{} · {}", text::times(r.times), ago(now, r.at)) } else { ago(now, r.at) };
            let (title, detail) = if named { (r.name.here().to_string(), what) } else { (what, String::new()) };
            kit::row(ids::RECORD + i as Id, &title, kit::link(&when)).detail(&detail)
        })
        .collect()
}

fn record_items(s: &Shown, items: &mut Vec<Item>) {
    items.push(kit::heading(&trf!("{}：{}", "{}: {}", s.record.name.here(), s.record.trouble.short())));
    items.push(Item::Box { text: s.text(), rows: 18 });
    if s.said.is_some() {
        items.push(Item::Group(kit::group("", [kit::row(ids::SAID, text::attach(), Set::Switch(s.attached)).detail(text::attach_note())])));
    }
    items.push(kit::buttons([kit::strong_if(ids::COPY, if s.copied == Some(true) { text::copied() } else { text::copy() }, true), kit::button(ids::DELETE, text::delete())]));
    items.push(kit::warn(if s.copied == Some(false) {
        text::not_copied()
    } else {
        match &s.stuck {
            Some(Acted::Newer(_)) => text::newer(),
            Some(_) => text::not_deleted(),
            None => "",
        }
    }));
}

// ---- what the person does

/// One step back inside the page; false where there is none.
pub(super) fn step_back() -> bool {
    with_live(|l| l.back()).unwrap_or(false)
}

/// Whether the page had a use for it, and where it leads.
pub(super) fn event(event: &Event) -> (bool, Option<Way>) {
    let Some(hooks) = HOOKS.with(|h| h.get()) else { return (false, None) };
    if with_live(|l| l.ask.is_some()).unwrap_or(false) {
        match event {
            Event::Click(ids::DO) => {
                let Some(ask) = with_live(|l| l.ask.take()).flatten() else { return (true, None) };
                return (true, agreed(hooks, ask));
            }
            Event::Click(ids::CANCEL) | Event::Escape(SHEET) => {
                with_live(|l| l.ask = None);
            }
            _ => {}
        }
        return (true, None);
    }
    match event {
        Event::Click(ids::BACK) => {
            step_back();
        }
        Event::Choose(ids::KIND, kind) if *kind < 2 => {
            with_live(|l| l.kind = *kind);
        }
        Event::Choose(ids::MINUTE, at) => {
            // What was read last is now, which goes on. That may be later than the last bar, and is then the one after it.
            with_live(|l| l.chosen = l.bars.get(*at).copied().filter(|at| l.samples.iter().any(|s| s.at == *at) && l.latest().is_none_or(|now| now.at != *at)));
        }
        Event::Click(ids::NOW) => {
            with_live(|l| l.chosen = None);
        }
        Event::Select(ids::LIST, row) => {
            with_live(|l| {
                let Some(shown) = l.rows.get(*row) else { return };
                // As it is now, or as its row has it where it is over.
                let p = l.find(&shown.part).unwrap_or(shown).clone();
                l.go(View::Part(Box::new(p)));
            });
        }
        Event::Click(ids::RECORDS) => {
            with_live(|l| l.go(View::Records));
        }
        Event::Click(ids::RESTART) | Event::Click(ids::END) => {
            let part = with_live(|l| if let Some(View::Part(p)) = l.views.last() { Some(p.part.clone()) } else { None }).flatten();
            return (true, part.and_then(|part| asked(hooks, &part, *event == Event::Click(ids::RESTART))));
        }
        Event::Click(ids::COPY) => {
            let text = with_live(|l| if let Some(View::Record(s)) = l.views.last() { Some(s.text()) } else { None }).flatten();
            if let Some(text) = text {
                let copied = (hooks.copy)(&text);
                shown(|s| (s.copied, s.stuck) = (Some(copied), None));
            }
        }
        Event::Click(ids::SAID) => shown(|s| (s.attached, s.copied) = (!s.attached, None)),
        Event::Click(ids::DELETE) => {
            let record = with_live(|l| if let Some(View::Record(s)) = l.views.last() { Some(s.record.clone()) } else { None }).flatten();
            let Some(record) = record else { return (true, None) };
            let acted = (hooks.act)(RunningAct::Delete(Box::new(record)));
            look();
            match acted {
                Acted::Done => {
                    step_back();
                }
                Acted::Newer(ref newer) => {
                    let newer = opened(hooks, *newer.clone());
                    shown(|s| *s = Shown { stuck: Some(acted), ..newer });
                }
                _ => shown(|s| (s.copied, s.stuck) = (None, Some(acted))),
            }
        }
        Event::Click(id) if *id >= ids::UNWELL => {
            let part = with_live(|l| l.unwell.get((id - ids::UNWELL) as usize).cloned()).flatten();
            return (true, part.and_then(|part| asked(hooks, &part, true)));
        }
        Event::Click(id) if (ids::RECORD..ids::RECORD + health::KEPT as Id).contains(id) => {
            let Some(record) = with_live(|l| l.listed.get((id - ids::RECORD) as usize).cloned()).flatten() else { return (true, None) };
            let shown = opened(hooks, record);
            with_live(|l| l.go(View::Record(Box::new(shown))));
        }
        _ => return (false, None),
    }
    (true, None)
}

/// `record` as it is opened.
fn opened(hooks: RunningHooks, record: Record) -> Shown {
    // Nothing is written by one that hung.
    let said = if matches!(record.trouble, Trouble::Quit { .. } | Trouble::NotStarted { .. }) { (hooks.said)(&record) } else { None };
    Shown { record, at: secs(), said, attached: false, copied: None, stuck: None }
}

fn shown(f: impl FnOnce(&mut Shown)) {
    with_live(|l| {
        if let Some(View::Record(s)) = l.views.last_mut() {
            f(s);
        }
    });
}

/// 重新启动 or 结束 was pressed: it is done, or asked first (REQ-463), by how the plug-in is at this moment. What was pressed was for the
/// process that was there as the page was drawn: about another that came in its place the person is asked as well.
/// Where it is over by itself meanwhile the page says so, and nobody wants it started for that: only what stood there as stopped is.
fn asked(hooks: RunningHooks, part: &Part, again: bool) -> Option<Way> {
    let was = with_live(|l| l.processes.iter().find(|(p, _)| p == part).and_then(|(_, process)| *process)).flatten();
    look();
    let Part::Plugin(id) = part else { return None };
    let p = with_live(|l| l.find(part).cloned()).flatten().filter(|p| if p.runs { again || p.ends } else { again && was.is_none() })?;
    if p.asks || p.process.is_some() && p.process != was {
        with_live(|l| l.ask = Some(Ask::new(p, id, again)));
        super::focus_on(ids::CANCEL);
        return None;
    }
    ends(hooks, id.clone(), again)
}

/// What `ask` asked was agreed to, which holds for the process it was asked about, as it was: nothing is done to one that was started in
/// its place or got to work meanwhile, and the person is asked about that.
fn agreed(hooks: RunningHooks, ask: Ask) -> Option<Way> {
    look();
    // It is over by itself, which the page says: there is nothing to end, and nobody wants it started for that.
    let now = with_live(|l| l.find(&Part::Plugin(ask.id.clone())).cloned()).flatten().filter(|p| p.runs && (ask.again || p.ends))?;
    if ask.is_of_another(&now) {
        with_live(|l| l.ask = Some(Ask::new(now, &ask.id, ask.again)));
        super::focus_on(ids::CANCEL);
        return None;
    }
    ends(hooks, ask.id, ask.again)
}

fn ends(hooks: RunningHooks, id: String, again: bool) -> Option<Way> {
    let acted = (hooks.act)(if again { RunningAct::Restart(id.clone()) } else { RunningAct::End(id.clone()) });
    with_live(|l| l.failed = (acted == Acted::Failed).then_some(again));
    look();
    (acted == Acted::Opens).then_some(Way::Open(id))
}

/// What the search finds the page by.
pub(super) fn words() -> Vec<&'static str> {
    vec![tr!("内存占用", "Memory use"), tr!("处理器占用", "Processor use"), text::records(), tr!("健康状态", "Health")]
}

pub(super) fn title() -> &'static str {
    text::title()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_common::health::MB;

    thread_local! {
        static NOW: RefCell<RunningNow> = RefCell::new(RunningNow::default());
        static ACTS: RefCell<Vec<RunningAct>> = const { RefCell::new(Vec::new()) };
        static COPIED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
        static ANSWER: RefCell<Acted> = const { RefCell::new(Acted::Done) };
    }

    fn plugin(id: &str) -> Part {
        Part::Plugin(id.into())
    }

    fn part(part: Part, mb: u64, cpu_ms: u64, state: State) -> PartNow {
        let name = key(&part);
        PartNow { ends: matches!(part, Part::Plugin(_)), part, name, state, used: Some(Used { memory: mb * MB, cpu: Some(Duration::from_millis(cpu_ms)), at: None, began: 1 }), claimed: Some(mb * MB), ..PartNow::default() }
    }

    fn record(id: &str, at: u64) -> Record {
        Record {
            part: plugin(id),
            name: Name { zh: id.into(), en: id.into() },
            version: "1.0.0".into(),
            app: "0.22.0".into(),
            windows: [10, 0, 26_300, 1],
            installed: 32 << 30,
            at,
            times: 1,
            trouble: Trouble::Quit { code: Some(101), ran: 60, row: 1, sent: false },
            alike: 1,
            clue: None,
            highs: Vec::new(),
            made: None,
            first: None,
            processes: Vec::new(),
            course: Vec::new(),
            wrote: None,
            event: Default::default(),
            moment: Default::default(),
            ways: Default::default(),
        }
    }

    fn begun(now: RunningNow) {
        NOW.with(|n| *n.borrow_mut() = now);
        install(RunningHooks {
            current: || NOW.with(|n| n.borrow().clone()),
            act: |a| {
                ACTS.with(|x| x.borrow_mut().push(a));
                ANSWER.with_borrow(Acted::clone)
            },
            windows: |_| {},
            said: |r| (r.part == plugin("echo")).then(|| "secret-原文".to_string()),
            copy: |t| {
                COPIED.with(|c| c.borrow_mut().push(t.to_string()));
                true
            },
        });
        enter();
    }

    fn acts() -> Vec<RunningAct> {
        ACTS.with(|x| std::mem::take(&mut *x.borrow_mut()))
    }

    fn of<T>(find: impl Fn(Item) -> Option<T>) -> T {
        drawn().items.into_iter().find_map(find).expect("the page has it")
    }

    fn usage() -> Usage {
        of(|i| if let Item::Usage(u) = i { Some(*u) } else { None })
    }

    fn rows() -> Vec<(String, String)> {
        of(|i| if let Item::Shelf { rows, .. } = i { Some(rows.into_iter().map(|w| (w.name, w.value.0)).collect()) } else { None })
    }

    fn says() -> String {
        of(|i| if let Item::Box { text, .. } = i { Some(text) } else { None })
    }

    /// REQ-461 ①: what is wrong is said first, and how many.
    #[test]
    fn the_sentence_counts_what_is_wrong() {
        let of = |states: &[State]| {
            let v = verdict(&states.iter().map(|s| part(plugin("x"), 1, 0, *s)).collect::<Vec<_>>(), false);
            (v.level, v.title, v.note)
        };
        assert_eq!(of(&[State::Unjudged, State::Unjudged]), (None, "还没有发现问题".into(), "有 2 项现在不判断，原因写在各自的行里。".into()));
        assert_eq!(of(&[State::Unjudged, State::Well]).1, "一切正常");
        assert_eq!(of(&[State::Well]), (Some(Level::Info), "一切正常".into(), String::new()));
        assert_eq!(of(&[State::High, State::Well]), (Some(Level::Warning), "有 1 项偏高".into(), String::new()));
        assert_eq!(of(&[State::High, State::Unwell, State::Unjudged]), (Some(Level::Error), "有 1 项不健康".into(), "另有 1 项偏高。有 1 项现在不判断，原因写在各自的行里。".into()));
    }

    /// K-488, K-489: the total is the sum of the rows, what is wrong comes first and then what uses most; a moment chosen turns
    /// all of it to that moment, and one step leads back.
    #[test]
    fn everything_is_of_the_moment_chosen() {
        let now = |a, b, ms| RunningNow { parts: vec![part(Part::Main, a, ms, State::Unjudged), part(plugin("echo"), b, ms / 2, State::High)], installed: 1000 * MB, processors: 4, idle: 2, ..RunningNow::default() };
        begun(now(100, 20, 0));
        let start = with_live(|l| l.samples[0].at).unwrap();
        with_live(|l| l.take(RunningNow { installed: 0, ..now(200, 50, 800) }, start + Duration::from_secs(2), true));
        with_live(|l| l.take(now(300, 50, 1600), start + Duration::from_secs(4), true));
        let u = usage();
        assert_eq!((u.total.as_str(), &u.bars[..], u.chosen), ("350 MB", &[Some(343), Some(714), Some(1000)][..], None));
        assert!(u.note.contains("35.0%"), "{}", u.note);
        assert_eq!(u.shares.iter().map(|s| (s.colour, s.part)).collect::<Vec<_>>(), [(Some(0), 857), (Some(3), 143)]);
        assert_eq!(rows(), [("plugin echo".to_string(), "50 MB".to_string()), ("main".into(), "300 MB".into())]);
        event(&Event::Choose(ids::MINUTE, 0));
        let u = usage();
        assert_eq!((u.total.as_str(), u.when.as_str(), u.chosen, u.back.is_some()), ("120 MB", "4 秒前", Some(0), true));
        assert_eq!(rows()[1].1, "100 MB");
        // The reasons are in rows that are not shown then.
        let note = || drawn().items.iter().find_map(|i| if let Item::Verdict(v) = i { Some(v.note.clone()) } else { None }).unwrap();
        assert_eq!(note(), text::unjudged_now(1));
        assert!(u.note.contains("12.0%"), "{}", u.note);
        // How much the computer has could not be read then.
        event(&Event::Choose(ids::MINUTE, 1));
        assert_eq!((usage().total.as_str(), usage().note.as_str()), ("250 MB", text::used()));
        event(&Event::Click(ids::NOW));
        assert_eq!((usage().chosen, note()), (None, text::unjudged(1)));
        // 800 ms of 2 s of 4 processors is a tenth; the first reading has none before it.
        event(&Event::Choose(ids::KIND, 1));
        let u = usage();
        assert_eq!((u.total.as_str(), &u.bars[..]), ("15.0%", &[None, Some(1000), Some(1000)][..]));
        assert_eq!(rows()[1].1, "10.0%");
        // That one never gets any.
        event(&Event::Choose(ids::MINUTE, 0));
        assert_eq!((usage().total.as_str(), rows()[1].1.as_str()), (text::unread(), text::unread()));
        event(&Event::Click(ids::NOW));
        assert!(drawn().items.iter().any(|i| matches!(i, Item::Text { text, .. } if text.contains("2 个扩展"))));
        // The minute is 60 seconds, and begins again after a pause.
        for s in 3..40 {
            with_live(|l| l.take(now(300, 50, 1600), start + Duration::from_secs(s * 2), true));
        }
        assert_eq!(usage().bars.len(), SAMPLES);
        // One more comes before the press on a bar is heard: it is the bar that was pressed, or none once that is over.
        drawn();
        with_live(|l| l.take(now(300, 50, 1600), start + Duration::from_secs(80), true));
        event(&Event::Choose(ids::MINUTE, 1));
        assert_eq!(with_live(|l| l.chosen), Some(Some(start + Duration::from_secs(22))));
        event(&Event::Choose(ids::MINUTE, 0));
        assert_eq!(with_live(|l| l.chosen), Some(None));
        with_live(|l| l.take(now(300, 50, 1600), start + Duration::from_secs(200), true));
        assert_eq!(usage().bars.len(), 1);
        leave();
    }

    /// Each was read at a time of its own: where the others took long, that is none of the time its share is over.
    #[test]
    fn a_share_is_over_the_time_between_its_own_readings() {
        let start = Instant::now();
        let read = |ms, at: u64| RunningNow { parts: vec![PartNow { used: Some(Used { memory: MB, cpu: Some(Duration::from_millis(ms)), at: Some(start + Duration::from_millis(at)), began: 1 }), ..part(plugin("echo"), 1, 0, State::Well) }], processors: 1, ..RunningNow::default() };
        begun(read(0, 2_000));
        event(&Event::Choose(ids::KIND, 1));
        let take = |ms, at, read_at| {
            with_live(|l| l.take(read(ms, read_at), start + Duration::from_millis(at), true));
            usage().total
        };
        with_live(|l| l.samples.clear());
        take(0, 2_000, 2_000);
        assert_eq!(take(50, 4_000, 2_050), text::reading(), "a full one, but for a moment");
        assert_eq!(take(550, 6_000, 3_000), "55.0%");
        assert_eq!(usage().peak, text::peak("55.0%"));
        // One that could not be read in between is no reason to have none after it.
        let unread = || {
            let mut n = read(0, 7_000);
            n.parts[0].used = n.parts[0].used.map(|u| Used { cpu: None, ..u });
            n
        };
        with_live(|l| l.take(unread(), start + Duration::from_millis(8_000), true));
        assert_eq!(usage().total, text::unread());
        assert_eq!(take(1_550, 10_000, 8_000), "20.0%");
        leave();
    }

    /// What is pressed reads again, and that is no bar: the minute stays a minute. A process started again has no share until it was
    /// read twice, however much it had of the processor by then.
    #[test]
    fn what_is_read_between_two_bars_is_none() {
        let now = |began, ms, idle| {
            let echo = part(plugin("echo"), 20, ms, State::Well);
            RunningNow { parts: vec![PartNow { used: echo.used.map(|u| Used { began, ..u }), ..echo }], processors: 1, idle, ..RunningNow::default() }
        };
        let both = |n: RunningNow, ms| RunningNow { parts: [n.parts, vec![part(Part::Main, 5, ms, State::Well)]].concat(), ..n };
        begun(now(1, 50, 0));
        let start = with_live(|l| l.samples[0].at).unwrap();
        let take = |n: RunningNow, ms| with_live(|l| l.take(n, start + Duration::from_millis(ms), ms % 2000 == 0));
        event(&Event::Choose(ids::KIND, 1));
        assert_eq!((usage().total.as_str(), usage().peak.as_str()), ("正在读取", "最近 1 分钟"), "no highest yet, which is not 0");
        // Something is pressed right before the next bar is due: that one is a bar all the same.
        take(now(1, 240, 0), 1950);
        assert!(usage().is_past && usage().bars.len() == 1);
        take(now(1, 250, 0), 2000);
        assert!(!usage().is_past);
        assert_eq!((usage().total.as_str(), usage().bars.len()), ("10.0%", 2));
        for ms in [2010, 2500, 3300] {
            take(now(2, 900, 3), ms);
        }
        assert_eq!((usage().total.as_str(), usage().bars.len()), ("正在读取", 2));
        // One that could not be read is no time of the processor.
        let mut unread = now(2, 0, 3);
        unread.parts[0].used = unread.parts[0].used.map(|u| Used { cpu: None, ..u });
        take(unread, 3350);
        assert_eq!(usage().total, text::unread());
        take(now(2, 900, 3), 4000);
        take(now(2, 1100, 3), 6000);
        assert_eq!((usage().total.as_str(), usage().bars.len()), ("10.0%", 4));
        // A sum without one that is still being read says so.
        take(both(now(2, 1300, 3), 0), 8000);
        take(both(now(3, 10, 3), 200), 10_000);
        assert!(usage().total == "10.0%" && usage().note.contains("1 项正在读取"), "{:?}", usage());
        take(now(3, 20, 3), 12_000);
        // How many did not run is of the moment too.
        let idle = || drawn().items.iter().any(|i| matches!(i, Item::Text { text, .. } if text.contains("3 个扩展")));
        assert!(idle());
        event(&Event::Choose(ids::MINUTE, 1));
        assert!(!idle());
        leave();
    }

    /// Two that were read one after the other, and had the whole processor one after the other, had no more than all of it.
    #[test]
    fn all_together_have_no_more_than_there_is() {
        let start = Instant::now();
        let read = |mine: (u64, u64), others: (u64, u64)| {
            let of = |p: Part, (ms, at)| {
                let p = part(p, 20, ms, State::Well);
                PartNow { used: p.used.map(|u| Used { at: Some(start + Duration::from_millis(at)), ..u }), ..p }
            };
            RunningNow { parts: vec![of(Part::Main, mine), of(plugin("echo"), others)], processors: 1, ..RunningNow::default() }
        };
        begun(RunningNow::default());
        with_live(|l| {
            l.samples.clear();
            l.take(read((0, 0), (0, 500)), start, true);
            l.take(read((2_000, 2_000), (500, 2_500)), start + Duration::from_millis(2_500), true);
        });
        event(&Event::Choose(ids::KIND, 1));
        let u = usage();
        assert_eq!((u.total.as_str(), u.shares.iter().map(|s| s.part).sum::<u32>()), ("100.0%", 1000), "{u:?}");
        // Where only one had it, that is all of it, whenever the other was read.
        with_live(|l| {
            l.samples.clear();
            l.take(read((0, 0), (0, 500)), start, true);
            l.take(read((2_000, 2_000), (0, 2_500)), start + Duration::from_millis(2_500), true);
        });
        let u = usage();
        assert_eq!(u.shares.iter().map(|s| s.value.as_str()).collect::<Vec<_>>(), ["100.0%", "0.0%"], "{u:?}");
        leave();
    }

    /// A minute may have more readings than there are bars: the most is of the whole of it, and of no more.
    #[test]
    fn the_most_is_of_the_whole_minute() {
        let now = |mb| RunningNow { parts: vec![part(plugin("echo"), mb, 0, State::Well)], ..RunningNow::default() };
        begun(now(50));
        let start = with_live(|l| l.samples[0].at).unwrap();
        for n in 1..=31 {
            with_live(|l| l.take(now(5), start + Duration::from_millis(1_900 * n), true));
        }
        assert_eq!((usage().bars.len(), usage().peak.as_str()), (SAMPLES, "最近 1 分钟，最高 50 MB"));
        with_live(|l| l.take(now(5), start + Duration::from_millis(60_500), true));
        assert_eq!(usage().peak, "最近 1 分钟，最高 5 MB");
        leave();
    }

    /// On a part's own page the processes are those of the moment chosen, as the number over them is.
    #[test]
    fn the_processes_are_of_the_moment_chosen() {
        let now = |all: &[u64]| RunningNow { parts: vec![PartNow { processes: all.iter().map(|mb| (format!("{mb}.exe"), mb * MB)).collect(), ..part(plugin("echo"), all.iter().sum(), 0, State::Well) }], ..RunningNow::default() };
        begun(now(&[5, 7]));
        let start = with_live(|l| l.samples[0].at).unwrap();
        with_live(|l| l.take(now(&[5]), start + Duration::from_secs(2), true));
        drawn();
        event(&Event::Select(ids::LIST, 0));
        let named = || drawn().items.iter().flat_map(|i| if let Item::Group(g) = i { g.rows.iter().map(|r| r.title.clone()).collect() } else { Vec::new() }).filter(|t| t.ends_with(".exe")).collect::<Vec<_>>();
        assert_eq!((usage().total.as_str(), named()), ("5 MB", vec!["5.exe".to_string()]));
        event(&Event::Choose(ids::MINUTE, 0));
        assert_eq!((usage().total.as_str(), named()), ("12 MB", vec!["5.exe".to_string(), "7.exe".into()]));
        // The most is of all that was read, also between two bars, and only for a minute. It goes by the name it has now.
        with_live(|l| {
            let more = now(&[20]);
            let echo = PartNow { name: "Echo".into(), ..more.parts[0].clone() };
            l.take(RunningNow { parts: vec![echo], ..more }, start + Duration::from_millis(2400), false);
        });
        assert_eq!((usage().peak.as_str(), usage().bars), ("最近 1 分钟，最高 20 MB", vec![Some(600), Some(250)]));
        assert_eq!(drawn().bar.map(|b| b.title).as_deref(), Some("Echo"));
        // It ended between two bars: what it had is still to be seen, and the last bar is not now.
        with_live(|l| l.take(RunningNow::default(), start + Duration::from_millis(2500), false));
        assert_eq!((usage().total.as_str(), usage().back.is_some(), named().len()), ("12 MB", true, 2));
        event(&Event::Click(ids::NOW));
        assert_eq!((usage().total.as_str(), named().len()), ("没有运行", 0));
        event(&Event::Choose(ids::MINUTE, 1));
        assert_eq!((usage().total.as_str(), usage().chosen, usage().is_past), ("5 MB", Some(1), true));
        event(&Event::Choose(ids::MINUTE, 2));
        assert_eq!((usage().total.as_str(), usage().chosen), ("没有运行", None), "behind the last bar is now");
        leave();
    }

    /// However many are unhealthy, the button of each is its own.
    #[test]
    fn each_of_many_is_started_again_by_its_own_button() {
        let parts = (0..60).map(|i| part(plugin(&format!("p{i}")), 1, 0, State::Unwell)).collect();
        begun(RunningNow { parts, records: vec![record("echo", secs())], ..RunningNow::default() });
        drawn();
        acts();
        event(&Event::Click(ids::UNWELL + 45));
        assert_eq!(acts(), [RunningAct::Restart("p45".into())]);
        leave();
    }

    /// The colour of the place goes by the limit itself: twice the limit is not past it.
    #[test]
    fn the_zone_is_the_one_it_is_judged_by() {
        for (used, zone) in [(10 * MB, 0), (10 * MB + 1, 1), (20 * MB, 1), (20 * MB + 1, 2)] {
            begun(RunningNow { parts: vec![PartNow { place: Some(Place { used: Some(used), limit: 10 * MB, from: String::new() }), ..part(plugin("echo"), 20, 0, State::High) }], ..RunningNow::default() });
            drawn();
            event(&Event::Select(ids::LIST, 0));
            assert_eq!(of(|i| if let Item::Zones(z) = i { z.at.map(|at| at.1) } else { None }), zone);
            leave();
        }
    }

    /// REQ-463: what is only reserved is told on the page of each, also of one that is judged with another, as no trouble.
    #[test]
    fn what_is_reserved_is_told_beside_what_is_in_use() {
        let now = |place| RunningNow { parts: vec![PartNow { claimed: Some(200 * MB), place, runs: true, ..part(Part::Screenshot, 5, 0, State::Unjudged) }], ..RunningNow::default() };
        for place in [None, Some(Place { used: Some(5 * MB), limit: 10 * MB, from: String::new() })] {
            begun(now(place));
            drawn();
            event(&Event::Select(ids::LIST, 0));
            let told = drawn().items.iter().any(|i| matches!(i, Item::Group(g) if g.rows.iter().any(|r| r.title == "申请的内存" && r.detail.contains("多不算问题") && matches!(&r.set, Set::Info(t, _) if t == "200 MB"))));
            assert!(told);
            leave();
        }
    }

    /// REQ-461 ⑥: what could not be read is never a 0.
    #[test]
    fn what_cannot_be_read_says_so() {
        begun(RunningNow { parts: vec![PartNow { used: None, runs: true, ..part(Part::Files, 0, 0, State::Unjudged) }, part(Part::Main, 10, 0, State::Well), PartNow { used: None, ..part(plugin("echo"), 0, 0, State::Unwell) }], ..RunningNow::default() });
        assert_eq!(rows()[2], ("files".to_string(), "读不到".to_string()));
        // One that stopped has nothing to be read.
        assert_eq!(rows()[0], ("plugin echo".to_string(), "没有运行".to_string()));
        assert!(usage().note.contains("1 项读不到"));
        leave();
    }

    /// K-498: one with a window open or at work is asked about first, with 取消 under the keyboard; any other is ended at once.
    #[test]
    fn ending_asks_only_where_something_could_be_lost() {
        let now = |asks| RunningNow { parts: vec![PartNow { asks, runs: true, process: Some(1), ..part(plugin("echo"), 20, 0, State::Unwell) }], ..RunningNow::default() };
        begun(now(true));
        acts();
        drawn();
        event(&Event::Select(ids::LIST, 0));
        event(&Event::Click(ids::END));
        assert!(matches!(drawn().sheet, Some(Sheet::Ask { ref title, .. }) if title.contains("结束")));
        for no in [Event::Click(ids::CANCEL), Event::Escape(SHEET)] {
            event(&no);
            assert!(drawn().sheet.is_none() && acts().is_empty());
            event(&Event::Click(ids::END));
        }
        // It was started again meanwhile: that one was not asked about.
        for (process, used) in [(2, true), (3, false), (4, false)] {
            NOW.with(|n| n.borrow_mut().parts.iter_mut().for_each(|p| (p.process, p.used) = (Some(process), p.used.filter(|_| used))));
            event(&Event::Click(ids::DO));
            assert!(drawn().sheet.is_some() && acts().is_empty(), "{process}, also where nothing of it can be read");
        }
        // One that is idle has nothing to lose, and nobody says that it has.
        let note = || match drawn().sheet {
            Some(Sheet::Ask { texts, .. }) => texts,
            _ => panic!("it is asked"),
        };
        let says = |what: &str| matches!(&note()[..], [Item::Text { text, .. }] if text == what);
        assert!(says(text::ask_note()));
        NOW.with(|n| n.borrow_mut().parts.iter_mut().for_each(|p| (p.process, p.asks, p.name) = (Some(5), false, "another".into())));
        event(&Event::Click(ids::DO));
        assert!(says(text::ask_anew()) && acts().is_empty());
        // That it has by now is said before anything is done.
        NOW.with(|n| n.borrow_mut().parts.iter_mut().for_each(|p| p.asks = true));
        event(&Event::Click(ids::DO));
        assert!(says(text::ask_note()) && acts().is_empty());
        assert!(matches!(drawn().sheet, Some(Sheet::Ask { ref title, .. }) if title.contains("another")));
        event(&Event::Click(ids::DO));
        assert_eq!(acts(), [RunningAct::End("echo".into())]);
        // It was over by itself before the answer came: nothing is ended, and nothing started.
        NOW.with(|n| *n.borrow_mut() = now(true));
        look();
        for (button, gone) in [(ids::END, true), (ids::RESTART, true), (ids::END, false), (ids::RESTART, false)] {
            event(&Event::Click(button));
            assert!(drawn().sheet.is_some());
            NOW.with(|n| {
                let mut n = n.borrow_mut();
                // One that is kept running still stands there.
                n.parts.iter_mut().for_each(|p| (p.runs, p.process, p.used) = (false, None, None));
                n.parts.retain(|_| !gone);
            });
            assert_eq!(event(&Event::Click(ids::DO)), (true, None));
            assert!(drawn().sheet.is_none() && acts().is_empty());
            NOW.with(|n| *n.borrow_mut() = now(true));
            look();
        }
        NOW.with(|n| *n.borrow_mut() = now(false));
        drawn();
        event(&Event::Click(ids::RESTART));
        assert_eq!(acts(), [RunningAct::Restart("echo".into())]);
        // Another came in its place before the press was heard: that is asked about, though it has nothing to lose.
        for (button, act) in [(ids::END, RunningAct::End("echo".into())), (ids::RESTART, RunningAct::Restart("echo".into()))] {
            drawn();
            NOW.with(|n| n.borrow_mut().parts.iter_mut().for_each(|p| p.process = Some(p.process.unwrap_or(0) + 1)));
            event(&Event::Click(button));
            assert!(says(text::ask_anew()) && acts().is_empty());
            event(&Event::Click(ids::DO));
            assert_eq!(acts(), std::slice::from_ref(&act));
            drawn();
            event(&Event::Click(button));
            assert_eq!(acts(), [act], "nothing came since");
        }
        // It was over by itself before the press was heard: nothing is started, until it is pressed for that.
        let runs = |runs: bool| NOW.with(|n| n.borrow_mut().parts.iter_mut().for_each(|p| (p.runs, p.process) = (runs, runs.then_some(9))));
        for button in [ids::END, ids::RESTART] {
            runs(true);
            look();
            drawn();
            runs(false);
            assert_eq!(event(&Event::Click(button)), (true, None));
            assert!(drawn().sheet.is_none() && acts().is_empty(), "{button}");
        }
        event(&Event::Click(ids::RESTART));
        assert_eq!(acts(), [RunningAct::Restart("echo".into())]);
        runs(true);
        look();
        // From the list of what is unhealthy too; one that runs only with its panel opens in the input window.
        assert!(step_back() && !step_back());
        drawn();
        ANSWER.set(Acted::Opens);
        let (_, way) = event(&Event::Click(ids::UNWELL));
        assert_eq!(way, Some(Way::Open("echo".into())));
        // That it could not be started is said, though nothing is unhealthy any more.
        ANSWER.set(Acted::Failed);
        NOW.with(|n| n.borrow_mut().parts.iter_mut().for_each(|p| p.state = State::Well));
        ends(HOOKS.with(|h| h.get()).unwrap(), "echo".into(), true);
        assert!(drawn().items.iter().any(|i| matches!(i, Item::Text { text, .. } if text == text::not_started())));
        ends(HOOKS.with(|h| h.get()).unwrap(), "echo".into(), false);
        // In whatever language the window is by now.
        let other = ft_common::lang::with(ft_common::lang::Lang::En, || (drawn().items, text::not_ended()));
        assert!(other.0.iter().any(|i| matches!(i, Item::Text { text, .. } if text == other.1)));
        assert!(drawn().items.iter().any(|i| matches!(i, Item::Text { text, .. } if text == text::not_ended())));
        acts();
        ANSWER.set(Acted::Done);
        leave();
    }

    /// K-495: what is copied is what is shown, the plug-in's own words only behind their switch, which is off each time.
    #[test]
    fn a_record_is_copied_as_it_is_shown() {
        let now = RunningNow { parts: vec![part(plugin("echo"), 20, 0, State::Well)], records: vec![record("other", secs() - 120), record("echo", secs() - 60)], ..RunningNow::default() };
        begun(now);
        let copied = || {
            event(&Event::Click(ids::COPY));
            COPIED.with(|c| c.borrow_mut().pop()).expect("something is copied")
        };
        event(&Event::Click(ids::RECORDS));
        drawn();
        event(&Event::Click(ids::RECORD + 1));
        assert!(says().contains("退出代码") && !says().contains("secret"), "{}", says());
        assert_eq!(copied(), says());
        event(&Event::Click(ids::SAID));
        assert!(says().contains("secret-原文"));
        assert_eq!(copied(), says());
        // In the other language it is another text, which nobody copied.
        let is_copied = || with_live(|l| matches!(l.views.last(), Some(View::Record(s)) if s.copied == Some(true)));
        assert_eq!(is_copied(), Some(true));
        language_changed();
        assert_eq!(is_copied(), Some(false));
        step_back();
        drawn();
        event(&Event::Click(ids::RECORD + 1));
        assert!(!says().contains("secret"));
        step_back();
        // The other has none, and its page is left once it is deleted.
        drawn();
        event(&Event::Click(ids::RECORD));
        assert!(!drawn().items.iter().any(|i| matches!(i, Item::Group(_))));
        acts();
        event(&Event::Click(ids::DELETE));
        assert!(matches!(&acts()[..], [RunningAct::Delete(r)] if r.part == plugin("other")));
        assert_eq!(drawn().bar.map(|b| b.title), Some("异常记录".into()));
        // One that is another by now is shown as it is, and is there still.
        event(&Event::Click(ids::RECORD + 1));
        NOW.with(|n| n.borrow_mut().records.iter_mut().for_each(|r| r.times = 7));
        let newer = NOW.with(|n| n.borrow().records[1].clone());
        ANSWER.set(Acted::Newer(Box::new(newer)));
        event(&Event::Click(ids::DELETE));
        assert!(says().contains("一共 7 次"), "{}", says());
        assert!(drawn().items.iter().any(|i| matches!(i, Item::Text { text, .. } if text == text::newer())));
        ANSWER.set(Acted::Done);
        leave();
    }

    /// Its own page stays when it ends, and says so; only its own records are on it.
    #[test]
    fn the_page_of_one_that_ended_says_so() {
        let mut now = RunningNow { parts: vec![PartNow { place: Some(Place { used: Some(45 * MB), limit: 10 * MB, from: "通用".into() }), ..part(plugin("echo"), 20, 0, State::Unwell) }], records: vec![record("other", secs()), record("echo", secs())], ..RunningNow::default() };
        begun(now.clone());
        drawn();
        event(&Event::Select(ids::LIST, 0));
        assert!(drawn().items.iter().any(|i| matches!(i, Item::Zones(z) if z.at == Some((1000, 2)))), "past the end is at the end");
        assert_eq!(with_live(|l| l.listed.len()), Some(1));
        let before = now.parts.remove(0);
        NOW.with(|n| *n.borrow_mut() = now);
        look();
        let Item::Hero(hero) = drawn().items.remove(0) else { panic!("the head") };
        assert!(hero.buttons.is_empty());
        // So it does where it ended between the picture and the press of its row.
        step_back();
        NOW.with(|n| n.borrow_mut().parts.push(part(plugin("echo"), 20, 0, State::Well)));
        look();
        drawn();
        NOW.with(|n| n.borrow_mut().parts.clear());
        look();
        event(&Event::Select(ids::LIST, 0));
        assert!(matches!(drawn().items.first(), Some(Item::Hero(h)) if h.name == "plugin echo"));
        step_back();
        with_live(|l| l.go(View::Part(Box::new(before.clone()))));
        assert_eq!(of(|i| if let Item::Verdict(v) = i { Some(v.note) } else { None }), "现在没有运行");
        assert_eq!(of(|i| if let Item::Zones(z) = i { Some(z.at) } else { None }), None, "what it had is over");
        assert!(!drawn().items.iter().any(|i| matches!(i, Item::Group(g) if g.rows.iter().any(|r| r.title == text::claimed()))));
        // Nobody reads it again in another language: nothing of the one before is left.
        let from = || drawn().items.iter().any(|i| matches!(i, Item::Group(g) if g.rows.iter().any(|r| r.title == text::limit() && r.detail == "通用")));
        assert!(from());
        with_live(|l| {
            let Some(View::Part(p)) = l.views.last_mut() else { panic!("its page") };
            p.names = Some(Name { zh: "回声".into(), en: "Echo".into() });
        });
        ft_common::lang::with(ft_common::lang::Lang::En, || {
            language_changed();
            assert!(!from());
            assert_eq!(drawn().bar.map(|b| b.title), Some("Echo".into()));
        });
        leave();
    }
}
