//! Screenshots and recordings among the results (15-shots): what the session asks goes to the thread that finds them
//! ([`crate::shots`]), and what that says comes back here.

use super::*;
use crate::shots::{Choice, History, News, Order, Shots, ShotsNow, Whole};
use ft_shots_core::record::Own;
use ft_shots_core::wire::Source;
use ft_shots_core::{Class, Place};
use ft_ui::picture::Picture;

pub(super) const WM_SHOTS: u32 = WM_APP + 0x41;

/// What the screenshot extension just made (15's REQ-1505).
pub(super) struct Made {
    pub class: Class,
    pub at: ft_shots_core::Time,
    /// The program that was in use.
    pub program: Option<String>,
    pub length_ms: Option<u32>,
    pub out: Out,
}

pub(super) enum Out {
    /// The full path of the file.
    Saved(Vec<u16>),
    /// Copied: the sequence number of the clipboard right after.
    Copied { seq: u32 },
}

struct Search {
    shots: Shots,
    news: Receiver<News>,
    now: Option<ShotsNow>,
    thumbs: Thumbs,
}

/// The thumbnails that show, or did a moment ago. Only while the input window is open (PERF-1504).
#[derive(Default)]
struct Thumbs {
    shown: bool,
    /// Those used last at the end. The size is the one that was asked for.
    ready: Vec<(Place, (u32, u32), Option<Picture>)>,
    asked: Vec<(Place, (u32, u32))>,
}

/// So many bytes of pixels, and so many thumbnails.
const BYTES: u64 = 8 << 20;
const MOST: usize = 256;

impl Thumbs {
    /// Outside it is asked for, once.
    fn get(&mut self, place: &Place, size: (u32, u32)) -> Result<Option<Picture>, bool> {
        if let Some(i) = self.ready.iter().position(|t| t.0 == *place && t.1 == size) {
            let one = self.ready.remove(i);
            let picture = one.2.clone();
            self.ready.push(one);
            return Ok(picture);
        }
        let new = self.shown && !self.asked.iter().any(|a| a.0 == *place && a.1 == size);
        if new {
            self.asked.push((place.clone(), size));
        }
        Err(new)
    }

    /// The picture there is another one now, or gone. Whether the window is to be drawn for it. One that is being made will
    /// be of the new picture.
    fn forget(&mut self, place: &Place) -> bool {
        let before = self.ready.len();
        self.ready.retain(|t| t.0 != *place);
        self.ready.len() < before
    }

    /// It will not come: when it shows again it is asked for again.
    fn unasked(&mut self, place: &Place, size: (u32, u32)) {
        self.asked.retain(|a| a.0 != *place || a.1 != size);
    }

    /// Whether the window is to be drawn for it.
    fn put(&mut self, place: Place, size: (u32, u32), picture: Option<Picture>) -> bool {
        self.unasked(&place, size);
        if !self.shown {
            return false;
        }
        self.ready.retain(|t| t.0 != place);
        self.ready.push((place, size, picture));
        let bytes = |t: &(Place, (u32, u32), Option<Picture>)| t.2.as_ref().map_or(0, |p| u64::from(p.size().0) * u64::from(p.size().1) * 4);
        while self.ready.len() > MOST || self.ready.iter().map(bytes).sum::<u64>() > BYTES {
            self.ready.remove(0);
        }
        true
    }

    /// The input window opened, or was hidden. A picture may be another one by the next time.
    fn show(&mut self, shown: bool) {
        *self = Thumbs { shown, ..Thumbs::default() };
    }
}

thread_local! {
    static SEARCH: RefCell<Option<Search>> = const { RefCell::new(None) };
    /// The settings may be others.
    static FOLLOWS: Cell<bool> = const { Cell::new(false) };
}

fn order(o: Order) {
    SEARCH.with(|s| s.borrow().as_ref().map(|s| s.shots.order(o)));
}

pub(super) fn start(hwnd: HWND, data_dir: &std::path::Path) {
    let (told, news) = std::sync::mpsc::channel();
    let hwnd = hwnd.0 as isize;
    let tell = move |n| {
        if told.send(n).is_ok() {
            post_to(hwnd, WM_SHOTS);
        }
    };
    match Shots::new(data_dir.join("shots"), crate::shots::launch(), tell) {
        Ok(shots) => {
            SEARCH.with(|s| *s.borrow_mut() = Some(Search { shots, news, now: None, thumbs: Thumbs::default() }));
            settings::install_shots(settings::ShotsHooks { current: now, apply, read_again: || order(Order::ReadAgain), look: || order(Order::Look) });
            follow();
        }
        Err(e) => log(&format!("shots: the thread could not be started ({:?})", e.kind())),
    }
}

