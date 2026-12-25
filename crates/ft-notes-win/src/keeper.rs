//! The thread that reads and writes the notes' files, one thing after the other, in the order it was asked. The order is
//! what keeps a picture: one that is added after an older sweep was asked for is written after that sweep.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;
use std::time::Duration;

use ft_notes_core::note::Picture;
use ft_notes_core::notes::{Job, Task};
use ft_win_common::util::{guarded, log};

use crate::files::{Files, Loaded, Unusable};

/// What the thread reports, in order.
pub enum Told {
    /// The first report: what the files hold, for `Notes::load`.
    Loaded(Loaded),
    /// The answer to a job, for `Notes::done`.
    Done(Task, bool),
    /// The answer to [`Keeper::add_picture`], with the number it was given: whether there is a copy now.
    Picture(u64, bool),
    /// The answer to [`Keeper::size`].
    Size(u64),
}

enum Ask {
    Job(Job),
    Picture(u64, Picture, Vec<u8>),
    Size,
    Wait(Sender<()>),
}

/// The handle of the thread. Dropping it waits until everything asked is done.
pub struct Keeper {
    ask: Option<Sender<Ask>>,
    thread: Option<JoinHandle<()>>,
}

impl Keeper {
    /// Starts reading the notes in `dir`. `tell` runs on the thread, and must not wait for the caller of
    /// [`Keeper::wait`].
    pub fn start(dir: PathBuf, tell: impl Fn(Told) + Send + 'static) -> std::io::Result<Keeper> {
        let (ask, asked) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("notes".into())
            .spawn(move || run(&dir, || Files::open(&dir), &asked, tell))?;
        Ok(Keeper {
            ask: Some(ask),
            thread: Some(thread),
        })
    }

    pub fn run(&self, job: Job) {
        let task = job.task();
        self.send(Ask::Job(job), task);
    }

    /// Keeps a copy of a picture that [`crate::picture::check`] accepted (REQ-1118).
    pub fn add_picture(&self, number: u64, picture: Picture, bytes: Vec<u8>) {
        self.send(Ask::Picture(number, picture, bytes), "picture");
    }

    /// Asks for the space the files take (REQ-1138).
    pub fn size(&self) {
        self.send(Ask::Size, "size");
    }

    /// Waits until everything asked so far is done and told, but no longer than `within`. False when it is not done.
    pub fn wait(&self, within: Duration) -> bool {
        let (done, wait) = mpsc::channel();
        self.send(Ask::Wait(done), "wait");
        wait.recv_timeout(within).is_ok()
    }

    fn send(&self, ask: Ask, what: impl std::fmt::Debug) {
        let sent = self.ask.as_ref().is_some_and(|to| to.send(ask).is_ok());
        if !sent {
            log(&format!("notes: the thread has ended, not done: {what:?}"));
        }
    }
}

impl Drop for Keeper {
    fn drop(&mut self) {
        drop(self.ask.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn run(
    dir: &Path,
    open: impl FnOnce() -> (Files, Loaded),
    asked: &Receiver<Ask>,
    tell: impl Fn(Told),
) {
    let Some((mut files, loaded)) = guarded("notes: reading", open) else {
        // Without knowing which files must stay, none may be written: every job fails, and the user is told.
        tell(Told::Loaded(Loaded {
            unusable: vec![(dir.to_path_buf(), Unusable::NoAccess)],
            ..Loaded::default()
        }));
        return refuse(asked, tell);
    };
    log(&loaded_line(&loaded));
    tell(Told::Loaded(loaded));
    for ask in asked {
        match ask {
            Ask::Job(job) => {
                let task = job.task();
                let done = tried(&format!("{task:?}"), || files.run(&job));
                tell(Told::Done(task, done));
            }
            Ask::Picture(number, picture, bytes) => {
                let done = tried("picture", || files.add_picture(&picture, &bytes));
                tell(Told::Picture(number, done));
            }
            Ask::Size => tell(Told::Size(files.size())),
            Ask::Wait(done) => drop(done.send(())),
        }
    }
}

fn refuse(asked: &Receiver<Ask>, tell: impl Fn(Told)) {
    for ask in asked {
        match ask {
            Ask::Job(job) => tell(Told::Done(job.task(), false)),
            Ask::Picture(number, ..) => tell(Told::Picture(number, false)),
            Ask::Size => tell(Told::Size(0)),
            Ask::Wait(done) => drop(done.send(())),
        }
    }
}

fn tried(what: &str, act: impl FnOnce() -> std::io::Result<()>) -> bool {
    match guarded("notes: writing", act) {
        Some(Ok(())) => true,
        // The kind and the code: the text of an error can hold a path.
        Some(Err(e)) => {
            let (kind, code) = (e.kind(), e.raw_os_error());
            log(&format!("notes: {what} failed: {kind:?} {code:?}"));
            false
        }
        None => false,
    }
}

fn loaded_line(loaded: &Loaded) -> String {
    let count = |why| loaded.unusable.iter().filter(|(_, w)| *w == why).count();
    format!(
        "notes: {} read, {} damaged, {} of a newer version, {} without access",
        loaded.notes.len(),
        count(Unusable::Damaged),
        count(Unusable::Newer),
        count(Unusable::NoAccess),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_notes_core::note::NoteId;

    /// The window waits for the first report before it shows anything.
    #[test]
    fn a_failure_while_reading_is_told_and_nothing_is_written() {
        let (ask, asked) = mpsc::channel();
        let (tell, told) = mpsc::channel();
        ask.send(Ask::Job(Job::DeleteNote(NoteId([1; 16]))))
            .unwrap();
        drop(ask);
        let dir = Path::new("notes");
        run(dir, || panic!("reading"), &asked, |t| tell.send(t).unwrap());
        let Told::Loaded(loaded) = told.try_recv().unwrap() else {
            panic!("the first report");
        };
        assert!(loaded.folders.is_none() && loaded.notes.is_empty());
        assert_eq!(loaded.unusable, [(dir.to_path_buf(), Unusable::NoAccess)]);
        assert!(matches!(told.try_recv(), Ok(Told::Done(_, false))));
    }
}
