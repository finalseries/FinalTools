//! H.264 and AAC in an MP4 file, with the encoders of Windows. While a recording goes
//! on the file is made of short parts that are whole by themselves, so that it
//! can be played after a crash. At the end they are put in order, without
//! encoding anything again.
//!
//! Some editions of Windows have no Media Foundation. A program that names its
//! libraries at link time does not start there, and that would take screenshots
//! away as well. So they are loaded here.
// https://learn.microsoft.com/windows/win32/medfound/sink-writer
// https://learn.microsoft.com/windows/win32/medfound/mpeg-4-file-sink
use super::files;
use ft_shot_core::{
    notice::SaveError,
    record::{bitrate, Nv12, Pixel, Rate, Refusal, HEARD, SECOND},
};
use std::{
    cell::Cell,
    ffi::c_void,
    fs::File,
    os::windows::{ffi::OsStrExt, fs::OpenOptionsExt},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU32, Ordering},
        OnceLock,
    },
};
use windows::{
    core::{s, w, Interface, GUID, HRESULT, PCWSTR},
    Win32::{
        Foundation::*,
        Media::MediaFoundation::*,
        Storage::FileSystem::{DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE},
        System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32},
    },
};

type Out = *mut *mut c_void;

/// The functions of `mfplat.dll` and `mfreadwrite.dll` that are used here.
struct Calls {
    attributes: unsafe extern "system" fn(Out, u32) -> HRESULT,
    media_type: unsafe extern "system" fn(Out) -> HRESULT,
    sample: unsafe extern "system" fn(Out) -> HRESULT,
    buffer: unsafe extern "system" fn(u32, Out) -> HRESULT,
    file: unsafe extern "system" fn(
        MF_FILE_ACCESSMODE,
        MF_FILE_OPENMODE,
        MF_FILE_FLAGS,
        PCWSTR,
        Out,
    ) -> HRESULT,
    writer: unsafe extern "system" fn(PCWSTR, *mut c_void, *mut c_void, Out) -> HRESULT,
    reader: unsafe extern "system" fn(*mut c_void, *mut c_void, Out) -> HRESULT,
}

