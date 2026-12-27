//! 外观主题 (04's REQ-443 to REQ-448): the installed theme in use, read from `themes/<id>/theme.json` in the data folder when
//! the preferences name another one than before, and kept for every palette after it. `docs/12-themes/design.md`.

use std::io::{ErrorKind, Read};
use std::path::Path;

use ft_common::trf;
use ft_plugin_core::theme::{self as file, Refusal};
use ft_prefs_core::groups::Value;
use ft_prefs_core::prefs::Prefs;
use ft_prefs_core::skin::{Colours, Skin, SkinChoice, SkinId};

use super::{hold_or_show, log, with};

/// The folder of the installed themes, in the data folder.
pub(super) const DIR: &str = "themes";

/// The theme the windows wear.
#[derive(Default)]
pub(super) struct Worn {
    /// The choice it was read for, also when it could not be: it is not read again until another is made.
    choice: SkinChoice,
    /// `None` for the program's own look.
    skin: Option<Skin>,
}

impl Worn {
    pub(super) fn skin(&self) -> Option<&Skin> {
        self.skin.as_ref()
    }
}

/// Why a theme cannot be worn.
enum Why {
    /// Its folder or file is not there.
    Gone,
    /// It is of a later format.
    Newer,
    /// Its file is not a theme, or another one's.
    Broken(String),
    /// The system could not read the file now, which says nothing about the theme.
    Unread(std::io::Error),
}

impl Why {
    /// The theme will be no better the next time: the choice goes back to 默认, so that this is told once (REQ-448).
    fn lasts(&self) -> bool {
        !matches!(self, Why::Unread(_))
    }

    /// What the log says of it.
    fn detail(&self) -> String {
        match self {
            Why::Gone => "it is not there".into(),
            Why::Newer => "it is of a later format".into(),
            Why::Broken(why) => why.clone(),
            Why::Unread(e) => format!("not read now: {e}"),
        }
    }

    fn text(&self, id: &SkinId) -> String {
        let id = id.as_str();
        match self {
            Why::Gone => trf!("找不到外观主题「{}」，已改用默认外观。", "The appearance theme “{}” wasn't found, so the default one is used.", id),
            Why::Newer => trf!("外观主题「{}」需要更新的 FinalTools，已改用默认外观。", "The appearance theme “{}” needs a newer FinalTools, so the default one is used.", id),
            Why::Broken(_) => trf!("外观主题「{}」已损坏，已改用默认外观。", "The appearance theme “{}” is damaged, so the default one is used.", id),
            Why::Unread(_) => trf!("外观主题「{}」暂时无法读取，先使用默认外观。", "The appearance theme “{}” can't be read right now, so the default one is used for now.", id),
        }
    }
}

/// Reads the theme `id`, no further than a theme's file may be long.
fn read(data_dir: &Path, id: &SkinId) -> Result<Skin, Why> {
    let path = data_dir.join(DIR).join(id.as_str()).join(file::FILE);
    let failed = |e: std::io::Error| match e.kind() {
        ErrorKind::NotFound | ErrorKind::NotADirectory => Why::Gone,
        _ => Why::Unread(e),
    };
    let mut bytes = Vec::new();
    std::fs::File::open(path).map_err(failed)?.take(file::MAX_THEME as u64 + 1).read_to_end(&mut bytes).map_err(failed)?;
    if bytes.len() > file::MAX_THEME {
        return Err(Why::Broken(Refusal::TooLong.to_string()));
    }
    let text = std::str::from_utf8(&bytes).map_err(|e| Why::Broken(e.to_string()))?;
    let theme = file::decode(text).map_err(|e| match e {
        Refusal::Newer(_) => Why::Newer,
        e => Why::Broken(e.to_string()),
    })?;
    if theme.id != id.as_str() {
        return Err(Why::Broken(format!("the file is the theme {}", theme.id)));
    }
    Ok(Skin { light: theme.light.map(|s| colours(&s.colours)), dark: theme.dark.map(|s| colours(&s.colours)) })
}

fn colours(c: &file::Colours) -> Colours {
    let of = |c: Option<file::Colour>| c.map(|c| ft_actions_core::tools::Rgb(c.0, c.1, c.2));
    Colours { background: of(c.background), text: of(c.text), secondary: of(c.secondary), accent: of(c.accent), border: of(c.border), warning: of(c.warning) }
}

/// The theme `prefs` choose, for the windows to wear. One that cannot be: the program's own look, what to tell the person,
/// and `prefs` back at 默认 unless the theme may be read another time.
pub(super) fn wear(data_dir: &Path, prefs: &mut Prefs) -> (Worn, Option<String>) {
    let SkinChoice::Installed(id) = prefs.skin.clone() else { return (Worn::default(), None) };
    let why = match read(data_dir, &id) {
        Ok(skin) => {
            log(&format!("theme: {} is worn", id.as_str()));
            return (Worn { choice: prefs.skin.clone(), skin: Some(skin) }, None);
        }
        Err(why) => why,
    };
    log(&format!("theme: {} is not worn: {}", id.as_str(), why.detail()));
    if why.lasts() {
        prefs.skin = SkinChoice::Default;
    }
    (Worn { choice: prefs.skin.clone(), skin: None }, Some(why.text(&id)))
}

