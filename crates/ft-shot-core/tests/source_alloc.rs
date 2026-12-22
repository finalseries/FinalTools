//! 09: a picture too large for memory is an error, and no input can panic.
use ft_shot_core::source::{
    dib::{declares_alpha, from_clipboard, from_file, Alpha},
    scan::{gif, jpeg, png},
    Error, Jobs, Orientation, Pixels, Stage,
};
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

fn bitmap(size: u32, width: i32, height: i32, depth: u32, coding: u32, data: usize) -> Vec<u8> {
    let mut words = vec![size, width as u32, height as u32, 1 | depth << 16, coding];
    words.extend([0; 5]);
    words.extend([0x00ff_0000, 0xff00, 0xff, 0xff00_0000]);
    let mut out: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    out.resize(size as usize, 0);
    out.resize(out.len() + data, 1);
    out
}

fn file(dib: &[u8], rows: u32) -> Vec<u8> {
    [&b"BM\0\0\0\0\0\0\0\0"[..], &(14 + rows).to_le_bytes(), dib].concat()
}

#[test]
fn a_picture_without_room_is_out_of_memory() {
    let dib = bitmap(40, 64, 64, 32, 0, 64 * 64 * 4);
    let error = limited(1 << 10, || from_clipboard(&dib, Alpha::Ignored));
    assert_eq!(error.unwrap_err(), Error::OutOfMemory);
    assert!(limited(1 << 14, || from_clipboard(&dib, Alpha::Ignored)).is_ok());

    // A few bytes that claim an enormous picture, or one side beyond a pin's.
    for (width, height) in [(30_000, 30_000), (i32::MAX, 1), (i32::MAX, i32::MAX)] {
        let dib = bitmap(40, width, height, 8, 1, 1100);
        let error = limited(1 << 20, || from_clipboard(&dib, Alpha::Ignored));
        assert_eq!(error.unwrap_err(), Error::OutOfMemory);
    }
}

#[test]
fn only_exchanging_the_sides_needs_more_room() {
    for value in 1..=8 {
        let orientation = Orientation::new(value).unwrap();
        let pixels = Pixels::new(64, 64, vec![1; 64 * 64 * 4], false).unwrap();
        let turned = limited(1 << 10, || pixels.upright(orientation));
        let expected = orientation.swaps_sides().then_some(Error::OutOfMemory);
        assert_eq!(turned.err(), expected);
    }
}

#[test]
fn a_job_that_cannot_be_recorded_does_not_start() {
    let mut jobs = Jobs::default();
    let started = limited(0, || jobs.start((), Stage::Opening, 0));
    assert_eq!(started, Err(Error::OutOfMemory));
    assert!(!jobs.active());
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, end: usize) -> usize {
        (self.next() % end as u64) as usize
    }
}

#[test]
fn changed_bytes_never_panic_or_read_outside_the_input() {
    let mut seeds = Vec::new();
    for size in [40, 52, 56, 64, 108, 124] {
        for (depth, coding) in [(1, 0), (4, 0), (4, 2), (8, 0), (8, 1), (16, 0), (16, 3)] {
            seeds.push(bitmap(size, 5, 4, depth, coding, 1100));
        }
        for (depth, coding) in [(24, 0), (32, 0), (32, 3), (32, 6)] {
            seeds.push(bitmap(size, 5, -4, depth, coding, 1100));
        }
    }
    let others: [&[u8]; 3] = [
        b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x03\0\0\0\x02\x08\x06\0\0\0\0\0\0\0\0\0\0\0IEND",
        b"\xff\xd8\xff\xe1\0\x10Exif\0\0MM\0*\0\0\0\x08\xff\xc0\0\x0b\x08\0\x02\0\x03\x01\x01\x11\0\xff\xda\0\x08\x01\x01\0\0\x3f\0\x05\xff\xd9",
        b"GIF89a\x03\0\x02\0\x80\0\0\0\0\0\0\0\0\x2c\0\0\0\0\x01\0\x01\0\0\x02\x02\x4c\x01\0\x3b",
    ];
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    let mut decoded = 0;
    for round in 0..60_000 {
        let mut dib = seeds[round % seeds.len()].clone();
        for _ in 0..=random.below(3) {
            let anywhere = random.below(4) == 0;
            let at = random.below(if anywhere { dib.len() } else { 130 });
            let value = random.next() as u8;
            // Small and extreme values reach further than arbitrary ones.
            dib[at] = [value, value % 9, 0, 0xff][random.below(4)];
        }
        if random.below(8) == 0 {
            dib.truncate(random.below(dib.len()));
        }
        let rows = random.below(1200) as u32;
        limited(1 << 20, || {
            decoded += usize::from(from_clipboard(&dib, Alpha::AsDeclared).is_ok());
            decoded += usize::from(from_clipboard(&dib, Alpha::Ignored).is_ok());
            decoded += usize::from(from_file(&file(&dib, rows)).is_ok());
            declares_alpha(&dib);
        });

        let mut other = others[round % others.len()].to_vec();
        for _ in 0..=random.below(3) {
            let at = random.below(other.len());
            other[at] = [random.next() as u8, 0, 0xff][random.below(3)];
        }
        let _ = (png(&other), jpeg(&other), gif(&other));
    }
    // Enough of them got past the header to matter.
    assert!(decoded > 10_000, "{decoded}");
}
