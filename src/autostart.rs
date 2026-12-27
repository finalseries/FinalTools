//! The system's startup entry (04-preferences' REQ-410): the only file of the workspace that names the Run key, the
//! StartupApproved key and a registry function that writes. Compiled into a normal build of the program only, behind
//! 03's power wall; every test build uses the fake in the data folder instead, and `src/gate.rs`'s scan test holds
//! every other file to that.
//!
//! Each call and what it rests on (pages opened 2026-12-13; the sketch's Appendix A ids):
//! - `RegOpenKeyExW` [D28]: "does not create the specified key if the key does not exist in the registry", so a read
//!   or a removal on a profile without the key changes nothing. Access rights: `KEY_QUERY_VALUE` is "Required to
//!   query the values of a registry key", `KEY_SET_VALUE` "Required to create, delete, or set a registry value"
//!   (registry-key-security-and-access-rights).
//! - `RegGetValueW` [D15]: "If the lpValue registry value does not exist, the function returns ERROR_FILE_NOT_FOUND";
//!   `RRF_RT_REG_SZ` "Restrict type to REG_SZ", `RRF_RT_REG_BINARY` "Restrict type to REG_BINARY"; with a null buffer
//!   "the function returns ERROR_SUCCESS and stores the size of the data, in bytes, in the variable pointed to by
//!   pcbData"; "If the data is a string, the function checks for a terminating null character. If one is not found, the
//!   string is stored with a null terminator if the buffer is large enough"; "If the pvData buffer is too small to
//!   receive the value, the function returns ERROR_MORE_DATA", and it "stores the required buffer size in the variable
//!   pointed to by pcbData", so the read is tried again at that size, a fixed number of times. "If the data type of the
//!   value does not meet this criteria, the function fails": a `FinalTools` Run value that is not `REG_SZ`, or an
//!   approval value that is not `REG_BINARY`, is a read failure (a limit; the page does not say whether
//!   `RRF_RT_REG_SZ` alone takes a `REG_EXPAND_SZ` value, and nothing here probes it).
//! - `RegCreateKeyExW` [D27]: "Creates the specified registry key. If the key already exists, the function opens it."
//! - `RegSetValueExW` [D14]: "If the data is of type REG_SZ, REG_EXPAND_SZ, or REG_MULTI_SZ, cbData must include the
//!   size of the terminating null character or characters." "If a value with this name is not already present in the
//!   key, the function adds it to the key." The data is at most 260 characters [D12], which the pure crate enforces.
//! - `RegDeleteValueW` [D16]: "The key must have been opened with the KEY_SET_VALUE access right."
//! - `RegCloseKey`: "The handle for a specified key should not be used after it has been closed"; "Key handles should
//!   not be left open any longer than necessary." Every handle opened here is closed on every path.
//!
//! The approval value is read and never written (D6): Task Manager's switch belongs to the user.

use ft_launcher_win::startup::{RawEntry, StartupEntry, StartupError, VALUE_NAME};
use ft_launcher_win::util::log;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegGetValueW, RegOpenKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
    KEY_QUERY_VALUE, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_ROUTINE_FLAGS, REG_SZ, RRF_RT_REG_BINARY, RRF_RT_REG_SZ,
};

/// The Run key [D12].
const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
/// Where Task Manager records the user's switch for each Run value (observed, not documented; the sketch's section 6).
const APPROVED: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run");

/// How many reads a value gets after its size query when each answers `ERROR_MORE_DATA` (the value grew meanwhile);
/// the buffer is grown between reads only, never after the last.
const READ_TRIES: usize = 4;

/// The real entry under `HKEY_CURRENT_USER`. Writes pass 03's gate first: a cargo-built copy never writes.
pub(crate) struct Registry;

/// An open key, closed when dropped.
struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: a handle this module opened, closed once.
        let r = unsafe { RegCloseKey(self.0) };
        if r != ERROR_SUCCESS {
            log(&format!("startup: RegCloseKey failed ({})", r.0));
        }
    }
}

/// Opens a key under `HKEY_CURRENT_USER` with these rights; `Ok(None)` when the key does not exist.
fn open(path: PCWSTR, rights: windows::Win32::System::Registry::REG_SAM_FLAGS) -> Result<Option<Key>, StartupError> {
    let mut key = HKEY::default();
    // SAFETY: a constant path and a local out handle.
    let r = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, path, None, rights, &mut key) };
    if r == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    if r != ERROR_SUCCESS {
        log(&format!("startup: RegOpenKeyExW failed ({})", r.0));
        return Err(StartupError::Refused(r.0));
    }
    Ok(Some(Key(key)))
}

fn name() -> HSTRING {
    HSTRING::from(VALUE_NAME)
}

