//! What is chosen beside a recording, from one run to the next: the sound panel in `recording-sound.json` in the data
//! folder (11's SC-REQ-1138 and 1139), and the format with the size and the rate of a GIF in `recording-format.json`
//! (SC-REQ-1145 and 1146). It belongs to this computer, so it is not in `screenshot.json`, which goes into a backup.

use ft_shot_core::{
    record::{Choices, Sounds},
    watch::Event,
};
use serde_json::{Map, Value};
use std::{cell::RefCell, collections::BTreeSet, io, path::Path, thread::LocalKey};

/// What one of the files has, as a struct with a default for each field.
pub(super) trait Kind: Clone + Default + PartialEq + 'static {
    const FILE: &'static str;
    /// It makes no sense, could not be read, or could not be written.
    const LOG: [&'static str; 3];
    fn kept() -> &'static LocalKey<RefCell<Kept<Self>>>;
    fn event(self) -> Event;
    fn parse(text: &[u8]) -> serde_json::Result<Self>;
    fn value(&self) -> serde_json::Result<Value>;
}

thread_local! {
    static SOUNDS: RefCell<Kept<Sounds>> = RefCell::default();
    static CHOICES: RefCell<Kept<Choices>> = RefCell::default();
}

impl Kind for Sounds {
    const FILE: &'static str = "recording-sound.json";
    const LOG: [&'static str; 3] = ["shot.sound_invalid", "shot.sound_unreadable", "shot.sound_write_failed"];
    fn kept() -> &'static LocalKey<RefCell<Kept<Self>>> {
        &SOUNDS
    }
    fn event(self) -> Event {
        Event::Sounds(self)
    }
    fn parse(text: &[u8]) -> serde_json::Result<Self> {
        serde_json::from_slice(text)
    }
    fn value(&self) -> serde_json::Result<Value> {
        serde_json::to_value(self)
    }
}

impl Kind for Choices {
    const FILE: &'static str = "recording-format.json";
    const LOG: [&'static str; 3] = ["shot.format_invalid", "shot.format_unreadable", "shot.format_write_failed"];
    fn kept() -> &'static LocalKey<RefCell<Kept<Self>>> {
        &CHOICES
    }
    fn event(self) -> Event {
        Event::Choices(self)
    }
    fn parse(text: &[u8]) -> serde_json::Result<Self> {
        serde_json::from_slice(text)
    }
    fn value(&self) -> serde_json::Result<Value> {
        serde_json::to_value(self)
    }
}

/// The defaults if there is nothing, or nothing that makes sense: the next change replaces that. An error if there is
/// something that cannot be read now, as while another program has it open.
fn read<T: Kind>(dir: &Path) -> io::Result<T> {
    let text = match std::fs::read(dir.join(T::FILE)) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(T::default()),
        text => text?,
    };
    Ok(T::parse(&text).unwrap_or_else(|_| {
        super::super::log(T::LOG[0]);
        T::default()
    }))
}

fn fields<T: Kind>(of: &T) -> io::Result<Map<String, Value>> {
    match of.value()? {
        Value::Object(fields) => Ok(fields),
        _ => Err(io::ErrorKind::InvalidData.into()),
    }
}

#[derive(Default)]
pub(super) struct Kept<T> {
    /// As it is in the file, or is to be.
    kept: T,
    /// What the helper has. It is something else if the file could not be read at first, until the next helper.
    told: T,
    /// The file has something that is not known yet, and must not be lost.
    unread: bool,
    /// The fields that the person changed and that are not in the file yet, for it could not be read or written.
    /// `told` has the last of each.
    new: BTreeSet<String>,
}

impl<T: Kind> Kept<T> {
    fn load(dir: &Path) -> Self {
        let read = read(dir);
        let unread = read.is_err();
        if unread {
            super::super::log(T::LOG[1]);
        }
        let kept: T = read.unwrap_or_default();
        Self { told: kept.clone(), kept, unread, new: BTreeSet::new() }
    }

    /// Only what the person changed gets into the file.
    fn change(&mut self, dir: &Path, to: &T) -> io::Result<()> {
        let (before, mut after) = (fields(&self.told)?, fields(to)?);
        self.new.extend(after.iter().filter(|(name, value)| before.get(*name) != Some(*value)).map(|(name, _)| name.clone()));
        self.told.clone_from(to);
        if self.unread {
            self.kept = read(dir)?;
            self.unread = false;
        }
        if self.new.is_empty() {
            return Ok(());
        }
        let mut all = fields(&self.kept)?;
        for name in &self.new {
            all.extend(after.remove_entry(name));
        }
        self.kept = T::parse(Value::Object(all).to_string().as_bytes())?;
        ft_win_common::files::write_replace(&dir.join(T::FILE), &self.kept.value()?.to_string())?;
        self.new.clear();
        Ok(())
    }
}