/// None where Windows has no Media Foundation. It stays loaded and started.
// The type of each is the field it is for, right beside its name.
#[allow(clippy::missing_transmute_annotations)]
fn calls() -> Option<&'static Calls> {
    static CALLS: OnceLock<Option<Calls>> = OnceLock::new();
    let load = || {
        // SAFETY: only from the system folder. Each type is the documented
        // signature of the function with that name.
        unsafe {
            let plat = LoadLibraryExW(w!("mfplat.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
            let rw =
                LoadLibraryExW(w!("mfreadwrite.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
            macro_rules! find {
                ($library:ident, $name:literal) => {
                    std::mem::transmute(GetProcAddress($library, s!($name))?)
                };
            }
            let start: unsafe extern "system" fn(u32, u32) -> HRESULT = find!(plat, "MFStartup");
            let calls = Calls {
                attributes: find!(plat, "MFCreateAttributes"),
                media_type: find!(plat, "MFCreateMediaType"),
                sample: find!(plat, "MFCreateSample"),
                buffer: find!(plat, "MFCreateMemoryBuffer"),
                file: find!(plat, "MFCreateFile"),
                writer: find!(rw, "MFCreateSinkWriterFromURL"),
                reader: find!(rw, "MFCreateSourceReaderFromByteStream"),
            };
            start(MF_VERSION, MFSTARTUP_LITE).is_ok().then_some(calls)
        }
    };
    CALLS.get_or_init(load).as_ref()
}

fn library() -> Result<&'static Calls> {
    calls().ok_or(Error::Other)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    DiskFull,
    Permission,
    Exists,
    /// It was asked to stop.
    Cancelled,
    Other,
}

type Result<T> = std::result::Result<T, Error>;

impl From<windows::core::Error> for Error {
    fn from(e: windows::core::Error) -> Self {
        let is = |code: WIN32_ERROR| e.code() == code.to_hresult();
        if is(ERROR_DISK_FULL) || is(ERROR_HANDLE_DISK_FULL) {
            Self::DiskFull
        } else if is(ERROR_ACCESS_DENIED) || is(ERROR_WRITE_PROTECT) {
            Self::Permission
        } else if is(ERROR_FILE_EXISTS) || is(ERROR_ALREADY_EXISTS) {
            Self::Exists
        } else {
            Self::Other
        }
    }
}

impl From<Error> for SaveError {
    fn from(e: Error) -> Self {
        match e {
            Error::DiskFull => Self::DiskFull,
            Error::Permission => Self::Permission,
            _ => Self::Write,
        }
    }
}

/// The object that one of the functions made.
fn made<T: Interface>(call: impl FnOnce(Out) -> HRESULT) -> Result<T> {
    let mut object = std::ptr::null_mut();
    call(&mut object).ok()?;
    if object.is_null() {
        return Err(Error::Other);
    }
    // SAFETY: the function succeeded, and hands over the one reference it made
    // of the documented interface.
    Ok(unsafe { T::from_raw(object) })
}

/// What a film is like.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Film {
    pub width: u32,
    pub height: u32,
    pub rate: Rate,
    /// Whether it has a sound track (SC-REQ-1117).
    pub sound: bool,
}

impl Film {
    /// Bytes in one picture as NV12.
    fn picture(self) -> usize {
        self.width as usize * self.height as usize * 3 / 2
    }

    fn media(self, calls: &Calls, kind: &GUID) -> Result<IMFMediaType> {
        let pair = |a: u32, b: u32| u64::from(a) << 32 | u64::from(b);
        // SAFETY: plain values in an object of our own.
        unsafe {
            let media: IMFMediaType = made(|out| (calls.media_type)(out))?;
            media.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            media.SetGUID(&MF_MT_SUBTYPE, kind)?;
            media.SetUINT64(&MF_MT_FRAME_SIZE, pair(self.width, self.height))?;
            media.SetUINT64(&MF_MT_FRAME_RATE, pair(self.rate.per_second(), 1))?;
            media.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pair(1, 1))?;
            let progressive = MFVideoInterlace_Progressive.0 as u32;
            media.SetUINT32(&MF_MT_INTERLACE_MODE, progressive)?;
            // As `ft_shot_core::record::nv12` makes them.
            for (key, value) in [
                (&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0),
                (&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0),
                (&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0),
                (&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0),
            ] {
                media.SetUINT32(key, value as u32)?;
            }
            Ok(media)
        }
    }
}

/// Bytes in one sample of both sides, before it is encoded.
const FRAME: u32 = 4;

/// The sound as it is encoded, or as the encoder gets it.
// https://learn.microsoft.com/windows/win32/medfound/aac-encoder
fn sound(calls: &Calls, coded: bool) -> Result<IMFMediaType> {
    // 192 000 bits per second, the most the encoder does for two sides.
    let (kind, bytes) = if coded {
        (&MFAudioFormat_AAC, 24_000)
    } else {
        (&MFAudioFormat_PCM, HEARD * FRAME)
    };
    // SAFETY: plain values in an object of our own.
    unsafe {
        let media: IMFMediaType = made(|out| (calls.media_type)(out))?;
        media.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        media.SetGUID(&MF_MT_SUBTYPE, kind)?;
        for (key, value) in [
            (&MF_MT_AUDIO_SAMPLES_PER_SECOND, HEARD),
            (&MF_MT_AUDIO_NUM_CHANNELS, 2),
            (&MF_MT_AUDIO_BITS_PER_SAMPLE, 16),
            (&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, bytes),
        ] {
            media.SetUINT32(key, value)?;
        }
        if !coded {
            media.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, FRAME)?;
        }
        Ok(media)
    }
}

