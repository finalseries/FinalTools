//! One length-prefixed JSON object per frame. No binary tail.
//!
//! The host starts ft-screenshot.exe with STARTUPINFOEX and STARTF_USESTDHANDLES.
//! Of the two anonymous pipes, only the child's ends appear in the handle list:
//! hStdInput reads ToHelper frames and hStdOutput writes FromHelper frames.
//! hStdError is NULL. The helper obtains both pipes with GetStdHandle. Neither
//! stream carries diagnostics. Closing the host writer signals immediate exit.
//! In acceptance builds only, --crash-on-start triggers a crash before hello.
use crate::{
    notice::Notice,
    settings::{valid_folder, Settings},
};
use serde::{de::DeserializeOwned, Deserialize, Serialize};

pub const VERSION: u32 = 2;
pub const MAX_JSON: usize = 1 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Capture,
    Ocr,
    PinClipboard,
    PinFile,
    TogglePins,
    ClosePins,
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
    },
    Quit {
        reason: QuitReason,
    },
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
}

impl State {
    pub fn needs_confirmation(self) -> bool {
        self.unexported_marks || self.pins != 0 || self.hidden_pins != 0 || self.dirty_results != 0
    }
    pub fn idle(self) -> bool {
        !self.needs_confirmation() && !self.overlay && self.results == 0 && !self.dialog && !self.recognizing
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum FromHelper {
    Ready {},
    Mismatch {},
    Pong {},
    State(State),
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

impl ToHelper {
    fn validate(&self) -> Result<(), Error> {
        if let Self::Run { settings, .. } = self {
            if !(1..=100).contains(&settings.quality) || !valid_folder(&settings.folder) {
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
