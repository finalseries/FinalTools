//! A package into the plug-ins folder, whole or not at all: its files are written to a staging folder under
//! `plugins/.staging/`, the folder that is there (an update) is set aside, the staging folder is renamed into place,
//! and the set-aside folder goes. A failure at any step undoes what came before it: the staging folder is removed,
//! a set-aside folder is put back, and the person is told which step failed. A crash or a power cut between the two
//! renames leaves the installed version only as `<id>-<nonce>.old` under staging; [`clean_staging`] at the next start
//! puts it back under its name before it removes anything.
//!
//! Taking a plug-in out commits when its folder is renamed under staging (`<id>-<nonce>.gone`): a rename that fails
//! leaves the plug-in as it was, whole, and says so; after it, the settings go and the renamed folder is removed, and
//! what cannot be removed now (a file held open) is left for [`clean_staging`] to try again.
//!
//! Every file operation goes through [`Fs`], so the steps and their rollback are tested without a disk
//! ([`tests`]), and the app passes [`StdFs`].

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use ft_plugin_core::manifest::{self, is_device_name, is_id, Plugin};

use crate::package::Package;
use crate::zip;

/// The plug-ins folder under the data folder.
pub const FOLDER: &str = "plugins";
/// Staging and set-aside folders live here, under the plug-ins folder; nothing in it is a plug-in.
pub const STAGING: &str = ".staging";

pub fn folder(data_dir: &Path) -> PathBuf {
    data_dir.join(FOLDER)
}

pub fn plugin_dir(plugins: &Path, id: &str) -> PathBuf {
    plugins.join(id)
}

/// The file operations the installer makes.
pub trait Fs {
    fn exists(&self, p: &Path) -> bool;
    fn create_dir_all(&self, p: &Path) -> io::Result<()>;
    fn write(&self, p: &Path, data: &[u8]) -> io::Result<()>;
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()>;
    fn remove_dir_all(&self, p: &Path) -> io::Result<()>;
    fn read(&self, p: &Path) -> io::Result<Vec<u8>>;
    /// The names of the folders directly under `p`; an absent `p` has none.
    fn dir_names(&self, p: &Path) -> io::Result<Vec<String>>;
}

/// The real disk.
pub struct StdFs;

impl Fs for StdFs {
    fn exists(&self, p: &Path) -> bool {
        p.exists()
    }
    fn create_dir_all(&self, p: &Path) -> io::Result<()> {
        std::fs::create_dir_all(p)
    }
    fn write(&self, p: &Path, data: &[u8]) -> io::Result<()> {
        std::fs::write(p, data)
    }
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        std::fs::rename(from, to)
    }
    fn remove_dir_all(&self, p: &Path) -> io::Result<()> {
        std::fs::remove_dir_all(p)
    }
    fn read(&self, p: &Path) -> io::Result<Vec<u8>> {
        std::fs::read(p)
    }
    fn dir_names(&self, p: &Path) -> io::Result<Vec<String>> {
        let entries = match std::fs::read_dir(p) {
            Ok(e) => e,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let mut names: Vec<String> = entries.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).filter_map(|e| e.file_name().into_string().ok()).collect();
        names.sort();
        Ok(names)
    }
}

/// Which step failed, with the system's words; nothing of the install is left behind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The id or a file name is not one the folder may hold (a name Windows keeps for a device among them); nothing
    /// was written.
    Name(String),
    /// The plug-ins or staging folder could not be made.
    Folder(String),
    /// A file could not be written to the staging folder.
    Write(String),
    /// The folder already there could not be set aside.
    SetAside(String),
    /// The staging folder could not be renamed into place; what was there is back.
    Place(String),
    /// The staging folder could not be renamed into place and the set-aside folder could not be put back: the
    /// plug-in is gone from its folder.
    Lost(String),
    /// Taking out: the folder could not be removed.
    Remove(String),
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Failure::Name(n) => write!(f, "{n:?} is not a name a plug-in's folder may hold"),
            Failure::Folder(e) => write!(f, "the plug-ins folder could not be made ({e})"),
            Failure::Write(e) => write!(f, "a file could not be written ({e})"),
            Failure::SetAside(e) => write!(f, "the installed version could not be set aside ({e})"),
            Failure::Place(e) => write!(f, "the new files could not be put in place ({e}); the installed version is unchanged"),
            Failure::Lost(e) => write!(f, "the new files could not be put in place and the installed version could not be put back ({e})"),
            Failure::Remove(e) => write!(f, "the folder could not be removed ({e})"),
        }
    }
}