fn wide(path: &Path) -> Vec<u16> {
    let path = files::any_length(path);
    path.as_os_str().encode_wide().chain([0]).collect()
}

/// Takes the name, unless there is a file already. The writer then opens the
/// empty file again, for it can not be handed a file that is open: with a byte
/// stream it takes every picture and fails at the end.
///
/// As long as the file that this gives is open, nobody else can rename or delete
/// it, and the path that comes with it leads to it and to no other one. It gets
/// its last name, or is deleted, through this.
fn take(path: &Path) -> Result<(File, PathBuf)> {
    let new = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .access_mode(GENERIC_READ.0 | DELETE.0)
        .share_mode(FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0)
        .open(path);
    let new = new.map_err(windows::core::Error::from)?;
    match files::way_to(&new) {
        Some(way) => Ok((new, way)),
        None => {
            files::delete(&new);
            Err(Error::Other)
        }
    }
}

/// Into a file of this name, which is lost.
fn sink(calls: &Calls, to: &Path, container: &GUID, hardware: bool) -> Result<IMFSinkWriter> {
    let to = wide(to);
    // SAFETY: the name ends with a null, and all of it outlives the calls.
    unsafe {
        let options: IMFAttributes = made(|out| (calls.attributes)(out, 2))?;
        options.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, container)?;
        options.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, hardware.into())?;
        made(|out| {
            (calls.writer)(
                PCWSTR(to.as_ptr()),
                std::ptr::null_mut(),
                options.as_raw(),
                out,
            )
        })
    }
}

/// Writes one film. Use it on one thread, with COM.
pub struct Writer {
    calls: &'static Calls,
    writer: IMFSinkWriter,
    path: PathBuf,
    held: File,
    film: Film,
    pictures: u32,
    /// None in a film without sound.
    sound: Option<u32>,
}

impl Writer {
    pub fn create(path: &Path, film: Film, hardware: bool) -> Result<Self> {
        let calls = library()?;
        let (held, path) = take(path)?;
        let start = || -> Result<(IMFSinkWriter, u32, Option<u32>)> {
            let writer = sink(calls, &path, &MFTranscodeContainerType_FMPEG4, hardware)?;
            // SAFETY: calls on objects of our own.
            unsafe {
                let coded = film.media(calls, &MFVideoFormat_H264)?;
                let bits = bitrate(film.width, film.height, film.rate);
                coded.SetUINT32(&MF_MT_AVG_BITRATE, bits)?;
                // Two seconds, to jump to in a player.
                let spacing = 2 * film.rate.per_second();
                coded.SetUINT32(&MF_MT_MAX_KEYFRAME_SPACING, spacing)?;
                let stream = writer.AddStream(&coded)?;
                let plain = film.media(calls, &MFVideoFormat_NV12)?;
                writer.SetInputMediaType(stream, &plain, None)?;
                let mut heard = None;
                if film.sound {
                    let stream = writer.AddStream(&sound(calls, true)?)?;
                    writer.SetInputMediaType(stream, &sound(calls, false)?, None)?;
                    heard = Some(stream);
                }
                writer.BeginWriting()?;
                Ok((writer, stream, heard))
            }
        };
        match start() {
            Ok((writer, pictures, sound)) => Ok(Self {
                calls,
                writer,
                path,
                held,
                film,
                pictures,
                sound,
            }),
            Err(e) => {
                // It is new and has nothing in it.
                files::delete(&held);
                Err(e)
            }
        }
    }

    /// The time in the film and how long the picture is there.
    pub fn write(&self, nv12: &[u8], at: u64, lasts: u64) -> Result<()> {
        assert_eq!(nv12.len(), self.film.picture());
        self.sample(self.pictures, nv12, at, lasts)
    }

    /// Sound as `ft_shot_core::record::pcm` makes it. All of it, one after the other.
    pub fn hear(&self, pcm: &[u8], at: u64, lasts: u64) -> Result<()> {
        let stream = self.sound.ok_or(Error::Other)?;
        self.sample(stream, pcm, at, lasts)
    }

