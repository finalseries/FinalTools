//! Runs the real program over this computer's drives and measures it. Prints numbers only, never a name, and leaves
//! nothing behind.
//! `cargo build --release -p ft-files && cargo run --release -p ft-files --example files-run -- all packed`

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant, SystemTime};

use ft_files_core::kinds;
use ft_files_core::name::fold;
use ft_files_core::rules::Range;
use ft_files_core::tier::Tier;
use ft_files_core::wire::{receive, send, File, FromFiles, Settings, State, Status, ToFiles, VERSION};

struct Program {
    child: Child,
    to: Option<ChildStdin>,
    from: Receiver<FromFiles>,
    asked: u64,
}

impl Program {
    fn start(folder: &Path, settings: &Settings) -> Program {
        let exe = std::env::current_exe().unwrap();
        let exe = exe.parent().and_then(Path::parent).unwrap().join("ft-files.exe");
        let mut child = Command::new(exe).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let (mut to, mut out) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
        let (tx, from) = channel();
        std::thread::spawn(move || while receive(&mut out).is_ok_and(|m| tx.send(m).is_ok()) {});
        let folder = folder.to_str().unwrap().into();
        send(&mut to, &ToFiles::Start { version: VERSION, folder, settings: settings.clone() }).unwrap();
        Program { child, to: Some(to), from, asked: 0 }
    }
    fn say(&mut self, m: &ToFiles) {
        send(self.to.as_mut().unwrap(), m).unwrap();
    }
    fn until(&self, state: State, most: Duration) -> Option<Status> {
        let (t, mut shown) = (Instant::now(), 0);
        let end = t + most;
        while let Ok(m) = self.from.recv_timeout(end.saturating_duration_since(Instant::now())) {
            match m {
                FromFiles::Status(s) if s.state == state => return Some(s),
                FromFiles::Status(s) if t.elapsed().as_secs() / 10 > shown => {
                    shown = t.elapsed().as_secs() / 10;
                    println!("  {:.0} s: {} names, {} MB", t.elapsed().as_secs_f64(), s.names, s.memory >> 20);
                }
                _ => {}
            }
        }
        None
    }
    /// How many there are, and the milliseconds until the answer was here.
    fn search(&mut self, text: &str) -> (u64, f64) {
        let (total, _, ms) = self.answer(text);
        (total, ms)
    }
    fn answer(&mut self, text: &str) -> (u64, Vec<File>, f64) {
        self.asked += 1;
        let t = Instant::now();
        self.say(&ToFiles::Search { id: self.asked, text: text.into(), limit: 200 });
        loop {
            match self.from.recv_timeout(Duration::from_secs(30)).unwrap() {
                FromFiles::Found { id, total, hits } if id == self.asked => {
                    return (total, hits, t.elapsed().as_secs_f64() * 1e3)
                }
                _ => {}
            }
        }
    }
    fn searches(&mut self) {
        for q in ["in", "report", "config", ".json", "main test", "bg", "zzqxv", "pdf", "jpg", "png", "txt"] {
            let mut times: Vec<f64> = (0..9).map(|_| self.search(q).1).collect();
            times.sort_by(f64::total_cmp);
            println!("  {q:>10}: middle {:6.1} ms, longest {:6.1} ms, {} found", times[4], times[8], self.search(q).0);
        }
    }
    /// REQ-1450: how many of the first 200 of a kind have the date the drive has now.
    fn dates(&mut self) {
        for q in ["pdf", "jpg", "png", "zip"] {
            let hits = self.answer(q).1;
            let is_meant = |h: &&File| kinds::of(&fold(h.name.as_bytes())).is_some_and(|k| kinds::is_meant(q, k));
            let first: Vec<&File> = hits.iter().filter(|h| !h.is_folder).filter(is_meant).collect();
            // One without a date is wrong too, unless the drive has none for it either.
            let right = first.iter().filter(|h| on_the_drive(h).is_some_and(|at| at == h.changed)).count();
            println!("  {q:>10}: {right} of {} have the date of the drive", first.len());
        }
    }
    fn end(mut self) -> Duration {
        let t = Instant::now();
        drop(self.to.take());
        self.child.wait().unwrap();
        t.elapsed()
    }
}

