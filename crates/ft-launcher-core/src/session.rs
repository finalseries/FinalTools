//! The launcher's state machine. Events go in, effects come out; nothing here calls the operating system.
//! The Windows crate turns effects into calls and what the system reports into events.

use std::borrow::Cow;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, OnceLock};

pub use ft_actions_core::action::{Action, Failure, Outcome as ActionOutcome, Power};
pub use ft_actions_core::settings::ActionSettings;
pub use ft_actions_core::tools::Rgb;
pub use ft_common::summon::SummonGate;

use ft_actions_core::content::{Attached, Context, FileRef, FrontWindow, ItemKind};
use ft_actions_core::offer::{offer, ContentAction, CopyPath, Offer};
use ft_actions_core::registry::{Builtin, ContentKind, Named, CONTENT, NAMED};
use ft_actions_core::settings::BringIn;

use crate::catalog::{detail_of, CatalogSnapshot, Entry, EntryKey, LaunchTarget, TargetClass};
use crate::files::{is_enough, same_path, wanted, FileItem, FilePath, FileRow, FileUse, FilesFound, FilesShown};
use crate::matcher::Matcher;
use crate::name::IndexedName;
use crate::placement::{centred_across, dragged, pins_across, place, primary_index, remembered_for, MonitorInfo, PlaceInput, Placement, PointPx, MAX_LINES};
use crate::search::{ranked, search_content, search_named, ContentItem, NamedItem, Ranked, SearchSet, SessionSearch};
use crate::settings::{Hotkey, InputRetention, LauncherWidth, PinLook, ReadPictures, Settings};
use crate::shots::{self, PartShown, ShotItem, ShotPart, ShotsFound};
use ft_common::lang::{current, with, Lang, Text};
use ft_common::summon::SummonPosition;
use ft_shots_core::index::{Found, Hit};
use ft_shots_core::Place;
use crate::text::Query;
use crate::user::{UserData, UserItem};

pub struct AllowAll;

impl SummonGate for AllowAll {
    fn allows_summon(&self) -> bool {
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    /// Along a line of pinned icons (REQ-68). Sent only on an empty box with such a line on the screen; the box takes
    /// every other.
    Left,
    Right,
    Enter,
    Escape,
    /// Sent only on an empty box with something attached (03's REQ-330); the box takes every other.
    Backspace,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    /// What the typed or attached sum comes to, above everything else (03's REQ-338).
    Sum,
    Results,
    Pinned,
    Recent,
    /// Open URL and go to path for the typed text (03's REQ-301 section 2).
    Recognized,
    /// The notes that match (03's REQ-301 section 3).
    Notes,
    /// Screenshots, or recordings, after the word for them (15's REQ-1512).
    Shots,
    Films,
    /// 其他图片 (15's REQ-1514).
    OtherPictures,
    /// Files and folders by their names (14's REQ-1413).
    Files,
    /// One web search per enabled engine (03's REQ-301 section 4).
    WebSearch,
    /// Save as note (03's REQ-301 section 5).
    SaveNote,
    /// Copy path and open in terminal on the window in front at summon, below the pinned and recent areas, with no
    /// header (03's REQ-303).
    Front,
}

#[derive(Clone, Debug)]
#[cfg_attr(test, derive(PartialEq))]
pub struct Row {
    pub entry: Arc<Entry>,
    pub section: Section,
    /// The alias the match went through (REQ-34).
    pub alias: Option<Box<str>>,
    /// A system synonym when it won the match.
    pub matched: Option<Box<str>>,
    /// Character indices in the winning alias, synonym or display name (REQ-51).
    pub highlights: Vec<u32>,
}

/// What an empty place among the pins is kept as: a first install puts one after its pins, and the first thing the
/// person pins takes it away. With a plug-in's id behind it, it is the place of that one, which a first install pins and
/// which is not there yet: its pin takes the place once it is ([`Session::replace_plugins`]). No plug-in's id has a `+`.
pub const PIN_PLACE: &str = "plugin|+";

/// What the pin of a plug-in is kept as, before its id.
pub const PLUGIN_PREFIX: &str = "plugin|";

/// What the pin of plug-in `id` is kept as.
pub fn plugin_key(id: &str) -> EntryKey {
    EntryKey::new(format!("{PLUGIN_PREFIX}{id}"))
}

/// Host-provided names are indexed just like built-ins. Keys stay stable across replacements. The host's plug-ins
/// ([`Session::replace_plugins`]) are only to be pinned, and among the recent ones once opened.
#[derive(Clone, Debug)]
#[cfg_attr(test, derive(PartialEq))]
pub struct Extension {
    pub key: EntryKey,
    pub display: Cow<'static, str>,
    pub aliases: &'static [&'static str],
    pub glyph: char,
    /// The words this row leads the results for, whatever has been learned about the others. Lower case, simplified.
    pub leads: &'static [&'static str],
}

impl Extension {
    /// From half of a word on: `截`, but not `s` for `screenshot`.
    fn leads(&self, q: &Query) -> bool {
        let typed = ft_common::han::simplify(&q.key);
        self.leads.iter().any(|word| word.starts_with(&typed) && 2 * typed.len() >= word.len())
    }
}

#[derive(Clone, Debug)]
#[cfg_attr(test, derive(PartialEq))]
pub struct ExtensionRow {
    pub extension: Extension,
    pub section: Section,
    pub highlights: Vec<u32>,
    pub matched: Option<Box<str>>,
}

/// The most notes among the results (11's REQ-1131).
pub const MAX_NOTES: usize = 3;

/// A note among the results (11's REQ-1131). It is no entry and no action: it is never pinned, recent or learned. The host
/// finds it and opens it. `Debug` shows none of its text (11's SAFE-1105).
#[derive(Clone, PartialEq, Eq)]
pub struct NoteRow {
    /// The note's id.
    pub note: [u8; 16],
    pub name: String,
    /// Character indices of the name to mark.
    pub name_marks: Vec<u32>,
    /// What stands under the name: the first other line that matches, or the beginning of the next one.
    pub text: String,
    pub text_marks: Vec<u32>,
}

impl fmt::Debug for NoteRow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "NoteRow({} chars)", self.name.chars().count() + self.text.chars().count())
    }
}

/// The notes found for a text of the box.
#[derive(Clone, Debug)]
struct NotesFound {
    text: String,
    notes: Vec<NoteRow>,
}

impl NotesFound {
    fn rows(&self) -> Vec<NoteRow> {
        self.notes.iter().take(MAX_NOTES).cloned().collect()
    }
}

#[derive(Clone, Debug)]
enum Source {
    Builtin(Named),
    Extension(Extension),
}

/// An action shown in the result area (03's REQ-304). Only a named action can be pinned, recent or learned
/// (03's REQ-305): [`EntryKey::for_named`] takes a [`Named`], and no content action converts to one.
#[derive(Clone, Debug)]
#[cfg_attr(test, derive(PartialEq))]
pub struct ActionRow {
    pub action: Action,
    pub section: Section,
    /// Character indices to mark in `matched` when it is set, else in the name.
    pub highlights: Vec<u32>,
    /// The lookup name a named action was found by, when it is not its display name.
    pub matched: Option<Box<str>>,
}

/// The confirm step of what asks first, as it shows: a named action (03's REQ-311), or ending a plug-in (04-preferences' REQ-463).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Confirm {
    pub action: Asked,
    /// The choice Enter takes: Cancel when the step opens.
    pub choice: Choice,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asked {
    Named(Named),
    EndPlugin(EndPlugin),
}

/// The end of a running plug-in. The host runs the plug-ins: the session only asks for it ([`Event::EndPluginAsked`]) and hands
/// back what was agreed to ([`Effect::EndPlugin`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EndPlugin {
    pub key: EntryKey,
    pub name: String,
    /// It is started again after.
    pub again: bool,
    /// The host's number of the process that is asked about.
    pub process: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Cancel,
    Proceed,
}

/// Where a press or release landed while the confirm step shows: inside the drawn rectangle of a choice, or anywhere
/// else (the prompt line, the input row, the input box, the notice, outside the window).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    Choice(Choice),
    Elsewhere,
}

/// What a selectable line shows: an entry, an action or a note.
#[derive(Clone, Copy, Debug)]
pub enum Pick<'a> {
    Entry(&'a Row),
    Action(&'a ActionRow),
    Extension(&'a ExtensionRow),
    Note(&'a NoteRow),
    File(&'a FileRow),
    /// 显示更多文件, under the first files.
    MoreFiles,
    /// A screenshot, a recording or a picture (15-shots).
    Shot(&'a Hit),
    /// 显示更多, under the first ones of this part.
    MoreShots(ShotPart),
    /// 开启, or 不用了, for [`Line::ReadPictures`].
    ReadAnswer(bool),
}

impl Pick<'_> {
    /// The key it is pinned by; `None` for a content action and a note, which cannot be pinned (03's REQ-305, 11's 1.3).
    pub fn pin_key(&self) -> Option<EntryKey> {
        match self {
            Pick::Entry(r) => Some(r.entry.key.clone()),
            Pick::Extension(r) => Some(r.extension.key.clone()),
            Pick::Action(a) => match &a.action {
                Action::Named(n) => Some(EntryKey::for_named(*n)),
                Action::Content(_) => None,
            },
            Pick::Note(_) | Pick::File(_) | Pick::MoreFiles | Pick::Shot(_) | Pick::MoreShots(_) | Pick::ReadAnswer(_) => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// REQ-52. `loading` when some source has not been scanned yet (REQ-28).
    NoMatch { loading: bool },
    /// Empty input, nothing pinned or recent (REQ-61).
    Guide { loading: bool },
    /// Empty input, something attached, and no action takes it (03's REQ-302).
    NoActions,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    Header(Section),
    Row(usize),
    /// An index into [`View::actions`].
    Action(usize),
    /// The further lines of what a sum comes to, right under its [`Line::Action`] and counted from it, from 1 (03's REQ-345):
    /// all of them are one pick.
    SumRest(usize),
    Extension(usize),
    /// An index into [`View::notes`].
    Note(usize),
    /// An index into [`View::files`]. With all of them shown, their header says how many were found.
    File(usize),
    MoreFiles,
    /// An index into [`View::shots`]. With all of a part shown, its header says how many were found.
    Shot(usize),
    MoreShots(ShotPart),
    /// What reading the text in pictures would do (15's REQ-1518); its two [`Line::ReadAnswer`] are right under it.
    ReadPictures,
    ReadAnswer(bool),
    /// Pinned picks side by side as icons: `len` of [`View::pins`] from `from` on. Such lines come first (REQ-61,
    /// REQ-66).
    Pins { from: usize, len: usize },
    /// Under the last [`Line::Pins`] where nothing with a heading follows: the room for the name of the selected icon
    /// ([`PinLook::Focus`]).
    PinName,
    /// Recent picks side by side: `len` of [`View::recents`] from `from` on ([`PinLook::Plain`]).
    Recents { from: usize, len: usize },
    Status(Status),
}

/// How many lines what a sum comes to has where the result area has more than these (03's REQ-345).
pub const SUM_LINES: usize = 3;

/// What the result area shows: lines from top to bottom, with exactly one selected pick whenever there is one (REQ-67).
/// A pick is a selectable line, a row or an action, or one icon of a line of pinned ones; picks are counted in display
/// order.
#[derive(Clone, Debug, Default)]
#[cfg_attr(test, derive(PartialEq))]
pub struct View {
    pub rows: Vec<Row>,
    pub actions: Vec<ActionRow>,
    pub extensions: Vec<ExtensionRow>,
    pub notes: Vec<NoteRow>,
    pub files: Vec<FileRow>,
    /// How many files were found.
    pub files_total: u64,
    /// Those of [`ShotPart::Main`], then the others.
    pub shots: Vec<Hit>,
    /// How many screenshots or recordings, and how many other pictures, were found, each once all of them show.
    pub shots_totals: [Option<u64>; 2],
    pub lines: Vec<Line>,
    /// The pinned area in its order, each a [`Line::Row`], [`Line::Action`] or [`Line::Extension`] that the
    /// [`Line::Pins`] draw as an icon.
    pub pins: Vec<Line>,
    /// The recent area in its order, as `pins`, where the [`Line::Recents`] draw it; empty where each has a line of its own.
    pub recents: Vec<Line>,
    /// What each of `pins` has beside its name ([`View::pinned_detail`]).
    details: Vec<Option<String>>,
    /// The name of a pinned icon stands on the line under the last of them.
    named: bool,
    /// The selected pick. With no action line, picks are the rows, so this is an index into `rows`.
    pub selected: Option<usize>,
    /// The first visible line (REQ-69).
    pub top: usize,
    /// The first pick stands there for more than matching the typed text: it was learned for it (REQ-56), it leads
    /// the results for it ([`Extension::leads`]), or it is what the text comes to (03's REQ-338).
    pub first_is_settled: bool,
}

/// How much of a pinned icon's name surely shows, a wide letter or a character of an East Asian script counted as two:
/// 132 DIP of the 12 DIP text.
const NAME_SHOWS: usize = 22;

/// The narrowest window, in logical units, that has room for [`NAME_SHOWS`] and for the longest [`telling_part`]. In a
/// narrower one the pinned icons have numbers.
const TELLS_FROM: u32 = 400;

/// Whether two names look the same where only the start of a long one shows.
fn alike(a: &str, b: &str) -> bool {
    let cut = |name: &str| {
        let mut room = NAME_SHOWS;
        name.char_indices().find_map(|(at, c)| {
            let wide = if c < '\u{1100}' && !c.is_uppercase() && !matches!(c, 'm' | 'w' | '@' | '%') { 1 } else { 2 };
            let over = wide > room;
            room = room.saturating_sub(wide);
            over.then_some(at)
        })
    };
    a == b || matches!((cut(a), cut(b)), (Some(x), Some(y)) if a[..x] == b[..y])
}

/// The most characters of a part in [`telling_part`], which is at most six longer: it fits beside the name in any script.
const TELLING: usize = 12;
/// The most folders side by side that [`telling_part`] looks at before the whole path, and the longest path it looks into.
const TELLING_FOLDERS: usize = 3;
const TELLING_PATH: usize = 512;

/// A path as [`telling_part`] compares it: in small letters, one character for one, and with a separator at both ends, so
/// that a whole name is not found in a longer one.
fn folded(path: &str) -> String {
    let small = |c: char| {
        let mut to = c.to_lowercase();
        if to.len() == 1 { to.next().unwrap_or(c) } else { c }
    };
    format!("\\{path}\\").chars().map(small).collect()
}

/// The fewest folders of `path` side by side, those nearest to the file first, that none of `others` has like this. Of
/// long ones the characters around what no other has, or, where only several places together tell it from all of them,
/// those places; of the whole path where these folders have nothing short. `…` stands for what is left out, or `*`, which
/// no file's name can have, where a `…` is in a name. Where the path has nothing short either, or is too long to look
/// into, the pin's number `n` stands first. `small` is `path` [`folded`], as the others are.
fn telling_part(n: usize, path: &str, small: &str, others: &[&str]) -> String {
    let (shown, own) = (format!("\\{path}\\").chars().collect::<Vec<char>>(), small.chars().collect::<Vec<char>>());
    let alone = |a: usize, b: usize, others: &[&str]| {
        let part: String = own[a..b].iter().collect();
        others.iter().all(|o| !o.contains(&part))
    };
    // The shortest part of `a..b` that none of these has, the last such one. What holds a part that no other has is one
    // itself, so its length is found by halving.
    let shortest = |a: usize, b: usize, others: &[&str]| {
        let at = |len: usize| (a..=b - len).rev().find(|&k| alone(k, k + len, others));
        let (mut low, mut high) = (1, b - a);
        while low < high {
            let mid = (low + high) / 2;
            if at(mid).is_some() {
                high = mid;
            } else {
                low = mid + 1;
            }
        }
        at(high).map_or((a, b), |k| (k, k + high))
    };
    let places = |a: usize, b: usize| {
        if b - a <= TELLING + 2 {
            return vec![(a, b)];
        }
        let (from, to) = shortest(a, b, others);
        if to - from <= TELLING {
            let from = to.saturating_sub(TELLING).max(a);
            return vec![(from, b.min(from + TELLING))];
        }
        let mut parts: Vec<(usize, usize)> = Vec::new();
        for o in others.chunks(1) {
            // Too much already to be shown.
            if parts.len() > TELLING {
                return vec![(a, b)];
            }
            if !parts.iter().any(|&(x, y)| alone(x, y, o)) {
                parts.push(shortest(a, b, o));
            }
        }
        // One place for those that touch.
        parts.sort_unstable();
        parts.dedup_by(|next, kept| {
            let touches = next.0 <= kept.1;
            if touches {
                kept.1 = kept.1.max(next.1);
            }
            touches
        });
        parts
    };
    let ends: Vec<usize> = (0..own.len()).filter(|&k| own[k] == '\\').collect();
    let runs = (1..ends.len().min(TELLING_FOLDERS + 1)).flat_map(|n| (0..ends.len() - n).rev().map(move |k| (k, k + n)));
    let mut runs = runs.map(|(k, l)| (ends[k], ends[l] + 1));
    let whole = (own.len() <= TELLING_PATH).then_some((0, own.len()));
    let near = whole.and_then(|_| runs.find(|&(a, b)| alone(a, b, others)));
    let short = |parts: &Vec<(usize, usize)>| parts.iter().map(|p| p.1 - p.0 + 1).sum::<usize>() <= TELLING + 3;
    let told = near.into_iter().chain(whole).map(|(a, b)| places(a, b)).find(short);
    let mut out = String::new();
    let parts = told.unwrap_or_else(|| {
        out = format!("({n}) ");
        vec![(0, TELLING.min(shown.len()))]
    });
    let cut = if own.contains(&'…') || others.iter().any(|o| o.contains('…')) { '*' } else { '…' };
    // The separators put at the ends are not of the path.
    let last = own.len() - 1;
    for &(from, to) in &parts {
        if from > 0 {
            out.push(cut);
        }
        out.extend(&shown[from.max(1)..to.min(last)]);
    }
    if parts.last().is_some_and(|p| p.1 <= last) {
        out.push(cut);
    }
    out
}

impl View {
    fn reset_selection(&mut self) {
        // Nobody turns the reading of pictures on by an Enter for something else (15's REQ-1518).
        self.selected = match self.lines.contains(&Line::ReadPictures) {
            true => self.picks().position(|(_, p)| !matches!(p, Pick::ReadAnswer(_))),
            false => (self.pick_count() > 0).then_some(0),
        };
        self.top = 0;
    }

    fn push_extension(&mut self, extension: Extension, section: Section, highlights: Vec<u32>, matched: Option<Box<str>>) {
        self.lines.push(Line::Extension(self.extensions.len()));
        self.extensions.push(ExtensionRow { extension, section, highlights, matched });
    }

    fn push_notes(&mut self, notes: Vec<NoteRow>) {
        self.lines.extend((0..notes.len()).map(|n| Line::Note(self.notes.len() + n)));
        self.notes.extend(notes);
    }

    fn push_files(&mut self, found: FilesShown, all: bool) {
        if found.files.is_empty() && !found.more {
            return;
        }
        if all {
            self.lines.push(Line::Header(Section::Files));
        }
        self.lines.extend((0..found.files.len()).map(Line::File));
        self.lines.extend(found.more.then_some(Line::MoreFiles));
        (self.files, self.files_total) = (found.files, found.total);
    }

    fn push_shots(&mut self, parts: Vec<PartShown>, ask: bool) {
        for p in parts {
            self.lines.extend(p.heading.map(Line::Header));
            self.lines.extend((0..p.hits.len()).map(|n| Line::Shot(self.shots.len() + n)));
            self.lines.extend(p.more.then_some(Line::MoreShots(p.part)));
            self.shots_totals[p.part as usize] = p.total;
            self.shots.extend(p.hits);
        }
        if ask {
            self.lines.extend([Line::ReadPictures, Line::ReadAnswer(true), Line::ReadAnswer(false)]);
        }
    }

    /// Whether anything stands above the files, or, for those of 15, above the first of them, or above where they would.
    fn has_above(&self, late: LateKind) -> bool {
        let later = |p: &Pick<'_>| match p {
            Pick::File(_) | Pick::MoreFiles => true,
            Pick::Shot(_) | Pick::MoreShots(_) => late == LateKind::Shots,
            Pick::ReadAnswer(_) => true,
            Pick::Action(a) => matches!(a.section, Section::WebSearch | Section::SaveNote),
            _ => false,
        };
        self.picks().next().is_some_and(|(_, p)| !later(&p))
    }

    /// Whether files or anything of 15 shows.
    fn has_late(&self) -> bool {
        let late = |l: &Line| matches!(l, Line::File(_) | Line::MoreFiles | Line::Shot(_) | Line::MoreShots(_) | Line::ReadPictures);
        self.lines.iter().any(late)
    }

    /// REQ-301 puts only web searches and Save as Note after the notes. Walk back over
    /// those actions so the number of ranked results doesn't affect this update.
    fn replace_notes(&mut self, notes: Vec<NoteRow>) {
        let mut end = self.lines.len();
        while let Some(Line::Action(i)) = self.lines[..end].last() {
            if !matches!(self.actions[*i].section, Section::WebSearch | Section::SaveNote) {
                break;
            }
            end -= 1;
        }
        self.lines.splice(end - self.notes.len()..end, (0..notes.len()).map(Line::Note));
        self.notes = notes;
        self.named = false; // A resize can set this pin layout flag even without pins.
        self.reset_selection();
    }

    /// What the text comes to stands first (03's REQ-338).
    pub fn leads_with_sum(&self) -> bool {
        matches!(self.lines.first(), Some(Line::Action(a)) if self.actions[*a].section == Section::Sum)
    }

    /// How many lines that has: [`SUM_LINES`], or one in a result area without room for more.
    pub fn sum_lines(&self) -> usize {
        self.lines.iter().take(SUM_LINES).filter(|l| matches!(l, Line::SumRest(_))).count() + usize::from(self.leads_with_sum())
    }

    fn push_sum(&mut self, c: ContentAction, room: usize) {
        self.lines.push(Line::Action(self.actions.len()));
        self.actions.push(ActionRow { section: Section::Sum, action: Action::Content(c), highlights: Vec::new(), matched: None });
        if room > SUM_LINES {
            self.lines.extend((1..SUM_LINES).map(Line::SumRest));
        }
    }

    /// Every pick in display order, with its line.
    pub fn picks(&self) -> impl Iterator<Item = (usize, Pick<'_>)> + '_ {
        self.lines.iter().enumerate().flat_map(move |(i, l)| self.parts(l).iter().filter_map(move |p| self.pick_of(p).map(|p| (i, p))))
    }

    /// What stands on `line`: the pinned or recent picks side by side, or the line itself.
    pub fn parts<'a>(&'a self, line: &'a Line) -> &'a [Line] {
        match *line {
            Line::Pins { from, len } => &self.pins[from..from + len],
            Line::Recents { from, len } => &self.recents[from..from + len],
            _ => std::slice::from_ref(line),
        }
    }

    fn pick_of(&self, part: &Line) -> Option<Pick<'_>> {
        match *part {
            Line::Row(r) => Some(Pick::Entry(&self.rows[r])),
            Line::Extension(e) => Some(Pick::Extension(&self.extensions[e])),
            Line::Action(a) => Some(Pick::Action(&self.actions[a])),
            Line::Note(n) => Some(Pick::Note(&self.notes[n])),
            Line::File(f) => Some(Pick::File(&self.files[f])),
            Line::MoreFiles => Some(Pick::MoreFiles),
            Line::Shot(n) => Some(Pick::Shot(&self.shots[n])),
            Line::MoreShots(part) => Some(Pick::MoreShots(part)),
            Line::ReadAnswer(on) => Some(Pick::ReadAnswer(on)),
            Line::SumRest(_) | Line::ReadPictures | Line::Header(_) | Line::Status(_) | Line::Pins { .. } | Line::PinName | Line::Recents { .. } => None,
        }
    }

    pub fn pick(&self, n: usize) -> Option<Pick<'_>> {
        self.picks().nth(n).map(|(_, p)| p)
    }

    pub fn pick_count(&self) -> usize {
        let more = self.lines.iter().filter(|l| matches!(l, Line::MoreFiles | Line::MoreShots(_) | Line::ReadAnswer(_))).count();
        self.rows.len() + self.actions.len() + self.extensions.len() + self.notes.len() + self.files.len() + self.shots.len() + more
    }

    /// The line that shows pick `n`.
    pub fn line_of_pick(&self, n: usize) -> Option<usize> {
        self.picks().nth(n).map(|(l, _)| l)
    }

    /// The pick that line `line` shows, the first of several side by side; `None` for a header or a status line.
    pub fn pick_at_line(&self, line: usize) -> Option<usize> {
        let line = if let Some(Line::SumRest(k)) = self.lines.get(line) { line - k } else { line };
        self.picks().position(|(l, _)| l == line)
    }

    /// The pick of the pinned icon with this key; `None` where none shows it.
    pub fn pinned_pick(&self, key: &EntryKey) -> Option<usize> {
        self.picks().take(self.pins.len()).position(|(_, p)| p.pin_key().as_ref() == Some(key))
    }

    /// The pick of the recent one with this key among those side by side; `None` where none shows it.
    pub fn recent_pick(&self, key: &EntryKey) -> Option<usize> {
        self.picks().skip(self.pins.len()).take(self.recents.len()).position(|(_, p)| p.pin_key().as_ref() == Some(key)).map(|n| n + self.pins.len())
    }

    /// What tells pinned pick `n` from the other pinned ones whose name is the same as far as it surely shows: a part
    /// of its name, or of where it is, that none of them has, or its number. `None` when the name is enough.
    pub fn pinned_detail(&self, n: usize) -> Option<&str> {
        self.details.get(n)?.as_deref()
    }

    /// The details of the pinned picks in a window `width_dip` wide, found once for all the frames that show them.
    fn tell_pins_apart(&self, width_dip: u32, named: impl Fn(Named) -> String) -> Vec<Option<String>> {
        if width_dip < TELLS_FROM {
            return (1..=self.pins.len()).map(|n| Some(format!("({n})"))).collect();
        }
        // What each is called where it shows, and where it is: an action, which is nowhere, has its name alone.
        let whole = |l: &Line| match *l {
            Line::Row(r) => {
                let e = &self.rows[r].entry;
                (e.shown_name(), format!("{}\\{}", detail_of(e), e.name.display))
            }
            Line::Action(a) => {
                let name = if let Action::Named(n) = self.actions[a].action { named(n) } else { self.actions[a].action.display().into_owned() };
                (name.clone(), name)
            }
            Line::Extension(e) => (self.extensions[e].extension.display.to_string(), self.extensions[e].extension.display.to_string()),
            // Nothing else is pinned.
            Line::SumRest(_) | Line::Note(_) | Line::File(_) | Line::MoreFiles | Line::Header(_) | Line::Status(_) => Default::default(),
            Line::Shot(_) | Line::MoreShots(_) | Line::ReadPictures | Line::ReadAnswer(_) => Default::default(),
            Line::Pins { .. } | Line::PinName | Line::Recents { .. } => Default::default(),
        };
        let all: &[(String, String)] = &self.pins.iter().map(whole).collect::<Vec<_>>();
        let clash: Vec<bool> = (0..all.len()).map(|k| (0..all.len()).any(|o| o != k && alike(&all[o].0, &all[k].0))).collect();
        let small: Vec<String> = all.iter().zip(&clash).map(|(a, clash)| if *clash { folded(&a.1) } else { String::new() }).collect();
        let detail = |(k, l): (usize, &Line)| {
            if !clash[k] {
                return None;
            }
            if !matches!(l, Line::Row(_)) {
                // Beside a file its name alone is enough, for the file has a folder; beside another of its kind it is not.
                let same = |(o, other): (usize, &Line)| o != k && !matches!(other, Line::Row(_)) && alike(&all[o].0, &all[k].0);
                return self.pins.iter().enumerate().any(same).then(|| format!("({})", k + 1));
            }
            // From all that have a detail, whatever they are called: beside it, nothing of the name need show.
            let others: Vec<&str> = (0..all.len()).filter(|&o| o != k && clash[o]).map(|o| small[o].as_str()).collect();
            Some(telling_part(k + 1, &all[k].1, &small[k], &others))
        };
        self.pins.iter().enumerate().map(detail).collect()
    }

    /// Puts the pinned picks on lines of `across` icons, above everything else, and `named` room for a name under them.
    fn lay_pins(&mut self, across: usize, named: bool) {
        self.lines.retain(|l| !matches!(l, Line::Pins { .. } | Line::PinName));
        self.named = named;
        let across = across.max(1);
        let rows = (0..self.pins.len()).step_by(across).map(|from| Line::Pins { from, len: across.min(self.pins.len() - from) });
        // A heading leaves the top of its line free, which is room enough.
        let name = named && !self.pins.is_empty() && !matches!(self.lines.first(), Some(Line::Header(_)));
        let rows: Vec<Line> = rows.chain(name.then_some(Line::PinName)).collect();
        self.lines.splice(0..0, rows);
    }

    /// Puts the recent picks that stand side by side on lines of `columns`, under their heading.
    fn lay_recents(&mut self, columns: usize) {
        self.lines.retain(|l| !matches!(l, Line::Recents { .. }));
        let Some(at) = self.lines.iter().position(|l| *l == Line::Header(Section::Recent)) else { return };
        let columns = columns.max(1);
        let rows = (0..self.recents.len()).step_by(columns).map(|from| Line::Recents { from, len: columns.min(self.recents.len() - from) });
        let rows: Vec<Line> = rows.collect();
        self.lines.splice(at + 1..at + 1, rows);
    }

    /// Without icon grids, each line has at most one pick. Equal counts then rule out headings and other unselectable lines.
    fn one_per_line(&self) -> bool {
        self.pins.is_empty() && self.recents.is_empty() && self.lines.len() == self.pick_count()
    }

    /// Where an arrow takes the selection from pick `s` (REQ-68): up and down go to the line above or below, round the
    /// ends, to the pick in the same place or the line's last; left and right go along the line, round its ends.
    fn beside(&self, s: usize, key: Key) -> usize {
        if self.one_per_line() {
            return match key {
                Key::Up => if s > 0 { s - 1 } else { self.lines.len() - 1 },
                Key::Down => if s + 1 < self.lines.len() { s + 1 } else { 0 },
                Key::Left | Key::Right | Key::Enter | Key::Escape | Key::Backspace => s,
            };
        }
        let at: Vec<usize> = self.picks().map(|(l, _)| l).collect();
        // The picks on the line of pick `n`: the first, and one past the last.
        let line = |n: usize| (at.partition_point(|l| *l < at[n]), at.partition_point(|l| *l <= at[n]));
        let (first, end) = line(s);
        let across = |(from, to): (usize, usize)| (from + s - first).min(to - 1);
        match key {
            Key::Left => if s > first { s - 1 } else { end - 1 },
            Key::Right => if s + 1 < end { s + 1 } else { first },
            Key::Up => across(line(if first > 0 { first - 1 } else { at.len() - 1 })),
            Key::Down => across(line(if end < at.len() { end } else { 0 })),
            Key::Enter | Key::Escape | Key::Backspace => s,
        }
    }

    /// Scrolls so the selected pick, and the header right above it, are inside `visible` lines.
    fn reveal(&mut self, visible: usize) {
        let Some(s) = self.selected else { return };
        let visible = visible.max(1);
        let l = if self.one_per_line() { s } else { self.line_of_pick(s).unwrap_or(0) };
        let first = if l > 0 && matches!(self.lines[l - 1], Line::Header(_)) { l - 1 } else { l };
        if first < self.top {
            self.top = first;
        }
        // With the line its name stands on, where the window has room for both.
        let pinned = |l: &usize| matches!(self.lines.get(*l), Some(Line::Pins { .. }));
        let name = if self.named && pinned(&l) { (l + 1..self.lines.len().min(l + visible)).find(|n| !pinned(n)) } else { None };
        let last = name.unwrap_or(l);
        if last >= self.top + visible {
            self.top = (last + 1 - visible).min(l);
        }
    }

    /// Moves the lines by `lines`, down when above 0, and no further than their ends. A selected pick that would leave
    /// the `visible` lines gives the selection to the nearest pick on them: the one selected pick is always one that is
    /// seen (REQ-67, REQ-69), so Enter never opens a row off the screen.
    fn scroll(&mut self, lines: i32, visible: usize) {
        let visible = visible.max(1);
        let Some(s) = self.selected else { return };
        let top = self.top.saturating_add_signed(lines as isize).min(self.lines.len().saturating_sub(visible));
        if top == self.top {
            return;
        }
        let down = top > self.top;
        self.top = top;
        if self.one_per_line() {
            self.selected = Some(s.clamp(top, top + visible - 1));
            return;
        }
        let at: Vec<usize> = self.picks().map(|(l, _)| l).collect();
        let shown = top..top + visible;
        if at.get(s).is_some_and(|l| shown.contains(l)) {
            return;
        }
        // The picks on the lines shown are neighbours: `first` is the first of them, `end` one past the last.
        let first = at.partition_point(|l| *l < shown.start);
        let end = at.partition_point(|l| *l < shown.end);
        if first == end {
            // Headings alone: on to the next pick the way the lines went.
            self.selected = Some(if down { first.min(at.len() - 1) } else { first.saturating_sub(1) });
            self.reveal(visible);
        } else {
            self.selected = Some(if s < first { first } else { end - 1 });
        }
    }
}

/// The item menu of one entry (REQ-71, REQ-31 to REQ-34).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuItem {
    OpenLocation,
    RunAsAdmin,
    Pin,
    Unpin,
    RemoveFromRecents,
    RemoveUserItem,
    AddAlias,
    /// Removes this alias of the entry.
    RemoveAlias(String),
}

/// The window menu, opened outside the input box and the rows (implementer-chosen means for REQ-30, REQ-58).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowItem {
    AddFile,
    AddFolder,
    ClearHistory,
}

pub const WINDOW_ITEMS: [WindowItem; 3] = [WindowItem::AddFile, WindowItem::AddFolder, WindowItem::ClearHistory];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LaunchRequest {
    Open(LaunchTarget),
    RunAsAdmin(LaunchTarget),
    /// Open the folder that holds `path` with `path` selected (REQ-76).
    OpenLocation { path: String },
    /// A file of the results (14's REQ-1421, REQ-1422).
    File { path: FilePath, how: FileUse },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaunchOutcome {
    Started,
    Failed,
    /// The file or folder of a [`LaunchRequest::File`] is not there any more.
    Gone,
    /// The user said no to the elevation prompt (REQ-75).
    Cancelled,
}

/// 附带内容 (03's REQ-325, REQ-328): text, or the paths of files and folders. `Debug` shows the kind and a count,
/// never the content.
#[derive(Clone, PartialEq, Eq)]
pub enum Attachment {
    /// Always [`Attached::Text`]: kept as the content rules read it, so the result area is built without a copy.
    Text(Attached),
    Files(Vec<String>),
}

impl Attachment {
    pub fn text(text: String) -> Attachment {
        Attachment::Text(Attached::Text(text))
    }

    /// The attached text.
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Attachment::Text(Attached::Text(t)) => Some(t),
            _ => None,
        }
    }

    /// The attached paths.
    pub fn files(&self) -> Option<&[String]> {
        match self {
            Attachment::Files(p) => Some(p),
            Attachment::Text(_) => None,
        }
    }
}

impl fmt::Debug for Attachment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Attachment::Text(_) => write!(f, "Text({} chars)", self.as_text().map_or(0, |t| t.chars().count())),
            Attachment::Files(p) => write!(f, "Files({})", p.len()),
        }
    }
}