    fn sample(&self, stream: u32, data: &[u8], at: u64, lasts: u64) -> Result<()> {
        let len = data.len() as u32;
        // SAFETY: Lock gives room for as many bytes as were asked for, until Unlock.
        unsafe {
            let buffer: IMFMediaBuffer = made(|out| (self.calls.buffer)(len, out))?;
            let mut bytes = std::ptr::null_mut();
            buffer.Lock(&mut bytes, None, None)?;
            bytes.copy_from_nonoverlapping(data.as_ptr(), data.len());
            buffer.Unlock()?;
            buffer.SetCurrentLength(len)?;
            let sample: IMFSample = made(|out| (self.calls.sample)(out))?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(at as i64)?;
            sample.SetSampleDuration(lasts as i64)?;
            Ok(self.writer.WriteSample(stream, &sample)?)
        }
    }

    /// Where it is, without a link in the path.
    pub fn folder(&self) -> &Path {
        self.path.parent().unwrap_or(&self.path)
    }

    /// As [`files::largest`] says.
    pub fn largest(&self) -> Option<u64> {
        files::largest(&self.held)
    }

    /// Bytes in the file so far.
    pub fn size(&self) -> u64 {
        // The folder does not know it before the file is closed.
        let file = std::fs::File::open(&self.path).and_then(|file| file.metadata());
        file.map_or(0, |file| file.len())
    }

    /// The file, which nobody writes to after this, also if it fails.
    pub fn finish(self) -> (File, Result<()>) {
        // SAFETY: the last call on an object of our own.
        let done = unsafe { self.writer.Finalize() };
        (self.held, done.map_err(Error::from))
    }

    /// There is no file after this.
    pub fn abandon(self) {
        let Self { writer, held, .. } = self;
        drop(writer);
        files::delete(&held);
    }
}

/// Makes a film of one picture and its sound among the temporary files. Whether the encoder
/// of the graphics card did it, which not every one does at every size.
pub fn probe(film: Film) -> std::result::Result<bool, Refusal> {
    calls().ok_or(Refusal::NoEncoder)?;
    // Each has its own, for a file that was just closed can still be held.
    static MADE: AtomicU32 = AtomicU32::new(0);
    let attempt = |film: Film, hardware| -> Result<()> {
        let n = MADE.fetch_add(1, Ordering::Relaxed);
        let leaf = format!("~ft-probe-{}-{n}.mp4", std::process::id());
        let path = std::env::temp_dir().join(leaf);
        let done = Writer::create(&path, film, hardware).and_then(|writer| {
            writer.write(&vec![128; film.picture()], 0, SECOND / 30)?;
            if film.sound {
                let silence = vec![0; (HEARD / 30 * FRAME) as usize];
                writer.hear(&silence, 0, SECOND / 30)?;
            }
            writer.finish().1
        });
        files::remove(&path);
        done
    };
    let small = Film {
        width: 640,
        height: 480,
        ..film
    };
    if attempt(film, true).is_ok() {
        Ok(true)
    } else if attempt(film, false).is_ok() {
        Ok(false)
    } else if attempt(small, false).is_ok() {
        Err(Refusal::TooLarge)
    } else {
        Err(Refusal::NoEncoder)
    }
}

/// Whether Windows has its media features at all.
#[cfg(test)]
pub fn there() -> bool {
    calls().is_some()
}

const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
const AUDIO: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;

/// Reads the pictures and the sound of a file, each one after the other.
struct Reader {
    reader: IMFSourceReader,
    from: IMFByteStream,
}

impl Drop for Reader {
    fn drop(&mut self) {
        // SAFETY: the file has to be free when this is gone.
        let _ = unsafe { self.from.Close() };
    }
}

