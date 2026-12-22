//! Image copy preparation and nonblocking clipboard retries (SC-REQ-301–303).
//! The adapter is supplied by the caller. Nothing here can reach the system.
use super::Image;
use ft_shot_core::notice::Notice;

#[cfg(test)]
mod tests;

/// A packed bitmap, with no file header, colour profile or companion formats.
/// Kept opaque so pixel data cannot accidentally enter diagnostics.
pub struct DibV5(Vec<u8>);

impl DibV5 {
    /// CF_DIBV5, the only format offered for image copies.
    pub const FORMAT: u32 = 17;

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

/// Prepare the entire image before starting the one-second retry window.
pub fn prepare(image: &Image<'_>) -> Result<Pending<DibV5>, Notice> {
    pack(image, |bytes, len| {
        bytes
            .try_reserve_exact(len)
            .map_err(|_| Notice::OutOfMemory)
    })
    .map(Pending::new)
}

fn pack(
    image: &Image<'_>,
    reserve: impl FnOnce(&mut Vec<u8>, usize) -> Result<(), Notice>,
) -> Result<DibV5, Notice> {
    // https://learn.microsoft.com/windows/win32/api/wingdi/ns-wingdi-bitmapv5header
    const HEADER: usize = 124;
    let width = i32::try_from(image.width).map_err(|_| Notice::CopyFailed)?;
    let height = i32::try_from(image.height).map_err(|_| Notice::CopyFailed)?;
    if width == 0 || height == 0 {
        return Err(Notice::CopyFailed);
    }
    let size = image
        .width
        .checked_mul(image.height)
        .and_then(|n| n.checked_mul(4))
        .ok_or(Notice::CopyFailed)?;
    if size as usize != image.bgra.len() {
        return Err(Notice::CopyFailed);
    }
    let len = HEADER
        .checked_add(image.bgra.len())
        .ok_or(Notice::OutOfMemory)?;
    let mut bytes = Vec::new();
    reserve(&mut bytes, len)?;
    bytes.resize(HEADER, 0);
    bytes[0..4].copy_from_slice(&(HEADER as u32).to_le_bytes());
    bytes[4..8].copy_from_slice(&width.to_le_bytes());
    // Negative height keeps the helper's top-down rows. At 32 bpp each
    // row already ends on a DWORD boundary, even for odd widths.
    bytes[8..12].copy_from_slice(&(-height).to_le_bytes());
    bytes[12..14].copy_from_slice(&1u16.to_le_bytes());
    bytes[14..16].copy_from_slice(&32u16.to_le_bytes());
    bytes[16..20].copy_from_slice(&3u32.to_le_bytes()); // BI_BITFIELDS
    bytes[20..24].copy_from_slice(&size.to_le_bytes());
    bytes[40..44].copy_from_slice(&0x00ff_0000u32.to_le_bytes());
    bytes[44..48].copy_from_slice(&0x0000_ff00u32.to_le_bytes());
    bytes[48..52].copy_from_slice(&0x0000_00ffu32.to_le_bytes());
    bytes[52..56].copy_from_slice(&0xff00_0000u32.to_le_bytes());
    bytes[56..60].copy_from_slice(&0x7352_4742u32.to_le_bytes()); // LCS_sRGB
    bytes[108..112].copy_from_slice(&4u32.to_le_bytes()); // LCS_GM_IMAGES
    bytes.extend_from_slice(image.bgra);
    Ok(DibV5(bytes))
}

/// The adapter must leave the clipboard unchanged on every non-success except
/// Cleared: the old contents were gone when the system refused the new ones.
/// Busy returns the original payload, with no clipboard lock held.
pub enum Attempt<T> {
    Committed,
    Busy(T),
    Failed,
    Cleared,
    OutOfMemory,
}

#[must_use]
pub enum Progress<T> {
    Retry { pending: Pending<T>, at_ms: u64 },
    Finished(Notice),
}

/// Single-use operation. Drop it on cancellation, without posting a notice.
/// The timer owns only the wakeup, never a second copy of the payload.
#[must_use]
pub struct Pending<T> {
    payload: T,
    deadline_ms: Option<u64>,
    next_ms: u64,
}

impl<T> Pending<T> {
    pub fn new(payload: T) -> Self {
        Self {
            payload,
            deadline_ms: None,
            next_ms: 0,
        }
    }

    /// Call on the owning event loop with the same monotonic millisecond
    /// clock for each tick. A late timer never gets a post-deadline attempt.
    pub fn poll(mut self, now_ms: u64, commit: impl FnOnce(T) -> Attempt<T>) -> Progress<T> {
        let deadline = *self
            .deadline_ms
            .get_or_insert_with(|| now_ms.saturating_add(1_000));
        if now_ms >= deadline {
            return Progress::Finished(Notice::CopyFailed);
        }
        if now_ms >= self.next_ms {
            match commit(self.payload) {
                Attempt::Committed => return Progress::Finished(Notice::Copied),
                Attempt::Failed => return Progress::Finished(Notice::CopyFailed),
                Attempt::Cleared => return Progress::Finished(Notice::CopyFailedCleared),
                Attempt::OutOfMemory => return Progress::Finished(Notice::OutOfMemory),
                Attempt::Busy(payload) => {
                    self.payload = payload;
                    self.next_ms = now_ms.saturating_add(10).min(deadline);
                }
            }
        }
        Progress::Retry {
            at_ms: self.next_ms,
            pending: self,
        }
    }
}