impl std::error::Error for Failure {}

/// The package written under `plugins/<id>/`, replacing what was there. `nonce` names this attempt's staging
/// folder (the app passes the time); two installs of one id never run at once. The id and every file name are
/// checked before anything is written: an id by [`is_id`], a file by [`zip::is_plain_name`], and neither may be a
/// name Windows keeps for a device ([`is_device_name`]), whatever the package was read with.
pub fn install(fs: &dyn Fs, plugins: &Path, package: &Package, nonce: &str) -> Result<PathBuf, Failure> {
    let id = &package.plugin.id;
    if !is_id(id) || is_device_name(id) {
        return Err(Failure::Name(id.clone()));
    }
    if let Some(bad) = package.files.iter().find(|f| !zip::is_plain_name(&f.name) || is_device_name(&f.name)) {
        return Err(Failure::Name(bad.name.clone()));
    }
    let staging_root = plugins.join(STAGING);
    fs.create_dir_all(&staging_root).map_err(|e| Failure::Folder(e.to_string()))?;
    let staging = staging_root.join(format!("{id}-{nonce}"));
    if fs.exists(&staging) {
        fs.remove_dir_all(&staging).map_err(|e| Failure::Folder(e.to_string()))?;
    }
    fs.create_dir_all(&staging).map_err(|e| Failure::Folder(e.to_string()))?;
    for file in &package.files {
        if let Err(e) = fs.write(&staging.join(&file.name), &file.data) {
            let _ = fs.remove_dir_all(&staging);
            return Err(Failure::Write(e.to_string()));
        }
    }
    let target = plugin_dir(plugins, id);
    let aside = staging_root.join(format!("{id}-{nonce}{OLD}"));
    let had = fs.exists(&target);
    if had {
        if let Err(e) = fs.rename(&target, &aside) {
            let _ = fs.remove_dir_all(&staging);
            return Err(Failure::SetAside(e.to_string()));
        }
    }
    if let Err(e) = fs.rename(&staging, &target) {
        let _ = fs.remove_dir_all(&staging);
        if had {
            if let Err(back) = fs.rename(&aside, &target) {
                return Err(Failure::Lost(format!("{e}; {back}")));
            }
        }
        return Err(Failure::Place(e.to_string()));
    }
    if had {
        let _ = fs.remove_dir_all(&aside);
    }
    Ok(target)
}

/// How a removal ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Removed {
    /// The folder was not there.
    Absent,
    /// The folder was renamed away and removed.
    Gone,
    /// The folder was renamed away, so the plug-in is out; its files could not all be removed yet and wait under
    /// staging for [`clean_staging`] at the next start.
    Deferred,
}

/// The plug-in taken out. The commit point is the rename of its folder to `<id>-<nonce>.gone` under staging: a
/// rename that fails is [`Failure::Remove`] and nothing was touched; after it the plug-in is out whatever follows,
/// and the renamed folder is removed if it can be.
pub fn remove(fs: &dyn Fs, plugins: &Path, id: &str, nonce: &str) -> Result<Removed, Failure> {
    let target = plugin_dir(plugins, id);
    if !fs.exists(&target) {
        return Ok(Removed::Absent);
    }
    let staging_root = plugins.join(STAGING);
    fs.create_dir_all(&staging_root).map_err(|e| Failure::Remove(e.to_string()))?;
    let gone = staging_root.join(format!("{id}-{nonce}{GONE}"));
    fs.rename(&target, &gone).map_err(|e| Failure::Remove(e.to_string()))?;
    Ok(if fs.remove_dir_all(&gone).is_ok() { Removed::Gone } else { Removed::Deferred })
}

const OLD: &str = ".old";
const GONE: &str = ".gone";

/// The id a set-aside folder `<id>-<nonce>.old` belongs to, and its nonce.
fn set_aside_of(name: &str) -> Option<(&str, &str)> {
    let (id, nonce) = name.strip_suffix(OLD)?.rsplit_once('-')?;
    (is_id(id) && !nonce.is_empty()).then_some((id, nonce))
}

