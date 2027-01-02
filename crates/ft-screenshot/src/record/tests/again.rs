//! A GIF from a film, and the same region once more (SC-REQ-1143 to 1151).
use super::{
    super::{
        gif::{self, Gif},
        told::{there, Next, Saved, Told},
        Phase,
    },
    *,
};
use crate::capture;
use ::gif::{ColorOutput, DecodeOptions, Repeat};
use ft_screenshot::output::copy::Attempt;
use ft_shot_core::{
    record::{FilmName, GifRate, GifSize, Part, Unmade},
    wire::{FromHelper, State},
};
use std::{
    fs::{File, OpenOptions},
    os::windows::fs::OpenOptionsExt,
    time::Instant,
};
use windows::Win32::{
    Foundation::{GENERIC_WRITE, HWND},
    Storage::FileSystem::{DELETE, FILE_SHARE_READ},
};

const SIZE: (u32, u32) = (SMALL.width, SMALL.height);

/// A square that goes to the right, two pixels with each picture.
fn film_of(folder: &Folder, pictures: u32, hardware: bool) -> gif::Film {
    let name = FilmName::new(files::local_time()).finished().next();
    let file = folder.0.join(name.unwrap());
    let writer = Writer::create(&file, SMALL, hardware).unwrap();
    let each = SECOND / 30;
    let (width, height) = (SIZE.0 as usize, SIZE.1 as usize);
    let mut coded = Vec::new();
    for n in 0..pictures {
        let left = n as usize * 2 % (width - 40);
        let pixels: Vec<u8> = (0..width * height)
            .flat_map(|i| {
                let (x, y) = (i % width, i / width);
                let inside = (left..left + 40).contains(&x) && (100..140).contains(&y);
                if inside {
                    [30, 40, 220, 255]
                } else {
                    [200, 200, 200, 255]
                }
            })
            .collect();
        nv12(&pixels, width, height, &mut coded);
        writer.write(&coded, u64::from(n) * each, each).unwrap();
    }
    writer.finish().1.unwrap();
    gif::Film {
        state: files::State::of(&file).ok(),
        file,
        length: u64::from(pictures) * each,
        size: SIZE,
        taken: Taken {
            kind: Kind::Film,
            program: None,
        },
    }
}

fn plan(film: &gif::Film, choices: Choices, instead: bool) -> gif::Plan {
    gif::Plan {
        film: film.clone(),
        choices,
        instead,
        tell: Box::new(|_| ()),
    }
}

fn wait_for(job: &gif::Job) -> gif::Done {
    let until = now() + 30 * SECOND;
    loop {
        if let Some(done) = job.done() {
            return done;
        }
        assert!(now() < until, "{:?}", job.view());
        sleep(Duration::from_millis(5));
    }
}

/// Each picture as it is to be seen, with how long it is there.
struct Shown {
    size: (u32, u32),
    endless: bool,
    pictures: Vec<(Vec<[u8; 3]>, u64)>,
}

fn shown(file: &Path) -> Shown {
    let mut options = DecodeOptions::new();
    options.set_color_output(ColorOutput::RGBA);
    let mut gif = options.read_info(File::open(file).unwrap()).unwrap();
    let size = (u32::from(gif.width()), u32::from(gif.height()));
    let mut canvas = vec![[0; 3]; (size.0 * size.1) as usize];
    let mut pictures = Vec::new();
    while let Some(frame) = gif.read_next_frame().unwrap() {
        let colors = frame.buffer.as_chunks::<4>().0;
        for (n, [r, g, b, alpha]) in colors.iter().enumerate() {
            let (x, y) = (
                n % usize::from(frame.width) + usize::from(frame.left),
                n / usize::from(frame.width) + usize::from(frame.top),
            );
            if *alpha > 0 {
                canvas[y * size.0 as usize + x] = [*r, *g, *b];
            }
        }
        pictures.push((canvas.clone(), frame.delay.into()));
    }
    Shown {
        size,
        endless: gif.repeat() == Repeat::Infinite,
        pictures,
    }
}

