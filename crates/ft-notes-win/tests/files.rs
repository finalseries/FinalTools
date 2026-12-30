//! The notes on a real disk (specs/11-notes.md, chapter 3), each test in a folder of its own.

use std::collections::HashSet;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use ft_clip_core::content::{Alpha, ImageBody};
use ft_clip_core::dib::{self, Form};
use ft_notes_core::file::{write_folders, write_note};
use ft_notes_core::library::{Folder, Place};
use ft_notes_core::note::{
    Digest, FolderId, Format, Head, Line, LineId, Mark, NoteId, Picture, Source,
};
use ft_notes_core::notes::{Job, Notes, Now};
use ft_notes_win::files::{
    picture_dib, picture_pixels, read_picture, save_picture_as, Files, Unusable,
};
use ft_notes_win::intake::Taken;
use ft_notes_win::keeper::{Keeper, Told};
use ft_notes_win::picture::{check, Refused, FILE_LIMIT};
use ft_notes_win::random_id;
use image::{DynamicImage, ImageFormat, RgbaImage};

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("ft-notes-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }

    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(&self.0)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

impl std::ops::Deref for Scratch {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn head(n: u8) -> Head {
    Head {
        id: NoteId([n; 16]),
        folder: None,
        pinned: false,
        created: 1,
        modified: 1,
        trashed: None,
        with_folder: false,
    }
}

fn words(text: &str) -> Vec<Line> {
    vec![Line::new(LineId([1; 16]), Mark::BODY, text)]
}

fn note(n: u8, text: &str) -> Job {
    Job::WriteNote {
        id: NoteId([n; 16]),
        text: write_note(&head(n), &words(text)),
    }
}

fn path(dir: &Path, n: u8) -> PathBuf {
    dir.join(format!("{}.json", NoteId([n; 16])))
}

fn texts(dir: &Path) -> Vec<String> {
    let mut notes = Files::open(dir).1.notes;
    notes.sort_by_key(|(h, _)| h.id);
    let text = |(_, lines): &(Head, Vec<Line>)| lines[0].words().unwrap().text.clone();
    notes.iter().map(text).collect()
}

fn encoded(format: ImageFormat, width: u32, height: u32, shade: u8) -> Vec<u8> {
    let picture = RgbaImage::from_fn(width, height, |x, y| {
        image::Rgba([shade, x as u8, y as u8, 255])
    });
    let mut out = Cursor::new(Vec::new());
    let picture = DynamicImage::ImageRgba8(picture);
    match format {
        ImageFormat::Jpeg => picture.to_rgb8().write_to(&mut out, format).unwrap(),
        _ => picture.write_to(&mut out, format).unwrap(),
    }
    out.into_inner()
}

/// Opens a file as a program does that lets no other one near it.
fn hold(path: &Path) -> fs::File {
    use std::os::windows::fs::OpenOptionsExt as _;
    let mut options = fs::OpenOptions::new();
    options.read(true).share_mode(0).open(path).unwrap()
}

// ---- Files ----

#[test]
fn notes_and_folders_come_back_as_they_were() {
    let dir = Scratch::new("back");
    // A folder that is not there yet, below another one that is not.
    let dir = Scratch(dir.join("data").join("notes"));
    let (mut files, loaded) = Files::open(&dir);
    assert!(loaded.notes.is_empty() && loaded.unusable.is_empty());
    assert!(loaded.folders.unwrap().is_empty());
    let folders = [Folder {
        id: FolderId([7; 16]),
        name: "工作".into(),
        also: vec![],
    }];
    files.run(&note(1, "一")).unwrap();
    files.run(&note(2, "two")).unwrap();
    files.run(&note(1, "一二")).unwrap();
    let text = write_folders(&folders);
    files.run(&Job::WriteFolders { text }).unwrap();
    assert_eq!(texts(&dir), ["一二", "two"]);
    assert!(Files::open(&dir).1.folders.unwrap() == folders);
    files.run(&Job::DeleteNote(NoteId([1; 16]))).unwrap();
    files.run(&Job::DeleteNote(NoteId([1; 16]))).unwrap();
    assert_eq!(texts(&dir), ["two"]);
    assert_eq!(dir.names().len(), 2, "nothing else is left");
}

#[test]
fn k_1110_a_note_that_cannot_be_read_stays_and_the_others_work() {
    let dir = Scratch::new("unusable");
    let (mut files, _) = Files::open(&dir);
    for n in 1..=5 {
        files.run(&note(n, "text")).unwrap();
    }
    let newer = fs::read_to_string(path(&dir, 2)).unwrap();
    let newer = newer.replacen("\"v\":1", "\"v\":3", 1);
    fs::write(path(&dir, 1), b"\xff\xfe garbage").unwrap();
    fs::write(path(&dir, 2), &newer).unwrap();
    // The file of another note under this name.
    fs::copy(path(&dir, 5), path(&dir, 3)).unwrap();
    fs::remove_file(path(&dir, 4)).unwrap();
    fs::create_dir(path(&dir, 4)).unwrap();
    let before: Vec<Option<Vec<u8>>> = (1..=5).map(|n| fs::read(path(&dir, n)).ok()).collect();

    let (mut files, loaded) = Files::open(&dir);
    assert_eq!(loaded.notes.len(), 1);
    let mut unusable = loaded.unusable;
    unusable.sort();
    assert_eq!(
        unusable,
        [
            (path(&dir, 1), Unusable::Damaged),
            (path(&dir, 2), Unusable::Newer),
            (path(&dir, 3), Unusable::Damaged),
            (path(&dir, 4), Unusable::NoAccess),
        ]
    );
    for n in 1..=4 {
        assert!(files.run(&note(n, "new")).is_err());
        assert!(files.run(&Job::DeleteNote(NoteId([n; 16]))).is_err());
    }
    let after: Vec<Option<Vec<u8>>> = (1..=5).map(|n| fs::read(path(&dir, n)).ok()).collect();
    assert!(before == after);
}

#[test]
fn folders_that_cannot_be_read_are_kept() {
    let dir = Scratch::new("folders");
    let file = dir.join("folders.json");
    let text = write_folders(&[]);
    // Damaged: kept under another name when new ones are written, not before.
    fs::write(&file, "{").unwrap();
    let (mut files, loaded) = Files::open(&dir);
    assert_eq!(loaded.unusable, [(file.clone(), Unusable::Damaged)]);
    assert_eq!(fs::read_to_string(&file).unwrap(), "{");
    files
        .run(&Job::WriteFolders { text: text.clone() })
        .unwrap();
    files
        .run(&Job::WriteFolders { text: text.clone() })
        .unwrap();
    let names = dir.names();
    assert_eq!((names.len(), names[0].as_str()), (2, "folders.json"));
    assert_eq!(fs::read_to_string(dir.join(&names[1])).unwrap(), "{");
    assert_eq!(fs::read_to_string(&file).unwrap(), text);
    // Damaged, and another program holds it when folders are written: nothing is lost by the next try.
    fs::write(&file, "[").unwrap();
    let (mut files, _) = Files::open(&dir);
    let held = hold(&file);
    let write = Job::WriteFolders { text: text.clone() };
    assert!(files.run(&write).is_err());
    drop(held);
    assert_eq!(fs::read_to_string(&file).unwrap(), "[");
    files.run(&write).unwrap();
    assert_eq!(dir.names().len(), 3);
    // Of a newer version: it stays under its name.
    let newer = text.replacen("\"v\":1", "\"v\":9", 1);
    fs::write(&file, &newer).unwrap();
    let (mut files, loaded) = Files::open(&dir);
    assert!(loaded.folders.is_none());
    assert_eq!(loaded.unusable, [(file.clone(), Unusable::Newer)]);
    assert!(files.run(&Job::WriteFolders { text }).is_err());
    assert_eq!(fs::read_to_string(&file).unwrap(), newer);
}

#[test]
fn half_a_file_from_an_ended_program_is_removed_and_nothing_else_is() {
    let dir = Scratch::new("half");
    let (mut files, _) = Files::open(&dir);
    files.run(&note(1, "whole")).unwrap();
    let half = path(&dir, 1).with_extension("json.tmp");
    fs::write(&half, "{\"v\":1,\"da").unwrap();
    fs::write(dir.join("folders.json.tmp"), "").unwrap();
    let others = ["mine.tmp", "mine.json", "notes.txt"];
    others
        .iter()
        .for_each(|n| fs::write(dir.join(n), "x").unwrap());
    assert_eq!(texts(&dir), ["whole"]);
    assert!(!half.exists() && !dir.join("folders.json.tmp").exists());
    assert!(others.iter().all(|n| dir.join(n).exists()));
}

#[test]
fn a_file_that_cannot_be_written_leaves_the_old_one() {
    let dir = Scratch::new("fail");
    let (mut files, _) = Files::open(&dir);
    files.run(&note(1, "old")).unwrap();
    // Another program has it open and lets nobody replace it.
    let held = hold(&path(&dir, 1));
    assert!(files.run(&note(1, "new")).is_err());
    drop(held);
    assert_eq!(texts(&dir), ["old"]);
    assert_eq!(dir.names().len(), 1, "no half file is left");
    files.run(&note(1, "new")).unwrap();
    assert_eq!(texts(&dir), ["new"]);
}

/// A virus scanner or a backup reads each file as soon as it changes. It never sees half a file, and it is no reason for
/// a note not to be saved.
#[test]
fn a_file_is_replaced_whole_while_another_program_reads_it() {
    let dir = Scratch::new("read");
    let (mut files, _) = Files::open(&dir);
    let long = "a ".repeat(20_000);
    files.run(&note(1, &long)).unwrap();
    let stop = AtomicBool::new(false);
    std::thread::scope(|s| {
        let reader = s.spawn(|| {
            let mut whole = 0;
            while !stop.load(Ordering::Relaxed) {
                // It may be refused at the very moment of the change.
                if let Ok(bytes) = fs::read(path(&dir, 1)) {
                    assert_eq!(bytes.last(), Some(&b'}'));
                    whole += 1;
                }
            }
            whole
        });
        let failed = (0..200).filter(|_| files.run(&note(1, &long)).is_err());
        let failed = failed.count();
        stop.store(true, Ordering::Relaxed);
        assert!(reader.join().unwrap() > 0);
        assert_eq!(failed, 0);
    });
}

// ---- Ended at any moment ----

const WRITER: &str = "FT_NOTES_TEST_WRITER";

/// K-1102 and SAFE-1101: a process that writes without a pause is ended again and again, and whatever is on the disk
/// then is whole.
#[test]
fn safe_1101_a_program_ended_while_it_writes_leaves_whole_files() {
    if let Some(dir) = std::env::var_os(WRITER) {
        let (mut files, _) = Files::open(Path::new(&dir));
        for i in 0..=u32::MAX {
            let text = format!("{i} ").repeat(20_000);
            files.run(&note((i % 3) as u8, &text)).unwrap();
        }
    }
    // Four writers at a time, each with a folder of its own. A panic in one fails the test.
    std::thread::scope(|s| {
        for part in 0..4 {
            s.spawn(move || end_writers(part, (part..24).step_by(4)));
        }
    });
}

fn end_writers(part: u64, rounds: impl Iterator<Item = u64>) {
    let dir = Scratch::new(&format!("ended-{part}"));
    for round in rounds {
        let name = "safe_1101_a_program_ended_while_it_writes_leaves_whole_files";
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", name])
            .env(WRITER, &*dir)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        // Until it writes, and then up to 23 ms more.
        let begun = Instant::now();
        let stamp = || fs::metadata(path(&dir, 0)).and_then(|m| m.modified()).ok();
        let old = stamp();
        while stamp() == old && begun.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(1));
        }
        std::thread::sleep(Duration::from_millis(round));
        assert!(child.try_wait().unwrap().is_none(), "it still writes");
        child.kill().unwrap();
        child.wait().unwrap();
        let (_, loaded) = Files::open(&dir);
        assert!(loaded.unusable.is_empty(), "round {round}");
        assert!(!loaded.notes.is_empty(), "it did write");
        for (_, lines) in &loaded.notes {
            let text = &lines[0].words().unwrap().text;
            let first = text.split(' ').next().unwrap();
            assert!(text.split_terminator(' ').all(|n| n == first));
            assert_eq!(text.split_terminator(' ').count(), 20_000);
        }
    }
}

