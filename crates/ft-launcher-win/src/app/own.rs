//! 我的图片 (04's REQ-447): the pictures the person chose, kept as an 外观主题 of the program's own making in a folder of the
//! data folder. A chosen file is copied on a thread of its own, made as small as a theme's picture; the theme's file then
//! names the copy, and is replaced whole. A copy always has a new name: windows still at work on the one before never read
//! the other's pixels, and a stop half-way leaves the pictures there were.

use std::cell::RefCell;
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use ft_common::{tr, trf};
use ft_plugin_core::theme::{self as file, Corner};
use ft_prefs_core::skin::SkinChoice;
use ft_ui::own_picture::{self, NotCopied, Shape};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use super::settings::appearance::{Look, OwnNow, PictureAsk};
use super::settings::{AppearanceDone, AppearanceEdit};
use super::skins::{self, Why};
use super::{appearance_apply, appearance_current, handles, hold_or_show, log, refresh_palette, settings, with};

/// The folder in the data folder, and the id its theme has.
pub(super) const DIR: &str = "my-pictures";
pub(super) const ID: &str = "own";
/// A copy is made, or could not be.
pub(super) const WM_OWN: u32 = WM_APP + 39;

/// The longest file that is read; how many pixels it may have is [`own_picture::MOST_PIXELS`].
const MOST_BYTES: u64 = 64 * 1024 * 1024;
/// How high the character is, in parts of a hundred of the results' height.
const HEIGHT: u8 = 80;
/// What the copies' names begin with.
const NAMES: [&str; 2] = ["background-", "character-"];

/// Why a file did not become one of them, by its name.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Not {
    Opened(String),
    /// It is no picture that can be read.
    Read(String),
    TooLarge(String),
    /// The copy could not be written.
    Kept,
}

impl Not {
    fn text(&self) -> String {
        match self {
            Not::Opened(name) => trf!("无法打开「{name}」，外观不变。", "“{name}” couldn’t be opened, so nothing changed."),
            Not::Read(name) => trf!("无法读取「{name}」，外观不变。请选 PNG、JPEG、WebP、GIF 或 BMP 图片。", "“{name}” couldn’t be read, so nothing changed. Choose a PNG, JPEG, WebP, GIF, or BMP image."),
            Not::TooLarge(name) => trf!("「{name}」太大，外观不变。图片最大 64 MB、6400 万像素。", "“{name}” is too large, so nothing changed. An image can be up to 64 MB and 64 megapixels."),
            Not::Kept => tr!("图片没有保存，外观不变。请检查磁盘空间后再试。", "The image wasn’t saved, so nothing changed. Check your disk space and try again.").to_string(),
        }
    }
}

/// The pictures there are, by their files.
#[derive(Clone, Debug, PartialEq)]
struct Own {
    background: String,
    character: Option<(String, Corner)>,
}

impl Own {
    fn of(theme: &file::Theme) -> Option<Own> {
        let side = theme.light.as_ref()?;
        Some(Own { background: side.images.background.clone()?, character: side.character.as_ref().map(|c| (c.image.clone(), c.side)) })
    }

    /// As a theme's file: the same in both modes.
    fn theme(&self) -> String {
        let mut side = serde_json::json!({ "images": { "background": self.background } });
        if let Some((image, at)) = &self.character {
            let at = if *at == Corner::Left { "left" } else { "right" };
            side["character"] = serde_json::json!({ "image": image, "side": at, "height": HEIGHT });
        }
        let doc = serde_json::json!({
            "format": file::FORMAT, "id": ID, "name": "我的图片", "version": "1.0.0", "author": "FinalTools",
            "art": { "source": "local", "license": "local" }, "light": side, "dark": side
        });
        doc.to_string()
    }

    fn names(&self, name: &str) -> bool {
        self.background == name || self.character.as_ref().is_some_and(|(image, _)| image == name)
    }
}

/// Which of the two a file is copied for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Which {
    Background,
    Character,
}

