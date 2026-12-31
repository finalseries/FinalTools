//! All that can be found, and one search in it (REQ-1511 to REQ-1518).

use crate::class::{classify, half, Facts, Half, SAME_MS};
use crate::record::Own;
use crate::query::{folded, is_han, Asked, Query, Word};
use crate::texts::{Key, Text, Texts};
use crate::{Class, Place, TextKey, Time};
use ft_common::matcher::{Form, Matcher};
use ft_common::name::IndexedName;
use ft_common::text::{fold_into, full_width_to_ascii, is_mark};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::ops::Range;
use std::sync::{Arc, OnceLock};

/// How many of each part show at first, after 显示更多, and without a category word.
pub const FEW: usize = 8;
pub const MOST: usize = 200;
pub const FEW_BY_TEXT: usize = 3;

/// One result, with all its row needs but the thumbnail.
#[derive(Clone, PartialEq, Eq)]
pub struct Hit {
    pub place: Place,
    pub class: Class,
    /// The name of the file; empty for an item of the clipboard history, whose name is its class and size.
    pub name: String,
    /// Character indices of the name to mark.
    pub name_marks: Vec<u32>,
    pub at: Time,
    pub program: Option<String>,
    pub length_ms: Option<u32>,
    pub size: Option<(u32, u32)>,
    /// The place in the picture's text where it was found, for the second line.
    pub snippet: Option<Snippet>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Snippet {
    /// One line.
    pub text: String,
    /// Character indices to mark.
    pub marks: Vec<u32>,
}

impl fmt::Debug for Hit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Hit({:?}, {:?})", self.place, self.class)
    }
}

/// The answer to one search.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub asked: Asked,
    /// Of the category that was typed. Without a category word, all there is.
    pub main: Vec<Hit>,
    pub main_total: u64,
    /// 其他图片
    pub others: Vec<Hit>,
    pub others_total: u64,
    /// Words were typed that the text of pictures could answer, and it is not being read (REQ-1518). Whether the person
    /// said 不用了 is for the session to know.
    pub needs_reading: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub shots: u64,
    pub films: u64,
    pub pictures: u64,
}

/// Everything in the places of REQ-1503, films that are no recordings left out.
///
/// A change is cheap: what depends on all the others, the order and the pairs of REQ-1511, is worked out by the first
/// question after it.
#[derive(Default)]
pub struct Index {
    items: Vec<Item>,
    /// Numbers of `items`, by their places.
    by_place: Vec<u32>,
    folders: HashSet<Arc<[u16]>>,
    programs: HashSet<Arc<str>>,
    /// How many items went since names were last let go.
    gone: u32,
    view: OnceLock<View>,
}

/// What stays in memory of [`Facts`], as small as it can be (PERF-1504).
struct Item {
    place: At,
    /// The name of the file where it is not what its path says.
    name: Option<Box<str>>,
    at: Time,
    program: Option<Arc<str>>,
    text: Key,
    size: Option<(u32, u32)>,
    length_ms: Option<u32>,
    class: Class,
    half: Option<Half>,
    online_only: bool,
    /// FinalTools made it, and said so.
    is_own: bool,
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum At {
    /// The folder with the separator after it, which many share, and the rest.
    File(Arc<[u16]>, Box<[u16]>),
    Clip(u64),
}

impl At {
    fn new(place: &Place, folders: &mut HashSet<Arc<[u16]>>) -> At {
        match place {
            Place::Clip(id) => At::Clip(*id),
            Place::File(path) => {
                let (folder, leaf) = split(path);
                At::File(shared(folders, folder), leaf.into())
            }
        }
    }

    fn cmp_to(&self, place: &Place) -> Ordering {
        match (self, place) {
            (At::File(folder, leaf), Place::File(path)) => (&**folder, &**leaf).cmp(&split(path)),
            (At::Clip(a), Place::Clip(b)) => a.cmp(b),
            (At::File(..), Place::Clip(_)) => Ordering::Less,
            (At::Clip(_), Place::File(_)) => Ordering::Greater,
        }
    }

    fn place(&self) -> Place {
        match self {
            At::File(folder, leaf) => Place::File([folder, &**leaf].concat()),
            At::Clip(id) => Place::Clip(*id),
        }
    }
}

fn split(path: &[u16]) -> (&[u16], &[u16]) {
    let separator = |c: &u16| *c == u16::from(b'\\') || *c == u16::from(b'/');
    path.split_at(path.iter().rposition(separator).map_or(0, |i| i + 1))
}

fn shared<T: ?Sized + std::hash::Hash + Eq>(all: &mut HashSet<Arc<T>>, one: &T) -> Arc<T>
where
    Arc<T>: for<'a> From<&'a T>,
{
    all.get(one).cloned().unwrap_or_else(|| {
        let new: Arc<T> = one.into();
        all.insert(new.clone());
        new
    })
}

impl Item {
    fn name(&self) -> String {
        match (&self.name, &self.place) {
            (Some(name), _) => name.to_string(),
            (None, At::File(_, leaf)) => String::from_utf16_lossy(leaf),
            (None, At::Clip(_)) => String::new(),
        }
    }
}

/// What all items together make of each.
struct View {
    /// REQ-1508 ⑤ included.
    class: Vec<Class>,
    /// For each file its copy in the clipboard history, which is not shown itself; [`NONE`] for the others.
    copy: Vec<u32>,
    /// What is shown, the newest first.
    order: Vec<u32>,
    counts: Counts,
}

const NONE: u32 = u32::MAX;

impl View {
    fn new(items: &[Item]) -> View {
        let mut view = View {
            class: items.iter().map(|i| i.class).collect(),
            copy: vec![NONE; items.len()],
            order: Vec::new(),
            counts: Counts::default(),
        };
        let mut hidden = vec![false; items.len()];
        let mut halves: Vec<(u32, Half)> = Vec::new();
        halves.extend((0..).zip(items).filter_map(|(n, i)| Some((n, i.half?))));
        let item = |n: u32| &items[n as usize];
        halves.sort_unstable_by(|(a, _), (b, _)| {
            let key = |n: u32| (item(n).size, item(n).at, &item(n).place);
            key(*a).cmp(&key(*b))
        });
        for group in halves.chunk_by(|a, b| item(a.0).size == item(b.0).size) {
            let at = |i: usize| item(group[i].0).at;
            for (i, near) in near_a_file(group, &at).into_iter().enumerate() {
                let class = &mut view.class[group[i].0 as usize];
                if near && group[i].1 == Half::Clip && *class == Class::Picture {
                    *class = Class::Shot;
                }
            }
            for (clip, file) in pairs(group, &at) {
                view.copy[file as usize] = clip;
                hidden[clip as usize] = true;
            }
        }
        view.order = Vec::with_capacity(items.len() - hidden.iter().filter(|h| **h).count());
        view.order.extend((0..items.len() as u32).filter(|n| !hidden[*n as usize]));
        view.order.sort_unstable_by(|a, b| item(*b).at.cmp(&item(*a).at).then_with(|| item(*a).place.cmp(&item(*b).place)));
        for n in &view.order {
            *match view.class[*n as usize] {
                Class::Shot | Class::LongShot => &mut view.counts.shots,
                Class::Film => &mut view.counts.films,
                Class::Picture => &mut view.counts.pictures,
            } += 1;
        }
        view
    }
}

/// Which of these pictures of one size, the oldest first, have a file at most [`SAME_MS`] away.
fn near_a_file(group: &[(u32, Half)], at: &dyn Fn(usize) -> Time) -> Vec<bool> {
    let mut near = vec![false; group.len()];
    let mut mark = |i: usize, last: &mut Option<Time>| {
        if group[i].1 == Half::File {
            *last = Some(at(i));
        }
        near[i] |= last.is_some_and(|l| at(i).abs_diff(l) <= SAME_MS as u64);
    };
    let mut last = None;
    (0..group.len()).for_each(|i| mark(i, &mut last));
    last = None;
    (0..group.len()).rev().for_each(|i| mark(i, &mut last));
    near
}

/// Copies and the files they are, each in one pair at most: as many pairs as there can be, and of those the nearest in
/// time.
///
/// Two pairs never have to cross: with their files changed about they are no further apart. So it is enough to go through
/// the copies and the files in order.
fn pairs(group: &[(u32, Half)], at: &dyn Fn(usize) -> Time) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    let mut start = 0;
    for end in 1..=group.len() {
        // Across a gap there are no pairs.
        if end == group.len() || at(end).abs_diff(at(end - 1)) > SAME_MS as u64 {
            pairs_among(start..end, group, at, &mut out);
            start = end;
        }
    }
    out
}