// ---- Pictures ----

#[test]
fn req_1117_the_five_formats_and_nothing_else() {
    let formats = [
        (ImageFormat::Png, Format::Png),
        (ImageFormat::Jpeg, Format::Jpeg),
        (ImageFormat::WebP, Format::Webp),
        (ImageFormat::Gif, Format::Gif),
        (ImageFormat::Bmp, Format::Bmp),
    ];
    for (as_file, format) in formats {
        let bytes = encoded(as_file, 40, 30, 9);
        let picture = check(&bytes).unwrap();
        assert_eq!(
            (picture.format, picture.width, picture.height),
            (format, 40, 30)
        );
        let half = check(&bytes[..12]);
        assert!(half.is_err(), "{format:?}");
    }
    // A `.bmp` file may have a gap before its pixels, and its header says how long that is.
    let red = RgbaImage::from_pixel(4, 2, image::Rgba([255, 0, 0, 255]));
    let mut bmp = Cursor::new(Vec::new());
    let red = DynamicImage::ImageRgba8(red).into_rgb8();
    red.write_to(&mut bmp, ImageFormat::Bmp).unwrap();
    let mut bmp = bmp.into_inner();
    let begin = u32::from_le_bytes(bmp[10..14].try_into().unwrap());
    bmp[10..14].copy_from_slice(&(begin + 64).to_le_bytes());
    bmp.splice(begin as usize..begin as usize, [0; 64]);
    let dir = Scratch::new("gap");
    let run = Running::start(&dir);
    fs::write(dir.join("gap.bmp"), &bmp).unwrap();
    let taken = run.take_in(vec![Source::File(dir.join("gap.bmp"))]);
    let shown = picture_pixels(&dir, &taken.pictures[0]).unwrap();
    assert!(shown.pixels().all(|p| p.0 == [255, 0, 0, 255]));

    assert_eq!(check(b"just some text"), Err(Refused::Unsupported));
    assert_eq!(check(b""), Err(Refused::Unsupported));
    let svg = b"<svg xmlns='http://www.w3.org/2000/svg'/>";
    assert_eq!(check(svg), Err(Refused::Unsupported));
}

