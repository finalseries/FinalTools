//! Measures a search in as much as PERF-1501 and PERF-1504 speak of: 5,000 pictures with 500 characters of text each and
//! 200 films. Everything is made up. The drawers are in memory, so reading and decrypting them comes on top: the number of
//! reads and of bytes is given for that.
//! The shortest time comes first: other programs only ever add to it.
//! `cargo run --release -p ft-shots-core --example shots-measure`

use std::alloc::{GlobalAlloc, Layout, System};
use std::collections::BTreeMap;
use std::io;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use ft_shots_core::class::{Facts, Folder};
use ft_shots_core::index::Index;
use ft_shots_core::query::{Calendar, Day, Query};
use ft_shots_core::record::{Own, OwnFile, Records};
use ft_shots_core::texts::{Drawers, Outcome, Texts};
use ft_shots_core::{Class, FileId, Place, TextKey, Time};

static LIVE: AtomicUsize = AtomicUsize::new(0);

struct Counting;

// SAFETY: every call goes to the system allocator unchanged.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        LIVE.fetch_add(layout.size(), Relaxed);
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), Relaxed);
        System.dealloc(ptr, layout)
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

#[derive(Default)]
struct Inside {
    files: BTreeMap<u32, Vec<u8>>,
    reads: usize,
    written: usize,
}

#[derive(Clone, Default)]
struct Shelf(Arc<Mutex<Inside>>);

impl Drawers for Shelf {
    fn list(&self) -> Vec<u32> {
        self.0.lock().unwrap().files.keys().copied().collect()
    }
    fn read(&self, drawer: u32) -> Option<Vec<u8>> {
        let mut inside = self.0.lock().unwrap();
        inside.reads += 1;
        inside.files.get(&drawer).cloned()
    }
    fn write(&self, drawer: u32, plain: &[u8]) -> io::Result<()> {
        let mut inside = self.0.lock().unwrap();
        inside.written += plain.len();
        inside.files.insert(drawer, plain.to_vec());
        Ok(())
    }
    fn remove(&self, drawer: u32) -> io::Result<()> {
        self.0.lock().unwrap().files.remove(&drawer);
        Ok(())
    }
}

const HOUR: Time = 3_600_000;
/// The beginning of 2026-12-31 in this calendar, which has the days the search needs.
const TODAY: Time = 20_818 * 24 * HOUR;

struct Fixed;

impl Calendar for Fixed {
    fn today(&self) -> Day {
        Day { year: 2026, month: 12, day: 31 }
    }
    fn start(&self, d: Day) -> Time {
        TODAY - (31 - Time::from(d.day)) * 24 * HOUR + if d.month == 1 { 31 * 24 * HOUR } else { 0 }
    }
}

const PROGRAMS: [&str; 12] =
    ["Google Chrome", "微信", "記事本", "Visual Studio Code", "Word", "Excel", "钉钉", "文件资源管理器", "Outlook", "飞书", "Edge", "画图"];

fn facts(n: u64, film: bool) -> Facts {
    let at = TODAY + 12 * HOUR - n as Time * HOUR / 2;
    let stamp = format!("202612{:02}-{:06}", n % 28 + 1, n);
    let clip = !film && n.is_multiple_of(4);
    let (folder, path) = match n % 4 {
        _ if film => (Folder::WindowsFilms, format!(r"C:\Users\someone\Videos\Captures\Recording {stamp}.mp4")),
        0 => (Folder::Clipboard, String::new()),
        1 => (Folder::WindowsShots, format!(r"C:\Users\someone\OneDrive\圖片\Screenshots\螢幕擷取畫面 {stamp}.png")),
        2 => (Folder::Saved, format!(r"C:\Users\someone\Pictures\截圖 {stamp}.png")),
        _ => (Folder::Added, format!(r"D:\资料\图片\{}\IMG_{stamp}.jpg", n % 50)),
    };
    let id = FileId { volume: 0x1234_5678, file: u128::from(n) << 20 | u128::from(film) };
    let file = OwnFile { id, path: path.encode_utf16().collect(), size: n, modified: None, digest: None, gone: None };
    let class = if film { Class::Film } else { Class::Shot };
    let program = Some(PROGRAMS[n as usize % PROGRAMS.len()].to_owned());
    let own = Own { class, at, program: program.clone(), length_ms: film.then_some(9_000), file: Some(file) };
    Facts {
        place: if clip { Place::Clip(n) } else { Place::File(path.encode_utf16().collect()) },
        folder,
        name: path.rsplit('\\').next().unwrap().to_owned(),
        at,
        film,
        size: Some((1920, 1080)),
        own: (film || n % 4 == 2).then_some(own),
        program,
        writer: clip.then(|| "SnippingTool.exe".to_owned()),
        web: false,
        downloaded: false,
        online_only: false,
        text: if clip { TextKey::Clip(n) } else { TextKey::File { id, size: n, modified: at } },
    }
}

