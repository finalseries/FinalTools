//! SHA-256 and the ECDSA P-256 signature check through CNG (Microsoft Learn, opened 2026-12-18): `BCryptHash` with the
//! `BCRYPT_SHA256_ALG_HANDLE` pseudo-handle; `BCryptImportKeyPair` of a `BCRYPT_ECCPUBLIC_BLOB` ("The X and Y
//! coordinates are unsigned integers encoded in big-endian format", BCRYPT_ECCKEY_BLOB); `BCryptVerifySignature`,
//! whose page says "For many signature algorithms (DSA, RSA, ECDSA ...) the original message to be verified must
//! first be hashed, and the resultant hash value (pre-hash) is passed in the pbHash buffer" and, of dwFlags 0, that
//! pPaddingInfo "must be NULL"; the signature is `r‖s`, 64 bytes for P-256. A [`KeyPair`] made here serves the tests;
//! the owner's release key is never in this process.

use ft_update_core::manifest::Release;
use windows::Win32::Security::Cryptography::{
    BCryptDestroyKey, BCryptExportKey, BCryptFinalizeKeyPair, BCryptGenerateKeyPair, BCryptHash, BCryptImportKeyPair, BCryptSignHash,
    BCryptVerifySignature, BCRYPT_ECCPUBLIC_BLOB, BCRYPT_ECDSA_P256_ALG_HANDLE, BCRYPT_ECDSA_PUBLIC_P256_MAGIC, BCRYPT_FLAGS, BCRYPT_KEY_HANDLE,
    BCRYPT_SHA256_ALG_HANDLE,
};

/// The header of a `BCRYPT_ECCKEY_BLOB` for a P-256 public key: the magic and `cbKey` 32, each a little-endian u32,
/// then X and Y.
const BLOB_HEADER: usize = 8;
const COORD: usize = 32;

/// The SHA-256 of `data`; `None` only if the provider refused, which the caller treats as a failed check.
pub fn sha256(data: &[u8]) -> Option<[u8; 32]> {
    let mut out = [0u8; 32];
    // SAFETY: the pseudo-handle needs no opening; the buffers are as long as the lengths passed.
    let status = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut out) };
    (status.0 >= 0).then_some(out)
}

fn public_blob(public_key: &[u8; 64]) -> Vec<u8> {
    let mut blob = Vec::with_capacity(BLOB_HEADER + 2 * COORD);
    blob.extend_from_slice(&BCRYPT_ECDSA_PUBLIC_P256_MAGIC.to_le_bytes());
    blob.extend_from_slice(&(COORD as u32).to_le_bytes());
    blob.extend_from_slice(public_key);
    blob
}

/// A key handle, destroyed when dropped.
struct Key(BCRYPT_KEY_HANDLE);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: a handle this module made, destroyed once.
        unsafe {
            let _ = BCryptDestroyKey(self.0);
        }
    }
}

/// Whether `signature` is `public_key`'s ECDSA P-256 signature over `hash`. Anything that fails is `false`.
pub fn verify_p256(public_key: &[u8; 64], hash: &[u8; 32], signature: &[u8; 64]) -> bool {
    let blob = public_blob(public_key);
    let mut key = BCRYPT_KEY_HANDLE::default();
    // SAFETY: the blob is laid out as the page says and outlives the import; the key is destroyed by `Key`.
    unsafe {
        let status = BCryptImportKeyPair(BCRYPT_ECDSA_P256_ALG_HANDLE, None, BCRYPT_ECCPUBLIC_BLOB, &mut key, &blob, 0);
        if status.0 < 0 {
            return false;
        }
        let key = Key(key);
        BCryptVerifySignature(key.0, None, hash, signature, BCRYPT_FLAGS(0)).0 >= 0
    }
}

/// What the signature check says of a release.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Verified,
    /// This build carries no public key.
    NoKey,
    BadSignature,
}

/// The release's signed line hashed and its signature checked against `public_key`.
pub fn verify_release(release: &Release, public_key: Option<&[u8; 64]>) -> Verdict {
    let Some(key) = public_key else { return Verdict::NoKey };
    let valid = |bytes: &[u8], sig| sha256(bytes).is_some_and(|hash| verify_p256(key, &hash, sig));
    if !valid(&release.signed, &release.signature) {
        return Verdict::BadSignature;
    }
    if release.minimum.as_ref().is_some_and(|m| !valid(&release.minimum_line(m.version), &m.signature)) {
        return Verdict::BadSignature;
    }
    Verdict::Verified
}

