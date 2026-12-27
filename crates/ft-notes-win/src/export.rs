//! Notes as Markdown files in a folder that the user chose (REQ-1137). Nothing that is there is written over: every file and
//! folder is made new, under a name that is free.

use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use ft_common::tr;
use ft_notes_core::export::{file_name, free_name, markdown};
use ft_notes_core::note::{title, Line, Title};

use crate::files::read_picture;

/// Notes that go into one folder, each as its lines.
pub struct Part {
    /// The new folder's name, or `None` to put them where the export goes.
    pub folder: Option<String>,
    pub notes: Vec<Vec<Line>>,
}

/// What an export did, also one that did not get to its end.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Exported {
    /// The notes that are files now.
    pub notes: usize,
    /// The pictures whose copies are gone (REQ-1122): the notes' files name them all the same.
    pub missing: usize,
    /// Why it ended before all notes were written.
    pub stopped: Option<io::ErrorKind>,
    /// A part of the note it ended at could not be taken away again.
    pub left: bool,
}

/// Writes the notes to the folder `to`, or to a new one in it named `within`. `dir` is the notes' own folder. It takes as long
/// as the disk does, and can be called on any thread.
pub fn export(dir: &Path, to: &Path, within: Option<&str>, parts: &[Part]) -> Exported {
    let mut done = Exported::default();
    if let Err(e) = export_all(dir, to, within, parts, &mut done) {
        done.stopped = Some(e.kind);
        done.left = e.left;
    }
    done
}

fn export_all(
    dir: &Path,
    to: &Path,
    within: Option<&str>,
    parts: &[Part],
    done: &mut Exported,
) -> Result<(), Failed> {
    let mut top = Folder::new(to.to_path_buf());
    if let Some(name) = within {
        top = top.folder(name)?;
    }
    for part in parts {
        let mut own = match &part.folder {
            Some(name) => Some(top.folder(name)?),
            None => None,
        };
        let into = own.as_mut().unwrap_or(&mut top);
        for note in &part.notes {
            done.missing += into.note(dir, note)?;
            done.notes += 1;
        }
    }
    Ok(())
}

struct Failed {
    kind: io::ErrorKind,
    /// Something that was made is still there.
    left: bool,
}

impl From<io::Error> for Failed {
    fn from(error: io::Error) -> Failed {
        Failed {
            kind: error.kind(),
            left: false,
        }
    }
}

/// How often a name that was free is looked for again, when something else took it before it was used.
const TRIES: usize = 20;

/// A folder that is written to.
struct Folder {
    path: PathBuf,
    /// The names that are taken, in lower case: those that were there, and those given since. A folder can tell `a` from `A`,
    /// and whoever copies it to another one cannot.
    taken: HashSet<String>,
}

impl Folder {
    fn new(path: PathBuf) -> Folder {
        // One that cannot be listed can perhaps be written to: the files are made new in any case.
        let there = fs::read_dir(&path).into_iter().flatten().flatten();
        let names = there.map(|e| e.file_name().to_string_lossy().to_lowercase());
        let taken = names.collect();
        Folder { path, taken }
    }

    /// A name of which there is neither a file `<name>.md` nor anything called `<name>`. It is given once.
    fn free(&mut self, name: &str) -> String {
        let there = |name: &str| fs::symlink_metadata(self.path.join(name)).is_ok();
        let taken = |name: &str| self.taken.contains(&name.to_lowercase()) || there(name);
        let name = free_name(name, |n| taken(n) || taken(&format!("{n}.md")));
        self.taken.insert(name.to_lowercase());
        self.taken.insert(format!("{name}.md").to_lowercase());
        name
    }

    /// Makes a new folder in this one.
    fn folder(&mut self, name: &str) -> Result<Folder, Failed> {
        let name = file_name(name, tr!("文件夹", "Folder"));
        self.new_one(&name, |folder, name| {
            let path = folder.path.join(name);
            fs::create_dir(&path)?;
            Ok(Folder::new(path))
        })
    }

    /// Writes a note, and its pictures in a folder of the same name beside it. The number of pictures that are missing.
    fn note(&mut self, dir: &Path, lines: &[Line]) -> Result<usize, Failed> {
        let name = match title(lines) {
            Title::Words(name) => name,
            Title::Picture => tr!("图片", "Picture"),
            Title::Empty => "",
        };
        let name = file_name(name, tr!("笔记", "Note"));
        self.new_one(&name, |folder, name| folder.write(dir, name, lines))
    }

    /// The pictures come first: a note's file is there only when all that it refers to is.
    fn write(&self, dir: &Path, name: &str, lines: &[Line]) -> Result<usize, Failed> {
        let note = markdown(lines, name);
        let beside = self.path.join(name);
        let (mut made, mut beside_made) = (Vec::new(), false);
        let mut write = || {
            let mut missing = 0;
            for (picture, name) in &note.pictures {
                let Some(bytes) = read_picture(dir, picture) else {
                    missing += 1;
                    continue;
                };
                if !beside_made {
                    fs::create_dir(&beside)?;
                    beside_made = true;
                }
                write_new(beside.join(name), &bytes, &mut made)?;
            }
            let file = self.path.join(format!("{name}.md"));
            write_new(file, note.text.as_bytes(), &mut made)?;
            Ok(missing)
        };
        write().map_err(|error: io::Error| {
            // Only what was made here: half a note is no export of it.
            let files = made.iter().filter(|f| fs::remove_file(f).is_err()).count();
            let folder = beside_made && fs::remove_dir(&beside).is_err();
            Failed {
                kind: error.kind(),
                left: files > 0 || folder,
            }
        })
    }

    /// Makes something under a free name, and under the next one when that was taken meanwhile.
    fn new_one<T>(
        &mut self,
        name: &str,
        make: impl Fn(&Folder, &str) -> Result<T, Failed>,
    ) -> Result<T, Failed> {
        let mut tries = 0;
        loop {
            let name = self.free(name);
            tries += 1;
            match make(self, &name) {
                Err(e) if e.kind == io::ErrorKind::AlreadyExists && !e.left && tries < TRIES => {}
                made => return made,
            }
        }
    }
}

/// Writes a file that is not there yet, and remembers it in `made` once it is.
fn write_new(path: PathBuf, bytes: &[u8], made: &mut Vec<PathBuf>) -> io::Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?;
    made.push(path);
    file.write_all(bytes)
}