impl Reader {
    fn open(path: &Path) -> Result<Self> {
        let calls = library()?;
        let path = wide(path);
        // SAFETY: the name ends with a null, and the reader keeps the stream.
        unsafe {
            let from: IMFByteStream = made(|out| {
                (calls.file)(
                    MF_ACCESSMODE_READ,
                    MF_OPENMODE_FAIL_IF_NOT_EXIST,
                    MF_FILEFLAGS_NONE,
                    PCWSTR(path.as_ptr()),
                    out,
                )
            })?;
            let reader = made(|out| (calls.reader)(from.as_raw(), std::ptr::null_mut(), out));
            match reader {
                Ok(reader) => Ok(Self { reader, from }),
                Err(e) => {
                    let _ = from.Close();
                    Err(e)
                }
            }
        }
    }

    /// Whether the file has a sound track.
    fn sound(&self) -> bool {
        // SAFETY: a query on an object of our own.
        unsafe { self.reader.GetNativeMediaType(AUDIO, 0) }.is_ok()
    }

    fn next(&self, stream: u32) -> Result<Option<IMFSample>> {
        loop {
            let (mut flags, mut sample) = (0, None);
            // SAFETY: valid places for what is asked for.
            unsafe {
                self.reader.ReadSample(
                    stream,
                    0,
                    None,
                    Some(&mut flags),
                    None,
                    Some(&mut sample),
                )?;
            }
            if sample.is_some() {
                return Ok(sample);
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                return Ok(None);
            }
            if flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0 {
                return Err(Error::Other);
            }
        }
    }

    /// With the time it is for.
    fn stamped(&self, stream: u32) -> Result<Option<(i64, IMFSample)>> {
        let Some(sample) = self.next(stream)? else {
            return Ok(None);
        };
        // SAFETY: a query on a sample of our own.
        let at = unsafe { sample.GetSampleTime()? };
        Ok(Some((at, sample)))
    }
}

/// A stream of the old file, the one of the new, and what comes next in it.
type Next = (u32, u32, Option<(i64, IMFSample)>);

/// The same pictures and sound in a new file with one table for all of them, as other
/// programs like it best. On an error there is no new file.
///
/// `times` says when each picture begins, and at last when the film ends. A file
/// of short parts only knows how long each picture lasts. While the encoder is
/// behind, the sink ends a part before it knows that of the last one in it, and
/// takes one thirtieth or sixtieth of a second. The sound would be late from
/// there on. Where they do not fit the pictures, those of the file are taken.
pub fn put_in_order(
    from: &Path,
    to: &Path,
    times: &[u64],
    cancelled: impl Fn() -> bool,
) -> Result<File> {
    let timed = match times {
        [] => None,
        times => copy_with(from, to, times, &cancelled)?,
    };
    match timed {
        Some(made) => Ok(made),
        None => copy_with(from, to, &[], &cancelled)?.ok_or(Error::Other),
    }
}

