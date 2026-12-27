use super::{dib, u32_at};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Png,
    Jpeg,
    Bmp,
    Gif,
}

/// Bytes from the start of a file that are enough for `sniff`.
pub const HEAD: usize = 18;

/// SC-REQ-907, SC-EDGE-903. Contents alone decide, never the file name.
pub fn sniff(head: &[u8]) -> Option<Kind> {
    if head.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(Kind::Png)
    } else if head.starts_with(b"\xff\xd8\xff") {
        Some(Kind::Jpeg)
    } else if head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a") {
        Some(Kind::Gif)
    } else if head.starts_with(b"BM")
        // Two letters also start plain text. Ask for a known header as well.
        && u32_at(head, dib::FILE_HEADER).is_some_and(dib::known_header)
    {
        Some(Kind::Bmp)
    } else {
        None
    }
}
