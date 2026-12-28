use super::{
    bar::{
        fits_beside, place, rough, Button, Drawn, Hint, Look as Bar, Plan as Bars, Switch, Tools,
    },
    encode::{decoded, heard, pictures, probe, put_in_order, there, Error, Film, Writer},
    files,
    grab::{Look, Screen},
    hear::{Ear, State as Hearing},
    job::{now, Job, Order, Plan, Stage, View},
};
use crate::pin_window::NATIVE_TEST;
use ft_shot_core::{
    notice::Notice,
    record::{nv12, sample, silent, Deaf, Ended, Rate, Refusal, Shown, Source, HEARD, SECOND},
    region::{DesktopRect, Layout, Monitor, Point},
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering},
        Arc, MutexGuard, PoisonError,
    },
    thread::sleep,
    time::Duration,
};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let leaf = format!("ft-record-{}-{}-{name}", std::process::id(), now());
        let path = std::env::temp_dir().join(leaf);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn names(&self) -> Vec<String> {
        let entries = fs::read_dir(&self.0).unwrap();
        let mut names: Vec<_> = entries
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A screen of one grey, which a test can change.
#[derive(Clone)]
struct Grey {
    size: (u32, u32),
    grey: Arc<AtomicU8>,
    looks: Arc<AtomicU64>,
    /// How long each look takes, in milliseconds.
    slow: u64,
    /// After so many looks it can not be read any more.
    lasts: u64,
    /// It is white from time to time, as [`flashes`] says.
    flashing: bool,
    picture: Vec<u8>,
}

impl Grey {
    fn new(size: (u32, u32)) -> Self {
        Self {
            size,
            grey: Arc::new(AtomicU8::new(40)),
            looks: Arc::default(),
            slow: 0,
            lasts: u64::MAX,
            flashing: false,
            picture: Vec::new(),
        }
    }
}

impl Screen for Grey {
    fn look(&mut self) -> Result<Look, Notice> {
        sleep(Duration::from_millis(self.slow));
        if self.looks.fetch_add(1, Ordering::Relaxed) >= self.lasts {
            return Err(Notice::CaptureFailed);
        }
        let grey = match self.flashing && flashes(now()) {
            true => 235,
            false => self.grey.load(Ordering::Relaxed),
        };
        let count = self.size.0 as usize * self.size.1 as usize;
        self.picture = [grey, grey, grey, 255].repeat(count);
        Ok(Look::New)
    }

    fn picture(&self) -> &[u8] {
        &self.picture
    }
}

const SMALL: Film = Film {
    width: 320,
    height: 240,
    rate: Rate::Thirty,
    sound: false,
};

/// Whether the encoder of the graphics card takes it. None only where Windows
/// has no media features at all, as some servers do not. An encoder that is
/// there and does not work is an error.
fn ready(film: Film) -> Option<bool> {
    // SAFETY: once for the thread of a test.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    if !there() {
        eprintln!("NOT RUN: Windows has no media features here");
        return None;
    }
    Some(probe(film).expect("an encoder for this film"))
}

fn start(folder: &Folder, film: Film, hardware: bool, screen: &Grey) -> Job {
    start_with(folder, film, hardware, screen, &[])
}

fn start_with(folder: &Folder, film: Film, hardware: bool, screen: &Grey, ears: &[Ear]) -> Job {
    let plan = Plan {
        folder: folder.0.clone(),
        film: Film {
            sound: !ears.is_empty(),
            ..film
        },
        hardware,
        ears: ears.to_vec(),
    };
    let screen = screen.clone();
    Job::start(plan, move || screen).unwrap()
}

fn wait(job: &Job, what: impl Fn(&View) -> bool) -> View {
    let until = now() + 30 * SECOND;
    loop {
        let view = job.view();
        if what(&view) {
            return view;
        }
        assert!(now() < until, "{view:?}");
        sleep(Duration::from_millis(5));
    }
}

/// Until the film has so many tenths of a second.
fn film(job: &Job, tenths: u64) {
    wait(job, |view| view.film >= tenths * SECOND / 10);
}