#[derive(Default)]
struct State {
    /// The pictures there are, once they were looked for.
    own: Option<Option<Own>>,
    /// A copy is being made; the 外观主题 there was when it was asked for.
    copying: Option<SkinChoice>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// What the thread made of a file: the copy's name, or why there is none.
static MADE: Mutex<Vec<(Which, Result<String, Not>)>> = Mutex::new(Vec::new());

/// What the 外观 page shows of them.
pub(super) fn now(data_dir: &Path) -> OwnNow {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        if s.own.is_none() {
            s.own = match skins::theme_in(&data_dir.join(DIR), ID) {
                Ok(theme) => Some(Own::of(&theme)),
                Err(Why::Gone) => Some(None),
                // Held at the moment, or damaged: looked at again the next time, for it may be put right by hand.
                Err(_) => None,
            };
        }
        let own = s.own.as_ref().and_then(Option::as_ref);
        OwnNow { there: own.is_some(), character: own.and_then(|o| o.character.as_ref()).map(|(_, side)| *side), copying: s.copying.is_some() }
    })
}

/// They could not be worn: what there is, is looked for again.
pub(super) fn forget() {
    STATE.with(|s| s.borrow_mut().own = None);
}

/// What the person asks for on the 外观 page. While a copy is made nothing else is: the page's buttons are off, and this is
/// what holds when a press was quicker.
pub(super) fn ask(ask: PictureAsk) {
    let Some((dir, chosen)) = with(|a| (a.store.dir().join(DIR), a.prefs.skin.clone())) else { return };
    if STATE.with(|s| s.borrow().copying.is_some()) {
        return;
    }
    settings::picture_said("");
    let (which, path) = match ask {
        PictureAsk::Background(path) => (Which::Background, path),
        PictureAsk::Character(path) => (Which::Character, path),
        PictureAsk::NoCharacter => return edit(&dir, |own| own.character = None),
        PictureAsk::Corner(corner) => {
            return edit(&dir, |own| {
                if let Some((_, side)) = &mut own.character {
                    *side = corner;
                }
            })
        }
    };
    let hwnd = handles().hwnd.0 as isize;
    let work = move || {
        let made = copied(&path, which, &dir);
        MADE.lock().unwrap_or_else(PoisonError::into_inner).push((which, made));
        // SAFETY: a post by value to a window of this process.
        let _ = unsafe { PostMessageW(Some(HWND(hwnd as *mut _)), WM_OWN, WPARAM(0), LPARAM(0)) };
    };
    if let Err(e) = std::thread::Builder::new().name("own picture".into()).spawn(work) {
        log(&format!("theme: a thread for a picture could not start ({e})"));
        return tell(&Not::Kept.text());
    }
    STATE.with(|s| s.borrow_mut().copying = Some(chosen));
    refresh_page();
}

/// [`WM_OWN`]: the copy takes its place, and the windows wear it, unless another theme was chosen meanwhile.
pub(super) fn drain() {
    let made = std::mem::take(&mut *MADE.lock().unwrap_or_else(PoisonError::into_inner));
    for (which, made) in made {
        let chosen = STATE.with(|s| s.borrow_mut().copying.take());
        let name = match made {
            Ok(name) => name,
            Err(why) => {
                refresh_page();
                tell(&why.text());
                continue;
            }
        };
        let Some(dir) = with(|a| a.store.dir().join(DIR)) else { continue };
        let was = STATE.with(|s| s.borrow().own.clone()).flatten();
        let own = match (which, was) {
            (Which::Background, was) => Own { background: name, character: was.and_then(|w| w.character) },
            (Which::Character, Some(was)) => {
                let side = was.character.map_or(Corner::Right, |(_, side)| side);
                Own { character: Some((name, side)), background: was.background }
            }
            // The background went while its companion was copied.
            (Which::Character, None) => {
                refresh_page();
                continue;
            }
        };
        if keep(&dir, own) {
            wear(chosen.as_ref());
            tidy(&dir);
        } else {
            refresh_page();
        }
    }
}

