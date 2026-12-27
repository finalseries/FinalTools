//! What leaves this computer when notes are synchronised: encrypted here, with keys that come from the recovery code and that
//! the site never gets (SAFE-1108, SAFE-1109). The format is in `docs/11-notes/sync.md`.
//!
//! Windows does the encrypting: AES-256 in GCM, and HMAC with SHA-256. No type here has a `Debug` that shows a key (SAFE-1111).

use std::fmt;
use std::io;

use ft_notes_core::note::{Digest, NoteId};
use windows::Win32::Foundation::{NTSTATUS, STATUS_AUTH_TAG_MISMATCH};
use windows::Win32::Security::Cryptography::{
    BCryptDecrypt, BCryptDestroyKey, BCryptEncrypt, BCryptGenerateSymmetricKey, BCryptHash,
    BCRYPT_AES_GCM_ALG_HANDLE, BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO,
    BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO_VERSION, BCRYPT_FLAGS, BCRYPT_HMAC_SHA256_ALG_HANDLE,
    BCRYPT_KEY_HANDLE,
};

use crate::sys::{random, sha256};

/// No I, L, O or U, which are read as something else or make words.
const LETTERS: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
/// 128 bits of secret and 12 to notice a wrong letter with, 5 in each letter.
const CODE_LEN: usize = 28;
const GROUP: usize = 4;

const FORMAT: u8 = 1;
const NONCE: usize = 12;
const TAG: usize = 16;
/// What sealing adds to the bytes.
pub const OVERHEAD: usize = 1 + NONCE + TAG;

fn failed(what: &str, status: NTSTATUS) -> io::Error {
    io::Error::other(format!("{what} failed: {:#010x}", status.0))
}

fn hmac(key: &[u8], data: &[u8]) -> io::Result<[u8; 32]> {
    let mut out = [0; 32];
    // SAFETY: the pseudo-handle needs no opening; the slices carry their lengths.
    let status = unsafe { BCryptHash(BCRYPT_HMAC_SHA256_ALG_HANDLE, Some(key), data, &mut out) };
    match status.is_ok() {
        true => Ok(out),
        false => Err(failed("BCryptHash", status)),
    }
}

/// What all keys come from. The person sees it as the recovery code (REQ-1141).
#[derive(Clone, PartialEq, Eq)]
pub struct Secret([u8; 16]);

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret")
    }
}

impl Secret {
    /// A new one, for an account that has none.
    pub fn new() -> Secret {
        Secret(random())
    }

    /// As it was kept, encrypted for the Windows user, by the program.
    pub fn from_bytes(bytes: [u8; 16]) -> Secret {
        Secret(bytes)
    }

    pub fn bytes(&self) -> &[u8; 16] {
        &self.0
    }

    fn check(&self) -> io::Result<u16> {
        let hash = sha256(&[b"FinalTools notes recovery code 1".as_slice(), &self.0].concat())?;
        Ok(u16::from_be_bytes([hash[0], hash[1]]) >> 4)
    }

    /// The recovery code: seven groups of four letters and digits.
    pub fn code(&self) -> io::Result<String> {
        // 140 bits, the secret first.
        let (secret, check) = (u128::from_be_bytes(self.0), u128::from(self.check()?));
        let letter = |at: usize| {
            let below = (CODE_LEN - 1 - at) * 5;
            let bits = match below.checked_sub(12) {
                Some(below) => secret >> below,
                None => (secret << (12 - below)) | (check >> below),
            };
            char::from(LETTERS[(bits & 31) as usize])
        };
        let mut code = String::with_capacity(CODE_LEN + CODE_LEN / GROUP);
        for at in 0..CODE_LEN {
            if at > 0 && at % GROUP == 0 {
                code.push('-');
            }
            code.push(letter(at));
        }
        Ok(code)
    }

    /// REQ-1142: upper or lower case, with or without blanks and hyphens, also as an input method for Chinese writes them. The
    /// letters that are not used stand for the digits they look like. `None` when it is no code; a wrong letter is noticed but
    /// once in 4,096 times.
    pub fn from_code(code: &str) -> io::Result<Option<Secret>> {
        let mut bits: u128 = 0;
        let mut check: u16 = 0;
        let mut count = 0;
        for c in code.chars() {
            let c = match c {
                '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
                c => c,
            };
            if c.is_whitespace() || matches!(c, '-' | '\u{2010}'..='\u{2015}' | '\u{2212}') {
                continue;
            }
            let c = match c.to_ascii_uppercase() {
                'O' => '0',
                'I' | 'L' => '1',
                c => c,
            };
            let Some(value) = LETTERS.iter().position(|l| char::from(*l) == c) else {
                return Ok(None);
            };
            let value = value as u128;
            match count {
                // The 26th letter has 3 bits of the secret and 2 of the check.
                0..25 => bits = (bits << 5) | value,
                25 => {
                    bits = (bits << 3) | (value >> 2);
                    check = (value & 3) as u16;
                }
                26..CODE_LEN => check = (check << 5) | value as u16,
                _ => return Ok(None),
            }
            count += 1;
        }
        let secret = Secret(bits.to_be_bytes());
        Ok((count == CODE_LEN && secret.check()? == check).then_some(secret))
    }
}