/// The paths a paste key found on the clipboard (03's REQ-328). `Debug` shows the count, never a path.
#[derive(Clone, PartialEq, Eq)]
pub struct PastedPaths(pub Vec<String>);

impl fmt::Debug for PastedPaths {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PastedPaths({})", self.0.len())
    }
}

/// The last copy, as the window took it at a summon: what was copied and how long before the summon.
#[derive(Clone, PartialEq, Eq)]
pub struct Copied {
    pub age_ms: u32,
    pub content: Attachment,
}

impl fmt::Debug for Copied {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Copied").field("age_ms", &self.age_ms).field("content", &self.content).finish()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    HotkeyUnavailable(Hotkey),
    LaunchFailed { name: String },
    /// The same for a file of the results, whose name no log holds (14's SAFE-1404).
    FileFailed { name: String },
    /// A picture of the clipboard history is not there any more (15's REQ-1522).
    ShotGone,
    /// What was chosen in the menu of a screenshot, recording or picture failed (15's REQ-1523).
    ShotFailed { item: ShotItem, failure: Failure },
    /// 03's REQ-307.
    ActionFailed { action: Action, failure: Failure },
    /// The window has no room for the whole confirm step of this, so it neither asked nor ran (03's REQ-311;
    /// the operator's decision on PR 3's review).
    NoRoomToConfirm(Asked),
    /// 03's REQ-307 for save as note and an action run on what was attached: its kind and engine, never the content.
    AttachedFailed { kind: ContentKind, engine: Option<Box<str>>, failure: Failure },
    /// 03's REQ-337: the colour picked is on the clipboard.
    ColorCopied(Rgb),
    /// 11's REQ-1104: the text is a note now, and on the disk.
    NoteSaved,
    /// 04-preferences' REQ-419: a command hotkey whose target is gone or disabled was pressed; nothing ran. `name` is
    /// the target's name as last known, or what its key says.
    CommandTarget { hotkey: Hotkey, name: String, why: TargetState },
    /// The person pinned `name` and the pinned area does not show it: it shows `limit` at most (REQ-66).
    PinnedPastLimit { name: String, limit: u16 },
}

/// What a command hotkey's target is now (04-preferences' REQ-419).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetState {
    Ready,
    /// Not in the catalog or the user items, or a named action this build does not run.
    Gone,
    /// In the disabled set, or a named action switched off (REQ-425).
    Disabled,
}

/// What a command hotkey's target is, for the settings window's picker and list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetKind {
    /// An entry from the catalog's sources (01's REQ-20 to REQ-27).
    System,
    UserItem,
    Named,
}

/// A named action that is a window of the launcher's own: it runs while the launcher still shows, and says when it
/// has the foreground with [`Event::ToolOpened`] (03's REQ-334, REQ-335, REQ-337).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    WindowInfo,
    ClipboardHistory,
    ColorPicker,
    /// 04-preferences' settings window (its REQ-401 way 1).
    Settings,
    /// 04-preferences' 加入不呼出名单: reads the origin window's program (D12) and adds it to the list.
    NoSummon,
    /// 11-notes' window, on the note it was left at (its REQ-1101).
    Notes,
    /// The same window, with an empty note to type in (its REQ-1102).
    NewNote,
    /// 08-plugins' page of the installed plug-ins, in the settings window.
    MyPlugins,
    /// 窗口置顶 (03's REQ-361), on the origin window.
    AlwaysOnTop,
    /// 取消全部置顶 (03's REQ-363).
    UnpinAll,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    AddUserItem { path: String, is_dir: bool },
    RemoveUserItem(EntryKey),
    /// One pick or drop on the commands page, in input order (04's REQ-426).
    AddUserItems(Vec<UserItem>),
    /// The confirmed selection of broken user items (04's REQ-426).
    RemoveUserItems(HashSet<EntryKey>),
    SetAliases(EntryKey, Vec<String>),
    AddAlias { key: EntryKey, alias: String },
    RemoveAlias { key: EntryKey, alias: String },
    /// 04-preferences' REQ-427: the entry's alias `old` becomes `new`, in its place, under [`crate::user::check_alias`].
    RenameAlias { key: EntryKey, old: String, new: String },
    /// 04-preferences' REQ-434: an import replaces the user items, the aliases and the pinned list whole. Recents and
    /// usage history stay as they are, so a user item the import drops keeps its usage history (its D3).
    ReplaceCommandData { user_items: Vec<UserItem>, aliases: BTreeMap<EntryKey, Vec<String>>, pinned: Vec<EntryKey> },
    ClearHistory,
    Pin(EntryKey),
    Unpin(EntryKey),
    MovePinned { key: EntryKey, to: usize },
    RemoveRecent(EntryKey),
}

#[derive(Clone, Debug)]
pub enum Event {
    /// The hotkey was pressed; `focused` says whether the window has the keyboard focus.
    Hotkey { focused: bool, at: PlaceInput },
    /// The program was started again while running (REQ-07).
    SecondInstance { at: PlaceInput },
    /// The last copy, given right before the `Hotkey` or `SecondInstance` it is for when [`Session::may_bring_in`]
    /// said so (03's REQ-325). Any other event next drops it.
    LastCopy(Copied),
    /// A paste key in the box found files on the clipboard: they become what is attached (03's REQ-328).
    Pasted(PastedPaths),
    HotkeyRegistered { ok: bool },
    TextChanged(String),
    /// The notes that match `text`, for [`Session::notes_wanted`]; the first [`MAX_NOTES`] are shown.
    NotesFound { text: String, notes: Vec<NoteRow> },
    /// Other notes than before are there: what was found is asked for again.
    NotesChanged,
    /// Whether files are looked for (14's REQ-1401).
    FilesOn(bool),
    /// The answer to the [`Effect::FindFiles`] with this `id`: the first files, and how many there are.
    FilesFound { id: u64, total: u64, files: Vec<FileRow> },
    /// Other files than before may be found: they are asked for again. Those found before stay until then.
    FilesChanged,
    /// The answer to [`Effect::FileGone`], and [`Event::FilesChanged`] in one.
    FileGoneKnown(FilePath),
    /// Whether screenshots and recordings are looked for (15's REQ-1501).
    ShotsOn(bool),
    /// The answer to the [`Effect::FindShots`] with this `id`.
    ShotsFound { id: u64, found: Found },
    /// Others than before may be found: they are asked for again. Those found before stay until then.
    ShotsChanged,
    /// A choice from the menu of this one.
    ShotMenuChosen { place: Place, item: ShotItem },
    /// A frame drew the files and what is of 15 of `generation` ([`Session::files_unshown`]) at `at`, on the message clock.
    FilesShown { generation: u64, at: u32 },
    /// A choice from the menu of this file.
    FileMenuChosen { path: FilePath, item: FileItem },
    /// 打开 was chosen in the menu of this note.
    NoteMenuChosen([u8; 16]),
    /// A fresh key press. `composing` is set while an input method holds uncommitted text (REQ-54). Its time is
    /// unknown: inside a confirm step it does nothing.
    Key { key: Key, composing: bool },
    /// A key as the window got it: `held` when it repeats a key already down, which never confirms or opens a
    /// confirm step; `made` when it was made, on the message clock (milliseconds, wrapping) (03's REQ-311).
    KeyMade { key: Key, composing: bool, held: bool, made: u32 },
    /// A left-button press in any window of the launcher. `double`: Windows reported it as the second press of a
    /// double-click. `double_click_ms`: the system's double-click time at that press. `made`: when it was made, on the
    /// message clock.
    Pressed { spot: Spot, double: bool, double_click_ms: u32, made: u32 },
    /// Confirm step `step` ([`Session::confirm_unshown`]) is on the screen since `at`, on the message clock: input
    /// made before then was made against what showed before, and never chooses.
    StepShown { step: u64, at: u32 },
    /// A left-button release while the confirm step shows, where it replaces `RowClicked`; outside the step, a
    /// release on no row.
    Released { spot: Spot },
    /// The window in front at summon, once known (03's REQ-303): `None` for none, or to take the rows of the showing
    /// before away. Dropped while hidden.
    Front(Option<FrontWindow>),
    /// A drawn frame put `rows` ([`Session::front_unshown`]) of front generation `front` on the screen at `at`, on
    /// the message clock: input made before then was made against what showed before, and never opens them.
    FrontShown { front: u64, rows: u8, at: u32 },
    /// A click on pick `n`.
    RowClicked(usize),
    /// A click on the host's own button for this extension: it runs as from its row, and is no recent one for it.
    ExtensionAsked(EntryKey),
    /// The item menu of pick `n`; an action has none.
    RowMenu(usize),
    /// The same with the time of the click or key, on the message clock: the menu is for what was there then. Without a pick
    /// it is that of the selected one.
    RowMenuMade { n: Option<usize>, made: u32 },
    /// The item menu of a plug-in's row, which the host shows ([`Session::replace_plugins`]).
    PluginMenu(EntryKey),
    /// The host asks before it ends this plug-in, or starts it again. `over_panel`: a plug-in's panel stands in the window, and is
    /// there again once the step goes.
    EndPluginAsked { what: EndPlugin, over_panel: bool },
    /// The wheel asked for the result lines to move this many lines, down when above 0. It does nothing in a confirm
    /// step, whose lines all show.
    Scrolled(i32),
    /// A choice from the item menu shown for this entry; it does nothing once the entry is gone.
    MenuChosen { key: EntryKey, item: MenuItem },
    /// Pins the selected pick, or unpins it when it is pinned (REQ-62).
    PinToggled,
    /// The same for the plug-in of the host's row that is selected.
    PluginPinToggled(EntryKey),
    /// This plug-in has opened, from wherever the person opened it: it is the most recent one, and nothing is learned
    /// (REQ-92). One that did not start is not told.
    PluginOpened(EntryKey),
    /// Moves the selected pinned icon one place, to the front when `back` (REQ-63).
    PinShifted { back: bool },
    /// The person dragged the pinned pick of this key to the place of the one of the key `to` (REQ-63), on pins of this
    /// stamp ([`Session::pins_stamp`]): once others are pinned it moves nothing.
    PinDragged { key: EntryKey, to: EntryKey, stamp: u64 },
    /// The pointer went to the pinned icon of this key: it is the selected one from here on, if one of them is.
    PinPointed(EntryKey),
    WindowMenu,
    WindowMenuChosen(WindowItem),
    /// The window lost activation (REQ-03).
    Deactivated,
    /// The window was let go. `moved`: it is not where it was when it was taken hold of; a press alone is no drag (REQ-11).
    DragEnded { top_left: PointPx, monitor: usize, moved: bool },
    CatalogReady(Arc<CatalogSnapshot>),
    /// Whether each user item's path exists (REQ-32).
    UserItemsChecked(Vec<(EntryKey, bool)>),
    LaunchFinished { ticket: u64, outcome: LaunchOutcome },
    /// How the action of this ticket ended.
    ActionFinished { ticket: u64, outcome: ActionOutcome },
    /// A tool's window has the foreground, or the tool ended before it had: the launcher hides if it still shows,
    /// giving the foreground back to the window in front at summon only when `hand_back` says so.
    ToolOpened { hand_back: bool },
    SettingsChanged(Settings),
    /// 03's settings (spec 2.8): applied at once, never saved by the launcher.
    ActionSettingsChanged(ActionSettings),
    /// 04-preferences' 停用的条目 (REQ-425): these entries are left out of the results, the pinned and the recent
    /// areas, and nothing of theirs is deleted. Actions are switched off through [`Event::ActionSettingsChanged`].
    DisabledEntries(BTreeSet<EntryKey>),
    /// 固定区样式, on 外观.
    PinLookChanged(PinLook),
    /// 输入窗宽度, on 外观.
    WidthChanged(LauncherWidth),
    MonitorsChanged(Vec<MonitorInfo>),
    Command(Command),
    /// 04-preferences' REQ-418: a command hotkey for `key` was pressed, the window shown or not. `at` is the pointer's
    /// and the foreground's monitor at the press: a confirm step shows on the pointer's (D8), a tool takes it as its
    /// place. The window in front at the press is the app's to keep, as an origin.
    CommandHotkey { key: EntryKey, hotkey: Hotkey, at: PlaceInput },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// Show (or bring back to the front) at this placement with this input text, focused.
    Show { placement: Placement, text: String },
    /// `restore_previous`: give the focus back to the window that had it before the summon (REQ-02).
    Hide { restore_previous: bool },
    /// Release the surface without transferring foreground permission to arbitrary processes.
    HideForExtension,
    SetText(String),
    Redraw,
    Move(Placement),
    Launch { ticket: u64, request: LaunchRequest },
    /// Run an action; its outcome comes back as `ActionFinished` with this ticket. Tickets are shared with
    /// launches.
    Run { ticket: u64, action: Action },
    RunExtension { ticket: u64, key: EntryKey },
    /// Open the panel or the window of this plug-in, as its row does. The input window stays for a panel.
    OpenPlugin(EntryKey),
    /// The person agreed to this.
    EndPlugin(EndPlugin),
    /// Open a tool while the launcher still shows; its outcome comes back as `ActionFinished` with this ticket.
    Tool { ticket: u64, tool: Tool },
    /// Open the notes' window on this note, where `text` stands in it (11's REQ-1131), in the way of a tool: the launcher
    /// still shows, and hides with [`Event::ToolOpened`].
    OpenNote { note: [u8; 16], text: String },
    /// Show the menu of this note, which has 打开 alone (11's REQ-1131), at the selected row.
    ShowNoteMenu { note: [u8; 16] },
    /// Look for files by `text`, `limit` of them at most. The answer comes back as [`Event::FilesFound`]; one for an
    /// earlier text is of no use any more.
    FindFiles { id: u64, text: String, limit: usize },
    /// This file turned out to be gone, which whoever finds the files may not know yet: they look at its folder, and say
    /// [`Event::FileGoneKnown`] when they have.
    FileGone { path: FilePath },
    /// Look for screenshots, recordings and pictures by `text`; `all` after 显示更多. The answer comes back as
    /// [`Event::ShotsFound`]; one for an earlier text is of no use any more.
    FindShots { id: u64, text: String, all: bool },
    /// This one turned out to be gone, which whoever finds them may not know yet: it is left out until an answer to a
    /// question from after the next [`Event::ShotsChanged`].
    ShotGone { place: Place },
    /// Open the history window with this item selected (15's REQ-1522).
    OpenClip { clip: u64 },
    /// Show the menu of this one, at the selected row.
    ShowShotMenu { place: Place, items: Vec<ShotItem> },
    /// Do this with it. Its outcome comes back as [`Event::ActionFinished`] with this ticket: [`Failure::Missing`] when it
    /// is not there any more.
    UseShot { ticket: u64, place: Place, item: ShotItem },
    /// 开启 or 不用了 was chosen (15's REQ-1518): 识别图里的文字 is to be that from now on. As with
    /// [`Effect::RememberFromNow`], a change made just before may still wait outside this session.
    ReadPictures { on: bool },
    /// Show the menu of this file, at the selected row.
    ShowFileMenu { path: FilePath, items: Vec<FileItem> },
    /// Show the item menu of this entry, at the selected row.
    ShowMenu { key: EntryKey, items: Vec<MenuItem> },
    ShowWindowMenu(Vec<WindowItem>),
    /// Ask for the text of a new alias of this entry; the answer comes back as `Command::AddAlias`.
    AskAlias { key: EntryKey, name: String },
    /// Ask for a file (or a folder) to add; the answer comes back as `Command::AddUserItem`.
    PickPath { folder: bool },
    Notify(Notice),
    RegisterHotkey(Hotkey),
    SaveSettings,
    SaveUserData,
    /// The person dragged the window: 呼出位置, which the input window and the history have in common, is to be the
    /// remembered one from now on (REQ-11). Asked for by every drag: a change of it made just before may still wait
    /// outside this session.
    RememberFromNow,
    /// 预览文件 was switched in a file's menu (14's REQ-1441). A change of the settings may wait outside this session, as above.
    PreviewFiles(bool),
    PreviewInfo(bool),
    /// Ask the program to end (04-preferences' REQ-407). The last effect of its step.
    Quit,
}

/// The item menu last shown, bound to its entry.
#[derive(Clone)]
struct OpenMenu {
    key: EntryKey,
    items: Vec<MenuItem>,
    /// The query an open from this menu is learned for.
    query: Option<Box<str>>,
}

struct Pending {
    key: EntryKey,
    query: Option<Box<str>>,
    learns: bool,
}

