//! Checking for and applying updates (the owner's decisions of 2026-12-18, recorded outside the repository: update
//! checks are allowed, only this module goes online, only to GitHub), with no operating-system call.
//!
//! - [`version`]: `MAJOR.MINOR.PATCH` and its order.
//! - [`manifest`]: the signed release manifest `FinalTools-update.json`, the line it signs, the installer's name and
//!   the addresses on GitHub.
//! - [`record`]: `update.json` in the data folder: the two switches and what the last check found.
//! - [`policy`]: when a check is due, what a check's result means, when a found update is downloaded and installed,
//!   and what the 关于 page says about it.
//! - [`text`]: every text the update shows, in Simplified Chinese.
//! - [`key`]: the public key the manifest's signature is checked against.
//! - [`installer`]: the silent command line the downloaded installer is run with, and where it is kept.
//! - [`base64`], [`hex`]: the two encodings the manifest uses.

#![forbid(unsafe_code)]

pub mod base64;
pub mod hex;
pub mod idle;
pub mod installer;
pub mod key;
pub mod manifest;
pub mod policy;
pub mod record;
pub mod text;
pub mod version;