fn saved(job: &Job) -> (PathBuf, Ended) {
    match wait(job, |view| view.stage.over()).stage {
        Stage::Saved { file, ended } => (file, ended),
        other => panic!("{other:?}"),
    }
}

/// The pictures follow each other without a hole. Gives the whole length.
fn length(file: &Path) -> u64 {
    let all = pictures(file).unwrap();
    assert_eq!(all[0].0, 0);
    for pair in all.windows(2) {
        let end = pair[0].0 + pair[0].1;
        assert!(end.abs_diff(pair[1].0) < SECOND / 100, "{pair:?}");
    }
    let last = all.last().unwrap();
    last.0 + last.1
}

/// SC-REQ-1105, 1106, 1112, 1113.
#[test]
fn a_film_has_no_pause_in_it_and_goes_on_with_the_new_picture() {
    let Some(hardware) = ready(SMALL) else { return };
    let folder = Folder::new("pause");
    let screen = Grey::new((SMALL.width, SMALL.height));
    let job = start(&folder, SMALL, hardware, &screen);
    film(&job, 10);
    let names = folder.names();
    assert_eq!(names.len(), 1);
    assert!(names[0].ends_with("（未完成，錄製中）.mp4"), "{names:?}");
    job.order(Order::Pause);
    let before = wait(&job, |view| view.stage == Stage::Paused).film;
    screen.grey.store(200, Ordering::Relaxed);
    let looks = screen.looks.load(Ordering::Relaxed);
    sleep(Duration::from_millis(700));
    assert_eq!(screen.looks.load(Ordering::Relaxed), looks);
    assert_eq!(job.view().film, before);
    job.order(Order::Resume);
    film(&job, 20);
    let after = job.view().film;
    job.order(Order::Finish(Ended::Finished));
    let (file, ended) = saved(&job);
    assert_eq!(ended, Ended::Finished);
    assert_eq!(folder.names(), [files::leaf(&file)]);
    assert!(!files::leaf(&file).contains('（'), "{file:?}");
    let long = length(&file);
    assert!(long + SECOND / 10 > after, "{long} {after}");
    assert!(long < after + SECOND / 2, "{long} {after}");
    let (size, shown) = decoded(&file).unwrap();
    assert_eq!(size, (SMALL.width, SMALL.height));
    let grey = |picture: &Vec<u8>| picture[picture.len() / 3];
    let (first, last) = (grey(&shown[0]), grey(shown.last().unwrap()));
    assert!(first.abs_diff(16 + 34) < 6, "{first}");
    assert!(last.abs_diff(16 + 172) < 6, "{last}");
    // From one straight to the other.
    let between = shown.iter().filter(|p| {
        let grey = grey(p);
        grey.abs_diff(first) > 12 && grey.abs_diff(last) > 12
    });
    assert!(between.count() <= 1);
}

/// SC-REQ-1112: the size is what the bar says, also where a side is not a
/// multiple of 16.
#[test]
fn every_even_size_is_kept_as_it_is() {
    for (width, height) in [(802, 602), (64, 64), (150, 1000)] {
        let film = Film {
            width,
            height,
            rate: Rate::Sixty,
            sound: false,
        };
        let Some(hardware) = ready(film) else { return };
        let folder = Folder::new("size");
        let job = start(&folder, film, hardware, &Grey::new((width, height)));
        wait(&job, |view| view.film > SECOND / 5);
        job.order(Order::Finish(Ended::Finished));
        let (file, _) = saved(&job);
        assert_eq!(decoded(&file).unwrap().0, (width, height));
    }
}

/// SC-REQ-1119: with pictures left out the time stays right, and it is told.
#[test]
fn a_slow_screen_gives_fewer_pictures_and_the_same_length() {
    let Some(hardware) = ready(SMALL) else { return };
    let folder = Folder::new("slow");
    let mut screen = Grey::new((SMALL.width, SMALL.height));
    screen.slow = 110;
    let job = start(&folder, SMALL, hardware, &screen);
    let before = now();
    wait(&job, |view| view.stage == Stage::Running);
    film(&job, 30);
    let view = job.view();
    job.order(Order::Finish(Ended::Finished));
    let (file, _) = saved(&job);
    assert!(view.rough);
    let took = now() - before;
    let long = length(&file);
    assert!(long > 28 * SECOND / 10 && long < took, "{long} {took}");
    assert!(pictures(&file).unwrap().len() < 45);
}