fn pairs_among(range: Range<usize>, group: &[(u32, Half)], at: &dyn Fn(usize) -> Time, out: &mut Vec<(u32, u32)>) {
    let of = |half| range.clone().filter(|i| group[*i].1 == half).collect::<Vec<_>>();
    let (clips, files) = (of(Half::Clip), of(Half::File));
    if clips.is_empty() || files.is_empty() {
        return;
    }
    #[derive(Clone, Copy, PartialEq)]
    enum Step {
        Pair,
        NoClip,
        NoFile,
    }
    // The best with the clips so far and the first files: how many are left without a file, and how far apart the pairs are.
    let mut best: Vec<(u32, u64)> = vec![(0, 0); files.len() + 1];
    let mut steps = Vec::with_capacity(clips.len() * files.len());
    for clip in &clips {
        let mut before = best[0];
        best[0].0 += 1;
        for (f, file) in files.iter().enumerate() {
            let apart = at(*clip).abs_diff(at(*file));
            let pair = (apart <= SAME_MS as u64).then_some((before.0, before.1 + apart));
            before = best[f + 1];
            let (mut value, mut step) = ((before.0 + 1, before.1), Step::NoClip);
            if best[f] < value {
                (value, step) = (best[f], Step::NoFile);
            }
            if let Some(pair) = pair.filter(|p| *p <= value) {
                (value, step) = (pair, Step::Pair);
            }
            best[f + 1] = value;
            steps.push(step);
        }
    }
    let (mut c, mut f) = (clips.len(), files.len());
    while c > 0 && f > 0 {
        match steps[(c - 1) * files.len() + f - 1] {
            Step::Pair => {
                (c, f) = (c - 1, f - 1);
                out.push((group[clips[c]].0, group[files[f]].0));
            }
            Step::NoClip => c -= 1,
            Step::NoFile => f -= 1,
        }
    }
}

impl Index {
    /// Adds it, or takes the place of what was known of it.
    pub fn put(&mut self, facts: Facts) {
        let Some(class) = classify(&facts) else { return self.remove(&facts.place) };
        self.view.take();
        let place = At::new(&facts.place, &mut self.folders);
        let half = half(&facts);
        let mut item = Item {
            place,
            name: None,
            at: facts.at,
            program: facts.program.filter(|p| !p.is_empty()).map(|p| shared(&mut self.programs, &*p)),
            text: facts.text.into(),
            size: facts.size,
            is_own: facts.own.is_some(),
            length_ms: facts.own.and_then(|o| o.length_ms),
            class,
            half,
            online_only: facts.online_only,
        };
        if item.name() != facts.name {
            item.name = Some(facts.name.into());
        }
        match self.find_place(&facts.place) {
            Ok(i) => {
                self.items[self.by_place[i] as usize] = item;
                self.let_go();
            }
            Err(i) => {
                crate::room(&mut self.items);
                crate::room(&mut self.by_place);
                self.by_place.insert(i, self.items.len() as u32);
                self.items.push(item);
            }
        }
    }

    pub fn remove(&mut self, place: &Place) {
        let Ok(i) = self.find_place(place) else { return };
        self.view.take();
        let n = self.by_place.remove(i);
        let last = self.items.len() as u32 - 1;
        if n != last {
            let moved = self.items[last as usize].place.place();
            if let Ok(i) = self.find_place(&moved) {
                self.by_place[i] = n;
            }
        }
        self.items.swap_remove(n as usize);
        self.let_go();
    }

    /// Lets go of the names nothing has any more, once in a while.
    fn let_go(&mut self) {
        self.gone += 1;
        if self.gone >= 64 || self.items.is_empty() {
            self.gone = 0;
            self.folders.retain(|f| Arc::strong_count(f) > 1);
            self.programs.retain(|p| Arc::strong_count(p) > 1);
        }
    }

    fn find_place(&self, place: &Place) -> Result<usize, usize> {
        self.by_place.binary_search_by(|n| self.items[*n as usize].place.cmp_to(place))
    }

    fn view(&self) -> &View {
        self.view.get_or_init(|| View::new(&self.items))
    }

    fn item(&self, place: &Place) -> Option<&Item> {
        Some(&self.items[self.by_place[self.find_place(place).ok()?] as usize])
    }

    /// Whose text the picture has that is there now.
    pub fn text_key(&self, place: &Place) -> Option<TextKey> {
        self.item(place).map(|i| i.text.into())
    }

