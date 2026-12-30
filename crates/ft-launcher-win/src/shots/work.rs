//! The thread that has everything that can be found, with the texts, and answers the searches. It also says when the next
//! picture is read, by the program of [`super::reader`].

use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use ft_launcher_core::settings::{ReadPictures, ShotSearch};
use ft_shots_core::class::{Facts, Folder};
use ft_shots_core::index::{Found, Index};
use ft_shots_core::query::{Asked, Calendar, Query};
use ft_shots_core::record::Own;
use ft_shots_core::texts::{Outcome, Texts};
use ft_shots_core::wire::{FromReader, Language, Source, ToReader, VERSION};
use ft_shots_core::{Place, TextKey, Time};
use ft_ui::picture::Picture;

use super::clips::{Clips, Image};
use super::look::{Ask, Change, Said, Wanted};
use super::reader::{Answer, Launch, Line, Which, Whole, MANY};
use super::system::Calm;
use super::{ShotsNow, State, Why};
use crate::util::{guarded, log};

/// The settings all this goes by.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Choice {
    pub search: ShotSearch,
    /// 保存文件夹 and 录屏文件夹
    pub saved: Vec<u16>,
    pub films: Vec<u16>,
}

pub enum Order {
    Follow(Choice),
    Find { id: u64, text: String, all: bool },
    /// Its file or item turned out to be gone.
    Gone(Place),
    /// FinalTools made this file.
    Saved(Own, Vec<u16>),
    /// The extension copied a picture ([`Clips::note`]).
    Copied(u32, Own),
    /// The clipboard history is there.
    History(Box<dyn Clips>),
    HistoryChanged,
    Thumb { place: Place, width: u32, height: u32 },
    /// A picture file is to be copied. The answer is dropped when it cannot be read.
    Whole(Vec<u16>, Sender<Whole>),
    /// A picture is to be pinned: where it is, and what FinalTools said of it when it made it.
    Origin(Place, Sender<(Source, Option<Own>)>),
    /// The input window opened, or was hidden.
    Shown(bool),
    ReadAgain,
    /// Which languages are there?
    Look,
    /// What [`Calm`] says may be another now.
    Calm,
    Files(Said),
    Heard(Which, u64, Answer),
    End,
}

pub enum News {
    On(bool),
    Found { id: u64, found: Found },
    /// Other results than the last ones may be there now.
    Changed,
    /// The file there holds something else than before, or is gone.
    Other(Place),
    Now(ShotsNow),
    /// `None` when none can be made.
    Thumb { place: Place, width: u32, height: u32, picture: Option<Picture> },
    /// There were too many to make this one. It may be asked for again.
    Unmade { place: Place, width: u32, height: u32 },
}

/// What this thread asks of the rest of the world.
pub struct World {
    pub files: Box<dyn Fn(Ask) + Send>,
    pub tell: Box<dyn Fn(News) + Send>,
    pub launch: Launch,
    pub calm: Box<dyn Fn() -> Calm + Send>,
    /// The languages of Windows, in the order the person put them in.
    pub languages: Box<dyn Fn() -> Vec<String> + Send>,
    pub calendar: Box<dyn Calendar + Send>,
}

/// REQ-1529. The reader says so itself after 30 seconds; it is ended when it does not.
const LIMIT: Duration = Duration::from_secs(33);
const THUMB_LIMIT: Duration = Duration::from_secs(10);
/// What copies a picture has 3 seconds for all of it.
const COPY_LIMIT: Duration = Duration::from_secs(3);
/// Of the thumbnails that were asked for, so many wait: those that were asked for last.
const THUMBS: usize = 32;
/// So many of the pictures to be read are planned at once.
const PLANNED: usize = 64;
/// How often is it seen whether a full-screen program is still in front.
const LOOKS: Duration = Duration::from_secs(3);
const SELDOM: Duration = Duration::from_secs(60);
/// Texts of what is gone are deleted this long after (SAFE-1504 has a minute): what was only moved is back by then.
const SWEPT: Duration = Duration::from_secs(5);
const RETRY: Duration = Duration::from_secs(10);
/// How long changes are gathered before they are told.
const GATHERED: Duration = Duration::from_millis(100);
const COUNTED: Duration = Duration::from_millis(500);
/// A picture is new while it is not older than this when it is found (REQ-1528, on battery).
const NEW: Time = 10 * 60_000;

/// A picture that is being read.
struct Busy {
    id: u64,
    key: TextKey,
    place: Place,
    language: String,
}

/// A thumbnail that is being made.
struct Drawing {
    id: u64,
    place: Place,
    /// What was there when it was asked for.
    key: Option<TextKey>,
    width: u32,
    height: u32,
}

pub struct Worker {
    world: World,
    choice: Option<Choice>,
    wanted: Wanted,
    /// The number of [`Ask::Follow`]: what was found for an earlier one does not count.
    of: u64,
    index: Index,
    texts: Texts,
    /// All files were looked at once.
    whole: bool,
    /// The drives that are there.
    here: HashSet<u64>,
    clips: Option<Box<dyn Clips>>,
    /// What is known of each item of the history, as a sum; `None` before it was asked.
    items: Option<HashMap<u64, u64>>,
    /// Records of copies from before the history is there.
    notes: Vec<(u32, Own)>,
    find: Option<(u64, String, bool)>,
    /// Pictures that came while the program runs.
    fresh: VecDeque<TextKey>,

    texts_line: Line,
    thumbs_line: Line,
    asked: u64,
    busy: Option<Busy>,
    /// The picture during which the reader ended.
    again: Option<TextKey>,
    asks_languages: bool,
    languages: Option<Vec<Language>>,
    language: Option<Language>,
    /// Pictures to be read, the newest first, with how many were and are to be read. `None` when they have to be counted.
    plan: Option<VecDeque<(TextKey, Place)>>,
    read: u64,
    left: u64,
    state: State,
    recording: bool,
    /// Nothing can be written now.
    full: Option<Instant>,

    thumbs: Vec<(Place, u32, u32)>,
    drawing: Option<Drawing>,
    copies_line: Line,
    copying: Option<(u64, Sender<Whole>)>,

    clear: Option<Instant>,
    sweep: Option<Instant>,
    look: Option<Instant>,
    changed: Option<Instant>,
    count: Option<Instant>,
    said: Option<ShotsNow>,
}

fn utf16(path: &std::path::Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str().encode_wide().collect()
}

fn now_ms() -> Time {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as Time)
}

/// Where the pixels are. `None` for an item of a history that is not there yet.
fn source_of(place: &Place, clips: Option<&dyn Clips>) -> Option<Source> {
    match place {
        Place::File(path) => Some(Source::File { path: path.clone() }),
        Place::Clip(id) => clips.map(|c| Source::Pixels { path: utf16(&c.pixels(*id)) }),
    }
}

/// REQ-1526: Simplified Chinese, else Traditional Chinese, else the first of the languages of Windows that can be used.
fn automatic<'a>(installed: &'a [Language], wanted: &[String]) -> Option<&'a Language> {
    let parts = |tag: &str| tag.to_ascii_lowercase().split('-').map(str::to_string).collect::<Vec<_>>();
    let chinese = |script: &str, places: &[&str]| {
        installed.iter().find(|l| {
            let p = parts(&l.tag);
            let other = p.iter().any(|x| (x == "hans" || x == "hant") && x != script);
            p[0] == "zh" && !other && p[1..].iter().any(|x| x == script || places.contains(&x.as_str()))
        })
    };
    let one = |tag: &String| {
        let same = installed.iter().find(|l| l.tag.eq_ignore_ascii_case(tag));
        same.or_else(|| installed.iter().find(|l| parts(&l.tag)[0] == parts(tag)[0]))
    };
    chinese("hans", &["cn", "sg"]).or_else(|| chinese("hant", &["tw", "hk", "mo"])).or_else(|| wanted.iter().find_map(one))
}

impl Worker {
    pub fn new(world: World, texts: Texts, orders: Sender<Order>) -> Worker {
        Worker {
            world,
            choice: None,
            wanted: Wanted::default(),
            of: 0,
            index: Index::default(),
            texts,
            whole: false,
            here: HashSet::new(),
            clips: None,
            items: None,
            notes: Vec::new(),
            find: None,
            fresh: VecDeque::new(),
            texts_line: Line::new(Which::Texts, orders.clone()),
            thumbs_line: Line::new(Which::Thumbs, orders.clone()),
            copies_line: Line::new(Which::Copies, orders),
            asked: 0,
            busy: None,
            again: None,
            asks_languages: false,
            languages: None,
            language: None,
            plan: None,
            read: 0,
            left: 0,
            state: State::Off,
            recording: false,
            full: None,
            thumbs: Vec::new(),
            drawing: None,
            copying: None,
            clear: None,
            sweep: None,
            look: None,
            changed: None,
            count: None,
            said: None,
        }
    }