/// SC-EDGE-1110: the host asks it to end, and Windows can do so at the same
/// time. Nobody goes before the film is there.
#[test]
fn a_film_is_whole_when_the_program_closes() {
    let Some(hardware) = ready(SMALL) else { return };
    let folder = Folder::new("leave");
    let screen = Grey::new((SMALL.width, SMALL.height));
    let job = start(&folder, SMALL, hardware, &screen);
    film(&job, 10);
    std::thread::scope(|threads| {
        for _ in 0..2 {
            threads.spawn(|| {
                job.leave();
                assert!(job.view().stage.over());
            });
        }
    });
    let (file, ended) = saved(&job);
    assert_eq!(ended, Ended::Finished);
    assert_eq!(folder.names(), [files::leaf(&file)]);
    assert!(length(&file) >= SECOND);
}

/// For 0.2 of every 0.7 seconds of the clock.
fn flashes(at: u64) -> bool {
    at % (SECOND / 10 * 7) < SECOND / 5
}

/// A device that gives a tone with each flash, on a thread of its own until it
/// is dropped.
struct Beeps(Arc<AtomicBool>);

impl Beeps {
    fn new(ear: &Ear) -> Self {
        let (over, ear) = (Arc::new(AtomicBool::new(false)), ear.clone());
        let ends = over.clone();
        std::thread::spawn(move || {
            let mut from = sample(now());
            while !ends.load(Ordering::Relaxed) {
                sleep(Duration::from_millis(10));
                let to = sample(now());
                let tone = |n: u64| {
                    let loud = if flashes(n * 625 / 3) { 0.5 } else { 0. };
                    let turn = (n % 48) as f32 / 48. * std::f32::consts::TAU;
                    [turn.sin() * loud; 2]
                };
                let frames: Vec<_> = (from..to).map(tone).collect();
                ear.hear(from * 625 / 3, &frames, false);
                from = to;
            }
        });
        Self(over)
    }
}

