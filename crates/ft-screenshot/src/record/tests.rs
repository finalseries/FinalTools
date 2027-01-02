mod again;

use super::{
    bar::{self, Hint},
    controls::{fits_beside, After, Button, Face, Panel, LISTED},
    drawn,
    encode::{decoded, heard, pictures, probe, put_in_order, there, Error, Film, Writer},
    files,
    grab::{Look, Screen},
    hear::{unknown, Ear, Found, Microphones, Peaks, State as Hearing},
    job::{now, Job, Order, Plan, Stage, View},
    mouse::{note, Heard, On},
    one_of, Ears, Open, Phase, Recording, Start, Strip, CLASS, NOTE,
};
use crate::{
    overlay::toolbar::Button as Mark,
    pin_window::{Window, NATIVE_TEST},
};
use ft_shot_core::{
    annotate::{AnnotateSession, Color, Mark as Shape, Tool},
    notice::Notice,
    record::{
        nv12, sample, Choices, Ended, Format, Microphone, Rate, Refusal, Shown, Sounds, Source,
        Switches, Volume, HEARD, SECOND,
    },
    region::{DesktopRect, Layout, Monitor, Point},
    settings::Settings,
    wire::{FromHelper, Kind, Made, Out, ProgramName, Taken},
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
use windows::Win32::{
    Foundation::{
        ERROR_NOT_FOUND, E_ACCESSDENIED, E_FAIL, E_INVALIDARG, E_OUTOFMEMORY, LPARAM, WPARAM,
    },
    System::Com::{CoInitializeEx, COINIT_MULTITHREADED},
    UI::WindowsAndMessaging::*,
};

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
    start_telling(folder, film, hardware, screen, ears, |_| ())
}

