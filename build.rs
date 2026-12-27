//! Embeds `src/finaltools.manifest` in the launcher executable. It asks for the segment heap, which gives
//! freed memory back to the system; the default heap kept up to 15 MB of freed memory committed after use,
//! over the PERF-07 hidden limit. Only the MSVC linker is supported, as everywhere else in this repository.
//!
//! Also embeds the brand icon: `assets/brand/app-icon.ico.b64` (the .ico as base64 text, because the repository's
//! diff gate reads every added file as text) becomes a binary resource file (.res) in `OUT_DIR`, written here
//! byte by byte, which LINK takes as an input file and converts itself. No resource compiler, no new dependency,
//! nothing fetched: an `--offline` build works.
//!
//! And the version: a `VS_VERSIONINFO` resource (`RT_VERSION`, "MAKEINTRESOURCE(16)" on the resource-types page)
//! written the same way from `CARGO_PKG_VERSION`, so Explorer's Details tab, the installer and `GetFileVersionInfo`
//! see the version `Cargo.toml` names. Layout from the VS_VERSIONINFO, StringFileInfo, StringTable, String,
//! VarFileInfo and Var pages (opened 2026-12-18): each block is `wLength`, `wValueLength`, `wType`, the `szKey`
//! string, padding to a 32-bit boundary, the value, then the children, each child padded to a 32-bit boundary;
//! the root's key is "VS_VERSION_INFO" and its value a `VS_FIXEDFILEINFO` whose `dwSignature` "Contains the value
//! 0xFEEF04BD"; a `StringTable`'s "szKey member indicates the appropriate language and code page". `tests/version_resource.rs`
//! reads the result back through Windows.

#[path = "crates/ft-launcher-win/src/base64.rs"]
#[allow(dead_code)]
mod base64;

use std::path::Path;

/// The icon group's id; `ft-launcher-win`'s `tray_icon::ICON_ID` loads the same number.
const ICON_ID: u16 = 1;
const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
/// The version resource's type and its one id (`VS_VERSION_INFO`).
const RT_VERSION: u16 = 16;
const VERSION_ID: u16 = 1;
/// MOVEABLE | PURE | DISCARDABLE, as resource compilers write for icons; the system ignores them.
const MEMORY_FLAGS: u16 = 0x1030;

/// The strings of the version resource, besides the two versions: what Explorer's Details tab shows. The copyright
/// holder is the one the repository's policy allows.
const PRODUCT_NAME: &str = "FinalTools";
const COMPANY_NAME: &str = "The FinalTools contributors";
const BIN: &str = env!("CARGO_PKG_NAME");
/// Language 0x0804 (zh-CN), code page 0x04B0 (Unicode): the `StringTable` key and the `Translation` value.
const LANGUAGE: u16 = 0x0804;
const CODE_PAGE: u16 = 0x04B0;

fn main() {
    if BIN == "ft-screenshot" {
        println!("cargo:rerun-if-changed=../../Cargo.toml");
        println!("cargo:rerun-if-changed=../../build.rs");
        println!("cargo:rerun-if-changed=src/ft-screenshot.manifest");
        println!("cargo:rerun-if-changed=../../assets/brand/app-icon.ico.b64");
        println!("cargo:rerun-if-changed=../ft-launcher-win/src/base64.rs");
        if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
            let dir =
                std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets the package directory");
            let manifest = Path::new(&dir).join("src/ft-screenshot.manifest");
            println!("cargo:rustc-link-arg-bin={BIN}=/MANIFEST:EMBED");
            println!(
                "cargo:rustc-link-arg-bin={BIN}=/MANIFESTINPUT:{}",
                manifest.display()
            );
            // Its result and pin manager windows carry the same icon as the launcher's.
            embed_icon(&Path::new(&dir).join("../../assets/brand/app-icon.ico.b64"));
            // Ship the host's product version even though this internal crate stays at 0.0.0.
            let cargo = std::fs::read_to_string("../../Cargo.toml").expect("workspace manifest");
            let version = cargo
                .lines()
                .skip_while(|line| *line != "[package]")
                .skip(1)
                .take_while(|line| !line.starts_with('['))
                .find_map(|line| line.strip_prefix("version = \"")?.strip_suffix('"'))
                .expect("FinalTools package version");
            embed_version(version);
        }
        return;
    }
    println!("cargo:rerun-if-changed=src/finaltools.manifest");
    println!("cargo:rerun-if-changed=assets/brand/app-icon.ico.b64");
    println!("cargo:rerun-if-changed=crates/ft-launcher-win/src/base64.rs");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=CARGO_PKG_VERSION");
    let dir = std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets the package directory");
    let manifest = Path::new(&dir).join("src").join("finaltools.manifest");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bin=finaltools=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg-bin=finaltools=/MANIFESTINPUT:{}",
            manifest.display()
        );
        embed_icon(
            &Path::new(&dir)
                .join("assets")
                .join("brand")
                .join("app-icon.ico.b64"),
        );
        let version = std::env::var("CARGO_PKG_VERSION").expect("cargo sets the package version");
        embed_version(&version);
    }
}

fn embed_icon(base64: &Path) {
    let text = std::fs::read(base64).expect("assets/brand/app-icon.ico.b64 is in the repository");
    let res =
        icon_res(&base64::decode_vec(&text)).expect("assets/brand/app-icon.ico.b64 holds an .ico");
    let out_dir = std::env::var("OUT_DIR").expect("cargo sets OUT_DIR");
    let out = Path::new(&out_dir).join(format!("{BIN}-icon.res"));
    std::fs::write(&out, res).expect("OUT_DIR is writable");
    println!("cargo:rustc-link-arg-bin={BIN}={}", out.display());
}

