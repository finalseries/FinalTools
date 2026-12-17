//! The hotkey table: what each slot has stored, and whether the system holds it for us under which id. Every path
//! that registers or releases a hotkey goes through it, so SAFE-402 is a property of one type.

use ft_common::summon::Hotkey;

use crate::hotkey::{form, FormError};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Summon,
    History,
}

impl Slot {
    pub const ALL: [Slot; 2] = [Slot::Summon, Slot::History];

    /// Which rules can block it (PR 6): both summon a window, so full-screen do-not-disturb and the do-not-summon
    /// list both do. PR 8's command hotkeys will be `Class::Command`.
    pub fn class(self) -> Class {
        match self {
            Slot::Summon | Slot::History => Class::Summons,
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
    /// Equal to what another slot has stored (REQ-416 ①).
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
    /// The stored value is no longer the one the page showed.
    FileChanged,
    NotSaved(SaveRefused),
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
    /// The last id handed out.
    last: u16,
    /// Ids whose release failed: still held by us, owned by no row, never handed out again, released again at the
    /// next change and at `release_all`.
    aside: Vec<HotkeyId>,
    /// The first failure of each id put aside since the app last asked (`take_failed`), with its error, so each
    /// failure is logged once and with the system's code.
    failed: Vec<Failed>,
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
            last: 0,
            aside: Vec::new(),
            failed: Vec::new(),
            closed: false,
        };
        t.summon.status = t.try_hold(summon, reg);
        t.history.status = if history == summon { Status::Unavailable(Why::SameAs(Slot::Summon)) } else { t.try_hold(history, reg) };
        t
    }

    pub fn row(&self, slot: Slot) -> Row {
        match slot {
            Slot::Summon => self.summon,
            Slot::History => self.history,
        }
    }

    fn row_mut(&mut self, slot: Slot) -> &mut Row {
        match slot {
            Slot::Summon => &mut self.summon,
            Slot::History => &mut self.history,
        }
    }

    /// The slot a WM_HOTKEY id belongs to; `None` for an id already released (a WM_HOTKEY posted before).
    pub fn slot_of(&self, id: HotkeyId) -> Option<Slot> {
        Slot::ALL.into_iter().find(|s| self.row(*s).status == Status::Registered(id))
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

    /// The other slot that has stored `hk`, held or not.
    pub fn holder(&self, hk: Hotkey, except: Slot) -> Option<Slot> {
        Slot::ALL.into_iter().find(|s| *s != except && self.row(*s).stored == hk)
    }

    /// The slot a hand edit to `hk` would equal, as today's `set_launcher` and `set_history` refuse it: never for
    /// the slot's own value.
    pub fn refuses(&self, slot: Slot, hk: Hotkey) -> Option<Slot> {
        if hk == self.row(slot).stored { None } else { self.holder(hk, slot) }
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
        let id = self.fresh_id().ok_or(RegisterError::NO_FREE_ID)?;
        reg.register(id, hk).map(|()| id)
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

    /// A row that waited because it equalled `slot`'s old value, tried again now that `slot` stores another.
    fn retry_waiting(&mut self, slot: Slot, reg: &mut impl Registrar) -> Option<Retried> {
        let other = Slot::ALL.into_iter().find(|s| self.row(*s).status == Status::Unavailable(Why::SameAs(slot)))?;
        let stored = self.row(other).stored;
        if stored == self.row(slot).stored {
            return None;
        }
        let held = self.try_hold(stored, reg);
        self.row_mut(other).status = held;
        Some(Retried { slot: other, status: held })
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
        let row = self.row(slot);
        if hk == row.stored {
            return Adopted::Same;
        }
        if let Some(other) = self.refuses(slot, hk) {
            return Adopted::RefusedSameAs(other);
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
        if self.closed || !matches!(row.status, Status::Unavailable(Why::Taken | Why::Lost)) {
            return None;
        }
        let held = match self.register(row.stored, reg) {
            Ok(id) => Status::Registered(id),
            Err(_) => row.status,
        };
        self.row_mut(slot).status = held;
        Some(held)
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
        for slot in Slot::ALL {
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
        for s in Slot::ALL {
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
        f.others.clear();
        assert!(t.reconcile(|_| true, false, &mut f).is_empty(), "the same foreground: not tried again");
        assert_eq!(t.reconcile(|_| true, true, &mut f).recovered, [Slot::Summon]);
        assert!(matches!(t.row(Slot::Summon).status, Status::Registered(_)));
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
