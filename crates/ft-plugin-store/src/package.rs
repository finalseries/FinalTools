//! A package: a zip ([`crate::zip`]) with `plugin.json`, the program it names and the icon it names at the root, and
//! any other plain files (a licence, a readme). It is read whole from memory after its SHA-256 matched the index,
//! then the manifest is checked as the host checks it, the program must be one Windows can start here
//! ([`is_program`]), and the manifest must say what the index entry said word for word: the store page showed the
//! entry, so the entry is what the person agreed to.

use std::fmt;

use ft_plugin_core::manifest::{self, Plugin};

use crate::index::Entry;
use crate::zip;

/// The limits a package is read with (the store format's).
pub const LIMITS: zip::Limits = zip::Limits { entries: 32, entry: 64 << 20, total: 96 << 20, ratio: 100 };

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Package {
    pub plugin: Plugin,
    /// Every file of the archive, `plugin.json` included, in archive order.
    pub files: Vec<zip::Entry>,
}

impl Package {
    pub fn file(&self, name: &str) -> Option<&[u8]> {
        self.files.iter().find(|f| f.name == name).map(|f| f.data.as_slice())
    }

    /// The bytes of all its files.
    pub fn size(&self) -> u64 {
        self.files.iter().map(|f| f.data.len() as u64).sum()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    Archive(zip::Refusal),
    /// No `plugin.json` at the root.
    NoManifest,
    /// `plugin.json` is not UTF-8 or fails the manifest check.
    Manifest(String),
    /// The program the manifest names is not in the archive.
    NoEntry(String),
    /// It is not a program for 64-bit Windows ([`is_program`]).
    NotProgram(String),
    /// The icon the manifest names is not in the archive.
    NoIcon(String),
    /// The manifest and the index entry disagree on a field.
    Mismatch(&'static str),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::Archive(r) => write!(f, "{r}"),
            Refusal::NoManifest => write!(f, "no {} in the package", manifest::FILE),
            Refusal::Manifest(why) => write!(f, "{}: {why}", manifest::FILE),
            Refusal::NoEntry(n) => write!(f, "the program {n:?} is not in the package"),
            Refusal::NotProgram(n) => write!(f, "{n:?} is not a program for 64-bit Windows"),
            Refusal::NoIcon(n) => write!(f, "the icon {n:?} is not in the package"),
            Refusal::Mismatch(field) => write!(f, "the package's {field} is not what the store listed"),
        }
    }
}

impl std::error::Error for Refusal {}

/// The archive read and the manifest checked.
pub fn read(bytes: &[u8]) -> Result<Package, Refusal> {
    of_files(zip::read(bytes, &LIMITS).map_err(Refusal::Archive)?)
}

/// An archive a person made of a plug-in's folder, or of what is in it ([`zip::read_loose`]), held to what one of the
/// store's is but for its listing; and the names of what in that folder is not taken.
pub fn read_own(bytes: &[u8]) -> Result<(Package, Vec<String>), Refusal> {
    let (files, left) = zip::read_loose(bytes, &LIMITS, manifest::FILE).map_err(Refusal::Archive)?.ok_or(Refusal::NoManifest)?;
    Ok((of_files(files)?, left))
}

/// The manifest among `files` checked, and that what it names is there. The files are within [`LIMITS`] already.
pub fn of_files(files: Vec<zip::Entry>) -> Result<Package, Refusal> {
    let text = files.iter().find(|f| f.name == manifest::FILE).ok_or(Refusal::NoManifest)?;
    let text = std::str::from_utf8(&text.data).map_err(|_| Refusal::Manifest("not UTF-8".into()))?;
    let plugin = manifest::decode(text).map_err(|r| Refusal::Manifest(r.to_string()))?;
    let program = files.iter().find(|f| f.name == plugin.entry).ok_or_else(|| Refusal::NoEntry(plugin.entry.clone()))?;
    if !is_program(&program.data) {
        return Err(Refusal::NotProgram(plugin.entry.clone()));
    }
    if let Some(icon) = &plugin.icon {
        if !files.iter().any(|f| &f.name == icon) {
            return Err(Refusal::NoIcon(icon.clone()));
        }
    }
    Ok(Package { plugin, files })
}

