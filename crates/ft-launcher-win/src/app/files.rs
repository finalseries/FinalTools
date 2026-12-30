//! The files among the results (14-files): what the session asks goes to the program that finds them ([`crate::files`]),
//! and what that says comes back here.

use super::*;
use crate::files::{Files, Health, News};
use ft_files_core::wire::Computer;
use ft_launcher_core::files::FilePath;
use ft_launcher_core::settings::FileSearch;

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
            let search = Search { files, news, told: None, health: Health::Off, computer: None, looking: None };
            SEARCH.with(|s| *s.borrow_mut() = Some(search));
            if crate::files::is_there() {
                settings::install_files(settings::FilesHooks { current, apply, rebuild, look });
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
        s.files.choose(wanted.clone());
        s.told = Some(now);
        true
    });
    if changed {
        dispatch(Event::FilesOn(wanted.is_some()));
        // What shows may be out of what is searched now. The answer waits for the new choice.
        dispatch(Event::FilesChanged);
        settings::files_changed();
    }
}

/// What the 搜索文件 page shows.
fn current() -> Option<settings::FilesNow> {
    let choice = with(|a| a.session.settings().files.clone())?;
    SEARCH.with(|s| s.borrow().as_ref().map(|s| settings::FilesNow { choice, health: s.health.clone(), computer: s.computer.clone() }))
}

/// An edit of the page over the choice in effect, which another program may have changed in the settings file.
fn apply(edit: settings::FilesEdit) -> Result<(), &'static str> {
    let not_saved = settings::files::text::NOT_SAVED.s();
    drain_mailboxes();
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
