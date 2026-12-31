//! The plug-ins that answer in the result list (`docs/08-plugins/native.md`, "Answers in the result list"): who is asked about
//! what, and which rows come of it.
//!
//! [`Desk`] decides all of it without a window, a process or a clock of its own. [`Plugins::answers_settle`] tells it what the
//! input window shows now, sends its questions to the plug-ins' processes and ends one that has been of no use for a while. The
//! window calls that after everything that happens, and again at [`Plugins::answers_due`].
//!
//! **Three questions.** About the text that came along with the summon, about one typed that nothing else matches, and about
//! what follows a plug-in's keyword. The last is answered in the plug-in's own row; the other two make rows of their own over the
//! session's lines, what a plug-in offers to do after what others answer.
//!
//! **What the person did before.** The first question holds the lines back for a moment ([`Plugins::answers_hold`]), so that an
//! answer that comes at once is there from the first frame. A row that comes later goes to the top and is selected only while the
//! person has pressed nothing since. Enter made before a frame showed that row is for what was selected in the frame before
//! ([`Plugins::answers_enter`]).
//!
//! The log has the plug-in, the kind of question, its length and how long the answer took, and nothing of what was said.

use ft_launcher_core::session::{Section, Session};
use ft_common::lang;
use ft_plugin_core::process::AskFrom;
use ft_plugin_core::protocol::Answer;

use super::*;

/// How long the text has to stand still before a plug-in is asked about it.
const STILL: Duration = Duration::from_millis(60);
/// How long the first frames after a summon wait for the answers.
const HOLD: Duration = Duration::from_millis(150);
/// A plug-in that has not answered by then has nothing to say, and is not asked again until the next summon.
const GIVES_UP: Duration = Duration::from_secs(2);
/// Input is handled well within this time of being made, in milliseconds: which rows a frame before that showed does not matter any more.
const LONG_AGO: u32 = 10_000;
/// How long a process goes on that is of no use but for the next question.
const STANDS_BY: Duration = Duration::from_secs(15);

/// What the input window shows, as far as the plug-ins are asked about it.
#[derive(Clone, Copy)]
pub struct Look<'a> {
    pub visible: bool,
    /// No confirm step is over it.
    pub free: bool,
    pub text: &'a str,
    /// The text that came along with the summon, or was pasted.
    pub attached: Option<&'a str>,
    /// Nothing the program has goes by the typed text: no entry, no action by its name, and it is no address or path.
    pub bare: bool,
    /// The program knows what came along: an address or a path. It does something with that itself, so what a plug-in only offers to
    /// do is no row.
    pub recognized: bool,
    /// What came along is a sum, whose result stands over the answers and is what is selected (03's REQ-349).
    pub sum: bool,
}

impl<'a> Look<'a> {
    pub fn of(session: &'a Session) -> Look<'a> {
        let v = session.view();
        let recognized = v.actions.iter().any(|a| a.section == Section::Recognized);
        let sum = v.leads_with_sum();
        let bare = !sum && v.rows.is_empty() && v.extensions.is_empty() && !recognized && !v.actions.iter().any(|a| a.section == Section::Results);
        Look {
            visible: session.visible(),
            free: session.confirm().is_none(),
            text: session.text(),
            attached: session.attachment().and_then(|a| a.as_text()),
            bare: bare && session.attachment().is_none(),
            recognized,
            sum,
        }
    }
}

/// What Enter is for ([`Plugins::answers_enter`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Enter {
    /// This plug-in row.
    Row(usize),
    /// What the session has selected.
    Session,
    /// Nothing: the person has not seen yet what it would do.
    Nothing,
}

/// The question the text calls for, and the plug-ins that take it, in the order of the list.
pub(super) struct Wanted {
    pub from: AskFrom,
    pub text: String,
    pub who: Vec<String>,
    /// [`Look::recognized`].
    pub recognized: bool,
    /// [`Look::sum`].
    pub sum: bool,
}

/// One question for one plug-in.
#[derive(Clone, PartialEq)]
pub(super) struct Ask {
    pub ticket: u64,
    pub id: String,
    pub from: AskFrom,
    pub text: String,
}

/// What a plug-in said, and to which question of which of its processes.
#[derive(Clone, PartialEq)]
pub(super) struct Said {
    pub run: u64,
    pub number: u32,
    pub answer: Answer,
}

/// What a row shows of a plug-in.
#[derive(Clone, Copy)]
pub(super) enum Shows<'a> {
    Said(&'a Said),
    /// It said something to the text before this one, and has not to this yet: the row stays, with this text.
    Still(&'a str),
}

enum State {
    Waits,
    Asked { ticket: u64, at: Instant },
    Said(Said),
    Silent,
}

struct Each {
    id: String,
    state: State,
    /// It had something to say to the text before.
    still: bool,
}

struct Question {
    from: AskFrom,
    text: String,
    /// What is typed since, until the window has said what that calls for.
    typed: Option<String>,
    recognized: bool,
    sum: bool,
    /// When those that wait are asked.
    ask_at: Option<Instant>,
    /// Until when the lines are held back for the answers.
    hold: Option<Instant>,
    each: Vec<Each>,
    /// The plug-ins with a row of their own, from the top. Not of what follows a keyword.
    rows: Vec<String>,
}

impl Question {
    fn each(&mut self, id: &str) -> Option<&mut Each> {
        self.each.iter_mut().find(|e| e.id == id)
    }

    fn shows(&self, id: &str) -> Option<Shows<'_>> {
        let e = self.each.iter().find(|e| e.id == id)?;
        match (&e.state, &self.typed) {
            // See [`Look::recognized`].
            (State::Said(said), _) if self.recognized && said.answer.offer => None,
            (State::Said(said), None) => Some(Shows::Said(said)),
            (State::Said(_), Some(typed)) => Some(Shows::Still(typed)),
            (State::Waits | State::Asked { .. }, typed) if e.still => Some(Shows::Still(typed.as_deref().unwrap_or(&self.text))),
            _ => None,
        }
    }

    fn offers(&self, id: &str) -> bool {
        matches!(self.shows(id), Some(Shows::Said(s)) if s.answer.offer)
    }

    /// The row that is selected for the person.
    fn first(&self) -> Option<usize> {
        (!self.rows.is_empty() && !self.sum).then_some(0)
    }

    /// Whether the lines are others for it.
    fn is_seen(&self) -> bool {
        self.hold.is_some() || self.each.iter().any(|e| self.shows(&e.id).is_some())
    }
}

/// A change of the rows that input may have been made before.
struct Late {
    /// Which it is, for the frame that shows it.
    change: u64,
    /// When that frame was on the screen.
    at: Option<u32>,
    before: Before,
}

/// What was selected in the frame before.
#[derive(PartialEq)]
enum Before {
    /// There was none with lines.
    Nothing,
    Session,
    Row(String),
}

/// See the module. `selected` is the plug-in rows' selection ([`Plugins::selected`]) everywhere.
#[derive(Default)]
pub(super) struct Desk {
    visible: bool,
    /// Nothing was asked for since the summon.
    fresh: bool,
    /// Something a password manager marked was pasted in the box: no plug-in is asked about what is typed there until the window comes
    /// up with an empty box. Not before, as undo brings back what was deleted.
    kept_out: bool,
    /// Not asked again until the next summon.
    failed: BTreeSet<String>,
    question: Option<Question>,
    /// The person pressed something since the question came up.
    touched: bool,
    /// The oldest first. Only the last can be without a frame.
    late: Vec<Late>,
    changes: u64,
    tickets: u64,
    /// Since when the processes are of no use, by plug-in.
    idle: HashMap<String, Instant>,
}

impl Desk {
    /// The input window is there, or not, and its box is empty or not.
    pub fn see(&mut self, visible: bool, empty: bool, selected: &mut Option<usize>) -> bool {
        if std::mem::replace(&mut self.visible, visible) == visible {
            return false;
        }
        self.kept_out &= !(visible && empty);
        self.fresh = visible;
        self.failed.clear();
        self.drop_question(selected)
    }

    fn drop_question(&mut self, selected: &mut Option<usize>) -> bool {
        self.late.clear();
        let Some(q) = self.question.take() else { return false };
        if !q.rows.is_empty() {
            *selected = None;
        }
        q.is_seen()
    }

    /// The box has this text now; what it calls for comes with [`Desk::wants`]. Until then a row of a typed text stays.
    pub fn typing(&mut self, text: &str) {
        if let Some(q) = self.question.as_mut().filter(|q| q.from == AskFrom::Typed && !q.rows.is_empty()) {
            q.typed = (q.text != text.trim()).then(|| text.trim().to_string());
        }
    }

    /// The box's text brings up no row of the question's, or it brings up others: the selection is that text's from here on.
    pub fn lose_rows(&mut self) {
        if let Some(q) = self.question.as_mut() {
            q.rows.clear();
        }
    }

    /// The text calls for this question now. The same one goes on, with the plug-ins that take it by now.
    pub fn wants(&mut self, wanted: Option<Wanted>, selected: &mut Option<usize>, now: Instant) -> bool {
        let fresh = std::mem::take(&mut self.fresh);
        let Some(mut w) = wanted else { return self.drop_question(selected) };
        // Also where nobody takes it any more: Enter made before its rows went is still for one of them.
        if self.question.as_ref().is_some_and(|q| q.from == w.from && q.text == w.text && q.typed.is_none()) {
            return self.same(&w.who, w.recognized, selected, now);
        }
        w.who.retain(|id| !self.failed.contains(id));
        if w.who.is_empty() {
            return self.drop_question(selected);
        }
        let seen = self.question.as_ref().is_some_and(Question::is_seen);
        let was = self.question.take().filter(|q| q.from == w.from && w.from != AskFrom::Attached && w.text.chars().nth(ft_plugin_core::protocol::MAX_ANSWER_TITLE).is_none());
        let still = |id: &String| was.as_ref().is_some_and(|q| q.shows(id).is_some());
        let rows: Vec<String> = was.iter().flat_map(|q| &q.rows).filter(|id| w.who.contains(id)).cloned().collect();
        let each = w.who.iter().map(|id| Each { id: id.clone(), state: State::Waits, still: still(id) }).collect();
        self.touched = false;
        // A row that goes on was maybe not seen yet when what is typed next was pressed: that is still before it.
        if rows.is_empty() {
            self.late.clear();
        }
        if w.from != AskFrom::Keyword {
            *selected = (!rows.is_empty()).then_some(0);
        }
        let attached = w.from == AskFrom::Attached;
        self.question = Some(Question { from: w.from, text: w.text, typed: None, recognized: w.recognized, sum: w.sum, ask_at: Some(if attached { now } else { now + STILL }), hold: (attached && fresh).then(|| now + HOLD), each, rows });
        seen || self.holds()
    }

