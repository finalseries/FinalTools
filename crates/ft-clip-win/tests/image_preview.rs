//! Image previews from the real store, with synthetic copies only (REQ-243, REQ-263).

mod support;

use std::fs;

use ft_clip_core::capture::Decision;
use ft_clip_core::content::{Alpha, Content, ImageBody};
use ft_clip_core::model::ItemId;
use ft_clip_core::session::layout::fit;
use ft_clip_core::settings::ClipSettings;
use ft_clip_core::store::blob::{BlobKind, PixelHead, PIXEL_HEAD_LEN};
use ft_clip_win::store::{scaled, FileStore, Opened};
use support::{copy, picture, TempDir, T0};

fn saved(image: ImageBody) -> (TempDir, FileStore, ItemId) {
    let dir = TempDir::new("preview");
    let Opened { mut history, mut store, .. } = FileStore::open(dir.path(), ClipSettings::default());
    let Decision::Added(id) = copy(&mut history, &mut store, &Content::Image(image), T0) else { panic!("image not stored") };
    (dir, store, id)
}

#[test]
fn previews_match_the_whole_picture_even_when_a_row_or_block_crosses_reads() {
    for (w, h) in [(1, 1), (1, 997), (333, 353), (641, 479), (32771, 3), (7, 32871), (128, 128)] {
        let (_dir, store, id) = saved(picture(45, w, h));
        let original = store.image(id).unwrap();
        for pane in [(0, 0), (2, 5), (332, 352), (498, 528), (w, h), (u32::MAX, u32::MAX)] {
            let (tw, th) = fit(w, h, pane.0, pane.1);
            let (shown, width, height) = store.image_preview(id, pane).unwrap();
            assert_eq!((width, height, shown.width(), shown.height()), (w, h, tw, th));
            assert_eq!(shown.pixels(), scaled(&original, tw, th).pixels(), "{w} × {h} in {pane:?}");
        }
    }
}

#[test]
fn hidden_colour_survives_an_exact_fit_and_does_not_tint_a_reduced_pixel() {
    let bytes = vec![255, 255, 255, 0, 12, 24, 48, 128, 5, 6, 7, 0, 8, 9, 10, 0];
    let (_dir, store, id) = saved(ImageBody::new(4, 1, bytes.clone(), Alpha::Declared).unwrap());
    assert_eq!(store.image_preview(id, (4, 1)).unwrap().0.pixels(), bytes);
    assert_eq!(store.image_preview(id, (2, 1)).unwrap().0.pixels(), &[12, 24, 48, 64, 0, 0, 0, 0]);
}

#[test]
fn no_preview_of_missing_mismatched_or_corrupt_pixels_even_at_full_size() {
    let (_dir, store, id) = saved(picture(17, 321, 123));
    let (path, w, h) = store.pixel_file(id).unwrap();
    let original = fs::read(&path).unwrap();
    let head = PixelHead::decode(BlobKind::Pixels, &original).unwrap();
    let unavailable = || {
        assert!(store.image_preview(id, (32, 24)).is_err());
        assert!(store.image_preview(id, (w, h)).is_err());
    };
    fs::remove_file(&path).unwrap();
    unavailable();
    for len in [PIXEL_HEAD_LEN - 1, original.len() - 1, original.len() + 1] {
        let mut bytes = original.clone();
        bytes.resize(len, 0);
        fs::write(&path, bytes).unwrap();
        unavailable();
    }
    for changed in [
        PixelHead { id: ItemId(id.0 + 1), ..head },
        PixelHead { width: h, height: w, ..head },
        PixelHead { width: u32::MAX, height: u32::MAX, ..head },
    ] {
        let mut bytes = original.clone();
        bytes[..PIXEL_HEAD_LEN].copy_from_slice(&changed.encode(BlobKind::Pixels));
        fs::write(&path, bytes).unwrap();
        unavailable();
    }
    for at in [0, PIXEL_HEAD_LEN, original.len() / 2, original.len() - 1] {
        let mut bytes = original.clone();
        bytes[at] ^= 1;
        fs::write(&path, bytes).unwrap();
        unavailable();
    }
    fs::write(path, &original).unwrap();
    assert_eq!(store.image_preview(id, (w, h)).unwrap().0.pixels(), &original[PIXEL_HEAD_LEN..]);
}