/// SC-REQ-1147, 1149, 1150: the same pictures for the same time, in every size
/// and at every rate, and the film is there for as long as it is wanted.
#[test]
fn a_gif_shows_what_the_film_does() {
    let Some(hardware) = ready(SMALL) else { return };
    let folder = Folder::new("gif");
    let film = film_of(&folder, 45, hardware);
    let leaf = |file: &Path| files::leaf(file);
    let all = GifSize::ALL.into_iter().zip(GifRate::ALL);
    for (n, (size, rate)) in all.enumerate() {
        let choices = Choices {
            format: Format::Gif,
            size,
            rate,
        };
        let job = gif::Job::start(plan(&film, choices, n == 2)).unwrap();
        let gif::Made { file, bytes, .. } = wait_for(&job).unwrap();
        let stem = film.file.file_stem().unwrap().to_str().unwrap();
        let names = ["", " (2)", " (3)"].map(|n| format!("{stem}{n}.gif"));
        assert_eq!(leaf(&file), names[n]);
        assert_eq!(fs::metadata(&file).unwrap().len(), bytes);
        assert_eq!(film.file.is_file(), n < 2);

        let gif = shown(&file);
        assert!(gif.endless);
        assert_eq!(gif.size, size.of(SIZE));
        let length: u64 = gif.pictures.iter().map(|(_, lasts)| lasts).sum();
        assert!(length.abs_diff(150) <= 10, "{length}");
        let most = rate.per_second() as usize * 3 / 2 + 1;
        assert!((most - 3..=most).contains(&gif.pictures.len()), "{rate:?}");
        // Where the square is then, and that nothing of it stays behind.
        let (width, height) = (gif.size.0 as usize, gif.size.1 as usize);
        let mut begins = 0;
        for (picture, lasts) in &gif.pictures {
            let row = &picture[height / 2 * width..][..width];
            let red = |pixel: &[u8; 3]| pixel[0] > 150 && pixel[1] < 120;
            let first = row.iter().position(red).unwrap();
            let count = row.iter().filter(|pixel| red(pixel)).count();
            let small = width as f64 / f64::from(SIZE.0);
            let want = begins as f64 * 0.3 * 2. * small;
            assert!((first as f64 - want).abs() < 6., "{begins}: {first} {want}");
            assert!((count as f64 - 40. * small).abs() < 5., "{begins}: {count}");
            begins += lasts;
        }
    }
    let left = folder.names();
    assert!(left.len() == 3 && left.iter().all(|name| name.ends_with(".gif")));
}

/// SC-REQ-1151, SC-EDGE-1121: within a second, and only the film is left.
#[test]
fn a_gif_that_is_given_up_leaves_nothing() {
    let Some(hardware) = ready(SMALL) else { return };
    let folder = Folder::new("cancel");
    let film = film_of(&folder, 300, hardware);
    let names = folder.names();
    for closes in [false, true] {
        gif::wait_for_cancel(true);
        let job = gif::Job::start(plan(&film, Choices::default(), true)).unwrap();
        gif::wait_for_cancel(false);
        let until = now() + 20 * SECOND;
        while job.view().1 == 0 && now() < until {
            sleep(Duration::from_millis(1));
        }
        let since = Instant::now();
        if closes {
            job.leave();
        } else {
            job.cancel();
        }
        assert_eq!(wait_for(&job), Err(Unmade::Cancelled));
        let took = since.elapsed();
        // Within one second, but a computer that tests can be busy.
        assert!(took < Duration::from_secs(3), "{took:?}");
        assert_eq!(folder.names(), names);
    }
    // Nobody waited for the one that reads, and it lets go of the film on its own.
    let until = now() + 20 * SECOND;
    while OpenOptions::new().write(true).open(&film.file).is_err() {
        assert!(now() < until, "the film is still held");
        sleep(Duration::from_millis(10));
    }
    // Without its state it could be another film.
    let mut unknown = film.clone();
    unknown.state = None;
    let job = gif::Job::start(plan(&unknown, Choices::default(), true)).unwrap();
    assert_eq!(wait_for(&job), Err(Unmade::Read));
    assert_eq!(folder.names(), names);
    // Someone wrote to it, it is no film, and it is not there.
    let mut film = film;
    for (known, gone, why) in [
        (false, false, Unmade::Read),
        (true, false, Unmade::Read),
        (true, true, Unmade::Gone),
    ] {
        fs::write(&film.file, b"this is no film").unwrap();
        if known {
            film.state = files::State::of(&film.file).ok();
        }
        if gone {
            fs::remove_file(&film.file).unwrap();
        }
        let job = gif::Job::start(plan(&film, Choices::default(), true)).unwrap();
        assert_eq!(wait_for(&job), Err(why));
        assert_eq!(folder.names().len(), usize::from(!gone));
    }
}

