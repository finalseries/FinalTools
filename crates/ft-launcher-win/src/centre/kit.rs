//! What the pages share: how a page says what it shows (the window's [`Item`]s), and a text field's text as the
//! page holds it.

pub use ft_ui::centre::{Button, Event, Group, Id, Item, Offer, Opt, Row, Set, Setting, Sketch, Stage, Tone, View};

/// A text field of a page. The window puts `shown` in the field when the field is made and each time `epoch` moves;
/// what the person types in between is theirs and comes here as `typed`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FieldText {
    shown: String,
    epoch: u32,
    typed: Option<String>,
}

impl FieldText {
    pub const fn new() -> FieldText {
        FieldText { shown: String::new(), epoch: 0, typed: None }
    }

    /// The field shows `value`; typed text goes.
    pub fn show(&mut self, value: &str) {
        self.typed = None;
        self.shown = value.to_string();
        self.epoch = self.epoch.wrapping_add(1);
    }

    /// The field shows `value` unless the person typed in it.
    pub fn show_unless_typed(&mut self, value: &str) {
        if self.typed.is_none() && self.shown != value {
            self.show(value);
        }
    }

    /// The person changed the text.
    pub fn typed(&mut self, text: String) {
        self.typed = Some(text);
    }

    pub fn is_typed(&self) -> bool {
        self.typed.is_some()
    }

    /// Whether it holds something else than it was last shown with.
    pub fn is_changed(&self) -> bool {
        self.typed.as_ref().is_some_and(|t| *t != self.shown)
    }

    /// The typed text, taken: the field then counts as holding what it shows, which is that text until the next
    /// [`FieldText::show`].
    pub fn take_typed(&mut self) -> Option<String> {
        let text = self.typed.take()?;
        self.shown.clone_from(&text);
        Some(text)
    }

    /// What the field holds: the typed text, else what it shows.
    pub fn text(&self) -> &str {
        self.typed.as_deref().unwrap_or(&self.shown)
    }

    pub fn item(&self, id: Id, label: &str) -> Item {
        Item::Field { id, label: label.to_string(), value: self.shown.clone(), epoch: self.epoch, placeholder: String::new(), hint: String::new(), wide: false, limit: None }
    }

    /// A field `units` UTF-16 units long: the window refuses an insertion past that whole and says so ([`Event::Cut`]).
    pub fn limited(&self, id: Id, label: &str, units: u32) -> Item {
        Item::Field { id, label: label.to_string(), value: self.shown.clone(), epoch: self.epoch, placeholder: String::new(), hint: String::new(), wide: false, limit: Some(units) }
    }

    pub fn wide(&self, id: Id, label: &str, placeholder: &str) -> Item {
        Item::Field { id, label: label.to_string(), value: self.shown.clone(), epoch: self.epoch, placeholder: placeholder.to_string(), hint: String::new(), wide: true, limit: None }
    }

    /// A short one that says `placeholder` while it is empty, `units` UTF-16 units long at the most.
    pub fn hinting(&self, id: Id, placeholder: &str, units: u32) -> Item {
        Item::Field { id, label: String::new(), value: self.shown.clone(), epoch: self.epoch, placeholder: placeholder.to_string(), hint: String::new(), wide: false, limit: Some(units) }
    }

    pub fn hinted(&self, id: Id, label: &str, hint: &str) -> Item {
        Item::Field { id, label: label.to_string(), value: self.shown.clone(), epoch: self.epoch, placeholder: String::new(), hint: hint.to_string(), wide: false, limit: None }
    }
}

pub fn heading(text: &str) -> Item {
    Item::Heading(text.to_string())
}

pub fn text(text: &str) -> Item {
    Item::Text { text: text.to_string(), tone: Tone::Text }
}

/// A note: a readout, a hint.
pub fn note(text: &str) -> Item {
    Item::Text { text: text.to_string(), tone: Tone::Secondary }
}

/// Why something was not done; takes no room while empty.
pub fn warn(text: &str) -> Item {
    Item::Text { text: text.to_string(), tone: Tone::Warning }
}