/// Run and not finished: what ran and the query a success is learned for.
struct Running {
    ran: Ran,
    query: Option<Box<str>>,
}

/// What a running action keeps: the action itself, or, for save as note and one built from what was attached, only its kind
/// and engine, so nothing of the content stays once the window hides (03's REQ-330, SAFE-303).
enum Ran {
    Extension(EntryKey),
    Action(Action),
    Attached { kind: ContentKind, engine: Option<Box<str>> },
    Shot { place: Place, item: ShotItem },
}

/// The confirm step while it shows.
#[derive(Clone)]
struct Asking {
    shown: Confirm,
    /// Which step this is, counting from one per session.
    step: u64,
    /// When the step was on the screen, on the message clock; `None` until the window says so. Input made before it
    /// does not choose, and a press sooner than the double-click time after it cancels.
    shown_at: Option<u32>,
    /// The choice a plain press landed on; its release on the same choice takes it.
    armed: Option<Choice>,
    /// A button went down during the step and has not come up: if the step ends first, its release does nothing.
    held: bool,
    query: Option<Box<str>>,
    /// Opened by the window menu's 清空使用历史 (04-preferences' SAFE-404): proceeding clears as that menu choice
    /// does, the window staying.
    from_menu: bool,
    /// Over a plug-in's panel ([`Event::EndPluginAsked`]): what cancels it does nothing else, for the session's text and its place
    /// are not what shows then.
    over_panel: bool,
}

pub struct Session {
    settings: Settings,
    user: UserData,
    catalog: Arc<CatalogSnapshot>,
    missing: HashSet<EntryKey>,
    set: SessionSearch,
    matcher: Matcher,
    monitors: Vec<MonitorInfo>,
    visible: bool,
    text: String,
    hidden_at: Option<u64>,
    placement: Option<Placement>,
    view: View,
    pending: BTreeMap<u64, Pending>,
    /// Files being opened, by ticket, and whether it is news when one is gone: not after files were switched off.
    opening: BTreeMap<u64, (FilePath, bool)>,
    /// Actions run and not finished, by ticket.
    running: BTreeMap<u64, Running>,
    next_ticket: u64,
    menu: Option<OpenMenu>,
    actions: ActionSettings,
    /// 04-preferences' disabled entries (REQ-425): shown nowhere, kept everywhere.
    disabled: BTreeSet<EntryKey>,
    pin_look: PinLook,
    width: LauncherWidth,
    /// The named actions this build runs, with their lookup names.
    named: Vec<Arc<NamedItem<Source>>>,
    /// The language `named` shows in.
    lang: Lang,
    /// What 截图 is called while an extension has its place.
    screenshot_name: Option<Text>,
    /// What a pin of a plug-in stands for; no name search finds one here.
    plugins: Vec<Extension>,
    /// Positions by key so each unavailable recent needn't scan every plug-in.
    plugins_by_key: Vec<usize>,
    asking: Option<Asking>,
    /// A press cancelled the confirm step, or the step ended while a button that went down during it was down: that
    /// click's release opens nothing.
    swallow_release: bool,
    /// The last confirm step's number.
    steps: u64,
    /// Hash state after the saved pin order. Only command and take_places can change that list.
    saved_pin_hash: Option<DefaultHasher>,
    /// What is pinned and shows of it, hashed, after the last event, and how often that has changed.
    pins_seen: u64,
    pins_stamp: u64,
    /// Whether a summon may bring in the last copy: `false` for 01's session from [`Session::new`].
    attaches: bool,
    /// 附带内容, until the next hide (03's REQ-330).
    attached: Option<Attachment>,
    /// The copy given by [`Event::LastCopy`], for the one event after it.
    offered: Option<Copied>,
    /// The window in front at summon and which of its rows a frame displayed, until the next hide.
    front: FrontRows,
    /// The notes found last, until the next hide.
    notes: Option<NotesFound>,
    files: Files,
    shots: Shots,
    late: Lates,
    /// When the last press outside a confirm step was made: spent by its release, cleared by a hide and by any
    /// change of the front rows.
    last_press: Option<u32>,
    /// 04-preferences' D8: the window shows only a command hotkey's confirm step, over the session as it was, hidden
    /// or shown. Holds the hide time from before, so the retained query's clock is not restarted by this showing.
    confirm_only: Option<ConfirmOnly>,
    /// Result lines at the top of the area that the window gives to something else (08-plugins: the plug-in rows a
    /// typed keyword brings up): the session's own lines have the placement's lines less these, and its selection is
    /// kept inside them.
    reserved: usize,
    /// Lines the window has beyond the placement's: it is higher while something stands beside them.
    more: usize,
}

/// The session as it was before a confirm-only showing (D8).
#[derive(Clone)]
struct ConfirmOnly {
    hidden_at: Option<u64>,
    /// The window's placement when it showed before the step; `None` when it was hidden. The query is the session's
    /// text, which the step never changes.
    was_shown: Option<Placement>,
    /// What was attached when the step opened over a shown window: out of the scene while the step shows, back on a
    /// cancel.
    attached: Option<Attachment>,
    /// The monitors when the step opened: a cancel checks the saved placement again only when they changed.
    monitors: Vec<MonitorInfo>,
}

/// The front window's rows: a new `generation` for every change of them, and per row (bit 0 copy path, bit 1 open in
/// terminal) when a frame first displayed it in this generation, on the message clock.
#[derive(Default)]
struct FrontRows {
    window: Option<FrontWindow>,
    generation: u64,
    shown_at: [Option<u32>; 2],
}

/// The files among the results. Except for `on` it is all of the text in the box.
#[derive(Default)]
struct Files {
    on: bool,
    /// What was found last, until the next hide.
    found: Option<FilesFound>,
    /// What was asked for last: the text, whether all of them, and how many.
    asked: Option<(String, bool, usize)>,
    /// The `id` of the last question, and the first one whose answer still counts. Files that change all the time do not
    /// keep an answer from being shown, but an older one never replaces a newer one.
    last: u64,
    counts_from: u64,
    /// Files that were found, and were gone when they were opened.
    gone: Vec<Gone<FilePath>>,
    /// 显示更多文件 was chosen.
    all: bool,
    /// How many of those that were found show as something of 15 instead.
    as_shots: usize,
}

/// What of 15 is among the results. Except for `on` it is all of the text in the box.
struct Shots {
    on: bool,
    found: Option<ShotsFound>,
    /// What was asked for last: the text, and whether all of them.
    asked: Option<(String, bool)>,
    /// As [`Files::last`] and [`Files::counts_from`].
    last: u64,
    counts_from: u64,
    /// As [`Files::gone`], after the next [`Event::ShotsChanged`].
    gone: Vec<Gone<Place>>,
    /// 显示更多 was chosen, for each [`ShotPart`].
    all: [bool; 2],
    asks: fn(&str, bool) -> bool,
}

impl Default for Shots {
    fn default() -> Shots {
        Shots { on: false, found: None, asked: None, last: 0, counts_from: 0, gone: Vec::new(), all: [false; 2], asks: ft_shots_core::query::asks }
    }
}

/// What comes after everything else may be on the screen.
#[derive(Clone, Copy, PartialEq)]
enum LateKind {
    Shots,
    Files,
}

/// The changes for files and what is of 15, both of which come after the rest. All of it is of the text in the box.
#[derive(Default)]
struct Lates {
    /// The person went to another pick than the one that was selected for the text.
    moved: bool,
    generation: u64,
    /// The last changes, oldest first, until the text changes. Those that have shown come first.
    late: Vec<Late>,
    /// The frame of the newest change that was dropped from `late`: what a key from before it was for is not known.
    dropped: Option<Frame>,
}

/// Left out until the answer to a question from `until` on, which is asked after [`Event::FileGoneKnown`].
struct Gone<T> {
    path: T,
    until: Option<u64>,
}

/// Input made before the frame that shows a change is on the screen was made against what showed before (14's REQ-1418).
struct Late {
    /// [`Lates::generation`] since the change.
    generation: u64,
    /// What showed before, with its selection.
    view: View,
    frame: Frame,
}

/// When a frame was on the screen; `None` while none is known to be.
#[derive(Clone, Copy)]
struct Frame(Option<u32>);

/// How many changes back it is known what a key that waits in the queue was for.
const MAX_LATE: usize = 8;

impl Frame {
    /// Whether a key was made before it. Of a key without a time nothing is known: it is for what is selected now.
    fn is_after(self, made: Option<u32>) -> bool {
        made.is_some_and(|made| self.0.is_none_or(|at| made.wrapping_sub(at) as i32 <= 0))
    }
}

/// What a pick is, so a rebuild can find it again. A front row is the same pick whatever folder it carries.
#[derive(PartialEq)]
enum PickId {
    Entry(EntryKey, Section),
    Action(Action, Section),
    Front(usize, Section),
    Note([u8; 16]),
    File(FilePath),
    MoreFiles,
    Shot(Place),
    MoreShots(ShotPart),
    ReadAnswer(bool),
}

/// The named actions a session can find as they show in `lang`, with their lookup names indexed once per process: they
/// never change.
fn named_items(lang: Lang) -> &'static [Arc<NamedItem<Source>>] {
    static ITEMS: [OnceLock<Vec<Arc<NamedItem<Source>>>>; 2] = [const { OnceLock::new() }; 2];
    ITEMS[usize::from(lang == Lang::En)].get_or_init(|| with(lang, || NAMED.iter().filter(|r| route(r.action).is_some()).map(|r| {
        let NamedItem { action, key, names } = NamedItem::new(r.action);
        Arc::new(NamedItem { action: Source::Builtin(action), key, names })
    }).collect()))
}

impl Session {
    /// `monitors` must not be empty. Every action is off: the session shows what 01 alone shows.
    pub fn new(settings: Settings, user: UserData, monitors: Vec<MonitorInfo>) -> Session {
        Session { attaches: false, ..Session::build(settings, user, monitors, actions_off()) }
    }

    /// `monitors` must not be empty. 设置 is on whatever `actions` says (04-preferences' SAFE-401).
    pub fn with_actions(settings: Settings, user: UserData, monitors: Vec<MonitorInfo>, actions: ActionSettings) -> Session {
        Session::build(settings, user, monitors, actions.with_settings_on())
    }

    /// The width the person chose before this start. Nothing is moved for it, as [`Event::WidthChanged`] would: the window was
    /// that wide when its place was remembered.
    pub fn start_with_width(&mut self, width: LauncherWidth) {
        self.width = width;
    }

    fn build(settings: Settings, user: UserData, monitors: Vec<MonitorInfo>, actions: ActionSettings) -> Session {
        let lang = current();
        let catalog = Arc::new(CatalogSnapshot::default());
        let missing = HashSet::new();
        let set = SessionSearch::new(&catalog, &user, &missing);
        Session {
            settings,
            user,
            catalog,
            missing,
            set,
            matcher: Matcher::new(),
            monitors,
            visible: false,
            text: String::new(),
            hidden_at: None,
            placement: None,
            view: View::default(),
            pending: BTreeMap::new(),
            opening: BTreeMap::new(),
            running: BTreeMap::new(),
            next_ticket: 1,
            menu: None,
            actions,
            disabled: BTreeSet::new(),
            pin_look: PinLook::default(),
            width: LauncherWidth::default(),
            named: named_items(lang).to_vec(),
            lang,
            screenshot_name: None,
            plugins: Vec::new(),
            plugins_by_key: Vec::new(),
            asking: None,
            swallow_release: false,
            steps: 0,
            saved_pin_hash: None,
            pins_seen: 0,
            pins_stamp: 0,
            attaches: true,
            attached: None,
            offered: None,
            front: FrontRows::default(),
            notes: None,
            files: Files::default(),
            shots: Shots::default(),
            late: Lates::default(),
            last_press: None,
            confirm_only: None,
            reserved: 0,
            more: 0,
        }
    }

    /// Replace the host's entire source. Keep pins and history for absent keys, but
    /// drop stale selections and menus, including a press awaiting mouse release.
    pub fn replace_extensions(&mut self, extensions: impl IntoIterator<Item = Extension>, screenshot_name: Option<Text>) {
        self.screenshot_name = screenshot_name;
        self.show_builtins_in(current());
        self.named.extend(extensions.into_iter().map(|e| {
            let names = std::iter::once(&*e.display).chain(e.aliases.iter().copied().filter(|a| *a != e.display)).map(IndexedName::new).collect();
            Arc::new(NamedItem { key: e.key.clone(), action: Source::Extension(e), names })
        }));
        self.replaced();
    }

    /// Only the built-in actions, as they show in `lang`.
    fn show_builtins_in(&mut self, lang: Lang) {
        self.lang = lang;
        self.named = named_items(lang).to_vec();
        if let Some(name) = self.screenshot_name {
            if let Some(item) = self.named.iter_mut().find(|i| matches!(i.action, Source::Builtin(Named::Screenshot))) {
                let [zh, en] = name.both();
                let (first, other) = if lang == Lang::Zh { (zh, en) } else { (en, zh) };
                Arc::make_mut(item).names.splice(0..0, [first, other].map(IndexedName::new));
            }
        }
    }

    /// 04's REQ-442: after a change of the language the built-in actions show in the new one, and are still found by
    /// every name. What the host registered keeps the names it was given until the host replaces it.
    fn follow_language(&mut self) {
        let lang = current();
        if self.lang == lang {
            return;
        }
        let extensions: Vec<_> = self.named.drain(..).filter(|i| !matches!(i.action, Source::Builtin(_))).collect();
        self.show_builtins_in(lang);
        self.named.extend(extensions);
        self.replaced();
    }

    /// The host's plug-ins as they are now. The host finds them for the typed text and shows their rows itself; here
    /// they are what a pin of one stands for ([`Event::PluginMenu`], [`Event::PluginPinToggled`]), and a recent one
    /// ([`Event::PluginOpened`]). Either of one that is not among them is kept, as [`Session::replace_extensions`] keeps it. One that is there now has its pin where its
    /// place was kept ([`PIN_PLACE`]); true when that changed the user data, which the host then saves.
    pub fn replace_plugins(&mut self, plugins: Vec<Extension>) -> bool {
        let same = |a: &Extension, b: &Extension| a.key == b.key && a.display == b.display;
        let came = self.take_places(&plugins);
        if !came && self.plugins.len() == plugins.len() && self.plugins.iter().zip(&plugins).all(|(a, b)| same(a, b)) {
            return false;
        }
        // Keep host order for the comparison above. A stable sort keeps the first match for duplicate keys.
        let mut by_key: Vec<_> = (0..plugins.len()).collect();
        by_key.sort_by_key(|&i| &plugins[i].key);
        self.plugins_by_key = by_key;
        self.plugins = plugins;
        self.replaced();
        came
    }

    fn take_places(&mut self, plugins: &[Extension]) -> bool {
        let mut came = false;
        for at in (0..self.user.pinned.len()).rev() {
            let Some(id) = self.user.pinned[at].as_str().strip_prefix(PIN_PLACE).filter(|id| !id.is_empty()) else { continue };
            let own = plugin_key(id);
            if !plugins.iter().any(|p| p.key == own) {
                continue;
            }
            came = true;
            self.saved_pin_hash = None;
            match self.user.pinned.contains(&own) {
                true => _ = self.user.pinned.remove(at),
                false => self.user.pinned[at] = own,
            }
        }
        came
    }

    fn replaced(&mut self) {
        self.menu = None;
        self.swallow_release |= self.last_press.take().is_some();
        if self.visible {
            self.rebuild_view();
        }
        self.stamp_pins();
    }

    fn plugin(&self, key: &EntryKey) -> Option<&Extension> {
        let at = self.plugins_by_key.partition_point(|&i| self.plugins[i].key < *key);
        let plugin = &self.plugins[*self.plugins_by_key.get(at)?];
        (plugin.key == *key).then_some(plugin)
    }

    fn is_plugin(&self, key: &EntryKey) -> bool {
        self.plugin(key).is_some()
    }

    pub fn named_display(&self, n: Named) -> &str {
        self.screenshot_name.filter(|_| n == Named::Screenshot).unwrap_or(n.row().display).s()
    }

    fn extension(&self, key: &EntryKey) -> Option<&Extension> {
        let named = self.named.iter().find_map(|i| match &i.action {
            Source::Extension(e) if &e.key == key => Some(e),
            _ => None,
        });
        named.or_else(|| self.plugin(key))
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }
    pub fn user(&self) -> &UserData {
        &self.user
    }
    /// A number that grows whenever other entries are pinned or in another order, those that do not show included, and
    /// when others of them show, back to what was before too: what a drag was seen on.
    pub fn pins_stamp(&self) -> u64 {
        self.pins_stamp
    }
    fn stamp_pins(&mut self) {
        let saved = self.saved_pin_hash.get_or_insert_with(|| {
            let mut h = DefaultHasher::new();
            self.user.pinned.hash(&mut h);
            h
        });
        // A query or a change of which entries are available can change just the visible part.
        let mut h = saved.clone();
        self.view.picks().take(self.view.pins.len()).for_each(|(_, p)| p.pin_key().hash(&mut h));
        let seen = h.finish();
        if std::mem::replace(&mut self.pins_seen, seen) != seen {
            self.pins_stamp += 1;
        }
    }
    pub fn view(&self) -> &View {
        &self.view
    }
    pub fn text(&self) -> &str {
        &self.text
    }
    pub fn visible(&self) -> bool {
        self.visible
    }
    /// Includes launches and actions with no window to restore focus to.
    pub fn has_pending_actions(&self) -> bool {
        !self.running.is_empty() || !self.pending.is_empty() || !self.opening.is_empty()
    }
    pub fn placement(&self) -> Option<&Placement> {
        self.placement.as_ref()
    }
    /// The result lines the session's own lines have: the placement's, less the ones the window reserves.
    pub fn session_lines(&self) -> usize {
        self.visible_lines()
    }
    /// The window reserves `lines` result lines above the session's own (08-plugins' plug-in rows): the session's
    /// lines are fewer by that many, and the view scrolls so the selected pick stays inside them. The reservation is
    /// taken at most to the placement's lines less one, so the session always keeps a line.
    pub fn set_reserved_lines(&mut self, lines: usize) {
        if self.reserved != lines {
            self.reserved = lines;
            self.view.reveal(self.visible_lines());
        }
    }
    /// The window has room for `lines` more than the launcher's placement while it shows a file beside them (14's REQ-1435).
    pub fn set_more_lines(&mut self, lines: usize) {
        if self.more != lines {
            self.more = lines;
            self.view.reveal(self.visible_lines());
        }
    }
    /// The files of the text in the box were asked for, and nothing is known of them yet.
    pub fn files_awaited(&self) -> bool {
        self.visible && self.files.asked.is_some() && self.files.found.is_none()
    }
    pub fn catalog(&self) -> &Arc<CatalogSnapshot> {
        &self.catalog
    }
    /// Whether `key` is disabled (04-preferences' REQ-425): an entry in the disabled set, or a named action switched
    /// off in 03's settings. Neither shows anywhere, and neither may be run by a command hotkey.
    pub fn disabled(&self, key: &EntryKey) -> bool {
        match key.named() {
            Some(n) => !self.actions.enabled(n),
            None => self.disabled.contains(key),
        }
    }

    /// The disabled entries as the session holds them.
    pub fn disabled_entries(&self) -> &BTreeSet<EntryKey> {
        &self.disabled
    }

    /// Every entry a query can find, disabled ones included, each with its aliases: the catalog's, then the user
    /// items (04-preferences' REQ-424).
    pub fn entries(&self) -> &SearchSet {
        &self.set
    }

    pub fn action_settings(&self) -> &ActionSettings {
        &self.actions
    }
    /// 附带内容 (03's REQ-325, REQ-328).
    pub fn attachment(&self) -> Option<&Attachment> {
        self.attached.as_ref()
    }

    /// Whether the next summon may bring in the last copy: bring-in is on and the window is hidden (the operator's
    /// item 6). The window takes the copy only then, so a copy is never spent on a summon that cannot show it.
    pub fn may_bring_in(&self) -> bool {
        self.attaches && !self.visible && self.actions.bring_in.limit().is_some()
    }

    /// The text whose notes are to be found now, and given with [`Event::NotesFound`] before the next frame. `None` when they
    /// are known, and when none would show: with something attached (03's REQ-302) or switched off (11's REQ-1138).
    pub fn notes_wanted(&self) -> Option<&str> {
        let wanted = self.visible && self.shows_notes() && self.notes.as_ref().is_none_or(|n| n.text != self.text);
        (wanted && !self.text.trim().is_empty()).then_some(&*self.text)
    }

    fn shows_notes(&self) -> bool {
        self.settings.show_notes && self.attached.is_none() && self.confirm_only.is_none()
    }

    /// The confirm step while it shows (03's REQ-311).
    pub fn confirm(&self) -> Option<Confirm> {
        self.asking.as_ref().map(|a| a.shown.clone())
    }

    /// Whether the window shows a command hotkey's confirm step alone (04-preferences' D8).
    pub fn confirm_only(&self) -> bool {
        self.confirm_only.is_some()
    }

    /// What a command hotkey's target is now (04-preferences' REQ-419).
    pub fn target_state(&self, key: &EntryKey) -> TargetState {
        if self.resolve(key).is_none() {
            TargetState::Gone
        } else if self.disabled(key) {
            TargetState::Disabled
        } else {
            TargetState::Ready
        }
    }

    /// A target's name and kind: an entry's display name, or a named action's; `None` when it names nothing now.
    pub fn target_label(&self, key: &EntryKey) -> Option<(String, TargetKind)> {
        match key.named() {
            Some(n) => route(n).map(|_| (self.named_display(n).to_string(), TargetKind::Named)),
            None => self.set.get(key).map(|i| {
                let kind = if i.entry.is_system() { TargetKind::System } else { TargetKind::UserItem };
                (i.entry.name.display.to_string(), kind)
            }),
        }
    }

    /// The command hotkey picker's matches for `text` (04-preferences' REQ-417): 01's search (its section 2.5) over
    /// every entry and every named action this build runs, disabled ones included, in the input window's order;
    /// never a content action. Empty text gives the named actions in their order.
    pub fn targets(&mut self, text: &str) -> Vec<EntryKey> {
        let all: Vec<_> = self.named.iter().filter(|i| matches!(i.action, Source::Builtin(_))).cloned().collect();
        let Some(q) = Query::parse(text) else {
            return all.iter().map(|i| i.key.clone()).collect();
        };
        let hits = self.set.search(&q, &self.user.history, true, &mut self.matcher);
        let named = search_named(&q, &all, &self.user.history, &mut self.matcher);
        ranked(hits, named, Vec::new())
            .into_iter()
            .filter_map(|r| match r {
                Ranked::Entry(h) => Some(h.entry.key.clone()),
                Ranked::Named(h) => Some(h.item.key.clone()),
                Ranked::Content(_) => None,
            })
            .collect()
    }

    /// The confirm step open and not yet reported on the screen, by its number: the window paints it before it takes
    /// any more input, then reports [`Event::StepShown`].
    pub fn confirm_unshown(&self) -> Option<u64> {
        self.asking.as_ref().filter(|a| a.shown_at.is_none()).map(|a| a.step)
    }

    /// The window in front at summon, once known, until the next hide (03's REQ-303).
    pub fn front(&self) -> Option<&FrontWindow> {
        self.front.window.as_ref()
    }

    /// Whether a frame displayed the front copy path row and the front terminal row in this generation.
    pub fn front_shown(&self) -> [bool; 2] {
        self.front.shown_at.map(|s| s.is_some())
    }

    /// The front rows on result lines `top .. top + lines` that no frame has displayed yet in this generation, as
    /// `(generation, rows)`; `None` when there are none or the confirm step shows in their place. The window reports
    /// them with [`Event::FrontShown`] once a drawn frame showing those lines is on the screen.
    pub fn front_unshown(&self, lines: usize) -> Option<(u64, u8)> {
        if self.asking.is_some() {
            return None;
        }
        let v = &self.view;
        let end = v.lines.len().min(v.top.saturating_add(lines));
        let rows = v.lines.get(v.top..end).into_iter().flatten().fold(0u8, |rows, l| match *l {
            Line::Action(j) => match self.front_row(&v.actions[j]) {
                Some(b) if self.front.shown_at[b].is_none() => rows | (1 << b),
                _ => rows,
            },
            _ => rows,
        });
        (rows != 0).then_some((self.front.generation, rows))
    }

    /// Which front row `a` is, when it was built from the window in front: with nothing attached, copy path and open
    /// in terminal come from nothing else.
    fn front_row(&self, a: &ActionRow) -> Option<usize> {
        if self.attached.is_some() || self.front.window.is_none() {
            return None;
        }
        match a.action {
            Action::Content(ContentAction::CopyPath(_)) => Some(0),
            Action::Content(ContentAction::OpenInTerminal(_)) => Some(1),
            _ => None,
        }
    }

    /// Whether input made at `made` may open pick `n`: any pick but a front row; a front row only when a frame
    /// displayed it and `made` is strictly after that moment on the wrapping message clock (an equal time cannot be
    /// ordered, a zero or missing time is unknown).
    fn may_open(&self, n: usize, made: Option<u32>) -> bool {
        let Some(Pick::Action(a)) = self.view.pick(n) else { return true };
        let Some(b) = self.front_row(a) else { return true };
        match (self.front.shown_at[b], made) {
            (Some(at), Some(made)) => made != 0 && made.wrapping_sub(at) as i32 > 0,
            _ => false,
        }
    }

    /// A new front window, or none: a new generation with no row displayed, and no press counts across it.
    fn set_front(&mut self, window: Option<FrontWindow>) {
        let generation = self.front.generation + 1;
        self.front = FrontRows { window, generation, shown_at: [None; 2] };
        self.last_press = None;
    }

    /// Something was attached or removed: the front rows left the view or came back, so they count as unshown until
    /// a frame draws them again, in a new generation.
    fn front_rows_moved(&mut self) {
        let window = self.front.window.take();
        self.set_front(window);
    }

    fn pick_id(&self, n: usize) -> Option<PickId> {
        self.pick_id_in(&self.view, n)
    }