/// The left half is black and the right half is white, or was before the camera was turned.
fn photo_on_its_side() -> Vec<u8> {
    let halves = image::GrayImage::from_fn(40, 30, |x, _| image::Luma([255 * u8::from(x >= 20)]));
    let mut jpeg = Cursor::new(Vec::new());
    halves.write_to(&mut jpeg, ImageFormat::Jpeg).unwrap();
    let jpeg = jpeg.into_inner();
    // An Exif block with orientation 6, right after the start of the file.
    let mut turned = jpeg[..2].to_vec();
    turned.extend(
        b"\xff\xe1\x00\x22Exif\0\0MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0",
    );
    turned.extend(&jpeg[2..]);
    turned
}

#[test]
fn a_photo_taken_on_its_side_is_shown_upright() {
    let dir = Scratch::new("photo");
    let bytes = photo_on_its_side();
    let picture = check(&bytes).unwrap();
    assert_eq!((picture.width, picture.height), (30, 40));
    Files::open(&dir).0.add_picture(&picture, &bytes).unwrap();
    let shown = picture_pixels(&dir, &picture).unwrap();
    assert_eq!(shown.dimensions(), (30, 40));
    // A quarter turn to the right: what was on the left is at the top.
    let shade = |x, y| shown.get_pixel(x, y).0;
    assert!(shade(3, 3)[0] < 50 && shade(26, 3)[0] < 50);
    assert!(shade(3, 36)[0] > 200 && shade(26, 36)[0] > 200);
    // REQ-1122: a note that says something else of it.
    let other = Picture {
        width: 40,
        height: 30,
        ..picture
    };
    assert!(picture_pixels(&dir, &other).is_none());
}

