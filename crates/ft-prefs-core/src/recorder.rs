//! The hotkey field's recorder (REQ-414), fed the key messages `settings::pre_translate` sees for the field and the
//! WM_HOTKEY the launcher's window gets while it records. No hook: what never reaches our queue is never seen.
//!
//! It keeps no set of keys seen down. Each key message comes with the modifier state that belongs to it (the window
//! side reads `GetKeyState` while it handles the message), so a key-up whose virtual key differs from its key-down, a
//! key-up that never comes, or a modifier held before the field was armed cannot wedge it. A combination is taken at
//! the first key-up after a main key went down, with the modifiers held as that main key went down. A key-up with no
//! main key seen says nothing, apart from the modifiers-only refusal: it cannot be told apart from a key pressed
//! before the field was armed, so no reason is given for it.
//!
//! It remembers no key either (T1). A key-down that is one of our own held combinations comes marked `ours`: the
//! window side reads the page's rows at each message, so a hand edit that frees a combination frees its key at the
//! next one. Such a key-down is swallowed and changes nothing, since the WM_HOTKEY is that press.
//!
//! After our own hotkey's result, when that combination has a modifier, every key message is swallowed and starts
//! nothing until a modifier's key-up leaves none held, once a key message showed all of its modifiers held, a
//! modifier's key-up showing the modifier it lets go (V1, W1). It
//! keeps no time: key messages queued before the notification are drained with those that follow. A hand edit that
//! changes a row ends the attempt (`Input::Edited`, V2), so ownership never changes under an attempt; the key message
//! in hand, if any, is consumed. Known limits are listed in the sketch's 3.1, each with its test below.

use ft_common::summon::Hotkey;

use crate::hotkey::{form, FormError};

const SHIFT: u16 = 0x10;
const CONTROL: u16 = 0x11;
const MENU: u16 = 0x12;
const TAB: u16 = 0x09;
const ENTER: u16 = 0x0D;
const ESCAPE: u16 = 0x1B;
const LWIN: u16 = 0x5B;
const RWIN: u16 = 0x5C;
/// VK_PROCESSKEY: the input method took the key. The window side maps it back first (ImmGetVirtualKey, on key-downs
/// only); one that is still this is refused as not a key.
const PROCESS_KEY: u16 = 0xE5;

/// The modifiers held for one key message, as `GetKeyState` gives them while the message is handled.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
}

impl Mods {
    pub const NONE: Mods = Mods { ctrl: false, alt: false, shift: false, win: false };

    pub fn any(self) -> bool {
        self.ctrl || self.alt || self.shift || self.win
    }

    fn of(hk: Hotkey) -> Mods {
        Mods { ctrl: hk.ctrl, alt: hk.alt, shift: hk.shift, win: hk.win }
    }

    fn with(self, vk: u16) -> Hotkey {
        Hotkey { ctrl: self.ctrl, alt: self.alt, shift: self.shift, win: self.win, virtual_key: vk }
    }

    /// One that is not Win is held.
    fn beside_win(self) -> bool {
        self.ctrl || self.alt || self.shift
    }

    /// Every modifier of `needs` is held here.
    fn covers(self, needs: Mods) -> bool {
        (self.ctrl || !needs.ctrl) && (self.alt || !needs.alt) && (self.shift || !needs.shift) && (self.win || !needs.win)
    }

    /// This state with `vk` added if it is a modifier: what a key-up of `vk` shows was held until it (W1).
    fn and_released(mut self, vk: u16) -> Mods {
        match vk {
            CONTROL | 0xA2 | 0xA3 => self.ctrl = true,
            MENU | 0xA4 | 0xA5 => self.alt = true,
            SHIFT | 0xA0 | 0xA1 => self.shift = true,
            LWIN | RWIN => self.win = true,
            _ => {}
        }
        self
    }

    /// Tab with none of these leaves the field (Q2 a).
    fn leaves(self) -> bool {
        !self.ctrl && !self.alt && !self.win
    }
}

/// Shift, Ctrl, Alt or a Windows key, generic or left and right.
pub fn is_modifier(vk: u16) -> bool {
    matches!(vk, SHIFT | CONTROL | MENU | LWIN | RWIN | 0xA0..=0xA5)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Off,
    /// Recording, no main key yet.
    Armed,
    /// Recording: a main key went down with `mods` held. `second`: another main key that went down before any key-up.
    Holding { main: u16, mods: Mods, second: Option<u16> },
    /// After a typed result, or Esc with a modifier held: the trailing key messages are swallowed so Alt's key-up
    /// never reaches DefWindowProc. `recording`: the field still records (a refusal, or the table refused the result).
    Draining { recording: bool },
    /// After our own hotkey's result whose combination has the modifiers `needs` (V1): every key message is swallowed
    /// and starts nothing, a fresh main key too. It ends at a modifier's key-up leaving none held once `shown`: a key
    /// message, the one just before the notification included, showed all of `needs` held, a modifier's key-up showing
    /// the modifier it lets go (W1). Esc ends it.
    Notified { recording: bool, needs: Mods, shown: bool },
    /// After a hand edit ended a recording (V2): every key message is swallowed while a modifier is held. It ends at a
    /// modifier's key-up leaving none held, or at a fresh key-down with none held, which is passed on. `consume`: the
    /// edit came while a key message of the field was in hand; that message is the next, and is consumed.
    Quiet { consume: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    /// A click on the field, or Enter while it has the focus and is not recording.
    Arm,
    /// `ours`: the key with these modifiers is a combination a row holds now (registered, and the stored value). Read
    /// by the window side at each message (T1).
    KeyDown { vk: u16, repeat: bool, mods: Mods, ours: bool },
    KeyUp { vk: u16, mods: Mods },
    /// WM_HOTKEY on the launcher's window while recording, already checked against the table: a combination this
    /// program holds. It is a main key going down with its modifiers, taken at once, under the typed keys' rules (S2).
    Hotkey(Hotkey),
    /// The field lost the focus, the page changed, the window was deactivated or closed, the program quits.
    Cancel,
    /// A hand edit changed a hotkey row (`Adopted::Held` only, V2). No key state is read for it. `in_hand`: a key
    /// message for the field was retrieved and not yet handed to the recorder; it is consumed. A recording ends into
    /// [`Phase::Quiet`]; anything else is left as it is.
    Edited { in_hand: bool },
}

/// Why an attempt was refused. Exactly four reasons; nothing is said for a key-up with no main key seen (S1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// A modifier went up, leaving none held, and no main key went down.
    ModifiersOnly,
    /// The same, and the modifier was Win alone: the summon has a switch for it (REQ-414, REQ-440).
    WinAlone,
    /// The combination as pressed is not of the form; `pressed` names the key the person pressed.
    Form { error: FormError, pressed: Hotkey },
    /// A second main key went down before any key-up, or our own hotkey for a different key arrived while a main key
    /// was held (Q8 a).
    TwoMainKeys,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Not the recorder's: the message goes where it goes today.
    Pass,
    /// Eaten: no TranslateMessage, no dialog manager, no DispatchMessage.
    Swallow,
    /// Recording starts, or starts over.
    Armed,
    /// Tab or Shift+Tab: recording ends. For a key message the dialog manager gets the same message and the focus
    /// moves; for our own hotkey there is no message to hand on, and the focus stays.
    Leave,
    /// Esc, or a Cancel while recording: the value is kept and nothing is said.
    Cancelled,
    /// Said on the reason line; the field keeps recording (Q1 a).
    Refused(Refused),
    /// For the table. The page calls `rearm` if the table refuses it.
    Recorded(Hotkey),
}

/// One phase, the modifier state of the last key message (for V1's `shown`), and whether a modifier other than Win was held
/// at any time since none was (for [`Refused::WinAlone`]): no key is remembered from one message to the next (T1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Recorder {
    phase: Phase,
    last: Mods,
    beside_win: bool,
}

impl Default for Recorder {
    fn default() -> Self {
        Recorder::OFF
    }
}

impl Recorder {
    pub const OFF: Recorder = Recorder { phase: Phase::Off, last: Mods::NONE, beside_win: false };

    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// A field records: it accepts WM_HOTKEY and shows the prompt.
    pub fn recording(&self) -> bool {
        matches!(
            self.phase,
            Phase::Armed | Phase::Holding { .. } | Phase::Draining { recording: true } | Phase::Notified { recording: true, .. }
        )
    }

    /// Key messages are still the recorder's: recording, or draining after a result or a hand edit.
    pub fn swallowing(&self) -> bool {
        self.phase != Phase::Off
    }

    /// The table refused what was recorded: the field records again.
    pub fn rearm(&mut self) {
        self.phase = match self.phase {
            Phase::Draining { .. } => Phase::Draining { recording: true },
            Phase::Notified { needs, shown, .. } => Phase::Notified { recording: true, needs, shown },
            _ => Phase::Armed,
        };
    }

    /// Where a typed result leaves the recorder: draining while a modifier is held, else at once recording or off.
    fn after(&mut self, recording: bool, held: Mods) {
        self.phase = match (held.any(), recording) {
            (true, _) => Phase::Draining { recording },
            (false, true) => Phase::Armed,
            (false, false) => Phase::Off,
        };
    }

    /// The attempt's result for `pressed`; `two`: a second main key went down.
    fn take(pressed: Hotkey, two: bool) -> Step {
        if two {
            Step::Refused(Refused::TwoMainKeys)
        } else if pressed.virtual_key == PROCESS_KEY {
            Step::Refused(Refused::Form { error: FormError::NotAKey, pressed })
        } else {
            match form(pressed) {
                Ok(_) => Step::Recorded(pressed),
                Err(error) => Step::Refused(Refused::Form { error, pressed }),
            }
        }
    }

    pub fn step(&mut self, input: Input) -> Step {
        let recording = self.recording();
        if let Input::KeyDown { vk, mods, .. } | Input::KeyUp { vk, mods } = input {
            // This message's own modifier with those it says are held.
            self.beside_win = (self.last.any() && self.beside_win) || mods.and_released(vk).beside_win();
            self.last = mods;
            if let Phase::Notified { recording, needs, shown: false } = self.phase {
                // W1: a modifier's key-up shows that modifier, down until this message; the drain still ends on the
                // state the message carries.
                let seen = match input {
                    Input::KeyUp { vk, .. } => mods.and_released(vk),
                    _ => mods,
                };
                self.phase = Phase::Notified { recording, needs, shown: seen.covers(needs) };
            }
        }
        match (self.phase, input) {
            // A click or Enter starts the attempt over, whatever was held.
            (_, Input::Arm) => {
                *self = Recorder { phase: Phase::Armed, last: Mods::NONE, beside_win: false };
                Step::Armed
            }
            (_, Input::Cancel) => {
                *self = Recorder::OFF;
                if recording { Step::Cancelled } else { Step::Pass }
            }
            (Phase::Off, _) => Step::Pass,
            // V2: a hand edit ends a recording before the key in hand, if any, is classified; that key is consumed.
            (_, Input::Edited { in_hand }) => {
                if !recording {
                    return Step::Pass;
                }
                self.phase = Phase::Quiet { consume: in_hand };
                Step::Cancelled
            }
            (Phase::Quiet { consume }, input) => self.quiet(consume, input),
            (Phase::Draining { recording: false } | Phase::Notified { recording: false, .. }, Input::Hotkey(_)) => Step::Pass,
            (phase, Input::Hotkey(hk)) => self.hotkey(phase, hk),
            (Phase::Notified { recording, .. }, input) => self.notified(recording, input),
            // A repeat, or a key-down of our own held combination: the WM_HOTKEY is that press, whichever of the
            // two comes first, so the key-down changes nothing (T1). Esc and Tab too.
            (_, Input::KeyDown { repeat: true, .. } | Input::KeyDown { ours: true, .. }) => Step::Swallow,
            (phase, Input::KeyDown { vk, mods, .. }) => self.key_down(phase, vk, mods),
            (phase, Input::KeyUp { vk, mods }) => self.key_up(phase, vk, mods),
        }
    }

    /// Our own hotkey while recording: a main key going down with hk's modifiers, taken at once (S2). With a modifier,
    /// the notification's drain follows whatever the result (V1).
    fn hotkey(&mut self, phase: Phase, hk: Hotkey) -> Step {
        let (vk, mods) = (hk.virtual_key, Mods::of(hk));
        if vk == ENTER && !mods.any() {
            self.phase = Phase::Armed;
            return Step::Armed;
        }
        let (step, recording) = if vk == ESCAPE {
            (Step::Cancelled, false)
        } else if vk == TAB && mods.leaves() {
            (Step::Leave, false)
        } else {
            // Only our own hotkey for the key already held is the same press, and replaces it; any other is a second
            // main key.
            let two = matches!(phase, Phase::Holding { main, second, .. } if second.is_some() || main != vk);
            let step = Self::take(hk, two);
            (step, !matches!(step, Step::Recorded(_)))
        };
        self.phase = match (mods.any(), recording) {
            (true, _) => Phase::Notified { recording, needs: mods, shown: self.last.covers(mods) },
            (false, true) => Phase::Armed,
            (false, false) => Phase::Off,
        };
        step
    }

    /// A key message in the notification's drain (V1): swallowed, and it starts nothing. A fresh Esc ends the drain as
    /// everywhere; a modifier's key-up leaving none held ends it once the notification's modifiers were shown.
    fn notified(&mut self, recording: bool, input: Input) -> Step {
        match input {
            Input::KeyDown { vk: ESCAPE, repeat: false, ours: false, mods } => {
                if recording {
                    self.after(false, mods);
                    Step::Cancelled
                } else {
                    self.phase = Phase::Off;
                    Step::Pass
                }
            }
            Input::KeyUp { vk, mods } if is_modifier(vk) && !mods.any() => {
                if let Phase::Notified { shown: true, .. } = self.phase {
                    self.phase = if recording { Phase::Armed } else { Phase::Off };
                }
                Step::Swallow
            }
            _ => Step::Swallow,
        }
    }

    /// A message in the hand edit's drain (V2). WM_HOTKEY is not the recorder's: nothing records.
    fn quiet(&mut self, consume: bool, input: Input) -> Step {
        let (ends, passed) = match input {
            Input::KeyUp { vk, mods } if is_modifier(vk) && !mods.any() => (true, false),
            Input::KeyDown { vk, repeat: false, mods, .. } if !is_modifier(vk) && !mods.any() => (true, true),
            Input::KeyDown { .. } | Input::KeyUp { .. } => (false, false),
            _ => return Step::Pass,
        };
        self.phase = if ends { Phase::Off } else { Phase::Quiet { consume: false } };
        if passed && !consume { Step::Pass } else { Step::Swallow }
    }

    fn key_down(&mut self, phase: Phase, vk: u16, mods: Mods) -> Step {
        if is_modifier(vk) {
            return Step::Swallow;
        }
        if let Phase::Draining { recording } = phase {
            // The drain ends. A new attempt if the field still records, else the key is not ours.
            if !recording {
                self.phase = Phase::Off;
                return Step::Pass;
            }
            self.phase = Phase::Armed;
        }
        if vk == ESCAPE {
            // Q7 a: Esc cancels whatever is held; the modifiers' key-ups are still swallowed.
            self.after(false, mods);
            return Step::Cancelled;
        }
        if vk == TAB && mods.leaves() {
            self.phase = Phase::Off;
            return Step::Leave;
        }
        if vk == ENTER && !mods.any() {
            self.phase = Phase::Armed;
            return Step::Armed;
        }
        self.phase = match self.phase {
            Phase::Holding { main, mods: m, second: None } if main != vk => Phase::Holding { main, mods: m, second: Some(vk) },
            Phase::Holding { .. } => self.phase,
            _ => Phase::Holding { main: vk, mods, second: None },
        };
        Step::Swallow
    }