fn embed_version(version: &str) {
    let parts = version_parts(version).expect("Cargo.toml's version is MAJOR.MINOR.PATCH");
    let out_dir = std::env::var("OUT_DIR").expect("cargo sets OUT_DIR");
    let out = Path::new(&out_dir).join(format!("{BIN}-version.res"));
    std::fs::write(&out, version_res(version, parts)).expect("OUT_DIR is writable");
    println!("cargo:rustc-link-arg-bin={BIN}={}", out.display());
}

/// `MAJOR.MINOR.PATCH` as the four numbers of a binary version, the fourth 0; no pre-release or build text.
fn version_parts(version: &str) -> Option<[u16; 4]> {
    let mut parts = [0u16; 4];
    let mut n = 0;
    for p in version.split('.') {
        if n == 3 {
            return None;
        }
        parts[n] = p.parse().ok()?;
        n += 1;
    }
    (n == 3).then_some(parts)
}

/// A string as the resource holds it: UTF-16 with its terminator.
fn wide(s: &str) -> Vec<u8> {
    s.encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect()
}

fn pad4(v: &mut Vec<u8>) {
    while !v.len().is_multiple_of(4) {
        v.push(0);
    }
}

/// One block of the version tree: `wLength` (the whole block, filled in last), `wValueLength` (`value_len`, in
/// bytes for binary values and in UTF-16 units for text ones), `wType` (0 binary, 1 text), `szKey`, padding, the
/// value, then the children, each starting on a 32-bit boundary. The block's own trailing padding belongs to its
/// parent, as resource compilers lay it out.
fn block(key: &str, kind: u16, value_len: u16, value: &[u8], children: &[Vec<u8>]) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(&0u16.to_le_bytes());
    b.extend_from_slice(&value_len.to_le_bytes());
    b.extend_from_slice(&kind.to_le_bytes());
    b.extend_from_slice(&wide(key));
    pad4(&mut b);
    b.extend_from_slice(value);
    for child in children {
        pad4(&mut b);
        b.extend_from_slice(child);
    }
    let len = u16::try_from(b.len()).expect("a version resource is far below 64 KB");
    b[0..2].copy_from_slice(&len.to_le_bytes());
    b
}

/// A `String` child: the key is the field's name, the value its text, counted in UTF-16 units with the terminator.
fn string(key: &str, value: &str) -> Vec<u8> {
    let text = wide(value);
    block(key, 1, (text.len() / 2) as u16, &text, &[])
}

/// `VS_FIXEDFILEINFO`: the signature, structure version 1.0, file and product version (`MS` holds the first two
/// numbers, `LS` the last two), the flags mask with no flag set, `VOS_NT_WINDOWS32`, `VFT_APP`, no subtype, no date.
fn fixed_file_info(v: [u16; 4]) -> Vec<u8> {
    let ms = (u32::from(v[0]) << 16) | u32::from(v[1]);
    let ls = (u32::from(v[2]) << 16) | u32::from(v[3]);
    [
        0xFEEF_04BDu32,
        0x0001_0000,
        ms,
        ls,
        ms,
        ls,
        0x3F,
        0,
        0x0004_0004,
        1,
        0,
        0,
        0,
    ]
    .iter()
    .flat_map(|d| d.to_le_bytes())
    .collect()
}

/// The whole `VS_VERSIONINFO` tree as a .res file holding one `RT_VERSION` entry.
fn version_res(version: &str, parts: [u16; 4]) -> Vec<u8> {
    let table_key = format!("{LANGUAGE:04X}{CODE_PAGE:04X}");
    let strings = [
        // No FileDescription: 02 names a copy's program by that string (`crates/ft-clip-win/src/source.rs`,
        // `description`) and falls back to the file name, and "FinalTools" is its label for the launcher's own
        // writes (REQ-209); with the string absent an ordinary copy made from the launcher's window keeps the
        // file name as its source, as on main. Task Manager and Explorer show the file name where a description
        // would be.
        string("CompanyName", COMPANY_NAME),
        string("FileVersion", version),
        string("InternalName", BIN),
        string("LegalCopyright", &format!("Copyright {COMPANY_NAME}")),
        string("OriginalFilename", &format!("{BIN}.exe")),
        string("ProductName", PRODUCT_NAME),
        string("ProductVersion", version),
    ];
    let table = block(&table_key, 1, 0, &[], &strings);
    let string_file_info = block("StringFileInfo", 1, 0, &[], &[table]);
    let translation: Vec<u8> = [LANGUAGE, CODE_PAGE]
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .collect();
    let var = block("Translation", 0, 4, &translation, &[]);
    let var_file_info = block("VarFileInfo", 1, 0, &[], &[var]);
    let fixed = fixed_file_info(parts);
    let root = block(
        "VS_VERSION_INFO",
        0,
        fixed.len() as u16,
        &fixed,
        &[string_file_info, var_file_info],
    );
    let mut res = Vec::new();
    push_entry(&mut res, 0, 0, &[]);
    push_entry(&mut res, RT_VERSION, VERSION_ID, &root);
    res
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
    while !res.len().is_multiple_of(4) {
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
