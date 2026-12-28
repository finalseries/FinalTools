//! From the pixels of a screen to what an H.264 encoder takes.

/// BT.709 in the limited range, in parts of 65536.
const Y: [u32; 3] = [4064, 40254, 11966];
const U: [i32; 3] = [28784, -22189, -6596];
const V: [i32; 3] = [-2639, -26145, 28784];

/// Opaque BGRA rows without padding to NV12: the brightness of every pixel,
/// then one colour for each square of four. Both sides are even.
pub fn nv12(bgra: &[u8], width: usize, height: usize, out: &mut Vec<u8>) {
    assert!(width != 0 && width.is_multiple_of(2) && height.is_multiple_of(2));
    assert_eq!(bgra.len(), width * height * 4);
    out.resize(width * height * 3 / 2, 0);
    let (light, colors) = out.split_at_mut(width * height);
    for (y, p) in light.iter_mut().zip(bgra.as_chunks::<4>().0) {
        let sum = u32::from(p[0]) * Y[0] + u32::from(p[1]) * Y[1] + u32::from(p[2]) * Y[2];
        *y = ((sum + (16 << 16) + (1 << 15)) >> 16) as u8;
    }
    for (row, two) in colors.chunks_exact_mut(width).zip(bgra.chunks_exact(width * 8)) {
        let (upper, lower) = two.split_at(width * 4);
        let pairs = upper.as_chunks::<8>().0.iter().zip(lower.as_chunks::<8>().0);
        for (uv, (a, b)) in row.as_chunks_mut::<2>().0.iter_mut().zip(pairs) {
            let sum = |i: usize| i32::from(a[i]) + i32::from(a[i + 4]) + i32::from(b[i]) + i32::from(b[i + 4]);
            let of = |k: [i32; 3]| ((sum(0) * k[0] + sum(1) * k[1] + sum(2) * k[2] + (128 << 18) + (1 << 17)) >> 18) as u8;
            *uv = [of(U), of(V)];
        }
    }
}