/// What a start found under staging and did with it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cleaned {
    /// Ids whose installed version was found set aside with nothing under its name, and put back.
    pub restored: Vec<String>,
    /// Leftovers removed.
    pub removed: usize,
    /// Leftovers that could not be removed; tried again at the next start.
    pub left: usize,
}

/// What attempts that did not finish left under staging (a crash, a power cut, a file that was held open), cleared.
/// First, an installed version set aside (`<id>-<nonce>.old`) whose id has no folder is renamed back into place,
/// the latest of them if there are several: it is the only copy of that plug-in. Then everything else under staging
/// is removed: unfinished staging folders, set-aside folders whose id has a folder again, removed plug-ins.
pub fn clean_staging(fs: &dyn Fs, plugins: &Path) -> Cleaned {
    let staging_root = plugins.join(STAGING);
    let mut cleaned = Cleaned::default();
    let Ok(names) = fs.dir_names(&staging_root) else { return cleaned };
    let mut aside: Vec<(&str, u128, &str)> = names.iter().filter_map(|n| set_aside_of(n).map(|(id, nonce)| (id, nonce.parse::<u128>().unwrap_or(0), n.as_str()))).collect();
    // The latest first, so it is the one put back.
    aside.sort_by(|a, b| a.0.cmp(b.0).then(b.1.cmp(&a.1)));
    for (id, _, name) in aside {
        let target = plugin_dir(plugins, id);
        if !fs.exists(&target) && fs.rename(&staging_root.join(name), &target).is_ok() {
            cleaned.restored.push(id.to_string());
        }
    }
    let Ok(names) = fs.dir_names(&staging_root) else { return cleaned };
    for n in names {
        if fs.remove_dir_all(&staging_root.join(&n)).is_ok() {
            cleaned.removed += 1;
        } else {
            cleaned.left += 1;
        }
    }
    cleaned
}

/// One folder under `plugins/` named like an id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub id: String,
    /// The checked manifest, or why the folder is not a plug-in that can be loaded.
    pub plugin: Result<Plugin, String>,
}