    fn pick_id_in(&self, view: &View, n: usize) -> Option<PickId> {
        match view.pick(n)? {
            Pick::Extension(r) => Some(PickId::Entry(r.extension.key.clone(), r.section)),
            Pick::Entry(r) => Some(PickId::Entry(r.entry.key.clone(), r.section)),
            Pick::Action(a) => Some(match self.front_row(a) {
                Some(b) => PickId::Front(b, a.section),
                None => PickId::Action(a.action.clone(), a.section),
            }),
            Pick::Note(n) => Some(PickId::Note(n.note)),
            Pick::File(f) => Some(PickId::File(f.path.clone())),
            Pick::MoreFiles => Some(PickId::MoreFiles),
            Pick::Shot(h) => Some(PickId::Shot(h.place.clone())),
            Pick::MoreShots(part) => Some(PickId::MoreShots(part)),
            Pick::ReadAnswer(on) => Some(PickId::ReadAnswer(on)),
        }
    }

    /// `now_ms` is a monotonic clock in milliseconds.
    pub fn handle(&mut self, now_ms: u64, event: Event) -> Vec<Effect> {
        self.follow_language();
        let mut out = self.act(now_ms, event);
        self.stamp_pins();
        out.extend(self.ask_for_shots());
        out.extend(self.ask_for_files());
        out
    }

    /// The files of the text, when they show and were not asked for yet.
    fn ask_for_files(&mut self) -> Option<Effect> {
        let (text, all) = (&self.text, self.files.all);
        // More entries than before, or more that are gone, may leave too few of the files that were found.
        let limit = wanted(all, self.view.rows.len() + self.files.gone.len() + self.files.as_shots);
        let asked = self.files.asked.as_ref().is_some_and(|(t, a, n)| t == text && *a == all && *n >= limit);
        if asked || !self.visible || !self.shows_files() || !is_enough(text) {
            return None;
        }
        self.files.asked = Some((text.clone(), all, limit));
        self.files.last += 1;
        Some(Effect::FindFiles { id: self.files.last, text: text.clone(), limit })
    }

    fn shows_files(&self) -> bool {
        self.files.on && self.attached.is_none() && self.confirm_only.is_none()
    }

    /// The same for what is of 15.
    fn ask_for_shots(&mut self) -> Option<Effect> {
        let (text, all) = (&self.text, self.shots.all.contains(&true));
        let asked = self.shots.asked.as_ref().is_some_and(|(t, a)| t == text && *a == all);
        if asked || !self.visible || !self.shows_shots() || !(self.shots.asks)(text, self.settings.shots.read == ReadPictures::On) {
            return None;
        }
        self.shots.asked = Some((text.clone(), all));
        self.shots.last += 1;
        Some(Effect::FindShots { id: self.shots.last, text: text.clone(), all })
    }

    fn shows_shots(&self) -> bool {
        self.shots.on && self.attached.is_none() && self.confirm_only.is_none()
    }

    /// In place of [`ft_shots_core::query::asks`], for tests of the session alone.
    #[doc(hidden)]
    pub fn ask_for_shots_by(&mut self, asks: fn(&str, bool) -> bool) {
        self.shots.asks = asks;
    }

    /// The box has another text, or shows again: nothing that was found or chosen before counts.
    fn forget_found(&mut self) {
        self.forget_files();
        self.forget_shots();
    }

    fn forget_files(&mut self) {
        self.forget_late();
        let Files { on, last, .. } = self.files;
        let gone = std::mem::take(&mut self.files.gone);
        self.files = Files { on, last, counts_from: last + 1, gone, ..Files::default() };
    }

    fn forget_shots(&mut self) {
        self.forget_late();
        let Shots { on, last, asks, .. } = self.shots;
        let gone = std::mem::take(&mut self.shots.gone);
        self.shots = Shots { on, last, asks, counts_from: last + 1, gone, ..Shots::default() };
    }

    fn forget_late(&mut self) {
        self.late = Lates { generation: self.late.generation, ..Lates::default() };
    }

    /// The files, or lines of 15, that no frame has shown yet. The window says so with [`Event::FilesShown`] once one has.
    pub fn files_unshown(&self) -> Option<u64> {
        let unshown = self.late.late.last().is_some_and(|l| l.frame.0.is_none());
        (unshown && self.asking.is_none()).then_some(self.late.generation)
    }

    /// The first frame with files that came later than `made`: its [`Late::view`] is what the person saw then.
    fn frame_after(&self, made: Option<u32>) -> Option<usize> {
        self.late.late.iter().position(|l| l.frame.is_after(made))
    }

    /// Whether files that came after `made` put another pick than before where pick `n` is, or scrolled it away.
    fn moved_since(&self, n: usize, made: Option<u32>) -> bool {
        let known = !self.late.dropped.is_some_and(|f| f.is_after(made));
        !known || self.frame_after(made).is_some_and(|i| self.differs_at(n, &self.late.late[i]))
    }

    fn differs_at(&self, n: usize, late: &Late) -> bool {
        let place = |v: &View| (self.pick_id_in(v, n), v.line_of_pick(n), v.top);
        place(&late.view) != place(&self.view)
    }

    /// What was selected on the screen at `made`, where it is now.
    fn selected_at(&self, made: Option<u32>) -> Option<usize> {
        if self.late.dropped.is_some_and(|f| f.is_after(made)) {
            return None;
        }
        let Some(i) = self.frame_after(made) else { return self.view.selected };
        let seen = &self.late.late[i].view;
        seen.selected.and_then(|n| self.pick_id_in(seen, n)).and_then(|id| self.find_late(&id))
    }

    /// The pick that `id` is now, also where a file shows as something of 15 since, or the other way round. The two may
    /// write its path in different ways.
    fn find_late(&self, id: &PickId) -> Option<usize> {
        let path = match id {
            PickId::File(path) => Some(&path.0),
            PickId::Shot(Place::File(path)) => Some(path),
            _ => None,
        };
        let same = |path: &[u16]| {
            self.view.picks().position(|(_, pick)| match pick {
                Pick::File(f) => same_path(&f.path.0, path),
                Pick::Shot(h) => matches!(&h.place, Place::File(p) if same_path(p, path)),
                _ => false,
            })
        };
        self.find_pick(id).or_else(|| same(path?))
    }

    /// The wheel takes the selection along, but not onto an answer about reading pictures, where Enter would give it.
    fn leave_answers(&mut self, was: Option<usize>) {
        let answer = |n: usize| matches!(self.view.pick(n), Some(Pick::ReadAnswer(_)));
        let Some(n) = self.view.selected.filter(|n| was != Some(*n) && answer(*n)) else { return };
        let shown = self.view.top..self.view.top + self.visible_lines();
        let near = self.view.picks().enumerate().filter(|(_, (l, p))| shown.contains(l) && !matches!(p, Pick::ReadAnswer(_)));
        self.view.selected = near.map(|(k, _)| k).min_by_key(|k| k.abs_diff(n)).or(Some(n));
    }

    fn row_menu(&mut self, n: usize, out: &mut Vec<Effect>) {
        // A content action has no item menu (the operator's decision 7.2 for 03); a named action has pin,
        // unpin and removal from the recent area only (03's REQ-304).
        if let (true, Some(Pick::Note(row))) = (self.visible, self.view.pick(n)) {
            let note = row.note;
            self.view.selected = Some(n);
            out.push(Effect::Redraw);
            out.push(Effect::ShowNoteMenu { note });
            return;
        }
        if let (true, Some(Pick::File(row))) = (self.visible, self.view.pick(n)) {
            let (path, mut items) = (row.path.clone(), row.menu());
            if self.settings.preview_files {
                items.insert(1, FileItem::Info(!self.settings.preview_info));
            }
            items.push(FileItem::Preview(!self.settings.preview_files));
            self.view.selected = Some(n);
            self.late.moved = true;
            out.push(Effect::Redraw);
            out.push(Effect::ShowFileMenu { path, items });
            return;
        }
        if let (true, Some(Pick::Shot(hit))) = (self.visible, self.view.pick(n)) {
            let (place, items) = (hit.place.clone(), shots::menu(hit, self.has_pins_of_pictures()));
            self.view.selected = Some(n);
            self.late.moved = true;
            out.push(Effect::Redraw);
            out.push(Effect::ShowShotMenu { place, items });
            return;
        }
        let shown = match (self.visible, self.view.pick(n)) {
            (true, Some(Pick::Entry(row))) => Some((row.entry.key.clone(), self.menu_items(row), self.row_query(row.section))),
            (true, Some(pick)) => {
                let (key, section) = match pick {
                    Pick::Action(ActionRow { action: Action::Named(a), section, .. }) => (EntryKey::for_named(*a), section),
                    Pick::Extension(r) => (r.extension.key.clone(), &r.section),
                    _ => return,
                };
                let mut items = vec![self.pin_item(&key)];
                if *section == Section::Recent {
                    items.push(MenuItem::RemoveFromRecents);
                }
                Some((key, items, None))
            }
            _ => None,
        };
        if let Some((key, items, query)) = shown {
            self.menu = Some(OpenMenu { key: key.clone(), items: items.clone(), query });
            self.view.selected = Some(n);
            out.push(Effect::Redraw);
            out.push(Effect::ShowMenu { key, items });
        }
    }

    /// Up, down, left or right from what was selected on the screen when the key was pressed.
    fn move_selection(&mut self, key: Key, made: Option<u32>) {
        let at = self.frame_after(made);
        let seen = at.map_or(&self.view, |i| &self.late.late[i].view);
        let to = match (seen.selected, seen.pick_count()) {
            (Some(from), _) => Some(seen.beside(from, key)).filter(|to| *to != from),
            // The question about reading pictures alone: nothing is selected until the person goes there.
            (None, n) => match key {
                Key::Down if n > 0 => Some(0),
                Key::Up => n.checked_sub(1),
                _ => None,
            },
        };
        let Some(to) = to else { return };
        self.late.moved = true;
        let Some(i) = at else {
            self.view.selected = Some(to);
            return;
        };
        // The same pick is selected now, where it still is. What showed in between showed as it was.
        let now = self.pick_id_in(seen, to).and_then(|id| self.find_late(&id));
        self.late.late[i].view.selected = Some(to);
        if now.is_some() && now != self.view.selected {
            self.keep_seen(self.view.clone());
            self.view.selected = now;
        }
    }

    /// The next frame differs from `seen` by more than what the person did on it: keys made before it are for `seen`.
    fn keep_seen(&mut self, seen: View) {
        self.late.generation += 1;
        self.late.late.push(Late { generation: self.late.generation, view: seen, frame: Frame(None) });
        if self.late.late.len() > MAX_LATE {
            self.late.dropped = Some(self.late.late.remove(0).frame);
        }
    }

    /// A frame with the change of `generation` was on the screen at `at`. The changes before it that had not shown yet came
    /// with it: until then the view before the first of them was on the screen.
    fn files_shown(&mut self, generation: u64, at: u32) {
        let shown = |l: &Late| l.frame.0.is_none() && l.generation <= generation;
        let Some(first) = self.late.late.iter().position(shown) else { return };
        self.late.late[first].frame = Frame(Some(at));
        self.late.late.retain(|l| !shown(l));
        if let Some(f) = self.late.dropped.as_mut().filter(|f| f.0.is_none()) {
            *f = Frame(Some(at));
        }
    }

    /// Other files are to show, or others of 15, after everything else may be on the screen: what stands above them stays
    /// where it is, and so does the selection, unless nothing stands there and the person has not moved it (14's REQ-1418,
    /// 15's REQ-1519).
    fn show_late(&mut self, late: LateKind, out: &mut Vec<Effect>) {
        let shows = match late {
            LateKind::Shots => self.shows_shots(),
            LateKind::Files => self.shows_files(),
        };
        if !self.visible || !shows {
            return;
        }
        let was = self.view.selected.and_then(|n| self.pick_id(n));
        let before = self.view.clone();
        // Notes that are being looked for again stay until they are found.
        let old_notes = self.notes.is_none() && !self.view.notes.is_empty();
        if old_notes {
            self.notes = Some(NotesFound { text: self.text.clone(), notes: self.view.notes.clone() });
        }
        self.rebuild_view();
        if old_notes {
            self.notes = None;
        }
        let stays = self.late.moved || self.view.has_above(late);
        if stays {
            let same = was.as_ref().and_then(|id| self.find_late(id));
            // What stands in its place now, but not an answer the person did not go to.
            let place = before.selected.map(|n| n.min(self.view.pick_count().saturating_sub(1)));
            let place = place.filter(|n| self.view.pick(*n).is_some_and(|p| !matches!(p, Pick::ReadAnswer(_))));
            self.view.selected = same.or(place).or(self.view.selected);
            self.view.top = before.top.min(self.view.lines.len().saturating_sub(self.visible_lines()));
            self.view.reveal(self.visible_lines());
        }
        if before.files != self.view.files || before.shots != self.view.shots || before.lines != self.view.lines {
            self.keep_seen(before);
        }
        out.push(Effect::Redraw);
    }

    /// Whether 贴图 is there to be used.
    fn has_pins_of_pictures(&self) -> bool {
        self.screenshot_name.is_some()
    }

    /// Enter or a click on one of 15.
    fn open_shot(&mut self, now: u64, place: Place, out: &mut Vec<Effect>) {
        match place {
            Place::Clip(clip) => out.push(Effect::OpenClip { clip }),
            Place::File(_) => self.use_shot(now, place, ShotItem::Open, out),
        }
    }

    /// Hides and does it.
    fn use_shot(&mut self, now: u64, place: Place, item: ShotItem, out: &mut Vec<Effect>) {
        let ticket = self.next_ticket;
        self.next_ticket += 1;
        self.running.insert(ticket, Running { ran: Ran::Shot { place: place.clone(), item }, query: None });
        // A copy opens no window: the one in front before gets the focus back.
        self.hide(now, matches!(item, ShotItem::CopyPicture | ShotItem::CopyFile | ShotItem::CopyPath), out);
        out.push(Effect::UseShot { ticket, place, item });
    }

    fn shot_failed(&mut self, place: Place, item: ShotItem, failure: Failure, out: &mut Vec<Effect>) {
        let gone = failure == Failure::Missing;
        out.push(Effect::Notify(match &place {
            Place::Clip(_) if gone => Notice::ShotGone,
            Place::File(path) if gone || matches!(item, ShotItem::Open | ShotItem::OpenLocation) => {
                Notice::FileFailed { name: crate::pathkey::file_name(&String::from_utf16_lossy(path)).to_string() }
            }
            _ => Notice::ShotFailed { item, failure },
        }));
        if gone {
            self.is_gone(place, out);
        }
    }

    /// Leaves it out of what is of 15 and of the files, whichever it shows as. The window may show again already, with this
    /// one in it (14's REQ-1424, 15's REQ-1521).
    fn is_gone(&mut self, place: Place, out: &mut Vec<Effect>) {
        let file = match &place {
            Place::File(path) if self.files.on => Some(FilePath(path.clone())),
            _ => None,
        };
        let shot = self.shots.on.then_some(place);
        self.files.gone.extend(file.clone().map(|path| Gone { path, until: None }));
        self.shots.gone.extend(shot.clone().map(|path| Gone { path, until: None }));
        let as_file = file.as_ref().is_some_and(|p| self.view.files.iter().any(|f| same_path(&f.path.0, &p.0)));
        self.show_late(if as_file { LateKind::Files } else { LateKind::Shots }, out);
        out.extend(file.map(|path| Effect::FileGone { path }));
        out.extend(shot.map(|place| Effect::ShotGone { place }));
    }

    /// Hides and opens a file, or the folder it is in.
    fn use_file(&mut self, now: u64, path: FilePath, how: FileUse, out: &mut Vec<Effect>) {
        let ticket = self.next_ticket;
        self.next_ticket += 1;
        self.opening.insert(ticket, (path.clone(), true));
        self.hide(now, false, out);
        out.push(Effect::Launch { ticket, request: LaunchRequest::File { path, how } });
    }

    fn file_menu_chosen(&mut self, now: u64, path: FilePath, item: FileItem, out: &mut Vec<Effect>) {
        // Those of the preview are none of the row's own ([`Session::row_menu`]).
        let has = |f: &&FileRow| f.path == path && (matches!(item, FileItem::Preview(_) | FileItem::Info(_)) || f.menu().contains(&item));
        let Some(row) = self.view.files.iter().find(has) else { return };
        let is_dir = row.is_folder;
        match item {
            FileItem::OpenLocation => self.use_file(now, path, FileUse::OpenLocation, out),
            FileItem::RunAsAdmin => self.use_file(now, path, FileUse::RunAsAdmin, out),
            FileItem::AddUserItem => self.command(Command::AddUserItem { path: path.text(), is_dir }, out),
            FileItem::CopyPath => {
                let ran = Ran::Attached { kind: ContentKind::CopyPath, engine: None };
                self.run_as(now, ran, Action::Content(ContentAction::CopyPath(CopyPath::of(path.text()))), None, out);
            }
            FileItem::Preview(on) => out.push(Effect::PreviewFiles(on)),
            FileItem::Info(on) => out.push(Effect::PreviewInfo(on)),
        }
    }

