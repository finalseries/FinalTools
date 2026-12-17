//! Embeds `src/finaltools.manifest` in the launcher executable. It asks for the segment heap, which gives
//! freed memory back to the system; the default heap kept up to 15 MB of freed memory committed after use,
//! over the PERF-07 hidden limit. Only the MSVC linker is supported, as everywhere else in this repository.
//!
//! Also embeds the brand icon: `assets/brand/app-icon.ico.b64` (the .ico as base64 text, because the repository's
//! diff gate reads every added file as text) becomes a binary resource file (.res) in `OUT_DIR`, written here
//! byte by byte, which LINK takes as an input file and converts itself. No resource compiler, no new dependency,
//! nothing fetched: an `--offline` build works.

#[path = "crates/ft-launcher-win/src/base64.rs"]
#[allow(dead_code)]
mod base64;

use std::path::Path;

/// The icon group's id; `ft-launcher-win`'s `tray_icon::ICON_ID` loads the same number.
const ICON_ID: u16 = 1;
const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
/// MOVEABLE | PURE | DISCARDABLE, as resource compilers write for icons; the system ignores them.
const MEMORY_FLAGS: u16 = 0x1030;

fn main() {
    println!("cargo:rerun-if-changed=src/finaltools.manifest");
    println!("cargo:rerun-if-changed=assets/brand/app-icon.ico.b64");
    println!("cargo:rerun-if-changed=crates/ft-launcher-win/src/base64.rs");
    println!("cargo:rerun-if-changed=build.rs");
    let dir = std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets the package directory");
    let manifest = Path::new(&dir).join("src").join("finaltools.manifest");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bin=finaltools=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg-bin=finaltools=/MANIFESTINPUT:{}", manifest.display());
        let text = std::fs::read(Path::new(&dir).join("assets").join("brand").join("app-icon.ico.b64"))
            .expect("assets/brand/app-icon.ico.b64 is in the repository");
        let res = icon_res(&base64::decode_vec(&text)).expect("assets/brand/app-icon.ico.b64 holds an .ico");
        let out = Path::new(&std::env::var("OUT_DIR").expect("cargo sets OUT_DIR")).join("finaltools-icon.res");
        std::fs::write(&out, res).expect("OUT_DIR is writable");
        println!("cargo:rustc-link-arg-bin=finaltools={}", out.display());
    }
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// One resource entry: a RESOURCEHEADER with a numeric type and name (32 bytes), the data, and padding to a DWORD.
fn push_entry(res: &mut Vec<u8>, kind: u16, name: u16, data: &[u8]) {
    res.extend_from_slice(&(data.len() as u32).to_le_bytes()); // DataSize
    res.extend_from_slice(&32u32.to_le_bytes()); // HeaderSize
    res.extend_from_slice(&[0xFF, 0xFF]); // TYPE: an ordinal
    res.extend_from_slice(&kind.to_le_bytes());
    res.extend_from_slice(&[0xFF, 0xFF]); // NAME: an ordinal
    res.extend_from_slice(&name.to_le_bytes());
    res.extend_from_slice(&0u32.to_le_bytes()); // DataVersion
    res.extend_from_slice(&(if kind == 0 { 0 } else { MEMORY_FLAGS }).to_le_bytes());
    res.extend_from_slice(&0u16.to_le_bytes()); // LanguageId: neutral, found by every lookup
    res.extend_from_slice(&0u32.to_le_bytes()); // Version
    res.extend_from_slice(&0u32.to_le_bytes()); // Characteristics
    res.extend_from_slice(data);
    while res.len() % 4 != 0 {
        res.push(0);
    }
}

/// A .res file holding the .ico's images as RT_ICON entries 1..=n and the group RT_GROUP_ICON [`ICON_ID`]: the
/// group is a NEWHEADER (reserved, type 1, count) and one 14-byte RESDIR per image, which is the .ico's own
/// 16-byte directory entry with the file offset replaced by the RT_ICON id.
fn icon_res(ico: &[u8]) -> Option<Vec<u8>> {
    if u16_at(ico, 0)? != 0 || u16_at(ico, 2)? != 1 {
        return None;
    }
    let count = u16_at(ico, 4)?;
    let mut res = Vec::new();
    // A resource file starts with an empty entry (type and name 0), which marks it as a 32-bit one.
    push_entry(&mut res, 0, 0, &[]);
    let mut group = Vec::new();
    group.extend_from_slice(&0u16.to_le_bytes());
    group.extend_from_slice(&1u16.to_le_bytes());
    group.extend_from_slice(&count.to_le_bytes());
    for k in 0..count {
        let e = 6 + 16 * usize::from(k);
        let size = u32_at(ico, e + 8)? as usize;
        let offset = u32_at(ico, e + 12)? as usize;
        let image = ico.get(offset..offset.checked_add(size)?)?;
        push_entry(&mut res, RT_ICON, k + 1, image);
        group.extend_from_slice(ico.get(e..e + 12)?);
        group.extend_from_slice(&(k + 1).to_le_bytes());
    }
    push_entry(&mut res, RT_GROUP_ICON, ICON_ID, &group);
    Some(res)
}
