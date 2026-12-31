//! What FinalTools and `ft-files.exe` say to each other, over the standard input and output of the latter: one JSON
//! object after its length in four bytes. The end of the input means that it has to go.
//!
//! None of these types can be printed: they have names of files and what was typed (SAFE-1404).

use std::io::{self, Read, Write};

use serde::{de::DeserializeOwned, Deserialize, Serialize};

use crate::rules::Range;
use crate::tier::Tier;

pub const VERSION: u32 = 5;
/// The names packed on the drive, and the rest of the index: all there is in the folder that `Start` names, with the
/// last while it is written.
pub const NAMES: &str = "names";
pub const INDEX: &str = "index";
pub const NEW_INDEX: &str = "index.new";
/// 200 results fit, unless many of them have paths of the greatest length there is.
const MOST: usize = 32 << 20;

/// What the person chose in the settings.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    pub range: Range,
    pub tier: Tier,
    /// 另外搜索的文件夹
    pub added: Vec<String>,
    /// 不搜索的文件夹
    pub excluded: Vec<String>,
    /// 次要位置, `None` as long as the list was not changed.
    pub secondary: Option<Vec<String>>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum ToFiles {
    /// The first message. `folder` is where the index is kept.
    Start {
        version: u32,
        folder: String,
        settings: Settings,
    },
    /// `choice` comes back in every `Status` from then on; with the settings in `Start` it is 0.
    Settings {
        choice: u32,
        settings: Settings,
    },
    /// Takes the place of the search before, which gets no answer if it has none yet.
    Search {
        id: u64,
        text: String,
        limit: u32,
    },
    /// 重新建立索引. Answered with `Rebuilding` when the old one is gone.
    Rebuild {},
    /// The file with this path, in UTF-16, turned out to be gone. Its folder is read again, and `Looked` says when that
    /// is done.
    Look {
        id: u64,
        path: Vec<u16>,
    },
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum FromFiles {
    /// The answer to `Start`: the versions are the same, or the program ends.
    Ready {
        version: u32,
    },
    Status(Status),
    Found {
        id: u64,
        total: u64,
        hits: Vec<File>,
    },
    /// The last search would perhaps be answered in another way now. Told once for each answer.
    Changed {},
    /// The answer to the `Look` with this number, and `Changed` in one.
    Looked {
        id: u64,
    },
    Rebuilding {},
}

/// What the choices need to know of the computer (REQ-1406, REQ-1407): what `ft-files.exe look` says, and nothing else.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Computer {
    /// Bytes of memory built into it.
    pub memory: u64,
    /// How many files and folders its drives have at most; nothing when one of them does not say.
    pub names: Option<u64>,
    /// One of the drives that are searched is a hard disk.
    pub hard_disk: bool,
    /// `C:` and the other drives that are searched.
    pub searched: Vec<String>,
    /// Drives that are not.
    pub left_out: Vec<(String, Unsearched)>,
}

impl Computer {
    pub fn recommended(&self) -> Tier {
        crate::tier::recommended(self.memory, self.names, self.hard_disk)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Unsearched {
    Network,
    Removable,
    /// It is not NTFS.
    Format,
    /// It cannot be read now: it is locked, for example.
    Closed,
    /// It is in memory, for example, or of a kind Windows does not tell.
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    /// 正在建立索引
    Building,
    /// 正在补上变动
    CatchingUp,
    /// 最新
    Current,
    /// 停止: the folder for the index cannot be used.
    NoFolder,
}

/// REQ-1428: numbers, no names.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    /// The `choice` of the last `Settings`: the numbers are those of what was chosen with it.
    pub choice: u32,
    pub state: State,
    pub names: u64,
    /// Bytes this program has for itself.
    pub memory: u64,
    /// Bytes of the index on the drive.
    pub disk: u64,
    /// Folders this user may not read.
    pub denied: u64,
    /// `D:`: drives whose changes cannot be followed (REQ-1427).
    pub not_followed: Vec<String>,
    /// The drive with the index is full: names stay in memory that should be on it.
    pub full: bool,
}

/// One result.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct File {
    pub name: String,
    /// The path of the folder it is in, a drive being `C:`.
    pub folder: String,
    pub is_folder: bool,
    /// The characters of `name` to mark, by their places.
    pub marks: Vec<u32>,
    /// When it changed last, in seconds since 1601, where it has its place among the results by that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed: Option<u64>,
    /// The full path in UTF-16, when `folder` and `name` cannot show it as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exact: Option<Vec<u16>>,
}

