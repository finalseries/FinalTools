//! What the sound panel of a recording keeps, from one run to the next: `recording-sound.json` in the data folder
//! (11's SC-REQ-1138 and 1139). A microphone belongs to this computer, so it is not in `screenshot.json`, which goes
//! into a backup.

use ft_shot_core::{record::Sounds, watch::Event};
use std::path::Path;

const FILE: &str = "recording-sound.json";

/// The defaults if there is nothing, or nothing that can be used. The next change replaces it.
fn read(dir: &Path) -> Sounds {
    let text = match std::fs::read(dir.join(FILE)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Sounds::default(),
        text => text.unwrap_or_default(),
    };
    serde_json::from_slice(&text).unwrap_or_else(|_| {
        super::super::log("shot.sound_unreadable");
        Sounds::default()
    })
}

fn write(dir: &Path, sounds: &Sounds) -> std::io::Result<()> {
    ft_win_common::files::write_replace(&dir.join(FILE), &serde_json::to_string(sounds)?)
}

/// Once, before anything is recorded.
pub(crate) fn install(dir: &Path) {
    super::submit(super::Command::Control(Event::Sounds(read(dir))));
}

/// Until FinalTools closes the recordings have it in any case.
pub(super) fn changed(sounds: &Sounds) {
    if super::super::with(|a| write(a.store.dir(), sounds)).is_some_and(|written| written.is_err()) {
        super::super::log("shot.sound_write_failed");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_shot_core::record::{Microphone, Source, Volume};
    use std::fs;

    #[test]
    fn what_was_chosen_is_there_after_a_restart() {
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("ft-shot-sound-{}-{stamp}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        assert_eq!(read(&dir), Sounds::default());
        let mut sounds = Sounds { microphone: Some(Microphone { id: "{0.0.1}.{a}".into(), name: "麦克风 (USB)".into() }), ..Sounds::default() };
        sounds.set_volume(Source::System, Volume::at(0.));
        sounds.set_volume(Source::Microphone, Volume::MOST);
        write(&dir, &sounds).unwrap();
        assert_eq!(read(&dir), sounds);
        for bad in ["", "{", r#"{"system_volume":201}"#, r#"{"microphone":7}"#] {
            fs::write(dir.join(FILE), bad).unwrap();
            assert_eq!(read(&dir), Sounds::default(), "{bad}");
        }
        fs::write(dir.join(FILE), r#"{"system_volume":50}"#).unwrap();
        assert_eq!(read(&dir).system_volume.percent(), 50);
        write(&dir, &sounds).unwrap();
        assert_eq!(read(&dir), sounds);
        fs::remove_dir_all(dir).unwrap();
    }
}