    pub fn run(&mut self, orders: &Receiver<Order>) {
        loop {
            let order = match self.next() {
                None => orders.recv().map_err(|_| RecvTimeoutError::Disconnected),
                Some(at) => orders.recv_timeout(at.saturating_duration_since(Instant::now())),
            };
            // All that waits is taken in before a search is answered, and only the last search is.
            let first = match order {
                Ok(order) => Some(order),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return self.stop(),
            };
            for order in first.into_iter().chain(orders.try_iter().take(1000)) {
                if matches!(order, Order::End) {
                    return self.stop();
                }
                guarded("the shots", || self.take(order, Instant::now()));
            }
            guarded("the shots, in turn", || self.tick(Instant::now()));
        }
    }

    fn stop(&mut self) {
        self.texts_line.stop();
        self.thumbs_line.stop();
        self.copies_line.stop();
    }

    fn is_on(&self) -> bool {
        self.wanted.on
    }

    fn reads(&self) -> bool {
        self.choice.as_ref().is_some_and(|c| c.search.on && c.search.read == ReadPictures::On)
    }

    pub fn take(&mut self, order: Order, now: Instant) {
        match order {
            Order::Follow(choice) => self.follow(choice, now),
            Order::Find { id, text, all } => self.find = Some((id, text, all)),
            Order::Gone(place) => {
                if self.is_on() {
                    self.index.remove(&place);
                    match place {
                        // It comes again when it is there after all.
                        Place::File(path) => (self.world.files)(Ask::Look(path)),
                        Place::Clip(id) => {
                            // As if it were another one now: it comes again when it is there after all, and is seen to go
                            // when it is not.
                            if let Some(sum) = self.items.as_mut().and_then(|items| items.get_mut(&id)) {
                                *sum = !*sum;
                            }
                            self.history(true, now);
                        }
                    }
                    self.is_another(now, true);
                }
            }
            Order::Saved(own, path) => (self.world.files)(Ask::Made(own, path)),
            Order::Copied(seq, own) => match &self.clips {
                Some(c) => c.note(seq, own),
                None => {
                    self.notes.push((seq, own));
                    if self.notes.len() > 8 {
                        self.notes.remove(0);
                    }
                }
            },
            Order::History(clips) => {
                self.notes.drain(..).for_each(|(seq, own)| clips.note(seq, own));
                self.clips = Some(clips);
                self.history(true, now);
            }
            Order::HistoryChanged => self.history(false, now),
            Order::Thumb { place, width, height } => {
                if self.is_on() {
                    self.wants_thumb(place, width, height);
                } else {
                    (self.world.tell)(News::Unmade { place, width, height });
                }
            }
            Order::Whole(path, to) => self.copy(path, to, now),
            Order::Origin(place, to) => {
                let own = self.index.own(&place);
                if let Some(source) = self.source(&place) {
                    let _ = to.send((source, own));
                }
            }
            Order::Shown(true) => {
                (self.world.files)(Ask::Shown);
                if self.reads() {
                    self.texts.load();
                }
            }
            Order::Shown(false) => {
                self.texts.rest();
                self.thumbs.clear();
            }
            Order::ReadAgain => {
                if self.reads() {
                    self.clear_texts(now);
                    (self.again, self.full) = (None, None);
                    self.texts_line.forgive();
                    self.is_another(now, true);
                }
            }
            Order::Look => {
                self.asks_languages = true;
                self.texts_line.forgive();
            }
            Order::Calm => {
                let recording = (self.world.calm)().recording;
                if self.recording != recording {
                    self.recording = recording;
                    (self.world.files)(Ask::Recording(recording));
                }
                self.look = None;
            }
            Order::Files(said) => self.files(said, now),
            Order::Heard(which, run, answer) => self.heard(which, run, answer, now),
            Order::End => {}
        }
    }

    // ---- what there is

    fn follow(&mut self, choice: Choice, now: Instant) {
        if self.choice.as_ref() == Some(&choice) {
            return;
        }
        let first = self.choice.is_none();
        let (was_on, read) = (self.is_on(), self.reads());
        let language = self.choice.as_ref().and_then(|c| c.search.language.clone());
        let on = choice.search.on;
        let added = choice.search.added.iter().map(|p| p.encode_utf16().collect()).collect();
        let wanted = Wanted { on, saved: choice.saved.clone(), films: choice.films.clone(), added };
        self.choice = Some(choice);
        if first || on != was_on {
            self.of += 1;
            self.index = Index::default();
            self.items = None;
            self.fresh.clear();
            self.here.clear();
            self.thumbs.clear();
            self.whole = false;
            self.sweep = None;
        }
        if first || wanted != self.wanted {
            self.wanted = wanted.clone();
            (self.world.files)(Ask::Follow(wanted, self.of));
        }
        if first || on != was_on {
            (self.world.tell)(News::On(on));
            self.history(true, now);
        }
        if !self.reads() {
            // Also at the start: it may have been switched off in the settings file (REQ-1530).
            if first || read {
                self.texts_line.stop();
                self.busy = None;
                self.clear_texts(now);
            }
        } else if self.choice.as_ref().and_then(|c| c.search.language.as_ref()) != language.as_ref() || !read {
            self.texts_line.forgive();
            self.choose_language();
        }
        self.is_another(now, true);
    }

    fn clear_texts(&mut self, now: Instant) {
        let cleared = self.texts.clear();
        if let Err(e) = &cleared {
            log(&format!("shots: some texts could not be deleted ({:?}); tried again", e.kind()));
        }
        self.clear = cleared.is_err().then(|| now + RETRY);
    }

    /// Results are other ones, and with `texts` which of them are to be read.
    fn is_another(&mut self, now: Instant, texts: bool) {
        self.changed.get_or_insert(now + GATHERED);
        self.count.get_or_insert(now + COUNTED);
        if texts {
            // On battery a new one may be read.
            (self.plan, self.look) = (None, None);
        }
    }

    fn files(&mut self, said: Said, now: Instant) {
        match said {
            Said::Files(of, changes) if of == self.of && self.is_on() => {
                for c in changes {
                    match c {
                        Change::Put(facts) => {
                            if self.whole && !facts.film && facts.at > now_ms() - NEW {
                                self.is_fresh(facts.text);
                            }
                            // One that is new may have the place of one that went a moment ago.
                            if self.index.text_key(&facts.place).map_or(self.whole, |was| was != facts.text) {
                                (self.world.tell)(News::Other(facts.place.clone()));
                            }
                            self.index.put(*facts);
                        }
                        Change::Gone(path) => {
                            let place = Place::File(path);
                            self.index.remove(&place);
                            (self.world.tell)(News::Other(place));
                        }
                    }
                }
                self.sweep.get_or_insert(now + SWEPT);
                self.is_another(now, true);
            }
            Said::Whole(of) if of == self.of => {
                self.whole = true;
                self.sweep.get_or_insert(now + SWEPT);
                let c = self.index.counts();
                log(&format!("shots: {} screenshots, {} recordings, {} pictures", c.shots, c.films, c.pictures));
            }
            Said::Volume(volume, there) => {
                if there {
                    self.here.insert(volume);
                } else {
                    self.here.remove(&volume);
                }
            }
            Said::Files(..) | Said::Whole(_) => {}
        }
    }

    fn is_fresh(&mut self, key: TextKey) {
        if !self.fresh.contains(&key) {
            self.fresh.push_back(key);
        }
        if self.fresh.len() > 4 * PLANNED {
            self.fresh.pop_front();
        }
    }

    /// The pictures in the clipboard history, again.
    fn history(&mut self, again: bool, now: Instant) {
        if !self.is_on() {
            return;
        }
        let Some(images) = self.clips.as_mut().and_then(|c| c.images(again)) else { return };
        let sum = |i: &Image| {
            let mut h = DefaultHasher::new();
            let own = i.own.as_ref().map(|o| (o.class, o.at, &o.program));
            (i.at, i.size, &i.program, &i.writer, i.web, own).hash(&mut h);
            h.finish()
        };
        let old = self.items.take();
        let known = old.as_ref();
        let items: HashMap<u64, u64> = images.iter().map(|i| (i.id, sum(i))).collect();
        let mut times: Vec<Time> = images.iter().map(|i| i.at).collect();
        times.sort_unstable();
        let mut others = false;
        for i in images {
            if known.and_then(|k| k.get(&i.id)) == items.get(&i.id) {
                continue;
            }
            others = true;
            let text = TextKey::Clip(i.id);
            if known.is_some_and(|k| !k.contains_key(&i.id)) {
                self.is_fresh(text);
            }
            let program = i.own.as_ref().and_then(|o| o.program.clone()).or_else(|| i.program.map(|p| p.to_string()));
            self.index.put(Facts {
                place: Place::Clip(i.id),
                folder: Folder::Clipboard,
                name: String::new(),
                at: i.own.as_ref().map_or(i.at, |o| o.at),
                film: false,
                size: Some(i.size),
                own: i.own,
                program,
                writer: i.writer,
                web: i.web,
                downloaded: false,
                online_only: false,
                text,
            });
        }
        for id in old.iter().flat_map(|k| k.keys()).filter(|id| !items.contains_key(id)) {
            others = true;
            self.index.remove(&Place::Clip(*id));
        }
        if old.is_none() || others {
            (self.world.files)(Ask::Clips(times));
            self.sweep.get_or_insert(now + SWEPT);
            self.is_another(now, true);
        }
        self.items = Some(items);
    }