#[test]
fn req_1117_only_the_first_image_of_an_animation_is_shown() {
    let dir = Scratch::new("gif");
    let mut bytes = Vec::new();
    let mut encoder = image::codecs::gif::GifEncoder::new(&mut bytes);
    for shade in [0, 255] {
        let image = RgbaImage::from_pixel(4, 3, image::Rgba([shade, shade, shade, 255]));
        encoder.encode_frame(image::Frame::new(image)).unwrap();
    }
    drop(encoder);
    let picture = check(&bytes).unwrap();
    Files::open(&dir).0.add_picture(&picture, &bytes).unwrap();
    let shown = picture_pixels(&dir, &picture).unwrap();
    assert!(shown.pixels().all(|p| p.0 == [0, 0, 0, 255]));
}

/// REQ-1120: other programs do not go by the transparency of a bitmap on the clipboard.
#[test]
fn a_picture_for_the_clipboard_has_white_where_it_was_transparent() {
    let dir = Scratch::new("dib");
    let colours = [
        [255, 0, 0, 255],
        [0, 0, 0, 0],
        [0, 0, 255, 0],
        [0, 0, 0, 128],
    ];
    let image = RgbaImage::from_fn(4, 1, |x, _| image::Rgba(colours[x as usize]));
    let mut png = Cursor::new(Vec::new());
    image.write_to(&mut png, ImageFormat::Png).unwrap();
    let png = png.into_inner();
    let picture = check(&png).unwrap();
    Files::open(&dir).0.add_picture(&picture, &png).unwrap();
    let bitmap = picture_dib(&dir, &picture).unwrap();
    let back = ft_clip_core::dib::read(&bitmap, u64::MAX).unwrap();
    assert_eq!((back.width(), back.height()), (4, 1));
    let pixels: Vec<&[u8]> = back.pixels().chunks(4).map(|p| &p[..3]).collect();
    // Blue, green, red.
    assert_eq!(
        pixels,
        [
            [0, 0, 255],
            [255, 255, 255],
            [255, 255, 255],
            [127, 127, 127]
        ]
    );
    let gone = Picture {
        sha256: ft_notes_core::note::Digest([1; 32]),
        ..picture
    };
    assert!(picture_dib(&dir, &gone).is_none());
}

#[test]
fn req_1120_the_file_is_saved_elsewhere() {
    let dir = Scratch::new("save-as");
    let picture = add(&Files::open(&dir).0, 1);
    let other = dir.join("other");
    fs::create_dir(&other).unwrap();
    let to = other.join("图片.png");
    fs::write(&to, "old").unwrap();
    save_picture_as(&dir, &picture, &to).unwrap();
    assert!(fs::read(&to).unwrap() == read_picture(&dir, &picture).unwrap());
    // One that is in use stays as it was, and nothing is left beside it.
    fs::write(&to, "old").unwrap();
    let held = hold(&to);
    assert!(save_picture_as(&dir, &picture, &to).is_err());
    drop(held);
    assert_eq!(fs::read(&to).unwrap(), b"old");
    assert_eq!(fs::read_dir(&other).unwrap().count(), 1);
    fs::remove_dir_all(dir.join("pictures")).unwrap();
    assert!(save_picture_as(&dir, &picture, &to).is_err());
    assert_eq!(fs::read(&to).unwrap(), b"old");
}