    fn same(&mut self, who: &[String], recognized: bool, selected: &mut Option<usize>, now: Instant) -> bool {
        let gone: Vec<String> = self.question.iter().flat_map(|q| &q.each).filter(|e| !who.contains(&e.id)).map(|e| e.id.clone()).collect();
        let mut changed = false;
        for id in gone {
            changed |= self.forget(&id, selected);
        }
        if self.question.as_mut().is_some_and(|q| std::mem::replace(&mut q.recognized, recognized) != recognized) {
            changed |= self.arrange(None, selected);
        }
        let Some(q) = self.question.as_mut() else { return changed };
        for id in who.iter().filter(|id| !self.failed.contains(*id)) {
            if q.each(id).is_none() {
                q.each.push(Each { id: id.clone(), state: State::Waits, still: false });
                q.ask_at.get_or_insert(now);
            }
        }
        changed
    }

    /// What is due: the questions to send, and whether anything else is to be drawn.
    pub fn tick(&mut self, selected: &mut Option<usize>, now: Instant) -> (Vec<Ask>, bool) {
        let mut asks = Vec::new();
        let Some(q) = self.question.as_mut() else { return (asks, false) };
        if q.ask_at.take_if(|at| *at <= now).is_some() {
            for e in q.each.iter_mut().filter(|e| matches!(e.state, State::Waits)) {
                self.tickets += 1;
                e.state = State::Asked { ticket: self.tickets, at: now };
                asks.push(Ask { ticket: self.tickets, id: e.id.clone(), from: q.from, text: q.text.clone() });
            }
        }
        let late: Vec<String> = q.each.iter().filter(|e| matches!(e.state, State::Asked { at, .. } if at + GIVES_UP <= now)).map(|e| e.id.clone()).collect();
        let mut changed = false;
        for id in late {
            changed |= self.gives_up(&id, selected);
        }
        if self.question.as_ref().and_then(|q| q.hold).is_some_and(|until| until <= now) {
            changed |= self.release(selected);
        }
        (asks, changed)
    }

    /// When [`Desk::tick`] has something to do.
    pub fn due(&self) -> Option<Instant> {
        let q = self.question.iter();
        let asked = q.clone().flat_map(|q| &q.each).filter_map(|e| if let State::Asked { at, .. } = e.state { Some(at + GIVES_UP) } else { None });
        q.flat_map(|q| q.ask_at.into_iter().chain(q.hold)).chain(asked).chain(self.idle.values().map(|since| *since + STANDS_BY)).min()
    }

    /// Question `ticket` was answered. `None` when nobody waits for that any more; otherwise whether anything else is to be drawn.
    pub fn said(&mut self, ticket: u64, said: Option<Said>, selected: &mut Option<usize>, now: Instant) -> Option<bool> {
        let q = self.question.as_mut()?;
        let e = q.each.iter_mut().find(|e| matches!(e.state, State::Asked { ticket: t, .. } if t == ticket))?;
        let id = e.id.clone();
        if let State::Asked { at, .. } = e.state {
            // The window was busy, and [`Desk::tick`] has not come to it yet.
            if at + GIVES_UP <= now {
                return Some(self.gives_up(&id, selected));
            }
            let what = if said.is_some() { "an answer" } else { "nothing to say" };
            log(&format!("plugin {id}: asked about {} characters ({:?}); {what} after {} ms", q.text.chars().count(), q.from, now.saturating_duration_since(at).as_millis()));
        }
        let Some(said) = said else { return Some(self.silent(&id, selected)) };
        e.state = State::Said(said);
        if q.hold.is_some() {
            return Some(self.release_if_all(selected));
        }
        // A row that is there already says something else now, also where it stays.
        let says = q.from == AskFrom::Keyword || q.rows.contains(&id);
        Some(self.arrange(Some(&id), selected) || says)
    }

    /// The rows stand as they are to by what was said until now, the answers over what is only offered, as many as there is room
    /// for. One that is there stays where it is among its kind, one that `came` goes over its kind, and one there was no room for
    /// before goes under it. The person's selection stays with its plug-in, whose row is not the one to make room.
    fn arrange(&mut self, came: Option<&str>, selected: &mut Option<usize>) -> bool {
        let Some(q) = self.question.as_ref().filter(|q| q.from != AskFrom::Keyword && q.hold.is_none()) else { return false };
        let state = |id: &str| q.each.iter().find(|e| e.id == id).map(|e| &e.state);
        let offers = |id: &str| matches!(state(id), Some(State::Said(s)) if s.answer.offer);
        let chosen = selected.filter(|_| self.touched).and_then(|s| q.rows.get(s)).cloned();
        let mut rows: Vec<String> = q.rows.iter().filter(|id| q.shows(id).is_some()).cloned().collect();
        if let Some(id) = came.filter(|id| q.shows(id).is_some() && !rows.iter().any(|r| r == id)) {
            // Those of its kind that are read already do not go for it.
            let room = rows.len() < MAX_ROWS || !offers(id) && rows.iter().any(|r| offers(r) && chosen.as_ref() != Some(r));
            rows.insert(if room { 0 } else { rows.len() }, id.to_string());
        }
        for e in q.each.iter().filter(|e| matches!(e.state, State::Said(_)) && q.shows(&e.id).is_some()) {
            if !rows.contains(&e.id) {
                rows.push(e.id.clone());
            }
        }
        rows.sort_by_key(|id| offers(id));
        while rows.len() > MAX_ROWS {
            let last = rows.iter().rposition(|id| chosen.as_ref() != Some(id)).expect("one row at most is chosen");
            rows.remove(last);
        }
        if rows == q.rows {
            return false;
        }
        self.mark(*selected);
        let q = self.question.as_mut().expect("it is there");
        q.rows = rows;
        *selected = match chosen {
            Some(id) => q.rows.iter().position(|r| *r == id),
            None => q.first().filter(|_| !self.touched),
        };
        true
    }

    /// Plug-in `id` has nothing to say to this.
    fn silent(&mut self, id: &str, selected: &mut Option<usize>) -> bool {
        let Some(q) = self.question.as_mut() else { return false };
        let shown = q.shows(id).is_some();
        if let Some(e) = q.each(id) {
            (e.state, e.still) = (State::Silent, false);
        }
        self.release_if_all(selected) || self.arrange(None, selected) || shown
    }

    /// Plug-in `id` has had its time.
    fn gives_up(&mut self, id: &str, selected: &mut Option<usize>) -> bool {
        log(&format!("plugin {id}: no answer in {GIVES_UP:?}; not asked again before the next summon"));
        self.failed(id, selected)
    }

    /// Plug-in `id` did not start, ended or takes too long. What it said before stays.
    pub fn failed(&mut self, id: &str, selected: &mut Option<usize>) -> bool {
        self.failed.insert(id.to_string());
        let open = self.question.as_mut().and_then(|q| q.each(id)).is_some_and(|e| matches!(e.state, State::Waits | State::Asked { .. }));
        open && self.silent(id, selected)
    }

    /// Plug-in `id` is not there any more, or is being changed.
    pub fn forget(&mut self, id: &str, selected: &mut Option<usize>) -> bool {
        self.idle.remove(id);
        let changed = self.silent(id, selected);
        if let Some(q) = self.question.as_mut() {
            q.each.retain(|e| e.id != id);
        }
        changed
    }

    fn release_if_all(&mut self, selected: &mut Option<usize>) -> bool {
        let all = |q: &Question| q.hold.is_some() && !q.each.iter().any(|e| matches!(e.state, State::Waits | State::Asked { .. }));
        self.question.as_ref().is_some_and(all) && self.release(selected)
    }

    /// The lines are drawn from now on, with what was answered until now over them.
    fn release(&mut self, selected: &mut Option<usize>) -> bool {
        let Some(q) = self.question.as_mut() else { return false };
        q.hold = None;
        let (offers, answers): (Vec<_>, Vec<_>) = q.each.iter().filter(|e| q.shows(&e.id).is_some()).map(|e| e.id.clone()).partition(|id| q.offers(id));
        q.rows = answers.into_iter().chain(offers).take(MAX_ROWS).collect();
        *selected = q.first().filter(|_| !self.touched);
        self.changes += 1;
        self.late = vec![Late { change: self.changes, at: None, before: Before::Nothing }];
        true
    }

    /// The rows are about to change under this selection.
    fn mark(&mut self, selected: Option<usize>) {
        self.changes += 1;
        // Of several before a frame showed any, what was on the screen is what the first came to.
        let before = match self.late.pop_if(|l| l.at.is_none()) {
            Some(late) => late.before,
            None => self.row_of(selected),
        };
        self.late.push(Late { change: self.changes, at: None, before });
    }

    fn row_of(&self, selected: Option<usize>) -> Before {
        selected.and_then(|s| self.question.as_ref()?.rows.get(s)).map_or(Before::Session, |id| Before::Row(id.clone()))
    }

    pub fn holds(&self) -> bool {
        self.question.as_ref().is_some_and(|q| q.hold.is_some())
    }

    /// The person pressed something: what comes from now on takes nothing from them. Whether the lines, held back until now, are
    /// to be drawn.
    pub fn pressed(&mut self, selected: &mut Option<usize>) -> bool {
        self.touched = true;
        self.holds() && self.release(selected)
    }

    /// They, and not a row that came, made this the selection.
    pub fn chose(&mut self, selected: Option<usize>) {
        for at in 0..self.late.len() {
            if self.late[at].before != Before::Nothing {
                self.late[at].before = self.row_of(selected);
            }
        }
    }

    /// The change no frame has shown yet.
    pub fn unshown(&self) -> Option<u64> {
        self.late.last().filter(|l| l.at.is_none() && !self.holds()).map(|l| l.change)
    }

    /// The frame that shows `change` was on the screen at `at`, on the messages' clock.
    pub fn shown(&mut self, change: u64, at: u32) {
        if let Some(late) = self.late.iter_mut().find(|l| l.change == change) {
            late.at.get_or_insert(at);
            self.late.retain(|l| l.at.is_none_or(|then| at.wrapping_sub(then) <= LONG_AGO));
        }
    }

    /// What was selected on the screen when input was made at `made`, where the rows were seen otherwise since. An equal time
    /// cannot be told apart.
    fn before(&self, made: u32) -> Option<&Before> {
        self.late.iter().find(|l| l.at.is_none_or(|at| made.wrapping_sub(at) as i32 <= 0)).map(|l| &l.before)
    }

    /// Whether input made at `made` is from before the rows were seen as they are.
    pub fn is_early(&self, made: u32) -> bool {
        self.holds() || self.before(made).is_some()
    }

    pub fn enter(&self, made: u32, selected: Option<usize>) -> Enter {
        let now = selected.map_or(Enter::Session, Enter::Row);
        if self.holds() {
            return Enter::Nothing;
        }
        match self.before(made) {
            None => now,
            Some(Before::Nothing) => Enter::Nothing,
            Some(Before::Session) => Enter::Session,
            Some(Before::Row(id)) => self.question.as_ref().and_then(|q| q.rows.iter().position(|r| r == id)).map_or(Enter::Nothing, Enter::Row),
        }
    }

    /// Whether the selection is among the question's own rows.
    pub fn has_rows(&self) -> bool {
        self.question.as_ref().is_some_and(|q| !q.rows.is_empty())
    }

