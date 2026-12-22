//! SC-REQ-127, 821. An allocation that fails must not end the process or lose
//! what the user typed.
use ft_shot_core::ocr::{Document, Jobs, OutOfMemory, Source, Text};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    ptr::null_mut,
};

thread_local!(static LIMIT: Cell<usize> = const { Cell::new(usize::MAX) });

struct Limited;

fn refused(size: usize) -> bool {
    LIMIT.try_with(|limit| size > limit.get()).unwrap_or(false)
}

// SAFETY: every call goes to the system allocator unchanged, or reports failure.
unsafe impl GlobalAlloc for Limited {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if refused(layout.size()) {
            return null_mut();
        }
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        System.dealloc(ptr, layout)
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        if refused(size) {
            return null_mut();
        }
        System.realloc(ptr, layout, size)
    }
}

#[global_allocator]
static ALLOCATOR: Limited = Limited;

/// Refuses any single allocation above `bytes` while `f` runs.
fn limited<T>(bytes: usize, f: impl FnOnce() -> T) -> T {
    LIMIT.set(bytes);
    let result = f();
    LIMIT.set(usize::MAX);
    result
}

const LARGE: usize = 1 << 16;
const SMALL: usize = 1 << 10;

fn large(unit: u8) -> Vec<u16> {
    vec![unit.into(); LARGE]
}

#[test]
fn a_result_too_large_for_memory_is_an_error() {
    let mut text = Text::default();
    assert!(limited(SMALL, || text.word(&large_word())).is_err());
    let recognised = large(b'a');
    assert_eq!(
        limited(SMALL, || Document::new(recognised)).err(),
        Some(OutOfMemory)
    );
}

fn large_word() -> [u16; 4096] {
    [b'a'.into(); 4096]
}

#[test]
fn an_edit_without_room_for_its_history_is_still_followed() {
    let mut doc = Document::new(large(b'a')).unwrap();
    doc.edited(&large(b'b')).unwrap();
    let (shorter, expected) = (vec![b'c' as u16; LARGE / 2], vec![b'c' as u16; LARGE / 2]);
    assert_eq!(limited(SMALL, || doc.edited(&shorter)), Err(OutOfMemory));
    assert!(doc.text() == expected);
    assert!(doc.dirty());
    assert!(doc.undo().unwrap().is_none());
    // Later edits work as before.
    doc.edited(&large(b'd')).unwrap();
    assert!(doc.undo().unwrap().is_some());
    assert!(doc.text() == expected);
}

#[test]
fn text_that_no_longer_fits_counts_as_an_uncopied_edit() {
    let mut doc = Document::new(vec![b'a'.into()]).unwrap();
    let typed = large(b'b');
    assert_eq!(limited(SMALL, || doc.edited(&typed)), Err(OutOfMemory));
    assert!(doc.dirty());
    // Never copy text other than what the window shows.
    assert_eq!(doc.copy(0..1).err(), Some(OutOfMemory));
    // The skipped edit is not part of any later undo step.
    doc.edited(&typed).unwrap();
    assert!(doc.undo().unwrap().is_none());
    let mut more = large(b'b');
    more.push(b'c'.into());
    doc.edited(&more).unwrap();
    doc.undo().unwrap().unwrap();
    assert!(doc.text() == typed);
    let copy = doc.copy(0..LARGE).unwrap().unwrap();
    doc.copied(copy);
    assert!(!doc.dirty());
}

#[test]
fn a_copy_without_memory_changes_nothing_and_undo_needs_no_room() {
    let mut doc = Document::new(large(b'a')).unwrap();
    doc.edited(&large(b'b')).unwrap();
    let copy = limited(SMALL, || doc.copy(0..LARGE));
    assert_eq!(copy.err(), Some(OutOfMemory));
    assert!(doc.dirty());
    assert!(limited(SMALL, || doc
        .undo()
        .is_ok_and(|change| change.is_some())));
    assert!(!doc.dirty());
    assert!(limited(SMALL, || doc
        .redo()
        .is_ok_and(|change| change.is_some())));
    assert!(doc.text() == large(b'b'));
}

#[test]
fn a_job_that_cannot_be_recorded_does_not_start() {
    let mut jobs = Jobs::default();
    let refused = limited(0, || jobs.start(Source::Capture, 0));
    assert_eq!(refused, Err(OutOfMemory));
    assert!(!jobs.active());
    assert!(jobs.start(Source::Capture, 0).unwrap().is_some());
}
