//! `update.json` in the data folder: the two switches of the 常规 page and what the last check found. Its own file,
//! outside `preferences.json` and outside the backup (the owner's decision 11), in the same outer shape as the other
//! settings files (`{ "v": 1, "data": { ... } }`). A file that cannot be read gives the defaults; the app logs it.

use serde::{Deserialize, Serialize};

pub const FILE: &str = "update.json";
pub const FORMAT: u32 = 1;

/// 自动检查更新 (on by default, decision 5) and 发现新版本时自动安装 (off by default, decision 6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Switches {
    pub auto_check: bool,
    pub auto_install: bool,
}

impl Default for Switches {
    fn default() -> Switches {
        Switches { auto_check: true, auto_install: false }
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
    /// A version whose manifest or file did not verify: it is not downloaded again on its own, only after 检查更新.
    #[serde(default)]
    pub failed_version: Option<String>,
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
        assert_eq!(r.switches, Switches { auto_check: true, auto_install: false });
        assert_eq!(r.last_check, None);
        assert_eq!(r.last_result, None);
        assert_eq!(r.failed_version, None);
    }

    #[test]
    fn the_file_round_trips_and_fills_what_is_missing() {
        let r = Record {
            switches: Switches { auto_check: false, auto_install: true },
            last_check: Some(1_766_000_000),
            last_result: Some(LastResult::Found { version: "0.1.1".into() }),
            failed_version: Some("0.1.1".into()),
        };
        let text = encode(&r);
        assert!(text.starts_with("{\n  \"v\": 1,\n  \"data\": {"), "{text}");
        assert!(text.contains("\"kind\": \"found\""), "{text}");
        assert_eq!(decode(&text), Ok(r));
        assert_eq!(decode(r#"{ "v": 1, "data": {} }"#), Ok(Record::default()));
        assert_eq!(decode(r#"{ "v": 1, "data": { "switches": { "auto_check": false, "auto_install": false }, "last_result": { "kind": "http", "status": 429 } } }"#).unwrap().last_result, Some(LastResult::Http { status: 429 }));
        for (kind, want) in [("up_to_date", LastResult::UpToDate), ("unreachable", LastResult::Unreachable), ("unverifiable", LastResult::Unverifiable)] {
            assert_eq!(decode(&format!(r#"{{ "v": 1, "data": {{ "last_result": {{ "kind": "{kind}" }} }} }}"#)).unwrap().last_result, Some(want));
        }
        assert_eq!(decode(r#"{ "v": 2, "data": {} }"#), Err(DecodeError::Format(2)));
        assert!(matches!(decode("nope"), Err(DecodeError::Json(_))));
        assert!(matches!(decode(r#"{ "v": 1 }"#), Err(DecodeError::Json(_))));
    }
}
