//! H.264 in an MP4 file, with the encoder of Windows. While a recording goes
//! on the file is made of short parts that are whole by themselves, so that it
//! can be played after a crash. At the end they are put in order, without
//! encoding anything again.
//!
//! Some editions of Windows have no Media Foundation. A program that names its
//! libraries at link time does not start there, and that would take screenshots
//! away as well. So they are loaded here.
// https://learn.microsoft.com/windows/win32/medfound/sink-writer
// https://learn.microsoft.com/windows/win32/medfound/mpeg-4-file-sink
use ft_shot_core::{
    notice::SaveError,
    record::{bitrate, Rate, Refusal, SECOND},
};
use std::{ffi::c_void, os::windows::ffi::OsStrExt, path::Path, sync::OnceLock};
use windows::{
    core::{s, w, Interface, GUID, HRESULT, PCWSTR},
    Win32::{
        Foundation::*,
        Media::MediaFoundation::*,
        System::{
            Com::StructuredStorage::CreateStreamOnHGlobal,
            LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32},
        },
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
    stream: unsafe extern "system" fn(*mut c_void, Out) -> HRESULT,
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
                stream: find!(plat, "MFCreateMFByteStreamOnStream"),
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

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

/// A new file. One that is there already stays as it is.
fn create(calls: &Calls, path: &Path) -> Result<IMFByteStream> {
    let path = wide(path);
    // SAFETY: the name ends with a null and outlives the call.
    made(|out| unsafe {
        (calls.file)(
            MF_ACCESSMODE_READWRITE,
            MF_OPENMODE_FAIL_IF_EXIST,
            MF_FILEFLAGS_NONE,
            PCWSTR(path.as_ptr()),
            out,
        )
    })
}

fn sink(
    calls: &Calls,
    to: &IMFByteStream,
    container: &GUID,
    hardware: bool,
) -> Result<IMFSinkWriter> {
    // SAFETY: every object outlives the calls, and the writer keeps the stream.
    unsafe {
        let options: IMFAttributes = made(|out| (calls.attributes)(out, 2))?;
        options.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, container)?;
        options.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, hardware.into())?;
        made(|out| (calls.writer)(PCWSTR::null(), to.as_raw(), options.as_raw(), out))
    }
}

/// Writes one film. Use it on one thread, with COM.
pub struct Writer {
    calls: &'static Calls,
    writer: IMFSinkWriter,
    to: IMFByteStream,
    film: Film,
}

impl Writer {
    pub fn create(path: &Path, film: Film, hardware: bool) -> Result<Self> {
        let calls = library()?;
        let to = create(calls, path)?;
        Self::over(calls, to, film, hardware).inspect_err(|_| {
            // It is new and has nothing in it.
            let _ = std::fs::remove_file(path);
        })
    }

    fn over(calls: &'static Calls, to: IMFByteStream, film: Film, hardware: bool) -> Result<Self> {
        let writer = sink(calls, &to, &MFTranscodeContainerType_FMPEG4, hardware);
        let start = |writer: &IMFSinkWriter| -> Result<()> {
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
                writer.BeginWriting()?;
                Ok(())
            }
        };
        match writer.and_then(|writer| start(&writer).map(|()| writer)) {
            Ok(writer) => Ok(Self {
                calls,
                writer,
                to,
                film,
            }),
            Err(e) => {
                // SAFETY: nothing uses it any more. The file has to be free.
                let _ = unsafe { to.Close() };
                Err(e)
            }
        }
    }

    /// The time in the film and how long the picture is there.
    pub fn write(&self, nv12: &[u8], at: u64, lasts: u64) -> Result<()> {
        assert_eq!(nv12.len(), self.film.picture());
        let len = nv12.len() as u32;
        // SAFETY: Lock gives room for as many bytes as were asked for, until Unlock.
        unsafe {
            let buffer: IMFMediaBuffer = made(|out| (self.calls.buffer)(len, out))?;
            let mut bytes = std::ptr::null_mut();
            buffer.Lock(&mut bytes, None, None)?;
            bytes.copy_from_nonoverlapping(nv12.as_ptr(), nv12.len());
            buffer.Unlock()?;
            buffer.SetCurrentLength(len)?;
            let sample: IMFSample = made(|out| (self.calls.sample)(out))?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(at as i64)?;
            sample.SetSampleDuration(lasts as i64)?;
            Ok(self.writer.WriteSample(0, &sample)?)
        }
    }

    /// Bytes in the file so far.
    pub fn size(&self) -> u64 {
        // SAFETY: a query on an object of our own.
        unsafe { self.to.GetLength() }.unwrap_or(0)
    }

    /// The file is closed after this, also if it fails.
    pub fn finish(self) -> Result<()> {
        // SAFETY: the last calls on objects of our own.
        unsafe {
            let done = self.writer.Finalize();
            drop(self.writer);
            let closed = self.to.Close();
            done?;
            Ok(closed?)
        }
    }

    /// Without what the encoder still has. The file is closed after this.
    pub fn abandon(self) {
        // SAFETY: as above.
        unsafe {
            drop(self.writer);
            let _ = self.to.Close();
        }
    }
}

