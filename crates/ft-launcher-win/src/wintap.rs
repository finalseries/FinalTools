//! 单按 Win 键呼出 (04's REQ-440, REQ-441): which presses of the Win key are a tap, and what becomes of one. The keyboard
//! hook that asks is `takeback.rs`'s; nothing here calls the system.
//!
//! The press of Win goes to every program as it came, so Win with another key stays what it is. Only its release is
//! judged: a tap is a press with no other modifier down and no other key pressed before the release.

use std::time::{Duration, Instant};

use ft_prefs_core::dnd::Block;
use ft_prefs_core::prefs::FullscreenWinTap;

const LWIN: u16 = 0x5B;
const RWIN: u16 = 0x5C;

/// [`held`]'s bits.
pub const LEFT: u8 = 1;
pub const RIGHT: u8 = 2;

/// The key that goes in before the release of a tap: the system opens Start only when no key came between the press of
/// Win and its release. 0x97 is "Unassigned" in the Virtual-Key Codes table, so no program does anything with it.
/// (https://learn.microsoft.com/en-us/windows/win32/inputdev/virtual-key-codes)
///
/// Not 0xE8, unassigned as well: another program at the desk of 2026-12-27, which uses the Win key too, answers that key and kept
/// Start closed at the next tap, also with this program gone. In the same trial it left 0x97 alone.
pub const MASK: u16 = 0x97;

/// A Win key that is held repeats sooner than this, as [`crate::takeback`] has it for the keys it keeps. After more, its
/// release was missed (Win+L: the lock screen got it) and a press is a new one.
const SILENT: Duration = Duration::from_millis(1500);

/// What becomes of a tap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tap {
    /// It is the system's: Start opens.
    Start,
    /// Start stays closed, and nothing else comes of it.
    Nothing,
    Summon,
}

/// `on`: 单按 Win 键呼出. `block`: what the program in front asks for at the tap. Full screen comes before the list (REQ-440).
pub fn becomes(on: bool, fullscreen: FullscreenWinTap, block: Block) -> Tap {
    match (on, block) {
        (false, _) => Tap::Start,
        (true, Block { fullscreen: true, .. }) => match fullscreen {
            FullscreenWinTap::StartMenu => Tap::Start,
            FullscreenWinTap::Nothing => Tap::Nothing,
        },
        (true, Block { listed: true, .. }) => Tap::Start,
        (true, _) => Tap::Summon,
    }
}

/// What the hook kept that is on its way to the summon. Presses that come while one is on its way join it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Kept {
    /// A tap, and when the hook kept it; of two, the later one.
    pub tap: Option<Instant>,
    /// The summon's combination, for 抢回呼出快捷键.
    pub combination: bool,
}

impl Kept {
    /// With one press more: a tap, or (`None`) the combination.
    pub fn and(self, tap: Option<Instant>) -> Kept {
        Kept { tap: tap.or(self.tap), combination: self.combination || tap.is_none() }
    }

    /// The presses whose own switch is still on: `takes` is the combination's, `taps` the Win key's.
    pub fn wanted(self, takes: bool, taps: bool) -> Kept {
        Kept { tap: self.tap.filter(|_| taps), combination: self.combination && takes }
    }
}

/// A Win key that is down, as far as is known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Press {
    vk: u16,
    /// The press or its last repeat.
    last: Instant,
    alone: bool,
}