pub fn switch(id: Id, label: &str, on: bool) -> Item {
    switch_if(id, label, on, true)
}

pub fn switch_if(id: Id, label: &str, on: bool, enabled: bool) -> Item {
    Item::Switch { id, label: label.to_string(), on, enabled }
}

pub fn choice(id: Id, label: &str, options: &[&str], selected: Option<usize>) -> Item {
    choice_if(id, label, options, selected, true)
}

pub fn choice_if(id: Id, label: &str, options: &[&str], selected: Option<usize>, enabled: bool) -> Item {
    Item::Choice { id, label: label.to_string(), options: options.iter().map(|o| Opt::plain(*o)).collect(), selected, enabled }
}

pub fn button(id: Id, label: &str) -> Button {
    Button::new(id, label)
}

pub fn button_if(id: Id, label: &str, enabled: bool) -> Button {
    Button { enabled, ..Button::new(id, label) }
}

/// The button a page, or an open row, is there for.
pub fn strong_if(id: Id, label: &str, enabled: bool) -> Button {
    Button { strong: true, ..button_if(id, label, enabled) }
}

pub fn buttons(all: impl IntoIterator<Item = Button>) -> Item {
    Item::Buttons(all.into_iter().collect())
}

pub fn list(id: Id, rows: Vec<Row>, selected: Option<usize>, visible: u8, empty: &str) -> Item {
    Item::List { id, rows, selected, visible, two_lines: false, empty: empty.to_string(), sortable: false }
}

/// A list whose rows the person may drag to another place ([`Event::Dragged`]).
pub fn sortable_list(id: Id, rows: Vec<Row>, selected: Option<usize>, visible: u8, empty: &str) -> Item {
    Item::List { id, rows, selected, visible, two_lines: false, empty: empty.to_string(), sortable: true }
}

/// The most options that lie side by side in a row; more are a menu.
const SIDE_BY_SIDE: usize = 4;
/// The most those may take together, as [`about_wide`] counts them, so that they stay on the row's own line.
const SHORT: usize = 34;

/// About how wide a text is, in halves of a Chinese character.
fn about_wide(text: &str) -> usize {
    text.chars().map(|c| if c.is_ascii() { 1 } else { 2 }).sum()
}

/// Rows on one card, under `title`, which may be empty.
pub fn group(title: &str, rows: impl IntoIterator<Item = Setting>) -> Group {
    Group { title: title.to_string(), rows: rows.into_iter().collect(), ..Group::default() }
}

/// One setting: what it is called, and how it is set.
pub fn row(id: Id, title: &str, set: Set) -> Setting {
    Setting { id, title: title.to_string(), set, ..Setting::default() }
}

/// What makes a [`Setting`] say more.
pub trait Says: Sized {
    /// What it does, under its title.
    fn detail(self, text: &str) -> Self;
    /// Why something about it was not done; nothing while empty.
    fn warns(self, text: &str) -> Self;
    /// Whether it can be set now.
    fn enabled(self, on: bool) -> Self;
    /// `label` puts back what it came with, while that is not what it has.
    fn undo_if(self, changed: bool, label: &str) -> Self;
}

impl Says for Setting {
    fn detail(self, text: &str) -> Setting {
        Setting { detail: text.to_string(), ..self }
    }

    fn warns(self, text: &str) -> Setting {
        Setting { warns: text.to_string(), ..self }
    }

    fn enabled(self, on: bool) -> Setting {
        Setting { off: !on, ..self }
    }

    fn undo_if(self, changed: bool, label: &str) -> Setting {
        Setting { undo: if changed { label.to_string() } else { String::new() }, ..self }
    }
}

/// A card's own notes, on the ground under it.
pub fn noted(group: Group, note: &str) -> Group {
    Group { note: note.to_string(), ..group }
}

