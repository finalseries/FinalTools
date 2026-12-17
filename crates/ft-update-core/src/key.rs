//! The public half of the owner's release key: ECDSA P-256, the X then the Y coordinate, each 32 bytes big-endian
//! (the body of a `BCRYPT_ECCPUBLIC_BLOB`, Microsoft Learn's BCRYPT_ECCKEY_BLOB page: "The X and Y coordinates are
//! unsigned integers encoded in big-endian format"). The private half lives in the owner's 1Password only (the owner's
//! decision 18 of 2026-12-18); `scripts/release.ps1` reads it there when it signs and checks that it derives this very
//! key before signing. With `None` no manifest can be verified: the 关于 page says so and offers the download page,
//! and the release script refuses to sign.

pub const PUBLIC_KEY: Option<[u8; 64]> = Some([
    0x3a, 0xbd, 0x6b, 0x55, 0xea, 0xb4, 0x70, 0x55, 0x59, 0x2b, 0xf5, 0x63, 0xda, 0x7f, 0x10, 0x3a,
    0xea, 0x4e, 0x0b, 0x15, 0xf7, 0x75, 0x8f, 0x62, 0xd2, 0x6a, 0x57, 0x2c, 0x86, 0xdf, 0x20, 0x16,
    0x95, 0xde, 0xb2, 0x2e, 0x47, 0xe2, 0x60, 0xd3, 0x69, 0xd1, 0x6b, 0x18, 0xac, 0xe7, 0xdd, 0x11,
    0x8f, 0x36, 0x83, 0x1e, 0xf9, 0x09, 0x67, 0x59, 0x91, 0x4c, 0x17, 0x6e, 0xa5, 0x61, 0x23, 0xbd,
]);

/// The same key as the release script compares it: lower-case hex of X‖Y.
pub const PUBLIC_KEY_HEX: &str = "3abd6b55eab47055592bf563da7f103aea4e0b15f7758f62d26a572c86df201695deb22e47e260d369d16b18ace7dd118f36831ef9096759914c176ea56123bd";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hex_and_the_bytes_are_one_key() {
        assert_eq!(crate::hex::encode(&PUBLIC_KEY.unwrap()), PUBLIC_KEY_HEX);
        assert_eq!(PUBLIC_KEY_HEX.len(), 128);
    }
}
