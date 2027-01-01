//! A GIF from a film (SC-REQ-1145 to 1152): what can be chosen, which pictures
//! it gets and when, and how the end is told. Its time goes in hundredths of a
//! second.
use super::{Ended, SECOND};
use crate::notice::Notice;
use ft_common::{tr, trf};
use serde::{Deserialize, Serialize};

/// What a recording leaves behind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    #[default]
    Mp4,
    Gif,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GifSize {
    #[default]
    Full,
    ThreeQuarters,
    Half,
}

impl GifSize {
    pub const ALL: [Self; 3] = [Self::Full, Self::ThreeQuarters, Self::Half];

    pub fn label(self) -> &'static str {
        match self {
            Self::Full => tr!("原尺寸", "Full"),
            Self::ThreeQuarters => "75%",
            Self::Half => "50%",
        }
    }

    /// Of a film with these sides.
    pub fn of(self, (width, height): (u32, u32)) -> (u32, u32) {
        let percent = match self {
            Self::Full => 100,
            Self::ThreeQuarters => 75,
            Self::Half => 50,
        };
        let side = |n: u32| ((n * percent + 50) / 100).max(1);
        (side(width), side(height))
    }
}

/// Pictures in a second.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GifRate {
    Ten,
    #[default]
    Fifteen,
    Twenty,
}

impl GifRate {
    pub const ALL: [Self; 3] = [Self::Ten, Self::Fifteen, Self::Twenty];

    pub fn per_second(self) -> u32 {
        match self {
            Self::Ten => 10,
            Self::Fifteen => 15,
            Self::Twenty => 20,
        }
    }
}

/// What is chosen beside a recording. It belongs to this computer, so it is not
/// one of the settings and in no backup.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Choices {
    pub format: Format,
    pub size: GifSize,
    pub rate: GifRate,
}

/// Which pictures of a film a GIF gets. A film with fewer of them gives all it
/// has.
#[derive(Clone, Copy, Debug)]
pub struct Beat {
    rate: u64,
    next: u64,
    last: Option<u64>,
}

impl Beat {
    /// A file keeps the times a little less exactly than they were given.
    const NEAR: u64 = SECOND / 500;
    /// The least a picture can last. Many programs show a shorter one for
    /// longer.
    pub const LEAST: u64 = 2;
    /// A film without gaps has a picture within this of each even time.
    const EVEN: u64 = SECOND / 25;

    pub fn new(rate: GifRate) -> Self {
        Self { rate: rate.per_second().into(), next: 0, last: None }
    }

    /// When the picture at this time of the film begins in the GIF. None if it
    /// is left out.
    pub fn take(&mut self, at: u64) -> Option<u64> {
        let turn = (at + Self::NEAR) * self.rate / SECOND;
        if turn < self.next {
            return None;
        }
        self.next = turn + 1;
        // Even times look best, but what comes after a gap has its own.
        let begins = if at > turn * SECOND / self.rate + Self::EVEN {
            (at * 100 + SECOND / 2) / SECOND
        } else {
            (turn * 100 + self.rate / 2) / self.rate
        };
        let begins = self.last.map_or(begins, |last| begins.max(last + Self::LEAST));
        self.last = Some(begins);
        Some(begins)
    }

    /// When the last picture is over, which began at `last`.
    pub fn end(film: u64, last: u64) -> u64 {
        ((film * 100 + SECOND / 2) / SECOND).max(last + Self::LEAST)
    }
}

/// Why there is no GIF.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unmade {
    Cancelled,
    DiskLow,
    /// The most that the disk's format takes in one file.
    FileFull,
    Write,
    Read,
    /// The film is not where it was.
    Gone,
}

impl Unmade {
    /// `film` is the name of the file that is there all the same, and `ended` how
    /// its recording ended, if that is not told yet.
    pub fn text(self, ended: Ended, film: &str) -> String {
        let stopped = ended != Ended::Finished;
        let why = match self {
            Self::Cancelled if stopped => {
                let said = ended.text(film);
                return trf!("已取消制作 GIF。{said}", "GIF canceled. {said}");
            }
            Self::Cancelled => return trf!("已取消制作 GIF，视频还在：{film}", "GIF canceled. The video is in {film}"),
            Self::DiskLow => tr!("磁盘空间不足", "the disk is almost full"),
            Self::FileFull => tr!("文件已达磁盘格式的上限", "the file reached this disk’s size limit"),
            Self::Write => tr!("无法写入文件", "the file couldn’t be written"),
            Self::Read => tr!("无法读取视频", "the video couldn’t be read"),
            Self::Gone => return Notice::GifNoFilm.text(),
        };
        if stopped {
            let said = ended.text(film);
            return trf!("没有做成 GIF：{why}。{said}", "Couldn’t make the GIF because {why}. {said}");
        }
        trf!("没有做成 GIF：{why}。视频还在：{film}", "Couldn’t make the GIF because {why}. The video is in {film}")
    }
}

/// As it is told of a GIF: with one digit after the point while that says much.
pub fn size_text(bytes: u64) -> String {
    const MB: u64 = 1 << 20;
    match bytes {
        0..104_858 => format!("{} KB", bytes.div_ceil(1024)),
        104_858..10_433_332 => {
            let tenths = (bytes * 10 + MB / 2) / MB;
            format!("{}.{} MB", tenths / 10, tenths % 10)
        }
        _ => format!("{} MB", (bytes + MB / 2) / MB),
    }
}

/// The same for a GIF that is there. `ended` is how its recording ended.
pub fn made_text(ended: Ended, file: &str, bytes: u64) -> String {
    let size = size_text(bytes);
    ended.text(&trf!("{file}（{size}）", "{file} ({size})"))
}

/// The same if the film was to go and could not be deleted.
pub fn both_text(made: &str, film: &str) -> String {
    trf!("{made}。视频没能删除，还在：{film}", "{made}. The video couldn’t be deleted and is still in {film}")
}

/// While it is made.
pub fn making_text(percent: u32, bytes: u64) -> String {
    let size = size_text(bytes);
    trf!("正在制作 GIF… {percent}%，{size}", "Making GIF… {percent}%, {size}")
}
