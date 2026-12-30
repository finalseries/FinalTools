//! All that can be found, and one search in it (REQ-1511 to REQ-1518).

use crate::class::Facts;
use crate::query::{Asked, Query};
use crate::texts::Texts;
use crate::{Class, Place, TextKey, Time};
use std::fmt;

/// How many of each part show at first, after 显示更多, and without a category word.
pub const FEW: usize = 8;
pub const MOST: usize = 200;
pub const FEW_BY_TEXT: usize = 3;

/// One result, with all its row needs but the thumbnail.
#[derive(Clone, PartialEq, Eq)]
pub struct Hit {
    pub place: Place,
    pub class: Class,
    /// The name of the file; empty for an item of the clipboard history, whose name is its class and size.
    pub name: String,
    /// Character indices of the name to mark.
    pub name_marks: Vec<u32>,
    pub at: Time,
    pub program: Option<String>,
    pub length_ms: Option<u32>,
    pub size: Option<(u32, u32)>,
    /// The place in the picture's text where it was found, for the second line.
    pub snippet: Option<Snippet>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Snippet {
    /// One line.
    pub text: String,
    /// Character indices to mark.
    pub marks: Vec<u32>,
}

impl fmt::Debug for Hit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Hit({:?}, {:?})", self.place, self.class)
    }
}

/// The answer to one search.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub asked: Asked,
    /// Of the category that was typed. Without a category word, all there is.
    pub main: Vec<Hit>,
    pub main_total: u64,
    /// 其他图片
    pub others: Vec<Hit>,
    pub others_total: u64,
    /// Words were typed that the text of pictures could answer, and it is not being read (REQ-1518). Whether the person
    /// said 不用了 is for the session to know.
    pub needs_reading: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub shots: u64,
    pub films: u64,
    pub pictures: u64,
}

/// Everything in the places of REQ-1503, films that are no recordings left out.
#[derive(Default)]
pub struct Index {}

impl Index {
    /// Adds it, or takes the place of what was known of it.
    pub fn put(&mut self, _facts: Facts) {
        unimplemented!("ft-shots-core: index")
    }

    pub fn remove(&mut self, _place: &Place) {
        unimplemented!("ft-shots-core: index")
    }

    pub fn counts(&self) -> Counts {
        unimplemented!("ft-shots-core: index")
    }

    /// The pictures whose text can be read, the newest first: no films, and nothing that is only in the cloud. Of a pair
    /// (REQ-1511) only the file.
    pub fn readable(&self) -> Vec<(TextKey, Place)> {
        unimplemented!("ft-shots-core: index")
    }

    /// `texts` while 识别图里的文字 is on.
    pub fn find(&self, _query: &Query, _texts: Option<&mut Texts>, _all: bool) -> Found {
        unimplemented!("ft-shots-core: index")
    }
}
