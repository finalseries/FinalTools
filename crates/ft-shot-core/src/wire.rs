//! One length-prefixed JSON object per frame. No binary tail.
//!
//! The host starts ft-screenshot.exe with STARTUPINFOEX and STARTF_USESTDHANDLES.
//! Of the two anonymous pipes, only the child's ends appear in the handle list:
//! hStdInput reads ToHelper frames and hStdOutput writes FromHelper frames.
//! hStdError is NULL. The helper obtains both pipes with GetStdHandle. Neither
//! stream carries diagnostics. Closing the host writer signals immediate exit.
//! In acceptance builds only, --crash-on-start triggers a crash before hello.
use crate::{
    annotate::AnnotatePrefs,
    notice::{FileName, Notice},
    ocr::{Languages, Recognition},
    record::{Choices, Sounds, Switches},
    settings::{valid_folder, Format, SaveMode, Settings},
};
use ft_common::{lang::Lang, summon::Hotkey};
use ft_shots_core::wire::Source;
use serde::{de::DeserializeOwned, Deserialize, Serialize};

pub const VERSION: u32 = 22;
pub const MAX_JSON: usize = 1 << 20;

/// One successful parent directory, only for the lifetime of the host.
/// Never serialize it into a notice, preferences, or diagnostics.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct SaveFolder(String);

impl SaveFolder {
    pub fn path(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for SaveFolder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SaveFolder(..)")
    }
}

impl TryFrom<String> for SaveFolder {
    type Error = &'static str;

    fn try_from(mut path: String) -> Result<Self, Self::Error> {
        if path.encode_utf16().count() < 32_768 && valid_folder(&path) {
            // Windows takes `unc` in any case, the paths of Rust do not.
            if path.get(..8).is_some_and(|start| start.eq_ignore_ascii_case(r"\\?\UNC\")) {
                path.replace_range(4..7, "UNC");
            }
            Ok(Self(path))
        } else {
            Err("invalid save directory")
        }
    }
}

/// The name of a program, as the clipboard history shows it. Never print it
/// (15's SAFE-1505).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ProgramName(pub String);

impl std::fmt::Debug for ProgramName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ProgramName(..)")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Shot,
    LongShot,
    Film,
}

/// A picture of the screen, and the program that was in use for it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Taken {
    pub kind: Kind,
    pub program: Option<ProgramName>,
}

/// Where a picture is. Never print it (SC-SAFE-15).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Picture(pub Source);

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self.0 {
            Source::File { .. } => "File(..)",
            Source::Pixels { .. } => "Pixels(..)",
        })
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Out {
    /// The full path of the file, as Windows has it in UTF-16.
    Saved(Vec<u16>),
    /// The sequence number of the clipboard right after the copy.
    Copied(u32),
}

impl std::fmt::Debug for Out {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Saved(_) => f.write_str("Saved(..)"),
            Self::Copied(number) => write!(f, "Copied({number})"),
        }
    }
}

/// What the helper made of the screen and gave out (15's REQ-1505).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Made {
    pub kind: Kind,
    /// Milliseconds since the Unix epoch.
    pub at: i64,
    /// From the Run that it came of.
    pub program: Option<ProgramName>,
    /// Of a film.
    pub length_ms: Option<u32>,
    pub out: Out,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaveOptions {
    pub save_mode: SaveMode,
    pub folder: String,
    pub format: Format,
    pub quality: u8,
}

impl std::fmt::Debug for SaveOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SaveOptions(..)")
    }
}