    /// What FinalTools said of it when it made it.
    pub fn own(&self, place: &Place) -> Option<Own> {
        let i = self.item(place)?;
        i.is_own.then(|| Own { class: i.class, at: i.at, program: i.program.as_deref().map(Into::into), length_ms: i.length_ms, file: None })
    }

    pub fn counts(&self) -> Counts {
        self.view().counts
    }

    /// The pictures whose text can be read, the newest first: no films, and nothing that is only in the cloud. Of a pair
    /// (REQ-1511) only the file, or the copy where the file is in the cloud.
    pub fn readable(&self) -> Vec<(TextKey, Place)> {
        let view = self.view();
        let pictures = view.order.iter().map(|n| *n as usize).filter(|n| view.class[*n] != Class::Film);
        let copy = |n: usize| self.items.get(view.copy[n] as usize);
        let here = pictures.filter_map(|n| Some(&self.items[n]).filter(|i| !i.online_only).or_else(|| copy(n)));
        here.map(|i| (i.text.into(), i.place.place())).collect()
    }

    /// The keys of all that is here, for [`Texts::keep`]: of a pair both, and also what cannot be read now.
    pub fn text_keys(&self) -> HashSet<TextKey> {
        self.items.iter().map(|i| i.text.into()).collect()
    }

    /// `texts` while 识别图里的文字 is on.
    pub fn find(&self, query: &Query, texts: Option<&mut Texts>, all: bool) -> Found {
        let (asked, words) = (query.asked, &query.words[..]);
        let mut found = Found {
            asked,
            main: Vec::new(),
            main_total: 0,
            others: Vec::new(),
            others_total: 0,
            needs_reading: asked == Asked::Shots && texts.is_none() && !words.is_empty(),
        };
        let texts = texts.filter(|_| asked != Asked::Films && !words.is_empty()).map(|t| {
            t.load();
            &*t
        });
        if asked == Asked::Text && texts.is_none() {
            return found;
        }
        let limit = match asked {
            Asked::Text => FEW_BY_TEXT,
            _ if all => MOST,
            _ => FEW,
        };
        let view = self.view();
        let mut search = Search { index: self, view, asked, words, texts, programs: HashMap::new(), readings: Readings::default() };
        // The screenshots, or the recordings; the other pictures.
        let mut parts = [(Vec::new(), 0), (Vec::new(), 0)];
        for n in &view.order {
            let part = match (asked, view.class[*n as usize]) {
                (Asked::Films, Class::Film) | (Asked::Shots | Asked::Text, Class::Shot | Class::LongShot) => 0,
                (Asked::Text, Class::Picture) => 1,
                (Asked::Shots, Class::Picture) => 1,
                _ => continue,
            };
            if search.matches(*n as usize) {
                let (list, total) = &mut parts[part];
                *total += 1;
                if list.len() < limit {
                    list.push(*n as usize);
                }
            }
        }
        let [(main, main_total), (others, others_total)] = parts;
        found.main = main.into_iter().map(|n| search.hit(n)).collect();
        found.main_total = main_total;
        let others = others.into_iter().map(|n| search.hit(n));
        if asked == Asked::Text {
            found.main.extend(others);
            found.main.truncate(limit);
            found.main_total += others_total;
        } else {
            found.others = others.collect();
            found.others_total = others_total;
        }
        found
    }
}

/// One search under way.
struct Search<'a> {
    index: &'a Index,
    view: &'a View,
    asked: Asked,
    words: &'a [Word],
    texts: Option<&'a Texts>,
    /// Which words each program answers, by the address of its name: there are few of them.
    programs: HashMap<*const u8, Box<[bool]>>,
    readings: Readings,
}

impl<'a> Search<'a> {
    fn copy(&self, n: usize) -> Option<&'a Item> {
        self.index.items.get(self.view.copy[n] as usize)
    }

    /// Of both of a pair, that of the file first (REQ-1511).
    fn texts(&self, n: usize) -> impl Iterator<Item = Text<'a>> {
        let texts = self.texts;
        let both = [Some(&self.index.items[n]), self.copy(n)];
        both.into_iter().flatten().filter_map(move |i| texts?.of(&i.text.into()))
    }

    /// REQ-1514 and REQ-1515.
    fn matches(&mut self, n: usize) -> bool {
        let words = self.words;
        if words.is_empty() {
            return true;
        }
        let named = self.named(n);
        let mut texts = None;
        words.iter().zip(named).all(|(w, named)| {
            named || texts.get_or_insert_with(|| self.texts(n).collect::<Vec<_>>()).iter().any(|t| t.folded.contains(&w.text))
        })
    }

    /// Which words it answers without its text.
    fn named(&mut self, n: usize) -> Vec<bool> {
        let item = &self.index.items[n];
        let words = self.words;
        if self.asked == Asked::Text {
            return vec![false; words.len()];
        }
        let mut out: Vec<bool> = words.iter().map(|w| w.when.as_ref().is_some_and(|t| t.contains(&item.at))).collect();
        for program in [Some(item), self.copy(n)].into_iter().flatten().filter_map(|i| i.program.as_ref()) {
            let readings = &mut self.readings;
            let answers = self.programs.entry(program.as_ptr()).or_insert_with(|| {
                let name = folded(program);
                words.iter().map(|w| name.contains(&w.text) || readings.of(program, w).is_some()).collect()
            });
            out.iter_mut().zip(answers.iter()).for_each(|(o, a)| *o |= *a);
        }
        if out.contains(&false) {
            let name = item.name();
            let small = folded(&name);
            for (o, w) in out.iter_mut().zip(words).filter(|(o, _)| !**o) {
                *o = small.contains(&w.text) || self.readings.of(&name, w).is_some();
            }
        }
        out
    }

    fn hit(&mut self, n: usize) -> Hit {
        let item = &self.index.items[n];
        let name = item.name();
        let mut name_marks = Vec::new();
        if self.asked != Asked::Text {
            let small = Folded::new(&name);
            for w in self.words {
                match small.first(&w.text) {
                    Some(marks) => name_marks.extend(marks),
                    None => name_marks.extend(self.readings.of(&name, w).into_iter().flatten()),
                }
            }
            name_marks.sort_unstable();
            name_marks.dedup();
        }
        let named = self.named(n);
        let by_text: Vec<&Word> = self.words.iter().zip(named).filter(|(_, named)| !named).map(|(w, _)| w).collect();
        let snippet = by_text.first().and_then(|first| {
            let text = self.texts(n).find(|t| t.folded.contains(&first.text))?;
            snippet(text.as_written(), &first.text, self.words)
        });
        Hit {
            place: item.place.place(),
            class: self.view.class[n],
            name,
            name_marks,
            at: item.at,
            program: item.program.as_ref().or_else(|| self.copy(n)?.program.as_ref()).map(|p| p.to_string()),
            length_ms: item.length_ms,
            size: item.size,
            snippet,
        }
    }
}

