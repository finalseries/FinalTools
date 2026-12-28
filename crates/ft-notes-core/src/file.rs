//! What the files of the notes hold: one JSON file for each note, and one for the folders.
//!
//! Reading is strict, and nothing is repaired: a file that does not read whole is left alone and reported (SAFE-1102),
//! because writing back what was understood of it would lose the rest. The same holds for a file of a newer version
//! (SAFE-1103). So every change to the format, a new field included, needs a new [`VERSION`].
//!
//! Version 2 adds what synchronising needs: the rivals of a line, a note that was deleted with its folder, and the folders that
//! became one. A file that has none of it is written as version 1, which programs before version 2 read, and nothing else is.

use std::collections::HashSet;

use serde::{Deserialize, Deserializer, Serialize};

use crate::library::{reserved_folder_names, Folder};
use crate::note::{Body, FolderId, Head, Line, LineId, Mark, NoteId, Picture, Style, Words};

pub const VERSION: u32 = 2;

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
    // Only ever true.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "some"
    )]
    with_folder: Option<bool>,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    rival: Option<LineId>,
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
    #[serde(default, deserialize_with = "some")]
    rival: Option<LineId>,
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
    // Never empty.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "some"
    )]
    also: Option<Vec<FolderId>>,
}

/// The first version that can hold it.
fn note_version(head: &Head, lines: &[Line]) -> u32 {
    let new = head.with_folder || lines.iter().any(|l| l.rival.is_some());
    1 + u32::from(new)
}

fn folders_version(folders: &[Folder]) -> u32 {
    1 + u32::from(folders.iter().any(|f| !f.also.is_empty()))
}

pub fn write_note(head: &Head, lines: &[Line]) -> String {
    let v = note_version(head, lines);
    let lines: Vec<LineOut<'_>> = lines.iter().map(line_out).collect();
    let Head {
        id,
        folder,
        pinned,
        created,
        modified,
        trashed,
        with_folder,
    } = *head;
    let data = StoredNote {
        id,
        folder,
        pinned,
        created,
        modified,
        trashed,
        with_folder: with_folder.then_some(true),
        lines,
    };
    write(v, data)
}

pub fn read_note(text: &str) -> Result<(Head, Vec<Line>), ReadError> {
    let (v, note): (u32, StoredNote<Vec<LineIn>>) = read(text)?;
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
        with_folder,
        ..
    } = note;
    let head = Head {
        id,
        folder,
        pinned,
        created,
        modified,
        trashed,
        with_folder: with_folder.is_some(),
    };
    let wrong = with_folder == Some(false) || (head.with_folder && trashed.is_none());
    if wrong || v != note_version(&head, &lines) {
        return Err(ReadError::Damaged);
    }
    Ok((head, lines))
}

pub fn write_folders(folders: &[Folder]) -> String {
    write(
        folders_version(folders),
        folders
            .iter()
            .map(|f| StoredFolder {
                id: f.id,
                name: f.name.clone(),
                also: Some(f.also.clone()).filter(|also| !also.is_empty()),
            })
            .collect::<Vec<_>>(),
    )
}

/// Only folders that could have been made one after the other are read: no name or id twice, no name that is not
/// allowed (REQ-1125). An id of a folder that became one with another counts too.
pub fn read_folders(text: &str) -> Result<Vec<Folder>, ReadError> {
    let (v, stored): (u32, Vec<StoredFolder>) = read(text)?;
    // Check each name once, keeping the original spelling and order in the result.
    let mut names = HashSet::with_capacity(stored.len());
    names.extend(reserved_folder_names());
    let mut folders = Vec::with_capacity(stored.len());
    for StoredFolder { id, name, also } in stored {
        if name.is_empty()
            || name.trim() != name
            || !names.insert(name.to_lowercase())
            || also.as_ref().is_some_and(Vec::is_empty)
        {
            return Err(ReadError::Damaged);
        }
        let also = also.unwrap_or_default();
        folders.push(Folder { id, name, also });
    }
    let ids = folders.iter().flat_map(|f| f.also.iter().chain([&f.id]));
    if v != folders_version(&folders) || !unique(ids) {
        return Err(ReadError::Damaged);
    }
    Ok(folders)
}

fn write<T: Serialize>(v: u32, data: T) -> String {
    serde_json::to_string(&Stored { v, data }).expect("plain data serializes")
}

/// The version of the file, and what it holds.
fn read<T: for<'de> Deserialize<'de>>(text: &str) -> Result<(u32, T), ReadError> {
    #[derive(Deserialize)]
    struct Version {
        v: u32,
    }
    let Version { v } = serde_json::from_str(text).map_err(|_| ReadError::Damaged)?;
    match v {
        1..=VERSION => {}
        v if v > VERSION => return Err(ReadError::Newer(v)),
        _ => return Err(ReadError::Damaged),
    }
    let stored: Stored<T> = serde_json::from_str(text).map_err(|_| ReadError::Damaged)?;
    Ok((v, stored.data))
}

fn line_out(line: &Line) -> LineOut<'_> {
    let words = line.words();
    LineOut {
        id: line.id,
        style: words.map(|w| w.mark.style),
        done: words.map(|w| w.mark.done).filter(|done| *done),
        text: words.map(|w| w.text.as_str()),
        picture: line.picture(),
        rival: line.rival,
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
    Some(Line {
        id: line.id,
        body,
        rival: line.rival,
    })
}

fn unique<T: std::hash::Hash + Eq>(mut ids: impl Iterator<Item = T>) -> bool {
    let mut seen = HashSet::new();
    ids.all(|id| seen.insert(id))
}