/// Whether these are the bytes of a program Windows starts on x64: `MZ`, then at the place offset 0x3C names `PE\0\0`, a
/// COFF header for x64 of an executable image that is not a DLL, a PE32+ optional header for the Windows desktop or
/// console (not a driver's or a firmware's) with room for the directories it counts, and one to 96 sections whose table
/// and data are all there. A mistake in packing, a file cut short among them, is
/// told at install, not at the first use; it says nothing of what the program does.
/// <https://learn.microsoft.com/en-us/windows/win32/debug/pe-format>
pub fn is_program(bytes: &[u8]) -> bool {
    const X64: u16 = 0x8664;
    const EXECUTABLE: u16 = 0x0002;
    const DLL: u16 = 0x2000;
    const PE32_PLUS: u16 = 0x20b;
    /// Up to its directories, of 8 bytes each.
    const OPTIONAL: usize = 112;
    /// `IMAGE_SUBSYSTEM_WINDOWS_GUI` and `IMAGE_SUBSYSTEM_WINDOWS_CUI`.
    const SUBSYSTEMS: [u16; 2] = [2, 3];
    const MAX_SECTIONS: usize = 96;
    const SECTION: usize = 40;
    let part = |offset: usize, len: usize| bytes.get(offset..offset.checked_add(len)?);
    let word = |offset: usize| Some(u16::from_le_bytes(part(offset, 2)?.try_into().ok()?));
    let long = |offset: usize| usize::try_from(u32::from_le_bytes(part(offset, 4)?.try_into().ok()?)).ok();
    let whole = || {
        let pe = long(0x3c)?;
        let coff = part(pe, 24)?;
        let kind = word(pe + 22)?;
        if !coff.starts_with(b"PE\0\0") || word(pe + 4)? != X64 || kind & (EXECUTABLE | DLL) != EXECUTABLE {
            return None;
        }
        let (sections, optional, size) = (usize::from(word(pe + 6)?), pe + 24, usize::from(word(pe + 20)?));
        part(optional, size)?;
        if size < OPTIONAL || word(optional)? != PE32_PLUS || !SUBSYSTEMS.contains(&word(optional + 68)?) || long(optional + OPTIONAL - 4)? > (size - OPTIONAL) / 8 {
            return None;
        }
        // `SectionAlignment`, `FileAlignment`, `SizeOfImage`: how it is laid out in memory, and how much of that it needs.
        let (section, file, image) = (long(optional + 32)?, long(optional + 36)?, long(optional + 56)?);
        if !section.is_power_of_two() || !file.is_power_of_two() || section < file || image == 0 {
            return None;
        }
        let table = part(optional + size, sections * SECTION)?;
        let there = |section: &[u8]| {
            let at = |offset: usize| Some(u32::from_le_bytes(section.get(offset..offset + 4)?.try_into().ok()?) as usize);
            let (size, from) = (at(16)?, at(20)?);
            (size == 0 || part(from, size).is_some()).then_some(())
        };
        ((1..=MAX_SECTIONS).contains(&sections) && table.as_chunks::<SECTION>().0.iter().all(|s| there(s).is_some())).then_some(())
    };
    bytes.starts_with(b"MZ") && whole().is_some()
}

/// Whether the package says what the index entry said: the id, the version, the API, the name, the author, the
/// description and the keywords, each word for word, in both languages, how the plug-in lives, and the service it is an app of.
pub fn matches(p: &Plugin, e: &Entry) -> Result<(), Refusal> {
    if p.id != e.id {
        return Err(Refusal::Mismatch("id"));
    }
    if p.version != e.version {
        return Err(Refusal::Mismatch("version"));
    }
    if p.api != e.api {
        return Err(Refusal::Mismatch("api"));
    }
    if p.name != e.name {
        return Err(Refusal::Mismatch("name"));
    }
    if p.author != e.author {
        return Err(Refusal::Mismatch("author"));
    }
    if p.description != e.description {
        return Err(Refusal::Mismatch("description"));
    }
    if p.keywords != e.keywords {
        return Err(Refusal::Mismatch("keywords"));
    }
    if p.panel != e.panel {
        return Err(Refusal::Mismatch("panel"));
    }
    if p.background != e.background {
        return Err(Refusal::Mismatch("background"));
    }
    if p.en != e.en {
        return Err(Refusal::Mismatch("English"));
    }
    if p.app != e.app {
        return Err(Refusal::Mismatch("app"));
    }
    Ok(())
}