#[test]
fn req_1121_exactly_the_limit_is_accepted() {
    // The size counts 4 bytes for each pixel, also for a grey picture with 1.
    let png = |width, height| {
        let picture = image::GrayImage::new(width, height);
        let mut out = Cursor::new(Vec::new());
        picture.write_to(&mut out, ImageFormat::Png).unwrap();
        out.into_inner()
    };
    assert!(check(&png(4096, 4096)).is_ok());
    assert_eq!(check(&png(4096, 4097)), Err(Refused::TooLarge));
    // Bytes after the end of the picture belong to the file.
    let mut file = encoded(ImageFormat::Png, 4, 4, 1);
    file.resize(FILE_LIMIT, 0);
    assert!(check(&file).is_ok());
    file.push(0);
    assert_eq!(check(&file), Err(Refused::TooLarge));
}

/// SAFE-1106: files damaged in any place are refused or read, and nothing ends the program.
#[test]
fn safe_1106_damaged_pictures_do_no_harm() {
    let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
    let mut below = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 16) as usize % n
    };
    for format in [
        ImageFormat::Png,
        ImageFormat::Jpeg,
        ImageFormat::WebP,
        ImageFormat::Gif,
        ImageFormat::Bmp,
    ] {
        let whole = encoded(format, 24, 18, 5);
        for _ in 0..300 {
            let mut bytes = whole.clone();
            for _ in 0..1 + below(4) {
                let at = below(bytes.len());
                bytes[at] = below(256) as u8;
            }
            bytes.truncate(1 + below(bytes.len() * 2).min(bytes.len() - 1));
            if let Ok(picture) = check(&bytes) {
                assert!(picture.width > 0 && picture.height > 0);
            }
        }
    }
}

#[test]
fn req_1118_the_copy_is_the_file_itself() {
    let dir = Scratch::new("copy");
    let (files, _) = Files::open(&dir);
    let bytes = encoded(ImageFormat::Jpeg, 40, 30, 1);
    let picture = check(&bytes).unwrap();
    assert!(read_picture(&dir, &picture).is_none());
    files.add_picture(&picture, &bytes).unwrap();
    assert!(read_picture(&dir, &picture).unwrap() == bytes);
    let name = format!("{}.jpg", picture.sha256);
    let copy = dir.join("pictures").join(name);
    assert!(fs::read(&copy).unwrap() == bytes);
    assert_eq!(files.size(), bytes.len() as u64);
    // REQ-1122: a damaged copy is not shown, and putting the picture in again repairs it.
    fs::write(&copy, "x").unwrap();
    assert!(read_picture(&dir, &picture).is_none());
    files.add_picture(&picture, &bytes).unwrap();
    assert!(read_picture(&dir, &picture).unwrap() == bytes);
    assert!(files.add_picture(&picture, b"other").is_err());
}

fn add(files: &Files, shade: u8) -> Picture {
    let bytes = encoded(ImageFormat::Png, 4, 4, shade);
    let picture = check(&bytes).unwrap();
    files.add_picture(&picture, &bytes).unwrap();
    picture
}

fn set(pictures: &[Picture]) -> HashSet<Digest> {
    pictures.iter().map(|p| p.sha256).collect()
}

#[test]
fn req_1123_copies_that_nothing_uses_go() {
    let dir = Scratch::new("sweep");
    let (mut files, _) = Files::open(&dir);
    let sweep = |used: &[Picture], chosen: &[Picture]| Job::Sweep {
        used: set(used),
        chosen: set(chosen),
    };
    files.run(&sweep(&[], &[])).unwrap();
    let p: Vec<Picture> = (0..6).map(|n| add(&files, n)).collect();
    let mine = dir.join("pictures").join("mine.png");
    fs::write(&mine, "x").unwrap();
    let there =
        |dir: &Path| -> Vec<bool> { p.iter().map(|p| read_picture(dir, p).is_some()).collect() };
    files.run(&sweep(&p[..5], &[])).unwrap();
    assert_eq!(there(&dir), [true, true, true, true, true, false]);

    // SAFE-1102: two notes that cannot be read, one of them saved again as UTF-16. Any picture may be theirs.
    fs::write(path(&dir, 1), format!("{{ {}", p[1].sha256)).unwrap();
    let wide: Vec<u8> = p[2]
        .sha256
        .to_string()
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    fs::write(path(&dir, 2), wide).unwrap();
    let (mut files, _) = Files::open(&dir);
    files.run(&sweep(&p[..1], &[])).unwrap();
    assert_eq!(there(&dir), [true, true, true, true, true, false]);
    // REQ-1134: what the user deleted for good goes all the same, unless one of those files names it.
    files.run(&sweep(&p[..1], &p[1..4])).unwrap();
    assert_eq!(there(&dir), [true, true, true, false, true, false]);
    // JSON may write any letter as its number, and it is the same name.
    let first = p[4].sha256.to_string();
    let escaped = format!("\\u{:04x}{}", first.as_bytes()[0], &first[1..]);
    fs::write(path(&dir, 1), format!("{{\"v\":3,\"x\":\"{escaped}\"}}")).unwrap();
    files.run(&sweep(&p[..1], &p[4..5])).unwrap();
    assert!(read_picture(&dir, &p[4]).is_some());
    // While the file cannot be looked at, it is not known, and it is tried again.
    fs::write(path(&dir, 1), "{").unwrap();
    let held = hold(&path(&dir, 1));
    assert!(files.run(&sweep(&p[..1], &p[4..5])).is_err());
    assert!(read_picture(&dir, &p[4]).is_some());
    drop(held);
    files.run(&sweep(&p[..1], &p[4..5])).unwrap();
    assert!(read_picture(&dir, &p[4]).is_none());
    // Taken away while the program runs: what the user deletes for good goes. The file may come back, so the rest stays
    // until the next start.
    fs::remove_file(path(&dir, 1)).unwrap();
    fs::remove_file(path(&dir, 2)).unwrap();
    let (gone, stays) = (add(&files, 7), add(&files, 8));
    files.run(&sweep(&p[..1], &[gone])).unwrap();
    assert!(read_picture(&dir, &gone).is_none());
    assert!(read_picture(&dir, &stays).is_some());
    // At the next start the rest goes.
    let (mut files, _) = Files::open(&dir);
    files.run(&sweep(&p[..1], &[])).unwrap();
    assert_eq!(there(&dir), [true, false, false, false, false, false]);
    assert!(read_picture(&dir, &stays).is_none());
    assert!(mine.exists(), "not a file of the program");
}

