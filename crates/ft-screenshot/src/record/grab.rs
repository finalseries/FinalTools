//! What is on the screen now, with what goes over it and the pointer in it. The
//! system hands over each new picture of a monitor, without a border around it.
//! Where it does not, the region is read as a screenshot is.
// https://learn.microsoft.com/windows/win32/direct3ddxgi/desktop-dup-api
use super::over::Layers;
use crate::{capture, platform};
use ft_shot_core::{
    notice::Notice,
    record::{Kind, Shape, Turn},
    region::DesktopRect,
};
use windows::{
    core::{Interface, Owned, Result},
    Win32::{
        Foundation::{HMODULE, RECT},
        Graphics::{
            Direct3D::D3D_DRIVER_TYPE_UNKNOWN,
            Direct3D11::*,
            Dxgi::{Common::*, *},
            Gdi::*,
        },
        UI::WindowsAndMessaging::*,
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    New,
    Same,
    /// The lock screen or a prompt for rights is there (SC-EDGE-1107).
    Away,
}

pub trait Screen {
    fn look(&mut self) -> std::result::Result<Look, Notice>;
    /// Opaque BGRA rows of the region without padding. Empty before the first.
    fn picture(&self) -> &[u8];
}

/// Between two attempts to have the pictures of the monitor again, in
/// milliseconds.
const RETRY: u64 = 200;
/// So many in a row, with the desktop there, and it is read the other way.
const ATTEMPTS: u32 = 10;

pub struct Monitor {
    region: DesktopRect,
    way: Way,
    layers: Layers,
    /// Without the pointer and what goes over it.
    clean: Vec<u8>,
    picture: Vec<u8>,
    pointer: Pointer,
    /// Something is not in the picture yet.
    fresh: bool,
}

enum Way {
    Handed(Handed),
    /// Not handed over at the moment.
    Lost {
        next: u64,
        attempts: u32,
    },
    Read,
}

#[derive(Default)]
struct Pointer {
    shape: Option<Shape>,
    /// Of its upper left corner, from that of the region. None: not shown.
    at: Option<(i32, i32)>,
}

impl Monitor {
    pub fn new(region: DesktopRect, layers: Layers) -> Self {
        Self {
            region,
            layers,
            way: Way::Lost {
                next: 0,
                attempts: 0,
            },
            clean: Vec::new(),
            picture: Vec::new(),
            pointer: Pointer::default(),
            fresh: false,
        }
    }

    fn size(&self) -> (usize, usize) {
        (self.region.width() as usize, self.region.height() as usize)
    }

    /// The picture is not to be used if it is the same: a redaction can be
    /// missing in it. There will be one more try.
    fn compose(&mut self) -> Look {
        if self.clean.is_empty() {
            return Look::Same;
        }
        let size = self.size();
        self.picture.clone_from(&self.clean);
        self.fresh = self.layers.paint(&mut self.picture).is_err();
        if self.fresh {
            return Look::Same;
        }
        if let (Some(shape), Some(at)) = (&self.pointer.shape, self.pointer.at) {
            shape.draw(&mut self.picture, size, at);
        }
        Look::New
    }

    fn read(&mut self) -> std::result::Result<Look, Notice> {
        let Some(pixels) = capture::read(self.region)? else {
            return Ok(Look::Away);
        };
        self.clean.clear();
        self.clean.extend_from_slice(pixels.as_ref());
        self.pointer = cursor(self.region).unwrap_or_default();
        Ok(Look::New)
    }

    /// The screen alone.
    fn below(&mut self) -> std::result::Result<Look, Notice> {
        match &mut self.way {
            Way::Handed(handed) => {
                match handed.next(self.region, &mut self.clean, &mut self.pointer) {
                    Ok(true) => return Ok(Look::New),
                    Ok(false) => return Ok(Look::Same),
                    // It ends with every change of the desktop or its mode.
                    Err(_) => {
                        self.way = Way::Lost {
                            next: 0,
                            attempts: 0,
                        }
                    }
                }
            }
            Way::Read => return self.read(),
            Way::Lost { .. } => (),
        }
        let Way::Lost { next, attempts } = &mut self.way else {
            return Ok(Look::Same);
        };
        if !capture::input_desktop() {
            *attempts = 0;
            return Ok(Look::Away);
        }
        let now = platform::now();
        if now < *next {
            return Ok(Look::Same);
        }
        match Handed::open(self.region) {
            Ok(Some(handed)) => self.way = Way::Handed(handed),
            Ok(None) => self.way = Way::Read,
            Err(_) if *attempts + 1 >= ATTEMPTS => self.way = Way::Read,
            Err(_) => {
                *attempts += 1;
                *next = now + RETRY;
            }
        }
        Ok(Look::Same)
    }
}

impl Screen for Monitor {
    fn look(&mut self) -> std::result::Result<Look, Notice> {
        let look = self.below()?;
        self.fresh |= look == Look::New;
        // The last picture stays for as long as what goes over it is not known.
        let Ok(changed) = self.layers.follow() else {
            return Ok(Look::Same);
        };
        self.fresh |= changed;
        if look == Look::Away || !self.fresh {
            return Ok(look);
        }
        Ok(self.compose())
    }

    fn picture(&self) -> &[u8] {
        &self.picture
    }
}

/// One monitor whose pictures the system hands over.
struct Handed {
    context: ID3D11DeviceContext,
    pictures: IDXGIOutputDuplication,
    /// The part with the region, where the processor can read it.
    part: ID3D11Texture2D,
    source: D3D11_BOX,
    turn: Turn,
    origin: (i32, i32),
    /// The first picture has no time, but what was there before is old.
    copied: bool,
}

/// Lets the system go on, also after an error.
struct Frame<'a>(&'a IDXGIOutputDuplication);
impl Drop for Frame<'_> {
    fn drop(&mut self) {
        // SAFETY: only made after a frame was acquired.
        let _ = unsafe { self.0.ReleaseFrame() };
    }
}

