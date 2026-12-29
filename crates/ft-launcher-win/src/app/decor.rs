//! The pictures of the 外观主题 in use (04's REQ-444 to REQ-446), made for the windows on a thread of their own: a summon
//! waits for none of them (PERF-01). The input and the history window share theirs, which are kept for as long as the theme is
//! in use. The management centre is larger: it draws the same until its own come, and lets go of those when it closes.

use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use ft_plugin_core::theme::PICTURE_SIZE;
use ft_ui::picture::Picture;
use ft_ui::scenery::{Decor, Figure, Fit, Scenery, CHARACTER_BY, CHARACTER_BY_CENTRE, TALLEST};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use super::skins::{self, Pictures, Why};
use super::{gui, handles, log, refresh_palette, settings, with};

/// Pictures are made, or cannot be.
pub(super) const WM_DECOR: u32 = WM_APP + 38;

/// The width a background is made for, in logical units: the wider of the two windows that share it.
const WIDE: f32 = ft_clip_core::session::layout::WIDTH_DIP as f32;
/// The highest an input row's picture is drawn, in logical units: the row grows with what is pasted.
const ROW: f32 = 144.0;

/// Whose pictures are made at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    /// The input and the history window.
    Small,
    Centre,
}

/// What one part's are made from.
#[derive(Clone, PartialEq)]
struct Order {
    pictures: Pictures,
    /// Pixels to a hundred logical units, on the finest screen there is.
    scale: u32,
}