/// One draw for the idle install delay.
pub fn random_u32() -> Option<u32> {
    use windows::Win32::Security::Cryptography::{BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG};
    let mut bytes = [0; 4];
    // SAFETY: the system RNG takes no handle and writes only the supplied buffer.
    let result = unsafe { BCryptGenRandom(None, &mut bytes, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    (result.0 >= 0).then(|| u32::from_ne_bytes(bytes))
}

/// A fresh P-256 key pair in this process, for tests that sign manifests of their own.
pub struct KeyPair(Key);

impl KeyPair {
    pub fn generate() -> Option<KeyPair> {
        let mut key = BCRYPT_KEY_HANDLE::default();
        // SAFETY: the pseudo-handle needs no opening; the key is finalized before use and destroyed by `Key`.
        unsafe {
            if BCryptGenerateKeyPair(BCRYPT_ECDSA_P256_ALG_HANDLE, &mut key, 256, 0).0 < 0 {
                return None;
            }
            let key = Key(key);
            (BCryptFinalizeKeyPair(key.0, 0).0 >= 0).then_some(KeyPair(key))
        }
    }

    /// The X and Y coordinates, as [`ft_update_core::key::PUBLIC_KEY`] holds them.
    pub fn public(&self) -> Option<[u8; 64]> {
        let mut blob = vec![0u8; BLOB_HEADER + 2 * COORD];
        let mut n = 0u32;
        // SAFETY: the buffer is as long as its length; the key is this pair's.
        let status = unsafe { BCryptExportKey(self.0 .0, None, BCRYPT_ECCPUBLIC_BLOB, Some(&mut blob), &mut n, 0) };
        if status.0 < 0 || n as usize != blob.len() {
            return None;
        }
        blob[BLOB_HEADER..].try_into().ok()
    }

    /// The signature over a hash, `r‖s`.
    pub fn sign(&self, hash: &[u8; 32]) -> Option<[u8; 64]> {
        let mut out = [0u8; 64];
        let mut n = 0u32;
        // SAFETY: the buffers are as long as their lengths; the key is this pair's.
        let status = unsafe { BCryptSignHash(self.0 .0, None, hash, Some(&mut out), &mut n, BCRYPT_FLAGS(0)) };
        (status.0 >= 0 && n == 64).then_some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_update_core::manifest::{self, Manifest};
    use ft_update_core::{base64, hex};

    #[test]
    fn minimum_needs_its_own_signature_bound_to_the_release() {
        let pair = KeyPair::generate().unwrap();
        let public = pair.public().unwrap();
        let sign = |line| base64::encode(&pair.sign(&sha256(line).unwrap()).unwrap());
        let hash = hex::encode(&[9; 32]);
        let line = format!("v1\n0.1.1\nFinalTools-0.1.1-Setup.exe\n100\n{hash}\n");
        let sig = sign(line.as_bytes());
        let minimum_sig = sign(format!("{line}minimum_version=0.1.0\n").as_bytes());
        let check = |version: &str, second: &str| {
            let json = format!(r#"{{"v":1,"version":"0.1.1","file":"FinalTools-0.1.1-Setup.exe","size":100,"sha256":"{hash}","sig":"{sig}","minimum_version":"{version}","minimum_sig":"{second}"}}"#);
            verify_release(&manifest::decode(&json).unwrap(), Some(&public))
        };
        assert_eq!(check("0.1.0", &minimum_sig), Verdict::Verified);
        assert_eq!(check("0.1.1", &minimum_sig), Verdict::BadSignature);
        assert_eq!(check("0.1.0", &sig), Verdict::BadSignature);
    }

    #[test]
    fn sha256_matches_the_known_vectors() {
        assert_eq!(hex::encode(&sha256(b"").unwrap()), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(hex::encode(&sha256(b"abc").unwrap()), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        let million = vec![b'a'; 1_000_000];
        assert_eq!(hex::encode(&sha256(&million).unwrap()), "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0");
    }

    #[test]
    fn a_signature_verifies_with_its_key_and_with_nothing_else() {
        let pair = KeyPair::generate().expect("a key pair");
        let public = pair.public().expect("the public key");
        let other = KeyPair::generate().unwrap().public().unwrap();
        let hash = sha256(b"v1\n0.1.1\nFinalTools-0.1.1-Setup.exe\n100\nab\n").unwrap();
        let sig = pair.sign(&hash).expect("a signature");
        assert!(verify_p256(&public, &hash, &sig));
        assert!(!verify_p256(&other, &hash, &sig), "another key");
        let mut flipped = sig;
        flipped[10] ^= 1;
        assert!(!verify_p256(&public, &hash, &flipped), "a changed signature");
        let mut other_hash = hash;
        other_hash[0] ^= 1;
        assert!(!verify_p256(&public, &other_hash, &sig), "another message");
        assert!(!verify_p256(&[0u8; 64], &hash, &sig), "not a point on the curve");
    }

    #[test]
    fn verify_release_checks_the_signed_line_against_the_key() {
        let pair = KeyPair::generate().unwrap();
        let public = pair.public().unwrap();
        let m = |sig: [u8; 64]| Manifest { v: 1, version: "0.1.1".into(), file: "FinalTools-0.1.1-Setup.exe".into(), size: 100, sha256: hex::encode(&[9; 32]), sig: base64::encode(&sig) };
        let line = manifest::signing_line("0.1.1", "FinalTools-0.1.1-Setup.exe", 100, &hex::encode(&[9; 32]));
        let sig = pair.sign(&sha256(&line).unwrap()).unwrap();
        let good = manifest::decode(&manifest::encode(&m(sig))).unwrap();
        assert_eq!(verify_release(&good, Some(&public)), Verdict::Verified);
        assert_eq!(verify_release(&good, None), Verdict::NoKey);
        let mut tampered = good.clone();
        tampered.signed = manifest::signing_line("0.1.1", "FinalTools-0.1.1-Setup.exe", 101, &hex::encode(&[9; 32]));
        assert_eq!(verify_release(&tampered, Some(&public)), Verdict::BadSignature, "the size changed under the signature");
        let unsigned = manifest::decode(&manifest::encode(&m([0; 64]))).unwrap();
        assert_eq!(verify_release(&unsigned, Some(&public)), Verdict::BadSignature);
    }
}