impl Default for Secret {
    fn default() -> Secret {
        Secret::new()
    }
}

/// What a sealed piece is. It is bound to it: the site cannot give out one piece as another (SAFE-1109).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Piece {
    Note(NoteId),
    Folders,
    /// By its name on the site: see [`Vault::picture_name`].
    Picture(Digest),
    /// Holds nothing. It tells whether a recovery code is the account's.
    Proof,
}

impl Piece {
    fn bound(self) -> Vec<u8> {
        let (kind, id): (&[u8], &[u8]) = match &self {
            Piece::Note(id) => (b"note", &id.0),
            Piece::Folders => (b"folders", &[]),
            Piece::Picture(name) => (b"picture", &name.0),
            Piece::Proof => (b"proof", &[]),
        };
        [kind, b"\0", id].concat()
    }
}

/// Why a piece from the site is not used. What this computer has stays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unopened {
    /// Sealed by a newer version of the program.
    Newer,
    /// Changed, damaged, sealed with another code, or of another piece.
    Foreign,
}

struct Key(BCRYPT_KEY_HANDLE);

impl Key {
    fn new(bytes: &[u8; 32]) -> io::Result<Key> {
        let mut key = BCRYPT_KEY_HANDLE::default();
        // SAFETY: the pseudo-handle needs no opening; `key` is this function's; no buffer is given for the key, so Windows
        // makes its own, and the bytes are only read during the call.
        let status = unsafe {
            BCryptGenerateSymmetricKey(BCRYPT_AES_GCM_ALG_HANDLE, &mut key, None, bytes, 0)
        };
        match status.is_ok() {
            true => Ok(Key(key)),
            false => Err(failed("BCryptGenerateSymmetricKey", status)),
        }
    }

    /// Encrypts or decrypts `input` into as many bytes. The tag is written or compared.
    fn run(
        &self,
        encrypt: bool,
        nonce: &[u8; NONCE],
        bound: &[u8],
        input: &[u8],
        tag: &mut [u8; TAG],
    ) -> Result<Vec<u8>, NTSTATUS> {
        let mut out = vec![0; input.len()];
        let info = BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO {
            cbSize: size_of::<BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO>() as u32,
            dwInfoVersion: BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO_VERSION,
            pbNonce: nonce.as_ptr().cast_mut(),
            cbNonce: NONCE as u32,
            pbAuthData: bound.as_ptr().cast_mut(),
            cbAuthData: bound.len() as u32,
            pbTag: tag.as_mut_ptr(),
            cbTag: TAG as u32,
            ..Default::default()
        };
        let info = Some((&raw const info).cast());
        let mut len = 0;
        let (from, to) = (Some(input), Some(out.as_mut_slice()));
        // SAFETY: the key is alive. `info` points at the nonce and the bound bytes, which are only read, and at the tag, which
        // is written when encrypting; all of them and both buffers outlive the call and have the lengths that are given.
        let status = unsafe {
            match encrypt {
                true => BCryptEncrypt(self.0, from, info, None, to, &mut len, BCRYPT_FLAGS(0)),
                false => BCryptDecrypt(self.0, from, info, None, to, &mut len, BCRYPT_FLAGS(0)),
            }
        };
        match status.is_ok() && len as usize == input.len() {
            true => Ok(out),
            false => Err(status),
        }
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: the handle came from `BCryptGenerateSymmetricKey` and is used no more.
        let _ = unsafe { BCryptDestroyKey(self.0) };
    }
}

// SAFETY: a key of CNG may be used by any thread; it belongs to no one of them. One use at a time is all that is promised here,
// so it is not `Sync`.
unsafe impl Send for Key {}

/// Seals and opens what the site keeps for an account.
pub struct Vault {
    content: Key,
    names: [u8; 32],
}

impl Vault {
    pub fn new(secret: &Secret) -> io::Result<Vault> {
        let key = |of: &str| hmac(&secret.0, of.as_bytes());
        Ok(Vault {
            content: Key::new(&key("FinalTools notes 1 content")?)?,
            names: key("FinalTools notes 1 picture names")?,
        })
    }