/// One of a few options: side by side while they are few and short, else in a menu. Either is told as [`Event::Choose`].
pub fn pick(options: &[&str], chosen: Option<usize>) -> Set {
    let words = options.iter().map(|o| o.to_string()).collect();
    if options.len() <= SIDE_BY_SIDE && options.iter().map(|o| about_wide(o) + 3).sum::<usize>() <= SHORT {
        Set::Segments(words, chosen)
    } else {
        Set::Popup(words, chosen)
    }
}

/// A text field at the row's end: `field` is one of [`FieldText`]'s, whose own label and hint are not drawn there.
pub fn field(field: Item) -> Set {
    Set::Field { field: Box::new(field), masked: false, clears: false, short: false, buttons: Vec::new() }
}

/// The same for a number.
pub fn number(field: Item) -> Set {
    Set::Field { field: Box::new(field), masked: false, clears: false, short: true, buttons: Vec::new() }
}

/// A button at the row's end. One whose label ends in 「…」 asks more before it does anything.
pub fn act(label: &str) -> Set {
    Set::Button { label: label.to_string(), danger: false, busy: false }
}

/// The same for what takes something away.
pub fn danger(label: &str) -> Set {
    Set::Button { label: label.to_string(), danger: true, busy: false }
}

/// What a row says and cannot be set.
pub fn info(value: &str) -> Set {
    Set::Info(value.to_string(), Default::default())
}

/// Leads to another page.
pub fn link(value: &str) -> Set {
    Set::Link(value.to_string(), Default::default())
}

/// The keys of a hotkey's text (`Ctrl+K`), each by itself; none of `says`, which stands there while there is none or one is
/// being recorded.
pub fn keys(text: &str, says: &str, recording: bool, clears: bool) -> Set {
    // The last may be a plus itself (`Ctrl+Num +`).
    let (rest, plus) = text.strip_suffix('+').map_or((text, ""), |rest| (rest, "+"));
    let mut keys: Vec<String> = rest.split('+').map(str::to_string).collect();
    if let Some(last) = keys.last_mut() {
        last.push_str(plus);
    }
    keys.retain(|k| !k.is_empty());
    Set::Hotkey { keys, says: says.to_string(), recording, clears }
}

/// A picture of what a setting comes to, by itself.
pub fn sketch(sketch: Sketch) -> Option<Stage> {
    Some(Stage { place: ft_plugin_core::settings::Place::Plain, view: View::Sketch(sketch) })
}

