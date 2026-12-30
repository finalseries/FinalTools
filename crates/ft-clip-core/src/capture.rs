//! The capture decision for one copy, in the order of REQ-214. [`crate::history::History::collect`] runs the
//! stages; each stage reads from the [`Clipboard`] only what it needs, so content the sensitive-format check
//! excludes is never read, sized or attributed to a source (REQ-210).

use crate::content::{Content, TextShape};
use crate::model::{metered, FirstCopy, ItemId, Kind, SourceId, Time};
use crate::settings::ClipSettings;

/// REQ-210 (公开文档 P4).
pub const EXCLUDE_FROM_MONITOR: &str = "ExcludeClipboardContentFromMonitorProcessing";
/// REQ-210 (黑盒观察 P18).
pub const VIEWER_IGNORE: &str = "Clipboard Viewer Ignore";
/// REQ-211 (公开文档 P4).
pub const CAN_INCLUDE_IN_HISTORY: &str = "CanIncludeInClipboardHistory";

/// The system clipboard during one copy, as the adapter reads it.
pub trait Clipboard {
    /// Whether a format registered under this name is present.
    fn has(&self, name: &str) -> bool;
    /// The data of a present format, or `None` when it cannot be read. Asked only for
    /// [`CAN_INCLUDE_IN_HISTORY`].
    fn data(&self, name: &str) -> Option<Vec<u8>>;
    /// What the classification and the single-item limits look at, read without copying any content out.
    fn shape(&self) -> Shape;
    /// The content of the kind the classification chose; `None` when it could not be read (REQ-204).
    fn read(&self, kind: Kind) -> Option<Content>;
    /// The application in the foreground at the copy (REQ-202).
    fn source(&self) -> SourceId;
    /// Who put the picture there and whether web content came with it (REQ-202), for a copy made at `at`. Asked only
    /// for an image that becomes a new item.
    fn first_copy(&self, _at: Time) -> Option<FirstCopy> {
        None
    }
}

/// The registered name of HTML on the clipboard.
pub const HTML_FORMAT: &str = "HTML Format";
/// How much of it [`web_picture`] looks at: the tag of the one picture is near the start.
const HTML_LOOKED_AT: usize = 64 * 1024;

/// Whether the HTML that came with a picture says it is from a web page. Browsers put HTML that names the picture's
/// address. But programs that are no browsers put HTML too, with the picture as a file of this computer: that says
/// nothing of a page. HTML that names no picture counts as a page, and so does HTML too long to see all its pictures,
/// since a doubtful image is no screenshot (15-shots' SAFE-1508).
pub fn web_picture(html: &[u8]) -> bool {
    let whole = html.len() <= HTML_LOOKED_AT;
    let mut rest = &html[..html.len().min(HTML_LOOKED_AT)];
    let mut local = false;
    while let Some(at) = rest.iter().position(|b| *b == b'<') {
        rest = &rest[at + 1..];
        if rest.starts_with(b"!--") {
            rest = after_comment(rest);
            continue;
        }
        if let Some(b'!' | b'?') = rest.first() {
            rest = find(rest, b">").map_or(&[], |end| &rest[end..]);
            continue;
        }
        if let [b'/', b, ..] = rest {
            // What an end tag holds is no tag of its own.
            if b.is_ascii_alphabetic() {
                rest = &rest[tag_end(rest)..];
            }
            continue;
        }
        if !rest.first().is_some_and(u8::is_ascii_alphabetic) {
            continue;
        }
        let tag = &rest[..tag_end(rest)];
        rest = &rest[tag.len()..];
        let (name, inside) = tag.split_at(tag.iter().position(|b| b.is_ascii_whitespace() || *b == b'/').unwrap_or(tag.len()));
        if name.eq_ignore_ascii_case(b"img") {
            if !source_of(inside).is_some_and(local_file) {
                return true;
            }
            local = true;
        } else if TEXT_ALONE.iter().any(|t| name.eq_ignore_ascii_case(t)) {
            // Up to the end tag; one of another name is part of the text.
            let ends = |w: &[u8]| {
                let after = w[name.len() + 2];
                w.starts_with(b"</") && w[2..name.len() + 2].eq_ignore_ascii_case(name) && (after.is_ascii_whitespace() || matches!(after, b'/' | b'>'))
            };
            rest = rest.windows(name.len() + 3).position(ends).map_or(&[], |end| &rest[end..]);
        }
    }
    !local || !whole
}

