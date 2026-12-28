//! Physical pin geometry and state. The helper owns images, windows and output jobs.
mod geometry;
pub mod glow;
mod menu;
pub use geometry::{Borders, DisplayLayout, DisplayMonitor, PinPlacement, Viewport};
pub use menu::{menu_items, Command, MenuExtension, MenuItem, MenuOptions};

use crate::{
    notice::Notice,
    region::{DesktopRect, Direction, Point},
    watch::Choice,
};

const MAX_SCALE: f64 = 16.0;
const MIN_SCALE: f64 = 0.05;
const ZOOM_FACTOR: f64 = 1.25;
const MIN_DISPLAY_PX: i32 = 16;
pub const WHEEL_DELTA: i32 = 120;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PinId(pub u64);

/// Snapshot in physical pixels. Only the collection mutates registered views.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PinView {
    pub id: PinId,
    pub image_width: u32,
    pub image_height: u32,
    pub left: i32,
    pub top: i32,
    pub scale: f64,
    pub opacity_percent: u8,
    pub topmost: bool,
    pub user_hidden: bool,
    pub capture_hidden: bool,
}

impl PinView {
    pub fn visible(&self) -> bool {
        !self.user_hidden && !self.capture_hidden
    }

    pub fn source_constant_alpha(&self) -> u8 {
        ((u16::from(self.opacity_percent) * 255 + 50) / 100) as u8
    }

    // The nearest valid origin is the requested one whenever even a single
    // content pixel overlaps a monitor and the far edges are representable.
    fn place(&mut self, target: Point, layout: &DisplayLayout) {
        let p = layout.clamp(target, self.display_size());
        (self.left, self.top) = (p.x, p.y);
    }

