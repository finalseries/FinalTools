//! 开机启动 (REQ-410) without an operating-system call: the Run value's text, the approval bytes the system writes
//! when the user switches an entry off in Task Manager, the state the general page shows, and the codec of the test
//! builds' fake entry. This module names no key: the places in the system live in the root binary's writer alone,
//! and the Windows adapters reach the entry through a seam this module knows nothing about.
//!
//! The approval bytes are observed, not documented (the sketch's section 6): twelve bytes, byte 0 the tag, bytes 1 to
//! 3 zero, bytes 4 to 11 free (observed to hold a time). Anything off that pattern, a short value included, is
//! [`Approval::Unknown`] and is shown as enabled, never silently as either.

use std::path::{Path, PathBuf};

use ft_common::pathkey::PathKey;
use serde::{Deserialize, Serialize};

/// The Run value's name.
pub const VALUE_NAME: &str = "FinalTools";
/// The argument a start from the Run value carries: it changes only the single-instance hand-over.
pub const ARG: &str = "--autostart";
/// The most UTF-16 units a Run value's data may hold.
pub const DATA_LIMIT: usize = 260;

/// The path is longer than the Run value can hold with the quotes and the argument.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TooLong;

/// `"<exe>" --autostart`: at most [`DATA_LIMIT`] units, so a path of more than 246 is refused.
pub fn command_line(exe: &Path) -> Result<String, TooLong> {
    let path = exe.to_string_lossy();
    let units = path.encode_utf16().count() + 2 + 1 + ARG.encode_utf16().count();
    if units > DATA_LIMIT {
        return Err(TooLong);
    }
    Ok(format!("\"{path}\" {ARG}"))
}

/// The executable a stored command names: the quoted first token, or the first token up to a space.
pub fn exe_of(command: &str) -> Option<PathBuf> {
    let c = command.trim_start();
    let first = match c.strip_prefix('"') {
        Some(rest) => rest.split('"').next()?,
        None => c.split(' ').next()?,
    };
    if first.is_empty() {
        return None;
    }
    Some(PathBuf::from(first))
}

/// What the two values hold now: the Run value's text and the approval value's bytes, each `None` when absent.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RawEntry {
    pub command: Option<String>,
    pub approved: Option<Vec<u8>>,
}

/// The approval value's length under the observed rule.
pub const APPROVAL_LEN: usize = 12;
/// The tag of an entry the user left enabled.
pub const ENABLED_TAG: u8 = 0x02;
/// The tag of an entry the user switched off in Task Manager.
pub const DISABLED_TAG: u8 = 0x03;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Approval {
    /// No approval value: the system has never recorded a switch for this entry; it runs.
    Absent,
    Enabled,
    Disabled,
    /// Bytes off the observed rule, kept for the log.
    Unknown(Vec<u8>),
}

impl Approval {
    /// The rule, applied whole: `None` is `Absent`; twelve bytes with bytes 1 to 3 zero and the tag `02` or `03` are
    /// `Enabled` or `Disabled`; anything else is `Unknown`.
    pub fn read(approved: Option<&[u8]>) -> Approval {
        let Some(b) = approved else { return Approval::Absent };
        if b.len() == APPROVAL_LEN && b[1..4] == [0, 0, 0] {
            match b[0] {
                ENABLED_TAG => return Approval::Enabled,
                DISABLED_TAG => return Approval::Disabled,
                _ => {}
            }
        }
        Approval::Unknown(b.to_vec())
    }
}

/// A Run value that names an executable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub exe: PathBuf,
    /// The executable is this program's own file, compared as a [`PathKey`].
    pub matches_this: bool,
    pub approval: Approval,
}

/// What the general page shows: `None` when there is no Run value, or one that names no executable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartupState {
    pub entry: Option<Entry>,
}

/// The executable and the approval are classified independently (the sketch's 5.1).
pub fn classify(raw: &RawEntry, this_exe: &Path) -> StartupState {
    let entry = raw.command.as_deref().and_then(exe_of).map(|exe| {
        let matches_this = PathKey::from_windows_path(&exe.to_string_lossy()) == PathKey::from_windows_path(&this_exe.to_string_lossy());
        Entry { exe, matches_this, approval: Approval::read(raw.approved.as_deref()) }
    });
    StartupState { entry }
}

/// The fake's file on disk: the command as text, the approval bytes in hexadecimal; both optional.
#[derive(Serialize, Deserialize)]
struct FakeFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    approved: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FakeError {
    /// Not the JSON object of the fake.
    Json(String),
    /// The approval field is not an even run of hexadecimal digits.
    Hex,
}

pub fn encode_fake(raw: &RawEntry) -> String {
    let f = FakeFile { command: raw.command.clone(), approved: raw.approved.as_deref().map(hex) };
    serde_json::to_string_pretty(&f).unwrap_or_else(|_| "{}".to_string())
}

pub fn decode_fake(text: &str) -> Result<RawEntry, FakeError> {
    let f: FakeFile = serde_json::from_str(text).map_err(|e| FakeError::Json(e.to_string()))?;
    let approved = match f.approved {
        None => None,
        Some(h) => Some(hex_bytes(&h).ok_or(FakeError::Hex)?),
    };
    Ok(RawEntry { command: f.command, approved })
}

/// The bytes as lower-case hexadecimal, two digits each: the fake's form of the approval, and the log's.
pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::with_capacity(bytes.len() * 2), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

