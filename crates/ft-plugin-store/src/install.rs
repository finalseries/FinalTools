//! A package into the plug-ins folder, whole or not at all: its files are written to a staging folder under
//! `plugins/.staging/`, the folder that is there (an update) is set aside, the staging folder is renamed into place,
//! and the set-aside folder goes. A failure at any step undoes what came before it: the staging folder is removed,
//! a set-aside folder is put back, and the person is told which step failed. Taking a plug-in out renames its folder
//! away first, so a half-removed plug-in is never left under its own name.
//!
//! Every file operation goes through [`Fs`], so the steps and their rollback are tested without a disk
//! ([`tests`]), and the app passes [`StdFs`].

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use ft_plugin_core::manifest::{self, is_id, Plugin};

use crate::package::Package;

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
/// folder (the app passes the time); two installs of one id never run at once.
pub fn install(fs: &dyn Fs, plugins: &Path, package: &Package, nonce: &str) -> Result<PathBuf, Failure> {
    let id = &package.plugin.id;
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
    let aside = staging_root.join(format!("{id}-{nonce}.old"));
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

/// The plug-in's folder gone: renamed under staging first, then removed, so nothing half-removed keeps its name.
/// A folder that is not there counts as removed.
pub fn remove(fs: &dyn Fs, plugins: &Path, id: &str, nonce: &str) -> Result<(), Failure> {
    let target = plugin_dir(plugins, id);
    if !fs.exists(&target) {
        return Ok(());
    }
    let staging_root = plugins.join(STAGING);
    let gone = staging_root.join(format!("{id}-{nonce}.gone"));
    let moved = fs.create_dir_all(&staging_root).is_ok() && fs.rename(&target, &gone).is_ok();
    let doomed = if moved { &gone } else { &target };
    fs.remove_dir_all(doomed).map_err(|e| Failure::Remove(e.to_string()))?;
    if fs.exists(&target) {
        return Err(Failure::Remove("the folder is still there".into()));
    }
    Ok(())
}

/// Leftovers of attempts that did not finish (a crash in the middle), removed; how many went.
pub fn clean_staging(fs: &dyn Fs, plugins: &Path) -> usize {
    let staging_root = plugins.join(STAGING);
    let Ok(names) = fs.dir_names(&staging_root) else { return 0 };
    names.iter().filter(|n| fs.remove_dir_all(&staging_root.join(n)).is_ok()).count()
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
    }

    impl Fake {
        fn failing(op: &'static str, suffix: &'static str) -> Fake {
            Fake { fail: RefCell::new(Some((op, suffix))), ..Fake::default() }
        }

        fn fails(&self, op: &str, p: &Path) -> io::Result<()> {
            match &*self.fail.borrow() {
                Some((o, s)) if *o == op && p.to_string_lossy().replace('\\', "/").ends_with(s) => Err(io::Error::other(format!("{op} refused"))),
                _ => Ok(()),
            }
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
    fn removal_takes_the_folder_and_its_leftovers_and_a_missing_folder_is_already_gone() {
        let fs = Fake::default();
        install(&fs, &plugins(), &pkg("0.1.0"), "1").unwrap();
        remove(&fs, &plugins(), "echo", "3").unwrap();
        assert!(!fs.under(&plugins().join("echo")));
        assert!(!fs.under(&plugins().join(STAGING).join("echo-3.gone")));
        assert_eq!(remove(&fs, &plugins(), "echo", "4"), Ok(()));
        // The rename away refused: removed in place.
        let fs = Fake::default();
        install(&fs, &plugins(), &pkg("0.1.0"), "1").unwrap();
        *fs.fail.borrow_mut() = Some(("rename", "plugins/echo"));
        assert_eq!(remove(&fs, &plugins(), "echo", "5"), Ok(()));
        assert!(!fs.under(&plugins().join("echo")));
        // Nothing can be removed: the failure is said and the folder stays.
        let fs = Fake::default();
        install(&fs, &plugins(), &pkg("0.1.0"), "1").unwrap();
        *fs.fail.borrow_mut() = Some(("rmdir", ".gone"));
        assert!(matches!(remove(&fs, &plugins(), "echo", "6"), Err(Failure::Remove(_))));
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
        assert_eq!(clean_staging(&fs, &plugins()), 1);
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
        remove(&fs, &plugins, "echo", "3").unwrap();
        assert!(!target.exists());
        assert_eq!(scan(&fs, &plugins), []);
        assert_eq!(fs.dir_names(&root.join("nowhere")).unwrap(), Vec::<String>::new());
        let _ = std::fs::remove_dir_all(&root);
    }
}
