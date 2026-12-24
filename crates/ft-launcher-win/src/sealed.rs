//! Bytes encrypted for the person's Windows account (DPAPI): what plug-ins keep and the account's token.

use windows::core::{w, Error};
use windows::Win32::Foundation::{LocalFree, ERROR_INVALID_DATA, HLOCAL};
use windows::Win32::Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB};

fn blob(bytes: &[u8]) -> windows::core::Result<CRYPT_INTEGER_BLOB> {
    let len = u32::try_from(bytes.len()).map_err(|_| Error::from(ERROR_INVALID_DATA))?;
    // Only read through: both functions take the pointer as `const` data.
    Ok(CRYPT_INTEGER_BLOB { cbData: len, pbData: bytes.as_ptr().cast_mut() })
}

/// What DPAPI gave, copied and its memory given back.
///
/// # Safety
/// `out` was filled by a `CryptProtectData` or `CryptUnprotectData` that succeeded, and is used no more after.
unsafe fn taken(out: CRYPT_INTEGER_BLOB) -> Vec<u8> {
    if out.pbData.is_null() {
        return Vec::new();
    }
    // SAFETY: DPAPI gave `cbData` bytes at `pbData`, this function's alone, to be freed with `LocalFree` once.
    unsafe {
        let bytes = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(Some(HLOCAL(out.pbData.cast())));
        bytes
    }
}

/// `plain` encrypted for the person's Windows account; opened again only with the same `id`.
pub(crate) fn seal(plain: &[u8], id: &str) -> windows::core::Result<Vec<u8>> {
    let (data, entropy) = (blob(plain)?, blob(id.as_bytes())?);
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: the input blobs point at `plain` and `id`, alive for the call, which only reads them; `out` is this
    // function's. No window is shown (`CRYPTPROTECT_UI_FORBIDDEN`).
    unsafe {
        CryptProtectData(&data, w!("FinalTools"), Some(&entropy), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)?;
        Ok(taken(out))
    }
}

pub(crate) fn unseal(sealed: &[u8], id: &str) -> windows::core::Result<Vec<u8>> {
    let (data, entropy) = (blob(sealed)?, blob(id.as_bytes())?);
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: as in `seal`.
    unsafe {
        CryptUnprotectData(&data, None, Some(&entropy), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)?;
        Ok(taken(out))
    }
}