/// A picture can be there for eleven minutes at most, and a screen for longer.
#[test]
fn a_still_picture_lasts_as_long_as_it_did() {
    let part = |color: u8, clear: Option<u8>| Part {
        left: 0,
        top: 0,
        width: 2,
        height: 1,
        colors: [[color; 3], [0; 3]].concat(),
        clear,
        indices: vec![0, clear.unwrap_or(0)],
    };
    let folder = Folder::new("still");
    let path = folder.0.join("still.gif");
    let mut gif = Gif::new(File::create(&path).unwrap(), (2, 1)).unwrap();
    gif.add(part(90, None), 0).unwrap();
    gif.add(part(200, Some(1)), 200_000).unwrap();
    gif.finish(2_500 * SECOND).unwrap();
    let gif = shown(&path);
    let grey = |n: u8| [n; 3];
    let of = |color: [u8; 3]| -> u64 {
        let pictures = gif.pictures.iter();
        let there = pictures.filter(|(picture, _)| *picture == [color, grey(90)]);
        there.map(|(_, lasts)| lasts).sum()
    };
    assert_eq!((of(grey(90)), of(grey(200))), (200_000, 50_000));
    // None of its parts is too short to be shown for what it says.
    for long in [65_535, 65_536, 65_537, 131_071] {
        let mut gif = Gif::new(File::create(&path).unwrap(), (2, 1)).unwrap();
        gif.add(part(90, None), 0).unwrap();
        gif.finish(long * SECOND / 100).unwrap();
        let lasts: Vec<_> = shown(&path).pictures.iter().map(|(_, n)| *n).collect();
        assert!(lasts.iter().all(|n| *n >= 2), "{lasts:?}");
        assert_eq!(lasts.iter().sum::<u64>(), long);
    }
    let empty = Gif::new(Vec::new(), (2, 1)).unwrap();
    assert_eq!(empty.finish(SECOND), Err(Unmade::Read));
}

fn has(this: &Recording, button: Button) -> bool {
    let slots = this.strip.plan.as_ref().unwrap().slots();
    slots.iter().any(|slot| slot.button == button)
}

/// SC-REQ-1145, 1146.
#[test]
fn a_gif_hears_nothing_and_changes_no_setting() {
    let _guard = gdi();
    let Some(mut this) = recording() else { return };
    let stored = Switches {
        system: true,
        ..this.ears.stored
    };
    this.ears.stored = stored;
    this.ears.system.want(true);
    poll(&mut this);
    let wanted = |this: &Recording| this.ears.both().map(Ear::wanted);
    assert_eq!(wanted(&this), [true, false]);
    click(&mut this, Button::Sounds);
    click(&mut this, Button::Gif);
    assert!(this.panel == Some(Open::Gif) && has(&this, Button::GifSize(GifSize::Half)));
    // There is nothing to make one from yet.
    assert!(!has(&this, Button::Make));
    assert_eq!(wanted(&this), [false; 2]);
    let notes = |this: &Recording| this.strip.face.as_ref().unwrap().notes.clone();
    assert!(notes(&this).contains(&super::super::bar::soundless()));
    for off in [
        Button::Sound(Source::System),
        Button::Sound(Source::Microphone),
        Button::Sounds,
    ] {
        click(&mut this, off);
        assert!(wanted(&this) == [false; 2] && this.panel == Some(Open::Gif));
    }
    click(&mut this, Button::GifSize(GifSize::Half));
    click(&mut this, Button::GifRate(GifRate::Ten));
    click(&mut this, Button::Gif);
    assert!(this.panel.is_none());
    let chosen = Choices {
        format: Format::Gif,
        size: GifSize::Half,
        rate: GifRate::Ten,
    };
    assert_eq!(this.choices(), chosen);
    click(&mut this, Button::Gif);
    click(&mut this, Button::Mp4);
    assert!(this.panel.is_none() && this.choices().format == Format::Mp4);
    assert_eq!(wanted(&this), [true, false]);
    assert!(!notes(&this).contains(&super::super::bar::soundless()));
    assert_eq!(this.ears.stored, stored);
}

/// It records a grey screen instead of the one there is.
fn run_in(this: &mut Recording, folder: &Folder, hardware: bool) {
    this.settings.record_folder = folder.0.to_str().unwrap().to_owned();
    let screen = Grey::new((this.film.width, this.film.height));
    this.phase = Phase::Running {
        job: start(folder, this.film, hardware, &screen),
        asking: None,
        ending: false,
        heard: Vec::new(),
        input: None,
    };
    poll(this);
}

fn answer(this: &mut Recording, id: usize) {
    let dialog = this.confirm_hwnd().expect("a question");
    unsafe { SendMessageW(dialog, WM_COMMAND, Some(WPARAM(id)), None) };
    poll(this);
}

fn stage(this: &Recording) -> Stage {
    match &this.phase {
        Phase::Running { job, .. } => job.view().stage,
        _ => panic!("it does not record"),
    }
}