    fn key_up(&mut self, phase: Phase, vk: u16, mods: Mods) -> Step {
        match phase {
            Phase::Holding { main, mods: m, second } => {
                // The first key-up after a main key went down takes the combination.
                let step = Self::take(m.with(main), second.is_some());
                self.after(!matches!(step, Step::Recorded(_)), mods);
                step
            }
            Phase::Armed if is_modifier(vk) && !mods.any() => {
                Step::Refused(if self.beside_win { Refused::ModifiersOnly } else { Refused::WinAlone })
            }
            // A drain ends only at a modifier's key-up leaving none held (or at Esc, or a fresh key-down that is not
            // ours). No key-up of a main key ends it (T1, B2).
            Phase::Draining { recording } if is_modifier(vk) && !mods.any() => {
                self.phase = if recording { Phase::Armed } else { Phase::Off };
                Step::Swallow
            }
            // Any other key-up, a main key's with none seen down included, says nothing.
            _ => Step::Swallow,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::table::{Adopted, HotkeyId, HotkeyTable, Outcome, RegisterError, Refusal, Registrar, SaveRefused, Slot, Status};
    use std::collections::{BTreeMap, VecDeque};

    const K: u16 = 0x4B;
    const L: u16 = 0x4C;
    const F9: u16 = 0x78;
    const F11: u16 = 0x7A;
    const F13: u16 = 0x7C;
    const F15: u16 = 0x7E;
    const F1: u16 = 0x70;
    const F24: u16 = 0x87;

    /// A keyboard: which keys are down, so every message carries the modifier state `GetKeyState` would give; and the
    /// combinations the rows hold, so a key-down carries `ours` as the window side would set it (T1).
    #[derive(Default)]
    struct Keys {
        down: Vec<u16>,
        owned: Vec<Hotkey>,
    }

    impl Keys {
        fn mods(&self) -> Mods {
            let has = |v: &[u16]| self.down.iter().any(|d| v.contains(d));
            Mods {
                ctrl: has(&[CONTROL, 0xA2, 0xA3]),
                alt: has(&[MENU, 0xA4, 0xA5]),
                shift: has(&[SHIFT, 0xA0, 0xA1]),
                win: has(&[LWIN, RWIN]),
            }
        }
        fn d(&mut self, vk: u16) -> Input {
            let repeat = self.down.contains(&vk);
            if !repeat {
                self.down.push(vk);
            }
            let mods = self.mods();
            Input::KeyDown { vk, repeat, mods, ours: self.owned.contains(&mods.with(vk)) }
        }
        fn u(&mut self, vk: u16) -> Input {
            self.down.retain(|d| *d != vk);
            Input::KeyUp { vk, mods: self.mods() }
        }
    }

    fn down(vk: u16, mods: Mods) -> Input {
        Input::KeyDown { vk, repeat: false, mods, ours: false }
    }
    /// A key-down of a combination a row holds now.
    fn own(vk: u16, mods: Mods) -> Input {
        Input::KeyDown { vk, repeat: false, mods, ours: true }
    }
    fn rep(vk: u16, mods: Mods) -> Input {
        Input::KeyDown { vk, repeat: true, mods, ours: false }
    }
    fn up(vk: u16, mods: Mods) -> Input {
        Input::KeyUp { vk, mods }
    }
    const NO: Mods = Mods::NONE;
    const C: Mods = Mods { ctrl: true, alt: false, shift: false, win: false };
    const S: Mods = Mods { ctrl: false, alt: false, shift: true, win: false };
    const CA: Mods = Mods { ctrl: true, alt: true, shift: false, win: false };
    const CAS: Mods = Mods { ctrl: true, alt: true, shift: true, win: false };

    fn hk(m: Mods, vk: u16) -> Hotkey {
        m.with(vk)
    }
    fn armed() -> Recorder {
        let mut r = Recorder::OFF;
        assert_eq!(r.step(Input::Arm), Step::Armed);
        r
    }
    fn run(r: &mut Recorder, inputs: &[Input]) -> Vec<Step> {
        inputs.iter().map(|i| r.step(*i)).collect()
    }
    /// Presses `keys` in order through a keyboard, then releases `release` in order.
    fn chord(r: &mut Recorder, keys: &[u16], release: &[u16]) -> Vec<Step> {
        let mut kb = Keys::default();
        let mut inputs: Vec<Input> = keys.iter().map(|k| kb.d(*k)).collect();
        inputs.extend(release.iter().map(|k| kb.u(*k)));
        run(r, &inputs)
    }
    /// What a person would notice: every step but swallowed messages and messages passed on after the recorder let go.
    fn only_result(steps: &[Step]) -> Vec<Step> {
        steps.iter().copied().filter(|s| !matches!(s, Step::Swallow | Step::Pass)).collect()
    }

    // ---------------------------------------------------------------- one test per row of 3.1

    #[test]
    fn off_passes_everything_but_arm() {
        let mut r = Recorder::OFF;
        for i in [down(K, C), up(K, C), rep(K, NO), Input::Hotkey(hk(CAS, F9)), Input::Cancel] {
            assert_eq!(r.step(i), Step::Pass);
        }
        assert!(!r.recording() && !r.swallowing());
    }

    #[test]
    fn arm_starts_and_starts_over_from_any_phase() {
        for prefix in [vec![], vec![down(CONTROL, C)], vec![down(CONTROL, C), down(K, C)], vec![Input::Hotkey(hk(CAS, F9))]] {
            let mut r = armed();
            run(&mut r, &prefix);
            assert_eq!(r.step(Input::Arm), Step::Armed);
            assert_eq!(r.phase(), Phase::Armed);
        }
    }

    #[test]
    fn cancel_ends_any_phase() {
        for prefix in [vec![], vec![down(K, C)], vec![Input::Hotkey(hk(CAS, F9))]] {
            let mut r = armed();
            run(&mut r, &prefix);
            r.rearm();
            assert_eq!(r.step(Input::Cancel), Step::Cancelled);
            assert_eq!(r, Recorder::OFF);
        }
    }

    #[test]
    fn repeats_are_swallowed_and_never_a_main_key() {
        let mut r = armed();
        assert_eq!(run(&mut r, &[rep(0x0D, NO), rep(0x0D, NO), up(0x0D, NO)]), vec![Step::Swallow; 3]);
        assert_eq!(r.phase(), Phase::Armed, "the Enter that armed it, held, then let go");
    }

    #[test]
    fn ctrl_alt_k_is_taken_at_the_first_key_up() {
        let mut r = armed();
        let s = chord(&mut r, &[CONTROL, MENU, K], &[K, MENU, CONTROL]);
        assert_eq!(s, vec![Step::Swallow, Step::Swallow, Step::Swallow, Step::Recorded(hk(CA, K)), Step::Swallow, Step::Swallow]);
        assert_eq!(r.phase(), Phase::Off, "Alt's and Ctrl's key-ups drained, then off");
        // A modifier let go first: the combination is still the one held as K went down.
        let mut r = armed();
        let s = chord(&mut r, &[CONTROL, MENU, K], &[MENU, K, CONTROL]);
        assert_eq!(s[3], Step::Recorded(hk(CA, K)));
        assert_eq!(r.phase(), Phase::Off);
    }

    #[test]
    fn modifiers_are_those_held_as_the_main_key_went_down() {
        // O's R2: Alt pressed after K is not part of it.
        let mut r = armed();
        let s = chord(&mut r, &[CONTROL, K, MENU], &[K, MENU, CONTROL]);
        assert_eq!(only_result(&s), vec![Step::Recorded(hk(C, K))]);
    }

    #[test]
    fn modifiers_alone_are_refused_when_the_last_goes_up() {
        let mut r = armed();
        let s = chord(&mut r, &[CONTROL, MENU], &[MENU, CONTROL]);
        assert_eq!(s, vec![Step::Swallow, Step::Swallow, Step::Swallow, Step::Refused(Refused::ModifiersOnly)]);
        assert_eq!(r.phase(), Phase::Armed, "still recording (Q1 a)");
    }

    /// REQ-414: Win alone is told apart from the other modifiers, also when they were let go first; the attempt before it
    /// does not count.
    #[test]
    fn win_alone_is_told_apart() {
        for (keys, release, why) in [
            (&[LWIN][..], &[LWIN][..], Refused::WinAlone),
            (&[RWIN], &[RWIN], Refused::WinAlone),
            (&[CONTROL, LWIN], &[CONTROL, LWIN], Refused::ModifiersOnly),
            (&[LWIN, SHIFT], &[SHIFT, LWIN], Refused::ModifiersOnly),
            (&[MENU], &[MENU], Refused::ModifiersOnly),
        ] {
            let mut r = armed();
            for _ in 0..2 {
                assert_eq!(only_result(&chord(&mut r, keys, release)), vec![Step::Refused(why)], "{keys:?}");
            }
            assert_eq!(only_result(&chord(&mut r, &[LWIN], &[LWIN])), vec![Step::Refused(Refused::WinAlone)], "after {keys:?}");
            assert_eq!(r.phase(), Phase::Armed, "still recording (Q1 a)");
        }
    }

    #[test]
    fn a_form_refusal_names_the_key_pressed() {
        // X's input_traces: K down, Shift down, K up, Shift up names K, and the same with L names L.
        for main in [K, L] {
            let mut r = armed();
            let s = chord(&mut r, &[main, SHIFT], &[main, SHIFT]);
            let pressed = hk(NO, main);
            assert_eq!(only_result(&s), vec![Step::Refused(Refused::Form { error: FormError::NoModifier, pressed })]);
            assert_eq!(r.phase(), Phase::Armed);
        }
        let mut r = armed();
        let s = chord(&mut r, &[0x7B], &[0x7B]);
        assert_eq!(only_result(&s), vec![Step::Refused(Refused::Form { error: FormError::F12Alone, pressed: hk(NO, 0x7B) })]);
    }

    #[test]
    fn function_keys_alone() {
        for vk in [F1, 0x79, F13, F24] {
            let mut r = armed();
            assert_eq!(only_result(&chord(&mut r, &[vk], &[vk])), vec![Step::Recorded(hk(NO, vk))]);
        }
    }

    #[test]
    fn two_main_keys_are_refused() {
        // Q8 a. X's input_traces and O's R3: Ctrl, K, L, then the key-ups.
        let mut r = armed();
        let s = chord(&mut r, &[CONTROL, K, L], &[L, K, CONTROL]);
        assert_eq!(only_result(&s), vec![Step::Refused(Refused::TwoMainKeys)]);
        assert_eq!(r.phase(), Phase::Armed);
        // K pressed and let go, then L: Ctrl+K was taken at K's key-up; L is a fresh key after the result.
        let mut r = armed();
        let mut kb = Keys::default();
        let ins = [kb.d(CONTROL), kb.d(K), kb.u(K), kb.d(L), kb.u(L), kb.u(CONTROL)];
        let s = run(&mut r, &ins);
        assert_eq!(s[2], Step::Recorded(hk(C, K)));
        assert_eq!(s[3], Step::Pass, "the drain ends at a fresh key when the field no longer records");
    }

    #[test]
    fn the_main_keys_still_down_after_a_result_say_nothing() {
        // Two function keys, Ctrl let go first: the refusal is taken at Ctrl's key-up; F13's and F14's key-ups that
        // follow are not unseen keys.
        let mut r = armed();
        let s = run(&mut r, &[down(CONTROL, C), down(F13, C), down(0x7D, C), up(CONTROL, NO), up(F13, NO), up(0x7D, NO)]);
        assert_eq!(only_result(&s), vec![Step::Refused(Refused::TwoMainKeys)]);
        assert_eq!(r.phase(), Phase::Armed);
        // A recorded Ctrl+F13 with Ctrl let go first, refused by the table: F13's key-up later says nothing.
        let mut r = armed();
        let s = run(&mut r, &[down(CONTROL, C), down(F13, C), up(CONTROL, NO)]);
        assert_eq!(s[2], Step::Recorded(hk(C, F13)));
        r.rearm();
        assert_eq!(r.step(up(F13, NO)), Step::Swallow);
    }

    #[test]
    fn our_own_esc_cancels_and_a_typed_esc_still_cancels() {
        let mut r = armed();
        assert_eq!(r.step(Input::Hotkey(hk(S, ESCAPE))), Step::Cancelled, "S2: our own Shift+Esc is Esc (Q7 a)");
        assert!(!r.recording());
        assert_eq!(r.step(own(ESCAPE, S)), Step::Swallow, "its own key-down, if delivered, never reaches the dialog manager");
        assert_eq!(r.step(Input::Arm), Step::Armed);
        assert_eq!(r.step(down(ESCAPE, NO)), Step::Cancelled, "a typed Esc that no row holds cancels at once");
        // While Shift+Esc is held, its typed key-down is ours and changes nothing; its WM_HOTKEY cancels (T1).
        assert_eq!(r.step(Input::Arm), Step::Armed);
        assert_eq!(r.step(own(ESCAPE, S)), Step::Swallow);
        assert!(r.recording());
        assert_eq!(r.step(Input::Hotkey(hk(S, ESCAPE))), Step::Cancelled);
    }

    #[test]
    fn esc_cancels_whatever_is_held() {
        // Q7 a; O's R7 for Esc.
        for m in [NO, C, S, CA, Mods { win: true, ..NO }, Mods { alt: true, ..NO }] {
            let mut r = armed();
            assert_eq!(r.step(down(ESCAPE, m)), Step::Cancelled, "{m:?}");
            assert!(!r.recording());
            assert_eq!(r.swallowing(), m.any(), "the modifiers' key-ups are drained");
        }
        let mut r = armed();
        run(&mut r, &[down(MENU, Mods { alt: true, ..NO }), down(ESCAPE, Mods { alt: true, ..NO })]);
        assert_eq!(r.step(up(MENU, NO)), Step::Swallow, "Alt's key-up never reaches DefWindowProc");
        assert_eq!(r.phase(), Phase::Off);
    }

    #[test]
    fn tab_and_shift_tab_leave_but_ctrl_tab_is_a_key() {
        for m in [NO, S] {
            let mut r = armed();
            assert_eq!(r.step(down(TAB, m)), Step::Leave);
            assert_eq!(r.phase(), Phase::Off);
        }
        let mut r = armed();
        assert_eq!(only_result(&chord(&mut r, &[CONTROL, TAB], &[TAB, CONTROL])), vec![Step::Recorded(hk(C, TAB))]);
    }

    #[test]
    fn enter_alone_starts_over_and_ctrl_enter_is_a_key() {
        let mut r = armed();
        run(&mut r, &[down(K, NO)]);
        assert_eq!(r.step(down(ENTER, NO)), Step::Armed);
        assert_eq!(r.phase(), Phase::Armed);
        let mut r = armed();
        assert_eq!(only_result(&chord(&mut r, &[CONTROL, ENTER], &[ENTER, CONTROL])), vec![Step::Recorded(hk(C, ENTER))]);
    }

    #[test]
    fn an_unmapped_process_key_is_not_a_key() {
        // O's R11: VK_PROCESSKEY down, a key-up carrying the real key.
        let mut r = armed();
        let s = run(&mut r, &[down(CONTROL, C), down(PROCESS_KEY, C), up(K, C), up(CONTROL, NO)]);
        assert_eq!(s[2], Step::Refused(Refused::Form { error: FormError::NotAKey, pressed: hk(C, PROCESS_KEY) }));
        assert_eq!(r.phase(), Phase::Armed);
    }

    #[test]
    fn a_hotkey_is_recorded_and_its_trailing_keys_drained() {
        // WM_HOTKEY ahead of its modifiers' key-downs, as at the top of the queue; then everything, including its
        // own key-down and key-up, is swallowed, and Alt's key-up last.
        let ours = hk(CAS, F9);
        let mut r = armed();
        assert_eq!(r.step(Input::Hotkey(ours)), Step::Recorded(ours));
        let mut kb = Keys { owned: vec![ours], ..Keys::default() };
        let tail = [kb.d(CONTROL), kb.d(MENU), kb.d(SHIFT), kb.d(F9), kb.u(F9), kb.u(SHIFT), kb.u(CONTROL), kb.u(MENU)];
        assert_eq!(run(&mut r, &tail), vec![Step::Swallow; 8]);
        assert_eq!(r.phase(), Phase::Off);
    }

    #[test]
    fn a_hotkey_with_no_modifier_drains_nothing() {
        // N's single-function-key case: F5 alone is ours. No drain is entered; the field is off or records again.
        let f5 = hk(NO, 0x74);
        let mut r = armed();
        assert_eq!(r.step(Input::Hotkey(f5)), Step::Recorded(f5));
        assert_eq!(r.phase(), Phase::Off);
        assert!(!r.recording() && !r.swallowing());
        let mut r = armed();
        r.step(Input::Hotkey(f5));
        r.rearm();
        assert_eq!(r.step(down(TAB, NO)), Step::Leave, "Tab leaves");
        let mut r = armed();
        r.step(Input::Hotkey(f5));
        r.rearm();
        assert_eq!(r.step(up(0x74, NO)), Step::Swallow, "its own key-up says nothing");
        assert_eq!(r.phase(), Phase::Armed);
        assert_eq!(r.step(up(0x74, NO)), Step::Swallow, "a second key-up says nothing either (S1)");
        assert_eq!(r.phase(), Phase::Armed);
    }

    #[test]
    fn a_key_up_with_no_main_key_seen_says_nothing() {
        // O's R13 under S1: another program holds F15 alone, and only its key-up reaches us. Nothing is said.
        let mut r = armed();
        assert_eq!(r.step(up(F15, NO)), Step::Swallow);
        assert_eq!(r.phase(), Phase::Armed);
        // With modifiers held, the modifiers-only refusal at the last modifier's key-up, whose second sentence names
        // this case (3.4 item 1).
        let mut r = armed();
        let s = run(&mut r, &[down(CONTROL, C), down(MENU, CA), up(F15, CA), up(MENU, C), up(CONTROL, NO)]);
        assert_eq!(only_result(&s), vec![Step::Refused(Refused::ModifiersOnly)]);
        assert_eq!(r.phase(), Phase::Armed);
        // The Enter that armed it lets go silently.
        let mut r = armed();
        assert_eq!(r.step(up(ENTER, NO)), Step::Swallow);
    }

    #[test]
    fn our_own_hotkey_obeys_the_typed_rules() {
        // S2, X's "own esc" and "own tab": Shift+Esc cancels and Shift+Tab leaves, with the focus kept by the page.
        let mut r = armed();
        assert_eq!(r.step(Input::Hotkey(hk(S, ESCAPE))), Step::Cancelled);
        let mut r = armed();
        assert_eq!(r.step(Input::Hotkey(hk(S, TAB))), Step::Leave);
        assert!(!r.recording());
        assert_eq!(r.step(own(TAB, S)), Step::Swallow, "its own key-down, if delivered, moves nothing");
        assert_eq!(r.step(up(SHIFT, NO)), Step::Swallow);
        assert_eq!(r.phase(), Phase::Off);
        // Ctrl+Tab of ours is a key.
        let mut r = armed();
        assert_eq!(r.step(Input::Hotkey(hk(C, TAB))), Step::Recorded(hk(C, TAB)));
        // X's "two": K held, then our own Ctrl+F5 is a second main key, and so after K and L.
        let f5 = 0x74;
        let mut r = armed();
        assert_eq!(run(&mut r, &[down(K, C), Input::Hotkey(hk(C, f5))]), vec![Step::Swallow, Step::Refused(Refused::TwoMainKeys)]);
        assert!(r.recording());
        let mut r = armed();
        let s = run(&mut r, &[down(K, C), down(L, C), Input::Hotkey(hk(C, f5))]);
        assert_eq!(s[2], Step::Refused(Refused::TwoMainKeys));
        // Only our own hotkey for the key already held is the same press, and replaces it.
        let mut r = armed();
        assert_eq!(run(&mut r, &[down(f5, C), Input::Hotkey(hk(C, f5))]), vec![Step::Swallow, Step::Recorded(hk(C, f5))]);
        assert_eq!(r.step(up(f5, C)), Step::Swallow);
        assert_eq!(r.step(up(CONTROL, NO)), Step::Swallow);
        assert_eq!(r.phase(), Phase::Off);
    }

    #[test]
    fn both_delivery_orders_of_our_own_press() {
        // T1: an owned F5, Shift+Tab and Shift+Esc, each with its key-down before and after the WM_HOTKEY. The
        // WM_HOTKEY always reaches the recorder (it still records when it comes), the press gives one result, under
        // S2's rules, and nothing passes to the dialog manager or to the summon. F5 is refused by the table (the other
        // row holds it), so the page rearms.
        let f5 = 0x74;
        for (vk, m, want) in [
            (f5, NO, Step::Recorded(hk(NO, f5))),
            (TAB, S, Step::Leave),
            (ESCAPE, S, Step::Cancelled),
        ] {
            let mut kb = Keys { owned: vec![hk(m, vk)], ..Keys::default() };
            let mut presses = vec![];
            if m.shift {
                presses.push(kb.d(SHIFT));
            }
            let key_down = kb.d(vk);
            assert_eq!(key_down, own(vk, m));
            let key_up = kb.u(vk);
            let mut tail = vec![];
            if m.shift {
                tail.push(kb.u(SHIFT));
            }
            for down_first in [true, false] {
                let mut order = presses.clone();
                if down_first {
                    order.extend([key_down, Input::Hotkey(hk(m, vk))]);
                } else {
                    order.extend([Input::Hotkey(hk(m, vk)), key_down]);
                }
                order.push(key_up);
                order.extend(tail.iter().copied());
                let mut r = armed();
                let mut steps = vec![];
                for i in order.iter() {
                    if let Input::Hotkey(_) = i {
                        assert!(r.recording(), "the WM_HOTKEY goes to the recorder, never to the summon: {order:?}");
                    }
                    let s = r.step(*i);
                    if matches!(s, Step::Recorded(_)) {
                        r.rearm();
                    }
                    steps.push(s);
                }
                assert!(!steps.contains(&Step::Pass), "nothing passes: {order:?} {steps:?}");
                assert_eq!(only_result(&steps), vec![want], "{order:?}");
                let end = if vk == f5 { Phase::Armed } else { Phase::Off };
                assert_eq!(r.phase(), end, "{order:?}");
            }
        }
    }

    #[test]
    fn t1_review_sequences() {
        // The review's `same_press_keydown_first`: an owned Shift+Tab or Shift+Esc whose key-down comes first. The
        // key-down neither leaves nor cancels, so the checked WM_HOTKEY still goes to the recorder, which leaves or
        // cancels once.
        for (vk, want) in [(TAB, Step::Leave), (ESCAPE, Step::Cancelled)] {
            let mut r = armed();
            assert_eq!(r.step(down(SHIFT, S)), Step::Swallow);
            assert_eq!(r.step(own(vk, S)), Step::Swallow);
            assert!(r.recording(), "checked hotkey -> recorder");
            assert_eq!(r.step(Input::Hotkey(hk(S, vk))), want);
            assert_eq!(run(&mut r, &[up(vk, S), up(SHIFT, NO)]), vec![Step::Swallow; 2]);
            assert_eq!(r.phase(), Phase::Off);
        }

        // The review's `opening_enter_overrun`: armed by Enter, the summon's Ctrl+Enter overtakes the arming Enter's
        // key-up; history refuses it (same as the summon). The arming Enter's key-up does not end the notification's
        // drain, so no modifiers-only line replaces the conflict reason.
        let ce = hk(C, ENTER);
        let mut r = armed();
        assert_eq!(r.step(Input::Hotkey(ce)), Step::Recorded(ce));
        r.rearm();
        assert_eq!(r.step(up(ENTER, NO)), Step::Swallow);
        assert_eq!(r.phase(), Phase::Notified { recording: true, needs: C, shown: false }, "arming up leaves the drain");
        assert_eq!(run(&mut r, &[down(CONTROL, C), own(ENTER, C), up(ENTER, C)]), vec![Step::Swallow; 3]);
        assert_eq!(r.step(up(CONTROL, NO)), Step::Swallow, "last ctrl up says nothing");
        assert_eq!(r.phase(), Phase::Armed);

        // The review's `hand_edit_while_armed`, corrected (V2): history records and gets the summon's F5, which the
        // table refuses; with no key-up yet, a hand edit moves the summon to F6. That edit changes a row, so it ends
        // the recording; F5 is free, and its first press after a new arm is recorded.
        let f5 = hk(NO, 0x74);
        let mut r = armed();
        assert_eq!(r.step(Input::Hotkey(f5)), Step::Recorded(f5));
        r.rearm();
        let mut kb = Keys { owned: vec![f5, hk(C, L)], ..Keys::default() };
        // The hand edit: the rows now hold F6 and Ctrl+L.
        kb.owned = vec![hk(NO, 0x75), hk(C, L)];
        assert_eq!(r.step(Input::Edited { in_hand: false }), Step::Cancelled);
        let ins = [kb.d(CONTROL), kb.u(CONTROL)];
        assert_eq!(run(&mut r, &ins), vec![Step::Swallow; 2], "the edit's drain");
        assert_eq!(r.phase(), Phase::Off);
        let ins = [kb.d(0x74), kb.u(0x74)];
        assert_eq!(ins[0], down(0x74, NO));
        assert_eq!(run(&mut r, &ins), vec![Step::Pass; 2], "the field no longer records");
        assert_eq!(r.step(Input::Arm), Step::Armed);
        assert_eq!(run(&mut r, &ins), vec![Step::Swallow, Step::Recorded(f5)], "free F5 is recorded after a new arm");
        // And while F5 was still held, its key-down was ours and changed nothing.
        let mut r = armed();
        r.step(Input::Hotkey(f5));
        r.rearm();
        assert_eq!(run(&mut r, &[own(0x74, NO), up(0x74, NO)]), vec![Step::Swallow; 2]);
        assert_eq!(r.phase(), Phase::Armed);
    }

    // ---------------------------------------------------------------- V1 and V2 on the table

    const F4: u16 = 0x73;
    const F5: u16 = 0x74;
    const F6: u16 = 0x75;
    const F7: u16 = 0x76;
    const M: u16 = 0x4D;
    const SPACE: u16 = 0x20;
    const ALT: Mods = Mods { ctrl: false, alt: true, shift: false, win: false };

    /// The fake system: the ids and combinations this program holds, and other programs' combinations.
    #[derive(Default)]
    struct Sys {
        ours: BTreeMap<u16, Hotkey>,
        others: Vec<Hotkey>,
        log: Vec<String>,
    }

    impl Registrar for Sys {
        fn register(&mut self, id: HotkeyId, hk: Hotkey) -> Result<(), RegisterError> {
            let n = id.get() as u16;
            if self.others.contains(&hk) || self.ours.values().any(|h| *h == hk) {
                self.log.push(format!("register {n} refused"));
                return Err(RegisterError { code: 1409 });
            }
            assert!(self.ours.insert(n, hk).is_none(), "id {n} registered twice");
            self.log.push(format!("register {n}"));
            Ok(())
        }
        fn unregister(&mut self, id: HotkeyId) -> Result<(), RegisterError> {
            let n = id.get() as u16;
            assert!(self.ours.remove(&n).is_some(), "id {n} released but not held");
            self.log.push(format!("unregister {n}"));
            Ok(())
        }
    }

    /// The hub's answer, as `HotkeysDone` has it (W3): the table's outcome, or a Record dropped because a row changed by
    /// hand during the apply. A dropped Record is no refusal, so a page that arms again on a refusal cannot arm on it.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Done {
        Table(Outcome),
        Dropped,
    }

    /// What the slot's line says after an answer.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Line {
        Clear,
        Reason(Refusal),
        Text(&'static str),
    }

    /// The file-changed text, PR 4's `general::text::FILE_CHANGED`; no text is added (W3).
    const FILE_CHANGED: &str = "设置已被文件更改，请重试。";

    /// The 快捷键 page on the table as section 4 has it: the recording slot's recorder, the rows read for `ours` at each
    /// key message (T1), the hub's change, and the hand edits (V2). `saved`: every value the hub's save was given.
    struct Page {
        t: HotkeyTable,
        sys: Sys,
        r: Recorder,
        kb: Keys,
        slot: Slot,
        saved: Vec<Hotkey>,
        outcomes: Vec<Outcome>,
        /// WM_HOTKEY that went to today's summon path because no field recorded.
        summoned: u32,
        /// Rows changed through `adopt` (`Adopted::Held`).
        edits: u32,
        /// The hub's guarded save is refused.
        fail_save: bool,
        /// The slot's line after the last answer.
        line: Line,
        /// What the system held right after the last hand edit inside the hub, before the drop decision (fix 1, R4).
        after_edit: Option<BTreeMap<u16, Hotkey>>,
    }

    impl Page {
        /// Armed on `slot`.
        fn new(summon: Hotkey, history: Hotkey, slot: Slot) -> Page {
            Page::with(Sys::default(), summon, history, slot)
        }
        fn with(mut sys: Sys, summon: Hotkey, history: Hotkey, slot: Slot) -> Page {
            let t = HotkeyTable::start(summon, history, &mut sys);
            Page { t, sys, r: armed(), kb: Keys::default(), slot, saved: vec![], outcomes: vec![], summoned: 0, edits: 0, fail_save: false, line: Line::Clear, after_edit: None }
        }
        fn holds(&self, k: Hotkey) -> bool {
            Slot::ALL.iter().any(|s| self.t.row(*s).holds(k))
        }
        fn id_of(&self, k: Hotkey) -> i32 {
            self.sys.ours.iter().find(|(_, h)| **h == k).map(|(id, _)| i32::from(*id)).unwrap_or(0)
        }
        /// One key message for the field while the recorder takes key messages; a result goes to the hub at once.
        fn key(&mut self, down: bool, vk: u16) -> Step {
            let i = match if down { self.kb.d(vk) } else { self.kb.u(vk) } {
                Input::KeyDown { vk, repeat, mods, .. } => Input::KeyDown { vk, repeat, mods, ours: self.holds(mods.with(vk)) },
                other => other,
            };
            if !self.r.swallowing() {
                return Step::Pass;
            }
            self.take(i)
        }
        fn d(&mut self, vk: u16) -> Step {
            self.key(true, vk)
        }
        fn u(&mut self, vk: u16) -> Step {
            self.key(false, vk)
        }
        fn take(&mut self, i: Input) -> Step {
            let s = self.r.step(i);
            if let Step::Recorded(hk) = s {
                self.hub(hk, None);
            }
            s
        }
        /// WM_HOTKEY for `hk` under the id that holds it.
        fn hotkey(&mut self, hk: Hotkey) -> Step {
            let id = self.id_of(hk);
            self.hotkey_id(id, hk)
        }
        /// `on_hotkey`: checked against the table, then the recorder's while a field records, else the summon's.
        fn hotkey_id(&mut self, id: i32, hk: Hotkey) -> Step {
            match self.t.pressed(id, hk) {
                Ok(_) if self.r.recording() => self.take(Input::Hotkey(hk)),
                Ok(_) => {
                    self.summoned += 1;
                    Step::Pass
                }
                Err(_) => Step::Pass,
            }
        }
        /// A hand edit through `adopt`; only a row that changed reaches the recorder (V2).
        fn edit(&mut self, slot: Slot, hk: Hotkey, in_hand: bool) -> (Adopted, Step) {
            let a = self.t.adopt(slot, hk, &mut self.sys);
            let s = if matches!(a, Adopted::Held { .. }) {
                self.edits += 1;
                self.r.step(Input::Edited { in_hand })
            } else {
                Step::Pass
            };
            (a, s)
        }
        /// The hub (`hotkeys_apply`) and the page's answer to it. `during`: a hand edit the apply's drains bring. A row
        /// changed through `adopt` meanwhile drops the Record: nothing saved, registered or armed (V2), and the answer
        /// is `Done::Dropped` (W3).
        fn hub(&mut self, hk: Hotkey, during: Option<(Slot, Hotkey)>) -> Done {
            let base = self.t.row(self.slot).stored;
            let edits = self.edits;
            self.after_edit = None;
            if let Some((slot, to)) = during {
                self.edit(slot, to, false);
                self.after_edit = Some(self.sys.ours.clone());
            }
            let done = if self.edits != edits {
                Done::Dropped
            } else {
                let (saved, fail) = (&mut self.saved, self.fail_save);
                let out = self.t.change(self.slot, hk, base, &mut self.sys, |h| {
                    saved.push(h);
                    if fail { Err(SaveRefused::Refused) } else { Ok(()) }
                });
                self.outcomes.push(out);
                Done::Table(out)
            };
            self.answer(done);
            done
        }
        /// The page (`hotkeys_apply` in `settings`): a refusal goes on the line and the field records again; a dropped
        /// Record shows the file-changed text and arms nothing (W3). Every case is named, so a new one does not compile
        /// until it is placed.
        fn answer(&mut self, done: Done) {
            self.line = match done {
                Done::Table(Outcome::Refused(why)) => {
                    self.r.rearm();
                    Line::Reason(why)
                }
                Done::Table(Outcome::Changed { .. } | Outcome::Unchanged | Outcome::Recovered { .. } | Outcome::Closed) => Line::Clear,
                Done::Dropped => Line::Text(FILE_CHANGED),
            };
        }
    }

    #[test]
    fn v1_overtaken_main() {
        // The review's `overtaken_main`: the summon holds Ctrl+F5 and history records; Ctrl held, K, then F5, before
        // any key-up. In order: two main keys. With F5's WM_HOTKEY ahead of K's key-down: the table's reason, and K
        // starts nothing (known limit 3). Nothing is saved either way.
        let cf5 = hk(C, F5);
        for wm_first in [false, true] {
            let mut p = Page::new(cf5, hk(C, L), Slot::History);
            let mut s = vec![p.d(CONTROL)];
            if wm_first {
                s.extend([p.hotkey(cf5), p.d(K)]);
            } else {
                s.extend([p.d(K), p.hotkey(cf5)]);
            }
            s.extend([p.d(F5), p.u(F5), p.u(K), p.u(CONTROL)]);
            let want = if wm_first { vec![Step::Recorded(cf5)] } else { vec![Step::Refused(Refused::TwoMainKeys)] };
            assert_eq!(only_result(&s), want, "wm_first {wm_first}");
            if wm_first {
                assert_eq!(p.outcomes, vec![Outcome::Refused(Refusal::SameAs(Slot::Summon))]);
            }
            assert!(p.saved.is_empty(), "wm_first {wm_first}");
            assert_eq!(p.t.row(Slot::History).stored, hk(C, L));
            assert_eq!(p.r.phase(), Phase::Armed, "wm_first {wm_first}");
        }
    }

    #[test]
    fn v1_old_modifier_release() {
        // The review's `old_modifier_release`: the summon holds Shift+Tab; Ctrl tapped, then Shift+Tab. The WM_HOTKEY
        // at every point after Ctrl's key-down: last (the Tab's key-down first), ahead of the Tab, of Shift, and of
        // Ctrl's key-up (the review's two orders are the last two). In order the tap gives the modifiers-only line.
        let st = hk(S, TAB);
        for at in 0..4 {
            let mut p = Page::new(st, hk(C, L), Slot::History);
            let mut s = vec![p.d(CONTROL)];
            let keys: [(bool, u16); 3] = [(false, CONTROL), (true, SHIFT), (true, TAB)];
            let before = 3 - at;
            for &(down, vk) in &keys[..before] {
                s.push(p.key(down, vk));
            }
            s.push(p.hotkey(st));
            for &(down, vk) in &keys[before..] {
                s.push(p.key(down, vk));
            }
            s.extend([p.u(TAB), p.u(SHIFT)]);
            assert!(!s.contains(&Step::Pass), "the Tab never reaches the dialog manager: at {at} {s:?}");
            let want = if at == 3 { vec![Step::Leave] } else { vec![Step::Refused(Refused::ModifiersOnly), Step::Leave] };
            assert_eq!(only_result(&s), want, "at {at}");
            assert!(p.saved.is_empty() && p.outcomes.is_empty(), "at {at}");
            assert_eq!(p.summoned, 0);
            assert_eq!(p.r.phase(), Phase::Off, "at {at}");
        }
    }

    #[test]
    fn v1_newest_then_older_notification() {
        // The review's `newest_then_older_notification`. Ctrl held; the summon's Ctrl+F5 once or twice (times [30],
        // [30, 10] and [10]: overtaking K's key-down, or pressed and let go before it), each refused by the table; then
        // K. With no time kept the three are one processing order: K is swallowed and starts nothing, so nothing is
        // saved. For [10] K was a new press, swallowed because Ctrl was still held (known limit 4).
        let cf5 = hk(C, F5);
        for n in [1usize, 2] {
            let mut p = Page::new(cf5, hk(C, L), Slot::History);
            let mut s = vec![p.d(CONTROL)];
            for _ in 0..n {
                s.push(p.hotkey(cf5));
            }
            s.extend([p.d(K), p.u(K)]);
            assert_eq!(only_result(&s), vec![Step::Recorded(cf5); n]);
            assert_eq!(p.outcomes, vec![Outcome::Refused(Refusal::SameAs(Slot::Summon)); n]);
            assert!(p.saved.is_empty());
            assert_eq!(p.t.row(Slot::History).stored, hk(C, L));
            assert_eq!(p.r.phase(), Phase::Notified { recording: true, needs: C, shown: true });
            assert_eq!(p.u(CONTROL), Step::Swallow);
            assert_eq!(p.r.phase(), Phase::Armed, "records again once Ctrl is let go");
        }
    }

    #[test]
    fn v1_older_overlap() {
        // The review's `older_overlap`: Ctrl, the summon's Ctrl+F5 refused, then K and M down and K up. Swallowed,
        // nothing saved; the field records again at Ctrl's key-up.
        let cf5 = hk(C, F5);
        let mut p = Page::new(cf5, hk(C, L), Slot::History);
        let s = vec![p.d(CONTROL), p.hotkey(cf5), p.d(K), p.d(M), p.u(K), p.u(M)];
        assert_eq!(only_result(&s), vec![Step::Recorded(cf5)]);
        assert!(p.saved.is_empty());
        assert_eq!(p.u(CONTROL), Step::Swallow);
        assert_eq!(p.r.phase(), Phase::Armed);
    }

    #[test]
    fn v1_equal_time() {
        // The review's `equal_time`, first half: Ctrl, the summon's Ctrl+F5 refused; Ctrl's key-down showed Ctrl, so
        // its key-up ends the drain, and a lone Shift then gives the modifiers-only line, as in order.
        let cf5 = hk(C, F5);
        let mut p = Page::new(cf5, hk(C, L), Slot::History);
        let s = vec![p.d(CONTROL), p.hotkey(cf5), p.u(CONTROL), p.d(SHIFT), p.u(SHIFT)];
        assert_eq!(only_result(&s), vec![Step::Recorded(cf5), Step::Refused(Refused::ModifiersOnly)]);
        assert!(p.saved.is_empty());
        assert_eq!(p.r.phase(), Phase::Armed);
        // Second half: the summon holds F5 alone, whose notification drains nothing (V1). With F6's key-down queued
        // ahead of it, in order: two main keys. When the notification overtakes it, F6, which the person pressed in
        // that gesture, is saved (known limit 5).
        let f5 = hk(NO, F5);
        let mut p = Page::new(f5, hk(C, L), Slot::History);
        let s = vec![p.d(F6), p.hotkey(f5), p.u(F6)];
        assert_eq!(only_result(&s), vec![Step::Refused(Refused::TwoMainKeys)], "in order");
        assert!(p.saved.is_empty());
        let mut p = Page::new(f5, hk(C, L), Slot::History);
        let s = vec![p.hotkey(f5), p.d(F6), p.u(F6)];
        assert_eq!(only_result(&s), vec![Step::Recorded(f5), Step::Recorded(hk(NO, F6))]);
        assert_eq!(p.saved, vec![hk(NO, F6)]);
        assert!(matches!(p.outcomes[..], [Outcome::Refused(Refusal::SameAs(Slot::Summon)), Outcome::Changed { .. }]));
        assert_eq!(p.d(F6), Step::Pass, "the field no longer records");
    }

    #[test]
    fn v2_edit_after_refusal() {
        // The review's `edit_after_refusal` (A1): history records and gets the summon's F5, refused, so the field
        // records again. Edits that change no row (the same value, an equal value refused) leave it; the edit that
        // moves the summon to F6 ends it, so the free F5 is not recorded until the person arms the field again.
        let f5 = hk(NO, F5);
        let mut p = Page::new(f5, hk(C, L), Slot::History);
        assert_eq!(p.hotkey(f5), Step::Recorded(f5));
        assert_eq!(p.outcomes, vec![Outcome::Refused(Refusal::SameAs(Slot::Summon))]);
        assert_eq!(p.r.phase(), Phase::Armed);
        assert_eq!(p.edit(Slot::History, hk(C, L), false), (Adopted::Same, Step::Pass));
        assert_eq!(p.edit(Slot::History, f5, false), (Adopted::RefusedSameAs(Slot::Summon), Step::Pass));
        assert_eq!(p.r.phase(), Phase::Armed, "an edit that changes no row leaves the recording");
        let (a, s) = p.edit(Slot::Summon, hk(NO, F6), false);
        assert!(matches!(a, Adopted::Held { .. }));
        assert_eq!(s, Step::Cancelled);
        assert_eq!([p.d(F5), p.u(F5)], [Step::Pass, Step::Pass], "F5 is free and the field no longer records");
        assert!(p.saved.is_empty());
        assert_eq!(p.r.step(Input::Arm), Step::Armed);
        assert_eq!([p.d(F5), p.u(F5)], [Step::Swallow, Step::Recorded(f5)]);
        assert_eq!(p.saved, vec![f5], "the person's own attempt after a new arm");
    }

    #[test]
    fn v2_editing_at_key() {
        // The review's `editing_at_key` (B1): a key message for the field in hand when the mailbox drain applies an
        // edit that moves the summon. The edit ends the recording and the key in hand is consumed; the rest drains
        // while a modifier is held. Ctrl+Tab, Ctrl+Enter, Enter, Shift+Space and Alt+F4.
        for (vk, m) in [(TAB, C), (ENTER, C), (ENTER, NO), (SPACE, S), (F4, ALT)] {
            let mut p = Page::new(hk(NO, F6), hk(C, L), Slot::History);
            let mods: Vec<u16> = [(m.ctrl, CONTROL), (m.shift, SHIFT), (m.alt, MENU)].iter().filter(|x| x.0).map(|x| x.1).collect();
            let mut s: Vec<Step> = mods.iter().map(|v| p.d(*v)).collect();
            assert_eq!(p.edit(Slot::Summon, hk(NO, F6), true).0, Adopted::Same);
            assert_eq!(p.edit(Slot::History, hk(NO, F6), true).0, Adopted::RefusedSameAs(Slot::Summon));
            assert!(p.r.recording());
            let (a, cancel) = p.edit(Slot::Summon, hk(NO, F7), true);
            assert!(matches!(a, Adopted::Held { .. }));
            assert_eq!(cancel, Step::Cancelled);
            assert_eq!(p.r.phase(), Phase::Quiet { consume: true });
            let down = p.d(vk);
            assert_eq!(down, Step::Swallow, "the key in hand is consumed: {vk:#04x} {m:?}");
            s.extend([down, p.u(vk)]);
            for v in mods.iter().rev() {
                s.push(p.u(*v));
            }
            if m.any() {
                assert!(!s.contains(&Step::Pass), "nothing reaches the dialog manager or DefWindowProc: {vk:#04x} {m:?} {s:?}");
            }
            assert!(!s.iter().any(|x| matches!(x, Step::Recorded(_) | Step::Armed)), "{vk:#04x} {m:?} {s:?}");
            assert!(p.saved.is_empty());
            assert_eq!(p.r.phase(), Phase::Off, "{vk:#04x} {m:?}");
        }
        // `edit on last up`: the key in hand is Ctrl's key-up leaving none held; consumed, and the drain ends.
        let mut p = Page::new(hk(NO, F6), hk(C, L), Slot::History);
        p.d(CONTROL);
        assert_eq!(p.edit(Slot::Summon, hk(NO, F7), true).1, Step::Cancelled);
        assert_eq!(p.u(CONTROL), Step::Swallow);
        assert_eq!(p.r.phase(), Phase::Off);
        // Under any other message (a WM_SETTINGS, no key in hand): no key state is read; what follows drains while a
        // modifier is held.
        let mut p = Page::new(hk(NO, F6), hk(C, L), Slot::History);
        p.d(CONTROL);
        assert_eq!(p.edit(Slot::Summon, hk(NO, F7), false).1, Step::Cancelled);
        assert_eq!([p.d(TAB), p.u(TAB), p.u(CONTROL)], [Step::Swallow; 3]);
        assert_eq!(p.r.phase(), Phase::Off);
        // With none held, the next fresh key-down is passed on and ends it.
        let mut p = Page::new(hk(NO, F6), hk(C, L), Slot::History);
        assert_eq!(p.edit(Slot::Summon, hk(NO, F7), false).1, Step::Cancelled);
        assert_eq!(p.d(TAB), Step::Pass);
        assert_eq!(p.r.phase(), Phase::Off);
    }

    #[test]
    fn v2_editing_inside_apply() {
        // The review's `editing_inside_apply` (B2): the summon's F5 (alone, then with Ctrl) taken by history's field,
        // and the summon moved to F6 by a hand edit the apply's drains bring before the change. The Record is
        // dropped: the file-changed refusal, nothing saved, nothing registered for it, the field not armed again.
        for m in [NO, C] {
            let a = hk(m, F5);
            let mut p = Page::new(a, hk(C, L), Slot::History);
            let mut twin = Page::new(a, hk(C, L), Slot::History);
            if m.ctrl {
                p.d(CONTROL);
            }
            assert_eq!(p.r.step(Input::Hotkey(a)), Step::Recorded(a));
            let out = p.hub(a, Some((Slot::Summon, hk(NO, F6))));
            assert_eq!(out, Done::Dropped, "{m:?}");
            assert!(p.saved.is_empty());
            twin.edit(Slot::Summon, hk(NO, F6), false);
            assert_eq!(p.sys.log, twin.sys.log, "the edit's own registration and nothing else: {m:?}");
            assert_eq!(p.t.row(Slot::History), twin.t.row(Slot::History));
            assert!(!p.r.recording(), "arms nothing: {m:?}");
        }
        // Either row: an edit of the recording row itself drops it too.
        let a = hk(C, F5);
        let mut p = Page::new(a, hk(C, L), Slot::History);
        p.d(CONTROL);
        assert_eq!(p.r.step(Input::Hotkey(a)), Step::Recorded(a));
        assert_eq!(p.hub(a, Some((Slot::History, hk(C, K)))), Done::Dropped);
        assert!(p.saved.is_empty());
        assert_eq!(p.t.row(Slot::History).stored, hk(C, K), "the file's value");
        // An edit that changes no row (the clipboard settings applied again, `Same`) does not drop it.
        let mut p = Page::new(a, hk(C, L), Slot::History);
        p.d(CONTROL);
        p.d(K);
        let i = p.kb.u(K);
        assert_eq!(p.r.step(i), Step::Recorded(hk(C, K)));
        assert!(matches!(p.hub(hk(C, K), Some((Slot::History, hk(C, L)))), Done::Table(Outcome::Changed { .. })));
        assert_eq!(p.saved, vec![hk(C, K)]);
    }

    #[test]
    fn w3_a_dropped_record_on_the_page() {
        // The review's `drop_shape`: history records and takes the summon's F5; a hand edit in the apply's drains
        // moves the summon to F6. The page gets `Dropped`, not a refusal: the line shows the file-changed text and the
        // field is not armed again. In v6 the page's rule for any refusal armed it (out=Refused(FileChanged), after
        // page rearm=true).
        let f5 = hk(NO, F5);
        let mut p = Page::new(f5, hk(C, L), Slot::History);
        assert_eq!(p.r.step(Input::Hotkey(f5)), Step::Recorded(f5));
        assert_eq!(p.hub(f5, Some((Slot::Summon, hk(NO, F6)))), Done::Dropped);
        assert_eq!(p.line, Line::Text("设置已被文件更改，请重试。"));
        assert!(!p.r.recording() && p.saved.is_empty() && p.outcomes.is_empty());
        // The same F5 with no edit: the table's refusal, on the line, and the field records again.
        let mut p = Page::new(f5, hk(C, L), Slot::History);
        p.r.step(Input::Hotkey(f5));
        assert_eq!(p.hub(f5, None), Done::Table(Outcome::Refused(Refusal::SameAs(Slot::Summon))));
        assert_eq!(p.line, Line::Reason(Refusal::SameAs(Slot::Summon)));
        assert!(p.r.recording());
    }

    #[test]
    fn v2_crossing() {
        // The v5 review's `crossing`: a key already retrieved for the field, and the summon file applied while the
        // mailboxes are drained, before the key is handed to the recorder. F5 alone, and Shift+Esc and Shift+Tab with
        // Shift and K held. The edit ends the attempt and the key in hand is consumed: nothing recorded, saved or
        // passed on while Shift is held.
        for (vk, m) in [(F5, NO), (ESCAPE, S), (TAB, S)] {
            let key = hk(m, vk);
            let mut p = Page::new(hk(NO, F6), hk(C, L), Slot::History);
            let mut s = vec![];
            if m.shift {
                s.extend([p.d(SHIFT), p.d(K)]);
            }
            let (a, ended) = p.edit(Slot::Summon, key, true);
            assert!(matches!(a, Adopted::Held { .. }), "{key:?}");
            assert_eq!(ended, Step::Cancelled, "{key:?}");
            s.extend([p.d(vk), p.u(vk)]);
            if m.shift {
                s.extend([p.u(K), p.u(SHIFT)]);
                assert!(!s.contains(&Step::Pass), "{key:?} {s:?}");
            }
            assert!(!s.iter().any(|x| matches!(x, Step::Recorded(_))), "{key:?} {s:?}");
            assert!(p.saved.is_empty());
            assert_eq!(p.r.phase(), Phase::Off, "{key:?}");
        }
        // The other direction: an owned Shift+Esc's key-down, then a hand edit frees it while its WM_HOTKEY is in
        // hand; the table drops the WM_HOTKEY (released). Nothing is recorded or summoned.
        let se = hk(S, ESCAPE);
        let mut p = Page::new(se, hk(C, L), Slot::History);
        let id = p.id_of(se);
        let mut s = vec![p.d(SHIFT), p.d(K), p.d(ESCAPE)];
        assert_eq!(s[2], Step::Swallow, "ours");
        s.push(p.edit(Slot::Summon, hk(NO, F6), false).1);
        assert_eq!(s[3], Step::Cancelled);
        s.push(p.hotkey_id(id, se));
        assert_eq!(p.summoned, 0);
        s.extend([p.u(ESCAPE), p.u(K), p.u(SHIFT)]);
        assert!(!s.iter().any(|x| matches!(x, Step::Recorded(_))), "{s:?}");
        assert_eq!(p.r.phase(), Phase::Off);
        // A hand edit while nothing records changes nothing.
        let mut r = armed();
        r.step(Input::Hotkey(hk(C, F13)));
        let drain = Phase::Notified { recording: false, needs: C, shown: false };
        assert_eq!(r.phase(), drain);
        assert_eq!(r.step(Input::Edited { in_hand: true }), Step::Pass);
        assert_eq!(r.phase(), drain);
        let mut r = Recorder::OFF;
        assert_eq!(r.step(Input::Edited { in_hand: true }), Step::Pass);
    }

    #[test]
    fn limit_1_a_modifier_tapped_just_before_the_chord() {
        // Ctrl tapped, then the summon's Ctrl+F5 while history records. In order: the modifiers-only line, then the
        // table's reason, which stays on the line. When the WM_HOTKEY overtakes the tap's key-up, that key-up shows
        // nothing held and ends the drain; the chord's own Ctrl key-up then gives the modifiers-only line last
        // ("may" line 1). Nothing is saved.
        let cf5 = hk(C, F5);
        let mut p = Page::new(cf5, hk(C, L), Slot::History);
        let s = vec![p.d(CONTROL), p.u(CONTROL), p.d(CONTROL), p.hotkey(cf5), p.u(F5), p.u(CONTROL)];
        assert_eq!(only_result(&s), vec![Step::Refused(Refused::ModifiersOnly), Step::Recorded(cf5)], "in order");
        assert_eq!(p.r.phase(), Phase::Armed);
        let mut p = Page::new(cf5, hk(C, L), Slot::History);
        let s = vec![p.d(CONTROL), p.hotkey(cf5), p.u(CONTROL), p.d(CONTROL), p.u(F5), p.u(CONTROL)];
        assert_eq!(only_result(&s), vec![Step::Recorded(cf5), Step::Refused(Refused::ModifiersOnly)], "overtaken");
        assert!(p.saved.is_empty());
        assert_eq!(p.r.phase(), Phase::Armed);
        // The same with Ctrl and Shift let go just before the chord: Shift's queued key-up leaves none held after a
        // message showed Ctrl, so it ends the drain too, though Shift is not one of the chord's modifiers.
        let mut p = Page::new(cf5, hk(C, L), Slot::History);
        let s = vec![p.d(CONTROL), p.d(SHIFT), p.u(CONTROL), p.u(SHIFT), p.d(CONTROL), p.hotkey(cf5), p.u(F5), p.u(CONTROL)];
        assert_eq!(only_result(&s), vec![Step::Refused(Refused::ModifiersOnly), Step::Recorded(cf5)], "in order");
        let mut p = Page::new(cf5, hk(C, L), Slot::History);
        let s = vec![p.d(CONTROL), p.d(SHIFT), p.hotkey(cf5), p.u(CONTROL), p.u(SHIFT), p.d(CONTROL), p.u(F5), p.u(CONTROL)];
        assert_eq!(only_result(&s), vec![Step::Recorded(cf5), Step::Refused(Refused::ModifiersOnly)], "overtaken");
        assert!(p.saved.is_empty());
        // The field's own value (Unchanged) ends the recording: the chord's key messages after the early end go to
        // the window as they do today.
        let cl = hk(C, L);
        let mut p = Page::new(cf5, cl, Slot::History);
        let s = [p.d(CONTROL), p.hotkey(cl), p.u(CONTROL), p.d(CONTROL), p.u(L), p.u(CONTROL)];
        assert_eq!(p.outcomes, vec![Outcome::Unchanged]);
        assert_eq!(&s[2..], &[Step::Swallow, Step::Pass, Step::Pass, Step::Pass]);
        assert!(p.saved.is_empty());
    }

    #[test]
    fn w1_before_click() {
        // The review's `before_click`, the v6 limit 2 gone (W1): the summon's F5 with Shift, Ctrl, Ctrl+Alt or Ctrl+Win
        // held since before a click armed the field, so no key message showed those modifiers; its WM_HOTKEY. Their
        // key-ups show them: after the table's refusal the field records again at the last of them, and the next
        // attempt, F6, is recorded; after the row's own value (Unchanged) nothing records and nothing more is
        // swallowed. In v6 ten F6 attempts were swallowed here.
        let cw = Mods { ctrl: true, alt: false, shift: false, win: true };
        for (m, ups) in [(S, vec![SHIFT]), (C, vec![CONTROL]), (CA, vec![MENU, CONTROL]), (cw, vec![CONTROL, LWIN])] {
            for same in [false, true] {
                let a = hk(m, F5);
                let mut p = Page::new(a, hk(C, L), if same { Slot::Summon } else { Slot::History });
                p.kb.down.extend(ups.iter().copied());
                p.kb.down.push(F5);
                assert_eq!(p.hotkey(a), Step::Recorded(a), "{m:?}");
                let want = if same { Outcome::Unchanged } else { Outcome::Refused(Refusal::SameAs(Slot::Summon)) };
                assert_eq!(p.outcomes, vec![want], "{m:?}");
                let s: Vec<Step> = ups.iter().map(|vk| p.u(*vk)).collect();
                assert_eq!(s, vec![Step::Swallow; ups.len()], "{m:?}");
                let after = if same { Phase::Off } else { Phase::Armed };
                assert_eq!(p.r.phase(), after, "{m:?} same {same}");
                if same {
                    assert_eq!([p.u(F5), p.d(F6), p.u(F6)], [Step::Pass; 3], "{m:?}");
                } else {
                    assert_eq!([p.u(F5), p.d(F6), p.u(F6)], [Step::Swallow, Step::Swallow, Step::Recorded(hk(NO, F6))], "{m:?}");
                    assert_eq!(p.saved, vec![hk(NO, F6)]);
                }
            }
        }
        // The v6 limit 2 test's other cases: the next attempt, Ctrl+K, is recorded; Esc ends it at once; after
        // Unchanged, Tab goes to the window.
        let cf5 = hk(C, F5);
        let mut p = Page::new(cf5, hk(C, L), Slot::History);
        p.kb.down.push(CONTROL);
        let mut s = vec![p.hotkey(cf5), p.u(CONTROL)];
        assert_eq!(p.r.phase(), Phase::Armed);
        s.extend([p.u(F5), p.d(CONTROL), p.d(K), p.u(K), p.u(CONTROL)]);
        assert_eq!(only_result(&s), vec![Step::Recorded(cf5), Step::Recorded(hk(C, K))]);
        assert_eq!(p.saved, vec![hk(C, K)]);
        let mut p = Page::new(cf5, hk(C, L), Slot::History);
        p.kb.down.push(CONTROL);
        p.hotkey(cf5);
        assert_eq!(p.d(ESCAPE), Step::Cancelled);
        let cl = hk(C, L);
        let mut p = Page::new(cf5, cl, Slot::History);
        p.kb.down.push(CONTROL);
        assert_eq!(p.hotkey(cl), Step::Recorded(cl));
        assert_eq!(p.outcomes, vec![Outcome::Unchanged]);
        assert_eq!([p.u(CONTROL), p.u(L), p.d(TAB), p.u(TAB)], [Step::Swallow, Step::Pass, Step::Pass, Step::Pass]);
        assert_eq!(p.r.phase(), Phase::Off);
    }

    #[test]
    fn limit_2_a_modifier_up_retrieved_before_its_own_notification() {
        // What W1 leaves of the v6 limit 2: the model lets a notification be retrieved after key messages that came
        // later. Ctrl held since before the arm, the summon's Ctrl+F5, Ctrl let go, and that key-up retrieved before
        // the WM_HOTKEY: no message showed Ctrl, so the next attempt, Ctrl+K, is swallowed and nothing is said; the
        // field records again at its Ctrl key-up ("may" line 2). Esc ends it at once.
        let cf5 = hk(C, F5);
        let mut p = Page::new(cf5, hk(C, L), Slot::History);
        p.kb.down.extend([CONTROL, F5]);
        let mut s = vec![p.u(CONTROL), p.hotkey(cf5), p.u(F5)];
        assert_eq!(p.r.phase(), Phase::Notified { recording: true, needs: C, shown: false });
        s.extend([p.d(CONTROL), p.d(K), p.u(K), p.u(CONTROL)]);
        let want = vec![Step::Refused(Refused::ModifiersOnly), Step::Recorded(cf5)];
        assert_eq!(only_result(&s), want, "the early key-up's line, the table's reason, then one attempt swallowed");
        assert_eq!(p.r.phase(), Phase::Armed);
        let mut p = Page::new(cf5, hk(C, L), Slot::History);
        p.kb.down.extend([CONTROL, F5]);
        p.u(CONTROL);
        p.hotkey(cf5);
        assert_eq!(p.d(ESCAPE), Step::Cancelled);
        assert_eq!(p.r.phase(), Phase::Off);
        // When the result ends the recording (the row's own value, Unchanged), the window's keys are swallowed until
        // Esc, a click or Ctrl pressed and let go: Tab moves nothing; Esc is passed on and ends it.
        let cl = hk(C, L);
        let mut p = Page::new(cf5, cl, Slot::History);
        p.kb.down.extend([CONTROL, L]);
        p.u(CONTROL);
        assert_eq!(p.hotkey(cl), Step::Recorded(cl));
        assert_eq!(p.outcomes, vec![Outcome::Unchanged]);
        assert_eq!([p.u(L), p.d(TAB), p.u(TAB)], [Step::Swallow; 3]);
        assert_eq!(p.d(ESCAPE), Step::Pass);
        assert_eq!(p.r.phase(), Phase::Off);
    }

    #[test]
    fn w1_esc_release_orders() {
        // The review's `esc_release_orders`: the summon holds Shift+Esc or Ctrl+Alt+Esc and history records; its
        // WM_HOTKEY cancels. The modifiers' key-downs seen or not (held since before the arm), Esc's own key-down
        // (ours) before the WM_HOTKEY, after it or not delivered, and Esc let go first or last: once every key is up
        // the recorder is Off and Tab and Esc go to the window. In v6 Esc let go last left Tab swallowed.
        for (m, mvks) in [(S, vec![SHIFT]), (CA, vec![CONTROL, MENU])] {
            let e = hk(m, ESCAPE);
            for seen in [false, true] {
                for esc_down in 0..3 {
                    for esc_first in [false, true] {
                        let mut p = Page::new(e, hk(C, L), Slot::History);
                        let mut s = vec![];
                        if seen {
                            s.extend(mvks.iter().map(|vk| p.d(*vk)));
                        } else {
                            p.kb.down.extend(mvks.iter().copied());
                        }
                        p.kb.down.push(ESCAPE);
                        let own = Input::KeyDown { vk: ESCAPE, repeat: false, mods: m, ours: true };
                        if esc_down == 0 {
                            s.push(p.take(own));
                        }
                        let c = p.hotkey(e);
                        assert_eq!(c, Step::Cancelled, "{m:?} {seen} {esc_down} {esc_first}");
                        if esc_down == 1 {
                            s.push(p.take(own));
                        }
                        if esc_first {
                            s.push(p.u(ESCAPE));
                        }
                        s.extend(mvks.iter().rev().map(|vk| p.u(*vk)));
                        if !esc_first {
                            s.push(p.u(ESCAPE));
                        }
                        let case = format!("{m:?} seen {seen} esc_down {esc_down} esc_first {esc_first}: {s:?}");
                        assert!(!s.iter().any(|x| matches!(x, Step::Recorded(_))), "{case}");
                        assert_eq!(p.r.phase(), Phase::Off, "{case}");
                        assert_eq!([p.d(TAB), p.u(TAB), p.d(ESCAPE), p.u(ESCAPE)], [Step::Pass; 4], "{case}");
                    }
                }
            }
        }
    }

    #[test]
    fn w1_esc_in_world_without_removing_any_messages() {
        // The review's World run, both release orders: the summon holds Shift+Esc, Shift held, then the field armed
        // and Esc pressed; the generator delivers Esc's key-down or not. Every seed ends Off.
        let (mut hidden, mut stuck) = (0, 0);
        for seed in 1..=128u64 {
            let mut w = World::new(seed);
            w.p = Page::new(hk(S, ESCAPE), hk(C, L), Slot::History);
            w.random = false;
            w.press(SHIFT);
            w.settle();
            w.p.r.step(Input::Arm);
            w.press(ESCAPE);
            hidden += usize::from(w.keys.is_empty());
            w.settle();
            assert!(!w.p.r.recording());
            let order = if seed % 2 == 0 { [SHIFT, ESCAPE] } else { [ESCAPE, SHIFT] };
            for vk in order {
                w.release(vk);
                w.settle();
            }
            stuck += usize::from(w.p.r.phase() != Phase::Off);
        }
        println!("Shift+Esc in the World, both release orders: Esc key-down not delivered {hidden}/128, not Off {stuck}/128");
        assert!(hidden > 0 && hidden < 128);
        assert_eq!(stuck, 0);
    }

    #[test]
    fn limit_7_a_key_up_that_never_arrives() {
        // W2: history records; F6 goes down and its key-up never reaches the window. Nothing at that moment; F6 is
        // saved at the next key-up that arrives, here Ctrl's, a combination pressed in this recording ("may" line 3,
        // with the gesture judged on delivered messages).
        let mut p = Page::new(hk(NO, F5), hk(C, L), Slot::History);
        assert_eq!(p.d(F6), Step::Swallow);
        p.kb.down.retain(|k| *k != F6);
        assert!(p.saved.is_empty(), "nothing at that moment");
        assert_eq!([p.d(CONTROL), p.u(CONTROL)], [Step::Swallow, Step::Recorded(hk(NO, F6))]);
        assert_eq!(p.saved, vec![hk(NO, F6)]);
        assert_eq!(p.t.row(Slot::History).stored, hk(NO, F6));
        // The same in the World: never line 2 on delivered messages holds, and F6 is saved at the Ctrl key-up.
        let mut w = World::new(5);
        w.p = Page::new(hk(NO, F5), hk(C, L), Slot::History);
        w.random = false;
        w.press(F6);
        w.settle();
        w.release_lost(F6);
        w.press(CONTROL);
        w.settle();
        assert!(w.p.saved.is_empty());
        w.release(CONTROL);
        w.settle();
        assert_eq!(w.p.saved, vec![hk(NO, F6)]);
        // Esc before that cancels it: nothing is saved and the recording ends.
        let mut p = Page::new(hk(NO, F5), hk(C, L), Slot::History);
        p.d(F6);
        p.kb.down.retain(|k| *k != F6);
        assert_eq!(p.d(ESCAPE), Step::Cancelled);
        assert_eq!([p.u(ESCAPE), p.d(CONTROL), p.u(CONTROL)], [Step::Pass; 3]);
        assert!(p.saved.is_empty());
        assert_eq!(p.r.phase(), Phase::Off);
    }

    #[test]
    fn w4_mixed_limits() {
        // The review's `mixed_limits`, limits 1 and 3 together: the summon holds Ctrl+F5 and history records. Ctrl
        // tapped, Ctrl again, K, then F5, its WM_HOTKEY retrieved after the first key-down. The overtaken chord gives
        // the table's reason and saves nothing; the tap's key-up ends the drain, so K starts an attempt and Ctrl+K,
        // pressed in that gesture, is saved after the reason ("may" line 3).
        let cf5 = hk(C, F5);
        let mut p = Page::new(cf5, hk(C, L), Slot::History);
        p.kb.owned = vec![cf5, hk(C, L)];
        let mut s = vec![p.d(CONTROL), p.hotkey(cf5), p.u(CONTROL), p.d(CONTROL), p.d(K)];
        let own = Input::KeyDown { vk: F5, repeat: false, mods: C, ours: true };
        p.kb.down.push(F5);
        s.push(p.take(own));
        s.extend([p.u(K), p.u(CONTROL)]);
        assert_eq!(only_result(&s), vec![Step::Recorded(cf5), Step::Recorded(hk(C, K))]);
        assert!(matches!(p.outcomes[..], [Outcome::Refused(Refusal::SameAs(Slot::Summon)), Outcome::Changed { .. }]));
        assert_eq!(p.saved, vec![hk(C, K)]);
    }

    #[test]
    fn w4_four_plus_one() {
        // The review's `four_plus_one`, limit 1's routing case: the summon holds Shift+Tab and history records.
        // Shift tapped (its key-down seen or not), Shift again, Tab; the WM_HOTKEY is retrieved first and gives Leave.
        // The tap's key-up ends the drain, so the chord's own key messages go to the window: its Tab key-down, if
        // delivered, goes to the dialog manager and the focus moves one more control back.
        let st = hk(S, TAB);
        for seen in [false, true] {
            let mut p = Page::new(st, hk(C, L), Slot::History);
            let mut s = vec![];
            if seen {
                s.push(p.d(SHIFT));
            } else {
                p.kb.down.push(SHIFT);
            }
            s.extend([p.hotkey(st), p.u(SHIFT), p.d(SHIFT)]);
            p.kb.down.push(TAB);
            let own = Input::KeyDown { vk: TAB, repeat: false, mods: S, ours: true };
            let tab = if p.r.swallowing() { p.take(own) } else { Step::Pass };
            s.push(tab);
            s.extend([p.u(TAB), p.u(SHIFT)]);
            let mut want = if seen { vec![Step::Swallow] } else { vec![] };
            want.extend([Step::Leave, Step::Swallow, Step::Pass, Step::Pass, Step::Pass, Step::Pass]);
            assert_eq!(s, want, "seen {seen}");
            assert_eq!(p.r.phase(), Phase::Off);
        }
    }

    #[test]
    fn limit_6_the_first_chord_after_a_hand_edit() {
        // A hand edit ends the recording while no key is held. The drain reads no key state, so it lasts until a key
        // message shows none held: the first chord with a modifier after it, Ctrl+Tab here, is swallowed ("may" line
        // 2, by V2's own rule). A plain key first ends the drain and is passed on.
        let mut p = Page::new(hk(NO, F6), hk(C, L), Slot::History);
        assert_eq!(p.edit(Slot::Summon, hk(NO, F7), false).1, Step::Cancelled);
        assert_eq!([p.d(CONTROL), p.d(TAB), p.u(TAB), p.u(CONTROL)], [Step::Swallow; 4]);
        assert_eq!(p.r.phase(), Phase::Off);
        assert_eq!([p.d(CONTROL), p.d(TAB)], [Step::Pass; 2], "the next one goes where it goes today");
        let mut p = Page::new(hk(NO, F6), hk(C, L), Slot::History);
        p.edit(Slot::Summon, hk(NO, F7), false);
        assert_eq!(p.d(K), Step::Pass);
        assert_eq!(p.r.phase(), Phase::Off);
    }

    // ---------------------------------------------------------------- the bar's three "never" lines

    /// One message in the thread's queue, with the gesture its key went down or up in.
    #[derive(Clone, Copy, Debug)]
    enum Msg {
        Key { down: bool, vk: u16, repeat: bool, mods: Mods, gesture: u32 },
        Hot { id: i32, hk: Hotkey, gesture: u32 },
    }

    const COMBOS: [Hotkey; 10] = [
        Hotkey { ctrl: true, alt: false, shift: false, win: false, virtual_key: K },
        Hotkey { ctrl: true, alt: false, shift: false, win: false, virtual_key: F5 },
        Hotkey { ctrl: false, alt: false, shift: true, win: false, virtual_key: TAB },
        Hotkey { ctrl: false, alt: false, shift: true, win: false, virtual_key: ESCAPE },
        Hotkey { ctrl: false, alt: false, shift: false, win: false, virtual_key: F5 },
        Hotkey { ctrl: false, alt: false, shift: false, win: false, virtual_key: F6 },
        Hotkey { ctrl: true, alt: true, shift: false, win: false, virtual_key: K },
        Hotkey { ctrl: true, alt: false, shift: false, win: false, virtual_key: L },
        Hotkey { ctrl: false, alt: false, shift: true, win: false, virtual_key: F6 },
        Hotkey { ctrl: true, alt: false, shift: false, win: false, virtual_key: TAB },
    ];
    const PHYSICAL: [u16; 10] = [CONTROL, MENU, SHIFT, K, L, F5, F6, TAB, ESCAPE, ENTER];

    /// The window side over the fake system, and a person pressing keys at random. Key messages keep their order; a
    /// WM_HOTKEY, once posted, is retrieved ahead of every key message still queued, and its own key-down may come
    /// before it, after it or not at all. A key-up may never be delivered (W2). Hand edits come in the mailbox drain
    /// after any message is retrieved (a key message for the field in hand or not), inside the hub's apply, and between
    /// messages.
    struct World {
        g: Rng,
        p: Page,
        held: Vec<u16>,
        keys: VecDeque<Msg>,
        /// Posted WM_HOTKEY, each with the messages still to be retrieved before it is due.
        posted: Vec<(u32, Msg)>,
        gesture: u32,
        /// Every physical key-down that was not a repeat, with its gesture.
        pressed: Vec<(u32, u16)>,
        /// The gesture on delivered messages (W2): the main keys whose key-down, or WM_HOTKEY, was retrieved since the
        /// last key-up retrieved. It ends after the first key-up that arrives.
        delivered: Vec<u16>,
        random: bool,
        /// Results from key messages, results from WM_HOTKEY, saves, changes, other outcomes, dropped Records, rows
        /// changed by hand edits, of those with a key message in hand, key-ups not delivered, saves whose main key's
        /// key-up never arrived, Esc let go last.
        seen: [u64; 13],
    }

    impl World {
        fn new(seed: u64) -> World {
            let mut g = Rng(seed);
            let mut sys = Sys::default();
            for c in COMBOS {
                if g.next() % 8 == 0 {
                    sys.others.push(c);
                }
            }
            let (summon, history) = (g.pick(&COMBOS), g.pick(&COMBOS));
            let slot = if g.next() % 2 == 0 { Slot::Summon } else { Slot::History };
            let p = Page::with(sys, summon, history, slot);
            World { g, p, held: vec![], keys: VecDeque::new(), posted: vec![], gesture: 0, pressed: vec![], delivered: vec![], random: true, seen: [0; 13] }
        }
        fn mods(&self) -> Mods {
            Keys { down: self.held.clone(), owned: vec![] }.mods()
        }
        fn press(&mut self, vk: u16) {
            if self.held.is_empty() {
                self.gesture += 1;
            }
            let repeat = self.held.contains(&vk);
            if !repeat {
                self.held.push(vk);
                self.pressed.push((self.gesture, vk));
            }
            let mods = self.mods();
            let key = Msg::Key { down: true, vk, repeat, mods, gesture: self.gesture };
            let combo = mods.with(vk);
            let id = self.p.sys.ours.iter().find(|(_, h)| **h == combo).map(|(id, _)| i32::from(*id));
            match id {
                Some(id) if !repeat || self.g.next() % 3 == 0 => {
                    let due = (self.g.next() % 4) as u32;
                    self.posted.push((due, Msg::Hot { id, hk: combo, gesture: self.gesture }));
                    if self.g.next() % 2 == 0 {
                        self.keys.push_back(key);
                    }
                }
                _ => self.keys.push_back(key),
            }
        }
        fn release(&mut self, vk: u16) {
            if self.random && self.g.next() % 12 == 0 {
                self.release_lost(vk);
                return;
            }
            self.held.retain(|h| *h != vk);
            let mods = self.mods();
            self.keys.push_back(Msg::Key { down: false, vk, repeat: false, mods, gesture: self.gesture });
        }
        /// A key let go whose key-up never reaches the window (W2).
        fn release_lost(&mut self, vk: u16) {
            self.held.retain(|h| *h != vk);
            self.seen[8] += 1;
        }
        fn slot(&mut self) -> Slot {
            if self.g.next() % 2 == 0 { Slot::Summon } else { Slot::History }
        }
        fn edit(&mut self, in_hand: bool) {
            let (slot, to) = (self.slot(), self.g.pick(&COMBOS));
            let yielded = self.p.t.row(slot).status == Status::Yielded;
            let before = self.p.sys.ours.clone();
            let (adopted, _) = self.p.edit(slot, to, in_hand);
            if yielded {
                // PR 6 (F10): a hand edit of a row handed to the foreground releases nothing: the row held no id,
                // and the other row's id stays.
                self.seen[12] += 1;
                if let Adopted::Held { released, .. } = adopted {
                    assert_eq!(released, None, "a yielded row released an id on a hand edit");
                }
                for (id, h) in &before {
                    assert_eq!(self.p.sys.ours.get(id), Some(h), "a hand edit of a yielded row released id {id} ({h:?})");
                }
            }
            if matches!(adopted, Adopted::Held { .. }) {
                self.seen[6] += 1;
                self.seen[7] += u64::from(in_hand);
            }
        }
        /// PR 6 (F10): the guard's reconcile between messages, with each row wanted or not at random (the foreground
        /// blocking it or not) and the foreground new or not: rows are handed over and back while recording.
        fn reconcile(&mut self) {
            let wants = [self.g.next() % 2 == 0, self.g.next() % 2 == 0];
            let fresh = self.g.next() % 2 == 0;
            let done = self.p.t.reconcile(|s| if s == Slot::Summon { wants[0] } else { wants[1] }, fresh, &mut self.p.sys);
            self.seen[11] += done.yielded.len() as u64;
        }
        /// One message retrieved and handled; `false` when the queue is empty.
        fn process(&mut self) -> bool {
            let msg = if let Some(i) = self.posted.iter().position(|(due, _)| *due == 0) {
                self.posted.remove(i).1
            } else if let Some(m) = self.keys.pop_front() {
                m
            } else if !self.posted.is_empty() {
                self.posted.remove(0).1
            } else {
                return false;
            };
            for (due, _) in self.posted.iter_mut() {
                *due = due.saturating_sub(1);
            }
            if self.random && self.g.next() % 10 == 0 {
                let in_hand = matches!(msg, Msg::Key { .. }) && self.p.r.swallowing();
                self.edit(in_hand);
            }
            match msg {
                Msg::Key { down: true, vk, repeat: false, .. } if !is_modifier(vk) => self.delivered.push(vk),
                Msg::Hot { hk, .. } => self.delivered.push(hk.virtual_key),
                _ => {}
            }
            match msg {
                Msg::Key { down, vk, repeat, mods, gesture } => {
                    if self.p.r.swallowing() {
                        let i = if down { Input::KeyDown { vk, repeat, mods, ours: self.p.holds(mods.with(vk)) } } else { Input::KeyUp { vk, mods } };
                        if let Step::Recorded(hk) = self.p.r.step(i) {
                            self.seen[0] += 1;
                            self.apply(hk, gesture);
                        }
                    }
                }
                Msg::Hot { id, hk, gesture } => match self.p.t.pressed(id, hk) {
                    Ok(_) if self.p.r.recording() => {
                        if let Step::Recorded(h) = self.p.r.step(Input::Hotkey(hk)) {
                            self.seen[1] += 1;
                            self.apply(h, gesture);
                        }
                    }
                    Ok(_) => self.p.summoned += 1,
                    Err(_) => {}
                },
            }
            if let Msg::Key { down: false, .. } = msg {
                self.delivered.clear();
            }
            true
        }
        /// The hub, checked against never lines 1 and 2.
        fn apply(&mut self, hk: Hotkey, gesture: u32) {
            let during = if self.random && self.g.next() % 6 == 0 { Some((self.slot(), self.g.pick(&COMBOS))) } else { None };
            self.p.fail_save = self.random && self.g.next() % 5 == 0;
            let (saves, edits) = (self.p.saved.len(), self.p.edits);
            // What the system holds before the change. An edit that changes no row registers nothing.
            let mut held: BTreeMap<u16, Hotkey> = self.p.sys.ours.clone();
            let out = self.p.hub(hk, during);
            if self.p.edits != edits {
                // Dropped (V2): nothing saved, nothing armed; the only registrations are the edit's own.
                assert_eq!(out, Done::Dropped);
                assert_eq!(self.p.line, Line::Text(FILE_CHANGED));
                self.seen[5] += 1;
                assert_eq!(self.p.saved.len(), saves, "a dropped Record saved");
                assert!(!self.p.r.recording(), "a dropped Record armed the field");
                // The baseline is what the edit left, taken inside the hub before the drop was decided: a release on
                // the way to `Dropped` shows as a missing id below (R4).
                held = self.p.after_edit.clone().expect("the hub took a snapshot after its edit");
            }
            match out {
                Done::Table(Outcome::Changed { .. }) => self.seen[3] += 1,
                _ => {
                    self.seen[4] += 1;
                    // Never line 1 (SAFE-402): a change that did not succeed releases nothing that was held.
                    for (id, h) in &held {
                        assert_eq!(self.p.sys.ours.get(id), Some(h), "{out:?} released id {id} ({h:?})");
                    }
                }
            }
            // Never line 2, on delivered messages (W2): a combination given to the save has a main key whose key-down,
            // or our own WM_HOTKEY for it, arrived in the gesture of the message that gave it.
            for h in &self.p.saved[saves..] {
                self.seen[2] += 1;
                let vk = h.virtual_key;
                assert!(self.delivered.contains(&vk), "saved {h:?}; delivered gesture {:?}; physical gesture {gesture}, pressed {:?}", self.delivered, self.pressed);
                // Saves the physical gesture would not allow: the main key went down in an earlier one, whose key-up
                // never arrived.
                self.seen[9] += u64::from(!self.pressed.contains(&(gesture, vk)));
            }
        }
        fn tick(&mut self) {
            match self.g.next() % 18 {
                16 | 17 => self.reconcile(),
                0..=4 => {
                    let vk = self.g.pick(&PHYSICAL);
                    self.press(vk);
                }
                5..=8 => {
                    if !self.held.is_empty() {
                        let vk = self.g.pick(&self.held.clone());
                        self.release(vk);
                    }
                }
                9..=13 => {
                    self.process();
                }
                14 => {
                    if self.g.next() % 2 == 0 {
                        self.p.slot = self.slot();
                        self.p.r.step(Input::Arm);
                    }
                }
                _ => {
                    if self.g.next() % 4 == 0 {
                        self.p.r.step(Input::Cancel);
                    } else {
                        self.edit(false);
                    }
                }
            }
        }
        fn settle(&mut self) {
            while self.process() {}
        }
        /// Never line 3: with the queue retrieved, Esc pressed and let go, then every key let go, nothing is left.
        fn esc_ends(&mut self) {
            self.random = false;
            self.settle();
            if self.held.contains(&ESCAPE) {
                self.release(ESCAPE);
                self.settle();
            }
            self.press(ESCAPE);
            self.settle();
            assert!(!self.p.r.recording(), "Esc left it recording: {:?}", self.p.r.phase());
            // Both release orders (W1): Esc first, or every other key first and Esc last.
            let esc_last = self.g.next() % 2 == 0;
            self.seen[10] += u64::from(esc_last);
            if !esc_last {
                self.release(ESCAPE);
                self.settle();
            }
            while let Some(&vk) = self.held.iter().rev().find(|k| **k != ESCAPE) {
                self.release(vk);
                self.settle();
            }
            if esc_last {
                self.release(ESCAPE);
                self.settle();
            }
            assert_eq!(self.p.r.phase(), Phase::Off, "a state Esc and letting go did not end");
        }
    }

    /// `n` random sequences of 120 events each from `seed`, every sequence ending with never line 3's check.
    fn the_bar(seed: u64, n: u32) -> [u64; 13] {
        let mut seen = [0u64; 13];
        let mut g = Rng(seed);
        for _ in 0..n {
            let mut w = World::new(g.next() | 1);
            for _ in 0..120 {
                w.tick();
            }
            w.esc_ends();
            for (a, b) in seen.iter_mut().zip(w.seen) {
                *a += b;
            }
        }
        println!("the bar, seed {seed:#x}, {n} sequences: key results, hotkey results, saves, changes, other outcomes, dropped, rows edited, of those in hand, key-ups lost, saves past a lost key-up, Esc let go last, rows handed over, hand edits of handed-over rows = {seen:?}");
        seen
    }

    #[test]
    fn never_1_no_old_hotkey_released_on_a_change_that_failed() {
        let seen = the_bar(0x5AFE_0402_0000_0001, 4_000);
        assert!(seen[4] > 0 && seen[5] > 0, "refusals and dropped Records were reached: {seen:?}");
        assert!(seen[11] > 0 && seen[12] > 0, "PR 6: rows handed over, and hand edits of them: {seen:?}");
    }

    #[test]
    fn never_2_nothing_saved_whose_main_key_was_not_pressed_in_that_gesture() {
        let seen = the_bar(0x5AFE_0002_0000_0002, 4_000);
        // Counted: results the recorder gave on a key message (seen[0]) and on WM_HOTKEY (seen[1]), and combinations
        // given to the save (seen[2]), whichever message gave them.
        assert!(seen[0] > 0 && seen[1] > 0 && seen[2] > 0, "results from key messages and from WM_HOTKEY, and saves: {seen:?}");
        assert!(seen[8] > 0, "key-ups that never arrive: {seen:?}");
        assert!(seen[11] > 0, "PR 6: rows handed over: {seen:?}");
    }

    #[test]
    fn never_3_esc_ends_every_state() {
        let seen = the_bar(0x5AFE_0003_0000_0003, 4_000);
        assert!(seen[6] > 0 && seen[7] > 0, "hand edits, with a key in hand too: {seen:?}");
        assert!(seen[8] > 0 && seen[10] > 0 && seen[10] < 4_000, "lost key-ups, and Esc let go first and last: {seen:?}");
        assert!(seen[11] > 0 && seen[12] > 0, "PR 6: rows handed over, and hand edits of them: {seen:?}");
    }

    #[test]
    fn rearm_after_a_refused_result() {
        let mut r = armed();
        let s = chord(&mut r, &[CONTROL, K], &[K]);
        assert_eq!(s[2], Step::Recorded(hk(C, K)));
        assert_eq!(r.phase(), Phase::Draining { recording: false });
        assert!(!r.recording() && r.swallowing());
        r.rearm();
        assert_eq!(r.phase(), Phase::Draining { recording: true });
        assert!(r.recording());
        assert_eq!(r.step(up(CONTROL, NO)), Step::Swallow);
        assert_eq!(r.phase(), Phase::Armed);
        let mut r = armed();
        r.step(Input::Hotkey(hk(NO, F13)));
        r.rearm();
        assert_eq!(r.phase(), Phase::Armed, "no drain was entered");
    }

    // ---------------------------------------------------------------- the reviewers' sequences

    #[test]
    fn x_input_traces() {
        let mut r = armed();
        let ours = hk(CAS, F9);
        assert_eq!(r.step(Input::Hotkey(ours)), Step::Recorded(ours));
        r.rearm();
        assert_eq!(r.phase(), Phase::Notified { recording: true, needs: CAS, shown: false });
        let other = hk(CAS, F11);
        assert_eq!(r.step(Input::Hotkey(other)), Step::Recorded(other), "a second hotkey of ours is a new result");
        // K406's opening: Ctrl alone, then the summon.
        let mut r = armed();
        assert_eq!(run(&mut r, &[down(CONTROL, C), up(CONTROL, NO)]), vec![Step::Swallow, Step::Refused(Refused::ModifiersOnly)]);
        assert_eq!(r.phase(), Phase::Armed);
    }

    #[test]
    fn n_shift_with_the_numeric_pad() {
        // NumLock on: Shift + Num 7 arrives as Home; Shift let go first, then Num 7's key-up arrives as Num 7.
        let mut r = armed();
        let s = run(&mut r, &[down(SHIFT, S), down(0x24, S), up(SHIFT, NO), up(0x67, NO)]);
        assert_eq!(s, vec![Step::Swallow, Step::Swallow, Step::Recorded(hk(S, 0x24)), Step::Pass]);
        assert_eq!(r.step(Input::Arm), Step::Armed);
        assert_eq!(only_result(&chord(&mut r, &[CONTROL, MENU, K], &[K, MENU, CONTROL])), vec![Step::Recorded(hk(CA, K))]);
    }

    #[test]
    fn n_ctrl_pause_and_ctrl_numlock() {
        let mut r = armed();
        let s = run(&mut r, &[down(CONTROL, C), down(0x03, C), up(CONTROL, NO), up(0x13, NO)]);
        assert_eq!(&s[2..], &[Step::Recorded(hk(C, 0x03)), Step::Pass]);
        let mut r = armed();
        let s = run(&mut r, &[down(CONTROL, C), down(0x13, C), up(CONTROL, NO), up(0x90, NO)]);
        assert_eq!(&s[2..], &[Step::Recorded(hk(C, 0x13)), Step::Pass]);
    }

    #[test]
    fn n_input_method_key_up_differs() {
        // The key-down mapped back to K; its key-up still VK_PROCESSKEY.
        let mut r = armed();
        let s = run(&mut r, &[down(CONTROL, C), down(K, C), up(PROCESS_KEY, C), up(CONTROL, NO)]);
        assert_eq!(s, vec![Step::Swallow, Step::Swallow, Step::Recorded(hk(C, K)), Step::Swallow]);
        assert_eq!(r.phase(), Phase::Off);
    }

    #[test]
    fn n_enter_key_up_ahead_of_overtaken_modifier_downs() {
        // Armed by Enter; WM_HOTKEY overtakes Enter's key-up and the chord's modifier key-downs; the table refuses.
        let ours = hk(CAS, F9);
        let mut r = armed();
        assert_eq!(r.step(Input::Hotkey(ours)), Step::Recorded(ours));
        r.rearm();
        let mut kb = Keys::default();
        let tail = [kb.u(ENTER), kb.d(CONTROL), kb.d(MENU), kb.d(SHIFT), kb.u(F9), kb.u(SHIFT), kb.u(MENU), kb.u(CONTROL)];
        assert_eq!(run(&mut r, &tail), vec![Step::Swallow; 8], "no modifiers-only refusal over K-407's reason");
        assert_eq!(r.phase(), Phase::Armed);
    }

    #[test]
    fn o_r4b_a_lost_key_up_never_traps() {
        // Ctrl, Alt, Delete down; only Delete's key-up returns. The keyboard state still says Ctrl and Alt.
        let mut r = armed();
        let s = run(&mut r, &[down(CONTROL, C), down(MENU, CA), down(0x2E, CA), up(0x2E, CA)]);
        assert_eq!(s[3], Step::Recorded(hk(CA, 0x2E)));
        r.rearm();
        // Esc ends it with Ctrl and Alt still claimed down.
        assert_eq!(r.step(down(ESCAPE, CA)), Step::Cancelled);
        assert!(!r.recording());
        // A fresh key ends the drain that follows.
        assert_eq!(r.step(down(K, CA)), Step::Pass);
        assert_eq!(r.phase(), Phase::Off);
    }

    #[test]
    fn o_r5_a_new_combination_while_draining() {
        // After a typed result the table refused, a fresh main key starts a new attempt: F13 is recorded.
        let mut r = armed();
        let mut kb = Keys::default();
        let s = run(&mut r, &[kb.d(CONTROL), kb.d(MENU), kb.d(SHIFT), kb.d(F9), kb.u(F9)]);
        assert_eq!(s[4], Step::Recorded(hk(CAS, F9)));
        r.rearm(); // SameAs(Summon)
        let s = run(&mut r, &[kb.d(F13), kb.u(F13), kb.u(SHIFT), kb.u(MENU), kb.u(CONTROL)]);
        assert_eq!(only_result(&s), vec![Step::Recorded(hk(CAS, F13))]);
        assert_eq!(r.phase(), Phase::Off);
        // After our own hotkey's result it does not (V1): F13 is swallowed with the rest, and the field records again
        // once the modifiers are let go. Known limit 4.
        let ours = hk(CAS, F9);
        let mut r = armed();
        let mut kb = Keys::default();
        run(&mut r, &[kb.d(CONTROL), kb.d(MENU), kb.d(SHIFT)]);
        assert_eq!(r.step(Input::Hotkey(ours)), Step::Recorded(ours));
        r.rearm(); // SameAs(Summon)
        let tail = [kb.u(F9), kb.d(F13), kb.u(F13), kb.u(SHIFT), kb.u(MENU), kb.u(CONTROL)];
        assert_eq!(run(&mut r, &tail), vec![Step::Swallow; 6]);
        assert_eq!(r.phase(), Phase::Armed);
    }

    #[test]
    fn o_r7_esc_tab_enter_with_each_modifier() {
        let win = Mods { win: true, ..NO };
        let alt = Mods { alt: true, ..NO };
        for (m, mvk) in [(NO, None), (C, Some(CONTROL)), (alt, Some(MENU)), (S, Some(SHIFT)), (win, Some(LWIN))] {
            for key in [ESCAPE, TAB, ENTER] {
                let mut r = armed();
                let mut seq = vec![];
                if let Some(v) = mvk {
                    seq.push(down(v, m));
                }
                seq.push(down(key, m));
                seq.push(up(key, m));
                if let Some(v) = mvk {
                    seq.push(up(v, NO));
                }
                let got = only_result(&run(&mut r, &seq));
                let want = match key {
                    ESCAPE => vec![Step::Cancelled],
                    TAB if !m.ctrl && !m.alt && !m.win => vec![Step::Leave],
                    ENTER if !m.any() => vec![Step::Armed],
                    _ => vec![Step::Recorded(hk(m, key))],
                };
                assert_eq!(got, want, "{m:?} {key:#04x}");
                assert!(!r.swallowing() || r.recording(), "nothing left draining: {m:?} {key:#04x} {:?}", r.phase());
            }
        }
    }

    #[test]
    fn o_r12_a_modifier_held_through_the_arm_counts() {
        let mut r = armed();
        let s = run(&mut r, &[rep(CONTROL, C), rep(CONTROL, C), down(K, C), up(K, C), up(CONTROL, NO)]);
        assert_eq!(only_result(&s), vec![Step::Recorded(hk(C, K))]);
    }

    #[test]
    fn o_r1_all_144_orders_record_once() {
        fn perms(v: &[u16]) -> Vec<Vec<u16>> {
            if v.len() <= 1 {
                return vec![v.to_vec()];
            }
            (0..v.len())
                .flat_map(|i| {
                    let mut rest = v.to_vec();
                    let x = rest.remove(i);
                    perms(&rest).into_iter().map(move |mut p| {
                        p.insert(0, x);
                        p
                    })
                })
                .collect()
        }
        let mut n = 0;
        for press in perms(&[CONTROL, MENU, SHIFT]) {
            for release in perms(&[CONTROL, MENU, SHIFT, K]) {
                let mut r = armed();
                let mut keys = press.clone();
                keys.push(K);
                let s = chord(&mut r, &keys, &release);
                assert_eq!(only_result(&s), vec![Step::Recorded(hk(CAS, K))], "{press:?} {release:?}");
                assert_eq!(r.phase(), Phase::Off, "{press:?} {release:?}");
                n += 1;
            }
        }
        assert_eq!(n, 144);
    }

    /// X's v2 `inputs` run, every sequence: each one's steps, with `rearm` after a result when the table refuses it.
    fn x2_trace(list: &[Input], rearm: bool) -> (Vec<Step>, Phase) {
        // A WM_HOTKEY comes only for a combination a row holds, so a key-down of the same combination is ours (T1).
        let owned: Vec<Hotkey> = list.iter().filter_map(|i| if let Input::Hotkey(h) = i { Some(*h) } else { None }).collect();
        let mut r = Recorder::OFF;
        let mut steps = vec![];
        for &i in list {
            let i = match i {
                Input::KeyDown { vk, repeat, mods, .. } => Input::KeyDown { vk, repeat, mods, ours: owned.contains(&mods.with(vk)) },
                other => other,
            };
            let s = r.step(i);
            if rearm && matches!(s, Step::Recorded(_)) {
                r.rearm();
            }
            steps.push(s);
        }
        (steps, r.phase())
    }

    #[test]
    fn x2_review_sequences() {
        use Input::{Arm, Hotkey as Own};
        let f = 0x74;
        let (n, c, s) = (NO, C, S);
        let ca = CA;
        let cas = CAS;
        let d = down;
        let u = up;
        let h = |vk: u16, m: Mods| m.with(vk);
        use Step::{Armed as A, Cancelled as X, Leave as Lv, Recorded as R};
        let two = Step::Refused(Refused::TwoMainKeys);
        let mo = Step::Refused(Refused::ModifiersOnly);
        let dr = |recording| Phase::Draining { recording };
        let nt = |recording, needs, shown| Phase::Notified { recording, needs, shown };
        // Name, inputs, rearm after a result, what a person notices, the phase at the end. None of them ends in a
        // refusal for a key the person pressed that the form allows (S1).
        type Case = (&'static str, Vec<Input>, bool, Vec<Step>, Phase);
        let cases: Vec<Case> = vec![
            ("shift numpad", vec![Arm, d(16, s), d(0x24, s), u(16, n), u(0x67, n), d(17, c), d(0x24, c), u(0x24, c), u(17, n)], true, vec![A, R(h(0x24, s)), R(h(0x24, c))], Phase::Armed),
            // Ctrl went down before the arm and no key message showed it; its key-up shows it (W1) and ends the
            // notification's drain, and the Enter that follows arms the field again.
            ("stale enter", vec![Arm, Own(h(13, c)), u(17, n), d(13, n), u(13, n)], true, vec![A, R(h(13, c)), A], Phase::Armed),
            ("k406 three ups before last two modifiers", vec![Arm, u(13, n), d(17, c), d(18, ca), d(16, cas), u(0x7e, cas), u(17, Mods { alt: true, ..s })], false, vec![A], Phase::Armed),
            ("chord before modifier ups", vec![Arm, u(13, n), d(17, c), d(18, ca), d(16, cas), d(0x7c, cas), u(0x7c, cas)], false, vec![A, R(h(0x7c, cas))], dr(false)),
            ("ctrl printscreen", vec![Arm, d(17, c), u(0x2c, c), u(17, n)], false, vec![A, mo], Phase::Armed),
            ("ctrl j", vec![Arm, d(17, c), u(74, c), u(17, n)], false, vec![A, mo], Phase::Armed),
            ("quiet", vec![Arm, Own(h(f, n)), d(f, c), u(f, c), u(17, n)], true, vec![A, R(h(f, n)), R(h(f, c))], Phase::Armed),
            ("renamed", vec![Arm, d(0x24, n), u(0x67, n), d(0x24, c), u(0x24, c), u(17, n)], false, vec![A, Step::Refused(Refused::Form { error: FormError::NoModifier, pressed: h(0x24, n) }), R(h(0x24, c))], Phase::Off),
            ("rearm", vec![Arm, d(f, n), Arm, u(f, n)], false, vec![A, A], Phase::Armed),
            ("start held", vec![Arm, u(f, n)], false, vec![A], Phase::Armed),
            ("esc", vec![Arm, d(f, n), d(27, n), u(27, n), Arm, u(f, n)], false, vec![A, X, A], Phase::Armed),
            ("own", vec![Arm, Own(h(f, n)), d(f, n), u(f, n)], true, vec![A, R(h(f, n))], Phase::Armed),
            ("own esc", vec![Arm, Own(h(27, s))], false, vec![A, X], nt(false, s, false)),
            ("own tab", vec![Arm, Own(h(9, s))], false, vec![A, Lv], nt(false, s, false)),
            ("two", vec![Arm, d(75, c), Own(h(f, c)), u(f, c), u(75, c), u(17, n)], false, vec![A, two], Phase::Armed),
            ("two then matched", vec![Arm, d(75, c), d(76, c), Own(h(f, c))], false, vec![A, two], nt(true, c, true)),
            ("drain", vec![Arm, d(75, c), u(75, c), u(13, n)], false, vec![A, R(h(75, c))], dr(false)),
            ("enter", vec![Arm, d(13, n), u(13, n), d(75, c), u(75, c), d(13, c)], false, vec![A, A, R(h(75, c))], Phase::Off),
            ("space", vec![Arm, u(32, n), d(75, c), u(75, c), d(32, c)], false, vec![A, R(h(75, c))], Phase::Off),
            ("overtaken", vec![Arm, Own(h(f, c)), u(13, n), d(17, c), u(17, n)], false, vec![A, R(h(f, c))], Phase::Off),
            ("remembered release", vec![Arm, d(75, n), d(76, n), u(75, n), d(f, n), u(76, n)], false, vec![A, two, R(h(f, n))], Phase::Off),
        ];
        assert_eq!(cases.len(), 21);
        for (name, list, rearm, want, end) in cases {
            let (steps, got) = x2_trace(&list, rearm);
            assert_eq!(only_result(&steps), want, "{name}");
            assert_eq!(got, end, "{name}");
        }
    }

    #[test]
    fn the_recorder_is_small() {
        println!("recorder bytes {}", std::mem::size_of::<Recorder>());
        assert!(std::mem::size_of::<Recorder>() <= 16);
    }

    // ---------------------------------------------------------------- properties over random inputs

    /// A small deterministic generator, so a failure repeats.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn pick<T: Copy>(&mut self, v: &[T]) -> T {
            v[(self.next() % v.len() as u64) as usize]
        }
    }

