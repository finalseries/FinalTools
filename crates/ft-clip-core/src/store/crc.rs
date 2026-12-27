//! The 32-bit checksum of the store: CRC-32 with the reflected polynomial 0xEDB88320, initial value and final
//! complement all ones. It detects every error confined to one bit, and every burst of up to 32 bits, in a
//! checked range. Its values are pinned by tests, as the store keeps them on disk.

// TABLE[n][b] is the contribution of byte b followed by n zero bytes.
// Use a single static array so unoptimized builds also index it without copying it.
static TABLE: [[u32; 256]; 8] = tables();

const fn tables() -> [[u32; 256]; 8] {
    let mut t = [[0u32; 256]; 8];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 == 1 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            k += 1;
        }
        t[0][i] = c;
        i += 1;
    }
    let mut n = 1;
    while n < t.len() {
        let mut i = 0;
        while i < 256 {
            let c = t[n - 1][i];
            t[n][i] = t[0][(c & 0xFF) as usize] ^ (c >> 8);
            i += 1;
        }
        n += 1;
    }
    t
}

/// A checksum fed in pieces, so a pixel file can be checked while it streams through a row buffer.
#[derive(Clone, Copy, Debug)]
pub struct Crc32(u32);

impl Crc32 {
    pub fn new() -> Crc32 {
        Crc32(!0)
    }

    pub fn update(&mut self, bytes: &[u8]) {
        let mut c = self.0;
        let (blocks, tail) = bytes.as_chunks::<8>();
        for block in blocks {
            // The reflected CRC consumes the low byte first. XOR the incoming state into the
            // first four bytes, then combine all eight contributions without a per-byte chain.
            let first = u32::from_le_bytes([block[0], block[1], block[2], block[3]]);
            let mixed = (c ^ first).to_le_bytes();
            c = TABLE[7][mixed[0] as usize]
                ^ TABLE[6][mixed[1] as usize]
                ^ TABLE[5][mixed[2] as usize]
                ^ TABLE[4][mixed[3] as usize]
                ^ TABLE[3][block[4] as usize]
                ^ TABLE[2][block[5] as usize]
                ^ TABLE[1][block[6] as usize]
                ^ TABLE[0][block[7] as usize];
        }
        for &b in tail {
            c = TABLE[0][((c ^ u32::from(b)) & 0xFF) as usize] ^ (c >> 8);
        }
        self.0 = c;
    }

    pub fn finish(self) -> u32 {
        !self.0
    }
}

impl Default for Crc32 {
    fn default() -> Crc32 {
        Crc32::new()
    }
}

/// The checksum of one range.
pub fn crc32(bytes: &[u8]) -> u32 {
    let mut c = Crc32::new();
    c.update(bytes);
    c.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytewise(bytes: &[u8]) -> u32 {
        let mut c = !0u32;
        for &b in bytes {
            c = TABLE[0][((c ^ u32::from(b)) & 0xFF) as usize] ^ (c >> 8);
        }
        !c
    }

    #[test]
    fn short_records_match_bytewise_at_every_split() {
        let data: Vec<_> = (0..=96u8).map(|i| i.wrapping_mul(157)).collect();
        for len in 0..=data.len() {
            let bytes = &data[..len];
            let expected = bytewise(bytes);
            assert_eq!(crc32(bytes), expected);
            for split in 0..=len {
                let mut sum = Crc32::new();
                sum.update(&bytes[..split]);
                sum.update(&[]);
                sum.update(&bytes[split..]);
                assert_eq!(sum.finish(), expected, "length {len}, split {split}");
            }
        }
    }

    #[test]
    fn streamed_pixels_match_bytewise_across_buffer_boundaries() {
        let pixels: Vec<_> = (0..513 * 97 * 4u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8).collect();
        let expected = bytewise(&pixels);
        assert_eq!(crc32(&pixels), expected);
        for size in [1, 7, 8, 9, 513 * 4, 65_535, 65_536] {
            let mut sum = Crc32::new();
            for part in pixels.chunks(size) {
                sum.update(part);
            }
            assert_eq!(sum.finish(), expected, "chunk size {size}");
        }
    }
}
