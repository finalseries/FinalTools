//! The files among the results (14-files): what the session asks goes to the program that finds them ([`crate::files`]),
//! and what that says comes back here.

use super::*;
use crate::files::{Files, News};
use ft_launcher_core::files::FilePath;
use ft_launcher_core::settings::FileSearch;

pub(super) const WM_FILES: u32 = WM_APP + 0x40;

struct Search {
    files: Files,
    news: Receiver<News>,
    /// What it was told to search last, if anything yet.
    told: Option<FileSearch>,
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
            SEARCH.with(|s| *s.borrow_mut() = Some(Search { files, news, told: None }));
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
        s.files.choose(wanted.clone());
        s.told = Some(now);
        true
    });
    if changed {
        dispatch(Event::FilesOn(wanted.is_some()));
        // What shows may be out of what is searched now. The answer waits for the new choice.
        dispatch(Event::FilesChanged);
    }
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
            // For the settings, which do not show it yet.
            News::Health(_) => {}
        }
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
