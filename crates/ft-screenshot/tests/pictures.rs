//! The real reader, as the host starts it. It gets pictures that are drawn
//! here, never one of the user's.
use ft_shots_core::wire::{
    receive, receive_picture, receive_pixels, send, FromReader, Source, ToReader, ARGUMENT, VERSION,
};
use image::{codecs::png::PngEncoder, ExtendedColorType, ImageEncoder};
use std::{
    fs,
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    time::{Duration, Instant},
};
use windows::{
    core::w,
    Win32::{Foundation::*, Graphics::Gdi::*},
};

struct Reader {
    child: Child,
    input: Option<ChildStdin>,
    output: ChildStdout,
    last: u64,
}

impl Drop for Reader {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Reader {
    fn new() -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_ft-screenshot"))
            .arg(ARGUMENT)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut reader = Self {
            input: child.stdin.take(),
            output: child.stdout.take().unwrap(),
            child,
            last: 0,
        };
        reader.ask(&ToReader::Start { version: VERSION });
        assert!(reader.next() == FromReader::Ready { version: VERSION });
        reader
    }

    fn ask(&mut self, message: &ToReader) {
        send(self.input.as_mut().unwrap(), message).unwrap();
    }

    fn next(&mut self) -> FromReader {
        receive(&mut self.output).unwrap()
    }

    /// None if it failed.
    fn read(&mut self, path: &Path, language: &str) -> Option<String> {
        self.last += 1;
        self.ask(&ToReader::Read {
            id: self.last,
            source: source(path),
            language: language.into(),
        });
        match self.next() {
            FromReader::Text { id, text } if id == self.last => Some(text),
            FromReader::Failed { id } if id == self.last => None,
            _ => panic!("another answer"),
        }
    }

    fn thumb(&mut self, path: &Path, width: u32, height: u32) -> Option<(u32, u32, Vec<u8>)> {
        self.last += 1;
        self.ask(&ToReader::Thumb {
            id: self.last,
            source: source(path),
            width,
            height,
        });
        match self.next() {
            FromReader::Thumb { id, width, height } if id == self.last => {
                let pixels = receive_pixels(&mut self.output, width, height).unwrap();
                Some((width, height, pixels))
            }
            FromReader::Failed { id } if id == self.last => None,
            _ => panic!("another answer"),
        }
    }

    fn picture(&mut self, path: &Path) -> Option<(u32, u32, Vec<u8>)> {
        self.last += 1;
        self.ask(&ToReader::Picture {
            id: self.last,
            source: source(path),
        });
        match self.next() {
            FromReader::Picture { id, width, height } if id == self.last => {
                let pixels = receive_picture(&mut self.output, width, height).unwrap();
                Some((width, height, pixels))
            }
            FromReader::Failed { id } if id == self.last => None,
            _ => panic!("another answer"),
        }
    }

    fn languages(&mut self) -> Vec<String> {
        self.ask(&ToReader::Languages {});
        let FromReader::Languages { list } = self.next() else {
            panic!("languages")
        };
        list.into_iter().map(|l| l.tag).collect()
    }

    fn ended(&mut self) -> bool {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(10) {
            if self.child.try_wait().unwrap().is_some() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        false
    }

    /// The most memory it had so far, in MB: in use, and promised.
    fn peak(&self) -> (u64, u64) {
        let ask = format!(
            "$p = Get-Process -Id {}; '{{0}} {{1}}' -f \
             $p.PeakWorkingSet64, $p.PeakPagedMemorySize64",
            self.child.id()
        );
        let said = Command::new("powershell")
            .args(["-NoProfile", "-Command", &ask])
            .output()
            .unwrap();
        let said = String::from_utf8(said.stdout).unwrap();
        let mut numbers = said.split_whitespace().map(|n| mb(n.parse().unwrap()));
        (numbers.next().unwrap(), numbers.next().unwrap())
    }
}

/// Rounded up: a little over the limit is over the limit.
fn mb(bytes: u64) -> u64 {
    bytes.div_ceil(1 << 20)
}

#[test]
fn a_little_over_the_memory_limit_is_over_it() {
    assert_eq!(mb(300 << 20), 300);
    assert_eq!(mb((300 << 20) + 1), 301);
}

fn source(path: &Path) -> Source {
    Source::File {
        path: path.as_os_str().encode_wide().collect(),
    }
}

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let name = format!("ft-shot-pictures-{}-{name}", std::process::id());
        let path = std::env::temp_dir().join(name);
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn save(path: &Path, (width, height): (i32, i32), bgra: &[u8]) {
    let mut rgba = bgra.to_vec();
    for pixel in rgba.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
        pixel[3] = 255;
    }
    let file = std::io::BufWriter::new(fs::File::create(path).unwrap());
    PngEncoder::new(file)
        .write_image(&rgba, width as u32, height as u32, ExtendedColorType::Rgba8)
        .unwrap();
}

