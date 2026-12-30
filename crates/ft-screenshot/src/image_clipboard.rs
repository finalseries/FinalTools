//! The image copy (SC-REQ-301–303): one packed bitmap and no other format.
//! Acceptance builds leave this module out, so they cannot write a real copy.
use crate::made::Number;
use ft_screenshot::output::{
    capture::Clipboard as Commit,
    copy::{Attempt, DibV5},
};
use windows::{
    core::Owned,
    Win32::{
        Foundation::{HANDLE, HGLOBAL, HWND},
        System::{DataExchange::*, Memory::*},
    },
};

/// The owner must be a window of the calling thread, never null.
// https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-setclipboarddata
pub fn adapter(owner: HWND) -> Commit {
    Box::new(move |dib| write(&mut System(owner), dib))
}

/// For the copies of [`adapter`] with this owner.
// https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-getclipboardowner
pub fn number(owner: HWND) -> Number {
    Box::new(move || unsafe {
        let number = GetClipboardSequenceNumber();
        // Read after the number, or it could be that of another program's copy.
        (number != 0 && GetClipboardOwner() == Ok(owner)).then_some(number)
    })
}

/// The Windows calls, so that tests can fail each one without a clipboard.
trait Clipboard {
    type Block;
    fn open(&mut self) -> bool;
    fn prepare(&mut self, bytes: &[u8]) -> Option<Self::Block>;
    fn empty(&mut self) -> bool;
    fn set(&mut self, block: Self::Block) -> bool;
    fn close(&mut self);
}

/// One attempt, without waiting. Opening comes first, so that a busy
/// clipboard does not cost a copy of the whole image every 10 ms. The old
/// contents go only once the block is complete. After that, only a refusal
/// by the system can lose them, and it has an outcome of its own.
fn write(clipboard: &mut impl Clipboard, dib: DibV5) -> Attempt<DibV5> {
    if !clipboard.open() {
        return Attempt::Busy(dib);
    }
    let outcome = if let Some(block) = clipboard.prepare(dib.as_bytes()) {
        if !clipboard.empty() {
            Attempt::Failed
        } else if clipboard.set(block) {
            Attempt::Committed
        } else {
            Attempt::Cleared
        }
    } else {
        Attempt::OutOfMemory
    };
    clipboard.close();
    outcome
}

struct System(HWND);

impl Clipboard for System {
    type Block = Owned<HGLOBAL>;

    fn open(&mut self) -> bool {
        unsafe { OpenClipboard(Some(self.0)) }.is_ok()
    }

    fn prepare(&mut self, bytes: &[u8]) -> Option<Self::Block> {
        // SAFETY: a private block with room for every byte, locked only while
        // it is filled. Owned frees it unless the clipboard takes it over.
        unsafe {
            let block = Owned::new(GlobalAlloc(GMEM_MOVEABLE, bytes.len()).ok()?);
            let at = GlobalLock(*block).cast::<u8>();
            if at.is_null() {
                return None;
            }
            at.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
            let _ = GlobalUnlock(*block);
            Some(block)
        }
    }

    fn empty(&mut self) -> bool {
        unsafe { EmptyClipboard() }.is_ok()
    }

    fn set(&mut self, block: Self::Block) -> bool {
        let taken = unsafe { SetClipboardData(DibV5::FORMAT, Some(HANDLE(block.0))) }.is_ok();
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
    use ft_screenshot::output::{
        copy::{prepare, Progress},
        Image,
    };
    use ft_shot_core::notice::Notice;

    const PIXELS: [u8; 8] = [1, 2, 3, 0, 5, 6, 7, 255];

    /// Refuses one named step. It has no access to the real clipboard.
    struct Fake {
        refuse: &'static str,
        steps: Vec<&'static str>,
        stored: Option<Vec<u8>>,
    }

    impl Fake {
        fn step(&mut self, name: &'static str) -> bool {
            self.steps.push(name);
            self.refuse != name
        }
    }

    impl Clipboard for Fake {
        type Block = Vec<u8>;
        fn open(&mut self) -> bool {
            self.step("open")
        }
        fn prepare(&mut self, bytes: &[u8]) -> Option<Vec<u8>> {
            self.step("prepare").then(|| bytes.to_vec())
        }
        fn empty(&mut self) -> bool {
            self.step("empty")
        }
        fn set(&mut self, block: Vec<u8>) -> bool {
            let taken = self.step("set");
            if taken {
                self.stored = Some(block);
            }
            taken
        }
        fn close(&mut self) {
            self.step("close");
        }
    }

    /// The first attempt of a real pending copy. None means it would retry.
    fn run(refuse: &'static str) -> (Option<Notice>, Fake) {
        let mut fake = Fake {
            refuse,
            steps: Vec::new(),
            stored: None,
        };
        let image = Image {
            width: 2,
            height: 1,
            bgra: &PIXELS,
        };
        let pending = prepare(&image).unwrap_or_else(|_| panic!("a valid image"));
        let notice = match pending.poll(0, |dib| write(&mut fake, dib)) {
            Progress::Retry { .. } => None,
            Progress::Finished(notice) => Some(notice),
        };
        (notice, fake)
    }

    #[test]
    fn old_contents_go_only_once_the_whole_image_is_ready() {
        let (notice, fake) = run("");
        assert_eq!(notice, Some(Notice::Copied));
        assert_eq!(fake.steps, ["open", "prepare", "empty", "set", "close"]);
        let stored = fake.stored.unwrap();
        assert_eq!(stored.len(), 124 + PIXELS.len());
        assert!(stored[124..] == PIXELS);

        // No lock is held, and nothing is allocated, while another program
        // has the clipboard.
        let (notice, fake) = run("open");
        assert_eq!(notice, None);
        assert_eq!(fake.steps, ["open"]);

        let (notice, fake) = run("prepare");
        assert_eq!(notice, Some(Notice::OutOfMemory));
        assert_eq!(fake.steps, ["open", "prepare", "close"]);

        let (notice, fake) = run("empty");
        assert_eq!(notice, Some(Notice::CopyFailed));
        assert_eq!(fake.steps, ["open", "prepare", "empty", "close"]);
    }

    #[test]
    fn a_refusal_after_emptying_is_reported_as_cleared() {
        let (notice, fake) = run("set");
        assert_eq!(notice, Some(Notice::CopyFailedCleared));
        assert_eq!(fake.steps, ["open", "prepare", "empty", "set", "close"]);
        assert!(fake.stored.is_none());
    }

    #[test]
    fn the_system_block_holds_every_byte() {
        let bytes: Vec<u8> = (0..=255).cycle().take(124 + 201 * 4).collect();
        let block = System(HWND::default()).prepare(&bytes).unwrap();
        // SAFETY: the block was allocated for at least this many bytes.
        let same = unsafe {
            assert!(GlobalSize(*block) >= bytes.len());
            let at = GlobalLock(*block).cast::<u8>();
            assert!(!at.is_null());
            let same = std::slice::from_raw_parts(at, bytes.len()) == bytes;
            let _ = GlobalUnlock(*block);
            same
        };
        assert!(same);
    }
}