/// Names by the readings of their Chinese characters: in full or their first letters (01's REQ-44 and REQ-45). The other
/// forms of 01 are not among those of REQ-1514.
#[derive(Default)]
struct Readings {
    matcher: Matcher,
    /// The beginnings of names, and what each word marks in them. Most names begin like many others do.
    known: HashMap<String, HashMap<String, Option<Vec<u32>>>>,
}

impl Readings {
    /// The characters to mark.
    fn of(&mut self, name: &str, word: &Word) -> Option<Vec<u32>> {
        let letters = word.letters.as_ref()?;
        if !name.starts_with(is_han) {
            return None;
        }
        // Readings stop at the first letter or digit, so what follows it makes no difference.
        let end = name.find(|c| full_width_to_ascii(c).is_ascii_alphanumeric()).unwrap_or(name.len());
        let start = &name[..end];
        if let Some(marks) = self.known.get(start).and_then(|k| k.get(&word.text)) {
            return marks.clone();
        }
        let found = self.matcher.match_name(letters, &IndexedName::new(start));
        let marks = found.filter(|m| matches!(m.form, Form::Readings | Form::ReadingInitials)).map(|m| m.highlights);
        self.known.entry(start.into()).or_default().insert(word.text.clone(), marks.clone());
        marks
    }
}

/// A text with its folded form, and for each byte of that the character it comes from.
struct Folded {
    text: String,
    from: Vec<u32>,
}

impl Folded {
    fn new(text: &str) -> Folded {
        let mut out = Folded { text: String::with_capacity(text.len()), from: Vec::with_capacity(text.len()) };
        let mut buf = Vec::new();
        for (i, c) in text.chars().enumerate() {
            buf.clear();
            fold_into(c, &mut buf);
            out.text.extend(&buf);
            out.from.resize(out.text.len(), i as u32);
        }
        out
    }

    /// The characters `word` takes at a place of the folded text.
    fn span(&self, at: usize, word: &str) -> std::ops::RangeInclusive<u32> {
        self.from[at]..=self.from[at + word.len() - 1]
    }

    fn first(&self, word: &str) -> Option<std::ops::RangeInclusive<u32>> {
        self.text.find(word).map(|at| self.span(at, word))
    }
}

/// How many characters of a text a row shows at most, and how many of them before what was found.
const SHOWN: usize = 80;
const BEFORE: usize = 12;

/// The place where `first` is, on one line, with all the words marked that are in it.
fn snippet(text: &str, first: &str, words: &[Word]) -> Option<Snippet> {
    let small = Folded::new(text);
    let found = small.first(first)?;
    let (at, last) = (*found.start() as usize, *found.end() as usize);
    let chars: Vec<char> = text.chars().collect();
    let whole = |mut i: usize, back: bool| {
        while i > 0 && i < chars.len() && is_joined(chars[i - 1], chars[i]) {
            i = if back { i - 1 } else { i + 1 };
        }
        i
    };
    let start = whole(at.saturating_sub(BEFORE), true);
    let end = whole((start + SHOWN).max(last + 1).min(chars.len()), false);
    let mut marked = vec![false; end - start];
    for w in words {
        for (i, _) in small.text.match_indices(&w.text) {
            for c in small.span(i, &w.text) {
                if let Some(m) = (c as usize).checked_sub(start).and_then(|c| marked.get_mut(c)) {
                    *m = true;
                }
            }
        }
    }
    let blank = |c: &char| c.is_whitespace() || c.is_control();
    let mut out = Snippet { text: String::new(), marks: Vec::new() };
    let mut count = 0;
    let mut push = |c: char, mark: bool| {
        out.text.push(c);
        out.marks.extend(mark.then_some(count));
        count += 1;
    };
    if !chars[..start].iter().all(blank) {
        push('…', false);
    }
    let mut gap = false;
    let mut any = false;
    for (c, mark) in chars[start..end].iter().zip(marked) {
        if blank(c) {
            gap = any;
            continue;
        }
        if gap {
            push(' ', false);
        }
        (gap, any) = (false, true);
        push(*c, mark);
    }
    if !chars[end..].iter().all(blank) {
        push('…', false);
    }
    Some(out)
}

