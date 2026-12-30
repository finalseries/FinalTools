//! What the pages share: how a page says what it shows (the window's [`Item`]s), and a text field's text as the
//! page holds it.

pub use ft_ui::centre::{Button, Event, Id, Item, Opt, Row, Tone};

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

#[cfg(test)]
mod tests {
    use super::*;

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
