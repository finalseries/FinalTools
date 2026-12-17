//! 04-preferences' REQ-429: the dry run counts exactly what a settings change removes, over generated histories
//! of texts, images and pins, ages and lowered limits. Generated from a fixed seed.

mod common;

use common::*;
use ft_clip_core::history::Op;
use ft_clip_core::model::Time;
use ft_clip_core::settings::ClipSettings;

/// A small deterministic generator (xorshift64*).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

const DAY: i64 = 24 * 60 * MINUTE;

/// What `set_settings` removed: the items of the change it recorded, or none when it recorded nothing.
fn removed_by(h: &mut H, s: ClipSettings) -> usize {
    let before = h.store.log.len();
    h.h.set_settings(s, h.now, &mut h.store).expect("the settings are in range");
    match h.store.log[before..] {
        [] => 0,
        [ref c] => {
            assert!(matches!(c.op, Op::Remove), "a settings change records only a removal");
            c.removed.len()
        }
        _ => panic!("one settings change records at most one change"),
    }
}

#[test]
fn the_dry_run_counts_what_set_settings_removes() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let mut nonzero = 0;
    for round in 0..300 {
        let mut h = H::set_up(|s| {
            s.max_items = 40;
            s.retention_days = 30;
            s.image_total = 64 * 1024;
        });
        let items = 5 + rng.below(30);
        for i in 0..items {
            h.at(Time(T0.0 + (i as i64) * DAY / 2));
            let label = format!("r{round}-{i}");
            if rng.below(4) == 0 {
                let side = 8 + rng.below(40) as u32;
                h.copy_image(&label, picture((i % 250) as u8, side, side));
            } else {
                h.copy_text(&label);
            }
            if rng.below(6) == 0 {
                let _ = h.pin(&label);
            }
        }
        h.at(Time(T0.0 + (items as i64) * DAY / 2 + (rng.below(20) as i64) * DAY));
        let mut next = *h.h.settings();
        if rng.below(2) == 0 {
            next.max_items = 1 + rng.below(40) as u32;
        }
        if rng.below(2) == 0 {
            next.retention_days = 1 + rng.below(30) as u32;
        }
        if rng.below(2) == 0 {
            next.image_total = 1 + rng.below(64 * 1024);
        }
        if rng.below(3) == 0 {
            next.text_limit = 1 + rng.below(100);
        }
        let counted = h.h.would_remove(&next, h.now);
        let removed = removed_by(&mut h, next);
        assert_eq!(counted, removed, "round {round}: the dry run and the change disagree");
        if counted > 0 {
            nonzero += 1;
        }
    }
    assert!(nonzero > 100, "the generated changes remove something often enough ({nonzero} of 300)");
}

#[test]
fn the_dry_run_changes_nothing() {
    let mut h = H::set_up(|s| s.max_items = 10);
    for i in 0..10 {
        h.copy_text(&format!("t{i}"));
    }
    let before = h.store.log.len();
    let lower = ClipSettings { max_items: 3, ..*h.h.settings() };
    assert_eq!(h.h.would_remove(&lower, h.now), 7);
    assert_eq!(h.store.log.len(), before, "nothing recorded");
    assert_eq!(h.normal().len(), 10, "nothing removed");
    assert_eq!(h.h.settings().max_items, 10, "the settings are unchanged");
}

/// A lowered single-item limit applies to later copies only (REQ-237), so it removes nothing.
#[test]
fn a_lowered_single_item_limit_counts_nothing() {
    let mut h = H::new();
    for i in 0..5 {
        h.copy_text(&format!("long text {i}"));
    }
    let lower = ClipSettings { text_limit: 1, file_list_limit: 1, image_limit: 1, ..*h.h.settings() };
    assert_eq!(h.h.would_remove(&lower, h.now), 0);
}

/// 04-preferences' H1, the moving clock: at the exact one-day boundary 保留天数 1 removes nothing; one millisecond
/// later the same change, still agreed at zero, removes nothing and says it would now remove one. Only that count,
/// agreed, applies it.
#[test]
fn set_settings_if_at_the_one_day_boundary_asks_again() {
    let mut h = H::set_up(|_| {});
    h.at(T0).copy_text("a");
    let mut one = *h.h.settings();
    one.retention_days = 1;
    let edge = Time(T0.0 + DAY);
    let past = Time(edge.0 + 1);
    assert_eq!(h.h.would_remove(&one, edge), 0, "at the boundary the item stays");
    assert_eq!(h.h.would_remove(&one, past), 1, "a millisecond later it would go");
    let before = h.store.log.len();
    assert_eq!(h.h.set_settings_if(one, 0, past, &mut h.store), Ok(Err(1)), "agreed at zero, the count moved");
    assert_eq!(h.store.log.len(), before, "nothing was removed");
    assert_ne!(h.h.settings().retention_days, 1, "nothing was applied");
    assert_eq!(h.h.set_settings_if(one, 1, past, &mut h.store), Ok(Ok(())), "the count agreed again applies");
    assert_eq!(h.h.settings().retention_days, 1);
    assert_eq!(h.store.log.len(), before + 1, "one removal recorded");
    // At the boundary itself zero applies at once.
    let mut h = H::set_up(|_| {});
    h.at(T0).copy_text("a");
    assert_eq!(h.h.set_settings_if(one, 0, edge, &mut h.store), Ok(Ok(())));
    assert_eq!(h.h.would_remove(&one, edge), 0);
}

/// 04-preferences' H1, a copy during the question: ten items, 最大条数 to 3 counts seven; a copy arrives while the
/// question is open, so the confirmed seven no longer matches: nothing is applied and eight comes back.
#[test]
fn set_settings_if_after_a_copy_during_a_ten_to_three_question_asks_again() {
    let mut h = H::set_up(|s| s.max_items = 20);
    for i in 0..10 {
        h.at(Time(T0.0 + i * MINUTE)).copy_text(&format!("t{i}"));
    }
    let mut three = *h.h.settings();
    three.max_items = 3;
    let asked = Time(T0.0 + 10 * MINUTE);
    assert_eq!(h.h.would_remove(&three, asked), 7, "the question names seven");
    h.at(Time(asked.0 + MINUTE)).copy_text("late");
    let now = Time(asked.0 + 2 * MINUTE);
    let before = h.store.log.len();
    assert_eq!(h.h.set_settings_if(three, 7, now, &mut h.store), Ok(Err(8)), "seven confirmed, eight would go");
    assert_eq!(h.store.log.len(), before, "nothing removed");
    assert_eq!(h.h.settings().max_items, 20, "nothing applied");
    assert_eq!(h.h.set_settings_if(three, 8, now, &mut h.store), Ok(Ok(())), "eight, asked again and agreed, applies");
    assert_eq!(h.h.settings().max_items, 3);
}