    fn random_input(g: &mut Rng) -> Input {
        let keys = [CONTROL, MENU, SHIFT, LWIN, K, L, F9, F13, F15, ESCAPE, TAB, ENTER, PROCESS_KEY, 0x24, 0x67, 0x7B];
        let mods = Mods { ctrl: g.next() % 2 == 0, alt: g.next() % 3 == 0, shift: g.next() % 3 == 0, win: g.next() % 7 == 0 };
        match g.next() % 21 {
            0 => Input::Arm,
            1 => Input::Cancel,
            20 => Input::Edited { in_hand: g.next() % 2 == 0 },
            2 | 3 => Input::Hotkey(hk(mods, g.pick(&[F9, F11, 0x74, ESCAPE]))),
            4..=11 => Input::KeyDown { vk: g.pick(&keys), repeat: g.next() % 5 == 0, mods, ours: g.next() % 4 == 0 },
            _ => Input::KeyUp { vk: g.pick(&keys), mods },
        }
    }

    #[test]
    fn esc_always_ends_recording_and_a_bare_key_up_ends_the_drain() {
        let mut g = Rng(0x9E37_79B9_7F4A_7C15);
        for _ in 0..2_000 {
            let mut r = Recorder::OFF;
            for _ in 0..(g.next() % 40) {
                r.step(random_input(&mut g));
            }
            let was = r.recording();
            let mods = Mods { ctrl: g.next() % 2 == 0, ..NO };
            let s = r.step(down(ESCAPE, mods));
            assert!(!r.recording(), "Esc left it recording: {:?}", r.phase());
            if was {
                assert_eq!(s, Step::Cancelled);
            }
            r.step(up(CONTROL, NO));
            assert!(!r.swallowing(), "a drain survived a key-up leaving no modifier held: {:?}", r.phase());
        }
    }

