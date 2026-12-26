//! Notes as Markdown files in a folder that the user chose (REQ-1137). Nothing that is there is written over: every file and
//! folder is made new, under a name that is free.

use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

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
}

/// Writes the notes to the folder `to`, or to a new one in it named `within`. `dir` is the notes' own folder. It takes as long
/// as the disk does, and can be called on any thread.
pub fn export(dir: &Path, to: &Path, within: Option<&str>, parts: &[Part]) -> Exported {
    let mut done = Exported::default();
    if let Err(e) = export_all(dir, to, within, parts, &mut done) {
        done.stopped = Some(e.kind());
    }
    done
}

fn export_all(
    dir: &Path,
    to: &Path,
    within: Option<&str>,
    parts: &[Part],
    done: &mut Exported,
) -> io::Result<()> {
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

/// How often a name that was free is looked for again, when something else took it before it was used.
const TRIES: usize = 20;

/// A folder that is written to.
struct Folder {
    path: PathBuf,
    /// The names that are known to be taken, in lower case: many notes can have the same name.
    taken: HashSet<String>,
}

impl Folder {
    fn new(path: PathBuf) -> Folder {
        Folder {
            path,
            taken: HashSet::new(),
        }
    }

    /// A name of which there is neither a file `<name>.md` nor anything called `<name>`. It is given once.
    fn free(&mut self, name: &str) -> String {
        let there = |name: &str| fs::symlink_metadata(self.path.join(name)).is_ok();
        let name = free_name(name, |n| {
            self.taken.contains(&n.to_lowercase()) || there(n) || there(&format!("{n}.md"))
        });
        self.taken.insert(name.to_lowercase());
        name
    }

    /// Makes a new folder in this one.
    fn folder(&mut self, name: &str) -> io::Result<Folder> {
        let name = file_name(name, "文件夹");
        self.new_one(&name, |folder, name| {
            let path = folder.path.join(name);
            fs::create_dir(&path).map(|()| Folder::new(path))
        })
    }

    /// Writes a note, and its pictures in a folder of the same name beside it. The number of pictures that are missing.
    fn note(&mut self, dir: &Path, lines: &[Line]) -> io::Result<usize> {
        let name = match title(lines) {
            Title::Words(name) => name,
            Title::Picture => "图片",
            Title::Empty => "",
        };
        let name = file_name(name, "笔记");
        self.new_one(&name, |folder, name| folder.write(dir, name, lines))
    }

    fn write(&self, dir: &Path, name: &str, lines: &[Line]) -> io::Result<usize> {
        let note = markdown(lines, name);
        let file = self.path.join(format!("{name}.md"));
        let mut to = create(&file)?;
        let beside = self.path.join(name);
        let (mut made, mut beside_made) = (Vec::new(), false);
        let mut write = || {
            to.write_all(note.text.as_bytes())?;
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
                let path = beside.join(name);
                let mut to = create(&path)?;
                made.push(path);
                to.write_all(&bytes)?;
            }
            Ok(missing)
        };
        let written = write();
        drop(to);
        if written.is_err() {
            // Only what was made here: half a note is no export of it.
            for path in made.iter().chain([&file]) {
                let _ = fs::remove_file(path);
            }
            if beside_made {
                let _ = fs::remove_dir(&beside);
            }
        }
        written
    }

    /// Makes something under a free name, and under the next one when that was taken meanwhile.
    fn new_one<T>(
        &mut self,
        name: &str,
        make: impl Fn(&Folder, &str) -> io::Result<T>,
    ) -> io::Result<T> {
        let mut tries = 0;
        loop {
            let name = self.free(name);
            tries += 1;
            match make(self, &name) {
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists && tries < TRIES => {}
                made => return made,
            }
        }
    }
}

fn create(path: &Path) -> io::Result<fs::File> {
    OpenOptions::new().write(true).create_new(true).open(path)
}