impl Handed {
    /// None if the system says that it never will for this monitor.
    fn open(region: DesktopRect) -> Result<Option<Self>> {
        // SAFETY: calls on objects of our own, with valid places for results.
        unsafe {
            let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
            for adapter in (0..).map_while(|i| factory.EnumAdapters1(i).ok()) {
                for output in (0..).map_while(|i| adapter.EnumOutputs(i).ok()) {
                    let desc = output.GetDesc()?;
                    let RECT {
                        left,
                        top,
                        right,
                        bottom,
                    } = desc.DesktopCoordinates;
                    let screen = DesktopRect {
                        left,
                        top,
                        right,
                        bottom,
                    };
                    if screen.intersection(region) == Some(region) {
                        return Self::of(&adapter, &output, screen, region);
                    }
                }
            }
        }
        Ok(None)
    }

    unsafe fn of(
        adapter: &IDXGIAdapter1,
        output: &IDXGIOutput,
        screen: DesktopRect,
        region: DesktopRect,
    ) -> Result<Option<Self>> {
        let (mut device, mut context) = (None, None);
        D3D11CreateDevice(
            adapter,
            D3D_DRIVER_TYPE_UNKNOWN,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )?;
        let (Some(device), Some(context)) = (device, context) else {
            return Ok(None);
        };
        let pictures = match output.cast::<IDXGIOutput1>()?.DuplicateOutput(&device) {
            Ok(pictures) => pictures,
            Err(e) if e.code() == DXGI_ERROR_UNSUPPORTED => return Ok(None),
            Err(e) => return Err(e),
        };
        let desc = pictures.GetDesc();
        let turn = match desc.Rotation {
            DXGI_MODE_ROTATION_ROTATE90 => Turn::Quarter,
            DXGI_MODE_ROTATION_ROTATE180 => Turn::Half,
            DXGI_MODE_ROTATION_ROTATE270 => Turn::ThreeQuarters,
            _ => Turn::None,
        };
        let part = DesktopRect {
            left: region.left - screen.left,
            top: region.top - screen.top,
            right: region.right - screen.left,
            bottom: region.bottom - screen.top,
        };
        let from = turn.source(part, (screen.width(), screen.height()));
        let card = DesktopRect {
            left: 0,
            top: 0,
            right: desc.ModeDesc.Width as i32,
            bottom: desc.ModeDesc.Height as i32,
        };
        // The mode is not the one the region was chosen in.
        if from.intersection(card) != Some(from) {
            return Err(DXGI_ERROR_ACCESS_LOST.into());
        }
        let texture = D3D11_TEXTURE2D_DESC {
            Width: from.width() as u32,
            Height: from.height() as u32,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
        };
        let mut part = None;
        device.CreateTexture2D(&texture, None, Some(&mut part))?;
        let Some(part) = part else { return Ok(None) };
        Ok(Some(Self {
            context,
            pictures,
            part,
            source: D3D11_BOX {
                left: from.left as u32,
                top: from.top as u32,
                front: 0,
                right: from.right as u32,
                bottom: from.bottom as u32,
                back: 1,
            },
            turn,
            origin: (region.left - screen.left, region.top - screen.top),
            copied: false,
        }))
    }