    fn act(&mut self, now_ms: u64, event: Event) -> Vec<Effect> {
        let mut out = Vec::new();
        // The copy given lives for the one event after it.
        let offered = match event {
            Event::LastCopy(copied) => {
                self.offered = Some(copied);
                return out;
            }
            _ => self.offered.take(),
        };
        if self.asking.is_some() {
            match to_confirm(&event) {
                ToConfirm::Acts => {
                    self.in_step(now_ms, event, &mut out);
                    return out;
                }
                ToConfirm::Keeps => {}
                // D8 over a shown window: the step goes and the window shows the query and the place it had; then the
                // event acts on that window, except an edit of the box, so the query comes back exactly.
                ToConfirm::Cancels { swallowed } if self.confirm_only.as_ref().is_some_and(|c| c.was_shown.is_some()) => {
                    self.close_step(&mut out);
                    if swallowed || edits(&event) {
                        return out;
                    }
                }
                // D8: a summon or a second start over a confirm-only showing is a summon from hidden; anything else that
                // cancels the step hides the window again and does nothing more, so typing never reaches the retained
                // query and a deactivation gives no focus back.
                ToConfirm::Cancels { .. } if self.confirm_only.is_some() => match event {
                    Event::Hotkey { .. } | Event::SecondInstance { .. } => self.leave_confirm_only(),
                    Event::Deactivated => {
                        self.end_step();
                        self.hide(now_ms, false, &mut out);
                        return out;
                    }
                    _ => {
                        self.close_step(&mut out);
                        return out;
                    }
                },
                ToConfirm::Cancels { swallowed } => {
                    let over_panel = self.asking.as_ref().is_some_and(|a| a.over_panel);
                    self.close_step(&mut out);
                    if swallowed || over_panel && edits(&event) {
                        return out;
                    }
                }
            }
        }
        match event {
            Event::Hotkey { focused, at } => {
                if self.visible && focused {
                    self.hide(now_ms, true, &mut out);
                } else {
                    self.summon(now_ms, at, offered, &mut out);
                }
            }
            Event::SecondInstance { at } => self.summon(now_ms, at, offered, &mut out),
            // Handled above.
            Event::LastCopy(_) => {}
            Event::Pasted(PastedPaths(paths)) => {
                if self.visible && !paths.is_empty() {
                    self.attached = Some(Attachment::Files(paths));
                    self.front_rows_moved();
                    self.refresh(&mut out);
                }
            }
            Event::HotkeyRegistered { ok } => {
                if !ok {
                    out.push(Effect::Notify(Notice::HotkeyUnavailable(self.settings.hotkey)));
                }
            }
            Event::TextChanged(text) => {
                if text != self.text {
                    self.forget_found();
                }
                self.text = text;
                self.refresh(&mut out);
            }
            Event::NotesFound { text, notes } => {
                let shown = !notes.is_empty() || !self.view.notes.is_empty();
                let found = NotesFound { text, notes };
                // Check before caching the reply. A wanted query is visible and rebuilt on
                // summon or edits. NotesChanged leaves only the note section out of date.
                // With an entry present, changing notes cannot add or remove NoMatch.
                let entries = !self.view.rows.is_empty() && !self.view.has_late() && self.view.one_per_line();
                let update = (shown && entries && self.notes_wanted() == Some(&found.text)).then(|| found.rows());
                self.notes = Some(found);
                if self.visible && shown {
                    // The first pick stays the selected one (REQ-67), whichever it is now; one that the person went to stays.
                    let kept = self.view.selected.filter(|n| *n > 0).and_then(|n| self.pick_id(n));
                    if let Some(notes) = update {
                        self.view.replace_notes(notes);
                    } else {
                        self.rebuild_view();
                    }
                    if let Some(n) = kept.and_then(|id| self.find_pick(&id)) {
                        self.view.selected = Some(n);
                    }
                    self.view.reveal(self.visible_lines());
                    out.push(Effect::Redraw);
                }
            }
            Event::NotesChanged => self.notes = None,
            Event::FilesOn(on) => {
                if on != self.files.on {
                    self.files.on = on;
                    self.forget_files();
                    // While they are off nobody tells of changes.
                    self.files.gone.clear();
                    self.opening.values_mut().for_each(|(_, news)| *news = false);
                    self.refresh(&mut out);
                }
            }
            Event::FilesFound { id, total, files } => {
                if id >= self.files.counts_from {
                    self.files.counts_from = id + 1;
                    self.files.gone.retain(|g| g.until.is_none_or(|until| id < until));
                    self.files.found = Some(FilesFound { all: self.files.all, total, files });
                    self.show_late(LateKind::Files, &mut out);
                }
            }
            Event::FilesChanged => self.files.asked = None,
            Event::FileGoneKnown(path) => {
                self.files.asked = None;
                let next = self.files.last + 1;
                for g in self.files.gone.iter_mut().filter(|g| g.path == path) {
                    g.until.get_or_insert(next);
                }
            }
            Event::ShotsOn(on) => {
                if on != self.shots.on {
                    self.shots.on = on;
                    self.forget_shots();
                    // While they are off nobody tells of changes.
                    self.shots.gone.clear();
                    self.refresh(&mut out);
                }
            }
            Event::ShotsFound { id, found } => {
                if id >= self.shots.counts_from {
                    self.shots.counts_from = id + 1;
                    self.shots.gone.retain(|g| g.until.is_none_or(|until| id < until));
                    self.shots.found = Some(ShotsFound { all: self.shots.all.contains(&true), found });
                    self.show_late(LateKind::Shots, &mut out);
                }
            }
            Event::ShotsChanged => {
                self.shots.asked = None;
                let next = self.shots.last + 1;
                for g in &mut self.shots.gone {
                    g.until.get_or_insert(next);
                }
            }
            Event::ShotMenuChosen { place, item } => {
                let hit = self.view.shots.iter().find(|h| h.place == place).filter(|_| self.visible);
                if hit.is_some_and(|h| shots::menu(h, self.has_pins_of_pictures()).contains(&item)) {
                    self.use_shot(now_ms, place, item, &mut out);
                }
            }
            Event::FilesShown { generation, at } => self.files_shown(generation, at),
            Event::FileMenuChosen { path, item } => {
                if self.visible {
                    self.file_menu_chosen(now_ms, path, item, &mut out);
                }
            }
            Event::NoteMenuChosen(note) => {
                if let Some(n) = self.find_pick(&PickId::Note(note)).filter(|_| self.visible) {
                    self.open(now_ms, n, &mut out);
                }
            }
            Event::Key { key, composing } => {
                if self.visible && !composing {
                    self.key_made(now_ms, key, None, &mut out);
                }
            }
            // A held Enter opens nothing after its first press (03's REQ-311), and a held Backspace removes nothing
            // (the operator's item 5); the other keys repeat as before.
            Event::KeyMade { key, composing, held, made } => {
                if self.visible && !composing && !(held && matches!(key, Key::Enter | Key::Backspace)) {
                    self.key_made(now_ms, key, Some(made), &mut out);
                }
            }
            // A new click begins.
            Event::Pressed { made, .. } => {
                self.swallow_release = false;
                self.last_press = Some(made);
            }
            Event::Released { .. } => self.last_press = None,
            Event::StepShown { .. } => {}
            Event::Front(window) => {
                if self.visible || window.is_none() {
                    let kept = self.view.selected.and_then(|n| self.pick_id(n));
                    self.set_front(window);
                    self.rebuild_view();
                    if let Some(n) = kept.and_then(|id| self.find_pick(&id)) {
                        self.view.selected = Some(n);
                    }
                    self.view.reveal(self.visible_lines());
                    if self.visible {
                        out.push(Effect::Redraw);
                    }
                }
            }
            Event::FrontShown { front, rows, at } => {
                if front == self.front.generation {
                    for (b, shown) in self.front.shown_at.iter_mut().enumerate() {
                        if rows & (1 << b) != 0 && shown.is_none() {
                            *shown = Some(at);
                        }
                    }
                }
            }
            Event::RowClicked(_) if std::mem::take(&mut self.swallow_release) => self.last_press = None,
            Event::RowClicked(n) => {
                // The press this release ends; any change of the rows since cleared it.
                let made = self.last_press.take();
                if self.visible && !self.moved_since(n, made) && n < self.view.pick_count() && self.may_open(n, made) {
                    self.view.selected = Some(n);
                    self.open(now_ms, n, &mut out);
                }
            }
            Event::ExtensionAsked(key) => {
                if self.visible && !self.is_plugin(&key) && self.extension(&key).is_some() {
                    // Its outcome is not waited for: there is nothing to learn from it.
                    self.run_extension(now_ms, key, &mut out);
                }
            }
            Event::Scrolled(lines) => {
                if self.visible && self.asking.is_none() {
                    let was = (self.view.top, self.view.selected);
                    self.view.scroll(lines, self.visible_lines());
                    self.leave_answers(was.1);
                    self.late.moved |= was.1 != self.view.selected;
                    if was != (self.view.top, self.view.selected) {
                        // A press made on what was there before opens nothing that came under the pointer since.
                        self.swallow_release |= self.last_press.take().is_some();
                        out.push(Effect::Redraw);
                    }
                }
            }
            Event::RowMenu(n) => {
                // Another row than the one on the screen, or nobody knows which is there.
                let unknown = self.late.dropped.is_some_and(|f| f.0.is_none());
                if !unknown && !self.late.late.iter().find(|l| l.frame.0.is_none()).is_some_and(|l| self.differs_at(n, l)) {
                    self.row_menu(n, &mut out);
                }
            }
            Event::RowMenuMade { n, made } => {
                let made = Some(made);
                let n = match n {
                    Some(n) => Some(n).filter(|n| !self.moved_since(*n, made)),
                    None => self.selected_at(made),
                };
                if let Some(n) = n {
                    self.row_menu(n, &mut out);
                }
            }
            Event::PluginMenu(key) => {
                if self.visible && self.is_plugin(&key) {
                    let items = vec![self.pin_item(&key)];
                    self.menu = Some(OpenMenu { key: key.clone(), items: items.clone(), query: None });
                    out.push(Effect::Redraw);
                    out.push(Effect::ShowMenu { key, items });
                }
            }
            Event::EndPluginAsked { what, over_panel } => {
                if self.visible && self.is_plugin(&what.key) && self.ask(Asked::EndPlugin(what), &mut out) {
                    self.asking.iter_mut().for_each(|a| a.over_panel = over_panel);
                }
            }
            Event::PluginPinToggled(key) => {
                if self.visible && self.is_plugin(&key) {
                    let on = !self.user.pinned.contains(&key);
                    self.pin_by_hand(key, on, &mut out);
                }
            }
            Event::PluginOpened(key) => {
                // One that was switched off or removed since opened all the same: it is first once it is back.
                self.user.note_recent(&key);
                out.push(Effect::SaveUserData);
                self.refresh(&mut out);
            }
            Event::MenuChosen { key, item } => {
                if self.visible {
                    self.menu_chosen(now_ms, key, item, &mut out);
                }
            }
            Event::PinToggled => {
                if let Some(key) = self.view.selected.filter(|_| self.visible).and_then(|n| self.pin_key(n)) {
                    let on = !self.user.pinned.contains(&key);
                    self.pin_by_hand(key, on, &mut out);
                }
            }
            Event::PinShifted { back } => {
                if let Some(s) = self.view.selected.filter(|s| self.visible && *s < self.view.pins.len()) {
                    let to = if back { s.checked_sub(1) } else { Some(s + 1) };
                    if let Some(to) = to {
                        self.move_pin(s, to, &mut out);
                    }
                }
            }
            Event::PinDragged { key, to, stamp } => {
                let places = self.view.pinned_pick(&key).zip(self.view.pinned_pick(&to));
                if let Some((from, to)) = places.filter(|_| self.visible && stamp == self.pins_stamp) {
                    self.move_pin(from, to, &mut out);
                }
            }
            Event::PinPointed(key) => {
                let on_pins = self.view.selected.is_some_and(|s| s < self.view.pins.len());
                let to = self.view.pinned_pick(&key).filter(|n| self.visible && on_pins && self.view.selected != Some(*n));
                if to.is_some() {
                    self.view.selected = to;
                    out.push(Effect::Redraw);
                }
            }
            Event::WindowMenu => {
                if self.visible {
                    out.push(Effect::ShowWindowMenu(WINDOW_ITEMS.to_vec()));
                }
            }
            Event::WindowMenuChosen(item) => {
                if self.visible {
                    match item {
                        WindowItem::AddFile => out.push(Effect::PickPath { folder: false }),
                        WindowItem::AddFolder => out.push(Effect::PickPath { folder: true }),
                        // 04-preferences' SAFE-404: the confirm step of the named action first, Cancel chosen.
                        WindowItem::ClearHistory => {
                            if self.ask(Asked::Named(Named::ClearUsageHistory), &mut out) {
                                self.asking.iter_mut().for_each(|a| a.from_menu = true);
                            }
                        }
                    }
                }
            }
            Event::Deactivated => {
                if self.visible {
                    self.hide(now_ms, false, &mut out);
                }
            }
            Event::ToolOpened { hand_back } => {
                if self.visible {
                    self.hide(now_ms, hand_back, &mut out);
                }
            }
            Event::DragEnded { moved: false, .. } => {}
            Event::DragEnded { top_left, monitor, moved: true } => {
                let p = dragged(self.width, top_left, monitor, &self.monitors);
                self.user.remembered_position = Some(PointPx { x: p.x, y: p.y });
                self.placement = Some(p);
                self.lay_pins_again();
                out.push(Effect::Move(p));
                out.push(Effect::SaveUserData);
                out.push(Effect::RememberFromNow);
            }
            Event::CatalogReady(snapshot) => {
                self.set.replace_catalog(&self.catalog, &snapshot, &self.user, &self.missing);
                self.catalog = snapshot;
                self.refresh(&mut out);
            }
            Event::UserItemsChecked(list) => {
                for (key, exists) in list {
                    if exists {
                        if self.missing.remove(&key) {
                            self.set.set_user_broken(&self.catalog, &key, false);
                        }
                    } else if !self.missing.contains(&key) {
                        self.set.set_user_broken(&self.catalog, &key, true);
                        self.missing.insert(key);
                    }
                }
                self.refresh(&mut out);
            }
            Event::LaunchFinished { ticket, outcome } => {
                if let Some((path, news)) = self.opening.remove(&ticket).filter(|_| matches!(outcome, LaunchOutcome::Failed | LaunchOutcome::Gone)) {
                    let name = crate::pathkey::file_name(&path.text()).to_string();
                    out.push(Effect::Notify(Notice::FileFailed { name }));
                    if outcome == LaunchOutcome::Gone && news {
                        self.is_gone(Place::File(path.0), &mut out);
                    }
                }
                if let Some(p) = self.pending.remove(&ticket) {
                    // An entry removed since the launch records nothing; neither does one removed and added back
                    // (its pending launch was told so when it was removed).
                    let exists = self.set.get(&p.key).is_some();
                    match outcome {
                        LaunchOutcome::Started if p.learns && exists => {
                            self.user.record_open(p.query.as_deref(), &p.key);
                            out.push(Effect::SaveUserData);
                            self.refresh(&mut out);
                        }
                        LaunchOutcome::Started | LaunchOutcome::Cancelled => {}
                        LaunchOutcome::Failed | LaunchOutcome::Gone => {
                            let name = self.set.get(&p.key).map_or_else(|| p.key.as_str().to_string(), |i| i.entry.name.display.to_string());
                            out.push(Effect::Notify(Notice::LaunchFailed { name }));
                        }
                    }
                }
            }
            Event::ActionFinished { ticket, outcome } => {
                // A named action that ran becomes recent and is learned; a content action is not (03's REQ-305). A
                // failure records nothing (03's REQ-307), and neither does a cancelled tool.
                if let Some(r) = self.running.remove(&ticket) {
                    match (r.ran, outcome) {
                        (Ran::Extension(key), ActionOutcome::Done) if self.extension(&key).is_some() => {
                            self.user.record_open(r.query.as_deref(), &key);
                            out.push(Effect::SaveUserData);
                            self.refresh(&mut out);
                        }
                        (Ran::Extension(_), _) => {}
                        (Ran::Shot { place, item }, ActionOutcome::Failed(failure)) => self.shot_failed(place, item, failure, &mut out),
                        (Ran::Shot { .. }, _) => {}
                        (Ran::Action(Action::Named(n)), ActionOutcome::Done) => {
                            self.user.record_open(r.query.as_deref(), &EntryKey::for_named(n));
                            out.push(Effect::SaveUserData);
                            self.refresh(&mut out);
                        }
                        (Ran::Action(Action::Named(n)), ActionOutcome::Picked(c)) => {
                            self.user.record_open(r.query.as_deref(), &EntryKey::for_named(n));
                            out.push(Effect::SaveUserData);
                            self.refresh(&mut out);
                            out.push(Effect::Notify(Notice::ColorCopied(c)));
                        }
                        (Ran::Attached { kind: ContentKind::SaveAsNote, .. }, ActionOutcome::Done) => {
                            out.push(Effect::Notify(Notice::NoteSaved));
                        }
                        (Ran::Action(Action::Content(_)) | Ran::Attached { .. }, ActionOutcome::Done | ActionOutcome::Picked(_)) => {}
                        // Ended by the user, or refused by the summon gate: nothing done and nothing to say.
                        (_, ActionOutcome::Cancelled) => {}
                        (Ran::Action(action), ActionOutcome::Failed(failure)) => {
                            out.push(Effect::Notify(Notice::ActionFailed { action, failure }));
                        }
                        (Ran::Attached { kind, engine }, ActionOutcome::Failed(failure)) => {
                            out.push(Effect::Notify(Notice::AttachedFailed { kind, engine, failure }));
                        }
                    }
                }
            }
            Event::ActionSettingsChanged(actions) => {
                // 设置 stays on (04-preferences' SAFE-401).
                self.actions = actions.with_settings_on();
                // A step for an action switched off goes with it (spec 2.8).
                if self.asking.as_ref().is_some_and(|a| matches!(a.shown.action, Asked::Named(n) if !self.actions.enabled(n))) {
                    self.close_step(&mut out);
                }
                self.refresh(&mut out);
            }
            Event::DisabledEntries(keys) => {
                if keys != self.disabled {
                    self.disabled = keys;
                    self.refresh(&mut out);
                }
            }
            Event::PinLookChanged(look) => {
                if std::mem::replace(&mut self.pin_look, look) != look {
                    self.refresh(&mut out);
                }
            }
            Event::WidthChanged(width) => {
                let before = std::mem::replace(&mut self.width, width);
                if before != width {
                    self.widened(before, &mut out);
                }
            }
            Event::SettingsChanged(settings) => {
                if settings.hotkey != self.settings.hotkey {
                    out.push(Effect::RegisterHotkey(settings.hotkey));
                }
                // Where the next summon goes is nothing that shows: a drag, which changes it, leaves the selection. What stands
                // beside the lines is nothing in them.
                let (summon_position, preview_files, preview_info) = (self.settings.summon_position, self.settings.preview_files, self.settings.preview_info);
                let shows = Settings { summon_position, preview_files, preview_info, ..settings.clone() } != self.settings;
                let read = (self.settings.shots.read, settings.shots.read);
                if read.0 != read.1 {
                    self.shots.asked = None;
                }
                if read.0 == ReadPictures::On && read.1 != ReadPictures::On {
                    // Perhaps nothing is to be found now, and then no answer says so.
                    self.shots.found = None;
                    self.shots.counts_from = self.shots.last + 1;
                }
                let before = (self.visible && read.0 != read.1).then(|| self.view.clone());
                self.settings = settings;
                out.push(Effect::SaveSettings);
                if shows {
                    self.refresh(&mut out);
                }
                if let Some(before) = before {
                    // A second Enter on the question of REQ-1518 is not for what stands there after it.
                    self.late.moved = false;
                    self.keep_seen(before);
                }
            }
            Event::MonitorsChanged(monitors) => {
                if !monitors.is_empty() {
                    let moved = match (self.visible, self.placement) {
                        (true, Some(p)) => Some(self.placed_again(p, &monitors)),
                        _ => None,
                    };
                    self.monitors = monitors;
                    if let Some(p) = moved {
                        if let Some(r) = p.new_remembered {
                            self.user.remembered_position = Some(r);
                            out.push(Effect::SaveUserData);
                        }
                        self.placement = Some(p);
                        self.lay_pins_again();
                        out.push(Effect::Move(p));
                        if let Some(n) = self.asking.as_ref().map(|a| a.shown.action.clone()).filter(|_| !confirm::fits(&p)) {
                            self.close_step(&mut out);
                            out.push(Effect::Notify(Notice::NoRoomToConfirm(n)));
                        }
                    }
                }
            }
            Event::Command(c) => self.command(c, &mut out),
            Event::CommandHotkey { key, hotkey, at } => self.command_hotkey(now_ms, key, hotkey, at, &mut out),
        }
        out
    }

    /// 04-preferences' REQ-418: what Enter on the command would do, with the window shown or hidden. A target that is
    /// gone or disabled runs nothing and says so (REQ-419). A hidden window is never hidden again, so 01's input
    /// retention keeps its clock.
    fn command_hotkey(&mut self, now: u64, key: EntryKey, hotkey: Hotkey, at: PlaceInput, out: &mut Vec<Effect>) {
        let why = self.target_state(&key);
        if why != TargetState::Ready {
            let name = self.target_label(&key).map_or_else(|| key_name(&key), |(n, _)| n);
            out.push(Effect::Notify(Notice::CommandTarget { hotkey, name, why }));
            return;
        }
        match self.resolve(&key) {
            Some(Target::Entry(entry)) => self.launch(now, entry, None, OpenHow::Open, out),
            Some(Target::Named) => {
                let Some(n) = key.named() else { return };
                // D8: the step shows on the pointer's monitor, whatever the summon position says.
                let here = || place(self.width, SummonPosition::PointerMonitor, at, None, &self.monitors);
                if n.row().confirm {
                    // D8 has no exception: confirm-only and on the pointer's monitor, the window hidden or shown.
                    let Some(p) = Some(here()).filter(confirm::fits) else {
                        out.push(Effect::Notify(Notice::NoRoomToConfirm(Asked::Named(n))));
                        return;
                    };
                    let was_shown = if self.visible { self.placement } else { None };
                    // The attachment leaves the scene with the query; a hidden window has none (03's REQ-330).
                    let attached = if self.visible { self.attached.take() } else { None };
                    self.confirm_only = Some(ConfirmOnly { hidden_at: self.hidden_at, was_shown, attached, monitors: self.monitors.clone() });
                    self.placement = Some(p);
                    if self.visible {
                        // First the box shows empty, with no chip, then the window moves; the session's text, the query,
                        // stays.
                        out.push(Effect::SetText(String::new()));
                        out.push(Effect::Move(p));
                    } else {
                        self.visible = true;
                        out.push(Effect::Show { placement: p, text: String::new() });
                    }
                    // There is room: `p` was asked above.
                    self.ask(Asked::Named(n), out);
                } else {
                    // A tool opened while hidden takes its place from the press, as a summon there would.
                    if !self.visible && matches!(route(n), Some(Route::Tool(_))) {
                        self.placement = Some(here());
                    }
                    self.run_named(now, n, None, out);
                }
            }
            None => {}
        }
    }

    /// A summon over a confirm-only showing: the step goes, and the session is hidden as it was before it, with no
    /// hide of its own, so the summon that follows shows the retained query by its rule.
    fn leave_confirm_only(&mut self) {
        self.end_step();
        if let Some(c) = self.confirm_only.take() {
            self.hidden_at = c.hidden_at;
            self.visible = false;
        }
    }

    /// The end of a confirm-only showing over a shown window, cancelled: the window shows the query, the attachment and
    /// the place it had, and the hide time is as it was (D8). The saved placement is kept exactly unless the monitors
    /// changed during the step; then it is checked again by the rule a visible window follows after such a change
    /// ([`Session::placed_again`]). The results are built again for the attachment brought back, since a refresh during
    /// the step built them without it; the selection is kept when its row is still there.
    fn back_to_shown(&mut self, p: Placement, out: &mut Vec<Effect>) {
        let mut p = p;
        if let Some(c) = self.confirm_only.take() {
            self.hidden_at = c.hidden_at;
            self.attached = c.attached;
            if c.monitors != self.monitors {
                p = Placement { new_remembered: None, ..self.placed_again(p, &self.monitors) };
            }
        }
        self.placement = Some(p);
        let kept = self.view.selected.and_then(|n| self.pick_id(n));
        self.rebuild_view();
        if let Some(n) = kept.and_then(|id| self.find_pick(&id)) {
            self.view.selected = Some(n);
        }
        self.view.reveal(self.visible_lines());
        out.push(Effect::Move(p));
        out.push(Effect::SetText(self.text.clone()));
        out.push(Effect::Redraw);
    }

    /// A visible window after the monitors changed: kept on the monitor that holds most of it, sized for it
    /// and moved inside its work area; placed afresh when no monitor holds any of it.
    fn placed_again(&self, p: Placement, monitors: &[MonitorInfo]) -> Placement {
        let rect = p.max_rect();
        let best = monitors.iter().enumerate().map(|(i, m)| (m.bounds.overlap(&rect), Reverse(i))).max();
        match best {
            Some((area, Reverse(i))) if area > 0 => dragged(self.width, PointPx { x: p.x, y: p.y }, i, monitors),
            _ => {
                let primary = primary_index(monitors);
                let at = PlaceInput { pointer_monitor: primary, foreground_monitor: primary };
                place(self.width, self.settings.summon_position, at, self.user.remembered_position, monitors)
            }
        }
    }

    /// The window is as wide as [`Self::width`] from now on, `before` until now: a shown one at once, and in the middle of its
    /// screen across, also where the person put it somewhere else; how high it is stays.
    fn widened(&mut self, before: LauncherWidth, out: &mut Vec<Effect>) {
        if let Some(at) = self.user.remembered_position {
            let now = remembered_for(before, self.width, at, &self.monitors);
            if now != at {
                self.user.remembered_position = Some(now);
                out.push(Effect::SaveUserData);
            }
        }
        let width = self.width;
        let resized = |p: Placement, monitors: &[MonitorInfo]| {
            if p.centred {
                place(width, SummonPosition::PointerMonitor, PlaceInput { pointer_monitor: p.monitor, foreground_monitor: p.monitor }, None, monitors)
            } else {
                centred_across(width, PointPx { x: p.x, y: p.y }, p.monitor, monitors)
            }
        };
        // What a cancelled step goes back to.
        if let Some(c) = self.confirm_only.as_mut() {
            c.was_shown = c.was_shown.map(|p| resized(p, &c.monitors));
        }
        if let Some(p) = self.placement.filter(|_| self.visible) {
            let p = resized(p, &self.monitors);
            self.placement = Some(p);
            self.lay_pins_again();
            out.push(Effect::Move(p));
            out.push(Effect::Redraw);
        }
    }

    fn summon(&mut self, now: u64, at: PlaceInput, offered: Option<Copied>, out: &mut Vec<Effect>) {
        // A confirm step does not survive a summon (03's SAFE-301).
        self.end_step();
        // Nor do the front rows of the showing before: the window reports this summon's front window.
        if self.front.window.is_some() {
            self.set_front(None);
            self.rebuild_view();
        }
        if self.visible {
            if let Some(placement) = self.placement {
                out.push(Effect::Show { placement, text: self.text.clone() });
                return;
            }
        }
        let placement = place(self.width, self.settings.summon_position, at, self.user.remembered_position, &self.monitors);
        // REQ-08: hidden for longer than the retention time clears the text; up to it keeps it.
        let keep = match self.settings.input_retention {
            InputRetention::Immediately => false,
            InputRetention::Never => true,
            InputRetention::After { seconds } => {
                self.hidden_at.is_none_or(|h| now.saturating_sub(h) <= u64::from(seconds) * 1000)
            }
        };
        if !keep {
            self.text.clear();
        }
        if let Some(p) = placement.new_remembered {
            self.user.remembered_position = Some(p);
            out.push(Effect::SaveUserData);
        }
        self.placement = Some(placement);
        self.visible = true;
        // 03's REQ-325: a copy no older than the limit, inclusive.
        let limit = self.actions.bring_in.limit().filter(|_| self.attaches);
        self.attached = offered.filter(|c| limit.is_some_and(|l| u128::from(c.age_ms) <= l.as_millis())).map(|c| c.content);
        self.rebuild_view();
        out.push(Effect::Show { placement, text: self.text.clone() });
    }

    fn hide(&mut self, now: u64, restore_previous: bool, out: &mut Vec<Effect>) {
        self.finish_hide(now);
        out.push(Effect::Hide { restore_previous });
    }

    fn finish_hide(&mut self, now: u64) {
        self.visible = false;
        self.menu = None;
        // Hiding cancels the confirm step (03's REQ-311, SAFE-301).
        self.end_step();
        // A confirm-only showing leaves the hide time as it found it (D8).
        self.hidden_at = match self.confirm_only.take() {
            Some(c) => c.hidden_at,
            None => Some(now),
        };
        // 03's REQ-330: what was attached goes with the hide, whatever 01's input retention keeps, and so do the
        // actions built from it.
        let had_front = self.front.window.is_some();
        self.set_front(None);
        // Nothing of the notes stays in the hidden window, and the next showing finds them as they are then.
        self.notes = None;
        self.forget_found();
        let had_found = !self.view.notes.is_empty() || self.view.has_late();
        if self.attached.take().is_some() || had_front || had_found {
            self.rebuild_view();
        }
    }

    fn key(&mut self, now: u64, key: Key, out: &mut Vec<Effect>) {
        self.key_made(now, key, None, out);
    }

    /// A key made at `made` on the message clock, `None` when its time is unknown.
    fn key_made(&mut self, now: u64, key: Key, made: Option<u32>, out: &mut Vec<Effect>) {
        let choice = !matches!(key, Key::Escape | Key::Backspace);
        if choice && self.late.dropped.is_some_and(|f| f.is_after(made)) {
            return;
        }
        match key {
            Key::Down | Key::Up | Key::Left | Key::Right => {
                self.move_selection(key, made);
                if self.view.selected.is_some() {
                    self.view.reveal(self.visible_lines());
                    out.push(Effect::Redraw);
                }
            }
            Key::Enter => {
                // Files and what is of 15 that came since did not show yet: what was selected before them is meant.
                let target = match self.frame_after(made).map(|i| &self.late.late[i].view) {
                    None => self.view.selected,
                    Some(seen) => match seen.selected.and_then(|n| self.pick_id_in(seen, n)) {
                        // It may not be among those that show now.
                        Some(PickId::File(path)) => return self.use_file(now, path, FileUse::Open, out),
                        Some(PickId::Shot(place)) => return self.open_shot(now, place, out),
                        id => id.and_then(|id| self.find_pick(&id)),
                    },
                };
                if let Some(s) = target.filter(|&s| self.may_open(s, made)) {
                    self.open(now, s, out);
                }
            }
            Key::Escape => {
                // REQ-04.
                if self.text.is_empty() {
                    self.hide(now, true, out);
                } else {
                    self.text.clear();
                    self.forget_found();
                    out.push(Effect::SetText(String::new()));
                    self.refresh(out);
                }
            }
            // 03's REQ-330: on an empty box it removes what is attached.
            Key::Backspace => {
                if self.text.is_empty() && self.attached.take().is_some() {
                    self.front_rows_moved();
                    self.refresh(out);
                }
            }
        }
    }

    /// The query an open from a row of this section is learned for: none from the pinned and recent areas.
    fn row_query(&self, section: Section) -> Option<Box<str>> {
        match section {
            Section::Results => Query::parse(&self.text).map(|q| q.key),
            Section::Sum | Section::Pinned | Section::Recent | Section::Recognized | Section::Notes | Section::Files => None,
            Section::Shots | Section::Films | Section::OtherPictures => None,
            Section::WebSearch | Section::SaveNote | Section::Front => None,
        }
    }

    /// Hides and runs this extension; the ticket its outcome comes back with.
    fn run_extension(&mut self, now: u64, key: EntryKey, out: &mut Vec<Effect>) -> u64 {
        let ticket = self.next_ticket;
        self.next_ticket += 1;
        self.finish_hide(now);
        out.push(Effect::HideForExtension);
        out.push(Effect::RunExtension { ticket, key });
        ticket
    }

    /// Opens pick `n`: an entry launches, an action runs.
    fn open(&mut self, now: u64, n: usize, out: &mut Vec<Effect>) {
        match self.view.pick(n) {
            Some(Pick::Note(row)) => out.push(Effect::OpenNote { note: row.note, text: self.text.clone() }),
            Some(Pick::File(row)) => {
                let path = row.path.clone();
                self.use_file(now, path, FileUse::Open, out);
            }
            Some(Pick::MoreFiles) => {
                // The selection stays at this place, on the first of the files that come.
                self.view.selected = Some(n);
                self.late.moved = true;
                if !std::mem::replace(&mut self.files.all, true) {
                    self.files.counts_from = self.files.last + 1;
                }
            }
            Some(Pick::Shot(hit)) => {
                let place = hit.place.clone();
                self.open_shot(now, place, out);
            }
            Some(Pick::MoreShots(part)) => {
                self.view.selected = Some(n);
                self.late.moved = true;
                let asked = self.shots.all.contains(&true);
                self.shots.all[part as usize] = true;
                if asked {
                    // The answer for all of them has both parts.
                    self.show_late(LateKind::Shots, out);
                } else {
                    self.shots.counts_from = self.shots.last + 1;
                }
            }
            Some(Pick::ReadAnswer(on)) => out.push(Effect::ReadPictures { on }),
            Some(Pick::Extension(row)) if self.is_plugin(&row.extension.key) => {
                out.push(Effect::OpenPlugin(row.extension.key.clone()));
            }
            Some(Pick::Extension(row)) => {
                let key = row.extension.key.clone();
                let query = self.row_query(row.section);
                let ticket = self.run_extension(now, key.clone(), out);
                self.running.insert(ticket, Running { ran: Ran::Extension(key), query });
            }
            Some(Pick::Entry(row)) => {
                if self.disabled.contains(&row.entry.key) {
                    return;
                }
                let (entry, query) = (row.entry.clone(), self.row_query(row.section));
                self.launch(now, entry, query, OpenHow::Open, out);
            }
            Some(Pick::Action(a)) => {
                let (action, query) = (a.action.clone(), self.row_query(a.section));
                match action {
                    // From every place a row can be run, pinned and recent included (03's REQ-305, SAFE-301).
                    // Only a window with room for the whole step asks; otherwise nothing runs (the operator's decision).
                    Action::Named(n) if n.row().confirm => {
                        if self.ask(Asked::Named(n), out) {
                            self.asking.iter_mut().for_each(|a| a.query = query.clone());
                        }
                    }
                    Action::Named(n) => self.run_named(now, n, query, out),
                    // With something attached, every content action shown was built from it (03's REQ-309). The text of a note
                    // is not kept either (11's SAFE-1105).
                    Action::Content(ref c) if self.attached.is_some() || matches!(c, ContentAction::SaveAsNote(_)) => {
                        let engine = match c {
                            ContentAction::WebSearch(s) => Some(s.shown_engine().into()),
                            _ => None,
                        };
                        let ran = Ran::Attached { kind: c.kind(), engine };
                        self.run_as(now, ran, action, None, out);
                    }
                    Action::Content(_) => self.run(now, action, None, out),
                }
            }
            None => {}
        }
    }