/// A change of what is there already.
fn edit(dir: &Path, change: impl FnOnce(&mut Own)) {
    let Some(mut own) = STATE.with(|s| s.borrow().own.clone()).flatten() else { return };
    change(&mut own);
    if keep(dir, own) {
        wear(None);
        tidy(dir);
    }
}

/// Writes the theme's file; when it cannot be, what there was stays and the person is told.
fn keep(dir: &Path, own: Own) -> bool {
    match write(dir, &own) {
        Ok(()) => {
            STATE.with(|s| s.borrow_mut().own = Some(Some(own)));
            true
        }
        Err(e) => {
            log(&format!("theme: the person's pictures are not saved ({e})"));
            tell(&Not::Kept.text());
            false
        }
    }
}

fn write(dir: &Path, own: &Own) -> std::io::Result<()> {
    let (temp, to) = (dir.join("theme.json.new"), dir.join(file::FILE));
    std::fs::File::create(&temp).and_then(|mut f| f.write_all(own.theme().as_bytes()).and_then(|()| f.sync_all()))?;
    crate::backup_disk::move_over(&temp, &to)
}

/// The windows show them as they are now. `from` is the theme there was when a picture was asked for: still that one, 我的图片
/// takes its place.
fn wear(from: Option<&SkinChoice>) {
    let Some(now) = with(|a| {
        if a.prefs.skin == SkinChoice::Own {
            a.worn.changed();
        }
        a.prefs.skin.clone()
    }) else {
        return;
    };
    if now == SkinChoice::Own {
        return refresh_palette();
    }
    refresh_page();
    if from != Some(&now) {
        return;
    }
    let Some(shown) = appearance_current() else { return };
    match appearance_apply(AppearanceEdit::Look(Look::Own), shown.stored()) {
        AppearanceDone::Applied(_) => {}
        AppearanceDone::Stale(_) => tell(settings::general::text::FILE_CHANGED.s()),
        AppearanceDone::Refused { reason, .. } => tell(&reason),
    }
}

/// Lets go of the copies no longer named, those of an earlier run that stopped half-way among them.
fn tidy(dir: &Path) {
    let Some(own) = STATE.with(|s| s.borrow().own.clone()).flatten() else { return };
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if NAMES.iter().any(|n| name.starts_with(n)) && !own.names(name) {
            if let Err(e) = std::fs::remove_file(entry.path()) {
                log(&format!("theme: a picture no longer used stays ({e})"));
            }
        }
    }
}

fn refresh_page() {
    if let Some(now) = appearance_current() {
        settings::appearance_changed(&now);
    }
}

/// On the page while it shows, else as a notice.
fn tell(text: &str) {
    if !settings::picture_said(text) {
        hold_or_show(text);
    }
}

/// The copy of the picture at `path` in `dir`, under a name not used before.
fn copied(path: &Path, which: Which, dir: &Path) -> Result<String, Not> {
    let called = || path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned();
    let not_opened = |e: std::io::Error| {
        log(&format!("theme: a picture could not be opened ({e})"));
        Not::Opened(called())
    };
    let mut bytes = Vec::new();
    std::fs::File::open(path).map_err(not_opened)?.take(MOST_BYTES + 1).read_to_end(&mut bytes).map_err(not_opened)?;
    if bytes.len() as u64 > MOST_BYTES {
        return Err(Not::TooLarge(called()));
    }
    let shape = if which == Which::Background { Shape::Filled } else { Shape::Whole };
    let copy = own_picture::copy(&bytes, shape, file::PICTURE_SIZE, file::MAX_PICTURE).map_err(|e| match e {
        NotCopied::Unreadable => Not::Read(called()),
        NotCopied::TooLarge => Not::TooLarge(called()),
    })?;
    put_new(dir, NAMES[which as usize], &copy).map_err(|e| {
        log(&format!("theme: the copy of a picture could not be written ({e})"));
        Not::Kept
    })
}

