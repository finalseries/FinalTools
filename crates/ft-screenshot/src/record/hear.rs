//! What the computer plays and what the microphone hears. Each source has a
//! thread of its own, for a device can take seconds to open. Only what the
//! devices of Windows give is read: nothing is played or changed.
// https://learn.microsoft.com/windows/win32/coreaudio/capturing-a-stream
// https://learn.microsoft.com/windows/win32/coreaudio/loopback-recording
use super::job::{lock, now};
use ft_shot_core::record::{sample, Deaf, Frame, Line, Microphone, Source, Volume, HEARD, SECOND};
use std::{
    borrow::Cow,
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        Arc, Mutex, Weak,
    },
    thread::{sleep, Builder},
    time::Duration,
};
use windows::{
    core::{GUID, HSTRING, PWSTR},
    Win32::{
        Foundation::{ERROR_NOT_FOUND, E_ACCESSDENIED, E_INVALIDARG, PROPERTYKEY},
        Media::Audio::*,
        System::{
            Com::{
                CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize,
                StructuredStorage::{PropVariantClear, PropVariantToStringAlloc},
                CLSCTX_ALL, COINIT_MULTITHREADED, STGM_READ,
            },
            Performance::{QueryPerformanceCounter, QueryPerformanceFrequency},
        },
    },
};

/// Between two looks at what a device has.
const EVERY: Duration = Duration::from_millis(10);
/// How much a device keeps until then, if the computer is busy.
const ROOM: i64 = SECOND as i64;
/// Between two tries, and between two looks at which device it should be.
const AGAIN: u64 = SECOND / 2;
/// Between two looks at which microphones there are.
const LIST: u64 = SECOND;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Off,
    Opening,
    Hears,
    /// It is tried again as long as it is wanted.
    Deaf(Deaf),
}

/// The loudest since it was last asked for.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Peaks {
    /// As the film gets it.
    pub film: f32,
    /// As the device gave it.
    pub raw: f32,
    /// Which of the devices it had one after the other that was.
    pub opened: u32,
}

struct Shared {
    source: Source,
    wanted: AtomicBool,
    state: Mutex<State>,
    line: Mutex<Line>,
    peaks: Mutex<Peaks>,
    /// How many times as loud it gets into the film, as the bits of an f32.
    gain: AtomicU32,
    /// The same for the last sound that was heard.
    used: Mutex<f32>,
    /// The next sound does not go on from that one.
    anew: AtomicBool,
    /// Something was made louder than it is since that was last asked for.
    louder: AtomicBool,
    /// The device it should be. None for the default of Windows.
    device: Mutex<Option<String>>,
    /// Another one was chosen.
    changed: AtomicBool,
    /// The chosen one is not there, so it is the default (SC-EDGE-1117).
    instead: AtomicBool,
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
            peaks: Mutex::default(),
            gain: AtomicU32::new(1f32.to_bits()),
            used: Mutex::new(1.),
            anew: AtomicBool::new(true),
            louder: AtomicBool::new(false),
            device: Mutex::default(),
            changed: AtomicBool::new(false),
            instead: AtomicBool::new(false),
        }))
    }

    /// `device` as for [`Self::choose`].
    pub fn new(
        source: Source,
        wanted: bool,
        device: Option<String>,
        volume: Volume,
    ) -> std::io::Result<Self> {
        let state = if wanted { State::Opening } else { State::Off };
        let ear = Self::quiet(source, state);
        *lock(&ear.0.device) = device;
        ear.set_volume(volume);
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
        // Not while a device is started.
        let _device = lock(&self.0.device);
        if wanted && !self.wanted() {
            self.0.anew.store(true, Ordering::Release);
        }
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

    /// The device it should be, by the name Windows knows it by. None follows
    /// the default of Windows (SC-REQ-1138).
    pub fn choose(&self, device: Option<String>) {
        let mut state = lock(&self.0.state);
        if std::mem::replace(&mut *lock(&self.0.device), device.clone()) == device {
            return;
        }
        self.0.changed.store(true, Ordering::Release);
        self.0.instead.store(false, Ordering::Relaxed);
        if self.wanted() {
            *state = State::Opening;
        }
    }

    /// It hears the default of Windows, for the one that was chosen is not there.
    pub fn instead(&self) -> bool {
        self.state() == State::Hears && self.0.instead.load(Ordering::Relaxed)
    }

    /// From the next sound on (SC-REQ-1139).
    pub fn set_volume(&self, volume: Volume) {
        let gain = volume.gain().to_bits();
        self.0.gain.store(gain, Ordering::Relaxed);
    }

    /// It was made louder than it is since the last call, so it can be too loud.
    pub fn louder(&self) -> bool {
        self.0.louder.swap(false, Ordering::Relaxed)
    }

    pub fn peaks(&self) -> Peaks {
        let mut peaks = lock(&self.0.peaks);
        let opened = peaks.opened;
        let none = Peaks {
            opened,
            ..Peaks::default()
        };
        std::mem::replace(&mut *peaks, none)
    }

    /// Starts the device that was opened for this choice. False if it is
    /// another choice by now, or none is wanted: it is not started then.
    pub fn begin(
        &self,
        chosen: Option<&str>,
        instead: bool,
        start: impl FnOnce() -> windows::core::Result<()>,
    ) -> windows::core::Result<bool> {
        // Until it is done, nothing is chosen or turned off. The state is not
        // held, for the bar reads it all the time.
        let device = lock(&self.0.device);
        let is = self.wanted() && device.as_deref() == chosen;
        if is {
            start()?;
            self.open(instead);
        }
        Ok(is)
    }

    /// Nothing of what was heard before is of this device.
    pub fn open(&self, instead: bool) {
        self.0.instead.store(instead, Ordering::Relaxed);
        self.0.anew.store(true, Ordering::Release);
        let mut peaks = lock(&self.0.peaks);
        *peaks = Peaks {
            opened: peaks.opened.wrapping_add(1),
            ..Peaks::default()
        };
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
        let loudest = |frames: &[Frame]| {
            let all = frames.as_flattened().iter();
            all.fold(0f32, |most, x| most.max(x.abs()))
        };
        let anew = self.0.anew.swap(false, Ordering::AcqRel);
        let to = f32::from_bits(self.0.gain.load(Ordering::Relaxed));
        let before = std::mem::replace(&mut *lock(&self.0.used), to);
        // What was turned down while it was off is not heard as it was before.
        let from = if anew { to } else { before };
        let made = if from == 1. && to == 1. {
            Cow::Borrowed(frames)
        } else {
            // Little by little, or a change would click.
            let step = (to - from) / frames.len().max(1) as f32;
            let gain = |n: usize| from + step * (n + 1) as f32;
            let all = frames.iter().enumerate();
            Cow::Owned(all.map(|(n, f)| f.map(|x| x * gain(n))).collect())
        };
        if from.max(to) > 1. {
            self.0.louder.store(true, Ordering::Relaxed);
        }
        let (film, raw) = (loudest(&made), loudest(frames));
        let mut peaks = lock(&self.0.peaks);
        (peaks.film, peaks.raw) = (peaks.film.max(film), peaks.raw.max(raw));
        drop(peaks);
        lock(&self.0.line).hear(at, &made, broken);
    }

    /// What the thread found, unless it is not wanted any more.
    fn found(&self, found: State) {
        let mut state = lock(&self.0.state);
        if self.wanted() {
            *state = found;
        }
    }
}