/// Follows a change of the preferences: the theme they name is read, once, and one that cannot be worn is told.
pub(super) fn follow() {
    let Some((mut prefs, seen, dir)) = with(|a| {
        let changed = a.worn.choice != a.prefs.skin;
        changed.then(|| (a.prefs.clone(), a.store.accepted(ft_prefs_core::groups::Group::Preferences), a.store.dir().to_path_buf()))
    })
    .flatten() else {
        return;
    };
    let chosen = prefs.skin.clone();
    let (worn, told) = wear(&dir, &mut prefs);
    with(|a| {
        a.worn = worn;
        if prefs.skin == chosen {
            return;
        }
        a.prefs.skin = prefs.skin.clone();
        // A file changed meanwhile wins, and is followed in its turn.
        if a.store.save_unless_accepted_since(Value::Preferences(prefs), seen).is_err() {
            log("theme: 默认 is not saved");
        }
    });
    if let Some(text) = told {
        hold_or_show(&text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_actions_core::tools::Rgb;
    use std::path::PathBuf;

    const SAKURA: &str = r##"{"format":1,"id":"sakura","name":"樱花","version":"1.0.0","author":"A",
        "light":{"colours":{"background":"#FFF7FA","accent":"#B3326B"}}}"##;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Folder {
            let dir = std::env::temp_dir().join(format!("ft-skins-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Folder(dir)
        }

        fn put(&self, id: &str, text: &[u8]) {
            let dir = self.0.join(DIR).join(id);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(file::FILE), text).unwrap();
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn choosing(id: &str) -> Prefs {
        Prefs { skin: SkinChoice::Installed(SkinId::new(id).unwrap()), ..Prefs::default() }
    }

    #[test]
    fn the_theme_chosen_is_worn() {
        let f = Folder::new("worn");
        f.put("sakura", SAKURA.as_bytes());
        let mut p = choosing("sakura");
        let (worn, told) = wear(&f.0, &mut p);
        assert_eq!((told, &p), (None, &choosing("sakura")));
        let light = worn.skin().and_then(|s| s.light).unwrap();
        assert_eq!((light.background, light.accent, light.text), (Some(Rgb(0xFF, 0xF7, 0xFA)), Some(Rgb(0xB3, 0x32, 0x6B)), None));
        assert!(worn.skin().unwrap().dark.is_none());
    }

    #[test]
    fn default_reads_nothing() {
        let (worn, told) = wear(Path::new("no such folder"), &mut Prefs::default());
        assert!(worn.skin().is_none() && told.is_none());
    }

    /// REQ-448, K-449: back to the default look with one line for the person, and nothing else of the preferences changed.
    #[test]
    fn one_that_cannot_be_worn_goes_back_to_the_default() {
        let f = Folder::new("broken");
        f.put("other", SAKURA.as_bytes());
        f.put("cut", &SAKURA.as_bytes()[..60]);
        f.put("bytes", &[0xFF, 0xFE, 0x00]);
        f.put("long", " ".repeat(file::MAX_THEME + 1).as_bytes());
        f.put("newer", br#"{"format":2}"#);
        for (id, says) in [("missing", "找不到"), ("other", "已损坏"), ("cut", "已损坏"), ("bytes", "已损坏"), ("long", "已损坏"), ("newer", "需要更新的 FinalTools")] {
            let mut p = Prefs { tray: false, ..choosing(id) };
            let (worn, told) = ft_common::lang::with(ft_common::lang::Lang::Zh, || wear(&f.0, &mut p));
            assert!(worn.skin().is_none(), "{id}");
            let told = told.unwrap_or_else(|| panic!("{id} is told"));
            assert!(told.contains(says) && told.contains(id), "{id}: {told}");
            assert_eq!(p, Prefs { tray: false, ..Prefs::default() }, "{id}");
            assert_eq!(worn.choice, p.skin, "{id}: it is not read again");
        }
    }

    /// A file that is only held at the moment does not cost the person their choice.
    #[test]
    fn one_that_cannot_be_read_now_stays_chosen() {
        let f = Folder::new("held");
        // A folder where the file belongs: opening it is refused, and it is there.
        std::fs::create_dir_all(f.0.join(DIR).join("sakura").join(file::FILE)).unwrap();
        let mut p = choosing("sakura");
        let (worn, told) = wear(&f.0, &mut p);
        assert!(worn.skin().is_none() && told.is_some());
        assert_eq!(p, choosing("sakura"));
        assert_eq!(worn.choice, p.skin, "it is told once");
    }
}