    /// Hidden first, as for a launch, so a window the action opens keeps the foreground (03's REQ-306).
    fn run(&mut self, now: u64, action: Action, query: Option<Box<str>>, out: &mut Vec<Effect>) {
        self.run_as(now, Ran::Action(action.clone()), action, query, out);
    }

    /// Runs `action`, keeping `ran` until it finishes.
    fn run_as(&mut self, now: u64, ran: Ran, action: Action, query: Option<Box<str>>, out: &mut Vec<Effect>) {
        let ticket = self.next_ticket;
        self.next_ticket += 1;
        self.running.insert(ticket, Running { ran, query });
        if self.visible {
            self.hide(now, !action.opens_window(), out);
        }
        out.push(Effect::Run { ticket, action });
    }

    fn run_named(&mut self, now: u64, n: Named, query: Option<Box<str>>, out: &mut Vec<Effect>) {
        match route(n) {
            Some(Route::System) => self.run(now, Action::Named(n), query, out),
            // 03's REQ-315: REQ-58's effect, pins kept; nothing is recorded into the history just cleared.
            Some(Route::ClearUsageHistory) => {
                if self.visible {
                    self.hide(now, true, out);
                }
                self.user.clear_history();
                out.push(Effect::SaveUserData);
            }
            // The launcher stays until the tool's window has the foreground, so the foreground is never handed to a
            // window outside this program in between.
            Some(Route::Tool(tool)) => {
                let ticket = self.next_ticket;
                self.next_ticket += 1;
                self.running.insert(ticket, Running { ran: Ran::Action(Action::Named(n)), query });
                out.push(Effect::Tool { ticket, tool });
            }
            // 04-preferences' REQ-407: the focus goes back (REQ-306), the user data is saved, the program ends. Nothing
            // is recorded: a quit in the recents would quit again on Enter at the next start.
            Some(Route::Quit) => {
                if self.visible {
                    self.hide(now, true, out);
                }
                out.push(Effect::SaveUserData);
                out.push(Effect::Quit);
            }
            None => {}
        }
    }

    /// Opens the confirm step of `action` with Cancel chosen, where the window has room for the whole of it; whether it did. Where
    /// it has none nothing runs either, and the person is told (the operator's decision).
    fn ask(&mut self, action: Asked, out: &mut Vec<Effect>) -> bool {
        if !self.placement.is_some_and(|p| confirm::fits(&p)) {
            out.push(Effect::Notify(Notice::NoRoomToConfirm(action)));
            return false;
        }
        self.steps += 1;
        let shown = Confirm { action, choice: Choice::Cancel };
        self.asking = Some(Asking { shown, step: self.steps, shown_at: None, armed: None, held: false, query: None, from_menu: false, over_panel: false });
        out.push(Effect::Redraw);
        true
    }

    /// An event the confirm step acts on (03's REQ-311). Only input made strictly after the step was on the screen
    /// moves the choice or chooses: a fresh Enter on the proceed choice, or a plain press and release on it whose
    /// press was made at least the double-click time after the step showed. Times compare on the message clock,
    /// wrapping; a time equal to the shown moment cannot be ordered against it, and a zero time is unknown, so
    /// neither counts. Escape cancels whatever its time: cancelling needs no proof.
    fn in_step(&mut self, now: u64, event: Event, out: &mut Vec<Effect>) {
        let Some(ask) = self.asking.as_mut() else { return };
        // How long after the shown moment `made` was, when it surely was after it.
        let after_shown = |made: u32| ask.shown_at.filter(|_| made != 0).map(|at| made.wrapping_sub(at) as i32).filter(|d| *d > 0);
        match event {
            // 01's REQ-04 unchanged (03's 1.3 ④): the text is cleared, or the window hides.
            Event::Key { key: Key::Escape, composing: false } | Event::KeyMade { key: Key::Escape, composing: false, .. } => {
                // A confirm-only showing hides with its step (D8); the retained query is not cleared, nor is that under a panel.
                let only = self.confirm_only.is_some() || ask.over_panel;
                self.close_step(out);
                if !only {
                    self.key(now, Key::Escape, out);
                }
            }
            Event::StepShown { step, at } => {
                if step == ask.step && ask.shown_at.is_none() {
                    ask.shown_at = Some(at);
                }
            }
            Event::KeyMade { key, composing: false, held: false, made } if after_shown(made).is_some() => {
                match (key, ask.shown.choice) {
                    (Key::Up | Key::Down, c) => {
                        ask.shown.choice = if c == Choice::Cancel { Choice::Proceed } else { Choice::Cancel };
                        out.push(Effect::Redraw);
                    }
                    (Key::Enter, Choice::Cancel) => self.close_step(out),
                    (Key::Enter, Choice::Proceed) => self.proceed(now, out),
                    // Escape is handled above; Backspace closes the step before it gets here.
                    (Key::Escape | Key::Backspace | Key::Left | Key::Right, _) => {}
                }
            }
            Event::Pressed { spot, double, double_click_ms, made } => {
                ask.held = true;
                let early = after_shown(made).is_none_or(|d| (d as u32) < double_click_ms);
                match spot {
                    Spot::Choice(c) if !double && !early => {
                        ask.armed = Some(c);
                        self.swallow_release = false;
                    }
                    _ => {
                        self.close_step(out);
                        self.swallow_release = true;
                    }
                }
            }
            Event::Released { spot } => {
                ask.held = false;
                match ask.armed.take() {
                    None => {}
                    Some(Choice::Proceed) if spot == Spot::Choice(Choice::Proceed) => self.proceed(now, out),
                    Some(_) => self.close_step(out),
                }
            }
            // A key not made after the step showed, a key of unknown time, a composing key or a held key: nothing.
            _ => {}
        }
    }

    /// Closes the step on the screen. A confirm-only showing hides with it, the focus going back, or shows the window as
    /// it was when it opened over a shown one (D8).
    fn close_step(&mut self, out: &mut Vec<Effect>) {
        if let Some(ask) = self.end_step() {
            match self.confirm_only.as_ref().map(|c| c.was_shown) {
                Some(Some(p)) => self.back_to_shown(p, out),
                Some(None) => self.hide(0, true, out),
                None => self.back_from(&ask, out),
            }
        }
    }

    /// What was under `ask` shows again. A panel may have closed under it, and the box then has the session's text again.
    fn back_from(&self, ask: &Asking, out: &mut Vec<Effect>) {
        if ask.over_panel {
            out.push(Effect::SetText(self.text.clone()));
        }
        out.push(Effect::Redraw);
    }

    /// Ends the step, the one way every path ends it: cancelled, hidden, summoned again, out of room, or chosen. A
    /// button that went down during it and is still down takes its release with it.
    fn end_step(&mut self) -> Option<Asking> {
        let ask = self.asking.take()?;
        if ask.held {
            self.swallow_release = true;
        }
        Some(ask)
    }

    fn proceed(&mut self, now: u64, out: &mut Vec<Effect>) {
        match self.end_step() {
            Some(ask) if ask.from_menu => {
                out.push(Effect::Redraw);
                self.command(Command::ClearHistory, out);
            }
            Some(ask) => match &ask.shown.action {
                Asked::Named(n) => self.run_named(now, *n, ask.query, out),
                Asked::EndPlugin(what) => {
                    self.back_from(&ask, out);
                    out.push(Effect::EndPlugin(what.clone()));
                }
            },
            None => {}
        }
    }

    /// What a key names now: an entry, or a named action this build runs. Neither when it names nothing.
    fn resolve(&self, key: &EntryKey) -> Option<Target> {
        match key.named() {
            Some(n) => route(n).map(|_| Target::Named),
            None => self.set.get(key).map(|i| Target::Entry(i.entry.clone())),
        }
    }

    /// Builds the launch request before anything changes.
    fn launch(&mut self, now: u64, entry: Arc<Entry>, query: Option<Box<str>>, how: OpenHow, out: &mut Vec<Effect>) {
        let built = match how {
            OpenHow::Open => Some((LaunchRequest::Open(entry.launch_target().clone()), true)),
            OpenHow::RunAsAdmin => Some((LaunchRequest::RunAsAdmin(entry.launch_target().clone()), true)),
            OpenHow::OpenLocation => entry.location.as_ref().map(|path| (LaunchRequest::OpenLocation { path: path.clone() }, false)),
        };
        let Some((request, learns)) = built else { return };
        let ticket = self.next_ticket;
        self.next_ticket += 1;
        self.pending.insert(ticket, Pending { key: entry.key.clone(), query, learns });
        // Hide first, then launch, so the launched window keeps the foreground (REQ-72, REQ-77). A command hotkey's
        // launch while hidden does not hide again (04-preferences' REQ-418).
        if self.visible {
            self.hide(now, false, out);
        }
        out.push(Effect::Launch { ticket, request });
    }

    fn pin_item(&self, key: &EntryKey) -> MenuItem {
        if self.user.pinned.contains(key) { MenuItem::Unpin } else { MenuItem::Pin }
    }

    fn menu_items(&self, r: &Row) -> Vec<MenuItem> {
        let e = &r.entry;
        let mut items = Vec::new();
        // An entry whose target is a protocol address has no location, so its menu has no "open location"
        // (the code owner's answer of 2026-12-04); the rest of its menu is as for any entry.
        if e.location.is_some() {
            items.push(MenuItem::OpenLocation);
        }
        if e.target_class == TargetClass::Exe {
            items.push(MenuItem::RunAsAdmin);
        }
        items.push(self.pin_item(&e.key));
        items.push(MenuItem::AddAlias);
        items.extend(self.user.aliases.get(&e.key).into_iter().flatten().map(|a| MenuItem::RemoveAlias(a.clone())));
        if r.section == Section::Recent {
            items.push(MenuItem::RemoveFromRecents);
        }
        if !e.is_system() {
            items.push(MenuItem::RemoveUserItem);
        }
        items
    }

    /// A choice is acted on only when it was offered for this entry in the menu last shown and the entry is
    /// still there.
    fn menu_chosen(&mut self, now: u64, key: EntryKey, item: MenuItem, out: &mut Vec<Effect>) {
        let Some(menu) = self.menu.clone() else { return };
        if menu.key != key || !menu.items.contains(&item) {
            return;
        }
        let target = if self.extension(&key).is_some() { Some(Target::Named) } else { self.resolve(&key) };
        let entry = match target {
            Some(Target::Entry(entry)) => entry,
            Some(Target::Named) => {
                match item {
                    MenuItem::Pin => self.pin_by_hand(key, true, out),
                    MenuItem::Unpin => self.pin_by_hand(key, false, out),
                    MenuItem::RemoveFromRecents => self.command(Command::RemoveRecent(key), out),
                    _ => {}
                }
                self.menu = None;
                return;
            }
            None => {
                self.menu = None;
                return;
            }
        };
        // A menu shown before its entry was disabled launches nothing (04-preferences' REQ-425).
        if self.disabled.contains(&key) && matches!(item, MenuItem::OpenLocation | MenuItem::RunAsAdmin) {
            self.menu = None;
            return;
        }
        match item {
            MenuItem::OpenLocation => self.launch(now, entry, None, OpenHow::OpenLocation, out),
            MenuItem::RunAsAdmin => self.launch(now, entry, menu.query, OpenHow::RunAsAdmin, out),
            MenuItem::Pin => self.pin_by_hand(key, true, out),
            MenuItem::Unpin => self.pin_by_hand(key, false, out),
            MenuItem::RemoveFromRecents => self.command(Command::RemoveRecent(key), out),
            MenuItem::RemoveUserItem => self.command(Command::RemoveUserItem(key), out),
            MenuItem::AddAlias => out.push(Effect::AskAlias { key, name: entry.name.display.to_string() }),
            MenuItem::RemoveAlias(alias) => self.command(Command::RemoveAlias { key, alias }, out),
        }
        self.menu = None;
    }

    /// The pick that `id` is now.
    fn find_pick(&self, id: &PickId) -> Option<usize> {
        self.find_pick_in(&self.view, id)
    }

    fn find_pick_in(&self, view: &View, id: &PickId) -> Option<usize> {
        // Compare as in pick_id, borrowing each candidate as we walk the picks in display order.
        view.picks().position(|(_, pick)| match (id, pick) {
            (PickId::Entry(key, section), Pick::Entry(r)) => r.section == *section && r.entry.key == *key,
            (PickId::Entry(key, section), Pick::Extension(r)) => r.section == *section && r.extension.key == *key,
            (PickId::Action(action, section), Pick::Action(a)) => a.section == *section && self.front_row(a).is_none() && a.action == *action,
            (PickId::Front(b, section), Pick::Action(a)) => a.section == *section && self.front_row(a) == Some(*b),
            (PickId::Note(note), Pick::Note(n)) => n.note == *note,
            (PickId::File(path), Pick::File(f)) => f.path == *path,
            (PickId::MoreFiles, Pick::MoreFiles) => true,
            (PickId::Shot(place), Pick::Shot(h)) => h.place == *place,
            (PickId::MoreShots(a), Pick::MoreShots(b)) => *a == b,
            (PickId::ReadAnswer(a), Pick::ReadAnswer(b)) => *a == b,
            _ => false,
        })
    }

    fn pin_key(&self, n: usize) -> Option<EntryKey> {
        self.view.pick(n)?.pin_key()
    }

    /// The person pins or unpins `key` in the window: the selection stays on it where it still shows, and a pin that
    /// the pinned area has no room for is told, since nothing else would say what became of it.
    fn pin_by_hand(&mut self, key: EntryKey, on: bool, out: &mut Vec<Effect>) {
        let was = self.view.selected;
        self.command(if on { Command::Pin(key.clone()) } else { Command::Unpin(key.clone()) }, out);
        self.select_key(&key, was);
        if !on || !self.user.pinned.contains(&key) {
            return;
        }
        let limit = self.settings.pinned_limit;
        let (shown, _) = areas(&self.set, &self.user, &self.settings, &self.actions, &self.disabled, |k| self.extension(k).cloned());
        if shown.len() >= limit as usize && !shown.iter().any(|z| z.key() == key) {
            let name = self.extension(&key).map(|e| e.display.to_string()).or_else(|| self.target_label(&key).map(|(name, _)| name));
            out.push(Effect::Notify(Notice::PinnedPastLimit { name: name.unwrap_or_else(|| key_name(&key)), limit }));
        }
    }

    /// Moves pinned pick `from` to the place of pinned pick `to`; both count what shows, and what is pinned and does
    /// not show keeps its place among the rest.
    fn move_pin(&mut self, from: usize, to: usize, out: &mut Vec<Effect>) {
        let shown = self.view.pins.len();
        if from == to || from >= shown || to >= shown {
            return;
        }
        let (Some(key), Some(there)) = (self.pin_key(from), self.pin_key(to)) else { return };
        if let Some(to) = self.user.pinned.iter().position(|k| *k == there) {
            self.command(Command::MovePinned { key: key.clone(), to }, out);
            self.select_key(&key, Some(from));
        }
    }

    /// Selects the pick of `key`; when none shows it, what stands now where pick `was` stood.
    fn select_key(&mut self, key: &EntryKey, was: Option<usize>) {
        let n = self.view.pick_count();
        let found = self.view.picks().position(|(_, p)| p.pin_key().as_ref() == Some(key));
        if let Some(s) = found.or(was.filter(|_| n > 0).map(|w| w.min(n - 1))) {
            self.view.selected = Some(s);
            self.view.reveal(self.visible_lines());
        }
    }

    /// How many pinned icons stand on a line of the window.
    fn pins_across(&self) -> usize {
        pins_across(self.width_dip())
    }

    /// How many recent picks stand side by side where they do: two where each has room for its name.
    fn recents_across(&self) -> usize {
        if self.width_dip() < TELLS_FROM { 1 } else { 2 }
    }

    pub fn pin_look(&self) -> PinLook {
        self.pin_look
    }

    fn width_dip(&self) -> u32 {
        self.placement.map_or(self.width.dip(), |p| (p.width.max(0) as u32).saturating_mul(96) / p.dpi.0.max(1))
    }

    /// The window moved to where it may be narrower or lower: the pinned icons take the lines it has now, and the
    /// selected pick is in sight.
    fn lay_pins_again(&mut self) {
        self.view.details = self.view.tell_pins_apart(self.width_dip(), |n| self.named_display(n).to_string());
        self.view.lay_pins(self.pins_across(), self.pin_look == PinLook::Focus);
        self.view.lay_recents(self.recents_across());
        let visible = self.visible_lines();
        self.view.top = self.view.top.min(self.view.lines.len().saturating_sub(visible));
        self.view.reveal(visible);
    }

    /// The in-process commands; a settings module calls the same ones. A command about an entry that is not
    /// there does nothing.
    fn command(&mut self, c: Command, out: &mut Vec<Effect>) {
        // Removing items and replacing command data can also change pins.
        self.saved_pin_hash = None;
        let pin_change = matches!(c, Command::Pin(_) | Command::Unpin(_));
        let mut set_changed = false;
        let exists = |s: &Self, k: &EntryKey| s.set.get(k).is_some();
        match c {
            Command::AddUserItem { path, is_dir } => set_changed = self.user.add_user_item(&path, is_dir),
            Command::AddUserItems(items) => {
                let start = self.user.user_items.len();
                let complete = self.set.indexed_user_items(&self.catalog, &self.user).is_some();
                // The search set already indexes every stored path, even disabled and missing ones.
                // Keep the first spelling and kind within this pick, just as for successive adds.
                let mut added = HashSet::new();
                for item in items {
                    let key = EntryKey::for_user_item(&item.path);
                    if !exists(self, &key) && added.insert(key) {
                        self.user.user_items.push(item);
                    }
                }
                if added.is_empty() {
                    return;
                }
                if complete {
                    self.set.append_user_items(&self.user, start, &self.missing);
                } else {
                    set_changed = true;
                }
            }
            Command::RemoveUserItems(keys) => {
                let indexed = self.set.indexed_user_items(&self.catalog, &self.user);
                let paths = indexed.unwrap_or_default().iter().map(|item| &item.entry.key);
                let removed = self.user.remove_user_items(&keys, paths);
                if removed.is_empty() {
                    return;
                }
                self.missing.retain(|k| !removed.contains(k));
                for p in self.pending.values_mut().filter(|p| removed.contains(&p.key)) {
                    p.learns = false;
                }
                if indexed.is_some() {
                    self.set.remove_user_items(&removed);
                } else {
                    set_changed = true;
                }
            }
            Command::RemoveUserItem(key) => {
                self.user.remove_user_item(&key);
                self.missing.remove(&key);
                // A launch of this entry that has not finished belongs to the entry, not to its path: when it
                // finishes it records nothing, even if the same path has been added back by then.
                for p in self.pending.values_mut().filter(|p| p.key == key) {
                    p.learns = false;
                }
                set_changed = true;
            }
            Command::SetAliases(key, list) => {
                if !exists(self, &key) {
                    return;
                }
                self.user.set_aliases(&key, list);
                self.set.refresh_aliases(&self.user, &key);
            }
            Command::AddAlias { key, alias } => {
                if !exists(self, &key) {
                    return;
                }
                if self.user.add_alias(&key, &alias) {
                    self.set.refresh_aliases(&self.user, &key);
                }
            }
            Command::RemoveAlias { key, alias } => {
                if self.user.remove_alias(&key, &alias) {
                    self.set.refresh_aliases(&self.user, &key);
                }
            }
            Command::RenameAlias { key, old, new } => {
                if self.user.rename_alias(&key, &old, &new).is_ok() {
                    self.set.refresh_aliases(&self.user, &key);
                }
            }
            Command::ReplaceCommandData { user_items, aliases, pinned } => {
                self.user.user_items = user_items;
                self.user.aliases = aliases;
                self.user.pinned = pinned;
                // A path marked missing belongs to an item that may be gone; the next check marks the new ones.
                let keys: HashSet<EntryKey> = self.user.user_items.iter().map(|u| EntryKey::for_user_item(&u.path)).collect();
                self.missing.retain(|k| keys.contains(k));
                set_changed = true;
            }
            Command::ClearHistory => self.user.clear_history(),
            Command::Pin(key) => {
                if self.resolve(&key).is_none() && self.extension(&key).is_none() {
                    return;
                }
                self.user.pin(&key);
                // Whoever pins something knows that it can be done.
                if key.as_str() != PIN_PLACE {
                    self.user.unpin(&EntryKey::new(PIN_PLACE));
                }
            }
            Command::Unpin(key) => self.user.unpin(&key),
            Command::MovePinned { key, to } => self.user.move_pinned(&key, to),
            Command::RemoveRecent(key) => self.user.remove_recent(&key),
        }
        if set_changed {
            self.rebuild_set();
        }
        out.push(Effect::SaveUserData);
        if pin_change && self.can_reuse_query() {
            // The scene reads badges from user.pinned. Reset just as a rebuild would, before
            // pin_by_hand reselects the key and reveals it from the top.
            self.view.reset_selection();
            self.view.named = false; // A resize can set this pin layout flag even without pins.
            out.push(Effect::Redraw);
        } else {
            self.refresh(out);
        }
    }

    fn can_reuse_query(&self) -> bool {
        // Hidden sessions can skip refreshes, and a confirm-only showing can cover such a view.
        // NotesChanged invalidates the answer but leaves the old rows until the next rebuild.
        self.visible && self.confirm_only.is_none() && !self.text.trim().is_empty()
            && (self.notes.is_some() || self.view.notes.is_empty())
    }

    fn rebuild_set(&mut self) {
        self.set = SessionSearch::new(&self.catalog, &self.user, &self.missing);
    }

    fn visible_lines(&self) -> usize {
        let all = self.placement.map_or(MAX_LINES, |p| p.max_lines) as usize + self.more;
        all.saturating_sub(self.reserved.min(all.saturating_sub(1))).max(1)
    }

    fn refresh(&mut self, out: &mut Vec<Effect>) {
        if self.visible {
            self.rebuild_view();
            out.push(Effect::Redraw);
        }
    }

    /// Results for the current text, or the pinned and recent areas when it is empty. The first row is
    /// selected (REQ-67).
    fn rebuild_view(&mut self) {
        self.view = self.build_view();
        self.view.reset_selection();
    }

