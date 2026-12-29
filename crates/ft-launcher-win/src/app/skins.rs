//! 外观主题 (04's REQ-443 to REQ-448): the installed theme in use, read from `themes/<id>/theme.json` in the data folder when
//! the preferences name another one than before, and kept for every palette after it. `docs/12-themes/design.md`.

use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};

use ft_common::trf;
use ft_plugin_core::theme::{self as file, Refusal};
use ft_prefs_core::glass::{Surface, Veil};
use ft_prefs_core::groups::Value;
use ft_prefs_core::palette::{self, Palette, Shade, System};
use ft_prefs_core::prefs::Prefs;
use ft_prefs_core::skin::{Colours, Skin, SkinChoice, SkinId};

use super::{hold_or_show, log, with, App};

/// The folder of the installed themes, in the data folder.
pub(super) const DIR: &str = "themes";

/// The theme the windows wear.
#[derive(Default)]
pub(super) struct Worn {
    /// The choice it was read for, also when it could not be: it is not read again until another is made.
    choice: SkinChoice,
    /// `None` for the program's own look.
    skin: Option<Skin>,
    /// Its folder, and what each of its sides draws.
    dir: PathBuf,
    light: Option<file::Side>,
    dark: Option<file::Side>,
}

impl Worn {
    pub(super) fn skin(&self) -> Option<&Skin> {
        self.skin.as_ref()
    }

    /// The pictures for these preferences on this system, made for `palette`; `None` when it has none on this side or the
    /// palette lets none under its texts.
    pub(super) fn pictures(&self, prefs: &Prefs, system: System, palette: &Palette) -> Option<Pictures> {
        let veil = Surface::of(palette)?.veil?;
        let (side, _) = self.skin.as_ref()?.side(palette::shade(prefs.theme, system.dark))?;
        let side = match side {
            Shade::Light => self.light.as_ref(),
            Shade::Dark => self.dark.as_ref(),
        }?;
        let SkinChoice::Installed(id) = &self.choice else { return None };
        Some(Pictures { id: id.clone(), dir: self.dir.clone(), images: side.images.clone(), character: side.character.clone(), veil })
    }
}

/// The pictures of the theme in use, by their files.
#[derive(Clone, PartialEq)]
pub(super) struct Pictures {
    pub(super) id: SkinId,
    pub(super) dir: PathBuf,
    pub(super) images: file::Images,
    pub(super) character: Option<file::Character>,
    pub(super) veil: Veil,
}

/// Why a theme cannot be worn.
#[derive(Debug)]
pub(super) enum Why {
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
            Why::Gone => trf!("找不到外观主题「{}」，已改用默认外观。", "The theme “{}” couldn’t be found, so the default theme is in use.", id),
            Why::Newer => trf!("外观主题「{}」需要更新的 FinalTools，已改用默认外观。", "The theme “{}” requires a newer version of FinalTools, so the default theme is in use.", id),
            Why::Broken(_) => trf!("外观主题「{}」已损坏，已改用默认外观。", "The theme “{}” is damaged, so the default theme is in use.", id),
            Why::Unread(_) => trf!("外观主题「{}」暂时无法读取，先使用默认外观。", "The theme “{}” can’t be read right now, so the default theme is in use for now.", id),
        }
    }
}

/// Whether the system says there is no such file.
fn missing(e: &std::io::Error) -> bool {
    matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory)
}

/// The file of a theme's picture, no further than one may be long.
pub(super) fn picture(dir: &Path, name: &str) -> Result<Vec<u8>, Why> {
    let failed = |e: std::io::Error| if missing(&e) { Why::Broken(format!("{name} is not there")) } else { Why::Unread(e) };
    let mut bytes = Vec::new();
    std::fs::File::open(dir.join(name)).map_err(failed)?.take(file::MAX_PICTURE as u64 + 1).read_to_end(&mut bytes).map_err(failed)?;
    if bytes.len() > file::MAX_PICTURE {
        return Err(Why::Broken(format!("{name} is over {} bytes", file::MAX_PICTURE)));
    }
    Ok(bytes)
}