    fn zoom_step(&mut self, up: bool, cursor: Point, layout: &DisplayLayout) -> bool {
        let tiny = self.image_width.min(self.image_height) < MIN_DISPLAY_PX as u32;
        let mut scale = if up {
            (self.scale * ZOOM_FACTOR).min(MAX_SCALE)
        } else {
            (self.scale / ZOOM_FACTOR).max(if tiny { 1.0 } else { MIN_SCALE })
        };
        if (scale - 1.0).abs() < 1e-9 {
            scale = 1.0;
        }
        let (w, h) = self.size_at(scale);
        if scale == self.scale || (!up && !tiny && w.min(h) < MIN_DISPLAY_PX) {
            return false;
        }
        // Anchor using rounded dimensions, including when only one axis changes.
        let anchor = |c: i32, origin: i32, old: i32, new: i32| {
            let c = f64::from(c);
            let pos = c - (c - f64::from(origin)) * (f64::from(new) / f64::from(old));
            pos.round() as i32
        };
        let (old_w, old_h) = self.display_size();
        self.scale = scale;
        let target = Point {
            x: anchor(cursor.x, self.left, old_w, w),
            y: anchor(cursor.y, self.top, old_h, h),
        };
        self.place(target, layout);
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WheelMode {
    Zoom,
    Opacity,
}

struct Pin {
    view: PinView,
    mode: WheelMode,
    remainder: i32,
}

impl Pin {
    fn wheel(
        &mut self,
        mode: WheelMode,
        delta: i32,
        cursor: Point,
        layout: &DisplayLayout,
    ) -> PinEffect {
        if mode != self.mode {
            self.mode = mode;
            self.remainder = 0;
        }
        let total = i64::from(self.remainder) + i64::from(delta);
        self.remainder = (total % i64::from(WHEEL_DELTA)) as i32;
        let steps = total / i64::from(WHEEL_DELTA);
        if steps == 0 {
            return PinEffect::Ignored;
        }
        let v = &mut self.view;
        let percent = match mode {
            WheelMode::Zoom => {
                for _ in 0..steps.unsigned_abs() {
                    if !v.zoom_step(steps > 0, cursor, layout) {
                        break;
                    }
                }
                (v.scale * 100.0).round() as u16
            }
            WheelMode::Opacity => {
                v.opacity_percent =
                    (i64::from(v.opacity_percent) + steps * 10).clamp(10, 100) as u8;
                u16::from(v.opacity_percent)
            }
        };
        PinEffect::ShowPercent {
            id: v.id,
            mode,
            percent,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum PinInput<'a> {
    Raise,
    DragTo(Point),
    Arrow(Direction),
    Wheel {
        mode: WheelMode,
        delta: i32,
        cursor: Point,
    },
    Command(Command, MenuOptions<'a>),
}

#[derive(Debug, PartialEq, Eq)]
pub enum PinEffect {
    Ignored,
    Notify(Notice),
    Update(PinId),
    /// Apply the view and show a nonactivating hint, even at a limit.
    ShowPercent {
        id: PinId,
        mode: WheelMode,
        percent: u16,
    },
    /// Output or extension command. The helper resolves the original by id.
    Dispatch(PinId, Command),
    Hide(Vec<PinId>),
    /// Bottom to top, respecting each view's topmost flag, without activation.
    Show(Vec<PinId>),
    ConfirmClose {
        count: u32,
        default: Choice,
    },
    RaiseConfirmation,
    CancelConfirmation,
    /// Cancel save dialogs, uncommitted writes and pending copies before
    /// destroying the listed windows. Committed files are never removed.
    CancelJobsThenClose(Vec<PinId>),
}

#[derive(Debug, PartialEq, Eq)]
pub enum CreateError {
    Locked,
    InvalidGeometry,
    OutOfMemory,
}

/// Bottom to top within the normal and topmost bands.
#[derive(Default)]
pub struct PinCollection {
    pins: Vec<Pin>,
    last_id: u64,
    confirming: bool,
}

impl PinCollection {
    pub fn get(&self, id: PinId) -> Option<&PinView> {
        self.pins.iter().map(|p| &p.view).find(|v| v.id == id)
    }

    /// In no particular order.
    pub fn views(&self) -> impl Iterator<Item = &PinView> {
        self.pins.iter().map(|p| &p.view)
    }

    pub fn total_count(&self) -> u32 {
        self.pins.len().try_into().unwrap_or(u32::MAX)
    }

    pub fn user_hidden_count(&self) -> u32 {
        self.pins
            .iter()
            .filter(|p| p.view.user_hidden)
            .count()
            .try_into()
            .unwrap_or(u32::MAX)
    }

    /// Pin contributions to wire::State. Background writes have no dialog.
    pub fn stats(&self, save_dialog_open: bool) -> (u32, u32, bool) {
        (
            self.total_count(),
            self.user_hidden_count(),
            self.confirming || save_dialog_open,
        )
    }

    pub fn visible_content_rects(&self) -> Vec<(PinId, DesktopRect)> {
        self.pins
            .iter()
            .filter(|p| p.view.visible())
            .map(|p| (p.view.id, p.view.content_rect()))
            .collect()
    }

    /// The helper also gates unrelated plugin actions on this lock.
    pub fn confirmation_open(&self) -> bool {
        self.confirming
    }

    pub fn create(
        &mut self,
        width: u32,
        height: u32,
        placement: PinPlacement,
        topmost: bool,
    ) -> Result<PinId, CreateError> {
        if self.confirming {
            return Err(CreateError::Locked);
        }
        let id = PinId(
            self.last_id
                .checked_add(1)
                .ok_or(CreateError::OutOfMemory)?,
        );
        let view = PinView::new(id, width, height, placement, topmost)
            .ok_or(CreateError::InvalidGeometry)?;
        self.pins
            .try_reserve(1)
            .map_err(|_| CreateError::OutOfMemory)?;
        self.last_id = id.0;
        self.insert_on_top(Pin {
            view,
            mode: WheelMode::Zoom,
            remainder: 0,
        });
        Ok(id)
    }

    fn insert_on_top(&mut self, pin: Pin) {
        let index = if pin.view.topmost {
            self.pins.len()
        } else {
            self.pins.partition_point(|p| !p.view.topmost)
        };
        self.pins.insert(index, pin);
    }

    /// Keyboard and menu commands pass through the same availability check.
    pub fn interact(
        &mut self,
        id: PinId,
        input: PinInput<'_>,
        layout: &DisplayLayout,
    ) -> PinEffect {
        if self.confirming {
            return PinEffect::Ignored;
        }
        let Some(i) = self
            .pins
            .iter()
            .position(|p| p.view.id == id && p.view.visible())
        else {
            return PinEffect::Ignored;
        };
        self.act(i, input, layout)
    }

    /// From the list of the pins, where also a hidden one can be used.
    pub fn manage(
        &mut self,
        id: PinId,
        command: Command,
        options: MenuOptions<'_>,
        layout: &DisplayLayout,
    ) -> PinEffect {
        let at = self.pins.iter().position(|p| p.view.id == id);
        match at.filter(|_| !self.confirming) {
            Some(i) => self.act(i, PinInput::Command(command, options), layout),
            None => PinEffect::Ignored,
        }
    }

    /// Puts a pin in front, and back onto a screen if hardly any of it is on one.
    pub fn reveal(&mut self, id: PinId, layout: &DisplayLayout) -> PinEffect {
        let at = self.pins.iter().position(|p| p.view.id == id);
        let Some(i) = at.filter(|_| !self.confirming) else {
            return PinEffect::Ignored;
        };
        let mut pin = self.pins.remove(i);
        let v = &mut pin.view;
        let (width, height) = v.display_size();
        let enough = |r: DesktopRect| r.width() >= width.min(48) && r.height() >= height.min(48);
        let seen = |m: &DisplayMonitor| m.work.intersection(v.content_rect()).is_some_and(enough);
        if !layout.monitors().iter().any(seen) {
            let work = layout.primary_work();
            let start = |from: i32, room: i32, size: i32| from + ((room - size) / 2).max(0);
            let target = Point {
                x: start(work.left, work.width(), width),
                y: start(work.top, work.height(), height),
            };
            v.place(target, layout);
        }
        self.insert_on_top(pin);
        PinEffect::Update(id)
    }

    fn act(&mut self, i: usize, input: PinInput<'_>, layout: &DisplayLayout) -> PinEffect {
        let pin = &mut self.pins[i];
        let v = &mut pin.view;
        let id = v.id;
        match input {
            PinInput::Raise => {
                let pin = self.pins.remove(i);
                self.insert_on_top(pin);
            }
            PinInput::Wheel {
                mode,
                delta,
                cursor,
            } => return pin.wheel(mode, delta, cursor, layout),
            PinInput::DragTo(target) => v.place(target, layout),
            PinInput::Arrow(direction) => {
                let mut target = Point {
                    x: v.left,
                    y: v.top,
                };
                match direction {
                    Direction::Left => target.x = target.x.saturating_sub(1),
                    Direction::Right => target.x = target.x.saturating_add(1),
                    Direction::Up => target.y = target.y.saturating_sub(1),
                    Direction::Down => target.y = target.y.saturating_add(1),
                }
                let p = layout.clamp(target, v.display_size());
                // A one-pixel move must never jump diagonally across a gap.
                if p != target && layout.overlaps(v.content_rect()) {
                    return PinEffect::Ignored;
                }
                (v.left, v.top) = (p.x, p.y);
            }
            PinInput::Command(command, options) => {
                if !options.enabled(command) {
                    return PinEffect::Ignored;
                }
                match command {
                    Command::ToggleTopmost => {
                        let mut pin = self.pins.remove(i);
                        pin.view.topmost = !pin.view.topmost;
                        self.insert_on_top(pin);
                    }
                    Command::ResetZoom => {
                        v.scale = 1.0;
                        v.place(
                            Point {
                                x: v.left,
                                y: v.top,
                            },
                            layout,
                        );
                        return PinEffect::ShowPercent {
                            id,
                            mode: WheelMode::Zoom,
                            percent: 100,
                        };
                    }
                    Command::Close => {
                        self.pins.remove(i);
                        return PinEffect::CancelJobsThenClose(vec![id]);
                    }
                    _ => return PinEffect::Dispatch(id, command),
                }
            }
        }
        PinEffect::Update(id)
    }

    pub fn toggle_all(&mut self, overlay_active: bool, save_dialog_open: bool) -> PinEffect {
        if overlay_active {
            return PinEffect::Ignored;
        }
        if self.confirming || save_dialog_open {
            return PinEffect::Notify(Notice::DialogOpen);
        }
        if self.pins.is_empty() {
            return PinEffect::Notify(Notice::NoPins);
        }
        let hide = self.pins.iter().any(|p| !p.view.user_hidden);
        self.set_hidden(None, hide)
    }

    /// Shows or hides one pin, or all of them.
    pub fn set_hidden(&mut self, only: Option<PinId>, hide: bool) -> PinEffect {
        if self.confirming {
            return PinEffect::Ignored;
        }
        let mut changed = Vec::new();
        let chosen = |p: &&mut Pin| only.is_none_or(|id| p.view.id == id);
        for pin in self.pins.iter_mut().filter(chosen) {
            let v = &mut pin.view;
            let visible = v.visible();
            v.user_hidden = hide;
            if visible != v.visible() {
                changed.push(v.id);
            }
        }
        if hide {
            PinEffect::Hide(changed)
        } else {
            PinEffect::Show(changed)
        }
    }

    pub fn request_close_all(&mut self, overlay_active: bool) -> PinEffect {
        if overlay_active {
            return PinEffect::Ignored;
        }
        if self.confirming {
            return PinEffect::RaiseConfirmation;
        }
        if self.pins.is_empty() {
            return PinEffect::Notify(Notice::NoPins);
        }
        self.confirming = true;
        PinEffect::ConfirmClose {
            count: self.total_count(),
            default: Choice::default(),
        }
    }

    pub fn answer_close_all(&mut self, choice: Choice) -> PinEffect {
        if !self.confirming {
            return PinEffect::Ignored;
        }
        if choice == Choice::Cancel {
            self.confirming = false;
            return PinEffect::CancelConfirmation;
        }
        self.force_close_all()
    }

    /// Host exit, disable and shutdown bypass both overlay and confirmation.
    pub fn force_close_all(&mut self) -> PinEffect {
        self.confirming = false;
        PinEffect::CancelJobsThenClose(self.pins.drain(..).map(|p| p.view.id).collect())
    }

    pub fn hide_visible_for_capture(&mut self) -> Vec<PinId> {
        if self.confirming {
            return Vec::new();
        }
        let mut hidden = Vec::new();
        for pin in &mut self.pins {
            if pin.view.visible() {
                pin.view.capture_hidden = true;
                hidden.push(pin.view.id);
            }
        }
        hidden
    }

    pub fn restore_after_capture(&mut self, ids: &[PinId]) -> Vec<PinId> {
        let mut show = Vec::new();
        for pin in &mut self.pins {
            let v = &mut pin.view;
            if v.capture_hidden && ids.contains(&v.id) {
                v.capture_hidden = false;
                if v.visible() {
                    show.push(v.id);
                }
            }
        }
        show
    }

    /// Reposition even hidden pins, but move only visible windows now.
    pub fn apply_display_layout(&mut self, layout: &DisplayLayout) -> Vec<PinId> {
        let work = layout.primary_work();
        let mut moved = Vec::new();
        for pin in &mut self.pins {
            let v = &mut pin.view;
            if !layout.overlaps(v.content_rect()) {
                v.place(
                    Point {
                        x: work.left,
                        y: work.top,
                    },
                    layout,
                );
                if v.visible() {
                    moved.push(v.id);
                }
            }
        }
        moved
    }
}
