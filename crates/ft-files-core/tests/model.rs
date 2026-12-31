//! The index against a made-up drive that changes at random: after every round both must have the same files, and a
//! search must give what looking at every file by itself gives, whatever the tier.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Mutex;

use ft_files_core::block::{Listing, Store};
use ft_files_core::index::{Drive, Index, Root, ToRead};
use ft_files_core::name::{push_entry, to_text};
use ft_files_core::query::{entry, Query};
use ft_files_core::rules::{Choice, Range, Rules, Zone, SECONDARY};
use ft_files_core::search::Stopped;
use ft_files_core::tier::Tier;

#[derive(Default)]
struct Memory {
    d: Mutex<Vec<u8>>,
    full: AtomicBool,
}

impl Store for Memory {
    fn read(&self, at: u64, to: &mut [u8]) -> io::Result<()> {
        let d = self.d.lock().unwrap();
        to.copy_from_slice(d.get(at as usize..at as usize + to.len()).ok_or(io::ErrorKind::UnexpectedEof)?);
        Ok(())
    }
    fn write(&self, at: u64, from: &[u8]) -> io::Result<()> {
        if self.full.load(Relaxed) {
            return Err(io::ErrorKind::StorageFull.into());
        }
        let mut d = self.d.lock().unwrap();
        let end = at as usize + from.len();
        if d.len() < end {
            d.resize(end, 0);
        }
        d[at as usize..end].copy_from_slice(from);
        Ok(())
    }
}

struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

#[derive(Clone)]
struct Node {
    parent: u64,
    name: String,
    folder: bool,
    /// When it changed last.
    date: u64,
}

/// The drive `C:`. Node 1 is its top.
struct World {
    nodes: BTreeMap<u64, Node>,
    next: u64,
    random: Random,
    /// What the change journal says: folders with changes, and folders that were deleted.
    changed: BTreeSet<u64>,
    deleted: Vec<u64>,
    /// The folders are read as by a version that kept no dates.
    undated: bool,
}

/// Names the rules of [`choice`] have in their paths.
const RULED: [&str; 8] = ["new", "project", "private", "AppData", "Local", "Temp", ".git", "objects"];

const WORDS: [&str; 19] = [
    "report", "Report", "in", "index", "node", "报告", "季度", "银行", "2026", "预算", "Ａ", "É", "main", ".md", " ",
    "-", "１２", ".PDF", ".ｐdf",
];