/// Every picture `side` names is a file of the size one may have. What is in it is seen when it is drawn.
fn look_at(dir: &Path, side: &file::Side) -> Result<(), Why> {
    let i = &side.images;
    let named = [&i.background, &i.input, &i.history, &i.centre].into_iter().flatten().chain(side.character.as_ref().map(|c| &c.image));
    for name in named {
        match std::fs::symlink_metadata(dir.join(name)) {
            Ok(m) if m.is_file() && m.len() <= file::MAX_PICTURE as u64 => {}
            Ok(_) => return Err(Why::Broken(format!("{name} is no file, or over {} bytes", file::MAX_PICTURE))),
            Err(e) if missing(&e) => return Err(Why::Broken(format!("{name} is not there"))),
            Err(e) => return Err(Why::Unread(e)),
        }
    }
    Ok(())
}

/// Reads the theme `id`, no further than a theme's file may be long.
fn read(data_dir: &Path, id: &SkinId) -> Result<Worn, Why> {
    let dir = data_dir.join(DIR).join(id.as_str());
    let path = dir.join(file::FILE);
    let failed = |e: std::io::Error| if missing(&e) { Why::Gone } else { Why::Unread(e) };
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
    for side in [&theme.light, &theme.dark].into_iter().flatten() {
        look_at(&dir, side)?;
    }
    let skin = Skin { light: theme.light.as_ref().map(colours), dark: theme.dark.as_ref().map(colours) };
    Ok(Worn { choice: SkinChoice::Installed(id.clone()), skin: Some(skin), dir, light: theme.light, dark: theme.dark })
}

fn colours(side: &file::Side) -> Colours {
    let c = &side.colours;
    let pictured = side.character.is_some() || side.images != file::Images::default();
    let of = |c: Option<file::Colour>| c.map(|c| ft_actions_core::tools::Rgb(c.0, c.1, c.2));
    Colours { background: of(c.background), text: of(c.text), secondary: of(c.secondary), accent: of(c.accent), border: of(c.border), warning: of(c.warning), pictured }
}

/// The theme `prefs` choose, for the windows to wear. One that cannot be: the program's own look, what to tell the person,
/// and `prefs` back at 默认 unless the theme may be read another time.
pub(super) fn wear(data_dir: &Path, prefs: &mut Prefs) -> (Worn, Option<String>) {
    let SkinChoice::Installed(id) = prefs.skin.clone() else { return (Worn::default(), None) };
    let why = match read(data_dir, &id) {
        Ok(worn) => {
            log(&format!("theme: {} is worn", id.as_str()));
            return (worn, None);
        }
        Err(why) => why,
    };
    let (worn, told) = refused(prefs, &id, &why);
    (worn, Some(told))
}

/// The program's own look in the place of the theme `id`, and what the person is told.
fn refused(prefs: &mut Prefs, id: &SkinId, why: &Why) -> (Worn, String) {
    log(&format!("theme: {} is not worn: {}", id.as_str(), why.detail()));
    if why.lasts() {
        prefs.skin = SkinChoice::Default;
    }
    (Worn { choice: prefs.skin.clone(), ..Worn::default() }, why.text(id))
}

/// Follows a change of the preferences: the theme they name is read, once, and one that cannot be worn is told.
pub(super) fn follow() {
    let Some((mut prefs, seen, dir)) = with(|a| (a.worn.choice != a.prefs.skin).then(|| (a.prefs.clone(), accepted(a), a.store.dir().to_path_buf()))).flatten() else { return };
    let chosen = prefs.skin.clone();
    let (worn, told) = wear(&dir, &mut prefs);
    put(worn, prefs, &chosen, seen);
    if let Some(text) = told {
        hold_or_show(&text);
    }
}

