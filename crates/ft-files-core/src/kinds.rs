//! Common kinds of files, told by their extension, and when a file of one changed last (14's REQ-1449 to REQ-1451).

/// The extensions that are kept with a date, and that can be typed to see the files that changed last.
const KINDS: [&str; 41] = [
    "pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "csv", "txt", "md", "rtf", "epub", // documents
    "jpg", "jpeg", "png", "gif", "webp", "bmp", "svg", "heic", "tif", "tiff", "psd", // pictures
    "mp4", "mkv", "mov", "avi", "webm", "wmv", // films
    "mp3", "wav", "flac", "m4a", "aac", "ogg", // sound
    "zip", "rar", "7z", // archives
    "odt", "ods", "odp", // documents of other programs
];

/// What has an `x` at the end since 2007 and is meant without it too.
const OLDER: [&str; 3] = ["doc", "xls", "ppt"];

/// The kind of a file with this name, in its folded form if it has one.
pub fn of(name: &[u8]) -> Option<&'static str> {
    let dot = name.iter().rposition(|b| *b == b'.')?;
    let end = &name[dot + 1..];
    KINDS.into_iter().find(|k| k.as_bytes().eq_ignore_ascii_case(end))
}

/// The kind that was typed, with or without a dot before it; `text` is folded.
pub fn typed(text: &str) -> Option<&'static str> {
    let text = text.strip_prefix('.').unwrap_or(text);
    KINDS.into_iter().find(|k| *k == text)
}

/// Whether a file of the kind `has` is meant by `typed`.
pub fn is_meant(typed: &str, has: &str) -> bool {
    typed == has || (OLDER.contains(&typed) && has.strip_suffix('x') == Some(typed))
}

/// When a file changed last: when it was written or when it was put where it is, whichever came later (REQ-1450). All
/// are seconds since 1601. A time that has not come yet is a wrong one, but clocks may differ by a day.
pub fn changed(created: u64, written: u64, now: u64) -> u64 {
    [created, written].into_iter().filter(|t| *t <= now + 24 * 3600).max().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_are_told_by_the_end_of_a_name() {
        for (name, kind) in [
            ("a.PDF", Some("pdf")),
            (".7z", Some("7z")),
            ("a.pdf.docx", Some("docx")),
            ("报告.xlsx", Some("xlsx")),
            ("pdf", None),
            ("a.pdfx", None),
            ("a.pdf ", None),
            ("a.", None),
        ] {
            assert_eq!(of(name.as_bytes()), kind, "{name}");
        }
        assert_eq!([".pdf", "pdf", "..pdf", "a.pdf", "exe", ""].map(typed), [Some("pdf"), Some("pdf"), None, None, None, None]);
        assert!(is_meant("doc", "docx") && is_meant("doc", "doc") && !is_meant("docx", "doc") && !is_meant("pdf", "docx"));
    }

    #[test]
    fn the_later_time_counts_unless_it_has_not_come_yet() {
        let now = 10_000_000;
        assert_eq!(changed(5, 9, now), 9);
        assert_eq!(changed(9, 5, now), 9);
        assert_eq!(changed(5, now + 100_000, now), 5);
        assert_eq!(changed(now + 100_000, now + 100_000, now), 0);
    }
}