/// Every folder under `plugins/` whose name is an id, with its manifest checked: the file read, the manifest
/// decoded, its id the folder's, its module there. Folders with other names (staging among them) are not listed.
pub fn scan(fs: &dyn Fs, plugins: &Path) -> Vec<Found> {
    let Ok(names) = fs.dir_names(plugins) else { return Vec::new() };
    names
        .into_iter()
        .filter(|n| is_id(n))
        .map(|id| {
            let dir = plugin_dir(plugins, &id);
            let plugin = (|| {
                let bytes = fs.read(&dir.join(manifest::FILE)).map_err(|e| format!("{} not read ({e})", manifest::FILE))?;
                if bytes.len() > manifest::MAX_MANIFEST {
                    return Err(manifest::Refusal::TooLong.to_string());
                }
                let text = std::str::from_utf8(&bytes).map_err(|_| format!("{} is not UTF-8", manifest::FILE))?;
                let p = manifest::decode(text).map_err(|r| r.to_string())?;
                if p.id != id {
                    return Err(format!("the manifest's id {:?} is not the folder's", p.id));
                }
                if !fs.exists(&dir.join(&p.entry)) {
                    return Err(format!("the module {:?} is missing", p.entry));
                }
                Ok(p)
            })();
            Found { id, plugin }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package;
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    /// A disk in memory: folders and files by path, with one operation told to fail.
    #[derive(Default)]
    struct Fake {
        dirs: RefCell<Vec<PathBuf>>,
        files: RefCell<BTreeMap<PathBuf, Vec<u8>>>,
        /// `(operation, path suffix)` that fails.
        fail: RefCell<Option<(&'static str, &'static str)>>,
        /// A second one.
        fail_too: RefCell<Option<(&'static str, &'static str)>>,
    }

    impl Fake {
        fn failing(op: &'static str, suffix: &'static str) -> Fake {
            Fake { fail: RefCell::new(Some((op, suffix))), ..Fake::default() }
        }

        fn fails(&self, op: &str, p: &Path) -> io::Result<()> {
            let path = p.to_string_lossy().replace('\\', "/");
            for rule in [*self.fail.borrow(), *self.fail_too.borrow()].into_iter().flatten() {
                if rule.0 == op && path.ends_with(rule.1) {
                    return Err(io::Error::other(format!("{op} refused")));
                }
            }
            Ok(())
        }

        fn paths(&self) -> Vec<String> {
            let mut all: Vec<String> = self.dirs.borrow().iter().chain(self.files.borrow().keys()).map(|p| p.to_string_lossy().replace('\\', "/")).collect();
            all.sort();
            all.dedup();
            all
        }

        fn under(&self, p: &Path) -> bool {
            self.dirs.borrow().iter().any(|d| d.starts_with(p)) || self.files.borrow().keys().any(|f| f.starts_with(p))
        }
    }

    impl Fs for Fake {
        fn exists(&self, p: &Path) -> bool {
            self.dirs.borrow().contains(&p.to_path_buf()) || self.files.borrow().contains_key(p)
        }
        fn create_dir_all(&self, p: &Path) -> io::Result<()> {
            self.fails("mkdir", p)?;
            for a in p.ancestors() {
                if a.as_os_str().is_empty() {
                    break;
                }
                if !self.dirs.borrow().contains(&a.to_path_buf()) {
                    self.dirs.borrow_mut().push(a.to_path_buf());
                }
            }
            Ok(())
        }
        fn write(&self, p: &Path, data: &[u8]) -> io::Result<()> {
            self.fails("write", p)?;
            if !self.exists(p.parent().unwrap()) {
                return Err(io::Error::new(io::ErrorKind::NotFound, "no folder"));
            }
            self.files.borrow_mut().insert(p.to_path_buf(), data.to_vec());
            Ok(())
        }
        fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
            self.fails("rename", from)?;
            if !self.exists(from) {
                return Err(io::Error::new(io::ErrorKind::NotFound, "no source"));
            }
            if self.exists(to) {
                return Err(io::Error::new(io::ErrorKind::AlreadyExists, "target exists"));
            }
            let moved_dirs: Vec<PathBuf> = self.dirs.borrow().iter().filter(|d| d.starts_with(from)).cloned().collect();
            for d in moved_dirs {
                let rel = d.strip_prefix(from).unwrap().to_path_buf();
                self.dirs.borrow_mut().retain(|x| *x != d);
                self.dirs.borrow_mut().push(if rel.as_os_str().is_empty() { to.to_path_buf() } else { to.join(rel) });
            }
            let moved: Vec<(PathBuf, Vec<u8>)> = self.files.borrow().iter().filter(|(f, _)| f.starts_with(from)).map(|(f, d)| (f.clone(), d.clone())).collect();
            for (f, d) in moved {
                self.files.borrow_mut().remove(&f);
                self.files.borrow_mut().insert(to.join(f.strip_prefix(from).unwrap()), d);
            }
            Ok(())
        }
        fn remove_dir_all(&self, p: &Path) -> io::Result<()> {
            self.fails("rmdir", p)?;
            if !self.exists(p) {
                return Err(io::Error::new(io::ErrorKind::NotFound, "no folder"));
            }
            self.dirs.borrow_mut().retain(|d| !d.starts_with(p));
            self.files.borrow_mut().retain(|f, _| !f.starts_with(p));
            Ok(())
        }
        fn read(&self, p: &Path) -> io::Result<Vec<u8>> {
            self.files.borrow().get(p).cloned().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no file"))
        }
        fn dir_names(&self, p: &Path) -> io::Result<Vec<String>> {
            let mut names: Vec<String> = self.dirs.borrow().iter().filter(|d| d.parent() == Some(p)).filter_map(|d| d.file_name().map(|n| n.to_string_lossy().into_owned())).collect();
            names.sort();
            Ok(names)
        }
    }

    fn plugins() -> PathBuf {
        PathBuf::from("D:/data/plugins")
    }

    fn pkg(version: &str) -> Package {
        let m = ft_plugin_core::manifest::Manifest { version: version.into(), ..package::tests::manifest() };
        package::read(&package::tests::package_of(&m)).unwrap()
    }

    fn installed_files(fs: &Fake) -> Vec<String> {
        fs.paths().into_iter().filter(|p| p.starts_with("D:/data/plugins/echo/")).collect()
    }

    #[test]
    fn a_first_install_writes_the_files_under_the_id_and_leaves_no_staging() {
        let fs = Fake::default();
        let target = install(&fs, &plugins(), &pkg("0.1.0"), "1").unwrap();
        assert_eq!(target, plugins().join("echo"));
        assert_eq!(installed_files(&fs), ["D:/data/plugins/echo/LICENSE", "D:/data/plugins/echo/echo.wasm", "D:/data/plugins/echo/plugin.json"]);
        assert!(!fs.under(&plugins().join(STAGING).join("echo-1")));
        assert_eq!(fs.read(&target.join("echo.wasm")).unwrap(), package::tests::WASM);
        let found = scan(&fs, &plugins());
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, "echo");
        assert_eq!(found[0].plugin.as_ref().map(|p| p.version.to_string()), Ok("0.1.0".into()));
    }

    #[test]
    fn an_update_replaces_the_folder_whole_and_removes_the_old_one() {
        let fs = Fake::default();
        install(&fs, &plugins(), &pkg("0.1.0"), "1").unwrap();
        fs.write(&plugins().join("echo").join("stale.txt"), b"old").unwrap();
        install(&fs, &plugins(), &pkg("0.2.0"), "2").unwrap();
        assert_eq!(installed_files(&fs), ["D:/data/plugins/echo/LICENSE", "D:/data/plugins/echo/echo.wasm", "D:/data/plugins/echo/plugin.json"], "the stale file went with the old folder");
        assert_eq!(scan(&fs, &plugins())[0].plugin.as_ref().map(|p| p.version.to_string()), Ok("0.2.0".into()));
        assert!(!fs.under(&plugins().join(STAGING).join("echo-2.old")));
    }

    #[test]
    fn a_name_windows_keeps_for_a_device_is_refused_before_anything_is_written() {
        for bad in ["CON", "nul.txt", "Com1.wasm", "lpt9", "AUX.json", "conin$", "a/b", "..", ""] {
            let mut p = pkg("0.1.0");
            p.files.push(zip::Entry { name: bad.to_string(), data: b"x".to_vec() });
            let fs = Fake::default();
            assert_eq!(install(&fs, &plugins(), &p, "1"), Err(Failure::Name(bad.to_string())), "{bad:?}");
            assert!(fs.paths().is_empty(), "{bad:?}: nothing written");
        }
        for bad in ["con", "prn", "com3", "lpt1"] {
            let mut p = pkg("0.1.0");
            p.plugin.id = bad.to_string();
            let fs = Fake::default();
            assert_eq!(install(&fs, &plugins(), &p, "1"), Err(Failure::Name(bad.to_string())), "{bad:?}");
            assert!(fs.paths().is_empty(), "{bad:?}: nothing written");
        }
        let mut p = pkg("0.1.0");
        p.files.push(zip::Entry { name: "console.txt".into(), data: b"x".to_vec() });
        assert!(install(&Fake::default(), &plugins(), &p, "1").is_ok(), "a name that only starts like one is fine");
    }

    #[test]
    fn a_failed_write_leaves_nothing_of_the_attempt() {
        let fs = Fake::failing("write", "echo.wasm");
        assert!(matches!(install(&fs, &plugins(), &pkg("0.1.0"), "1"), Err(Failure::Write(_))));
        assert!(!fs.under(&plugins().join("echo")));
        assert!(!fs.under(&plugins().join(STAGING).join("echo-1")));
        // With a version installed, that version is untouched.
        let fs = Fake::default();
        install(&fs, &plugins(), &pkg("0.1.0"), "1").unwrap();
        *fs.fail.borrow_mut() = Some(("write", "LICENSE"));
        assert!(matches!(install(&fs, &plugins(), &pkg("0.2.0"), "2"), Err(Failure::Write(_))));
        assert_eq!(scan(&fs, &plugins())[0].plugin.as_ref().map(|p| p.version.to_string()), Ok("0.1.0".into()));
        assert!(!fs.under(&plugins().join(STAGING).join("echo-2")));
    }

    #[test]
    fn a_folder_that_cannot_be_made_is_said_and_nothing_is_written() {
        let fs = Fake::failing("mkdir", "plugins/.staging");
        assert!(matches!(install(&fs, &plugins(), &pkg("0.1.0"), "1"), Err(Failure::Folder(_))));
        assert_eq!(fs.paths(), Vec::<String>::new());
    }

    #[test]
    fn an_installed_version_that_cannot_be_set_aside_stays_and_the_staging_goes() {
        let fs = Fake::default();
        install(&fs, &plugins(), &pkg("0.1.0"), "1").unwrap();
        *fs.fail.borrow_mut() = Some(("rename", "plugins/echo"));
        assert!(matches!(install(&fs, &plugins(), &pkg("0.2.0"), "2"), Err(Failure::SetAside(_))));
        assert_eq!(scan(&fs, &plugins())[0].plugin.as_ref().map(|p| p.version.to_string()), Ok("0.1.0".into()));
        assert!(!fs.under(&plugins().join(STAGING).join("echo-2")));
    }

    #[test]
    fn a_staging_folder_that_cannot_be_placed_puts_the_old_version_back() {
        let fs = Fake::default();
        install(&fs, &plugins(), &pkg("0.1.0"), "1").unwrap();
        *fs.fail.borrow_mut() = Some(("rename", ".staging/echo-2"));
        assert!(matches!(install(&fs, &plugins(), &pkg("0.2.0"), "2"), Err(Failure::Place(_))));
        let found = scan(&fs, &plugins());
        assert_eq!(found[0].plugin.as_ref().map(|p| p.version.to_string()), Ok("0.1.0".into()), "the old version is back under its name");
        assert!(!fs.under(&plugins().join(STAGING).join("echo-2")));
        assert!(!fs.under(&plugins().join(STAGING).join("echo-2.old")));
        // A first install that cannot be placed leaves no folder at all.
        let fs = Fake::failing("rename", ".staging/echo-1");
        assert!(matches!(install(&fs, &plugins(), &pkg("0.1.0"), "1"), Err(Failure::Place(_))));
        assert!(!fs.under(&plugins().join("echo")));
    }

    #[test]
    fn removal_takes_the_folder_and_a_missing_folder_is_already_gone() {
        let fs = Fake::default();
        install(&fs, &plugins(), &pkg("0.1.0"), "1").unwrap();
        assert_eq!(remove(&fs, &plugins(), "echo", "3"), Ok(Removed::Gone));
        assert!(!fs.under(&plugins().join("echo")));
        assert!(!fs.under(&plugins().join(STAGING).join("echo-3.gone")));
        assert_eq!(remove(&fs, &plugins(), "echo", "4"), Ok(Removed::Absent));
    }

    #[test]
    fn a_removal_whose_rename_fails_touches_nothing_and_says_so() {
        // The folder cannot be renamed away (a file of it held open): no file is removed in place.
        let fs = Fake::default();
        install(&fs, &plugins(), &pkg("0.1.0"), "1").unwrap();
        let before = fs.paths();
        *fs.fail.borrow_mut() = Some(("rename", "plugins/echo"));
        assert!(matches!(remove(&fs, &plugins(), "echo", "5"), Err(Failure::Remove(_))));
        assert_eq!(fs.paths(), before, "the plug-in is whole under its name");
        assert_eq!(scan(&fs, &plugins())[0].plugin.as_ref().map(|p| p.version.to_string()), Ok("0.1.0".into()));
        // The staging folder cannot be made: the same.
        let fs = Fake::default();
        install(&fs, &plugins(), &pkg("0.1.0"), "1").unwrap();
        fs.remove_dir_all(&plugins().join(STAGING)).unwrap();
        *fs.fail.borrow_mut() = Some(("mkdir", ".staging"));
        assert!(matches!(remove(&fs, &plugins(), "echo", "6"), Err(Failure::Remove(_))));
        assert!(fs.exists(&plugins().join("echo").join("echo.wasm")));
    }

    #[test]
    fn a_removal_whose_delete_fails_is_done_and_the_next_start_finishes_it() {
        let fs = Fake::default();
        install(&fs, &plugins(), &pkg("0.1.0"), "1").unwrap();
        *fs.fail.borrow_mut() = Some(("rmdir", ".gone"));
        assert_eq!(remove(&fs, &plugins(), "echo", "7"), Ok(Removed::Deferred));
        assert!(!fs.under(&plugins().join("echo")), "nothing is left under its name");
        assert_eq!(scan(&fs, &plugins()), []);
        assert!(fs.under(&plugins().join(STAGING).join("echo-7.gone")));
        // Still held at the next start: left again, counted, and never put back as a plug-in.
        assert_eq!(clean_staging(&fs, &plugins()), Cleaned { restored: vec![], removed: 0, left: 1 });
        assert_eq!(scan(&fs, &plugins()), []);
        // Free at the start after.
        *fs.fail.borrow_mut() = None;
        assert_eq!(clean_staging(&fs, &plugins()), Cleaned { restored: vec![], removed: 1, left: 0 });
        assert!(!fs.under(&plugins().join(STAGING).join("echo-7.gone")));
    }

    #[test]
    fn a_set_aside_version_with_nothing_under_its_name_is_put_back_at_start() {
        // A power cut between the two renames of an update: the old version only as `.old`, the new one in staging.
        let fs = Fake::default();
        install(&fs, &plugins(), &pkg("0.1.0"), "1").unwrap();
        let staging = plugins().join(STAGING);
        fs.rename(&plugins().join("echo"), &staging.join("echo-2.old")).unwrap();
        fs.create_dir_all(&staging.join("echo-2")).unwrap();
        fs.write(&staging.join("echo-2").join("plugin.json"), b"{").unwrap();
        assert_eq!(clean_staging(&fs, &plugins()), Cleaned { restored: vec!["echo".into()], removed: 1, left: 0 });
        assert_eq!(scan(&fs, &plugins())[0].plugin.as_ref().map(|p| p.version.to_string()), Ok("0.1.0".into()));
        assert_eq!(fs.dir_names(&staging).unwrap(), Vec::<String>::new());
        // Two set-aside versions: the latest goes back, the other is removed.
        let fs = Fake::default();
        install(&fs, &plugins(), &pkg("0.1.0"), "1").unwrap();
        fs.rename(&plugins().join("echo"), &staging.join("echo-10.old")).unwrap();
        install(&fs, &plugins(), &pkg("0.2.0"), "2").unwrap();
        fs.rename(&plugins().join("echo"), &staging.join("echo-9.old")).unwrap();
        assert_eq!(clean_staging(&fs, &plugins()), Cleaned { restored: vec!["echo".into()], removed: 1, left: 0 });
        assert_eq!(scan(&fs, &plugins())[0].plugin.as_ref().map(|p| p.version.to_string()), Ok("0.1.0".into()), "nonce 10 is later than 9");
        // A set-aside folder whose id has a folder again (the old one was not removed after a good update) goes.
        let fs = Fake::default();
        install(&fs, &plugins(), &pkg("0.2.0"), "1").unwrap();
        fs.create_dir_all(&staging.join("echo-4.old")).unwrap();
        assert_eq!(clean_staging(&fs, &plugins()), Cleaned { restored: vec![], removed: 1, left: 0 });
        assert_eq!(scan(&fs, &plugins())[0].plugin.as_ref().map(|p| p.version.to_string()), Ok("0.2.0".into()));
        // Names that are not a set-aside folder of an id are never renamed out of staging.
        assert_eq!(set_aside_of("echo-1.old"), Some(("echo", "1")));
        assert_eq!(set_aside_of("unit-convert-17.old"), Some(("unit-convert", "17")));
        for n in ["echo-1", "echo-1.gone", "echo.old", "Echo-1.old", "-1.old", "echo-.old"] {
            assert_eq!(set_aside_of(n), None, "{n}");
        }
    }

    #[test]
    fn an_update_that_lost_its_old_version_gets_it_back_at_the_next_start() {
        // The new files cannot be placed and the set-aside version cannot be put back: `Lost`, the old version only
        // under staging. The next start puts it back.
        let fs = Fake::default();
        install(&fs, &plugins(), &pkg("0.1.0"), "1").unwrap();
        *fs.fail.borrow_mut() = Some(("rename", ".staging/echo-2"));
        *fs.fail_too.borrow_mut() = Some(("rename", ".staging/echo-2.old"));
        assert!(matches!(install(&fs, &plugins(), &pkg("0.2.0"), "2"), Err(Failure::Lost(_))));
        assert!(!fs.under(&plugins().join("echo")));
        assert!(fs.under(&plugins().join(STAGING).join("echo-2.old")));
        *fs.fail.borrow_mut() = None;
        *fs.fail_too.borrow_mut() = None;
        assert_eq!(clean_staging(&fs, &plugins()).restored, ["echo"]);
        assert_eq!(scan(&fs, &plugins())[0].plugin.as_ref().map(|p| p.version.to_string()), Ok("0.1.0".into()));
        assert_eq!(fs.dir_names(&plugins().join(STAGING)).unwrap(), Vec::<String>::new());
    }

    #[test]
    fn the_scan_lists_id_folders_only_and_says_what_is_wrong_with_each() {
        let fs = Fake::default();
        install(&fs, &plugins(), &pkg("0.1.0"), "1").unwrap();
        fs.create_dir_all(&plugins().join(STAGING).join("echo-9")).unwrap();
        fs.create_dir_all(&plugins().join("Not-An-Id")).unwrap();
        fs.create_dir_all(&plugins().join("empty")).unwrap();
        fs.create_dir_all(&plugins().join("wrong-id")).unwrap();
        fs.write(&plugins().join("wrong-id").join(manifest::FILE), manifest::encode(&package::tests::manifest()).as_bytes()).unwrap();
        fs.create_dir_all(&plugins().join("no-module")).unwrap();
        let m = ft_plugin_core::manifest::Manifest { id: "no-module".into(), ..package::tests::manifest() };
        fs.write(&plugins().join("no-module").join(manifest::FILE), manifest::encode(&m).as_bytes()).unwrap();
        fs.create_dir_all(&plugins().join("bad-json")).unwrap();
        fs.write(&plugins().join("bad-json").join(manifest::FILE), b"{").unwrap();
        let found = scan(&fs, &plugins());
        assert_eq!(found.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(), ["bad-json", "echo", "empty", "no-module", "wrong-id"]);
        assert!(found[0].plugin.as_ref().is_err_and(|e| e.contains("JSON")));
        assert!(found[1].plugin.is_ok());
        assert!(found[2].plugin.as_ref().is_err_and(|e| e.contains("not read")));
        assert!(found[3].plugin.as_ref().is_err_and(|e| e.contains("missing")));
        assert!(found[4].plugin.as_ref().is_err_and(|e| e.contains("not the folder's")));
        assert_eq!(clean_staging(&fs, &plugins()), Cleaned { restored: vec![], removed: 1, left: 0 });
        assert!(!fs.under(&plugins().join(STAGING).join("echo-9")));
        assert_eq!(scan(&Fake::default(), &plugins()), []);
    }

    /// The real disk once, in a temporary folder of the test's own: the trait's `StdFs` does what the fake does.
    #[test]
    fn the_std_fs_installs_updates_and_removes_in_a_temporary_folder() {
        let root = std::env::temp_dir().join(format!("ft-plugin-store-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        let plugins = root.join("plugins");
        let fs = StdFs;
        let target = install(&fs, &plugins, &pkg("0.1.0"), "1").unwrap();
        assert!(target.join("echo.wasm").is_file() && target.join("plugin.json").is_file());
        assert!(!plugins.join(STAGING).join("echo-1").exists());
        std::fs::write(target.join("stale.txt"), b"x").unwrap();
        install(&fs, &plugins, &pkg("0.2.0"), "2").unwrap();
        assert!(!target.join("stale.txt").exists());
        assert_eq!(scan(&fs, &plugins)[0].plugin.as_ref().map(|p| p.version.to_string()), Ok("0.2.0".into()));
        assert_eq!(fs.dir_names(&plugins).unwrap(), [STAGING, "echo"]);
        assert_eq!(remove(&fs, &plugins, "echo", "3"), Ok(Removed::Gone));
        assert!(!target.exists());
        assert_eq!(scan(&fs, &plugins), []);
        assert_eq!(fs.dir_names(&root.join("nowhere")).unwrap(), Vec::<String>::new());
        let _ = std::fs::remove_dir_all(&root);
    }
}
