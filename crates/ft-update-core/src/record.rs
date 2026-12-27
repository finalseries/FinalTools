//! `update.json` in the data folder: the two switches of the 常规 page, what the last check found, and the installer
//! that waits to be installed. Its own file, outside `preferences.json` and outside the backup (the owner's decision
//! 11), in the same outer shape as the other settings files (`{ "v": 1, "data": { ... } }`). A file that cannot be
//! read gives the defaults; the app logs it.

use serde::{Deserialize, Serialize};

use crate::manifest::Manifest;

pub const FILE: &str = "update.json";
pub const FORMAT: u32 = 1;

/// 自动检查更新 and 自动安装更新（闲置或退出时）. Keep the original key and default (decisions 20–21).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Switches {
    pub auto_check: bool,
    pub install_on_exit: bool,
}

impl Default for Switches {
    fn default() -> Switches {
        Switches { auto_check: true, install_on_exit: true }
    }
}

/// What the last completed check found.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LastResult {
    UpToDate,
    Found { version: String },
    /// No connection, no name, a timeout.
    Unreachable,
    /// GitHub answered, but not with the manifest.
    Http { status: u32 },
    /// The manifest was read but not believed: bad shape or bad signature.
    Unverifiable,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    #[serde(default)]
    pub switches: Switches,
    /// When the last check completed, in seconds since the Unix epoch.
    #[serde(default)]
    pub last_check: Option<u64>,
    #[serde(default)]
    pub last_result: Option<LastResult>,
    /// A version whose manifest or file did not verify, or whose download failed too often: it is not downloaded
    /// again on its own, only after 检查更新.
    #[serde(default)]
    pub failed_version: Option<String>,
    /// The version the person was told about in a notice, so no restart tells it again.
    #[serde(default)]
    pub notified: Option<String>,
    /// A downloaded and verified installer waiting in the updates folder: its manifest, so the next start can check
    /// the file again and install it before anything else (a session that ended, decision 20).
    #[serde(default)]
    pub pending: Option<Manifest>,
    /// Verified along with the pending installer. A resumed file keeps the same delay exemption.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_minimum: Option<String>,
    /// How many starts have begun installing `pending`; after [`crate::policy::MAX_START_INSTALLS`] it is left alone.
    #[serde(default)]
    pub pending_starts: u32,
}

#[derive(Serialize, Deserialize)]
struct File {
    v: u32,
    data: Record,
}

pub fn encode(r: &Record) -> String {
    serde_json::to_string_pretty(&File { v: FORMAT, data: r.clone() }).unwrap_or_else(|_| "{}".to_string())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DecodeError {
    Json(String),
    Format(u32),
}

pub fn decode(text: &str) -> Result<Record, DecodeError> {
    let f: File = serde_json::from_str(text).map_err(|e| DecodeError::Json(e.to_string()))?;
    if f.v != FORMAT {
        return Err(DecodeError::Format(f.v));
    }
    Ok(f.data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_check_on_install_off_and_nothing_known() {
        let r = Record::default();
        assert_eq!(r.switches, Switches { auto_check: true, install_on_exit: true });
        assert_eq!(r.last_check, None);
        assert_eq!(r.last_result, None);
        assert_eq!(r.failed_version, None);
        assert_eq!(r.notified, None);
        assert_eq!(r.pending, None);
        assert_eq!(r.pending_starts, 0);
    }

    #[test]
    fn the_file_round_trips_and_fills_what_is_missing() {
        let m = Manifest { v: 1, version: "0.1.1".into(), file: "FinalTools-0.1.1-Setup.exe".into(), size: 100, sha256: "ab".repeat(32), sig: "AA==".into() };
        let r = Record {
            switches: Switches { auto_check: false, install_on_exit: false },
            last_check: Some(1_766_000_000),
            last_result: Some(LastResult::Found { version: "0.1.1".into() }),
            failed_version: Some("0.1.1".into()),
            notified: Some("0.1.1".into()),
            pending: Some(m),
            pending_minimum: Some("0.1.0".into()),
            pending_starts: 1,
        };
        let text = encode(&r);
        assert!(text.starts_with("{\n  \"v\": 1,\n  \"data\": {"), "{text}");
        assert!(text.contains("\"kind\": \"found\""), "{text}");
        assert!(text.contains("\"install_on_exit\": false") && text.contains("\"pending\": {"), "{text}");
        assert_eq!(decode(&text), Ok(r));
        assert_eq!(decode(r#"{ "v": 1, "data": {} }"#), Ok(Record::default()));
        let partial = decode(r#"{ "v": 1, "data": { "switches": { "auto_check": false, "install_on_exit": false }, "last_result": { "kind": "http", "status": 429 } } }"#).unwrap();
        assert_eq!(partial.last_result, Some(LastResult::Http { status: 429 }));
        assert_eq!((partial.pending, partial.pending_starts), (None, 0));
        for (kind, want) in [("up_to_date", LastResult::UpToDate), ("unreachable", LastResult::Unreachable), ("unverifiable", LastResult::Unverifiable)] {
            assert_eq!(decode(&format!(r#"{{ "v": 1, "data": {{ "last_result": {{ "kind": "{kind}" }} }} }}"#)).unwrap().last_result, Some(want));
        }
        assert_eq!(decode(r#"{ "v": 2, "data": {} }"#), Err(DecodeError::Format(2)));
        assert!(matches!(decode("nope"), Err(DecodeError::Json(_))));
        assert!(matches!(decode(r#"{ "v": 1 }"#), Err(DecodeError::Json(_))));
    }
}
