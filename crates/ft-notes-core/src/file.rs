//! What the files of the notes hold: one JSON file for each note, and one for the folders.
//!
//! Reading is strict, and nothing is repaired: a file that does not read whole is left alone and reported (SAFE-1102),
//! because writing back what was understood of it would lose the rest. The same holds for a file of a newer version
//! (SAFE-1103). So every change to the format, a new field included, needs a new [`VERSION`].

use std::collections::HashSet;

use serde::{Deserialize, Deserializer, Serialize};

use crate::library::{Folder, Library};
use crate::note::{Body, FolderId, Head, Line, LineId, Mark, NoteId, Picture, Style, Words};

pub const VERSION: u32 = 1;

/// Why a file cannot be used. It stays as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadError {
    /// Damaged, or not a file of this kind.
    Damaged,
    /// Written by a newer version of the program.
    Newer(u32),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stored<T> {
    v: u32,
    data: T,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredNote<L> {
    id: NoteId,
    // Without this, a field that is missing would be read as none.
    #[serde(deserialize_with = "Option::deserialize")]
    folder: Option<FolderId>,
    pinned: bool,
    created: u64,
    modified: u64,
    #[serde(deserialize_with = "Option::deserialize")]
    trashed: Option<u64>,
    lines: L,
}

/// A line has `style`, `done` and `text`, or `picture`.
#[derive(Serialize)]
struct LineOut<'a> {
    id: LineId,
    #[serde(skip_serializing_if = "Option::is_none")]
    style: Option<Style>,
    #[serde(skip_serializing_if = "Option::is_none")]
    done: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    picture: Option<&'a Picture>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LineIn {
    id: LineId,
    #[serde(default, deserialize_with = "some")]
    style: Option<Style>,
    #[serde(default, deserialize_with = "some")]
    done: Option<bool>,
    #[serde(default, deserialize_with = "some")]
    text: Option<String>,
    #[serde(default, deserialize_with = "some")]
    picture: Option<Picture>,
}

/// A field that can be left out but is never null.
fn some<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredFolder {
    id: FolderId,
    name: String,
}

pub fn write_note(head: &Head, lines: &[Line]) -> String {
    let lines: Vec<LineOut<'_>> = lines.iter().map(line_out).collect();
    let Head {
        id,
        folder,
        pinned,
        created,
        modified,
        trashed,
    } = *head;
    write(StoredNote {
        id,
        folder,
        pinned,
        created,
        modified,
        trashed,
        lines,
    })
}

pub fn read_note(text: &str) -> Result<(Head, Vec<Line>), ReadError> {
    let note: StoredNote<Vec<LineIn>> = read(text)?;
    let lines: Option<Vec<Line>> = note.lines.into_iter().map(line_in).collect();
    let lines = lines
        .filter(|l| !l.is_empty() && unique(l.iter().map(|l| l.id)))
        .ok_or(ReadError::Damaged)?;
    let StoredNote {
        id,
        folder,
        pinned,
        created,
        modified,
        trashed,
        ..
    } = note;
    Ok((
        Head {
            id,
            folder,
            pinned,
            created,
            modified,
            trashed,
        },
        lines,
    ))
}

pub fn write_folders(folders: &[Folder]) -> String {
    write(
        folders
            .iter()
            .map(|f| StoredFolder {
                id: f.id,
                name: f.name.clone(),
            })
            .collect::<Vec<_>>(),
    )
}

/// Only folders that could have been made one after the other are read: no name or id twice, no name that is not
/// allowed (REQ-1125).
pub fn read_folders(text: &str) -> Result<Vec<Folder>, ReadError> {
    let mut library = Library::default();
    for StoredFolder { id, name } in read::<Vec<StoredFolder>>(text)? {
        let made = library.create_folder(id, &name);
        if made.is_err() || name.trim() != name {
            return Err(ReadError::Damaged);
        }
    }
    Ok(library.folders().to_vec())
}

fn write<T: Serialize>(data: T) -> String {
    serde_json::to_string(&Stored { v: VERSION, data }).expect("plain data serializes")
}

fn read<T: for<'de> Deserialize<'de>>(text: &str) -> Result<T, ReadError> {
    #[derive(Deserialize)]
    struct Version {
        v: u32,
    }
    let Version { v } = serde_json::from_str(text).map_err(|_| ReadError::Damaged)?;
    match v {
        VERSION => {}
        v if v > VERSION => return Err(ReadError::Newer(v)),
        _ => return Err(ReadError::Damaged),
    }
    let stored: Stored<T> = serde_json::from_str(text).map_err(|_| ReadError::Damaged)?;
    Ok(stored.data)
}

fn line_out(line: &Line) -> LineOut<'_> {
    let words = line.words();
    LineOut {
        id: line.id,
        style: words.map(|w| w.mark.style),
        done: words.map(|w| w.mark.done).filter(|done| *done),
        text: words.map(|w| w.text.as_str()),
        picture: line.picture(),
    }
}

/// `None` for a line the program never writes.
fn line_in(line: LineIn) -> Option<Line> {
    let done = line.done.unwrap_or(false);
    let body = match (line.style, line.text, line.picture) {
        (Some(style), Some(text), None)
            if !text.contains(['\r', '\n']) && (!done || style == Style::Todo) =>
        {
            Body::Words(Words {
                mark: Mark { style, done },
                text,
            })
        }
        (None, None, Some(picture)) if line.done.is_none() => Body::Picture(picture),
        _ => return None,
    };
    Some(Line { id: line.id, body })
}

fn unique<T: std::hash::Hash + Eq>(mut ids: impl Iterator<Item = T>) -> bool {
    let mut seen = HashSet::new();
    ids.all(|id| seen.insert(id))
}
