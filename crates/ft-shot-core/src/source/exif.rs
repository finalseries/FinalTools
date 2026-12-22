//! Only the orientation is read. Anything unexpected leaves the picture as it
//! is stored (SC-REQ-914).
//! <https://learn.microsoft.com/en-us/windows/win32/properties/props-system-photo-orientation>

const TAG: u16 = 0x0112;
const SHORT: u16 = 3;

/// The value 1 to 8, where 1 is upright.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Orientation(u8);

impl Default for Orientation {
    fn default() -> Self {
        Self(1)
    }
}

impl Orientation {
    pub fn new(value: u16) -> Option<Self> {
        match value {
            1..=8 => Some(Self(value as u8)),
            _ => None,
        }
    }

    pub fn value(self) -> u8 {
        self.0
    }

    /// Whether turning the picture upright exchanges its width and height.
    pub fn swaps_sides(self) -> bool {
        self.0 >= 5
    }

    /// `tiff` starts at the byte order mark.
    pub(super) fn read(tiff: &[u8]) -> Self {
        find(tiff).and_then(Self::new).unwrap_or_default()
    }
}

fn find(tiff: &[u8]) -> Option<u16> {
    let big = match tiff.get(..4)? {
        b"MM\0*" => true,
        b"II*\0" => false,
        _ => return None,
    };
    let u16_at = |at: usize| {
        let field = *tiff.get(at..)?.first_chunk()?;
        Some(if big {
            u16::from_be_bytes(field)
        } else {
            u16::from_le_bytes(field)
        })
    };
    let u32_at = |at: usize| {
        let field = *tiff.get(at..)?.first_chunk()?;
        Some(if big {
            u32::from_be_bytes(field)
        } else {
            u32::from_le_bytes(field)
        })
    };
    let directory = usize::try_from(u32_at(4)?).ok()?;
    let entries = usize::from(u16_at(directory)?);
    // All of them must be there, even past the one that is read.
    tiff.get(directory..)?.get(..2 + entries * 12)?;
    let mut found = None;
    for i in 0..entries {
        let at = directory.checked_add(2 + i * 12)?;
        if u16_at(at)? != TAG {
            continue;
        }
        // Two values contradict each other.
        if found.is_some() || u16_at(at + 2)? != SHORT || u32_at(at + 4)? != 1 {
            return None;
        }
        found = Some(u16_at(at + 8)?);
    }
    found
}
