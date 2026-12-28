//! The bar beside the region: what it says in each state, where its buttons
//! are, and how it looks. All of it in physical pixels of the bar.
use crate::{
    annotate_win::gdi_text,
    scroll::bar::{self, filled, px, rounded, sized},
};
use ft_common::{tr, trf};
use ft_screenshot::glass::{Canvas, Rect, Rgb, ACCENT, WHITE};
use ft_shot_core::{
    notice::Notice,
    record::{clock_text, Refusal},
    region::{DesktopRect, Layout, Monitor, Point},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Start,
    Cancel,
    Pause,
    Resume,
    Finish,
    Abandon,
    Play,
    Folder,
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Item {
    pub button: Button,
    pub label: &'static str,
    /// What it can also say, in the same place.
    or: &'static str,
    pub enabled: bool,
}

/// All that is on the bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Look {
    /// A dot before the text: red while it records.
    dot: Option<Rgb>,
    pub text: String,
    /// Room for this instead, so that the buttons stay while the time goes on.
    room: &'static str,
    pub note: Option<&'static str>,
    /// It comes and goes while the user aims at a button, so it is after them,
    /// and the bar stays where it is.
    pub steady: bool,
    pub items: Vec<Item>,
}

const RED: Rgb = [232, 62, 58];
const AMBER: Rgb = [255, 196, 92];

// Logical pixels.
const HEIGHT: i32 = 48;
const BUTTON: i32 = 32;
const LEAST: i32 = 64;
const PAD: i32 = 8;
const SIDE: i32 = 16;
const DOT: i32 = 10;
const FONT: i32 = 14;

fn item(button: Button, label: &'static str) -> Item {
    Item {
        button,
        label,
        or: label,
        enabled: true,
    }
}

fn cancel(escape: bool) -> Item {
    let label = if escape {
        tr!("取消 Esc", "Cancel Esc")
    } else {
        tr!("取消", "Cancel")
    };
    item(Button::Cancel, label)
}

impl Look {
    fn plain(text: String, items: Vec<Item>) -> Self {
        Self {
            dot: None,
            text,
            room: "",
            note: None,
            steady: false,
            items,
        }
    }

    pub fn ready((width, height): (i32, i32), why: Option<Refusal>, escape: bool) -> Self {
        let start = Item {
            enabled: why.is_none(),
            ..item(Button::Start, tr!("开始", "Start"))
        };
        Self {
            note: why.map(Refusal::text),
            ..Self::plain(format!("{width} × {height}"), vec![start, cancel(escape)])
        }
    }

    pub fn counting(seconds: u64, escape: bool) -> Self {
        let text = trf!("{seconds} 秒后开始", "Starts in {seconds} sec");
        Self::plain(text, vec![cancel(escape)])
    }

    pub fn running(film: u64, paused: bool, rough: bool) -> Self {
        let (pause, resume) = (tr!("暂停", "Pause"), tr!("继续", "Resume"));
        let change = if paused {
            Item {
                or: pause,
                ..item(Button::Resume, resume)
            }
        } else {
            Item {
                or: resume,
                ..item(Button::Pause, pause)
            }
        };
        let note = if paused {
            Some(tr!("已暂停", "Paused"))
        } else {
            rough.then(|| tr!("画面可能不流畅", "May not be smooth"))
        };
        Self {
            dot: Some(if paused { AMBER } else { RED }),
            text: clock_text(film),
            room: "00:00:00",
            note,
            steady: true,
            items: vec![
                change,
                item(Button::Finish, tr!("完成", "Done")),
                item(Button::Abandon, tr!("放弃", "Discard")),
            ],
        }
    }

    pub fn saving() -> Self {
        Self::plain(tr!("正在保存…", "Saving…").to_owned(), Vec::new())
    }

    pub fn told(text: String) -> Self {
        let items = vec![
            item(Button::Play, tr!("打开视频", "Open Video")),
            item(Button::Folder, tr!("在文件夹中显示", "Show in Folder")),
            item(Button::Close, tr!("关闭", "Close")),
        ];
        Self::plain(text, items)
    }
}

/// Where everything of a [`Look`] is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub size: (i32, i32),
    dpi: u32,
    /// The left edges of the text and the note.
    text: i32,
    note: i32,
    slots: Vec<(Item, DesktopRect)>,
}

