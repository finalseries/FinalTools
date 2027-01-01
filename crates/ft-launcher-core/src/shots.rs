//! Screenshots, recordings and pictures among the results (15-shots): what the session keeps of them. The host finds
//! them and opens them.

use ft_shots_core::index::{Found, Hit, FEW, FEW_BY_TEXT, MOST};
use ft_shots_core::query::Asked;
use ft_shots_core::{Class, Place};

use crate::session::Section;

/// The menu of one (15's REQ-1523), in this order. `Open` is what `Enter` does with a file, and stands in no menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShotItem {
    Open,
    CopyPicture,
    /// The file of a recording itself.
    CopyFile,
    Pin,
    OpenLocation,
    CopyPath,
}

/// The menu of `hit`; `pins` while there is an extension that has 贴图.
pub fn menu(hit: &Hit, pins: bool) -> Vec<ShotItem> {
    let picture = hit.class != Class::Film;
    let path = match &hit.place {
        Place::File(p) => Some(p),
        Place::Clip(_) => None,
    };
    // A path that is no text would be another one when copied.
    let written = path.is_some_and(|p| String::from_utf16(p).is_ok());
    let offered = |i: &ShotItem| match i {
        ShotItem::Open => false,
        ShotItem::CopyPicture => picture,
        ShotItem::CopyFile => !picture && written,
        ShotItem::Pin => picture && pins,
        ShotItem::OpenLocation => path.is_some(),
        ShotItem::CopyPath => written,
    };
    [ShotItem::CopyPicture, ShotItem::CopyFile, ShotItem::Pin, ShotItem::OpenLocation, ShotItem::CopyPath].into_iter().filter(offered).collect()
}

/// The two parts of the results, each with its own 显示更多 (REQ-1517).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShotPart {
    /// Of the category that was typed, or of the search in the text of pictures.
    Main,
    /// 其他图片
    Others,
}

/// The last answer.
pub(crate) struct ShotsFound {
    /// It was asked for after 显示更多.
    pub all: bool,
    pub found: Found,
}

/// One part as it shows.
pub(crate) struct PartShown {
    pub part: ShotPart,
    /// None for what was found without a category word, as for the first files.
    pub heading: Option<Section>,
    pub hits: Vec<Hit>,
    /// How many were found: known to be of use once all of them were asked for.
    pub total: Option<u64>,
    pub more: bool,
}

impl ShotsFound {
    /// Whether the person may be asked about reading pictures: never for recordings, whose pictures are not read (REQ-1518).
    pub fn asks_to_read(&self) -> bool {
        self.found.needs_reading && self.found.asked == Asked::Shots
    }

    /// What shows, without what turned out to be gone; `all` for each part after its 显示更多.
    pub fn shown(&self, all: impl Fn(ShotPart) -> bool, gone: impl Fn(&Place) -> bool) -> Vec<PartShown> {
        let f = &self.found;
        let by_text = f.asked == Asked::Text;
        let heading = match f.asked {
            Asked::Shots => Some(Section::Shots),
            Asked::Films => Some(Section::Films),
            Asked::Text => None,
        };
        let part = |part: ShotPart, heading, hits: &[Hit], total: u64| {
            // Until the answer with all of them comes, the first ones and 显示更多 stay as they are.
            let chosen = !by_text && all(part);
            let most = match (by_text, chosen) {
                (true, _) => FEW_BY_TEXT,
                (false, true) => MOST,
                (false, false) => FEW,
            };
            let mut there: Vec<Hit> = hits.iter().filter(|h| !gone(&h.place)).cloned().collect();
            let total = total.saturating_sub((hits.len() - there.len()) as u64);
            there.truncate(most);
            let more = !by_text && !(chosen && self.all) && total > there.len() as u64;
            PartShown { part, heading, total: (chosen && self.all).then_some(total), more, hits: there }
        };
        let others: (&[Hit], u64) = if by_text { (&[], 0) } else { (&f.others, f.others_total) };
        let parts = [part(ShotPart::Main, heading, &f.main, f.main_total), part(ShotPart::Others, Some(Section::OtherPictures), others.0, others.1)];
        parts.into_iter().filter(|p| !p.hits.is_empty() || p.more).collect()
    }
}