fn hex_bytes(h: &str) -> Option<Vec<u8>> {
    if h.len() % 2 != 0 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    (0..h.len()).step_by(2).map(|i| u8::from_str_radix(&h[i..i + 2], 16).ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_line_quotes_the_path_and_adds_the_flag() {
        assert_eq!(command_line(Path::new(r"C:\Tools\finaltools.exe")).unwrap(), r#""C:\Tools\finaltools.exe" --autostart"#);
        let fits = format!(r"C:\{}", "a".repeat(243));
        assert_eq!(fits.encode_utf16().count(), 246);
        assert!(command_line(Path::new(&fits)).is_ok(), "246 units pass");
        let long = format!(r"C:\{}", "a".repeat(244));
        assert_eq!(command_line(Path::new(&long)), Err(TooLong), "247 units are refused");
        // Units, not bytes: a two-byte character counts once.
        let wide = format!(r"C:\{}", "工".repeat(243));
        assert!(command_line(Path::new(&wide)).is_ok());
    }

    #[test]
    fn exe_of_reads_quoted_and_bare_commands() {
        assert_eq!(exe_of(r#""C:\Program Files\FT\finaltools.exe" --autostart"#), Some(PathBuf::from(r"C:\Program Files\FT\finaltools.exe")));
        assert_eq!(exe_of(r#""C:\FT\finaltools.exe""#), Some(PathBuf::from(r"C:\FT\finaltools.exe")));
        assert_eq!(exe_of(r"C:\FT\finaltools.exe --autostart"), Some(PathBuf::from(r"C:\FT\finaltools.exe")));
        assert_eq!(exe_of(r"C:\FT\finaltools.exe"), Some(PathBuf::from(r"C:\FT\finaltools.exe")));
        assert_eq!(exe_of(""), None);
        assert_eq!(exe_of("\"\""), None);
    }

    #[test]
    fn approval_read_is_a_full_length_rule() {
        let enabled = [0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let disabled = [0x03, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1];
        let odd_disabled = [0x03, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let odd_enabled = [0x02, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(Approval::read(None), Approval::Absent);
        assert_eq!(Approval::read(Some(&enabled)), Approval::Enabled);
        assert_eq!(Approval::read(Some(&disabled)), Approval::Disabled);
        assert_eq!(Approval::read(Some(&odd_disabled)), Approval::Unknown(odd_disabled.to_vec()));
        assert_eq!(Approval::read(Some(&odd_enabled)), Approval::Unknown(odd_enabled.to_vec()));
        assert_eq!(Approval::read(Some(&[0x02])), Approval::Unknown(vec![0x02]), "a tag alone is not a state");
        assert_eq!(Approval::read(Some(&[0x03])), Approval::Unknown(vec![0x03]));
        assert_eq!(Approval::read(Some(&[0x06, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0])), Approval::Unknown(vec![6, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
    }

    #[test]
    fn classify_follows_the_state_table() {
        let this = Path::new(r"C:\FT\finaltools.exe");
        let same = r#""c:/ft/FINALTOOLS.EXE" --autostart"#.to_string();
        let other = r#""D:\Elsewhere\finaltools.exe" --autostart"#.to_string();
        let enabled = vec![0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let disabled = vec![0x03, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(classify(&RawEntry::default(), this).entry, None);
        assert_eq!(classify(&RawEntry { command: None, approved: Some(disabled.clone()) }, this).entry, None, "an approval with no Run value is no entry");
        let e = |command: &String, approved: Option<&Vec<u8>>| classify(&RawEntry { command: Some(command.clone()), approved: approved.cloned() }, this).entry.unwrap();
        let s = e(&same, None);
        assert!(s.matches_this);
        assert_eq!(s.approval, Approval::Absent);
        assert_eq!(s.exe, PathBuf::from("c:/ft/FINALTOOLS.EXE"));
        assert_eq!(e(&same, Some(&enabled)).approval, Approval::Enabled);
        assert_eq!(e(&same, Some(&disabled)).approval, Approval::Disabled);
        let o = e(&other, Some(&enabled));
        assert!(!o.matches_this);
        assert_eq!(o.approval, Approval::Enabled);
        assert_eq!(e(&other, Some(&disabled)).approval, Approval::Disabled);
        let u = e(&same, Some(&vec![0x02]));
        assert!(u.matches_this);
        assert_eq!(u.approval, Approval::Unknown(vec![0x02]));
        assert!(e(&"C:\\FT\\finaltools.exe".to_string(), None).matches_this, "a bare command");
    }

    #[test]
    fn fake_codec_round_trip() {
        let raw = RawEntry { command: Some(r#""C:\FT\finaltools.exe" --autostart"#.to_string()), approved: Some(vec![0x03, 0, 0, 0, 0xab, 0xcd, 0, 0, 0, 0, 0, 0xff]) };
        let text = encode_fake(&raw);
        assert!(text.contains("\"030000" ), "{text}");
        assert_eq!(decode_fake(&text), Ok(raw));
        let only_command = RawEntry { command: Some("x".to_string()), approved: None };
        assert_eq!(decode_fake(&encode_fake(&only_command)), Ok(only_command));
        assert_eq!(decode_fake("{}"), Ok(RawEntry::default()));
        assert_eq!(decode_fake(r#"{ "approved": "abc" }"#), Err(FakeError::Hex));
        assert_eq!(decode_fake(r#"{ "approved": "zz" }"#), Err(FakeError::Hex));
        assert!(matches!(decode_fake("not json"), Err(FakeError::Json(_))));
    }
}
