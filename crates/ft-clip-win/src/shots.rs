//! Finds the item a copy of the screenshot extension became (15-shots' REQ-1505). The extension says the clipboard's
//! sequence number right after its copy, and the engine handles that copy on its own: either may come first.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use ft_clip_core::model::{ItemId, Shot};

/// How long what was said of a copy waits for it: well over the time a read of a busy clipboard is tried for
/// ([`crate::engine::READ_DEADLINE_MS`]).
pub(crate) const PATIENCE: Duration = Duration::from_secs(5);

/// How many of the last image copies are remembered, and how many may be waited for.
const KEPT: usize = 16;

#[derive(Default)]
pub(crate) struct Shots {
    copied: VecDeque<(u32, ItemId)>,
    said: VecDeque<(u32, Shot, Instant)>,
}

impl Shots {
    /// Update `seq` became image item `id`. Returns what was said of it before.
    pub(crate) fn copied(&mut self, seq: u32, id: ItemId) -> Option<Shot> {
        push(&mut self.copied, (seq, id));
        let at = self.said.iter().position(|(s, ..)| *s == seq)?;
        self.said.remove(at).map(|(_, shot, _)| shot)
    }

    /// The extension made copy `seq`. Returns the item it became; when there is none yet, `shot` waits.
    pub(crate) fn said(&mut self, seq: u32, shot: Shot, now: Instant) -> Option<(ItemId, Shot)> {
        if let Some((_, id)) = self.copied.iter().rev().find(|(s, _)| *s == seq) {
            return Some((*id, shot));
        }
        self.said.retain(|(s, ..)| *s != seq);
        push(&mut self.said, (seq, shot, now));
        None
    }

    /// How long until the oldest one waiting is overdue.
    pub(crate) fn wait(&self, now: Instant) -> Option<Duration> {
        let (.., since) = self.said.front()?;
        Some(PATIENCE.saturating_sub(now.saturating_duration_since(*since)))
    }

    pub(crate) fn drop_overdue(&mut self, now: Instant) {
        self.said.retain(|(.., since)| now.saturating_duration_since(*since) < PATIENCE);
    }
}

fn push<T>(list: &mut VecDeque<T>, new: T) {
    if list.len() == KEPT {
        list.pop_front();
    }
    list.push_back(new);
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_clip_core::model::{ShotClass, Time};

    fn shot(at: i64) -> Shot {
        Shot { class: ShotClass::Shot, at: Time(at), program: Some("Chrome".into()) }
    }

    #[test]
    fn what_was_said_finds_its_copy_in_either_order() {
        let (mut s, now) = (Shots::default(), Instant::now());
        assert!(s.said(7, shot(1), now).is_none());
        assert!(s.copied(6, ItemId(1)).is_none(), "another copy");
        assert!(s.copied(7, ItemId(2)) == Some(shot(1)));
        assert!(s.wait(now).is_none(), "nothing waits any more");
        assert!(s.said(6, shot(2), now) == Some((ItemId(1), shot(2))));
    }

    #[test]
    fn what_no_copy_came_for_is_dropped_after_its_time() {
        let (mut s, now) = (Shots::default(), Instant::now());
        s.said(7, shot(1), now);
        s.said(8, shot(2), now + Duration::from_secs(2));
        assert_eq!(s.wait(now + Duration::from_secs(2)), Some(PATIENCE - Duration::from_secs(2)));
        s.drop_overdue(now + PATIENCE - Duration::from_millis(1));
        assert_eq!(s.said.len(), 2);
        s.drop_overdue(now + PATIENCE);
        assert!(s.copied(7, ItemId(1)).is_none());
        assert!(s.copied(8, ItemId(2)) == Some(shot(2)));
    }

    #[test]
    fn neither_list_grows_without_end() {
        let (mut s, now) = (Shots::default(), Instant::now());
        for n in 0..100 {
            s.said(n, shot(1), now);
            s.copied(1000 + n, ItemId(1));
        }
        assert_eq!((s.copied.len(), s.said.len()), (KEPT, KEPT));
    }
}
