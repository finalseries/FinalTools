//! The folder of the notes:
//!
//! ```text
//! notes\folders.json
//! notes\<id of the note>.json
//! notes\pictures\<SHA-256 of the file>.<png, jpg, webp, gif or bmp>
//! ```
//!
//! A file is written beside its place under the same name with `.tmp`, brought to the disk, and renamed over the old one.
//! So a file is always whole: the one from before, or the new one (SAFE-1101). A file that cannot be read stays as it
//! is (SAFE-1102, SAFE-1103), and so does every file whose name is not one of these.

use std::collections::HashSet;
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use ft_clip_core::content::{Alpha, ImageBody};
use ft_clip_core::dib;
use ft_notes_core::file::{read_folders, read_note, ReadError};
use ft_notes_core::library::Folder;
use ft_notes_core::note::{Digest, Format, Head, Line, NoteId, Picture};
use ft_notes_core::notes::Job;
use ft_win_common::files::set_aside;

use image::RgbaImage;

use crate::picture;
use crate::sys;

const FOLDERS: &str = "folders.json";
const PICTURES: &str = "pictures";
const TEMP: &str = ".tmp";

/// `<data folder>\notes`.
pub fn notes_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("notes")
}

/// Why a file is not used. It is on the disk as it was.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Unusable {
    Damaged,
    /// Written by a newer version of the program (SAFE-1103).
    Newer,
    /// Windows did not let it be read. It may be readable at the next start.
    NoAccess,
}

/// What the folder holds.
#[derive(Default)]
pub struct Loaded {
    /// `None` when the folders' file must stay as it is.
    pub folders: Option<Vec<Folder>>,
    pub notes: Vec<(Head, Vec<Line>)>,
    /// For the user to be told (SAFE-1102): the path and the reason.
    pub unusable: Vec<(PathBuf, Unusable)>,
}

/// The one place where files of the notes are changed.
pub struct Files {
    dir: PathBuf,
    /// The notes that could not be read: never written over, and their pictures are kept.
    unusable: Vec<PathBuf>,
    folders: FoldersFile,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FoldersFile {
    /// Read, or not there.
    Usable,
    /// It gets another name before a new one is written.
    Damaged,
    /// It stays as it is, under its name.
    Fixed,
}

impl Files {
    /// Reads everything. It never fails: what cannot be read is in the answer.
    pub fn open(dir: &Path) -> (Files, Loaded) {
        let mut files = Files {
            dir: dir.to_path_buf(),
            unusable: Vec::new(),
            folders: FoldersFile::Fixed,
        };
        let mut loaded = Loaded::default();
        let names = match names(dir) {
            Ok(names) => names,
            Err(why) => {
                loaded.unusable.push((dir.to_path_buf(), why));
                files.unusable.push(dir.to_path_buf());
                return (files, loaded);
            }
        };
        let mut notes = Vec::new();
        for name in names {
            let path = dir.join(&name);
            if let Some(id) = note_id(&name) {
                notes.push((id, path));
            } else if name.strip_suffix(TEMP).is_some_and(is_own) {
                // Half a file, from a time the program was ended while it wrote. The whole one is beside it.
                let _ = fs::remove_file(path);
            }
        }
        for (path, note) in read_all(notes) {
            match note {
                Ok(note) => loaded.notes.push(note),
                Err(why) => {
                    files.unusable.push(path.clone());
                    loaded.unusable.push((path, why));
                }
            }
        }
        let path = dir.join(FOLDERS);
        let folders = read(&path, read_folders).unwrap_or(Ok(Vec::new()));
        files.folders = match folders {
            Ok(_) => FoldersFile::Usable,
            Err(Unusable::Damaged) => FoldersFile::Damaged,
            Err(_) => FoldersFile::Fixed,
        };
        loaded.folders = match folders {
            Ok(folders) => Some(folders),
            Err(why) => {
                loaded.unusable.push((path, why));
                (why == Unusable::Damaged).then(Vec::new)
            }
        };
        (files, loaded)
    }

    /// Does one job. It can be done again after a failure.
    pub fn run(&mut self, job: &Job) -> io::Result<()> {
        match job {
            Job::WriteNote { id, text } => self.write(&self.note_path(*id), text.as_bytes()),
            Job::WriteFolders { text } => self.write_folders(text),
            Job::DeleteNote(id) => {
                let path = self.note_path(*id);
                self.check_usable(&path)?;
                remove(&path)
            }
            Job::Sweep { used, chosen } => self.sweep(used, chosen),
        }
    }

    fn note_path(&self, id: NoteId) -> PathBuf {
        self.dir.join(format!("{id}.json"))
    }

    /// Never the file of a note that could not be read.
    fn check_usable(&self, path: &Path) -> io::Result<()> {
        match self.unusable.iter().any(|p| p == path) {
            false => Ok(()),
            true => Err(io::Error::other("the file could not be read and stays")),
        }
    }

