//! The windows of the light around a new pin, one for each side. They take no
//! input, and the pin's own window is not painted again for them.
use super::{hud, upload, Notice, Window};
use ft_screenshot::{glass::ACCENT, pin::BORDER_PX};
use ft_shot_core::{
    pin::{
        glow::{self, FRAME_MS},
        DisplayLayout, PinView,
    },
    region::DesktopRect,
};
use windows::{
    core::{w, BOOL, PCWSTR},
    Win32::{Foundation::POINT, UI::WindowsAndMessaging::*},
};

const CLASS: PCWSTR = w!("FinalTools.Screenshot.Glow");

struct Strip {
    window: Window,
    at: DesktopRect,
    /// Premultiplied.
    bgra: Vec<u8>,
}

impl Strip {
    fn new(glow: &glow::Glow, at: DesktopRect, topmost: bool) -> Result<Self, Notice> {
        static REGISTERED: super::Class = super::Class::new();
        REGISTERED.register(CLASS, Some(hud::proc))?;
        let mut bgra = Vec::new();
        bgra.try_reserve_exact(at.width() as usize * at.height() as usize * 4)
            .map_err(|_| Notice::OutOfMemory)?;
        let [r, g, b] = ACCENT;
        for y in at.top..at.bottom {
            for x in at.left..at.right {
                let a = glow.alpha(x, y);
                let part = |c: u8| ((u16::from(c) * u16::from(a) + 127) / 255) as u8;
                bgra.extend([part(b), part(g), part(r), a]);
            }
        }
        let above = if topmost {
            WS_EX_TOPMOST
        } else {
            WINDOW_EX_STYLE::default()
        };
        Ok(Self {
            window: Window::new(CLASS, WS_EX_TRANSPARENT | above)?,
            at,
            bgra,
        })
    }

    fn draw(&self, strength: u8) -> Result<(), Notice> {
        let origin = POINT {
            x: self.at.left,
            y: self.at.top,
        };
        let size = (self.at.width(), self.at.height());
        upload(self.window.hwnd(), size, &self.bgra, origin, strength)
    }
}

/// A light that is on. Dropping it puts it out.
pub(super) struct Glow {
    began: u64,
    still: bool,
    strips: Vec<Strip>,
    drawn: Option<(u64, u8)>,
}

/// Whether Windows is to animate what is inside windows.
// https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-systemparametersinfow
fn animates() -> bool {
    let mut on = BOOL::from(true);
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(std::ptr::from_mut(&mut on).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    read.is_err() || on.as_bool()
}

impl Glow {
    pub fn new(view: &PinView, layout: &DisplayLayout, now: u64) -> Option<Self> {
        let glow = glow::Glow::around(view, BORDER_PX, layout)?;
        // A light with a side missing would look like a fault.
        let strips: Result<_, _> = glow
            .strips()
            .into_iter()
            .map(|at| Strip::new(&glow, at, view.topmost))
            .collect();
        Some(Self {
            began: now,
            still: !animates(),
            strips: strips.ok()?,
            drawn: None,
        })
    }

    /// Draws it as it is now. None once it is over, and otherwise whether it
    /// wants to be drawn again soon.
    pub fn step(&mut self, now: u64) -> Option<bool> {
        let light = glow::light(now.saturating_sub(self.began), self.still)?;
        let due = self.drawn.is_none_or(|(at, strength)| {
            strength != light.strength && (now.saturating_sub(at) >= FRAME_MS / 2 || !light.moves)
        });
        if due {
            for strip in &self.strips {
                strip.draw(light.strength).ok()?;
            }
            // Over the pin, which it covers in part at the edge of the screen.
            if self.drawn.is_none() {
                for strip in &self.strips {
                    let style = unsafe { GetWindowLongW(strip.window.hwnd(), GWL_EXSTYLE) } as u32;
                    strip.window.show(style & WS_EX_TOPMOST.0 != 0).ok()?;
                }
            }
            self.drawn = Some((now, light.strength));
        }
        Some(light.moves)
    }

    #[cfg(test)]
    pub fn windows(&self) -> Vec<windows::Win32::Foundation::HWND> {
        self.strips.iter().map(|s| s.window.hwnd()).collect()
    }
}