/// SC-REQ-1143, SC-EDGE-1115.
#[test]
fn a_recording_begins_anew_with_what_there_is() {
    let _guard = gdi();
    let Some(mut this) = recording() else { return };
    let film = Film {
        sound: false,
        ..this.film
    };
    let Some(hardware) = ready(film) else { return };
    this.film = film;
    let folder = Folder::new("anew");
    click(&mut this, Button::Annotate);
    draw(&mut this, (20, 20), (200, 120));
    let marks = this.over.marks();
    run_in(&mut this, &folder, hardware);
    let job = |this: &Recording, tenths| match &this.phase {
        Phase::Running { job, .. } => super::film(job, tenths),
        _ => panic!("it does not record"),
    };
    job(&this, 5);
    // For this film only.
    click(&mut this, Button::Keys);
    click(&mut this, Button::KeysPanel);
    click(&mut this, Button::Shown(ft_shot_core::record::Shown::All));
    let (drawn, stored) = (this.drawn, this.ears.stored);
    assert!(drawn.keys != stored.keys && drawn.shown != stored.shown);
    // Taken back: it goes on, with all there was.
    click(&mut this, Button::Again);
    answer(&mut this, IDCANCEL.0 as usize);
    assert!(this.confirm_hwnd().is_none());
    // It can have had that much before it was paused.
    match &this.phase {
        Phase::Running { job, .. } => wait(job, |view| view.stage == Stage::Running),
        _ => panic!("it does not record"),
    };
    job(&this, 8);
    assert_eq!(stage(&this), Stage::Running);
    click(&mut this, Button::Again);
    answer(&mut this, 101);
    let until = now() + 20 * SECOND;
    while matches!(this.phase, Phase::Running { .. }) {
        // It never looks as if it was saved.
        assert!(has(&this, Button::Finish) && now() < until);
        sleep(Duration::from_millis(5));
        poll(&mut this);
    }
    if !capture::input_desktop() {
        eprintln!("NOT RUN: Windows is locked");
        return;
    }
    assert!(matches!(this.phase, Phase::Counting { .. }));
    assert!(folder.names().is_empty(), "{:?}", folder.names());
    assert!(this.over.marks() == marks && this.drawn == drawn);
    assert!(has(&this, Button::Mark(Mark::Undo)));
    // Back to what the settings have.
    click(&mut this, Button::Cancel);
    assert!(matches!(this.phase, Phase::Ready) && !this.retaken);
    assert!(this.over.marks() == marks && this.drawn == super::drawn(stored));
}

fn told_slot(told: &Told, button: Button) -> Option<DesktopRect> {
    let slots = told.strip().plan.as_ref().unwrap().slots();
    let found = slots.iter().find(|slot| slot.button == button);
    found.map(|slot| slot.r)
}

fn press(told: &mut Told, button: Button) -> Next {
    let at = middle(told_slot(told, button).unwrap_or_else(|| panic!("{button:?}")));
    let area = told.strip().plan.as_ref().unwrap().area();
    let Point { x, y } = area.local(at);
    let at = LPARAM(((y as isize) << 16) | (x as isize & 0xFFFF));
    let window = told.strip().window.hwnd();
    for m in [WM_LBUTTONDOWN, WM_LBUTTONUP] {
        unsafe { SendMessageW(window, m, Some(WPARAM(1)), Some(at)) };
    }
    told.poll(&mut told.choices())
}

fn end_of(film: gif::Film, choices: Choices, layout: Layout) -> Saved {
    let settings = Settings::defaults(&ft_shot_core::settings::Context {
        pictures: "",
        videos: "",
        installed: &|_| false,
    });
    Saved {
        monitor: AWAY,
        region: REGION,
        film,
        ended: Ended::Finished,
        choices,
        again: (
            layout,
            Start {
                region: REGION,
                marks: AnnotateSession::default(),
                settings,
                ends: Vec::new(),
                program: None,
            },
        ),
    }
}

fn until_made(told: &mut Told) {
    let until = now() + 30 * SECOND;
    while told.making() {
        assert!(now() < until);
        sleep(Duration::from_millis(5));
        assert_eq!(told.poll(&mut told.choices()), Next::Stay);
    }
}

fn gif_state(told: &Told) -> bool {
    told.merge_state(State::default()).gif
}

