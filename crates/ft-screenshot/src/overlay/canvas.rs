//! Only frozen pixels and selection-local marks can enter these buffers.
use super::*;
use crate::{annotate_win::gdi_text::GdiTextRasterizer, capture::Shot};
use ft_screenshot::annotate::{apply_mark, compose};
use ft_shot_core::annotate::{AnnotateSession, Draft, Mark};

/// The frozen pixels with some of the lowest layers on them.
struct Image {
    layers: Vec<Mark>,
    pixels: Vec<u8>,
}

impl Image {
    fn is_part_of(&self, layers: &[Mark]) -> bool {
        layers.starts_with(&self.layers)
    }

    /// One layer at a time. A failed one leaves the image with those below.
    fn grow(&mut self, rect: DesktopRect, layers: &[Mark]) -> Result<(), Notice> {
        for mark in &layers[self.layers.len()..] {
            self.layers
                .try_reserve(1)
                .map_err(|_| Notice::OutOfMemory)?;
            apply(rect, &mut self.pixels, mark)?;
            self.layers.push(mark.clone());
        }
        Ok(())
    }
}

fn apply(rect: DesktopRect, pixels: &mut [u8], mark: &Mark) -> Result<(), Notice> {
    let (w, h) = (rect.width() as u32, rect.height() as u32);
    apply_mark(w, h, pixels, mark, &GdiTextRasterizer)
}

fn copy(from: &[u8], to: &mut Vec<u8>) -> Result<(), Notice> {
    to.clear();
    to.try_reserve_exact(from.len())
        .map_err(|_| Notice::OutOfMemory)?;
    to.extend_from_slice(from);
    Ok(())
}

#[derive(Default)]
pub(super) struct Canvas {
    base: Option<(DesktopRect, Vec<u8>)>,
    /// Every layer.
    committed: Option<Image>,
    /// The layers below the one that is being changed. While it changes, only
    /// that one and those above have to be painted again.
    below: Option<Image>,
    preview: Vec<u8>,
}

impl Canvas {
    fn part(
        &mut self,
        rect: DesktopRect,
        layers: &[Mark],
        crop: impl FnOnce(DesktopRect) -> Result<Shot, Notice>,
    ) -> Result<&Image, Notice> {
        let image = match self.below.take().filter(|i| i.is_part_of(layers)) {
            Some(image) => image,
            None => {
                if !matches!(&self.base, Some((r, _)) if *r == rect) {
                    self.base = Some((rect, crop(rect)?.bgra));
                }
                let (w, h) = (rect.width() as u32, rect.height() as u32);
                let base = &self.base.as_ref().unwrap().1;
                Image {
                    layers: Vec::new(),
                    pixels: compose(w, h, base, &[], None, &GdiTextRasterizer)?,
                }
            }
        };
        let image = self.below.insert(image);
        image.grow(rect, layers)?;
        Ok(image)
    }

    fn committed(
        &mut self,
        rect: DesktopRect,
        layers: &[Mark],
        crop: impl FnOnce(DesktopRect) -> Result<Shot, Notice>,
    ) -> Result<&[u8], Notice> {
        let same_place = matches!(&self.base, Some((r, _)) if *r == rect);
        if !same_place {
            self.committed = None;
            self.below = None;
        }
        let old = self.committed.take();
        let mut image = match old {
            Some(image) if image.is_part_of(layers) => image,
            old => {
                let kept = old.map_or(0, |old| {
                    let pairs = old.layers.iter().zip(layers);
                    pairs.take_while(|(a, b)| a == b).count()
                });
                let part = self.part(rect, &layers[..kept], crop)?;
                let mut pixels = Vec::new();
                copy(&part.pixels, &mut pixels)?;
                let layers = part.layers.clone();
                if kept == 0 {
                    // No more than the frozen pixels, which stay anyway.
                    self.below = None;
                }
                Image { layers, pixels }
            }
        };
        let grown = image.grow(rect, layers);
        let image = self.committed.insert(image);
        grown.map(|()| &image.pixels[..])
    }

    /// The selection as it looks now, unless that is just the frozen pixels.
    pub(super) fn render(
        &mut self,
        rect: DesktopRect,
        session: &AnnotateSession,
        crop: impl FnOnce(DesktopRect) -> Result<Shot, Notice>,
    ) -> Result<Option<&[u8]>, Notice> {
        let layers = session.active_marks();
        if let Some((at, mark)) = session.adjusting() {
            if !matches!(&self.base, Some((r, _)) if *r == rect) {
                self.committed = None;
                self.below = None;
            }
            let mut preview = std::mem::take(&mut self.preview);
            let part = self.part(rect, &layers[..at], crop)?;
            copy(&part.pixels, &mut preview)?;
            for mark in std::iter::once(mark).chain(&layers[at + 1..]) {
                apply(rect, &mut preview, mark)?;
            }
            self.preview = preview;
            return Ok(Some(&self.preview));
        }
        let Some(Draft::Shape(mark)) = session.draft() else {
            return if layers.is_empty() {
                Ok(None)
            } else {
                self.committed(rect, layers, crop).map(Some)
            };
        };
        let mut preview = std::mem::take(&mut self.preview);
        copy(self.committed(rect, layers, crop)?, &mut preview)?;
        apply(rect, &mut preview, mark)?;
        self.preview = preview;
        Ok(Some(&self.preview))
    }

    pub(super) fn flatten(
        &mut self,
        rect: DesktopRect,
        session: &AnnotateSession,
        crop: impl FnOnce(DesktopRect) -> Result<Shot, Notice>,
    ) -> Result<Shot, Notice> {
        if session.active_count() == 0 {
            return crop(rect);
        }
        let pixels = self.committed(rect, session.active_marks(), crop)?;
        let mut bgra = Vec::new();
        copy(pixels, &mut bgra)?;
        Ok(Shot { rect, bgra })
    }
}
