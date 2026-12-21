//! Only frozen pixels and selection-local marks can enter these buffers.
use super::*;
use crate::{annotate_win::gdi_text::GdiTextRasterizer, capture::Shot};
use ft_screenshot::annotate::{apply_mark, compose};
use ft_shot_core::annotate::{AnnotateSession, Draft};

#[derive(Default)]
pub(super) struct Canvas {
    base_crop: Option<(DesktopRect, Vec<u8>)>,
    committed_cache: Option<(u64, DesktopRect, Vec<u8>)>,
    committed_count: usize,
    preview_buf: Vec<u8>,
}

impl Canvas {
    fn committed(
        &mut self,
        rect: DesktopRect,
        session: &AnnotateSession,
        crop: impl FnOnce(DesktopRect) -> Result<Shot, Notice>,
    ) -> Result<&[u8], Notice> {
        let revision = session.revision();
        // One revision and one additional mark means an append or a redo.
        // apply_mark leaves the previous image intact on allocation failure.
        if let Some((v, cached_rect, pixels)) = &mut self.committed_cache {
            if *cached_rect == rect
                && v.checked_add(1) == Some(revision)
                && session.active_count() == self.committed_count + 1
            {
                apply_mark(
                    rect.width() as u32,
                    rect.height() as u32,
                    pixels,
                    &session.active_marks()[self.committed_count],
                    &GdiTextRasterizer,
                )?;
                *v = revision;
                self.committed_count += 1;
            }
        }
        if !matches!(&self.committed_cache, Some((v, r, _)) if (*v, *r) == (revision, rect)) {
            if !matches!(&self.base_crop, Some((r, _)) if *r == rect) {
                self.base_crop = Some((rect, crop(rect)?.bgra));
            }
            let image = compose(
                rect.width() as u32,
                rect.height() as u32,
                &self.base_crop.as_ref().unwrap().1,
                session.active_marks(),
                None,
                &GdiTextRasterizer,
            )?;
            self.committed_count = session.active_count();
            self.committed_cache = Some((revision, rect, image));
        }
        Ok(&self.committed_cache.as_ref().unwrap().2)
    }

    pub(super) fn render(
        &mut self,
        rect: DesktopRect,
        session: &AnnotateSession,
        crop: impl FnOnce(DesktopRect) -> Result<Shot, Notice>,
    ) -> Result<Option<&[u8]>, Notice> {
        let Some(Draft::Shape(mark)) = session.draft() else {
            return if session.can_undo() {
                self.committed(rect, session, crop).map(Some)
            } else {
                Ok(None)
            };
        };
        self.committed(rect, session, crop)?;
        let pixels = &self.committed_cache.as_ref().unwrap().2;
        self.preview_buf.clear();
        self.preview_buf
            .try_reserve_exact(pixels.len())
            .map_err(|_| Notice::OutOfMemory)?;
        self.preview_buf.extend_from_slice(pixels);
        apply_mark(
            rect.width() as u32,
            rect.height() as u32,
            &mut self.preview_buf,
            mark,
            &GdiTextRasterizer,
        )?;
        Ok(Some(&self.preview_buf))
    }

    pub(super) fn flatten(
        &mut self,
        rect: DesktopRect,
        session: &AnnotateSession,
        crop: impl FnOnce(DesktopRect) -> Result<Shot, Notice>,
    ) -> Result<Shot, Notice> {
        if !session.can_undo() {
            return crop(rect);
        }
        let pixels = self.committed(rect, session, crop)?;
        let mut bgra = Vec::new();
        bgra.try_reserve_exact(pixels.len())
            .map_err(|_| Notice::OutOfMemory)?;
        bgra.extend_from_slice(pixels);
        Ok(Shot { rect, bgra })
    }
}