/// None if the times do not fit. Then there is no new file either.
fn copy_with(
    from: &Path,
    to: &Path,
    times: &[u64],
    cancelled: impl Fn() -> bool,
) -> Result<Option<File>> {
    let reader = Reader::open(from)?;
    let calls = library()?;
    let (held, to) = take(to)?;
    let copy = || -> Result<bool> {
        // SAFETY: calls on objects of our own.
        unsafe {
            let writer = sink(calls, &to, &MFTranscodeContainerType_MPEG4, false)?;
            let from: &[u32] = if reader.sound() {
                &[VIDEO, AUDIO]
            } else {
                &[VIDEO]
            };
            // The next one of each stream, with the stream it goes to.
            let mut next = Vec::new();
            for &from in from {
                let media = reader.reader.GetNativeMediaType(from, 0)?;
                let to = writer.AddStream(&media)?;
                writer.SetInputMediaType(to, &media, None)?;
                next.push((from, to, None));
            }
            writer.BeginWriting()?;
            let mut real = times.windows(2);
            let (fit, mut before) = (Cell::new(true), -1);
            let mut read = |from| -> Result<_> {
                let mut read = reader.stamped(from)?;
                if from != VIDEO || times.is_empty() {
                    return Ok(read);
                }
                match (&mut read, real.next()) {
                    // In the order they are shown in.
                    (Some((at, sample)), Some(time)) if *at > before => {
                        before = *at;
                        *at = time[0] as i64;
                        sample.SetSampleTime(*at)?;
                        sample.SetSampleDuration((time[1] - time[0]) as i64)?;
                    }
                    (None, None) => (),
                    _ => fit.set(false),
                }
                Ok(read)
            };
            for (from, _, sample) in &mut next {
                *sample = read(*from)?;
            }
            // By their time, so that a player finds both close to each other.
            let earliest = |next: &[Next]| {
                let there = next.iter().enumerate();
                let times = there.filter_map(|(n, (.., sample))| Some((sample.as_ref()?.0, n)));
                times.min().map(|(_, n)| n)
            };
            while let Some(n) = earliest(&next) {
                if cancelled() {
                    return Err(Error::Cancelled);
                }
                if !fit.get() {
                    return Ok(false);
                }
                let (from, to, sample) = &mut next[n];
                if let Some((_, sample)) = sample.take() {
                    writer.WriteSample(*to, &sample)?;
                }
                *sample = read(*from)?;
            }
            if fit.get() {
                writer.Finalize()?;
            }
            Ok(fit.get())
        }
    };
    let done = copy();
    if done != Ok(true) {
        files::delete(&held);
    }
    Ok(done?.then_some(held))
}

/// The pictures of a film as they are to be seen, each one after the other. Use it
/// on one thread, with COM.
// https://learn.microsoft.com/windows/win32/medfound/using-the-source-reader-to-process-media-data
pub struct Pictures {
    reader: Reader,
    size: (u32, u32),
}

pub struct Picture {
    pub at: u64,
    pub lasts: u64,
    sample: IMFSample,
}

fn sides(media: &IMFMediaType) -> Result<(u32, u32)> {
    // SAFETY: a query on an object of our own.
    let size = unsafe { media.GetUINT64(&MF_MT_FRAME_SIZE) }?;
    Ok(((size >> 32) as u32, size as u32))
}

impl Pictures {
    pub fn open(path: &Path) -> Result<Self> {
        let reader = Reader::open(path)?;
        let all = MF_SOURCE_READER_ALL_STREAMS.0 as u32;
        // SAFETY: calls on objects of our own.
        unsafe {
            // What is not read would wait in memory otherwise.
            reader.reader.SetStreamSelection(all, false)?;
            reader.reader.SetStreamSelection(VIDEO, true)?;
            let size = sides(&reader.reader.GetNativeMediaType(VIDEO, 0)?)?;
            let calls = library()?;
            let plain: IMFMediaType = made(|out| (calls.media_type)(out))?;
            plain.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            plain.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
            reader.reader.SetCurrentMediaType(VIDEO, None, &plain)?;
            Ok(Self { reader, size })
        }
    }

    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    pub fn next(&self) -> Result<Option<Picture>> {
        let Some((at, sample)) = self.reader.stamped(VIDEO)? else {
            return Ok(None);
        };
        // SAFETY: a query on a sample of our own.
        let lasts = unsafe { sample.GetSampleDuration() }.unwrap_or(0);
        Ok(Some(Picture {
            at: at.max(0) as u64,
            lasts: lasts.max(0) as u64,
            sample,
        }))
    }