impl Drop for Beeps {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// When each stretch that is loud begins.
fn loud(sound: &(u64, Vec<[i16; 2]>)) -> Vec<u64> {
    let (begins, frames) = sound;
    let mut quiet = usize::MAX / 2;
    let mut all = Vec::new();
    for (n, frame) in frames.iter().enumerate() {
        if frame[0].unsigned_abs() > 4000 {
            if quiet > HEARD as usize / 20 {
                all.push(begins + n as u64 * 625 / 3);
            }
            quiet = 0;
        } else {
            quiet += 1;
        }
    }
    all
}

/// Without a playback device, as on some servers, it says so and goes on trying.
#[test]
fn the_playback_device_is_heard_or_the_reason_known() {
    let ear = Ear::new(Source::System, true).unwrap();
    for _ in 0..3 {
        let until = now() + 20 * SECOND;
        while ear.state() == Hearing::Opening {
            assert!(now() < until);
            sleep(Duration::from_millis(5));
        }
        assert!(ear.wanted());
        // Faster than its thread looks.
        ear.want(false);
        ear.want(true);
    }
    ear.want(false);
    assert_eq!((ear.state(), ear.end()), (Hearing::Off, None));
}

/// SC-REQ-1105, 1117, 1118. One source beeps, the other one gives nothing, as
/// the system does while no program plays.
#[test]
fn sound_and_picture_stay_together_over_a_pause() {
    let Some(hardware) = ready(SMALL) else { return };
    let folder = Folder::new("sync");
    let mut screen = Grey::new((SMALL.width, SMALL.height));
    screen.flashing = true;
    let ears = [Source::Microphone, Source::System].map(Ear::of_test);
    let _beeps = Beeps::new(&ears[0]);
    let job = start_with(&folder, SMALL, hardware, &screen, &ears);
    film(&job, 25);
    job.order(Order::Pause);
    wait(&job, |view| view.stage == Stage::Paused);
    sleep(Duration::from_millis(1250));
    // Long before the next flash, or its tone would touch the one before the
    // pause, and the two would count as one.
    while !(SECOND / 10 * 3..SECOND / 10 * 4).contains(&(now() % (SECOND / 10 * 7))) {
        sleep(Duration::from_millis(5));
    }
    job.order(Order::Resume);
    film(&job, 50);
    job.order(Order::Finish(Ended::Finished));
    let (file, ended) = saved(&job);
    assert_eq!(ended, Ended::Finished);
    // The device is free again.
    assert!(ears.iter().all(|ear| !ear.wanted()));
    let long = length(&file);
    let sound = heard(&file).unwrap().expect("a sound track");
    let heard_long = sound.0 + sound.1.len() as u64 * 625 / 3;
    assert!(
        heard_long.abs_diff(long) < SECOND / 15,
        "{heard_long} {long}"
    );
    let (times, shown) = (pictures(&file).unwrap(), decoded(&file).unwrap().1);
    assert_eq!(times.len(), shown.len());
    let white = |n: usize| shown[n][0] > 140;
    let begins = |n: &usize| white(*n) && !white(*n - 1);
    let flashes: Vec<_> = (1..shown.len())
        .filter(begins)
        .map(|n| times[n].0)
        .collect();
    let beeps = loud(&sound);
    assert!(flashes.len() >= 5, "{flashes:?}");
    for flash in &flashes {
        let near = beeps.iter().map(|beep| beep.abs_diff(*flash)).min();
        assert!(near < Some(SECOND / 10), "{flashes:?} {beeps:?}");
    }
}

/// SC-REQ-1117: a source that is turned off is silent, and no source is no track.
#[test]
fn a_source_that_is_off_takes_no_time_away() {
    let Some(hardware) = ready(SMALL) else { return };
    let folder = Folder::new("off");
    let mut screen = Grey::new((SMALL.width, SMALL.height));
    screen.flashing = true;
    let ear = Ear::of_test(Source::Microphone);
    let beeps = Beeps::new(&ear);
    let job = start_with(
        &folder,
        SMALL,
        hardware,
        &screen,
        std::slice::from_ref(&ear),
    );
    film(&job, 15);
    ear.want(false);
    drop(beeps);
    film(&job, 35);
    job.order(Order::Finish(Ended::Finished));
    let (file, _) = saved(&job);
    let sound = heard(&file).unwrap().expect("a sound track");
    let long = sound.0 + sound.1.len() as u64 * 625 / 3;
    let whole = length(&file);
    let last = pictures(&file).unwrap().last().copied();
    assert!(
        long.abs_diff(whole) < SECOND / 15,
        "{} {long} {whole} {last:?}",
        sound.0
    );
    let beeps = loud(&sound);
    assert!(
        !beeps.is_empty() && beeps.iter().all(|at| *at < 2 * SECOND),
        "{beeps:?}"
    );
    let job = start(&folder, SMALL, hardware, &screen);
    film(&job, 3);
    job.order(Order::Finish(Ended::Finished));
    assert_eq!(heard(&saved(&job).0).unwrap(), None);
}

/// SC-REQ-1107, SC-EDGE-1115.
#[test]
fn nothing_is_left_of_a_film_that_was_given_up() {
    let Some(hardware) = ready(SMALL) else { return };
    let folder = Folder::new("discard");
    let screen = Grey::new((SMALL.width, SMALL.height));
    let job = start(&folder, SMALL, hardware, &screen);
    film(&job, 5);
    job.order(Order::Pause);
    job.order(Order::Discard);
    let end = wait(&job, |view| view.stage.over());
    assert_eq!(end.stage, Stage::Nothing);
    let job = start(&folder, SMALL, hardware, &screen);
    job.order(Order::Finish(Ended::Finished));
    wait(&job, |view| view.stage.over());
    // Either there was a picture already, or there is no file.
    let left = folder.names();
    assert_eq!(left.len(), usize::from(job.view().stage != Stage::Nothing));
}

/// SC-EDGE-1108 and a screen that is gone: what there is of the film stays.
#[test]
fn a_screen_that_goes_ends_the_film_and_keeps_it() {
    let Some(hardware) = ready(SMALL) else { return };
    let folder = Folder::new("gone");
    let mut screen = Grey::new((SMALL.width, SMALL.height));
    screen.lasts = 20;
    let job = start(&folder, SMALL, hardware, &screen);
    let (file, ended) = saved(&job);
    assert_eq!(ended, Ended::Capture);
    assert!(length(&file) > SECOND / 2);
    screen.looks.store(20, Ordering::Relaxed);
    let job = start(&folder, SMALL, hardware, &screen);
    let end = wait(&job, |view| view.stage.over());
    assert_eq!(end.stage, Stage::Failed(Notice::RecordFailed));
    assert_eq!(folder.names().len(), 1);
}

/// SC-REQ-1113: two that begin in the same second.
#[test]
fn no_film_replaces_another_file() {
    let Some(hardware) = ready(SMALL) else { return };
    let folder = Folder::new("names");
    let screen = Grey::new((SMALL.width, SMALL.height));
    let jobs: Vec<_> = (0..3)
        .map(|_| start(&folder, SMALL, hardware, &screen))
        .collect();
    for job in &jobs {
        film(job, 3);
        job.order(Order::Finish(Ended::Finished));
    }
    let mut files: Vec<_> = jobs.iter().map(|job| saved(job).0).collect();
    files.sort();
    files.dedup();
    assert_eq!(files.len(), 3);
    assert_eq!(folder.names().len(), 3);
    for file in files {
        length(&file);
    }
    let path = folder.0.join("a.mp4");
    fs::write(&path, "mine").unwrap();
    assert_eq!(
        Writer::create(&path, SMALL, hardware).err(),
        Some(Error::Exists)
    );
    assert_eq!(fs::read(&path).unwrap(), b"mine");
}

/// SC-EDGE-1109: the file as it is on the disk while the recording goes on.
#[test]
fn a_film_that_never_ended_can_be_played_and_is_told_once() {
    let Some(hardware) = ready(SMALL) else { return };
    let folder = Folder::new("crash");
    let path = folder.0.join("錄屏 20261228-101112（未完成，錄製中）.mp4");
    let film = Film {
        sound: true,
        ..SMALL
    };
    let writer = Writer::create(&path, film, hardware).unwrap();
    let mut picture = Vec::new();
    let (each, seconds) = (SECOND / 30, 20);
    for n in 0..30 * seconds {
        let grey = [(n % 200) as u8, 90, 90, 255];
        nv12(&grey.repeat(320 * 240), 320, 240, &mut picture);
        writer.write(&picture, n * each, each).unwrap();
        let sound = vec![9; HEARD as usize / 30 * 4];
        writer.hear(&sound, n * each, each).unwrap();
    }
    // It got them much faster than a recording gives them, so the encoder works
    // on until the file does not grow any more.
    let (mut size, mut still) = (0, 0);
    let until = now() + 30 * SECOND;
    while still < 10 {
        assert!(now() < until, "{size}");
        sleep(Duration::from_millis(100));
        let grown = std::mem::replace(&mut size, writer.size()) != size;
        still = if grown || size == 0 { 0 } else { still + 1 };
    }
    // While it is written it is nobody's to tell of.
    assert!(files::left(folder.0.to_str().unwrap()).is_empty());
    let copy = folder.0.join("錄屏 20261228-101113（未完成，錄製中）.mp4");
    fs::copy(&path, &copy).unwrap();
    writer.abandon();
    fs::remove_file(&path).unwrap();
    fs::write(folder.0.join("錄屏 20261228-101113（整理中）.tmp"), "x").unwrap();
    fs::write(folder.0.join("mine.mp4"), "x").unwrap();
    let told = files::left(folder.0.to_str().unwrap());
    let name = "錄屏 20261228-101113（未完成）.mp4";
    assert_eq!(told, [folder.0.join(name)]);
    assert_eq!(folder.names(), ["mine.mp4", name]);
    assert!(files::left(folder.0.to_str().unwrap()).is_empty());
    let long = length(&told[0]);
    assert!(long >= (seconds - 5) * SECOND, "{long}");
    let (_, sound) = heard(&told[0]).unwrap().expect("a sound track");
    assert!(sound.len() as u64 >= (seconds - 5) * u64::from(HEARD));
}

/// It stops soon when the program closes, and the first file is still there.
#[test]
fn putting_in_order_can_be_stopped() {
    let Some(hardware) = ready(SMALL) else { return };
    let folder = Folder::new("order");
    let (from, to) = (folder.0.join("a.mp4"), folder.0.join("b.tmp"));
    let writer = Writer::create(&from, SMALL, hardware).unwrap();
    for n in 0..30 {
        let picture = vec![100; 320 * 240 * 3 / 2];
        writer
            .write(&picture, n * SECOND / 30, SECOND / 30)
            .unwrap();
    }
    writer.finish().unwrap();
    assert_eq!(
        put_in_order(&from, &to, &[], || true),
        Err(Error::Cancelled)
    );
    assert_eq!(folder.names(), ["a.mp4"]);
    put_in_order(&from, &to, &[], || false).unwrap();
    assert_eq!(pictures(&to).unwrap().len(), 30);
    length(&from);
}

/// SC-EDGE-1105, and a path that is longer than the old limit.
#[test]
fn a_folder_is_made_or_the_reason_told() {
    let folder = Folder::new("folder");
    let mut deep = folder.0.join("new");
    while deep.as_os_str().len() < 230 {
        deep.push("0123456789");
    }
    let made = files::prepare(deep.to_str().unwrap()).unwrap();
    assert!(made.is_dir());
    assert_eq!(fs::read_dir(&made).unwrap().count(), 0);
    if let Some(hardware) = ready(SMALL) {
        let deep = Folder(made);
        let screen = Grey::new((SMALL.width, SMALL.height));
        let job = start(&deep, SMALL, hardware, &screen);
        film(&job, 3);
        job.order(Order::Finish(Ended::Finished));
        let (file, _) = saved(&job);
        assert!(file.as_os_str().len() > 255, "{file:?}");
        length(&file);
        assert_eq!(deep.names().len(), 1);
    }
    let file = folder.0.join("file");
    fs::write(&file, "").unwrap();
    assert!(files::prepare(file.join("x").to_str().unwrap()).is_err());
    assert!(files::prepare("").is_err());
    assert!(files::prepare("x").is_err());
}

pub fn screen(right: i32, bottom: i32, dpi: u32) -> Monitor {
    let rect = DesktopRect {
        left: 0,
        top: 0,
        right,
        bottom,
    };
    Monitor { rect, dpi }
}

/// The bar is measured and painted with GDI, and other tests count the objects
/// of the whole process.
pub fn gdi() -> MutexGuard<'static, ()> {
    NATIVE_TEST.lock().unwrap_or_else(PoisonError::into_inner)
}