    /// Deletes the texts of all that is gone (SAFE-1504). What cannot be seen now is not.
    fn sweep(&mut self, now: Instant) {
        self.sweep = None;
        if !self.whole || !self.is_on() {
            // It is asked for again once all was looked at.
            return;
        }
        let keys = self.index.text_keys();
        let (here, history) = (&self.here, self.items.is_some());
        let alive = |key: &TextKey| {
            keys.contains(key)
                || match key {
                    TextKey::Clip(_) => !history,
                    TextKey::File { id, .. } => !here.contains(&id.volume),
                }
        };
        if let Err(e) = self.texts.keep(&alive) {
            log(&format!("shots: some texts could not be deleted ({:?}); tried again", e.kind()));
            self.sweep = Some(now + RETRY);
        }
        // A damaged drawer goes with all that is in it: the others of it are read again (SAFE-1507).
        self.plan = None;
    }

    // ---- in turn

    /// When there is something to do again.
    pub fn next(&self) -> Option<Instant> {
        let times = [self.clear, self.sweep, self.look, self.changed, self.count, self.full];
        times.into_iter().flatten().chain(self.texts_line.next()).chain(self.thumbs_line.next()).chain(self.copies_line.next()).min()
    }

    pub fn tick(&mut self, now: Instant) {
        let due = |at: Option<Instant>| at.is_some_and(|at| at <= now);
        if let Some((id, text, all)) = self.find.take() {
            self.answer(id, &text, all);
        }
        if due(self.clear) {
            self.clear_texts(now);
            // What was read before it went is to be read again.
            self.is_another(now, true);
        }
        if due(self.sweep) {
            self.sweep(now);
        }
        self.look = self.look.filter(|at| *at > now);
        self.full = self.full.filter(|at| *at > now);
        if self.thumbs_line.is_late(now) {
            self.thumb_failed(now);
        }
        if self.texts_line.is_late(now) {
            self.read_failed(true, now);
        }
        if self.copies_line.is_late(now) {
            self.copy_failed(now);
        }
        self.copies_line.tick(now);
        self.thumbs_line.tick(now);
        self.texts_line.tick(now);
        self.draw(now);
        let was = self.state;
        self.state = self.read_next(now);
        if self.state != was {
            // The state alone, not each picture (SAFE-1505).
            if !matches!((was, self.state), (State::Reading, State::Done) | (State::Done, State::Reading)) {
                log(&format!("shots: reading is {:?}", self.state));
            }
            self.count = Some(now);
        }
        if due(self.changed) {
            self.changed = None;
            if self.is_on() {
                (self.world.tell)(News::Changed);
            }
        }
        if due(self.count) || self.said.is_none() && self.choice.is_some() {
            self.count = None;
            self.say_now();
        }
    }

    fn answer(&mut self, id: u64, text: &str, all: bool) {
        if !self.is_on() {
            return;
        }
        let reads = self.reads();
        let found = match Query::parse(text, &*self.world.calendar) {
            Some(q) => self.index.find(&q, reads.then_some(&mut self.texts), all),
            None => Found { asked: Asked::Text, main: Vec::new(), main_total: 0, others: Vec::new(), others_total: 0, needs_reading: false },
        };
        (self.world.tell)(News::Found { id, found });
    }

    fn say_now(&mut self) {
        let Some(choice) = &self.choice else { return };
        let now = ShotsNow {
            choice: choice.search.clone(),
            counts: self.index.counts(),
            read: self.read,
            left: self.left,
            state: self.state,
            languages: self.languages.clone(),
            language_in_use: self.language.clone(),
        };
        if self.said.as_ref() != Some(&now) {
            self.said = Some(now.clone());
            (self.world.tell)(News::Now(now));
        }
    }

    // ---- the text in pictures

    fn choose_language(&mut self) {
        let chosen = self.choice.as_ref().and_then(|c| c.search.language.as_deref());
        let language = self.languages.as_ref().and_then(|all| {
            let chosen = chosen.and_then(|c| all.iter().find(|l| l.tag.eq_ignore_ascii_case(c)));
            chosen.or_else(|| automatic(all, &(self.world.languages)())).cloned()
        });
        if language != self.language {
            self.language = language;
            self.plan = None;
        }
    }

    /// Counts what was and is to be read, and which are the next. New ones are always among them: on battery only they are
    /// read, however many newer ones from before there are.
    fn plan(&mut self, language: &str) {
        let all = self.index.readable();
        let total = all.len() as u64;
        let mut left = 0;
        let mut plan = VecDeque::new();
        for one in all.into_iter().filter(|r| !self.texts.is_read(&r.0, language)) {
            left += 1;
            if plan.len() < PLANNED || self.fresh.contains(&one.0) {
                plan.push_back(one);
            }
        }
        (self.read, self.left) = (total - left, left);
        self.plan = Some(plan);
    }

    /// Has the next picture read, when it may be. What it says is how that is.
    fn read_next(&mut self, now: Instant) -> State {
        let reads = self.reads();
        if !reads {
            (self.read, self.left) = (0, 0);
        }
        let idle = if reads { self.state } else { State::Off };
        if self.texts_line.is_busy() {
            return if reads && self.busy.is_some() { State::Reading } else { idle };
        }
        if self.asks_languages || reads && self.languages.is_none() {
            if self.texts_line.is_paused(now) {
                return if reads && self.texts_line.failures >= MANY { State::Waiting(Why::Stopped) } else { idle };
            }
            if self.texts_line.ask(&mut self.world.launch, &ToReader::Languages {}, LIMIT, now) {
                return if reads && idle == State::Off { State::Reading } else { idle };
            }
            return idle;
        }
        if !reads {
            return State::Off;
        }
        let Some(language) = self.language.as_ref().map(|l| l.tag.clone()) else { return State::Waiting(Why::NoLanguage) };
        if !self.whole {
            // The newest ones are not known before.
            return State::Reading;
        }
        if self.plan.as_ref().is_none_or(|p| p.is_empty() && self.left > 0) {
            self.plan(&language);
        }
        if self.clear.is_some() {
            // What is read now would be deleted with the rest.
            return State::Waiting(Why::Stopped);
        }
        let Some(plan) = self.plan.as_mut().filter(|p| !p.is_empty()) else { return State::Done };
        if self.full.is_some() || self.texts_line.is_paused(now) {
            let stopped = self.full.is_some() || self.texts_line.failures >= MANY;
            return if stopped { State::Waiting(Why::Stopped) } else { State::Reading };
        }
        if self.look.is_some() {
            return self.state;
        }
        let calm = (self.world.calm)();
        let why = calm.waits();
        let next = if calm.battery { plan.iter().position(|p| self.fresh.contains(&p.0)) } else { Some(0) };
        let Some(next) = next.filter(|_| why.is_none()) else {
            // Of the others it is told ([`Order::Calm`]), as a rule.
            self.look = Some(now + if why == Some(Why::FullScreen) { LOOKS } else { SELDOM });
            return State::Waiting(why.unwrap_or(Why::Battery));
        };
        let Some((key, place)) = plan.remove(next) else { return State::Done };
        let Some(source) = source_of(&place, self.clips.as_deref()) else { return State::Reading };
        self.asked += 1;
        let ask = ToReader::Read { id: self.asked, source, language: language.clone() };
        if self.texts_line.ask(&mut self.world.launch, &ask, LIMIT, now) {
            self.busy = Some(Busy { id: self.asked, key, place, language });
        } else {
            plan.insert(next, (key, place));
        }
        State::Reading
    }

    fn is_read(&mut self, outcome: Outcome, now: Instant) {
        let Some(busy) = self.busy.take() else { return };
        self.again = None;
        if !self.reads() {
            return;
        }
        if self.index.text_key(&busy.place) != Some(busy.key) {
            // It went, was moved or was changed meanwhile, and this may be of another one that is there now. It is read
            // again where it is.
            self.plan = None;
            return;
        }
        if let Err(e) = self.texts.put(busy.key, &busy.language, outcome) {
            log(&format!("shots: a text could not be saved ({:?}); reading waits", e.kind()));
            self.full = Some(now + SELDOM);
            self.plan = None;
            return;
        }
        self.changed.get_or_insert(now + GATHERED);
        if self.language.as_ref().is_none_or(|l| l.tag != busy.language) {
            // Another language was chosen meanwhile: it is to be read once more.
            self.plan = None;
        }
        self.left = self.left.saturating_sub(1);
        self.read += 1;
        self.count.get_or_insert(now + COUNTED);
    }

