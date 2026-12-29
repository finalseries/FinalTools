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
}

/// The drive `C:`. Node 1 is its top.
struct World {
    nodes: BTreeMap<u64, Node>,
    next: u64,
    random: Random,
    /// What the change journal says: folders with changes, and folders that were deleted.
    changed: BTreeSet<u64>,
    deleted: Vec<u64>,
}

const WORDS: [&str; 16] = [
    "report", "Report", "in", "index", "node", "报告", "季度", "银行", "2026", "预算", "Ａ", "É", "main", ".md", " ",
    "-",
];

impl World {
    fn new(seed: u64) -> World {
        let mut w = World {
            nodes: BTreeMap::from([(1, Node { parent: 0, name: "C:".into(), folder: true })]),
            next: 2,
            random: Random(seed),
            changed: BTreeSet::new(),
            deleted: vec![],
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
        self.nodes.insert(id, Node { parent, name: name.into(), folder });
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
        let all: Vec<u64> = self.nodes.iter().filter(|n| n.1.folder).map(|n| *n.0).collect();
        all[self.random.below(all.len())]
    }
    fn free_name(&mut self, parent: u64) -> String {
        loop {
            let name = match self.random.below(12) {
                0 => "node_modules".to_owned(),
                1 => "CACHEDIR.TAG".to_owned(),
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
        match (self.random.below(10), some) {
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
        }
        l
    }
    /// What an index of this choice must have: folder, name, whether it is a folder, its zone.
    fn expected(&self, rules: &Rules) -> BTreeSet<(String, String, bool)> {
        let mut out = BTreeSet::new();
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

fn choice(range: Range) -> Choice {
    Choice {
        range,
        drives: vec!["C:".into()],
        personal: vec![r"C:\Users\me\Documents".into(), r"C:\Users\me\Desktop".into()],
        added: vec![r"C:\Windows\Fonts".into()],
        excluded: vec![],
        secondary: SECONDARY.iter().map(|s| s.to_string()).chain([r"C:\Windows".into()]).collect(),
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

fn choose(ix: &mut Index, w: &World, c: &Choice) {
    let rules = Rules::new(c);
    let roots: Vec<Root> = rules
        .roots()
        .iter()
        .filter_map(|(p, _)| w.find(p))
        .map(|f| Root { drive: 0, file: f, path: w.path(f).encode_utf16().collect() })
        .collect();
    let to_read = ix.set_rules(rules, &roots);
    read(ix, w, to_read);
    ix.settle();
}

fn catch_up(ix: &mut Index, w: &mut World) {
    for f in std::mem::take(&mut w.deleted) {
        ix.deleted(0, f);
    }
    for f in std::mem::take(&mut w.changed) {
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
    let want = w.expected(&Rules::new(c));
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

const QUERIES: [&str; 14] = [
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
];

fn check_searches(ix: &Index, w: &World, c: &Choice, store: &Memory) {
    let rules = Rules::new(c);
    let all = w.expected(&rules);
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
        assert!(hits.is_sorted_by_key(secondary), "{q}");
    }
}

fn new_index(w: &World, c: &Choice, tier: Tier) -> Index {
    let mut ix = Index::new(Rules::new(c), tier);
    ix.drives.push(Drive { letter: "C:".into(), serial: 5, journal: 6, next: 7 });
    choose(&mut ix, w, c);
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
    let mut ix = new_index(&w, &c, Tier::ALL[seed as usize % 3]);
    (w.changed, w.deleted) = Default::default();
    for round in 0..40 {
        for _ in 0..w.random.below(30) {
            w.change();
        }
        catch_up(&mut ix, &mut w);
        compare(&ix, &w, &c, &store);
        match w.random.below(6) {
            0 => {
                c.range = [Range::All, Range::Usual, Range::Personal][w.random.below(3)];
                c.excluded = if w.random.below(2) == 0 { vec![] } else { vec![r"C:\Users\me\Desktop".into()] };
                choose(&mut ix, &w, &c);
                compare(&ix, &w, &c, &store);
            }
            1 => ix.set_tier(Tier::ALL[w.random.below(3)]),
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
    let mut ix = new_index(&w, &c, Tier::Plain);
    let ask = |ix: &Index| {
        ["re", "report", "报告", "txt of 2", "yh", "jiduw", "29999", "zzzz"].map(|q| search(ix, q, 50, &store))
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
    let mut ix = new_index(&w, &c, Tier::Packed);
    work(&mut ix, &store, usize::MAX);
    let before = (ix.memory(), ix.stored());
    let documents = w.find(r"C:\Users\me\Documents").unwrap();
    for n in 0..60 {
        w.make(documents, &format!("again {n}"), false);
        catch_up(&mut ix, &mut w);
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
fn a_full_drive_and_damage() {
    let w = big(20_000);
    let c = choice(Range::All);
    let store = Memory::default();
    store.full.store(true, Relaxed);
    let mut ix = new_index(&w, &c, Tier::Drive);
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
    let mut ix = new_index(&w, &c, Tier::Plain);
    compare(&ix, &w, &c, &store);
    for range in [Range::Personal, Range::Usual, Range::All, Range::Usual, Range::Personal, Range::All, Range::Personal]
    {
        c.range = range;
        choose(&mut ix, &w, &c);
        compare(&ix, &w, &c, &store);
    }
}
