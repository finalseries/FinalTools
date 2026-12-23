//! The hotkey table: what each slot has stored, and whether the system holds it for us under which id. Every path
//! that registers or releases a hotkey goes through it, so SAFE-402 is a property of one type.

use ft_common::summon::Hotkey;

use crate::hotkey::{form, FormError};
use crate::prefs::{CommandHotkey, CommandHotkeys, CommandTarget, COMMAND_HOTKEY_CAP};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Summon,
    History,
    /// A command hotkey's row (REQ-417), by the number the table gave it.
    Command(Binding),
    Plugin(u8),
}

impl Slot {
    /// The two fixed slots. Command rows come and go; [`HotkeyTable::slots`] lists every row.
    pub const ALL: [Slot; 2] = [Slot::Summon, Slot::History];

    /// Which rules can block it (PR 6): summon and history summon a window, so full-screen do-not-disturb and the
    /// do-not-summon list both do; a command row only the full-screen rule (REQ-422).
    pub fn class(self) -> Class {
        match self {
            Slot::Summon | Slot::History => Class::Summons,
            Slot::Command(_) | Slot::Plugin(_) => Class::Command,
        }
    }
}

/// Which rule can block a slot (REQ-420, REQ-422).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// Summons a window of ours: the full-screen rule and the list both block it.
    Summons,
    /// Runs a command (PR 8): only the full-screen rule blocks it (REQ-422: 指令快捷键不受名单影响).
    Command,
}

/// A command row's number: given by the table when the row is made, never 0, never reused while the table lives, so
/// a page or a press that names a row removed since names nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Binding(u32);

impl Binding {
    /// Never a row's: the page's name for the row a 新增 is recording.
    pub const NEW: Binding = Binding(0);

    pub fn get(self) -> u32 {
        self.0
    }
}

/// One command hotkey as the table holds it: its row and what it runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandRow {
    pub binding: Binding,
    pub row: Row,
    pub target: CommandTarget,
}

/// The id passed to RegisterHotKey: 0x0000 through 0xBFFF for an application, from a counter, never 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HotkeyId(u16);

impl HotkeyId {
    pub const LAST: u16 = 0xBFFF;
    pub fn get(self) -> i32 {
        i32::from(self.0)
    }

    /// WM_HOTKEY's wParam; `None` outside the range (the system's own ids are negative).
    pub fn from_message(id: i32) -> Option<HotkeyId> {
        u16::try_from(id).ok().filter(|v| (1..=HotkeyId::LAST).contains(v)).map(HotkeyId)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Form(FormError),
    /// RegisterHotKey failed: another program or the system holds it.
    Taken,
    /// Equal to what another slot has stored (REQ-416 ①): for a stored value, the first row ahead of it (summon,
    /// history, then the command rows in order); for a change, any other row.
    SameAs(Slot),
    /// PR 6: refused when it was to be registered again after it was given to the foreground program. Any refusal
    /// counts (B12, F11): another program taking it meanwhile (the owner's accepted gap 2) is the usual cause, not
    /// the only one, so no text names a cause.
    Lost,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Registered(HotkeyId),
    Unavailable(Why),
    /// PR 6: given to the foreground program (REQ-420, REQ-422); nothing is registered, nothing is wrong.
    Yielded,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    pub stored: Hotkey,
    pub status: Status,
}

impl Row {
    /// The system holds `hk` for this row now: registered, and the stored value. The page reads it at each key-down,
    /// so the recorder can mark our own press (T1).
    pub fn holds(&self, hk: Hotkey) -> bool {
        matches!(self.status, Status::Registered(_)) && self.stored == hk
    }
}

/// A failed RegisterHotKey or UnregisterHotKey: GetLastError's code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RegisterError {
    pub code: u32,
}

impl RegisterError {
    /// No id is free: every id the counter can give is held or kept aside. Not a system code.
    pub const NO_FREE_ID: RegisterError = RegisterError { code: 0 };
}

/// RegisterHotKey and UnregisterHotKey on the launcher's window; a fake in tests. Both can fail.
pub trait Registrar {
    fn register(&mut self, id: HotkeyId, hk: Hotkey) -> Result<(), RegisterError>;
    fn unregister(&mut self, id: HotkeyId) -> Result<(), RegisterError>;
}

/// Why a WM_HOTKEY is dropped before it is used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dropped {
    /// Outside 1..=0xBFFF: the system's own ids are negative.
    NotOurs(i32),
    /// No row holds the id now: released, kept aside, or posted before a change.
    Released(HotkeyId),
    /// The id is a row's, but lParam's combination is not the one that row holds.
    Mismatch { id: HotkeyId, slot: Slot },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveRefused {
    /// An outside edit was accepted after the generation the page read; `now` is the generation as it stands, for
    /// the one retry (as `appearance_apply` carries it).
    Stale { now: u64 },
    Refused,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    Form(FormError),
    SameAs(Slot),
    Taken(RegisterError),
    /// The stored value is no longer the one the page showed, or the command row is gone.
    FileChanged,
    NotSaved(SaveRefused),
    /// Already [`COMMAND_HOTKEY_CAP`] command hotkeys.
    Full,
}

/// What a row that waited on this change did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Retried {
    pub slot: Slot,
    pub status: Status,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Changed { released: Option<HotkeyId>, id: HotkeyId, retried: Option<Retried> },
    /// The combination the slot has and holds.
    Unchanged,
    /// The stored combination was unavailable and is held now.
    Recovered { id: HotkeyId },
    Refused(Refusal),
    /// After 退出: nothing is registered any more.
    Closed,
}

/// A hand edit's result (the file wins, REQ-416 ③; equal values refused as today's REQ-249).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Adopted {
    Same,
    Held { released: Option<HotkeyId>, now: Status, retried: Option<Retried> },
    RefusedSameAs(Slot),
    /// After 退出: nothing is registered any more.
    Closed,
}

/// A new command row's result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Added {
    Added { binding: Binding, id: HotkeyId },
    Refused(Refusal),
    Closed,
}

/// A command row's target changed or the row removed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edited {
    Done,
    Refused(Refusal),
    Closed,
}

/// What one reconcile did (PR 6), for the log and the notices.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reconciled {
    /// Released because the foreground blocks them now.
    pub yielded: Vec<Slot>,
    /// The release failed: the row stays registered, and the next reconcile tries again.
    pub yield_failed: Vec<(Slot, RegisterError)>,
    /// Registered again under a fresh id.
    pub returned: Vec<Slot>,
    /// Refused when registered again: now `Unavailable(Lost)`, one notice each.
    pub lost: Vec<(Slot, RegisterError)>,
    /// A `Lost` row held again at a change of foreground.
    pub recovered: Vec<Slot>,
}

impl Reconciled {
    /// Nothing was yielded, returned, lost or recovered, and no release failed.
    pub fn is_empty(&self) -> bool {
        self.yielded.is_empty() && self.yield_failed.is_empty() && self.returned.is_empty() && self.lost.is_empty() && self.recovered.is_empty()
    }
}

/// An id whose release failed for the first time, and the error the system gave (S10).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Failed {
    pub id: HotkeyId,
    pub error: RegisterError,
}

#[derive(Debug)]
pub struct HotkeyTable {
    summon: Row,
    history: Row,
    /// The command rows, in the order `preferences.json` lists them.
    commands: Vec<CommandRow>,
    plugins: std::collections::BTreeMap<u8, Row>,
    /// The last binding given.
    bindings: u32,
    /// Every row a change, a hand edit or a removal tried again since the app last asked (`take_retried`).
    retried: Vec<Retried>,
    /// What `row_mut` hands out for a command row that is not there; every caller checks first, so nothing reads it.
    spare: Row,
    /// The last id handed out.
    last: u16,
    /// Ids whose release failed: still held by us, owned by no row, never handed out again, released again at the
    /// next change and at `release_all`.
    aside: Vec<HotkeyId>,
    /// The first failure of each id put aside since the app last asked (`take_failed`), with its error, so each
    /// failure is logged once and with the system's code.
    failed: Vec<Failed>,
    /// The combinations the system refused when last asked, with its answer ([`HotkeyTable::refusal`]).
    refused: Vec<(Hotkey, RegisterError)>,
    /// Set by `release_all`: `change`, `adopt` and `retry` register nothing after it.
    closed: bool,
}

impl HotkeyTable {
    /// Registers both at start: the summon first, then the history unless it equals the summon (2026-12-06 ruling).
    /// The first ids are 1 and 2, today's HOTKEY_ID and HISTORY_HOTKEY_ID.
    pub fn start(summon: Hotkey, history: Hotkey, reg: &mut impl Registrar) -> HotkeyTable {
        let blank = Row { stored: summon, status: Status::Unavailable(Why::Taken) };
        let mut t = HotkeyTable {
            summon: blank,
            history: Row { stored: history, ..blank },
            commands: Vec::new(),
            plugins: Default::default(),
            bindings: 0,
            retried: Vec::new(),
            spare: blank,
            last: 0,
            aside: Vec::new(),
            failed: Vec::new(),
            refused: Vec::new(),
            closed: false,
        };
        t.summon.status = t.try_hold(summon, reg);
        t.history.status = if history == summon { Status::Unavailable(Why::SameAs(Slot::Summon)) } else { t.try_hold(history, reg) };
        t
    }

    /// A slot's row. A command row that is not there reads as a blank row the system refused; [`Self::has`] tells.
    pub fn row(&self, slot: Slot) -> Row {
        match slot {
            Slot::Summon => self.summon,
            Slot::History => self.history,
            Slot::Plugin(key) => self.plugins.get(&key).copied().unwrap_or(self.spare),
            Slot::Command(b) => self.command(b).map_or(self.spare, |c| c.row),
        }
    }

    fn row_mut(&mut self, slot: Slot) -> &mut Row {
        match slot {
            Slot::Summon => &mut self.summon,
            Slot::History => &mut self.history,
            Slot::Plugin(key) => self.plugins.get_mut(&key).unwrap_or(&mut self.spare),
            Slot::Command(b) => match self.commands.iter_mut().find(|c| c.binding == b) {
                Some(c) => &mut c.row,
                None => &mut self.spare,
            },
        }
    }

    /// Whether the slot has a row: always for the fixed two, for a command row while it is in the list.
    pub fn has(&self, slot: Slot) -> bool {
        match slot {
            Slot::Summon | Slot::History => true,
            Slot::Command(b) => self.command(b).is_some(),
            Slot::Plugin(key) => self.plugins.contains_key(&key),
        }
    }

    /// Every row in order: summon, history, then the command rows as listed. A row is ahead of every row after it.
    pub fn slots(&self) -> Vec<Slot> {
        Slot::ALL.into_iter().chain(self.commands.iter().map(|c| Slot::Command(c.binding))).chain(self.plugins.keys().copied().map(Slot::Plugin)).collect()
    }

