//! A package: a zip ([`crate::zip`]) with `plugin.json`, the module it names and the icon it names at the root, and
//! any other plain files (a licence, a readme). It is read whole from memory after its SHA-256 matched the index,
//! then the manifest is checked as the host checks it, the module's first bytes must be WebAssembly's, and the
//! manifest must say what the index entry said word for word: the store page showed the entry, so the entry is
//! what the person agreed to.

use std::fmt;

use ft_plugin_core::manifest::{self, Manifest, Permissions, Plugin};

use crate::index::Entry;
use crate::zip;

/// The limits a package is read with (the store format's).
pub const LIMITS: zip::Limits = zip::Limits { entries: 32, entry: 64 << 20, total: 96 << 20, ratio: 100 };
/// The largest module a package may carry: the host's default `Limits::wasm_bytes` (`ft-plugin-host`), so a plug-in
/// that installs also loads.
pub const MAX_WASM: usize = 32 << 20;
/// The first bytes of every WebAssembly module: `\0asm`.
pub const WASM_MAGIC: &[u8; 4] = b"\0asm";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Package {
    pub plugin: Plugin,
    /// The permissions as `plugin.json` wrote them, in its order.
    pub permissions: Permissions,
    /// Every file of the archive, `plugin.json` included, in archive order.
    pub files: Vec<zip::Entry>,
}

impl Package {
    pub fn file(&self, name: &str) -> Option<&[u8]> {
        self.files.iter().find(|f| f.name == name).map(|f| f.data.as_slice())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    Archive(zip::Refusal),
    /// No `plugin.json` at the root.
    NoManifest,
    /// `plugin.json` is not UTF-8 or fails the manifest check.
    Manifest(String),
    /// The module the manifest names is not in the archive.
    NoEntry(String),
    /// The module does not begin as WebAssembly does.
    NotWasm(String),
    /// The module is larger than [`MAX_WASM`]; the host would not load it.
    WasmTooLarge(String),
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
            Refusal::NoEntry(n) => write!(f, "the module {n:?} is not in the package"),
            Refusal::NotWasm(n) => write!(f, "{n:?} is not a WebAssembly module"),
            Refusal::WasmTooLarge(n) => write!(f, "the module {n:?} is larger than {} MiB, more than the host loads", MAX_WASM >> 20),
            Refusal::NoIcon(n) => write!(f, "the icon {n:?} is not in the package"),
            Refusal::Mismatch(field) => write!(f, "the package's {field} is not what the store listed"),
        }
    }
}

impl std::error::Error for Refusal {}

/// The archive read and the manifest checked.
pub fn read(bytes: &[u8]) -> Result<Package, Refusal> {
    let files = zip::read(bytes, &LIMITS).map_err(Refusal::Archive)?;
    let text = files.iter().find(|f| f.name == manifest::FILE).ok_or(Refusal::NoManifest)?;
    let text = std::str::from_utf8(&text.data).map_err(|_| Refusal::Manifest("not UTF-8".into()))?;
    let plugin = manifest::decode(text).map_err(|r| Refusal::Manifest(r.to_string()))?;
    // The text decoded once more as written: the permissions' order is the file's, which the check does not keep.
    let permissions = serde_json::from_str::<Manifest>(text).map_err(|_| Refusal::Manifest(manifest::Refusal::Json.to_string()))?.permissions;
    let module = files.iter().find(|f| f.name == plugin.entry).ok_or_else(|| Refusal::NoEntry(plugin.entry.clone()))?;
    if !module.data.starts_with(WASM_MAGIC) {
        return Err(Refusal::NotWasm(plugin.entry.clone()));
    }
    if module.data.len() > MAX_WASM {
        return Err(Refusal::WasmTooLarge(plugin.entry.clone()));
    }
    if let Some(icon) = &plugin.icon {
        if !files.iter().any(|f| &f.name == icon) {
            return Err(Refusal::NoIcon(icon.clone()));
        }
    }
    Ok(Package { plugin, permissions, files })
}

/// Whether the package says what the index entry said: the id, the version, the API, the name, the author, the
/// description, the keywords and the permissions as written (both lists, in their order), each word for word.
pub fn matches(p: &Plugin, permissions: &Permissions, e: &Entry) -> Result<(), Refusal> {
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
    if permissions.files != e.permissions.files {
        return Err(Refusal::Mismatch("permissions.files"));
    }
    if permissions.net != e.permissions.net {
        return Err(Refusal::Mismatch("permissions.net"));
    }
    Ok(())
}