/// Microsoft YaHei as programs draw it. Each text has its place and its size.
fn draw(size: (i32, i32), dark: bool, texts: &[(i32, i32, i32, &str)]) -> Vec<u8> {
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size.0,
            biHeight: -size.1,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: everything is made here and deleted once. The bits are read
    // before their bitmap goes, and are as many as the header says.
    unsafe {
        let dc = CreateCompatibleDC(None);
        let mut bits = std::ptr::null_mut();
        let bitmap = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
        let old = SelectObject(dc, bitmap.into());
        let (back, front) = match dark {
            true => (COLORREF(0x1e_1e1e), COLORREF(0xe6_e6e6)),
            false => (COLORREF(0xff_ffff), COLORREF(0x20_2020)),
        };
        let brush = CreateSolidBrush(back);
        let all = RECT {
            left: 0,
            top: 0,
            right: size.0,
            bottom: size.1,
        };
        FillRect(dc, &all, brush);
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, front);
        for &(x, y, height, text) in texts {
            let font = CreateFontW(
                -height,
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                0,
                w!("Microsoft YaHei"),
            );
            let before = SelectObject(dc, font.into());
            let text: Vec<u16> = text.encode_utf16().collect();
            assert!(TextOutW(dc, x, y, &text).as_bool());
            SelectObject(dc, before);
            let _ = DeleteObject(font.into());
        }
        let _ = GdiFlush();
        let len = size.0 as usize * size.1 as usize * 4;
        let bgra = std::slice::from_raw_parts(bits.cast::<u8>(), len).to_vec();
        SelectObject(dc, old);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteObject(brush.into());
        let _ = DeleteDC(dc);
        bgra
    }
}

#[test]
fn the_reader_answers_survives_a_damaged_picture_and_goes_with_its_input() {
    let folder = Folder::new("answers");
    let good = folder.0.join("a.png");
    save(&good, (320, 200), &[40, 80, 120, 255].repeat(320 * 200));
    let bad = folder.0.join("b.png");
    let bytes = fs::read(&good).unwrap();
    fs::write(&bad, &bytes[..bytes.len() / 2]).unwrap();
    let mut reader = Reader::new();
    let _ = reader.languages();
    assert!(reader.thumb(&bad, 96, 96).is_none());
    let thumb = reader.thumb(&good, 96, 96).unwrap();
    assert!(thumb == (96, 60, [40, 80, 120, 255].repeat(96 * 60)));
    let whole = reader.picture(&good).unwrap();
    assert!(whole == (320, 200, [40, 80, 120, 255].repeat(320 * 200)));
    assert!(reader.picture(&bad).is_none());
    // Nothing holds it any longer.
    fs::remove_file(&good).unwrap();
    assert!(reader.thumb(&good, 96, 96).is_none());
    assert!(reader.read(&bad, "no-such-language").is_none());
    reader.input = None;
    assert!(reader.ended());

    let mut broken = Reader::new();
    let input = broken.input.as_mut().unwrap();
    std::io::Write::write_all(input, &[0xff; 8]).unwrap();
    assert!(broken.ended());
}

const LIGHT: [&str; 12] = [
    "发票", "金额", "天气", "会议", "项目", "数据", "软件", "用户", "网络", "系统", "历史", "语音",
];
const DARK: [&str; 12] = [
    "银行", "学校", "医院", "机场", "餐厅", "公园", "超市", "邮局", "颜色", "声音", "温度", "距离",
];
const LINE: &str = "发票金额 会议记录 The quick brown fox jumps over the lazy dog";

// The following print their numbers, best from a release build:
// cargo test --release -p ft-screenshot --test pictures -- --ignored --nocapture

fn chinese() -> (Reader, String) {
    let mut reader = Reader::new();
    let languages = reader.languages();
    let tag = languages.into_iter().find(|t| t.starts_with("zh-Hans"));
    (
        reader,
        tag.expect("Windows reads no simplified Chinese here"),
    )
}

/// K-1514.
#[test]
#[ignore = "needs Chinese text recognition in Windows"]
fn small_chinese_text_is_read() {
    let folder = Folder::new("small");
    let (mut reader, language) = chinese();
    let mut all = Vec::new();
    for (name, across) in [("one a line", 1), ("four a line", 4)] {
        let mut found = 0;
        for (dark, words) in [(false, LIGHT), (true, DARK)] {
            let texts: Vec<_> = (words.iter().enumerate())
                .map(|(i, word)| {
                    let (x, y) = (i as i32 % across, i as i32 / across);
                    (20 + x * 90, 20 + y * 30, 14, *word)
                })
                .collect();
            let size = (420, 40 + 30 * 12 / across);
            let path = folder.0.join("small.png");
            save(&path, size, &draw(size, dark, &texts));
            let start = Instant::now();
            let text = reader.read(&path, &language).unwrap();
            let took = start.elapsed();
            let count = words.iter().filter(|w| text.contains(**w)).count();
            println!("K-1514 {name}, dark {dark}: {count} of 12, {took:?}");
            found += count;
        }
        all.push(found);
    }
    println!("K-1514 of 24: {all:?}, peak {:?} MB", reader.peak());
    assert!(all.iter().all(|found| *found >= 12), "{all:?}");
}