/// Whether these two are drawn as one: a mark on a letter, or an emoji put together from several.
fn is_joined(a: char, b: char) -> bool {
    const JOINER: char = '\u{200D}';
    a == JOINER || b == JOINER || is_mark(b) || matches!(b, '\u{1F3FB}'..='\u{1F3FF}')
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::class::Folder;
    use crate::tests::{clip, day, file, own, utf16, Fake, DAY, HOUR};
    use crate::texts::tests::Shelf;
    use crate::texts::Outcome;

    const SIZE: Option<(u32, u32)> = Some((1200, 800));

    /// Noon of 2026-12-31, the day it is in these tests.
    fn noon() -> Time {
        use crate::query::Calendar;
        Fake::new(2026, 12, 31).start(day(2026, 12, 31)) + 12 * HOUR
    }

    fn index(all: impl IntoIterator<Item = Facts>) -> Index {
        let mut index = Index::default();
        all.into_iter().for_each(|f| index.put(f));
        index
    }

    fn find(index: &Index, text: &str, texts: Option<&mut Texts>) -> Found {
        index.find(&Query::parse(text, &Fake::new(2026, 12, 31)).unwrap(), texts, false)
    }

    /// The names, or `#1` for an item of the clipboard history.
    fn names(hits: &[Hit]) -> Vec<String> {
        let name = |h: &Hit| match &h.place {
            Place::Clip(id) => format!("#{id}"),
            Place::File(_) => h.name.clone(),
        };
        hits.iter().map(name).collect()
    }

    fn main(index: &Index, text: &str) -> Vec<String> {
        names(&find(index, text, None).main)
    }

    fn shot(name: &str, at: Time) -> Facts {
        let mut f = file(Folder::WindowsShots, &format!(r"C:\圖\Screenshots\{name}"), at);
        f.size = SIZE;
        f
    }

    fn copied(id: u64, at: Time) -> Facts {
        let mut f = clip(id, at);
        f.size = SIZE;
        f
    }

    fn picture(name: &str, at: Time) -> Facts {
        file(Folder::Added, &format!(r"D:\p\{name}"), at)
    }

    fn film(name: &str, at: Time) -> Facts {
        let mut f = file(Folder::WindowsFilms, &format!(r"C:\v\{name}"), at);
        f.film = true;
        f
    }

    fn with(mut f: Facts, change: impl FnOnce(&mut Facts)) -> Facts {
        change(&mut f);
        f
    }

    /// Texts of these pictures.
    fn texts(all: &[(&Facts, &str)]) -> (Texts, Shelf) {
        let shelf = Shelf::default();
        let mut t = shelf.open();
        for (f, text) in all {
            t.put(f.text, "zh-Hans-CN", Outcome::Text(text.to_string())).unwrap();
        }
        (t, shelf)
    }

    #[test]
    fn a_copy_and_its_file_are_one() {
        let program = |p: &str| Some(p.to_owned());
        let copy = with(copied(1, 5_000), |f| f.program = program("Google Chrome"));
        let mut i = index([copy.clone(), shot("a.png", 1_000)]);
        let found = find(&i, "截图", None);
        assert_eq!((names(&found.main), found.main_total), (vec!["a.png".into()], 1));
        // The time is that of the file; the program is known from the copy only.
        assert_eq!((found.main[0].at, found.main[0].program.as_deref()), (1_000, Some("Google Chrome")));
        assert_eq!(main(&i, "截图 chrome"), ["a.png"]);
        assert_eq!(i.counts(), Counts { shots: 1, films: 0, pictures: 0 });
        assert_eq!(i.readable().len(), 1);
        assert!(i.readable()[0].1 == shot("a.png", 0).place && i.text_keys().len() == 2);
        // Both programs are looked for, and that of the file is shown.
        i.put(with(shot("a.png", 1_000), |f| f.program = program("記事本")));
        assert_eq!((main(&i, "截图 chrome"), main(&i, "截图 記事本")), (vec!["a.png".into()], vec!["a.png".into()]));
        assert_eq!(find(&i, "截图", None).main[0].program.as_deref(), Some("記事本"));
        // Without the file the copy is there again, as what it is by itself.
        i.remove(&shot("a.png", 0).place);
        assert_eq!(i.counts(), Counts { shots: 0, films: 0, pictures: 1 });
        i.put(with(copy, |f| f.writer = program("SnippingTool.exe")));
        assert_eq!(main(&i, "截图"), ["#1"]);
    }

    #[test]
    fn what_makes_a_pair() {
        let saved = |at| with(file(Folder::Saved, r"C:\p\截圖 20261219-153045.png", at), |f| f.size = SIZE);
        for (what, a, b, one) in [
            ("ten seconds", copied(1, 0), shot("a.png", 10_000), true),
            ("ten seconds the other way", copied(1, 10_000), shot("a.png", 0), true),
            ("more", copied(1, 0), shot("a.png", 10_001), false),
            ("own name", copied(1, 0), saved(3), true),
            ("another size", with(copied(1, 0), |f| f.size = Some((800, 1200))), shot("a.png", 0), false),
            ("no size", with(copied(1, 0), |f| f.size = None), with(shot("a.png", 0), |f| f.size = None), false),
            ("from a web page", with(copied(1, 0), |f| f.web = true), shot("a.png", 0), false),
            ("downloaded", copied(1, 0), with(shot("a.png", 0), |f| f.downloaded = true), false),
            ("another folder", copied(1, 0), with(picture("a.png", 0), |f| f.size = SIZE), false),
            ("two copies", copied(1, 0), copied(2, 0), false),
        ] {
            let i = index([a, b]);
            let c = i.counts();
            assert_eq!(c.shots + c.pictures, if one { 1 } else { 2 }, "{what}");
            if what.starts_with("from") {
                assert_eq!(c.pictures, 1);
            }
        }
    }

    #[test]
    fn pairs_are_one_to_one_and_the_nearest() {
        // Two copies near one file: the nearer one is the same picture, the other a screenshot all the same.
        let i = index([copied(1, 0), copied(2, 9_000), shot("a.png", 8_000)]);
        assert_eq!(main(&i, "截图"), ["a.png", "#1"]);
        // Every copy has its file, in whatever order they come.
        let all = [copied(1, 0), shot("a.png", 1_000), copied(2, 5_000), shot("b.png", 6_000), copied(3, 6_000), shot("c.png", 6_500)];
        for turn in 0..all.len() {
            let i = index(all[turn..].iter().chain(&all[..turn]).cloned());
            assert_eq!((main(&i, "截图"), i.counts().shots), (vec!["c.png".into(), "b.png".into(), "a.png".into()], 3));
        }
        // Many at the same moment, as after unpacking an archive.
        let i = index((0..50).flat_map(|n| [copied(n, 0), shot(&format!("{n}.png"), 0)]));
        assert_eq!(i.counts().shots, 50);
    }

    /// A row of numbers that is the same every time.
    fn numbers(seed: u64) -> impl FnMut(u64) -> u64 {
        let mut state = seed * 2 + 1;
        move |below| {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) % below
        }
    }

    #[test]
    fn as_many_pairs_as_there_can_be_and_the_nearest_of_those() {
        // The two in the middle are the nearest, but then the others would be left alone.
        let i = index([copied(1, 0), shot("a.png", 5_000), copied(2, 6_000), shot("b.png", 11_000)]);
        assert_eq!(main(&i, "截图"), ["b.png", "a.png"]);

        /// The most pairs and the least distance, tried out one by one.
        fn best(clips: &[Time], files: &[Time], used: u32) -> (usize, u64) {
            let Some((clip, rest)) = clips.split_first() else { return (0, 0) };
            let mut most = best(rest, files, used);
            for (f, file) in files.iter().enumerate().filter(|(f, _)| used & 1 << f == 0) {
                let apart = clip.abs_diff(*file);
                if apart <= SAME_MS as u64 {
                    let (n, sum) = best(rest, files, used | 1 << f);
                    if (n + 1, std::cmp::Reverse(sum + apart)) > (most.0, std::cmp::Reverse(most.1)) {
                        most = (n + 1, sum + apart);
                    }
                }
            }
            most
        }
        for seed in 0..300 {
            let mut next = numbers(seed);
            let mut times: Vec<(Time, Half)> = (0..10).map(|_| ((next(400) * 100) as Time, if next(2) == 0 { Half::Clip } else { Half::File })).collect();
            times.sort_by_key(|t| t.0);
            let group: Vec<(u32, Half)> = (0..).zip(&times).map(|(n, t)| (n, t.1)).collect();
            let at = |i: usize| times[i].0;
            let of = |half| times.iter().filter(|t| t.1 == half).map(|t| t.0).collect::<Vec<_>>();
            let got = pairs(&group, &at);
            let apart: u64 = got.iter().map(|(c, f)| at(*c as usize).abs_diff(at(*f as usize))).sum();
            assert_eq!((got.len(), apart), best(&of(Half::Clip), &of(Half::File), 0), "{seed}");
            assert!(got.iter().all(|(c, f)| group[*c as usize].1 == Half::Clip && group[*f as usize].1 == Half::File));
            let once: HashSet<u32> = got.iter().flat_map(|(c, f)| [*c, *f]).collect();
            assert_eq!(once.len(), 2 * got.len());
        }
    }

    #[test]
    fn names_nothing_has_any_more_are_let_go() {
        let mut i = index([shot("stays.png", 0)]);
        for n in 0..1_000 {
            let one = with(picture(&format!("{n}\\a.png"), 0), |f| f.program = Some(format!("p{n}")));
            i.put(one.clone());
            i.remove(&one.place);
            // Another program in the place of the one before.
            i.put(with(shot("stays.png", 0), |f| f.program = Some(format!("q{n}"))));
        }
        assert!(i.folders.len() < 200 && i.programs.len() < 200, "{} {}", i.folders.len(), i.programs.len());
    }

    #[test]
    fn of_a_pair_the_copy_is_read_when_the_file_is_in_the_cloud() {
        let file = shot("a.png", 0);
        let mut i = index([copied(1, 0), file.clone()]);
        assert!(i.readable() == [(file.text, file.place.clone())]);
        i.put(with(file.clone(), |f| f.online_only = true));
        let copy = copied(1, 0);
        assert!(i.readable() == [(copy.text, copy.place.clone())]);
        let (mut t, _) = texts(&[(&copy, "发票")]);
        let found = find(&i, "截图 发票", Some(&mut t)).main;
        assert!(found.len() == 1 && found[0].place == file.place, "what is shown is the file");
    }

    #[test]
    fn changes_one_after_the_other_give_what_all_at_once_would() {
        let mut next = numbers(7);
        let mut model: HashMap<u64, Facts> = HashMap::new();
        let mut i = Index::default();
        for step in 0..3_000 {
            let n = next(120);
            let at = next(400) as Time * 1_000;
            let facts = match n % 4 {
                0 => copied(n, at),
                1 => with(shot(&format!("{n}.png"), at), |f| f.program = Some(format!("p{}", next(5)))),
                2 => film(&format!("{n}.mp4"), at),
                _ => with(picture(&format!("{}\\{n}.png", next(1)), at), |f| f.size = SIZE),
            };
            if next(3) == 0 {
                i.remove(&facts.place);
                model.remove(&n);
            } else {
                i.put(facts.clone());
                model.insert(n, facts);
            }
            if step % 50 == 0 {
                let whole = index(model.values().cloned());
                assert_eq!(i.items.len(), model.len());
                assert_eq!(i.counts(), whole.counts());
                for text in ["截图", "录屏", "截图 p1", "截图 9"] {
                    assert!(find(&i, text, None) == find(&whole, text, None));
                }
                assert!(i.readable() == whole.readable());
            }
        }
        // Nothing is left of what is gone.
        model.values().for_each(|f| i.remove(&f.place));
        assert!(i.items.is_empty() && i.by_place.is_empty() && i.folders.is_empty() && i.programs.is_empty());
        i.remove(&Place::Clip(0));
        assert_eq!(i.counts(), Counts::default());
    }

    #[test]
    fn the_newest_first_eight_at_first_and_two_hundred_then() {
        let mut i = index((0..250).map(|n| shot(&format!("{n:03}.png"), n * 60_000)));
        i.put(film("f.mp4", 5));
        (0..20).for_each(|n| i.put(picture(&format!("p{n:02}.png"), 9_999_999_999 + n)));
        let q = Query::parse("截图", &Fake::new(2026, 12, 31)).unwrap();
        for (all, shown) in [(false, FEW), (true, MOST)] {
            let found = i.find(&q, None, all);
            assert_eq!((found.main.len(), found.main_total), (shown, 250));
            assert!(names(&found.main).into_iter().eq((0..250).rev().take(shown).map(|n| format!("{n:03}.png"))));
            // The other pictures have a part of their own, with or without other words (REQ-1513, REQ-1514).
            assert!(names(&found.others).into_iter().eq((0..20).rev().take(shown).map(|n| format!("p{n:02}.png"))));
            assert_eq!(found.others_total, 20);
        }
        let found = find(&i, "录屏", None);
        assert_eq!((names(&found.main), found.others_total), (vec!["f.mp4".into()], 0));
        assert_eq!(i.counts(), Counts { shots: 250, films: 1, pictures: 20 });
        let found = find(&i, "截图 png", None);
        assert_eq!((found.main.len(), found.main_total, found.others.len(), found.others_total), (8, 250, 8, 20));
        assert_eq!(names(&find(&i, "截图 p07", None).others), ["p07.png"]);
    }

    #[test]
    fn films_that_are_no_recordings_are_not_there() {
        let mut i = index([film("a.mp4", 0)]);
        i.put(with(film("a.mp4", 0), |f| f.folder = Folder::Added));
        assert_eq!(i.counts(), Counts::default());
        assert!(main(&i, "录屏").is_empty());
        let recorded = |f: &mut Facts| f.own = Some(crate::record::Own { length_ms: Some(10_000), ..own(Class::Film, 0) });
        i.put(with(film("a.mp4", 0), recorded));
        assert_eq!(find(&i, "錄影 A", None).main[0].length_ms, Some(10_000));
    }

    #[test]
    fn every_word_has_to_be_somewhere() {
        let program = |p: &str| Some(p.to_owned());
        let i = index([
            with(shot("Invoice 2026.png", noon()), |f| f.program = program("Google Chrome")),
            with(shot("季度报告.png", noon() - DAY), |f| f.program = program("微信")),
            with(copied(5, noon() - 40 * DAY), |f| (f.writer, f.program) = (program("SnippingTool.exe"), program("Ｗord"))),
            with(picture("chrome.png", noon() - 2 * DAY), |f| f.program = program("画图")),
        ]);
        for (text, shots, others) in [
            ("截图 chrome", vec!["Invoice 2026.png"], vec!["chrome.png"]),
            ("截图 CHROME invoice", vec!["Invoice 2026.png"], vec![]),
            ("截图 2026 ｃｈｒｏｍｅ", vec!["Invoice 2026.png"], vec![]),
            ("截图 invoice 微信", vec![], vec![]),
            ("截图 今天", vec!["Invoice 2026.png"], vec![]),
            ("截图 昨天 微信", vec!["季度报告.png"], vec![]),
            ("截图 今天 微信", vec![], vec![]),
            ("截图 前天", vec![], vec!["chrome.png"]),
            ("截图 11月", vec!["#5"], vec![]),
            ("截图 word", vec!["#5"], vec![]),
            // Readings, in full or their first letters, from the first character on (01's REQ-44, REQ-45).
            ("截图 jidubaogao", vec!["季度报告.png"], vec![]),
            ("截图 jdb", vec!["季度报告.png"], vec![]),
            ("截图 weixin", vec!["季度报告.png"], vec![]),
            ("截图 wx jidu", vec!["季度报告.png"], vec![]),
            ("截图 baogao", vec![], vec![]),
            ("截图 ht", vec![], vec!["chrome.png"]),
            // Not the first letters of English words, and no name written half in readings.
            ("截图 gc", vec![], vec![]),
            ("截图 jdbgpng", vec![], vec![]),
            // A word is one piece of the name, spaces included.
            ("截图 invoice2026", vec![], vec![]),
        ] {
            let found = find(&i, text, None);
            assert_eq!((names(&found.main), names(&found.others)), (to(&shots), to(&others)), "{text}");
        }
    }

    fn to(all: &[&str]) -> Vec<String> {
        all.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn days_begin_and_end_when_the_calendar_says() {
        use crate::query::Calendar;
        // The clock goes back on this day: it has 25 hours.
        let calendar = Fake { today: day(2026, 11, 1), shorter: None, longer: Some(day(2026, 11, 1)) };
        let (begins, ends) = (calendar.start(day(2026, 11, 1)), calendar.start(day(2026, 11, 2)));
        assert_eq!(ends - begins, 25 * HOUR);
        let i = index([shot("a", begins - 1), shot("b", begins), shot("c", ends - 1), shot("d", ends)]);
        let find = |text| names(&i.find(&Query::parse(text, &calendar).unwrap(), None, false).main);
        assert_eq!(find("截图 今天"), ["c", "b"]);
        assert_eq!(find("截图 昨天"), ["a"]);
        assert_eq!(find("截图 上月"), ["a"]);
        assert_eq!(find("截图 本月"), ["d", "c", "b"]);
    }

    #[test]
    fn texts_are_found_as_written_only() {
        let (a, b, c) = (shot("a.png", 1), picture("b.png", 2), shot("c.png", 3));
        let i = index([a.clone(), b.clone(), c.clone(), film("发票.mp4", 4)]);
        let (mut t, _) = texts(&[(&a, "上海增值税 发票\r\nTotal ＡＢＣ"), (&b, "发票 yesterday"), (&c, "nothing")]);
        let mut both = |text| {
            let f = find(&i, text, Some(&mut t));
            (names(&f.main), names(&f.others))
        };
        assert_eq!(both("截图 发票"), (to(&["a.png"]), to(&["b.png"])));
        assert_eq!(both("截图 abc total"), (to(&["a.png"]), vec![]));
        // One word in the name, one in the text.
        assert_eq!(both("截图 发票 a.p"), (to(&["a.png"]), vec![]));
        for text in ["截图 fapiao", "截图 fp", "截图 shanghai", "截图 税发票"] {
            assert_eq!(both(text), (vec![], vec![]), "{text}");
        }
        // A word for a time counts where it is written too (REQ-1516).
        assert_eq!(both("截图 yesterday"), (vec![], to(&["b.png"])));
        // Films have no text.
        assert_eq!(both("录屏 发票"), (to(&["发票.mp4"]), vec![]));
        assert_eq!(both("录屏 total"), (vec![], vec![]));
        assert!(!find(&i, "截图 发票", Some(&mut t)).needs_reading);
    }

    #[test]
    fn without_a_category_word_only_the_texts_count() {
        let shots: Vec<Facts> = (0..3).map(|n| shot(&format!("chrome{n}.png"), n)).collect();
        let pictures: Vec<Facts> = (0..5).map(|n| picture(&format!("chrome{n}.jpg"), 100 + n)).collect();
        let i = index(shots.iter().chain(&pictures).cloned().chain([film("chrome.mp4", 7)]));
        let all: Vec<_> = pictures.iter().map(|p| (p, "发票 chrome")).chain([(&shots[0], "發 发票金额"), (&shots[2], "chrome 发票")]).collect();
        let (mut t, _) = texts(&all);
        let found = find(&i, "发票", Some(&mut t));
        assert_eq!((found.asked, names(&found.main)), (Asked::Text, to(&["chrome2.png", "chrome0.png", "chrome4.jpg"])));
        assert_eq!((found.main_total, found.others.len(), found.others_total), (7, 0, 0));
        let found = find(&i, "Chrome 发票", Some(&mut t));
        assert_eq!((names(&found.main), found.main_total), (to(&["chrome2.png", "chrome4.jpg", "chrome3.jpg"]), 6));
        assert!(found.main[0].name_marks.is_empty());
        let q = Query::parse("发票", &Fake::new(2026, 12, 31)).unwrap();
        assert_eq!(i.find(&q, Some(&mut t), true).main.len(), 3);
        // The name does not count, and without the texts there is nothing.
        assert!(find(&i, "png", Some(&mut t)).main.is_empty());
        let found = find(&i, "发票", None);
        assert!(found.main.is_empty() && !found.needs_reading);
    }

    #[test]
    fn both_texts_of_a_pair_count() {
        let (copy, saved) = (copied(1, 0), shot("a.png", 1_000));
        let mut i = index([copy.clone(), saved.clone()]);
        let (mut t, _) = texts(&[(&copy, "only here 发票"), (&saved, "and there")]);
        for text in ["发票", "截图 only there", "截图 发票 a.png"] {
            let found = find(&i, text, Some(&mut t));
            assert_eq!(names(&found.main), ["a.png"], "{text}");
            assert!(found.main[0].snippet.is_some());
        }
        i.remove(&saved.place);
        assert_eq!(names(&find(&i, "发票", Some(&mut t)).main), ["#1"]);
        assert!(find(&i, "there", Some(&mut t)).main.is_empty());
    }

    #[test]
    fn when_reading_would_help() {
        let i = index([shot("a.png", 0)]);
        for (text, needs) in [
            ("截图", false),
            ("截图 发票", true),
            ("截图 a", true),
            // The word may be in the picture too (REQ-1516).
            ("截图 今天", true),
            ("截图 今天 发票", true),
            ("录屏 发票", false),
            ("发票", false),
        ] {
            assert_eq!(find(&i, text, None).needs_reading, needs, "{text}");
        }
    }

    #[test]
    fn drawers_are_read_only_when_a_text_can_matter() {
        let all: Vec<Facts> = (0..300).map(|n| shot(&format!("{n}.png"), n)).collect();
        let i = index(all.clone());
        let long = "發票".repeat(250);
        let (mut t, shelf) = texts(&all.iter().map(|f| (f, long.as_str())).collect::<Vec<_>>());
        let mut reads = |text| {
            let before = shelf.0.lock().unwrap().reads;
            find(&i, text, Some(&mut t));
            shelf.0.lock().unwrap().reads - before
        };
        assert_eq!((reads("截图"), reads("录屏 發票")), (0, 0));
        let first = reads("截图 發");
        assert!(first > 1 && first <= 5, "{first}");
        assert_eq!((reads("截图 發票"), reads("發")), (0, 0));
        t.rest();
        assert_eq!((find(&i, "發", Some(&mut t)).main_total, shelf.0.lock().unwrap().files.len()), (300, first));
    }

    #[test]
    fn what_can_be_read() {
        let cloud = |f: &mut Facts| f.online_only = true;
        let i = index([with(shot("a.png", 1), cloud), shot("b.png", 20_000), picture("c.png", 40_000), film("d.mp4", 60_000), clip(4, 80_000)]);
        let places: Vec<Place> = i.readable().into_iter().map(|r| r.1).collect();
        assert!(places == [Place::Clip(4), picture("c.png", 0).place, shot("b.png", 0).place]);
        assert_eq!(i.readable()[0].0, TextKey::Clip(4));
        // It is still found by its name.
        assert_eq!(main(&i, "截图 a.png"), ["a.png"]);
        assert_eq!(i.text_keys().len(), 5);
    }

    #[test]
    fn marks_in_names() {
        let i = index([shot("季度 Report 报告.png", 0)]);
        for (text, marks) in [
            ("截图 report 告", vec![3, 4, 5, 6, 7, 8, 11]),
            ("截图 jd", vec![0, 1]),
            ("截图 ＰＮＧ jidu", vec![0, 1, 13, 14, 15]),
            ("截图 1970-01-01", vec![]),
        ] {
            assert_eq!(find(&i, text, None).main[0].name_marks, marks, "{text}");
        }
    }

    /// The snippet, with brackets around what is marked.
    fn shown(text: &str, words: &str) -> String {
        let picture = shot("a.png", 0);
        let i = index([picture.clone()]);
        let (mut t, _) = texts(&[(&picture, text)]);
        let found = find(&i, &format!("截图 {words}"), Some(&mut t));
        let snippet = found.main[0].snippet.clone().unwrap();
        assert!(snippet.marks.windows(2).all(|w| w[0] < w[1]));
        let mut out = String::new();
        for (i, c) in (0..).zip(snippet.text.chars()) {
            let marked = |n: u32| snippet.marks.contains(&n);
            if marked(i) && (i == 0 || !marked(i - 1)) {
                out.push('[');
            }
            out.push(c);
            if marked(i) && !marked(i + 1) {
                out.push(']');
            }
        }
        out
    }

    #[test]
    fn snippets() {
        assert_eq!(shown("发票金额", "发票"), "[发票]金额");
        assert_eq!(shown("  上海\r\n\r\n增值税\t 发票\0\n", "发票"), "上海 增值税 [发票]");
        assert_eq!(shown("Total ＡＢＣ and abc", "abc total"), "[Total] [ＡＢＣ] and [abc]");
        // Characters that are two units in UTF-16, and several characters in one emoji, count and stay whole.
        assert_eq!(shown("😀😀 发票 😀", "发票"), "😀😀 [发票] 😀");
        assert_eq!(shown("😀X😀", "😀"), "[😀]X[😀]");
        assert_eq!(shown("İstanbul 1", "stan"), "İ[stan]bul 1");
        let family = "👩\u{200D}👩\u{200D}👧";
        assert_eq!(shown(&format!("aaaa{family}12345678发票"), "发票"), format!("…{family}12345678[发票]"));
        let long = shown(&format!("{}发票{}", "前".repeat(300), "后".repeat(300)), "发票");
        assert_eq!(long, format!("…{}[发票]{}…", "前".repeat(BEFORE), "后".repeat(SHOWN - BEFORE - 2)));
        // A longer find than fits is still whole.
        let word = "长".repeat(200);
        assert_eq!(shown(&format!("前{word}后"), &word), format!("前[{word}]…"));
        // A mark stays with its letter.
        let marks = format!("{}e\u{301}", "a".repeat(BEFORE + SHOWN - 13));
        assert!(shown(&format!("{marks}zz"), "aaa").ends_with("ae\u{301}…"));
    }

    #[test]
    fn a_snippet_only_when_the_text_was_needed() {
        let picture = with(shot("发票.png", noon()), |f| f.program = Some("Chrome".into()));
        let i = index([picture.clone()]);
        let (mut t, _) = texts(&[(&picture, "发票 chrome 今天 金额")]);
        for (text, some) in [("发票", false), ("chrome", false), ("今天", false), ("发票 金额", true)] {
            assert_eq!(find(&i, &format!("截图 {text}"), Some(&mut t)).main[0].snippet.is_some(), some, "{text}");
        }
        assert!(find(&i, "截图", Some(&mut t)).main[0].snippet.is_none());
        assert!(find(&i, "发票", Some(&mut t)).main[0].snippet.is_some());
    }

    #[test]
    fn paths_come_back_as_they_were() {
        let odd = [vec![0x43, 0x3A, 0x5C, 0xD800, 0x41], utf16("a.png"), utf16("C:/x/a.png"), utf16(r"C:\x\"), vec![]];
        let i = index(odd.iter().map(|p| with(shot("shown", 0), |f| f.place = Place::File(p.clone()))));
        let found = find(&i, "截图", None);
        assert!(found.main.iter().all(|h| h.name == "shown") && found.main.len() == odd.len());
        assert!(odd.iter().all(|p| found.main.iter().any(|h| h.place == Place::File(p.clone()))));
    }

    #[test]
    fn nothing_that_can_be_printed_has_names() {
        let picture = with(shot("secret.png", 0), |f| f.program = Some("secret".into()));
        let i = index([picture.clone()]);
        let (mut t, _) = texts(&[(&picture, "a secret text")]);
        let found = find(&i, "截图 text", Some(&mut t));
        assert!(found.main[0].snippet.is_some());
        assert!(!format!("{found:?}").contains("secret") && !format!("{:?}", i.readable()).contains("secret"));
    }

    #[test]
    fn an_item_stays_small() {
        assert!(std::mem::size_of::<Item>() <= 152, "{}", std::mem::size_of::<Item>());
    }
}
