//! 錄屏 (specs/screenshot/11): all that can be decided without a screen, an
//! encoder or a disk. Times are in units of 100 nanoseconds.
mod color;
mod gif;
mod keys;
mod marks;
mod palette;
mod pointer;
mod sound;
pub use color::nv12;
pub use gif::*;
pub use keys::*;
pub use marks::*;
pub use palette::*;
pub use pointer::{Kind, Shape};
pub use sound::*;

use crate::{
    output::{numbered, LocalTime},
    region::{DesktopRect, Layout},
};
use ft_common::{tr, trf};
use serde::{Deserialize, Serialize};

pub const SECOND: u64 = 10_000_000;
/// Of a side of the region, in physical pixels (SC-EDGE-1101).
pub const LEAST: i32 = 64;
/// From 开始 to the first picture (SC-REQ-1103).
pub const COUNTDOWN: u64 = 3 * SECOND;
/// Bytes that have to stay free on the disk (SC-EDGE-1104).
pub const LEAST_FREE: u64 = 500 << 20;

/// 影片流暢度.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rate {
    Thirty,
    Sixty,
}

impl Rate {
    pub const ALL: [Self; 2] = [Self::Thirty, Self::Sixty];

    pub fn per_second(self) -> u32 {
        match self {
            Self::Thirty => 30,
            Self::Sixty => 60,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Thirty => tr!("每秒 30 帧", "30 frames per second"),
            Self::Sixty => tr!("每秒 60 帧", "60 frames per second"),
        }
    }
}

/// The switches on the bar and which keys are shown, each of them a setting
/// (SC-REQ-1102, 1154).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Switches {
    pub system: bool,
    pub microphone: bool,
    pub keys: bool,
    pub shown: Shown,
    pub pointer: bool,
}

/// What of a region is in the film. H.264 takes even sides only, so an odd one
/// loses its last column or row (SC-REQ-1112).
pub fn filmed(region: DesktopRect) -> DesktopRect {
    DesktopRect {
        right: region.right - region.width() % 2,
        bottom: region.bottom - region.height() % 2,
        ..region
    }
}

/// Bits per second for pictures of a screen, where small letters have to stay
/// sharp. Twice as many pictures differ less from one to the next.
pub fn bitrate(width: u32, height: u32, rate: Rate) -> u32 {
    let hundredths = match rate {
        Rate::Thirty => 12,
        Rate::Sixty => 8,
    };
    let pixels = u64::from(width) * u64::from(height) * u64::from(rate.per_second());
    (pixels * hundredths / 100).clamp(1_500_000, 80_000_000) as u32
}

/// Why 开始 is off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    TooSmall,
    SeveralMonitors,
    /// More than the encoder of the system takes.
    TooLarge,
    /// The bar would be in the film.
    NoRoom,
    /// An edition of Windows without its media features.
    NoEncoder,
    DiskLow,
}

impl Refusal {
    pub fn text(self) -> &'static str {
        match self {
            Self::TooSmall => tr!("范围太小，宽和高都至少要 64 像素", "Select at least 64 × 64 pixels"),
            Self::SeveralMonitors => tr!("范围不能跨越两台屏幕", "The area can’t span two displays"),
            Self::TooLarge => tr!("范围太大，系统无法编码", "This area is too large to record"),
            Self::NoRoom => tr!("范围外放不下控制栏", "Leave room outside the area for this bar"),
            Self::NoEncoder => tr!("这个 Windows 缺少媒体功能，无法录屏", "Windows media features needed to record are missing"),
            Self::DiskLow => tr!("磁盘可用空间少于 500 MB", "Less than 500 MB of disk space is available"),
        }
    }
}

/// What can be told from the region alone.
pub fn refusal(layout: &Layout, region: DesktopRect) -> Option<Refusal> {
    let mut on = layout.monitors().iter().filter(|m| m.rect.intersection(region).is_some());
    if region.width().min(region.height()) < LEAST {
        Some(Refusal::TooSmall)
    } else if on.clone().count() > 1 || !on.any(|m| m.rect.intersection(region) == Some(region)) {
        Some(Refusal::SeveralMonitors)
    } else {
        None
    }
}

/// How a recording came to its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    Finished,
    DiskLow,
    /// The most that the disk's format takes in one file.
    FileFull,
    Write,
    Displays,
    Capture,
}