#[derive(Default)]
struct State {
    wanted: Option<Pictures>,
    /// What each part has, or waits for.
    orders: [Option<Order>; 2],
    /// What came of them: the input window's, the history's, and the centre's own.
    small: Option<(Scenery, Scenery)>,
    centre: Option<Scenery>,
    /// The history window showed since the program started. Each window keeps a copy of its pictures on the graphics card, so
    /// one that was never shown is given none.
    history_seen: bool,
    /// The windows have these.
    decor: Decor,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// The last order of each part: an earlier one stops, and what it made is thrown away.
static ROUNDS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

enum Made {
    Small(Box<(Scenery, Scenery)>),
    Centre(Box<Scenery>),
    Not(Why),
}

/// What the threads made, with the round it was asked for in.
static MADE: Mutex<Vec<(Part, u64, Pictures, Made)>> = Mutex::new(Vec::new());

/// The theme in use, or the palette its pictures lie under, may be another: `pictures` from now on.
pub(super) fn follow(pictures: Option<Pictures>) {
    STATE.with(|s| s.borrow_mut().wanted = pictures);
    again();
}

/// The screens, or whether the management centre shows, may have changed: what is missing is made, and what is not used any more
/// let go of.
pub(crate) fn again() {
    let dpi = with(|a| a.monitors.infos.iter().map(|m| m.dpi.0).max()).flatten().unwrap_or(96);
    let open = settings::open_window().is_some();
    let orders = STATE.with(|s| {
        let mut s = s.borrow_mut();
        let order = s.wanted.clone().map(|pictures| Order { pictures, scale: dpi * 100 / 96 });
        let now = [order.clone(), order.filter(|_| open)];
        let mut asked = Vec::new();
        for (k, part) in [Part::Small, Part::Centre].into_iter().enumerate() {
            if s.orders[k] == now[k] {
                continue;
            }
            let round = ROUNDS[k].fetch_add(1, Ordering::SeqCst) + 1;
            s.orders[k] = now[k].clone();
            match &now[k] {
                // What there is stays until the other comes.
                Some(order) => asked.push((part, round, order.clone())),
                None if part == Part::Small => s.small = None,
                None => s.centre = None,
            }
        }
        asked
    });
    for (part, round, order) in orders {
        let hwnd = handles().hwnd.0 as isize;
        let work = move || {
            let from = Instant::now();
            let Some(made) = make(part, &order, &|| ROUNDS[part as usize].load(Ordering::SeqCst) != round) else { return };
            log(&format!("theme: the pictures of {} for {part:?} took {} ms", skins::called(&order.pictures.of), from.elapsed().as_millis()));
            MADE.lock().unwrap_or_else(PoisonError::into_inner).push((part, round, order.pictures, made));
            // SAFETY: a post by value to a window of this process; one that fails is made up for by the next message.
            let _ = unsafe { PostMessageW(Some(HWND(hwnd as *mut _)), WM_DECOR, WPARAM(0), LPARAM(0)) };
        };
        if let Err(e) = std::thread::Builder::new().name("theme pictures".into()).spawn(work) {
            log(&format!("theme: a thread for its pictures could not start ({e})"));
        }
    }
    show();
}

/// The history window comes up: its pictures are there for its first frame.
pub(super) fn history_shows() {
    STATE.with(|s| s.borrow_mut().history_seen = true);
    show();
}

/// [`WM_DECOR`]: what the threads made.
pub(super) fn drain() {
    let made = std::mem::take(&mut *MADE.lock().unwrap_or_else(PoisonError::into_inner));
    if made.is_empty() {
        return;
    }
    let mut gone = false;
    for (part, round, pictures, made) in made {
        if ROUNDS[part as usize].load(Ordering::SeqCst) != round {
            continue;
        }
        match made {
            Made::Small(two) => STATE.with(|s| s.borrow_mut().small = Some(*two)),
            Made::Centre(one) => STATE.with(|s| s.borrow_mut().centre = Some(*one)),
            Made::Not(why) => gone |= skins::not_drawn(&pictures.of, &why),
        }
    }
    show();
    if gone {
        refresh_palette();
    }
}

/// Hands the windows what there is, when that is not what they have.
fn show() {
    let new = STATE.with(|s| {
        let mut s = s.borrow_mut();
        let own = s.wanted.as_ref().is_some_and(|p| p.images.centre.is_some());
        let open = s.orders[Part::Centre as usize].is_some();
        let shared = || s.small.as_ref().filter(|_| open && !own).map(|(input, _)| input.clone());
        let now = Decor {
            input: s.small.as_ref().map(|(input, _)| input.clone()),
            history: s.small.as_ref().filter(|_| s.history_seen).map(|(_, history)| history.clone()),
            centre: s.centre.clone().or_else(shared),
        };
        (now != s.decor).then(|| {
            s.decor = now.clone();
            now
        })
    });
    if let Some(decor) = new {
        gui::set_decor(decor);
    }
}

/// The pictures of `part`; `None` when another order came meanwhile.
fn make(part: Part, order: &Order, stopped: &dyn Fn() -> bool) -> Option<Made> {
    let Pictures { dir, images, character, veil, .. } = &order.pictures;
    let px = |units: f32| (units * order.scale as f32 / 100.0).ceil() as u32;
    let one = |name: &Option<String>, fit: Fit, solid: bool| -> Result<Option<Picture>, Why> {
        let Some(name) = name.as_ref().filter(|_| !stopped()) else { return Ok(None) };
        let bytes = skins::picture(dir, name)?;
        let made = Picture::worn(&bytes, PICTURE_SIZE, fit, *veil, solid);
        made.map(Some).ok_or_else(|| Why::Broken(format!("{name} is no picture, or over {} x {} pixels", PICTURE_SIZE.0, PICTURE_SIZE.1)))
    };
    let figure = |by: f32| -> Result<Option<Figure>, Why> {
        let Some(c) = character else { return Ok(None) };
        let high = px(by * f32::from(c.height) / 100.0);
        Ok(one(&Some(c.image.clone()), Fit::High(high), false)?.map(|picture| Figure { picture, corner: c.side, height: c.height }))
    };
    let small = || {
        let fit = Fit::Cover(px(WIDE), px(WIDE * TALLEST));
        let background = one(&images.background, fit, true)?;
        let row = one(&images.input, Fit::Cover(px(WIDE), px(ROW)), true)?;
        let input = Scenery { veil: *veil, background, row, figure: figure(CHARACTER_BY)? };
        let own = one(&images.history, fit, true)?;
        let history = Scenery { background: own.or_else(|| input.background.clone()), ..input.clone() };
        Ok(Made::Small(Box::new((input, history))))
    };
    let centre = || {
        let background = one(images.centre.as_ref().map_or(&images.background, |_| &images.centre), Fit::Within(PICTURE_SIZE.0, PICTURE_SIZE.1), true)?;
        let row = one(&images.input, Fit::Cover(PICTURE_SIZE.0, px(ROW)), true)?;
        Ok(Made::Centre(Box::new(Scenery { veil: *veil, background, row, figure: figure(CHARACTER_BY_CENTRE)? })))
    };
    let made = match part {
        Part::Small => small(),
        Part::Centre => centre(),
    };
    (!stopped()).then(|| made.unwrap_or_else(Made::Not))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_plugin_core::theme::{Character, Corner, Images};
    use ft_prefs_core::glass::Surface;
    use ft_prefs_core::palette::{Palette, System};
    use ft_prefs_core::prefs::{Prefs, ThemeMode};
    use ft_prefs_core::skin::{Colours, Skin, SkinChoice};
    use std::path::PathBuf;

    /// Two by one pixels, black and white.
    const PNG: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 2, 0, 0, 0, 1, 8, 0, 0, 0, 0, 209, 73, 32, 86, 0, 0, 0, 11, 73, 68, 65, 84, 120, 156, 99, 96,
        248, 15, 0, 1, 2, 1, 0, 66, 190, 188, 104, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];