    /// The plug-ins with a row of their own for what the box holds, from the top.
    pub fn rows(&self, text: &str) -> &[String] {
        let text = text.trim();
        let fits = |q: &&Question| match q.from {
            AskFrom::Attached => text.is_empty(),
            AskFrom::Typed => q.typed.as_deref().unwrap_or(&q.text) == text,
            AskFrom::Keyword => false,
        };
        self.question.as_ref().filter(fits).map_or(&[], |q| &q.rows)
    }

    /// What such a row shows.
    pub fn row(&self, id: &str) -> Option<Shows<'_>> {
        self.question.as_ref().filter(|q| q.from != AskFrom::Keyword)?.shows(id)
    }

    /// What the row of plug-in `id` shows for `rest` after its keyword.
    pub fn after_keyword(&self, id: &str, rest: &str) -> Option<Shows<'_>> {
        self.question.as_ref().filter(|q| q.from == AskFrom::Keyword && q.text == rest.trim())?.shows(id)
    }

    /// The text the rows are about, where it came along.
    pub fn along(&self) -> Option<&str> {
        self.question.as_ref().filter(|q| q.from == AskFrom::Attached).map(|q| q.text.as_str())
    }

    /// Whether the first row is selected for the person.
    pub fn selects(&self) -> bool {
        !self.touched && self.question.as_ref().is_some_and(|q| q.first().is_some())
    }

    /// Of the processes that go on for the questions, each with whether anything else needs it or a question may come: those that
    /// are to end now.
    pub fn stand_by(&mut self, all: &[(String, bool)], now: Instant) -> Vec<String> {
        self.idle.retain(|id, _| all.iter().any(|(i, needed)| i == id && !needed));
        let mut over = Vec::new();
        for (id, _) in all.iter().filter(|(_, needed)| !needed) {
            if *self.idle.entry(id.clone()).or_insert(now) + STANDS_BY <= now {
                self.idle.remove(id);
                over.push(id.clone());
            }
        }
        over
    }
}

/// Whether plug-in `p`, found by `m`, is asked about what follows its keyword.
fn asked_after(p: &Plugin, m: &Match) -> bool {
    p.answers.is_some() && m.exact && m.pass_rest && m.on != MatchOn::Amount
}

/// The row as the window draws it.
fn line_of(shows: Shows, selected: bool, icon: Option<Picture>, pinned: bool) -> SceneLine {
    match shows {
        Shows::Said(Said { answer: a, .. }) if a.offer => {
            let second = [&a.text, &a.note].into_iter().find(|t| !t.is_empty()).map(|t| Marked::plain(t.clone()));
            SceneLine::Row { selected, name: Marked::plain(a.title.clone()), second, flag: None, icon, pinned }
        }
        Shows::Said(Said { answer: a, .. }) => SceneLine::Answer { selected, title: a.title.clone(), note: a.note.clone(), text: a.text.clone(), icon, pinned },
        Shows::Still(text) => SceneLine::Answer { selected, title: text.to_string(), note: String::new(), text: String::new(), icon, pinned },
    }
}

impl Plugins {
    /// What the plug-ins are asked about is as `look` has it: the questions that are due go out, and what was waited for long enough
    /// is given up. Whether the rows are others, or drawn otherwise. After every event of the window's, before the frame it makes,
    /// after [`Plugins::poll`], and at [`Plugins::answers_due`].
    pub fn answers_settle(&mut self, look: &Look, now: Instant) -> bool {
        let mut changed = self.answers.see(look.visible, look.text.is_empty(), &mut self.selected);
        let wanted = self.wanted(look);
        changed |= self.answers.wants(wanted, &mut self.selected, now);
        let (asks, drawn) = self.answers.tick(&mut self.selected, now);
        changed |= drawn;
        for ask in asks {
            let id = ask.id.clone();
            if !self.ask_process(ask) {
                log(&format!("plugin {id}: does not run and is not started for a question"));
                changed |= self.answers.failed(&id, &mut self.selected);
            }
        }
        let open = self.open.as_ref().map_or(0, |o| o.run);
        for id in self.answers.stand_by(&self.background.answering(look.visible, open), now) {
            self.end_answering(&id);
        }
        changed
    }

    /// The question the window's text calls for now.
    fn wanted(&self, look: &Look) -> Option<Wanted> {
        let plugins = self.runtime.plugins();
        // The last that answered may just have gone, and its question goes on without it ([`Desk::wants`]).
        let nobody = self.answers.question.is_none() && plugins.iter().all(|p| p.answers.is_none());
        if !look.visible || !look.free || self.open.is_some() || nobody {
            return None;
        }
        let text = look.text.trim();
        let those = |takes: &dyn Fn(&ft_plugin_core::manifest::Answers) -> bool| -> Vec<String> {
            plugins.iter().filter(|p| p.answers.as_ref().is_some_and(takes) && !self.is_withheld(&p.id)).map(|p| p.id.clone()).collect()
        };
        if text.is_empty() {
            let attached = look.attached?.trim();
            return Some(Wanted { from: AskFrom::Attached, text: attached.to_string(), who: those(&|a| a.takes_attached(attached)), recognized: look.recognized, sum: look.sum });
        }
        // Nor is there a row for a sum that is typed (03's REQ-338).
        if self.answers.kept_out || look.sum {
            return None;
        }
        // When the session rules out a typed question, only text after a keyword can still be asked about.
        let (_, rest) = split_word(plugins, text);
        if !look.bare && rest.is_empty() {
            return None;
        }
        let found = self.found(look.text);
        if found.is_empty() {
            return look.bare.then(|| Wanted { from: AskFrom::Typed, text: text.to_string(), who: those(&|a| a.takes_typed(text, lang::current().tag())), recognized: false, sum: false });
        }
        let who = found.iter().take(MAX_ROWS).filter_map(|m| plugins.get(m.index).filter(|p| asked_after(p, m))).map(|p| p.id.clone()).collect();
        (!rest.is_empty()).then_some(Wanted { from: AskFrom::Keyword, text: rest.to_string(), who, recognized: false, sum: false })
    }

    /// What the person is about to paste in the box is marked as not to be passed on (02's REQ-210, REQ-211).
    pub fn answers_keep_out(&mut self) {
        self.answers.kept_out = true;
    }

    /// When [`Plugins::answers_settle`] is to be called again though nothing happened.
    pub fn answers_due(&self) -> Option<Instant> {
        self.answers.due()
    }

    /// Whether no line is drawn yet, nor a room left for any: the first answers are a moment away.
    pub fn answers_hold(&self) -> bool {
        self.answers.holds()
    }

    /// The person pressed a key that is no text, or a button of the mouse, or turned its wheel. Before it is carried out; Enter that is
    /// for nothing ([`Enter::Nothing`]) is none. Whether there is more to draw now.
    pub fn answers_pressed(&mut self) -> bool {
        self.answers.pressed(&mut self.selected)
    }

    /// The change of the rows a frame drawn now shows first. It is told with [`Plugins::answers_shown`] once it is on the screen.
    pub fn answers_unshown(&self) -> Option<u64> {
        self.answers.unshown()
    }

    pub fn answers_shown(&mut self, change: u64, at: u32) {
        self.answers.shown(change, at);
    }

    /// What Enter, made at `made`, is for, where `selected` is the plug-in row that is selected.
    pub fn answers_enter(&self, made: u32, selected: Option<usize>) -> Enter {
        self.answers.enter(made, selected)
    }

    /// An arrow made at `made`, where `selected` is the plug-in row that is selected: before a row that came since was seen, it goes
    /// from what was selected then.
    pub fn answers_go_back(&mut self, made: u32, selected: Option<usize>) {
        match self.answers_enter(made, selected) {
            Enter::Row(row) if selected != Some(row) => self.set_selected(Some(row)),
            Enter::Session if selected.is_some() => self.set_selected(None),
            _ => {}
        }
    }

    /// Whether a press at `made` was made before the lines stood where they do.
    pub fn answers_early(&self, made: u32) -> bool {
        self.answers.is_early(made)
    }

    /// What Enter does on plug-in row `row` for `text`, in the plug-in's words, if it has any.
    pub fn answers_verb(&self, row: usize, text: &str) -> Option<String> {
        let m = self.matches(text).into_iter().nth(row)?;
        match self.shows(&m, text)? {
            Shows::Said(said) => Some(said.answer.enter.clone()).filter(|e| !e.is_empty()),
            Shows::Still(_) => None,
        }
    }

    /// Whether the open panel is of a text that came along with the summon: Esc then puts the whole window away.
    pub fn opened_from_attached(&self) -> bool {
        self.open.as_ref().is_some_and(|o| o.attached)
    }

    /// The rows that are answers, as [`Plugins::matches`] has them.
    pub(super) fn answer_rows(&self, text: &str) -> Vec<Match> {
        let plugins = self.runtime.plugins();
        let index = |id: &String| plugins.iter().position(|p| p.id == *id && !self.is_withheld(id));
        let row = |index| Match { index, on: MatchOn::Answer, pass_rest: false, keyword: String::new(), exact: true, begins: self.answers.selects(), marks: Vec::new() };
        self.answers.rows(text).iter().filter_map(index).map(row).collect()
    }

    fn shows(&self, m: &Match, text: &str) -> Option<Shows<'_>> {
        let p = self.runtime.plugins().get(m.index)?;
        match m.on {
            MatchOn::Answer => self.answers.row(&p.id),
            _ if asked_after(p, m) => self.answers.after_keyword(&p.id, &rest_of(self.runtime.plugins(), text)),
            _ => None,
        }
    }

    /// What the plug-in of row `m` says to `text`, drawn; none while that row is as any other.
    pub(super) fn answer_line(&self, m: &Match, text: &str, selected: bool, pinned: bool) -> Option<SceneLine> {
        let shows = self.shows(m, text)?;
        let id = &self.runtime.plugins().get(m.index)?.id;
        Some(line_of(shows, selected, self.icon(id), pinned))
    }

    /// The answer row `m` for `text` is opened from.
    pub(super) fn opens_from(&self, m: &Match, text: &str) -> OpensFrom {
        let said = match self.shows(m, text) {
            Some(Shows::Said(said)) => Some((said.run, said.number)),
            _ => None,
        };
        OpensFrom { said, attached: m.on == MatchOn::Answer && self.answers.along().is_some() }
    }

    /// `ask` goes to its plug-in's process, or to one started for it. `false` where that is not to be: it crashed or the person ended
    /// it, or the program is about to end.
    fn ask_process(&mut self, ask: Ask) -> bool {
        let Some(index) = self.runtime.plugins().iter().position(|p| p.id == ask.id).filter(|_| !self.is_withheld(&ask.id)) else { return false };
        let call = |a: Ask| Call::Ask { ticket: a.ticket, text: a.text, from: a.from };
        match self.background.answers_process(&ask.id) {
            background::Process::Runs(run) => {
                self.background.tell_one(run, call(ask));
                true
            }
            background::Process::Waits | background::Process::Ended => false,
            background::Process::None => self.start_for_answers(index).is_some_and(|calls| calls.send(call(ask)).is_ok()),
        }
    }

    /// Question `ticket` was answered on the plug-in's thread. Whether anything else is to be drawn.
    pub(super) fn answered(&mut self, ticket: u64, said: Option<Said>) -> bool {
        self.answers.said(ticket, said, &mut self.selected, Instant::now()).unwrap_or(false)
    }
}