impl Ended {
    /// With the name of the file that is there now.
    pub fn text(self, file: &str) -> String {
        let why = match self {
            Self::Finished => return trf!("已保存 {file}", "Saved {file}"),
            Self::DiskLow => tr!("磁盘空间不足，录屏已停止", "Recording stopped because the disk is almost full"),
            Self::FileFull => tr!("文件已达磁盘格式的上限，录屏已停止", "Recording stopped because the file reached this disk’s size limit"),
            Self::Write => tr!("无法继续写入文件，录屏已停止", "Recording stopped because the file couldn’t be written"),
            Self::Displays => tr!("屏幕设置已改变，录屏已停止", "Recording stopped because the display settings changed"),
            Self::Capture => tr!("无法继续读取屏幕，录屏已停止", "Recording stopped because the screen couldn’t be captured"),
        };
        trf!("{why}。已录的部分：{file}", "{why}. The video so far is in {file}")
    }
}

/// Said once about what a crash or a shutdown left (SC-EDGE-1109). `file` is
/// the last of them.
pub fn left_text(file: &str, count: usize) -> String {
    if count > 1 {
        return trf!("有 {count} 次录屏没有正常结束，已录的部分都在，最近的是 {file}", "{count} recordings ended unexpectedly. What was recorded is kept. The latest is {file}");
    }
    trf!("上次录屏没有正常结束，已录的部分：{file}", "The last recording ended unexpectedly. The video so far is in {file}")
}

/// The time of the film: that of the clock, without the pauses.
#[derive(Clone, Copy, Debug, Default)]
pub struct Clock {
    before: u64,
    since: Option<u64>,
}

impl Clock {
    pub fn run(&mut self, now: u64) {
        self.since.get_or_insert(now);
    }

    pub fn pause(&mut self, now: u64) {
        self.before = self.film(now);
        self.since = None;
    }

    pub fn film(&self, now: u64) -> u64 {
        self.before + self.since.map_or(0, |since| now.saturating_sub(since))
    }
}

/// Which picture is due when. One that comes too late is left out, so that the
/// film keeps its length and its speed (SC-REQ-1119).
#[derive(Clone, Copy, Debug)]
pub struct Pace {
    rate: u64,
    next: u64,
    /// Left out in the second of the film that goes on, and in the last one.
    second: u64,
    lost: [u64; 2],
}

impl Pace {
    pub fn new(rate: Rate) -> Self {
        Self {
            rate: rate.per_second().into(),
            next: 0,
            second: 0,
            lost: [0; 2],
        }
    }

    /// The picture to write at this time of the film, if there is one.
    pub fn due(&mut self, film: u64) -> Option<u64> {
        let at = film * self.rate / SECOND;
        if at < self.next {
            return None;
        }
        let second = at / self.rate;
        if second != self.second {
            let last = if second == self.second + 1 { self.lost[0] } else { 0 };
            (self.second, self.lost) = (second, [0, last]);
        }
        self.lost[0] += at - self.next;
        self.next = at + 1;
        Some(at)
    }

    /// Until the next picture.
    pub fn wait(&self, film: u64) -> u64 {
        self.time(self.next).saturating_sub(film)
    }

    /// When in the film a picture is.
    pub fn time(&self, picture: u64) -> u64 {
        (picture * SECOND).div_ceil(self.rate)
    }

    /// Whether the film may not look smooth: every tenth picture is missing.
    pub fn rough(&self) -> bool {
        self.lost.iter().any(|lost| lost * 10 >= self.rate)
    }
}

pub fn clock_text(film: u64) -> String {
    let seconds = film / SECOND;
    let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    match h {
        0 => format!("{m:02}:{s:02}"),
        _ => format!("{h}:{m:02}:{s:02}"),
    }
}

/// 04's REQ-442: a file's name is the same in both languages.
const PREFIX: &str = "錄屏 ";
/// While it is written, and still there after a crash.
const WORKING: &str = "（未完成，錄製中）";
/// The same file once the user has been told of it.
const LEFT: &str = "（未完成）";
/// A second copy that is being put in order, or a GIF. The film is there until it
/// is done.
const SCRATCH: &str = "（整理中）";

/// The names a film can have, by the time it began (SC-REQ-1113).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilmName(String);

