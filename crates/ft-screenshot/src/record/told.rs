//! 完成提示, and what comes after it: a GIF from the film, or the same region
//! once more. It takes no focus, and while another action runs it is hidden.
use super::{
    controls::{After, Button, Face, GifPanel, Panel},
    files,
    gif::{self, Film, Job, Made},
    job::now,
    monitor,
    mouse::{self, On},
    Act, Start, Strip,
};
use crate::{capture, overlay::snapshot, pin_window::monitor_work_at_cursor, report};
use ft_shot_core::{
    notice::Notice,
    record::{both_text, left_text, made_text, Choices, Ended, Format, Unmade, SECOND},
    region::{DesktopRect, Layout, Monitor},
    wire::{FromHelper, State},
};
use std::{
    path::PathBuf,
    sync::mpsc::{channel, Receiver},
};

/// How long the end is told.
const TOLD: u64 = 10 * SECOND;

/// A film that is there, and what to say of it once the bar is gone.
pub struct Saved {
    pub(super) monitor: Monitor,
    pub(super) region: DesktopRect,
    pub(super) film: Film,
    pub(super) ended: Ended,
    pub(super) choices: Choices,
    /// The screens when it ended, and all it takes to record this again.
    pub(super) again: (Layout, Start),
}

impl Saved {
    /// If a GIF is wanted, that is made first. `report` is for the host.
    pub fn tell(self, report: fn(FromHelper)) -> Result<Told, Notice> {
        let file = self.film.file.clone();
        let mut told = Told {
            strip: None,
            monitor: self.monitor,
            region: self.region,
            what: What::said(&file, self.ended.text(&files::leaf(&file))),
            film: Some(self.film),
            again: Some(self.again),
            choices: self.choices,
            panel: false,
            until: 0,
            report,
        };
        if self.choices.format == Format::Gif {
            // The film is there, and is told of all the same.
            if let Err(n) = told.make(self.ended, true) {
                report(FromHelper::Notice(n));
            }
        }
        told.look_at_screens();
        match told.show() {
            // It is made all the same, and the end is told if it can be.
            Err(n) if told.making() => report(FromHelper::Notice(n)),
            shown => shown?,
        }
        Ok(told)
    }
}

enum What {
    Said {
        file: PathBuf,
        text: String,
        gif: bool,
    },
    Making {
        job: Job,
        /// How the recording ended, if it is not told yet.
        ended: Ended,
        instead: bool,
    },
}

impl What {
    fn said(film: &std::path::Path, text: String) -> Self {
        Self::Said {
            file: film.to_owned(),
            text,
            gif: false,
        }
    }
}

/// What is to become of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    Stay,
    Over,
    /// The same region again, as [`Told::again`] has it.
    Again,
}

pub struct Told {
    /// None while it is hidden.
    strip: Option<Strip>,
    monitor: Monitor,
    region: DesktopRect,
    what: What,
    /// There is none any more once only a GIF is left, and none to make one from
    /// after a crash.
    film: Option<Film>,
    pub(super) again: Option<(Layout, Start)>,
    choices: Choices,
    /// The GIF panel is open.
    panel: bool,
    until: u64,
    report: fn(FromHelper),
}

impl Told {
    /// About what is left of recordings that did not end. What is chosen stays so.
    pub(super) fn left(films: &[PathBuf], choices: Choices) -> Option<Self> {
        let last = films.last()?;
        let work = monitor_work_at_cursor().ok()?;
        let on = monitor(&snapshot().ok()?, work)?;
        let text = left_text(&files::leaf(last), films.len());
        let mut told = Self {
            strip: None,
            // In the middle at the bottom, above the taskbar.
            monitor: Monitor { rect: work, ..on },
            region: work,
            what: What::said(last, text),
            film: None,
            again: None,
            choices,
            panel: false,
            until: 0,
            report,
        };
        told.show().ok()?;
        Some(told)
    }

    /// What comes of a GIF is not told yet.
    pub(super) fn making(&self) -> bool {
        matches!(self.what, What::Making { .. })
    }

