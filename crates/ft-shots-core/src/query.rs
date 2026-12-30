//! What was typed (REQ-1512 to REQ-1516).

/// A day of the calendar in use here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Day {
    pub year: i32,
    pub month: u8,
    pub day: u8,
}

/// The calendar and time zone of the computer.
pub trait Calendar {
    fn today(&self) -> Day;
    /// When this day begins.
    fn start(&self, day: Day) -> crate::Time;
}

/// Which category word the text begins with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    Shots,
    Films,
    /// None: only the text in pictures is looked at (REQ-1515).
    Text,
}

/// What was typed, ready to be compared.
pub struct Query {
    pub asked: Asked,
}

impl Query {
    /// `None` when nothing is looked for: no category word, and too little for a search in the texts. Whether the texts
    /// are there is not known here.
    pub fn parse(_text: &str, _calendar: &dyn Calendar) -> Option<Query> {
        unimplemented!("ft-shots-core: query")
    }
}

/// Whether a search for this text can have results at all. Cheap: the session asks at every key.
pub fn asks(_text: &str, _reading: bool) -> bool {
    unimplemented!("ft-shots-core: query")
}