    /// The reader ended, or is ended for taking too long.
    fn read_failed(&mut self, late: bool, now: Instant) {
        // When it did not even begin, it is not the picture.
        let ready = self.texts_line.ready;
        self.texts_line.failed(now);
        let Some(busy) = self.busy.as_ref() else { return };
        if ready && (late || self.again == Some(busy.key)) {
            self.is_read(Outcome::Failed, now);
        } else {
            // Once more. The same picture comes first, but for newer ones.
            self.again = Some(busy.key);
            self.busy = None;
            self.plan = None;
        }
    }

    fn heard(&mut self, which: Which, run: u64, answer: Answer, now: Instant) {
        let line = match which {
            Which::Texts => &mut self.texts_line,
            Which::Thumbs => &mut self.thumbs_line,
            Which::Copies => &mut self.copies_line,
        };
        if !line.is_of(run) {
            return;
        }
        match (which, answer) {
            (_, Answer::Said(FromReader::Ready { version: VERSION })) => line.ready = true,
            (Which::Texts, Answer::Ended | Answer::Said(FromReader::Ready { .. })) => self.read_failed(false, now),
            (Which::Thumbs, Answer::Ended | Answer::Said(FromReader::Ready { .. })) => self.thumb_failed(now),
            (Which::Copies, Answer::Ended | Answer::Said(FromReader::Ready { .. })) => self.copy_failed(now),
            (Which::Texts, Answer::Said(FromReader::Languages { list })) => {
                line.answered(now);
                self.asks_languages = false;
                self.languages = Some(list);
                self.choose_language();
                self.count = Some(now);
            }
            (Which::Texts, Answer::Said(FromReader::Text { id, text })) if self.busy.as_ref().is_some_and(|b| b.id == id) => {
                line.answered(now);
                self.is_read(Outcome::Text(text), now);
            }
            (Which::Texts, Answer::Said(FromReader::Failed { id })) if self.busy.as_ref().is_some_and(|b| b.id == id) => {
                line.answered(now);
                self.is_read(Outcome::Failed, now);
            }
            (Which::Thumbs, Answer::Thumb { id, width, height, pixels }) if self.drawing.as_ref().is_some_and(|d| d.id == id) => {
                line.answered(now);
                self.drawn(Picture::from_straight_bgra(width, height, &pixels));
            }
            (Which::Thumbs, Answer::Said(FromReader::Failed { id })) if self.drawing.as_ref().is_some_and(|d| d.id == id) => {
                line.answered(now);
                self.drawn(None);
            }
            (Which::Copies, Answer::Picture { id, whole }) if self.copying.as_ref().is_some_and(|c| c.0 == id) => {
                line.answered(now);
                if let Some((_, to)) = self.copying.take() {
                    let _ = to.send(whole);
                }
            }
            (Which::Copies, Answer::Said(FromReader::Failed { id })) if self.copying.as_ref().is_some_and(|c| c.0 == id) => {
                line.answered(now);
                self.copying = None;
            }
            _ => {}
        }
    }

    // ---- copied and pinned

    fn source(&self, place: &Place) -> Option<Source> {
        source_of(place, self.clips.as_deref())
    }

    /// The person waits for it: whatever is copied still, or failed before, does not hold it up.
    fn copy(&mut self, path: Vec<u16>, to: Sender<Whole>, now: Instant) {
        if self.copies_line.is_busy() {
            self.copies_line.stop();
        }
        self.copies_line.forgive();
        self.asked += 1;
        let ask = ToReader::Picture { id: self.asked, source: Source::File { path } };
        let asked = self.copies_line.ask(&mut self.world.launch, &ask, COPY_LIMIT, now);
        self.copying = asked.then_some((self.asked, to));
    }

    fn copy_failed(&mut self, now: Instant) {
        self.copies_line.failed(now);
        self.copying = None;
    }

    // ---- thumbnails

    /// The last one asked for is made first.
    fn wants_thumb(&mut self, place: Place, width: u32, height: u32) {
        let one = (place, width, height);
        self.thumbs.retain(|t| *t != one);
        self.thumbs.push(one);
        if self.thumbs.len() > THUMBS {
            let (place, width, height) = self.thumbs.remove(0);
            (self.world.tell)(News::Unmade { place, width, height });
        }
    }

    fn draw(&mut self, now: Instant) {
        while !self.thumbs_line.is_busy() && !self.thumbs_line.is_paused(now) {
            let Some((place, width, height)) = self.thumbs.pop() else { return };
            let source = match &place {
                Place::File(path) => Source::File { path: path.clone() },
                Place::Clip(id) => {
                    let Some(clips) = &self.clips else {
                        (self.world.tell)(News::Unmade { place, width, height });
                        continue;
                    };
                    if let Some(picture) = clips.thumbnail(*id) {
                        (self.world.tell)(News::Thumb { place, width, height, picture: Some(picture) });
                        continue;
                    }
                    Source::Pixels { path: utf16(&clips.pixels(*id)) }
                }
            };
            self.asked += 1;
            let ask = ToReader::Thumb { id: self.asked, source, width, height };
            if self.thumbs_line.ask(&mut self.world.launch, &ask, THUMB_LIMIT, now) {
                let key = self.index.text_key(&place);
                self.drawing = Some(Drawing { id: self.asked, place, key, width, height });
            } else {
                self.thumbs.push((place, width, height));
            }
        }
    }

    fn drawn(&mut self, picture: Option<Picture>) {
        let Some(Drawing { place, key, width, height, .. }) = self.drawing.take() else { return };
        let now = self.index.text_key(&place);
        if now.is_some() && now != key {
            // Another picture is there now, and this may be of the one before.
            self.wants_thumb(place, width, height);
            return;
        }
        if now != key {
            // It went. Whatever comes to its place has a thumbnail of its own.
            (self.world.tell)(News::Unmade { place, width, height });
            return;
        }
        (self.world.tell)(News::Thumb { place, width, height, picture });
    }

    fn thumb_failed(&mut self, now: Instant) {
        self.thumbs_line.failed(now);
        self.drawn(None);
    }
}

#[cfg(test)]
mod tests {
    use super::super::reader::{Hear, Program};
    use super::*;
    use ft_shots_core::query::Day;
    use ft_shots_core::texts::Drawers;
    use ft_shots_core::wire::receive;
    use ft_shots_core::{Class, FileId};
    use std::io;
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    use std::sync::mpsc::channel;
    use std::sync::{Arc, Mutex};

    type Shared<T> = Arc<Mutex<T>>;

    #[derive(Clone, Default)]
    struct Memory(Shared<HashMap<u32, Vec<u8>>>, Arc<AtomicBool>);

    impl Drawers for Memory {
        fn list(&self) -> Vec<u32> {
            self.0.lock().unwrap().keys().copied().collect()
        }
        fn read(&self, drawer: u32) -> Option<Vec<u8>> {
            self.0.lock().unwrap().get(&drawer).cloned()
        }
        fn write(&self, drawer: u32, plain: &[u8]) -> io::Result<()> {
            self.0.lock().unwrap().insert(drawer, plain.to_vec());
            Ok(())
        }
        fn remove(&self, drawer: u32) -> io::Result<()> {
            if self.1.load(SeqCst) {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            self.0.lock().unwrap().remove(&drawer);
            Ok(())
        }
    }

    impl Memory {
        /// Whether nothing can be deleted.
        fn locked(&self, locked: bool) {
            self.1.store(locked, SeqCst);
        }
        fn has(&self, text: &str) -> bool {
            self.0.lock().unwrap().values().any(|d| String::from_utf8_lossy(d).contains(text))
        }
    }

    struct Noon;

    impl Calendar for Noon {
        fn today(&self) -> Day {
            Day { year: 2026, month: 12, day: 31 }
        }
        fn start(&self, _: Day) -> Time {
            0
        }
    }

    /// A reader the test plays.
    struct Played {
        sent: Receiver<ToReader>,
        hear: Option<Hear>,
        finished: Arc<AtomicBool>,
        dropped: Arc<AtomicBool>,
    }

    struct Fake {
        sent: Sender<ToReader>,
        finished: Arc<AtomicBool>,
        dropped: Arc<AtomicBool>,
    }

    impl Program for Fake {
        fn send(&self, frame: Vec<u8>) -> io::Result<()> {
            self.sent.send(receive(&mut &frame[..])?).map_err(|_| io::ErrorKind::BrokenPipe.into())
        }
        fn finish(&mut self) {
            self.finished.store(true, SeqCst);
        }
        fn has_ended(&self) -> bool {
            false
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            self.dropped.store(true, SeqCst);
        }
    }

    /// The pictures, whether they are others since they were asked for, and the notes.
    type Copied = (Vec<(u64, Time, Option<Own>)>, bool, Vec<u32>);

    #[derive(Clone, Default)]
    struct Copies(Shared<Copied>);