    /// Whether anything is new since the last call. It never waits.
    fn next(
        &mut self,
        region: DesktopRect,
        clean: &mut Vec<u8>,
        pointer: &mut Pointer,
    ) -> Result<bool> {
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource = None;
        // SAFETY: valid places for the results. What is mapped is read only
        // until Unmap, and has the rows that the texture was made with.
        unsafe {
            match self.pictures.AcquireNextFrame(0, &mut info, &mut resource) {
                Ok(()) => (),
                Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(false),
                Err(e) => return Err(e),
            }
            let frame = Frame(&self.pictures);
            let moved = info.LastMouseUpdateTime != 0;
            if moved {
                let at = info.PointerPosition;
                let from = (at.Position.x - self.origin.0, at.Position.y - self.origin.1);
                pointer.at = at.Visible.as_bool().then_some(from);
            }
            if info.PointerShapeBufferSize != 0 {
                pointer.shape = self.shape(info.PointerShapeBufferSize)?;
            }
            let drawn = info.LastPresentTime != 0 || !self.copied;
            if let Some(resource) = resource.filter(|_| drawn) {
                let screen: ID3D11Texture2D = resource.cast()?;
                self.context.CopySubresourceRegion(
                    &self.part,
                    0,
                    0,
                    0,
                    0,
                    &screen,
                    0,
                    Some(&self.source),
                );
                drop(frame);
                let mut rows = D3D11_MAPPED_SUBRESOURCE::default();
                self.context
                    .Map(&self.part, 0, D3D11_MAP_READ, 0, Some(&mut rows))?;
                let pitch = rows.RowPitch as usize;
                let from = &self.source;
                let (width, height) = (from.right - from.left, from.bottom - from.top);
                let len = pitch * (height as usize - 1) + width as usize * 4;
                let bytes = std::slice::from_raw_parts(rows.pData.cast::<u8>(), len);
                let size = (region.width() as usize, region.height() as usize);
                self.turn.upright(bytes, pitch, size, clean);
                self.context.Unmap(&self.part, 0);
                self.copied = true;
            }
            Ok(drawn || moved)
        }
    }

