//! The icons before the rows that name a command: an action's glyph, as the input window shows it, and an entry's
//! icon from the system (01's REQ-25). An entry's is loaded when its row is first drawn, at the size it is drawn at,
//! on a thread that lives as long as the window shows; everything loaded goes when the window hides.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender};

use ft_launcher_core::catalog::EntryKey;
use ft_prefs_core::commands::CommandId;
use ft_ui::centre::RowIcon;
use ft_ui::picture::Picture;

use crate::icons::{self, IconReady, IconRequest};

/// What the shell is asked for to get an entry's icon; `None` when there is no such entry.
pub type Source = fn(&EntryKey) -> Option<String>;

/// An icon asked for.
enum Icon {
    Waited,
    /// The system had none: the row keeps its tile.
    Missing,
    Here(Picture),
}

struct Loader {
    ask: Sender<IconRequest>,
    ready: Receiver<IconReady>,
    icons: HashMap<(EntryKey, u32), Icon>,
}

thread_local! {
    static SOURCE: Cell<Option<Source>> = const { Cell::new(None) };
    static LOADER: RefCell<Option<Loader>> = const { RefCell::new(None) };
}

pub fn install(source: Source) {
    SOURCE.with(|s| s.set(Some(source)));
}

/// The icon of what `key` names: a named action, or else an entry.
pub fn of(key: &EntryKey) -> RowIcon {
    match key.named() {
        Some(n) => RowIcon::Glyph(crate::app::named_glyph(n)),
        None => RowIcon::Picture(key.as_str().to_string()),
    }
}

pub fn of_command(id: &CommandId) -> RowIcon {
    match id {
        CommandId::Entry(key) => of(key),
        CommandId::Named(n) => RowIcon::Glyph(crate::app::named_glyph(*n)),
        CommandId::Content(c) => RowIcon::Glyph(crate::app::content_glyph(*c)),
    }
}

/// The icon of the entry with the key `name`, `px` pixels wide; asked for the first time it is wanted.
pub fn picture(name: &str, px: u32) -> Option<Picture> {
    LOADER.with(|l| {
        let mut l = l.borrow_mut();
        let id = (EntryKey::new(name), px);
        match l.as_ref().and_then(|l| l.icons.get(&id)) {
            Some(Icon::Here(p)) => return Some(p.clone()),
            Some(Icon::Waited | Icon::Missing) => return None,
            None => {}
        }
        // An entry that is gone has no icon to ask for; it is looked for again at the next draw.
        let source = SOURCE.with(|s| s.get())?(&id.0)?;
        if l.is_none() {
            let (ask, ready) = icons::spawn(super::window()?.0 as isize, super::WM_CENTRE_ICON);
            *l = Some(Loader { ask, ready, icons: HashMap::new() });
        }
        let l = l.as_mut()?;
        if l.ask.send(IconRequest { key: id.0.clone(), source, px }).is_ok() {
            l.icons.insert(id, Icon::Waited);
        }
        None
    })
}

/// Takes the icons that were loaded; whether there were any.
pub fn arrived() -> bool {
    LOADER.with(|l| {
        let mut l = l.borrow_mut();
        let Some(l) = l.as_mut() else { return false };
        let mut any = false;
        while let Ok(r) = l.ready.try_recv() {
            let picture = r.pixels.and_then(|p| Picture::from_premultiplied_bgra(r.px, r.px, &p));
            l.icons.insert((r.key, r.px), picture.map_or(Icon::Missing, Icon::Here));
            any = true;
        }
        any
    })
}

/// The entries changed: an icon the system did not have is asked for again when its row is next drawn.
pub fn retry() {
    LOADER.with(|l| {
        if let Some(l) = l.borrow_mut().as_mut() {
            l.icons.retain(|_, i| !matches!(i, Icon::Missing));
        }
    });
}

/// The window hides: the icons go, and with the channels the thread ends.
pub fn forget() {
    LOADER.with(|l| *l.borrow_mut() = None);
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_actions_core::registry::{ContentKind, Named};

    /// An action has its own glyph wherever it is listed; anything else is an entry, named by its key.
    #[test]
    fn a_command_s_icon_is_its_glyph_or_its_entry_s_picture() {
        let lock = RowIcon::Glyph(crate::app::named_glyph(Named::Lock));
        assert_eq!(of(&EntryKey::for_named(Named::Lock)), lock);
        assert_eq!(of_command(&CommandId::Named(Named::Lock)), lock);
        assert_eq!(of_command(&CommandId::Content(ContentKind::WebSearch)), RowIcon::Glyph('\u{E721}'));
        let entry = EntryKey::for_user_item(r"C:\work\a.txt");
        assert_eq!(of_command(&CommandId::Entry(entry.clone())), RowIcon::Picture(entry.as_str().to_string()));
        assert_eq!(of(&entry), RowIcon::Picture(entry.as_str().to_string()));
    }

    /// An icon that came is given at the size asked for; one the system does not have is asked for again only after the
    /// entries changed; nothing is left once the window hides.
    #[test]
    fn icons_are_asked_for_once_and_go_with_the_window() {
        let (ask, asked) = std::sync::mpsc::channel();
        let (send, ready) = std::sync::mpsc::channel();
        install(|key| (key.as_str() != "gone").then(|| format!("source of {}", key.as_str())));
        LOADER.with(|l| *l.borrow_mut() = Some(Loader { ask, ready, icons: HashMap::new() }));
        let requests = || asked.try_iter().map(|r: IconRequest| (r.source, r.px)).collect::<Vec<_>>();

        assert!([picture("a", 2), picture("a", 2), picture("a", 3), picture("b", 2), picture("gone", 2)].iter().all(Option::is_none));
        assert_eq!(requests(), [("source of a".to_string(), 2), ("source of a".to_string(), 3), ("source of b".to_string(), 2)]);
        assert!(!arrived());

        send.send(IconReady { key: EntryKey::new("a"), px: 2, pixels: Some(vec![255; 16]) }).unwrap();
        send.send(IconReady { key: EntryKey::new("b"), px: 2, pixels: None }).unwrap();
        assert!(arrived());
        assert_eq!(picture("a", 2).map(|p| p.size()), Some((2, 2)));
        assert!(picture("a", 3).is_none() && picture("b", 2).is_none());
        assert_eq!(requests(), []);

        retry();
        assert!(picture("a", 2).is_some() && picture("b", 2).is_none());
        assert_eq!(requests(), [("source of b".to_string(), 2)]);

        forget();
        assert!(!arrived());
        assert!(send.send(IconReady { key: EntryKey::new("a"), px: 3, pixels: None }).is_err());
    }
}