fn sounds(on: bool) -> [(Source, Switch); 2] {
    let switch = Switch { on, level: 5 };
    [(Source::System, switch), (Source::Microphone, switch)]
}

fn drawn(shown: Shown) -> Drawn {
    Drawn {
        keys: true,
        shown,
        pointer: true,
    }
}

fn all() -> Vec<Bar> {
    let (usual, passwords) = (drawn(Shown::Shortcuts), drawn(Shown::All));
    let both = &sounds(true);
    let denied = Source::Microphone.why(Deaf::Denied);
    let gone = silent(&[Source::Microphone]);
    let refused = |why: Refusal, escape| {
        Bar::ready(
            (64, 64),
            &sounds(false),
            usual,
            Tools::Closed,
            false,
            Some(why.text()),
            escape,
        )
    };
    vec![
        Bar::ready((1920, 1080), both, usual, Tools::Open, true, None, true),
        Bar::ready(
            (1920, 1080),
            both,
            passwords,
            Tools::Never,
            true,
            Some(denied),
            true,
        ),
        refused(Refusal::SeveralMonitors, false),
        refused(Refusal::NoRoom, true),
        Bar::counting(3, false, true),
        Bar::counting(3, true, true),
        Bar::running(0, &[], usual, Tools::Never, false, Some(rough())),
        Bar::running(0, both, passwords, Tools::Closed, false, gone),
        Bar::running(0, both, usual, Tools::Open, true, None),
        Bar::saving(),
        Bar::told(Ended::Finished.text("錄屏 20261228-101112.mp4")),
        Bar::told(Ended::DiskLow.text("錄屏 20261228-101112（未完成）.mp4")),
    ]
}