impl World {
    fn new(seed: u64) -> World {
        let mut w = World {
            nodes: BTreeMap::from([(1, Node { parent: 0, name: "C:".into(), folder: true, date: 0 })]),
            next: 2,
            random: Random(seed),
            changed: BTreeSet::new(),
            deleted: vec![],
            undated: false,
        };
        let users = w.make(1, "Users", true);
        let me = w.make(users, "me", true);
        w.make(me, "Documents", true);
        w.make(me, "Desktop", true);
        let windows = w.make(1, "Windows", true);
        w.make(windows, "Fonts", true);
        w
    }
    fn make(&mut self, parent: u64, name: &str, folder: bool) -> u64 {
        let id = self.next;
        self.next += 1;
        self.nodes.insert(id, Node { parent, name: name.into(), folder, date: id });
        self.changed.insert(parent);
        id
    }
    fn children(&self, id: u64) -> impl Iterator<Item = (u64, &Node)> {
        self.nodes.iter().filter(move |n| n.1.parent == id).map(|n| (*n.0, n.1))
    }
    fn find(&self, path: &str) -> Option<u64> {
        self.nodes.keys().copied().find(|n| self.path(*n).eq_ignore_ascii_case(path))
    }
    fn path(&self, mut id: u64) -> String {
        let mut parts = vec![];
        while id != 0 {
            parts.push(&*self.nodes[&id].name);
            id = self.nodes[&id].parent;
        }
        parts.reverse();
        parts.join("\\")
    }
    fn inside(&self, mut id: u64, top: u64) -> bool {
        while id != 0 && id != top {
            id = self.nodes[&id].parent;
        }
        id == top
    }
    fn folder(&mut self) -> u64 {
        let ruled = self.random.below(3) == 0;
        let fits = |n: &(&u64, &Node)| n.1.folder && (!ruled || *n.0 == 1 || RULED.contains(&&*n.1.name));
        let all: Vec<u64> = self.nodes.iter().filter(fits).map(|n| *n.0).collect();
        all[self.random.below(all.len())]
    }
    fn free_name(&mut self, parent: u64) -> String {
        loop {
            let name = match self.random.below(16) {
                0 => "node_modules".to_owned(),
                1 => "CACHEDIR.TAG".to_owned(),
                2..6 => RULED[self.random.below(RULED.len())].to_owned(),
                _ => (0..1 + self.random.below(4)).map(|_| WORDS[self.random.below(WORDS.len())]).collect(),
            };
            if !self.children(parent).any(|c| c.1.name.to_lowercase() == name.to_lowercase()) {
                return name;
            }
        }
    }
    fn delete(&mut self, id: u64) {
        let children: Vec<u64> = self.children(id).map(|c| c.0).collect();
        children.into_iter().for_each(|c| self.delete(c));
        let n = self.nodes.remove(&id).unwrap();
        self.changed.remove(&id);
        self.changed.insert(n.parent);
        if n.folder {
            self.deleted.push(id);
        }
    }
    fn change(&mut self) {
        let at = self.folder();
        // The first folders are what the ranges are about.
        let movable: Vec<u64> = self.nodes.keys().copied().filter(|n| *n > 8).collect();
        let some = (!movable.is_empty()).then(|| movable[self.random.below(movable.len())]);
        match (self.random.below(12), some) {
            // It is written. Two may be at the same time.
            (10 | 11, Some(n)) => {
                let date = self.next + self.random.below(3) as u64;
                let node = self.nodes.get_mut(&n).unwrap();
                node.date = date;
                self.changed.insert(node.parent);
            }
            (0, Some(n)) => self.delete(n),
            (1 | 2, Some(n)) => {
                let name = self.free_name(at);
                if !self.inside(at, n) {
                    let from = self.nodes[&n].parent;
                    self.changed.extend([from, at]);
                    let node = self.nodes.get_mut(&n).unwrap();
                    (node.parent, node.name) = (at, name);
                }
            }
            (r, _) => {
                let name = self.free_name(at);
                self.make(at, &name, r < 6 && name != "CACHEDIR.TAG");
            }
        }
    }
    fn listing(&self, id: u64) -> Listing {
        let mut l = Listing::default();
        for (n, c) in self.children(id) {
            l.push(c.folder, &c.name.encode_utf16().collect::<Vec<_>>(), c.folder.then_some(n));
            if !self.undated {
                l.date(c.date);
            }
        }
        l
    }
    /// What an index of this choice must have: folder, name, whether it is a folder.
    fn expected(&self, choice: &Choice) -> BTreeSet<(String, String, bool)> {
        let mut out = BTreeSet::new();
        let rules = &Rules::new(choice);
        let roots: Vec<_> = rules.roots().into_iter().filter_map(|(p, z)| Some((self.find(&p)?, z))).collect();
        for (root, zone) in roots {
            let mut todo = vec![(root, zone)];
            while let Some((id, mut zone)) = todo.pop() {
                let path = self.path(id);
                if self.children(id).any(|c| !c.1.folder && c.1.name == "CACHEDIR.TAG") {
                    match rules.cache() {
                        Some(z) => zone = z,
                        None => continue,
                    }
                }
                for (n, c) in self.children(id) {
                    if c.folder && is_excluded(choice, &path, &c.name) {
                        continue;
                    }
                    out.insert((path.clone(), c.name.clone(), c.folder));
                    if let Some(z) = c.folder.then(|| rules.child(zone, &c.name, || Some(path.clone()))).flatten() {
                        todo.push((n, z));
                    }
                }
            }
        }
        out
    }
}

fn is_excluded(choice: &Choice, folder: &str, name: &str) -> bool {
    choice.excluded.iter().any(|e| e.to_lowercase() == format!(r"{folder}\{name}").to_lowercase())
}

fn choice(range: Range) -> Choice {
    Choice {
        range,
        drives: vec!["C:".into()],
        personal: vec![r"C:\Users\me\Documents".into(), r"C:\Users\me\Desktop".into()],
        added: vec![r"C:\Windows\Fonts".into()],
        excluded: vec![],
        secondary: SECONDARY
            .iter()
            .map(|s| s.to_string())
            .chain([r"C:\Windows".into(), r"C:\project\new".into()])
            .collect(),
    }
}

fn read(ix: &mut Index, w: &World, to_read: ToRead) {
    let mut todo = to_read.0;
    while let Some(id) = todo.pop() {
        let Some(file) = ix.file(id) else { continue };
        if w.nodes.contains_key(&file.1) {
            todo.extend(ix.replace(id, file, &w.listing(file.1)).0);
        }
    }
}

