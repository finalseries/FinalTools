//! One frame of a film, as the shell of Windows shows it in a folder. The
//! picture comes from whatever Windows has installed for that kind of film, so
//! there may be none. Windows may keep it in its own store of thumbnails.
use super::{
    shrink::{fit, Shrink},
    Image,
};
use std::{
    path::Path,
    time::{Duration, Instant},
};
use windows::{
    core::{HRESULT, HSTRING},
    Win32::{
        Foundation::SIZE,
        Graphics::Gdi::{
            DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO,
            BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP,
        },
        UI::Shell::{
            IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_THUMBNAILONLY,
            WTS_E_EXTRACTIONPENDING, WTS_E_EXTRACTIONTIMEDOUT, WTS_E_SURROGATEUNAVAILABLE,
        },
    },
};

/// Windows was too busy, which says nothing about the film.
/// https://learn.microsoft.com/en-us/windows/win32/api/thumbcache/nf-thumbcache-ithumbnailcache-getthumbnail
const LATER: [HRESULT; 3] = [
    WTS_E_EXTRACTIONTIMEDOUT,
    WTS_E_SURROGATEUNAVAILABLE,
    WTS_E_EXTRACTIONPENDING,
];
/// So long it is asked again.
const PATIENCE: Duration = Duration::from_secs(2);

/// REQ-1503.
pub fn is_film(path: &Path) -> bool {
    path.extension().is_some_and(|e| {
        ["mp4", "mkv", "mov", "webm"]
            .iter()
            .any(|film| e.eq_ignore_ascii_case(film))
    })
}

struct Bitmap(HBITMAP);

impl Drop for Bitmap {
    fn drop(&mut self) {
        // SAFETY: it was handed over to be deleted here, once.
        unsafe {
            let _ = DeleteObject(self.0.into());
        }
    }
}

/// Call with the runtime entered. No icon in the place of a missing frame.
/// https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/nf-shobjidl_core-ishellitemimagefactory-getimage
pub fn frame(path: &Path, width: u32, height: u32) -> Option<Image> {
    let size = SIZE {
        cx: i32::try_from(width).ok()?,
        cy: i32::try_from(height).ok()?,
    };
    // SAFETY: COM calls on an object created here, which outlives them.
    let bitmap = unsafe {
        let factory: IShellItemImageFactory =
            SHCreateItemFromParsingName(&HSTRING::from(path.as_os_str()), None).ok()?;
        let start = Instant::now();
        loop {
            match factory.GetImage(size, SIIGBF_THUMBNAILONLY) {
                Ok(bitmap) => break Bitmap(bitmap),
                Err(e) if LATER.contains(&e.code()) && start.elapsed() < PATIENCE => {
                    std::thread::sleep(PATIENCE / 20);
                }
                Err(_) => return None,
            }
        }
    };
    let (from, bgra) = pixels(&bitmap)?;
    let to = fit(from, (width, height))?;
    let mut shrink = Shrink::new(from, to);
    shrink.rows(&bgra);
    Some(Image {
        width: to.0,
        height: to.1,
        bgra: shrink.finish()?,
    })
}

fn pixels(bitmap: &Bitmap) -> Option<((u32, u32), Vec<u8>)> {
    let mut about = BITMAP::default();
    // SAFETY: the call writes at most the size of the structure.
    let known = unsafe {
        let size = size_of::<BITMAP>() as i32;
        GetObjectW(bitmap.0.into(), size, Some((&raw mut about).cast()))
    };
    let (width, height) = (about.bmWidth, about.bmHeight.checked_abs()?);
    if known == 0 || !(1..=1 << 14).contains(&width) || !(1..=1 << 14).contains(&height) {
        return None;
    }
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bgra = vec![0; width as usize * height as usize * 4];
    // SAFETY: the buffer has exactly the rows that the header describes, and
    // the device context is released.
    let rows = unsafe {
        let dc = GetDC(None);
        let to = Some(bgra.as_mut_ptr().cast());
        let rows = GetDIBits(
            dc,
            bitmap.0,
            0,
            height as u32,
            to,
            &mut info,
            DIB_RGB_COLORS,
        );
        ReleaseDC(None, dc);
        rows
    };
    // A film has no transparency, whatever the fourth byte says.
    for pixel in bgra.as_chunks_mut::<4>().0 {
        pixel[3] = 255;
    }
    (rows == height).then_some(((width as u32, height as u32), bgra))
}