#[test]
fn sweep_without_a_choice_keeps_whole_pictures_but_clears_our_temps() {
    let dir = Scratch::new("sweep-temp");
    fs::write(path(&dir, 1), "{").unwrap();
    let _held = hold(&path(&dir, 1));
    let (mut files, _) = Files::open(&dir);
    let picture = add(&files, 1);
    let pictures = dir.join("pictures");
    let temp = pictures.join(format!("{}.png.tmp", picture.sha256));
    let other = pictures.join("mine.png.tmp");
    fs::write(&temp, "half").unwrap();
    fs::write(&other, "mine").unwrap();

    files
        .run(&Job::Sweep {
            used: HashSet::new(),
            chosen: HashSet::new(),
        })
        .unwrap();
    assert!(read_picture(&dir, &picture).is_some());
    assert!(!temp.exists());
    assert!(other.exists());
}

#[test]
fn sweep_finds_names_in_damaged_bytes_even_when_another_note_is_locked() {
    let dir = Scratch::new("sweep-bytes");
    let damaged = path(&dir, 1);
    let locked = path(&dir, 2);
    fs::write(&damaged, "{").unwrap();
    fs::write(&locked, "{").unwrap();
    let (mut files, _) = Files::open(&dir);
    let named = add(&files, 1);
    let used = add(&files, 2);
    let unchosen = add(&files, 3);
    let sweep = Job::Sweep {
        used: HashSet::from([used.sha256]),
        chosen: HashSet::from([named.sha256, used.sha256]),
    };
    let held = hold(&locked);
    let name = named.sha256.to_string();
    let escaped = format!("\\u{:04x}{}", name.as_bytes()[0], &name[1..]);
    // A match settles the question even if another file cannot be checked.
    for bytes in [
        format!("0{name}f").into_bytes(),
        [b"\xff".as_slice(), name.as_bytes()].concat(),
        escaped.encode_utf16().flat_map(u16::to_be_bytes).collect(),
    ] {
        fs::write(&damaged, bytes).unwrap();
        files.run(&sweep).unwrap();
        assert!(read_picture(&dir, &named).is_some());
    }
    // A partial name cannot settle it. Retry after the lock is released.
    fs::write(&damaged, &name[1..]).unwrap();
    assert!(files.run(&sweep).is_err());
    assert!(read_picture(&dir, &named).is_some());
    drop(held);
    files.run(&sweep).unwrap();
    assert!(read_picture(&dir, &named).is_none());
    assert!(read_picture(&dir, &used).is_some());
    assert!(read_picture(&dir, &unchosen).is_some());
}

// ---- The thread ----

struct Running {
    notes: Notes,
    keeper: Keeper,
    told: Receiver<Told>,
    begun: Instant,
}

impl Running {
    fn start(dir: &Path) -> Running {
        let (tell, told) = mpsc::channel();
        let keeper = Keeper::start(dir.to_path_buf(), move |t| drop(tell.send(t))).unwrap();
        let begun = Instant::now();
        let mut notes = Notes::new(random_id);
        match told.recv_timeout(Duration::from_secs(20)).unwrap() {
            Told::Loaded(loaded) => {
                notes.load(loaded.folders, loaded.notes, Now { date: 1, tick: 0 })
            }
            _ => panic!("the notes come first"),
        }
        Running {
            notes,
            keeper,
            told,
            begun,
        }
    }

    fn now(&self) -> Now {
        let tick = self.begun.elapsed().as_millis() as u64;
        Now {
            date: 1_000 + tick,
            tick,
        }
    }

    fn take_in(&self, sources: Vec<Source>) -> Taken {
        self.keeper.take_in(5, sources);
        match self.told.recv_timeout(Duration::from_secs(20)).unwrap() {
            Told::Taken(5, taken) => taken,
            _ => panic!("the pictures' answer"),
        }
    }

