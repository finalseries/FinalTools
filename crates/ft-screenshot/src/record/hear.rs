//! What the computer plays and what the microphone hears. Each source has a
//! thread of its own, for a device can take seconds to open. Only what the
//! devices of Windows give is read: nothing is played or changed.
// https://learn.microsoft.com/windows/win32/coreaudio/capturing-a-stream
// https://learn.microsoft.com/windows/win32/coreaudio/loopback-recording
use super::job::{lock, now};
use ft_shot_core::record::{sample, Deaf, Frame, Line, Source, HEARD, SECOND};
use std::{
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        Arc, Mutex, Weak,
    },
    thread::{sleep, Builder},
    time::Duration,
};
use windows::Win32::{
    Foundation::{ERROR_NOT_FOUND, E_ACCESSDENIED},
    Media::Audio::*,
    System::{
        Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED},
        Performance::{QueryPerformanceCounter, QueryPerformanceFrequency},
    },
};

/// Between two looks at what a device has.
const EVERY: Duration = Duration::from_millis(10);
/// How much a device keeps until then, if the computer is busy.
const ROOM: i64 = SECOND as i64;
/// Between two tries, and between two looks at which device is the default.
const AGAIN: u64 = SECOND / 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Off,
    Opening,
    Hears,
    /// It is tried again as long as it is wanted.
    Deaf(Deaf),
}

struct Shared {
    source: Source,
    wanted: AtomicBool,
    state: Mutex<State>,
    line: Mutex<Line>,
    /// The loudest since it was last asked for, as the bits of an f32.
    peak: AtomicU32,
}

/// One source. Its thread ends, and lets go of the device, with the last of
/// these.
#[derive(Clone)]
pub struct Ear(Arc<Shared>);

impl Ear {
    /// Without a device: nothing is heard but what [`Self::hear`] is given.
    fn quiet(source: Source, state: State) -> Self {
        Self(Arc::new(Shared {
            source,
            wanted: AtomicBool::new(state != State::Off),
            state: Mutex::new(state),
            line: Mutex::default(),
            peak: AtomicU32::new(0),
        }))
    }

    pub fn new(source: Source, wanted: bool) -> std::io::Result<Self> {
        let state = if wanted { State::Opening } else { State::Off };
        let ear = Self::quiet(source, state);
        let weak = Arc::downgrade(&ear.0);
        let name = "shot-sound".to_owned();
        Builder::new().name(name).spawn(move || work(&weak))?;
        Ok(ear)
    }

    #[cfg(test)]
    pub fn of_test(source: Source) -> Self {
        Self::quiet(source, State::Hears)
    }

    pub fn source(&self) -> Source {
        self.0.source
    }

    pub fn want(&self, wanted: bool) {
        let mut state = lock(&self.0.state);
        if self.0.wanted.swap(wanted, Ordering::AcqRel) != wanted {
            *state = if wanted { State::Opening } else { State::Off };
        }
    }

    pub fn wanted(&self) -> bool {
        self.0.wanted.load(Ordering::Acquire)
    }

    pub fn state(&self) -> State {
        *lock(&self.0.state)
    }

    /// The loudest since the last call.
    pub fn peak(&self) -> f32 {
        f32::from_bits(self.0.peak.swap(0, Ordering::Relaxed))
    }

    /// The place up to which all is there. None while there is nothing to wait for.
    pub fn end(&self) -> Option<u64> {
        (self.state() == State::Hears).then(|| lock(&self.0.line).end())
    }

    /// Adds what it heard from this place on.
    pub fn take(&self, from: u64, out: &mut [Frame]) {
        lock(&self.0.line).take(from, out);
    }

    /// `at` is the time of the first one, by the clock of [`now`].
    pub fn hear(&self, at: u64, frames: &[Frame], broken: bool) {
        let loudest = |most: f32, x: &f32| most.max(x.abs());
        let peak = frames.as_flattened().iter().fold(0., loudest);
        // For numbers that are not negative the order of the bits is the same.
        self.0.peak.fetch_max(peak.to_bits(), Ordering::Relaxed);
        lock(&self.0.line).hear(at, frames, broken);
    }

    /// What the thread found, unless it is not wanted any more.
    fn found(&self, found: State) {
        let mut state = lock(&self.0.state);
        if self.wanted() {
            *state = found;
        }
    }
}

fn work(ear: &Weak<Shared>) {
    // SAFETY: once for this thread, which ends after the last object it made.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let there = || ear.upgrade().map(Ear);
    let mut next = 0;
    while let Some(ear) = there() {
        if ear.wanted() && now() >= next {
            next = now() + AGAIN;
            match Device::open(ear.source()) {
                Ok(device) => {
                    drop(ear);
                    device.listen(&there);
                    // At once, for the default can be another one now.
                    next = now() + SECOND / 20;
                    continue;
                }
                Err(e) => ear.found(State::Deaf(why(&e))),
            }
        } else if !ear.wanted() {
            next = 0;
        }
        drop(ear);
        sleep(EVERY * 3);
    }
}

