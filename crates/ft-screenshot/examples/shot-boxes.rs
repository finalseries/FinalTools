//! What the box detection finds in a PNG: `shot-boxes in.png out.png [dpi]`.
//! Draws every box into a copy of the picture and prints how long it took.
use ft_shot_core::region::{boxes, DesktopRect};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let (Some(input), Some(output)) = (args.next(), args.next()) else {
        return Err("usage: shot-boxes in.png out.png [dpi]".into());
    };
    let dpi = args.next().map_or(Ok(96), |n| n.parse())?;
    let mut picture = image::open(input)?.to_rgba8();
    let (w, h) = picture.dimensions();
    let screen = DesktopRect {
        left: 0,
        top: 0,
        right: w as i32,
        bottom: h as i32,
    };
    // The order of the colour channels makes no difference to the detection.
    let start = std::time::Instant::now();
    let found = boxes(screen, picture.as_raw(), dpi)?;
    println!("{} boxes in {:?} ({w}x{h})", found.len(), start.elapsed());
    for (i, r) in found.iter().enumerate() {
        let color = [[255, 0, 80], [0, 160, 255], [0, 200, 80], [255, 140, 0]][i % 4];
        let color = image::Rgba([color[0], color[1], color[2], 255]);
        for x in r.left..r.right {
            picture.put_pixel(x as u32, r.top as u32, color);
            picture.put_pixel(x as u32, r.bottom as u32 - 1, color);
        }
        for y in r.top..r.bottom {
            picture.put_pixel(r.left as u32, y as u32, color);
            picture.put_pixel(r.right as u32 - 1, y as u32, color);
        }
    }
    picture.save(output)?;
    Ok(())
}