/// Once, before anything is recorded.
pub(crate) fn install(dir: &Path) {
    load::<Sounds>(dir);
    load::<Choices>(dir);
}

fn load<T: Kind>(dir: &Path) {
    let kept = Kept::<T>::load(dir);
    tell(&kept.kept);
    T::kept().set(kept);
}

/// For the next helper. One that runs has it from there already.
fn tell<T: Kind>(kept: &T) {
    super::submit(super::Command::Control(kept.clone().event()));
}

/// The helper has these now. Until FinalTools closes the recordings have them in any case.
pub(super) fn changed<T: Kind>(to: &T) {
    let written = super::super::with(|a| T::kept().with_borrow_mut(|kept| kept.change(a.store.dir(), to)));
    if written.is_some_and(|written| written.is_err()) {
        super::super::log(T::LOG[2]);
    }
    T::kept().with_borrow(|kept| {
        if !kept.unread && kept.kept != *to {
            tell(&kept.kept);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_shot_core::record::{Format, GifRate, GifSize, Microphone, Volume};
    use std::{fs, os::windows::fs::OpenOptionsExt, path::PathBuf};

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
            let dir = std::env::temp_dir().join(format!("ft-shot-beside-{name}-{}-{stamp}", std::process::id()));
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
        assert_eq!(Kept::<Sounds>::load(dir).kept, Sounds::default());
        Kept::<Sounds>::load(dir).change(dir, &chosen()).unwrap();
        assert_eq!(Kept::<Sounds>::load(dir).kept, chosen());
        for bad in ["", "{", r#"{"system_volume":201}"#, r#"{"microphone":7}"#] {
            fs::write(dir.join(Sounds::FILE), bad).unwrap();
            let mut kept = Kept::<Sounds>::load(dir);
            assert!(kept.kept == Sounds::default() && !kept.unread, "{bad}");
            kept.change(dir, &chosen()).unwrap();
            assert_eq!(Kept::<Sounds>::load(dir).kept, chosen());
        }
        fs::write(dir.join(Sounds::FILE), r#"{"system_volume":50}"#).unwrap();
        assert_eq!(Kept::<Sounds>::load(dir).kept.system_volume.percent(), 50);
        // Back to the default of Windows, and to the plain volumes.
        let mut kept = Kept::<Sounds>::load(dir);
        kept.change(dir, &chosen()).unwrap();
        kept.change(dir, &Sounds::default()).unwrap();
        assert_eq!(Kept::<Sounds>::load(dir).kept, Sounds::default());
    }

    #[test]
    fn what_was_chosen_for_a_gif_has_a_file_of_its_own() {
        let folder = Folder::new("gif");
        let dir = &folder.0;
        assert_eq!(Kept::<Choices>::load(dir).kept, Choices::default());
        let gif = Choices { format: Format::Gif, size: GifSize::Half, rate: GifRate::Ten };
        Kept::load(dir).change(dir, &gif).unwrap();
        assert_eq!(Kept::<Choices>::load(dir).kept, gif);
        assert_eq!(Kept::<Sounds>::load(dir).kept, Sounds::default());
        fs::write(dir.join(Choices::FILE), r#"{"size":"huge"}"#).unwrap();
        assert_eq!(Kept::<Choices>::load(dir).kept, Choices::default());
    }

    #[test]
    fn a_file_another_program_has_open_loses_nothing() {
        let folder = Folder::new("held");
        let dir = &folder.0;
        Kept::<Sounds>::load(dir).change(dir, &chosen()).unwrap();
        let held = fs::OpenOptions::new().read(true).share_mode(0).open(dir.join(Sounds::FILE)).unwrap();
        let mut kept = Kept::<Sounds>::load(dir);
        assert!(kept.unread);
        // The recordings have the defaults. The person changes one volume, and then again.
        let half = Sounds { system_volume: Volume::at(0.25), ..Sounds::default() };
        assert!(kept.change(dir, &half).is_err());
        drop(held);
        assert_eq!(Kept::<Sounds>::load(dir).kept, chosen());
        // Also if that is what the recordings had at first.
        let more = Sounds::default();
        kept.change(dir, &more).unwrap();
        let want = Sounds { system_volume: Volume::PLAIN, ..chosen() };
        assert_eq!(Kept::<Sounds>::load(dir).kept, want);
        // The next helper gets all of it, says so, and then the person changes the other volume.
        kept.change(dir, &want).unwrap();
        assert_eq!(Kept::<Sounds>::load(dir).kept, want);
        let last = Sounds { microphone_volume: Volume::PLAIN, ..want };
        kept.change(dir, &last).unwrap();
        assert_eq!(Kept::<Sounds>::load(dir).kept, last);
    }
}
