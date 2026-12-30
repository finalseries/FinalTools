//! The icons before the rows that name a command: an action's glyph, as the input window shows it, and an entry's
//! icon from the system (01's REQ-25). An entry's is loaded when its row is first drawn, at the size it is drawn at,
//! on a thread that lives as long as the window shows; everything loaded goes when the window hides.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::sync::mpsc::{Receiver, Sender};

use ft_launcher_core::catalog::EntryKey;
use ft_prefs_core::commands::CommandId;
use ft_ui::centre::RowIcon;
use ft_ui::picture::Picture;

use crate::icons::{self, IconOf, IconReady, IconRequest};

/// What the shell is asked for to get an entry's icon; `None` when there is no such entry.
pub type Source = fn(&EntryKey) -> Option<String>;

/// How far an icon asked for is.
enum State {
    Waited,
    /// The system had none: the row keeps its tile.
    Missing,
    Here(Picture),
}

struct Icon {
    /// What the shell was asked for, and the number of that request.
    source: String,
    number: u64,
    state: State,
}

struct Loader {
    ask: Sender<IconRequest>,
    ready: Receiver<IconReady>,
    icons: HashMap<(EntryKey, u32), Icon>,
    /// The numbers of the requests not answered yet: the thread answers each, in the order they were made.
    unanswered: VecDeque<u64>,
    last: u64,
}

impl Loader {
    fn new(ask: Sender<IconRequest>, ready: Receiver<IconReady>) -> Loader {
        Loader { ask, ready, icons: HashMap::new(), unanswered: VecDeque::new(), last: 0 }
    }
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
        match l.as_ref().and_then(|l| l.icons.get(&id)).map(|i| &i.state) {
            Some(State::Here(p)) => return Some(p.clone()),
            Some(State::Waited | State::Missing) => return None,
            None => {}
        }
        // An entry that is gone has no icon to ask for; it is looked for again at the next draw.
        let source = SOURCE.with(|s| s.get())?(&id.0)?;
        if l.is_none() {
            let (ask, ready) = icons::spawn(super::window()?.0 as isize, super::WM_CENTRE_ICON);
            *l = Some(Loader::new(ask, ready));
        }
        let l = l.as_mut()?;
        if l.ask.send(IconRequest { of: IconOf::Entry(id.0.clone()), source: source.clone(), px }).is_ok() {
            l.last += 1;
            l.unanswered.push_back(l.last);
            l.icons.insert(id, Icon { source, number: l.last, state: State::Waited });
        }
        None
    })
}

/// Takes the icons that were loaded; whether there were any. The answer to a request that [`changed`] let go is not taken.
pub fn arrived() -> bool {
    LOADER.with(|l| {
        let mut l = l.borrow_mut();
        let Some(l) = l.as_mut() else { return false };
        let mut any = false;
        while let Ok(r) = l.ready.try_recv() {
            let number = l.unanswered.pop_front();
            let IconOf::Entry(key) = r.of else { continue };
            let Some(icon) = l.icons.get_mut(&(key, r.px)).filter(|i| Some(i.number) == number) else { continue };
            icon.state = r.pixels.and_then(|(side, p)| Picture::from_premultiplied_bgra(side, side, &p)).map_or(State::Missing, State::Here);
            any = true;
        }
        any
    })
}

/// The entries changed: the icon of an entry that is gone or has another source now is let go, and so is one the system
/// did not have; each is asked for again when its row is next drawn.
pub fn changed() {
    let Some(source) = SOURCE.with(|s| s.get()) else { return };
    LOADER.with(|l| {
        if let Some(l) = l.borrow_mut().as_mut() {
            l.icons.retain(|(key, _), i| !matches!(i.state, State::Missing) && source(key).as_ref() == Some(&i.source));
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
        LOADER.with(|l| *l.borrow_mut() = Some(Loader::new(ask, ready)));
        let requests = || asked.try_iter().map(|r: IconRequest| (r.source, r.px)).collect::<Vec<_>>();

        assert!([picture("a", 2), picture("a", 2), picture("a", 3), picture("b", 2), picture("gone", 2)].iter().all(Option::is_none));
        assert_eq!(requests(), [("source of a".to_string(), 2), ("source of a".to_string(), 3), ("source of b".to_string(), 2)]);
        assert!(!arrived());

        send.send(IconReady { of: IconOf::Entry(EntryKey::new("a")), px: 2, pixels: Some((2, vec![255; 16])) }).unwrap();
        send.send(IconReady { of: IconOf::Entry(EntryKey::new("a")), px: 3, pixels: Some((3, vec![255; 36])) }).unwrap();
        send.send(IconReady { of: IconOf::Entry(EntryKey::new("b")), px: 2, pixels: None }).unwrap();
        assert!(arrived());
        assert_eq!(picture("a", 2).map(|p| p.size()), Some((2, 2)));
        assert!(picture("a", 3).is_some() && picture("b", 2).is_none());
        assert_eq!(requests(), []);

        changed();
        assert!(picture("a", 2).is_some() && picture("b", 2).is_none());
        assert_eq!(requests(), [("source of b".to_string(), 2)]);

        forget();
        assert!(!arrived());
        assert!(send.send(IconReady { of: IconOf::Entry(EntryKey::new("a")), px: 3, pixels: None }).is_err());
    }

    /// An entry that goes, or whose file is another one now, does not keep the icon it had, whether that was here or
    /// still on its way.
    #[test]
    fn an_icon_goes_with_its_entry_and_with_its_source() {
        thread_local! {
            static NOW: Cell<Option<&'static str>> = const { Cell::new(Some("old")) };
        }
        let (ask, asked) = std::sync::mpsc::channel();
        let (send, ready) = std::sync::mpsc::channel();
        install(|_| NOW.with(|n| n.get()).map(str::to_string));
        LOADER.with(|l| *l.borrow_mut() = Some(Loader::new(ask, ready)));
        let answer = |side: u8| send.send(IconReady { of: IconOf::Entry(EntryKey::new("a")), px: 1, pixels: Some((1, vec![side, side, side, 255])) }).unwrap();
        let requests = || asked.try_iter().map(|r: IconRequest| r.source).collect::<Vec<_>>();

        assert!(picture("a", 1).is_none());
        // Its file is another one before the first answer came: that answer is not the new file's icon.
        NOW.with(|n| n.set(Some("new")));
        changed();
        assert!(picture("a", 1).is_none());
        assert_eq!(requests(), ["old", "new"]);
        answer(1);
        assert!(!arrived() && picture("a", 1).is_none());
        answer(2);
        assert!(arrived() && picture("a", 1).is_some());
        changed();
        assert!(picture("a", 1).is_some(), "nothing is another");

        // The entry goes: no icon, and none is asked for until it is back.
        NOW.with(|n| n.set(None));
        changed();
        assert!(picture("a", 1).is_none());
        assert_eq!(requests(), Vec::<String>::new());
        NOW.with(|n| n.set(Some("new")));
        changed();
        assert!(picture("a", 1).is_none());
        assert_eq!(requests(), ["new"]);
    }
}