/// One key event. True: it is the release of a tap. `before`: the system has the key as down already; `others`: Ctrl, Alt,
/// Shift or the other Win key is down. Both are asked only at the press of a Win key or its repeat.
pub fn judge(press: &mut Option<Press>, vk: u16, down: bool, now: Instant, before: impl FnOnce() -> bool, others: impl FnOnce() -> bool) -> bool {
    if !matches!(vk, LWIN | RWIN) {
        if let Some(p) = press.as_mut().filter(|_| down) {
            p.alone = false;
        }
        return false;
    }
    if !down {
        return press.take_if(|p| p.vk == vk).is_some_and(|p| p.alone);
    }
    let held = before();
    match press {
        // The system has a key that repeats as down. One it has as up was let go, and that release was missed here alone.
        Some(p) if held && p.vk == vk && now.duration_since(p.last) < SILENT => p.last = now,
        _ => {
            // Nothing known of a key that is down already: it went down before the hook was in, and what was pressed with it
            // is not known either. Where a press is known, its release was missed, and the system may have missed it too.
            let unseen = press.is_none() && held;
            *press = Some(Press { vk, last: now, alone: !unseen && !others() });
        }
    }
    false
}

/// The Win keys that are down after one key event, one bit for each; `now`: before it. `tap`: the event ended a tap, for which no
/// other Win key was down, so one still noted had its release missed (Win+L).
pub fn held(now: u8, vk: u16, down: bool, tap: bool) -> u8 {
    let bit = match vk {
        LWIN => LEFT,
        RWIN => RIGHT,
        _ => return now,
    };
    match (down, tap) {
        (true, _) => now | bit,
        (false, true) => 0,
        (false, false) => now & !bit,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const E: u16 = 0x45;
    const CTRL: u16 = 0xA2;

    struct Keys {
        press: Option<Press>,
        now: Instant,
    }

    impl Keys {
        fn new() -> Keys {
            Keys { press: None, now: Instant::now() }
        }

        fn step(&mut self, vk: u16, down: bool, before: bool, others: bool) -> bool {
            self.now += Duration::from_millis(30);
            judge(&mut self.press, vk, down, self.now, || before, || others)
        }

        fn down(&mut self, vk: u16) {
            assert!(!self.step(vk, true, false, false), "a press is never a tap");
        }

        fn up(&mut self, vk: u16) -> bool {
            self.step(vk, false, true, false)
        }
    }

    /// REQ-440: either Win key, pressed and let go with nothing else, however long it is held.
    #[test]
    fn a_win_key_alone_is_a_tap() {
        for vk in [LWIN, RWIN] {
            let mut k = Keys::new();
            k.down(vk);
            assert!(k.up(vk));
            k.down(vk);
            for _ in 0..200 {
                assert!(!k.step(vk, true, true, false), "a repeat");
            }
            assert!(k.up(vk));
            assert!(!k.up(vk), "one tap is told once");
        }
    }

    /// REQ-440: Win+E and Win+L are not taps, also when the key is let go first, and the next tap is one again.
    #[test]
    fn another_key_before_the_release_makes_it_no_tap() {
        let mut k = Keys::new();
        k.down(LWIN);
        k.down(E);
        assert!(!k.up(E));
        assert!(!k.step(LWIN, true, true, false), "a repeat after E does not begin a new press");
        assert!(!k.up(LWIN));
        k.down(LWIN);
        k.down(CTRL);
        assert!(!k.up(LWIN), "a modifier pressed after Win counts too");
        k.down(LWIN);
        assert!(k.up(LWIN));
    }

    /// REQ-440: another modifier was down already. A key that is let go while Win is down was not pressed in between.
    #[test]
    fn a_modifier_held_before_makes_it_no_tap() {
        let mut k = Keys::new();
        assert!(!k.step(LWIN, true, false, true));
        assert!(!k.up(LWIN));
        k.down(E);
        k.down(LWIN);
        assert!(!k.up(E));
        assert!(k.up(LWIN));
    }

    /// Both Win keys: neither is alone.
    #[test]
    fn both_win_keys_are_no_tap() {
        let mut k = Keys::new();
        k.down(LWIN);
        assert!(!k.step(RWIN, true, false, true));
        assert!(!k.up(LWIN));
        assert!(!k.up(RWIN));
    }

    /// K-436: after Win+L the lock screen gets the release. The first tap after that is one, whatever the system has as down.
    #[test]
    fn the_first_tap_after_a_missed_release_is_one() {
        for before in [false, true] {
            let mut k = Keys::new();
            k.down(LWIN);
            k.down(0x4C);
            k.now += SILENT;
            assert!(!k.step(LWIN, true, before, false));
            assert!(k.up(LWIN));
        }
    }

    /// The release was missed here, but not by the system: the next press is a new one at once.
    #[test]
    fn a_press_of_a_key_the_system_has_as_up_is_a_new_one() {
        let mut k = Keys::new();
        k.down(LWIN);
        k.down(E);
        assert!(!k.step(LWIN, true, false, false));
        assert!(k.up(LWIN));
        k.down(LWIN);
        assert!(!k.step(LWIN, true, false, true), "with a modifier down it is no tap");
        assert!(!k.up(LWIN));
    }

    /// A press that joins one on its way takes nothing from it, and each counts only while its own switch is on.
    #[test]
    fn presses_on_their_way_are_kept_together() {
        let at = Instant::now();
        let later = at + Duration::from_millis(50);
        let tap = Kept::default().and(Some(at));
        let combination = Kept::default().and(None);
        assert_eq!(tap, Kept { tap: Some(at), combination: false });
        assert_eq!(combination, Kept { tap: None, combination: true });
        assert_eq!(tap.and(Some(later)), Kept { tap: Some(later), combination: false });
        let both = tap.and(None);
        assert_eq!(both, Kept { tap: Some(at), combination: true });
        assert_eq!(combination.and(Some(at)), both);
        assert_eq!(both.wanted(true, true), both);
        assert_eq!(both.wanted(true, false), combination, "the tap alone is the system's again");
        assert_eq!(both.wanted(false, true), tap);
        assert_eq!(both.wanted(false, false), Kept::default());
        assert_eq!(tap.wanted(true, false), Kept::default());
        assert_eq!(combination.wanted(false, true), Kept::default());
    }

    /// Each Win key counts until its own release, whichever goes up first; a tap leaves none.
    #[test]
    fn each_win_key_is_down_until_its_own_release() {
        let both = held(held(0, LWIN, true, false), RWIN, true, false);
        for (first, last) in [(LWIN, RWIN), (RWIN, LWIN)] {
            let one = held(both, first, false, false);
            assert_ne!(one, 0, "the other is still down");
            assert_eq!(held(one, last, true, false), one, "a repeat");
            assert_eq!(held(one, E, false, false), one);
            assert_eq!(held(one, last, false, false), 0);
        }
        assert_eq!(held(both, LWIN, false, true), 0, "the release of the other was missed");
    }

    /// The hook went in while Win was down: what was pressed with it is not known.
    #[test]
    fn a_win_key_down_before_the_hook_is_no_tap() {
        let mut k = Keys::new();
        assert!(!k.step(LWIN, true, true, false));
        assert!(!k.up(LWIN));
        assert!(!k.up(LWIN), "a release with no press known");
        k.down(LWIN);
        assert!(k.up(LWIN));
    }

    /// REQ-440 and REQ-441: off is the system's; full screen asks the setting, also for a listed program; the list alone
    /// leaves the key to the system.
    #[test]
    fn what_becomes_of_a_tap() {
        use FullscreenWinTap::{Nothing, StartMenu};
        let block = |fullscreen, listed| Block { fullscreen, listed };
        for full in [StartMenu, Nothing] {
            for b in [block(false, false), block(true, false), block(false, true), block(true, true)] {
                assert_eq!(becomes(false, full, b), Tap::Start);
            }
            assert_eq!(becomes(true, full, Block::NONE), Tap::Summon);
            assert_eq!(becomes(true, full, block(false, true)), Tap::Start);
        }
        for listed in [false, true] {
            assert_eq!(becomes(true, StartMenu, block(true, listed)), Tap::Start);
            assert_eq!(becomes(true, Nothing, block(true, listed)), Tap::Nothing);
        }
    }
}