    /// Does everything there is to do now.
    fn settle(&mut self) {
        loop {
            let jobs = self.notes.jobs(self.now());
            if jobs.is_empty() {
                return;
            }
            jobs.into_iter().for_each(|job| self.keeper.run(job));
            assert!(self.keeper.wait(Duration::from_secs(20)));
            for told in self.told.try_iter().collect::<Vec<_>>() {
                if let Told::Done(task, done) = told {
                    let now = self.now();
                    self.notes.done(task, done, now);
                }
            }
        }
    }
}

#[test]
fn k_1105_a_note_with_a_picture_after_a_restart() {
    let dir = Scratch::new("thread");
    let mut run = Running::start(&dir);
    let id = run.notes.create(None, run.now());
    let bytes = encoded(ImageFormat::Png, 8, 6, 3);
    let picture = check(&bytes).unwrap();
    let original = Scratch::new("thread-original");
    let file = original.join("a.png");
    fs::write(&file, &bytes).unwrap();
    run.notes.picture_arriving();
    let taken = run.take_in(vec![Source::File(file.clone())]);
    assert!(taken.pictures == [picture] && taken.refused.is_empty());
    fs::remove_file(file).unwrap();
    let now = run.now();
    run.notes.edit(id, now, |e| {
        e.type_text("牛奶").unwrap();
        let spot = e.spot();
        e.insert_pictures(spot, vec![picture]).unwrap();
    });
    run.notes.picture_arrived();
    run.notes.close();
    run.settle();
    assert!(run.notes.all_saved());
    drop(run);

    let mut run = Running::start(&dir);
    run.settle();
    assert_eq!(run.notes.lines(id).unwrap()[1].picture(), Some(&picture));
    assert!(read_picture(&dir, &picture).unwrap() == bytes);
    // Deleted for good: nothing of it is left.
    let now = run.now();
    run.notes.trash(&[id], now);
    run.notes.delete(&[id], now);
    run.settle();
    assert_eq!(dir.names(), ["pictures"]);
    assert!(read_picture(&dir, &picture).is_none());
}

#[test]
fn k_1104_the_good_ones_go_in_and_the_others_are_named() {
    let dir = Scratch::new("intake");
    let from = Scratch::new("intake-from");
    let file = |name: &str, bytes: &[u8]| {
        fs::write(from.join(name), bytes).unwrap();
        from.join(name)
    };
    let jpeg = encoded(ImageFormat::Jpeg, 9, 5, 2);
    let png = encoded(ImageFormat::Png, 7, 5, 2);
    // What a file is called says nothing.
    let good = [file("a.jpg", &jpeg), file("b.txt", &png)];
    let long = file("long.png", &png);
    let grown = fs::File::options().write(true).open(&long).unwrap();
    grown.set_len(FILE_LIMIT as u64 + 1).unwrap();
    let bad = [
        (file("c.txt", b"text"), Refused::Unsupported),
        (file("d.jpg", &png[..40]), Refused::Damaged),
        (from.join("gone.png"), Refused::NoAccess),
        (from.to_path_buf(), Refused::Unsupported),
        (long, Refused::TooLarge),
        // SAFE-1104. Nothing is looked for there.
        (r"\\localhost\none\a.png".into(), Refused::Network),
    ];
    let run = Running::start(&dir);
    let paths = [
        &good[0], &bad[0].0, &bad[1].0, &bad[2].0, &bad[3].0, &bad[4].0, &bad[5].0, &good[1],
    ];
    let taken = run.take_in(paths.map(|p| Source::File(p.clone())).into());
    assert!(taken.pictures == [check(&jpeg).unwrap(), check(&png).unwrap()]);
    assert!(taken.refused == bad.map(|(path, why)| (Some(path), why)));
    assert!(read_picture(&dir, &taken.pictures[0]).unwrap() == jpeg);
    assert!(run.take_in(vec![]).pictures.is_empty());
    // A copy that is there needs no work, only its turn.
    let kept = taken.pictures[0];
    let both = vec![Source::File(good[1].clone()), Source::Kept(kept)];
    assert!(run.take_in(both).pictures == [taken.pictures[1], kept]);
    // REQ-1118: no room for the copy.
    fs::remove_dir_all(dir.join("pictures")).unwrap();
    fs::write(dir.join("pictures"), "").unwrap();
    let taken = run.take_in(vec![Source::File(good[0].clone())]);
    assert!(taken.pictures.is_empty());
    assert!(taken.refused == [(Some(good[0].clone()), Refused::NotKept)]);
}