impl FilmName {
    pub fn new(t: LocalTime) -> Self {
        Self(format!(
            "{PREFIX}{:04}{:02}{:02}-{:02}{:02}{:02}",
            t.year, t.month, t.day, t.hour, t.minute, t.second
        ))
    }

    /// The names to try, up to one that is free (SC-REQ-310).
    pub fn finished(&self) -> impl Iterator<Item = String> {
        numbered(format!("{}.mp4", self.0))
    }

    pub fn working(&self) -> impl Iterator<Item = String> {
        numbered(format!("{}{WORKING}.mp4", self.0))
    }

    pub fn scratch(&self) -> impl Iterator<Item = String> {
        numbered(format!("{}{SCRATCH}.tmp", self.0))
    }

    /// The same of a file that has one of these names, or of its GIF.
    pub fn of(leaf: &str) -> Option<Self> {
        began(leaf).map(|(time, _)| Self(format!("{PREFIX}{time}")))
    }
}

/// The names to try for a GIF, by that of its film (SC-REQ-1150).
pub fn gif_names(film: &str) -> impl Iterator<Item = String> {
    let stem = film.rsplit_once('.').map_or(film, |(stem, _)| stem);
    numbered(format!("{stem}.gif"))
}

/// The time in a name that this program gives, and what comes after it.
fn began(leaf: &str) -> Option<(&str, &str)> {
    let (time, rest) = leaf.strip_prefix(PREFIX)?.split_at_checked(15)?;
    let (day, clock) = time.split_once('-')?;
    (day.len() == 8 && digits(day) && digits(clock)).then_some((time, rest))
}

fn digits(s: &str) -> bool {
    s.bytes().all(|b| b.is_ascii_digit())
}

/// What is left in the folder after a recording that did not end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Left {
    /// A film to tell the user of, and the names it gets with that.
    Film(FilmName),
    /// A copy that was not done. Its film is there under another name.
    Scratch,
}

impl Left {
    /// Only for names that this program gives.
    pub fn of(leaf: &str) -> Option<Self> {
        let (time, rest) = began(leaf)?;
        let ends = |mark: &str, end: &str| {
            let number = rest.strip_prefix(mark)?.strip_suffix(end)?;
            let counted = || number.strip_prefix(" (")?.strip_suffix(')').filter(|n| !n.is_empty() && digits(n));
            (number.is_empty() || counted().is_some()).then_some(())
        };
        if ends(WORKING, ".mp4").is_some() {
            Some(Self::Film(FilmName(format!("{PREFIX}{time}{LEFT}"))))
        } else {
            ends(SCRATCH, ".tmp").map(|()| Self::Scratch)
        }
    }
}

/// How far the picture of a screen that stands on its side or its head is
/// turned from what the graphics card gives, clockwise in quarters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    None,
    Quarter,
    Half,
    ThreeQuarters,
}

impl Turn {
    /// Where a part of the screen is in what the card gives. Both rectangles
    /// start at the upper left corner of their picture. `size` is that of the
    /// screen as the user sees it.
    pub fn source(self, part: DesktopRect, (width, height): (i32, i32)) -> DesktopRect {
        let r = part;
        let (left, top, right, bottom) = match self {
            Self::None => (r.left, r.top, r.right, r.bottom),
            Self::Quarter => (r.top, width - r.right, r.bottom, width - r.left),
            Self::Half => (width - r.right, height - r.bottom, width - r.left, height - r.top),
            Self::ThreeQuarters => (height - r.bottom, r.left, height - r.top, r.right),
        };
        DesktopRect { left, top, right, bottom }
    }

    /// The part from [`Self::source`], upright and without padding. `size` is
    /// that of the part as the user sees it.
    pub fn upright(self, rows: &[u8], pitch: usize, (width, height): (usize, usize), out: &mut Vec<u8>) {
        out.resize(width * height * 4, 0);
        for (y, line) in out.chunks_exact_mut(width * 4).enumerate() {
            if self == Self::None {
                line.copy_from_slice(&rows[y * pitch..][..width * 4]);
                continue;
            }
            for (x, pixel) in line.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let (column, row) = match self {
                    Self::Quarter => (y, width - 1 - x),
                    Self::Half => (width - 1 - x, height - 1 - y),
                    _ => (height - 1 - y, x),
                };
                pixel.copy_from_slice(&rows[row * pitch + column * 4..][..4]);
            }
        }
    }
}