fn put_new(dir: &Path, stem: &str, copy: &own_picture::Copied) -> std::io::Result<String> {
    std::fs::create_dir_all(dir)?;
    let mut stamp = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis());
    loop {
        let name = format!("{stem}{stamp}.{}", copy.kind);
        let path: PathBuf = dir.join(&name);
        match std::fs::File::create_new(&path) {
            Ok(mut f) => {
                let written = f.write_all(&copy.bytes).and_then(|()| f.sync_all());
                drop(f);
                if let Err(e) = written {
                    let _ = std::fs::remove_file(&path);
                    return Err(e);
                }
                return Ok(name);
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => stamp += 1,
            Err(e) => return Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_prefs_core::prefs::Prefs;

    /// Two by one pixels, black and white.
    const PNG: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 2, 0, 0, 0, 1, 8, 0, 0, 0, 0, 209, 73, 32, 86, 0, 0, 0, 11, 73, 68, 65, 84, 120, 156, 99, 96,
        248, 15, 0, 1, 2, 1, 0, 66, 190, 188, 104, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Folder {
            let dir = std::env::temp_dir().join(format!("ft-own-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Folder(dir)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// REQ-447, K-450: the copies are worn as a theme, in both modes, after the files they were made of are gone; the page is
    /// told what there is, and only the copies in use stay.
    #[test]
    fn the_copies_are_a_theme() {
        let f = Folder::new("theme");
        let (chosen, dir) = (f.0.join("照片.png"), f.0.join(DIR));
        std::fs::write(&chosen, PNG).unwrap();
        assert_eq!(now(&f.0), OwnNow::default());
        let copy = |which| copied(&chosen, which, &dir).unwrap();
        let (old, background, character) = (copy(Which::Background), copy(Which::Background), copy(Which::Character));
        std::fs::remove_file(&chosen).unwrap();
        assert!(old != background, "a name is used once");
        let own = Own { background: background.clone(), character: Some((character.clone(), Corner::Left)) };
        assert!(keep(&dir, own.clone()));
        tidy(&dir);
        assert!(!dir.join(&old).exists() && dir.join(&background).exists() && dir.join(&character).exists());
        assert_eq!(now(&f.0), OwnNow { there: true, character: Some(Corner::Left), copying: false });
        // As after a restart.
        forget();
        assert_eq!(now(&f.0), OwnNow { there: true, character: Some(Corner::Left), copying: false });
        assert_eq!(STATE.with(|s| s.borrow().own.clone()), Some(Some(own)));
        let mut prefs = Prefs { skin: SkinChoice::Own, ..Prefs::default() };
        let (worn, told) = skins::wear(&f.0, &mut prefs);
        assert_eq!((told, prefs.skin), (None, SkinChoice::Own));
        let skin = worn.skin().unwrap();
        assert!(skin.light.is_some_and(|s| s.pictured) && skin.light == skin.dark && worn.has_character());
    }

    #[test]
    fn a_file_that_does_not_become_one_leaves_nothing() {
        let f = Folder::new("refused");
        let (path, dir) = (f.0.join("a.png"), f.0.join(DIR));
        assert_eq!(copied(&path, Which::Background, &dir), Err(Not::Opened("a.png".into())));
        std::fs::write(&path, b"text").unwrap();
        assert_eq!(copied(&path, Which::Background, &dir), Err(Not::Read("a.png".into())));
        std::fs::File::create(&path).unwrap().set_len(MOST_BYTES + 1).unwrap();
        assert_eq!(copied(&path, Which::Background, &dir), Err(Not::TooLarge("a.png".into())));
        assert!(!dir.exists());
        // A file where the folder belongs.
        std::fs::write(&path, PNG).unwrap();
        std::fs::write(&dir, b"").unwrap();
        assert_eq!(copied(&path, Which::Background, &dir), Err(Not::Kept));
    }
}
