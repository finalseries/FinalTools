use super::*;
use std::cell::Cell;

fn source() -> Image<'static> {
    Image {
        width: 3,
        height: 2,
        bgra: &[
            19, 22, 31, 0, 255, 0, 5, 128, 32, 10, 200, 255, 6, 7, 8, 1, 8, 9, 10, 254, 0, 0, 0,
            255,
        ],
    }
}

// Read the declared masks and row direction independently of the writer.
// Avoid printing pixel values or whole buffers on assertion failures.
fn check_bitmap(dib: &DibV5, original: &Image<'_>) {
    let data = dib.as_bytes();
    let word = |i| u32::from_le_bytes(data[i..i + 4].try_into().unwrap());
    let header = word(0) as usize;
    assert_eq!(header, 124);
    assert_eq!(word(4), original.width);
    let height = word(8) as i32;
    assert_eq!(height.unsigned_abs(), original.height);
    assert_eq!(word(12), (32 << 16) | 1);
    assert_eq!(word(16), 3);
    assert_eq!(word(20) as usize, original.bgra.len());
    assert_eq!(word(56), u32::from_be_bytes(*b"sRGB"));
    assert_eq!(word(108), 4);
    for unused in [&data[24..40], &data[60..108], &data[112..header]] {
        assert!(unused.iter().all(|b| *b == 0));
    }
    let masks = [word(48), word(44), word(40), word(52)];
    assert_eq!(masks, [255, 255 << 8, 255 << 16, 255 << 24]);
    let stride = original.width as usize * 4;
    assert_eq!(data.len(), header + original.bgra.len());
    for (y, row) in original.bgra.chunks_exact(stride).enumerate() {
        let storage_y = if height < 0 {
            y
        } else {
            original.height as usize - 1 - y
        };
        for (x, pixel) in row.as_chunks::<4>().0.iter().enumerate() {
            let packed = word(header + storage_y * stride + x * 4);
            let channels = masks.map(|m| ((packed & m) >> m.trailing_zeros()) as u8);
            assert!(*pixel == channels);
        }
    }
}

#[test]
fn only_a_packed_v5_bitmap_is_transferred_on_success() {
    let pattern: Vec<u8> = (0..200 * 150)
        .flat_map(|i| [(i / 200) as u8, (i % 200) as u8, i as u8, 255])
        .collect();
    for image in [
        source(),
        Image {
            width: 1,
            height: 1,
            bgra: &[0, 0, 0, 255],
        },
        Image {
            width: 200,
            height: 150,
            bgra: &pattern,
        },
    ] {
        let mut clipboard = Vec::new();
        let result = prepare(&image).unwrap().poll(1_234, |dib| {
            clipboard.push((DibV5::FORMAT, dib));
            Attempt::Committed
        });
        assert!(matches!(result, Progress::Finished(Notice::Copied)));
        assert_eq!(clipboard.len(), 1);
        assert_eq!(clipboard[0].0, 17);
        check_bitmap(&clipboard[0].1, &image);
    }
}

#[test]
fn invalid_dimensions_and_lengths_are_rejected_before_allocation() {
    for (width, height, bgra) in [
        (0, 1, &[][..]),
        (1, 0, &[]),
        (1, 1, &[0; 3]),
        (1, 1, &[0; 5]),
        (u32::MAX, 1, &[]),
        (1, u32::MAX, &[]),
        (65_536, 65_536, &[]),
        (32_768, 32_768, &[]),
    ] {
        let result = pack(
            &Image {
                width,
                height,
                bgra,
            },
            |_, _| panic!("unexpected allocation"),
        );
        assert!(matches!(result, Err(Notice::CopyFailed)));
    }
}

#[test]
fn allocation_failure_returns_no_job() {
    let image = source();
    let result = pack(&image, |bytes, len| {
        assert!(bytes.is_empty());
        assert_eq!(len, 124 + image.bgra.len());
        Err(Notice::OutOfMemory)
    });
    assert!(matches!(result, Err(Notice::OutOfMemory)));
}