fn start_telling(
    folder: &Folder,
    film: Film,
    hardware: bool,
    screen: &Grey,
    ears: &[Ear],
    tell: impl Fn(FromHelper) + Send + 'static,
) -> Job {
    let plan = Plan {
        folder: folder.0.clone(),
        film: Film {
            sound: !ears.is_empty(),
            ..film
        },
        hardware,
        ears: ears.to_vec(),
        taken: Taken {
            kind: Kind::Film,
            program: Some(ProgramName("Player".into())),
        },
        tell: Box::new(tell),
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
        Stage::Saved { file, state, ended } => {
            // It is known which one it is, for a GIF of it.
            assert!(state.is_some() && state == files::State::of(&file).ok());
            (file, ended)
        }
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

/// 15's REQ-1505. Told before the job is over, for then the program can end.
#[test]
fn a_film_is_told_with_its_length_also_when_the_program_closes() {
    let Some(hardware) = ready(SMALL) else { return };
    for closes in [false, true] {
        let folder = Folder::new("told");
        let screen = Grey::new((SMALL.width, SMALL.height));
        let (tx, told) = std::sync::mpsc::channel();
        let tell = move |message| tx.send(message).unwrap();
        let job = start_telling(&folder, SMALL, hardware, &screen, &[], tell);
        film(&job, 10);
        if closes {
            job.leave();
        } else {
            job.order(Order::Finish(Ended::Finished));
        }
        let (file, _) = saved(&job);
        let Ok(FromHelper::Made(Made {
            kind: Kind::Film,
            program: Some(program),
            length_ms: Some(told_ms),
            out: Out::Saved(path),
            ..
        })) = told.try_recv()
        else {
            panic!("not told")
        };
        assert_eq!(program.0, "Player");
        assert_eq!(String::from_utf16(&path).unwrap(), file.to_str().unwrap());
        let long = length(&file) / (SECOND / 1000);
        assert!(long.abs_diff(told_ms.into()) < 100, "{long} {told_ms}");
        assert!(told.try_recv().is_err());
    }
    let folder = Folder::new("untold");
    let screen = Grey::new((SMALL.width, SMALL.height));
    let tell = |_| panic!("there is no film");
    let job = start_telling(&folder, SMALL, hardware, &screen, &[], tell);
    film(&job, 2);
    job.order(Order::Discard);
    assert_eq!(wait(&job, |view| view.stage.over()).stage, Stage::Nothing);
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

/// SC-REQ-1139: turned down while it was off.
#[test]
fn nothing_is_as_loud_as_it_was_before_it_was_off() {
    let ear = Ear::of_test(Source::Microphone);
    let hear = |at| {
        ear.hear(at, &[[0.5; 2]; 480], false);
        ear.peaks().film
    };
    assert_eq!(hear(SECOND), 0.5);
    ear.want(false);
    ear.set_volume(Volume::at(0.));
    ear.want(true);
    assert_eq!(hear(2 * SECOND), 0.);
    // While it goes on, a change does not click.
    ear.set_volume(Volume::PLAIN);
    assert!(hear(2 * SECOND + SECOND / 100) > 0.4);
    ear.set_volume(Volume::at(0.));
    assert!(hear(2 * SECOND + SECOND / 50) > 0.4);
    assert_eq!(hear(2 * SECOND + SECOND / 33), 0.);
}

/// Without a playback device, as on some servers, it says so and goes on trying.
#[test]
fn the_playback_device_is_heard_or_the_reason_known() {
    let ear = Ear::new(Source::System, true, None, Volume::PLAIN).unwrap();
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

/// SC-REQ-1139: turned down to nothing it is silent, and the track stays.
#[test]
fn the_film_has_the_volume_that_was_set() {
    let Some(hardware) = ready(SMALL) else { return };
    let folder = Folder::new("volume");
    let screen = Grey::new((SMALL.width, SMALL.height));
    let ear = Ear::of_test(Source::Microphone);
    let beeps = Beeps::new(&ear);
    let ears = std::slice::from_ref(&ear);
    let job = start_with(&folder, SMALL, hardware, &screen, ears);
    film(&job, 15);
    ear.set_volume(Volume::at(0.25));
    film(&job, 30);
    ear.set_volume(Volume::at(0.));
    film(&job, 45);
    job.order(Order::Finish(Ended::Finished));
    drop(beeps);
    let (begins, frames) = heard(&saved(&job).0).unwrap().expect("a sound track");
    let loudest = |from: u64, to: u64| {
        let all = frames.iter().zip(0..);
        let part = all.filter(|(_, n)| {
            let at = begins + n * 625 / 3;
            (from * SECOND / 10..to * SECOND / 10).contains(&at)
        });
        let most = part.map(|(frame, _)| frame[0].unsigned_abs()).max();
        f32::from(most.unwrap()) / 32768.
    };
    let (plain, half, none) = (loudest(2, 13), loudest(19, 28), loudest(34, 43));
    assert!((plain - 0.5).abs() < 0.06, "{plain}");
    assert!((half - 0.25).abs() < 0.04, "{half}");
    assert!(none < 0.002, "{none}");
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
    assert!(!path.exists());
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
    writer.finish().1.unwrap();
    assert_eq!(
        put_in_order(&from, &to, &[], || true).err(),
        Some(Error::Cancelled)
    );
    assert_eq!(folder.names(), ["a.mp4"]);
    drop(put_in_order(&from, &to, &[], || false).unwrap());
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

fn ears(sounds: Sounds, found: Found) -> Ears {
    let off = Switches {
        system: false,
        microphone: false,
        keys: false,
        shown: Shown::Shortcuts,
        pointer: false,
    };
    let mut ears = Ears::new(off, sounds, Format::Mp4).unwrap();
    ears.microphones = Microphones::of_test(found);
    ears
}

fn microphone(n: usize) -> Microphone {
    Microphone {
        id: format!("{{{n}}}"),
        name: format!("Microphone {n}"),
    }
}

/// SC-REQ-1138, SC-EDGE-1117.
#[test]
fn every_microphone_can_be_chosen_and_stays_chosen() {
    let of = |count: usize| Found {
        all: (0..count).map(microphone).collect(),
        default: Some("Microphone 0".to_owned()),
    };
    let mut ears = ears(Sounds::default(), of(2));
    let (list, pages) = ears.list(&of(2), 0, true);
    let buttons: Vec<_> = list.iter().filter_map(|one| one.button).collect();
    let microphones = [None, Some(0), Some(1)].map(Button::Microphone);
    assert_eq!((buttons.as_slice(), pages), (&microphones[..], 1));
    assert_eq!(list[0].detail, "Microphone 0");
    let chosen = |ears: &Ears, found: &Found| {
        let list = ears.list(found, 0, true).0;
        let chosen: Vec<_> = list.into_iter().filter(|one| one.chosen).collect();
        let [one] = &chosen[..] else {
            panic!("{chosen:?}")
        };
        (one.name.clone(), one.button)
    };
    assert_eq!(chosen(&ears, &of(2)).1, Some(Button::Microphone(None)));
    ears.choose(Some(1), &of(2));
    assert_eq!(ears.sounds.microphone, Some(microphone(1)));
    let (name, button) = chosen(&ears, &of(2));
    assert_eq!(name, "Microphone 1");
    assert_eq!(button, Some(Button::Microphone(Some(1))));
    // It is unplugged. It stays chosen, and nothing can be done with it.
    assert_eq!(chosen(&ears, &of(1)), ("Microphone 1".to_owned(), None));
    // One that went since the list was drawn.
    ears.choose(Some(7), &of(2));
    assert_eq!(ears.sounds.microphone, Some(microphone(1)));
    ears.choose(None, &of(2));
    assert_eq!(ears.sounds.microphone, None);
    // Not while a film without it is recorded.
    let list = ears.list(&of(2), 0, false).0;
    assert!(list.iter().all(|one| one.button.is_none()));
    // Page after page, each of them once.
    for count in 0..20 {
        let found = of(count);
        let pages = ears.list(&found, 0, true).1;
        let mut all = Vec::new();
        for page in 0..pages {
            let list = ears.list(&found, page, true).0;
            assert!(list.len() <= LISTED);
            all.extend(list.into_iter().filter_map(|one| one.button));
        }
        assert_eq!(
            all.iter().filter(|b| **b == Button::Next).count(),
            if pages > 1 { pages } else { 0 }
        );
        all.retain(|button| *button != Button::Next);
        let every = [None].into_iter().chain((0..count).map(Some));
        let every: Vec<_> = every.map(Button::Microphone).collect();
        assert_eq!(all, every);
        assert_eq!(
            ears.list(&found, pages, true).0,
            ears.list(&found, 0, true).0
        );
    }
}

/// SC-REQ-1139: in the film as loud as it was set, and never cut off.
#[test]
fn a_source_is_as_loud_as_it_was_set() {
    let ear = Ear::of_test(Source::Microphone);
    let mut at = SECOND;
    let mut hear = |part: f32, loud: f32| {
        ear.set_volume(Volume::at(part));
        let mut out = [[0.; 2]; 480];
        // The first of them goes from the last volume to this one.
        for _ in 0..2 {
            ear.peaks();
            ear.hear(at, &[[loud, -loud]; 480], false);
            out = [[0.; 2]; 480];
            ear.take(sample(at), &mut out);
            at += SECOND / 100;
        }
        let Peaks { film, raw, .. } = ear.peaks();
        (out[240], (film, raw))
    };
    let near = |(frame, (film, raw)): ([f32; 2], (f32, f32)), want: f32, gave: f32| {
        let same = |a: f32, b: f32| (a - b).abs() < 0.001;
        assert!(same(frame[0], want) && same(frame[1], -want), "{frame:?}");
        assert!(same(film, want) && same(raw, gave), "{film} {raw}");
    };
    near(hear(0.5, 0.25), 0.25, 0.25);
    near(hear(0.25, 0.25), 0.125, 0.25);
    // What the device gave is known all the same (SC-REQ-1141).
    near(hear(0., 0.25), 0., 0.25);
    assert!(!ear.louder());
    near(hear(1., 0.25), 0.5, 0.25);
    assert!(ear.louder() && !ear.louder());
    near(hear(1., 0.9), 1.8, 0.9);
}

/// Far away from the screen of whoever runs this.
const AWAY: Monitor = Monitor {
    rect: DesktopRect {
        left: -30_500,
        top: -30_400,
        right: -28_580,
        bottom: -29_320,
    },
    dpi: 96,
};
const REGION: DesktopRect = DesktopRect {
    left: -30_000,
    top: -30_200,
    right: -29_300,
    bottom: -29_700,
};

/// A recording that has not begun, without any sound. None where Windows can
/// not leave a window out.
fn recording() -> Option<Recording> {
    recording_of(REGION, Shown::Shortcuts)
}

fn recording_of(region: DesktopRect, shown: Shown) -> Option<Recording> {
    if !crate::scroll::can_leave_out() {
        eprintln!("NOT RUN: Windows can not leave a window out here");
        return None;
    }
    let settings = Settings {
        record_system: false,
        record_microphone: false,
        record_shown: shown,
        ..Settings::defaults(&ft_shot_core::settings::Context {
            pictures: "",
            videos: "",
            installed: &|_| false,
        })
    };
    let layout = Layout::new(vec![AWAY]).unwrap();
    let (marks, sounds) = (AnnotateSession::default(), Sounds::default());
    let start = Start {
        region,
        marks,
        settings,
        ends: Vec::new(),
        program: None,
    };
    Some(Recording::on(layout, start, sounds, Choices::default()).unwrap())
}

fn poll(this: &mut Recording) {
    assert!(this.poll(false, &mut [0; 16]).unwrap().is_none());
}

/// Windows tells the bar of the mouse.
fn send(this: &Recording, m: u32, at: Point) {
    let area = this.strip.plan.as_ref().unwrap().area();
    let Point { x, y } = area.local(at);
    let at = LPARAM(((y as isize) << 16) | (x as isize & 0xFFFF));
    let window = this.strip.window.hwnd();
    unsafe { SendMessageW(window, m, Some(WPARAM(1)), Some(at)) };
}

fn slot(this: &Recording, button: Button) -> DesktopRect {
    let slots = this.strip.plan.as_ref().unwrap().slots();
    let found = slots.iter().find(|slot| slot.button == button);
    found.unwrap_or_else(|| panic!("{button:?}")).r
}

fn middle(r: DesktopRect) -> Point {
    Point {
        x: r.left.midpoint(r.right),
        y: r.top.midpoint(r.bottom),
    }
}

fn click(this: &mut Recording, button: Button) {
    let at = middle(slot(this, button));
    send(this, WM_LBUTTONDOWN, at);
    poll(this);
    send(this, WM_LBUTTONUP, at);
    poll(this);
}

fn draw(this: &mut Recording, from: (i32, i32), to: (i32, i32)) {
    let at = |(x, y)| REGION.desktop(Point { x, y });
    note(On::Region, Heard::Down(at(from), false));
    note(On::Region, Heard::Move(at(to), false));
    note(On::Region, Heard::Up(at(to), false));
    note(On::Region, Heard::Lost);
    poll(this);
}

const ARROW: Button = Button::Mark(Mark::Tool(Tool::Arrow));
const RECT: Button = Button::Mark(Mark::Tool(Tool::Rect));

/// SC-REQ-1120, 1137, 1142.
#[test]
fn the_tools_and_the_panels_are_on_the_bar() {
    let _guard = gdi();
    let Some(mut this) = recording() else { return };
    let start = slot(&this, Button::Start);
    let there = |this: &Recording, button| {
        let plan = this.strip.plan.as_ref().unwrap();
        plan.slots().iter().any(|slot| slot.button == button)
    };
    assert!(!there(&this, ARROW));
    click(&mut this, Button::Annotate);
    assert!(there(&this, ARROW));
    // At once, with the arrow.
    draw(&mut this, (20, 20), (200, 120));
    assert!(matches!(this.over.marks()[..], [Shape::Arrow { .. }]));
    click(&mut this, RECT);
    draw(&mut this, (30, 30), (90, 90));
    assert_eq!(this.over.marks().len(), 2);
    let sounds = Button::Volume(Source::System);
    let size = Button::Mark(Mark::Size);
    click(&mut this, Button::Style);
    assert!(there(&this, size) && this.panel == Some(Open::Style));
    click(&mut this, Button::Mark(Mark::Swatch(Color::BLUE)));
    let blue = |shape: &Shape| matches!(shape, Shape::Rect { color, .. } if *color == Color::BLUE);
    assert!(blue(&this.over.marks()[1]));
    // One panel at a time.
    click(&mut this, Button::Sounds);
    assert!(there(&this, sounds) && !there(&this, size));
    click(&mut this, Button::Sounds);
    assert!(!there(&this, sounds) && this.panel.is_none());
    click(&mut this, Button::Style);
    // Drawing goes on without it.
    draw(&mut this, (100, 100), (150, 150));
    assert!(this.panel.is_none() && !there(&this, size));
    click(&mut this, Button::Style);
    click(&mut this, Button::Annotate);
    assert!(this.panel.is_none() && !there(&this, ARROW));
    assert_eq!(this.over.marks().len(), 3);
    assert_eq!(slot(&this, Button::Start), start);
    // The tool that was used last.
    click(&mut this, Button::Annotate);
    draw(&mut this, (200, 200), (250, 250));
    assert!(blue(&this.over.marks()[3]));
}

fn shown_in(this: &Recording) -> Shown {
    match &this.strip.face.as_ref().unwrap().panel {
        Some(Panel::Keys(drawn)) => drawn.shown,
        other => panic!("{other:?}"),
    }
}

/// SC-REQ-1131, 1137, 1154: before it records the choice is the setting.
#[test]
fn which_keys_are_shown_is_chosen_on_the_bar() {
    let _guard = gdi();
    let Some(mut this) = recording() else { return };
    let warns = |this: &Recording| {
        let face = this.strip.face.as_ref().unwrap();
        face.notes.contains(&bar::passwords())
    };
    let all = Button::Shown(Shown::All);
    click(&mut this, Button::Sounds);
    click(&mut this, Button::KeysPanel);
    assert_eq!(this.panel, Some(Open::Keys));
    assert!(shown_in(&this) == Shown::Shortcuts && !warns(&this));
    click(&mut this, all);
    assert!(shown_in(&this) == Shown::All && warns(&this));
    assert_eq!(this.ears.stored.shown, Shown::All);
    // The switch is the one on the bar. What is chosen does not turn it on.
    click(&mut this, Button::Keys);
    click(&mut this, Button::Shown(Shown::Shortcuts));
    click(&mut this, all);
    assert!(!this.drawn.keys && !warns(&this));
    let stored = this.ears.stored;
    assert!(!stored.keys && stored.shown == Shown::All && stored.pointer);
    click(&mut this, Button::KeysPanel);
    assert!(this.panel.is_none());
}

/// SC-REQ-1103, 1104: from the countdown on it is for this film.
#[test]
fn what_is_chosen_in_the_countdown_goes_with_it() {
    let _guard = gdi();
    let Some(mut this) = recording() else { return };
    let (drawn, stored) = (this.drawn, this.ears.stored);
    click(&mut this, Button::KeysPanel);
    let number = Window::new(CLASS, WS_EX_TOPMOST | WS_EX_TRANSPARENT).unwrap();
    this.phase = Phase::Counting {
        until: now() + 60 * SECOND,
        folder: PathBuf::new(),
        number,
        shown: 0,
    };
    poll(&mut this);
    for button in [Button::Shown(Shown::All), Button::Keys, Button::Pointer] {
        click(&mut this, button);
    }
    assert!(matches!(this.phase, Phase::Counting { .. }));
    assert_eq!(shown_in(&this), Shown::All);
    assert!(this.drawn.keys != drawn.keys && this.drawn.pointer != drawn.pointer);
    assert_eq!(this.ears.stored, stored);
    click(&mut this, Button::Cancel);
    assert!(matches!(this.phase, Phase::Ready));
    assert_eq!((this.drawn, this.ears.stored), (drawn, stored));
}

/// SC-REQ-1111: where the bar would be in the film, all keys are not taken if
/// there is no room for the line that they bring.
#[test]
fn all_keys_are_not_taken_without_room_to_warn() {
    let _guard = gdi();
    let layout = Layout::new(vec![AWAY]).unwrap();
    let region = |below| DesktopRect {
        top: AWAY.rect.top + 20,
        bottom: AWAY.rect.bottom - below,
        ..REGION
    };
    let fits = |below, shown| fits_beside(&layout, region(below), shown);
    // With less the bar is at the side, where there is room for both.
    let tight = (20..400).find(|n| fits(*n, Shown::Shortcuts) && !fits(*n, Shown::All));
    let tight = tight.unwrap();
    for (below, taken) in [(tight, false), (400, true)] {
        let Some(mut this) = recording_of(region(below), Shown::Shortcuts) else {
            return;
        };
        this.strip.free = false;
        this.show_keys(Shown::All);
        assert_eq!(this.drawn.shown == Shown::All, taken);
        assert!(this.cramped != taken && this.fits);
    }
    // And back, where that is what it takes to begin.
    let Some(mut this) = recording_of(region(tight), Shown::All) else {
        return;
    };
    (this.strip.free, this.fits) = (false, false);
    assert_eq!(this.why_not(), Some(Refusal::NoRoom));
    this.show_keys(Shown::Shortcuts);
    assert_ne!(this.why_not(), Some(Refusal::NoRoom));
}

/// SC-REQ-1137, 1139: told to the host once the user lets go.
#[test]
fn a_volume_follows_the_mouse_and_is_kept() {
    let _guard = gdi();
    let Some(mut this) = recording() else { return };
    click(&mut this, Button::Sounds);
    let volume = Button::Volume(Source::Microphone);
    let field = this.strip.plan.as_ref().unwrap().field(volume).unwrap();
    let to = |part: i32| Point {
        x: field.left + field.width() * part / 100,
        ..middle(field)
    };
    let now = |this: &Recording| this.ears.sounds.microphone_volume.percent();
    send(&this, WM_LBUTTONDOWN, to(50));
    poll(&mut this);
    assert_eq!(now(&this), 100);
    send(&this, WM_MOUSEMOVE, to(25));
    poll(&mut this);
    assert_eq!(
        (now(&this), this.sounds().microphone_volume.percent()),
        (50, 100)
    );
    // Beyond the end of it.
    send(&this, WM_MOUSEMOVE, to(140));
    poll(&mut this);
    assert_eq!(now(&this), 200);
    send(&this, WM_LBUTTONUP, to(140));
    poll(&mut this);
    assert_eq!(this.sounds().microphone_volume, Volume::MOST);
    assert_eq!(this.sounds().system_volume, Volume::PLAIN);
}

/// The mouse can be further when it is let go than where it was last seen.
#[test]
fn what_is_dragged_ends_where_the_mouse_is_let_go() {
    let _guard = gdi();
    let Some(mut this) = recording() else { return };
    this.ears.microphones = Microphones::of_test(Found::default());
    poll(&mut this);
    click(&mut this, Button::Sounds);
    let slider = Button::Volume(Source::System);
    let field = this.strip.plan.as_ref().unwrap().field(slider).unwrap();
    let at = |x| Point {
        x,
        y: middle(field).y,
    };
    send(&this, WM_LBUTTONDOWN, middle(field));
    send(&this, WM_MOUSEMOVE, at(field.left + field.width() / 4));
    send(&this, WM_LBUTTONUP, at(field.left));
    poll(&mut this);
    assert_eq!(this.sounds().volume(Source::System).percent(), 0);
}

/// What the last one gave is not taken for a sound of the next.
#[test]
fn another_microphone_has_to_be_heard_itself() {
    let mut ears = ears(Sounds::default(), Found::default());
    ears.microphone = Ear::of_test(Source::Microphone);
    let loud = |ears: &Ears| ears.microphone.hear(now(), &[[0.5; 2]; 480], false);
    let heard = |ears: &mut Ears| {
        ears.measure();
        let mut quiet = ears.quiet;
        !quiet.look(now(), Some(0.)) && !quiet.look(now() + 6 * SECOND, Some(0.))
    };
    ears.microphone.open(false);
    assert!(!heard(&mut ears));
    loud(&ears);
    assert!(heard(&mut ears) && heard(&mut ears));
    // Nobody looked while it was opened.
    loud(&ears);
    ears.microphone.open(true);
    assert!(!heard(&mut ears));
    loud(&ears);
    assert!(heard(&mut ears));
    // Turned on again.
    loud(&ears);
    ears.flip(Source::Microphone);
    ears.flip(Source::Microphone);
    let left = ears.microphone.peaks();
    assert_eq!((left.film, left.raw), (0., 0.));
}

/// SC-REQ-1140: a level is that of the device that is heard now.
#[test]
fn another_microphone_has_a_level_of_its_own() {
    let mut ears = ears(Sounds::default(), Found::default());
    ears.microphone = Ear::of_test(Source::Microphone);
    let loud = |ears: &mut Ears| {
        ears.microphone.hear(now(), &[[0.5; 2]; 480], false);
        ears.measure();
        assert!(ears.levels()[1] > 0);
    };
    loud(&mut ears);
    ears.microphone.open(false);
    ears.measure();
    assert_eq!(ears.levels()[1], 0);
    loud(&mut ears);
    ears.choose(None, &Found::default());
    assert_eq!(ears.levels()[1], 0);
}

/// SC-REQ-1138: another one can be chosen while a device is opened.
#[test]
fn a_device_that_is_not_chosen_any_more_does_not_begin() {
    let ear = Ear::of_test(Source::Microphone);
    let opened = || ear.peaks().opened;
    ear.choose(Some("a".to_owned()));
    ear.choose(Some("b".to_owned()));
    let before = opened();
    let never = || -> windows::core::Result<()> { panic!("it was started") };
    assert!(!ear.begin(Some("a"), true, never).unwrap());
    assert!(!ear.begin(None, false, never).unwrap());
    assert_eq!(opened(), before);
    assert!(ear.begin(Some("b"), false, || Ok(())).unwrap());
    assert_eq!(opened(), before + 1);
    assert!(ear.begin(Some("b"), false, || Err(E_FAIL.into())).is_err());
    ear.want(false);
    assert!(!ear.begin(Some("b"), false, never).unwrap());
    assert_eq!(opened(), before + 1);
}

/// SC-REQ-1111, 1141: where there is room for one, none hides the others.
#[test]
fn every_note_has_its_turn() {
    let notes = ["a", "b", "c"];
    let said = |at| one_of(&notes, at * NOTE + 1).unwrap();
    assert_eq!([0, 1, 2, 3].map(said), ["a", "b", "c", "a"]);
    assert_eq!(one_of(&notes, NOTE - 1), Some("a"));
    assert_eq!(one_of(&[], 5 * NOTE), None);
}

/// SC-EDGE-1117: only if it is not there.
#[test]
fn only_an_unknown_microphone_is_replaced() {
    let is = |code| unknown(&windows::core::Error::from_hresult(code));
    assert!(is(ERROR_NOT_FOUND.to_hresult()) && is(E_INVALIDARG));
    assert!(!is(E_FAIL) && !is(E_OUTOFMEMORY) && !is(E_ACCESSDENIED));
}

/// SC-REQ-1138: it can be unplugged, or another one plugged in, in between.
#[test]
fn a_click_chooses_the_microphone_that_was_pressed() {
    let _guard = gdi();
    let Some(mut this) = recording() else { return };
    let plug = |this: &mut Recording, all: &[usize]| {
        this.ears.microphones = Microphones::of_test(Found {
            all: all.iter().copied().map(microphone).collect(),
            default: None,
        });
        poll(this);
    };
    let chosen = |this: &Recording| this.sounds().microphone.clone();
    plug(&mut this, &[1, 2]);
    click(&mut this, Button::Sounds);
    let first = Button::Microphone(Some(0));
    let at = middle(slot(&this, first));
    for (after, want) in [(&[2][..], None), (&[1, 3], Some(microphone(1)))] {
        plug(&mut this, &[1, 2]);
        send(&this, WM_LBUTTONDOWN, at);
        poll(&mut this);
        plug(&mut this, after);
        send(&this, WM_LBUTTONUP, at);
        poll(&mut this);
        assert_eq!(chosen(&this), want);
    }
}

/// SC-REQ-1111: where the bar would be in the film, a panel that pushes the
/// notes into the region is not opened.
#[test]
fn a_panel_never_brings_a_note_into_the_film() {
    let _guard = gdi();
    let region = |below| DesktopRect {
        top: AWAY.rect.top + 20,
        bottom: AWAY.rect.bottom - below,
        ..REGION
    };
    for (below, opens) in [(290, false), (400, true)] {
        let Some(mut this) = recording_of(region(below), Shown::All) else {
            return;
        };
        this.ears.microphones = Microphones::of_test(Found::default());
        (this.strip.free, this.strip.stale) = (false, true);
        poll(&mut this);
        let plan = |this: &Recording| this.strip.plan.clone().unwrap();
        assert!(!plan(&this).inside && plan(&this).notes.is_some());
        click(&mut this, Button::Sounds);
        assert_eq!((this.panel.is_some(), this.cramped), (opens, !opens));
        assert!(!plan(&this).inside && plan(&this).notes.is_some());
        let mut plates = this.strip.plates().into_iter().flatten();
        assert!(plates.all(|r| r.intersection(region(below)).is_none()));
    }
}

/// Until the new bar is on the screen, a click is on the old one.
#[test]
fn a_bar_that_can_not_be_drawn_stays_as_it_was() {
    let _guard = gdi();
    let mut strip = Strip::new(AWAY, REGION).unwrap();
    let (first, next) = (Face::saving(), Face::told("x".to_owned(), After::default()));
    strip.show(first.clone(), [0; 2]).unwrap();
    let plan = strip.plan.clone();
    assert!(strip.shows(&first));
    unsafe { DestroyWindow(strip.window.hwnd()) }.unwrap();
    assert!(strip.show(next, [0; 2]).is_err());
    assert_eq!(strip.face, Some(first.clone()));
    assert!(strip.plan == plan && !strip.shows(&first));
}

/// SC-REQ-1111.
#[test]
fn the_bar_can_be_moved_and_stays_on_the_screen() {
    let _guard = gdi();
    let Some(mut this) = recording() else { return };
    let bar = |this: &Recording| this.strip.plan.as_ref().unwrap().bar;
    let before = bar(&this);
    let grip = Point {
        x: before.left + 4,
        y: before.top + 20,
    };
    let by = |x, y| Point {
        x: grip.x + x,
        y: grip.y + y,
    };
    send(&this, WM_LBUTTONDOWN, grip);
    send(&this, WM_MOUSEMOVE, by(-40, 30));
    poll(&mut this);
    let moved = bar(&this);
    assert_eq!((moved.left, moved.top), (before.left - 40, before.top + 30));
    // The place on the bar is not the one on the desktop any more.
    send(&this, WM_MOUSEMOVE, by(9000, 9000));
    poll(&mut this);
    let corner = bar(&this);
    assert_eq!(
        (corner.right, corner.bottom),
        (AWAY.rect.right, AWAY.rect.bottom)
    );
    send(&this, WM_LBUTTONUP, by(9000, 9000));
    send(&this, WM_MOUSEMOVE, by(0, 0));
    click(&mut this, Button::Annotate);
    assert_eq!(bar(&this).right, corner.right);
    assert_eq!(bar(&this).top, corner.top);
}

/// SC-REQ-1124: the press that ends a text is also one on the bar.
#[test]
fn the_first_press_after_a_text_counts() {
    let _guard = gdi();
    let Some(mut this) = recording() else { return };
    let pump = |this: &mut Recording| {
        unsafe {
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        }
        poll(this);
    };
    click(&mut this, Button::Annotate);
    click(&mut this, Button::Mark(Mark::Tool(Tool::Text)));
    draw(&mut this, (30, 40), (30, 40));
    pump(&mut this);
    let Some(editor) = this.annotate.as_ref().unwrap().editor_hwnd() else {
        eprintln!("NOT RUN: another program came to the front");
        return;
    };
    unsafe {
        let edit = GetWindow(editor, GW_CHILD).unwrap();
        SendMessageW(edit, WM_CHAR, Some(WPARAM('字' as usize)), Some(LPARAM(1)));
    }
    pump(&mut this);
    if unsafe { GetForegroundWindow() } != editor {
        eprintln!("NOT RUN: the box may not come to the front here");
        return;
    }
    let pen = Button::Mark(Mark::Tool(Tool::Freehand));
    let at = middle(slot(&this, pen));
    send(&this, WM_LBUTTONDOWN, at);
    poll(&mut this);
    let typing = |this: &Recording| this.annotate.as_ref().unwrap().types();
    assert!(!typing(&this) && this.strip.pressed == Some(pen));
    pump(&mut this);
    // Another program in front would have taken the mouse by now.
    assert_eq!(this.strip.pressed, Some(pen));
    send(&this, WM_LBUTTONUP, at);
    poll(&mut this);
    let marks = this.annotate.as_ref().unwrap().shown().unwrap();
    assert_eq!(marks.tool, Some(Tool::Freehand));
    assert!(matches!(&this.over.marks()[..], [Shape::Text { text, .. }] if text == "字"));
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
    let usual = sized(one.place(region, [None; 3], 96));
    assert!((usual.left + usual.right).abs_diff(1920) <= 1);
    assert!(usual.bottom < 1080 && usual.top > 900);
    // The bar is there if the whole screen is recorded.
    let bar = DesktopRect {
        left: 500,
        top: 1010,
        right: 1400,
        bottom: 1058,
    };
    let above = sized(one.place(region, [Some(bar), None, None], 96));
    assert!(above.bottom < bar.top && above.top > 800);
    let beside = DesktopRect {
        left: 0,
        right: 300,
        ..bar
    };
    assert_eq!(
        sized(one.place(region, [None, None, Some(beside)], 96)),
        usual
    );
    for dpi in [96, 192] {
        let small = screen(64, 64, dpi).rect;
        let hint = hint(4, 12, small, dpi);
        assert!(hint.size.0 <= 64 || hint.size.1 < 20, "{:?}", hint.size);
        assert!(hint.place(small, [None; 3], dpi).y >= 0);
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
    writer.finish().1.unwrap();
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
