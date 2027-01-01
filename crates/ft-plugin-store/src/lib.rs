//! The plug-in store (the owner's ruling of 2026-12-18, recorded outside the repository: the store is a public GitHub
//! repository whose index the owner signs), with no operating-system call and no network. The network and the
//! signature check are the update module's Windows adapters; this crate fixes what travels through them and what is
//! done with it.
//!
//! - [`index`]: `index.json`, the list of plug-ins the store offers, and `index.sig`, the owner's signature over it.
//! - [`zip`]: the one archive format a package comes in, read with every limit the host wants.
//! - [`page`]: what the store's page of a plug-in shows besides its manifest, its icon and screenshots among it.
//! - [`news`]: what is new, as the store's large cards tell it, and the collections.
//! - [`front`]: which of it the store's first page shows, and in what order.
//! - [`package`]: a package's contents checked against `plugin.json` and against the index entry it was fetched for.
//! - [`install`]: a package written into the plug-ins folder whole or not at all; a plug-in taken out again.
//! - [`record`]: `plugins.json` in the data folder: the store's two switches and each installed plug-in's settings.
//! - [`catalog`]: the index and the installed plug-ins put together as the store page lists them.
//! - [`auto`]: when the installed plug-ins are updated without being asked, and which.
//! - [`text`]: every text the store shows, in Simplified Chinese.
//!
//! `docs/08-plugins/store.md` says why each is shaped as it is.

#![forbid(unsafe_code)]

pub mod auto;
pub mod catalog;
pub mod front;
pub mod index;
pub mod install;
mod json;
pub mod news;
pub mod package;
pub mod page;
pub mod record;
pub mod text;
pub mod zip;

/// The plug-in repository's releases on GitHub; the index and every package hang off it.
pub const RELEASES: &str = "https://github.com/finalseries/FinalTools-plugins/releases";

/// Where the source of each plug-in is, in a folder named like its id.
pub const SOURCE: &str = "https://github.com/finalseries/FinalTools-plugins/tree/main/plugins";