    #[test]
    fn every_refusal_is_by_form_modifiers_only_or_two_main_keys() {
        // No sequence ends in a refusal other than these four, and each is earned. A form refusal names a key that
        // went down (or our own hotkey), with exactly the error `form` gives it; the one exception is the unmapped
        // input-method key, VK_PROCESSKEY, which `form` may accept and the recorder refuses as `NotAKey` (C1). Two
        // main keys means two distinct main keys went down since the attempt began. Modifiers-only comes at a
        // modifier's key-up leaving none held, and so does its case of Win alone.
        let mut g = Rng(0x0DDB_A11C_0FFE_E123);
        let mut seen = [0u32; 4];
        for _ in 0..2_000 {
            let mut r = Recorder::OFF;
            let mut mains: Vec<u16> = vec![];
            for _ in 0..60 {
                let i = random_input(&mut g);
                if let Input::KeyDown { vk, repeat: false, ours: false, .. } | Input::Hotkey(Hotkey { virtual_key: vk, .. }) = i {
                    if !is_modifier(vk) && !mains.contains(&vk) {
                        mains.push(vk);
                    }
                }
                let step = r.step(i);
                if let Step::Refused(why) = step {
                    match why {
                        Refused::Form { error, pressed } => {
                            seen[0] += 1;
                            assert!(mains.contains(&pressed.virtual_key), "{pressed:?} never went down: {mains:?}");
                            if pressed.virtual_key == PROCESS_KEY {
                                assert_eq!(error, FormError::NotAKey, "{pressed:?}");
                            } else {
                                assert_eq!(form(pressed).err(), Some(error), "{pressed:?}");
                            }
                        }
                        Refused::ModifiersOnly => {
                            seen[1] += 1;
                            assert!(matches!(i, Input::KeyUp { vk, mods } if is_modifier(vk) && !mods.any()), "{i:?}");
                        }
                        Refused::WinAlone => {
                            seen[2] += 1;
                            assert!(matches!(i, Input::KeyUp { vk, mods } if is_modifier(vk) && !mods.any()), "{i:?}");
                        }
                        Refused::TwoMainKeys => {
                            seen[3] += 1;
                            assert!(mains.len() >= 2, "two main keys with {mains:?}");
                        }
                    }
                }
                if matches!(step, Step::Armed | Step::Refused(_) | Step::Recorded(_) | Step::Cancelled | Step::Leave) || !r.recording() {
                    mains.clear();
                }
            }
        }
        assert!(seen.iter().all(|n| *n > 0), "each reason was reached: {seen:?}");
    }

    #[test]
    fn nothing_is_recorded_whose_main_key_was_not_pressed() {
        let mut g = Rng(0x1234_5678_9ABC_DEF1);
        for _ in 0..2_000 {
            let mut r = Recorder::OFF;
            // The non-repeat key-downs since the attempt began, each with the modifiers it went down with.
            let mut pressed: Vec<Hotkey> = vec![];
            for _ in 0..60 {
                let i = random_input(&mut g);
                match r.step(i) {
                    Step::Recorded(got) => {
                        let by_key = pressed.contains(&got);
                        let by_hotkey = i == Input::Hotkey(got);
                        assert!(by_key || by_hotkey, "recorded {got:?}, pressed {pressed:?}, last {i:?}");
                        pressed.clear();
                    }
                    Step::Armed | Step::Refused(_) | Step::Cancelled | Step::Leave => pressed.clear(),
                    _ if !r.recording() => pressed.clear(),
                    _ => {}
                }
                if let Input::KeyDown { vk, repeat: false, mods, ours: false } = i {
                    pressed.push(mods.with(vk));
                }
            }
        }
    }
}