pub fn send(to: &mut impl Write, message: &impl Serialize) -> io::Result<()> {
    to.write_all(&frame(message)?)?;
    to.flush()
}

/// Sends a message from `ft-files.exe`. Results that do not fit into one are left out, the last ones first; `total`
/// counts them all the same. So an error means that nobody is there to read it.
pub fn answer(to: &mut impl Write, mut message: FromFiles) -> io::Result<()> {
    let frame = loop {
        match (frame(&message), &mut message) {
            (Err(_), FromFiles::Found { hits, .. }) if !hits.is_empty() => hits.truncate(hits.len() / 2),
            (done, _) => break done?,
        }
    };
    to.write_all(&frame)?;
    to.flush()
}

/// A message as it is sent.
pub fn frame(message: &impl Serialize) -> io::Result<Vec<u8>> {
    let mut out = vec![0; 4];
    serde_json::to_writer(&mut out, message)?;
    let len = out.len() - 4;
    if len > MOST {
        return Err(io::ErrorKind::InvalidData.into());
    }
    out[..4].copy_from_slice(&(len as u32).to_le_bytes());
    Ok(out)
}

/// Waits for the next message. An error means that nothing more can be read, the other side being gone for example.
pub fn receive<T: DeserializeOwned>(from: &mut impl Read) -> io::Result<T> {
    let mut len = [0; 4];
    from.read_exact(&mut len)?;
    let len = u32::from_le_bytes(len) as usize;
    if len > MOST {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut body = Vec::new();
    from.take(len as u64).read_to_end(&mut body)?;
    if body.len() < len {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(serde_json::from_slice(&body)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_come_back_and_cut_ones_do_not() {
        let settings = Settings {
            range: Range::Usual,
            tier: Tier::Drive,
            added: vec![r"D:\工作".into()],
            excluded: vec![],
            secondary: None,
        };
        let all = [
            ToFiles::Start { version: VERSION, folder: r"C:\x".into(), settings },
            ToFiles::Search { id: 7, text: "报告 \"2026\"".into(), limit: 8 },
            ToFiles::Rebuild {},
            ToFiles::Look { id: 8, path: vec![0x43, 0xD800] },
        ];
        let mut sent = Vec::new();
        all.iter().for_each(|m| send(&mut sent, m).unwrap());
        let mut from = &sent[..];
        for m in &all {
            assert!(receive::<ToFiles>(&mut from).unwrap() == *m);
        }
        assert!(receive::<ToFiles>(&mut from).is_err());
        let one = frame(&all[1]).unwrap();
        assert!((0..one.len()).all(|n| receive::<ToFiles>(&mut &one[..n]).is_err()));
        let mut long = one;
        long[..4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(receive::<ToFiles>(&mut &long[..]).is_err());

        let file = File {
            name: "报告\u{FFFD}.txt".into(),
            folder: "C:".into(),
            is_folder: false,
            marks: vec![0, 1],
            changed: Some(13_443_000_000),
            exact: Some(vec![0x43, 0xD800]),
        };
        let found = FromFiles::Found { id: 7, total: 1, hits: vec![file] };
        assert!(receive::<FromFiles>(&mut &frame(&found).unwrap()[..]).unwrap() == found);
    }

    #[test]
    fn a_search_is_answered_however_long_the_paths_are() {
        let file = File {
            name: "\u{1}".repeat(255),
            folder: "\u{1}".repeat(32_000),
            is_folder: false,
            marks: vec![],
            changed: None,
            exact: Some(vec![0xD800; 32_300]),
        };
        let found = FromFiles::Found { id: 7, total: 9_000, hits: vec![file; 200] };
        assert!(frame(&found).is_err());
        let mut sent = Vec::new();
        answer(&mut sent, found).unwrap();
        let FromFiles::Found { id, total, hits } = receive(&mut &sent[..]).unwrap() else { panic!() };
        assert_eq!((id, total, hits.len()), (7, 9_000, 50));
    }
}
