//! The files among the results (14-files): what the session asks goes to the program that finds them ([`crate::files`]),
//! and what that says comes back here.

use super::*;
use crate::files::{Files, Health, News};
use ft_files_core::wire::Computer;
use ft_launcher_core::files::FilePath;
use ft_launcher_core::settings::{FileRange, FileSearch};
use ft_ui::footer::{Renewal, TELLS};
use ft_ui::input_window::{Question, Scene, QUESTION_LINES};
use std::time::{SystemTime, UNIX_EPOCH};
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};

/// When a file changed last, for the end of its line (14's REQ-1451): the time today, the day in this year, and the date
/// before that. `at` is in seconds since 1601.
pub(super) fn changed_text(at: u64) -> Option<String> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs() + TO_1970;
    Some(short_date(&local_time(at)?, &local_time(now)?))
}

fn short_date(then: &SYSTEMTIME, now: &SYSTEMTIME) -> String {
    let (year, month, day) = (then.wYear, then.wMonth, then.wDay);
    if (year, month, day) == (now.wYear, now.wMonth, now.wDay) {
        return format!("{:02}:{:02}", then.wHour, then.wMinute);
    }
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let name = MONTHS[usize::from(month.clamp(1, 12) - 1)];
    if year == now.wYear {
        trf!(zh: ("{month}月{day}日"), en: ("{name} {day}"))
    } else {
        trf!(zh: ("{year}/{month}/{day}"), en: ("{name} {day}, {year}"))
    }
}

/// From 1601 to 1970, in seconds.
pub(super) const TO_1970: u64 = 11_644_473_600;

/// Seconds since 1601 as the clock on the wall had it.
pub(super) fn local_time(at: u64) -> Option<SYSTEMTIME> {
    let ticks = at.saturating_mul(10_000_000);
    let file = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let (mut world, mut here) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    // SAFETY: all of them are this function's.
    unsafe { FileTimeToSystemTime(&file, &mut world).and_then(|()| SystemTimeToTzSpecificLocalTime(None, &world, &mut here)) }.ok()?;
    Some(here)
}

pub(super) const WM_FILES: u32 = WM_APP + 0x40;

struct Search {
    files: Files,
    news: Receiver<News>,
    /// What it was told to search last, if anything yet.
    told: Option<FileSearch>,
    health: Health,
    /// What was found out of the computer last, and where the next answer comes from while one is awaited.
    computer: Option<Computer>,
    looking: Option<Receiver<Computer>>,
    /// What the person chose at the question, and when: the bar says so for a while.
    chosen: Option<(FileRange, Instant)>,
    /// The choice made there could not be saved.
    failed: Option<&'static str>,
}

thread_local! {
    static SEARCH: RefCell<Option<Search>> = const { RefCell::new(None) };
}

/// Starts it when something is to be searched. The index is in a folder of its own.
pub(super) fn start(hwnd: HWND, data_dir: &std::path::Path) {
    let (told, news) = std::sync::mpsc::channel();
    let hwnd = hwnd.0 as isize;
    let tell = move |n| {
        if told.send(n).is_ok() {
            post_to(hwnd, WM_FILES);
        }
    };
    match Files::new(data_dir.join("files"), crate::files::launch(), tell) {
        Ok(files) => {
            let search = Search { files, news, told: None, health: Health::Off, computer: None, looking: None, chosen: None, failed: None };
            SEARCH.with(|s| *s.borrow_mut() = Some(search));
            if crate::files::is_there() {
                settings::install_files(settings::FilesHooks { current, apply, rebuild, look, preview: preview::set, previewer: preview::take });
            }
            follow();
        }
        Err(_) => log("files: the thread could not be started"),
    }
}

/// Has the settings in effect followed (14's REQ-1405, REQ-1411 and REQ-1412).
pub(super) fn follow() {
    let Some(now) = with(|a| a.session.settings().files.clone()) else { return };
    let wanted = now.wanted();
    let changed = SEARCH.with(|s| {
        let mut s = s.borrow_mut();
        let Some(s) = s.as_mut().filter(|s| s.told.as_ref() != Some(&now)) else { return false };
        if s.told.as_ref().and_then(|t| t.wanted()) != wanted {
            // The numbers are those of the choice before.
            s.health = if wanted.is_some() { Health::Starting } else { Health::Off };
        }
        if now.range == FileRange::Unasked && s.told.as_ref().is_some_and(|t| t.range != FileRange::Unasked) {
            // The settings went back to how they are at first. What is recommended is found out anew, as at the start,
            // also when an answer from before is still on its way.
            (s.computer, s.looking) = (None, None);
        }
        // Both were about the choice before.
        (s.chosen, s.failed) = (None, None);
        s.files.choose(wanted.clone());
        s.told = Some(now);
        true
    });
    if changed {
        dispatch(Event::FilesOn(wanted.is_some()));
        // What shows may be out of what is searched now. The answer waits for the new choice.
        dispatch(Event::FilesChanged);
        settings::files_changed();
        if asks() && SEARCH.with(|s| s.borrow().as_ref().is_some_and(|s| s.computer.is_none())) {
            look();
        }
        question_changed();
    }
}