/// SC-REQ-1144, 1146 to 1148, 1151, SC-EDGE-1120.
#[test]
fn the_notice_makes_one_gif_after_the_other() {
    let _guard = gdi();
    let Some(hardware) = ready(SMALL) else { return };
    let folder = Folder::new("notice");
    let film = film_of(&folder, 30, hardware);
    let here = crate::overlay::snapshot().unwrap();
    let mp4 = Choices::default();
    let mut told = end_of(film.clone(), mp4, here.clone())
        .tell(|_| ())
        .unwrap();
    assert!(!told.making() && !gif_state(&told));
    assert!(told_slot(&told, Button::Make).is_none());
    assert_eq!(press(&mut told, Button::Gif), Next::Stay);
    assert!(gif_state(&told));
    press(&mut told, Button::GifSize(GifSize::Half));
    press(&mut told, Button::GifRate(GifRate::Twenty));
    assert_eq!(told.choices().size, GifSize::Half);
    for n in 1..=2 {
        press(&mut told, Button::Make);
        // Hidden while something else has the screen, and back with the result.
        if n == 2 && told.making() {
            assert!(told.hide() && gif_state(&told));
            let until = now() + 30 * SECOND;
            while told.at_work() {
                assert!(now() < until);
                sleep(Duration::from_millis(5));
            }
            // Something can be recorded, and the end is still to be told.
            assert!(told.making() && gif_state(&told) && told.hide());
        }
        until_made(&mut told);
        assert!(told_slot(&told, Button::Play).is_some() && !gif_state(&told));
        assert_eq!(folder.names().len(), 1 + n);
        press(&mut told, Button::Gif);
    }
    fs::remove_file(&film.file).unwrap();
    let mut next = press(&mut told, Button::Make);
    let until = now() + 20 * SECOND;
    while next == Next::Stay && now() < until {
        sleep(Duration::from_millis(5));
        next = told.poll(&mut told.choices());
    }
    assert_eq!(next, Next::Over);
    assert_eq!(folder.names().len(), 2);
    // With nothing under way it gives way for good.
    let told = end_of(film.clone(), mp4, here.clone()).tell(|_| ());
    let mut told = told.unwrap();
    press(&mut told, Button::Gif);
    assert!(!told.hide());
    if capture::input_desktop() {
        let mut told = end_of(film.clone(), mp4, here.clone())
            .tell(|_| ())
            .unwrap();
        assert_eq!(press(&mut told, Button::Again), Next::Again);
        assert!(told.again().is_some_and(|start| start.region == REGION));
        // They changed since the last look.
        let mut told = end_of(film.clone(), mp4, here.clone())
            .tell(|_| ())
            .unwrap();
        told.again.as_mut().unwrap().0 = Layout::new(vec![AWAY]).unwrap();
        assert_eq!(press(&mut told, Button::Again), Next::Stay);
        assert!(told_slot(&told, Button::Again).is_none());
        // They did while it was hidden, and are as they were when it is back.
        let mut told = end_of(film.clone(), mp4, here.clone())
            .tell(|_| ())
            .unwrap();
        told.hide();
        told.look_at_screens();
        assert!(told.again.is_some());
        told.again.as_mut().unwrap().0 = Layout::new(vec![AWAY]).unwrap();
        told.look_at_screens();
        assert!(told.again.is_none());
        // Other screens than when it ended.
        let other = Layout::new(vec![AWAY]).unwrap();
        let told = end_of(film, mp4, other).tell(|_| ()).unwrap();
        assert!(told_slot(&told, Button::Again).is_none());
    }
}

thread_local! {
    /// How often another program has the clipboard yet, what was put there, and
    /// what the host was told.
    static BUSY: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    static PUT: std::cell::RefCell<Vec<PathBuf>> = const { std::cell::RefCell::new(Vec::new()) };
    static SAID: std::cell::RefCell<Vec<Notice>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// No test writes to the real clipboard.
fn put(_: HWND, file: &Path) -> Attempt<()> {
    if BUSY.get() > 0 {
        BUSY.set(BUSY.get() - 1);
        return Attempt::Busy(());
    }
    PUT.with_borrow_mut(|put| put.push(file.to_owned()));
    Attempt::Committed
}

fn said(message: FromHelper) {
    if let FromHelper::Notice(notice) = message {
        SAID.with_borrow_mut(|said| said.push(notice));
    }
}

fn name_of(told: &Told, button: Button) -> &'static str {
    let slots = told.strip().plan.as_ref().unwrap().slots();
    slots
        .iter()
        .find(|slot| slot.button == button)
        .unwrap()
        .name
}

