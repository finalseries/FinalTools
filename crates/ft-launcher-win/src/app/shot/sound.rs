//! What the sound panel of a recording keeps, from one run to the next: `recording-sound.json` in the data folder
//! (11's SC-REQ-1138 and 1139). A microphone belongs to this computer, so it is not in `screenshot.json`, which goes
//! into a backup.

use ft_shot_core::{
    record::{Sounds, Source},
    watch::Event,
};
use std::{cell::RefCell, io, path::Path};

const FILE: &str = "recording-sound.json";

thread_local! {
    static KEPT: RefCell<Kept> = RefCell::default();
}

/// The defaults if there is nothing, or nothing that makes sense: the next change replaces that. An error if there is
/// something that cannot be read now, as while another program has it open.
fn read(dir: &Path) -> io::Result<Sounds> {
    let text = match std::fs::read(dir.join(FILE)) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Sounds::default()),
        text => text?,
    };
    Ok(serde_json::from_slice(&text).unwrap_or_else(|_| {
        super::super::log("shot.sound_invalid");
        Sounds::default()
    }))
}

#[derive(Default)]
struct Kept {
    /// As it is in the file, or is to be.
    sounds: Sounds,
    /// What the helper has. It is something else if the file could not be read at first, until the next helper.
    told: Sounds,
    /// The file has something that is not known yet, and must not be lost.
    unread: bool,
    /// What the person changed that is not in the file yet, for it could not be read or written: the microphone, and
    /// the volumes of [`SOURCES`]. `told` has the last of each.
    new: [bool; 3],
}

const SOURCES: [Source; 2] = [Source::System, Source::Microphone];

impl Kept {
    fn load(dir: &Path) -> Self {
        let read = read(dir);
        let unread = read.is_err();
        if unread {
            super::super::log("shot.sound_unreadable");
        }
        let sounds = read.unwrap_or_default();
        Self { told: sounds.clone(), sounds, unread, new: [false; 3] }
    }

    /// Only what the person changed gets into the file.
    fn change(&mut self, dir: &Path, to: &Sounds) -> io::Result<()> {
        let [microphone, volumes @ ..] = &mut self.new;
        *microphone |= to.microphone != self.told.microphone;
        for (new, source) in volumes.iter_mut().zip(SOURCES) {
            *new |= to.volume(source) != self.told.volume(source);
        }
        self.told.clone_from(to);
        if self.unread {
            self.sounds = read(dir)?;
            self.unread = false;
        }
        let [microphone, volumes @ ..] = self.new;
        if microphone {
            self.sounds.microphone.clone_from(&to.microphone);
        }
        for (_, source) in volumes.into_iter().zip(SOURCES).filter(|(new, _)| *new) {
            self.sounds.set_volume(source, to.volume(source));
        }
        if self.new == [false; 3] {
            return Ok(());
        }
        ft_win_common::files::write_replace(&dir.join(FILE), &serde_json::to_string(&self.sounds)?)?;
        self.new = [false; 3];
        Ok(())
    }
}

/// Once, before anything is recorded.
pub(crate) fn install(dir: &Path) {
    let kept = Kept::load(dir);
    tell(&kept.sounds);
    KEPT.set(kept);
}

/// For the next helper. One that runs has it from there already.
fn tell(sounds: &Sounds) {
    super::submit(super::Command::Control(Event::Sounds(sounds.clone())));
}

/// The helper has these now. Until FinalTools closes the recordings have them in any case.
pub(super) fn changed(sounds: &Sounds) {
    let written = super::super::with(|a| KEPT.with_borrow_mut(|kept| kept.change(a.store.dir(), sounds)));
    if written.is_some_and(|written| written.is_err()) {
        super::super::log("shot.sound_write_failed");
    }
    KEPT.with_borrow(|kept| {
        if !kept.unread && kept.sounds != *sounds {
            tell(&kept.sounds);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_shot_core::record::{Microphone, Volume};
    use std::{fs, os::windows::fs::OpenOptionsExt, path::PathBuf};

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
            let dir = std::env::temp_dir().join(format!("ft-shot-sound-{name}-{}-{stamp}", std::process::id()));
            fs::create_dir(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn chosen() -> Sounds {
        let microphone = Microphone { id: "{0.0.1}.{a}".into(), name: "麦克风 (USB)".into() };
        Sounds { microphone: Some(microphone), system_volume: Volume::at(0.), microphone_volume: Volume::MOST }
    }

    #[test]
    fn what_was_chosen_is_there_after_a_restart() {
        let folder = Folder::new("restart");
        let dir = &folder.0;
        assert_eq!(Kept::load(dir).sounds, Sounds::default());
        Kept::load(dir).change(dir, &chosen()).unwrap();
        assert_eq!(Kept::load(dir).sounds, chosen());
        for bad in ["", "{", r#"{"system_volume":201}"#, r#"{"microphone":7}"#] {
            fs::write(dir.join(FILE), bad).unwrap();
            let mut kept = Kept::load(dir);
            assert!(kept.sounds == Sounds::default() && !kept.unread, "{bad}");
            kept.change(dir, &chosen()).unwrap();
            assert_eq!(Kept::load(dir).sounds, chosen());
        }
        fs::write(dir.join(FILE), r#"{"system_volume":50}"#).unwrap();
        assert_eq!(Kept::load(dir).sounds.system_volume.percent(), 50);
        // Back to the default of Windows, and to the plain volumes.
        let mut kept = Kept::load(dir);
        kept.change(dir, &chosen()).unwrap();
        kept.change(dir, &Sounds::default()).unwrap();
        assert_eq!(Kept::load(dir).sounds, Sounds::default());
    }

    #[test]
    fn a_file_another_program_has_open_loses_nothing() {
        let folder = Folder::new("held");
        let dir = &folder.0;
        Kept::load(dir).change(dir, &chosen()).unwrap();
        let held = fs::OpenOptions::new().read(true).share_mode(0).open(dir.join(FILE)).unwrap();
        let mut kept = Kept::load(dir);
        assert!(kept.unread);
        // The recordings have the defaults. The person changes one volume, and then again.
        let half = Sounds { system_volume: Volume::at(0.25), ..Sounds::default() };
        assert!(kept.change(dir, &half).is_err());
        drop(held);
        assert_eq!(Kept::load(dir).sounds, chosen());
        // Also if that is what the recordings had at first.
        let more = Sounds::default();
        kept.change(dir, &more).unwrap();
        let want = Sounds { system_volume: Volume::PLAIN, ..chosen() };
        assert_eq!(Kept::load(dir).sounds, want);
        // The next helper gets all of it, says so, and then the person changes the other volume.
        kept.change(dir, &want).unwrap();
        assert_eq!(Kept::load(dir).sounds, want);
        let last = Sounds { microphone_volume: Volume::PLAIN, ..want };
        kept.change(dir, &last).unwrap();
        assert_eq!(Kept::load(dir).sounds, last);
    }
}