/// What the 搜索文件 page shows.
pub(super) fn current() -> Option<settings::FilesNow> {
    let (choice, preview) = with(|a| (a.session.settings().files.clone(), preview::on_the_page(a)))?;
    SEARCH.with(|s| s.borrow().as_ref().map(|s| settings::FilesNow { choice, health: s.health.clone(), computer: s.computer.clone(), preview }))
}

/// An edit of the page over the choice in effect, which another program may have changed in the settings file.
fn apply(edit: settings::FilesEdit) -> Result<(), &'static str> {
    drain_mailboxes();
    apply_now(edit)
}

/// The same, once what arrived before it was taken in.
fn apply_now(edit: settings::FilesEdit) -> Result<(), &'static str> {
    let not_saved = settings::files::text::NOT_SAVED.s();
    let mut next = with(|a| a.session.settings().clone()).ok_or(not_saved)?;
    // It may have been switched off in the settings file meanwhile.
    if !edit.fits(&next.files) {
        return Err(not_saved);
    }
    let computer = SEARCH.with(|s| s.borrow().as_ref()?.computer.clone()).unwrap_or_else(settings::files::unknown);
    let Some(files) = settings::files::edited(&next.files, &edit, computer.recommended()) else { return Ok(()) };
    next.files = files;
    if ft_prefs_core::fields::boundary(&next).is_err() {
        log("settings: the choice for the file search could not be saved");
        return Err(not_saved);
    }
    apply_settings(next);
    Ok(())
}

fn rebuild() {
    tell(Files::rebuild);
}

/// Has the computer looked at, on a thread of its own: a drive that sleeps takes seconds to answer.
fn look() {
    let hwnd = handles().hwnd.0 as isize;
    SEARCH.with(|s| {
        let mut s = s.borrow_mut();
        let Some(s) = s.as_mut().filter(|s| s.looking.is_none()) else { return };
        let (told, looking) = std::sync::mpsc::channel();
        let instead = told.clone();
        let looks = std::thread::Builder::new().name("files-look".into()).spawn(move || {
            let computer = crate::files::look().unwrap_or_else(|e| {
                log(&format!("files: the computer could not be looked at ({:?})", e.kind()));
                settings::files::unknown()
            });
            let _ = told.send(computer);
            post_to(hwnd, WM_FILES);
        });
        if looks.is_err() {
            let _ = instead.send(settings::files::unknown());
            post_to(hwnd, WM_FILES);
        }
        s.looking = Some(looking);
    });
}

fn tell(what: impl FnOnce(&Files)) {
    SEARCH.with(|s| s.borrow().as_ref().map(|s| what(&s.files)));
}

pub(super) fn find(id: u64, text: String, limit: usize) {
    tell(|f| f.find(id, text, limit));
}

pub(super) fn gone(path: FilePath) {
    tell(|f| f.gone(path));
}

/// It has something to say.
pub(super) fn on_news() {
    while let Some(n) = SEARCH.with(|s| s.borrow().as_ref()?.news.try_recv().ok()) {
        match n {
            News::Found { id, total, files } => dispatch(Event::FilesFound { id, total, files }),
            News::Changed => dispatch(Event::FilesChanged),
            News::Known(path) => dispatch(Event::FileGoneKnown(path)),
            News::Health(health, of) => {
                SEARCH.with(|s| {
                    let mut s = s.borrow_mut();
                    // Said before the choice that is in effect now was heard of, it is not of that one.
                    if let Some(s) = s.as_mut().filter(|s| s.told.as_ref().and_then(|t| t.wanted()) == of) {
                        s.health = health;
                    }
                });
                super::health::files_stand();
                settings::files_changed();
            }
        }
    }
    let looked = SEARCH.with(|s| {
        let mut s = s.borrow_mut();
        let s = s.as_mut()?;
        s.computer = Some(s.looking.as_ref()?.try_recv().ok()?);
        s.looking.take()
    });
    if looked.is_some() {
        settings::files_changed();
        question_changed();
    }
}

// ---- the question after an update or a silent installation (14's REQ-1409)

/// Nothing was chosen yet, and there is a program that could search.
fn asks() -> bool {
    crate::files::is_there() && with(|a| a.session.settings().files.range == FileRange::Unasked).unwrap_or(false)
}