    fn order(dir: PathBuf, images: Images, character: Option<Character>) -> Order {
        let side = Some(Colours { pictured: true, ..Colours::default() });
        let system = System { dark: false, high_contrast: None, transparency: true };
        let palette = Palette::resolve_in(ThemeMode::Light, Prefs::default().accent, system, Some(&Skin { light: side, dark: side }));
        let veil = Surface::of(&palette).and_then(|s| s.veil).unwrap();
        Order { pictures: Pictures { of: SkinChoice::Own, dir, images, character, veil }, scale: 100 }
    }

    /// REQ-444: a window without a picture of its own has the theme's background, and each what else there is.
    #[test]
    fn each_window_has_its_own_pictures_or_the_shared_one() {
        let dir = std::env::temp_dir().join(format!("ft-decor-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["a.png", "b.png", "c.png"] {
            std::fs::write(dir.join(name), PNG).unwrap();
        }
        std::fs::write(dir.join("not.png"), b"text").unwrap();
        let name = |n: &str| Some(n.to_string());
        let small = |o: &Order| match make(Part::Small, o, &|| false) {
            Some(Made::Small(two)) => *two,
            _ => panic!("made"),
        };
        let shared = order(dir.clone(), Images { background: name("a.png"), ..Images::default() }, Some(Character { image: "c.png".into(), side: Corner::Left, height: 50 }));
        let (input, history) = small(&shared);
        assert_eq!(input, history, "the very same pictures, in memory once");
        assert!(input.background.is_some() && input.row.is_none() && input.figure.is_some_and(|f| f.corner == Corner::Left));
        let own = order(dir.clone(), Images { background: name("a.png"), history: name("b.png"), input: name("c.png"), centre: name("not.png") }, None);
        let (input, history) = small(&own);
        assert!(history.background.is_some() && input.background != history.background && input.row.is_some() && input.row == history.row);
        // What is no picture, and what went meanwhile, is said; an order that another took the place of makes nothing.
        assert!(matches!(make(Part::Centre, &own, &|| false), Some(Made::Not(Why::Broken(_)))));
        std::fs::remove_file(dir.join("a.png")).unwrap();
        assert!(matches!(make(Part::Small, &own, &|| false), Some(Made::Not(Why::Broken(_)))));
        assert!(make(Part::Small, &own, &|| true).is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