#[test]
fn every_button_is_on_the_bar_and_takes_its_click() {
    let _guard = gdi();
    for dpi in [96, 144, 192] {
        for look in all() {
            let plan = Bars::of(&look, dpi);
            let mut end = 0;
            for item in &look.items {
                let r = plan.slot(item.button);
                assert!(r.left > end && r.right < plan.size.0, "{look:?}");
                assert!(r.top > 0 && r.bottom < plan.size.1);
                end = r.right;
                let at = Point {
                    x: r.left.midpoint(r.right),
                    y: r.top.midpoint(r.bottom),
                };
                assert_eq!(plan.hit(at), item.enabled.then_some(item.button));
            }
            let pixels = plan.paint(&look).unwrap();
            assert_eq!(pixels.len() as i32, plan.size.0 * plan.size.1 * 4);
            // It can be dragged by its left end.
            assert_eq!(plan.hit(Point { x: 4, y: 20 }), None);
        }
    }
}

/// The user aims at 完成 while the time goes on.
#[test]
fn the_buttons_stay_while_it_records() {
    let _guard = gdi();
    let microphone = Button::Sound(Source::Microphone);
    let keys = |on| Drawn {
        keys: on,
        ..drawn(Shown::All)
    };
    for button in [microphone, Button::Pointer, Button::Finish, Button::Abandon] {
        let at = |film, on, paused, note| {
            let tools = if on { Tools::Open } else { Tools::Closed };
            let look = Bar::running(film, &sounds(on), keys(on), tools, paused, note);
            Bars::of(&look, 96).slot(button)
        };
        let usual = at(0, true, false, None);
        for film in [59 * 60 * SECOND, 3 * 3600 * SECOND] {
            assert_eq!(usual, at(film, true, false, None));
        }
        assert_eq!(usual, at(0, false, false, None));
        assert_eq!(usual, at(0, true, true, None));
        assert_eq!(usual, at(0, true, false, Some(rough())));
    }
    for button in [microphone, Button::Pointer, Button::Start] {
        let at = |on, note| {
            Bars::of(
                &Bar::ready(
                    (800, 600),
                    &sounds(on),
                    keys(on),
                    Tools::Closed,
                    true,
                    note,
                    true,
                ),
                96,
            )
            .slot(button)
        };
        assert_eq!(at(true, None), at(false, silent(&[Source::System])));
    }
}