    impl Clips for Copies {
        fn images(&mut self, again: bool) -> Option<Vec<Image>> {
            let mut all = self.0.lock().unwrap();
            let other = std::mem::take(&mut all.1);
            let image = |(id, at, own): &(u64, Time, Option<Own>)| Image { id: *id, at: *at, size: (30, 20), program: Some("Edge".into()), writer: None, web: false, own: own.clone() };
            (other || again).then(|| all.0.iter().map(image).collect())
        }
        fn note(&self, seq: u32, _: Own) {
            self.0.lock().unwrap().2.push(seq);
        }
        fn pixels(&self, id: u64) -> std::path::PathBuf {
            format!("{id}.pixels").into()
        }
        fn thumbnail(&self, id: u64) -> Option<Picture> {
            (id == 1).then(|| Picture::from_straight_bgra(1, 1, &[0; 4])).flatten()
        }
    }

    struct Bench {
        w: Worker,
        orders: Receiver<Order>,
        asks: Receiver<Ask>,
        news: Receiver<News>,
        started: Receiver<Played>,
        calm: Shared<Calm>,
        missing: Arc<AtomicBool>,
        drawers: Memory,
        /// The time as the worker is told it.
        t: Instant,
        choice: Choice,
    }

    const S: Duration = Duration::from_secs(1);
    const V: u64 = 9;

    fn languages(tags: &[&str]) -> Vec<Language> {
        tags.iter().map(|t| Language { tag: t.to_string(), name: t.to_string() }).collect()
    }

    fn path(n: u64) -> Vec<u16> {
        format!(r"C:\shots\{n}.png").encode_utf16().collect()
    }

    fn key(n: u64) -> TextKey {
        TextKey::File { id: FileId { volume: V, file: n.into() }, size: 1, modified: 0 }
    }

    /// A screenshot of the time `at`.
    fn shot(n: u64, at: Time) -> Change {
        Change::Put(Box::new(Facts {
            place: Place::File(path(n)),
            folder: Folder::WindowsShots,
            name: format!("{n}.png"),
            at,
            film: false,
            size: None,
            own: None,
            program: None,
            writer: None,
            web: false,
            downloaded: false,
            online_only: false,
            text: key(n),
        }))
    }

    impl Bench {
        fn new() -> Bench {
            Bench::on(Memory::default())
        }

        fn on(drawers: Memory) -> Bench {
            let (tx, orders) = channel();
            let (files, asks) = channel();
            let (tell, news) = channel();
            let (starts, started) = channel();
            let (calm, missing) = <(Shared<Calm>, Arc<AtomicBool>)>::default();
            let (is, none) = (calm.clone(), missing.clone());
            let world = World {
                files: Box::new(move |a| drop(files.send(a))),
                tell: Box::new(move |n| drop(tell.send(n))),
                launch: Box::new(move |hear| {
                    if none.load(SeqCst) {
                        return Err(io::ErrorKind::NotFound.into());
                    }
                    let (sent, rx) = channel();
                    let (finished, dropped) = <(Arc<AtomicBool>, Arc<AtomicBool>)>::default();
                    let _ = starts.send(Played { sent: rx, hear: Some(hear), finished: finished.clone(), dropped: dropped.clone() });
                    Ok(Box::new(Fake { sent, finished, dropped }))
                }),
                calm: Box::new(move || *is.lock().unwrap()),
                languages: Box::new(|| vec!["fr-CA".into(), "en-GB".into()]),
                calendar: Box::new(Noon),
            };
            let w = Worker::new(world, Texts::open(Box::new(drawers.clone())), tx);
            let search = ShotSearch { read: ReadPictures::On, ..ShotSearch::default() };
            let mut b = Bench { w, orders, asks, news, started, calm, missing, drawers, t: Instant::now(), choice: Choice { search, ..Choice::default() } };
            b.follow(|_| {});
            b
        }

        fn follow(&mut self, change: impl FnOnce(&mut ShotSearch)) {
            change(&mut self.choice.search);
            self.take(Order::Follow(self.choice.clone()));
        }

        fn take(&mut self, o: Order) {
            self.w.take(o, self.t);
            self.go(Duration::ZERO);
        }

        /// Lets this much time pass, as the worker sees it.
        fn go(&mut self, time: Duration) {
            let end = self.t + time;
            loop {
                while let Ok(o) = self.orders.try_recv() {
                    self.w.take(o, self.t);
                }
                self.w.tick(self.t);
                match self.w.next().filter(|n| *n <= end) {
                    // The same moment again would be a loop without an end.
                    Some(n) if n > self.t => self.t = n,
                    Some(_) => panic!("it does not wait"),
                    None => break,
                }
            }
            self.t = end;
        }

        fn files(&mut self, changes: Vec<Change>) {
            self.take(Order::Files(Said::Files(self.w.of, changes)));
        }

        /// All pictures there are, the last one being the newest.
        fn whole(&mut self, changes: Vec<Change>) {
            self.files(changes);
            self.take(Order::Files(Said::Volume(V, true)));
            self.take(Order::Files(Said::Whole(self.w.of)));
        }

        /// A reader that has started and said which languages there are.
        fn reader(&mut self) -> Played {
            let p = self.started.try_recv().expect("a reader");
            assert!(matches!(p.sent.try_recv(), Ok(ToReader::Start { version: VERSION })));
            self.says(&p, FromReader::Ready { version: VERSION });
            p
        }

        fn with_languages(&mut self) -> Played {
            let p = self.reader();
            assert!(matches!(p.sent.try_recv(), Ok(ToReader::Languages {})));
            self.says(&p, FromReader::Languages { list: languages(&["en-US", "zh-Hant-TW", "zh-Hans-CN"]) });
            p
        }

        fn says(&mut self, p: &Played, m: FromReader) {
            assert!(p.hear.as_ref().unwrap().say(Answer::Said(m)));
            self.go(Duration::ZERO);
        }

        /// The next picture that is read, by its number.
        fn read(&mut self, p: &Played) -> Option<(u64, u64, String)> {
            self.go(Duration::ZERO);
            match p.sent.try_recv().ok()? {
                ToReader::Read { id, source: Source::File { path }, language } => {
                    let name = String::from_utf16(&path).unwrap();
                    let n = name.trim_start_matches(r"C:\shots\").trim_end_matches(".png").parse().unwrap();
                    Some((id, n, language))
                }
                _ => panic!("something else was asked"),
            }
        }

        fn reads(&mut self, p: &Played, n: u64) -> u64 {
            let (id, which, _) = self.read(p).unwrap_or_else(|| panic!("{n} is not read: {:?}", self.w.state));
            assert_eq!(which, n);
            id
        }

        fn text(&mut self, p: &Played, n: u64, text: &str) {
            let id = self.reads(p, n);
            self.says(p, FromReader::Text { id, text: text.into() });
        }

        fn ends(&mut self, mut p: Played) {
            p.hear = None;
            self.go(Duration::ZERO);
        }

        fn found(&mut self, text: &str) -> Vec<Place> {
            self.take(Order::Find { id: 7, text: text.into(), all: false });
            let found = self.news.try_iter().filter_map(|n| if let News::Found { id: 7, found } = n { Some(found) } else { None }).last();
            found.expect("an answer").main.into_iter().map(|h| h.place).collect()
        }

        fn state(&mut self) -> (State, u64, u64) {
            self.go(S);
            let now = self.w.said.clone().unwrap();
            (now.state, now.read, now.left)
        }
    }

    #[test]
    fn pictures_are_read_one_at_a_time_and_the_newest_first() {
        let mut b = Bench::new();
        let p = b.with_languages();
        assert!(b.read(&p).is_none(), "which is the newest is not known yet");
        b.whole((1..=3).map(|n| shot(n, n as Time)).collect());
        let (id, n, language) = b.read(&p).unwrap();
        assert_eq!((n, language.as_str()), (3, "zh-Hans-CN"));
        assert!(b.read(&p).is_none());
        assert_eq!(b.state(), (State::Reading, 0, 3));
        // One that came meanwhile goes before those from before.
        b.files(vec![shot(4, 4)]);
        b.says(&p, FromReader::Text { id, text: "invoice".into() });
        b.text(&p, 4, "");
        let id = b.reads(&p, 2);
        b.says(&p, FromReader::Failed { id });
        b.text(&p, 1, "one");
        assert_eq!(b.state(), (State::Done, 4, 0));
        assert!(b.found("invoice") == [Place::File(path(3))]);
        assert!(b.found("two").is_empty());
        // Nothing of it is read again, now or by the next program.
        assert!(b.read(&p).is_none());
        let mut b = Bench::on(b.drawers.clone());
        let p = b.with_languages();
        b.whole((1..=4).map(|n| shot(n, n as Time)).collect());
        assert!(b.read(&p).is_none());
        assert_eq!(b.state().0, State::Done);
    }

