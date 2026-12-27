//! Windows adapters of the update: the one HTTPS request ([`http`]), SHA-256 and the signature check ([`crypto`]),
//! the two steps composed for the policy ([`check`]) and starting the installer ([`installer`]). The only code of
//! FinalTools that reaches a network: the update reaches GitHub alone (the owner's decision 1 of 2026-12-18), a
//! plug-in's request ([`http::plugin_request`], 08-plugins) only the `https` hosts its manifest lists, and the
//! account's, sent the same way, only its own site once the person asks to sign in.

pub mod check;
pub mod crypto;
pub mod http;
pub mod installer;
