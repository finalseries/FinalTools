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
    record::{clock_text, silent, Shown, Source, LEVELS},
    region::{DesktopRect, Layout, Monitor, Point},
};
use std::rc::Rc;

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
    /// The switch of a source.
    Sound(Source),
    /// Those of what is shown of the keys and the mouse.
    Keys,
    Pointer,
    /// 標注: opens and closes the bar with the tools.
    Annotate,
}

/// 標注 on the bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tools {
    /// Windows can not keep them out of the film (SC-EDGE-1113).
    Never,
    Closed,
    Open,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Item {
    pub button: Button,
    pub label: &'static str,
    /// What it can also say, in the same place.
    or: &'static str,
    pub enabled: bool,
    /// Only for a switch.
    pub switch: Option<Switch>,
    /// What it opens is there.
    pub open: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Switch {
    pub on: bool,
    /// How loud it is, up to [`LEVELS`].
    pub level: u8,
}

/// The switches of the keys and the mouse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Drawn {
    pub keys: bool,
    pub shown: Shown,
    pub pointer: bool,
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
const GREEN: Rgb = [74, 214, 120];

// Logical pixels.
const HEIGHT: i32 = 48;
const BUTTON: i32 = 32;
const LEAST: i32 = 64;
const PAD: i32 = 8;
const SIDE: i32 = 16;
const DOT: i32 = 10;
const FONT: i32 = 14;
/// The switch before its label.
const TRACK: (i32, i32) = (28, 16);

fn item(button: Button, label: &'static str) -> Item {
    Item {
        button,
        label,
        or: label,
        enabled: true,
        switch: None,
        open: false,
    }
}

/// The switches of these sources, and of what is shown.
fn switches(sounds: &[(Source, Switch)], drawn: Drawn) -> impl Iterator<Item = Item> + '_ {
    let flip = |on| Some(Switch { on, level: 0 });
    let plain = tr!("按键", "Keys");
    // For as long as it is so, and beside any other note (SC-REQ-1131).
    let all = match drawn.shown {
        Shown::Shortcuts => plain,
        Shown::All => tr!("按键（密码也会录进去）", "Keys (records passwords too)"),
    };
    let keys = Item {
        switch: flip(drawn.keys),
        or: all,
        ..item(Button::Keys, if drawn.keys { all } else { plain })
    };
    let pointer = Item {
        switch: flip(drawn.pointer),
        ..item(Button::Pointer, tr!("鼠标", "Mouse"))
    };
    let sounds = sounds.iter().map(|&(source, switch)| {
        let label = match source {
            Source::System => tr!("系统声音", "System sound"),
            Source::Microphone => tr!("麦克风", "Microphone"),
        };
        Item {
            switch: Some(switch),
            ..item(Button::Sound(source), label)
        }
    });
    sounds.chain([keys, pointer])
}

pub fn rough() -> &'static str {
    tr!("画面可能不流畅", "May not be smooth")
}

/// Neither the keys nor the mouse can be read.
pub fn unseen() -> &'static str {
    tr!("无法显示按键与鼠标", "Keys and mouse can’t be shown")
}

/// Why there is no annotating (SC-EDGE-1113).
pub fn unmarked() -> &'static str {
    tr!(
        "标注需要 Windows 10 2004 或更高版本",
        "Annotating needs Windows 10 version 2004 or later"
    )
}

