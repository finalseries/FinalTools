//! What FinalTools and the picture reader say to each other, over the reader's standard input and output: one JSON object
//! after its length in four bytes, little-endian. After [`FromReader::Thumb`] come its pixels. The end of the input means
//! that the reader has to go.
//!
//! The reader is `ft-screenshot.exe` started with [`ARGUMENT`], so it is there wherever the program is, also while the
//! screenshot extension is disabled. It takes one request after the other.

use serde::{Deserialize, Serialize};

pub const ARGUMENT: &str = "--read-pictures";
pub const VERSION: u32 = 1;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum Source {
    /// A picture or a film. Never opened when it is only in the cloud.
    File { path: Vec<u16> },
    /// The pixel file of the clipboard history.
    Pixels { path: Vec<u16> },
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum ToReader {
    /// The first message.
    Start { version: u32 },
    /// Answered with `Languages`.
    Languages {},
    /// Answered with `Text` or `Failed`. `language` is a tag from `Languages`.
    Read { id: u64, source: Source, language: String },
    /// A thumbnail that fits in `width` × `height`. Answered with `Thumb` or `Failed`.
    Thumb { id: u64, source: Source, width: u32, height: u32 },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Language {
    /// Such as `zh-Hans-CN`.
    pub tag: String,
    pub name: String,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum FromReader {
    Ready { version: u32 },
    Languages { list: Vec<Language> },
    Text { id: u64, text: String },
    /// `width` × `height` × 4 bytes follow: BGRA, straight alpha, top row first.
    Thumb { id: u64, width: u32, height: u32 },
    Failed { id: u64 },
}