/// What the recommended choice means here, while the question shows: over the bar of an empty input window, once the computer
/// was looked at. It is out of the way of everything that is typed, attached or opened.
fn asked_of<T>(a: &App, what: impl FnOnce(&Search, &Computer) -> T) -> Option<T> {
    let free = a.session.text().is_empty() && a.session.attachment().is_none() && a.session.confirm().is_none() && !a.plugins.is_open();
    let room = a.session.placement().is_some_and(|p| p.max_lines as usize > QUESTION_LINES);
    if !free || !room || a.session.settings().files.range != FileRange::Unasked {
        return None;
    }
    SEARCH.with(|s| {
        let s = s.borrow();
        let s = s.as_ref()?;
        let computer = s.computer.as_ref()?;
        // The program may have gone since the start.
        crate::files::is_there().then(|| what(s, computer))
    })
}

pub(super) fn question(a: &App) -> Option<Question> {
    asked_of(a, |s, computer| {
        use settings::files::text;
        Question {
            title: text::ASKS.s().into(),
            note: text::asks_note(computer),
            failed: s.failed.map(str::to_string),
            answers: ANSWERS.map(|k| k.0.s().to_string()).to_vec(),
        }
    })
}

/// How many result lines' room it takes.
pub(super) fn question_lines(a: &App) -> usize {
    asked_of(a, |_, _| QUESTION_LINES).unwrap_or(0)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Answer {
    Off,
    Other,
    On,
}

const ANSWERS: [(ft_common::lang::Text, Answer); 3] = {
    use settings::files::text;
    [(text::ASKS_OFF, Answer::Off), (text::ASKS_OTHER, Answer::Other), (text::ASKS_ON, Answer::On)]
};

/// One of its buttons was pressed.
pub(super) fn answered(which: usize) {
    // It may have been chosen elsewhere since that was drawn, and that may still be on its way.
    drain_mailboxes();
    if !with(|a| question_lines(a) > 0).unwrap_or(false) {
        return;
    }
    let edit = match ANSWERS.get(which).map(|a| a.1) {
        Some(Answer::On) => settings::FilesEdit::Recommended,
        Some(Answer::Off) => settings::FilesEdit::Range(FileRange::Off),
        Some(Answer::Other) => return open_settings_at(|h| settings::Entry::Notice { launcher: h }, Some(settings::PageId::Files)),
        None => return,
    };
    let made = apply_now(edit);
    let range = with(|a| a.session.settings().files.range).unwrap_or(FileRange::Unasked);
    SEARCH.with(|s| {
        if let Some(s) = s.borrow_mut().as_mut() {
            s.failed = made.err();
            s.chosen = (made.is_ok() && range != FileRange::Unasked).then(|| (range, Instant::now()));
        }
    });
    question_changed();
}

/// The window has its lines and its height with the question, or without it.
fn question_changed() {
    with(reserve_lines);
    plugin_resize();
}

/// What became of the answer, in the bar for a few seconds.
pub(super) fn draw(a: &App, scene: &mut Scene) {
    let Some((range, at)) = SEARCH.with(|s| s.borrow().as_ref()?.chosen) else { return };
    let at = at.elapsed().as_secs_f32();
    // It may have been changed elsewhere since.
    let holds = a.session.settings().files.range == range;
    if at < TELLS && holds && !a.plugins.is_open() && scene.footer.renewal.is_none() {
        let says = if range == FileRange::Off { settings::files::text::TURNED_OFF } else { settings::files::text::TURNED_ON };
        scene.footer.renewal = Some(Renewal::Done { says: says.s().into(), at });
    }
}

/// The program saves and ends (14's SAFE-1406).
pub(super) fn end() {
    tell(Files::end);
}

/// Waits for that.
pub(super) fn finish() {
    drop(SEARCH.with(|s| s.borrow_mut().take()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_date_is_as_short_as_it_can_be() {
        let at = |year, month, day, hour, minute| SYSTEMTIME {
            wYear: year,
            wMonth: month,
            wDay: day,
            wHour: hour,
            wMinute: minute,
            ..Default::default()
        };
        let now = at(2026, 12, 31, 9, 0);
        let texts = [at(2026, 12, 31, 8, 5), at(2026, 12, 30, 23, 59), at(2025, 12, 31, 8, 5)].map(|t| short_date(&t, &now));
        assert_eq!(texts, ["08:05", "12月30日", "2025/12/31"]);
    }

    #[test]
    fn a_time_before_the_first_or_after_the_last_is_no_panic() {
        assert_eq!(local_time(TO_1970 + 3 * 24 * 3600).map(|t| t.wYear), Some(1970));
        let _ = (changed_text(0), changed_text(ft_files_core::name::LAST_DATE), changed_text(u64::MAX));
    }
}