    /// A GIF is being made, so nothing can be recorded. It can be over while this
    /// is hidden.
    pub fn at_work(&self) -> bool {
        matches!(&self.what, What::Making { job, .. } if job.done().is_none())
    }

    /// The program stays for it. It is over by itself if not.
    fn busy(&self) -> bool {
        self.making() || self.panel || self.strip.is_none()
    }

    pub fn merge_state(&self, mut state: State) -> State {
        state.gif |= self.busy();
        state
    }

    #[cfg(test)]
    pub(super) fn choices(&self) -> Choices {
        self.choices
    }

    #[cfg(test)]
    pub(super) fn strip(&self) -> &Strip {
        self.strip.as_ref().expect("it is hidden")
    }

    /// Before the screen is for another action (SC-EDGE-1120). False if it is
    /// gone for good.
    pub fn hide(&mut self) -> bool {
        // What came of a GIF and was not seen yet waits as well.
        let stays = self.making() || self.strip.is_none();
        self.strip = None;
        stays
    }

    pub fn again(self) -> Option<Start> {
        self.again.map(|(_, start)| start)
    }

    /// 重新錄製 goes for good with the first change of the screens (SC-REQ-1144).
    /// The lock screen can have others. It counts while this is hidden or waits
    /// to be seen as well, and then nobody polls it.
    pub fn look_at_screens(&mut self) {
        if let Some((layout, _)) = &self.again {
            if capture::input_desktop() && snapshot().is_ok_and(|now| now != *layout) {
                self.again = None;
            }
        }
    }

    /// The screens can have changed since the last look, so they have to be the
    /// same right now.
    fn record_again(&mut self) -> Next {
        let now = capture::input_desktop().then(snapshot).and_then(Result::ok);
        self.again = self
            .again
            .take()
            .filter(|(then, _)| now.as_ref() == Some(then));
        match self.again {
            Some(_) => Next::Again,
            None => Next::Stay,
        }
    }

    /// Of the film. It is there.
    fn make(&mut self, ended: Ended, instead: bool) -> Result<(), Notice> {
        let Some(film) = self.film.clone() else {
            return Ok(());
        };
        let job = Job::start(gif::Plan {
            film,
            choices: self.choices,
            instead,
            tell: Box::new(self.report),
        });
        self.what = What::Making {
            job: job.map_err(|_| Notice::OutOfMemory)?,
            ended,
            instead,
        };
        self.panel = false;
        Ok(())
    }

    /// What came of the GIF. False if there is nothing left to tell of.
    fn finish(&mut self) -> bool {
        let What::Making {
            job,
            ended,
            instead,
        } = &self.what
        else {
            return true;
        };
        let Some(done) = job.done() else {
            return true;
        };
        self.until = now() + TOLD;
        let (ended, instead) = (*ended, *instead);
        match (done, &self.film) {
            (Ok(made), film) => {
                let Made {
                    file,
                    bytes,
                    film_stays,
                } = made;
                let mut text = made_text(ended, &files::leaf(&file), bytes);
                if let Some(film) = film.as_ref().filter(|_| film_stays) {
                    text = both_text(&text, &files::leaf(&film.file));
                }
                let gif = true;
                self.what = What::Said { file, text, gif };
                if instead && !film_stays {
                    self.film = None;
                }
            }
            (Err(Unmade::Gone), _) | (_, None) => {
                (self.report)(FromHelper::Notice(Notice::GifNoFilm));
                return false;
            }
            (Err(why), Some(film)) => {
                let text = why.text(ended, &files::leaf(&film.file));
                self.what = What::said(&film.file, text);
            }
        }
        true
    }

