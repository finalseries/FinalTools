//! The Windows calls that `std` does not offer.

use std::io;
use std::path::Path;
use std::time::Duration;

use windows::core::HSTRING;
use windows::Win32::Security::Cryptography::{
    BCryptGenRandom, BCryptHash, BCRYPT_SHA256_ALG_HANDLE, BCRYPT_USE_SYSTEM_PREFERRED_RNG,
};
use windows::Win32::Storage::FileSystem::{
    GetDriveTypeW, MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
};

/// 16 random bytes, for the id of a note, a folder or a line.
///
/// # Panics
/// When Windows has no random numbers. An id that is not random could be the one of another note.
pub fn random_id() -> [u8; 16] {
    random()
}

/// Random bytes, also for keys and nonces.
///
/// # Panics
/// As [`random_id`]: a nonce that is not random would give away what it seals.
pub(crate) fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    // SAFETY: the slice is writable for the whole call; the flag asks for no algorithm handle.
    let status = unsafe { BCryptGenRandom(None, &mut bytes, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    assert!(status.is_ok(), "no random numbers: {status:?}");
    bytes
}

pub(crate) fn sha256(data: &[u8]) -> io::Result<[u8; 32]> {
    let mut hash = [0; 32];
    // SAFETY: the pseudo-handle needs no opening; the slices carry their lengths.
    let status = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut hash) };
    match status.is_ok() {
        true => Ok(hash),
        false => Err(io::Error::other("BCryptHash failed")),
    }
}

/// A drive's letter stands for a folder on another computer. Windows knows that without asking there.
pub(crate) fn is_network_drive(letter: u8) -> bool {
    const DRIVE_REMOTE: u32 = 4;
    let root = HSTRING::from(format!("{}:\\", char::from(letter)));
    // SAFETY: the string ends with a NUL and lives for the whole call.
    unsafe { GetDriveTypeW(&root) == DRIVE_REMOTE }
}

/// Renames a file over another one.
///
/// Windows refuses that while another program reads the old file, as virus scanners, backups and the search index do for
/// a moment after each change. `std`'s rename can replace a file that is being read, if its reader allows files to be
/// deleted, which most do; for the others a few more tries follow. The first way returns only once the rename has reached
/// the disk. After the second one a power cut can bring back the old file, which is whole too.
pub(crate) fn replace(from: &Path, to: &Path) -> io::Result<()> {
    const TRIES: u32 = 5;
    const BETWEEN: Duration = Duration::from_millis(40);
    let mut result = Ok(());
    for again in 0..TRIES {
        if again > 0 {
            std::thread::sleep(BETWEEN);
        }
        result = rename_through(from, to).or_else(|_| std::fs::rename(from, to));
        if result.is_ok() {
            break;
        }
    }
    result
}

fn rename_through(from: &Path, to: &Path) -> io::Result<()> {
    let (from, to) = (HSTRING::from(from), HSTRING::from(to));
    let flags = MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH;
    // SAFETY: both strings end with a NUL and live for the whole call.
    let moved = unsafe { MoveFileExW(&from, &to, flags) };
    moved.map_err(|e| io::Error::from_raw_os_error(e.code().0 & 0xFFFF))
}