/// SC-REQ-1111.
#[test]
fn the_bar_is_beside_the_region_or_on_a_small_screen_in_it() {
    let _guard = gdi();
    let on = screen(1920, 1080, 96);
    let layout = Layout::new(vec![on]).unwrap();
    let whole = on.rect;
    let part = DesktopRect {
        left: 400,
        top: 200,
        right: 1200,
        bottom: 800,
    };
    for look in all() {
        let (_, r, inside) = place(&look, on, part);
        assert!(!inside && (r.top >= part.bottom || r.bottom <= part.top));
        let (_, r, inside) = place(&look, on, whole);
        assert!(inside && r.left >= 0 && r.right <= 1920 && r.bottom <= 1080);
        for narrow in [screen(700, 1000, 96), screen(1080, 1920, 192)] {
            let (plan, r, _) = place(&look, narrow, narrow.rect);
            assert!(r.left >= 0 && r.right <= narrow.rect.right, "{look:?}");
            assert_eq!((r.width(), r.height()), plan.size);
        }
    }
    for shown in Shown::ALL {
        assert!(fits_beside(&layout, part, shown));
        assert!(!fits_beside(&layout, whole, shown));
    }
}

/// SC-REQ-1129.
#[test]
fn a_hint_is_at_the_bottom_of_the_region_and_never_wider() {
    let _guard = gdi();
    let names = ["Ctrl", "Alt", "Shift", "Page Down"].map(str::to_owned);
    let region = screen(1920, 1080, 96).rect;
    let hint = |count: usize, times, region, dpi| {
        let hint = Hint::new(&names[..count], times, region, dpi).unwrap();
        assert_eq!(hint.pixels.len() as i32, hint.size.0 * hint.size.1 * 4);
        hint
    };
    let one = hint(1, 1, region, 96);
    assert!(hint(1, 3, region, 96).size.0 > one.size.0);
    assert!(hint(2, 1, region, 96).size.0 > one.size.0);
    let sized = |at: Point| DesktopRect {
        left: at.x,
        top: at.y,
        right: at.x + one.size.0,
        bottom: at.y + one.size.1,
    };
    let usual = sized(one.place(region, [None; 2], 96));
    assert!((usual.left + usual.right).abs_diff(1920) <= 1);
    assert!(usual.bottom < 1080 && usual.top > 900);
    // The bar is there if the whole screen is recorded.
    let bar = DesktopRect {
        left: 500,
        top: 1010,
        right: 1400,
        bottom: 1058,
    };
    let above = sized(one.place(region, [Some(bar), None], 96));
    assert!(above.bottom < bar.top && above.top > 800);
    let beside = DesktopRect {
        left: 0,
        right: 300,
        ..bar
    };
    assert_eq!(sized(one.place(region, [None, Some(beside)], 96)), usual);
    for dpi in [96, 192] {
        let small = screen(64, 64, dpi).rect;
        let hint = hint(4, 12, small, dpi);
        assert!(hint.size.0 <= 64 || hint.size.1 < 20, "{:?}", hint.size);
        assert!(hint.place(small, [None; 2], dpi).y >= 0);
    }
}

