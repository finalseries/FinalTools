use super::*;
use std::{cell::Cell, collections::VecDeque, fs, path::PathBuf, time::SystemTime};

static GO: AtomicBool = AtomicBool::new(false);

/// A new folder with nothing of the user in it.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        use std::sync::atomic::AtomicU32;
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("ft-shot-file-{}-{next}", std::process::id());
        let path = std::env::temp_dir().join(name);
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, bytes).unwrap();
        path
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// 2x1, 24 bits.
fn bmp() -> Vec<u8> {
    let mut file = b"BM\x3e\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0\x02\0\0\0\x01\0\0\0".to_vec();
    file.extend([1, 0, 24, 0]);
    file.extend([0; 24]);
    file.extend([1, 2, 3, 4, 5, 6, 0, 0]);
    file
}

fn load_quietly(path: &Path) -> Result<Pixels, Notice> {
    load(path, &GO, &mut |_| ())
}

#[test]
fn contents_count_not_the_name_and_the_source_stays_as_it_is() {
    let folder = Folder::new();
    for name in ["a.bmp", "a.jpg", "b"] {
        let path = folder.file(name, &bmp());
        let old = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(old)
            .unwrap();
        let pixels = load_quietly(&path).unwrap();
        assert_eq!(pixels.bgra(), [1, 2, 3, 255, 4, 5, 6, 255]);
        assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), old);
        // Nothing holds it any longer.
        let moved = folder.0.join("moved");
        fs::rename(&path, &moved).unwrap();
        fs::remove_file(&moved).unwrap();
    }
    assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 0);
}

#[test]
fn others_may_write_and_delete_while_it_is_open() {
    let folder = Folder::new();
    let path = folder.file("a.bmp", &bmp());
    let file = open(&path).unwrap();
    fs::File::options().append(true).open(&path).unwrap();
    fs::remove_file(&path).unwrap();
    assert_eq!(read(|| Ok(file), no_picture, &GO, &mut || ()), Ok(bmp()));
}

#[test]
fn what_cannot_be_read_says_why_without_the_name() {
    let folder = Folder::new();
    let locked = folder.file("locked.bmp", &bmp());
    use std::os::windows::fs::OpenOptionsExt;
    let _lock = fs::File::options().read(true).share_mode(0).open(&locked);
    let half = folder.file("half.bmp", &bmp()[..58]);
    for (path, reason) in [
        (folder.0.join("gone.png"), PinError::NotFound),
        (folder.0.join("gone").join("a.png"), PinError::NotFound),
        (locked, PinError::Unreadable),
        (folder.0.clone(), PinError::Unreadable),
        ("NUL".into(), PinError::Unreadable),
        (half, PinError::Damaged),
        (folder.file("empty.png", b""), PinError::Unsupported),
        (
            folder.file("text.png", b"just text, but long enough"),
            PinError::Unsupported,
        ),
    ] {
        assert_eq!(load_quietly(&path), Err(failed(reason)), "{reason:?}");
    }
    for (code, reason) in [
        (2, PinError::NotFound),
        (3, PinError::NotFound),
        (206, PinError::PathTooLong),
        (111, PinError::PathTooLong),
        // Refused, in use, the network is gone, the drive is not ready.
        (5, PinError::Unreadable),
        (32, PinError::Unreadable),
        (64, PinError::Unreadable),
        (21, PinError::Unreadable),
    ] {
        let error = || io::Error::from_raw_os_error(code);
        let read = read(|| Err::<File, _>(error()), no_picture, &GO, &mut || ());
        assert_eq!(read, Err(failed(reason)), "{code}");
    }
}

/// Delivers the parts one by one, and counts what was asked for.
struct Parts<'a>(VecDeque<io::Result<Vec<u8>>>, &'a Cell<usize>);

impl Read for Parts<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.1.set(self.1.get() + buf.len());
        let Some(part) = self.0.pop_front() else {
            return Ok(0);
        };
        let mut part = part?;
        let len = part.len().min(buf.len());
        let rest = part.split_off(len);
        buf[..len].copy_from_slice(&part);
        if !rest.is_empty() {
            self.0.push_front(Ok(rest));
        }
        Ok(len)
    }
}

#[test]
fn every_part_counts_as_progress_and_a_lost_connection_as_unreadable() {
    let asked = Cell::new(0);
    let file = bmp();
    let parts = |last: io::Result<Vec<u8>>| {
        let parts = [Ok(file[..5].to_vec()), Err(ErrorKind::Interrupted.into())];
        let mut parts: VecDeque<_> = parts.into();
        parts.push_back(Ok(file[5..40].to_vec()));
        parts.push_back(last);
        Parts(parts, &asked)
    };
    let mut progress = 0;
    let whole = read(
        || Ok(parts(Ok(file[40..].to_vec()))),
        no_picture,
        &GO,
        &mut || progress += 1,
    );
    assert_eq!(whole.as_deref(), Ok(file.as_slice()));
    assert!(progress >= 3);
    let lost = read(
        || Ok(parts(Err(io::Error::from_raw_os_error(64)))),
        no_picture,
        &GO,
        &mut || (),
    );
    assert_eq!(lost, Err(failed(PinError::Unreadable)));
    // Only the beginning of something that is no picture.
    asked.set(0);
    let other = Parts([Ok(vec![b'x'; 5_000_000])].into(), &asked);
    let other = read(|| Ok(other), no_picture, &GO, &mut || ());
    assert_eq!(other, Err(failed(PinError::Unsupported)));
    assert_eq!(asked.get(), HEAD);
}

