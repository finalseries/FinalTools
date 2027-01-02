use super::*;
use ft_shot_core::{
    output::{LocalTime, NameSource},
    settings::Format,
};
use std::{
    path::PathBuf,
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

pub(super) struct Sandbox(pub(super) PathBuf);

impl Sandbox {
    pub(super) fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        loop {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let path =
                std::env::temp_dir().join(format!("ft-save-test-{}-{id}", std::process::id()));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("test directory: {e}"),
            }
        }
    }

    /// How many entries stay. A file that goes with its handle is listed for a
    /// moment longer while another program, such as a virus scanner, has it
    /// open. Until then it cannot be opened, as a file that was left can.
    pub(super) fn count(&self) -> usize {
        let until = Instant::now() + Duration::from_secs(2);
        loop {
            let paths = fs::read_dir(&self.0).unwrap().map(|e| e.unwrap().path());
            let paths: Vec<_> = paths.collect();
            let going = paths.iter().any(|p| {
                let opened = File::open(p).map_err(|e| e.kind());
                let gone = [io::ErrorKind::PermissionDenied, io::ErrorKind::NotFound];
                !p.is_dir() && opened.is_err_and(|e| gone.contains(&e))
            });
            if !going || Instant::now() >= until {
                return paths.len();
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

/// A disk with links needs nothing else.
pub(super) struct Linked;

impl Disk for Linked {
    fn links(&self, _: &File) -> bool {
        true
    }
    fn mark_deleted(&self, _: &File, _: bool) -> io::Result<()> {
        panic!("not needed")
    }
    fn rename_new(&self, _: &File, _: &Path) -> io::Result<()> {
        panic!("not needed")
    }
    fn discard(&self, _: File, _: &Path) {
        panic!("not needed")
    }
}

/// Only keeps the mark, for the tests to look at. What Windows makes of it is
/// tested with the program, which has the real calls.
#[derive(Default)]
struct Unlinked {
    says_so: bool,
    /// How many marks it takes before it refuses them.
    takes_marks: Option<u8>,
    marks: AtomicU8,
    marked: AtomicBool,
    moves: AtomicU8,
}

impl Disk for Unlinked {
    fn links(&self, _: &File) -> bool {
        !self.says_so
    }
    fn mark_deleted(&self, _: &File, deleted: bool) -> io::Result<()> {
        if deleted {
            let before = self.marks.fetch_add(1, Ordering::SeqCst);
            if self.takes_marks.is_some_and(|limit| before >= limit) {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
        }
        self.marked.store(deleted, Ordering::SeqCst);
        Ok(())
    }
    fn rename_new(&self, _: &File, to: &Path) -> io::Result<()> {
        assert!(!self.marked.load(Ordering::SeqCst));
        self.moves.fetch_add(1, Ordering::SeqCst);
        File::create_new(to).map(drop)
    }
    fn discard(&self, file: File, path: &Path) {
        drop(file);
        fs::remove_file(path).unwrap();
    }
}

fn request<'a>(folder: &'a Path, name: &'a SaveName) -> Save<'a> {
    Save {
        disk: &Linked,
        image: Image {
            width: 1,
            height: 1,
            bgra: &[1, 2, 3, 255],
        },
        folder,
        mode: SaveMode::Automatic,
        name,
        quality: 85,
    }
}

fn png() -> SaveName {
    SaveName::resolve(NameSource::Explicit("sample.png"), Format::Png).unwrap()
}

#[test]
fn no_files_after_partial_write_failure_or_cancellation() {
    let dir = Sandbox::new();
    let name = png();
    let save = request(&dir.0, &name);
    let unrelated = dir.0.join(".ft-shot-1-0.tmp");
    fs::write(&unrelated, b"keep").unwrap();
    let result = save.stage(
        &Cancellation::default(),
        |f| {
            f.write_all(b"partial").unwrap();
            Err(write_error(io::Error::from_raw_os_error(112)))
        },
        File::sync_all,
    );
    assert_eq!(result, Err(Error::Failed(SaveError::DiskFull)));
    let result = save.stage(
        &Cancellation::default(),
        |f| f.write_all(b"complete").map_err(write_error),
        |_| Err(io::ErrorKind::StorageFull.into()),
    );
    assert_eq!(result, Err(Error::Failed(SaveError::DiskFull)));
    let cancel = Cancellation::default();
    let result = save.stage(
        &cancel,
        |f| {
            f.write_all(b"cancel").unwrap();
            assert!(cancel.cancel());
            Ok(())
        },
        File::sync_all,
    );
    assert_eq!(result, Err(Error::Cancelled));
    assert_eq!(dir.count(), 1);
    assert_eq!(fs::read(unrelated).unwrap(), b"keep");
}

#[test]
fn a_disk_without_links_gets_the_file_by_a_move() {
    let dir = Sandbox::new();
    let name = png();
    let old = dir.0.join("sample.png");
    fs::write(&old, b"original").unwrap();
    let disk = Unlinked {
        says_so: true,
        ..Default::default()
    };
    let mut save = request(&dir.0, &name);
    save.disk = &disk;
    let actual = save.run(&Cancellation::default());
    let second = FileName::try_from("sample (2).png".to_owned()).unwrap();
    assert_eq!(actual, Ok(second));
    assert_eq!(disk.moves.load(Ordering::SeqCst), 2);
    assert!(!disk.marked.load(Ordering::SeqCst));
    assert_eq!(fs::read(&old).unwrap(), b"original");
}

#[test]
fn a_move_that_does_not_happen_leaves_the_mark() {
    let dir = Sandbox::new();
    let name = png();
    let long = "x".repeat(252);
    let long = SaveName::resolve(NameSource::Explicit(&long), Format::Png).unwrap();
    let disk = Unlinked::default();
    let mut save = request(&dir.0, &name);
    save.disk = &disk;
    let marked = || disk.marked.swap(false, Ordering::SeqCst);
    let full = |_: &mut File| Err(write_error(io::Error::from_raw_os_error(112)));
    let result = save.stage_by_move(&Cancellation::default(), full, File::sync_all);
    assert_eq!(result, Err(Error::Failed(SaveError::DiskFull)));
    assert!(marked());
    let full = |_: &File| Err(io::ErrorKind::StorageFull.into());
    let result = save.stage_by_move(&Cancellation::default(), |_| Ok(()), full);
    assert_eq!(result, Err(Error::Failed(SaveError::DiskFull)));
    assert!(marked());
    let cancel = Cancellation::default();
    let cancelled = |_: &File| {
        assert!(cancel.cancel());
        Ok(())
    };
    let result = save.stage_by_move(&cancel, |_| Ok(()), cancelled);
    assert_eq!(result, Err(Error::Cancelled));
    assert!(marked());
    save.name = &long;
    let result = save.stage_by_move(&Cancellation::default(), |_| Ok(()), File::sync_all);
    assert_eq!(result, Err(Error::Failed(SaveError::PathTooLong)));
    assert!(marked());
}

#[test]
fn a_file_that_cannot_be_marked_is_removed_at_once() {
    let dir = Sandbox::new();
    let name = png();
    let old = dir.0.join("sample.png");
    fs::write(&old, b"original").unwrap();
    // At the start, and after a move that found the name taken.
    for (takes_marks, moves) in [(0, 0), (1, 1)] {
        let disk = Unlinked {
            says_so: true,
            takes_marks: Some(takes_marks),
            ..Default::default()
        };
        let mut save = request(&dir.0, &name);
        save.disk = &disk;
        let result = save.run(&Cancellation::default());
        assert_eq!(result, Err(Error::Failed(SaveError::Permission)));
        assert_eq!(disk.moves.load(Ordering::SeqCst), moves);
        assert_eq!(dir.count(), 1);
        assert_eq!(fs::read(&old).unwrap(), b"original");
    }
}

#[test]
fn only_a_missing_ability_to_link_leads_to_a_move() {
    for (code, moves) in [
        (1, true),
        (5, true),
        (50, true),
        (120, true),
        (39, false),
        (112, false),
        (183, false),
        (206, false),
    ] {
        assert_eq!(
            no_links(&io::Error::from_raw_os_error(code)),
            moves,
            "{code}"
        );
    }
}

#[cfg(feature = "shot-test-actions")]
#[test]
fn exiting_before_or_after_publication_removes_only_the_temporary_link() {
    use std::process::{self, Command};
    const CHILD: &str = "FT_TEST_SAVE_EXIT_POINT";
    if let Ok(point) = std::env::var(CHILD) {
        let dir = std::env::current_dir().unwrap();
        let name = png();
        let save = request(&dir, &name);
        let cancel = Cancellation::default();
        let (path, mut file) = save.create_temp(&cancel, Cleanup::OnClose).unwrap();
        file.write_all(b"test").unwrap();
        if point == "after" {
            file.sync_all().unwrap();
            save.publish(&cancel, |dest| fs::hard_link(&path, dest))
                .unwrap();
        }
        // Skip destructors, just like the helper's EOF path.
        process::exit(42);
    }
    for point in ["before", "after"] {
        let dir = Sandbox::new();
        let status = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "output::tests::exiting_before_or_after_publication_removes_only_the_temporary_link"])
            .env(CHILD, point)
            .current_dir(&dir.0)
            .status().unwrap();
        assert_eq!(status.code(), Some(42));
        if point == "after" {
            assert_eq!(fs::read(dir.0.join("sample.png")).unwrap(), b"test");
            assert_eq!(dir.count(), 1);
        } else {
            assert_eq!(dir.count(), 0);
        }
    }
}

#[test]
fn path_limits_and_invalid_directory_do_not_leave_files() {
    let dir = Sandbox::new();
    let long = "x".repeat(252);
    let name = SaveName::resolve(NameSource::Explicit(&long), Format::Png).unwrap();
    assert_eq!(
        request(&dir.0, &name).run(&Cancellation::default()),
        Err(Error::Failed(SaveError::PathTooLong))
    );
    assert_eq!(dir.count(), 0);
    let file = dir.0.join("existing");
    fs::write(&file, b"original").unwrap();
    let name = png();
    let save = request(&file, &name);
    assert_eq!(
        save.run(&Cancellation::default()),
        Err(Error::Failed(SaveError::CreateFolder))
    );
    assert_eq!(fs::read(file).unwrap(), b"original");
    assert_eq!(dir.count(), 1);
}

#[test]
fn collision_rechecks_cancellation_and_other_errors_do_not_retry() {
    let dir = Sandbox::new();
    let name = png();
    let save = request(&dir.0, &name);
    let cancel = Cancellation::default();
    let result = save.publish(&cancel, |path| {
        assert_eq!(path, dir.0.join("sample.png"));
        assert!(!cancel.cancel());
        Err(io::ErrorKind::AlreadyExists.into())
    });
    assert_eq!(result, Err(Error::Cancelled));
    for (code, category) in [
        (5, SaveError::Permission),
        (39, SaveError::DiskFull),
        (112, SaveError::DiskFull),
        (206, SaveError::PathTooLong),
        (21, SaveError::Write),
        (50, SaveError::Write),
    ] {
        let result = save.publish(&Cancellation::default(), |path| {
            assert_eq!(path, dir.0.join("sample.png"));
            Err(io::Error::from_raw_os_error(code))
        });
        assert_eq!(result, Err(Error::Failed(category)));
    }
    assert_eq!(dir.count(), 0);
}

#[test]
fn preflight_rejects_invalid_images_before_creating_the_folder() {
    let dir = Sandbox::new();
    let folder = dir.0.join("missing");
    let name = SaveName::resolve(NameSource::Explicit("test.jpeg"), Format::Png).unwrap();
    let mut save = request(&folder, &name);
    save.image.width = 70_000;
    assert_eq!(
        save.run(&Cancellation::default()),
        Err(Error::Failed(SaveError::JpegSize))
    );
    for (width, height) in [(0, 1), (1, 0), (2, 1)] {
        save.image.width = width;
        save.image.height = height;
        assert_eq!(
            save.run(&Cancellation::default()),
            Err(Error::Failed(SaveError::Write))
        );
    }
    save.image.width = 1;
    save.quality = 0;
    assert_eq!(
        save.run(&Cancellation::default()),
        Err(Error::Failed(SaveError::Write))
    );
    let png_name = png();
    save.name = &png_name;
    save.image.width = u32::MAX;
    save.image.height = u32::MAX;
    assert_eq!(
        save.run(&Cancellation::default()),
        Err(Error::Failed(SaveError::Write))
    );
    assert_eq!(dir.count(), 0);
}

#[test]
fn largest_jpeg_side_and_wider_png_are_not_resized() {
    let dir = Sandbox::new();
    for (format, leaf, width) in [
        (Format::Jpeg, "edge.jpg", 65_535),
        (Format::Png, "wide.png", 70_000),
    ] {
        let name = SaveName::resolve(NameSource::Explicit(leaf), format).unwrap();
        let data = vec![255; width as usize * 4];
        let mut save = request(&dir.0, &name);
        save.image = Image {
            width,
            height: 1,
            bgra: &data,
        };
        save.run(&Cancellation::default()).unwrap();
        let dimensions = image::image_dimensions(dir.0.join(leaf)).unwrap();
        assert_eq!(dimensions, (width, 1));
    }
}

#[test]
fn only_automatic_saves_create_parent_directories() {
    let dir = Sandbox::new();
    let folder = dir.0.join("missing").join("nested");
    let name = png();
    let mut save = request(&folder, &name);
    save.mode = SaveMode::Ask;
    assert_eq!(
        save.run(&Cancellation::default()),
        Err(Error::Failed(SaveError::Write))
    );
    assert_eq!(dir.count(), 0);
    save.mode = SaveMode::Automatic;
    let cancel = Cancellation::default();
    assert!(cancel.cancel());
    assert_eq!(save.run(&cancel), Err(Error::Cancelled));
    assert_eq!(dir.count(), 0);
    assert_eq!(
        save.run(&Cancellation::default()).unwrap(),
        FileName::try_from(name.leaf().to_owned()).unwrap()
    );
    assert!(folder.join(name.leaf()).is_file());
    assert_eq!(fs::read_dir(folder).unwrap().count(), 1);
}

#[test]
fn collision_preserves_old_files_and_reports_the_actual_leaf() {
    let dir = Sandbox::new();
    let name = png();
    let save = request(&dir.0, &name);
    let old = dir.0.join("sample.png");
    fs::write(&old, b"original").unwrap();
    let modified = old.metadata().unwrap().modified().unwrap();
    let next = dir.0.join("sample (2).png");
    fs::write(&next, b"second").unwrap();
    let actual = save.run(&Cancellation::default()).unwrap();
    assert_eq!(
        actual,
        FileName::try_from("sample (3).png".to_owned()).unwrap()
    );
    assert_eq!(old.metadata().unwrap().modified().unwrap(), modified);
    assert_eq!(fs::read(&old).unwrap(), b"original");
    assert_eq!(fs::read(next).unwrap(), b"second");
    assert_eq!(dir.count(), 3);
}

#[test]
fn simultaneous_saves_publish_two_complete_files() {
    let dir = Sandbox::new();
    let time = LocalTime {
        year: 2026,
        month: 12,
        day: 19,
        hour: 15,
        minute: 30,
        second: 45,
    };
    let name = SaveName::resolve(NameSource::Default(time), Format::Png).unwrap();
    let save = request(&dir.0, &name);
    let start = std::sync::Barrier::new(2);
    let run = || {
        start.wait();
        save.run(&Cancellation::default()).unwrap()
    };
    std::thread::scope(|s| {
        let other = s.spawn(run);
        assert_ne!(run(), other.join().unwrap());
    });
    assert_eq!(dir.count(), 2);
    for leaf in ["截圖 20261219-153045.png", "截圖 20261219-153045 (2).png"] {
        let data = fs::read(dir.0.join(leaf)).unwrap();
        let decoded = image::load_from_memory(&data).unwrap().into_rgba8();
        assert!(decoded.as_raw() == &[3, 2, 1, 255]);
    }
}

#[test]
fn png_preserves_every_channel_and_contains_only_image_chunks() {
    let dir = Sandbox::new();
    let name = SaveName::resolve(NameSource::Explicit("test.PNG"), Format::Jpeg).unwrap();
    let mut save = request(&dir.0, &name);
    save.image = Image {
        width: 3,
        height: 2,
        bgra: &[
            99, 11, 231, 0, 1, 4, 255, 128, 30, 2, 6, 255, 20, 5, 13, 7, 0, 0, 0, 255, 255, 255,
            255, 255,
        ],
    };
    save.run(&Cancellation::default()).unwrap();
    let bytes = fs::read(dir.0.join(name.leaf())).unwrap();
    let decoded = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)
        .unwrap()
        .into_rgba8();
    assert_eq!(decoded.dimensions(), (3, 2));
    for (pixel, &[b, g, r, a]) in decoded.pixels().zip(save.image.bgra.as_chunks::<4>().0) {
        assert!(pixel.0 == [r, g, b, a]);
    }
    let mut chunks = &bytes[8..];
    loop {
        let len = u32::from_be_bytes(chunks[..4].try_into().unwrap()) as usize;
        let kind = &chunks[4..8];
        assert!(matches!(kind, b"IHDR" | b"IDAT" | b"IEND"));
        chunks = &chunks[12 + len..];
        if kind == b"IEND" {
            assert!(chunks.is_empty());
            break;
        }
    }
}

// Only the encoder's minimal JFIF header (no thumbnail), coding tables,
// frame and single scan are allowed. Return the first luminance step.
fn check_jpeg(bytes: &[u8]) -> u8 {
    assert!(bytes.starts_with(&[0xff, 0xd8]));
    let mut rest = &bytes[2..];
    let mut step = None;
    loop {
        assert!(rest[0] == 0xff);
        let len = u16::from_be_bytes([rest[2], rest[3]]) as usize;
        let payload = &rest[4..2 + len];
        match rest[1] {
            0xe0 => {
                assert!(payload.starts_with(b"JFIF\0"));
                assert!(payload.len() == 14 && payload[12..] == [0, 0]);
            }
            0xdb if payload[0] == 0 => step = Some(payload[1]),
            0xdb | 0xc0 | 0xc4 => {}
            0xda => {
                let scan = rest[2 + len..].strip_suffix(&[0xff, 0xd9]).unwrap();
                assert!(scan.windows(2).all(|pair| pair[0] != 0xff || pair[1] == 0));
                return step.unwrap();
            }
            _ => panic!("unexpected JPEG marker"),
        }
        rest = &rest[2 + len..];
    }
}

#[test]
fn jpeg_uses_requested_quality_and_white_background_without_metadata() {
    let dir = Sandbox::new();
    for (quality, step) in [(1, 255), (85, 5), (100, 1)] {
        let leaf = format!("quality-{quality}.JPEG");
        let name = SaveName::resolve(NameSource::Explicit(&leaf), Format::Png).unwrap();
        let mut save = request(&dir.0, &name);
        save.image.bgra = &[0, 20, 160, 0];
        save.quality = quality;
        save.run(&Cancellation::default()).unwrap();
        let bytes = fs::read(dir.0.join(leaf)).unwrap();
        let decoded = image::load_from_memory_with_format(&bytes, image::ImageFormat::Jpeg)
            .unwrap()
            .into_rgb8();
        assert_eq!(decoded.dimensions(), (1, 1));
        assert!(decoded.as_raw().iter().all(|&c| c >= 250));
        assert_eq!(check_jpeg(&bytes), step);
    }
}