fn choose(ix: &mut Index, w: &World, c: &Choice, store: &Memory) {
    let rules = Rules::new(c);
    let roots: Vec<Root> = rules
        .roots()
        .iter()
        .filter_map(|(p, _)| w.find(p))
        .map(|f| Root { drive: 0, file: f, path: w.path(f).encode_utf16().collect() })
        .collect();
    let to_read = ix.set_rules(rules, &roots);
    check_half_way(ix, c, store);
    read(ix, w, to_read);
    ix.settle();
}

/// While folders are being read again: every hit has a path, is not excluded or in an excluded folder, and is counted.
fn check_half_way(ix: &Index, c: &Choice, store: &Memory) {
    for q in ["re", "in", "new", "private", "desktop"] {
        let ask = |limit| {
            let query = Query::parse(q).unwrap();
            ix.search(&query, limit, 2, store, &AtomicBool::new(false)).unwrap()
        };
        let (found, few) = (ask(100_000), ask(3));
        assert_eq!((found.total, few.total), (found.hits.len() as u64, found.total), "{q}");
        assert_eq!(few.hits, found.hits[..found.hits.len().min(3)], "{q}");
        for h in &found.hits {
            let (path, name) = (ix.shown_path(h.folder).expect("a path"), to_text(&h.name));
            assert!(!h.is_folder || !is_excluded(c, &path, &name), r"{path}\{name}");
            let inside = path.to_lowercase() + r"\";
            assert!(!c.excluded.iter().any(|e| inside.starts_with(&(e.to_lowercase() + r"\"))), r"{path}\{name}");
        }
    }
}

fn catch_up(ix: &mut Index, w: &mut World, c: &Choice, store: &Memory) {
    for f in std::mem::take(&mut w.deleted) {
        ix.deleted(0, f);
    }
    check_half_way(ix, c, store);
    for (n, f) in std::mem::take(&mut w.changed).into_iter().enumerate() {
        if n % 8 == 7 {
            check_half_way(ix, c, store);
        }
        if let Some(id) = ix.folder(0, f) {
            read(ix, w, ToRead(vec![id]));
        }
    }
    ix.settle();
}

fn work(ix: &mut Index, store: &Memory, most: usize) {
    for _ in 0..most {
        let Some(job) = ix.job() else { break };
        ix.finish(job.run(store)).unwrap();
    }
}

fn compare(ix: &Index, w: &World, c: &Choice, store: &Memory) {
    let mut have = BTreeSet::new();
    let mut n = 0;
    ix.each(store, |path, name, folder| {
        n += 1;
        have.insert((path.to_owned(), to_text(name), folder));
    })
    .unwrap();
    let want = w.expected(c);
    let (extra, lost) = (have.difference(&want).collect::<Vec<_>>(), want.difference(&have).collect::<Vec<_>>());
    assert!(extra.is_empty() && lost.is_empty(), "extra {extra:?}, lost {lost:?}");
    assert_eq!((n, ix.names()), (want.len(), want.len() as u64), "one entry each, and counted right");
}

/// The hits as text, best first, and the total.
fn search(ix: &Index, q: &str, limit: usize, store: &Memory) -> (Vec<(String, String)>, u64) {
    let found = ix.search(&Query::parse(q).unwrap(), limit, 3, store, &AtomicBool::new(false)).unwrap();
    let hits = found.hits.iter().map(|h| (ix.shown_path(h.folder).unwrap(), to_text(&h.name)));
    (hits.collect(), found.total)
}

const QUERIES: [&str; 15] = [
    "re",
    "report",
    "in",
    "index.md",
    "报",
    "报告",
    "jd",
    "jidu",
    "yh",
    "yinhang",
    "2026 预算",
    "a",
    "é-",
    "report in",
    "12",
];

fn check_searches(ix: &Index, w: &World, c: &Choice, store: &Memory) {
    let rules = Rules::new(c);
    let all = w.expected(c);
    // REQ-1416: what is in a secondary place comes after everything else.
    let secondary = |h: &(String, String)| {
        rules.place(&h.0).unwrap() == Zone::Secondary
            || h.0
                .split('\\')
                .scan(String::new(), |p, part| {
                    if !p.is_empty() {
                        p.push('\\')
                    }
                    p.push_str(part);
                    Some(p.clone())
                })
                .any(|p| all.contains(&(p, "CACHEDIR.TAG".into(), false)))
    };
    for q in QUERIES {
        let Some(query) = Query::parse(q) else { continue };
        let want: HashSet<(String, String)> = all
            .iter()
            .filter(|(_, name, _)| {
                let mut kept = vec![];
                push_entry(&mut kept, false, &name.encode_utf16().collect::<Vec<_>>());
                let (name, folded, _) = entry(&kept[1..]);
                query.as_written(name, folded).is_some() || query.by_reading(name).is_some()
            })
            .map(|(p, n, _)| (p.clone(), n.clone()))
            .collect();
        let (hits, total) = search(ix, q, 100_000, store);
        assert_eq!(total, want.len() as u64, "{q}");
        assert_eq!(hits.iter().cloned().collect::<HashSet<_>>(), want, "{q}");
        let (few, same_total) = search(ix, q, 5, store);
        assert_eq!((&few[..], same_total), (&hits[..hits.len().min(5)], total), "{q}");
        assert!(hits.is_sorted_by_key(secondary), "{q}");
    }
    kinds(ix, w, &all, secondary, store);
}

/// REQ-1449: the files of a kind stand before every other name, those in secondary places after the rest of them, the
/// later ones first; and then the others as they would without a kind.
fn kinds(
    ix: &Index,
    w: &World,
    all: &BTreeSet<(String, String, bool)>,
    secondary: impl Fn(&(String, String)) -> bool,
    store: &Memory,
) {
    let dates: BTreeMap<(String, String), u64> =
        w.nodes.values().filter(|n| n.parent != 0).map(|n| ((w.path(n.parent), n.name.clone()), n.date)).collect();
    for (q, end) in [("pdf", "pdf"), (".PDF", "pdf"), ("md", "md")] {
        let found = ix.search(&Query::parse(q).unwrap(), 100_000, 3, store, &AtomicBool::new(false)).unwrap();
        let is_kind = |n: &str| {
            let mut folded = vec![];
            n.chars().for_each(|c| ft_common::text::fold_into(c, &mut folded));
            folded.into_iter().collect::<String>().ends_with(&format!(".{end}"))
        };
        let mut want: Vec<_> = all
            .iter()
            .filter(|(_, name, folder)| !folder && is_kind(name))
            .map(|(p, n, _)| {
                let at = (p.clone(), n.clone());
                (secondary(&at), std::cmp::Reverse(dates[&at]))
            })
            .collect();
        want.sort();
        let have: Vec<_> = found
            .hits
            .iter()
            .filter_map(|h| {
                let at = (ix.shown_path(h.folder).unwrap(), to_text(&h.name));
                Some((secondary(&at), std::cmp::Reverse(h.rank.date()?)))
            })
            .collect();
        assert_eq!(have, want, "{q}");
        assert!(found.hits.iter().take(want.len()).all(|h| h.rank.date().is_some()), "{q}");
        assert_eq!(found.hits.len() as u64, found.total);
        let few = ix.search(&Query::parse(q).unwrap(), 4, 2, store, &AtomicBool::new(false)).unwrap();
        assert_eq!((&few.hits[..], few.total), (&found.hits[..found.hits.len().min(4)], found.total), "{q}");
    }
}

fn new_index(w: &World, c: &Choice, tier: Tier, store: &Memory) -> Index {
    let mut ix = Index::new(Rules::new(c), tier);
    ix.drives.push(Drive { letter: "C:".into(), serial: 5, journal: 6, next: 7 });
    choose(&mut ix, w, c, store);
    ix
}

#[test]
fn follows_a_drive_that_changes_at_random() {
    let more = std::env::var("FT_FILES_SEEDS").ok().and_then(|n| n.parse().ok());
    let seeds = std::sync::atomic::AtomicU64::new(1);
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| loop {
                let seed = seeds.fetch_add(1, Relaxed);
                if seed > more.unwrap_or(8) {
                    break;
                }
                follow(seed);
            });
        }
    });
}

