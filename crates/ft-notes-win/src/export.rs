//! Notes as Markdown files in a folder that the user chose (REQ-1137). Nothing that is there is written over: every file and
//! folder is made new, under a name that is free.

use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use ft_notes_core::export::{file_name, free_name_from, markdown};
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
    /// For each repeated base, in its original case, every earlier bare name is in `taken`.
    next: HashMap<String, u64>,
}

impl Folder {
    fn new(path: PathBuf) -> Folder {
        // One that cannot be listed can perhaps be written to: the files are made new in any case.
        let there = fs::read_dir(&path).into_iter().flatten().flatten();
        let names = there.map(|e| e.file_name().to_string_lossy().to_lowercase());
        let taken = names.collect();
        Folder {
            path,
            taken,
            next: HashMap::new(),
        }
    }

    /// A name of which there is neither a file `<name>.md` nor anything called `<name>`. It is given once.
    fn free(&mut self, name: &str) -> String {
        let there = |name: &str| fs::symlink_metadata(self.path.join(name)).is_ok();
        let reserved = |n: &str| self.taken.contains(&n.to_lowercase());
        let first = self.next.get(name).copied().unwrap_or(1);
        let mut next = first;
        let chosen = free_name_from(name, first, |number, n| {
            let bare = reserved(n);
            let occupied = bare || there(n) || {
                let file = format!("{n}.md");
                reserved(&file) || there(&file)
            };
            // A disk entry can disappear. Even when only the .md is reserved, probe the bare name again.
            if number == next && (bare || !occupied) {
                next += 1;
            }
            occupied
        });
        self.taken.insert(chosen.to_lowercase());
        self.taken.insert(format!("{chosen}.md").to_lowercase());
        // A single use of a free base needs no cache entry.
        if next > 2 && next != first {
            self.next.insert(name.to_owned(), next);
        }
        chosen
    }

    /// Makes a new folder in this one.
    fn folder(&mut self, name: &str) -> Result<Folder, Failed> {
        let name = file_name(name, "文件夹");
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
            Title::Picture => "图片",
            Title::Empty => "",
        };
        let name = file_name(name, "笔记");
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

#[cfg(test)]
mod tests {
    use super::*;
    use ft_notes_core::export::free_name;

    fn empty_folder(case: &str) -> Folder {
        let path = std::env::temp_dir().join(format!("ft-names-{case}-{}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Folder::new(path)
    }

    #[test]
    fn matches_a_fresh_search_for_each_title() {
        let mut folder = empty_folder("titles");
        folder
            .taken
            .extend(["plan (3)".into(), "plan (5).md".into()]);
        let mut taken = folder.taken.clone();
        let titles = [
            "Plan", "Plan", "PLAN", "Plan (2)", "plan.md", "İ", "i\u{307}", "会议", "会议",
        ];
        for base in titles.into_iter().cycle().take(500) {
            let expected = free_name(base, |n| {
                taken.contains(&n.to_lowercase())
                    || taken.contains(&format!("{n}.md").to_lowercase())
            });
            assert_eq!(folder.free(base), expected);
            taken.insert(expected.to_lowercase());
            taken.insert(format!("{expected}.md").to_lowercase());
        }
        assert_eq!(folder.taken, taken);
        assert_eq!(folder.next["Plan"], 5);
        fs::remove_dir(folder.path).unwrap();
    }

    #[test]
    fn entries_seen_only_on_disk_can_disappear() {
        let mut folder = empty_folder("changes");
        assert_eq!(folder.free("A"), "A");
        assert_eq!(folder.free("A"), "A (2)");
        let bare = folder.path.join("A (3)");
        let file = folder.path.join("A (4).md");
        fs::create_dir(&bare).unwrap();
        fs::write(&file, "other").unwrap();
        assert_eq!(folder.free("A"), "A (5)");
        fs::remove_file(&file).unwrap();
        assert_eq!(folder.free("A"), "A (4)");
        fs::remove_dir(&bare).unwrap();
        assert_eq!(folder.free("A"), "A (3)");
        assert_eq!(folder.free("A"), "A (6)");
        fs::remove_dir(folder.path).unwrap();
    }

    #[test]
    fn a_competing_create_keeps_its_file_and_retries_are_bounded() {
        let mut folder = empty_folder("race");
        let result = folder.new_one("A", |folder, name| {
            let file = folder.path.join(format!("{name}.md"));
            if name == "A" {
                fs::write(&file, "other")?;
            }
            write_new(file, b"ours", &mut Vec::new())?;
            Ok(())
        });
        assert!(result.is_ok());
        assert_eq!(fs::read(folder.path.join("A.md")).unwrap(), b"other");
        assert_eq!(fs::read(folder.path.join("A (2).md")).unwrap(), b"ours");
        let attempts = std::cell::Cell::new(0);
        for (kind, left, count) in [
            (io::ErrorKind::AlreadyExists, false, TRIES),
            (io::ErrorKind::AlreadyExists, true, 1),
            (io::ErrorKind::PermissionDenied, false, 1),
        ] {
            attempts.set(0);
            let failed = folder
                .new_one::<()>("A", |_, _| {
                    attempts.set(attempts.get() + 1);
                    Err(Failed { kind, left })
                })
                .unwrap_err();
            assert_eq!(
                (failed.kind, failed.left, attempts.get()),
                (kind, left, count)
            );
        }
        fs::remove_dir_all(folder.path).unwrap();
    }
}
