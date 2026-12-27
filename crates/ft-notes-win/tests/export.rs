//! REQ-1137 and K-1113 on a real disk, each test in a folder of its own.

use std::fs;
use std::io::{Cursor, ErrorKind};
use std::path::{Path, PathBuf};

use ft_notes_core::note::{Body, Line, LineId, Mark, Picture, Style};
use ft_notes_win::export::{export, Exported, Part};
use ft_notes_win::files::Files;
use ft_notes_win::picture::check;

struct Scratch(PathBuf);

impl Scratch {
    /// A folder with the notes' own folder `notes`, and `out`, which is exported to.
    fn new(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("ft-export-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("out")).unwrap();
        Scratch(dir)
    }

    fn notes(&self) -> PathBuf {
        self.0.join("notes")
    }

    fn out(&self) -> PathBuf {
        self.0.join("out")
    }

    /// Everything in `out`, folders with a `/` after them.
    fn tree(&self) -> Vec<String> {
        fn walk(dir: &Path, before: &str, into: &mut Vec<String>) {
            for entry in fs::read_dir(dir).unwrap() {
                let entry = entry.unwrap();
                let name = format!("{before}{}", entry.file_name().into_string().unwrap());
                if entry.file_type().unwrap().is_dir() {
                    into.push(format!("{name}/"));
                    walk(&entry.path(), &format!("{name}/"), into);
                } else {
                    into.push(name);
                }
            }
        }
        let mut tree = Vec::new();
        walk(&self.out(), "", &mut tree);
        tree.sort();
        tree
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.out().join(name)).unwrap()
    }