fn annotate(tools: Tools) -> Item {
    Item {
        enabled: tools != Tools::Never,
        open: tools == Tools::Open,
        ..item(Button::Annotate, tr!("标注", "Annotate"))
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

    /// `start` is whether it can.
    pub fn ready(
        (width, height): (i32, i32),
        sounds: &[(Source, Switch)],
        drawn: Drawn,
        tools: Tools,
        start: bool,
        note: Option<&'static str>,
        escape: bool,
    ) -> Self {
        let start = Item {
            enabled: start,
            ..item(Button::Start, tr!("开始", "Start"))
        };
        let items = switches(sounds, drawn).chain([annotate(tools), start, cancel(escape)]);
        Self {
            note,
            // The note comes with a click on a switch.
            steady: true,
            ..Self::plain(format!("{width} × {height}"), items.collect())
        }
    }

    /// `microphone` is whether it will hear the user: that is always said (SC-REQ-1116).
    pub fn counting(seconds: u64, microphone: bool, escape: bool) -> Self {
        let text = trf!("{seconds} 秒后开始", "Starts in {seconds} sec");
        Self {
            note: microphone.then(|| tr!("麦克风已打开", "The microphone is on")),
            ..Self::plain(text, vec![cancel(escape)])
        }
    }

    /// `note` is what is wrong, if something is.
    pub fn running(
        film: u64,
        sounds: &[(Source, Switch)],
        drawn: Drawn,
        tools: Tools,
        paused: bool,
        note: Option<&'static str>,
    ) -> Self {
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
            note
        };
        let buttons = [
            annotate(tools),
            change,
            item(Button::Finish, tr!("完成", "Done")),
            item(Button::Abandon, tr!("放弃", "Discard")),
        ];
        Self {
            dot: Some(if paused { AMBER } else { RED }),
            text: clock_text(film),
            room: "00:00:00",
            note,
            steady: true,
            items: switches(sounds, drawn).chain(buttons).collect(),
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
            let track = item.switch.map_or(0, |_| at(TRACK.0 + PAD));
            let w = (label * 11 / 10 + track + at(24)).max(at(LEAST));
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
            if item.open {
                canvas.fill(at, corner, ACCENT, 0.55);
                canvas.outline(at, corner, 1.2 * scale, WHITE, 0.55);
            }
            let label = gdi_text::label(item.label, font, strong)?;
            let mut left = r.left + (r.width() - label.width as i32) / 2;
            if let Some(switch) = item.switch {
                let start = (left - px(self.dpi, TRACK.0 + PAD) / 2) as f32;
                left += px(self.dpi, TRACK.0 + PAD) / 2;
                self.switch(&mut canvas, switch, (start, h as f32 / 2.), at);
            }
            canvas.text(
                left,
                middle(label.height),
                &label,
                WHITE,
                if item.enabled { 1. } else { 0.4 },
            );
        }
        rounded(&mut pixels, (w, h), radius)?;
        Ok(pixels)
    }

    /// A track with a knob, which is on the right and blue while it is on. The
    /// level is along the bottom of the `button`.
    fn switch(&self, canvas: &mut Canvas, on: Switch, (left, middle): (f32, f32), button: Rect) {
        let scale = self.dpi as f32 / 96.;
        let (w, h) = (TRACK.0 as f32 * scale, TRACK.1 as f32 * scale);
        let track = Rect::new(left, middle - h / 2., w, h);
        let (color, alpha) = if on.on { (ACCENT, 1.) } else { (WHITE, 0.25) };
        canvas.fill(track, h / 2., color, alpha);
        let knob = h - 4. * scale;
        let from = left + if on.on { w - h } else { 0. } + 2. * scale;
        let at = Rect::new(from, middle - knob / 2., knob, knob);
        canvas.fill(at, knob / 2., WHITE, if on.on { 1. } else { 0.7 });
        if on.on && on.level > 0 {
            let whole = button.w - 20. * scale;
            let long = whole * f32::from(on.level) / f32::from(LEVELS);
            let (left, top) = (button.x + 10. * scale, button.y + button.h - 5. * scale);
            let loud = Rect::new(left, top, long, 2.5 * scale);
            canvas.fill(loud, 1.2 * scale, GREEN, 1.);
        }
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

/// The same bar on the other side of the region, if there is room for the tools
/// next to it only there: both are to be together.
pub fn with_tools(
    bar: DesktopRect,
    monitor: Monitor,
    region: DesktopRect,
    tools: i32,
) -> DesktopRect {
    let gap = bar.top - region.bottom;
    let top = region.top - gap - bar.height();
    let below = gap >= 0 && bar.bottom + tools > monitor.rect.bottom;
    if below && top - tools >= monitor.rect.top {
        return sized(bar.left, top, (bar.width(), bar.height()));
    }
    bar
}

/// Whether every bar there will be has room beside the region.
pub fn fits_beside(layout: &Layout, region: DesktopRect, shown: Shown) -> bool {
    let Some(monitor) = bar::monitor(layout, region) else {
        return false;
    };
    let on = Switch { on: true, level: 0 };
    let sounds = [(Source::System, on), (Source::Microphone, on)];
    let drawn = Drawn {
        keys: true,
        shown,
        pointer: true,
    };
    // It is asked where there is no annotating.
    let tools = Tools::Never;
    let mut looks = vec![Look::running(0, &sounds, drawn, tools, true, None)];
    let notes = sounds.map(|(source, _)| silent(&[source]));
    let others = [rough(), unseen(), unmarked()];
    for note in notes.into_iter().flatten().chain(others) {
        looks.push(Look::ready(
            (region.width(), region.height()),
            &sounds,
            drawn,
            tools,
            true,
            Some(note),
            true,
        ));
        looks.push(Look::running(0, &sounds, drawn, tools, false, Some(note)));
    }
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
    pub fn place(&self, region: DesktopRect, bars: [Option<DesktopRect>; 2], dpi: u32) -> Point {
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
