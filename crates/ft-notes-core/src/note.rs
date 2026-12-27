//! What a note is made of: lines of words and pictures, and the facts kept beside them.

use std::fmt;
use std::path::PathBuf;

use serde::{de, Deserialize, Deserializer, Serialize, Serializer};

/// REQ-1115: the most text a note holds, in bytes of UTF-8 with one byte for each line break. The clipboard history
/// counts text the same way (REQ-238).
pub const TEXT_LIMIT: usize = 1_048_576;

fn hex_pair(byte: u8) -> [u8; 2] {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    [DIGITS[(byte >> 4) as usize], DIGITS[(byte & 15) as usize]]
}

/// Lower case only, so that one id has one file name.
fn from_hex<const N: usize>(text: &str) -> Option<[u8; N]> {
    let digit = |b: u8| match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        _ => None,
    };
    let text = text.as_bytes();
    if text.len() != N * 2 {
        return None;
    }
    let mut out = [0; N];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = digit(text[i * 2])? << 4 | digit(text[i * 2 + 1])?;
    }
    Some(out)
}

macro_rules! hex_type {
    ($(#[$doc:meta])* $name:ident, $len:literal) => {
        $(#[$doc])*
        #[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(pub [u8; $len]);

        impl $name {
            pub fn parse(text: &str) -> Option<$name> {
                from_hex(text).map($name)
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                let hex = self.0.map(hex_pair);
                f.write_str(str::from_utf8(hex.as_flattened()).expect("hex digits are ASCII"))
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}({self})", stringify!($name))
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                s.collect_str(self)
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<$name, D::Error> {
                let text = String::deserialize(d)?;
                $name::parse(&text).ok_or_else(|| de::Error::custom("not an id"))
            }
        }
    };
}

hex_type!(
    /// A note's id: 16 random bytes, and the name of its file.
    NoteId,
    16
);
hex_type!(
    /// A folder's id: 16 random bytes.
    FolderId,
    16
);
hex_type!(
    /// A line's id: 16 random bytes, never used for another line.
    LineId,
    16
);
hex_type!(
    /// The SHA-256 of a picture file's bytes: two equal pictures are one file.
    Digest,
    32
);

/// REQ-1108: what a line of words is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Style {
    Body,
    Heading,
    Item,
    Todo,
}

impl Style {
    /// The style of the line that follows when Enter is pressed at the end of one (REQ-1110).
    pub fn continued(self) -> Style {
        match self {
            Style::Item | Style::Todo => self,
            Style::Body | Style::Heading => Style::Body,
        }
    }
}

/// A line's style and its tick. Only a to-do is ever ticked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mark {
    pub style: Style,
    pub done: bool,
}

impl Mark {
    pub const BODY: Mark = Mark::new(Style::Body);

    pub const fn new(style: Style) -> Mark {
        Mark { style, done: false }
    }
}

/// REQ-1117.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Png,
    Jpeg,
    Webp,
    Gif,
    Bmp,
}

impl Format {
    pub fn extension(self) -> &'static str {
        match self {
            Format::Png => "png",
            Format::Jpeg => "jpg",
            Format::Webp => "webp",
            Format::Gif => "gif",
            Format::Bmp => "bmp",
        }
    }
}

/// A picture, by the content of its file. The size lets the window lay the note out before it reads the file, and
/// when the file is gone (REQ-1122).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Picture {
    pub sha256: Digest,
    pub format: Format,
    pub width: u32,
    pub height: u32,
}

/// What the user wants to put in a note as a picture (REQ-1116). It is the user's, so it has no `Debug` (SAFE-1105).
#[derive(Clone, PartialEq, Eq)]
pub enum Source {
    /// A file that was pasted, dropped or chosen.
    File(PathBuf),
    /// The bytes of a picture on the clipboard: a file of one of the formats. A bitmap is one with a `.bmp` file's header of
    /// 14 bytes before it, which says nothing that is relied on.
    Pasted(Vec<u8>),
    /// One whose copy is there already. It only waits for its turn.
    Kept(Picture),
}