    fn face(&self) -> Face {
        match &self.what {
            What::Making { job, .. } => {
                let (percent, bytes) = job.view();
                Face::making(percent, bytes)
            }
            What::Said { text, gif, .. } => {
                let after = After {
                    gif: *gif,
                    film: self.film.is_some(),
                    again: self.again.is_some(),
                };
                let mut face = Face::told(text.clone(), after);
                let film = self.film.as_ref().filter(|_| self.panel);
                face.panel = film.map(|film| {
                    Panel::Gif(GifPanel {
                        choices: self.choices,
                        film: film.size,
                        make: true,
                    })
                });
                face
            }
        }
    }

    fn show(&mut self) -> Result<(), Notice> {
        let face = self.face();
        if self.strip.is_none() {
            let mut strip = Strip::new(self.monitor, self.region)?;
            // Nothing is recorded, so it can be anywhere (SC-REQ-1111).
            strip.free = true;
            self.strip = Some(strip);
            self.until = now() + TOLD;
        }
        let strip = self.strip.as_mut().ok_or(Notice::OutOfMemory)?;
        strip.show(face, [0; 2])
    }

    fn click(&mut self, button: Button) -> Next {
        match (&self.what, button) {
            (What::Making { job, .. }, Button::Cancel) => job.cancel(),
            (What::Making { .. }, _) => (),
            (What::Said { file, .. }, Button::Play) => {
                files::play(file);
                return Next::Over;
            }
            (What::Said { file, .. }, Button::Folder) => {
                files::show_in_folder(file);
                return Next::Over;
            }
            (_, Button::Close) => return Next::Over,
            (_, Button::Again) => return self.record_again(),
            (_, Button::Gif) => {
                self.panel = !self.panel;
                self.until = now() + TOLD;
            }
            (_, Button::GifSize(size)) => self.choices.size = size,
            (_, Button::GifRate(rate)) => self.choices.rate = rate,
            (_, Button::Make) => {
                if let Err(n) = self.make(Ended::Finished, false) {
                    (self.report)(FromHelper::Notice(n));
                }
            }
            _ => (),
        }
        Next::Stay
    }

    /// `choices` is what is chosen by now, also while this was hidden. It changes
    /// only with a press in the panel.
    pub fn poll(&mut self, choices: &mut Choices) -> Next {
        self.choices = *choices;
        let next = self.go_on();
        *choices = self.choices;
        next
    }

    fn go_on(&mut self) -> Next {
        for (on, heard) in mouse::take() {
            let Some(strip) = self.strip.as_mut().filter(|_| on == On::Bar) else {
                continue;
            };
            for act in strip.hear(heard) {
                if let Act::Click(button) = act {
                    let next = self.click(button);
                    if next != Next::Stay {
                        return next;
                    }
                }
            }
        }
        if !self.finish() {
            return Next::Over;
        }
        // It stays as it was if it can not be drawn.
        let _ = self.show();
        if self.strip.is_none() && !self.making() {
            return Next::Over;
        }
        // Not while it is being used.
        let used = |strip: &Strip| strip.pressed.is_some() || strip.held.is_some();
        match self.busy() || self.strip.as_ref().is_some_and(used) || now() <= self.until {
            true => Next::Stay,
            false => Next::Over,
        }
    }
}

/// Looks for what a crash or a shutdown has left, once for each helper
/// (SC-EDGE-1109). The disk can be slow, so not on the thread of the windows.
#[derive(Default)]
pub struct Leftovers {
    asked: bool,
    found: Option<Receiver<Vec<PathBuf>>>,
}

impl Leftovers {
    /// With the settings of the first action, for only they name the folder.
    pub fn look(&mut self, folder: &str) {
        if std::mem::replace(&mut self.asked, true) {
            return;
        }
        let (to, found) = channel();
        let folder = folder.to_owned();
        std::thread::spawn(move || {
            let mut films = files::left(&folder);
            films.sort();
            let _ = to.send(films);
        });
        self.found = Some(found);
    }

    /// Only while nothing else is on the screen.
    pub fn poll(&mut self, choices: Choices) -> Option<Told> {
        let films = self.found.as_ref()?.try_recv().ok()?;
        self.found = None;
        Told::left(&films, choices)
    }
}