/// A picture of the theme in use cannot be drawn, which is seen only as it is made: the theme is worn no more. Whether it
/// was still in use.
pub(super) fn not_drawn(id: &SkinId, why: &Why) -> bool {
    let of = |a: &mut App| matches!(&a.prefs.skin, SkinChoice::Installed(now) if now == id && a.worn.choice == a.prefs.skin && a.worn.skin.is_some()).then(|| (a.prefs.clone(), accepted(a)));
    let Some((mut prefs, seen)) = with(of).flatten() else { return false };
    let chosen = prefs.skin.clone();
    let (worn, told) = refused(&mut prefs, id, why);
    put(worn, prefs, &chosen, seen);
    hold_or_show(&told);
    true
}

fn accepted(a: &App) -> u64 {
    a.store.accepted(ft_prefs_core::groups::Group::Preferences)
}

/// `worn` from now on; `prefs` saved when the choice is not the one there was.
fn put(worn: Worn, prefs: Prefs, chosen: &SkinChoice, seen: u64) {
    with(|a| {
        a.worn = worn;
        if prefs.skin == *chosen {
            return;
        }
        a.prefs.skin = prefs.skin.clone();
        // A file changed meanwhile wins, and is followed in its turn.
        if a.store.save_unless_accepted_since(Value::Preferences(prefs), seen).is_err() {
            log("theme: 默认 is not saved");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_actions_core::tools::Rgb;
    use ft_prefs_core::palette::SystemColours;
    use ft_prefs_core::prefs::ThemeMode;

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

    /// K-449: a picture that is not there, is a folder, or is over the size, on either side, is a damaged theme.
    #[test]
    fn a_theme_without_one_of_its_pictures_is_not_worn() {
        const PAINTED: &str = r##"{"format":1,"id":"p","name":"P","version":"1.0.0","author":"A","art":{"source":"A","license":"CC0-1.0"},
            "light":{"images":{"background":"day.jpg"}},"dark":{"character":{"image":"girl.png","side":"left","height":50}}}"##;
        let f = Folder::new("pictures");
        f.put("p", PAINTED.as_bytes());
        let dir = f.0.join(DIR).join("p");
        let worn = || {
            let mut p = choosing("p");
            let (worn, told) = wear(&f.0, &mut p);
            assert_eq!((worn.skin().is_some(), p.skin == SkinChoice::Default), (told.is_none(), told.is_some()));
            worn
        };
        assert!(worn().skin().is_none());
        std::fs::write(dir.join("day.jpg"), b"1").unwrap();
        assert!(worn().skin().is_none(), "the other side's is missing");
        std::fs::create_dir(dir.join("girl.png")).unwrap();
        assert!(worn().skin().is_none(), "a folder");
        std::fs::remove_dir(dir.join("girl.png")).unwrap();
        std::fs::write(dir.join("girl.png"), vec![0; file::MAX_PICTURE + 1]).unwrap();
        assert!(worn().skin().is_none(), "too large");
        std::fs::write(dir.join("girl.png"), vec![0; file::MAX_PICTURE]).unwrap();
        let worn = worn();
        assert!(worn.skin().is_some());

        // Each mode has its own side's, made for its palette; high contrast has none (REQ-446).
        let of = |theme: ThemeMode, high_contrast| {
            let system = System { dark: false, high_contrast, transparency: true };
            let prefs = Prefs { theme, ..choosing("p") };
            worn.pictures(&prefs, system, &crate::theme::worn(&prefs, system, worn.skin()))
        };
        let (light, dark) = (of(ThemeMode::Light, None).unwrap(), of(ThemeMode::Dark, None).unwrap());
        assert_eq!((light.images.background.as_deref(), light.character.is_some()), (Some("day.jpg"), false));
        assert_eq!((dark.images.background, dark.character.is_some()), (None, true));
        assert!(light.veil != dark.veil && light.dir == dir);
        let c = SystemColours { window: Rgb(0, 0, 0), window_text: Rgb(255, 255, 255), gray_text: Rgb(0, 255, 0), highlight: Rgb(0, 255, 255), highlight_text: Rgb(0, 0, 0) };
        assert!(of(ThemeMode::Light, Some(c)).is_none());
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