/// A bitmap is on the clipboard without the header of a file. It is read as the clipboard history reads it.
#[test]
fn req_1116_a_picture_from_the_clipboard() {
    let dir = Scratch::new("pasted");
    let run = Running::start(&dir);
    let take = |bytes: Vec<u8>| {
        let taken = run.take_in(vec![Source::Pasted(bytes)]);
        match (&taken.pictures[..], &taken.refused[..]) {
            ([picture], []) => Ok(*picture),
            ([], [(None, why)]) => Err(*why),
            _ => panic!("one answer"),
        }
    };
    let bmp = |bitmap: &[u8]| [&b"BM------------"[..], bitmap].concat();
    let pixels: Vec<u8> = (0..5 * 3 * 4).collect();
    for (form, alpha) in [(Form::Info, Alpha::Padding), (Form::V5, Alpha::Declared)] {
        let body = ImageBody::new(5, 3, pixels.clone(), alpha).unwrap();
        let picture = take(bmp(&dib::write(&body, form).unwrap())).unwrap();
        let size = (picture.format, picture.width, picture.height);
        assert_eq!(size, (Format::Png, 5, 3));
        let mut shown = picture_pixels(&dir, &picture).unwrap().into_raw();
        shown
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .for_each(|p| p.swap(0, 2));
        assert!(shown == body.pixels());
    }
    // One in a format of its own stays as it is. It is no file, so it may be longer than one.
    let mut png = encoded(ImageFormat::Png, 6, 4, 3);
    png.resize(FILE_LIMIT + 1, 0);
    let picture = take(png.clone()).unwrap();
    assert!(read_picture(&dir, &picture).unwrap() == png);

    let body = ImageBody::new(5, 3, pixels, Alpha::Padding).unwrap();
    let mut bitmap = dib::write(&body, Form::Info).unwrap();
    assert_eq!(take(bmp(&bitmap[..50])), Err(Refused::Damaged));
    assert_eq!(take(b"BM".to_vec()), Err(Refused::Damaged));
    assert_eq!(take(b"<svg/>".to_vec()), Err(Refused::Unsupported));
    // 4,096 x 4,097 pixels.
    bitmap[4..12].copy_from_slice(&[0, 16, 0, 0, 1, 16, 0, 0]);
    bitmap.resize(40 + 4096 * 4097 * 4, 0);
    assert_eq!(take(bmp(&bitmap)), Err(Refused::TooLarge));
}

/// The notes are saved, and pictures no note has yet do not hold the program up.
#[test]
fn dropping_the_thread_does_not_wait_for_every_picture() {
    let dir = Scratch::new("drop-pictures");
    let run = Running::start(&dir);
    let png = encoded(ImageFormat::Png, 1200, 1200, 1);
    let many = (0..500).map(|_| Source::Pasted(png.clone())).collect();
    run.keeper.take_in(1, many);
    run.keeper.take_in(2, vec![Source::Pasted(png)]);
    run.keeper.run(note(1, "text"));
    let told = {
        let Running { keeper, told, .. } = run;
        drop(keeper);
        told
    };
    assert_eq!(texts(&dir), ["text"]);
    assert!(!told.iter().any(|t| matches!(t, Told::Taken(..))));
}

#[test]
fn k_1116_what_cannot_be_written_is_known_before_the_program_ends() {
    let dir = Scratch::new("refused");
    let mut run = Running::start(&dir);
    let id = run.notes.add_text("a", run.now()).unwrap();
    // A folder stands where the new file has to be written first.
    let block = dir.join(format!("{id}.json.tmp"));
    fs::create_dir(&block).unwrap();
    run.notes.save_all();
    run.settle();
    assert!(run.notes.failing() && !run.notes.all_saved());
    fs::remove_dir(&block).unwrap();
    run.notes.save_all();
    run.settle();
    assert!(!run.notes.failing() && run.notes.all_saved());
    assert_eq!(texts(&dir), ["a"]);
}

#[test]
fn dropping_the_thread_finishes_the_work() {
    let dir = Scratch::new("drop");
    let run = Running::start(&dir);
    for n in 0..50 {
        run.keeper.run(note(n, "text"));
    }
    drop(run);
    assert_eq!(texts(&dir).len(), 50);
}

/// The basis of the performance goals: 1,000 notes of 2,000 characters. It prints the times and only checks the count,
/// since the machine may be busy.
#[test]
fn a_thousand_notes_are_read() {
    let dir = Scratch::new("many");
    let text = "记下一件事，之后能很快找回来。a ".repeat(118);
    for n in 0..1_000_u32 {
        let id = NoteId(u128::from(n).to_be_bytes());
        let lines: Vec<Line> = (0..20_u32)
            .map(|i| {
                let part: String = text.chars().skip(i as usize * 100).take(100).collect();
                Line::new(LineId(u128::from(i).to_be_bytes()), Mark::BODY, part)
            })
            .collect();
        let head = Head { id, ..head(0) };
        fs::write(dir.join(format!("{id}.json")), write_note(&head, &lines)).unwrap();
    }
    let begun = Instant::now();
    let (_, loaded) = Files::open(&dir);
    println!("read in {:?}", begun.elapsed());
    assert_eq!(loaded.notes.len(), 1_000);
    let mut notes = Notes::new(random_id);
    let begun = Instant::now();
    notes.load(loaded.folders, loaded.notes, Now { date: 1, tick: 0 });
    println!("loaded in {:?}", begun.elapsed());
    assert_eq!(notes.library().list(Place::All).len(), 1_000);
}