/// What a panel is opened from: which answer of which process, and whether the text came along with the summon.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct OpensFrom {
    pub said: Option<(u64, u32)>,
    pub attached: bool,
}

#[cfg(test)]
mod tests {
    use super::super::panel_tests::{echo_program, gone, install_kind, native, one, quiet, silent_program, temp_dir, threads_end, until as polled};
    use super::*;
    use crate::app::tests::shown_session;
    use ft_plugin_core::manifest::Typed;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    /// A desk, the selection it moves and its clock.
    struct Bench {
        desk: Desk,
        selected: Option<usize>,
        start: Instant,
        at: Duration,
        /// What was asked and not taken yet.
        asks: Vec<Ask>,
    }

    impl Bench {
        /// The input window came up at 0.
        fn new() -> Bench {
            let mut b = Bench { desk: Desk::default(), selected: None, start: Instant::now(), at: Duration::ZERO, asks: Vec::new() };
            assert!(!b.desk.see(true, true, &mut b.selected));
            b
        }

        fn now(&self) -> Instant {
            self.start + self.at
        }

        fn wants(&mut self, from: AskFrom, text: &str, who: &[&str]) -> bool {
            let w = Wanted { from, text: text.into(), who: who.iter().map(|w| w.to_string()).collect(), recognized: false, sum: false };
            let now = self.now();
            let changed = self.desk.wants(Some(w), &mut self.selected, now);
            self.tick() | changed
        }

        fn none(&mut self) -> bool {
            let now = self.now();
            self.desk.wants(None, &mut self.selected, now)
        }

        fn tick(&mut self) -> bool {
            let now = self.now();
            let (asks, changed) = self.desk.tick(&mut self.selected, now);
            self.asks.extend(asks);
            changed
        }

        /// It is `at` milliseconds.
        fn at(&mut self, at: u64) -> bool {
            assert!(ms(at) >= self.at);
            self.at = ms(at);
            self.tick()
        }

        /// The next moment it is to be called at, in milliseconds.
        fn due(&self) -> Option<u128> {
            self.desk.due().map(|d| (d - self.start).as_millis())
        }

        /// The question of `id` that was sent last.
        fn asked(&self, id: &str) -> Ask {
            self.asks.iter().rfind(|a| a.id == id).unwrap_or_else(|| panic!("{id} was not asked")).clone()
        }

        fn says(&mut self, id: &str, title: &str, offer: bool) -> Option<bool> {
            let (ask, now) = (self.asked(id), self.now());
            let answer = Answer { title: title.into(), offer, ..Answer::default() };
            self.desk.said(ask.ticket, Some(Said { run: 1, number: ask.ticket as u32, answer }), &mut self.selected, now)
        }

        fn silent(&mut self, id: &str) -> Option<bool> {
            let (ask, now) = (self.asked(id), self.now());
            self.desk.said(ask.ticket, None, &mut self.selected, now)
        }

        fn failed(&mut self, id: &str) -> bool {
            self.desk.failed(id, &mut self.selected)
        }

        fn rows(&self, text: &str) -> Vec<&str> {
            self.desk.rows(text).iter().map(String::as_str).collect()
        }

        /// A frame with what there is now was on the screen at `at`, on the messages' clock.
        fn frame(&mut self, at: u32) {
            if let Some(change) = self.desk.unshown() {
                self.desk.shown(change, at);
            }
        }
    }

    use AskFrom::{Attached, Keyword, Typed as Alone};

    #[test]
    fn the_first_lines_wait_until_all_have_answered_what_came_along() {
        let mut b = Bench::new();
        assert!(b.wants(Attached, "love", &["a", "b"]));
        assert_eq!((b.asks.len(), b.desk.holds(), b.due()), (2, true, Some(150)), "asked at once");
        b.at = ms(20);
        assert_eq!(b.says("b", "love", false), Some(false), "one more to come");
        assert!(b.desk.holds() && b.rows("").is_empty());
        assert_eq!(b.silent("a"), Some(true), "nothing to say is an answer too");
        assert_eq!((b.desk.holds(), b.rows(""), b.selected), (false, vec!["b"], Some(0)));
        assert_eq!(b.due(), None);
    }

    #[test]
    fn at_150_ms_the_lines_are_drawn_with_what_there_is() {
        let mut b = Bench::new();
        b.wants(Attached, "love", &["a", "b", "c"]);
        b.says("c", "translate", true);
        assert!(!b.at(149) && b.desk.holds());
        assert!(b.at(150) && !b.desk.holds());
        assert_eq!((b.rows(""), b.selected, b.due()), (vec!["c"], Some(0), Some(2000)));
        // The others come on top, before what is only offered.
        assert_eq!(b.says("b", "love", false), Some(true));
        assert_eq!(b.says("a", "love", false), Some(true));
        assert_eq!((b.rows(""), b.selected), (vec!["a", "b", "c"], Some(0)));
    }

    #[test]
    fn what_is_offered_stands_after_the_answers_whenever_it_comes() {
        let mut b = Bench::new();
        b.wants(Attached, "love", &["a", "b", "c", "d", "e"]);
        b.says("a", "x", true);
        b.says("b", "x", false);
        b.at(150);
        assert_eq!(b.rows(""), ["b", "a"]);
        b.says("c", "x", true);
        assert_eq!((b.rows(""), b.selected), (vec!["b", "c", "a"], Some(0)));
        assert_eq!((b.says("d", "x", false), b.rows("")), (Some(true), vec!["d", "b", "c"]), "an answer takes the room of what is offered");
        assert_eq!((b.says("e", "x", true), b.rows("").len()), (Some(false), MAX_ROWS), "no more than there is room for");
    }

    /// The person has the last of what is offered selected: that one stays, and still is what Enter is for.
    #[test]
    fn what_the_person_selected_makes_no_room() {
        let mut b = Bench::new();
        b.wants(Attached, "love", &["a", "b", "c", "d"]);
        for id in ["a", "b", "c"] {
            b.says(id, "x", true);
        }
        b.at(150);
        b.desk.pressed(&mut b.selected);
        b.selected = Some(2);
        assert_eq!((b.says("d", "x", false), b.rows(""), b.selected), (Some(true), vec!["d", "a", "c"], Some(2)));
    }

    #[test]
    fn rows_that_go_on_are_put_in_order_by_what_they_say_now() {
        let mut b = Bench::new();
        b.wants(Alone, "love", &["a", "b"]);
        b.at(60);
        b.says("b", "x", true);
        b.says("a", "x", false);
        assert_eq!(b.rows("love"), ["a", "b"]);
        b.frame(70);
        for touched in [false, true] {
            // The other way round for this text.
            let text = if touched { "lovely" } else { "lovel" };
            let (first, second) = if touched { ("b", "a") } else { ("a", "b") };
            b.wants(Alone, text, &["a", "b"]);
            b.at(b.at.as_millis() as u64 + 60);
            if touched {
                b.desk.pressed(&mut b.selected);
            }
            assert_eq!((b.rows(text), b.selected), (vec![first, second], Some(0)));
            b.says(first, "x", true);
            assert_eq!((b.rows(text), b.selected), (vec![second, first], Some(usize::from(touched))), "one that has not said yet may still be an answer");
            assert!(b.desk.unshown().is_some(), "a frame has to show that");
            assert_eq!(b.says(second, "x", false), Some(true));
            assert_eq!(b.rows(text), [second, first]);
        }
    }

    #[test]
    fn an_answer_there_was_no_room_for_takes_the_place_of_a_row_that_goes() {
        let mut b = Bench::new();
        b.wants(Alone, "love", &["a", "b", "c", "d"]);
        b.at(60);
        for id in ["a", "b", "c"] {
            b.says(id, "x", false);
        }
        b.silent("d");
        b.wants(Alone, "lovel", &["a", "b", "c", "d"]);
        b.at(120);
        assert_eq!((b.says("d", "x", false), b.rows("lovel").len()), (Some(false), MAX_ROWS));
        for id in ["a", "b", "c"] {
            assert_eq!(b.silent(id), Some(true));
        }
        assert_eq!((b.rows("lovel"), b.selected), (vec!["d"], Some(0)));
    }

    #[test]
    fn an_answer_after_its_time_is_none_whoever_comes_first() {
        let mut b = Bench::new();
        b.wants(Alone, "love", &["a"]);
        b.at(60);
        // The window was busy, and hears of the answer before it looks at the clock.
        b.at = ms(2060);
        assert_eq!((b.says("a", "x", false), b.rows("love").len()), (Some(false), 0));
        b.wants(Alone, "lovely", &["a"]);
        b.at(2200);
        assert_eq!(b.asks.len(), 1, "nor is it asked again");
    }

    #[test]
    fn enter_is_for_what_was_seen_then_however_many_rows_came_since() {
        let mut b = Bench::new();
        b.wants(Alone, "love", &["a", "b"]);
        b.at(60);
        b.says("a", "x", false);
        b.frame(100);
        b.says("b", "x", false);
        let enter = |b: &Bench, made| b.desk.enter(made, b.selected);
        assert_eq!((enter(&b, 95), enter(&b, 105)), (Enter::Session, Enter::Row(1)));
        b.frame(110);
        assert_eq!((enter(&b, 95), enter(&b, 105), enter(&b, 111)), (Enter::Session, Enter::Row(1), Enter::Row(0)));
    }

    #[test]
    fn once_something_was_pressed_what_comes_later_leaves_the_selection() {
        let mut b = Bench::new();
        b.wants(Attached, "love", &["a", "b", "c"]);
        b.says("a", "x", false);
        b.at(150);
        // The arrow went down to the session's lines, or stays in the rows.
        for (chosen, then) in [(None, None), (Some(0), Some(1))] {
            b.desk.pressed(&mut b.selected);
            b.selected = chosen;
            let id = if chosen.is_none() { "b" } else { "c" };
            if chosen.is_some() {
                assert_eq!(b.rows("")[0], "b");
            }
            assert_eq!(b.says(id, "y", false), Some(true));
            assert_eq!((b.rows("")[0], b.selected), (id, then));
        }
    }

    #[test]
    fn a_key_during_the_wait_draws_the_lines_and_nothing_is_selected_for_the_person() {
        let mut b = Bench::new();
        b.wants(Attached, "love", &["a", "b"]);
        b.says("a", "x", false);
        assert!(b.desk.pressed(&mut b.selected) && !b.desk.holds());
        assert_eq!((b.rows(""), b.selected), (vec!["a"], None));
        assert_eq!(b.desk.enter(5, None), Enter::Nothing, "no line was seen yet");
        b.frame(10);
        assert_eq!(b.desk.enter(11, None), Enter::Session);
    }