/// A group as the items its rows would be by themselves, each with what it says after it: what the state of a test build and
/// the pages' own tests read.
#[cfg(any(test, feature = "desktop-tests"))]
pub fn plain(items: Vec<Item>) -> Vec<Item> {
    let mut out = Vec::new();
    for item in items {
        let Item::Group(group) = item else {
            out.push(item);
            continue;
        };
        if !group.title.is_empty() {
            out.push(Item::Heading(group.title));
        }
        for r in group.rows {
            let (id, label, enabled) = (r.id, r.title.clone(), !r.off);
            let press = |label: &str, on: bool| buttons([button_if(id, label, on)]);
            let of = |options: Vec<Opt>, selected| Item::Choice { id, label: label.clone(), options, selected, enabled };
            match r.set {
                Set::Switch(on) => out.push(switch_if(id, &r.title, on, enabled)),
                Set::Segments(options, chosen) | Set::Popup(options, chosen) | Set::Listed(options, chosen) => out.push(of(options.into_iter().map(Opt::plain).collect(), chosen)),
                Set::Offers(options, chosen) => out.push(of(options.into_iter().map(|o| Opt::plain(o.label)).collect(), chosen)),
                Set::Styles(options, chosen) => out.push(of(options.into_iter().map(|(name, _)| Opt::plain(name)).collect(), chosen)),
                Set::Swatches(options, chosen) => out.push(of(options, chosen)),
                Set::Field { field, buttons: after, .. } => {
                    out.push(match *field {
                        Item::Field { id, value, epoch, placeholder, hint, wide, limit, .. } => Item::Field { id, label: r.title, value, epoch, placeholder, hint, wide, limit },
                        other => other,
                    });
                    out.push(buttons(after));
                }
                Set::Hotkey { keys, says, recording, .. } => out.push(Item::Hotkey { id, label: r.title, text: if recording || keys.is_empty() { says } else { keys.join("+") }, recording }),
                Set::Button { label, busy, .. } if label.is_empty() => out.push(press(&r.title, enabled && !busy)),
                Set::Button { label, busy, .. } => out.extend([text(&r.title), press(&label, enabled && !busy)]),
                Set::Buttons(all) => out.extend([text(&r.title), buttons(all)]),
                Set::List { list, buttons: under } => out.extend([text(&r.title), *list, buttons(under)]),
                Set::Link(value, _) => out.extend([press(&r.title, enabled), note(&value)]),
                Set::Menu(value) | Set::Info(value, _) => out.extend([text(&r.title), note(&value)]),
                Set::Box(text, rows) => out.push(Item::Box { text, rows }),
            }
            out.extend([note(&r.detail), warn(&r.warns)]);
        }
        out.extend([warn(&group.warns), note(&group.note)]);
    }
    out.retain(|i| !matches!(i, Item::Text { text, .. } if text.is_empty()) && !matches!(i, Item::Buttons(all) if all.is_empty()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plus_is_a_key_too() {
        for (name, are) in [("Ctrl+Num +", vec!["Ctrl", "Num +"]), ("Ctrl+Alt++", vec!["Ctrl", "Alt", "+"]), ("Alt+Space", vec!["Alt", "Space"]), ("F9", vec!["F9"]), ("", vec![])] {
            assert!(matches!(keys(name, "", false, false), Set::Hotkey { keys, .. } if keys == are), "{name}");
        }
    }

    #[test]
    fn few_short_options_lie_side_by_side_and_others_are_a_menu() {
        assert!(matches!(pick(&["跟随系统", "浅色", "深色"], Some(0)), Set::Segments(_, Some(0))));
        assert!(matches!(pick(&["1", "2", "3", "4", "5"], None), Set::Popup(..)));
        assert!(matches!(pick(&["鼠标指针所在屏幕", "主屏幕", "呼出前前台窗口所在屏幕"], None), Set::Popup(..)));
    }

    #[test]
    fn a_group_by_itself_keeps_its_controls_and_all_it_says() {
        let rows = [
            row(1, "开关", Set::Switch(true)).detail("说明").warns("没有保存"),
            row(2, "选择", pick(&["甲", "乙"], Some(1))).enabled(false),
            row(3, "快捷键", keys("Ctrl+K", "", false, false)),
            row(4, "清空", danger("清空…")),
        ];
        let out = plain(vec![Item::Group(noted(group("一组", rows), "注"))]);
        assert_eq!(out[0], heading("一组"));
        assert_eq!(out[1..4], [switch(1, "开关", true), note("说明"), warn("没有保存")]);
        assert_eq!(out[4], choice_if(2, "选择", &["甲", "乙"], Some(1), false));
        assert!(matches!(&out[5], Item::Hotkey { id: 3, text, .. } if text == "Ctrl+K"));
        assert_eq!(out[6..], [text("清空"), buttons([button(4, "清空…")]), note("注")]);
    }

    #[test]
    fn a_field_keeps_typed_text_until_it_is_shown_a_value() {
        let mut f = FieldText::new();
        f.show("7");
        let Item::Field { epoch: first, .. } = f.item(1, "") else { panic!() };
        f.typed("7".into());
        assert!(f.is_typed() && !f.is_changed(), "typed back");
        f.typed("12".into());
        assert!(f.is_changed());
        f.show_unless_typed("9");
        assert_eq!(f.text(), "12", "a refresh leaves typed text alone");
        let Item::Field { epoch, value, .. } = f.item(1, "") else { panic!() };
        assert_eq!((epoch, value.as_str()), (first, "7"), "and the window is not told to replace it");
        assert_eq!(f.take_typed().as_deref(), Some("12"));
        assert!(!f.is_typed());
        f.show("9");
        let Item::Field { epoch, value, .. } = f.item(1, "") else { panic!() };
        assert!(epoch != first && value == "9");
    }
}