/// The date the drive has for this file, `Some(None)` when that is none to go by. `None`: the file cannot be asked.
fn on_the_drive(f: &File) -> Option<Option<u64>> {
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::fs::MetadataExt;
    const TO_1970: u64 = 11_644_473_600;
    let seconds = |ticks| ticks / 10_000_000;
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).ok()?.as_secs() + TO_1970;
    let shown = || format!(r"{}\{}", f.folder, f.name).into();
    let mut path = std::ffi::OsString::from(r"\\?\");
    path.push(f.exact.as_ref().map_or_else(shown, |p| std::ffi::OsString::from_wide(p)));
    let m = std::fs::symlink_metadata(path).ok()?;
    Some(Some(kinds::changed(seconds(m.creation_time()), seconds(m.last_write_time()), now)).filter(|t| *t > 0))
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct Room(PathBuf);

impl Drop for Room {
    fn drop(&mut self) {
        // The program may be gone only just now.
        for _ in 0..50 {
            if std::fs::remove_dir_all(&self.0).is_ok() {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

fn show(what: &str, t: Instant, s: &Status) {
    println!(
        "{what} after {:.1} s: {} names, {} MB in memory, {} MB on the drive, {} folders not to be read, {} drives not followed{}",
        t.elapsed().as_secs_f64(),
        s.names,
        s.memory >> 20,
        s.disk >> 20,
        s.denied,
        s.not_followed.len(),
        if s.full { ", NOT ALL WRITTEN" } else { "" }
    );
    let _ = std::io::stdout().flush();
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let range = match &*args[1] {
        "personal" => Range::Personal,
        "usual" => Range::Usual,
        _ => Range::All,
    };
    let tier = match &*args[2] {
        "plain" => Tier::Plain,
        "drive" => Tier::Drive,
        _ => Tier::Packed,
    };
    let mut settings = Settings { range, tier, added: vec![], excluded: vec![], secondary: None };
    let room = Room(std::env::temp_dir().join(format!("ft-files-run-{}", std::process::id())));
    let (data, live) = (room.0.join("data"), room.0.join("live"));
    std::fs::create_dir_all(&live).unwrap();
    settings.added = vec![live.to_str().unwrap().into()];

    let drives = ft_files::win::fixed_drives();
    let hard = drives.iter().filter(|d| ft_files::win::hard_disk(d)).count();
    println!("{} drives, {hard} of them hard disks", drives.len());
    let t = Instant::now();
    let mut p = Program::start(&data, &settings);
    let Some(s) = p.until(State::Current, Duration::from_secs(400)) else { return println!("not finished in time") };
    show("read", t, &s);
    std::thread::sleep(Duration::from_secs(8));
    if let Some(s) = p.until(State::Current, Duration::from_secs(5)) {
        show("saved", t, &s);
    }
    p.searches();
    p.dates();

    // PERF-1403.
    let (mut found, mut gone) = (Vec::new(), Vec::new());
    for n in 0..8 {
        let name = format!("qxvprobe{}n{n}n", std::process::id());
        let wait = |p: &mut Program, want: u64| {
            let t = Instant::now();
            while p.search(&name).0 != want {
                if t.elapsed() > Duration::from_secs(20) {
                    return None;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Some(t.elapsed().as_secs_f64())
        };
        let file = live.join(format!("{n}")).join(format!("{name}.txt"));
        std::fs::create_dir(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "").unwrap();
        found.push(wait(&mut p, 1));
        std::fs::remove_file(&file).unwrap();
        // One that was not found is not there now either, which says nothing.
        gone.push(if found[n].is_some() { wait(&mut p, 0) } else { None });
    }
    let most = |v: &[Option<f64>]| match v.iter().filter(|t| t.is_none()).count() {
        0 => format!("after at most {:.2} s", v.iter().flatten().copied().fold(0.0, f64::max)),
        n => format!("NOT within 20 s or not known, {n} times of {}", v.len()),
    };
    println!("a new file is found {}, a deleted one gone {}", most(&found), most(&gone));

    let is = |h: &File, file: &Path| Path::new(&h.folder).join(&h.name) == file;
    // A folder of their own each, written in turn: each has to come before the others. They are in a secondary place, so
    // of a kind of which there are few.
    let mut written: Vec<PathBuf> = Vec::new();
    for n in 0..4 {
        let name = format!("qxvdate{}n{n}n.epub", std::process::id());
        let file = live.join(format!("d{n}")).join(&name);
        std::fs::create_dir(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "").unwrap();
        let t = Instant::now();
        while !p.answer(&name).1.iter().any(|h| is(h, &file)) {
            if t.elapsed() > Duration::from_secs(20) {
                println!("NOT FOUND within 20 s: file {n} of those that are written next");
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        written.push(file);
    }
    let times: Vec<Option<f64>> = written
        .iter()
        .map(|file| {
            std::thread::sleep(Duration::from_millis(1100));
            std::fs::write(file, "more").unwrap();
            let t = Instant::now();
            while !p.answer("epub").1.iter().find(|h| written.iter().any(|w| is(h, w))).is_some_and(|h| is(h, file)) {
                if t.elapsed() > Duration::from_secs(20) {
                    return None;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Some(t.elapsed().as_secs_f64())
        })
        .collect();
    println!("a file that was written comes before the others {}", most(&times));

    for tier in Tier::ALL {
        settings.tier = tier;
        let t = Instant::now();
        p.say(&ToFiles::Settings { choice: 0, settings: settings.clone() });
        std::thread::sleep(Duration::from_secs(4));
        let mut last = None;
        while let Some(s) = p.until(State::Current, Duration::from_millis(300)) {
            last = Some(s);
        }
        if let Some(s) = last {
            show(&format!("{tier:?}"), t, &s);
        }
        p.searches();
    }

    println!("ended in {:.2} s", p.end().as_secs_f64());
    let t = Instant::now();
    let mut p = Program::start(&data, &settings);
    let (total, _) = p.search("report");
    println!("started again: {total} found after {:.2} s", t.elapsed().as_secs_f64());
    if let Some(s) = p.until(State::Current, Duration::from_secs(120)) {
        show("caught up", t, &s);
    }
    p.end();
}