    /// What the site calls a picture. The SHA-256 itself would tell it which known picture this is.
    pub fn picture_name(&self, picture: Digest) -> io::Result<Digest> {
        hmac(&self.names, &picture.0).map(Digest)
    }

    /// The format's number, a new nonce, the encrypted bytes and the tag.
    pub fn seal(&self, piece: Piece, plain: &[u8]) -> io::Result<Vec<u8>> {
        self.seal_with(random(), piece, plain)
    }

    fn seal_with(&self, nonce: [u8; NONCE], piece: Piece, plain: &[u8]) -> io::Result<Vec<u8>> {
        let mut tag = [0; TAG];
        let sealed = self
            .content
            .run(true, &nonce, &piece.bound(), plain, &mut tag);
        let sealed = sealed.map_err(|s| failed("BCryptEncrypt", s))?;
        Ok([&[FORMAT], nonce.as_slice(), &sealed, &tag].concat())
    }

    /// The bytes that were sealed as this very piece. The error is of Windows; then nothing is known of the piece.
    pub fn open(&self, piece: Piece, sealed: &[u8]) -> io::Result<Result<Vec<u8>, Unopened>> {
        match sealed.first() {
            Some(&FORMAT) => {}
            Some(format) if *format > FORMAT => return Ok(Err(Unopened::Newer)),
            _ => return Ok(Err(Unopened::Foreign)),
        }
        let parts = sealed[1..].split_first_chunk::<NONCE>();
        let Some((nonce, (sealed, tag))) =
            parts.and_then(|(nonce, rest)| Some((nonce, rest.split_last_chunk::<TAG>()?)))
        else {
            return Ok(Err(Unopened::Foreign));
        };
        match self
            .content
            .run(false, nonce, &piece.bound(), sealed, &mut tag.to_owned())
        {
            Ok(plain) => Ok(Ok(plain)),
            Err(STATUS_AUTH_TAG_MISMATCH) => Ok(Err(Unopened::Foreign)),
            Err(status) => Err(failed("BCryptDecrypt", status)),
        }
    }