/// A package whose archive, manifest and index entry all agree.
pub fn read_for(bytes: &[u8], entry: &Entry) -> Result<Package, Refusal> {
    let p = read(bytes)?;
    matches(&p.plugin, entry)?;
    Ok(p)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use ft_plugin_core::manifest::{App, English, Manifest};
    use ft_plugin_core::API;

    /// As much of a program as is looked at.
    pub(crate) const PROGRAM: &[u8] = &{
        let mut b = [0u8; 0x100];
        (b[0], b[1], b[0x3c]) = (b'M', b'Z', 0x40);
        (b[0x40], b[0x41]) = (b'P', b'E');
        (b[0x44], b[0x45]) = (0x64, 0x86);
        // One section, after an optional header without directories; its 16 bytes are the last of the file.
        (b[0x46], b[0x54], b[0x56]) = (1, 112, 0x22);
        (b[0x58], b[0x59], b[0x58 + 68]) = (0x0b, 0x02, 3);
        // Aligned to 4096 and 512 bytes, two pages in memory.
        (b[0x58 + 33], b[0x58 + 37], b[0x58 + 57]) = (0x10, 0x02, 0x20);
        (b[0xc8 + 16], b[0xc8 + 20]) = (0x10, 0xf0);
        b
    };

    pub(crate) fn manifest() -> Manifest {
        Manifest {
            api: API,
            id: "echo".into(),
            name: "ECHO".into(),
            version: "0.1.0".into(),
            author: "FinalTools".into(),
            description: "A test plug-in.".into(),
            keywords: vec!["echo".into()],
            amounts: Vec::new(),
            entry: "echo.exe".into(),
            permissions: Default::default(),
            panel: true,
            background: false,
            may_stay: false,
            large: false,
            lines: false,
            gauges: false,
            strip: false,
            settings: false,
            previews: false,
            answers: None,
            hosted: false,
            icon: None,
            app: None,
            account: None,
            close_first: false,
            memory: None,
            removal: None,
            en: None,
        }
    }

    /// A good package of `m`, with the program and the icon it names.
    pub(crate) fn package_of(m: &Manifest) -> Vec<u8> {
        let text = manifest::encode(m);
        let mut entries: Vec<(&str, &[u8])> = vec![(manifest::FILE, text.as_bytes()), (&m.entry, PROGRAM)];
        if let Some(icon) = &m.icon {
            entries.push((icon, b"\x89PNG"));
        }
        entries.push(("LICENSE", b"MIT OR Apache-2.0"));
        zip::write(&entries, true)
    }

    pub(crate) fn entry_of(m: &Manifest) -> Entry {
        let f = crate::index::EntryFile {
            id: m.id.clone(),
            name: m.name.clone(),
            version: m.version.clone(),
            author: m.author.clone(),
            description: m.description.clone(),
            api: m.api,
            keywords: m.keywords.clone(),
            permissions: m.permissions.clone(),
            panel: m.panel,
            background: m.background,
            icon: None,
            app: m.app.clone(),
            en: m.en.clone(),
            page: Default::default(),
            package: crate::index::PackageFile { url: format!("{}/download/t/f.zip", crate::RELEASES), size: 1, sha256: "ab".repeat(32) },
        };
        let text = crate::index::encode(&crate::index::File { v: 1, generated: 0, plugins: vec![f], ..Default::default() });
        crate::index::decode(&text, crate::RELEASES).unwrap().plugins.remove(0)
    }

    #[test]
    fn a_good_package_reads_and_matches_its_entry() {
        let m = manifest();
        let p = read_for(&package_of(&m), &entry_of(&m)).unwrap();
        assert_eq!(p.plugin.id, "echo");
        assert_eq!(p.file("echo.exe"), Some(PROGRAM));
        assert_eq!(p.file("LICENSE"), Some(&b"MIT OR Apache-2.0"[..]));
        assert_eq!(p.files.len(), 3);
        let with_icon = Manifest { icon: Some("icon.png".into()), ..manifest() };
        assert!(read(&package_of(&with_icon)).is_ok());
    }

    #[test]
    fn a_package_of_ones_own_may_lie_in_a_folder_with_other_things() {
        let text = manifest::encode(&manifest());
        let of = |entries: &[(&str, &[u8])]| read_own(&zip::write(entries, true)).map(|(p, left)| (p.files.iter().map(|f| f.name.clone()).collect::<Vec<_>>(), left));
        let taken = vec!["plugin.json".to_string(), "echo.exe".into()];
        let (json, exe) = (text.as_bytes(), PROGRAM);
        assert_eq!(of(&[("plugin.json", json), ("echo.exe", exe)]), Ok((taken.clone(), vec![])));
        // As Explorer packs a folder, and as older programs write the names.
        assert_eq!(of(&[("echo/", b""), ("echo/plugin.json", json), ("echo/echo.exe", exe)]), Ok((taken.clone(), vec![])));
        assert_eq!(of(&[("echo\\plugin.json", json), ("echo\\echo.exe", exe)]), Ok((taken.clone(), vec![])));
        // What may not be in a package stays out and is told, a folder once; what lies beside the folder is not asked about.
        let odd: &[(&str, &[u8])] = &[("echo/plugin.json", json), ("echo/echo.exe", exe), ("echo/src/a.rs", b"a"), ("echo/src/b.rs", b"b"), ("echo/说明.txt", b"c"), ("echo/.install", b"1"), ("echo/../../up.exe", b"d"), ("note.txt", b"e")];
        assert_eq!(of(odd), Ok((taken.clone(), vec!["src".into(), "说明.txt".into(), ".install".into(), "..".into()])));
        // The one at the root is the plug-in, whatever a folder beside it has.
        assert_eq!(of(&[("plugin.json", json), ("echo.exe", exe), ("old/plugin.json", b"{}")]), Ok((taken, vec!["old".into()])));
        assert_eq!(of(&[("a/plugin.json", json), ("b/plugin.json", json)]), Err(Refusal::NoManifest), "which of them?");
        assert_eq!(of(&[("a/b/plugin.json", json), ("a/b/echo.exe", exe)]), Err(Refusal::NoManifest), "too deep");
        assert_eq!(of(&[("echo/plugin.json", json)]), Err(Refusal::NoEntry("echo.exe".into())));
        assert_eq!(of(&[("echo/myplugin.json", json)]), Err(Refusal::NoManifest));
        // What is taken is held to the same limits; what is not does not count.
        let names: Vec<String> = (0..40).map(|n| format!("echo/src/{n}.rs")).collect();
        let many: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), &b"x"[..])).chain([("echo/plugin.json", json), ("echo/echo.exe", exe)]).collect();
        assert!(of(&many).is_ok());
        let names: Vec<String> = (0..40).map(|n| format!("echo/{n}.txt")).collect();
        let many: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), &b"x"[..])).chain([("echo/plugin.json", json), ("echo/echo.exe", exe)]).collect();
        assert_eq!(of(&many), Err(Refusal::Archive(zip::Refusal::TooManyEntries)));
        assert_eq!(read_own(b"not a zip").unwrap_err(), Refusal::Archive(zip::Refusal::NotZip));
    }

    #[test]
    fn a_package_without_its_parts_is_refused() {
        let m = manifest();
        let text = manifest::encode(&m);
        assert_eq!(read(&zip::write(&[("echo.exe", PROGRAM)], false)), Err(Refusal::NoManifest));
        assert_eq!(read(&zip::write(&[(manifest::FILE, text.as_bytes())], false)), Err(Refusal::NoEntry("echo.exe".into())));
        assert_eq!(read(&zip::write(&[(manifest::FILE, text.as_bytes()), ("echo.exe", b"\0asm\x01\0\0\0")], false)), Err(Refusal::NotProgram("echo.exe".into())));
        let with_icon = manifest::encode(&Manifest { icon: Some("icon.png".into()), ..manifest() });
        assert_eq!(read(&zip::write(&[(manifest::FILE, with_icon.as_bytes()), ("echo.exe", PROGRAM)], false)), Err(Refusal::NoIcon("icon.png".into())));
        assert!(matches!(read(&zip::write(&[(manifest::FILE, b"{}"), ("echo.exe", PROGRAM)], false)), Err(Refusal::Manifest(_))));
        assert!(matches!(read(&zip::write(&[(manifest::FILE, &[0xFF, 0xFE]), ("echo.exe", PROGRAM)], false)), Err(Refusal::Manifest(_))));
        assert_eq!(read(b"not a zip"), Err(Refusal::Archive(zip::Refusal::NotZip)));
        assert_eq!(read(&zip::write(&[("../plugin.json", text.as_bytes())], false)), Err(Refusal::Archive(zip::Refusal::Name("../plugin.json".into()))));
    }

    #[test]
    fn a_manifest_that_differs_from_the_listing_is_refused_by_field() {
        let e = entry_of(&manifest());
        let differing = |f: &dyn Fn(&mut Manifest), field: &'static str| {
            let mut m = manifest();
            f(&mut m);
            assert_eq!(read_for(&package_of(&m), &e), Err(Refusal::Mismatch(field)), "{field}");
        };
        differing(&|m| m.id = "echo2".into(), "id");
        differing(&|m| m.version = "0.1.1".into(), "version");
        differing(&|m| m.name = "Echo".into(), "name");
        differing(&|m| m.author = "Someone".into(), "author");
        differing(&|m| m.description = String::new(), "description");
        differing(&|m| m.keywords = vec!["echo".into(), "e".into()], "keywords");
        differing(&|m| m.panel = false, "panel");
        differing(&|m| m.background = true, "background");
        differing(&|m| m.en = Some(English { name: "Echo".into(), description: "A test.".into(), removal: None }), "English");
        differing(&|m| m.app = Some(App { service: "gmail".into(), tools: vec!["A".into()] }), "app");
    }

    #[test]
    fn a_program_is_one_for_64_bit_windows() {
        assert!(is_program(PROGRAM));
        for cut in 0..PROGRAM.len() {
            assert!(!is_program(&PROGRAM[..cut]), "{cut}");
        }
        let with = |at: usize, value: u8| {
            let mut b = PROGRAM.to_vec();
            b[at] = value;
            is_program(&b)
        };
        assert!(!with(0, b'Z'), "not MZ");
        assert!(!with(0x3c, 0x41) && !with(0x3f, 0xff), "PE\\0\\0 is somewhere else");
        assert!(!with(0x44, 0x4c), "another machine");
        assert!(!with(0x56, 0x20) && !with(0x57, 0x20), "not executable, a DLL");
        assert!(!with(0x59, 0x01), "PE32");
        assert!(with(0x58 + 68, 2) && !with(0x58 + 68, 1) && !with(0x58 + 68, 10), "a driver, an EFI application");
        assert!(!with(0x46, 0) && !with(0x46, 2) && !with(0x47, 1), "no section, or a table that goes on past the file");
        assert!(!with(0x54, 111) && !with(0x55, 1), "an optional header too short, or longer than the file");
        assert!(!with(0x58 + 108, 1), "a directory it has no room for");
        assert!(!with(0x58 + 33, 0) && !with(0x58 + 37, 0) && !with(0x58 + 57, 0), "no alignment, no size in memory");
        assert!(!with(0x58 + 33, 0x30) && !with(0x58 + 37, 0x20), "an alignment that is none, or finer in memory than in the file");
        assert!(!with(0xc8 + 16, 0x11) && !with(0xc8 + 20, 0xf1) && !with(0xc8 + 23, 0xff), "a section past the end");
        assert!(with(0xc8 + 16, 0), "one with nothing in the file");
        // This test is one.
        let me = std::env::current_exe().and_then(std::fs::read).unwrap();
        assert_eq!(is_program(&me), cfg!(all(windows, target_arch = "x86_64")));
    }

    #[test]
    fn a_package_of_the_sandboxs_is_refused_by_its_api() {
        let old = r#"{"api":1,"id":"echo","name":"E","version":"1.0.0","author":"F","keywords":["e"],"entry":"echo.wasm","permissions":{"files":["read"]}}"#;
        let refused = read(&zip::write(&[(manifest::FILE, old.as_bytes()), ("echo.wasm", b"\0asm")], false));
        assert_eq!(refused, Err(Refusal::Manifest(manifest::Refusal::Api(1).to_string())));
    }
}