    fn write_folders(&mut self, text: &str) -> io::Result<()> {
        let path = self.dir.join(FOLDERS);
        let stays = || io::Error::other("the folders' file could not be read and stays");
        match self.folders {
            FoldersFile::Usable => {}
            FoldersFile::Fixed => return Err(stays()),
            FoldersFile::Damaged => {
                if path.try_exists()? && set_aside(&path) == path {
                    return Err(stays());
                }
                self.folders = FoldersFile::Usable;
            }
        }
        self.write(&path, text.as_bytes())
    }

    /// Puts a whole file in the place of the old one, or leaves the old one.
    fn write(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        self.check_usable(path)?;
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let mut temp = path.as_os_str().to_owned();
        temp.push(TEMP);
        write_through(&PathBuf::from(temp), path, bytes)
    }

    // ---- Pictures ----

    /// Keeps a copy of a picture's file (REQ-1118). A copy that is there already is used, if it is whole.
    pub fn add_picture(&self, picture: &Picture, bytes: &[u8]) -> io::Result<()> {
        if sys::sha256(bytes)? != picture.sha256.0 {
            return Err(io::Error::other("not the bytes of this picture"));
        }
        if read_picture(&self.dir, picture).is_some() {
            return Ok(());
        }
        self.write(&picture_path(&self.dir, picture), bytes)
    }

    /// REQ-1123: deletes the copies that nothing uses.
    ///
    /// A note that could not be read may use any picture. While there is one, only the pictures the user deleted for
    /// good with their note go (REQ-1134), and not those whose name stands in that note's file. When that file cannot be
    /// looked at now, this fails, to be tried again.
    fn sweep(&self, used: &HashSet<Digest>, chosen: &HashSet<Digest>) -> io::Result<()> {
        let dir = self.dir.join(PICTURES);
        let mut texts = Vec::new();
        let mut unknown = false;
        // Only a chosen picture can go while there are unusable notes. Their files may have changed since the last try.
        if !chosen.is_empty() {
            for path in &self.unusable {
                match plain(path) {
                    Ok(bytes) => texts.push(String::from_utf8(bytes)),
                    Err(_) => unknown = true,
                }
            }
        }
        let mut result = Ok(());
        for name in names(&dir).map_err(|_| io::Error::other("the pictures cannot be listed"))? {
            let whole = name.strip_suffix(TEMP).unwrap_or(&name);
            let Some(digest) = picture_digest(whole) else {
                continue;
            };
            if whole == name {
                if used.contains(&digest)
                    || (!self.unusable.is_empty() && !chosen.contains(&digest))
                {
                    continue;
                }
                let own = digest.to_string();
                // Even a file with invalid UTF-8 can name a picture. Search the exact bytes in that case.
                if texts.iter().any(|text| match text {
                    Ok(s) => s.contains(&own),
                    Err(e) => e.as_bytes().windows(own.len()).any(|w| w == own.as_bytes()),
                }) {
                    continue;
                }
                if unknown {
                    result = Err(io::Error::other("whether a picture is used is not known"));
                    continue;
                }
            }
            result = remove(&dir.join(name)).and(result);
        }
        result
    }

    /// The space the notes and pictures take on the disk (REQ-1138), in bytes.
    pub fn size(&self) -> u64 {
        [self.dir.clone(), self.dir.join(PICTURES)]
            .iter()
            .filter_map(|dir| fs::read_dir(dir).ok())
            .flat_map(|entries| entries.flatten())
            .filter_map(|e| e.metadata().ok())
            .filter(|m| m.is_file())
            .map(|m| m.len())
            .sum()
    }
}

fn picture_path(dir: &Path, picture: &Picture) -> PathBuf {
    let Picture { sha256, format, .. } = picture;
    dir.join(PICTURES)
        .join(format!("{sha256}.{}", format.extension()))
}

/// The bytes of a picture's copy. `None` when it is missing or is not what it was (REQ-1122). It can be called on any
/// thread.
pub fn read_picture(dir: &Path, picture: &Picture) -> Option<Vec<u8>> {
    let bytes = fs::read(picture_path(dir, picture)).ok()?;
    (sys::sha256(&bytes).ok()? == picture.sha256.0).then_some(bytes)
}

/// The pixels of a picture's copy as it is to be shown (REQ-1119). `None` as for [`read_picture`], and when it is not as large
/// as `picture` says. It takes as long as decoding does, and can be called on any thread.
pub fn picture_pixels(dir: &Path, picture: &Picture) -> Option<RgbaImage> {
    picture::pixels(&read_picture(dir, picture)?, picture)
}

/// REQ-1120: a picture's copy as a bitmap for the clipboard (`CF_DIB`). That has no transparency that other programs go by, so
/// what is transparent is white. `None` and how long it takes are as for [`picture_pixels`].
pub fn picture_dib(dir: &Path, picture: &Picture) -> Option<Vec<u8>> {
    let image = picture_pixels(dir, picture)?;
    let (width, height) = image.dimensions();
    let mut pixels = image.into_raw();
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let [red, green, blue, alpha] = *pixel;
        let alpha = u32::from(alpha);
        let on_white = |c: u8| ((u32::from(c) * alpha + 255 * (255 - alpha) + 127) / 255) as u8;
        // A bitmap has blue first.
        *pixel = [on_white(blue), on_white(green), on_white(red), 255];
    }
    dib::write(
        &ImageBody::new(width, height, pixels, Alpha::Padding)?,
        dib::Form::Info,
    )
}

