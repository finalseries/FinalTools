//! How busy the graphics card is with this program, from the system's own counters, the ones Task Manager shows. They are
//! read on a thread of their own: the first read may take a while.

use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::System::Performance::{
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhOpenQueryW, PDH_CSTATUS_NEW_DATA, PDH_CSTATUS_VALID_DATA,
    PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA,
};

/// A reading that is under way. Its thread ends with it.
pub struct Graphics {
    ask: Sender<()>,
    said: Receiver<Option<f64>>,
}

/// What a [`Graphics`] has to say.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Said {
    Wait,
    /// It counts: [`Graphics::ask`] may follow.
    Counts,
    /// The share since then, in percent; none where the system does not tell.
    Share(Option<f64>),
}

impl Graphics {
    pub fn begin() -> Graphics {
        let ((ask, asked), (say, said)) = (channel(), channel());
        let spawned = std::thread::Builder::new().name("graphics-share".into()).spawn(move || {
            let query = Query::of(std::process::id());
            let Some(query) = query else { return };
            // The word that it counts has no share to it.
            if say.send(None).is_ok() && asked.recv().is_ok() {
                let _ = say.send(query.share());
            }
        });
        drop(spawned);
        Graphics { ask, said }
    }

    /// Has the share read; it is said a moment later.
    pub fn ask(&self) {
        let _ = self.ask.send(());
    }

    pub fn said(&self, asked: bool) -> Said {
        match self.said.try_recv() {
            Ok(share) if asked => Said::Share(share),
            Ok(_) => Said::Counts,
            Err(TryRecvError::Empty) => Said::Wait,
            Err(TryRecvError::Disconnected) => Said::Share(None),
        }
    }
}

/// The counters of one program, read once.
struct Query {
    query: PDH_HQUERY,
    counter: PDH_HCOUNTER,
}

impl Query {
    fn of(pid: u32) -> Option<Query> {
        let mut query = PDH_HQUERY::default();
        // SAFETY: a new query into a local; `Query` closes it.
        if unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut query) } != 0 {
            return None;
        }
        let mut made = Query { query, counter: PDH_HCOUNTER::default() };
        let path = HSTRING::from(format!(r"\GPU Engine(pid_{pid}_*)\Utilization Percentage"));
        // SAFETY: the query is open, and the path and the counter outlive the calls.
        let counts = unsafe { PdhAddEnglishCounterW(made.query, &path, 0, &mut made.counter) == 0 && PdhCollectQueryData(made.query) == 0 };
        counts.then_some(made)
    }

    /// The share of the busiest part of the card since the query was made: a card's parts work side by side.
    fn share(&self) -> Option<f64> {
        let (mut bytes, mut count) = (0, 0);
        // SAFETY: the query is open; without a buffer the call only says how large one has to be.
        if unsafe { PdhCollectQueryData(self.query) } != 0 || unsafe { PdhGetFormattedCounterArrayW(self.counter, PDH_FMT_DOUBLE, &mut bytes, &mut count, None) } != PDH_MORE_DATA {
            return None;
        }
        // The names follow the items in the same buffer, so it is counted in items and is a little larger than they are.
        let mut items = vec![PDH_FMT_COUNTERVALUE_ITEM_W::default(); (bytes as usize).div_ceil(size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>())];
        // SAFETY: the buffer has at least `bytes` bytes and is aligned for the items.
        if unsafe { PdhGetFormattedCounterArrayW(self.counter, PDH_FMT_DOUBLE, &mut bytes, &mut count, Some(items.as_mut_ptr())) } != 0 {
            return None;
        }
        let valid = |i: &&PDH_FMT_COUNTERVALUE_ITEM_W| matches!(i.FmtValue.CStatus, PDH_CSTATUS_VALID_DATA | PDH_CSTATUS_NEW_DATA);
        // SAFETY: the format asked for is the double's.
        items.iter().take(count as usize).filter(valid).map(|i| unsafe { i.FmtValue.Anonymous.doubleValue }).filter(|v| v.is_finite()).reduce(f64::max)
    }
}

impl Drop for Query {
    fn drop(&mut self) {
        // SAFETY: the query was opened by `of` and is closed once.
        unsafe { PdhCloseQuery(self.query) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// Whether there is a card, and what it says, is the computer's: only that an answer comes is asked for here.
    #[test]
    fn it_answers_and_its_thread_ends_when_it_is_dropped() {
        let wait = |g: &Graphics, asked: bool| {
            let from = Instant::now();
            loop {
                match g.said(asked) {
                    Said::Wait if from.elapsed() < Duration::from_secs(60) => std::thread::sleep(Duration::from_millis(5)),
                    said => {
                        eprintln!("{said:?} after {:?}", from.elapsed());
                        return said;
                    }
                }
            }
        };
        let g = Graphics::begin();
        match wait(&g, false) {
            Said::Counts => {
                g.ask();
                assert!(matches!(wait(&g, true), Said::Share(share) if share.is_none_or(|s| s >= 0.0)));
            }
            said => assert_eq!(said, Said::Share(None), "the system has no such counters"),
        }
        drop(Graphics::begin());
    }
}