    #[test]
    fn a_picture_is_copied_at_once_and_what_is_pinned_keeps_its_record() {
        let mut b = Bench::new();
        let texts = b.with_languages();
        let own = Own { class: Class::Shot, at: 2, program: Some("Edge".into()), length_ms: None, file: None };
        let mut made = shot(2, 2);
        if let Change::Put(facts) = &mut made {
            facts.own = Some(own.clone());
            facts.program.clone_from(&own.program);
        }
        b.whole(vec![shot(1, 1), made]);
        b.reads(&texts, 2);
        let copy = |b: &mut Bench, n| {
            let (to, whole) = channel();
            b.take(Order::Whole(path(n), to));
            whole
        };
        let asked = |p: &Played| match p.sent.try_recv() {
            Ok(ToReader::Picture { id, source: Source::File { path } }) => (id, path),
            _ => panic!("no picture is asked for"),
        };
        let whole = |id| Answer::Picture { id, whole: Whole { width: 1, height: 1, pixels: vec![id as u8; 4] } };
        // Also while another is read, and the last one asked for ends the one before.
        let first = copy(&mut b, 1);
        let p = b.reader();
        let id = asked(&p).0;
        let second = copy(&mut b, 2);
        assert!(p.dropped.load(SeqCst) && first.try_recv().is_err());
        p.hear.as_ref().unwrap().say(whole(id));
        let p = b.reader();
        let (id, which) = asked(&p);
        assert!(which == path(2) && second.try_recv().is_err(), "the answer of an ended one does not count");
        p.hear.as_ref().unwrap().say(whole(id));
        b.go(Duration::ZERO);
        assert_eq!(second.try_recv().unwrap().pixels, [id as u8; 4]);
        // One that cannot be read, or takes too long: whoever waits hears of it.
        let third = copy(&mut b, 1);
        let id = asked(&p).0;
        b.says(&p, FromReader::Failed { id });
        assert!(matches!(third.try_recv(), Err(std::sync::mpsc::TryRecvError::Disconnected)));
        let late = copy(&mut b, 1);
        b.go(COPY_LIMIT);
        assert!(matches!(late.try_recv(), Err(std::sync::mpsc::TryRecvError::Disconnected)));
        assert!(p.dropped.load(SeqCst));
        // It is tried again at once.
        copy(&mut b, 1);
        b.reader();

        let copies = Copies::default();
        copies.0.lock().unwrap().0 = vec![(5, 5, None)];
        b.take(Order::History(Box::new(copies)));
        let mut origin = |place| {
            let (to, origin) = channel();
            b.take(Order::Origin(place, to));
            origin.try_recv().ok()
        };
        assert!(origin(Place::File(path(2))) == Some((Source::File { path: path(2) }, Some(own))));
        assert!(origin(Place::File(path(1))) == Some((Source::File { path: path(1) }, None)));
        assert!(origin(Place::Clip(5)) == Some((Source::Pixels { path: "5.pixels".encode_utf16().collect() }, None)));
    }

    #[test]
    fn of_several_searches_only_the_last_is_answered() {
        let mut b = Bench::new();
        b.whole(vec![shot(1, 1)]);
        let (tx, rx) = channel();
        for id in 1..=5 {
            tx.send(Order::Find { id, text: "截图".into(), all: false }).unwrap();
        }
        tx.send(Order::End).unwrap();
        // The thread's own loop: the end comes before an answer.
        b.w.run(&rx);
        assert!(!b.news.try_iter().any(|n| matches!(n, News::Found { .. })));
        for id in 1..=5 {
            b.w.take(Order::Find { id, text: "截图".into(), all: false }, b.t);
        }
        b.go(Duration::ZERO);
        let ids: Vec<u64> = b.news.try_iter().filter_map(|n| if let News::Found { id, .. } = n { Some(id) } else { None }).collect();
        assert_eq!(ids, [5]);
        // Too little to look for is answered too; nothing is while it is switched off.
        assert!(b.found("a").is_empty());
        b.follow(|s| s.on = false);
        b.take(Order::Find { id: 9, text: "截图".into(), all: false });
        let news: Vec<News> = b.news.try_iter().collect();
        assert!(news.iter().any(|n| matches!(n, News::On(false))) && !news.iter().any(|n| matches!(n, News::Found { .. })));
    }

    #[test]
    fn reading_gives_way() {
        let mut b = Bench::new();
        let p = b.with_languages();
        let full_screen = Calm { full_screen: true, ..Calm::default() };
        *b.calm.lock().unwrap() = full_screen;
        b.whole(vec![shot(1, 1), shot(2, 2)]);
        assert_eq!(b.state().0, State::Waiting(Why::FullScreen));
        b.go(S * 100);
        assert!(b.read(&p).is_none());
        assert!(p.finished.load(SeqCst) && p.dropped.load(SeqCst), "it is not kept while it has nothing to do");
        *b.calm.lock().unwrap() = Calm::default();
        b.go(S * 3);
        let p = b.reader();
        let id = b.reads(&p, 2);
        // Of these it is told. The picture that is being read is finished.
        for (calm, why) in [
            (Calm { recording: true, ..Calm::default() }, Why::Recording),
            (Calm { capture: true, ..Calm::default() }, Why::Capture),
            (Calm { saver: true, ..Calm::default() }, Why::EnergySaver),
            (Calm { battery: true, ..Calm::default() }, Why::Battery),
        ] {
            *b.calm.lock().unwrap() = calm;
            b.take(Order::Calm);
            if why == Why::Recording {
                assert!(b.asks.try_iter().any(|a| matches!(a, Ask::Recording(true))));
                b.says(&p, FromReader::Text { id, text: "x".into() });
            }
            assert_eq!(b.state().0, State::Waiting(why));
            assert!(b.read(&p).is_none());
        }
        // On battery a new one is read all the same.
        b.files(vec![shot(3, now_ms())]);
        b.text(&p, 3, "new");
        assert!(b.read(&p).is_none());
        *b.calm.lock().unwrap() = Calm::default();
        b.take(Order::Calm);
        b.text(&p, 1, "old");
        assert_eq!(b.state(), (State::Done, 3, 0));
    }

    #[test]
    fn a_picture_that_takes_too_long_or_ends_the_reader_is_passed_over() {
        let mut b = Bench::new();
        let p = b.with_languages();
        b.whole((1..=4).map(|n| shot(n, n as Time)).collect());
        b.reads(&p, 4);
        b.go(S * 32);
        assert!(!p.dropped.load(SeqCst));
        b.go(S * 3);
        assert!(p.dropped.load(SeqCst));
        let p = b.reader();
        // The end of it may have another reason: once more.
        b.reads(&p, 3);
        b.ends(p);
        b.go(S * 3);
        let p = b.reader();
        b.reads(&p, 3);
        b.ends(p);
        b.go(S * 5);
        let p = b.reader();
        b.text(&p, 2, "two");
        b.text(&p, 1, "one");
        assert_eq!(b.state(), (State::Done, 4, 0));
        // What an earlier one says late does not count.
        assert_eq!(b.w.texts_line.failures, 0);
    }

    #[test]
    fn a_reader_that_does_not_work_is_not_started_without_end() {
        for missing in [true, false] {
            let mut b = Bench::new();
            let p = b.with_languages();
            b.whole(vec![shot(1, 1), shot(2, 2)]);
            b.missing.store(missing, SeqCst);
            b.ends(p);
            let mut starts = 0;
            for _ in 0..3600 {
                b.go(S);
                // It ends before it says a word.
                while let Ok(p) = b.started.try_recv() {
                    starts += 1;
                    b.ends(p);
                }
            }
            assert!(starts <= 12, "{starts} in an hour");
            assert_eq!(b.state(), (State::Waiting(Why::Stopped), 0, 2), "and no picture is given up for it");
            // It works again, and the person asks for it.
            b.missing.store(false, SeqCst);
            b.take(Order::ReadAgain);
            let p = b.reader();
            b.text(&p, 2, "two");
        }
    }

    #[test]
    fn it_ends_twenty_seconds_after_the_last_work() {
        let mut b = Bench::new();
        let p = b.with_languages();
        b.whole(vec![shot(1, 1)]);
        b.go(S * 10);
        b.text(&p, 1, "one");
        b.go(S * 19);
        assert!(!p.finished.load(SeqCst));
        b.go(S);
        assert!(p.finished.load(SeqCst) && !p.dropped.load(SeqCst));
        b.go(S * 3);
        assert!(p.dropped.load(SeqCst), "and is ended when it does not");
        assert!(b.w.next().is_none(), "nothing wakes it (PERF-1505)");
    }