    fn build_view(&mut self) -> View {
        let loading = !self.catalog.all_scanned();
        let mut view = View::default();
        // What the content rules see of the attachment: pasted items are of a kind not read yet (03's REQ-332).
        let files = match &self.attached {
            Some(Attachment::Files(paths)) => {
                Some(Attached::Files(paths.iter().map(|p| FileRef { path: p.clone(), kind: ItemKind::Unknown }).collect()))
            }
            _ => None,
        };
        let attached = match &self.attached {
            Some(Attachment::Text(a)) => Some(a),
            Some(Attachment::Files(_)) => files.as_ref(),
            None => None,
        };
        let cx = Context { attached, typed: &self.text, window: self.front.window.as_ref() };
        let room = self.placement.map_or(MAX_LINES, |p| p.max_lines) as usize;
        match Query::parse(&self.text) {
            Some(q) => {
                let mut hits = self.set.search(&q, &self.user.history, self.settings.search_local_apps, &mut self.matcher);
                // 04-preferences' REQ-425: a disabled entry is in no result.
                hits.retain(|h| !self.disabled.contains(&h.entry.key));
                // 03's REQ-302, REQ-303: the actions on what is attached, or else on the window in front, join the
                // name search; with something attached nothing searches or recognizes the typed text.
                let (searched, after) = match offer(&cx, &self.actions) {
                    Offer::Query { searched, after } => (searched, after),
                    Offer::Idle(_) | Offer::Attached(_) => (Vec::new(), Vec::new()),
                };
                let (sum, after): (Vec<_>, Vec<_>) = after.into_iter().partition(|c| c.kind() == ContentKind::Calculate);
                // 03's REQ-301 section 1: entries and the named actions switched on, in one order (03's 1.3 ③).
                // No extension stands with a sum (REQ-338).
                let on: Vec<_> = self.named.iter().filter(|i| match i.action {
                    Source::Builtin(n) => self.actions.enabled(n),
                    Source::Extension(_) => sum.is_empty(),
                }).cloned().collect();
                let named = search_named(&q, &on, &self.user.history, &mut self.matcher);
                for c in sum {
                    view.push_sum(c, room);
                }
                let content = search_content(&q, searched.into_iter().map(ContentItem::new).collect(), &mut self.matcher);
                let ranked = ranked(hits, named, content);
                view.first_is_settled = !view.lines.is_empty() || ranked.first().is_some_and(Ranked::is_learned);
                for r in ranked {
                    match r {
                        Ranked::Entry(h) => {
                            view.lines.push(Line::Row(view.rows.len()));
                            view.rows.push(Row { entry: h.entry, section: Section::Results, alias: h.alias, matched: h.matched, highlights: h.m.highlights });
                        }
                        Ranked::Named(h) => {
                            let action = match &h.item.action {
                                Source::Builtin(n) => Action::Named(*n),
                                Source::Extension(e) => {
                                    view.push_extension(e.clone(), Section::Results, h.m.highlights, h.matched);
                                    continue;
                                }
                            };
                            view.lines.push(Line::Action(view.actions.len()));
                            view.actions.push(ActionRow {
                                action,
                                section: Section::Results,
                                highlights: h.m.highlights,
                                matched: h.matched,
                            });
                        }
                        Ranked::Content(h) => {
                            view.lines.push(Line::Action(view.actions.len()));
                            view.actions.push(ActionRow {
                                action: Action::Content(h.action),
                                section: Section::Results,
                                highlights: h.m.highlights,
                                matched: h.matched,
                            });
                        }
                    }
                }
                // 03's REQ-301: the recognized actions, the notes, what is of 15, the files, the web searches and save as
                // note, on the typed text.
                let found = self.shots.found.as_ref().filter(|_| self.shows_shots());
                let mut ask = found.is_some_and(|f| f.asks_to_read()) && self.settings.shots.read == ReadPictures::Unasked;
                let gone = |p: &Place| {
                    self.shots.gone.iter().any(|g| match (&g.path, p) {
                        (Place::File(a), Place::File(b)) => same_path(a, b),
                        (a, b) => a == b,
                    })
                };
                let mut shots = found.map(|f| f.shown(|part| self.shots.all[part as usize], gone)).unwrap_or_default();
                let mut files = match &self.files.found {
                    Some(found) if self.shows_files() => {
                        let shots = shots.iter().flat_map(|p| &p.hits);
                        found.beside(&view.rows, shots, |p| self.files.gone.iter().any(|g| same_path(&g.path.0, &p.0)))
                    }
                    _ => FilesShown::default(),
                };
                self.files.as_shots = files.as_shots;
                let all_files = self.files.found.as_ref().is_some_and(|f| f.all);
                let mut notes = match &self.notes {
                    Some(found) if found.text == self.text && self.shows_notes() => found.rows(),
                    _ => Vec::new(),
                };
                for c in after {
                    let section = section_of(&c);
                    if section != Section::Recognized {
                        view.push_notes(std::mem::take(&mut notes));
                        view.push_shots(std::mem::take(&mut shots), std::mem::take(&mut ask));
                        view.push_files(std::mem::take(&mut files), all_files);
                    }
                    view.lines.push(Line::Action(view.actions.len()));
                    view.actions.push(ActionRow { section, action: Action::Content(c), highlights: Vec::new(), matched: None });
                }
                view.push_notes(notes);
                view.push_shots(shots, ask);
                view.push_files(files, all_files);
                let leader = view.lines.iter().position(|l| matches!(l, Line::Extension(e) if view.extensions[*e].extension.leads(&q)));
                if let Some(at) = leader {
                    view.lines[..=at].rotate_right(1);
                    view.first_is_settled = true;
                }
                if view.pick_count() == 0 {
                    view.lines.push(Line::Status(Status::NoMatch { loading }));
                }
            }
            // 03's REQ-302: only the actions that take what is attached; no pinned or recent area.
            None if self.attached.is_some() => {
                let list = match attached.map(|_| offer(&cx, &self.actions)) {
                    Some(Offer::Attached(list)) => list,
                    _ => Vec::new(),
                };
                for c in list {
                    if c.kind() == ContentKind::Calculate {
                        view.push_sum(c, room);
                        continue;
                    }
                    view.lines.push(Line::Action(view.actions.len()));
                    view.actions.push(ActionRow { section: section_of(&c), action: Action::Content(c), highlights: Vec::new(), matched: None });
                }
                if view.pick_count() == 0 {
                    view.lines.push(Line::Status(Status::NoActions));
                }
            }
            None => {
                let (pinned, recent) = areas(&self.set, &self.user, &self.settings, &self.actions, &self.disabled, |k| self.extension(k).cloned());
                for (section, list) in [(Section::Pinned, pinned), (Section::Recent, recent)] {
                    if section == Section::Recent && !list.is_empty() {
                        view.lines.push(Line::Header(section));
                    }
                    for z in list {
                        match z {
                            Zoned::Extension(e) => view.push_extension(e, section, Vec::new(), None),
                            Zoned::Entry(entry) => {
                                view.lines.push(Line::Row(view.rows.len()));
                                view.rows.push(Row { entry, section, alias: None, matched: None, highlights: Vec::new() });
                            }
                            Zoned::Named(n) => {
                                view.lines.push(Line::Action(view.actions.len()));
                                view.actions.push(ActionRow { action: Action::Named(n), section, highlights: Vec::new(), matched: None });
                            }
                        }
                    }
                    if section == Section::Pinned {
                        view.pins = std::mem::take(&mut view.lines);
                        view.details = view.tell_pins_apart(self.width_dip(), |n| self.named_display(n).to_string());
                    } else if self.pin_look == PinLook::Plain {
                        view.recents = view.lines.split_off(view.lines.len().min(1));
                    }
                }
                view.lay_recents(self.recents_across());
                view.lay_pins(self.pins_across(), self.pin_look == PinLook::Focus);
                // 03's REQ-303: the rows on the window in front, with no header.
                if let Offer::Idle(list) = offer(&cx, &self.actions) {
                    for c in list {
                        view.lines.push(Line::Action(view.actions.len()));
                        view.actions.push(ActionRow { action: Action::Content(c), section: Section::Front, highlights: Vec::new(), matched: None });
                    }
                }
                if view.pick_count() == 0 {
                    view.lines.push(Line::Status(Status::Guide { loading }));
                }
            }
        }
        view
    }
}

/// Where a content action shows outside the name search (03's REQ-301 sections 2, 4 and 5).
fn section_of(c: &ContentAction) -> Section {
    match c.kind() {
        ContentKind::Calculate => Section::Sum,
        ContentKind::WebSearch => Section::WebSearch,
        ContentKind::SaveAsNote => Section::SaveNote,
        ContentKind::OpenUrl | ContentKind::GoToPath | ContentKind::CopyPath | ContentKind::OpenInTerminal => Section::Recognized,
    }
}

/// What a pinned or recent key shows as.
#[derive(Clone, Debug)]
pub enum Zoned {
    Extension(Extension),
    Entry(Arc<Entry>),
    Named(Named),
}

impl Zoned {
    fn key(&self) -> EntryKey {
        match self {
            Zoned::Extension(e) => e.key.clone(),
            Zoned::Entry(e) => e.key.clone(),
            Zoned::Named(n) => EntryKey::for_named(*n),
        }
    }
}

/// The pinned area in its order and the recent area most recent first, each cut to its limit; recent leaves
/// out pinned keys (REQ-61 to REQ-66). Keys with nothing to show right now are skipped, not dropped: an entry that
/// is not there, or a named action switched off (03's spec 2.8, K-25) or not run by this build.
pub fn empty_areas(set: &SearchSet, user: &UserData, settings: &Settings, actions: &ActionSettings) -> (Vec<Zoned>, Vec<Zoned>) {
    empty_areas_without(set, user, settings, actions, &BTreeSet::new())
}

/// [`empty_areas`] with the disabled entries skipped like a key with nothing to show (04-preferences' REQ-425): their
/// pins and recents stay recorded, so enabling one shows it again in its place.
pub fn empty_areas_without(
    set: &SearchSet,
    user: &UserData,
    settings: &Settings,
    actions: &ActionSettings,
    disabled: &BTreeSet<EntryKey>,
) -> (Vec<Zoned>, Vec<Zoned>) {
    areas(set, user, settings, actions, disabled, |_| None)
}

fn areas(
    set: &SearchSet,
    user: &UserData,
    settings: &Settings,
    actions: &ActionSettings,
    disabled: &BTreeSet<EntryKey>,
    extension: impl Fn(&EntryKey) -> Option<Extension>,
) -> (Vec<Zoned>, Vec<Zoned>) {
    // While "search local apps" is off, entries from the REQ-20 sources are not shown in either area; their
    // pins and recents stay recorded, so turning the setting on shows them again in the same order (the
    // code owner's answer of 2026-12-04). The display limits apply to what is shown.
    let resolve = |k: &EntryKey| match k.named() {
        Some(n) => (route(n).is_some() && actions.enabled(n)).then_some(Zoned::Named(n)),
        None if disabled.contains(k) => None,
        None => set.get(k).map(|i| i.entry.clone()).filter(|e| settings.search_local_apps || !e.is_system()).map(Zoned::Entry)
            .or_else(|| extension(k).map(Zoned::Extension)),
    };
    let pinned: Vec<Zoned> = user.pinned.iter().filter_map(resolve).take(settings.pinned_limit as usize).collect();
    let recent: Vec<Zoned> = if settings.show_recents {
        let mut is_pinned = pin_lookup(&user.pinned);
        user.recents
            .iter()
            .filter(|k| !is_pinned(k))
            .filter_map(resolve)
            .take(settings.recents_limit as usize)
            .collect()
    } else {
        Vec::new()
    };
    (pinned, recent)
}

/// A long run of pinned recents can otherwise scan the whole pin list for each key.
/// Allow 16 full scans (more than the default ten recents), counting early hits only
/// up to the match. Build a temporary index only if we still need more candidates.
fn pin_lookup(pins: &[EntryKey]) -> impl FnMut(&EntryKey) -> bool + '_ {
    let mut budget = pins.len().saturating_mul(16);
    let mut index: Option<HashSet<&EntryKey>> = None;
    move |key| {
        if pins.len() < 64 {
            return pins.contains(key);
        }
        if budget > 0 {
            let found = pins.iter().position(|pin| pin == key);
            budget = budget.saturating_sub(found.map_or(pins.len(), |i| i + 1));
            return found.is_some();
        }
        index.get_or_insert_with(|| pins.iter().collect()).contains(key)
    }
}

/// What a command hotkey's key says of its target when the target is gone: a named action's id, or the last part of
/// an entry's path or address.
pub fn key_name(key: &EntryKey) -> String {
    let s = key.as_str();
    let rest = s.split_once('|').map_or(s, |(_, r)| r);
    let last = rest.trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next().unwrap_or(rest);
    if last.is_empty() { s.to_string() } else { last.to_string() }
}

/// What a key names now.
enum Target {
    Entry(Arc<Entry>),
    Named,
}

/// How a named action runs. `None`: not in this build; such an action shows nowhere.
#[derive(Clone, Copy)]
enum Route {
    /// Through the system: the power calls (03's REQ-312 to REQ-314) and the snipping tool (REQ-336).
    System,
    /// In the session itself (03's REQ-315).
    ClearUsageHistory,
    /// A window of the launcher's own (REQ-334, REQ-335, REQ-337).
    Tool(Tool),
    /// 04-preferences' 退出 (REQ-407): the program ends.
    Quit,
}

/// The confirm step's room on the screen: one place for the rule, so it is easy to change.
pub mod confirm {
    use crate::placement::Placement;

    /// The lines the step draws: what will happen, then Cancel, then the action.
    pub const LINES: usize = 3;
    pub const CANCEL_LINE: usize = 1;
    pub const PROCEED_LINE: usize = 2;

    /// Whether a window at this placement shows the whole step. When it does not, the step does not open and the
    /// action does not run: a notice says why (the operator's decision on PR 3's review).
    pub fn fits(p: &Placement) -> bool {
        p.max_lines as usize >= LINES && crate::placement::window_height(p, LINES) >= p.dpi.px(p.surface.height_dip(LINES as u32))
    }
}

/// Whether this build runs a named action: one it does not run shows nowhere (04-preferences' overview included).
pub fn runs(n: Named) -> bool {
    route(n).is_some()
}

fn route(n: Named) -> Option<Route> {
    match n {
        Named::Lock | Named::Sleep | Named::SignOut | Named::Restart | Named::ShutDown | Named::Screenshot => Some(Route::System),
        Named::ClearUsageHistory => Some(Route::ClearUsageHistory),
        Named::WindowInfo => Some(Route::Tool(Tool::WindowInfo)),
        Named::ClipboardHistory => Some(Route::Tool(Tool::ClipboardHistory)),
        Named::ColorPicker => Some(Route::Tool(Tool::ColorPicker)),
        Named::NoSummonAdd => Some(Route::Tool(Tool::NoSummon)),
        Named::Notes => Some(Route::Tool(Tool::Notes)),
        Named::NewNote => Some(Route::Tool(Tool::NewNote)),
        Named::MyPlugins => Some(Route::Tool(Tool::MyPlugins)),
        Named::AlwaysOnTop => Some(Route::Tool(Tool::AlwaysOnTop)),
        Named::UnpinAll => Some(Route::Tool(Tool::UnpinAll)),
        Named::Quit => Some(Route::Quit),
        Named::Settings => Some(Route::Tool(Tool::Settings)),
    }
}

/// What the confirm step does with an event (03's REQ-311, SAFE-301), one place for every kind.
enum ToConfirm {
    /// The step handles it.
    Acts,
    /// It goes on as usual and the step stays.
    Keeps,
    /// The step closes first; a `swallowed` event then does nothing else.
    Cancels { swallowed: bool },
}

/// It changes what is in the box or attached to it.
fn edits(e: &Event) -> bool {
    matches!(e, Event::TextChanged(_) | Event::Pasted(_) | Event::Key { key: Key::Backspace, .. } | Event::KeyMade { key: Key::Backspace, .. })
}

fn to_confirm(e: &Event) -> ToConfirm {
    match e {
        // A Backspace that removes the attachment changes what shows, as typing does.
        Event::Key { key: Key::Backspace, .. } | Event::KeyMade { key: Key::Backspace, .. } | Event::Pasted(_) => {
            ToConfirm::Cancels { swallowed: false }
        }
        Event::Key { .. } | Event::KeyMade { .. } | Event::Pressed { .. } | Event::Released { .. } | Event::StepShown { .. } => {
            ToConfirm::Acts
        }
        // The rows behind the step change; the step stays.
        Event::Front(_) | Event::FrontShown { .. } => ToConfirm::Keeps,
        // The step has no line to scroll to; a wheel that still turns does not close it.
        Event::Scrolled(_) => ToConfirm::Keeps,
        Event::CatalogReady(_)
        | Event::UserItemsChecked(_)
        | Event::LaunchFinished { .. }
        | Event::ActionFinished { .. }
        | Event::ToolOpened { .. }
        | Event::PluginOpened(_)
        | Event::HotkeyRegistered { .. }
        | Event::SettingsChanged(_)
        | Event::MonitorsChanged(_)
        | Event::Command(_)
        | Event::ActionSettingsChanged(_)
        | Event::DisabledEntries(_)
        | Event::PinLookChanged(_)
        | Event::WidthChanged(_)
        | Event::NotesFound { .. }
        | Event::NotesChanged
        | Event::FilesOn(_)
        | Event::FilesFound { .. }
        | Event::FilesChanged
        | Event::FileGoneKnown(_)
        | Event::FilesShown { .. }
        | Event::ShotsOn(_)
        | Event::ShotsFound { .. }
        | Event::ShotsChanged
        | Event::LastCopy(_) => ToConfirm::Keeps,
        // 04-preferences' C3: the app drops a command hotkey's press while a step shows; one that came here anyway is
        // the step's, which does nothing with it.
        Event::CommandHotkey { .. } => ToConfirm::Acts,
        Event::Hotkey { .. }
        | Event::SecondInstance { .. }
        | Event::TextChanged(_)
        | Event::Deactivated
        | Event::DragEnded { .. } => {
            ToConfirm::Cancels { swallowed: false }
        }
        Event::PinToggled | Event::PluginPinToggled(_) | Event::PinShifted { .. } | Event::PinDragged { .. } | Event::PinPointed(_) => ToConfirm::Acts,
        Event::RowClicked(_)
        | Event::ExtensionAsked(_)
        | Event::RowMenu(_)
        | Event::RowMenuMade { .. }
        | Event::PluginMenu(_)
        | Event::EndPluginAsked { .. }
        | Event::MenuChosen { .. }
        | Event::NoteMenuChosen(_)
        | Event::FileMenuChosen { .. }
        | Event::WindowMenu
        | Event::ShotMenuChosen { .. }
        | Event::WindowMenuChosen(_) => ToConfirm::Cancels { swallowed: true },
    }
}

#[derive(Clone, Copy)]
enum OpenHow {
    Open,
    RunAsAdmin,
    OpenLocation,
}

