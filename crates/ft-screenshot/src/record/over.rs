//! What the film gets on top of the screen: the marks of the user, those of the
//! mouse and the keys, in this order. The windows that show them are left out
//! of the film, so that a redaction can be made anew for every picture, and
//! what belongs above it still is.
use super::job::lock;
use crate::annotate_win::gdi_text::{extent, GdiTextRasterizer};
use ft_screenshot::annotate::live::{lay_picture, Stack};
use ft_shot_core::{
    annotate::{LocalRect, Mark},
    notice::Notice,
    region::DesktopRect,
};
use std::sync::{Arc, Mutex};

/// Premultiplied pixels somewhere on the desktop.
pub struct Sheet {
    pub at: DesktopRect,
    pub pixels: Vec<u8>,
    pub strength: u8,
}

/// Of the two sheets there can be, the later is above.
#[derive(Clone, Copy)]
pub enum Of {
    Pointer,
    Keys,
}

#[derive(Clone, Default)]
struct Now {
    /// Goes on with every change.
    turn: u64,
    marks: Arc<Vec<Mark>>,
    sheets: [Option<Arc<Sheet>>; 2],
}

/// Written by those that show it, and read by the one that takes the pictures.
#[derive(Default)]
pub struct Over(Mutex<Now>);

impl Over {
    pub fn mark(&self, marks: Vec<Mark>) {
        let mut now = lock(&self.0);
        if *now.marks != marks {
            now.marks = Arc::new(marks);
            now.turn += 1;
        }
    }

    pub fn lay(&self, of: Of, sheet: Option<Sheet>) {
        let mut now = lock(&self.0);
        let place = &mut now.sheets[of as usize];
        if place.is_some() || sheet.is_some() {
            *place = sheet.map(Arc::new);
            now.turn += 1;
        }
    }

    #[cfg(test)]
    pub fn marks(&self) -> Vec<Mark> {
        lock(&self.0).marks.to_vec()
    }

    #[cfg(test)]
    pub fn sheet(&self, of: Of) -> Option<Arc<Sheet>> {
        lock(&self.0).sheets[of as usize].clone()
    }
}

/// For the one that takes the pictures of a region.
pub struct Layers {
    over: Arc<Over>,
    region: DesktopRect,
    now: Now,
    stack: Stack,
    /// There is something new that could not be made yet.
    behind: bool,
}

pub fn local(r: DesktopRect, region: DesktopRect) -> LocalRect {
    LocalRect {
        left: r.left - region.left,
        top: r.top - region.top,
        right: r.right - region.left,
        bottom: r.bottom - region.top,
    }
}

impl Layers {
    pub fn new(over: Arc<Over>, region: DesktopRect) -> Self {
        Self {
            over,
            region,
            now: Now::default(),
            stack: Stack::new((region.width() as u32, region.height() as u32)),
            behind: false,
        }
    }

    /// Takes over what is new. True if there is something.
    pub fn follow(&mut self) -> Result<bool, Notice> {
        let new = {
            let now = lock(&self.over.0);
            (now.turn != self.now.turn).then(|| now.clone())
        };
        let mut changed = new.is_some();
        if let Some(new) = new {
            self.behind |= !Arc::ptr_eq(&new.marks, &self.now.marks);
            self.now = new;
        }
        if self.behind {
            self.stack
                .set(&self.now.marks, &GdiTextRasterizer, extent)?;
            self.behind = false;
            changed = true;
        }
        Ok(changed)
    }

    /// On an opaque picture of the region. After an error it is not to be used,
    /// for a redaction can be missing.
    pub fn paint(&self, picture: &mut [u8]) -> Result<(), Notice> {
        self.stack.paint(picture)?;
        let whole = local(self.region, self.region);
        for sheet in self.now.sheets.iter().flatten() {
            let at = local(sheet.at, self.region);
            lay_picture(picture, whole, at, &sheet.pixels, sheet.strength);
        }
        Ok(())
    }
}