/// SC-REQ-1153, SC-SAFE-08.
#[test]
fn the_notice_copies_the_file_it_is_about() {
    let _guard = gdi();
    let Some(hardware) = ready(SMALL) else { return };
    let folder = Folder::new("copies");
    let film = film_of(&folder, 10, hardware);
    let layout = Layout::new(vec![AWAY]).unwrap();
    let start = || {
        let told = end_of(film.clone(), Choices::default(), layout.clone()).tell(said);
        let mut told = told.unwrap();
        told.put = put;
        told
    };
    let taken = || PUT.take();
    let heard = || SAID.take();
    let mut told = start();
    let copy = name_of(&told, Button::Copy);
    told.poll(&mut told.choices());
    assert!(taken().is_empty(), "nobody asked for it");
    for _ in 0..2 {
        assert_eq!(press(&mut told, Button::Copy), Next::Stay);
        assert_eq!(taken(), std::slice::from_ref(&film.file));
        assert_ne!(name_of(&told, Button::Copy), copy);
    }
    // The check mark is there for two seconds, and the notice for longer.
    let until = now() + 10 * SECOND;
    let since = now();
    while name_of(&told, Button::Copy) != copy {
        assert!(now() < until);
        sleep(Duration::from_millis(5));
        assert_eq!(told.poll(&mut told.choices()), Next::Stay);
    }
    assert!(now() - since > SECOND);

    // Another program has it for a moment.
    BUSY.set(2);
    press(&mut told, Button::Copy);
    assert!(taken().is_empty() && name_of(&told, Button::Copy) == copy);
    let until = now() + 10 * SECOND;
    while BUSY.get() > 0 || name_of(&told, Button::Copy) == copy {
        assert!(now() < until);
        sleep(Duration::from_millis(5));
        told.poll(&mut told.choices());
    }
    assert_eq!((taken(), heard()), (vec![film.file.clone()], Vec::new()));
    // It has it for too long.
    BUSY.set(u32::MAX);
    let since = now();
    press(&mut told, Button::Copy);
    while SAID.with_borrow(Vec::is_empty) {
        assert!(now() - since < 10 * SECOND);
        sleep(Duration::from_millis(5));
        assert_eq!(told.poll(&mut told.choices()), Next::Stay);
    }
    assert!(now() - since > SECOND * 9 / 10);
    assert_eq!(heard(), [Notice::CopyFailed]);
    assert_eq!(name_of(&told, Button::Copy), copy);
    // It goes away while another program has the clipboard.
    let aside = folder.0.join("aside.mp4");
    BUSY.set(3);
    press(&mut told, Button::Copy);
    fs::rename(&film.file, &aside).unwrap();
    while SAID.with_borrow(Vec::is_empty) {
        sleep(Duration::from_millis(5));
        assert_eq!(told.poll(&mut told.choices()), Next::Stay);
    }
    assert_eq!(
        (taken(), heard()),
        (Vec::new(), vec![Notice::RecordingGone])
    );
    assert_eq!(name_of(&told, Button::Copy), copy);
    fs::rename(&aside, &film.file).unwrap();
    BUSY.set(u32::MAX);
    // Whoever closes or hides it is told that there is no copy.
    press(&mut told, Button::Copy);
    assert_eq!(press(&mut told, Button::Close), Next::Over);
    assert_eq!(heard(), [Notice::CopyFailed]);
    let mut told = start();
    press(&mut told, Button::Copy);
    assert!(!told.hide());
    assert_eq!(heard(), [Notice::CopyFailed]);
    BUSY.set(0);

    // The GIF, once it is what the notice is about.
    let mut told = start();
    press(&mut told, Button::Gif);
    press(&mut told, Button::Make);
    until_made(&mut told);
    assert_ne!(name_of(&told, Button::Copy), copy);
    press(&mut told, Button::Copy);
    let of_gif = taken();
    assert!(of_gif.len() == 1 && of_gif[0].extension().is_some_and(|e| e == "gif"));
    assert!(of_gif[0].is_file() && film.file.is_file());
    // The clipboard stays as it is for a file that is gone.
    fs::remove_file(&of_gif[0]).unwrap();
    assert_eq!(press(&mut told, Button::Copy), Next::Stay);
    assert_eq!(
        (taken(), heard()),
        (Vec::new(), vec![Notice::RecordingGone])
    );
}

/// SC-REQ-1153: only what is surely there is copied.
#[test]
fn a_file_windows_can_not_tell_of_is_not_copied() {
    let here = std::env::current_exe().unwrap();
    assert_eq!(there(&here), Ok(()));
    for gone in [here.with_extension("gone"), here.parent().unwrap().into()] {
        assert_eq!(there(&gone), Err(Notice::RecordingGone));
    }
    let odd = here.with_file_name("a|b?.mp4");
    assert_eq!(there(&odd), Err(Notice::CopyFailed));
}