    #[test]
    fn texts_go_with_their_pictures() {
        let mut b = Bench::new();
        let clips = Copies::default();
        clips.0.lock().unwrap().0 = vec![(5, 5, None)];
        let p = b.with_languages();
        b.take(Order::History(Box::new(clips.clone())));
        b.whole((1..=3).map(|n| shot(n, n as Time)).collect());
        let Ok(ToReader::Read { id, source: Source::Pixels { .. }, .. }) = p.sent.try_recv() else { panic!() };
        b.says(&p, FromReader::Text { id, text: "text five".into() });
        for n in [3, 2, 1] {
            b.text(&p, n, &format!("text {n}"));
        }
        // Deleted, and moved: the same file under another name.
        b.files(vec![Change::Gone(path(3)), Change::Gone(path(2))]);
        let Change::Put(mut moved) = shot(2, 2) else { panic!() };
        moved.place = Place::File(path(20));
        b.files(vec![Change::Put(moved)]);
        b.go(S * 60);
        assert!(!b.drawers.has("text 3") && b.drawers.has("text 2") && b.drawers.has("text five"));
        assert!(b.read(&p).is_none());
        *clips.0.lock().unwrap() = (vec![], true, vec![]);
        b.take(Order::HistoryChanged);
        b.go(S * 60);
        assert!(!b.drawers.has("text five") && b.found("five").is_empty());
        // Its drive was taken out: it is not deleted.
        b.take(Order::Files(Said::Volume(V, false)));
        b.files(vec![Change::Gone(path(1)), Change::Gone(path(20))]);
        b.go(S * 60);
        assert!(b.drawers.has("text 1") && b.drawers.has("text 2"));
        assert!(b.found("text").is_empty());
        // Deleted while the program did not run.
        let mut b = Bench::on(b.drawers.clone());
        b.whole(vec![shot(1, 1)]);
        b.go(S * 60);
        assert!(b.drawers.has("text 1") && !b.drawers.has("text 2"));
        // Switched off: all of them, and not one is read.
        b.follow(|s| s.read = ReadPictures::Off);
        assert!(b.drawers.0.lock().unwrap().is_empty());
        assert_eq!(b.state(), (State::Off, 0, 0));
        assert_eq!(b.found("截图").len(), 1);
    }

    #[test]
    fn a_copy_found_to_be_gone_takes_its_text_with_it() {
        let mut b = Bench::new();
        let clips = Copies::default();
        clips.0.lock().unwrap().0 = vec![(5, 5, None), (6, 6, None)];
        let p = b.with_languages();
        b.take(Order::History(Box::new(clips.clone())));
        b.whole(vec![]);
        for text in ["text six", "text five"] {
            let Ok(ToReader::Read { id, .. }) = p.sent.try_recv() else { panic!() };
            b.says(&p, FromReader::Text { id, text: text.into() });
        }
        b.go(S * 60);
        b.asks.try_iter().count();
        // Nothing else says that this one is gone.
        clips.0.lock().unwrap().0.remove(0);
        b.take(Order::Gone(Place::Clip(5)));
        assert!(b.asks.try_iter().any(|a| matches!(a, Ask::Clips(t) if t == [6])));
        b.go(S * 60);
        assert!(!b.drawers.has("text five") && b.drawers.has("text six"));
        // This one is still there: it is found again, and it is no new one.
        b.take(Order::Gone(Place::Clip(6)));
        b.go(S * 60);
        assert!(b.found("six") == [Place::Clip(6)] && b.w.fresh.is_empty());
    }

    #[test]
    fn nothing_is_read_until_the_old_texts_are_deleted() {
        let mut b = Bench::new();
        let p = b.with_languages();
        b.whole(vec![shot(1, 1), shot(2, 2)]);
        b.text(&p, 2, "two");
        let id = b.reads(&p, 1);
        b.drawers.locked(true);
        b.take(Order::ReadAgain);
        // One that was being read, and one that comes: both would go with the rest.
        b.says(&p, FromReader::Text { id, text: "one".into() });
        b.files(vec![shot(3, 3)]);
        assert!(b.read(&p).is_none());
        assert_eq!(b.state().0, State::Waiting(Why::Stopped));
        b.go(S * 15);
        assert!(b.read(&p).is_none());
        b.drawers.locked(false);
        b.go(S * 9);
        // The one before had nothing to do for long enough.
        let p = b.reader();
        for n in [3, 2, 1] {
            b.text(&p, n, &format!("again {n}"));
        }
        assert_eq!(b.state(), (State::Done, 3, 0));
        b.go(S * 60);
        assert_eq!(b.found("again").len(), 3);
    }

    #[test]
    fn what_goes_with_a_damaged_drawer_is_read_again() {
        let mut b = Bench::new();
        let p = b.with_languages();
        b.whole(vec![shot(1, 1), shot(2, 2)]);
        b.text(&p, 2, "two");
        b.text(&p, 1, "one");
        b.drawers.0.lock().unwrap().values_mut().for_each(|d| d.truncate(3));
        b.files(vec![Change::Gone(path(2))]);
        b.go(SWEPT);
        b.text(&p, 1, "one");
        assert_eq!(b.state(), (State::Done, 1, 0));
    }

    #[test]
    fn on_battery_a_new_picture_is_read_however_many_newer_ones_wait() {
        let mut b = Bench::new();
        let p = b.with_languages();
        *b.calm.lock().unwrap() = Calm { battery: true, ..Calm::default() };
        let now = now_ms();
        let many = PLANNED as u64 + 6;
        b.whole((1..=many).map(|n| shot(n, now + n as Time)).collect());
        assert_eq!(b.state().0, State::Waiting(Why::Battery));
        b.files(vec![shot(100, now)]);
        b.text(&p, 100, "new");
        assert!(b.read(&p).is_none());
        assert_eq!(b.state(), (State::Waiting(Why::Battery), 1, many));
    }

    #[test]
    fn a_text_is_never_kept_for_another_picture() {
        let mut b = Bench::new();
        let p = b.with_languages();
        b.whole(vec![shot(1, 1)]);
        let moved = |n: u64, to: u64| {
            let Change::Put(mut facts) = shot(n, n as Time) else { panic!() };
            facts.place = Place::File(path(to));
            Change::Put(facts)
        };
        // Moved while it is read, and another one is where it was: whose text is this?
        let id = b.reads(&p, 1);
        b.files(vec![Change::Gone(path(1)), moved(1, 10), moved(2, 1)]);
        b.says(&p, FromReader::Text { id, text: "text two".into() });
        assert!(b.found("two").is_empty());
        b.text(&p, 1, "text two");
        // One that was not there any more for the reader is not given up either.
        let id = b.reads(&p, 10);
        b.files(vec![Change::Gone(path(10)), moved(1, 11)]);
        b.says(&p, FromReader::Failed { id });
        b.text(&p, 11, "text one");
        assert!(b.found("two") == [Place::File(path(1))] && b.found("one") == [Place::File(path(11))]);
        assert_eq!(b.state(), (State::Done, 2, 0));
    }

    #[test]
    fn another_language_reads_again_while_the_old_texts_are_found() {
        let mut b = Bench::new();
        let p = b.with_languages();
        b.whole(vec![shot(1, 1), shot(2, 2)]);
        b.text(&p, 2, "alpha two");
        let id = b.reads(&p, 1);
        b.follow(|s| s.language = Some("en-us".into()));
        b.says(&p, FromReader::Text { id, text: "alpha one".into() });
        assert_eq!(b.found("alpha").len(), 2);
        let (id, n, language) = b.read(&p).unwrap();
        assert_eq!((n, language.as_str()), (2, "en-US"));
        b.says(&p, FromReader::Text { id, text: "beta two".into() });
        assert!(b.found("alpha") == [Place::File(path(1))]);
        b.text(&p, 1, "beta one");
        assert_eq!(b.state(), (State::Done, 2, 0));
        // All of them once more.
        b.take(Order::ReadAgain);
        b.text(&p, 2, "gamma");
        // One that is not installed any more is as none chosen.
        b.follow(|s| s.language = Some("ja".into()));
        assert_eq!(b.w.language.as_ref().unwrap().tag, "zh-Hans-CN");
    }

    #[test]
    fn the_language_by_itself() {
        let pick = |tags: &[&str], wanted: &[&str]| {
            let wanted: Vec<String> = wanted.iter().map(|w| w.to_string()).collect();
            automatic(&languages(tags), &wanted).map(|l| l.tag.clone())
        };
        assert_eq!(pick(&["en-US", "zh-Hant-TW", "zh-Hans-CN"], &["en-US"]).as_deref(), Some("zh-Hans-CN"));
        assert_eq!(pick(&["en-US", "zh-TW"], &["en-US"]).as_deref(), Some("zh-TW"));
        assert_eq!(pick(&["en-US", "zh-CN", "zh-HK"], &[]).as_deref(), Some("zh-CN"));
        assert_eq!(pick(&["de-DE", "en-US"], &["fr-FR", "en-GB", "de-DE"]).as_deref(), Some("en-US"));
        assert_eq!(pick(&["de-DE"], &["fr-FR"]), None);
    }

