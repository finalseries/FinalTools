//! What the frames so far amount to, and what to say about it.
use super::preview::Picture;
use ft_common::tr;
use ft_screenshot::pin::PinImage;
use ft_shot_core::{
    notice::Notice,
    region::DesktopRect,
    stitch::{Error, Step, Stitcher},
};

/// A frame in the middle of a redraw fits nothing, and the next one does.
const PATIENCE: u64 = 400;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    /// There is no first frame. What is scrolled away now would be missing.
    Wait,
    Start,
    Size(usize, usize),
    Behind,
    Lost,
    /// Something was over a part of the page in every frame so far, or went its
    /// own way beside it.
    Covered,
    Full,
}

impl Status {
    pub fn text(&self) -> String {
        match self {
            Self::Wait => tr!("请稍候", "Please wait"),
            Self::Start => tr!("向下滚动页面", "Scroll the page down"),
            Self::Size(width, height) => return format!("{width} × {height}"),
            Self::Behind => tr!("请继续向下滚动", "Keep scrolling down"),
            Self::Lost => tr!("接不上，请往回滚一点", "Can’t match the page. Scroll back a little"),
            Self::Covered => tr!("内容可能不全，可再按完成", "Some content may be missing. Click Done"),
            Self::Full => tr!("已到长度上限，请完成", "Length limit reached. Click Done"),
        }
        .to_owned()
    }
}

pub struct Progress {
    size: (usize, usize),
    picture: Option<Stitcher>,
    status: Status,
    /// Since when no frame fits.
    lost: Option<u64>,
}

impl Progress {
    pub fn new(region: DesktopRect) -> Self {
        Self {
            size: (region.width() as usize, region.height() as usize),
            picture: None,
            status: Status::Wait,
            lost: None,
        }
    }

    pub fn status(&self) -> &Status {
        &self.status
    }

    pub fn started(&self) -> bool {
        self.picture.is_some()
    }

    /// How it goes on, and whether the user has to come back.
    pub fn lost(&self) -> bool {
        self.status == Status::Lost
    }

    pub fn picture(&self) -> Option<Picture<'_>> {
        self.picture.as_ref().map(|picture| Picture {
            width: picture.width(),
            bgra: picture.pixels(),
        })
    }

    /// Only the first frame can fail. Later ones leave the picture as it is.
    pub fn frame(&mut self, bgra: &[u8], now: u64) -> Result<(), Notice> {
        self.take(bgra, now, false)
    }

    /// As `frame`, for the view that is to be the end of the picture.
    pub fn last_frame(&mut self, bgra: &[u8], now: u64) -> Result<(), Notice> {
        self.take(bgra, now, true)
    }

    fn take(&mut self, bgra: &[u8], now: u64, last: bool) -> Result<(), Notice> {
        let (width, height) = self.size;
        let Some(picture) = &mut self.picture else {
            let first = Stitcher::new(width, height, bgra).map_err(|e| match e {
                Error::Size => Notice::CaptureFailed,
                Error::OutOfMemory => Notice::OutOfMemory,
            })?;
            self.picture = Some(first);
            self.status = Status::Start;
            self.lost = None;
            return Ok(());
        };
        let step = if last {
            picture.feed_last(bgra)
        } else {
            picture.feed(bgra)
        };
        self.follow(step, now);
        Ok(())
    }

    /// The screen shows the same as with the last frame.
    pub fn same(&mut self, now: u64) {
        // That frame can still wait for a better one, or be further up.
        let step = self.picture.as_mut().and_then(Stitcher::rest);
        self.rested(step, now);
    }

    pub(super) fn rested(&mut self, step: Option<Result<Step, Error>>, now: u64) {
        match step {
            Some(step) => self.follow(step, now),
            None if self.lost.is_some() => self.missed(now),
            None => (),
        }
    }

    fn follow(&mut self, step: Result<Step, Error>, now: u64) {
        let (width, height) = self.size;
        let Some(picture) = &self.picture else { return };
        // The user has been told, and nothing is new.
        let told = match step {
            Ok(Step::Still | Step::Behind) => self.status == Status::Covered,
            Ok(Step::Near) => matches!(self.status, Status::Covered | Status::Full),
            _ => false,
        };
        if told {
            self.lost = None;
            return;
        }
        let now_high = picture.height();
        self.status = match step {
            Ok(Step::Still | Step::Near | Step::Added(_)) if now_high == height => Status::Start,
            Ok(Step::Still | Step::Near | Step::Added(_)) => Status::Size(width, now_high),
            Ok(Step::Behind) => Status::Behind,
            Ok(Step::Full) | Err(Error::OutOfMemory) => Status::Full,
            Ok(Step::Lost) | Err(Error::Size) => {
                return self.missed(now);
            }
        };
        self.lost = None;
    }

    /// As if the next rows had no room.
    #[cfg(test)]
    pub fn fill_up(&mut self) {
        self.status = Status::Full;
    }

    /// There was no frame, or none that fits.
    pub fn missed(&mut self, now: u64) {
        let since = *self.lost.get_or_insert(now);
        if now.saturating_sub(since) >= PATIENCE {
            self.status = Status::Lost;
        }
    }

    /// Whether it can end here. Not if the last view is not in the picture, or a
    /// part of the page is covered, and that is news to the user, who has
    /// `known`. Then it is the status now, and to finish once more is to go
    /// without that part.
    pub fn settled(&mut self, known: [Option<&Status>; 2]) -> bool {
        if self.lost.is_some() && self.started() {
            self.status = Status::Lost;
        }
        let covered = self.picture.as_ref().is_some_and(Stitcher::covered);
        let sized = matches!(self.status, Status::Size(..) | Status::Behind);
        if covered && sized {
            self.status = Status::Covered;
        }
        let missing = matches!(self.status, Status::Lost | Status::Covered | Status::Full);
        !missing || known.contains(&Some(&self.status))
    }

    /// Hands the picture to `take`, which says whether it worked out. It is
    /// still here afterwards, for another try or to go on.
    pub fn finish(&self, take: impl FnOnce(PinImage) -> bool) -> Result<bool, Notice> {
        let Some(picture) = &self.picture else {
            return Ok(false);
        };
        let (width, height) = (picture.width() as u32, picture.height() as u32);
        let image = PinImage::from_slice(width, height, picture.pixels())?;
        Ok(take(image))
    }
}