/// The elements in which a `<` begins no tag.
const TEXT_ALONE: [&[u8]; 8] = [b"script", b"style", b"textarea", b"title", b"xmp", b"iframe", b"noembed", b"noframes"];

/// What comes after the comment that begins at this `!--`. `<!-->` and `<!--->` are whole ones, and `--!>` ends one too.
fn after_comment(html: &[u8]) -> &[u8] {
    let ends = [find(&html[1..], b"-->").map(|at| at + 4), find(&html[3..], b"--!>").map(|at| at + 7)];
    ends.into_iter().flatten().min().map_or(&[], |end| &html[end..])
}

fn find(html: &[u8], what: &[u8]) -> Option<usize> {
    html.windows(what.len()).position(|w| w == what)
}

/// The value of the `src` attribute, from its first character on.
fn source_of(tag: &[u8]) -> Option<&[u8]> {
    let mut rest = tag;
    loop {
        // Attribute by attribute: the value of another one may look like this one.
        rest = &rest[rest.iter().position(|b| !b.is_ascii_whitespace() && *b != b'/')?..];
        let end = rest.iter().skip(1).position(|&b| b.is_ascii_whitespace() || matches!(b, b'=' | b'/')).map_or(rest.len(), |n| n + 1);
        let name;
        (name, rest) = rest.split_at(end);
        let Some(value) = rest.trim_ascii_start().strip_prefix(b"=") else { continue };
        let value = value.trim_ascii_start();
        let (value, quote) = match value {
            [q @ (b'"' | b'\''), inside @ ..] => (inside, Some(*q)),
            _ => (value, None),
        };
        if name.eq_ignore_ascii_case(b"src") {
            return Some(value.trim_ascii_start());
        }
        let ends = |b: &u8| quote.map_or(b.is_ascii_whitespace(), |q| *b == q);
        rest = &value[value.iter().position(ends)? + usize::from(quote.is_some())..];
    }
}

/// Where the tag ends whose inside begins here: a `>` in quotes is part of a value.
fn tag_end(html: &[u8]) -> usize {
    let (mut quote, mut before) = (None, b' ');
    for (at, &b) in html.iter().enumerate() {
        match quote {
            Some(q) if b == q => quote = None,
            Some(_) => {}
            None if b == b'>' => return at,
            None if matches!(b, b'"' | b'\'') && before == b'=' => quote = Some(b),
            None => {}
        }
        if !b.is_ascii_whitespace() {
            before = b;
        }
    }
    html.len()
}

fn local_file(src: &[u8]) -> bool {
    src.get(..5).is_some_and(|s| s.eq_ignore_ascii_case(b"file:"))
        || src.starts_with(b"\\\\")
        || matches!(src, [drive, b':', b'\\' | b'/', ..] if drive.is_ascii_alphabetic())
}

/// The standard content present on the clipboard.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shape {
    /// Disk paths in the file list; 0 when there is none (REQ-215, REQ-216).
    pub file_paths: u32,
    /// A standard bitmap format (`CF_BITMAP`, `CF_DIB` or `CF_DIBV5`) and its size in pixels (REQ-217). One
    /// with a width or height of 0 is not a valid picture and does not count as a bitmap.
    pub bitmap: Option<(u32, u32)>,
    /// Plain text (REQ-218).
    pub text: Option<TextShape>,
}