/// SC-REQ-1118, 1119. With the encoder far behind, the file it wrote does not
/// know how long some of the pictures were there.
#[test]
fn a_film_in_order_has_the_times_that_were_recorded() {
    let Some(hardware) = ready(SMALL) else { return };
    let folder = Folder::new("times");
    let from = folder.0.join("from.mp4");
    let film = Film {
        sound: true,
        ..SMALL
    };
    let writer = Writer::create(&from, film, hardware).unwrap();
    let each = SECOND / 30;
    for n in 0..6 {
        let picture = vec![90; 320 * 240 * 3 / 2];
        writer.write(&picture, n * each, each).unwrap();
        let sound = vec![9; HEARD as usize / 30 * 4];
        writer.hear(&sound, n * each, each).unwrap();
    }
    writer.finish().unwrap();
    let begins = |file: &Path| -> Vec<u64> {
        let all = pictures(file).unwrap();
        let end = all.last().map(|last| last.0 + last.1);
        all.iter().map(|one| one.0).chain(end).collect()
    };
    let near = |a: &[u64], b: &[u64]| {
        a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.abs_diff(*b) < SECOND / 500)
    };
    let whole = begins(&from);
    // The third one was there for four seconds.
    let real = [0, 1, 2, 122, 123, 125, 126].map(|n| n * each);
    let to = folder.0.join("to.mp4");
    put_in_order(&from, &to, &real, || false).unwrap();
    assert!(near(&begins(&to), &real), "{:?}", begins(&to));
    let long = |file| heard(file).unwrap().unwrap().1.len();
    assert_eq!(long(&to), long(&from));
    // Times that are not those of this file.
    for (n, times) in [&real[..6], &[&real[..], &[SECOND * 9]].concat()]
        .into_iter()
        .enumerate()
    {
        let to = folder.0.join(format!("other{n}.mp4"));
        put_in_order(&from, &to, times, || false).unwrap();
        assert!(near(&begins(&to), &whole), "{:?}", begins(&to));
    }
}