/// 500 characters, a third of them Latin letters.
fn text(n: u64) -> String {
    let mut state = n.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut out = String::new();
    for i in 0..500 {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        let r = (state >> 33) as u32;
        out.push(match i % 12 {
            0 => ' ',
            1 if r.is_multiple_of(5) => '\n',
            1..=4 => char::from(if r.is_multiple_of(7) { b'A' } else { b'a' } + (r / 7 % 26) as u8),
            _ => char::from_u32(0x4E00 + r % 3000).unwrap(),
        });
    }
    if n.is_multiple_of(100) {
        out.push_str("发票金额 Invoice");
    }
    out
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1_000.0
}

fn main() {
    let shelf = Shelf::default();
    let live = || LIVE.load(Relaxed);

    let begin = live();
    let t = Instant::now();
    let mut index = Index::default();
    (0..5_000).for_each(|n| index.put(facts(n, false)));
    (0..200).for_each(|n| index.put(facts(n, true)));
    println!("made the index: {:.1} ms", ms(t));
    let t = Instant::now();
    let counts = index.counts();
    println!("order and pairs: {:.2} ms, {counts:?}", ms(t));
    let of_index = live() - begin;

    let t = Instant::now();
    let mut texts = Texts::open(Box::new(shelf.clone()));
    (0..5_000).for_each(|n| texts.put(facts(n, false).text, "zh-Hans-CN", Outcome::Text(text(n))).unwrap());
    {
        let inside = shelf.0.lock().unwrap();
        let (bytes, files): (usize, usize) = (inside.files.values().map(Vec::len).sum(), inside.files.len());
        println!("put 5,000 texts: {:.0} ms, {} KB written for each", ms(t), inside.written / 5_000 / 1_024);
        println!("drawers: {files}, {} KB", bytes / 1_024);
    }
    drop(texts);
    let before = live();
    let t = Instant::now();
    let mut texts = Texts::open(Box::new(shelf.clone()));
    println!("opened the texts: {:.1} ms", ms(t));
    let of_texts = live() - before;

    let before = live();
    let mut records = Records::default();
    (0..5_000).filter_map(|n| facts(n, n.is_multiple_of(25)).own).for_each(|o| records.put(o));
    let of_records = live() - before;
    let kb = |n: usize| n / 1_024;
    println!("in memory: index {} KB, texts {} KB, {} records {} KB", kb(of_index), kb(of_texts), records.all().count(), kb(of_records));

    for typed in ["截图", "截图 chrome", "截图 jietu", "截图 发票", "截图 昨天 invoice", "发票", "in", "截图 没有的词", "录屏 today"] {
        let query = Query::parse(typed, &Fixed).unwrap();
        let mut first: Vec<f64> = Vec::new();
        let mut later = first.clone();
        let mut total = 0;
        shelf.0.lock().unwrap().reads = 0;
        for _ in 0..15 {
            texts.rest();
            let t = Instant::now();
            total = index.find(&query, Some(&mut texts), false).main_total;
            first.push(ms(t));
            let t = Instant::now();
            index.find(&query, Some(&mut texts), true);
            later.push(ms(t));
        }
        first.sort_by(f64::total_cmp);
        later.sort_by(f64::total_cmp);
        let reads = shelf.0.lock().unwrap().reads / 15;
        println!(
            "{typed}: {total} found; first {:.1} ms (middle {:.1}, longest {:.1}), {reads} reads; then up to 200 {:.1} ms ({:.1}, {:.1})",
            first[0], first[7], first[14], later[0], later[7], later[14]
        );
    }
    index.find(&Query::parse("截图 发票", &Fixed).unwrap(), Some(&mut texts), false);
    let before = live();
    texts.rest();
    println!("let go of {} KB", (before - live()) / 1_024);
}