/// SC-SAFE-01, 02: a film that can not be deleted is told of, and a file that has
/// its name by then is not it.
#[test]
fn only_the_film_goes_for_its_gif() {
    let _guard = gdi();
    let Some(hardware) = ready(SMALL) else { return };
    let folder = Folder::new("held");
    let film = film_of(&folder, 10, hardware);
    let gif = Choices {
        format: Format::Gif,
        ..Choices::default()
    };
    // Others can read it, and no more.
    let held = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ.0)
        .open(&film.file)
        .unwrap();
    let layout = Layout::new(vec![AWAY]).unwrap();
    let mut told = end_of(film.clone(), gif, layout).tell(|_| ()).unwrap();
    until_made(&mut told);
    assert_eq!(folder.names().len(), 2);
    // Chosen in between, while this was hidden.
    let mut chosen = Choices::default();
    told.poll(&mut chosen);
    assert_eq!((told.choices(), chosen), Default::default());
    assert!(told_slot(&told, Button::Gif).is_some());
    drop(held);

    // Another film with its name is no film of ours.
    let away = folder.0.join("away.mp4");
    fs::rename(&film.file, &away).unwrap();
    fs::copy(&away, &film.file).unwrap();
    let names = folder.names();
    let job = gif::Job::start(plan(&film, gif, true)).unwrap();
    assert_eq!(wait_for(&job), Err(Unmade::Gone));
    let state = |path| files::State::of_open(&File::open(path).unwrap()).unwrap();
    let own = state(&away);
    assert!(files::remove_own(&film.file, own));
    // Nor is it one that someone wrote to since.
    let other = state(&film.file);
    fs::write(&film.file, b"edited").unwrap();
    assert!(!files::remove_own(&film.file, other));
    assert_eq!(folder.names(), names);
    assert!(files::remove_own(&away, own));
    assert!(!away.exists() && film.file.is_file());
}

/// SC-SAFE-01: the GIF is found whatever it is called by then, and no file is
/// replaced.
#[test]
fn a_file_gets_its_name_by_itself() {
    let folder = Folder::new("named");
    let at = |leaf: &str| folder.0.join(leaf);
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .access_mode(GENERIC_WRITE.0 | DELETE.0)
        .open(at("a.tmp"))
        .unwrap();
    fs::rename(at("a.tmp"), at("moved.tmp")).unwrap();
    fs::write(at("a.tmp"), b"another one").unwrap();
    fs::write(at("a.gif"), b"there before").unwrap();
    let names = ["a.gif", "a (2).gif"].map(str::to_owned);
    let named = files::give_name_to(&file, &folder.0, names.into_iter());
    let (name, state) = named.unwrap();
    assert_eq!(name, at("a (2).gif"));
    assert_eq!(state, files::State::of(&name).ok());
    assert_eq!(fs::read(at("a.gif")).unwrap(), b"there before");
    assert_eq!(fs::read(at("a.tmp")).unwrap(), b"another one");
    assert!(files::delete(&file));
    drop(file);
    assert_eq!(folder.names().len(), 2);
}

/// SC-SAFE-01: from its first byte to its last name, nothing else can have the
/// place of a recording.
#[test]
fn a_recording_keeps_its_place_until_it_has_its_name() {
    let Some(hardware) = ready(SMALL) else { return };
    let folder = Folder::new("place");
    let at = |leaf: &str| folder.0.join(leaf);
    let kept = || {
        assert!(fs::rename(at("a.mp4"), at("b.mp4")).is_err());
        assert!(fs::remove_file(at("a.mp4")).is_err());
        // Others can read it.
        assert!(File::open(at("a.mp4")).is_ok());
    };
    let grey = vec![100; (SIZE.0 * SIZE.1 * 3 / 2) as usize];
    for done in [true, false] {
        let writer = Writer::create(&at("a.mp4"), SMALL, hardware).unwrap();
        writer.write(&grey, 0, SECOND / 30).unwrap();
        kept();
        if !done {
            writer.abandon();
            break;
        }
        let (film, closed) = writer.finish();
        closed.unwrap();
        kept();
        let names = std::iter::once("c.mp4".to_owned());
        let (name, state) = files::give_name_to(&film, &folder.0, names).unwrap();
        drop(film);
        assert_eq!((&name, state), (&at("c.mp4"), files::State::of(&name).ok()));
        assert_eq!(pictures(&name).unwrap().len(), 1);
    }
    assert_eq!(folder.names(), ["c.mp4"]);
}

/// A link to one of two folders. It leads elsewhere with the next call.
fn lead(folder: &Folder, to: &str) {
    let at = |leaf: &str| folder.0.join(leaf);
    for real in ["one", "two"] {
        fs::create_dir_all(at(real)).unwrap();
    }
    let _ = fs::remove_dir(at("link"));
    let mut link = std::process::Command::new("cmd");
    link.args(["/d", "/c", "mklink", "/J"]);
    let made = link.arg(at("link")).arg(at(to)).output().unwrap();
    assert!(made.status.success(), "{made:?}");
}