#[test]
fn busy_then_available_reuses_the_prepared_image() {
    let image = source();
    let mut job = prepare(&image).unwrap();
    let mut buffer = None;
    let mut clipboard = None;
    let mut now = 10_000;
    loop {
        let step = job.poll(now, |dib| {
            let address = dib.as_bytes().as_ptr();
            assert!(address == *buffer.get_or_insert(address));
            if now < 10_500 {
                Attempt::Busy(dib)
            } else {
                clipboard = Some(dib);
                Attempt::Committed
            }
        });
        match step {
            Progress::Retry { pending, at_ms } => {
                assert!(clipboard.is_none());
                assert!(at_ms > now && at_ms <= 11_000);
                now = at_ms;
                job = pending;
            }
            Progress::Finished(notice) => {
                assert_eq!(notice, Notice::Copied);
                assert_eq!(now, 10_500);
                check_bitmap(&clipboard.unwrap(), &image);
                break;
            }
        }
    }
}

struct Tracked<'a>(&'a Cell<u32>);

impl Drop for Tracked<'_> {
    fn drop(&mut self) {
        self.0.set(self.0.get() + 1);
    }
}

#[test]
fn three_seconds_of_contention_fail_at_one_second_and_release_once() {
    let drops = Cell::new(0);
    let mut job = Pending::new(Tracked(&drops));
    let start = 47_000;
    let mut now = start;
    let mut attempts = 0;
    let mut old_content = true;
    loop {
        let step = job.poll(now, |payload| {
            attempts += 1;
            assert!(now < start + 1_000);
            if now < start + 3_000 {
                Attempt::Busy(payload)
            } else {
                old_content = false;
                Attempt::Committed
            }
        });
        match step {
            Progress::Retry { pending, at_ms } => {
                assert_eq!(drops.get(), 0);
                assert!(at_ms > now && at_ms <= start + 1_000);
                now = at_ms;
                job = pending;
            }
            Progress::Finished(notice) => {
                assert_eq!(notice, Notice::CopyFailed);
                assert!(attempts > 1 && old_content);
                assert_eq!(now, start + 1_000);
                assert_eq!(drops.get(), 1);
                break;
            }
        }
    }
}

#[test]
fn early_and_late_ticks_never_issue_extra_attempts() {
    let job = Pending::new(());
    let Progress::Retry { pending, at_ms } = job.poll(50, Attempt::Busy) else {
        panic!()
    };
    let Progress::Retry {
        pending,
        at_ms: again,
    } = pending.poll(50, |_| panic!())
    else {
        panic!()
    };
    assert_eq!(again, at_ms);
    let Progress::Retry { pending, at_ms } = pending.poll(1_049, Attempt::Busy) else {
        panic!()
    };
    assert_eq!(at_ms, 1_050);
    let result = pending.poll(3_050, |_| panic!("late commit"));
    assert!(matches!(result, Progress::Finished(Notice::CopyFailed)));
}

#[test]
fn cancelling_a_retry_drops_its_payload_without_another_callback() {
    let drops = Cell::new(0);
    let progress = Pending::new(Tracked(&drops)).poll(0, Attempt::Busy);
    assert!(matches!(progress, Progress::Retry { .. }));
    assert_eq!(drops.get(), 0);
    drop(progress);
    assert_eq!(drops.get(), 1);
}

#[test]
fn only_success_transfers_ownership_and_all_other_commit_errors_are_terminal() {
    for expected in [Notice::Copied, Notice::CopyFailed, Notice::OutOfMemory] {
        let drops = Cell::new(0);
        let old_drops = Cell::new(0);
        let mut clipboard = Tracked(&old_drops);
        let result = Pending::new(Tracked(&drops)).poll(0, |payload| match expected {
            Notice::CopyFailed => Attempt::Failed,
            Notice::OutOfMemory => Attempt::OutOfMemory,
            _ => {
                clipboard = payload;
                Attempt::Committed
            }
        });
        assert!(matches!(result, Progress::Finished(n) if n == expected));
        let replaced = expected == Notice::Copied;
        assert_eq!(drops.get(), u32::from(!replaced));
        assert_eq!(old_drops.get(), u32::from(replaced));
        drop(clipboard);
        assert_eq!(drops.get(), 1);
        assert_eq!(old_drops.get(), 1);
    }
}