impl From<&Settings> for SaveOptions {
    fn from(s: &Settings) -> Self {
        Self {
            save_mode: s.save_mode,
            folder: s.folder.clone(),
            format: s.format,
            quality: s.quality,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Capture,
    Ocr,
    PinClipboard,
    PinFile,
    TogglePins,
    ClosePins,
    /// The window that lists every pin.
    ManagePins,
    /// Records a part of the screen. While it does, the same action ends it.
    Record,
    #[cfg(feature = "shot-test-actions")]
    TestOverlay,
    #[cfg(feature = "shot-test-actions")]
    TestCrash,
    #[cfg(feature = "shot-test-actions")]
    TestHangUi,
    #[cfg(feature = "shot-test-actions")]
    TestHangProcess,
    #[cfg(feature = "shot-test-actions")]
    TestFailAllocation,
}

#[cfg(feature = "shot-test-actions")]
pub const TEST_ACTIONS: &[Action] = &[
    Action::TestOverlay,
    Action::TestCrash,
    Action::TestHangUi,
    Action::TestHangProcess,
    Action::TestFailAllocation,
];

#[cfg(not(feature = "shot-test-actions"))]
pub const TEST_ACTIONS: &[Action] = &[];

/// Acceptance overlay's 输出为贴图 button. These (left, top, right, bottom)
/// offsets from the primary monitor's center are physical pixels at every DPI.
#[cfg(feature = "shot-test-actions")]
pub const TEST_PIN_BUTTON: (i32, i32, i32, i32) = (-100, 0, 100, 48);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuitReason {
    Disable,
    HostExit,
    Shutdown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum ToHelper {
    Hello {
        version: u32,
    },
    Run {
        action: Action,
        trigger_window: u64,
        settings: Box<Settings>,
        /// The shortcuts that run 錄屏, and so end it as well. They are not to
        /// be in the film (SC-REQ-1135).
        ends: Vec<Hotkey>,
        /// The program that was in use, if it is known.
        program: Option<ProgramName>,
    },
    /// Pins a picture that the host has found, without a dialog (15's REQ-1523).
    PinPicture {
        picture: Picture,
        trigger_window: u64,
        /// "新贴图保持在最上层"
        topmost: bool,
        /// None if it is not known to be a screenshot of ours. Then nothing is
        /// told of a copy of the pin.
        taken: Option<Taken>,
    },
    AnnotatePrefs(AnnotatePrefs),
    /// The stored settings for recognitions. Sent after Ready and at every
    /// change: the menu of a pin starts recognitions without a Run
    /// (SC-REQ-825).
    Recognition(Recognition),
    /// What the sound panel of a recording keeps. Sent after Ready
    /// (SC-REQ-1138, 1139).
    Sounds(Sounds),
    /// What is chosen beside a recording. Sent after Ready (SC-REQ-1145, 1146).
    Choices(Choices),
    /// The language of the interface. Sent after Ready, before anything that
    /// shows a text, and at every change.
    Interface {
        language: Lang,
    },
    SaveContext {
        id: u64,
        previous: Option<SaveFolder>,
        options: Option<SaveOptions>,
    },
    Quit {
        reason: QuitReason,
    },
    /// The settings page lists what is installed at that moment (SC-REQ-802).
    Languages {},
    Ping {},
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct State {
    pub overlay: bool,
    pub overlay_window: Option<u64>,
    pub pins: u32,
    pub hidden_pins: u32,
    pub unexported_marks: bool,
    /// Total open result windows, including those with edits.
    pub results: u32,
    pub dirty_results: u32,
    pub dialog: bool,
    pub recognizing: bool,
    /// A picture is on its way to a pin, from the clipboard or a file.
    pub loading: bool,
    /// The window that lists the pins is open, even over none.
    pub manager: bool,
    /// From the countdown until the film is saved. What there is of it is kept
    /// when the helper ends, but the user decides (SC-REQ-120).
    pub recording: bool,
    /// A GIF is being made, or its options are open. Nobody is asked before that
    /// ends: the film is there (SC-EDGE-1121).
    pub gif: bool,
}

impl State {
    pub fn needs_confirmation(self) -> bool {
        self.unexported_marks || self.pins != 0 || self.hidden_pins != 0 || self.dirty_results != 0 || self.recording
    }
    pub fn idle(self) -> bool {
        !self.needs_confirmation()
            && !self.overlay
            && self.results == 0
            && !self.dialog
            && !self.recognizing
            && !self.loading
            && !self.manager
            && !self.gif
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum FromHelper {
    Ready {},
    Mismatch {},
    Pong {},
    State(State),
    AnnotatePrefs(AnnotatePrefs),
    /// A result window changed them. The host stores what is new.
    Recognition(Recognition),
    /// The switches on the bar of a recording changed. The host stores what is
    /// new (SC-REQ-1102).
    RecordSwitches(Switches),
    /// The sound panel of a recording changed them. The host stores them
    /// (SC-REQ-1138, 1139).
    Sounds(Sounds),
    /// They were changed beside a recording. The host stores them (SC-REQ-1145,
    /// 1146).
    Choices(Choices),
    RequestSaveContext {
        id: u64,
    },
    Saved {
        folder: SaveFolder,
        file_name: FileName,
    },
    /// Beside the notice of a copy and Saved, which are for every picture. This
    /// is only for those of the screen.
    Made(Made),
    /// None if the system could not be asked.
    Languages {
        list: Option<Languages>,
    },
    Notice(Notice),
    Crashing {},
    IdleExit {},
}

/// The helper sends this reply first and exits on mismatch.
pub fn handshake(version: u32) -> FromHelper {
    if version == VERSION {
        FromHelper::Ready {}
    } else {
        FromHelper::Mismatch {}
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Truncated,
    Oversize,
    Trailing,
    InvalidMessage,
}

/// Check before allocating a body buffer or waiting for its bytes.
pub fn body_len(header: &[u8]) -> Result<usize, Error> {
    let bytes: [u8; 4] = header.first_chunk().copied().ok_or(Error::Truncated)?;
    let len = u32::from_le_bytes(bytes) as usize;
    if len > MAX_JSON {
        return Err(Error::Oversize);
    }
    Ok(len)
}

fn encode(message: &impl Serialize) -> Result<Vec<u8>, Error> {
    let mut frame = vec![0; 4];
    serde_json::to_writer(&mut frame, message).map_err(|_| Error::InvalidMessage)?;
    let len = frame.len() - 4;
    if len > MAX_JSON {
        return Err(Error::Oversize);
    }
    frame[..4].copy_from_slice(&(len as u32).to_le_bytes());
    Ok(frame)
}

fn decode<T: DeserializeOwned>(frame: &[u8]) -> Result<T, Error> {
    let end = 4 + body_len(frame)?;
    let body = frame.get(4..end).ok_or(Error::Truncated)?;
    if frame.len() != end {
        return Err(Error::Trailing);
    }
    serde_json::from_slice(body).map_err(|_| Error::InvalidMessage)
}

/// Without a folder for videos there are still screenshots.
fn usable(folder: &str) -> bool {
    folder.is_empty() || valid_folder(folder)
}

impl ToHelper {
    fn validate(&self) -> Result<(), Error> {
        if let Self::SaveContext {
            options: Some(s), ..
        } = self
        {
            if !(1..=100).contains(&s.quality) || !valid_folder(&s.folder) {
                return Err(Error::InvalidMessage);
            }
        }
        if let Self::Run { settings, .. } = self {
            if !(1..=100).contains(&settings.quality) || !valid_folder(&settings.folder) || !usable(&settings.record_folder) {
                return Err(Error::InvalidMessage);
            }
        }
        Ok(())
    }

    pub fn encode(&self) -> Result<Vec<u8>, Error> {
        self.validate()?;
        encode(self)
    }
    pub fn decode(frame: &[u8]) -> Result<Self, Error> {
        let message: Self = decode(frame)?;
        message.validate()?;
        Ok(message)
    }
}

impl FromHelper {
    pub fn encode(&self) -> Result<Vec<u8>, Error> {
        encode(self)
    }
    pub fn decode(frame: &[u8]) -> Result<Self, Error> {
        decode(frame)
    }
}