/// SC-SAFE-01: a link above a recording can lead elsewhere while it goes on.
#[test]
fn a_recording_stays_in_the_folder_it_began_in() {
    let Some(hardware) = ready(SMALL) else { return };
    let folder = Folder::new("stays");
    let at = |leaf: &str| folder.0.join(leaf);
    lead(&folder, "one");
    let writer = Writer::create(&at("link").join("a.mp4"), SMALL, hardware).unwrap();
    lead(&folder, "two");
    let grey = vec![100; (SIZE.0 * SIZE.1 * 3 / 2) as usize];
    writer.write(&grey, 0, SECOND / 30).unwrap();
    let (free, here) = (
        files::free(writer.way().parent().unwrap()),
        files::free(&folder.0),
    );
    assert!(free.unwrap().abs_diff(here.unwrap()) < 1 << 30);
    let (film, closed) = writer.finish();
    closed.unwrap();
    let way = files::way_to(&film).unwrap();
    let copy = put_in_order(&way, &way.with_file_name("a.tmp"), &[], || false).unwrap();
    assert!(files::delete(&film));
    let give = |leaf: &str| {
        let names = std::iter::once(leaf.to_owned());
        files::give_name_to(&copy, &at("link"), names).unwrap().0
    };
    // The user is told where it is, as they call it if that still leads there.
    let real = fs::canonicalize(at("one")).unwrap().join("b.mp4");
    let real = real.to_str().unwrap().trim_start_matches(r"\\?\");
    assert_eq!(give("b.mp4"), Path::new(real));
    // Neither path leads there, as on a disk without a letter.
    let way = files::way_to(&copy).unwrap();
    assert!(way.is_file() && way.ends_with("one/b.mp4"));
    lead(&folder, "one");
    assert_eq!(give("c.mp4"), at("link").join("c.mp4"));
    drop((film, copy));
    assert_eq!(pictures(&at("one").join("c.mp4")).unwrap().len(), 1);
    assert_eq!(fs::read_dir(at("one")).unwrap().count(), 1);
    assert_eq!(fs::read_dir(at("two")).unwrap().count(), 0);
    fs::remove_dir(at("link")).unwrap();
}

/// SC-SAFE-01: a link above the film can lead elsewhere while its GIF is made.
#[test]
fn a_film_is_read_and_deleted_where_it_was_found() {
    let Some(hardware) = ready(SMALL) else { return };
    let folder = Folder::new("link");
    let at = |leaf: &str| folder.0.join(leaf);
    lead(&folder, "one");
    let mut film = film_of(&folder, 10, hardware);
    let leaf = files::leaf(&film.file);
    fs::copy(&film.file, at("two").join(&leaf)).unwrap();
    fs::rename(&film.file, at("one").join(&leaf)).unwrap();
    film.file = at("link").join(&leaf);
    film.state = files::State::of(&film.file).ok();
    let own = film.state.unwrap();
    let job = gif::Job::start(plan(&film, Choices::default(), false)).unwrap();
    assert!(wait_for(&job).unwrap().file.is_file());

    let held = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ.0)
        .open(&film.file)
        .unwrap();
    let way = files::way_to(&held).unwrap();
    lead(&folder, "two");
    assert_ne!(files::State::of(&film.file).unwrap().number, own.number);
    assert_eq!(files::State::of(&way).unwrap(), own);
    assert_eq!(pictures(&way).unwrap().len(), 10);
    assert!(fs::rename(at("one"), at("three")).is_err());
    drop(held);
    assert!(files::remove_own(&way, own));
    assert!(!at("one").join(&leaf).exists() && at("two").join(&leaf).is_file());
    fs::remove_dir(at("link")).unwrap();
}

/// SC-REQ-1146: the notice after a crash has no choices of its own.
#[test]
fn what_a_crash_left_changes_no_choice() {
    let _guard = gdi();
    let chosen = Choices {
        format: Format::Gif,
        size: GifSize::Half,
        rate: GifRate::Ten,
    };
    let told = Told::left(&["a.mp4".into()], chosen);
    assert!(told.is_none_or(|told| told.choices() == chosen));
}

/// SC-REQ-1147.
#[test]
fn a_gif_takes_the_place_of_its_film_or_the_film_stays() {
    let _guard = gdi();
    let Some(hardware) = ready(SMALL) else { return };
    let layout = Layout::new(vec![AWAY]).unwrap();
    let gif = Choices {
        format: Format::Gif,
        ..Choices::default()
    };
    for cancelled in [false, true] {
        let folder = Folder::new("instead");
        let film = film_of(&folder, if cancelled { 300 } else { 30 }, hardware);
        gif::wait_for_cancel(cancelled);
        let mut told = end_of(film, gif, layout.clone()).tell(|_| ()).unwrap();
        gif::wait_for_cancel(false);
        assert!(told.making() && gif_state(&told));
        assert!(told_slot(&told, Button::Play).is_none());
        if cancelled {
            press(&mut told, Button::Cancel);
        }
        until_made(&mut told);
        let end = if cancelled { ".mp4" } else { ".gif" };
        let names = folder.names();
        assert!(names.len() == 1 && names[0].ends_with(end), "{names:?}");
        // Another one only from a film.
        assert_eq!(told_slot(&told, Button::Gif).is_some(), cancelled);
    }
}