#[test]
fn a_read_that_was_given_up_does_not_begin_again() {
    /// Told to stop during the call, which then ends as an interruption.
    struct Stopped<'a>(&'a AtomicBool, &'a Cell<usize>);
    impl Read for Stopped<'_> {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            self.1.set(self.1.get() + 1);
            assert_eq!(self.1.get(), 1);
            self.0.store(true, Ordering::Release);
            Err(ErrorKind::Interrupted.into())
        }
    }
    let (stop, calls) = (AtomicBool::new(false), Cell::new(0));
    let given_up = Err(failed(PinError::Unreadable));
    let read = read(|| Ok(Stopped(&stop, &calls)), no_picture, &stop, &mut || ());
    assert_eq!((read, calls.get()), (given_up, 1));
    // Nor is a whole file decoded.
    let folder = Folder::new();
    let path = folder.file("a.bmp", &bmp());
    let stop = AtomicBool::new(false);
    let decoded = load(&path, &stop, &mut |stage| {
        stop.store(stage == Stage::Decoding, Ordering::Release);
    });
    assert_eq!(decoded, Err(failed(PinError::Unreadable)));
}

/// 15-shots' REQ-1503 has WebP among the pictures; a person cannot choose one
/// (SC-REQ-907).
#[test]
fn a_webp_that_was_found_is_loaded() {
    let mut webp = Vec::new();
    image::codecs::webp::WebPEncoder::new_lossless(&mut webp)
        .encode(
            &[3, 2, 1, 255, 6, 5, 4, 128],
            2,
            1,
            image::ExtendedColorType::Rgba8,
        )
        .unwrap();
    let folder = Folder::new();
    let path = folder.file("a.png", &webp);
    let found = load_found(&path, &GO, &mut |_| ()).unwrap();
    assert_eq!(found.bgra(), [1, 2, 3, 255, 4, 5, 6, 128]);
    let unsupported = Err(failed(PinError::Unsupported));
    assert_eq!(load(&path, &GO, &mut |_| ()), unsupported);
    let cut = folder.file("b.webp", &webp[..webp.len() - 1]);
    let damaged = Err(failed(PinError::Damaged));
    assert_eq!(load_found(&cut, &GO, &mut |_| ()), damaged);
    let bmp = folder.file("c.webp", &bmp());
    assert!(load_found(&bmp, &GO, &mut |_| ()).is_ok());
    let other = folder.file("d.webp", b"RIFF\x04\0\0\0WAVE and more of it");
    assert_eq!(load_found(&other, &GO, &mut |_| ()), unsupported);
}

#[test]
fn a_pixel_file_of_the_history_is_whole_or_damaged() {
    use ft_clip_core::{
        content::{Alpha, ImageBody},
        model::ItemId,
        store::blob::pixel_file,
    };
    let folder = Folder::new();
    let of = |kind, bgra: &[u8]| {
        let image = ImageBody::new(2, 1, bgra.to_vec(), Alpha::Declared).unwrap();
        pixel_file(kind, ItemId(5), &image)
    };
    let load = |bytes: &[u8]| load_pixels(&folder.file("5", bytes), &GO, &mut |_| ());
    let bgra = [1, 2, 3, 0, 4, 5, 6, 128];
    let good = of(BlobKind::Pixels, &bgra);
    let pixels = load(&good).unwrap();
    assert_eq!((pixels.width(), pixels.height()), (2, 1));
    assert_eq!((pixels.bgra(), pixels.reduced()), (&bgra[..], false));
    // SC-EDGE-901.
    let unseen = of(BlobKind::Pixels, &[1, 2, 3, 0, 4, 5, 6, 0]);
    assert_eq!(load(&unseen).unwrap().bgra(), [1, 2, 3, 255, 4, 5, 6, 255]);

    let mut long = good.clone();
    long.push(0);
    let damaged = Err(failed(PinError::Damaged));
    for bytes in [&long, &of(BlobKind::Thumb, &bgra), &bmp()] {
        assert_eq!(load(bytes), damaged);
    }
    for at in 0..good.len() {
        assert_eq!(load(&good[..at]), damaged, "{at}");
        let mut bytes = good.clone();
        bytes[at] ^= 1;
        assert_eq!(load(&bytes), damaged, "{at}");
    }
    let gone = load_pixels(&folder.0.join("6"), &GO, &mut |_| ());
    assert_eq!(gone, Err(failed(PinError::NotFound)));
}