fn follow(seed: u64) {
    let mut w = World::new(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    (0..200).for_each(|_| w.change());
    let mut c = choice([Range::All, Range::Usual, Range::Personal][seed as usize % 3]);
    let store = Memory::default();
    let mut ix = new_index(&w, &c, Tier::ALL[seed as usize % 3], &store);
    (w.changed, w.deleted) = Default::default();
    for round in 0..40 {
        for _ in 0..w.random.below(30) {
            w.change();
        }
        catch_up(&mut ix, &mut w, &c, &store);
        compare(&ix, &w, &c, &store);
        match w.random.below(6) {
            0 => {
                c.range = [Range::All, Range::Usual, Range::Personal][w.random.below(3)];
                let paths = [r"C:\Users\me\Desktop", r"C:\new\project\private", r"c:\PROJECT", r"C:\new\private"];
                c.excluded = paths.iter().filter(|_| w.random.below(2) == 0).map(|p| p.to_string()).collect();
                choose(&mut ix, &w, &c, &store);
                compare(&ix, &w, &c, &store);
            }
            1 => ix.set_tier(Tier::ALL[w.random.below(3)]),
            3 => {
                ix.tighten(&store).unwrap();
                compare(&ix, &w, &c, &store);
            }
            2 => {
                let mut file = vec![];
                ix.save(&mut file).unwrap();
                ix.saved();
                ix = Index::load(&file[..], Rules::new(&c), ix.tier()).unwrap();
                assert_eq!(ix.drives[0].next, 7);
                compare(&ix, &w, &c, &store);
            }
            _ => work(&mut ix, &store, 3),
        }
        if round % 8 == 0 {
            check_searches(&ix, &w, &c, &store);
        }
    }
}

/// Many files, so that there are many blocks and folders in several of them.
fn big(files: usize) -> World {
    let mut w = World::new(99);
    let documents = w.find(r"C:\Users\me\Documents").unwrap();
    let modules = w.make(1, "node_modules", true);
    for (i, top) in [1, documents, modules].into_iter().enumerate() {
        let many = w.make(top, "many", true);
        // Few in the personal folders, as on a real computer.
        for n in 0..if top == documents { files / 10 } else { files } {
            let folder = if n % 3 == 0 { many } else { top };
            w.make(
                folder,
                &format!("{} 文件 {} of {i}.{}", WORDS[n % 10], n * 7919 % files, ["txt", "docx", "rs"][n % 3]),
                false,
            );
        }
    }
    (w.changed, w.deleted) = Default::default();
    w
}

#[test]
fn every_tier_gives_the_same_answers() {
    let w = big(30_000);
    let c = choice(Range::All);
    let store = Memory::default();
    let mut ix = new_index(&w, &c, Tier::Plain, &store);
    let ask = |ix: &Index| {
        ["re", "report", "报告", "txt of 2", "yh", "jiduw", "29999", "zzzz", "docx", ".txt"].map(|q| search(ix, q, 50, &store))
    };
    let first = ask(&ix);
    assert!(first[0].1 > 10_000 && first[4].1 > 100, "{} {}", first[0].1, first[4].1);
    let mut memory = vec![];
    for tier in [Tier::Plain, Tier::Drive, Tier::Packed, Tier::Drive, Tier::Plain, Tier::Packed] {
        ix.set_tier(tier);
        work(&mut ix, &store, 7);
        assert_eq!(ask(&ix), first, "half way to {tier:?}");
        work(&mut ix, &store, usize::MAX);
        assert_eq!(ask(&ix), first, "{tier:?}");
        memory.push(ix.memory());
    }
    let stored = ix.stored();
    assert!(memory[1] < memory[2] && memory[2] < memory[0], "{memory:?}");
    assert_eq!([memory[3], memory[4], memory[5]], [memory[1], memory[0], memory[2]]);
    assert_eq!(stored, store.d.lock().unwrap().len() as u64, "another tier writes nothing again");
    compare(&ix, &w, &c, &store);
}

#[test]
fn a_folder_rewritten_again_and_again_takes_no_more_room() {
    let mut w = big(20_000);
    let c = choice(Range::All);
    let store = Memory::default();
    let mut ix = new_index(&w, &c, Tier::Packed, &store);
    work(&mut ix, &store, usize::MAX);
    let before = (ix.memory(), ix.stored());
    let documents = w.find(r"C:\Users\me\Documents").unwrap();
    for n in 0..60 {
        w.make(documents, &format!("again {n}"), false);
        catch_up(&mut ix, &mut w, &c, &store);
        work(&mut ix, &store, usize::MAX);
        if n % 5 == 0 {
            ix.save(io::sink()).unwrap();
            ix.saved();
        }
    }
    let after = (ix.memory(), ix.stored());
    assert!(after.0 < before.0 * 3 / 2 && after.1 < before.1 * 5, "{before:?} {after:?}");
    compare(&ix, &w, &c, &store);
}

#[test]
fn a_smaller_choice_takes_less_memory() {
    let mut w = big(20_000);
    let modules = w.find(r"C:\node_modules").unwrap();
    for n in 0..9_000 {
        w.make(modules, &format!("package {n}"), true);
    }
    let store = Memory::default();
    let mut c = choice(Range::All);
    let mut ix = new_index(&w, &c, Tier::Plain, &store);
    work(&mut ix, &store, usize::MAX);
    let before = ix.memory();
    assert!(!ix.is_loose());
    c.range = Range::Personal;
    choose(&mut ix, &w, &c, &store);
    assert!(ix.is_loose());
    ix.tighten(&store).unwrap();
    work(&mut ix, &store, usize::MAX);
    assert!(!ix.is_loose() && ix.memory() < before / 5, "{} of {before}", ix.memory());
    compare(&ix, &w, &c, &store);
    check_searches(&ix, &w, &c, &store);
    // Nothing the last saved table refers to is written over before the next one is there.
    ix.save(io::sink()).unwrap();
    ix.saved();
    c.range = Range::All;
    choose(&mut ix, &w, &c, &store);
    work(&mut ix, &store, usize::MAX);
    compare(&ix, &w, &c, &store);
}

/// The folders that are still to be read are in every saved index, also after a save that came to nothing.
#[test]
fn what_is_still_to_be_read_is_saved_every_time() {
    let w = big(500);
    let c = choice(Range::All);
    let store = Memory::default();
    let mut ix = new_index(&w, &c, Tier::Packed, &store);
    let id = ix.folders(0).last().unwrap();
    let there = ix.file(id).unwrap();
    ix.unread = vec![there, (0, u64::MAX)];
    for _ in 0..2 {
        let mut file = vec![];
        ix.save(&mut file).unwrap();
        assert_eq!(Index::load(&file[..], Rules::new(&c), Tier::Packed).unwrap().unread, [there]);
    }
}

/// The file an older version wrote is good for searching, and says that the dates are to be read.
#[test]
fn an_index_from_before_the_dates() {
    let c = choice(Range::All);
    let store = Memory::default();
    let (mut w, mut ix) = small(&["C:\\new\\", r"C:\new\a.pdf", r"C:\new\b.pdf"], &c, &store);
    let ask = |ix: &Index| {
        let found = ix.search(&Query::parse("pdf").unwrap(), 9, 1, &store, &AtomicBool::new(false)).unwrap();
        found.hits.iter().map(|h| (to_text(&h.name), h.rank.date())).collect::<Vec<_>>()
    };
    let new = ask(&ix);
    assert!(new[0].0 == "b.pdf" && new.iter().all(|h| h.1.is_some()), "{new:?}");

    let mut file = vec![];
    ix.save(&mut file).unwrap();
    let mut again = Index::load(&file[..], Rules::new(&c), ix.tier()).unwrap();
    assert_eq!((ask(&again), again.take_undated()), (new.clone(), false));
    let folder = again.folder(0, w.find(r"C:\new").unwrap()).unwrap();
    assert!(again.has_dates(folder) && !again.has_dates(again.folder(0, 1).unwrap()));

    // No name has a date in it. One piece: its length, its sum, then the first mark, the rest, how many words there are
    // for the folders with dates, none here, and the mark again.
    w.undated = true;
    let mut file = vec![];
    new_index(&w, &c, ix.tier(), &store).save(&mut file).unwrap();
    w.undated = false;
    let mut old = file[12..].to_vec();
    assert_eq!(old.len(), u32::from_le_bytes(file[..4].try_into().unwrap()) as usize);
    let end = old.len() - 12;
    assert_eq!(old.drain(end..end + 4).collect::<Vec<_>>(), [0; 4]);
    old[..8].copy_from_slice(b"FTfiles1");
    old[end..].copy_from_slice(b"FTfiles1");
    let sum = ft_files_core::block::sum(&old).to_le_bytes();
    let old = [&(old.len() as u32).to_le_bytes()[..], &sum, &old].concat();
    let mut before = Index::load(&old[..], Rules::new(&c), ix.tier()).unwrap();
    assert_eq!((before.take_undated(), before.take_undated(), before.has_dates(folder)), (true, false, false));
    let mut found = ask(&before);
    found.sort();
    assert_eq!(found, [("a.pdf".to_string(), None), ("b.pdf".to_string(), None)]);
    let all = ToRead(before.folders(0).collect());
    read(&mut before, &w, all);
    before.settle();
    assert_eq!(ask(&before), new);
    assert!(before.has_dates(folder));
}

#[test]
fn a_full_drive_and_damage() {
    let w = big(20_000);
    let c = choice(Range::All);
    let store = Memory::default();
    store.full.store(true, Relaxed);
    let mut ix = new_index(&w, &c, Tier::Drive, &store);
    work(&mut ix, &store, usize::MAX);
    assert!(ix.unwritten());
    compare(&ix, &w, &c, &store);
    let mut whole = vec![];
    ix.save(&mut whole).unwrap();
    compare(&Index::load(&whole[..], Rules::new(&c), Tier::Drive).unwrap(), &w, &c, &store);
    let memory = ix.memory();
    store.full.store(false, Relaxed);
    ix.write_again();
    work(&mut ix, &store, usize::MAX);
    assert!(!ix.unwritten() && ix.memory() < memory);
    compare(&ix, &w, &c, &store);

    let mut file = vec![];
    ix.save(&mut file).unwrap();
    ix.saved();
    for at in [0, 5, 40, file.len() / 2, file.len() - 1] {
        let mut f = file.clone();
        f[at] ^= 0x40;
        assert!(Index::load(&f[..], Rules::new(&c), Tier::Drive).is_err(), "byte {at}");
        assert!(Index::load(&file[..at], Rules::new(&c), Tier::Drive).is_err(), "cut at {at}");
    }
    let query = Query::parse("re").unwrap();
    let ask = |stop: bool| ix.search(&query, 8, 4, &store, &AtomicBool::new(stop));
    assert!(ask(false).is_ok());
    assert_eq!(ask(true), Err(Stopped::Asked));
    let middle = store.d.lock().unwrap().len() / 2;
    store.d.lock().unwrap()[middle] ^= 1;
    assert_eq!(ask(false), Err(Stopped::Damaged));
}

#[test]
fn a_cache_over_the_personal_folders() {
    let mut w = World::new(5);
    let me = w.find(r"C:\Users\me").unwrap();
    let documents = w.find(r"C:\Users\me\Documents").unwrap();
    w.make(documents, "report", false);
    w.make(me, "CACHEDIR.TAG", false);
    w.make(1, "CACHEDIR.TAG", false);
    let store = Memory::default();
    let mut c = choice(Range::Usual);
    let mut ix = new_index(&w, &c, Tier::Plain, &store);
    compare(&ix, &w, &c, &store);
    for range in [Range::Personal, Range::Usual, Range::All, Range::Usual, Range::Personal, Range::All, Range::Personal]
    {
        c.range = range;
        choose(&mut ix, &w, &c, &store);
        compare(&ix, &w, &c, &store);
    }
}

/// A drive with these files and folders, folders ending with a separator, and its index.
fn small(paths: &[&str], c: &Choice, store: &Memory) -> (World, Index) {
    let mut w = World::new(3);
    for path in paths {
        let (over, name) = path.trim_end_matches('\\').rsplit_once('\\').unwrap();
        let over = w.find(over).unwrap();
        w.make(over, name, path.ends_with('\\'));
    }
    (w.changed, w.deleted) = Default::default();
    let ix = new_index(&w, c, Tier::Plain, store);
    compare(&ix, &w, c, store);
    (w, ix)
}

/// The rules are asked again about what is in a folder that moves, however deep a path among them goes.
#[test]
fn a_folder_moved_to_where_a_rule_reaches_into_it() {
    let store = Memory::default();
    let mut c = choice(Range::Usual);
    c.excluded = vec![r"C:\new\project\deep\private".into()];
    c.secondary.push(r"C:\new\project\deep\build".into());
    let (mut w, mut ix) = small(
        &[
            r"C:\old\",
            r"C:\new\",
            r"C:\old\project\",
            r"C:\old\project\deep\",
            r"C:\old\project\deep\private\",
            r"C:\old\project\deep\private\report",
            r"C:\old\project\deep\build\",
            r"C:\old\project\deep\build\report",
            r"C:\old\local\",
            r"C:\old\local\Temp\",
            r"C:\old\local\Temp\report",
        ],
        &c,
        &store,
    );
    assert_eq!(search(&ix, "report", 9, &store).1, 3);
    let (old, new) = (w.find(r"C:\old").unwrap(), w.find(r"C:\new").unwrap());
    let (project, local) = (w.find(r"C:\old\project").unwrap(), w.find(r"C:\old\local").unwrap());
    for (at, name, found) in [(new, "AppData", 0), (old, "other", 3), (new, "AppData", 0), (old, "old", 3)] {
        w.nodes.get_mut(&project).unwrap().parent = at;
        // `other\local\Temp` is a folder like any other, `AppData\local\Temp` is not.
        w.nodes.get_mut(&old).unwrap().name = name.into();
        w.changed.extend([1, old, new]);
        catch_up(&mut ix, &mut w, &c, &store);
        compare(&ix, &w, &c, &store);
        assert_eq!(search(&ix, "report", 9, &store).1, found, "{name}");
        assert_eq!(ix.folder(0, local).and_then(|f| ix.shown_path(f)).unwrap(), format!(r"C:\{name}\local"));
    }
}

/// What is in an excluded folder is not found from the moment its path is known, not only once all has been read.
#[test]
fn a_rename_that_makes_a_folder_an_excluded_one() {
    let store = Memory::default();
    let mut c = choice(Range::All);
    c.excluded = vec![r"C:\new\private".into()];
    let paths = [r"C:\old\", r"C:\old\report", r"C:\old\private\", r"C:\old\private\a\", r"C:\old\private\a\report"];
    let (mut w, mut ix) = small(&paths, &c, &store);
    assert_eq!(search(&ix, "report", 9, &store).1, 2);
    let old = w.find(r"C:\old").unwrap();
    w.nodes.get_mut(&old).unwrap().name = "new".into();
    let top = ix.folder(0, 1).unwrap();
    let to_read = ix.replace(top, (0, 1), &w.listing(1));
    let left = (vec![(r"C:\new".to_owned(), "report".to_owned())], 1);
    assert_eq!(search(&ix, "report", 9, &store), left);
    assert_eq!(search(&ix, "private", 9, &store).1, 0);
    read(&mut ix, &w, to_read);
    ix.settle();
    assert_eq!(search(&ix, "report", 9, &store), left);
    compare(&ix, &w, &c, &store);
}

#[test]
fn an_excluded_folder_is_not_in_the_results_itself() {
    let store = Memory::default();
    let mut c = choice(Range::All);
    let (w, mut ix) = small(&[r"C:\Users\me\Desktop\desktop.ini", r"C:\Users\me\Documents\Desktop\"], &c, &store);
    let names = ix.names();
    assert_eq!(search(&ix, "desktop", 9, &store).1, 3);
    c.excluded = vec![r"C:\Users\me\Desktop".into()];
    choose(&mut ix, &w, &c, &store);
    let only = (r"C:\Users\me\Documents".to_owned(), "Desktop".to_owned());
    assert_eq!(search(&ix, "desktop", 9, &store), (vec![only], 1));
    assert_eq!(ix.names(), names - 2);
    compare(&ix, &w, &c, &store);
    c.excluded.clear();
    choose(&mut ix, &w, &c, &store);
    assert_eq!((search(&ix, "desktop", 9, &store).1, ix.names()), (3, names));
}

/// A link to a folder is not walked into, but it is a folder in the results: excluded, it is not there either.
#[test]
fn an_excluded_link_to_a_folder() {
    let c = Choice { excluded: vec![r"C:\link".into()], ..choice(Range::All) };
    let mut ix = Index::new(Rules::new(&c), Tier::Plain);
    ix.drives.push(Drive { letter: "C:".into(), serial: 5, journal: 6, next: 7 });
    let root = Root { drive: 0, file: 1, path: "C:".encode_utf16().collect() };
    let top = ix.set_rules(Rules::new(&c), &[root]).0[0];
    let mut l = Listing::default();
    l.push(true, &"Link".encode_utf16().collect::<Vec<_>>(), None);
    l.push(true, &"link 2".encode_utf16().collect::<Vec<_>>(), None);
    ix.replace(top, (0, 1), &l);
    ix.settle();
    assert_eq!(search(&ix, "link", 9, &Memory::default()), (vec![("C:".into(), "link 2".into())], 1));
}

/// The best one is found with the smallest limit, in whichever form it begins with what was typed.
#[test]
fn full_width_digits_are_ranked_like_others() {
    let store = Memory::default();
    let c = choice(Range::All);
    for best in ["１２", "１２ 12"] {
        let (_, ix) = small(&[r"C:\a 12", r"C:\12345678", &format!(r"C:\{best}"), r"C:\b 12"], &c, &store);
        assert_eq!(search(&ix, "12", 1, &store), (vec![("C:".into(), best.into())], 4));
    }
}

#[test]
fn a_root_with_the_longest_path_there_is() {
    let path: String = format!(r"C:\{}", vec!["报".repeat(200); 160].join(r"\"));
    assert!(path.len() > 90_000 && path.encode_utf16().count() < 32_767);
    let c = Choice { added: vec![path.clone()], ..choice(Range::Personal) };
    let mut ix = Index::new(Rules::new(&c), Tier::Plain);
    ix.drives.push(Drive { letter: "C:".into(), serial: 5, journal: 6, next: 7 });
    let root = Root { drive: 0, file: 1, path: path.encode_utf16().collect() };
    let top = ix.set_rules(Rules::new(&c), &[root]).0[0];
    let mut l = Listing::default();
    l.push(false, &"report".encode_utf16().collect::<Vec<_>>(), None);
    ix.replace(top, (0, 1), &l);
    let mut file = vec![];
    ix.save(&mut file).unwrap();
    let ix = Index::load(&file[..], Rules::new(&c), Tier::Plain).unwrap();
    assert_eq!(ix.path(top).unwrap(), path.encode_utf16().collect::<Vec<_>>());
    assert_eq!(search(&ix, "report", 9, &Memory::default()), (vec![(path, "report".into())], 1));
}
