//! The pointer comes beside the picture of the screen and is drawn into it here.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// BGRA with straight alpha.
    Color,
    /// BGRA. Where alpha is 0 the colour replaces what is there, elsewhere the
    /// two are combined by exclusive or.
    Masked,
    /// One bit for each pixel: a mask to keep with, then below it, in as many
    /// rows again, one for exclusive or. `height` counts both.
    Mono,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shape {
    pub kind: Kind,
    pub width: usize,
    pub height: usize,
    /// Bytes from one row to the next.
    pub pitch: usize,
    pub data: Vec<u8>,
}

impl Shape {
    /// Into opaque BGRA rows without padding. `at` is the upper left corner of
    /// the shape there, and can be outside.
    pub fn draw(&self, bgra: &mut [u8], (width, height): (usize, usize), at: (i32, i32)) {
        let rows = match self.kind {
            Kind::Mono => self.height / 2,
            _ => self.height,
        };
        let inside = |from: i32, n: usize, end: usize| {
            let from = from as i64;
            (0..n).filter_map(move |i| {
                let at = usize::try_from(from + i as i64).ok()?;
                (at < end).then_some((i, at))
            })
        };
        for (row, y) in inside(at.1, rows, height) {
            for (column, x) in inside(at.0, self.width, width) {
                let i = (y * width + x) * 4;
                let Some(pixel) = bgra.get_mut(i..i + 3) else { return };
                let Some(changed) = self.over(row, rows, column, [pixel[0], pixel[1], pixel[2]]) else { return };
                pixel.copy_from_slice(&changed);
            }
        }
    }

    /// None if there are fewer bytes than the shape says.
    fn over(&self, row: usize, rows: usize, column: usize, below: [u8; 3]) -> Option<[u8; 3]> {
        if self.kind == Kind::Mono {
            let bit = |row: usize| Some(self.data.get(row * self.pitch + column / 8)? >> (7 - column % 8) & 1);
            let (keep, flip) = (bit(row)?.wrapping_neg(), bit(row + rows)?.wrapping_neg());
            return Some(below.map(|c| c & keep ^ flip));
        }
        let &[b, g, r, a] = self.data.get(row * self.pitch + column * 4..)?.first_chunk()?;
        let mix = |c: u8, under: u8| match self.kind {
            Kind::Masked if a == 0 => c,
            Kind::Masked => under ^ c,
            _ => {
                let a = u32::from(a);
                ((u32::from(c) * a + u32::from(under) * (255 - a) + 127) / 255) as u8
            }
        };
        Some([mix(b, below[0]), mix(g, below[1]), mix(r, below[2])])
    }
}
