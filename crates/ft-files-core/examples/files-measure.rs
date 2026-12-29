//! Reads the names under a folder for so many seconds and measures the index with them: memory, time to pack, time
//! to search in each tier. Prints numbers only, never a name.
//! `cargo run --release -p ft-files-core --example files-measure -- C:\ 30 16` takes every folder in sixteen times, as if there were
//! so many drives, and gives the shortest and the middle time: other programs only ever add to the first.
//! `-- han 2` makes up so many million Chinese names instead, for the search by readings.

use std::fs::File;
use std::io;
use std::os::windows::fs::{FileExt, MetadataExt, OpenOptionsExt};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use ft_files_core::block::{Listing, Store};
use ft_files_core::index::{Drive, Index, Root};
use ft_files_core::query::Query;
use ft_files_core::rules::{Choice, Range, Rules, SECONDARY};
use ft_files_core::tier::Tier;

struct OnDisk(File);

impl Store for OnDisk {
    fn read(&self, at: u64, to: &mut [u8]) -> io::Result<()> {
        let n = self.0.seek_read(to, at)?;
        if n == to.len() {
            Ok(())
        } else {
            Err(io::ErrorKind::UnexpectedEof.into())
        }
    }
    fn write(&self, mut at: u64, mut from: &[u8]) -> io::Result<()> {
        while !from.is_empty() {
            let n = self.0.seek_write(from, at)?;
            if n == 0 {
                return Err(io::ErrorKind::WriteZero.into());
            }
            (at, from) = (at + n as u64, &from[n..]);
        }
        Ok(())
    }
}

fn list(path: &PathBuf, next: &AtomicUsize, found: &mut Vec<(u64, PathBuf)>) -> Listing {
    let mut l = Listing::default();
    for e in std::fs::read_dir(path).into_iter().flatten().flatten() {
        use std::os::windows::ffi::OsStrExt;
        let name: Vec<u16> = e.file_name().encode_wide().collect();
        let attributes = e.metadata().map_or(0, |m| m.file_attributes());
        let folder = attributes & 0x10 != 0;
        let number = (folder && attributes & 0x400 == 0).then(|| next.fetch_add(1, Relaxed) as u64);
        l.push(folder, &name, number);
        found.extend(number.map(|n| (n, e.path())));
    }
    l
}

fn jobs(ix: &Mutex<Index>, store: &OnDisk) -> Duration {
    let t = Instant::now();
    std::thread::scope(|s| {
        for _ in 0..8 {
            s.spawn(|| loop {
                let Some(job) = ix.lock().unwrap().job() else { break };
                let done = job.run(store);
                ix.lock().unwrap().finish(done).unwrap();
            });
        }
    });
    t.elapsed()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args[1] == "han" {
        return han(args[2].parse().unwrap());
    }
    let (top, seconds) = (args[1].trim_end_matches('\\').to_owned(), args[2].parse().unwrap());
    let copies: u8 = args.get(3).map_or(1, |n| n.parse().unwrap());
    let letter = |k: u8| format!("{}:", (b'C' + k) as char);
    let home = std::env::var("USERPROFILE").unwrap();
    let choice = Choice {
        range: Range::All,
        drives: (0..copies).map(letter).collect(),
        personal: ["Desktop", "Documents", "Downloads", "Pictures", "Music", "Videos"]
            .map(|d| format!("{home}\\{d}"))
            .into(),
        added: vec![],
        excluded: vec![],
        secondary: SECONDARY.iter().map(|s| s.to_string()).chain([r"C:\Windows".into()]).collect(),
    };
    let mut ix = Index::new(Rules::new(&choice), Tier::Plain);
    ix.drives = (0..copies).map(|k| Drive { letter: letter(k), serial: 0, journal: 0, next: 0 }).collect();
    let root = |k| Root { drive: k, file: 1, path: format!("{}{}", letter(k), &top[2..]).encode_utf16().collect() };
    ix.set_rules(Rules::new(&choice), &(0..copies).map(root).collect::<Vec<_>>());
    let ix = Mutex::new(ix);
    let (next, waiting) = (AtomicUsize::new(2), AtomicUsize::new(1));
    let stack = Mutex::new(vec![(1u64, PathBuf::from(format!("{top}\\")))]);
    let (taking, t) = (AtomicUsize::new(0), Instant::now());
    std::thread::scope(|s| {
        for _ in 0..12 {
            s.spawn(|| {
                while waiting.load(Relaxed) > 0 && t.elapsed() < Duration::from_secs(seconds) {
                    let Some((file, path)) = stack.lock().unwrap().pop() else {
                        std::thread::sleep(Duration::from_micros(200));
                        continue;
                    };
                    let mut found = Vec::new();
                    let l = list(&path, &next, &mut found);
                    let mut g = ix.lock().unwrap();
                    let own = Instant::now();
                    for k in 0..copies {
                        if let Some(id) = g.folder(k, file) {
                            g.replace(id, (k, file), &l);
                        }
                    }
                    taking.fetch_add(own.elapsed().as_nanos() as usize, Relaxed);
                    drop(g);
                    waiting.fetch_add(found.len(), Relaxed);
                    stack.lock().unwrap().extend(found);
                    waiting.fetch_sub(1, Relaxed);
                }
            });
        }
    });
    let names = ix.lock().unwrap().names();
    println!(
        "{names} names read in {:.0} s, finished: {}; taking them in {:.2} s",
        t.elapsed().as_secs_f64(),
        waiting.load(Relaxed) == 0,
        taking.load(Relaxed) as f64 / 1e9
    );
    ix.lock().unwrap().save(io::sink()).unwrap();
    let file = std::env::temp_dir().join(format!("ft-files-measure-{}", std::process::id()));
    let store = OnDisk(
        // It has names in it: it goes with the process, whatever happens.
        File::options().read(true).write(true).create_new(true).custom_flags(0x0400_0000).open(file).unwrap(),
    );
    for tier in Tier::ALL {
        ix.lock().unwrap().set_tier(tier);
        let work = jobs(&ix, &store);
        let g = ix.lock().unwrap();
        println!(
            "{tier:?}: made in {:.1} s, {} MB in memory ({} allowed), {} MB on the drive",
            work.as_secs_f64(),
            g.memory() >> 20,
            tier.most(names) >> 20,
            g.stored() >> 20
        );
        for q in ["in", "report", "config", ".json", "main test", "bg"] {
            let (query, stop) = (Query::parse(q).unwrap(), AtomicBool::new(false));
            let mut total = 0;
            let mut time = |threads: usize| {
                let mut times: Vec<f64> = (0..5)
                    .map(|_| {
                        let t = Instant::now();
                        total = g.search(&query, 200, threads, &store, &stop).unwrap().total;
                        t.elapsed().as_secs_f64() * 1e3
                    })
                    .collect();
                times.sort_by(f64::total_cmp);
                (times[0], times[2])
            };
            let (one, eight) = (time(1), time(8));
            println!(
                "  {q:>10}: 1 thread {:6.1} ms (middle {:6.1}); 8 threads {:6.1} ms (middle {:6.1}); {total} found",
                one.0, one.1, eight.0, eight.1
            );
        }
    }
    let mut g = ix.into_inner().unwrap();
    // Folders that are read again: what taking them in and packing costs, in the last tier.
    let some: Vec<u32> = (0..200_000).step_by(100).filter(|d| g.file(*d).is_some()).collect();
    let mut l = Listing::default();
    (0..50).for_each(|n| l.push(false, &format!("changed file {n}.txt").encode_utf16().collect::<Vec<_>>(), None));
    let t = Instant::now();
    some.iter().for_each(|d| drop(g.replace(*d, g.file(*d).unwrap(), &l)));
    println!("{} folders of 50 files taken in again: {:.1} ms", some.len(), t.elapsed().as_secs_f64() * 1e3);
    let t = Instant::now();
    g.settle();
    println!("folders that went looked for: {:.1} ms", t.elapsed().as_secs_f64() * 1e3);
    let g = Mutex::new(g);
    println!("blocks packed again: {:.1} ms", jobs(&g, &store).as_secs_f64() * 1e3);
    let (mut g, mut table) = (g.into_inner().unwrap(), Vec::new());
    let t = Instant::now();
    g.save(&mut table).unwrap();
    let saved = t.elapsed();
    let t = Instant::now();
    let back = Index::load(&table[..], Rules::new(&choice), Tier::Drive).unwrap();
    println!(
        "table: {} MB, made in {:.2} s, read in {:.2} s, {} names",
        table.len() >> 20,
        saved.as_secs_f64(),
        t.elapsed().as_secs_f64(),
        back.names()
    );
}