/// Makes a film of one picture in memory. Whether the encoder of the graphics
/// card did it, which not every one does at every size.
pub fn probe(film: Film) -> std::result::Result<bool, Refusal> {
    let calls = calls().ok_or(Refusal::NoEncoder)?;
    let attempt = |film: Film, hardware| -> Result<()> {
        // SAFETY: a stream of our own in memory, which goes with its last user.
        let to = unsafe {
            let memory = CreateStreamOnHGlobal(HGLOBAL::default(), true)?;
            made(|out| (calls.stream)(memory.as_raw(), out))?
        };
        let writer = Writer::over(calls, to, film, hardware)?;
        writer.write(&vec![128; film.picture()], 0, SECOND / 30)?;
        writer.finish()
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

const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

/// Reads the coded pictures of a file, one after the other.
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

    fn next(&self) -> Result<Option<IMFSample>> {
        loop {
            let (mut flags, mut sample) = (0, None);
            // SAFETY: valid places for what is asked for.
            unsafe {
                self.reader.ReadSample(
                    VIDEO,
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
}

/// The same pictures in a new file with one table for all of them, as other
/// programs like it best. On an error there is no new file.
pub fn put_in_order(from: &Path, to: &Path, cancelled: impl Fn() -> bool) -> Result<()> {
    let reader = Reader::open(from)?;
    let calls = library()?;
    let stream = create(calls, to)?;
    let copy = || -> Result<()> {
        // SAFETY: calls on objects of our own.
        unsafe {
            let writer = sink(calls, &stream, &MFTranscodeContainerType_MPEG4, false)?;
            let media = reader.reader.GetNativeMediaType(VIDEO, 0)?;
            let video = writer.AddStream(&media)?;
            writer.SetInputMediaType(video, &media, None)?;
            writer.BeginWriting()?;
            while let Some(sample) = reader.next()? {
                if cancelled() {
                    return Err(Error::Cancelled);
                }
                writer.WriteSample(video, &sample)?;
            }
            Ok(writer.Finalize()?)
        }
    };
    let copied = copy();
    // SAFETY: the writer is gone. The file has to be free.
    let closed = unsafe { stream.Close() };
    let done = copied.and(closed.map_err(Error::from));
    if done.is_err() {
        let _ = std::fs::remove_file(to);
    }
    done
}

/// When each picture of a film begins and how long it lasts.
#[cfg(test)]
pub fn pictures(path: &Path) -> Result<Vec<(u64, u64)>> {
    let reader = Reader::open(path)?;
    let mut all = Vec::new();
    while let Some(sample) = reader.next()? {
        // SAFETY: queries on a sample of our own.
        let at = unsafe { (sample.GetSampleTime()?, sample.GetSampleDuration()?) };
        all.push((at.0 as u64, at.1 as u64));
    }
    all.sort_unstable();
    Ok(all)
}

/// One picture.
#[cfg(test)]
type Nv12 = Vec<u8>;

/// The pictures as NV12, with the size they are to be shown in.
#[cfg(test)]
pub fn decoded(path: &Path) -> Result<((u32, u32), Vec<Nv12>)> {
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
        while let Some(sample) = reader.next()? {
            let buffer = sample.ConvertToContiguousBuffer()?;
            let (mut bytes, mut len) = (std::ptr::null_mut(), 0);
            buffer.Lock(&mut bytes, None, Some(&mut len))?;
            all.push(std::slice::from_raw_parts(bytes, len as usize).to_vec());
            buffer.Unlock()?;
        }
        Ok((((size >> 32) as u32, size as u32), all))
    }
}