/// Why a copy is not collected. The history is unchanged (REQ-214).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Skip {
    /// ① 记录剪贴板历史 is off (REQ-208).
    Off,
    /// ② An exclusion format is present (REQ-210, REQ-211).
    Sensitive,
    /// ③ No file list with a disk path, no standard bitmap, no text (REQ-206, REQ-215).
    Unsupported,
    /// ③ Only text, and it is empty or all white space (REQ-219).
    Blank,
    /// ④ Over the single-item limit of its kind (REQ-239, REQ-240, REQ-242).
    TooLarge,
    /// The content could not be read (REQ-204).
    Unreadable,
}

/// The outcome of one copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Skipped(Skip),
    /// ⑤ The same content was in the history; that item was refreshed (REQ-225, REQ-226).
    Refreshed(ItemId),
    /// ⑥ A new item, at the front of the normal zone (REQ-201).
    Added(ItemId),
    /// ⑥ The pinned images and this one exceed 图片总量上限 (REQ-241).
    ImageQuota,
    /// ⑥ The store could not keep it (REQ-246).
    StoreFailed,
}

/// ② REQ-210, REQ-211. `CanIncludeInClipboardHistory` holds a DWORD; only the value 1 lets the copy through.
/// `CanUploadToCloudClipboard` is never looked at (REQ-212).
pub fn sensitive(clip: &impl Clipboard) -> bool {
    clip.has(EXCLUDE_FROM_MONITOR)
        || clip.has(VIEWER_IGNORE)
        || (clip.has(CAN_INCLUDE_IN_HISTORY) && clip.data(CAN_INCLUDE_IN_HISTORY).as_deref() != Some(&[1, 0, 0, 0]))
}

/// ③ REQ-216 to REQ-219, first match wins. A bitmap with a side of 0 is no bitmap: the rest of the content
/// decides, as if it were absent (REQ-217).
pub fn classify(shape: &Shape) -> Result<Kind, Skip> {
    let text_blank = shape.text.is_none_or(|t| t.blank);
    let bitmap = shape.bitmap.is_some_and(|(w, h)| w > 0 && h > 0);
    if shape.file_paths > 0 {
        Ok(Kind::Files)
    } else if bitmap && text_blank {
        Ok(Kind::Image)
    } else if !text_blank {
        Ok(Kind::Text)
    } else if shape.text.is_some() {
        Err(Skip::Blank)
    } else {
        Err(Skip::Unsupported)
    }
}

/// ④ The amount of the chosen kind the shape shows.
pub fn shape_amount(shape: &Shape, kind: Kind) -> u64 {
    match kind {
        Kind::Text => shape.text.map_or(0, |t| t.utf8_bytes),
        Kind::Image => shape.bitmap.map_or(0, |(w, h)| metered(w, h)),
        Kind::Files => u64::from(shape.file_paths),
    }
}

/// ④ REQ-239, REQ-240, REQ-242: a size equal to the limit is collected.
pub fn within_limit(kind: Kind, amount: u64, s: &ClipSettings) -> bool {
    let limit = match kind {
        Kind::Text => s.text_limit,
        Kind::Image => s.image_limit,
        Kind::Files => u64::from(s.file_list_limit),
    };
    amount <= limit
}

/// ① to ④, and the read of the content. The content is checked again after the read, so an oversized or
/// mismatched content never reaches the history even if the clipboard changed between the two reads.
pub(crate) fn screen(clip: &impl Clipboard, s: &ClipSettings) -> Result<Content, Skip> {
    if !s.record {
        return Err(Skip::Off);
    }
    if sensitive(clip) {
        return Err(Skip::Sensitive);
    }
    let shape = clip.shape();
    let kind = classify(&shape)?;
    if !within_limit(kind, shape_amount(&shape, kind), s) {
        return Err(Skip::TooLarge);
    }
    let content = clip.read(kind).filter(|c| c.kind() == kind).ok_or(Skip::Unreadable)?;
    if !within_limit(kind, content.measure().amount(), s) {
        return Err(Skip::TooLarge);
    }
    Ok(content)
}
