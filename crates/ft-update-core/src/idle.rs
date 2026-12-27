//! Decision 21. The host supplies monotonic elapsed time, random draws and a session snapshot.
use std::time::Duration;

const POLL: Duration = Duration::from_secs(5);
const MAX_SECONDS: u32 = 30 * 60;

#[derive(Clone, Copy, Debug, Default)]
pub struct Activity {
    /// Current tick and last input tick in milliseconds, absent when the query failed.
    pub input: Option<(u32, u32)>,
    pub window: bool,
    pub action: bool,
    pub plugin: bool,
    pub screenshot: bool,
}

impl Activity {
    fn idle(self) -> bool {
        self.input.is_some_and(|(now, last)| now.wrapping_sub(last) >= 300_000)
            && !self.window && !self.action && !self.plugin && !self.screenshot
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Schedule {
    next: Duration,
}

impl Schedule {
    pub(crate) fn start(now: Duration, urgent: bool, mut draw: impl FnMut() -> Option<u32>) -> Option<Self> {
        // Reject the incomplete bucket at the top of the range to avoid modulo bias.
        const COUNT: u32 = MAX_SECONDS + 1;
        const LIMIT: u32 = u32::MAX - u32::MAX % COUNT;
        let delay = if urgent {
            0
        } else {
            loop {
                let n = draw()?;
                if n < LIMIT {
                    break n % COUNT;
                }
            }
        };
        Some(Self { next: now + Duration::from_secs(delay.into()) })
    }

    pub(crate) fn wait(&self, now: Duration) -> Duration {
        self.next.saturating_sub(now)
    }

    pub(crate) fn poll(&mut self, now: Duration, sample: impl FnOnce() -> Activity) -> bool {
        if now < self.next {
            return false;
        }
        self.next = now + POLL;
        sample().idle()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_delay_and_rejection_boundary() {
        let now = Duration::from_secs(123);
        for n in 0..=MAX_SECONDS {
            let s = Schedule::start(now, false, || Some(n)).unwrap();
            assert_eq!(s.wait(now), Duration::from_secs(n.into()));
        }
        let mut draws = [u32::MAX, 1801].into_iter();
        assert_eq!(Schedule::start(now, false, || draws.next()).unwrap().wait(now), Duration::ZERO);
        assert!(Schedule::start(now, false, || None).is_none());
        assert_eq!(Schedule::start(now, true, || panic!()).unwrap().wait(now), Duration::ZERO);
    }

    #[test]
    fn delay_then_poll_every_five_seconds() {
        let mut s = Schedule::start(Duration::ZERO, false, || Some(42)).unwrap();
        assert!(!s.poll(Duration::from_millis(41999), || panic!()));
        assert!(!s.poll(Duration::from_secs(42), Activity::default));
        assert!(!s.poll(Duration::from_millis(46999), || panic!()));
        assert!(s.poll(Duration::from_secs(47), || Activity { input: Some((300_000, 0)), ..Activity::default() }));
    }

    #[test]
    fn five_minutes_even_across_wrap_and_all_activity_blocks() {
        let idle = Activity { input: Some((299_999, u32::MAX)), ..Activity::default() };
        assert!(idle.idle());
        for busy in [
            Activity { input: None, ..idle },
            Activity { input: Some((299_998, u32::MAX)), ..idle },
            Activity { window: true, ..idle },
            Activity { action: true, ..idle },
            Activity { plugin: true, ..idle },
            Activity { screenshot: true, ..idle },
        ] {
            assert!(!busy.idle());
        }
    }
}
