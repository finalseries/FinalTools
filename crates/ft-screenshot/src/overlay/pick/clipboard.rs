//! The text this program writes to the clipboard: one colour code, or what
//! the user copies from a result window.
use super::Outcome;
use ft_screenshot::output::copy::Attempt;
use ft_shot_core::loupe::ColorCode;
use windows::{
    core::Owned,
    Win32::{
        Foundation::{HANDLE, HGLOBAL, HWND},
        System::{DataExchange::*, Memory::*},
    },
};

// https://learn.microsoft.com/windows/win32/dataxchg/standard-clipboard-formats
const CF_UNICODETEXT: u32 = 13;

/// The Windows calls, so that tests can fail each one without a clipboard.
pub(crate) trait Clipboard {
    type Block;
    fn prepare(&mut self, text: &str) -> Option<Self::Block>;
    fn open(&mut self) -> bool;
    fn empty(&mut self) -> bool;
    fn set(&mut self, block: Self::Block) -> bool;
    fn close(&mut self);
}

/// One attempt, without waiting. Everything that can fail early does so
/// before the old contents go. After that, only a refusal of a small and
/// complete block can lose them, and it has an outcome of its own.
pub(super) fn write(clipboard: &mut impl Clipboard, color: ColorCode) -> Outcome {
    let Some(block) = clipboard.prepare(&color.text()) else {
        return Attempt::OutOfMemory.into();
    };
    match put(clipboard, block) {
        Attempt::Busy(()) => Attempt::Busy(color).into(),
        Attempt::Cleared => Outcome::Cleared,
        Attempt::Committed => Attempt::Committed.into(),
        Attempt::Failed => Attempt::Failed.into(),
        Attempt::OutOfMemory => Attempt::OutOfMemory.into(),
    }
}

/// Replaces the contents with a block that is already complete.
pub(crate) fn put<C: Clipboard>(clipboard: &mut C, block: C::Block) -> Attempt<()> {
    if !clipboard.open() {
        return Attempt::Busy(());
    }
    let outcome = if !clipboard.empty() {
        Attempt::Failed
    } else if clipboard.set(block) {
        Attempt::Committed
    } else {
        Attempt::Cleared
    };
    clipboard.close();
    outcome
}

/// The units and a terminating zero, or None without memory. No buffer in
/// between: a failed Vec allocation would end the process.
pub(crate) fn block(text: impl Iterator<Item = u16> + Clone) -> Option<Owned<HGLOBAL>> {
    let mut units = text.chain([0]);
    let len = units.clone().count();
    let bytes = len.checked_mul(size_of::<u16>())?;
    // SAFETY: a private block with room for every unit, locked only while
    // it is filled. Owned frees it unless the clipboard takes it over.
    unsafe {
        let block = Owned::new(GlobalAlloc(GMEM_MOVEABLE, bytes).ok()?);
        let at = GlobalLock(*block).cast::<u16>();
        if at.is_null() {
            return None;
        }
        // A clone need not repeat what the original yields.
        let filled = (0..len).all(|i| units.next().map(|unit| at.add(i).write(unit)).is_some())
            && units.next().is_none();
        let _ = GlobalUnlock(*block);
        filled.then_some(block)
    }
}

/// The owner must be a window of the calling thread, never null.
// https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-setclipboarddata
pub(crate) struct System(pub HWND);

impl Clipboard for System {
    type Block = Owned<HGLOBAL>;

    fn prepare(&mut self, text: &str) -> Option<Self::Block> {
        block(text.encode_utf16())
    }

    fn open(&mut self) -> bool {
        unsafe { OpenClipboard(Some(self.0)) }.is_ok()
    }

    fn empty(&mut self) -> bool {
        unsafe { EmptyClipboard() }.is_ok()
    }

    fn set(&mut self, block: Self::Block) -> bool {
        let taken = unsafe { SetClipboardData(CF_UNICODETEXT, Some(HANDLE(block.0))) }.is_ok();
        if taken {
            // The system owns the memory from here on.
            std::mem::forget(block);
        }
        taken
    }

    fn close(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_shot_core::settings::ColorFormat;

    /// Refuses one named step. It has no access to the real clipboard.
    struct Fake {
        refuse: &'static str,
        steps: Vec<String>,
    }

    impl Fake {
        fn step(&mut self, name: &str) -> bool {
            self.steps.push(name.to_owned());
            self.refuse != name
        }
    }

    impl Clipboard for Fake {
        type Block = String;
        fn prepare(&mut self, text: &str) -> Option<String> {
            self.step("prepare").then(|| text.to_owned())
        }
        fn open(&mut self) -> bool {
            self.step("open")
        }
        fn empty(&mut self) -> bool {
            self.step("empty")
        }
        fn set(&mut self, block: String) -> bool {
            self.step("set") && self.step(&block)
        }
        fn close(&mut self) {
            self.step("close");
        }
    }

    fn run(refuse: &'static str) -> (Outcome, Vec<String>) {
        let mut fake = Fake {
            refuse,
            steps: Vec::new(),
        };
        let color = ColorCode::from_bgra([60, 43, 26, 255], ColorFormat::Hex);
        (write(&mut fake, color), fake.steps)
    }

    #[test]
    fn old_contents_go_only_after_the_text_is_ready_and_the_clipboard_is_ours() {
        let (outcome, steps) = run("");
        assert!(matches!(outcome, Outcome::Attempt(Attempt::Committed)));
        assert_eq!(
            steps,
            ["prepare", "open", "empty", "set", "#1A2B3C", "close"]
        );

        let (outcome, steps) = run("prepare");
        assert!(matches!(outcome, Outcome::Attempt(Attempt::OutOfMemory)));
        assert_eq!(steps, ["prepare"]);

        // No lock is held while waiting for the next attempt.
        let (outcome, steps) = run("open");
        assert!(matches!(outcome, Outcome::Attempt(Attempt::Busy(_))));
        assert_eq!(steps, ["prepare", "open"]);

        let (outcome, steps) = run("empty");
        assert!(matches!(outcome, Outcome::Attempt(Attempt::Failed)));
        assert_eq!(steps, ["prepare", "open", "empty", "close"]);
    }

    #[test]
    fn a_refusal_after_emptying_is_reported_as_cleared() {
        let (outcome, steps) = run("set");
        assert!(matches!(outcome, Outcome::Cleared));
        assert_eq!(steps, ["prepare", "open", "empty", "set", "close"]);
    }

    #[test]
    fn a_text_of_changing_length_never_leaves_its_block() {
        // Counted as one unit, then two or none at all.
        for units in [&[Some(1), None, Some(1), Some(2), None][..], &[Some(1)]] {
            let at = std::cell::Cell::new(0);
            let text = std::iter::from_fn(|| {
                let unit = units.get(at.get()).copied().flatten();
                at.set(at.get() + 1);
                unit
            });
            assert!(block(text).is_none());
        }
    }

    #[test]
    fn prepared_block_is_nul_terminated_utf16() {
        let text = "rgb(26, 43, 60)";
        let block = System(HWND::default()).prepare(text).unwrap();
        let expected: Vec<u16> = text.encode_utf16().chain([0]).collect();
        // SAFETY: the block was allocated for at least this many units.
        let actual = unsafe {
            let at = GlobalLock(*block).cast::<u16>();
            assert!(!at.is_null());
            let units = std::slice::from_raw_parts(at, expected.len()).to_vec();
            let _ = GlobalUnlock(*block);
            units
        };
        assert_eq!(actual, expected);
    }
}
