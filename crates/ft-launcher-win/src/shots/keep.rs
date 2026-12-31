//! What is kept on the drive, in `<data>\shots`: the own records of files, and the encrypted texts.

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use ft_shots_core::record::{Own, Records};
use ft_shots_core::texts::Drawers;
use ft_win_common::files::write_replace_bytes;

use crate::sealed::{seal, unseal};
use crate::util::log;

/// The own records and their file.
pub struct Kept {
    file: PathBuf,
    pub records: Records,
    /// The file is there and could not be read yet, so it is not to be replaced before. [`Kept::save`] tries again.
    pub unread: bool,
    /// Something is not on the drive yet.
    pub unsaved: bool,
}

/// One that is locked for a moment, by a virus scanner for example.
fn read(file: &Path) -> io::Result<Option<Vec<u8>>> {
    let mut tries = 0;
    loop {
        match std::fs::read(file) {
            Ok(bytes) => return Ok(Some(bytes)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) if tries == 4 => return Err(e),
            Err(_) => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(20 << tries));
            }
        }
    }
}

impl Kept {
    pub fn open(folder: &Path) -> Kept {
        let mut kept = Kept { file: folder.join("records"), records: Records::default(), unread: true, unsaved: false };
        if kept.catch_up().is_err() {
            log("shots: the records cannot be read now");
        }
        kept
    }

    fn catch_up(&mut self) -> io::Result<()> {
        if !self.unread {
            return Ok(());
        }
        let bytes = read(&self.file)?.unwrap_or_default();
        let (mut records, damaged) = Records::decode(&bytes);
        self.unread = false;
        if damaged {
            // What cannot be read is dropped with the next write (SAFE-1507).
            log(&format!("shots: some of the records are damaged; {} are left", records.all().count()));
            self.unsaved = true;
        }
        self.records.all().cloned().for_each(|own| records.put(own));
        self.records = records;
        Ok(())
    }

    pub fn put(&mut self, own: Own) {
        self.records.put(own);
        self.unsaved = true;
    }

    /// Tried again by whoever sees that it is still unsaved.
    pub fn save(&mut self) -> io::Result<()> {
        self.catch_up()?;
        if self.unsaved {
            if let Some(folder) = self.file.parent() {
                std::fs::create_dir_all(folder)?;
            }
            write_replace_bytes(&self.file, &self.records.encode())?;
            self.unsaved = false;
        }
        Ok(())
    }
}

/// One file for each drawer.
pub struct Sealed(PathBuf);

/// What Windows needs to open them, beside the account.
const FOR: &str = "FinalTools 15-shots texts";
const END: &str = ".sealed";

impl Sealed {
    pub fn new(folder: &Path) -> Sealed {
        Sealed(folder.join("texts"))
    }

    fn file(&self, drawer: u32) -> PathBuf {
        self.0.join(format!("{drawer}{END}"))
    }
}

impl Drawers for Sealed {
    fn list(&self) -> Vec<u32> {
        let mut out = Vec::new();
        for e in std::fs::read_dir(&self.0).into_iter().flatten().flatten() {
            let name = e.file_name();
            let Some(name) = name.to_str() else { continue };
            if let Some(n) = name.strip_suffix(END).and_then(|n| n.parse().ok()) {
                out.push(n);
            } else if name.ends_with(".tmp") {
                // From a write that did not end: there are texts in it.
                let _ = std::fs::remove_file(e.path());
            }
        }
        out
    }

    fn read(&self, drawer: u32) -> Option<Vec<u8>> {
        unseal(&read(&self.file(drawer)).ok()??, FOR).ok()
    }

    fn write(&self, drawer: u32, plain: &[u8]) -> io::Result<()> {
        std::fs::create_dir_all(&self.0)?;
        write_replace_bytes(&self.file(drawer), &seal(plain, FOR)?)
    }

    fn remove(&self, drawer: u32) -> io::Result<()> {
        match std::fs::remove_file(self.file(drawer)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::disk::tests::Temp;
    use super::*;
    use ft_shots_core::record::OwnFile;
    use ft_shots_core::texts::{Outcome, Texts};
    use ft_shots_core::{Class, FileId, TextKey};
    use std::os::windows::fs::OpenOptionsExt;

    fn own(n: u128) -> Own {
        let file = OwnFile { id: FileId { volume: 1, file: n }, path: vec![67], size: 3, modified: None, digest: None, gone: None };
        Own { class: Class::Shot, at: 5, program: None, length_ms: None, file: Some(file) }
    }

    #[test]
    fn records_stay_when_their_file_is_locked_or_damaged() {
        let t = Temp::new("records");
        let mut k = Kept::open(&t.at("shots"));
        k.put(own(1));
        k.save().unwrap();
        assert!(!k.unsaved);
        let file = t.at("shots").join("records");
        // Nobody else can read it: what is there is not lost by a new one.
        let lock = std::fs::OpenOptions::new().read(true).write(true).share_mode(0).open(&file).unwrap();
        let mut k = Kept::open(&t.at("shots"));
        k.put(own(2));
        assert!(k.save().is_err() && k.unsaved);
        drop(lock);
        k.save().unwrap();
        assert_eq!(Kept::open(&t.at("shots")).records.all().count(), 2);
        let mut bytes = std::fs::read(&file).unwrap();
        let at = bytes.len() - 5;
        bytes[at] ^= 1;
        std::fs::write(&file, bytes).unwrap();
        let mut k = Kept::open(&t.at("shots"));
        assert_eq!((k.records.all().count(), k.unsaved), (1, true));
        k.save().unwrap();
        assert!(!Kept::open(&t.at("shots")).unsaved);
    }

    #[test]
    fn texts_are_encrypted_and_a_damaged_drawer_is_dropped() {
        let t = Temp::new("texts");
        let open = || Texts::open(Box::new(Sealed::new(&t.0)));
        let mut texts = open();
        texts.put(TextKey::Clip(1), "zh", Outcome::Text("a very special text".into())).unwrap();
        std::fs::write(t.at("texts").join(".x-0.tmp"), b"left").unwrap();
        assert!(open().is_read(&TextKey::Clip(1), "zh"));
        let files: Vec<_> = std::fs::read_dir(t.at("texts")).unwrap().map(|e| e.unwrap().path()).collect();
        assert_eq!(files.len(), 1, "what a write left behind is gone");
        let bytes = std::fs::read(&files[0]).unwrap();
        assert!(!bytes.windows(7).any(|w| w == b"special"));
        std::fs::write(&files[0], &bytes[..bytes.len() - 9]).unwrap();
        assert!(!open().is_read(&TextKey::Clip(1), "zh"));
        assert!(!files[0].exists());
    }
}