    /// Activation, import or disable. Empty settings have no row and claim no combination.
    pub fn load_plugins(&mut self, keys: impl IntoIterator<Item = (u8, Hotkey)>, reg: &mut impl Registrar) {
        if self.closed {
            return;
        }
        self.release_aside(reg);
        for row in std::mem::take(&mut self.plugins).into_values() {
            if let Status::Registered(id) = row.status {
                self.release(id, reg);
            }
        }
        self.plugins.extend(keys.into_iter().map(|(key, stored)| (key, Row { stored, status: Status::Unavailable(Why::Taken) })));
        for key in self.plugins.keys().copied().collect::<Vec<_>>() {
            let slot = Slot::Plugin(key);
            let status = self.settle(slot, reg);
            self.row_mut(slot).status = status;
        }
    }

    /// A first recording and a clear have no old or new row respectively.
    pub fn edit_plugin(
        &mut self,
        key: u8,
        value: Option<Hotkey>,
        reg: &mut impl Registrar,
        save: impl FnOnce() -> Result<(), SaveRefused>,
    ) -> Edited {
        if self.closed {
            return Edited::Closed;
        }
        let slot = Slot::Plugin(key);
        self.release_aside(reg);
        let Some(new) = value else {
            if let Err(e) = save() {
                return Edited::Refused(Refusal::NotSaved(e));
            }
            if let Some(Row { status: Status::Registered(id), .. }) = self.plugins.remove(&key) {
                self.release(id, reg);
            }
            self.retry_waiting(slot, reg);
            return Edited::Done;
        };
        if self.has(slot) {
            return match self.change(slot, new, self.row(slot).stored, reg, |_| save()) {
                Outcome::Closed => Edited::Closed,
                Outcome::Refused(e) => Edited::Refused(e),
                _ => Edited::Done,
            };
        }
        if let Err(e) = form(new) {
            return Edited::Refused(Refusal::Form(e));
        }
        if let Some(other) = self.holder(new, slot) {
            return Edited::Refused(Refusal::SameAs(other));
        }
        let id = match self.register(new, reg) {
            Ok(id) => id,
            Err(e) => return Edited::Refused(Refusal::Taken(e)),
        };
        if let Err(e) = save() {
            self.release(id, reg);
            return Edited::Refused(Refusal::NotSaved(e));
        }
        self.plugins.insert(key, Row { stored: new, status: Status::Registered(id) });
        Edited::Done
    }

    /// The command rows in order.
    pub fn commands(&self) -> &[CommandRow] {
        &self.commands
    }

    pub fn command(&self, b: Binding) -> Option<&CommandRow> {
        self.commands.iter().find(|c| c.binding == b)
    }

    /// The command hotkeys as `preferences.json` holds them: the rows' stored hotkeys and targets, in order.
    pub fn command_list(&self) -> CommandHotkeys {
        let list = self.commands.iter().map(|c| CommandHotkey { hotkey: c.row.stored, target: c.target.clone() }).collect();
        CommandHotkeys::new(list).unwrap_or_default()
    }

    /// The rows tried again since the last call, for the log and the page.
    pub fn take_retried(&mut self) -> Vec<Retried> {
        std::mem::take(&mut self.retried)
    }

    /// The slot a WM_HOTKEY id belongs to; `None` for an id already released (a WM_HOTKEY posted before).
    pub fn slot_of(&self, id: HotkeyId) -> Option<Slot> {
        self.slots().into_iter().find(|s| self.row(*s).status == Status::Registered(id))
    }

    /// WM_HOTKEY checked before it is used: the id must be a row's now, and lParam's combination the one that row
    /// holds.
    pub fn pressed(&self, wparam: i32, hk: Hotkey) -> Result<Slot, Dropped> {
        let id = HotkeyId::from_message(wparam).ok_or(Dropped::NotOurs(wparam))?;
        let slot = self.slot_of(id).ok_or(Dropped::Released(id))?;
        if self.row(slot).stored != hk {
            return Err(Dropped::Mismatch { id, slot });
        }
        Ok(slot)
    }

    /// The ids kept aside because their release failed.
    pub fn aside(&self) -> &[HotkeyId] {
        &self.aside
    }

    /// The ids put aside since the last call, each with its first error, for the log. The app asks after `adopt`,
    /// after `change` whatever its outcome, and after `release_all`, where `aside().len()` is the count still held.
    pub fn take_failed(&mut self) -> Vec<Failed> {
        std::mem::take(&mut self.failed)
    }

    pub fn closed(&self) -> bool {
        self.closed
    }

    fn release(&mut self, id: HotkeyId, reg: &mut impl Registrar) {
        if let Err(error) = reg.unregister(id) {
            self.aside.push(id);
            self.failed.push(Failed { id, error });
        }
    }

    /// The ids kept aside, released again; those that fail again stay aside, not logged again.
    fn release_aside(&mut self, reg: &mut impl Registrar) {
        self.aside.retain(|id| reg.unregister(*id).is_err());
    }

    /// The other slot that has stored `hk`, held or not; the first in [`Self::slots`] order.
    pub fn holder(&self, hk: Hotkey, except: Slot) -> Option<Slot> {
        self.slots().into_iter().find(|s| *s != except && self.row(*s).stored == hk)
    }

    /// The first row ahead of `slot` that has stored `hk`: what a stored value waits on.
    fn ahead(&self, slot: Slot, hk: Hotkey) -> Option<Slot> {
        self.slots().into_iter().take_while(|s| *s != slot).find(|s| self.row(*s).stored == hk)
    }

    /// The slot a hand edit to `hk` would equal, as today's `set_launcher` and `set_history` refuse it: never for
    /// the slot's own value. A fixed slot is refused only by the other fixed slot: a command row gives way to the
    /// summon and history (D11).
    pub fn refuses(&self, slot: Slot, hk: Hotkey) -> Option<Slot> {
        if hk == self.row(slot).stored {
            return None;
        }
        match slot {
            Slot::Summon | Slot::History => Slot::ALL.into_iter().find(|s| *s != slot && self.row(*s).stored == hk),
            Slot::Command(_) | Slot::Plugin(_) => self.holder(hk, slot),
        }
    }

    /// The next id after the last, wrapping from 0xBFFF to 1, skipping ids a row holds or kept aside; `None` after
    /// a whole turn with none free.
    fn fresh_id(&mut self) -> Option<HotkeyId> {
        for _ in 0..HotkeyId::LAST {
            self.last = if self.last >= HotkeyId::LAST { 1 } else { self.last + 1 };
            let id = HotkeyId(self.last);
            if self.slot_of(id).is_none() && !self.aside.contains(&id) {
                return Some(id);
            }
        }
        None
    }

    fn register(&mut self, hk: Hotkey, reg: &mut impl Registrar) -> Result<HotkeyId, RegisterError> {
        let done = self.fresh_id().ok_or(RegisterError::NO_FREE_ID).and_then(|id| reg.register(id, hk).map(|()| id));
        self.refused.retain(|(other, _)| *other != hk);
        self.refused.extend(done.err().map(|e| (hk, e)));
        done
    }

    /// What the system said when it last refused the row's combination; `None` for a row that is not refused.
    /// [`Why::Taken`] and [`Why::Lost`] name no cause, and this is where one is read.
    pub fn refusal(&self, slot: Slot) -> Option<RegisterError> {
        let row = self.row(slot);
        let refused = matches!(row.status, Status::Unavailable(Why::Taken | Why::Lost));
        self.refused.iter().find(|(hk, _)| refused && *hk == row.stored).map(|(_, e)| *e)
    }

    fn try_hold(&mut self, hk: Hotkey, reg: &mut impl Registrar) -> Status {
        if let Err(e) = form(hk) {
            return Status::Unavailable(Why::Form(e));
        }
        match self.register(hk, reg) {
            Ok(id) => Status::Registered(id),
            Err(_) => Status::Unavailable(Why::Taken),
        }
    }

    /// What a row that is not held wants now: its form's refusal, the first row ahead with the same value, or the
    /// system's answer to a registration.
    fn settle(&mut self, slot: Slot, reg: &mut impl Registrar) -> Status {
        let stored = self.row(slot).stored;
        if let Err(e) = form(stored) {
            return Status::Unavailable(Why::Form(e));
        }
        if let Some(first) = self.ahead(slot, stored) {
            return Status::Unavailable(Why::SameAs(first));
        }
        self.try_hold(stored, reg)
    }

    /// The rows that waited because they equalled `slot`'s old value (or `slot` is gone), tried again in order now
    /// that `slot` stores another; each is recorded for `take_retried`. Returns the fixed slot among them, the one
    /// [`Outcome::Changed`] and [`Adopted::Held`] name.
    fn retry_waiting(&mut self, slot: Slot, reg: &mut impl Registrar) -> Option<Retried> {
        let mut fixed = None;
        for other in self.slots() {
            if other == slot || self.row(other).status != Status::Unavailable(Why::SameAs(slot)) {
                continue;
            }
            if self.has(slot) && self.row(other).stored == self.row(slot).stored {
                continue;
            }
            let held = self.settle(other, reg);
            self.row_mut(other).status = held;
            let r = Retried { slot: other, status: held };
            self.retried.push(r);
            if fixed.is_none() && matches!(other, Slot::Summon | Slot::History) {
                fixed = Some(r);
            }
        }
        fixed
    }

    /// D11: a fixed slot takes `hk` from every command row that stores it; each such row lets its id go and waits on
    /// `slot`, keeping its setting.
    fn take_from_commands(&mut self, slot: Slot, hk: Hotkey, reg: &mut impl Registrar) {
        let taken = self.slots().into_iter().filter(|s| s.class() == Class::Command && self.row(*s).stored == hk).collect::<Vec<_>>();
        for other in taken {
            let status = self.row(other).status;
            if let Status::Registered(id) = status {
                self.release(id, reg);
            }
            let now = Status::Unavailable(Why::SameAs(slot));
            self.row_mut(other).status = now;
            self.retried.push(Retried { slot: other, status: now });
        }
    }

    /// The page's change (REQ-415, REQ-416 ① ②, SAFE-402). `base` is the value the page showed. The new
    /// combination is registered under a fresh id before anything is saved or released; a refused save releases
    /// the new id; the old id is released last. Every refusal leaves the row as it was.
    pub fn change(
        &mut self,
        slot: Slot,
        new: Hotkey,
        base: Hotkey,
        reg: &mut impl Registrar,
        save: impl FnOnce(Hotkey) -> Result<(), SaveRefused>,
    ) -> Outcome {
        if self.closed {
            return Outcome::Closed;
        }
        self.release_aside(reg);
        if !self.has(slot) {
            return Outcome::Refused(Refusal::FileChanged);
        }
        let row = self.row(slot);
        if new == row.stored && matches!(row.status, Status::Registered(_)) {
            return Outcome::Unchanged;
        }
        if let Err(e) = form(new) {
            return Outcome::Refused(Refusal::Form(e));
        }
        if base != row.stored && new != row.stored {
            return Outcome::Refused(Refusal::FileChanged);
        }
        if let Some(other) = self.holder(new, slot) {
            return Outcome::Refused(Refusal::SameAs(other));
        }
        let id = match self.register(new, reg) {
            Ok(id) => id,
            Err(e) => return Outcome::Refused(Refusal::Taken(e)),
        };
        if new == row.stored {
            self.row_mut(slot).status = Status::Registered(id);
            return Outcome::Recovered { id };
        }
        if let Err(e) = save(new) {
            self.release(id, reg);
            return Outcome::Refused(Refusal::NotSaved(e));
        }
        let released = match row.status {
            Status::Registered(old) => {
                self.release(old, reg);
                Some(old)
            }
            Status::Unavailable(_) | Status::Yielded => None,
        };
        *self.row_mut(slot) = Row { stored: new, status: Status::Registered(id) };
        let retried = self.retry_waiting(slot, reg);
        Outcome::Changed { released, id, retried }
    }

