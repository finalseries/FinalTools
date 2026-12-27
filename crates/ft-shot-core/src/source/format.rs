//! Which clipboard format to read (SC-REQ-901, 902).
//!
//! Windows lists what the source placed first, followed by the formats it can
//! synthesize from that. Measured on a private window station:
//! - Only a bitmap handle: BITMAP, DIB, V5. Asking for V5 first makes the DIB
//!   that later readers get a broken one, so DIB is always asked for first.
//! - A synthesized V5 never declares alpha.
//!
//! <https://learn.microsoft.com/en-us/windows/win32/dataxchg/clipboard-formats>
use super::{dib, Error, Pixels};

pub const BITMAP: u32 = 2;
pub const DIB: u32 = 8;
pub const V5: u32 = 17;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plan {
    /// Certainly placed by the source.
    V5,
    /// Read both, in this order, then `choose`.
    DibThenV5 { v5_placed: bool },
}

/// None if there is no picture (SC-REQ-903). `listed` is in clipboard order
/// and may contain any other format.
pub fn plan(listed: &[u32]) -> Option<Plan> {
    let at = |format| listed.iter().position(|&f| f == format);
    let (bitmap, dib, v5) = (at(BITMAP), at(DIB), at(V5));
    bitmap.or(dib).or(v5)?;
    let v5_before = |other: Option<usize>| v5.zip(other).is_some_and(|(v5, other)| v5 < other);
    Some(if v5_before(bitmap) || v5.is_some() && dib.is_none() {
        Plan::V5
    } else {
        // Windows lists a synthesized V5 last.
        Plan::DibThenV5 {
            v5_placed: v5_before(dib),
        }
    })
}

/// After `Plan::DibThenV5`.
pub fn choose(dib: &[u8], v5: Option<&[u8]>, v5_placed: bool) -> Result<Pixels, Error> {
    match v5 {
        Some(v5) if v5_placed || dib::declares_alpha(v5) => {
            dib::from_clipboard(v5, dib::Alpha::AsDeclared)
        }
        _ => dib::from_clipboard(dib, dib::Alpha::Ignored),
    }
}