    #[test]
    fn enter_from_before_a_row_was_seen_is_for_what_was_selected_then() {
        let mut b = Bench::new();
        b.wants(Attached, "love", &["a", "b", "c"]);
        assert_eq!(b.desk.enter(1, b.selected), Enter::Nothing, "nothing was drawn");
        assert!(b.desk.is_early(1));
        b.at(150);
        assert_eq!(b.desk.enter(151, b.selected), Enter::Nothing, "nor has a frame been since");
        b.frame(160);
        assert_eq!((b.desk.enter(160, None), b.desk.enter(161, None)), (Enter::Nothing, Enter::Session));
        // A row comes over the session's lines.
        b.says("a", "x", true);
        assert_eq!(b.selected, Some(0));
        assert_eq!(b.desk.enter(170, b.selected), Enter::Session);
        b.frame(180);
        assert_eq!((b.desk.enter(180, b.selected), b.desk.enter(181, b.selected)), (Enter::Session, Enter::Row(0)));
        assert!(b.desk.is_early(180) && !b.desk.is_early(181), "a press is where the lines were");
        // Two more over that one, with no frame in between.
        b.says("b", "x", false);
        b.says("c", "x", false);
        assert_eq!(b.rows(""), ["c", "b", "a"]);
        assert_eq!(b.desk.enter(190, b.selected), Enter::Row(2), "the one that was at the top");
        b.frame(u32::MAX);
        assert_eq!((b.desk.enter(u32::MAX - 5, b.selected), b.desk.enter(3, b.selected)), (Enter::Row(2), Enter::Row(0)), "past the end of the clock");
    }

    #[test]
    fn an_arrow_after_a_row_came_is_what_enter_goes_by() {
        let mut b = Bench::new();
        b.wants(Alone, "love", &["a", "b"]);
        b.at(60);
        b.says("a", "x", false);
        b.frame(100);
        b.says("b", "x", false);
        b.desk.pressed(&mut b.selected);
        b.selected = Some(1);
        b.desk.chose(b.selected);
        assert_eq!(b.desk.enter(105, b.selected), Enter::Row(1));
        b.desk.chose(None);
        assert_eq!(b.desk.enter(106, None), Enter::Session);
    }

    #[test]
    fn what_is_typed_is_asked_about_once_it_stands_still() {
        let mut b = Bench::new();
        b.wants(Alone, "lov", &["a"]);
        assert_eq!((b.asks.len(), b.due(), b.desk.holds()), (0, Some(60), false));
        b.at(50);
        b.wants(Alone, "love", &["a"]);
        b.at(109);
        assert_eq!((b.asks.len(), b.due()), (0, Some(110)));
        b.at(110);
        assert_eq!((b.asks.len(), b.asked("a").text.as_str()), (1, "love"));
        assert!(!b.wants(Alone, "love", &["a"]), "the same goes on");
        assert_eq!((b.asks.len(), b.rows("love").len(), b.selected), (1, 0, None), "no row before there is an answer");
        assert_eq!(b.says("a", "love", false), Some(true));
        assert_eq!((b.rows("love"), b.rows(""), b.selected), (vec!["a"], vec![], Some(0)));
    }

    #[test]
    fn an_answer_to_a_text_that_is_gone_is_passed_over() {
        let mut b = Bench::new();
        b.wants(Alone, "lov", &["a"]);
        b.at(60);
        let old = b.asked("a");
        b.wants(Alone, "love", &["a"]);
        let late = Said { run: 1, number: 1, answer: Answer { title: "lov".into(), ..Answer::default() } };
        assert_eq!(b.desk.said(old.ticket, Some(late.clone()), &mut b.selected, b.start), None);
        b.at(120);
        assert_eq!(b.desk.said(old.ticket, Some(late.clone()), &mut b.selected, b.start), None);
        assert!(b.rows("love").is_empty());
        assert_eq!(b.says("a", "love", false), Some(true));
        assert_eq!(b.desk.said(b.asked("a").ticket, Some(late), &mut b.selected, b.start), None, "one answer for each");
        assert!(b.none() && b.rows("love").is_empty() && b.selected.is_none());
        assert_eq!(b.due(), None);
    }

    #[test]
    fn a_row_stays_with_the_new_text_while_the_person_types_on() {
        let mut b = Bench::new();
        b.wants(Alone, "love", &["a"]);
        b.at(60);
        b.says("a", "love", false);
        b.frame(70);
        b.desk.typing("lovel");
        assert_eq!(b.rows("lovel"), ["a"], "before it is known what that calls for");
        // The text is forgotten with the selection ([`Plugins::text_changed`]).
        b.selected = None;
        b.wants(Alone, "lovel", &["a"]);
        let still = |b: &Bench| matches!(b.desk.row("a"), Some(Shows::Still(t)) if t == "lovel");
        assert!(still(&b) && b.selected == Some(0));
        b.at(120);
        assert!(still(&b));
        assert_eq!(b.desk.enter(125, b.selected), Enter::Row(0), "the same row for the same plug-in");
        // Nothing to say to that: the row goes, and Enter pressed on it is for nothing else.
        assert_eq!(b.silent("a"), Some(true));
        assert_eq!((b.rows("lovel").len(), b.selected), (0, None));
        assert_eq!(b.desk.enter(130, b.selected), Enter::Nothing);
        b.frame(140);
        assert_eq!(b.desk.enter(141, b.selected), Enter::Session);
        b.desk.typing("lovely");
        b.wants(Alone, "lovely", &["a"]);
        assert!(b.rows("lovely").is_empty(), "nor does it come back before it has an answer");
    }

    /// The answer is told to the window before the keys that were pressed already: the next letter, then Enter.
    #[test]
    fn a_row_nobody_has_seen_yet_does_not_get_enter_when_the_text_goes_on() {
        let mut b = Bench::new();
        b.wants(Alone, "lov", &["a"]);
        b.at(60);
        b.says("a", "lov", false);
        assert_eq!(b.desk.enter(90, b.selected), Enter::Session);
        for text in ["love", "lovel"] {
            b.desk.typing(text);
            b.wants(Alone, text, &["a"]);
            assert_eq!((b.rows(text), b.selected), (vec!["a"], Some(0)));
            assert!(b.desk.unshown().is_some(), "the frame to come is still the first with it");
            assert_eq!(b.desk.enter(90, b.selected), Enter::Session, "{text}");
        }
        // The frame came between the two, and the keys are older than that.
        b.frame(100);
        b.desk.typing("lovely");
        b.wants(Alone, "lovely", &["a"]);
        assert_eq!((b.desk.enter(95, b.selected), b.desk.enter(101, b.selected)), (Enter::Session, Enter::Row(0)));
        // Without a row there is nothing to be early for.
        b.wants(Alone, "l", &["b"]);
        assert_eq!((b.desk.unshown(), b.desk.enter(95, b.selected)), (None, Enter::Session));
    }

    #[test]
    fn what_follows_a_keyword_is_answered_in_its_row() {
        let mut b = Bench::new();
        b.selected = Some(0);
        b.wants(Keyword, "lov", &["a"]);
        b.at(60);
        assert!(b.desk.after_keyword("a", "lov").is_none(), "as it is without an answer");
        assert_eq!(b.says("a", "lov", false), Some(true));
        assert!(matches!(b.desk.after_keyword("a", " lov "), Some(Shows::Said(s)) if s.answer.title == "lov"));
        assert!(b.desk.after_keyword("a", "love").is_none(), "not under another text");
        assert!(b.rows("fy lov").is_empty() && b.desk.unshown().is_none() && b.selected == Some(0), "no row comes or goes");
        b.wants(Keyword, "love", &["a"]);
        assert!(matches!(b.desk.after_keyword("a", "love"), Some(Shows::Still("love"))));
        b.at(200);
        assert_eq!(b.silent("a"), Some(true));
        assert!(b.desk.after_keyword("a", "love").is_none() && b.selected == Some(0));
        for (text, still) in [("very well".to_string(), true), ("很".repeat(81), false)] {
            b.wants(Keyword, "well", &["a"]);
            b.at(b.at.as_millis() as u64 + 60);
            b.says("a", "well", false);
            assert!(b.wants(Keyword, &text, &["a"]));
            assert_eq!(b.desk.after_keyword("a", &text).is_some(), still, "a title has an end");
        }
    }

