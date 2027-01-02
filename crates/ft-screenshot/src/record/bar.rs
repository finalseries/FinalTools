//! What is said beside the bar, the number before it starts, and 按鍵提示.
use crate::{
    annotate_win::gdi_text,
    scroll::bar::{filled, px, rounded, sized},
};
use ft_common::tr;
use ft_screenshot::glass::{Canvas, Rect, Rgb, WHITE};
use ft_shot_core::{
    notice::Notice,
    region::{DesktopRect, Point},
};
use std::rc::Rc;

const AMBER: Rgb = [255, 196, 92];

pub fn rough() -> &'static str {
    tr!("画面可能不流畅", "May not be smooth")
}

pub fn paused() -> &'static str {
    tr!("已暂停", "Paused")
}

/// Neither the keys nor the mouse can be read.
pub fn unseen() -> &'static str {
    tr!("无法显示按键与鼠标", "Keys and mouse can’t be shown")
}

/// For as long as all keys are shown (SC-REQ-1131).
pub fn passwords() -> &'static str {
    tr!(
        "会显示全部按键，输入的密码也会录进去",
        "All keys are shown, so passwords you type are recorded too"
    )
}

/// The same beside the choice (SC-REQ-1154).
pub fn typing() -> &'static str {
    tr!(
        "打字也显示，输入的密码也会录进去",
        "Includes typing, even passwords"
    )
}

/// Why there is no annotating (SC-EDGE-1113).
pub fn unmarked() -> &'static str {
    tr!(
        "标注需要 Windows 10 2004 或更高版本",
        "Annotating needs Windows 10 version 2004 or later"
    )
}

/// SC-REQ-1141.
pub fn unheard() -> &'static str {
    tr!(
        "没有听到麦克风的声音，说句话试试，或换一个麦克风",
        "The microphone is silent. Say something, or choose another one"
    )
}

/// SC-EDGE-1117.
pub fn instead() -> &'static str {
    tr!(
        "选用的麦克风不在，先用 Windows 默认的麦克风",
        "Your microphone isn’t available, so the Windows default is in use"
    )
}

/// SC-REQ-1145.
pub fn soundless() -> &'static str {
    tr!("GIF 没有声音", "GIFs have no sound")
}

/// SC-REQ-1111.
pub fn cramped() -> &'static str {
    tr!(
        "范围外放不下这个面板，请选小一点的范围",
        "There’s no room for these options outside the area. Select a smaller area"
    )
}

/// The number in the middle of the region, before it starts.
pub fn number(seconds: u64, dpi: u32) -> Result<((i32, i32), Vec<u8>), Notice> {
    let side = px(dpi, 128);
    let n = side as usize;
    let mut pixels = filled([38, 27, 22, 255], n * n)?;
    let mut canvas = Canvas::new(n, n, &mut pixels).ok_or(Notice::CaptureFailed)?;
    let label = gdi_text::label(&seconds.to_string(), px(dpi, 72) as u32, true)?;
    canvas.text(
        (side - label.width as i32) / 2,
        (side - label.height as i32) / 2,
        &label,
        WHITE,
        1.,
    );
    rounded(&mut pixels, (n, n), side as f32 / 2.)?;
    Ok(((side, side), pixels))
}

/// 按鍵提示: the keys side by side, as premultiplied BGRA.
pub struct Hint {
    pub names: Vec<String>,
    pub times: u32,
    pub size: (i32, i32),
    pub pixels: Vec<u8>,
}

// Logical pixels.
const HINT: i32 = 56;
const CAP: i32 = 38;
const LETTERS: i32 = 20;
/// Beside the letters of a key, and between the keys and what is between them.
const INSIDE: i32 = 12;
const BETWEEN: i32 = 7;
/// From the hint to the edge of the region or to the bar.
const AWAY: i32 = 28;