    /// What the first computer leaves on the site, for the others to try their code on (REQ-1142).
    pub fn proof(&self) -> io::Result<Vec<u8>> {
        self.seal(Piece::Proof, b"")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(hex: &str) -> Vec<u8> {
        let digits = hex.as_bytes().chunks(2);
        digits
            .map(|d| u8::from_str_radix(std::str::from_utf8(d).unwrap(), 16).unwrap())
            .collect()
    }

    fn vault(n: u8) -> Vault {
        Vault::new(&Secret([n; 16])).unwrap()
    }

    /// The two examples of the GCM specification for a key and a nonce of zeros, so that any other program can open it.
    #[test]
    fn it_is_aes_256_gcm() {
        let key = Key::new(&[0; 32]).unwrap();
        let mut tag = [0; TAG];
        assert!(key
            .run(true, &[0; NONCE], &[], &[], &mut tag)
            .unwrap()
            .is_empty());
        assert_eq!(tag[..], bytes("530f8afbc74536b9a963b4f1c4cb738b"));
        let sealed = key.run(true, &[0; NONCE], &[], &[0; 16], &mut tag).unwrap();
        assert_eq!(sealed, bytes("cea7403d4d606b6e074ec5d3baf39d18"));
        assert_eq!(tag[..], bytes("d0d1c8a799996bf0265b98b5d48ab919"));
    }

    #[test]
    fn the_recovery_code() {
        for n in 0..200 {
            let secret = match n {
                0 => Secret([0; 16]),
                1 => Secret([255; 16]),
                _ => Secret::new(),
            };
            let code = secret.code().unwrap();
            assert_eq!(code.len(), 34);
            assert!(code.split('-').all(|g| g.len() == 4));
            let back = |code: &str| Secret::from_code(code).unwrap();
            assert!(back(&code) == Some(secret.clone()));
            assert!(back(&code.to_lowercase().replace('-', " ")) == Some(secret.clone()));
            let full: String = code
                .replace('-', "")
                .chars()
                .map(|c| char::from_u32(c as u32 + 0xFEE0).unwrap())
                .collect();
            assert!(back(&format!("\u{3000}{full}\r\n")) == Some(secret.clone()));
            let alike = code.replace('0', "o").replace('1', "l");
            assert!(back(&alike) == Some(secret));
            assert!(back(&code[..33]).is_none() && back(&format!("{code}0")).is_none());
        }
        for none in [
            "",
            "-",
            "ABCD",
            "U000-0000-0000-0000-0000-0000-0000",
            "备忘录",
        ] {
            assert!(Secret::from_code(none).unwrap().is_none(), "{none}");
        }
        assert_eq!(format!("{:?}", Secret([7; 16])), "Secret");
    }

    #[test]
    fn a_wrong_letter_is_noticed() {
        let code = Secret([9; 16]).code().unwrap();
        let (mut tried, mut taken) = (0, 0);
        for at in (0..code.len()).filter(|at| at % 5 != 4) {
            for letter in LETTERS.iter().filter(|l| **l != code.as_bytes()[at]) {
                let mut wrong = code.clone().into_bytes();
                wrong[at] = *letter;
                let wrong = String::from_utf8(wrong).unwrap();
                tried += 1;
                taken += u32::from(Secret::from_code(&wrong).unwrap().is_some());
            }
        }
        assert_eq!(tried, 28 * 31);
        assert!(taken <= 2, "{taken} of {tried}");
    }

    #[test]
    fn safe_1109_only_the_piece_itself_opens() {
        let (own, other) = (vault(1), vault(2));
        let note = Piece::Note(NoteId([3; 16]));
        let text = "买牛奶".as_bytes();
        let sealed = own.seal(note, text).unwrap();
        assert_eq!(sealed.len(), text.len() + OVERHEAD);
        assert_eq!(own.open(note, &sealed).unwrap().as_deref(), Ok(text));
        assert!(
            own.seal(note, text).unwrap() != sealed,
            "never the same twice"
        );
        let foreign = |vault: &Vault, piece, sealed: &[u8]| {
            assert_eq!(
                vault.open(piece, sealed).unwrap().err(),
                Some(Unopened::Foreign)
            );
        };
        foreign(&other, note, &sealed);
        for piece in [
            Piece::Note(NoteId([4; 16])),
            Piece::Folders,
            Piece::Proof,
            Piece::Picture(Digest([3; 32])),
        ] {
            foreign(&own, piece, &sealed);
        }
        // Every byte counts, and so does the length.
        for at in 1..sealed.len() {
            let mut changed = sealed.clone();
            changed[at] ^= 1;
            foreign(&own, note, &changed);
        }
        for len in 0..sealed.len() {
            foreign(&own, note, &sealed[..len]);
        }
        foreign(&own, note, &[sealed.as_slice(), &[0]].concat());
        let mut newer = sealed;
        newer[0] = 2;
        assert_eq!(own.open(note, &newer).unwrap().err(), Some(Unopened::Newer));
    }

    #[test]
    fn k_1119_a_code_is_tried_on_the_proof() {
        let proof = vault(1).proof().unwrap();
        assert!(vault(1).open(Piece::Proof, &proof).unwrap().is_ok());
        assert_eq!(
            vault(2).open(Piece::Proof, &proof).unwrap().err(),
            Some(Unopened::Foreign)
        );
    }

    #[test]
    fn safe_1108_the_site_sees_neither_words_nor_pictures() {
        let v = vault(1);
        let text = "secret-同步".as_bytes();
        let sealed = v.seal(Piece::Folders, &text.repeat(50)).unwrap();
        assert!(!sealed.windows(6).any(|w| w == &text[..6]));
        let (picture, name) = (Digest([5; 32]), v.picture_name(Digest([5; 32])).unwrap());
        assert_ne!(name, picture);
        assert_eq!(
            v.picture_name(picture).unwrap(),
            name,
            "one picture is kept once"
        );
        assert_ne!(vault(2).picture_name(picture).unwrap(), name);
    }

    /// The values were computed by a second program, from the description in `docs/11-notes/sync.md` alone.
    /// What version 1 sealed is on the site and in no other place: this must open for ever.
    #[test]
    fn the_sealed_format_of_version_1() {
        let secret = Secret([1; 16]);
        assert_eq!(secret.code().unwrap(), "040G-2081-040G-2081-040G-2081-04S6");
        let v = Vault::new(&secret).unwrap();
        let note = Piece::Note(NoteId([2; 16]));
        let sealed = v.seal_with([3; NONCE], note, b"abc").unwrap();
        let hex: String = sealed.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(
            hex,
            "0103030303030303030303030352afbd4a9215b1f334d92017d7024948c5d84d"
        );
        assert_eq!(
            v.open(note, &bytes(&hex)).unwrap().as_deref(),
            Ok(&b"abc"[..])
        );
        assert_eq!(
            v.picture_name(Digest([4; 32])).unwrap().to_string(),
            "32698ed5d818b6048fd1d87456fc112eec9cc5c070946ebe927fc364049fd789"
        );
    }
}
