//! The look of a result: that of the other windows of the screenshot tool, or
//! the colours of the system while it uses a high contrast theme.
use crate::platform::draw_pixels;
use ft_screenshot::glass::{Canvas, Rect, Rgb, ACCENT, WHITE};
use windows::{
    core::{w, BOOL, PCWSTR},
    Win32::{
        Foundation::{COLORREF, HWND, RECT},
        Graphics::{
            Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE},
            Gdi::*,
        },
        UI::{
            Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
            Controls::SetWindowTheme,
            WindowsAndMessaging::*,
        },
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Theme {
    pub ground: Rgb,
    /// Behind the text and around the picture.
    pub field: Rgb,
    /// On the ground.
    pub text: Rgb,
    /// On the field.
    pub written: Rgb,
    pub quiet: Rgb,
    pub accent: Rgb,
    pub on_accent: Rgb,
    /// The system's colours, without shades of our own between them.
    pub plain: bool,
}

pub(super) const DARK: Theme = Theme {
    ground: [24, 28, 38],
    field: [17, 20, 28],
    text: [240, 243, 248],
    written: [240, 243, 248],
    quiet: [168, 176, 190],
    accent: ACCENT,
    on_accent: WHITE,
    plain: false,
};

pub(super) fn colour([r, g, b]: Rgb) -> COLORREF {
    COLORREF(u32::from_le_bytes([r, g, b, 0]))
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Look {
    pub main: bool,
    pub hot: bool,
    pub down: bool,
    pub dead: bool,
    pub focus: bool,
}

impl Theme {
    // https://learn.microsoft.com/en-us/windows/win32/winauto/high-contrast-parameter
    pub fn now() -> Self {
        let mut contrast = HIGHCONTRASTW {
            cbSize: size_of::<HIGHCONTRASTW>() as u32,
            ..Default::default()
        };
        let known = unsafe {
            SystemParametersInfoW(
                SPI_GETHIGHCONTRAST,
                contrast.cbSize,
                Some(std::ptr::from_mut(&mut contrast).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
        };
        if known.is_ok() && contrast.dwFlags.contains(HCF_HIGHCONTRASTON) {
            Self::system()
        } else {
            DARK
        }
    }

    pub fn system() -> Self {
        let of = |index| {
            let [r, g, b, _] = unsafe { GetSysColor(index) }.to_le_bytes();
            [r, g, b]
        };
        Self {
            ground: of(COLOR_BTNFACE),
            field: of(COLOR_WINDOW),
            text: of(COLOR_BTNTEXT),
            written: of(COLOR_WINDOWTEXT),
            quiet: of(COLOR_BTNTEXT),
            accent: of(COLOR_HIGHLIGHT),
            on_accent: of(COLOR_HIGHLIGHTTEXT),
            plain: true,
        }
    }

    /// The parts that Windows draws: the title bar and the scroll bar.
    /// Neither is dark on every Windows 10.
    // https://learn.microsoft.com/en-us/windows/win32/api/dwmapi/ne-dwmapi-dwmwindowattribute
    // https://learn.microsoft.com/en-us/windows/win32/api/uxtheme/nf-uxtheme-setwindowtheme
    pub fn dress(&self, frame: HWND, edit: HWND) {
        let dark = BOOL::from(!self.plain);
        let scroll = if self.plain {
            PCWSTR::null()
        } else {
            w!("DarkMode_Explorer")
        };
        unsafe {
            let _ = DwmSetWindowAttribute(
                frame,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                std::ptr::from_ref(&dark).cast(),
                size_of::<BOOL>() as u32,
            );
            let _ = SetWindowTheme(edit, scroll, None);
        }
    }

    pub fn fill(&self, dc: HDC, r: &RECT, color: Rgb) {
        unsafe {
            SetDCBrushColor(dc, colour(color));
            FillRect(dc, r, HBRUSH(GetStockObject(DC_BRUSH).0));
        }
    }

    /// What a control gets as an answer to WM_CTLCOLOR…: the brush stays
    /// valid, and nobody has to delete it.
    // https://learn.microsoft.com/en-us/windows/win32/api/wingdi/nf-wingdi-setdcbrushcolor
    pub fn control(&self, dc: HDC, text: Rgb, ground: Rgb) -> isize {
        unsafe {
            SetTextColor(dc, colour(text));
            SetBkColor(dc, colour(ground));
            SetDCBrushColor(dc, colour(ground));
            GetStockObject(DC_BRUSH).0 as isize
        }
    }

    /// A button that fills a client area of this size.
    pub fn button(&self, dc: HDC, area: RECT, text: &mut [u16], font: HFONT, look: Look, dpi: i32) {
        let (width, height) = (area.right.max(0), area.bottom.max(0));
        let filled = look.main && !look.dead;
        let mut ink = if filled { self.on_accent } else { self.text };
        if self.plain {
            let lit = look.hot && !look.dead;
            self.fill(
                dc,
                &area,
                if filled || lit {
                    self.accent
                } else {
                    self.ground
                },
            );
            if lit {
                ink = self.on_accent;
            }
            unsafe {
                SetDCBrushColor(dc, colour(self.text));
                FrameRect(dc, &area, HBRUSH(GetStockObject(DC_BRUSH).0));
            }
        } else {
            let scale = dpi as f32 / 96.;
            let [r, g, b] = self.ground;
            let mut pixels = [b, g, r, 255].repeat((width * height) as usize);
            if let Some(mut canvas) = Canvas::new(width as usize, height as usize, &mut pixels) {
                let all = Rect::new(0., 0., width as f32, height as f32);
                let radius = 8. * scale;
                if filled {
                    canvas.fill(all, radius, self.accent, 1.);
                    canvas.fill(all, radius, WHITE, if look.hot { 0.12 } else { 0. });
                } else {
                    canvas.fill(all, radius, WHITE, if look.hot { 0.2 } else { 0.09 });
                }
                if look.down {
                    canvas.fill(all, radius, [0; 3], 0.2);
                }
                if look.focus {
                    canvas.outline(all, radius, 2. * scale, WHITE, 0.9);
                }
                draw_pixels(dc, width, height, &pixels);
            }
        }
        if look.dead {
            ink = self.quiet;
        }
        unsafe {
            let old = SelectObject(dc, font.into());
            SetBkMode(dc, TRANSPARENT);
            SetTextColor(dc, colour(ink));
            let mut r = area;
            let flags = DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS;
            DrawTextW(dc, text, &mut r, flags);
            if self.plain && look.focus {
                let inner = RECT {
                    left: 3,
                    top: 3,
                    right: width - 3,
                    bottom: height - 3,
                };
                let _ = DrawFocusRect(dc, &inner);
            }
            if !old.is_invalid() {
                SelectObject(dc, old);
            }
        }
    }
}