// https://learn.microsoft.com/windows/win32/api/audioclient/nf-audioclient-iaudioclient-initialize
// https://learn.microsoft.com/windows/win32/api/mmdeviceapi/nf-mmdeviceapi-immdeviceenumerator-getdefaultaudioendpoint
fn why(e: &windows::core::Error) -> Deaf {
    if e.code() == ERROR_NOT_FOUND.to_hresult() {
        Deaf::NoDevice
    } else if e.code() == E_ACCESSDENIED {
        Deaf::Denied
    } else {
        Deaf::Other
    }
}

struct Device {
    all: IMMDeviceEnumerator,
    flow: EDataFlow,
    id: String,
    client: IAudioClient,
    capture: IAudioCaptureClient,
    /// Counts of the performance counter in a second.
    frequency: u64,
}

fn default(
    all: &IMMDeviceEnumerator,
    flow: EDataFlow,
) -> windows::core::Result<(IMMDevice, String)> {
    // SAFETY: the name is copied before it is freed, by the allocator it is from.
    unsafe {
        let device = all.GetDefaultAudioEndpoint(flow, eConsole)?;
        let id = device.GetId()?;
        let name = String::from_utf16_lossy(id.as_wide());
        CoTaskMemFree(Some(id.0.cast()));
        Ok((device, name))
    }
}

impl Device {
    fn open(source: Source) -> windows::core::Result<Self> {
        let (flow, loopback) = match source {
            Source::System => (eRender, AUDCLNT_STREAMFLAGS_LOOPBACK),
            Source::Microphone => (eCapture, 0),
        };
        let frame = size_of::<Frame>() as u16;
        let format = WAVEFORMATEX {
            wFormatTag: 3, // WAVE_FORMAT_IEEE_FLOAT
            nChannels: 2,
            nSamplesPerSec: HEARD,
            nAvgBytesPerSec: HEARD * u32::from(frame),
            nBlockAlign: frame,
            wBitsPerSample: 32,
            cbSize: 0,
        };
        // Windows makes this format from that of the device.
        let flags =
            loopback | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        // SAFETY: calls on objects of our own, with a format that outlives them.
        unsafe {
            let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let (device, id) = default(&all, flow)?;
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, ROOM, 0, &format, None)?;
            let capture = client.GetService()?;
            let mut frequency = 0;
            QueryPerformanceFrequency(&mut frequency)?;
            client.Start()?;
            Ok(Self {
                all,
                flow,
                id,
                client,
                capture,
                frequency: frequency as u64,
            })
        }
    }

    /// Until it is not wanted, not the default or not there any more.
    fn listen(&self, ear: &impl Fn() -> Option<Ear>) {
        let mut looked = now();
        while let Some(ear) = ear().filter(Ear::wanted) {
            if self.read(&ear).is_err() {
                ear.found(State::Opening);
                return;
            }
            // Each time, for it can have been turned off and on in between.
            ear.found(State::Hears);
            if now() > looked + AGAIN {
                looked = now();
                if default(&self.all, self.flow).map_or(true, |(_, id)| id != self.id) {
                    ear.found(State::Opening);
                    return;
                }
            }
            drop(ear);
            sleep(EVERY);
        }
    }

    /// Everything the device has.
    // https://learn.microsoft.com/windows/win32/api/audioclient/nf-audioclient-iaudiocaptureclient-getbuffer
    fn read(&self, ear: &Ear) -> windows::core::Result<()> {
        // SAFETY: the buffer holds as many frames as it says, until it is released.
        unsafe {
            while self.capture.GetNextPacketSize()? > 0 {
                let (mut bytes, mut count, mut flags) = (std::ptr::null_mut(), 0, 0);
                let mut heard = 0;
                self.capture.GetBuffer(
                    &mut bytes,
                    &mut count,
                    &mut flags,
                    None,
                    Some(&mut heard),
                )?;
                let is = |flag: _AUDCLNT_BUFFERFLAGS| flags & flag.0 as u32 != 0;
                let long = u64::from(count) * SECOND / u64::from(HEARD);
                let age = if is(AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR) {
                    long
                } else {
                    self.counter().saturating_sub(heard)
                };
                let at = now().saturating_sub(age);
                let silent;
                let frames = if is(AUDCLNT_BUFFERFLAGS_SILENT) || bytes.is_null() {
                    silent = vec![[0.; 2]; count as usize];
                    &silent[..]
                } else {
                    std::slice::from_raw_parts(bytes.cast::<Frame>(), count as usize)
                };
                ear.hear(at, frames, is(AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY));
                self.capture.ReleaseBuffer(count)?;
            }
        }
        Ok(())
    }

    /// The performance counter, in the units the device tells its times in. It
    /// goes on while the computer sleeps, unlike the clock of the film, so only
    /// the age of a sound is taken from it.
    fn counter(&self) -> u64 {
        let mut count = 0;
        // SAFETY: it only reads the counter, and does not fail.
        let _ = unsafe { QueryPerformanceCounter(&mut count) };
        (count as u128 * u128::from(SECOND) / u128::from(self.frequency.max(1))) as u64
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        // SAFETY: the last call on an object of our own.
        let _ = unsafe { self.client.Stop() };
    }
}

/// The place up to which all of them can be read now, at most `late` behind.
pub fn known(ears: &[Ear], late: u64) -> u64 {
    let now = now();
    let ends = ears.iter().filter_map(Ear::end);
    let known = ends.min().unwrap_or(sample(now));
    known.clamp(sample(now.saturating_sub(late)), sample(now))
}