    #[test]
    fn one_that_fails_is_not_asked_again_before_the_next_summon() {
        let mut b = Bench::new();
        b.wants(Attached, "love", &["a", "b", "c"]);
        assert!(!b.failed("a") && b.desk.holds());
        assert_eq!(b.silent("b"), Some(false));
        b.at(150);
        assert_eq!(b.due(), Some(2000));
        b.at(1999);
        assert!(!b.desk.failed.contains("c"));
        b.at(2000);
        assert_eq!((b.desk.failed.len(), b.due()), (2, None), "no answer in 2 seconds");
        assert_eq!(b.says("c", "late", false), None);
        b.asks.clear();
        b.wants(Keyword, "love", &["a", "b", "c"]);
        b.at(2100);
        assert_eq!(b.asks.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), ["b"]);
        assert!(!b.wants(Keyword, "lover", &["a"]), "nobody left to ask");
        assert_eq!(b.due(), None);
        b.desk.see(false, true, &mut b.selected);
        b.desk.see(true, true, &mut b.selected);
        b.wants(Attached, "love", &["a"]);
        assert_eq!((b.asked("a").text.as_str(), b.desk.holds()), ("love", true));
    }

    #[test]
    fn if_all_fail_the_lines_wait_no_longer() {
        let mut b = Bench::new();
        b.wants(Attached, "love", &["a", "b"]);
        b.failed("a");
        assert!(b.failed("b") && !b.desk.holds());
        assert_eq!((b.rows("").len(), b.selected), (0, None));
        // One that has answered keeps its row, though its process is over.
        let mut b = Bench::new();
        b.wants(Attached, "love", &["a"]);
        b.says("a", "x", false);
        assert!(!b.failed("a"));
        assert_eq!((b.rows(""), b.selected), (vec!["a"], Some(0)));
    }

    #[test]
    fn one_the_store_takes_away_goes_with_its_row_and_one_that_comes_is_asked() {
        let mut b = Bench::new();
        b.wants(Attached, "love", &["a", "b"]);
        b.says("a", "x", false);
        b.says("b", "y", false);
        b.frame(5);
        assert!(b.wants(Attached, "love", &["b"]));
        assert_eq!((b.rows(""), b.selected), (vec!["b"], Some(0)));
        assert_eq!(b.desk.enter(5, b.selected), Enter::Nothing, "Enter was for the one that went");
        b.asks.clear();
        b.wants(Attached, "love", &["b", "c"]);
        assert_eq!((b.asks.len(), b.asked("c").text.as_str(), b.desk.holds()), (1, "love", false));
        assert!(b.desk.forget("b", &mut b.selected));
        assert!(b.rows("").is_empty() && b.selected.is_none());
        // While it is waited for.
        let mut b = Bench::new();
        b.wants(Attached, "love", &["a"]);
        assert!(b.desk.forget("a", &mut b.selected) && !b.desk.holds());
    }

    #[test]
    fn only_what_comes_with_the_summon_holds_the_lines() {
        let mut b = Bench::new();
        assert!(!b.none());
        b.wants(Attached, "pasted later", &["a"]);
        assert!(!b.desk.holds() && b.asks.len() == 1);
        assert_eq!(b.says("a", "x", false), Some(true));
        assert!(b.desk.see(false, true, &mut b.selected), "the window goes, and the row with it");
        assert_eq!((b.rows("").len(), b.selected, b.desk.unshown(), b.due()), (0, None, None, None));
    }

    #[test]
    fn a_process_of_no_use_ends_after_15_seconds() {
        let mut desk = Desk::default();
        let t = Instant::now();
        let is = |needed| [("a".to_string(), needed), ("b".to_string(), true)];
        assert!(desk.stand_by(&is(true), t).is_empty() && desk.due().is_none());
        assert!(desk.stand_by(&is(false), t).is_empty());
        assert_eq!(desk.due(), Some(t + STANDS_BY));
        assert!(desk.stand_by(&is(false), t + ms(14_999)).is_empty());
        // Of use again: the time starts anew.
        assert!(desk.stand_by(&is(true), t + ms(14_999)).is_empty() && desk.due().is_none());
        assert!(desk.stand_by(&is(false), t + ms(20_000)).is_empty());
        assert_eq!(desk.stand_by(&is(false), t + ms(35_000)), ["a"]);
        assert!(desk.stand_by(&[], t + ms(35_000)).is_empty() && desk.due().is_none());
    }

    #[test]
    fn the_session_says_when_nothing_else_goes_by_the_text() {
        use ft_launcher_core::session::Event;
        let (mut s, _) = shown_session();
        let mut typed = |text: &str| {
            s.handle(5, Event::TextChanged(text.into()));
            let look = Look::of(&s);
            assert!(look.visible && look.free && look.attached.is_none());
            assert_eq!(look.text, text);
            look.bare
        };
        assert!(typed("serendipity"));
        assert!(!typed("example.com"), "an address");
        assert!(!typed(r"C:\Windows"), "a path");
        assert!(!typed(ft_actions_core::registry::Named::Notes.row().display.s()), "an action by its name");
    }

    fn answering() -> Plugins {
        Plugins::new(Box::new(mock::MockRuntime::answering()), quiet())
    }

    fn look<'a>(text: &'a str, attached: Option<&'a str>) -> Look<'a> {
        Look { visible: true, free: true, text, attached, bare: true, recognized: false, sum: false }
    }

    /// Takes what the plug-ins' threads sent until `done`.
    fn until(p: &mut Plugins, done: impl Fn(&Plugins) -> bool) {
        while !done(p) {
            one(p);
        }
    }

    /// Types `text`, and is asked about it.
    fn typed(p: &mut Plugins, text: &str, now: Instant) {
        p.text_changed(text);
        p.answers_settle(&look(text, None), now);
        p.answers_settle(&look(text, None), now + STILL);
    }

    fn titles(p: &Plugins, text: &str) -> Vec<String> {
        let rows = p.rows(text, 8);
        let name = |l: SceneLine| match l {
            SceneLine::Answer { title, text, .. } => format!("{title}|{text}"),
            SceneLine::Row { name, .. } => name.text,
            other => panic!("{other:?}"),
        };
        p.lines(text, rows.shown, p.selected(false), &[]).into_iter().map(name).collect()
    }

    fn panel_says(p: &Plugins) -> String {
        let Some(Kind::Text { text, .. }) = p.open_tree().and_then(|t| t.find("input")).map(|n| &n.kind) else { return String::new() };
        text.clone()
    }

    #[test]
    fn a_text_that_came_along_is_answered_and_opened_in_one_process() {
        let mut p = answering();
        let now = Instant::now();
        assert!(p.running().is_empty(), "not before the first question");
        assert!(p.answers_settle(&look("", Some(" love\n")), now) && p.answers_hold());
        assert_eq!((p.rows("", 8), p.answers_enter(1, p.selected(false))), (Rows::default(), Enter::Nothing));
        until(&mut p, |p| !p.answers_hold());
        assert_eq!((p.rows("", 8).shown, p.selected(true)), (1, Some(0)));
        assert_eq!(titles(&p, ""), ["love|爱"]);
        assert_eq!((p.answers_verb(0, "").as_deref(), p.key_of_row(0, "")), (Some("细看"), None), "it is no row to pin");
        let t = Instant::now();
        while p.busy() {
            assert!(t.elapsed() < Duration::from_secs(5), "it holds up no update");
            std::thread::sleep(ms(5));
        }
        assert!(p.runs_for_own(mock::ID), "and the page does not say that it runs");
        let number = p.answers.row(mock::ID).map(|s| if let Shows::Said(s) = s { s.number } else { 0 });
        assert_eq!(p.open_row(0, "").as_deref(), Some("love"));
        p.settle();
        assert_eq!((panel_says(&p), number), ("输入：love（答案 1）".into(), Some(1)));
        assert!(p.opened_from_attached() && p.running().len() == 1);
        assert!(p.answers_settle(&look("", Some("love")), now), "the row goes with the panel");
        // The panel goes, and the process is there for the next.
        p.close();
        assert!(!p.opened_from_attached());
        p.answers_settle(&look("", None), now);
        assert_eq!(p.running().len(), 1);
        typed(&mut p, "love", now);
        until(&mut p, |p| p.rows("love", 8).shown == 1);
        assert_eq!((titles(&p, "love"), p.selected(false)), (vec!["love|爱".to_string()], Some(0)));
        assert!(matches!(p.answers.row(mock::ID), Some(Shows::Said(s)) if s.number == 2), "the same process");
        assert_eq!(p.open_row(0, "love").as_deref(), Some("love"));
        p.settle();
        assert!(!p.opened_from_attached());
        assert_eq!(panel_says(&p), "输入：love（答案 2）");
    }

    #[test]
    fn the_process_ends_a_while_after_the_window_is_gone() {
        let mut p = answering();
        let now = Instant::now();
        typed(&mut p, "love", now);
        until(&mut p, |p| p.rows("love", 8).shown == 1);
        let hidden = Look { visible: false, ..look("love", None) };
        assert!(p.answers_settle(&hidden, now));
        assert_eq!((p.rows("love", 8).shown, p.answers_due()), (0, Some(now + STANDS_BY)));
        p.answers_settle(&hidden, now + STANDS_BY - ms(1));
        assert_eq!(p.running().len(), 1);
        p.answers_settle(&hidden, now + STANDS_BY);
        assert!(p.running().is_empty() && p.answers_due().is_none());
        threads_end(&p, Duration::from_secs(5));
        assert_eq!(p.take_said(), Vec::<String>::new());
        // With its panel open under the hidden window it goes on.
        typed(&mut p, "love", now);
        p.open_named(mock::ID, "love");
        p.settle();
        p.answers_settle(&hidden, now);
        p.answers_settle(&hidden, now + 2 * STANDS_BY);
        assert_eq!((p.running().len(), p.answers_due()), (1, None));
        // It closed itself there: the time starts then.
        p.panel_event(PanelEvent::Component(pui::Event::Clicked { id: "close".into() }));
        p.settle();
        assert!(!p.is_open());
        p.answers_settle(&hidden, now + 3 * STANDS_BY);
        assert_eq!((p.running().len(), p.answers_due()), (1, Some(now + 4 * STANDS_BY)));
    }

    #[test]
    fn what_follows_the_keyword_is_answered_in_the_plug_ins_row() {
        let mut p = answering();
        let now = Instant::now();
        let plain = titles(&p, "mock love");
        assert_eq!(plain, ["回声（测试插件）"]);
        typed(&mut p, "mock love", now);
        assert_eq!((titles(&p, "mock love"), p.selected(false)), (plain, Some(0)));
        until(&mut p, |p| p.answers.after_keyword(mock::ID, "love").is_some());
        assert_eq!((titles(&p, "mock love"), p.rows("mock love", 8).shown, p.selected(false)), (vec!["love|爱".to_string()], 1, Some(0)));
        assert_eq!(p.open_row(0, "mock love").as_deref(), Some("love"));
        p.settle();
        assert_eq!(panel_says(&p), "输入：love（答案 1）");
        p.close();
        for alone in ["mock", "moc love", "mock "] {
            let q = p.wanted(&look(alone, None));
            assert!(q.is_none_or(|q| q.who.is_empty()), "{alone}: nothing follows the keyword, or it is none");
        }
    }

    #[test]
    fn when_the_session_has_a_match_only_what_follows_a_keyword_is_asked_about() {
        let mut runtime = mock::MockRuntime::answering();
        runtime.plugins[0].keywords.extend(["?".into(), "？".into(), "?img".into()]);
        runtime.plugins[0].amounts.push("usd".into());
        let p = Plugins::new(Box::new(runtime), quiet());
        let wanted = |text| p.wanted(&Look { bare: false, ..look(text, None) });
        for text in ["mock", " mock  ", "mock!love", "?IMG", "100usd"] {
            assert!(wanted(text).is_none(), "{text}");
        }
        for text in ["mock\u{3000}love ", "mock\tlove", "?love", " ？love ", "?img love"] {
            let w = wanted(text).unwrap();
            assert_eq!((w.from, w.text.as_str()), (Keyword, "love"), "{text}");
            assert_eq!(w.who, [mock::ID], "{text}");
        }
        assert_eq!(p.found("100usd")[0].on, MatchOn::Amount);
        assert!(wanted("100 usd").unwrap().who.is_empty());
    }

    #[test]
    fn the_plug_ins_are_not_asked_about_what_is_not_for_them() {
        let mut p = answering();
        let asked = |p: &Plugins, look: Look| p.wanted(&look).filter(|w| !w.who.is_empty()).map(|w| (w.from, w.text));
        assert_eq!(asked(&p, look(" love ", None)), Some((Alone, "love".into())));
        assert_eq!(asked(&p, look("", Some("a\nb"))), Some((Attached, "a\nb".into())));
        for not in [
            Look { bare: false, ..look("love", None) },
            Look { free: false, ..look("love", None) },
            Look { visible: false, ..look("love", None) },
            look("lo", None),
            look("爱爱爱", None),
            look("插件", None),
            look("", None),
            look("", Some(" \n")),
        ] {
            assert_eq!(asked(&p, not), None, "{:?}", not.text);
        }
        assert_eq!(asked(&p, look("", Some(&"词".repeat(2001)))), None);
        p.withdraw(mock::ID);
        assert_eq!(asked(&p, look("love", None)), None);
        let p = Plugins::new(Box::new(mock::MockRuntime::new()), quiet());
        assert_eq!(asked(&p, look("love", None)), None, "one that does not answer");
    }

    #[test]
    fn an_offer_is_a_row_as_any() {
        let mut p = answering();
        p.answers_settle(&look("", Some("offer this")), Instant::now());
        until(&mut p, |p| !p.answers_hold());
        let lines = p.lines("", 1, p.selected(false), &[pin_key(mock::ID)]);
        assert!(matches!(&lines[..], [SceneLine::Row { selected: true, name, second: Some(second), pinned: false, .. }] if name.text == "翻译" && second.text == "按 Enter 才会发送"), "{lines:?}");
    }

    #[test]
    fn a_plug_in_that_crashes_over_a_question_says_nothing_and_is_left_alone() {
        let mut p = answering();
        let now = Instant::now();
        p.answers_settle(&look("", Some("crash")), now);
        until(&mut p, |p| !p.answers_hold() && p.running().is_empty());
        assert_eq!((p.rows("", 8).shown, p.take_said()), (0, Vec::<String>::new()));
        typed(&mut p, "love", now);
        assert!(p.running().is_empty() && p.answers_due().is_none(), "not again");
        assert!(p.open_named(mock::ID, ""), "but it opens as ever");
        p.settle();
        p.close();
        p.answers_settle(&Look { visible: false, ..look("", None) }, now);
        p.answers_settle(&look("", Some("love")), now);
        until(&mut p, |p| !p.answers_hold());
        assert_eq!(titles(&p, ""), ["love|爱"], "with the next summon it is");
    }

    /// The input window as `app` drives it, with a real session, the mock and a clock of its own: every event settles the questions
    /// before the frame, and Enter and the arrows go through what was on the screen when they were made.
    struct Desktop {
        s: Session,
        p: Plugins,
        start: Instant,
        at: u64,
    }

    impl Desktop {
        /// Up with `copied` just copied.
        fn summoned(copied: Option<&str>) -> Desktop {
            use ft_launcher_core::placement::PlaceInput;
            use ft_launcher_core::session::{Attachment, Copied, Event};
            let mut d = Desktop { s: shown_session().0, p: answering(), start: Instant::now(), at: 10 };
            d.event(Event::Deactivated);
            if let Some(text) = copied {
                d.event(Event::LastCopy(Copied { age_ms: 0, content: Attachment::text(text.into()) }));
            }
            d.event(Event::Hotkey { focused: false, at: PlaceInput { pointer_monitor: 0, foreground_monitor: 0 } });
            d
        }

        fn event(&mut self, event: ft_launcher_core::session::Event) -> Vec<ft_launcher_core::session::Effect> {
            let effects = self.s.handle(self.at, event);
            self.settle(0);
            effects
        }

        /// `ms` later.
        fn settle(&mut self, ms: u64) {
            self.at += ms;
            self.p.answers_settle(&Look::of(&self.s), self.start + Duration::from_millis(self.at));
            let rows = crate::app::scene::rows_over(&self.s, &self.p, 8).shown;
            self.s.set_reserved_lines(rows);
        }

        fn types(&mut self, text: &str) {
            self.p.text_changed(text);
            self.event(ft_launcher_core::session::Event::TextChanged(text.into()));
        }

        /// What the plug-ins' threads said by the time that one row shows.
        fn answered(&mut self) {
            let text = self.s.text().to_string();
            until(&mut self.p, |p| p.rows(&text, 8).shown == 1);
            self.settle(0);
        }

        /// A frame is on the screen now.
        fn frame(&mut self) {
            if let Some(change) = self.p.answers_unshown() {
                self.p.answers_shown(change, self.at as u32);
            }
        }

        fn selected(&self) -> Option<usize> {
            self.p.selected(self.s.view().first_is_settled)
        }

        fn enter(&self, made: u64) -> Enter {
            self.p.answers_enter(made as u32, self.selected())
        }
    }

    use ft_actions_core::registry::ContentKind;
    use ft_launcher_core::session::{Action, Effect, Event, Key};

    #[test]
    fn enter_on_the_answer_to_what_was_copied_opens_it_and_one_esc_goes_back() {
        let mut d = Desktop::summoned(Some("love"));
        assert!(d.p.answers_hold() && d.enter(11) == Enter::Nothing);
        d.answered();
        d.settle(5);
        d.frame();
        assert_eq!((titles(&d.p, ""), d.enter(20)), (vec!["love|爱".to_string()], Enter::Row(0)));
        assert_eq!(d.p.open_row(0, d.s.text()).as_deref(), Some("love"));
        d.p.settle();
        assert_eq!(panel_says(&d.p), "输入：love（答案 1）");
        // `gui`'s `plugin_opened`, then its `escape_panel`.
        assert!(d.p.opened_from_attached());
        d.event(Event::Key { key: Key::Backspace, composing: false });
        assert!(d.s.visible() && d.s.attachment().is_none() && d.p.is_open());
        d.p.close();
        assert_eq!(d.event(Event::Key { key: Key::Escape, composing: false }), [Effect::Hide { restore_previous: true }]);
        assert!(d.p.rows("", 8).shown == 0 && d.p.answers_due().is_some(), "its process goes in a while");
    }

    /// 03's REQ-349: what a sum that came along comes to stays first and selected, and the answers are right under it. A sum that is
    /// typed is nobody's.
    #[test]
    fn an_answer_to_a_sum_stands_under_what_it_comes_to() {
        let mut d = Desktop::summoned(Some("20/3"));
        d.answered();
        let rows = crate::app::scene::rows_over(&d.s, &d.p, 8);
        assert_eq!((rows.shown, rows.under, d.selected(), d.s.view().selected), (1, 3, None, Some(0)));
        assert_eq!([0, 1, 2, 3, 4].map(|l| (rows.own_at(l, 0), rows.row_at(l, 0))), [(Some(0), None), (Some(1), None), (Some(2), None), (None, Some(0)), (Some(3), None)]);
        assert_eq!((rows.line_of_own(0, 0), rows.line_of_own(2, 0), rows.line_of(0, 0), rows.line_of_own(3, 0)), (0, 2, 3, 4));
        // Its first line is out of sight, then all of them.
        assert_eq!([0, 1, 2, 3].map(|l| (rows.own_at(l, 1), rows.row_at(l, 1))), [(Some(1), None), (Some(2), None), (None, Some(0)), (Some(3), None)]);
        assert_eq!((rows.row_at(0, 3), rows.own_at(1, 3), rows.line_of_own(3, 3)), (Some(0), Some(3), 1));
        d.frame();
        assert_eq!(d.enter(20), Enter::Session);
        d.p.set_selected(Some(0));
        assert_eq!((d.enter(20), d.p.open_row(0, d.s.text()).as_deref()), (Enter::Row(0), Some("20/3")));
        for text in ["20/3", "mock - 3", "24 * 3"] {
            let mut d = Desktop::summoned(None);
            d.types(text);
            assert_eq!(d.p.answers.question.is_some(), text == "mock - 3", "{text}");
        }
    }

    #[test]
    fn an_answer_that_comes_late_takes_no_key_made_before_it_was_seen() {
        let search = |d: &mut Desktop, made: u64| {
            let effects = d.event(Event::KeyMade { key: Key::Enter, composing: false, held: false, made: made as u32 });
            effects.into_iter().find_map(|e| if let Effect::Run { action: Action::Content(c), .. } = e { Some(c.kind()) } else { None })
        };
        // The window has the lines at 150 ms without it.
        let late = || {
            let mut d = Desktop::summoned(Some("love"));
            d.settle(150);
            assert!(!d.p.answers_hold() && d.p.rows("", 8).shown == 0);
            d.frame();
            assert_eq!(d.enter(170), Enter::Session);
            d.at = 180;
            d.answered();
            assert_eq!(d.selected(), Some(0));
            d
        };
        let mut d = late();
        assert_eq!(d.enter(175), Enter::Session);
        assert_eq!(search(&mut d, 175), Some(ContentKind::WebSearch), "what Enter was pressed on");
        let mut d = late();
        d.at = 190;
        d.frame();
        assert_eq!(d.enter(191), Enter::Row(0));
        // An arrow from before goes from there too.
        let mut d = late();
        d.p.answers_go_back(175, d.selected());
        d.p.answers_pressed();
        assert_eq!((d.selected(), d.enter(176)), (None, Enter::Session));
        let mut d = late();
        d.at = 190;
        d.frame();
        d.p.answers_go_back(191, d.selected());
        assert_eq!(d.selected(), Some(0));
        // One made before anything was drawn moves the session's, and the answer is there unselected.
        let mut d = Desktop::summoned(Some("love"));
        d.p.answers_go_back(11, d.selected());
        assert!(d.p.answers_pressed());
        d.settle(0);
        d.frame();
        d.at = 30;
        d.answered();
        assert_eq!(d.selected(), None);
    }

    #[test]
    fn what_an_app_goes_by_is_not_asked_about() {
        use ft_launcher_core::session::Command;
        let mut d = Desktop::summoned(None);
        d.event(Event::Command(Command::AddUserItem { path: r"D:\love.exe".into(), is_dir: false }));
        for text in ["love", "lov", "notes"] {
            d.types(text);
            d.settle(100);
            assert!(!d.s.view().rows.is_empty() || !d.s.view().actions.is_empty());
            assert!(d.p.running().is_empty() && d.p.answers_due().is_none(), "{text}");
        }
        d.types("lovely");
        assert!(d.p.running().is_empty() && d.p.answers_due().is_some(), "not before it stands still");
        d.settle(60);
        d.answered();
        assert_eq!((titles(&d.p, "lovely"), d.selected()), (vec!["lovely|爱".to_string()], Some(0)));
        d.types("love");
        assert!(d.p.answers.question.is_none() && titles(&d.p, "love").is_empty());
    }

    /// The text chose the plug-in's row before the answer to the last one goes, and that row is selected still.
    #[test]
    fn a_plug_in_found_by_the_text_is_selected_where_an_answer_was() {
        for copied in [Some("love"), None] {
            for text in ["mock", "mock ", "插件测试", "mock love"] {
                let mut d = Desktop::summoned(copied);
                if copied.is_none() {
                    d.types("love");
                    d.settle(60);
                }
                d.answered();
                d.at += 10;
                d.frame();
                assert_eq!((d.selected(), d.enter(d.at + 1)), (Some(0), Enter::Row(0)));
                d.types(text);
                assert_eq!((titles(&d.p, text), d.selected()), (vec!["回声（测试插件）".to_string()], Some(0)), "{copied:?}, then {text}");
                assert_eq!(d.enter(d.at + 1), Enter::Row(0));
                assert!(d.p.open_row(0, d.s.text()).is_some());
                assert!(!d.p.opened_from_attached());
            }
            // And nothing is, where nothing goes by it.
            let mut d = Desktop::summoned(copied);
            if copied.is_none() {
                d.types("love");
                d.settle(60);
            }
            d.answered();
            d.types("爱");
            assert_eq!((d.selected(), d.p.rows("爱", 8).shown), (None, 0));
        }
    }

    /// The box and the session have a pasted text in one line, with a blank for each character of a break: the rows go by that, and
    /// the plug-in is given the text its answer is to, or the lines where it takes them.
    #[test]
    fn a_text_pasted_with_line_breaks_opens_from_its_answer() {
        for (lines, given) in [(false, "love  letters"), (true, "love\nletters")] {
            for keyword in ["", "mock "] {
                let mut mock = mock::MockRuntime::answering();
                mock.plugins[0].lines = lines;
                let mut p = Plugins::new(Box::new(mock), quiet());
                let (text, pasted) = (format!("{keyword}love  letters "), format!("{keyword}love\nletters\n"));
                typed(&mut p, &text, Instant::now());
                until(&mut p, |p| titles(p, &text) == ["love|爱"]);
                assert_eq!(p.selected(false), Some(0));
                assert_eq!(p.open_pasted(0, &text, &pasted).as_deref().map(str::trim_end), Some(given), "{text}");
                p.settle();
                assert_eq!(panel_says(&p).replace(['\n', ' '], ""), "输入：loveletters（答案1）");
            }
        }
    }

    #[test]
    fn with_something_attached_only_that_is_asked_about() {
        let mut d = Desktop::summoned(Some("love"));
        d.answered();
        d.types("lovely");
        d.settle(100);
        assert_eq!((d.p.rows("lovely", 8).shown, d.p.answers_due()), (0, None));
        d.types("");
        d.answered();
        assert_eq!((titles(&d.p, ""), d.selected()), (vec!["love|爱".to_string()], Some(0)));
    }

    /// An address is opened, though a plug-in offers something for it too; what it knows of it is still first.
    #[test]
    fn nothing_is_offered_for_what_the_program_knows() {
        for offer in [true, false] {
            let mut b = Bench::new();
            let w = Wanted { from: Attached, text: "example.com".into(), who: vec!["a".into(), "b".into()], recognized: true, sum: false };
            b.desk.wants(Some(w), &mut b.selected, b.start);
            b.tick();
            b.says("a", "x", offer);
            b.at(150);
            let rows = if offer { vec![] } else { vec!["a"] };
            assert_eq!((b.rows(""), b.selected, b.desk.selects()), (rows, (!offer).then_some(0), !offer));
            b.says("b", "y", false);
            assert_eq!((b.rows("")[0], b.selected), ("b", Some(0)));
            b.none();
        }
        let d = Desktop::summoned(Some("example.com"));
        assert!(Look::of(&d.s).recognized);
        assert!(!Look::of(&Desktop::summoned(Some("love")).s).recognized);
    }

    /// The program may know it only once the plug-ins have said what they offer, or not know it any more.
    #[test]
    fn what_is_offered_goes_by_what_the_program_knows_now() {
        let mut b = Bench::new();
        let look = |b: &mut Bench, recognized| {
            let w = Wanted { from: Attached, text: "example.com".into(), who: vec!["a".into(), "b".into()], recognized, sum: false };
            let now = b.now();
            b.desk.wants(Some(w), &mut b.selected, now)
        };
        look(&mut b, false);
        b.tick();
        b.says("a", "x", true);
        b.at(150);
        b.frame(151);
        assert_eq!((b.rows(""), b.selected), (vec!["a"], Some(0)));
        assert!(look(&mut b, true) && !look(&mut b, true));
        assert_eq!((b.rows(""), b.selected, b.desk.enter(140, None)), (vec![], None, Enter::Nothing));
        assert_eq!(b.says("b", "y", true), Some(false), "nor one that comes now");
        assert!(b.rows("").is_empty());
        assert!(look(&mut b, false));
        assert_eq!((b.rows("").len(), b.selected), (2, Some(0)));
        // Still held back.
        let mut b = Bench::new();
        look(&mut b, false);
        b.tick();
        b.says("a", "x", true);
        look(&mut b, true);
        b.says("b", "y", false);
        assert_eq!((b.desk.holds(), b.rows(""), b.selected), (false, vec!["b"], Some(0)));
    }

    /// A program made before the questions has nothing to say to them, and one that never says a word neither. No panel, no notice.
    #[test]
    fn a_real_process_is_started_for_the_question_and_shared_with_the_settings() {
        const ANSWERS: &str = r#","settings":true,"answers":{"attached":2000,"typed":"latin"}"#;
        // Ahead of the clock its answer is timed by: on a busy computer the program may take longer to start than it has to answer.
        let now = Instant::now() + Duration::from_secs(60);
        for (name, program) in [("answers-echo", std::fs::read(echo_program()).unwrap()), ("answers-silent", silent_program())] {
            let data = temp_dir(name);
            install_kind(&data, "echo", &program, ANSWERS);
            let mut p = native(&data, Limits::default());
            p.answers_settle(&look("", Some("love")), now);
            assert!(p.answers_hold() && p.running().len() == 1);
            let echo = name == "answers-echo";
            if echo {
                polled(&mut p, |p| !p.answers_hold());
            }
            p.answers_settle(&look("", Some("love")), now + GIVES_UP);
            assert_eq!((p.answers_hold(), p.rows("", 8).shown, p.answers_due(), p.take_said()), (false, 0, None, Vec::<String>::new()));
            assert_eq!(p.answers.failed.len(), usize::from(!echo));
            let hidden = Look { visible: false, ..look("", None) };
            if echo {
                assert_eq!((p.running().len(), p.runs_for_own("echo")), (1, true));
                p.open_own("echo", false);
                let t = Instant::now();
                while !matches!(p.own_now(), Some((_, crate::centre::plugins::OwnNow::Here(_)))) {
                    assert!(t.elapsed() < Duration::from_secs(20));
                    p.poll();
                    std::thread::sleep(ms(5));
                }
                p.answers_settle(&hidden, now);
                assert_eq!((p.running().len(), p.answers_due()), (1, None), "the person looks at its settings");
                p.close_own();
            }
            p.answers_settle(&hidden, now);
            assert_eq!((p.running().len(), p.answers_due()), (1, Some(now + STANDS_BY)));
            p.answers_settle(&hidden, now + STANDS_BY);
            assert!(p.running().is_empty());
            drop(p);
            gone(&data);
        }
    }

    /// Not alone, not after a keyword, not once it was deleted, which undo takes back, and not where the next summon has the text still.
    #[test]
    fn nobody_is_asked_about_a_pasted_password() {
        for before in ["", "mock "] {
            let mut p = answering();
            let now = Instant::now();
            let asked = |p: &Plugins| p.answers.question.is_some();
            typed(&mut p, before, now);
            p.answers_keep_out();
            let secret = format!("{before}hunter");
            for text in [secret.as_str(), "", &secret] {
                typed(&mut p, text, now);
                assert!(!asked(&p), "{text:?}");
            }
            let hidden = |text| Look { visible: false, ..look(text, None) };
            p.answers_settle(&hidden(&secret), now);
            typed(&mut p, &secret, now);
            assert!(!asked(&p), "the text was kept");
            p.answers_settle(&look("", Some("love")), now);
            assert!(asked(&p), "what came along is another text");
            p.answers_settle(&hidden(""), now);
            typed(&mut p, "", now);
            typed(&mut p, "love", now);
            assert!(asked(&p));
        }
    }

    /// Nobody is told what is in none of the writing systems it named, nor what the program knows itself.
    #[test]
    fn a_text_in_a_script_a_plug_in_named_is_asked_about() {
        let mut p = answering();
        let now = Instant::now();
        for text in ["東京", "苹果树", "사랑", "食", "食べる。", "ねこ.txt"] {
            typed(&mut p, text, now);
            assert!(p.answers.question.is_none() && p.running().is_empty(), "{text}");
        }
        p.text_changed("食べる");
        p.answers_settle(&Look { bare: false, ..look("食べる", None) }, now);
        assert!(p.answers.question.is_none(), "something of the program goes by it");
        typed(&mut p, "食べる", now);
        until(&mut p, |p| p.rows("食べる", 8).shown == 1);
        assert_eq!((titles(&p, "食べる"), p.selected(false)), (vec!["食べる|吃".to_string()], Some(0)));
    }

    /// What is typed in the interface's own writing is a search: one who has it in English is not answered on every word of English,
    /// and is on one of Chinese.
    #[test]
    fn the_interface_s_own_writing_is_asked_about_after_the_keyword_alone() {
        let mut p = answering();
        let now = Instant::now();
        lang::with(Lang::En, || {
            typed(&mut p, "love", now);
            assert!(p.answers.question.is_none() && p.running().is_empty());
            typed(&mut p, "爱", now);
            until(&mut p, |p| p.rows("爱", 8).shown == 1);
            assert_eq!(titles(&p, "爱"), ["爱|love"]);
            let keyword = format!("{} love", p.runtime.plugins()[0].keywords[0]);
            typed(&mut p, &keyword, now);
            assert!(p.answers.question.is_some(), "{keyword}");
        });
    }

    #[test]
    fn a_question_waiting_behind_another_gives_way_to_the_newest() {
        let mut p = answering();
        let now = Instant::now();
        for text in ["love", "lover", "lovers"] {
            typed(&mut p, text, now);
        }
        until(&mut p, |p| matches!(p.answers.row(mock::ID), Some(Shows::Said(_))));
        assert_eq!(titles(&p, "lovers"), ["lovers|爱"]);
    }

    /// Its question goes on without it: Enter made before that was seen is for no line under the row.
    #[test]
    fn enter_for_the_only_answer_does_nothing_once_its_plug_in_went() {
        let mut p = answering();
        let now = Instant::now();
        let settle = |p: &mut Plugins| {
            p.answers_settle(&look("", Some("love")), now);
        };
        settle(&mut p);
        until(&mut p, |p| !p.answers_hold());
        p.answers_shown(p.answers_unshown().expect("a change"), 100);
        assert_eq!(p.answers_enter(120, p.selected(false)), Enter::Row(0));
        p.withdraw(mock::ID);
        settle(&mut p);
        p.withheld.clear();
        p.replace(Box::new(mock::MockRuntime::new()), HashMap::new());
        assert!(p.runtime.plugins().iter().all(|p| p.answers.is_none()));
        settle(&mut p);
        assert_eq!((p.selected(false), p.answers_enter(120, None)), (None, Enter::Nothing));
        p.answers_shown(p.answers_unshown().expect("a change"), 130);
        assert_eq!((p.answers_enter(125, None), p.answers_enter(140, None)), (Enter::Nothing, Enter::Session));
    }

    #[test]
    fn the_store_takes_the_row_and_the_process() {
        let mut p = answering();
        let now = Instant::now();
        p.answers_settle(&look("", Some("love")), now);
        until(&mut p, |p| !p.answers_hold());
        let (out, gone) = p.withdraw(mock::ID);
        assert!(gone && out.rows_changed && p.running().is_empty());
        assert_eq!((p.rows("", 8).shown, p.selected(false)), (0, None));
        p.answers_settle(&look("", Some("love")), now);
        assert!(p.running().is_empty() && !p.answers_hold());
        // The list is read again without it.
        p.withheld.clear();
        p.replace(Box::new(mock::MockRuntime::new()), HashMap::new());
        p.answers_settle(&look("", Some("love")), now);
        assert!(p.running().is_empty());
    }

    #[test]
    fn a_text_set_again_keeps_the_answers_selection() {
        let mut p = answering();
        let now = Instant::now();
        typed(&mut p, "love", now);
        until(&mut p, |p| p.rows("love", 8).shown == 1);
        // As after the plug-ins were read again.
        p.text_changed("love");
        assert_eq!((titles(&p, "love").len(), p.selected(true)), (1, Some(0)));
        p.answers_pressed();
        p.set_selected(None);
        p.text_changed("love");
        assert_eq!(p.selected(false), None, "the person went on to the session's lines");
        assert_eq!(p.runtime.plugins()[0].answers.and_then(|a| a.typed), Some(Typed::Latin));
    }
}