/// The settings of a session from [`Session::new`]: every action off and no engine, so it shows what 01 alone
/// shows.
fn actions_off() -> ActionSettings {
    let named = NAMED.iter().map(|r| Builtin::from(r.action));
    let content = CONTENT.iter().map(|r| Builtin::from(r.kind));
    ActionSettings { bring_in: BringIn::Off, engines: Vec::new(), disabled: named.chain(content).collect(), ..ActionSettings::default() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::user_entry;
    use crate::placement::{Dpi, RectPx};

    fn catalog_session(paths: &[&str]) -> Session {
        let bounds = RectPx { left: 0, top: 0, right: 1920, bottom: 1080 };
        let monitor = MonitorInfo { primary: true, bounds, work: bounds, dpi: Dpi(96) };
        let user_items = paths.iter().map(|&path| UserItem { path: path.into(), is_dir: false }).collect();
        Session::new(Settings::default(), UserData { user_items, ..UserData::default() }, vec![monitor])
    }

    const AT: PlaceInput = PlaceInput { pointer_monitor: 0, foreground_monitor: 0 };

    // A single pinned icon in place of the first line keeps every pick in place but uses grid navigation.
    fn compare_navigation(mut list: View) {
        let mut grid = list.clone();
        grid.pins.push(grid.lines.remove(0));
        grid.lay_pins(1, false);
        assert!(list.one_per_line());
        assert!(!grid.one_per_line());
        let position = |v: &View| (v.selected, v.top);
        for visible in [0, 1, 2, 3, 12] {
            for s in 0..list.pick_count() {
                for key in [Key::Up, Key::Down, Key::Left, Key::Right] {
                    for v in [&mut list, &mut grid] {
                        v.top = 0;
                        v.selected = Some(s);
                        v.reveal(visible);
                        v.selected = Some(v.beside(s, key));
                        v.reveal(visible);
                    }
                    assert_eq!(position(&list), position(&grid), "{s} {key:?} {visible}");
                    for delta in [0, 1, -1, i32::MAX, -2, i32::MIN] {
                        list.scroll(delta, visible);
                        grid.scroll(delta, visible);
                        assert_eq!(position(&list), position(&grid), "{s} {key:?} {visible} {delta}");
                    }
                }
            }
        }
    }

    #[test]
    fn short_and_mixed_lists_navigate_like_a_single_column_grid() {
        let mut s = catalog_session(&[r"C:\one.xlsx", r"C:\two.xlsx"]);
        s.handle(0, Event::ActionSettingsChanged(ActionSettings::default()));
        s.replace_extensions([Extension { key: EntryKey::new("test"), display: "xlsx".into(), aliases: &[], glyph: 'T', leads: &[] }], None);
        s.handle(0, Event::Hotkey { focused: false, at: AT });
        s.handle(1, Event::TextChanged("xlsx".into()));
        let note = NoteRow { note: [1; 16], name: "xlsx".into(), text: String::new(), name_marks: vec![], text_marks: vec![] };
        s.handle(1, Event::NotesFound { text: s.text.clone(), notes: vec![note] });
        let view = s.view;
        assert_eq!((view.rows.len(), view.extensions.len(), view.notes.len()), (2, 1, 1));
        assert!(!view.actions.is_empty());
        for n in 1..=2 {
            compare_navigation(View { rows: view.rows[..n].to_vec(), lines: (0..n).map(Line::Row).collect(), ..View::default() });
        }
        compare_navigation(view);
    }

    #[test]
    fn a_heading_or_pin_name_can_balance_an_extra_icon_on_a_line() {
        let mut s = catalog_session(&[r"C:\one.xlsx", r"C:\two.xlsx"]);
        s.handle(0, Event::Hotkey { focused: false, at: AT });
        s.handle(1, Event::TextChanged("xlsx".into()));
        let mut v = View { rows: s.view.rows, pins: vec![Line::Row(0), Line::Row(1)], ..View::default() };
        v.lay_pins(2, true);
        assert_eq!(v.lines.len(), v.pick_count());
        assert_eq!(v.beside(0, Key::Right), 1);
        v.recents = std::mem::take(&mut v.pins);
        v.lines = vec![Line::Header(Section::Recent)];
        v.lay_recents(2);
        assert_eq!(v.lines.len(), v.pick_count());
        assert_eq!(v.beside(1, Key::Down), 1);
        v.selected = Some(0);
        v.reveal(1);
        assert_eq!(v.top, 1);
        v.scroll(-1, 1);
        assert_eq!((v.top, v.selected), (1, Some(0)));
    }

    // Compare the entire view and effects with receiving the same answer by rebuilding.
    fn check_notes(s: &mut Session, text: &str, ids: &[u8]) {
        let notes = ids.iter().map(|&id| NoteRow {
            note: [id; 16], name: text.into(), text: id.to_string(), name_marks: vec![0], text_marks: vec![],
        }).collect();
        let before = s.view.clone();
        let kept = before.selected.filter(|n| *n > 0).and_then(|n| s.pick_id(n));
        let effects = s.handle(1, Event::NotesFound { text: text.into(), notes });
        if !s.visible || (ids.is_empty() && before.notes.is_empty()) {
            assert!(effects.is_empty());
            assert_eq!(s.view, before);
            return;
        }
        assert_eq!(effects, [Effect::Redraw]);
        let actual = std::mem::take(&mut s.view);
        s.rebuild_view();
        if let Some(n) = kept.and_then(|id| s.find_pick(&id)) {
            s.view.selected = Some(n);
        }
        s.view.reveal(s.visible_lines());
        assert_eq!(actual, s.view);
        s.view = actual;
    }

    #[test]
    fn notes_match_rebuilding_between_actions_and_keep_the_selected_pick() {
        let mut s = catalog_session(&[r"C:\one.xlsx"]);
        const URL: &str = "https://example.invalid";
        let key = EntryKey::for_user_item(r"C:\one.xlsx");
        s.handle(0, Event::Command(Command::SetAliases(key, vec![URL.into()])));
        s.handle(0, Event::ActionSettingsChanged(ActionSettings::default()));
        s.replace_extensions([Extension { key: plugin_key("lead"), display: URL.into(), aliases: &[], glyph: 'T', leads: &[URL] }], None);
        s.handle(0, Event::Hotkey { focused: false, at: AT });
        s.handle(1, Event::TextChanged(URL.into()));
        assert_eq!(s.view.rows.len(), 1);
        assert!(s.view.first_is_settled);
        for section in [Section::Recognized, Section::WebSearch, Section::SaveNote] {
            assert!(s.view.actions.iter().any(|a| a.section == section));
        }
        s.handle(1, Event::PinLookChanged(PinLook::Focus));
        s.handle(1, Event::MonitorsChanged(s.monitors.clone()));
        s.set_reserved_lines(s.session_lines() - 2);
        s.handle(1, Event::Key { key: Key::Up, composing: false });
        check_notes(&mut s, URL, &[1, 2, 3, 4]);
        assert_eq!(s.view.notes.len(), MAX_NOTES);
        assert_eq!(s.view.selected, Some(s.view.pick_count() - 1));
        let at = s.find_pick(&PickId::Note([2; 16])).unwrap();
        s.handle(1, Event::RowMenu(at));
        s.handle(1, Event::NotesChanged);
        check_notes(&mut s, URL, &[2, 1]);
        assert_eq!(s.view.selected, Some(at - 1));
        s.handle(1, Event::NotesChanged);
        check_notes(&mut s, URL, &[]);
        assert_eq!((s.view.selected, s.view.top), (Some(0), 0));
    }

    #[test]
    fn notes_match_rebuilding_across_stale_hidden_and_empty_results() {
        let mut s = catalog_session(&[r"C:\one.xlsx", r"C:\two.xlsx"]);
        s.handle(0, Event::Hotkey { focused: false, at: AT });
        s.handle(1, Event::TextChanged("xlsx".into()));
        check_notes(&mut s, "xlsx", &[1]);
        check_notes(&mut s, "old", &[2]);
        assert_eq!(s.notes_wanted(), Some("xlsx"));
        check_notes(&mut s, "xlsx", &[3]);
        s.handle(1, Event::Deactivated);
        s.handle(1, Event::TextChanged("one".into()));
        check_notes(&mut s, "one", &[4]);
        s.handle(1, Event::Hotkey { focused: false, at: AT });
        assert_eq!(s.view.rows.len(), 1);
        s.handle(1, Event::NotesChanged);
        check_notes(&mut s, "one", &[5]);
        s.handle(1, Event::TextChanged("absent".into()));
        check_notes(&mut s, "absent", &[6]);
        s.handle(1, Event::NotesChanged);
        check_notes(&mut s, "absent", &[]);
        assert_eq!(s.view.selected, None);
        check_notes(&mut s, "absent", &[]);
    }

    #[test]
    fn notes_do_not_reuse_hidden_results_under_a_confirmation() {
        let mut s = catalog_session(&[r"C:\one.xlsx", r"C:\two.xlsx"]);
        s.handle(0, Event::ActionSettingsChanged(ActionSettings::default()));
        s.handle(0, Event::Hotkey { focused: false, at: AT });
        s.handle(1, Event::TextChanged("xlsx".into()));
        s.handle(1, Event::Deactivated);
        s.handle(1, Event::TextChanged("two".into()));
        let key = EntryKey::for_named(Named::ClearUsageHistory);
        s.handle(1, Event::CommandHotkey { key, hotkey: s.settings.hotkey, at: AT });
        assert!(s.confirm_only());
        assert_eq!(s.view.rows.len(), 2);
        check_notes(&mut s, "two", &[1]);
        assert_eq!(s.view.rows.len(), 1);
        assert!(s.view.notes.is_empty());
    }

    fn check_stamp(s: &Session, expected: u64) {
        let mut full = DefaultHasher::new();
        s.user.pinned.hash(&mut full);
        for n in 0..s.view.pins.len() {
            s.pin_key(n).hash(&mut full);
        }
        assert_eq!(s.pins_seen, full.finish());
        assert_eq!(s.pins_stamp(), expected);
    }

    #[test]
    fn pin_stamp_tracks_saved_order_and_visible_keys_independently() {
        for extra in [0, 2048] {
            let mut s = catalog_session(&[r"C:\one", r"C:\two", r"C:\three", r"C:\four"]);
            let [a, b, c, d] = [r"C:\one", r"C:\two", r"C:\three", r"C:\four"].map(EntryKey::for_user_item);
            s.user.record_open(Some("one"), &a);
            s.handle(0, Event::Hotkey { focused: false, at: AT });
            check_stamp(&s, 1);
            let mut pinned = vec![a.clone(), b.clone(), c.clone(), d.clone()];
            pinned.extend((0..extra).map(|i| EntryKey::new(format!("missing{i}"))));
            let replace = Command::ReplaceCommandData { user_items: s.user.user_items.clone(), aliases: BTreeMap::new(), pinned };
            let limit = Settings { pinned_limit: 2, ..s.settings.clone() };
            let mut stamp = 1;
            for (event, changed) in [
                (Event::Command(Command::Pin(a.clone())), true),
                (Event::Command(Command::Pin(a.clone())), false),
                (Event::Command(Command::Unpin(a.clone())), true),
                (Event::Command(replace), true),
                (Event::SettingsChanged(limit), true),
                (Event::DisabledEntries([a.clone()].into()), true),
                (Event::DisabledEntries(BTreeSet::new()), true),
                (Event::TextChanged("one".into()), true),
                (Event::KeyMade { key: Key::Up, composing: false, held: true, made: 1 }, false),
                (Event::Command(Command::ClearHistory), false),
                (Event::TextChanged(String::new()), true),
            ] {
                s.handle(1, event);
                stamp += u64::from(changed);
                check_stamp(&s, stamp);
            }
            // Swapping two pins past the limit leaves both drag endpoints in place.
            let drag = |stamp| Event::PinDragged { key: a.clone(), to: b.clone(), stamp };
            s.handle(2, Event::Command(Command::MovePinned { key: d.clone(), to: 2 }));
            check_stamp(&s, stamp + 1);
            assert!(s.handle(3, drag(stamp)).is_empty());
            check_stamp(&s, stamp + 1);
            s.handle(4, drag(stamp + 1));
            check_stamp(&s, stamp + 2);
            assert_eq!(&s.user.pinned[..2], &[b, a]);
            s.handle(5, Event::Command(Command::RemoveUserItem(c)));
            check_stamp(&s, stamp + 3);
            s.handle(6, Event::Command(Command::RemoveUserItems([d].into())));
            check_stamp(&s, stamp + 4);
        }
    }

    #[test]
    fn resolving_a_hidden_plugin_place_updates_the_saved_pin_hash() {
        let key = plugin_key("test");
        let plugin = Extension { key: key.clone(), display: "Test".into(), aliases: &[], glyph: 'T', leads: &[] };
        for already_pinned in [false, true] {
            let mut s = catalog_session(&[]);
            s.user.pinned.push(EntryKey::new(format!("{PIN_PLACE}test")));
            if already_pinned {
                s.user.pinned.push(key.clone());
            }
            s.handle(0, Event::TextChanged("other".into()));
            check_stamp(&s, 1);
            assert!(s.replace_plugins(vec![plugin.clone()]));
            assert_eq!(s.user.pinned, std::slice::from_ref(&key));
            check_stamp(&s, 2);
            assert!(!s.replace_plugins(Vec::new()));
            check_stamp(&s, 2);
        }
    }

    // Compare the complete view with the old refresh, including the second selection for a hand pin.
    fn check_pin(s: &mut Session, event: Event) {
        let was = s.view.selected;
        let hand = match &event {
            Event::PinToggled => Some(s.pin_key(was.unwrap()).unwrap()),
            Event::MenuChosen { key, .. } | Event::PluginPinToggled(key) => Some(key.clone()),
            Event::Command(Command::Pin(_) | Command::Unpin(_)) => None,
            _ => panic!("expected a pin change"),
        };
        let stamp = s.pins_stamp();
        assert_eq!(s.handle(1, event), [Effect::SaveUserData, Effect::Redraw]);
        assert_eq!(s.pins_stamp(), stamp + 1);
        let actual = std::mem::take(&mut s.view);
        s.rebuild_view();
        if let Some(key) = hand {
            s.select_key(&key, was);
        }
        assert_eq!(actual, s.view);
        s.view = actual;
    }

    #[test]
    fn query_pins_match_rebuilding_after_scroll_and_note_changes() {
        let mut s = catalog_session(&[r"C:\one.xlsx", r"C:\two.xlsx", r"C:\three.xlsx", r"C:\four.xlsx", r"C:\five.xlsx"]);
        let disabled = EntryKey::for_user_item(r"C:\two.xlsx");
        s.user.pinned.push(EntryKey::new(PIN_PLACE));
        s.handle(0, Event::Hotkey { focused: false, at: AT });
        s.handle(1, Event::TextChanged(" xlsx ".into()));
        s.handle(1, Event::DisabledEntries(BTreeSet::from([disabled.clone()])));
        assert_eq!(s.view.rows.len(), 4);
        s.set_reserved_lines(s.session_lines() - 2);
        s.handle(1, Event::Scrolled(2));
        assert_eq!(s.view.top, 2);
        check_pin(&mut s, Event::PinToggled);
        assert_eq!(s.view.top, 1);
        assert!(!s.user.pinned.contains(&EntryKey::new(PIN_PLACE)));

        let note = NoteRow { note: [1; 16], name: "xlsx".into(), text: String::new(), name_marks: vec![0], text_marks: vec![] };
        let found = Event::NotesFound { text: s.text.clone(), notes: vec![note] };
        s.handle(1, found.clone());
        check_pin(&mut s, Event::PinToggled);
        s.handle(1, Event::NotesChanged);
        assert_eq!(s.view.notes.len(), 1);
        check_pin(&mut s, Event::PinToggled);
        assert!(s.view.notes.is_empty());
        assert_eq!(s.notes_wanted(), Some(" xlsx "));
        s.handle(1, found);
        s.handle(1, Event::NotesChanged);
        check_pin(&mut s, Event::Command(Command::Pin(disabled.clone())));
        assert_eq!((s.view.selected, s.view.top), (Some(0), 0));
        s.handle(1, Event::Scrolled(2));
        check_pin(&mut s, Event::Command(Command::Unpin(disabled)));
        s.handle(1, Event::TextChanged(" \t\u{3000}".into()));
        check_pin(&mut s, Event::PinToggled);
        assert!(s.view.pins.is_empty());
    }

    #[test]
    fn plugin_pin_matches_rebuilding_when_only_a_note_matches() {
        let mut s = catalog_session(&[]);
        let key = plugin_key("test");
        s.replace_plugins(vec![Extension { key: key.clone(), display: "Test".into(), aliases: &[], glyph: 'T', leads: &[] }]);
        s.handle(0, Event::Hotkey { focused: false, at: AT });
        s.handle(1, Event::TextChanged("xlsx".into()));
        check_pin(&mut s, Event::PluginPinToggled(key.clone()));
        assert_eq!(s.view.selected, None);
        let note = NoteRow { note: [2; 16], name: "xlsx".into(), text: String::new(), name_marks: vec![], text_marks: vec![] };
        s.handle(1, Event::NotesFound { text: s.text.clone(), notes: vec![note] });
        assert_eq!(s.view.selected, Some(0));
        assert!(s.handle(1, Event::PinToggled).is_empty());
        s.handle(1, Event::NotesChanged);
        check_pin(&mut s, Event::PluginPinToggled(key));
        assert_eq!(s.view.selected, None);
    }

    #[test]
    fn query_pins_match_rebuilding_for_actions_and_hidden_changes() {
        let mut s = catalog_session(&[r"C:\one.xlsx"]);
        s.handle(0, Event::ActionSettingsChanged(ActionSettings::default()));
        s.handle(0, Event::Hotkey { focused: false, at: AT });
        s.handle(1, Event::TextChanged(s.named_display(Named::Settings).into()));
        let key = EntryKey::for_named(Named::Settings);
        let n = s.view.picks().position(|(_, p)| p.pin_key().as_ref() == Some(&key)).unwrap();
        s.handle(1, Event::RowMenu(n));
        check_pin(&mut s, Event::MenuChosen { key: key.clone(), item: MenuItem::Pin });
        s.handle(1, Event::PinLookChanged(PinLook::Focus));
        s.handle(1, Event::MonitorsChanged(s.monitors.clone()));
        check_pin(&mut s, Event::Command(Command::Unpin(key.clone())));

        s.handle(1, Event::Deactivated);
        let hidden = s.view.clone();
        s.handle(1, Event::TextChanged("xlsx".into()));
        assert!(s.handle(1, Event::PinToggled).is_empty());
        assert_eq!(s.handle(1, Event::Command(Command::Pin(key.clone()))), [Effect::SaveUserData]);
        assert_eq!(s.view, hidden);
        let clear = EntryKey::for_named(Named::ClearUsageHistory);
        s.handle(1, Event::CommandHotkey { key: clear, hotkey: s.settings.hotkey, at: AT });
        assert!(s.confirm_only());
        check_pin(&mut s, Event::Command(Command::Unpin(key)));
        assert_eq!(s.view.rows.len(), 1);
    }

    #[test]
    fn areas_match_linear_filtering_even_after_a_long_run_of_pinned_recents() {
        let user_items: Vec<_> = (0..140).map(|i| UserItem { path: format!(r"C:\file{i}"), is_dir: false }).collect();
        let keys: Vec<_> = user_items.iter().map(|u| EntryKey::for_user_item(&u.path)).collect();
        let mut user = UserData { user_items, ..UserData::default() };
        let set = SearchSet::new(&CatalogSnapshot::default(), &user, &HashSet::new());
        let disabled = BTreeSet::from([keys[1].clone(), keys[130].clone()]);
        let missing = EntryKey::new("item|missing");
        for count in [0, 10, 63, 64, 128] {
            user.pinned = keys[..count].to_vec();
            if count >= 4 {
                user.pinned[2] = missing.clone();
                user.pinned[3] = keys[0].clone();
            }
            user.recents = keys[..count].iter().rev().cloned().collect();
            user.recents.extend([missing.clone(), keys[130].clone(), keys[131].clone(), keys[0].clone(), keys[131].clone()]);
            user.recents.extend_from_slice(&keys[count..]);
            for (pinned_limit, recents_limit, show_recents) in [(3, 0, true), (0, 10, true), (3, 2, true), (200, 200, true), (3, 10, false)] {
                let settings = Settings { pinned_limit, recents_limit, show_recents, ..Settings::default() };
                let (pins, recent) = empty_areas_without(&set, &user, &settings, &ActionSettings::default(), &disabled);
                let visible = |k: &&EntryKey| !disabled.contains(*k) && set.get(k).is_some();
                let expected_pins = user.pinned.iter().filter(visible).take(pinned_limit as usize);
                let expected_recent = user.recents.iter().filter(|k| show_recents && !user.pinned.contains(k)).filter(visible).take(recents_limit as usize);
                assert_eq!(pins.iter().map(Zoned::key).collect::<Vec<_>>(), expected_pins.cloned().collect::<Vec<_>>());
                assert_eq!(recent.iter().map(Zoned::key).collect::<Vec<_>>(), expected_recent.cloned().collect::<Vec<_>>());
            }
        }
    }

    fn check_refresh(s: &mut Session, entries: &[Entry]) {
        let mut catalog = CatalogSnapshot::default();
        for entry in entries {
            catalog.by_key.entry(entry.key.clone()).or_insert(catalog.entries.len());
            catalog.entries.push(Arc::new(entry.clone()));
        }
        let catalog = Arc::new(catalog);
        let effects = s.handle(0, Event::CatalogReady(catalog.clone()));
        assert_eq!(effects.contains(&Effect::Redraw), s.visible());
        check_index(s, &catalog);
    }

    fn check_index(s: &Session, catalog: &CatalogSnapshot) {
        let expected = SearchSet::new(catalog, &s.user, &s.missing);
        assert_eq!(s.entries().items.len(), expected.items.len());
        s.set.check_masks();
        for (item, want) in s.entries().items.iter().zip(&expected.items) {
            assert_eq!(item.entry, want.entry);
            assert!(std::ptr::eq(s.entries().get(&want.entry.key).unwrap(), item));
            assert_eq!(item.aliases.len(), want.aliases.len());
            for (alias, expected) in item.aliases.iter().zip(&want.aliases) {
                assert_eq!(alias.text, expected.text);
                assert_eq!(alias.name, expected.name);
            }
        }
    }

    #[test]
    fn imported_and_edited_aliases_follow_their_item_through_removal_and_catalog_changes() {
        let mut s = catalog_session(&[r"C:\old"]);
        let key = EntryKey::for_user_item(r"C:\book");
        let items = [r"C:\first", r"C:\book"].map(|path| UserItem { path: path.into(), is_dir: false });
        s.handle(0, Event::Command(Command::ReplaceCommandData {
            user_items: items.into(), aliases: [(key.clone(), vec!["合同".into()])].into(), pinned: vec![],
        }));
        let check = |s: &mut Session, text: &str, count| {
            s.handle(1, Event::TextChanged(text.into()));
            let q = Query::parse(text).unwrap();
            let hits = crate::search::search(&q, s.entries(), &s.user.history, true, &mut Matcher::new());
            assert_eq!(hits.len(), count, "{text}");
            assert!(s.view().rows.iter().map(|r| (&r.entry.key, &r.alias)).eq(hits.iter().map(|h| (&h.entry.key, &h.alias))));
        };
        s.handle(1, Event::Hotkey { focused: false, at: AT });
        check(&mut s, "hetong", 1);
        s.handle(2, Event::Command(Command::RenameAlias { key: key.clone(), old: "合同".into(), new: "行-A".into() }));
        check(&mut s, "hetong", 0);
        check(&mut s, "hang-a", 1);
        s.handle(3, Event::Command(Command::RemoveUserItems([EntryKey::for_user_item(r"C:\first")].into())));
        check(&mut s, "h-a", 1);
        check_refresh(&mut s, &[user_entry(r"C:\合同", false, true)]);
        check(&mut s, "hetong", 1);
        check(&mut s, "hang-a", 1);
        s.handle(4, Event::Command(Command::RemoveAlias { key, alias: "行-A".into() }));
        check(&mut s, "hang-a", 0);
        check_refresh(&mut s, &[]);
        check(&mut s, "hetong", 0);
        check(&mut s, "book", 1);
    }

    #[test]
    fn settings_edits_match_rebuilding_and_reuse_survivors() {
        let mut s = catalog_session(&[r"C:\first", r"C:\keep", r"C:\last"]);
        let [first, keep, last, new] = [r"C:\first", r"C:\keep", r"C:\last", r"C:\folder"].map(EntryKey::for_user_item);
        let catalog = user_entry(r"C:\other", false, true);
        check_refresh(&mut s, std::slice::from_ref(&catalog));
        // A previous import and a late path check can both refer to a path outside the current set.
        s.user.add_alias(&new, "lookup");
        s.handle(0, Event::UserItemsChecked(vec![(new.clone(), false), (keep.clone(), false)]));
        s.handle(0, Event::DisabledEntries([keep.clone()].into()));
        s.handle(0, Event::Command(Command::AddAlias { key: keep.clone(), alias: "lookup".into() }));
        let survivor = s.entries().get(&keep).unwrap().entry.clone();
        s.handle(0, Event::Hotkey { focused: false, at: AT });
        s.handle(0, Event::TextChanged("lookup".into()));
        let add = Command::AddUserItems(vec![
            UserItem { path: r"C:\OTHER".into(), is_dir: true },
            UserItem { path: r"C:\folder".into(), is_dir: true },
            UserItem { path: r"C:\FOLDER".into(), is_dir: false },
        ]);
        let remove = Command::RemoveUserItems([first.clone(), last.clone(), catalog.key.clone()].into());
        for command in [add, remove] {
            assert_eq!(s.handle(1, Event::Command(command)), [Effect::SaveUserData, Effect::Redraw]);
            check_index(&s, &s.catalog);
            assert!(Arc::ptr_eq(&survivor, &s.entries().get(&keep).unwrap().entry));
            assert_eq!(s.view.rows.len(), 1);
            assert_eq!(s.view.rows[0].entry.key, new);
            assert!(s.view.rows[0].entry.broken);
            let view = std::mem::take(&mut s.view);
            s.rebuild_view();
            assert_eq!(view, s.view);
        }
        assert!(s.entries().get(&first).is_none());
        assert!(s.entries().get(&last).is_none());
        assert_eq!(s.user.user_items.len(), 2);
        assert!(s.user.user_items[1].is_dir);
    }

    #[test]
    fn settings_edits_preserve_catalog_winners_and_clear_their_removed_aliases() {
        let mut s = catalog_session(&[r"C:\one", r"C:\ONE", r"C:\two"]);
        let shadow = user_entry(r"C:\One", true, true);
        check_refresh(&mut s, std::slice::from_ref(&shadow));
        s.handle(0, Event::Command(Command::AddAlias { key: shadow.key.clone(), alias: "shared".into() }));
        let add = Command::AddUserItems(vec![UserItem { path: r"C:\three".into(), is_dir: false }]);
        assert_eq!(s.handle(1, Event::Command(add)), [Effect::SaveUserData]);
        check_index(&s, &s.catalog);
        let remove = Command::RemoveUserItems([shadow.key.clone()].into());
        assert_eq!(s.handle(2, Event::Command(remove)), [Effect::SaveUserData]);
        check_index(&s, &s.catalog);
        let winner = s.entries().get(&shadow.key).unwrap();
        assert_eq!(*winner.entry, shadow);
        assert!(winner.aliases.is_empty());
        check_refresh(&mut s, &[]);
        assert!(s.entries().get(&shadow.key).is_none());
    }

    #[test]
    fn settings_removal_matches_path_based_removal_with_and_without_hidden_keys() {
        for n in [8, 2048] {
            let item = |i| UserItem { path: format!(r"C:\folder\file{i}.txt"), is_dir: false };
            let mut s = catalog_session(&[]);
            let add = Command::AddUserItems((0..n).map(item).collect());
            assert_eq!(s.handle(0, Event::Command(add)), [Effect::SaveUserData]);
            check_index(&s, &s.catalog);
            for hidden in [false, true] {
                if hidden {
                    let mut user_items = s.user.user_items.clone();
                    user_items.insert(0, user_items.last().unwrap().clone());
                    s.handle(0, Event::Command(Command::ReplaceCommandData {
                        user_items, aliases: BTreeMap::new(), pinned: Vec::new(),
                    }));
                }
                let keys: HashSet<_> = (0..n).filter(|i| i % 2 == i32::from(hidden))
                    .map(|i| EntryKey::for_user_item(&item(i).path)).collect();
                let mut expected = s.user.clone();
                expected.remove_user_items(&keys, std::iter::empty());
                let remove = Event::Command(Command::RemoveUserItems(keys));
                assert_eq!(s.handle(1, remove.clone()), [Effect::SaveUserData]);
                assert_eq!(s.user, expected);
                check_index(&s, &s.catalog);
                assert!(s.handle(2, remove).is_empty());
            }
        }
    }

    #[test]
    fn catalog_refresh_keeps_current_user_indexes_and_refreshes_visible_results() {
        let mut s = catalog_session(&[r"C:\first", r"C:\second"]);
        let key = EntryKey::for_user_item(r"C:\second");
        let a = user_entry(r"C:\alpha", false, true);
        let b = user_entry(r"C:\beta", false, true);
        s.handle(0, Event::Command(Command::SetAliases(key.clone(), vec!["lookup".into()])));
        let indexed = s.entries().get(&key).unwrap().entry.clone();
        check_refresh(&mut s, &[a.clone(), b.clone()]);
        assert!(Arc::ptr_eq(&indexed, &s.entries().get(&key).unwrap().entry));
        s.handle(0, Event::Command(Command::AddAlias { key: a.key.clone(), alias: "lookup".into() }));
        let plugin = plugin_key("volume");
        s.replace_plugins(vec![Extension { key: plugin.clone(), display: "Volume".into(), aliases: &[], glyph: 'v', leads: &[] }]);
        s.handle(0, Event::Command(Command::Pin(plugin.clone())));
        s.handle(0, Event::Hotkey { focused: false, at: PlaceInput { pointer_monitor: 0, foreground_monitor: 0 } });
        check_refresh(&mut s, &[b.clone(), a.clone()]);
        assert!(s.view().pinned_pick(&plugin).is_some());
        s.handle(0, Event::TextChanged("lookup".into()));
        assert_eq!(s.view().rows.len(), 2);
        check_refresh(&mut s, std::slice::from_ref(&b));
        assert!(s.entries().get(&a.key).is_none());
        assert_eq!(s.view().rows.len(), 1);
        assert_eq!(s.view().rows[0].entry.key, key);
        s.handle(0, Event::Command(Command::RenameAlias { key: key.clone(), old: "lookup".into(), new: "other".into() }));
        check_refresh(&mut s, &[a]);
        assert_eq!(s.view().rows.len(), 1);
        assert_eq!(s.view().rows[0].entry.name.display.as_ref(), "alpha");
        s.handle(0, Event::UserItemsChecked(vec![(key.clone(), false)]));
        check_refresh(&mut s, &[]);
        assert!(s.entries().get(&key).unwrap().entry.broken);
        s.handle(0, Event::Command(Command::RemoveUserItem(key.clone())));
        check_refresh(&mut s, std::slice::from_ref(&b));
        assert!(s.entries().get(&key).is_none());
        s.handle(0, Event::Command(Command::AddUserItem { path: r"C:\second".into(), is_dir: true }));
        check_refresh(&mut s, &[]);
        assert!(!s.entries().get(&key).unwrap().entry.broken);
        assert!(s.entries().get(&key).unwrap().aliases.is_empty());
    }

    #[test]
    fn catalog_refresh_restores_shadowed_items_and_respects_import_order_and_duplicates() {
        let mut s = catalog_session(&[r"C:\one", r"C:\two"]);
        let shadow = user_entry(r"C:\ONE", true, true);
        let other = user_entry(r"C:\other", false, true);
        check_refresh(&mut s, &[other.clone(), shadow.clone()]);
        s.handle(0, Event::Command(Command::AddAlias { key: shadow.key.clone(), alias: "shared".into() }));
        check_refresh(&mut s, std::slice::from_ref(&other));
        assert_eq!(s.entries().get(&shadow.key).unwrap().entry.name.display.as_ref(), "one");
        check_refresh(&mut s, &[other.clone(), user_entry(r"C:\OTHER", true, true)]);
        check_refresh(&mut s, &[]);

        let mut user_items = s.user.user_items.clone();
        user_items.reverse();
        s.handle(0, Event::Command(Command::ReplaceCommandData {
            user_items: user_items.clone(),
            aliases: BTreeMap::from([(shadow.key.clone(), vec!["imported".into()])]),
            pinned: Vec::new(),
        }));
        check_refresh(&mut s, std::slice::from_ref(&other));
        s.handle(0, Event::Command(Command::RemoveAlias { key: shadow.key.clone(), alias: "imported".into() }));
        check_refresh(&mut s, &[]);

        user_items.push(UserItem { path: r"C:\ONE".into(), is_dir: true });
        s.handle(0, Event::Command(Command::ReplaceCommandData {
            user_items,
            aliases: BTreeMap::new(),
            pinned: Vec::new(),
        }));
        check_refresh(&mut s, &[shadow]);
        check_refresh(&mut s, &[other]);
        check_refresh(&mut s, &[]);
    }

    /// The part for each of `set` among them all.
    fn parts(set: &[String]) -> Vec<String> {
        let small: Vec<String> = set.iter().map(|p| folded(p)).collect();
        let others = |k: usize| small.iter().enumerate().filter(|(l, _)| *l != k).map(|(_, p)| p.as_str()).collect::<Vec<_>>();
        set.iter().enumerate().map(|(k, p)| telling_part(k + 1, p, &small[k], &others(k))).collect()
    }

    /// Fifty pins of one name in long and deep folders are told apart, and two in a thousand folders without a search
    /// that takes most of a minute.
    #[test]
    fn a_telling_part_takes_no_time() {
        let deep = |n: usize| format!("D:{}\\n.txt", "\\a".repeat(n));
        let long = |n: usize| format!("D:\\{}\\{}\\{}\\n.txt", "x".repeat(200 - n), "y".repeat(n), "x".repeat(200));
        let huge = [1000, 1001].map(deep).to_vec();
        for set in [huge, (100..150).map(deep).collect(), (100..150).map(long).collect()] {
            let start = std::time::Instant::now();
            let told: HashSet<String> = parts(&set).into_iter().collect();
            assert_eq!(told.len(), set.len());
            // The time of the others is the machine's more than the search's.
            assert!(set.len() > 2 || start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
        }
    }

    /// Paths made of a few characters in long repeats, so that they are in one another in every way: no two of them are
    /// shown the same, whatever sets them apart.
    #[test]
    fn a_telling_part_is_never_the_same_for_two() {
        let mut seed = 0x2545_F491_4F6C_DD1D_u64;
        let mut roll = move |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        let same = "字".repeat(30);
        let s = "字".repeat(16);
        let mut sets = vec![
            vec![format!("D:\\{same}甲"), format!("D:\\{same}乙"), format!("D:\\{same}甲丙\\字{same}甲")],
            // A small letter of two characters.
            ["İ", "i", "I\u{307}x"].map(|f| format!("D:\\abcdefghijkl\\{f}\\n.txt")).to_vec(),
            // The same in small letters: the Kelvin sign.
            ["k", "\u{212A}"].map(|f| format!("D:\\abcdefghijklmnop{f}\\n.txt")).to_vec(),
            // The names have a `…` of their own.
            [format!("a…x…b{s}c\\a{s}b…x…c"), format!("a…b{s}x"), format!("x{s}b…c"), format!("a…b{s}c"), format!("a{s}b…c")].map(|p| format!("D:\\{p}\\n.txt")).to_vec(),
        ];
        for _ in 0..3000 {
            let mut set: Vec<String> = Vec::new();
            while set.len() < 4 {
                let mut path = String::from("D:");
                for _ in 0..1 + roll(3) {
                    path.push('\\');
                    for _ in 0..1 + roll(3) {
                        path.extend(std::iter::repeat_n(['a', 'b', '字', '…'][roll(4) as usize], [1, 2, 13, 14][roll(4) as usize]));
                    }
                }
                if !set.contains(&path) {
                    set.push(path);
                }
            }
            sets.push(set);
        }
        for set in sets {
            let told = parts(&set);
            assert_eq!(told.iter().collect::<HashSet<_>>().len(), set.len(), "{told:?} for {set:?}");
            assert!(told.iter().all(|t| t.chars().count() <= TELLING + 6), "{told:?} for {set:?}");
        }
    }
}