/// Has the settings in effect followed, those of the screenshot extension among them.
pub(super) fn follow() {
    let choice = with(|a| {
        let values = &a.screenshot.values;
        let path = |p: &str| p.encode_utf16().collect();
        Choice { search: a.session.settings().shots.clone(), saved: path(&values.folder), films: path(&values.record_folder) }
    });
    #[cfg(feature = "desktop-tests")]
    let choice = choice.map(crate::shots::stand_in::choice);
    if let Some(choice) = choice {
        order(Order::Follow(choice));
    }
}

/// The same a moment later, from where the settings are in use.
pub(super) fn follow_soon() {
    if SEARCH.with(|s| s.borrow().is_some()) {
        FOLLOWS.set(true);
        post_to(handles().hwnd.0 as isize, WM_SHOTS);
    }
}

fn now() -> Option<ShotsNow> {
    let choice = with(|a| a.session.settings().shots.clone())?;
    // The numbers may be those of a moment ago; the choice is the one in effect.
    SEARCH.with(|s| s.borrow().as_ref()?.now.clone()).map(|n| ShotsNow { choice, ..n })
}

/// An edit of the page over the choice in effect, which another program may have changed in the settings file.
fn apply(edit: settings::ShotsEdit) -> Result<(), &'static str> {
    drain_mailboxes();
    let not_saved = settings::general::text::NOT_SAVED.s();
    let mut next = with(|a| a.session.settings().clone()).ok_or(not_saved)?;
    // It may have been switched off in the settings file meanwhile.
    if !edit.fits(&next.shots) {
        return Err(not_saved);
    }
    let Some(shots) = settings::shots::edited(&next.shots, &edit) else { return Ok(()) };
    next.shots = shots;
    if ft_prefs_core::fields::boundary(&next).is_err() {
        log("settings: the choice for the search of screenshots could not be saved");
        return Err(not_saved);
    }
    apply_settings(next);
    Ok(())
}

pub(super) fn made(m: Made) {
    let Made { class, at, program, length_ms, out } = m;
    let own = Own { class, at, program, length_ms, file: None };
    order(match out {
        Out::Saved(path) => Order::Saved(own, path),
        Out::Copied { seq } => Order::Copied(seq, own),
    });
}

/// The clipboard history is there.
pub(super) fn history(engine: std::sync::Arc<Engine>) {
    order(Order::History(Box::new(History::new(engine))));
}

pub(super) fn history_changed() {
    order(Order::HistoryChanged);
}

pub(super) fn find(id: u64, text: String, all: bool) {
    order(Order::Find { id, text, all });
}

pub(super) fn gone(place: Place) {
    order(Order::Gone(place));
}

/// The input window opened, or was hidden.
pub(super) fn shown(shown: bool) {
    SEARCH.with(|s| {
        if let Some(s) = s.borrow_mut().as_mut().filter(|s| s.thumbs.shown != shown) {
            s.thumbs.show(shown);
            s.shots.order(Order::Shown(shown));
        }
    });
}

/// The thumbnail at a size in pixels, where it is ready. When it is not, it is made, and the window is drawn again then.
pub(super) fn thumb(place: &Place, width: u32, height: u32) -> Option<Picture> {
    SEARCH.with(|s| {
        let mut s = s.borrow_mut();
        let s = s.as_mut()?;
        s.thumbs.get(place, (width, height)).unwrap_or_else(|new| {
            if new {
                s.shots.order(Order::Thumb { place: place.clone(), width, height });
            }
            None
        })
    })
}

/// What comes of an order that has an answer. For another thread, which waits for it.
pub(super) struct Awaited<T>(Receiver<T>);

impl<T> Awaited<T> {
    /// `None` when there is none, or it comes too late.
    pub fn get(self, until: Instant) -> Option<T> {
        self.0.recv_timeout(until.saturating_duration_since(Instant::now())).ok()
    }
}

/// All pixels of this picture file.
pub(super) fn whole(path: &[u16]) -> Awaited<Whole> {
    let (to, answer) = std::sync::mpsc::channel();
    order(Order::Whole(path.to_vec(), to));
    Awaited(answer)
}