/// The bytes of value `name` under `key` with the type `flags` restricts to; `Ok(None)` when there is no such value.
fn value_bytes(key: &Key, flags: REG_ROUTINE_FLAGS) -> Result<Option<Vec<u8>>, StartupError> {
    let name = name();
    let mut size = 0u32;
    // SAFETY: a size query with no buffer, then reads into a buffer whose length is passed as its size each time;
    // all on an open handle.
    unsafe {
        let r = RegGetValueW(key.0, PCWSTR::null(), PCWSTR(name.as_ptr()), flags, None, None, Some(&mut size));
        if r == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        if r != ERROR_SUCCESS {
            return Err(failed("RegGetValueW (size)", r));
        }
        let mut data = vec![0u8; size as usize];
        for attempt in 1..=READ_TRIES {
            let mut got = data.len() as u32;
            let r = RegGetValueW(key.0, PCWSTR::null(), PCWSTR(name.as_ptr()), flags, None, Some(data.as_mut_ptr().cast()), Some(&mut got));
            if r == ERROR_FILE_NOT_FOUND {
                return Ok(None);
            }
            if r == ERROR_MORE_DATA && attempt < READ_TRIES {
                // The size the call returned, and never the same size twice (a string stored without its
                // terminator needs two bytes more than it holds).
                let next = (got as usize).max(data.len() + 2);
                data.resize(next, 0);
                continue;
            }
            if r == ERROR_MORE_DATA {
                break;
            }
            if r != ERROR_SUCCESS {
                return Err(failed("RegGetValueW", r));
            }
            data.truncate(got as usize);
            return Ok(Some(data));
        }
        Err(failed("RegGetValueW (the value kept growing)", ERROR_MORE_DATA))
    }
}

fn failed(what: &str, r: WIN32_ERROR) -> StartupError {
    log(&format!("startup: {what} failed ({})", r.0));
    StartupError::Refused(r.0)
}

/// A `REG_SZ` value's text: UTF-16 units up to the first terminator.
fn text_of(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().copied().map(u16::from_le_bytes).collect();
    let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

impl StartupEntry for Registry {
    fn read(&self) -> Result<RawEntry, StartupError> {
        let command = match open(RUN, KEY_QUERY_VALUE)? {
            None => None,
            Some(key) => value_bytes(&key, RRF_RT_REG_SZ)?.map(|b| text_of(&b)),
        };
        // With no Run value the approval decides nothing (`classify` ignores it), so it is not read: an unreadable
        // approval value cannot turn an absent entry into a read failure.
        if command.is_none() {
            return Ok(RawEntry { command: None, approved: None });
        }
        let approved = match open(APPROVED, KEY_QUERY_VALUE)? {
            None => None,
            Some(key) => value_bytes(&key, RRF_RT_REG_BINARY)?,
        };
        Ok(RawEntry { command, approved })
    }

    fn write(&self, command: &str) -> Result<(), StartupError> {
        if let Err(r) = crate::gate::this_process() {
            log(&format!("startup: write refused, a development build ({})", r.reason()));
            return Err(StartupError::DevelopmentBuild);
        }
        let mut key = HKEY::default();
        // SAFETY: a constant path and a local out handle; the key is closed by `Key`.
        let r = unsafe { RegCreateKeyExW(HKEY_CURRENT_USER, RUN, None, PCWSTR::null(), REG_OPTION_NON_VOLATILE, KEY_QUERY_VALUE | KEY_SET_VALUE, None, &mut key, None) };
        if r != ERROR_SUCCESS {
            return Err(failed("RegCreateKeyExW", r));
        }
        let key = Key(key);
        // The data with its terminator, as the page requires for REG_SZ.
        let mut data: Vec<u8> = Vec::with_capacity((command.len() + 1) * 2);
        for u in command.encode_utf16().chain(std::iter::once(0)) {
            data.extend_from_slice(&u.to_le_bytes());
        }
        let name = name();
        // SAFETY: an open handle, a constant type, and the bytes of a local buffer.
        let r = unsafe { RegSetValueExW(key.0, PCWSTR(name.as_ptr()), None, REG_SZ, Some(&data)) };
        if r != ERROR_SUCCESS {
            return Err(failed("RegSetValueExW", r));
        }
        Ok(())
    }

    fn remove(&self) -> Result<(), StartupError> {
        if let Err(r) = crate::gate::this_process() {
            log(&format!("startup: remove refused, a development build ({})", r.reason()));
            return Err(StartupError::DevelopmentBuild);
        }
        let Some(key) = open(RUN, KEY_SET_VALUE)? else { return Ok(()) };
        let name = name();
        // SAFETY: an open handle and a constant name.
        let r = unsafe { RegDeleteValueW(key.0, PCWSTR(name.as_ptr())) };
        if r == ERROR_FILE_NOT_FOUND || r == ERROR_SUCCESS {
            return Ok(());
        }
        Err(failed("RegDeleteValueW", r))
    }
}