    /// Of the picture that was read last.
    pub fn pixels(&self, picture: &Picture, out: &mut Vec<Pixel>) -> Result<()> {
        // SAFETY: calls on objects of our own. Lock gives as many bytes as it
        // says, until Unlock.
        unsafe {
            // The decoder can have more around it than is to be seen, which it
            // only says with the first one.
            let media = self.reader.reader.GetCurrentMediaType(VIDEO)?;
            let (width, rows) = sides(&media)?;
            let pitch = media.GetUINT32(&MF_MT_DEFAULT_STRIDE).unwrap_or(width) as i32;
            let buffer = picture.sample.ConvertToContiguousBuffer()?;
            let (mut bytes, mut len) = (std::ptr::null_mut(), 0);
            buffer.Lock(&mut bytes, None, Some(&mut len))?;
            let whole = Nv12 {
                data: std::slice::from_raw_parts(bytes, len as usize),
                pitch: usize::try_from(pitch).unwrap_or(0),
                rows: rows as usize,
            };
            let there = whole.pixels((self.size.0 as usize, self.size.1 as usize), out);
            buffer.Unlock()?;
            there.ok_or(Error::Other)
        }
    }
}

/// When each picture of a film begins and how long it lasts.
#[cfg(test)]
pub fn pictures(path: &Path) -> Result<Vec<(u64, u64)>> {
    let reader = Reader::open(path)?;
    let mut all = Vec::new();
    while let Some(sample) = reader.next(VIDEO)? {
        // SAFETY: queries on a sample of our own.
        let at = unsafe { (sample.GetSampleTime()?, sample.GetSampleDuration()?) };
        all.push((at.0 as u64, at.1 as u64));
    }
    all.sort_unstable();
    Ok(all)
}

/// One picture as NV12.
#[cfg(test)]
type Coded = Vec<u8>;

/// All pictures, with the size they are to be shown in.
#[cfg(test)]
pub fn decoded(path: &Path) -> Result<((u32, u32), Vec<Coded>)> {
    let reader = Reader::open(path)?;
    let mut all = Vec::new();
    // SAFETY: calls on objects of our own. Lock gives as many bytes as it says.
    unsafe {
        let native = reader.reader.GetNativeMediaType(VIDEO, 0)?;
        let size = native.GetUINT64(&MF_MT_FRAME_SIZE)?;
        let calls = library()?;
        let plain: IMFMediaType = made(|out| (calls.media_type)(out))?;
        plain.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        plain.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
        reader.reader.SetCurrentMediaType(VIDEO, None, &plain)?;
        while let Some(sample) = reader.next(VIDEO)? {
            let buffer = sample.ConvertToContiguousBuffer()?;
            let (mut bytes, mut len) = (std::ptr::null_mut(), 0);
            buffer.Lock(&mut bytes, None, Some(&mut len))?;
            all.push(std::slice::from_raw_parts(bytes, len as usize).to_vec());
            buffer.Unlock()?;
        }
        Ok((((size >> 32) as u32, size as u32), all))
    }
}

/// The sound as 16 bits, left and right in turn, and when it begins. None in a
/// film without a sound track.
#[cfg(test)]
pub fn heard(path: &Path) -> Result<Option<(u64, Vec<[i16; 2]>)>> {
    let reader = Reader::open(path)?;
    if !reader.sound() {
        return Ok(None);
    }
    let (mut all, mut begins) = (Vec::new(), None);
    // SAFETY: calls on objects of our own. Lock gives as many bytes as it says.
    unsafe {
        let plain = sound(library()?, false)?;
        reader.reader.SetCurrentMediaType(AUDIO, None, &plain)?;
        while let Some((at, sample)) = reader.stamped(AUDIO)? {
            begins.get_or_insert(at.max(0) as u64);
            let buffer = sample.ConvertToContiguousBuffer()?;
            let (mut bytes, mut len) = (std::ptr::null_mut(), 0);
            buffer.Lock(&mut bytes, None, Some(&mut len))?;
            let bytes = std::slice::from_raw_parts(bytes, len as usize);
            let frames = bytes.as_chunks::<4>().0.iter();
            all.extend(frames.map(|b| {
                [
                    i16::from_le_bytes([b[0], b[1]]),
                    i16::from_le_bytes([b[2], b[3]]),
                ]
            }));
            buffer.Unlock()?;
        }
    }
    Ok(Some((begins.unwrap_or(0), all)))
}