/// The words of a line, with no line break in them.
#[derive(Clone, PartialEq, Eq)]
pub struct Words {
    pub mark: Mark,
    pub text: String,
}

#[derive(Clone, PartialEq, Eq)]
pub enum Body {
    Words(Words),
    Picture(Picture),
}

#[derive(Clone, PartialEq, Eq)]
pub struct Line {
    pub id: LineId,
    pub body: Body,
    /// REQ-1155: two computers gave the line different words, and this is one of them. All of them carry the id of the line
    /// they come from. A line that is the only one left with an id has won, whatever it carries.
    pub rival: Option<LineId>,
}

impl Line {
    pub fn new(id: LineId, mark: Mark, text: impl Into<String>) -> Line {
        let text = text.into();
        debug_assert!(!text.contains(['\r', '\n']));
        Line {
            id,
            body: Body::Words(Words { mark, text }),
            rival: None,
        }
    }

    pub fn words(&self) -> Option<&Words> {
        match &self.body {
            Body::Words(words) => Some(words),
            Body::Picture(_) => None,
        }
    }

    pub fn picture(&self) -> Option<&Picture> {
        match &self.body {
            Body::Picture(picture) => Some(picture),
            Body::Words(_) => None,
        }
    }

    /// The caret's last place in the line. A picture has two, before it (0) and after it (1).
    pub fn end(&self) -> usize {
        self.words().map_or(1, |w| w.text.len())
    }

    pub(crate) fn text_len(&self) -> usize {
        self.words().map_or(0, |w| w.text.len())
    }
}

/// The kind and the length, never the text (SAFE-1105).
impl fmt::Debug for Line {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.body {
            Body::Words(w) => write!(f, "Line({}, {:?}, {} bytes)", self.id, w.mark, w.text.len()),
            Body::Picture(p) => write!(f, "Line({}, {p:?})", self.id),
        }
    }
}

/// What the program keeps about a note beside its lines. Times are milliseconds since 1970, UTC.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Head {
    pub id: NoteId,
    /// `None` is 未分类 (REQ-1124). A folder that does not exist counts as none.
    pub folder: Option<FolderId>,
    pub pinned: bool,
    pub created: u64,
    /// When the lines last changed: pinning and moving to a folder do not count (REQ-1128).
    pub modified: u64,
    /// When the note went to 最近删除 (REQ-1132).
    pub trashed: Option<u64>,
    /// It went there because its folder was deleted, not by itself (REQ-1157). Only ever with `trashed`.
    pub with_folder: bool,
}

/// REQ-1107: what a note is called.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Title<'a> {
    /// The first line with words, without the white space around it.
    Words(&'a str),
    /// No words, but a picture: shown as 图片.
    Picture,
    /// Neither: everything was deleted again.
    Empty,
}

/// The line a note takes its name from, and the name in it.
pub fn title_line(lines: &[Line]) -> Option<(usize, &str)> {
    text_from(lines, 0)
}

pub fn title(lines: &[Line]) -> Title<'_> {
    match title_line(lines) {
        Some((_, text)) => Title::Words(text),
        None if lines.iter().any(|l| l.picture().is_some()) => Title::Picture,
        None => Title::Empty,
    }
}

/// REQ-1107: the next line with words, which the list shows under the name.
pub fn preview(lines: &[Line]) -> Option<&str> {
    let (at, _) = title_line(lines)?;
    text_from(lines, at + 1).map(|(_, text)| text)
}

fn text_from(lines: &[Line], from: usize) -> Option<(usize, &str)> {
    lines.iter().enumerate().skip(from).find_map(|(i, l)| {
        let text = l.words()?.text.trim();
        (!text.is_empty()).then_some((i, text))
    })
}