/// Names of two to nine of the 3,000 or so first common characters, a thousand in a folder.
fn han(millions: usize) {
    let choice = Choice {
        range: Range::All,
        drives: vec!["C:".into()],
        personal: vec![],
        added: vec![],
        excluded: vec![],
        secondary: vec![],
    };
    let mut ix = Index::new(Rules::new(&choice), Tier::Packed);
    ix.drives.push(Drive { letter: "C:".into(), serial: 0, journal: 0, next: 0 });
    let root =
        ix.set_rules(Rules::new(&choice), &[Root { drive: 0, file: 1, path: "C:".encode_utf16().collect() }]).0[0];
    let mut top = Listing::default();
    (0..millions as u64 * 1000)
        .for_each(|n| top.push(true, &format!("{n}").encode_utf16().collect::<Vec<_>>(), Some(n + 2)));
    let mut seed = 7u64;
    let mut random = |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % n
    };
    for id in ix.replace(root, (0, 1), &top).0 {
        let mut l = Listing::default();
        for _ in 0..1000 {
            let mut name: Vec<u16> = (0..2 + random(8)).map(|_| 0x4E00 + (random(140) * random(140)) as u16).collect();
            name.extend(".docx".encode_utf16());
            l.push(false, &name, None);
        }
        let file = ix.file(id).unwrap();
        ix.replace(id, file, &l);
    }
    let file = std::env::temp_dir().join(format!("ft-files-measure-{}", std::process::id()));
    let store =
        OnDisk(File::options().read(true).write(true).create_new(true).custom_flags(0x0400_0000).open(file).unwrap());
    let ix = Mutex::new(ix);
    for tier in Tier::ALL {
        ix.lock().unwrap().set_tier(tier);
        println!("{tier:?}: made in {:.1} s", jobs(&ix, &store).as_secs_f64());
        for q in ["bg", "yi", "jdbg", "zhongyi", "报告"] {
            let g = ix.lock().unwrap();
            let (query, stop, mut total) = (Query::parse(q).unwrap(), AtomicBool::new(false), 0);
            let mut times: Vec<f64> = (0..7)
                .map(|_| {
                    let t = Instant::now();
                    total = g.search(&query, 200, 8, &store, &stop).unwrap().total;
                    t.elapsed().as_secs_f64() * 1e3
                })
                .collect();
            times.sort_by(f64::total_cmp);
            println!("  {q:>8}: {:6.1} ms (middle {:6.1}), {total} found", times[0], times[3]);
        }
    }
}
