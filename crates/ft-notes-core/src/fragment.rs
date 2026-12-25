//! A part of a note that was copied, or a text from elsewhere, on its way into a note (REQ-1113).

use crate::note::{Mark, Picture, Style};

#[derive(Clone)]
pub(crate) enum Piece {
    Words {
        /// `None` takes the style of where it lands: text from elsewhere, or a part of one line.
        mark: Option<Mark>,
        text: String,
    },
    Picture(Picture),
}

/// Lines to put into a note. Inside the program it keeps styles and pictures; other programs get [`Fragment::text`].
#[derive(Clone, Default)]
pub struct Fragment {
    pub(crate) pieces: Vec<Piece>,
}

impl Fragment {
    /// The text as it is, a line for each line of it. `\r\n`, `\n` and `\r` each end a line.
    pub fn from_text(text: &str) -> Fragment {
        if text.is_empty() {
            return Fragment::default();
        }
        let text = text.replace("\r\n", "\n");
        let piece = |line: &str| Piece::Words {
            mark: None,
            text: line.to_owned(),
        };
        Fragment {
            pieces: text.split(['\n', '\r']).map(piece).collect(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.pieces.is_empty()
    }

    pub fn pictures(&self) -> impl Iterator<Item = &Picture> {
        self.pieces.iter().filter_map(|p| match p {
            Piece::Picture(picture) => Some(picture),
            Piece::Words { .. } => None,
        })
    }

    /// The picture, when it is one and nothing else.
    pub fn only_picture(&self) -> Option<Picture> {
        match self.pieces[..] {
            [Piece::Picture(picture)] => Some(picture),
            _ => None,
        }
    }

    /// Leaves out the pictures that are not `there`. False when there were any.
    pub fn keep_pictures(&mut self, there: impl Fn(&Picture) -> bool) -> bool {
        let before = self.pieces.len();
        self.pieces.retain(|p| match p {
            Piece::Picture(picture) => there(picture),
            Piece::Words { .. } => true,
        });
        self.pieces.len() == before
    }

    /// Plain text for other programs, lines ended by `\n`. Items and to-dos carry their marks; pictures are left out.
    pub fn text(&self) -> String {
        let lines = self.pieces.iter().filter_map(|p| match p {
            Piece::Words { mark, text } => Some(format!("{}{text}", mark.map_or("", list_mark))),
            Piece::Picture(_) => None,
        });
        lines.collect::<Vec<_>>().join("\n")
    }

    /// Bytes of text, counted as [`crate::note::TEXT_LIMIT`] counts them.
    pub fn size(&self) -> usize {
        let text = self.pieces.iter().map(|p| match p {
            Piece::Words { text, .. } => text.len(),
            Piece::Picture(_) => 0,
        });
        text.sum::<usize>() + self.pieces.len().saturating_sub(1)
    }
}

/// The mark of a list line in plain text and in Markdown (REQ-1113, REQ-1137).
pub(crate) fn list_mark(mark: Mark) -> &'static str {
    match mark {
        Mark {
            style: Style::Item, ..
        } => "- ",
        Mark {
            style: Style::Todo,
            done: false,
        } => "- [ ] ",
        Mark {
            style: Style::Todo,
            done: true,
        } => "- [x] ",
        Mark {
            style: Style::Body | Style::Heading,
            ..
        } => "",
    }
}