/// REQ-1120, 另存为: writes the picture's file to `to`, which the user chose, also over a file that is there. That one stays as it
/// was when this fails. It can be called on any thread.
pub fn save_picture_as(dir: &Path, picture: &Picture, to: &Path) -> io::Result<()> {
    let bytes = read_picture(dir, picture)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "the picture's copy is gone"))?;
    // The folder is the user's: a name that no file there has.
    let unique = NoteId(sys::random_id());
    write_through(&to.with_file_name(format!("{unique}{TEMP}")), to, &bytes)
}

/// Writes `temp`, brings it to the disk and renames it to `path`.
fn write_through(temp: &Path, path: &Path, bytes: &[u8]) -> io::Result<()> {
    let written = fs::File::create(temp).and_then(|mut file| {
        file.write_all(bytes)?;
        file.sync_all()
    });
    written
        .and_then(|()| sys::replace(temp, path))
        .inspect_err(|_| drop(fs::remove_file(temp)))
}

/// The names in a folder; none when there is no such folder.
fn names(dir: &Path) -> Result<Vec<String>, Unusable> {
    let entries = match fs::read_dir(dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries.map_err(|_| Unusable::NoAccess)?,
    };
    let mut names = Vec::new();
    for entry in entries {
        let name = entry.map_err(|_| Unusable::NoAccess)?.file_name();
        names.extend(name.into_string().ok());
    }
    Ok(names)
}

fn note_id(name: &str) -> Option<NoteId> {
    NoteId::parse(name.strip_suffix(".json")?)
}

fn picture_digest(name: &str) -> Option<Digest> {
    const FORMATS: [Format; 5] = [
        Format::Png,
        Format::Jpeg,
        Format::Webp,
        Format::Gif,
        Format::Bmp,
    ];
    let (digest, extension) = name.split_once('.')?;
    let known = FORMATS.iter().any(|f| f.extension() == extension);
    Digest::parse(digest).filter(|_| known)
}

/// Whether the program writes a file of this name in the notes' folder.
fn is_own(name: &str) -> bool {
    name == FOLDERS || note_id(name).is_some()
}

fn read<T>(
    path: &Path,
    parse: impl FnOnce(&str) -> Result<T, ReadError>,
) -> Option<Result<T, Unusable>> {
    let bytes = match fs::read(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return None,
        Err(_) => return Some(Err(Unusable::NoAccess)),
        Ok(bytes) => bytes,
    };
    let text = std::str::from_utf8(&bytes).map_err(|_| Unusable::Damaged);
    Some(text.and_then(|text| {
        parse(text).map_err(|e| match e {
            ReadError::Damaged => Unusable::Damaged,
            ReadError::Newer(_) => Unusable::Newer,
        })
    }))
}

type Note = (Head, Vec<Line>);

/// Reads the notes on a few threads: a virus scanner looks at each file as it is opened, and the waiting adds up.
fn read_all(notes: Vec<(NoteId, PathBuf)>) -> Vec<(PathBuf, Result<Note, Unusable>)> {
    const THREADS: usize = 4;
    let read_one = |(id, path): &(NoteId, PathBuf)| {
        let note = read(path, read_note)?;
        // A file under the name of another note: writing the note would leave this file behind, or lose the other one.
        let note = note.and_then(|n| {
            if n.0.id == *id {
                Ok(n)
            } else {
                Err(Unusable::Damaged)
            }
        });
        Some((path.clone(), note))
    };
    let part = notes.len().div_ceil(THREADS).max(1);
    std::thread::scope(|s| {
        let parts: Vec<_> = notes
            .chunks(part)
            .map(|part| s.spawn(move || part.iter().filter_map(read_one).collect::<Vec<_>>()))
            .collect();
        parts
            .into_iter()
            .flat_map(|t| t.join().unwrap_or_else(|p| std::panic::resume_unwind(p)))
            .collect()
    })
}

/// What a file says, in a form where the name of a picture can be found: without the zeros that stand between the letters
/// when it was saved as UTF-16, and with the letters that JSON may write as `\u0061`.
fn plain(path: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = match fs::read(path) {
        // The user took it away: it names nothing now.
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        read => read?,
    };
    if bytes.contains(&0) {
        bytes.retain(|b| *b != 0);
    }
    if !bytes.contains(&b'\\') {
        return Ok(bytes);
    }
    let mut out = Vec::with_capacity(bytes.len());
    let mut rest = &bytes[..];
    while let Some(byte) = rest.first() {
        let escaped = rest.strip_prefix(b"\\u00").and_then(|r| r.get(..2));
        let escaped = escaped.and_then(|hex| std::str::from_utf8(hex).ok());
        let (byte, len) = match escaped.and_then(|hex| u8::from_str_radix(hex, 16).ok()) {
            Some(byte) => (byte, 6),
            None => (*byte, 1),
        };
        out.push(byte);
        rest = &rest[len..];
    }
    Ok(out)
}

fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        removed => removed,
    }
}