    /// Keeps a copy of a small picture, and gives what a note has of it.
    fn picture(&self, shade: u8) -> (Picture, Vec<u8>) {
        let mut out = Cursor::new(Vec::new());
        let image = image::GrayImage::from_pixel(3, 2, image::Luma([shade]));
        image.write_to(&mut out, image::ImageFormat::Png).unwrap();
        let bytes = out.into_inner();
        let picture = check(&bytes).unwrap();
        let files = Files::open(&self.notes()).0;
        files.add_picture(&picture, &bytes).unwrap();
        (picture, bytes)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn line(mark: Mark, text: &str) -> Line {
    Line::new(LineId([1; 16]), mark, text)
}

fn body(text: &str) -> Vec<Line> {
    vec![line(Mark::BODY, text)]
}

fn picture_line(picture: Picture) -> Line {
    Line {
        id: LineId([2; 16]),
        body: Body::Picture(picture),
        rival: None,
    }
}

fn part(folder: Option<&str>, notes: Vec<Vec<Line>>) -> Part {
    Part {
        folder: folder.map(str::to_owned),
        notes,
    }
}

fn all(notes: usize) -> Exported {
    Exported {
        notes,
        ..Exported::default()
    }
}

#[test]
fn k_1113_everything_is_exported_by_folder() {
    let dir = Scratch::new("all");
    let (picture, bytes) = dir.picture(9);
    let done = Mark {
        style: Style::Todo,
        done: true,
    };
    let list = vec![
        line(Mark::new(Style::Heading), "购物"),
        line(Mark::new(Style::Item), "牛奶"),
        line(done, "面包"),
        picture_line(picture),
        picture_line(picture),
    ];
    let parts = [
        part(Some("未分类"), vec![body("a/b"), body("A/B")]),
        part(Some("家"), vec![list, vec![picture_line(picture)]]),
    ];
    let to = |n| export(&dir.notes(), &dir.out(), n, &parts);
    assert_eq!(to(Some("FinalTools 笔记")), all(4));
    let tree = [
        "FinalTools 笔记/",
        "FinalTools 笔记/家/",
        "FinalTools 笔记/家/图片.md",
        "FinalTools 笔记/家/图片/",
        "FinalTools 笔记/家/图片/1.png",
        "FinalTools 笔记/家/购物.md",
        "FinalTools 笔记/家/购物/",
        "FinalTools 笔记/家/购物/1.png",
        "FinalTools 笔记/未分类/",
        "FinalTools 笔记/未分类/A B (2).md",
        "FinalTools 笔记/未分类/a b.md",
    ];
    assert_eq!(dir.tree(), tree);
    let link = "![](<购物/1.png>)";
    assert_eq!(
        dir.read("FinalTools 笔记/家/购物.md"),
        format!("# 购物\n- 牛奶\n- [x] 面包\n\n{link}\n\n{link}\n")
    );
    let copy = dir.out().join("FinalTools 笔记/家/购物/1.png");
    assert!(fs::read(copy).unwrap() == bytes);

    // Again: all of it stands beside what is there.
    assert_eq!(to(Some("FinalTools 笔记")), all(4));
    let tree = dir.tree();
    assert_eq!(tree.len(), 22);
    assert!(tree.contains(&"FinalTools 笔记 (2)/家/购物.md".to_owned()));
}

/// Neither the file nor the folder for its pictures may be there, whatever the case it is written in.
#[test]
fn nothing_is_written_over() {
    let dir = Scratch::new("over");
    let (picture, _) = dir.picture(1);
    fs::write(dir.out().join("Plan.md"), "mine").unwrap();
    fs::create_dir(dir.out().join("plan (2)")).unwrap();
    let mut note = body("plan");
    note.push(picture_line(picture));
    let done = export(&dir.notes(), &dir.out(), None, &[part(None, vec![note])]);
    assert_eq!(done, all(1));
    let tree = [
        "Plan.md",
        "plan (2)/",
        "plan (3).md",
        "plan (3)/",
        "plan (3)/1.png",
    ];
    assert_eq!(dir.tree(), tree);
    assert_eq!(dir.read("Plan.md"), "mine");
    assert!(dir.read("plan (3).md").contains("](<plan (3)/1.png>)"));
}

/// The folder may hold files but no folders, and nothing in it can be deleted: a note whose pictures cannot be written is not
/// there at all.
#[test]
fn a_note_does_not_come_without_its_pictures() {
    let dir = Scratch::new("denied");
    let (picture, _) = dir.picture(1);
    let me = std::env::var("USERNAME").unwrap();
    let icacls = |change: &str, rule: &str| {
        let mut run = std::process::Command::new("icacls");
        let done = run.arg(dir.out()).args([change, rule]).output().unwrap();
        assert!(done.status.success());
    };
    icacls("/deny", &format!("{me}:(OI)(CI)(AD,DE,DC)"));
    let mut note = body("图");
    note.push(picture_line(picture));
    let parts = [part(None, vec![body("一"), note, body("二")])];
    let done = export(&dir.notes(), &dir.out(), None, &parts);
    let tree = dir.tree();
    icacls("/remove:d", &me);
    let stopped = Some(ErrorKind::PermissionDenied);
    assert_eq!(done, Exported { stopped, ..all(1) });
    assert_eq!(tree, ["一.md"]);
}

/// REQ-1122: the rest of the note is exported.
#[test]
fn a_picture_that_is_gone_is_counted() {
    let dir = Scratch::new("gone");
    let (kept, _) = dir.picture(1);
    let (gone, _) = dir.picture(2);
    let copy = format!("{}.png", gone.sha256);
    fs::remove_file(dir.notes().join("pictures").join(copy)).unwrap();
    let mut note = body("图");
    note.extend([picture_line(gone), picture_line(kept)]);
    let only = vec![picture_line(gone)];
    let parts = [part(Some("a"), vec![note]), part(Some("b"), vec![only])];
    let done = export(&dir.notes(), &dir.out(), None, &parts);
    assert_eq!(
        done,
        Exported {
            missing: 2,
            ..all(2)
        }
    );
    assert_eq!(
        dir.tree(),
        ["a/", "a/图.md", "a/图/", "a/图/2.png", "b/", "b/图片.md"]
    );
}

#[test]
fn a_folder_that_is_gone_ends_it() {
    let dir = Scratch::new("ends");
    let to = dir.out().join("none");
    let done = export(&dir.notes(), &to, None, &[part(None, vec![body("a")])]);
    assert_eq!((done.notes, done.stopped), (0, Some(ErrorKind::NotFound)));
    assert!(dir.tree().is_empty());
}

/// The names that this export took are remembered, so that not every note asks the disk for all of them.
#[test]
fn many_notes_of_one_name() {
    let dir = Scratch::new("many");
    let notes = vec![body("会议"); 300];
    assert_eq!(
        export(&dir.notes(), &dir.out(), None, &[part(None, notes)]),
        all(300)
    );
    assert_eq!(dir.tree().len(), 300);
}