impl Plan {
    pub fn of(look: &Look, dpi: u32) -> Self {
        let at = |n| px(dpi, n);
        let wide = |text: &str| gdi_text::extent(text, at(FONT) as u32).0 as i32;
        let text = at(SIDE) + look.dot.map_or(0, |_| at(DOT + PAD));
        let mut x = text + wide(&look.text).max(wide(look.room));
        x += at(SIDE);
        let mut note = x;
        let before = look.note.filter(|_| !look.steady);
        x += before.map_or(0, |said| wide(said) + at(SIDE));
        let top = (at(HEIGHT) - at(BUTTON)) / 2;
        let slots = look.items.iter().map(|&item| {
            // The strong one is wider than it was measured.
            let label = wide(item.label).max(wide(item.or));
            let w = (label * 11 / 10 + at(24)).max(at(LEAST));
            let r = sized(x, top, (w, at(BUTTON)));
            x += w + at(PAD);
            (item, r)
        });
        let slots = slots.collect();
        if let Some(said) = look.note.filter(|_| look.steady) {
            note = x + at(PAD);
            x = note + wide(said) + at(SIDE);
        }
        Self {
            size: (x, at(HEIGHT)),
            dpi,
            text,
            note,
            slots,
        }
    }

    pub fn hit(&self, at: Point) -> Option<Button> {
        let mut slots = self.slots.iter();
        slots
            .find(|(item, r)| item.enabled && r.contains(at))
            .map(|(item, _)| item.button)
    }

    #[cfg(test)]
    pub fn slot(&self, button: Button) -> DesktopRect {
        let mut slots = self.slots.iter();
        slots.find(|(item, _)| item.button == button).unwrap().1
    }

    /// The whole bar as premultiplied BGRA.
    pub fn paint(&self, look: &Look) -> Result<Vec<u8>, Notice> {
        let (w, h) = (self.size.0 as usize, self.size.1 as usize);
        let scale = self.dpi as f32 / 96.;
        let mut pixels = filled([38, 27, 22, 255], w * h)?;
        let mut canvas = Canvas::new(w, h, &mut pixels).ok_or(Notice::CaptureFailed)?;
        let (whole, radius) = (Rect::new(0., 0., w as f32, h as f32), 14. * scale);
        canvas.outline(whole, radius, 1.2 * scale, WHITE, 0.3);
        let font = px(self.dpi, FONT) as u32;
        let middle = |height: u32| (h as i32 - height as i32) / 2;
        if let Some(color) = look.dot {
            let dot = px(self.dpi, DOT) as f32;
            let at = Rect::new(px(self.dpi, SIDE) as f32, (h as f32 - dot) / 2., dot, dot);
            canvas.fill(at, dot / 2., color, 1.);
        }
        let text = gdi_text::label(&look.text, font, false)?;
        canvas.text(self.text, middle(text.height), &text, WHITE, 1.);
        if let Some(note) = look.note {
            let note = gdi_text::label(note, font, false)?;
            canvas.text(self.note, middle(note.height), &note, AMBER, 1.);
        }
        for (item, r) in &self.slots {
            let strong = matches!(item.button, Button::Start | Button::Finish | Button::Play);
            let at = Rect::new(
                r.left as f32,
                r.top as f32,
                r.width() as f32,
                r.height() as f32,
            );
            let corner = 9. * scale;
            match (strong, item.enabled) {
                (true, true) => canvas.button(at, corner, ACCENT, scale),
                (_, true) => canvas.fill(at, corner, WHITE, 0.14),
                (_, false) => canvas.fill(at, corner, WHITE, 0.06),
            }
            let label = gdi_text::label(item.label, font, strong)?;
            canvas.text(
                r.left + (r.width() - label.width as i32) / 2,
                middle(label.height),
                &label,
                WHITE,
                if item.enabled { 1. } else { 0.4 },
            );
        }
        rounded(&mut pixels, (w, h), radius)?;
        Ok(pixels)
    }
}

/// A bar for this region, smaller than usual only on a screen it is too wide
/// for, and whether it is in the region.
pub fn place(look: &Look, monitor: Monitor, region: DesktopRect) -> (Plan, DesktopRect, bool) {
    let mut plan = Plan::of(look, monitor.dpi);
    let room = monitor.rect.width();
    while plan.size.0 > room && plan.dpi > 24 {
        let dpi = i64::from(plan.dpi) * i64::from(room) / i64::from(plan.size.0);
        plan = Plan::of(look, (dpi as u32).min(plan.dpi - 1));
    }
    match bar::beside(monitor, region, plan.size) {
        Some((r, inside)) => (plan, r, inside),
        None => {
            let r = sized(monitor.rect.left, monitor.rect.top, plan.size);
            (plan, r, true)
        }
    }
}

/// Whether every bar there will be has room beside the region.
pub fn fits_beside(layout: &Layout, region: DesktopRect) -> bool {
    let Some(monitor) = bar::monitor(layout, region) else {
        return false;
    };
    let looks = [
        Look::ready((region.width(), region.height()), None, true),
        Look::running(0, true, false),
        Look::running(0, false, true),
    ];
    looks.iter().all(|look| !place(look, monitor, region).2)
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