/// K-1515, PERF-1503 and PERF-1504.
#[test]
#[ignore = "needs Chinese text recognition in Windows"]
fn a_long_picture_is_read_at_both_ends_after_a_damaged_one() {
    let folder = Folder::new("long");
    let (mut reader, language) = chinese();
    // Six words at each end, in two lines.
    let words = [&LIGHT[..6], &DARK[..6]];
    let lines: Vec<String> = (words.iter().flat_map(|w| w.chunks(3)))
        .map(|line| line.join("  "))
        .collect();
    let at = |line: usize| [30, 70, 29_900, 29_940][line];
    let ends: Vec<_> = (lines.iter().enumerate())
        .map(|(n, line)| (40, at(n), 20, line.as_str()))
        .collect();
    let long = folder.0.join("long.png");
    save(&long, (1000, 30_000), &draw((1000, 30_000), false, &ends));
    let bad = folder.0.join("bad.png");
    let bytes = fs::read(&long).unwrap();
    fs::write(&bad, &bytes[..bytes.len() / 2]).unwrap();
    let usual = folder.0.join("usual.png");
    let texts: Vec<_> = (0..25).map(|n| (40, 40 + n * 40, 16, LINE)).collect();
    save(&usual, (1920, 1080), &draw((1920, 1080), false, &texts));
    assert!(reader.read(&bad, &language).is_none());
    let mut read = |name: &str, path: &Path| {
        let start = Instant::now();
        let text = reader.read(path, &language).unwrap();
        let took = start.elapsed();
        println!("K-1515 {name}: {took:?}, peak {:?} MB", reader.peak());
        text
    };
    let text = read("1000 x 30000", &long);
    // The engine takes one character for another at times, in short pictures too.
    let found = words.map(|w| w.iter().filter(|w| text.contains(**w)).count());
    println!("K-1515 of 6 words at each end: {found:?}");
    assert!(found.iter().all(|n| *n >= 5), "{text}");
    let text = read("1920 x 1080", &usual);
    assert!(text.contains("发票金额") && text.contains("brown fox"));
    // Nothing adds up over many pictures.
    for _ in 0..10 {
        reader.read(&usual, &language).unwrap();
    }
    let peak = reader.peak();
    println!("K-1515 after 10 more: peak {peak:?} MB");
    assert!(peak.0 <= 300 && peak.1 <= 300, "{peak:?}");
}

/// PERF-1504, up to the longest screenshot there is.
#[test]
#[ignore = "needs Chinese text recognition in Windows"]
fn the_largest_pictures_stay_below_the_memory_limit() {
    let folder = Folder::new("large");
    let mut all = Vec::new();
    for (width, height) in [(3840, 2160), (7680, 4320), (2560, 52_000)] {
        let texts: Vec<_> = (0..40)
            .map(|n| (60, 40 + n * (height - 100) / 40, 18, LINE))
            .collect();
        let path = folder.0.join(format!("{width}.png"));
        save(
            &path,
            (width, height),
            &draw((width, height), false, &texts),
        );
        // Each in a reader of its own, for a peak of its own.
        let (mut reader, language) = chinese();
        let start = Instant::now();
        assert!(reader.thumb(&path, 96, 96).is_some());
        let (thumb, small) = (start.elapsed(), reader.peak());
        let start = Instant::now();
        let text = reader.read(&path, &language).expect("a text");
        let (took, peak) = (start.elapsed(), reader.peak());
        println!(
            "PERF-1504 {width} x {height}: thumbnail {thumb:?} {small:?} MB, \
             text {took:?} {peak:?} MB, {} of 40 lines",
            text.matches("会议记录").count()
        );
        all.push(peak);
    }
    assert!(all.iter().all(|p| p.0 <= 300 && p.1 <= 300), "{all:?}");
}

/// PERF-1501: the first eight, in half a second.
#[test]
#[ignore = "measures"]
fn eight_thumbnails_of_whole_screens_and_one_whole() {
    let folder = Folder::new("eight");
    for (width, height) in [(1920, 1080), (2560, 1440), (3840, 2160)] {
        let texts: Vec<_> = (0..height / 60)
            .map(|n| (60, 20 + n * 60, 18, LINE))
            .collect();
        let path = folder.0.join(format!("{width}.png"));
        save(
            &path,
            (width, height),
            &draw((width, height), false, &texts),
        );
        let mut reader = Reader::new();
        let start = Instant::now();
        for _ in 0..8 {
            assert!(reader.thumb(&path, 96, 96).is_some());
        }
        println!("PERF-1501 8 of {width} x {height}: {:?}", start.elapsed());
        let start = Instant::now();
        let whole = reader.picture(&path).unwrap();
        assert_eq!((whole.0, whole.1), (width as u32, height as u32));
        println!(
            "the whole of it: {:?}, peak {:?} MB",
            start.elapsed(),
            reader.peak()
        );
    }
}