    /// None for a kind that is not known.
    unsafe fn shape(&self, size: u32) -> Result<Option<Shape>> {
        let mut data = vec![0; size as usize];
        let mut info = DXGI_OUTDUPL_POINTER_SHAPE_INFO::default();
        let mut needed = 0;
        self.pictures.GetFramePointerShape(
            size,
            data.as_mut_ptr().cast(),
            &mut needed,
            &mut info,
        )?;
        let kind = match DXGI_OUTDUPL_POINTER_SHAPE_TYPE(info.Type as i32) {
            DXGI_OUTDUPL_POINTER_SHAPE_TYPE_COLOR => Kind::Color,
            DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MASKED_COLOR => Kind::Masked,
            DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MONOCHROME => Kind::Mono,
            _ => return Ok(None),
        };
        Ok(Some(Shape {
            kind,
            width: info.Width as usize,
            height: info.Height as usize,
            pitch: info.Pitch as usize,
            data,
        }))
    }
}

/// The pointer as it is now, for a region that is read.
// https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-getcursorinfo
// https://learn.microsoft.com/windows/win32/api/winuser/ns-winuser-iconinfo
fn cursor(region: DesktopRect) -> Option<Pointer> {
    // SAFETY: valid places for the results. The bitmaps are ours to delete.
    unsafe {
        let mut now = CURSORINFO {
            cbSize: size_of::<CURSORINFO>() as u32,
            ..Default::default()
        };
        GetCursorInfo(&mut now).ok()?;
        if now.flags.0 & CURSOR_SHOWING.0 == 0 {
            return None;
        }
        let mut icon = ICONINFO::default();
        GetIconInfo(now.hCursor.into(), &mut icon).ok()?;
        let mask = Owned::new(icon.hbmMask);
        let color = (!icon.hbmColor.is_invalid()).then(|| Owned::new(icon.hbmColor));
        let at = (
            now.ptScreenPos.x - icon.xHotspot as i32 - region.left,
            now.ptScreenPos.y - icon.yHotspot as i32 - region.top,
        );
        let shape = match color {
            None => bits(*mask),
            Some(color) => colored(*color, bits(*mask)?),
        };
        Some(Pointer {
            shape: Some(shape?),
            at: Some(at),
        })
    }
}

/// A bitmap of one bit for each pixel.
unsafe fn bits(bitmap: HBITMAP) -> Option<Shape> {
    let (width, height, pitch) = measure(bitmap)?;
    let mut data = vec![0; pitch * height];
    let len = data.len() as i32;
    (GetBitmapBits(bitmap, len, data.as_mut_ptr().cast()) == len).then_some(Shape {
        kind: Kind::Mono,
        width,
        height,
        pitch,
        data,
    })
}

unsafe fn measure(bitmap: HBITMAP) -> Option<(usize, usize, usize)> {
    let mut info = BITMAP::default();
    let size = size_of::<BITMAP>() as i32;
    let known = GetObjectW(bitmap.into(), size, Some((&raw mut info).cast())) == size;
    (known && info.bmWidth > 0 && info.bmHeight > 0).then_some((
        info.bmWidth as usize,
        info.bmHeight as usize,
        info.bmWidthBytes as usize,
    ))
}

unsafe fn colored(bitmap: HBITMAP, mask: Shape) -> Option<Shape> {
    let (width, height, _) = measure(bitmap)?;
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width as i32,
            biHeight: -(height as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut data = vec![0; width * height * 4];
    let dc = CreateCompatibleDC(None);
    let read = GetDIBits(
        dc,
        bitmap,
        0,
        height as u32,
        Some(data.as_mut_ptr().cast()),
        &mut info,
        DIB_RGB_COLORS,
    );
    let _ = DeleteDC(dc);
    if read as usize != height {
        return None;
    }
    let mut kind = Kind::Color;
    let pixels = data.as_chunks_mut::<4>().0;
    if pixels.iter().all(|p| p[3] == 0) {
        // An old one, whose mask says where it is.
        kind = Kind::Masked;
        for (i, pixel) in pixels.iter_mut().enumerate() {
            let (x, y) = (i % width, i / width);
            let byte = mask.data.get(y * mask.pitch + x / 8)?;
            pixel[3] = (byte >> (7 - x % 8) & 1).wrapping_neg();
        }
    }
    Some(Shape {
        kind,
        width,
        height,
        pitch: width * 4,
        data,
    })
}
