//! Screenshots, recordings and pictures among the results (15-shots): what the session keeps of them. The host finds
//! them and opens them.

/// The menu of one (15's REQ-1523), in this order. `Open` is what `Enter` does with a file, and stands in no menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShotItem {
    Open,
    CopyPicture,
    Pin,
    OpenLocation,
    CopyPath,
}
