use super::*;
use ft_shot_core::{
    pin::{PinId, PinPlacement, PinView, Viewport},
    region::DesktopRect,
};

fn view(width: u32, height: u32, scale: f64) -> PinView {
    let mut v = PinView::new(
        PinId(1),
        width,
        height,
        PinPlacement::AtDesktop {
            left: -50,
            top: -20,
        },
        true,
    )
    .unwrap();
    v.scale = scale;
    v
}
fn full(v: PinView) -> Viewport {
    v.viewport(v.outer_rect(BORDER_PX), BORDER_PX).unwrap()
}
fn pixel(s: &RenderedSurface, x: i32, y: i32) -> [u8; 4] {
    s.bgra().as_chunks::<4>().0[(y * s.width() + x) as usize]
}

#[test]
fn dimensions_and_private_shared_output() {
    for (w, h, n) in [
        (0, 1, 0),
        (1, 0, 0),
        (u32::MAX, u32::MAX, 4),
        (1, 1, 5),
        (2, 1, 4),
    ] {
        assert!(matches!(
            PinImage::from_vec(w, h, vec![0; n]),
            Err(Notice::OutOfMemory)
        ));
    }
    assert!(validate(1 << 27, 1, 1 << 29).is_err());
    assert!(PinImage::from_arc(1, 1, Arc::from([0; 3])).is_err());
    let data = Arc::from([83; 8]);
    let image = PinImage::from_arc(2, 1, Arc::clone(&data)).unwrap();
    assert_eq!(format!("{image:?}"), "PinImage(2x1)");
    assert!(Arc::ptr_eq(&data, &image.clone_bgra()));
    assert_eq!(data.as_ptr(), image.as_output_image().bgra.as_ptr());
}

#[test]
fn exact_pixels_frame_and_hit_testing() {
    let raw = [
        [90, 123, 231, 0],
        [255, 128, 35, 128],
        [1, 2, 3, 255],
        [4, 5, 6, 255],
        [7, 8, 9, 255],
        [10, 11, 12, 255],
    ];
    let image = PinImage::from_vec(3, 2, raw.as_flattened().to_vec()).unwrap();
    let s = render_viewport(&image, &full(view(3, 2, 1.))).unwrap();
    let mut expected = raw;
    expected[0] = [0, 0, 0, 1];
    expected[1] = [128, 64, 18, 128];
    for y in 0..6 {
        for x in 0..7 {
            let want = match x.min(6 - x).min(y).min(5 - y) {
                0 => [0, 0, 0, 180],
                1 => [210; 4],
                _ => expected[((y - 2) * 3 + x - 2) as usize],
            };
            assert_eq!(pixel(&s, x, y), want);
        }
    }
    assert_eq!(image.as_output_image().bgra, raw.as_flattened());
}

#[test]
fn filters_use_premultiplied_color_and_fractional_coverage() {
    let transparent = [255, 0, 0, 0];
    let red = [0, 0, 255, 255];
    let image = PinImage::from_vec(2, 1, [transparent, red].concat()).unwrap();
    let s = render_viewport(&image, &full(view(2, 1, 2.))).unwrap();
    assert_eq!(pixel(&s, 2, 2), [0, 0, 0, 1]);
    assert_eq!(pixel(&s, 3, 2), [0, 0, 64, 64]);
    assert_eq!(pixel(&s, 4, 3), [0, 0, 191, 191]);
    let image = PinImage::from_vec(
        5,
        5,
        [red, transparent, red, transparent, transparent]
            .concat()
            .repeat(5),
    )
    .unwrap();
    let s = render_viewport(&image, &full(view(5, 5, 0.4))).unwrap();
    assert_eq!(pixel(&s, 2, 2), [0, 0, 153, 153]);
    assert_eq!(pixel(&s, 3, 2), [0, 0, 51, 51]);
}

#[test]
fn huge_zoom_clips_without_moving_sample_grid_or_inventing_borders() {
    let image = PinImage::from_vec(
        1920,
        1080,
        [[0, 0, 0, 255], [255; 4]].concat().repeat(960 * 1080),
    )
    .unwrap();
    let v = view(1920, 1080, 16.);
    let clip = |left| {
        render_viewport(
            &image,
            &v.viewport(
                DesktopRect {
                    left,
                    top: -21,
                    right: 70,
                    bottom: 50,
                },
                BORDER_PX,
            )
            .unwrap(),
        )
        .unwrap()
    };
    let a = clip(-51);
    let b = clip(-36);
    assert_eq!(a.bgra().len(), 121 * 71 * 4);
    assert_eq!(pixel(&a, 0, 1), [210; 4]);
    assert_eq!(pixel(&b, 0, 0), [210; 4]);
    assert_eq!(pixel(&b, 0, 1), [104, 104, 104, 255]);
    for y in 1..71 {
        for x in 0..106 {
            assert_eq!(pixel(&a, x + 15, y), pixel(&b, x, y));
            assert_eq!(pixel(&b, x, y)[3], 255);
        }
    }
}
