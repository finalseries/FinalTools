//! The pictures in the clipboard history, as they are needed here. Everything that is asked of the history is asked here.

use std::path::PathBuf;
use std::sync::Arc;

use ft_clip_core::model::{ItemId, Shot, ShotClass, Time as At};
use ft_clip_win::engine::{Engine, ImageItem, RowSummary};
use ft_shots_core::record::Own;
use ft_shots_core::{Class, Time};
use ft_ui::picture::Picture;

/// A picture in the history.
pub struct Image {
    pub id: u64,
    /// When it was copied first; for one from before that was kept, when it was last used.
    pub at: Time,
    pub size: (u32, u32),
    /// The program that was in use.
    pub program: Option<Arc<str>>,
    /// The file name of the program that put it on the clipboard.
    pub writer: Option<String>,
    pub web: bool,
    /// What the screenshot extension said of it (REQ-1505).
    pub own: Option<Own>,
}

pub trait Clips: Send {
    /// All there are. `None` when they are those of the last answer, unless `again`.
    fn images(&mut self, again: bool) -> Option<Vec<Image>>;
    /// The extension copied a picture, and this was the sequence number of the clipboard right after. The record is for
    /// the item that becomes of it, if any does.
    fn note(&self, seq: u32, own: Own);
    /// Where its pixels are kept, for the reader.
    fn pixels(&self, id: u64) -> PathBuf;
    /// The one the history shows.
    fn thumbnail(&self, id: u64) -> Option<Picture>;
}

/// The clipboard history of this program.
pub struct History {
    engine: Arc<Engine>,
    known: Option<u64>,
}

impl History {
    pub fn new(engine: Arc<Engine>) -> History {
        History { engine, known: None }
    }
}

fn image(i: ImageItem) -> Image {
    let class = |c| if c == ShotClass::LongShot { Class::LongShot } else { Class::Shot };
    let first = i.first();
    Image {
        id: i.id.0,
        at: first.map_or(i.last_used, |f| f.at).0,
        size: (i.width, i.height),
        program: i.source.clone(),
        writer: first.and_then(|f| f.writer.clone()),
        web: first.is_some_and(|f| f.web),
        own: i.shot().map(|s| Own { class: class(s.class), at: s.at.0, program: s.program.clone(), length_ms: None, file: None }),
    }
}

impl Clips for History {
    fn images(&mut self, again: bool) -> Option<Vec<Image>> {
        let images = self.engine.images(self.known.filter(|_| !again))?;
        self.known = Some(images.revision);
        Some(images.items.into_iter().map(image).collect())
    }

    fn note(&self, seq: u32, own: Own) {
        let class = match own.class {
            Class::Shot => ShotClass::Shot,
            Class::LongShot => ShotClass::LongShot,
            // Not a screenshot: nothing to say of it.
            Class::Film | Class::Picture => return,
        };
        self.engine.note_shot(seq, Shot { class, at: At(own.at), program: own.program });
    }

    fn pixels(&self, id: u64) -> PathBuf {
        self.engine.image_files(ItemId(id)).pixels
    }

    fn thumbnail(&self, id: u64) -> Option<Picture> {
        match self.engine.summaries(vec![ItemId(id)]).pop()? {
            RowSummary::Image(i) => Picture::from_straight_bgra(i.width(), i.height(), i.pixels()),
            _ => None,
        }
    }
}