    #[test]
    fn without_a_language_it_says_so() {
        let mut b = Bench::new();
        let p = b.reader();
        assert!(matches!(p.sent.try_recv(), Ok(ToReader::Languages {})));
        b.says(&p, FromReader::Languages { list: vec![] });
        b.whole(vec![shot(1, 1)]);
        assert_eq!(b.state().0, State::Waiting(Why::NoLanguage));
        // One was installed, and the page opens.
        b.take(Order::Look);
        assert!(matches!(p.sent.try_recv(), Ok(ToReader::Languages {})));
        b.says(&p, FromReader::Languages { list: languages(&["zh-Hans-CN"]) });
        b.text(&p, 1, "one");
        // Asked for while nothing is read, too.
        let mut b = Bench::new();
        b.follow(|s| s.read = ReadPictures::Unasked);
        b.take(Order::Look);
        while let Ok(p) = b.started.try_recv() {
            if p.dropped.load(SeqCst) {
                continue;
            }
            b.says(&p, FromReader::Languages { list: languages(&["en-US"]) });
        }
        assert_eq!(b.w.said.as_ref().unwrap().languages.as_ref().unwrap().len(), 1);
        assert_eq!(b.state().0, State::Off);
    }

    #[test]
    fn a_picture_that_became_another_one_is_told() {
        let mut b = Bench::new();
        let others = |b: &Bench| b.news.try_iter().filter_map(|n| if let News::Other(place) = n { Some(place) } else { None }).collect::<Vec<_>>();
        b.whole(vec![shot(1, 1), shot(2, 2)]);
        b.files(vec![shot(1, 5)]);
        assert!(others(&b).is_empty(), "it holds the same");
        let Change::Put(mut other) = shot(1, 1) else { unreachable!() };
        other.text = key(7);
        b.files(vec![Change::Put(other), Change::Gone(path(2))]);
        assert!(others(&b) == [Place::File(path(1)), Place::File(path(2))]);
    }

    #[test]
    fn thumbnails_do_not_wait_for_a_text() {
        let mut b = Bench::new();
        b.take(Order::History(Box::new(Copies::default())));
        let p = b.with_languages();
        b.whole(vec![shot(1, 1)]);
        b.reads(&p, 1);
        let ask = |place| Order::Thumb { place, width: 64, height: 48 };
        b.take(ask(Place::File(path(1))));
        let q = b.reader();
        let asked = || match q.sent.try_recv() {
            Ok(ToReader::Thumb { id, source: Source::File { path }, width: 64, height: 48 }) => (id, Place::File(path)),
            _ => panic!(),
        };
        let (id, first) = asked();
        assert!(first == Place::File(path(1)));
        // Those asked for last come first, and one of the history needs no reader.
        for place in [Place::File(path(2)), Place::File(path(3)), Place::Clip(1)] {
            b.w.take(ask(place), b.t);
        }
        assert!(q.hear.as_ref().unwrap().say(Answer::Thumb { id, width: 2, height: 1, pixels: vec![0; 8] }));
        b.go(Duration::ZERO);
        let made: Vec<Place> = b.news.try_iter().filter_map(|n| if let News::Thumb { place, picture: Some(_), .. } = n { Some(place) } else { None }).collect();
        assert!(made == [Place::File(path(1)), Place::Clip(1)]);
        assert!(asked().1 == Place::File(path(3)));
        // It takes too long: this one has none, and the next is made by another reader.
        b.go(S * 12);
        assert!(b.news.try_iter().any(|n| matches!(n, News::Thumb { place, picture: None, .. } if place == Place::File(path(3)))));
        let q = b.reader();
        assert!(matches!(q.sent.try_recv(), Ok(ToReader::Thumb { source: Source::File { path: p }, .. }) if p == path(2)));
        // Another picture is there before it is made: it is made once more.
        b.files(vec![shot(2, 2)]);
        let thumb = |id| Answer::Thumb { id, width: 2, height: 1, pixels: vec![0; 8] };
        let told = |b: &mut Bench| {
            assert!(q.hear.as_ref().unwrap().say(thumb(b.w.asked)));
            b.go(Duration::ZERO);
            b.news.try_iter().any(|n| matches!(n, News::Thumb { place, picture: Some(_), .. } if place == Place::File(path(2))))
        };
        assert!(!told(&mut b));
        assert!(matches!(q.sent.try_recv(), Ok(ToReader::Thumb { source: Source::File { path: p }, .. }) if p == path(2)));
        assert!(told(&mut b));
        // Hidden: what waits is not made.
        b.w.take(ask(Place::File(path(1))), b.t);
        b.take(Order::Shown(false));
        assert!(b.w.thumbs.is_empty());
    }

    /// Whoever asks for one hears of it, or the row would never have one.
    #[test]
    fn every_thumbnail_asked_for_is_answered() {
        let mut b = Bench::new();
        let _texts = b.with_languages();
        b.follow(|s| s.read = ReadPictures::Unasked);
        b.whole(vec![shot(1, 1)]);
        let ask = |n, width| Order::Thumb { place: Place::File(path(n)), width, height: 64 };
        b.take(ask(1, 64));
        let q = b.reader();
        let Ok(ToReader::Thumb { id, width: 64, .. }) = q.sent.try_recv() else { panic!() };
        b.take(ask(1, 128));
        // It is written anew while the first is being made: both sizes are made of what is there now.
        let Change::Put(mut other) = shot(1, 1) else { unreachable!() };
        other.text = key(7);
        b.files(vec![Change::Put(other)]);
        assert!(q.hear.as_ref().unwrap().say(Answer::Thumb { id, width: 2, height: 1, pixels: vec![0; 8] }));
        b.go(Duration::ZERO);
        assert!(!b.news.try_iter().any(|n| matches!(n, News::Thumb { .. })));
        for wanted in [64, 128] {
            let Ok(ToReader::Thumb { id, width, .. }) = q.sent.try_recv() else { panic!() };
            assert_eq!(width, wanted);
            assert!(q.hear.as_ref().unwrap().say(Answer::Thumb { id, width: 2, height: 1, pixels: vec![0; 8] }));
            b.go(Duration::ZERO);
            assert!(b.news.try_iter().any(|n| matches!(n, News::Thumb { width, picture: Some(_), .. } if width == wanted)));
        }
        // One that goes meanwhile has none.
        b.take(ask(1, 64));
        let Ok(ToReader::Thumb { id, .. }) = q.sent.try_recv() else { panic!() };
        b.files(vec![Change::Gone(path(1))]);
        assert!(q.hear.as_ref().unwrap().say(Answer::Thumb { id, width: 2, height: 1, pixels: vec![0; 8] }));
        b.go(Duration::ZERO);
        let news: Vec<News> = b.news.try_iter().collect();
        assert!(news.iter().any(|n| matches!(n, News::Unmade { .. })) && !news.iter().any(|n| matches!(n, News::Thumb { .. })));
        // Of too many, the first ones asked for are given up.
        for n in 0..THUMBS as u64 + 3 {
            b.w.take(ask(100 + n, 64), b.t);
        }
        let unmade: Vec<Place> = b.news.try_iter().filter_map(|n| if let News::Unmade { place, .. } = n { Some(place) } else { None }).collect();
        assert!(unmade == [100, 101, 102].map(|n| Place::File(path(n))));
    }

    #[test]
    fn copies_are_found_with_their_records() {
        let mut b = Bench::new();
        b.follow(|s| s.read = ReadPictures::Unasked);
        let own = Own { class: Class::LongShot, at: 50, program: Some("Chrome".into()), length_ms: None, file: None };
        // Before the history is there.
        b.take(Order::Copied(3, own.clone()));
        let clips = Copies::default();
        clips.0.lock().unwrap().0 = vec![(1, 40, Some(own)), (2, 20, None)];
        b.take(Order::History(Box::new(clips.clone())));
        assert_eq!(clips.0.lock().unwrap().2, [3]);
        assert!(b.asks.try_iter().any(|a| matches!(a, Ask::Clips(t) if t == [20, 40])));
        assert!(b.found("截图 chrome") == [Place::Clip(1)]);
        assert_eq!(b.w.index.counts().pictures, 1);
        // The same again is no news; one that goes is.
        b.go(S);
        b.news.try_iter().count();
        clips.0.lock().unwrap().1 = true;
        b.take(Order::HistoryChanged);
        b.go(S);
        assert!(!b.news.try_iter().any(|n| matches!(n, News::Changed)));
        *clips.0.lock().unwrap() = (vec![(2, 20, None)], true, vec![]);
        b.take(Order::HistoryChanged);
        b.go(S);
        assert!(b.news.try_iter().any(|n| matches!(n, News::Changed)));
        assert!(b.found("截图").is_empty());
        // One the session found to be gone is looked at.
        b.whole(vec![shot(1, 1)]);
        b.take(Order::Gone(Place::File(path(1))));
        assert!(b.asks.try_iter().any(|a| matches!(a, Ask::Look(p) if p == path(1))));
        assert!(b.found("截图").is_empty());
    }
}
