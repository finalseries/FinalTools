//! What FinalTools and the picture reader say to each other, over the reader's standard input and output: one JSON object
//! after its length in four bytes, little-endian. After [`FromReader::Thumb`] and [`FromReader::Picture`] come their
//! pixels. The end of the input means that the reader has to go.
//!
//! The reader is `ft-screenshot.exe` started with [`ARGUMENT`], so it is there wherever the program is, also while the
//! screenshot extension is disabled. It takes one request after the other.
//!
//! Only [`Language`] can be printed: the others have paths and text from pictures (SAFE-1505). So the errors here do not
//! say what was in a message either.

use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::io::{self, Read, Write};

pub const ARGUMENT: &str = "--read-pictures";
pub const VERSION: u32 = 1;
/// The longest message, in bytes. The text of the longest screenshot is far from it.
const MOST: usize = 4 << 20;
/// The greatest width and height of a thumbnail.
pub const THUMB_MOST: u32 = 1024;
/// The most bytes that the pixels of a whole picture have: what the clipboard history takes at its highest setting.
pub const PICTURE_MOST: u64 = 256 << 20;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum Source {
    /// A picture or a film. Never opened when it is only in the cloud.
    File { path: Vec<u16> },
    /// The pixel file of the clipboard history.
    Pixels { path: Vec<u16> },
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum ToReader {
    /// The first message.
    Start { version: u32 },
    /// Answered with `Languages`.
    Languages {},
    /// Answered with `Text` or `Failed`. `language` is a tag from `Languages`.
    Read { id: u64, source: Source, language: String },
    /// A thumbnail that fits in `width` × `height`. Answered with `Thumb` or `Failed`.
    Thumb { id: u64, source: Source, width: u32, height: u32 },
    /// The whole picture, to be copied. Answered with `Picture` or `Failed`; the latter also for a film and for one
    /// with more than [`PICTURE_MOST`].
    Picture { id: u64, source: Source },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Language {
    /// Such as `zh-Hans-CN`.
    pub tag: String,
    pub name: String,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum FromReader {
    Ready { version: u32 },
    Languages { list: Vec<Language> },
    Text { id: u64, text: String },
    /// `width` × `height` × 4 bytes follow: BGRA, straight alpha, top row first.
    Thumb { id: u64, width: u32, height: u32 },
    /// Its pixels follow in the same way.
    Picture { id: u64, width: u32, height: u32 },
    Failed { id: u64 },
}

pub fn send(to: &mut impl Write, message: &impl Serialize) -> io::Result<()> {
    to.write_all(&frame(message)?)?;
    to.flush()
}

/// A message as it is sent. An error of the kind `InvalidData` means that it is too long: nothing was sent, and the
/// reader can answer [`FromReader::Failed`] in its place.
pub fn frame(message: &impl Serialize) -> io::Result<Vec<u8>> {
    let mut out = vec![0; 4];
    serde_json::to_writer(&mut out, message).map_err(|_| invalid())?;
    let len = out.len() - 4;
    if len > MOST {
        return Err(invalid());
    }
    out[..4].copy_from_slice(&(len as u32).to_le_bytes());
    Ok(out)
}

/// Waits for the next message. An error means that nothing more can be read, the other side being gone for example.
pub fn receive<T: DeserializeOwned>(from: &mut impl Read) -> io::Result<T> {
    let mut len = [0; 4];
    from.read_exact(&mut len)?;
    let len = u32::from_le_bytes(len) as usize;
    if len > MOST {
        return Err(invalid());
    }
    serde_json::from_slice(&bytes(from, len)?).map_err(|_| invalid())
}

/// Sends [`FromReader::Thumb`] and its pixels. Pixels that are not as many as the size says, or a size over
/// [`THUMB_MOST`], are an error of the kind `InvalidData`, and nothing was sent.
pub fn send_thumb(to: &mut impl Write, id: u64, (width, height): (u32, u32), pixels: &[u8]) -> io::Result<()> {
    if pixels.len() != pixel_bytes(width, height)? {
        return Err(invalid());
    }
    to.write_all(&frame(&FromReader::Thumb { id, width, height })?)?;
    to.write_all(pixels)?;
    to.flush()
}

/// Sends [`FromReader::Picture`] and its pixels. The errors are those of [`send_thumb`], with [`PICTURE_MOST`].
pub fn send_picture(to: &mut impl Write, id: u64, (width, height): (u32, u32), pixels: &[u8]) -> io::Result<()> {
    if pixels.len() != picture_bytes(width, height)? {
        return Err(invalid());
    }
    to.write_all(&frame(&FromReader::Picture { id, width, height })?)?;
    to.write_all(pixels)?;
    to.flush()
}

/// The pixels after a [`FromReader::Picture`].
pub fn receive_picture(from: &mut impl Read, width: u32, height: u32) -> io::Result<Vec<u8>> {
    let len = picture_bytes(width, height)?;
    bytes(from, len)
}

fn picture_bytes(width: u32, height: u32) -> io::Result<usize> {
    let count = u64::from(width) * u64::from(height);
    let sane = (1..=PICTURE_MOST / 4).contains(&count);
    sane.then_some(count as usize * 4).ok_or_else(invalid)
}

/// The pixels after a [`FromReader::Thumb`].
pub fn receive_pixels(from: &mut impl Read, width: u32, height: u32) -> io::Result<Vec<u8>> {
    let len = pixel_bytes(width, height)?;
    bytes(from, len)
}

fn pixel_bytes(width: u32, height: u32) -> io::Result<usize> {
    let sane = |n: u32| (1..=THUMB_MOST).contains(&n);
    (sane(width) && sane(height)).then(|| width as usize * height as usize * 4).ok_or_else(invalid)
}

fn bytes(from: &mut impl Read, len: usize) -> io::Result<Vec<u8>> {
    // All at once: growing step by step would take twice as much for a while.
    let mut out = Vec::new();
    out.try_reserve_exact(len).map_err(|_| io::ErrorKind::OutOfMemory)?;
    from.take(len as u64).read_to_end(&mut out)?;
    if out.len() < len {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(out)
}

fn invalid() -> io::Error {
    io::ErrorKind::InvalidData.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_come_back_and_cut_ones_do_not() {
        let file = || Source::File { path: vec![0x43, 0xD800] };
        let to = [
            ToReader::Start { version: VERSION },
            ToReader::Languages {},
            ToReader::Read { id: u64::MAX, source: file(), language: "zh-Hans-CN".into() },
            ToReader::Thumb { id: 2, source: Source::Pixels { path: vec![] }, width: 96, height: 64 },
        ];
        let mut sent = Vec::new();
        to.iter().for_each(|m| send(&mut sent, m).unwrap());
        let mut from = &sent[..];
        for m in &to {
            assert!(receive::<ToReader>(&mut from).unwrap() == *m);
        }
        assert!(receive::<ToReader>(&mut from).is_err());
        let one = frame(&to[2]).unwrap();
        assert!((0..one.len()).all(|n| receive::<ToReader>(&mut &one[..n]).is_err()));

        let back = [
            FromReader::Ready { version: VERSION },
            FromReader::Languages { list: vec![Language { tag: "en-US".into(), name: "English".into() }] },
            FromReader::Text { id: 1, text: "發票\r\n\"😀\"\0".into() },
            FromReader::Failed { id: 3 },
        ];
        for m in &back {
            assert!(receive::<FromReader>(&mut &frame(m).unwrap()[..]).unwrap() == *m);
        }
    }

    #[test]
    fn lengths_have_a_limit() {
        let mut long = frame(&ToReader::Languages {}).unwrap();
        for len in [MOST as u32 + 1, u32::MAX] {
            long[..4].copy_from_slice(&len.to_le_bytes());
            assert_eq!(receive::<ToReader>(&mut &long[..]).err().unwrap().kind(), io::ErrorKind::InvalidData);
        }
        let mut sent = Vec::new();
        let error = send(&mut sent, &FromReader::Text { id: 1, text: "a".repeat(MOST) }).unwrap_err();
        assert!(error.kind() == io::ErrorKind::InvalidData && sent.is_empty());
        // The longest path there is, and more text than fits in a screenshot.
        let path = vec![0xD800; 32_767];
        assert!(frame(&ToReader::Read { id: 1, source: Source::File { path }, language: "zh-Hans-CN".into() }).is_ok());
        assert!(frame(&FromReader::Text { id: 1, text: "發".repeat(300_000) }).is_ok());
    }

    #[test]
    fn pixels_follow_their_message() {
        let pixels: Vec<u8> = (0..3 * 2 * 4).collect();
        let mut sent = Vec::new();
        send_thumb(&mut sent, 9, (3, 2), &pixels).unwrap();
        send(&mut sent, &FromReader::Failed { id: 10 }).unwrap();
        let mut from = &sent[..];
        let FromReader::Thumb { id: 9, width, height } = receive(&mut from).unwrap() else { panic!() };
        assert_eq!(receive_pixels(&mut from, width, height).unwrap(), pixels);
        assert!(receive::<FromReader>(&mut from).unwrap() == FromReader::Failed { id: 10 });
        assert!(receive_pixels(&mut &pixels[1..], 3, 2).is_err());
        for size in [(3, 3), (0, 2), (THUMB_MOST + 1, 1), (u32::MAX, u32::MAX)] {
            let mut sent = Vec::new();
            assert!(send_thumb(&mut sent, 9, size, &pixels).is_err() && sent.is_empty());
        }
        assert!(receive_pixels(&mut std::io::repeat(0), 0, 5).is_err());
        assert!(receive_pixels(&mut std::io::repeat(0), u32::MAX, u32::MAX).is_err());
        assert!(receive_pixels(&mut std::io::repeat(0), THUMB_MOST, THUMB_MOST).is_ok());
    }

    #[test]
    fn a_whole_picture_has_a_limit_of_its_own() {
        // Longer than any thumbnail.
        let pixels = vec![5; 5000 * 4];
        let mut sent = Vec::new();
        send_picture(&mut sent, 9, (5000, 1), &pixels).unwrap();
        let mut from = &sent[..];
        let FromReader::Picture { id: 9, width: 5000, height: 1 } = receive(&mut from).unwrap() else { panic!() };
        assert_eq!(receive_picture(&mut from, 5000, 1).unwrap(), pixels);
        for size in [(4999, 1), (0, 5000), (8192, 8193), (u32::MAX, u32::MAX)] {
            let mut sent = Vec::new();
            assert!(send_picture(&mut sent, 9, size, &pixels).is_err() && sent.is_empty());
            assert!(receive_picture(&mut &pixels[..], size.0, size.1).is_err() == (size != (4999, 1)));
        }
        assert_eq!(picture_bytes(8192, 8192).unwrap() as u64, PICTURE_MOST);
        let ask = ToReader::Picture { id: 1, source: Source::Pixels { path: vec![1] } };
        assert!(receive::<ToReader>(&mut &frame(&ask).unwrap()[..]).unwrap() == ask);
    }

    #[test]
    fn errors_do_not_say_what_was_read() {
        let secret = br#"{"type":"secret"}"#;
        let mut bytes = (secret.len() as u32).to_le_bytes().to_vec();
        bytes.extend_from_slice(secret);
        let error = receive::<ToReader>(&mut &bytes[..]).err().unwrap();
        assert!(!format!("{error} {error:?}").contains("secret"));
    }
}
