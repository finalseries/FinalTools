//! Reads the region on a thread of its own. The less time there is between two
//! frames, the faster the user can scroll and still leave a part of the last
//! view in the next one.
use crate::capture;
use ft_shot_core::{notice::Notice, region::DesktopRect};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{sync_channel, Receiver, SyncSender},
        Arc,
    },
    thread::{Builder, JoinHandle},
    time::Duration,
};

/// Frames that wait while one is added. Each can take many megabytes.
const WAITING: usize = 3;
/// Between two readings while nothing changes.
const REST: Duration = Duration::from_millis(8);

pub enum Frame {
    New(Vec<u8>),
    /// As the one before.
    Same,
    /// The lock screen or a prompt for rights is there.
    Away,
    /// It could not be read.
    Failed(Notice),
}

/// None while there is nothing to read.
type Read = Result<Option<Vec<u8>>, Notice>;

pub struct Reader {
    /// With each, whether it is the one that was asked for.
    frames: Option<Receiver<(Frame, bool)>>,
    asked: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Reader {
    fn drop(&mut self) {
        // A thread that waits to hand over a frame goes on, and ends.
        self.frames = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Reader {
    pub fn new(region: DesktopRect) -> Result<Self, Notice> {
        Self::with(move || read(region))
    }

    pub(super) fn with(read: impl FnMut() -> Read + Send + 'static) -> Result<Self, Notice> {
        let (to, frames) = sync_channel(WAITING);
        let asked = Arc::new(AtomicBool::new(false));
        let ask = asked.clone();
        let thread = Builder::new()
            .name("scroll-reader".into())
            .spawn(move || run(read, &to, &ask))
            .map_err(|_| Notice::OutOfMemory)?;
        Ok(Self {
            frames: Some(frames),
            asked,
            thread: Some(thread),
        })
    }

    /// Those that are there now, in the order they were read. No more than have
    /// room: new ones can come faster than they are added. Each one makes room
    /// only when it is taken.
    pub fn waiting(&self) -> impl Iterator<Item = Frame> + '_ {
        let frames = self.frames.iter().flat_map(Receiver::try_iter);
        frames.take(WAITING).map(|(frame, _)| frame)
    }

    /// Reads the screen as it is now, and hands over every frame up to that one,
    /// none left out: any of them can be the only one that links the others.
    /// Whether that one came. If not, the thread is gone.
    pub fn last<E>(&self, mut each: impl FnMut(Frame, bool) -> Result<(), E>) -> Result<bool, E> {
        self.asked.store(true, Ordering::Release);
        for (frame, last) in self.frames.iter().flatten() {
            each(frame, last)?;
            if last {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

fn read(region: DesktopRect) -> Read {
    let Some(shown) = capture::read(region)? else {
        return Ok(None);
    };
    let shown: &[u8] = shown.as_ref();
    let mut pixels = Vec::new();
    pixels
        .try_reserve_exact(shown.len())
        .map_err(|_| Notice::OutOfMemory)?;
    pixels.extend_from_slice(shown);
    Ok(Some(pixels))
}

fn run(mut read: impl FnMut() -> Read, to: &SyncSender<(Frame, bool)>, asked: &AtomicBool) {
    let mut last = None;
    loop {
        // Before it is read, so that it is not older than the question.
        let asked = asked.swap(false, Ordering::AcqRel);
        let read = read();
        // What comes after a gap has to show that it fits, also if it is as before.
        if !matches!(read, Ok(Some(_))) {
            last = None;
        }
        let frame = match read {
            Ok(None) => Frame::Away,
            Err(n) => Frame::Failed(n),
            Ok(Some(pixels)) => {
                let mark = mark(&pixels);
                if last == Some(mark) {
                    Frame::Same
                } else {
                    last = Some(mark);
                    Frame::New(pixels)
                }
            }
        };
        let wait = !matches!(frame, Frame::New(_));
        // Nobody asks any more.
        if to.send((frame, asked)).is_err() {
            return;
        }
        if wait {
            std::thread::sleep(REST);
        }
    }
}

/// Instead of a copy of the last frame.
fn mark(pixels: &[u8]) -> u64 {
    let mut mark = 0xcbf2_9ce4_8422_2325_u64;
    for part in pixels.chunks(8) {
        let mut bytes = [0; 8];
        bytes[..part.len()].copy_from_slice(part);
        mark = (mark ^ u64::from_le_bytes(bytes)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        mark ^= mark >> 29;
    }
    mark
}
