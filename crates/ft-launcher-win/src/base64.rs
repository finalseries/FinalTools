//! Standard base64 (RFC 4648 alphabet, `=` padding) decoded at compile time. The brand assets are committed as base64
//! text because the repository's diff gate reads every added file as UTF-8 text; the program gets the bytes without
//! decoding anything at run time. The root package's build script includes this file too, for the icon resource.

/// The value of one base64 character, or `None` for anything else (line ends and padding included).
const fn value(c: u8) -> Option<u8> {
    match c {
        b'A'..=b'Z' => Some(c - b'A'),
        b'a'..=b'z' => Some(c - b'a' + 26),
        b'0'..=b'9' => Some(c - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// The number of bytes `text` decodes to: line ends (CR, LF) are skipped and decoding stops at the first `=`.
/// Panics on any other character, so a damaged asset fails the build.
pub const fn decoded_len(text: &[u8]) -> usize {
    let mut chars = 0;
    let mut i = 0;
    while i < text.len() {
        let c = text[i];
        if c == b'=' {
            break;
        }
        if c != b'\n' && c != b'\r' {
            assert!(value(c).is_some(), "not a base64 character");
            chars += 1;
        }
        i += 1;
    }
    assert!(chars % 4 != 1, "truncated base64");
    chars * 6 / 8
}

/// Decodes `text` into exactly `N` bytes; panics (at compile time in a `const`) when it holds another length.
pub const fn decode<const N: usize>(text: &[u8]) -> [u8; N] {
    assert!(
        decoded_len(text) == N,
        "the base64 text does not hold the expected number of bytes"
    );
    let mut out = [0u8; N];
    let mut acc: u32 = 0;
    let mut bits = 0;
    let mut at = 0;
    let mut i = 0;
    while i < text.len() && at < N {
        let c = text[i];
        i += 1;
        if c == b'=' {
            break;
        }
        let Some(v) = value(c) else { continue };
        acc = (acc << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out[at] = (acc >> bits) as u8;
            at += 1;
            acc &= (1 << bits) - 1;
        }
    }
    out
}

/// [`decode`] into a vector, for a length known only at run time (the build script's icon).
pub fn decode_vec(text: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(decoded_len(text));
    let mut acc: u32 = 0;
    let mut bits = 0;
    for &c in text {
        if c == b'=' {
            break;
        }
        let Some(v) = value(c) else { continue };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 4648's test vectors, with and without padding, across a line end.
    #[test]
    fn the_rfc_vectors_decode() {
        assert_eq!(decode::<0>(b""), [0u8; 0]);
        assert_eq!(&decode::<1>(b"Zg=="), b"f");
        assert_eq!(&decode::<2>(b"Zm8="), b"fo");
        assert_eq!(&decode::<3>(b"Zm9v"), b"foo");
        assert_eq!(&decode::<4>(b"Zm9v\nYg=="), b"foob");
        assert_eq!(&decode::<5>(b"Zm9v\r\nYmE="), b"fooba");
        assert_eq!(&decode::<6>(b"Zm9vYmFy\n"), b"foobar");
        assert_eq!(decode_vec(b"Zm9v\nYmFy\n"), b"foobar");
        assert_eq!(decode_vec(b"/+8="), [0xFF, 0xEF]);
    }

    #[test]
    #[should_panic(expected = "expected number of bytes")]
    fn a_wrong_length_is_refused() {
        let _ = decode::<4>(b"Zm9v");
    }

    #[test]
    #[should_panic(expected = "not a base64 character")]
    fn a_foreign_character_is_refused() {
        let _ = decoded_len(b"Zm9*");
    }
}