/// A package whose archive, manifest and index entry all agree.
pub fn read_for(bytes: &[u8], entry: &Entry) -> Result<Package, Refusal> {
    let p = read(bytes)?;
    matches(&p.plugin, &p.permissions, entry)?;
    Ok(p)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use ft_plugin_core::manifest::{FileAccess, Manifest, Permissions};
    use ft_plugin_core::API;

    pub(crate) const WASM: &[u8] = b"\0asm\x01\0\0\0";

    pub(crate) fn manifest() -> Manifest {
        Manifest {
            api: API,
            id: "echo".into(),
            name: "ECHO".into(),
            version: "0.1.0".into(),
            author: "FinalTools".into(),
            description: "A test plug-in.".into(),
            keywords: vec!["echo".into()],
            entry: "echo.wasm".into(),
            permissions: Permissions { files: vec![FileAccess::Read], net: vec![] },
            icon: None,
        }
    }

    /// A good package of `m`, with the module and the icon it names.
    pub(crate) fn package_of(m: &Manifest) -> Vec<u8> {
        let text = manifest::encode(m);
        let mut entries: Vec<(&str, &[u8])> = vec![(manifest::FILE, text.as_bytes()), (&m.entry, WASM)];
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
            icon: None,
            package: crate::index::PackageFile { url: format!("{}/download/t/f.zip", crate::RELEASES), size: 1, sha256: "ab".repeat(32) },
        };
        let text = crate::index::encode(&crate::index::File { v: 1, generated: 0, plugins: vec![f] });
        crate::index::decode(&text, crate::RELEASES).unwrap().plugins.remove(0)
    }

    #[test]
    fn a_good_package_reads_and_matches_its_entry() {
        let m = manifest();
        let p = read_for(&package_of(&m), &entry_of(&m)).unwrap();
        assert_eq!(p.plugin.id, "echo");
        assert_eq!(p.file("echo.wasm"), Some(WASM));
        assert_eq!(p.file("LICENSE"), Some(&b"MIT OR Apache-2.0"[..]));
        assert_eq!(p.files.len(), 3);
        let with_icon = Manifest { icon: Some("icon.png".into()), ..manifest() };
        assert!(read(&package_of(&with_icon)).is_ok());
    }

    #[test]
    fn a_package_without_its_parts_is_refused() {
        let m = manifest();
        let text = manifest::encode(&m);
        assert_eq!(read(&zip::write(&[("echo.wasm", WASM)], false)), Err(Refusal::NoManifest));
        assert_eq!(read(&zip::write(&[(manifest::FILE, text.as_bytes())], false)), Err(Refusal::NoEntry("echo.wasm".into())));
        assert_eq!(read(&zip::write(&[(manifest::FILE, text.as_bytes()), ("echo.wasm", b"MZ\0\0")], false)), Err(Refusal::NotWasm("echo.wasm".into())));
        // A module the host would not load: refused at install, not found out at the first use.
        let mut big = WASM.to_vec();
        big.resize(MAX_WASM + 1, 0);
        assert_eq!(read(&zip::write(&[(manifest::FILE, text.as_bytes()), ("echo.wasm", &big)], false)), Err(Refusal::WasmTooLarge("echo.wasm".into())));
        big.truncate(MAX_WASM);
        assert!(read(&zip::write(&[(manifest::FILE, text.as_bytes()), ("echo.wasm", &big)], false)).is_ok(), "exactly the limit");
        let with_icon = manifest::encode(&Manifest { icon: Some("icon.png".into()), ..manifest() });
        assert_eq!(read(&zip::write(&[(manifest::FILE, with_icon.as_bytes()), ("echo.wasm", WASM)], false)), Err(Refusal::NoIcon("icon.png".into())));
        assert!(matches!(read(&zip::write(&[(manifest::FILE, b"{}"), ("echo.wasm", WASM)], false)), Err(Refusal::Manifest(_))));
        assert!(matches!(read(&zip::write(&[(manifest::FILE, &[0xFF, 0xFE]), ("echo.wasm", WASM)], false)), Err(Refusal::Manifest(_))));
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
        differing(&|m| m.permissions.files = vec![FileAccess::Read, FileAccess::Write], "permissions.files");
        differing(&|m| m.permissions.net = vec!["api.example.com".into()], "permissions.net");
        // The same permissions in another order are not word for word.
        let both = |files: Vec<FileAccess>, net: &[&str]| Manifest { permissions: Permissions { files, net: net.iter().map(|s| s.to_string()).collect() }, ..manifest() };
        let listed = both(vec![FileAccess::Read, FileAccess::Write], &["a.example.com", "b.example.com"]);
        let e = entry_of(&listed);
        assert!(read_for(&package_of(&listed), &e).is_ok());
        let reordered = both(vec![FileAccess::Write, FileAccess::Read], &["a.example.com", "b.example.com"]);
        assert_eq!(read_for(&package_of(&reordered), &e), Err(Refusal::Mismatch("permissions.files")));
        let reordered = both(vec![FileAccess::Read, FileAccess::Write], &["b.example.com", "a.example.com"]);
        assert_eq!(read_for(&package_of(&reordered), &e), Err(Refusal::Mismatch("permissions.net")));
        assert_eq!(read(&package_of(&reordered)).unwrap().permissions.net, ["b.example.com", "a.example.com"], "the file's order is kept");
    }
}