    /// A value the file now holds (a hand edit, or the session's RegisterHotkey effect): it is stored whatever
    /// becomes of it; the old id is released once the new one is held, or when the new one cannot be. An equal
    /// value is refused and the old one stays (REQ-249 as today). The same value again changes nothing. The ids kept
    /// aside are released again first, whatever the outcome, as `change` does (sketch 2.1's next attempt).
    pub fn adopt(&mut self, slot: Slot, hk: Hotkey, reg: &mut impl Registrar) -> Adopted {
        if self.closed {
            return Adopted::Closed;
        }
        self.release_aside(reg);
        if !self.has(slot) {
            return Adopted::Same;
        }
        let row = self.row(slot);
        if hk == row.stored {
            return Adopted::Same;
        }
        if let Some(other) = self.refuses(slot, hk) {
            return Adopted::RefusedSameAs(other);
        }
        if matches!(slot, Slot::Summon | Slot::History) {
            self.take_from_commands(slot, hk, reg);
        }
        let now = self.try_hold(hk, reg);
        let released = match row.status {
            Status::Registered(old) => {
                self.release(old, reg);
                Some(old)
            }
            Status::Unavailable(_) | Status::Yielded => None,
        };
        *self.row_mut(slot) = Row { stored: hk, status: now };
        let retried = self.retry_waiting(slot, reg);
        Adopted::Held { released, now, retried }
    }

    /// Page entry or the window active again on the page: a row the system refused is tried again. `None` if the
    /// row is not waiting on the system.
    pub fn retry(&mut self, slot: Slot, reg: &mut impl Registrar) -> Option<Status> {
        let row = self.row(slot);
        if self.closed || !self.has(slot) || !matches!(row.status, Status::Unavailable(Why::Taken | Why::Lost)) {
            return None;
        }
        let held = match self.register(row.stored, reg) {
            Ok(id) => Status::Registered(id),
            Err(_) => row.status,
        };
        self.row_mut(slot).status = held;
        Some(held)
    }

    fn new_binding(&mut self) -> Binding {
        self.bindings += 1;
        Binding(self.bindings)
    }

    /// The command hotkeys the file now holds (start, and every hand edit of `preferences.json`; the file wins,
    /// REQ-416 ③). Rows are matched to the list by hotkey and target, then by hotkey alone, and keep their binding
    /// and id; a row the list no longer has lets its id go; then every row not held settles in order (its form, the
    /// first row ahead with its value, or a registration), after the rows that must give way have let go. Returns
    /// whether any row changed.
    pub fn adopt_commands(&mut self, list: &CommandHotkeys, reg: &mut impl Registrar) -> bool {
        if self.closed {
            return false;
        }
        self.release_aside(reg);
        let old = std::mem::take(&mut self.commands);
        let entries: Vec<&CommandHotkey> = list.iter().collect();
        let mut used = vec![false; old.len()];
        let mut matched: Vec<Option<usize>> = vec![None; entries.len()];
        for same_target in [true, false] {
            for (i, e) in entries.iter().enumerate() {
                if matched[i].is_some() {
                    continue;
                }
                let found = (0..old.len()).find(|&j| !used[j] && old[j].row.stored == e.hotkey && (!same_target || old[j].target == e.target));
                if let Some(j) = found {
                    used[j] = true;
                    matched[i] = Some(j);
                }
            }
        }
        let mut changed = old.len() != entries.len();
        for (j, c) in old.iter().enumerate() {
            if !used[j] {
                changed = true;
                if let Status::Registered(id) = c.row.status {
                    self.release(id, reg);
                }
            }
        }
        let mut rows = Vec::with_capacity(entries.len());
        for (i, e) in entries.iter().enumerate() {
            match matched[i] {
                Some(j) => {
                    changed |= j != i || old[j].target != e.target;
                    rows.push(CommandRow { target: e.target.clone(), ..old[j].clone() });
                }
                None => {
                    let binding = self.new_binding();
                    rows.push(CommandRow { binding, row: Row { stored: e.hotkey, status: Status::Unavailable(Why::Taken) }, target: e.target.clone() });
                }
            }
        }
        self.commands = rows;
        // Rows that must give way first, so the row ahead can take the value.
        for slot in self.slots().into_iter().filter(|s| s.class() == Class::Command) {
            let row = self.row(slot);
            if self.ahead(slot, row.stored).is_none() {
                continue;
            }
            match row.status {
                Status::Registered(id) => self.release(id, reg),
                Status::Yielded => {}
                Status::Unavailable(_) => continue,
            }
            self.row_mut(slot).status = Status::Unavailable(Why::Taken);
            changed = true;
        }
        for slot in self.slots().into_iter().filter(|s| s.class() == Class::Command) {
            let before = self.row(slot).status;
            // Held, or given to the program in front (PR 6): the guard's reconcile owns its return.
            if matches!(before, Status::Registered(_) | Status::Yielded) {
                continue;
            }
            let now = self.settle(slot, reg);
            self.row_mut(slot).status = now;
            changed |= now != before;
        }
        changed
    }

    /// 新增 (REQ-417): `hk` for `target`, registered under a fresh id before the list with the new row is saved;
    /// a refused save releases it. Refused as [`Self::change`] refuses (form, any row's value, the system), and when
    /// the list is full.
    pub fn add(
        &mut self,
        target: CommandTarget,
        hk: Hotkey,
        reg: &mut impl Registrar,
        save: impl FnOnce(CommandHotkeys) -> Result<(), SaveRefused>,
    ) -> Added {
        if self.closed {
            return Added::Closed;
        }
        self.release_aside(reg);
        if self.commands.len() >= COMMAND_HOTKEY_CAP {
            return Added::Refused(Refusal::Full);
        }
        if let Err(e) = form(hk) {
            return Added::Refused(Refusal::Form(e));
        }
        if let Some(other) = self.slots().into_iter().find(|s| self.row(*s).stored == hk) {
            return Added::Refused(Refusal::SameAs(other));
        }
        let id = match self.register(hk, reg) {
            Ok(id) => id,
            Err(e) => return Added::Refused(Refusal::Taken(e)),
        };
        let mut list: Vec<CommandHotkey> = self.command_list().iter().cloned().collect();
        list.push(CommandHotkey { hotkey: hk, target: target.clone() });
        let saved = CommandHotkeys::new(list).map_err(|_| SaveRefused::Refused).and_then(save);
        if let Err(e) = saved {
            self.release(id, reg);
            return Added::Refused(Refusal::NotSaved(e));
        }
        let binding = self.new_binding();
        self.commands.push(CommandRow { binding, row: Row { stored: hk, status: Status::Registered(id) }, target });
        Added::Added { binding, id }
    }

    /// 更改目标: the row's target, saved first; its registration is untouched.
    pub fn retarget(&mut self, b: Binding, target: CommandTarget, save: impl FnOnce(CommandHotkeys) -> Result<(), SaveRefused>) -> Edited {
        if self.closed {
            return Edited::Closed;
        }
        let Some(i) = self.commands.iter().position(|c| c.binding == b) else { return Edited::Refused(Refusal::FileChanged) };
        let mut list: Vec<CommandHotkey> = self.command_list().iter().cloned().collect();
        list[i].target = target.clone();
        if let Err(e) = CommandHotkeys::new(list).map_err(|_| SaveRefused::Refused).and_then(save) {
            return Edited::Refused(Refusal::NotSaved(e));
        }
        self.commands[i].target = target;
        Edited::Done
    }

    /// 删除: the list without the row is saved first, then the row's id is released and the rows that waited on its
    /// value are tried again.
    pub fn remove(&mut self, b: Binding, reg: &mut impl Registrar, save: impl FnOnce(CommandHotkeys) -> Result<(), SaveRefused>) -> Edited {
        if self.closed {
            return Edited::Closed;
        }
        self.release_aside(reg);
        let Some(i) = self.commands.iter().position(|c| c.binding == b) else { return Edited::Refused(Refusal::FileChanged) };
        let mut list: Vec<CommandHotkey> = self.command_list().iter().cloned().collect();
        list.remove(i);
        if let Err(e) = CommandHotkeys::new(list).map_err(|_| SaveRefused::Refused).and_then(save) {
            return Edited::Refused(Refusal::NotSaved(e));
        }
        let gone = self.commands.remove(i);
        if let Status::Registered(id) = gone.row.status {
            self.release(id, reg);
        }
        self.retry_waiting(Slot::Command(b), reg);
        Edited::Done
    }

    /// PR 6: each row as the foreground wants it now. `wants(slot)` false: a registered row is released
    /// (`Yielded`); if the release fails it stays registered and the next reconcile tries again. `wants(slot)` true:
    /// a yielded row is registered again under a fresh id, or becomes `Unavailable(Lost)`; a `Lost` row is tried
    /// again only when `fresh_front`. Form, SameAs and Taken rows are left to PR 5's paths.
    /// Ids set aside after a failed release (PR 5's change and adopt) are released again first: their combination is
    /// no row's value any more, so no foreground wants it held (limit L6 while the release keeps failing).
    pub fn reconcile(&mut self, wants: impl Fn(Slot) -> bool, fresh_front: bool, reg: &mut impl Registrar) -> Reconciled {
        let mut done = Reconciled::default();
        if self.closed {
            return done;
        }
        self.release_aside(reg);
        for slot in self.slots() {
            let row = self.row(slot);
            match (wants(slot), row.status) {
                (false, Status::Registered(id)) => match reg.unregister(id) {
                    Ok(()) => {
                        self.row_mut(slot).status = Status::Yielded;
                        done.yielded.push(slot);
                    }
                    Err(e) => done.yield_failed.push((slot, e)),
                },
                (true, Status::Yielded) => match self.register(row.stored, reg) {
                    Ok(id) => {
                        self.row_mut(slot).status = Status::Registered(id);
                        done.returned.push(slot);
                    }
                    Err(e) => {
                        self.row_mut(slot).status = Status::Unavailable(Why::Lost);
                        done.lost.push((slot, e));
                    }
                },
                (true, Status::Unavailable(Why::Lost)) if fresh_front => {
                    if let Ok(id) = self.register(row.stored, reg) {
                        self.row_mut(slot).status = Status::Registered(id);
                        done.recovered.push(slot);
                    }
                }
                _ => {}
            }
        }
        done
    }

