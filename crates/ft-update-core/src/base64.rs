//! Standard base64 (RFC 4648 section 4: the `A-Za-z0-9+/` alphabet, `=` padding), decoded and encoded at run time.
//! The manifest's signature is written this way by the release script (.NET's `Convert.ToBase64String`), and the
//! tests write signatures of their own.

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn value(c: u8) -> Option<u32> {
    let v = match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' => 62,
        b'/' => 63,
        _ => return None,
    };
    Some(u32::from(v))
}

pub fn encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk.len();
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let v = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        let sextets = [(v >> 18) & 63, (v >> 12) & 63, (v >> 6) & 63, v & 63];
        for (i, s) in sextets.iter().enumerate() {
            out.push(if i <= n { char::from(ALPHABET[*s as usize]) } else { '=' });
        }
    }
    out
}

/// Whole groups of four, padding where the length asks for it, nothing else (no line ends, no spaces); the padding
/// bits must be zero. Anything off that is `None`.
pub fn decode(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    if bytes.len() % 4 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    for (i, group) in bytes.chunks(4).enumerate() {
        let last = i + 1 == bytes.len() / 4;
        let pad = group.iter().rev().take_while(|c| **c == b'=').count();
        if pad > 2 || (pad > 0 && !last) {
            return None;
        }
        let mut v = 0u32;
        for c in &group[..4 - pad] {
            v = (v << 6) | value(*c)?;
        }
        v <<= 6 * pad as u32;
        let bytes_out = 3 - pad;
        // The bits past the last byte must be zero (section 3.5 of the RFC, the canonical form).
        if v & ((1 << (8 * pad)) - 1) != 0 {
            return None;
        }
        let b = v.to_be_bytes();
        out.extend_from_slice(&b[1..1 + bytes_out]);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rfc_vectors_round_trip() {
        for (plain, coded) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foob", "Zm9vYg=="), ("fooba", "Zm9vYmE="), ("foobar", "Zm9vYmFy")] {
            assert_eq!(encode(plain.as_bytes()), coded);
            assert_eq!(decode(coded).as_deref(), Some(plain.as_bytes()), "{coded}");
        }
        let all: Vec<u8> = (0..=255).collect();
        assert_eq!(decode(&encode(&all)).unwrap(), all);
    }

    #[test]
    fn decode_refuses_what_is_not_canonical() {
        for bad in ["Zg", "Zg=", "Z===", "Zm9v\n", "Zm9v Zg==", "Zg==Zg==", "Zh==", "Zm9=", "Zm9v=", "!!!!", "ZZZZ=A=="] {
            assert_eq!(decode(bad), None, "{bad:?}");
        }
    }
}