/// Where this picture is, and the record of it if FinalTools made it.
pub(super) fn origin(place: Place) -> Awaited<(Source, Option<Own>)> {
    let (to, answer) = std::sync::mpsc::channel();
    order(Order::Origin(place, to));
    Awaited(answer)
}

/// It has something to say, or the settings are to be followed.
pub(super) fn on_news() {
    if FOLLOWS.take() {
        follow();
    }
    let mut redraw = false;
    while let Some(n) = SEARCH.with(|s| s.borrow().as_ref()?.news.try_recv().ok()) {
        match n {
            News::On(on) => dispatch(Event::ShotsOn(on)),
            News::Found { id, found } => dispatch(Event::ShotsFound { id, found }),
            News::Changed => dispatch(Event::ShotsChanged),
            News::Unmade { place, width, height } => drop(SEARCH.with(|s| s.borrow_mut().as_mut().map(|s| s.thumbs.unasked(&place, (width, height))))),
            News::Other(place) => redraw |= SEARCH.with(|s| s.borrow_mut().as_mut().is_some_and(|s| s.thumbs.forget(&place))),
            News::Now(now) => {
                SEARCH.with(|s| s.borrow_mut().as_mut().map(|s| s.now = Some(now)));
                settings::shots_changed();
            }
            News::Thumb { place, width, height, picture } => {
                redraw |= SEARCH.with(|s| s.borrow_mut().as_mut().is_some_and(|s| s.thumbs.put(place, (width, height), picture)));
            }
        }
    }
    if redraw {
        gui::refresh();
    }
}

/// What is unwritten is written.
pub(super) fn end() {
    order(Order::End);
}

/// Waits for that.
pub(super) fn finish() {
    drop(SEARCH.with(|s| s.borrow_mut().take()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thumbnails_are_asked_for_once_and_kept_while_the_window_shows() {
        let picture = |side: u32| Picture::from_straight_bgra(side, side, &vec![0; (side * side * 4) as usize]);
        let mut t = Thumbs::default();
        assert!(matches!(t.get(&Place::Clip(1), (64, 64)), Err(false)), "hidden: nothing is made");
        t.show(true);
        assert!(matches!(t.get(&Place::Clip(1), (64, 64)), Err(true)));
        assert!(matches!(t.get(&Place::Clip(1), (64, 64)), Err(false)));
        assert!(t.put(Place::Clip(1), (64, 64), picture(64)));
        assert!(matches!(t.get(&Place::Clip(1), (64, 64)), Ok(Some(_))));
        // One that cannot be made is not asked for again; another size is.
        t.put(Place::Clip(2), (64, 64), None);
        assert!(matches!(t.get(&Place::Clip(2), (64, 64)), Ok(None)));
        assert!(matches!(t.get(&Place::Clip(2), (96, 96)), Err(true)));
        // 1 MB each: the first one was used last, so the next one goes.
        for n in 10..17 {
            t.put(Place::Clip(n), (512, 512), picture(512));
        }
        assert!(t.get(&Place::Clip(1), (64, 64)).is_ok());
        for n in 17..19 {
            t.put(Place::Clip(n), (512, 512), picture(512));
        }
        assert!(t.ready.iter().any(|r| r.0 == Place::Clip(1)) && !t.ready.iter().any(|r| r.0 == Place::Clip(10)));
        // A file that was written anew.
        t.put(Place::Clip(3), (64, 64), None);
        assert!(t.forget(&Place::Clip(3)) && !t.forget(&Place::Clip(3)));
        assert!(matches!(t.get(&Place::Clip(3), (64, 64)), Err(true)));
        assert!(!t.forget(&Place::Clip(3)) && matches!(t.get(&Place::Clip(3), (64, 64)), Err(false)), "still being made");
        t.unasked(&Place::Clip(3), (96, 96));
        assert!(matches!(t.get(&Place::Clip(3), (64, 64)), Err(false)), "that was another size");
        t.unasked(&Place::Clip(3), (64, 64));
        assert!(matches!(t.get(&Place::Clip(3), (64, 64)), Err(true)));
        assert!(t.put(Place::Clip(3), (64, 64), picture(64)) && matches!(t.get(&Place::Clip(3), (64, 64)), Ok(Some(_))));
        t.show(false);
        assert!(t.ready.is_empty() && !t.put(Place::Clip(1), (64, 64), picture(64)));
    }
}