    /// Quit: every id released (REQ-407), the ids kept aside again, and the table closed: nothing registers after
    /// it. An id whose release keeps failing stays aside and is reported (`take_failed`, `aside`), not denied.
    pub fn release_all(&mut self, reg: &mut impl Registrar) {
        self.closed = true;
        self.release_aside(reg);
        for s in self.slots() {
            if let Status::Registered(id) = self.row(s).status {
                self.release(id, reg);
                self.row_mut(s).status = Status::Unavailable(Why::Taken);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// The system as the table sees it: which (hotkey) is held by whom. `others` are held by another program.
    #[derive(Default)]
    struct FakeSystem {
        ours: BTreeMap<u16, Hotkey>,
        others: Vec<Hotkey>,
        log: Vec<String>,
        /// The next this many releases fail.
        stuck: u32,
    }

    impl FakeSystem {
        fn holds(&self, hk: Hotkey) -> bool {
            self.ours.values().any(|h| *h == hk)
        }
    }

    impl Registrar for FakeSystem {
        fn register(&mut self, id: HotkeyId, hk: Hotkey) -> Result<(), RegisterError> {
            assert!(!self.ours.contains_key(&id.0), "id {} registered twice", id.0);
            if self.others.contains(&hk) || self.holds(hk) {
                self.log.push(format!("register {} refused", id.0));
                return Err(RegisterError { code: 1409 });
            }
            self.ours.insert(id.0, hk);
            self.log.push(format!("register {}", id.0));
            Ok(())
        }
        fn unregister(&mut self, id: HotkeyId) -> Result<(), RegisterError> {
            if self.stuck > 0 {
                self.stuck -= 1;
                self.log.push(format!("unregister {} failed", id.0));
                return Err(RegisterError { code: 5 });
            }
            assert!(self.ours.remove(&id.0).is_some(), "id {} released but not held", id.0);
            self.log.push(format!("unregister {}", id.0));
            Ok(())
        }
    }

    fn k(vk: u16) -> Hotkey {
        Hotkey { ctrl: true, alt: true, shift: true, win: false, virtual_key: vk }
    }
    const F9: u16 = 0x78;
    const F11: u16 = 0x7A;
    const F13: u16 = 0x7C;
    const F14: u16 = 0x7D;
    const F15: u16 = 0x7E;

    fn started() -> (HotkeyTable, FakeSystem) {
        let mut sys = FakeSystem { others: vec![k(F15)], ..Default::default() };
        let t = HotkeyTable::start(k(F9), k(F11), &mut sys);
        (t, sys)
    }

    #[test]
    fn plugin_keys_follow_commands_and_release_independently() {
        let (mut t, mut sys) = started();
        t.load_plugins([], &mut sys);
        assert_eq!(sys.log.len(), 2);
        let keys = [0, 1, 2, 3, 4, 5].map(|i| (i, k(0x41 + u16::from(i))));
        for _ in 0..2 {
            t.load_plugins(keys, &mut sys);
            for (i, hk) in keys {
                let slot = Slot::Plugin(i);
                assert_eq!(slot.class(), Class::Command);
                let Status::Registered(id) = t.row(slot).status else { panic!() };
                assert_eq!(t.pressed(id.get(), hk), Ok(slot));
            }
            assert_eq!(t.reconcile(|s| s.class() != Class::Command, true, &mut sys).yielded.len(), 6);
            assert_eq!(t.reconcile(|_| true, true, &mut sys).returned.len(), 6);
            t.load_plugins([], &mut sys);
            assert_eq!(sys.ours.len(), 2);
            assert!(sys.holds(k(F9)) && sys.holds(k(F11)));
        }
    }

    #[test]
    fn plugin_refusals_name_the_owner_and_leave_the_previous_key_held() {
        let (mut t, mut sys) = started();
        t.load_plugins([(0, k(F15)), (1, k(F13))], &mut sys);
        assert_eq!(t.row(Slot::Plugin(0)).status, Status::Unavailable(Why::Taken));
        assert!(sys.holds(k(F13)));
        for (hk, owner) in [(F9, Slot::Summon), (F11, Slot::History), (F13, Slot::Plugin(1))] {
            assert_eq!(t.edit_plugin(2, Some(k(hk)), &mut sys, || panic!()), Edited::Refused(Refusal::SameAs(owner)));
        }
        assert!(matches!(t.edit_plugin(1, Some(k(F15)), &mut sys, || panic!()), Edited::Refused(Refusal::SameAs(_))));
        t.edit_plugin(0, None, &mut sys, || Ok(()));
        assert!(matches!(t.edit_plugin(1, Some(k(F15)), &mut sys, || panic!()), Edited::Refused(Refusal::Taken(_))));
        assert_eq!(t.edit_plugin(1, Some(k(F14)), &mut sys, || Err(SaveRefused::Refused)), Edited::Refused(Refusal::NotSaved(SaveRefused::Refused)));
        assert!(sys.holds(k(F13)) && !sys.holds(k(F14)));
        assert_eq!(t.edit_plugin(1, Some(k(F14)), &mut sys, || Ok(())), Edited::Done);
        assert!(sys.holds(k(F14)) && !sys.holds(k(F13)));
        assert_eq!(t.edit_plugin(1, None, &mut sys, || Ok(())), Edited::Done);
        assert_eq!(sys.ours.len(), 2);
    }

    /// SAFE-402 over every step: after any refused change the old value is still held under its id.
    fn assert_old_held(t: &HotkeyTable, sys: &FakeSystem, slot: Slot, old: Hotkey) {
        let Status::Registered(id) = t.row(slot).status else { panic!("{slot:?} not held") };
        assert_eq!(sys.ours.get(&id.0), Some(&old));
        assert_eq!(t.row(slot).stored, old);
    }

    #[test]
    fn a_row_holds_only_what_it_has_registered() {
        // T1: what the page reads to mark a key-down as ours. A hand edit that moves the row frees the old value.
        let (mut t, mut sys) = started();
        assert!(t.row(Slot::Summon).holds(k(F9)));
        assert!(!t.row(Slot::Summon).holds(k(F11)));
        assert!(!t.row(Slot::Summon).holds(Hotkey { shift: false, ..k(F9) }));
        t.adopt(Slot::Summon, k(F13), &mut sys);
        assert!(!t.row(Slot::Summon).holds(k(F9)), "freed by the hand edit");
        assert!(t.row(Slot::Summon).holds(k(F13)));
        let unavailable = Row { stored: k(F15), status: Status::Unavailable(Why::Taken) };
        assert!(!unavailable.holds(k(F15)), "a row the system refused holds nothing");
    }

    #[test]
    fn start_uses_ids_1_and_2() {
        let (t, _) = started();
        assert_eq!(t.row(Slot::Summon).status, Status::Registered(HotkeyId(1)));
        assert_eq!(t.row(Slot::History).status, Status::Registered(HotkeyId(2)));
    }

    #[test]
    fn a_change_registers_the_new_before_it_releases_the_old() {
        let (mut t, mut sys) = started();
        sys.log.clear();
        let out = t.change(Slot::Summon, k(F13), k(F9), &mut sys, |_| Ok(()));
        assert_eq!(out, Outcome::Changed { released: Some(HotkeyId(1)), id: HotkeyId(3), retried: None });
        assert_eq!(sys.log, ["register 3", "unregister 1"]);
        assert_eq!(t.slot_of(HotkeyId(1)), None, "a WM_HOTKEY for the old id is dropped");
        assert_eq!(t.slot_of(HotkeyId(3)), Some(Slot::Summon));
    }

    #[test]
    fn every_refusal_keeps_the_old_one_held() {
        let refusals: [(Hotkey, Hotkey, Result<(), SaveRefused>, Refusal); 6] = [
            (k(0x07), k(F9), Ok(()), Refusal::Form(FormError::NotAKey)),
            (Hotkey { ctrl: false, alt: false, shift: false, win: false, virtual_key: 0x4B }, k(F9), Ok(()), Refusal::Form(FormError::NoModifier)),
            (k(F11), k(F9), Ok(()), Refusal::SameAs(Slot::History)),
            (k(F15), k(F9), Ok(()), Refusal::Taken(RegisterError { code: 1409 })),
            (k(F13), k(F14), Ok(()), Refusal::FileChanged),
            (k(F13), k(F9), Err(SaveRefused::Refused), Refusal::NotSaved(SaveRefused::Refused)),
        ];
        for (new, base, save, want) in refusals {
            let (mut t, mut sys) = started();
            let out = t.change(Slot::Summon, new, base, &mut sys, |_| save);
            assert_eq!(out, Outcome::Refused(want));
            assert_old_held(&t, &sys, Slot::Summon, k(F9));
            assert_old_held(&t, &sys, Slot::History, k(F11));
            assert_eq!(sys.ours.len(), 2, "{want:?}: nothing left registered");
        }
    }

    #[test]
    fn a_refused_save_releases_the_new_id() {
        let (mut t, mut sys) = started();
        sys.log.clear();
        let out = t.change(Slot::History, k(F13), k(F11), &mut sys, |_| Err(SaveRefused::Stale { now: 1 }));
        assert_eq!(out, Outcome::Refused(Refusal::NotSaved(SaveRefused::Stale { now: 1 })));
        assert_eq!(sys.log, ["register 3", "unregister 3"]);
    }

    #[test]
    fn the_same_combination_is_unchanged_or_recovered() {
        let mut sys = FakeSystem { others: vec![k(F13)], ..Default::default() };
        let mut t = HotkeyTable::start(k(F13), k(F11), &mut sys);
        assert_eq!(t.row(Slot::Summon).status, Status::Unavailable(Why::Taken));
        assert_eq!(t.change(Slot::History, k(F11), k(F11), &mut sys, |_| panic!("no save")), Outcome::Unchanged);
        assert_eq!(t.retry(Slot::Summon, &mut sys), Some(Status::Unavailable(Why::Taken)));
        sys.others.clear();
        assert_eq!(t.change(Slot::Summon, k(F13), k(F13), &mut sys, |_| panic!("no save")), Outcome::Recovered { id: HotkeyId(4) });
    }

    #[test]
    fn equal_at_start_waits_for_the_summon_to_move() {
        let mut sys = FakeSystem::default();
        let mut t = HotkeyTable::start(k(F9), k(F9), &mut sys);
        assert_eq!(t.row(Slot::History).status, Status::Unavailable(Why::SameAs(Slot::Summon)));
        let out = t.change(Slot::Summon, k(F13), k(F9), &mut sys, |_| Ok(()));
        let Outcome::Changed { retried: Some(r), .. } = out else { panic!("{out:?}") };
        assert_eq!(r, Retried { slot: Slot::History, status: Status::Registered(HotkeyId(3)) });
        assert_eq!(sys.ours.len(), 2);
    }

    #[test]
    fn a_hand_edit_wins_but_an_equal_one_is_refused() {
        let (mut t, mut sys) = started();
        assert_eq!(t.adopt(Slot::Summon, k(F11), &mut sys), Adopted::RefusedSameAs(Slot::History));
        assert_old_held(&t, &sys, Slot::Summon, k(F9));
        // A bad form: the old one is released and the row says why (PR 1's ruling).
        let out = t.adopt(Slot::Summon, k(0x07), &mut sys);
        assert_eq!(out, Adopted::Held { released: Some(HotkeyId(1)), now: Status::Unavailable(Why::Form(FormError::NotAKey)), retried: None });
        assert_eq!(sys.ours.len(), 1);
        // The session's RegisterHotkey after a page change finds the value already held.
        assert_eq!(t.adopt(Slot::History, k(F11), &mut sys), Adopted::Same);
    }

    #[test]
    fn a_hand_edit_to_the_same_value_is_never_refused() {
        let mut sys = FakeSystem::default();
        let t = HotkeyTable::start(k(F9), k(F9), &mut sys);
        assert_eq!(t.refuses(Slot::Summon, k(F9)), None, "another edit of settings.json keeps the summon's value");
        assert_eq!(t.refuses(Slot::History, k(F9)), None);
        assert_eq!(t.refuses(Slot::History, k(F13)), None);
        let (t, _) = started();
        assert_eq!(t.refuses(Slot::Summon, k(F11)), Some(Slot::History));
        assert_eq!(HotkeyId::from_message(2), Some(HotkeyId(2)));
        for raw in [0, -1, -2, 0xC000, i32::MAX] {
            assert_eq!(HotkeyId::from_message(raw), None, "{raw}");
        }
    }

    #[test]
    fn ids_wrap_and_skip_ids_still_held() {
        let (mut t, mut sys) = started();
        t.last = HotkeyId::LAST - 1;
        let a = t.change(Slot::Summon, k(F13), k(F9), &mut sys, |_| Ok(()));
        assert!(matches!(a, Outcome::Changed { id: HotkeyId(0xBFFF), .. }), "{a:?}");
        let b = t.change(Slot::Summon, k(F14), k(F13), &mut sys, |_| Ok(()));
        assert!(matches!(b, Outcome::Changed { id: HotkeyId(1), .. }), "{b:?}");
        let c = t.change(Slot::Summon, k(F9), k(F14), &mut sys, |_| Ok(()));
        assert!(matches!(c, Outcome::Changed { id: HotkeyId(3), .. }), "2 is the history's: {c:?}");
    }

    #[test]
    fn quit_releases_everything() {
        let (mut t, mut sys) = started();
        t.release_all(&mut sys);
        assert!(sys.ours.is_empty());
    }

    #[test]
    fn nothing_registers_after_release_all() {
        // O's T1: the settings window can still be active on 快捷键 after 退出.
        let (mut t, mut sys) = started();
        t.release_all(&mut sys);
        sys.log.clear();
        assert_eq!(t.retry(Slot::Summon, &mut sys), None);
        assert_eq!(t.retry(Slot::History, &mut sys), None);
        assert_eq!(t.change(Slot::Summon, k(F13), k(F9), &mut sys, |_| panic!("no save")), Outcome::Closed);
        assert_eq!(t.adopt(Slot::History, k(F14), &mut sys), Adopted::Closed);
        assert!(sys.ours.is_empty() && sys.log.is_empty(), "{:?}", sys.log);
    }

    #[test]
    fn a_failed_release_is_kept_aside_and_released_later() {
        // X's release_failure, the rollback case: the new id cannot be released after a refused save.
        let (mut t, mut sys) = started();
        sys.stuck = 1;
        let out = t.change(Slot::Summon, k(F13), k(F9), &mut sys, |_| Err(SaveRefused::Stale { now: 1 }));
        assert_eq!(out, Outcome::Refused(Refusal::NotSaved(SaveRefused::Stale { now: 1 })));
        assert_eq!(t.aside(), [HotkeyId(3)]);
        assert_eq!(t.take_failed(), [Failed { id: HotkeyId(3), error: RegisterError { code: 5 } }], "logged once, with its code");
        assert_eq!(t.take_failed(), []);
        assert_eq!(t.slot_of(HotkeyId(3)), None, "its WM_HOTKEY is dropped");
        // The other row cannot take the combination we still hold: the system says taken.
        let out = t.change(Slot::History, k(F13), k(F11), &mut sys, |_| Ok(()));
        assert_eq!(out, Outcome::Changed { released: Some(HotkeyId(2)), id: HotkeyId(4), retried: None }, "released first at the next change");
        assert!(t.aside().is_empty());
        // Ids never collide over a whole turn of the counter (the fake asserts it).
        for i in 0..=u32::from(HotkeyId::LAST) {
            let _ = t.adopt(Slot::Summon, k(0x80 + (i % 2) as u16), &mut sys);
        }
        // The successful-change case, its release failing twice: the old id stays held until 退出 releases it.
        let (mut t, mut sys) = started();
        sys.stuck = 2;
        t.change(Slot::Summon, k(F13), k(F9), &mut sys, |_| Ok(()));
        assert_eq!(t.aside(), [HotkeyId(1)]);
        assert_eq!(t.change(Slot::History, k(F9), k(F11), &mut sys, |_| Ok(())), Outcome::Refused(Refusal::Taken(RegisterError { code: 1409 })), "held by us");
        assert_eq!(t.take_failed(), [Failed { id: HotkeyId(1), error: RegisterError { code: 5 } }], "a second failure is not logged again");
        t.release_all(&mut sys);
        assert!(sys.ours.is_empty(), "{:?}", sys.ours);
        assert!(t.aside().is_empty() && t.take_failed().is_empty());
    }

    /// One release of F9 fails when the summon moves to F13: id 1 is kept aside, still held by us.
    fn one_failed_release() -> (HotkeyTable, FakeSystem) {
        let (mut t, mut sys) = started();
        sys.stuck = 1;
        assert!(matches!(t.change(Slot::Summon, k(F13), k(F9), &mut sys, |_| Ok(())), Outcome::Changed { .. }));
        assert_eq!(t.aside(), [HotkeyId(1)]);
        sys.log.clear();
        (t, sys)
    }

    #[test]
    fn fix1_an_adopt_of_the_same_value_releases_the_ids_kept_aside() {
        // R6: the launcher's own echo of a saved value is a Same adopt; it is the next attempt sketch 2.1 promises.
        let (mut t, mut sys) = one_failed_release();
        assert_eq!(t.adopt(Slot::Summon, k(F13), &mut sys), Adopted::Same);
        assert_eq!(sys.log, ["unregister 1"], "id 1 released again");
        assert!(t.aside().is_empty());
        assert!(!sys.holds(k(F9)), "F9 is free");
    }

    #[test]
    fn fix1_an_adopt_refused_as_the_other_row_releases_the_ids_kept_aside() {
        let (mut t, mut sys) = one_failed_release();
        assert_eq!(t.adopt(Slot::History, k(F13), &mut sys), Adopted::RefusedSameAs(Slot::Summon));
        assert_eq!(sys.log, ["unregister 1"], "id 1 released again");
        assert!(t.aside().is_empty());
        assert_eq!(t.row(Slot::History).stored, k(F11), "the refused edit changed nothing else");
    }

    #[test]
    fn x2_failures_keep_their_error_and_close_reports_what_is_still_held() {
        // X's v2 `table` run: every release fails with code 42 from the first change on.
        let (mut t, mut sys) = started();
        sys.stuck = u32::MAX;
        let out = t.change(Slot::Summon, k(F13), k(F9), &mut sys, |_| Err(SaveRefused::Stale { now: 4 }));
        assert_eq!(out, Outcome::Refused(Refusal::NotSaved(SaveRefused::Stale { now: 4 })));
        assert_eq!(t.take_failed(), [Failed { id: HotkeyId(3), error: RegisterError { code: 5 } }], "a refusal's failure is logged too");
        let out = t.change(Slot::Summon, k(0x7F), k(F9), &mut sys, |_| Ok(()));
        assert_eq!(out, Outcome::Changed { released: Some(HotkeyId(1)), id: HotkeyId(4), retried: None });
        assert_eq!(t.pressed(1, k(F9)), Err(Dropped::Released(HotkeyId(1))), "an id kept aside is not dispatched");
        assert_eq!(t.take_failed(), [Failed { id: HotkeyId(1), error: RegisterError { code: 5 } }]);
        t.release_all(&mut sys);
        let at_close = t.take_failed();
        assert_eq!(at_close.iter().map(|f| f.id).collect::<Vec<_>>(), [HotkeyId(4), HotkeyId(2)], "first failures only: 3 and 1 were logged before");
        assert_eq!(t.aside().len(), 4, "the count still held at close, reported");
        assert_eq!(sys.ours.len(), 4);
        assert_eq!(t.change(Slot::History, k(F9), k(F11), &mut sys, |_| Ok(())), Outcome::Closed);
        assert_eq!(t.adopt(Slot::Summon, k(F9), &mut sys), Adopted::Closed);
        assert_eq!(t.retry(Slot::Summon, &mut sys), None, "nothing registers after close");
        assert!(sys.log.iter().filter(|l| l.starts_with("register")).count() == 4, "{:?}", sys.log);
    }

    #[test]
    fn a_hotkey_message_is_checked_against_the_table() {
        // X's old_message: summon moved from F9 to F13 by a hand edit, then the old WM_HOTKEY for F9 arrives.
        let (mut t, mut sys) = started();
        t.adopt(Slot::Summon, k(F13), &mut sys);
        assert_eq!(t.pressed(1, k(F9)), Err(Dropped::Released(HotkeyId(1))), "not given to a recording field");
        assert_eq!(t.pressed(3, k(F9)), Err(Dropped::Mismatch { id: HotkeyId(3), slot: Slot::Summon }));
        assert_eq!(t.pressed(3, k(F13)), Ok(Slot::Summon));
        assert_eq!(t.pressed(2, k(F11)), Ok(Slot::History));
        for raw in [-1, -2, 0, 0xC000] {
            assert_eq!(t.pressed(raw, k(F9)), Err(Dropped::NotOurs(raw)));
        }
    }

    /// A walk over many changes, refusals and hand edits: no id is ever registered twice (the fake asserts it),
    /// both slots differ in what they store, and a slot held before a refused change is held after it.
    #[test]
    fn a_long_walk_keeps_the_invariants() {
        let (mut t, mut sys) = started();
        let keys = [k(F9), k(F11), k(F13), k(F14), k(F15), k(0x07)];
        let mut seed = 0x2545_F491u32;
        for step in 0..5000 {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let slot = Slot::ALL[(seed % 2) as usize];
            let hk = keys[(seed / 2 % keys.len() as u32) as usize];
            let before = t.row(slot);
            match seed / 16 % 4 {
                0 => {
                    let _ = t.adopt(slot, hk, &mut sys);
                }
                1 => {
                    let fail = seed / 64 % 3 == 0;
                    let out = t.change(slot, hk, before.stored, &mut sys, |_| if fail { Err(SaveRefused::Refused) } else { Ok(()) });
                    if let Outcome::Refused(_) = out {
                        assert_eq!(t.row(slot), before, "step {step}");
                    }
                }
                2 => {
                    let _ = t.retry(slot, &mut sys);
                }
                _ if seed / 64 % 5 == 0 => sys.stuck = 1,
                _ => sys.others = if sys.others.is_empty() { vec![k(F15)] } else { vec![] },
            }
            assert_ne!(t.row(Slot::Summon).stored, t.row(Slot::History).stored, "step {step}");
            let held: Vec<_> = Slot::ALL.iter().filter_map(|s| match t.row(*s).status { Status::Registered(id) => Some(id.0), _ => None }).collect();
            assert_eq!(held.len() + t.aside().len(), sys.ours.len(), "step {step}: the table and the system agree");
        }
    }
}

/// PR 8's tests: command rows in the one table (REQ-417 to REQ-419, D11).
#[cfg(test)]
mod pr8_tests {
    use super::*;
    use ft_launcher_core::catalog::EntryKey;
    use std::collections::BTreeMap;

    #[derive(Default)]
    struct Fake {
        ours: BTreeMap<u16, Hotkey>,
        others: Vec<Hotkey>,
        log: Vec<String>,
        stuck: u32,
    }

    impl Registrar for Fake {
        fn register(&mut self, id: HotkeyId, hk: Hotkey) -> Result<(), RegisterError> {
            assert!(!self.ours.contains_key(&id.0), "id {} registered twice", id.0);
            if self.others.contains(&hk) || self.ours.values().any(|h| *h == hk) {
                self.log.push(format!("register {} refused", id.0));
                return Err(RegisterError { code: 1409 });
            }
            self.ours.insert(id.0, hk);
            self.log.push(format!("register {}", id.0));
            Ok(())
        }
        fn unregister(&mut self, id: HotkeyId) -> Result<(), RegisterError> {
            if self.stuck > 0 {
                self.stuck -= 1;
                return Err(RegisterError { code: 5 });
            }
            assert!(self.ours.remove(&id.0).is_some(), "id {} released but not held", id.0);
            self.log.push(format!("unregister {}", id.0));
            Ok(())
        }
    }

    fn k(vk: u16) -> Hotkey {
        Hotkey { ctrl: true, alt: true, shift: true, win: false, virtual_key: vk }
    }
    const SUMMON: u16 = 0x78;
    const HISTORY: u16 = 0x7A;

    fn target(t: &str) -> CommandTarget {
        CommandTarget::new(EntryKey::new(t)).unwrap()
    }

    fn list(rows: &[(u16, &str)]) -> CommandHotkeys {
        CommandHotkeys::new(rows.iter().map(|(vk, t)| CommandHotkey { hotkey: k(*vk), target: target(t) }).collect()).unwrap()
    }

    fn started(rows: &[(u16, &str)]) -> (HotkeyTable, Fake) {
        let mut f = Fake { others: vec![k(0x7E)], ..Fake::default() };
        let mut t = HotkeyTable::start(k(SUMMON), k(HISTORY), &mut f);
        t.adopt_commands(&list(rows), &mut f);
        (t, f)
    }

    fn status(t: &HotkeyTable, i: usize) -> Status {
        t.commands()[i].row.status
    }

    fn slot(t: &HotkeyTable, i: usize) -> Slot {
        Slot::Command(t.commands()[i].binding)
    }

    /// The table and the system agree: every held row's id is the system's, with the row's value.
    fn agree(t: &HotkeyTable, f: &Fake) {
        let mut held = 0;
        for s in t.slots() {
            if let Status::Registered(id) = t.row(s).status {
                assert_eq!(f.ours.get(&(id.get() as u16)), Some(&t.row(s).stored), "{s:?}");
                held += 1;
            }
        }
        assert_eq!(held + t.aside().len(), f.ours.len());
    }

    #[test]
    fn start_registers_the_summons_first_then_the_commands_in_order() {
        let (t, f) = started(&[(0x4C, "action|lock"), (SUMMON, "item|a"), (0x58, "item|x"), (0x4C, "item|y"), (0x7E, "item|z"), (0x07, "item|w")]);
        assert_eq!(t.row(Slot::Summon).status, Status::Registered(HotkeyId(1)));
        assert_eq!(t.row(Slot::History).status, Status::Registered(HotkeyId(2)));
        assert!(matches!(status(&t, 0), Status::Registered(_)));
        assert_eq!(status(&t, 1), Status::Unavailable(Why::SameAs(Slot::Summon)), "D11: the summon wins");
        assert!(matches!(status(&t, 2), Status::Registered(_)));
        assert_eq!(status(&t, 3), Status::Unavailable(Why::SameAs(slot(&t, 0))), "one hotkey runs one command");
        assert_eq!(status(&t, 4), Status::Unavailable(Why::Taken));
        assert_eq!(status(&t, 5), Status::Unavailable(Why::Form(FormError::NotAKey)));
        agree(&t, &f);
        // Bindings are never 0 and never repeat.
        let mut b: Vec<u32> = t.commands().iter().map(|c| c.binding.get()).collect();
        assert!(!b.contains(&0));
        b.dedup();
        assert_eq!(b.len(), 6);
        assert_eq!(t.command_list(), list(&[(0x4C, "action|lock"), (SUMMON, "item|a"), (0x58, "item|x"), (0x4C, "item|y"), (0x7E, "item|z"), (0x07, "item|w")]), "the file as written");
    }

    #[test]
    fn a_press_of_a_command_row_is_routed_to_it() {
        let (t, _) = started(&[(0x4C, "action|lock")]);
        let Status::Registered(id) = status(&t, 0) else { panic!() };
        assert_eq!(t.pressed(id.get(), k(0x4C)), Ok(slot(&t, 0)));
        assert_eq!(t.pressed(id.get(), k(0x4D)), Err(Dropped::Mismatch { id, slot: slot(&t, 0) }));
    }

    #[test]
    fn req416_a_page_change_to_another_rows_value_is_refused_and_names_it() {
        let (mut t, mut f) = started(&[(0x4C, "action|lock"), (0x58, "item|x")]);
        let lock = slot(&t, 0);
        assert_eq!(t.change(Slot::Summon, k(0x4C), k(SUMMON), &mut f, |_| panic!("no save")), Outcome::Refused(Refusal::SameAs(lock)));
        assert_eq!(t.change(slot(&t, 1), k(SUMMON), k(0x58), &mut f, |_| panic!("no save")), Outcome::Refused(Refusal::SameAs(Slot::Summon)));
        assert_eq!(t.change(slot(&t, 1), k(0x4C), k(0x58), &mut f, |_| panic!("no save")), Outcome::Refused(Refusal::SameAs(lock)));
        agree(&t, &f);
        // A change of a command row registers the new before it releases the old.
        f.log.clear();
        let x = slot(&t, 1);
        let Status::Registered(old) = t.row(x).status else { panic!() };
        let out = t.change(x, k(0x59), k(0x58), &mut f, |_| Ok(()));
        let Outcome::Changed { released: Some(r), id, .. } = out else { panic!("{out:?}") };
        assert_eq!(r, old);
        assert_eq!(f.log, [format!("register {}", id.get()), format!("unregister {}", old.get())]);
        assert_eq!(t.row(x).stored, k(0x59));
        assert_eq!(t.command_list().iter().nth(1).map(|c| c.hotkey), Some(k(0x59)));
    }

    #[test]
    fn d11_a_hand_edit_of_the_summon_takes_a_command_rows_value() {
        let (mut t, mut f) = started(&[(0x4C, "action|lock"), (0x58, "item|x")]);
        let lock = slot(&t, 0);
        let out = t.adopt(Slot::Summon, k(0x4C), &mut f);
        assert!(matches!(out, Adopted::Held { now: Status::Registered(_), .. }), "{out:?}");
        assert_eq!(t.row(lock).status, Status::Unavailable(Why::SameAs(Slot::Summon)), "kept, unregistered, marked");
        assert_eq!(t.row(lock).stored, k(0x4C), "its setting is kept");
        assert_eq!(t.take_retried(), [Retried { slot: lock, status: Status::Unavailable(Why::SameAs(Slot::Summon)) }]);
        agree(&t, &f);
        // The summon moves on: the command row is held again.
        let out = t.adopt(Slot::Summon, k(0x5A), &mut f);
        assert!(matches!(out, Adopted::Held { retried: None, .. }), "the fixed rows' report is unchanged: {out:?}");
        assert!(matches!(t.row(lock).status, Status::Registered(_)));
        assert_eq!(t.take_retried().len(), 1);
        agree(&t, &f);
        // The history takes it the same way; the two fixed slots still refuse each other.
        assert!(matches!(t.adopt(Slot::History, k(0x58), &mut f), Adopted::Held { .. }));
        assert_eq!(t.row(slot(&t, 1)).status, Status::Unavailable(Why::SameAs(Slot::History)));
        assert_eq!(t.adopt(Slot::Summon, k(0x58), &mut f), Adopted::RefusedSameAs(Slot::History));
        agree(&t, &f);
    }

    #[test]
    fn add_registers_before_it_saves_and_a_refused_save_releases() {
        let (mut t, mut f) = started(&[(0x4C, "action|lock")]);
        f.log.clear();
        let out = t.add(target("item|x"), k(0x58), &mut f, |l| {
            assert_eq!(l, list(&[(0x4C, "action|lock"), (0x58, "item|x")]), "the list with the new row");
            Err(SaveRefused::Stale { now: 7 })
        });
        assert_eq!(out, Added::Refused(Refusal::NotSaved(SaveRefused::Stale { now: 7 })));
        assert_eq!(f.log, ["register 4", "unregister 4"]);
        assert_eq!(t.commands().len(), 1);
        let out = t.add(target("item|x"), k(0x58), &mut f, |_| Ok(()));
        let Added::Added { binding, id } = out else { panic!("{out:?}") };
        assert_eq!(t.row(Slot::Command(binding)), Row { stored: k(0x58), status: Status::Registered(id) });
        assert_eq!(t.command(binding).map(|c| c.target.clone()), Some(target("item|x")));
        // Refusals: form, another row's value, the system, the cap.
        assert_eq!(t.add(target("item|y"), k(0x07), &mut f, |_| panic!()), Added::Refused(Refusal::Form(FormError::NotAKey)));
        assert_eq!(t.add(target("item|y"), k(HISTORY), &mut f, |_| panic!()), Added::Refused(Refusal::SameAs(Slot::History)));
        assert_eq!(t.add(target("item|y"), k(0x58), &mut f, |_| panic!()), Added::Refused(Refusal::SameAs(Slot::Command(binding))));
        assert_eq!(t.add(target("item|y"), k(0x7E), &mut f, |_| panic!()), Added::Refused(Refusal::Taken(RegisterError { code: 1409 })));
        agree(&t, &f);
        let full = vec![CommandHotkey { hotkey: k(0x07), target: target("item|f") }; COMMAND_HOTKEY_CAP];
        t.adopt_commands(&CommandHotkeys::new(full).unwrap(), &mut f);
        assert_eq!(t.add(target("item|y"), k(0x41), &mut f, |_| panic!()), Added::Refused(Refusal::Full));
        agree(&t, &f);
    }

    #[test]
    fn remove_saves_then_releases_and_retries_the_row_that_waited() {
        let (mut t, mut f) = started(&[(0x4C, "action|lock"), (0x4C, "item|y")]);
        let (lock, y) = (slot(&t, 0), slot(&t, 1));
        assert_eq!(t.row(y).status, Status::Unavailable(Why::SameAs(lock)));
        let Slot::Command(b) = lock else { unreachable!() };
        assert_eq!(t.remove(b, &mut f, |_| Err(SaveRefused::Refused)), Edited::Refused(Refusal::NotSaved(SaveRefused::Refused)));
        assert!(matches!(t.row(lock).status, Status::Registered(_)), "a refused save changes nothing");
        assert_eq!(t.remove(b, &mut f, |l| {
            assert_eq!(l, list(&[(0x4C, "item|y")]));
            Ok(())
        }), Edited::Done);
        assert!(!t.has(lock));
        assert!(matches!(t.row(y).status, Status::Registered(_)), "the waiting row holds it now");
        assert_eq!(t.take_retried().len(), 1);
        agree(&t, &f);
        assert_eq!(t.remove(b, &mut f, |_| panic!()), Edited::Refused(Refusal::FileChanged), "a row already gone");
        assert_eq!(t.change(lock, k(0x41), k(0x4C), &mut f, |_| panic!()), Outcome::Refused(Refusal::FileChanged));
        assert_eq!(t.retry(lock, &mut f), None);
    }

    #[test]
    fn retarget_saves_and_keeps_the_registration() {
        let (mut t, mut f) = started(&[(0x4C, "action|lock")]);
        let before = t.commands()[0].row;
        let b = t.commands()[0].binding;
        assert_eq!(t.retarget(b, target("action|sleep"), |_| Err(SaveRefused::Refused)), Edited::Refused(Refusal::NotSaved(SaveRefused::Refused)));
        assert_eq!(t.commands()[0].target, target("action|lock"));
        assert_eq!(t.retarget(b, target("action|sleep"), |l| {
            assert_eq!(l, list(&[(0x4C, "action|sleep")]));
            Ok(())
        }), Edited::Done);
        assert_eq!(t.commands()[0].row, before);
        agree(&t, &f);
        let _ = &mut f;
    }

    #[test]
    fn a_hand_edit_of_the_list_keeps_matched_rows_and_settles_the_rest() {
        let (mut t, mut f) = started(&[(0x4C, "action|lock"), (0x58, "item|x"), (0x4C, "item|y")]);
        let lock = t.commands()[0].clone();
        let x = t.commands()[1].clone();
        // The same list: nothing changes, nothing is registered or released.
        f.log.clear();
        assert!(!t.adopt_commands(&list(&[(0x4C, "action|lock"), (0x58, "item|x"), (0x4C, "item|y")]), &mut f));
        assert!(f.log.is_empty(), "{:?}", f.log);
        // x's target changed by hand, lock removed: y takes lock's value; x keeps its id.
        assert!(t.adopt_commands(&list(&[(0x58, "item|x2"), (0x4C, "item|y")]), &mut f));
        assert_eq!(t.commands()[0].binding, x.binding);
        assert_eq!(t.commands()[0].row, x.row, "matched by hotkey: same id");
        assert_eq!(t.commands()[0].target, target("item|x2"));
        assert!(matches!(t.commands()[1].row.status, Status::Registered(_)));
        assert!(!t.has(Slot::Command(lock.binding)));
        agree(&t, &f);
        // Order swapped with equal values: the first in order holds it.
        assert!(t.adopt_commands(&list(&[(0x4C, "item|z"), (0x58, "item|x2"), (0x4C, "item|y")]), &mut f));
        let z = slot(&t, 0);
        assert!(matches!(status(&t, 0), Status::Registered(_)), "{:?}", t.commands());
        assert_eq!(status(&t, 2), Status::Unavailable(Why::SameAs(z)));
        agree(&t, &f);
        // An empty list releases every command row.
        assert!(t.adopt_commands(&CommandHotkeys::default(), &mut f));
        assert_eq!(f.ours.len(), 2);
        agree(&t, &f);
    }

    #[test]
    fn a_taken_command_row_is_retried_and_released_at_quit() {
        let (mut t, mut f) = started(&[(0x7E, "item|z")]);
        let z = slot(&t, 0);
        assert_eq!(t.row(z).status, Status::Unavailable(Why::Taken));
        assert_eq!(t.retry(z, &mut f), Some(Status::Unavailable(Why::Taken)));
        f.others.clear();
        assert!(matches!(t.retry(z, &mut f), Some(Status::Registered(_))));
        t.release_all(&mut f);
        assert!(f.ours.is_empty());
        assert!(!t.adopt_commands(&list(&[(0x41, "item|q")]), &mut f), "nothing after 退出");
        assert_eq!(t.add(target("item|q"), k(0x41), &mut f, |_| panic!()), Added::Closed);
        assert!(f.ours.is_empty());
    }

    /// PR 6's reconcile moves command rows with no special case: the list blocks only summon and history, full
    /// screen blocks every row, and a hand edit of the list leaves a yielded row to the guard.
    #[test]
    fn command_rows_yield_and_return_through_reconcile() {
        let (mut t, mut f) = started(&[(0x4C, "action|lock")]);
        let lock = slot(&t, 0);
        assert_eq!(lock.class(), Class::Command);
        let r = t.reconcile(|s| s.class() == Class::Command, true, &mut f);
        assert_eq!(r.yielded, [Slot::Summon, Slot::History], "the do-not-summon list never blocks a command row");
        assert!(matches!(t.row(lock).status, Status::Registered(_)));
        let r = t.reconcile(|_| false, true, &mut f);
        assert_eq!(r.yielded, [lock], "full screen blocks it");
        assert!(t.adopt_commands(&list(&[(0x4C, "action|lock"), (0x58, "item|x")]), &mut f));
        assert_eq!(t.row(lock).status, Status::Yielded, "not registered behind the guard's back");
        let r = t.reconcile(|_| true, true, &mut f);
        assert_eq!(r.returned, [Slot::Summon, Slot::History, lock]);
        agree(&t, &f);
    }

    /// PR 5's walk with command rows: random changes, hand edits, adds, removes and list edits; the table and the
    /// system always agree, no id is registered twice (the fake asserts it), and no two rows hold one value.
    #[test]
    fn a_long_walk_with_command_rows_keeps_the_invariants() {
        let (mut t, mut f) = started(&[(0x41, "item|a"), (0x42, "item|b")]);
        let keys = [k(SUMMON), k(HISTORY), k(0x41), k(0x42), k(0x43), k(0x7E), k(0x07)];
        let mut seed = 0x9E37_79B9u32;
        for step in 0..6000 {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let hk = keys[(seed % keys.len() as u32) as usize];
            let slots = t.slots();
            let s = slots[(seed / 8) as usize % slots.len()];
            match seed / 64 % 7 {
                0 => {
                    let _ = t.change(s, hk, t.row(s).stored, &mut f, |_| if seed % 5 == 0 { Err(SaveRefused::Refused) } else { Ok(()) });
                }
                1 if matches!(s, Slot::Summon | Slot::History) => {
                    let _ = t.adopt(s, hk, &mut f);
                }
                2 => {
                    let _ = t.add(target("item|n"), hk, &mut f, |_| Ok(()));
                }
                3 => {
                    if let Slot::Command(b) = s {
                        let _ = t.remove(b, &mut f, |_| Ok(()));
                    }
                }
                4 => {
                    let n = (seed / 512 % 4) as usize;
                    let rows: Vec<(u16, &str)> = (0..n).map(|i| (keys[(seed as usize / 4096 + i) % keys.len()].virtual_key, "item|w")).collect();
                    t.adopt_commands(&list(&rows), &mut f);
                }
                5 => {
                    let _ = t.retry(s, &mut f);
                }
                _ => f.others = if f.others.is_empty() { vec![k(0x7E)] } else { vec![] },
            }
            agree(&t, &f);
            let held: Vec<Hotkey> = t.slots().into_iter().filter(|s| matches!(t.row(*s).status, Status::Registered(_))).map(|s| t.row(s).stored).collect();
            for (i, a) in held.iter().enumerate() {
                assert!(!held[i + 1..].contains(a), "step {step}: two rows hold {a:?}");
            }
            assert_ne!(t.row(Slot::Summon).stored, t.row(Slot::History).stored, "step {step}");
        }
    }
}

/// PR 6's tests of the table (ported from the design's model, sketch v4 12.1; the model had a third slot for PR 8,
/// the real table has two).
#[cfg(test)]
mod pr6_tests {
    use super::*;
    use std::collections::BTreeMap;

    #[derive(Default)]
    struct Fake {
        ours: BTreeMap<u16, Hotkey>,
        others: Vec<Hotkey>,
        stuck: u32,
        /// Every RegisterHotKey attempt, failed ones included.
        tries: Vec<Hotkey>,
        /// Every UnregisterHotKey call, failed ones included.
        releases: u32,
    }

    impl Registrar for Fake {
        fn register(&mut self, id: HotkeyId, hk: Hotkey) -> Result<(), RegisterError> {
            self.tries.push(hk);
            if self.others.contains(&hk) || self.ours.values().any(|h| *h == hk) {
                return Err(RegisterError { code: 1409 });
            }
            self.ours.insert(id.0, hk);
            Ok(())
        }
        fn unregister(&mut self, id: HotkeyId) -> Result<(), RegisterError> {
            self.releases += 1;
            if self.stuck > 0 {
                self.stuck -= 1;
                return Err(RegisterError { code: 5 });
            }
            self.ours.remove(&id.0).map(|_| ()).ok_or(RegisterError { code: 1419 })
        }
    }

    fn k(vk: u16) -> Hotkey {
        Hotkey { ctrl: true, alt: true, shift: true, win: false, virtual_key: vk }
    }

    fn started() -> (HotkeyTable, Fake) {
        let mut f = Fake::default();
        let t = HotkeyTable::start(k(0x7C), k(0x7D), &mut f);
        (t, f)
    }

    /// Sketch 12.1: PR 5's long walk with PR 6's operations added: reconciles under a random block with a fresh or a
    /// repeated foreground, a rival that takes and lets go of a combination, a stuck release. PR 5's walk
    /// (`a_long_walk_keeps_the_invariants`) stays as it is. After every step: no id is registered twice (the fake
    /// refuses a second registration of a held combination), the two slots store different values, the table and the
    /// system agree on what is held, a yielded row is not held, and a refused change leaves its row as it was.
    #[test]
    fn a_long_walk_with_reconcile_keeps_the_invariants() {
        let (mut t, mut sys) = started();
        let keys = [k(0x78), k(0x7A), k(0x7C), k(0x7D), k(0x7E), k(0x07)];
        let index = |s: Slot| Slot::ALL.iter().position(|x| *x == s).unwrap_or(0) as u32;
        let mut seed = 0x9E37_79B9u32;
        // Yielded, returned, lost, recovered: each must come up in the walk.
        let mut seen = [0u32; 4];
        for step in 0..8000 {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let slot = Slot::ALL[(seed % 2) as usize];
            let hk = keys[(seed / 2 % keys.len() as u32) as usize];
            let before = t.row(slot);
            match seed / 16 % 7 {
                0 => {
                    let _ = t.adopt(slot, hk, &mut sys);
                }
                1 => {
                    let fail = seed / 128 % 3 == 0;
                    let out = t.change(slot, hk, before.stored, &mut sys, |_| if fail { Err(SaveRefused::Refused) } else { Ok(()) });
                    if let Outcome::Refused(_) = out {
                        assert_eq!(t.row(slot), before, "step {step}: a refused change leaves its row");
                    }
                }
                2 => {
                    let _ = t.retry(slot, &mut sys);
                }
                3..=5 => {
                    let block = seed / 128 % 4;
                    let fresh = seed / 512 % 2 == 0;
                    let r = t.reconcile(|s| block & (1 << index(s)) == 0, fresh, &mut sys);
                    for s in &r.yielded {
                        assert_eq!(t.row(*s).status, Status::Yielded, "step {step}");
                    }
                    for (s, _) in &r.lost {
                        assert_eq!(t.row(*s).status, Status::Unavailable(Why::Lost), "step {step}");
                    }
                    for s in r.returned.iter().chain(&r.recovered) {
                        assert!(matches!(t.row(*s).status, Status::Registered(_)), "step {step}");
                    }
                    seen[0] += r.yielded.len() as u32;
                    seen[1] += r.returned.len() as u32;
                    seen[2] += r.lost.len() as u32;
                    seen[3] += r.recovered.len() as u32;
                }
                _ if seed / 64 % 5 == 0 => sys.stuck = 1,
                _ => sys.others = if sys.others.is_empty() { vec![hk] } else { vec![] },
            }
            assert_ne!(t.row(Slot::Summon).stored, t.row(Slot::History).stored, "step {step}");
            let held: Vec<u16> = Slot::ALL.iter().filter_map(|s| match t.row(*s).status { Status::Registered(id) => Some(id.0), _ => None }).collect();
            assert_eq!(held.len() + t.aside().len(), sys.ours.len(), "step {step}: the table and the system agree");
            for id in &held {
                assert!(sys.ours.contains_key(id), "step {step}: a held row's id is registered");
            }
        }
        assert!(seen.iter().all(|n| *n > 0), "yielded, returned, lost and recovered all came up: {seen:?}");
    }

    #[test]
    fn a_blocked_row_is_yielded_and_returns_under_a_fresh_id() {
        let (mut t, mut f) = started();
        let r = t.reconcile(|_| false, true, &mut f);
        assert_eq!(r.yielded, [Slot::Summon, Slot::History]);
        assert_eq!(t.row(Slot::Summon).status, Status::Yielded);
        assert_eq!(t.pressed(1, k(0x7C)), Err(Dropped::Released(HotkeyId(1))), "an old WM_HOTKEY of a yielded row is dropped");
        assert!(f.ours.is_empty(), "both rows released: nothing held");
        let r = t.reconcile(|_| true, true, &mut f);
        assert_eq!(r.returned, [Slot::Summon, Slot::History]);
        assert_eq!(t.row(Slot::Summon).status, Status::Registered(HotkeyId(3)), "a fresh id, never the old one");
    }

    #[test]
    fn a_release_that_fails_keeps_the_row_registered_and_is_tried_again() {
        let (mut t, mut f) = started();
        f.stuck = 1;
        let r = t.reconcile(|_| false, true, &mut f);
        assert_eq!(r.yield_failed, [(Slot::Summon, RegisterError { code: 5 })]);
        assert_eq!(t.row(Slot::Summon).status, Status::Registered(HotkeyId(1)), "never recorded as released");
        let r = t.reconcile(|_| false, false, &mut f);
        assert_eq!(r.yielded, [Slot::Summon]);
        assert!(f.ours.is_empty());
    }

    #[test]
    fn a_combination_taken_while_yielded_is_lost_then_held_again_at_a_new_foreground() {
        let (mut t, mut f) = started();
        t.reconcile(|_| false, true, &mut f);
        f.others.push(k(0x7C));
        let r = t.reconcile(|_| true, true, &mut f);
        assert_eq!(r.lost, [(Slot::Summon, RegisterError { code: 1409 })]);
        assert_eq!(t.row(Slot::Summon).status, Status::Unavailable(Why::Lost));
        assert_eq!(t.refusal(Slot::Summon), Some(RegisterError { code: 1409 }));
        f.others.clear();
        assert!(t.reconcile(|_| true, false, &mut f).is_empty(), "the same foreground: not tried again");
        assert_eq!(t.reconcile(|_| true, true, &mut f).recovered, [Slot::Summon]);
        assert!(matches!(t.row(Slot::Summon).status, Status::Registered(_)));
        assert_eq!(t.refusal(Slot::Summon), None);
    }

    /// The last answer counts, whatever the row's status says of it.
    #[test]
    fn a_refusal_is_the_systems_last_answer() {
        struct Says(u32);
        impl Registrar for Says {
            fn register(&mut self, _: HotkeyId, _: Hotkey) -> Result<(), RegisterError> {
                Err(RegisterError { code: self.0 })
            }
            fn unregister(&mut self, _: HotkeyId) -> Result<(), RegisterError> {
                Ok(())
            }
        }
        let mut t = HotkeyTable::start(k(0x7C), k(0x7C), &mut Says(8));
        assert_eq!(t.refusal(Slot::Summon), Some(RegisterError { code: 8 }));
        assert_eq!(t.refusal(Slot::History), None, "equal to the summon: the system was not asked");
        t.retry(Slot::Summon, &mut Says(1409));
        assert_eq!(t.refusal(Slot::Summon), Some(RegisterError { code: 1409 }));
    }

    #[test]
    fn a_lost_row_is_tried_once_per_reconcile() {
        // D3 of review round 2: no retry inside one reconcile (section 7: no loop).
        let (mut t, mut f) = started();
        t.reconcile(|_| false, true, &mut f);
        f.others.push(k(0x7C));
        t.reconcile(|_| true, true, &mut f);
        assert_eq!(t.row(Slot::Summon).status, Status::Unavailable(Why::Lost));
        f.tries.clear();
        assert!(t.reconcile(|_| true, true, &mut f).recovered.is_empty(), "still held by the other program");
        assert_eq!(f.tries.iter().filter(|h| **h == k(0x7C)).count(), 1, "one attempt at a fresh foreground: {:?}", f.tries);
        f.tries.clear();
        t.reconcile(|_| true, false, &mut f);
        assert!(f.tries.is_empty(), "none at the same foreground");
    }

    #[test]
    fn same_as_yielded() {
        // Review round 2, finding 7: recording a yielded row's own combination while another row stores the same
        // combination is refused as PR 5's SameAs; the row stays yielded and nothing is released.
        let mut f = Fake::default();
        let h = k(0x7C);
        let mut t = HotkeyTable::start(h, h, &mut f);
        let history = t.row(Slot::History);
        t.reconcile(|s| s != Slot::Summon, true, &mut f);
        assert_eq!(t.row(Slot::Summon).status, Status::Yielded);
        let held = f.ours.clone();
        let tries = f.tries.len();
        let releases = f.releases;
        assert_eq!(t.change(Slot::Summon, h, h, &mut f, |_| Ok(())), Outcome::Refused(Refusal::SameAs(Slot::History)));
        // Mutant "same" of review round 3: not even a transient attempt is made.
        assert_eq!((f.tries.len(), f.releases), (tries, releases), "a registrar call before the refusal");
        assert_eq!(t.row(Slot::Summon).status, Status::Yielded, "the refused change leaves the row intact");
        assert_eq!(t.row(Slot::History), history);
        assert_eq!(f.ours, held, "nothing released, nothing registered");
    }

    #[test]
    fn a_refused_change_leaves_a_yielded_row_yielded() {
        let (mut t, mut f) = started();
        t.reconcile(|_| false, true, &mut f);
        f.others.push(k(0x80));
        let before = t.row(Slot::Summon);
        assert_eq!(t.change(Slot::Summon, k(0x80), k(0x7C), &mut f, |_| Ok(())), Outcome::Refused(Refusal::Taken(RegisterError { code: 1409 })));
        assert_eq!(t.row(Slot::Summon), before);
        assert_eq!(t.change(Slot::Summon, k(0x7D), k(0x7C), &mut f, |_| Ok(())), Outcome::Refused(Refusal::SameAs(Slot::History)), "a yielded row still owns its combination");
    }

    #[test]
    fn a_change_or_a_hand_edit_of_a_yielded_row_releases_nothing() {
        let (mut t, mut f) = started();
        t.reconcile(|_| false, true, &mut f);
        let out = t.change(Slot::Summon, k(0x81), k(0x7C), &mut f, |_| Ok(()));
        assert!(matches!(out, Outcome::Changed { released: None, .. }), "{out:?}");
        let out = t.adopt(Slot::History, k(0x82), &mut f);
        assert!(matches!(out, Adopted::Held { released: None, .. }), "{out:?}");
    }

    #[test]
    fn pr5_retry_tries_a_lost_row() {
        // With nothing watched there is no evaluation at a new foreground: PR 5's retries are the way back.
        let (mut t, mut f) = started();
        t.reconcile(|_| false, true, &mut f);
        f.others.push(k(0x7C));
        t.reconcile(|_| true, true, &mut f);
        assert_eq!(t.row(Slot::Summon).status, Status::Unavailable(Why::Lost));
        f.others.clear();
        assert!(matches!(t.retry(Slot::Summon, &mut f), Some(Status::Registered(_))));
    }

    #[test]
    fn an_id_set_aside_is_released_at_the_next_reconcile() {
        let (mut t, mut f) = started();
        f.stuck = 1;
        let _ = t.adopt(Slot::Summon, k(0x81), &mut f);
        assert_eq!(t.aside(), [HotkeyId(1)]);
        t.reconcile(|_| true, false, &mut f);
        assert!(t.aside().is_empty());
        assert!(!f.ours.values().any(|h| *h == k(0x7C)), "the old combination is free again");
    }

    #[test]
    fn nothing_is_yielded_or_returned_after_close() {
        let (mut t, mut f) = started();
        t.reconcile(|s| s != Slot::Summon, true, &mut f);
        t.release_all(&mut f);
        assert!(f.ours.is_empty());
        assert!(t.reconcile(|_| true, true, &mut f).is_empty());
        assert!(f.ours.is_empty());
    }
}
