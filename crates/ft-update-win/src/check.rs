//! The two network steps of the policy, composed: the check (fetch the manifest, check its shape and its signature)
//! and the download (fetch the installer, check its hash). Each returns what the policy takes and a line for the log;
//! nothing here logs or keeps state.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use ft_update_core::installer;
use ft_update_core::manifest::{self, Release, MAX_MANIFEST};
use ft_update_core::policy::{CheckOutcome, DownloadFailure};
use ft_update_core::version::Version;

use crate::crypto::{self, Verdict};
use crate::http::{self, FetchError};

/// What a step came to, with a line for the log that names no path.
pub struct Done<T> {
    pub outcome: T,
    pub detail: String,
}

/// `GET` the manifest at `url`, then the shape check and the signature check against `key`.
pub fn check(url: &str, user_agent: &str, key: Option<&[u8; 64]>) -> Done<CheckOutcome> {
    let response = match http::get(url, user_agent, MAX_MANIFEST) {
        Ok(r) => r,
        Err(FetchError::TooLarge) => return Done { outcome: CheckOutcome::Unverifiable { version: None }, detail: "the manifest is over the size limit".into() },
        Err(e) => return Done { outcome: CheckOutcome::Unreachable, detail: format!("the manifest could not be fetched: {e:?}") },
    };
    match response.status {
        200 => {}
        404 => return Done { outcome: CheckOutcome::None, detail: "no manifest (404)".into() },
        s => return Done { outcome: CheckOutcome::Http(s), detail: format!("the manifest request got status {s}") },
    }
    let text = String::from_utf8_lossy(&response.body);
    let release = match manifest::decode(&text) {
        Ok(r) => r,
        Err(why) => {
            // The version the body names, if it names one, so that version is held back.
            let version = serde_version(&text);
            return Done { outcome: CheckOutcome::Unverifiable { version }, detail: format!("the manifest was refused: {why:?}") };
        }
    };
    match crypto::verify_release(&release, key) {
        Verdict::Verified => Done { detail: format!("manifest verified: {}", release.version), outcome: CheckOutcome::Found(release) },
        Verdict::NoKey => Done { outcome: CheckOutcome::NoKey, detail: "no public key in this build".into() },
        Verdict::BadSignature => Done { detail: format!("the manifest's signature did not verify ({})", release.version), outcome: CheckOutcome::Unverifiable { version: Some(release.version) } },
    }
}

/// The `version` field of a JSON object that failed the full check, when it is a version.
fn serde_version(text: &str) -> Option<Version> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    Version::parse(v.get("version")?.as_str()?)
}

/// The installer of `release` under `folder`, fetched from `url` unless a file of that name, size and hash is there
/// already, and checked against the manifest's hash. On any failure nothing of the download stays; `cancel` set
/// (the program is closing) stops the transfer at the next chunk, with the same result.
pub fn download(url: &str, user_agent: &str, release: &Release, folder: &Path, cancel: &AtomicBool) -> Done<Result<PathBuf, DownloadFailure>> {
    let file = folder.join(&release.file);
    if hash_matches(&file, release) {
        return Done { outcome: Ok(file), detail: "the installer was already downloaded and verified".into() };
    }
    if let Err(e) = std::fs::create_dir_all(folder) {
        return Done { outcome: Err(DownloadFailure::Fetch), detail: format!("the updates folder could not be made: {e}") };
    }
    let part = folder.join(format!("{}{}", release.file, installer::PART));
    let _ = std::fs::remove_file(&part);
    if let Err(e) = http::get_to_file(url, user_agent, release.size, &part, cancel) {
        return Done { outcome: Err(DownloadFailure::Fetch), detail: format!("the installer could not be fetched: {e:?}") };
    }
    if !hash_matches(&part, release) {
        let _ = std::fs::remove_file(&part);
        return Done { outcome: Err(DownloadFailure::Hash), detail: "the installer's hash is not the manifest's; deleted".into() };
    }
    let _ = std::fs::remove_file(&file);
    match std::fs::rename(&part, &file) {
        Ok(()) => Done { outcome: Ok(file), detail: format!("installer downloaded and verified: {}", release.version) },
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            Done { outcome: Err(DownloadFailure::Fetch), detail: format!("the installer could not be renamed: {e}") }
        }
    }
}

/// Removes every `.part` file under `folder` (a download cut by an exit or a crash); how many went. A folder that is
/// not there has none.
pub fn remove_partials(folder: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(folder) else { return 0 };
    entries
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(installer::PART))
        .filter(|e| std::fs::remove_file(e.path()).is_ok())
        .count()
}

/// The installer of `release` already under `folder`, whole and matching, as a start checks the waiting file (the
/// policy's `pending`) before installing it; `None` when it is gone or not the manifest's.
pub fn verified_file(folder: &Path, release: &Release) -> Option<PathBuf> {
    let file = folder.join(&release.file);
    hash_matches(&file, release).then_some(file)
}

/// Whether `path` holds exactly `release.size` bytes with `release.sha256`.
fn hash_matches(path: &Path, release: &Release) -> bool {
    let Ok(bytes) = std::fs::read(path) else { return false };
    bytes.len() as u64 == release.size && crypto::sha256(&bytes).is_some_and(|h| h == release.sha256)
}