impl Hint {
    /// Smaller than usual only if it would not fit into the region.
    pub fn new(
        names: &[String],
        times: u32,
        region: DesktopRect,
        dpi: u32,
    ) -> Result<Self, Notice> {
        let mut dpi = dpi;
        loop {
            let hint = Self::sized(names, times, dpi)?;
            let fits = hint.size.0 <= region.width() && hint.size.1 <= region.height();
            if fits || dpi <= 24 {
                return Ok(hint);
            }
            dpi = (dpi * 9 / 10).max(24);
        }
    }

    fn sized(names: &[String], times: u32, dpi: u32) -> Result<Self, Notice> {
        let at = |n| px(dpi, n);
        let label = |text: &str, bold| gdi_text::label(text, at(LETTERS) as u32, bold);
        let plus = Rc::new(label("+", false)?);
        let caps: Result<Vec<_>, _> = names.iter().map(|name| label(name, true)).collect();
        let count = (times > 1).then(|| label(&format!("×{times}"), true));
        let count = count.transpose()?;
        // The text of each part, its colour, where it begins, and the key it is on.
        let mut parts = Vec::new();
        let mut x = at((HINT - CAP) / 2);
        for (n, cap) in caps?.into_iter().enumerate() {
            if n > 0 {
                x += at(BETWEEN);
                parts.push((plus.clone(), WHITE, x, None));
                x += plus.width as i32 + at(BETWEEN);
            }
            let width = (cap.width as i32 + at(2 * INSIDE)).max(at(CAP));
            let left = x + (width - cap.width as i32) / 2;
            parts.push((Rc::new(cap), WHITE, left, Some((x, width))));
            x += width;
        }
        if let Some(count) = count {
            x += at(INSIDE);
            let width = count.width as i32;
            parts.push((Rc::new(count), AMBER, x, None));
            x += width + at(BETWEEN);
        }
        let size = (x + at((HINT - CAP) / 2), at(HINT));
        let (w, h) = (size.0 as usize, size.1 as usize);
        let scale = dpi as f32 / 96.;
        let mut pixels = filled([38, 27, 22, 255], w * h)?;
        let mut canvas = Canvas::new(w, h, &mut pixels).ok_or(Notice::CaptureFailed)?;
        let (whole, radius) = (Rect::new(0., 0., w as f32, h as f32), 14. * scale);
        canvas.outline(whole, radius, 1.2 * scale, WHITE, 0.3);
        for (text, color, left, cap) in &parts {
            if let Some((x, width)) = cap {
                let (top, high) = ((size.1 - at(CAP)) / 2, at(CAP));
                let r = Rect::new(*x as f32, top as f32, *width as f32, high as f32);
                canvas.fill(r, 8. * scale, WHITE, 0.16);
                canvas.outline(r, 8. * scale, scale, WHITE, 0.35);
            }
            let top = (size.1 - text.height as i32) / 2;
            canvas.text(*left, top, text, *color, 1.);
        }
        rounded(&mut pixels, (w, h), radius)?;
        Ok(Self {
            names: names.to_vec(),
            times,
            size,
            pixels,
        })
    }

    /// In the middle at the bottom of the region (SC-REQ-1129), above the bars if
    /// they are there.
    pub fn place(&self, region: DesktopRect, bars: [Option<DesktopRect>; 3], dpi: u32) -> Point {
        let away = px(dpi, AWAY);
        let x = region.left.midpoint(region.right) - self.size.0 / 2;
        let above = |bottom: i32| Point {
            x: x.max(region.left),
            y: (bottom - away - self.size.1).max(region.top),
        };
        let mut at = above(region.bottom);
        // Above one of them it can be on the other.
        for _ in bars {
            let there = sized(at.x, at.y, self.size);
            let mut covered = bars.iter().flatten();
            if let Some(bar) = covered.find(|bar| bar.intersection(there).is_some()) {
                at = above(bar.top);
            }
        }
        at
    }
}