/// COM for one thread. Make it before the first object, so that it goes last.
// https://learn.microsoft.com/windows/win32/api/combaseapi/nf-combaseapi-couninitialize
pub struct Com(bool);

impl Com {
    pub fn new() -> Self {
        // SAFETY: it is given back on the same thread, for this can not be sent.
        Self(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }

    pub fn is_there(&self) -> bool {
        self.0
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: once for the one that succeeded.
            unsafe { CoUninitialize() };
        }
    }
}

fn work(ear: &Weak<Shared>) {
    let _com = Com::new();
    let there = || ear.upgrade().map(Ear);
    let mut next = 0;
    while let Some(ear) = there() {
        if ear.wanted() && now() >= next {
            next = now() + AGAIN;
            ear.0.changed.store(false, Ordering::Release);
            let chosen = lock(&ear.0.device).clone();
            let chosen = chosen.as_deref();
            // To open it can take seconds. By then another one can be chosen.
            let begun = Device::open(ear.source(), chosen).and_then(|(device, instead)| {
                let begins = ear.begin(chosen, instead, || device.start())?;
                Ok(begins.then_some(device))
            });
            match begun {
                Ok(None) => next = 0,
                Ok(Some(device)) => {
                    drop(ear);
                    device.listen(&there);
                    // At once, for it can be another one now.
                    next = now() + SECOND / 20;
                    continue;
                }
                Err(e) => ear.found(State::Deaf(why(&e))),
            }
        } else if !ear.wanted() || ear.0.changed.load(Ordering::Acquire) {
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

/// A text that Windows made for us.
fn text(made: PWSTR) -> String {
    // SAFETY: it ends with a zero, and is copied before it is freed, by the
    // allocator it is from.
    unsafe {
        let text = String::from_utf16_lossy(made.as_wide());
        CoTaskMemFree(Some(made.0.cast()));
        text
    }
}

fn id_of(device: &IMMDevice) -> windows::core::Result<String> {
    // SAFETY: a call on an object of our own.
    Ok(text(unsafe { device.GetId()? }))
}

/// Windows knows of no such device. Any other error says nothing of it.
pub fn unknown(e: &windows::core::Error) -> bool {
    [ERROR_NOT_FOUND.to_hresult(), E_INVALIDARG].contains(&e.code())
}

/// The chosen one if it is there, or else the default, and whether that is not
/// what was asked for. An error if it is not known whether it is there: another
/// microphone is not to be heard then.
// https://learn.microsoft.com/windows/win32/api/mmdeviceapi/nf-mmdeviceapi-immdeviceenumerator-getdevice
fn find(
    all: &IMMDeviceEnumerator,
    flow: EDataFlow,
    chosen: Option<&str>,
) -> windows::core::Result<(IMMDevice, String, bool)> {
    // SAFETY: calls on objects of our own.
    unsafe {
        if let Some(id) = chosen {
            match all.GetDevice(&HSTRING::from(id)) {
                Ok(device) if device.GetState()? == DEVICE_STATE_ACTIVE => {
                    return Ok((device, id.to_owned(), false));
                }
                Err(e) if !unknown(&e) => return Err(e),
                _ => (),
            }
        }
        let device = all.GetDefaultAudioEndpoint(flow, eConsole)?;
        let id = id_of(&device)?;
        Ok((device, id, chosen.is_some()))
    }
}

impl Device {
    /// It, not started yet, and whether it is there instead of the chosen one.
    fn open(source: Source, chosen: Option<&str>) -> windows::core::Result<(Self, bool)> {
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
            let (device, id, instead) = find(&all, flow, chosen)?;
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, ROOM, 0, &format, None)?;
            let capture = client.GetService()?;
            let mut frequency = 0;
            QueryPerformanceFrequency(&mut frequency)?;
            let this = Self {
                all,
                flow,
                id,
                client,
                capture,
                frequency: frequency as u64,
            };
            Ok((this, instead))
        }
    }

    fn start(&self) -> windows::core::Result<()> {
        // SAFETY: a call on an object of our own.
        unsafe { self.client.Start() }
    }

    /// Until it is not wanted, not the one it should be or not there any more.
    fn listen(&self, ear: &impl Fn() -> Option<Ear>) {
        let mut looked = now();
        while let Some(ear) = ear().filter(Ear::wanted) {
            if self.read(&ear).is_err() {
                ear.found(State::Opening);
                return;
            }
            // Each time, for it can have been turned off and on in between.
            let changed = ear.0.changed.swap(false, Ordering::AcqRel);
            if !changed {
                ear.found(State::Hears);
            }
            if changed || now() > looked + AGAIN {
                looked = now();
                let chosen = lock(&ear.0.device).clone();
                let found = find(&self.all, self.flow, chosen.as_deref());
                if let Ok((_, id, instead)) = &found {
                    if *id == self.id {
                        ear.0.instead.store(*instead, Ordering::Relaxed);
                    }
                }
                // If that is not known, the one that is heard goes on until it ends.
                if found.map_or(changed, |(_, id, _)| id != self.id) {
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

/// The microphones there are.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub all: Vec<Microphone>,
    /// What the default of Windows is called.
    pub default: Option<String>,
}

impl Found {
    /// What a place in the list stands for: the name Windows knows it by, or
    /// None for the default. An error if it is not there any more.
    pub fn at(&self, which: Option<usize>) -> Result<Option<&str>, ()> {
        which
            .map(|n| self.all.get(n).map(|one| one.id.as_str()).ok_or(()))
            .transpose()
    }
}

/// Keeps up with which microphones there are, on a thread of its own, without
/// opening any of them. The thread ends with this.
pub struct Microphones(Arc<Mutex<Found>>);

impl Microphones {
    pub fn new() -> std::io::Result<Self> {
        let found = Arc::new(Mutex::default());
        let weak = Arc::downgrade(&found);
        let name = "shot-microphones".to_owned();
        Builder::new().name(name).spawn(move || list(&weak))?;
        Ok(Self(found))
    }

    #[cfg(test)]
    pub fn of_test(found: Found) -> Self {
        Self(Arc::new(Mutex::new(found)))
    }

    pub fn found(&self) -> Found {
        lock(&self.0).clone()
    }
}

fn list(to: &Weak<Mutex<Found>>) {
    let _com = Com::new();
    let mut next = 0;
    while to.strong_count() > 0 {
        if now() >= next {
            next = now() + LIST;
            // As it was, if Windows can not tell.
            if let (Ok(found), Some(to)) = (microphones(), to.upgrade()) {
                *lock(&to) = found;
            }
        }
        sleep(EVERY * 10);
    }
}

// https://learn.microsoft.com/windows/win32/coreaudio/device-properties
const NAME: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
    pid: 14,
};

fn name_of(device: &IMMDevice) -> windows::core::Result<String> {
    // SAFETY: the value is of our own until it is cleared.
    unsafe {
        let mut value = device.OpenPropertyStore(STGM_READ)?.GetValue(&NAME)?;
        let name = PropVariantToStringAlloc(&value).map(text);
        let _ = PropVariantClear(&mut value);
        name
    }
}

fn microphones() -> windows::core::Result<Found> {
    // SAFETY: calls on objects of our own.
    unsafe {
        let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let there = all.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)?;
        let mut found = Found::default();
        for n in 0..there.GetCount()? {
            // It can go away in between.
            let one = there.Item(n).and_then(|device| {
                Ok(Microphone {
                    id: id_of(&device)?,
                    name: name_of(&device)?,
                })
            });
            found.all.extend(one);
        }
        let default = all.GetDefaultAudioEndpoint(eCapture, eConsole);
        found.default = default.and_then(|device| name_of(&device)).ok();
        Ok(found)
    }
}
