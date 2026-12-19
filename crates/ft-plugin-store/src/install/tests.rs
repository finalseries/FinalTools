use super::*;
use crate::package;
use crate::record::Settings;
use ft_plugin_core::version::Version;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

/// A disk in memory: folders and files by path, with up to two operations told to fail.
#[derive(Default, Clone)]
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
    fn replace(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.fails("replace", from)?;
        let data = self.files.borrow_mut().remove(from).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no file"))?;
        self.files.borrow_mut().insert(to.to_path_buf(), data);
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

fn staging() -> PathBuf {
    plugins().join(STAGING)
}

fn pkg(version: &str) -> Package {
    let m = ft_plugin_core::manifest::Manifest { version: version.into(), ..package::tests::manifest() };
    package::read(&package::tests::package_of(&m)).unwrap()
}

/// The files of the package of `version` written into `dir`.
fn put(fs: &Fake, dir: &Path, version: &str) {
    fs.create_dir_all(dir).unwrap();
    for f in pkg(version).files {
        fs.write(&dir.join(&f.name), &f.data).unwrap();
    }
}

fn installed_files(fs: &Fake) -> Vec<String> {
    fs.paths().into_iter().filter(|p| p.starts_with("D:/data/plugins/echo/")).collect()
}

fn version_of(fs: &dyn Fs) -> Option<String> {
    scan(fs, &plugins()).first().and_then(|f| f.plugin.as_ref().ok()).map(|p| p.version.to_string())
}

#[test]
fn a_first_install_writes_the_files_under_the_id_and_leaves_no_staging() {
    let fs = Fake::default();
    let placed = install(&fs, &plugins(), &pkg("0.1.0"), "1").unwrap();
    let target = placed.target;
    assert_eq!((target.clone(), placed.mark.as_str()), (plugins().join("echo"), "1"), "a first install's mark is its own number");
    assert_eq!(installed_files(&fs), ["D:/data/plugins/echo/.install", "D:/data/plugins/echo/LICENSE", "D:/data/plugins/echo/echo.wasm", "D:/data/plugins/echo/plugin.json"]);
    assert_eq!(fs.dir_names(&staging()).unwrap(), Vec::<String>::new());
    assert_eq!(fs.read(&target.join("echo.wasm")).unwrap(), package::tests::WASM);
    let found = scan(&fs, &plugins());
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].id, "echo");
    assert_eq!(version_of(&fs), Some("0.1.0".into()));
}

#[test]
fn an_update_replaces_the_folder_whole_and_removes_the_old_one() {
    let fs = Fake::default();
    install(&fs, &plugins(), &pkg("0.1.0"), "1").unwrap();
    fs.write(&plugins().join("echo").join("stale.txt"), b"old").unwrap();
    assert_eq!(install(&fs, &plugins(), &pkg("0.2.0"), "2").unwrap().mark, "1", "an update carries the mark over");
    assert_eq!(installed_files(&fs), ["D:/data/plugins/echo/.install", "D:/data/plugins/echo/LICENSE", "D:/data/plugins/echo/echo.wasm", "D:/data/plugins/echo/plugin.json"], "the stale file went with the old folder");
    assert_eq!(version_of(&fs), Some("0.2.0".into()));
    assert_eq!(fs.dir_names(&staging()).unwrap(), Vec::<String>::new(), "the backup retired and removed");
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
    assert!(!fs.under(&staging().join("echo-1.new")));
    // With a version installed, that version is untouched.
    let fs = Fake::default();
    install(&fs, &plugins(), &pkg("0.1.0"), "1").unwrap();
    *fs.fail.borrow_mut() = Some(("write", "LICENSE"));
    assert!(matches!(install(&fs, &plugins(), &pkg("0.2.0"), "2"), Err(Failure::Write(_))));
    assert_eq!(version_of(&fs), Some("0.1.0".into()));
    assert!(!fs.under(&staging().join("echo-2.new")));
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
    assert_eq!(version_of(&fs), Some("0.1.0".into()));
    assert!(!fs.under(&staging().join("echo-2.new")));
    // An earlier backup that cannot be cleared first: the same, so there is never more than one backup to choose from.
    let fs = Fake::default();
    install(&fs, &plugins(), &pkg("0.1.0"), "1").unwrap();
    fs.create_dir_all(&staging().join("echo-0.old")).unwrap();
    *fs.fail.borrow_mut() = Some(("rename", "echo-0.old"));
    assert!(matches!(install(&fs, &plugins(), &pkg("0.2.0"), "2"), Err(Failure::SetAside(_))));
    assert_eq!(version_of(&fs), Some("0.1.0".into()));
}

#[test]
fn a_staging_folder_that_cannot_be_placed_puts_the_old_version_back() {
    let fs = Fake::default();
    install(&fs, &plugins(), &pkg("0.1.0"), "1").unwrap();
    *fs.fail.borrow_mut() = Some(("rename", ".staging/echo-2.new"));
    assert!(matches!(install(&fs, &plugins(), &pkg("0.2.0"), "2"), Err(Failure::Place(_))));
    assert_eq!(version_of(&fs), Some("0.1.0".into()), "the old version is back under its name");
    assert!(!fs.under(&staging().join("echo-2.new")));
    assert!(!fs.under(&staging().join("echo-2.old")));
    // A first install that cannot be placed leaves no folder at all.
    let fs = Fake::failing("rename", ".staging/echo-1.new");
    assert!(matches!(install(&fs, &plugins(), &pkg("0.1.0"), "1"), Err(Failure::Place(_))));
    assert!(!fs.under(&plugins().join("echo")));
}

#[test]
fn removal_takes_the_folder_and_a_missing_folder_is_already_gone() {
    let fs = Fake::default();
    install(&fs, &plugins(), &pkg("0.1.0"), "1").unwrap();
    assert_eq!(remove(&fs, &plugins(), "echo", "3"), Ok(Removed::Gone));
    assert!(!fs.under(&plugins().join("echo")));
    assert!(!fs.under(&staging().join("echo-3.gone")));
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
    assert_eq!(version_of(&fs), Some("0.1.0".into()));
    // The staging folder cannot be made: the same.
    let fs = Fake::default();
    install(&fs, &plugins(), &pkg("0.1.0"), "1").unwrap();
    fs.remove_dir_all(&staging()).unwrap();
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
    assert!(fs.under(&staging().join("echo-7.gone")));
    // Still held at the next start: left again, counted, and never put back as a plug-in.
    assert_eq!(clean_staging(&fs, &plugins()), Cleaned { left: 1, ..Cleaned::default() });
    assert_eq!(scan(&fs, &plugins()), []);
    // Free at the start after.
    *fs.fail.borrow_mut() = None;
    assert_eq!(clean_staging(&fs, &plugins()), Cleaned { removed: 1, ..Cleaned::default() });
    assert!(!fs.under(&staging().join("echo-7.gone")));
}

#[test]
fn a_backup_with_nothing_under_its_name_is_put_back_at_start() {
    // A power cut between the two renames of an update: the old version only as a backup, the new one unfinished.
    let fs = Fake::default();
    install(&fs, &plugins(), &pkg("0.1.0"), "1").unwrap();
    fs.rename(&plugins().join("echo"), &staging().join("echo-2.old")).unwrap();
    fs.create_dir_all(&staging().join("echo-2.new")).unwrap();
    fs.write(&staging().join("echo-2.new").join("plugin.json"), b"{").unwrap();
    assert_eq!(clean_staging(&fs, &plugins()), Cleaned { restored: vec!["echo".into()], removed: 1, ..Cleaned::default() });
    assert_eq!(version_of(&fs), Some("0.1.0".into()));
    assert_eq!(fs.dir_names(&staging()).unwrap(), Vec::<String>::new());
    // Two backups (left by an older version of the installer; the steps now keep one at most): the latest goes back,
    // the other is retired and removed.
    let fs = Fake::default();
    put(&fs, &staging().join("echo-10.old"), "0.1.0");
    put(&fs, &staging().join("echo-9.old"), "0.2.0");
    assert_eq!(clean_staging(&fs, &plugins()), Cleaned { restored: vec!["echo".into()], removed: 1, ..Cleaned::default() });
    assert_eq!(version_of(&fs), Some("0.1.0".into()), "nonce 10 is later than 9");
    // A backup whose id has a folder again is stale: retired, then removed.
    let fs = Fake::default();
    install(&fs, &plugins(), &pkg("0.2.0"), "1").unwrap();
    fs.create_dir_all(&staging().join("echo-4.old")).unwrap();
    assert_eq!(clean_staging(&fs, &plugins()), Cleaned { removed: 1, ..Cleaned::default() });
    assert_eq!(version_of(&fs), Some("0.2.0".into()));
    // Names: only the installer's own are read back; anything else is a leftover.
    assert_eq!(staged("echo-1.old"), Some(("echo", 1, Kind::Backup)));
    assert_eq!(staged("unit-convert-17.new"), Some(("unit-convert", 17, Kind::New)));
    assert_eq!(staged("echo-3.done"), Some(("echo", 3, Kind::Done)));
    assert_eq!(staged("echo-3.gone"), Some(("echo", 3, Kind::Gone)));
    for n in ["echo-1", "echo.old", "Echo-1.old", "-1.old", "echo-.old", "echo-x1.old", "echo-1.old.old"] {
        assert_eq!(staged(n), None, "{n}");
    }
}

#[test]
fn an_update_that_lost_its_old_version_gets_it_back_at_the_next_start() {
    // The new files cannot be placed and the set-aside version cannot be put back: `Lost`, the old version only
    // under staging. The next start puts it back.
    let fs = Fake::default();
    install(&fs, &plugins(), &pkg("0.1.0"), "1").unwrap();
    *fs.fail.borrow_mut() = Some(("rename", ".staging/echo-2.new"));
    *fs.fail_too.borrow_mut() = Some(("rename", ".staging/echo-2.old"));
    assert!(matches!(install(&fs, &plugins(), &pkg("0.2.0"), "2"), Err(Failure::Lost(_))));
    assert!(!fs.under(&plugins().join("echo")));
    assert!(fs.under(&staging().join("echo-2.old")));
    *fs.fail.borrow_mut() = None;
    *fs.fail_too.borrow_mut() = None;
    assert_eq!(clean_staging(&fs, &plugins()).restored, ["echo"]);
    assert_eq!(version_of(&fs), Some("0.1.0".into()));
    assert_eq!(fs.dir_names(&staging()).unwrap(), Vec::<String>::new());
}

/// Review round 2, the first sequence: an update cut between its renames, then a start whose put-back fails. The
/// backup is the only copy: it stays, and the start after puts it back.
#[test]
fn a_start_whose_put_back_fails_keeps_the_only_copy_for_the_next_start() {
    let fs = Fake::default();
    install(&fs, &plugins(), &pkg("0.1.0"), "1").unwrap();
    fs.rename(&plugins().join("echo"), &staging().join("echo-2.old")).unwrap();
    fs.create_dir_all(&staging().join("echo-2.new")).unwrap();
    *fs.fail.borrow_mut() = Some(("rename", "echo-2.old"));
    let mut record = Record::default();
    record.plugins.insert("echo".into(), Settings { keywords: Some(vec!["mine".into()]), install: Some("1".into()) });
    set_disabled(&fs, &plugins(), "echo", true).unwrap();
    let started = start(&fs, &plugins(), &mut record);
    assert_eq!(started.cleaned, Cleaned { pending: vec!["echo".into()], removed: 1, left: 1, ..Cleaned::default() });
    assert!(fs.exists(&staging().join("echo-2.old").join("echo.wasm")), "the only copy is kept");
    assert!(started.forgotten.is_empty() && record.plugins.contains_key("echo"), "its settings wait with it");
    assert_eq!(read_disabled(&fs, &plugins()).unwrap(), ["echo"], "and it stays turned off");
    *fs.fail.borrow_mut() = None;
    let started = start(&fs, &plugins(), &mut record);
    assert_eq!(started.cleaned.restored, ["echo"]);
    assert_eq!(version_of(&fs), Some("0.1.0".into()));
    assert!(record.plugins.contains_key("echo"));
    assert_eq!(read_disabled(&fs, &plugins()).unwrap(), ["echo"]);
}

/// Review round 2, the second sequence: an update whose backup could not be cleared after it committed, then the new
/// version removed in the same run. The removal clears the stale backup before it commits, so nothing comes back.
#[test]
fn a_removal_after_an_update_whose_backup_stayed_does_not_come_back() {
    let fs = Fake::default();
    install(&fs, &plugins(), &pkg("0.1.0"), "1").unwrap();
    *fs.fail.borrow_mut() = Some(("rename", "echo-2.old"));
    assert!(install(&fs, &plugins(), &pkg("0.2.0"), "2").is_ok(), "the update committed");
    assert!(fs.exists(&staging().join("echo-2.old")), "its backup stayed");
    *fs.fail.borrow_mut() = None;
    assert_eq!(remove(&fs, &plugins(), "echo", "3"), Ok(Removed::Gone));
    clean_staging(&fs, &plugins());
    assert_eq!(scan(&fs, &plugins()), [], "the removal holds after a start");
    // With the backup still held at the removal: the removal is refused, and the new version stays.
    let fs = Fake::default();
    install(&fs, &plugins(), &pkg("0.1.0"), "1").unwrap();
    *fs.fail.borrow_mut() = Some(("rename", "echo-2.old"));
    install(&fs, &plugins(), &pkg("0.2.0"), "2").unwrap();
    assert!(matches!(remove(&fs, &plugins(), "echo", "3"), Err(Failure::Remove(_))));
    clean_staging(&fs, &plugins());
    assert_eq!(version_of(&fs), Some("0.2.0".into()), "the committed update holds");
}

#[test]
fn a_start_forgets_the_settings_of_a_plug_in_that_is_gone_and_only_then() {
    let fs = Fake::default();
    install(&fs, &plugins(), &pkg("0.1.0"), "1").unwrap();
    let mut record = Record::default();
    record.plugins.insert("echo".into(), mine());
    record.plugins.insert("unit".into(), mine());
    set_disabled(&fs, &plugins(), "unit", true).unwrap();
    set_disabled(&fs, &plugins(), "echo", true).unwrap();
    let started = start(&fs, &plugins(), &mut record);
    assert_eq!((started.forgotten.as_slice(), started.enabled_again.as_slice()), (&["unit".to_string()][..], &["unit".to_string()][..]));
    assert!(record.plugins.contains_key("echo") && !record.plugins.contains_key("unit"));
    assert_eq!(read_disabled(&fs, &plugins()).unwrap(), ["echo"], "the list loses the plug-in that is gone");
    // A plug-ins folder that cannot be listed forgets nothing.
    struct Unlisted(Fake);
    impl Fs for Unlisted {
        fn exists(&self, p: &Path) -> bool {
            self.0.exists(p)
        }
        fn create_dir_all(&self, p: &Path) -> io::Result<()> {
            self.0.create_dir_all(p)
        }
        fn write(&self, p: &Path, data: &[u8]) -> io::Result<()> {
            self.0.write(p, data)
        }
        fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
            self.0.rename(from, to)
        }
        fn replace(&self, from: &Path, to: &Path) -> io::Result<()> {
            self.0.replace(from, to)
        }
        fn remove_dir_all(&self, p: &Path) -> io::Result<()> {
            self.0.remove_dir_all(p)
        }
        fn read(&self, p: &Path) -> io::Result<Vec<u8>> {
            self.0.read(p)
        }
        fn dir_names(&self, p: &Path) -> io::Result<Vec<String>> {
            if p == plugins() {
                return Err(io::Error::other("not listed"));
            }
            self.0.dir_names(p)
        }
    }
    let mut record = Record::default();
    record.plugins.insert("unit".into(), mine());
    assert!(start(&Unlisted(Fake::default()), &plugins(), &mut record).forgotten.is_empty());
    assert!(record.plugins.contains_key("unit"));
    // The recorded steps: an install keeps the settings an update had, a removal forgets them.
    let fs = Fake::default();
    let mut record = Record::default();
    install_recorded(&fs, &plugins(), &mut record, &pkg("0.1.0"), "1").unwrap();
    assert_eq!(record.settings("echo"), Settings { install: Some("1".into()), ..Settings::default() });
    record.set_keywords("echo", Some(vec!["mine".into()])).unwrap();
    install_recorded(&fs, &plugins(), &mut record, &pkg("0.2.0"), "2").unwrap();
    assert!(record.settings("echo").keywords.is_some(), "an update keeps the settings");
    remove_recorded(&fs, &plugins(), &mut record, "echo", "3").unwrap();
    assert!(!record.plugins.contains_key("echo"));
    // Settings that name another installation are not the new one's: a removal whose write never happened, then the
    // plug-in installed again.
    let mut record = Record::default();
    record.plugins.insert("echo".into(), Settings { keywords: Some(vec!["old".into()]), install: Some("1".into()) });
    let fs = Fake::default();
    install_recorded(&fs, &plugins(), &mut record, &pkg("0.1.0"), "4").unwrap();
    assert_eq!(record.settings("echo"), Settings { install: Some("4".into()), ..Settings::default() });
    // A start sees it too, before any install: the folder's mark is not the settings' own.
    record.plugins.insert("echo".into(), Settings { keywords: None, install: Some("1".into()) });
    assert_eq!(start(&fs, &plugins(), &mut record).forgotten, ["echo"]);
    // Settings written before the mark existed are taken over by the next install.
    record.plugins.insert("echo".into(), Settings { keywords: None, install: None });
    assert!(start(&fs, &plugins(), &mut record).forgotten.is_empty());
    install_recorded(&fs, &plugins(), &mut record, &pkg("0.2.0"), "5").unwrap();
    assert_eq!(record.settings("echo"), Settings { keywords: None, install: Some("4".into()) });
}

/// Settings of the person's own: keywords chosen.
fn mine() -> Settings {
    Settings { keywords: Some(vec!["mine".into()]), install: None }
}

/// The list the plug-in panel reads: one id a line, read as a hand would write it, written whole.
#[test]
fn the_list_of_plug_ins_turned_off_is_one_id_a_line_written_whole() {
    let fs = Fake::default();
    let list = plugins().join(DISABLED);
    assert!(read_disabled(&fs, &plugins()).unwrap().is_empty(), "no file: nothing is off");
    set_disabled(&fs, &plugins(), "echo", true).unwrap();
    set_disabled(&fs, &plugins(), "unit", true).unwrap();
    set_disabled(&fs, &plugins(), "echo", true).unwrap();
    assert_eq!(fs.read(&list).unwrap(), b"echo\nunit\n");
    set_disabled(&fs, &plugins(), "echo", false).unwrap();
    assert_eq!(fs.read(&list).unwrap(), b"unit\n");
    assert!(!fs.exists(&plugins().join("disabled.txt.tmp")), "the temporary file became the list");
    // CRLF, blank lines, spaces, a repeat, a line that is not an id.
    fs.write(&list, b"\r\n echo \r\nunit\r\nNot An Id\r\nunit\r\n").unwrap();
    assert_eq!(read_disabled(&fs, &plugins()).unwrap(), ["echo", "unit"]);
    // A write or a rename over the list that is refused leaves it as it was.
    for (op, at) in [("write", "disabled.txt.tmp"), ("replace", "disabled.txt.tmp")] {
        let fs = Fake::failing(op, at);
        fs.create_dir_all(&plugins()).unwrap();
        fs.write(&list, b"echo\n").unwrap();
        assert!(set_disabled(&fs, &plugins(), "unit", true).is_err(), "{op}");
        assert_eq!(fs.read(&list).unwrap(), b"echo\n", "{op}");
    }
}

/// An update keeps a plug-in turned off; a removal takes it off the list; a removal whose write of the list failed
/// leaves the id, which the next new installation takes off before it places anything (and places nothing if it
/// cannot); a start takes off an id whose folder is gone.
#[test]
fn removing_takes_the_id_off_the_list_and_a_new_installation_starts_turned_on() {
    let fs = Fake::default();
    let off = |fs: &Fake| read_disabled(fs, &plugins()).unwrap();
    let mut record = Record::default();
    install_recorded(&fs, &plugins(), &mut record, &pkg("0.1.0"), "1").unwrap();
    set_disabled(&fs, &plugins(), "echo", true).unwrap();
    set_disabled(&fs, &plugins(), "unit", true).unwrap();
    install_recorded(&fs, &plugins(), &mut record, &pkg("0.2.0"), "2").unwrap();
    assert_eq!(off(&fs), ["echo", "unit"], "an update keeps it off");
    remove_recorded(&fs, &plugins(), &mut record, "echo", "3").unwrap();
    assert_eq!(off(&fs), ["unit"], "a removal takes it off");
    install_recorded(&fs, &plugins(), &mut record, &pkg("0.1.0"), "4").unwrap();
    set_disabled(&fs, &plugins(), "echo", true).unwrap();
    *fs.fail.borrow_mut() = Some(("replace", "disabled.txt.tmp"));
    assert_eq!(remove_recorded(&fs, &plugins(), &mut record, "echo", "5"), Ok(Removed::Gone), "the removal stands");
    assert_eq!(off(&fs), ["unit", "echo"], "the list could not be written");
    assert!(matches!(install_recorded(&fs, &plugins(), &mut record, &pkg("0.1.0"), "6"), Err(Failure::List(_))));
    assert!(!fs.exists(&plugins().join("echo")), "nothing placed while the leftover id stays");
    *fs.fail.borrow_mut() = None;
    install_recorded(&fs, &plugins(), &mut record, &pkg("0.1.0"), "7").unwrap();
    assert_eq!(off(&fs), ["unit"], "a new installation starts turned on");
    // The id of a plug-in installed while off, by an update after a `Lost` (the backup is the plug-in): kept.
    set_disabled(&fs, &plugins(), "echo", true).unwrap();
    fs.rename(&plugins().join("echo"), &staging().join("echo-8.old")).unwrap();
    install_recorded(&fs, &plugins(), &mut record, &pkg("0.2.0"), "9").unwrap();
    assert_eq!(off(&fs), ["unit", "echo"], "the plug-in waiting as a backup is the one updated");
    assert_eq!(record.settings("echo").install.as_deref(), Some("7"), "the same installation");
    // A start: `unit` has no folder.
    let started = start(&fs, &plugins(), &mut record);
    assert_eq!(started.enabled_again, ["unit"]);
    assert_eq!(off(&fs), ["echo"]);
}

#[test]
fn the_scan_lists_id_folders_only_and_says_what_is_wrong_with_each() {
    let fs = Fake::default();
    install(&fs, &plugins(), &pkg("0.1.0"), "1").unwrap();
    fs.create_dir_all(&staging().join("echo-9")).unwrap();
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
    assert_eq!(clean_staging(&fs, &plugins()), Cleaned { removed: 1, ..Cleaned::default() });
    assert!(!fs.under(&staging().join("echo-9")));
    assert_eq!(scan(&Fake::default(), &plugins()), []);
}

/// The real disk once, in a temporary folder of the test's own: the trait's `StdFs` does what the fake does.
#[test]
fn the_std_fs_installs_updates_and_removes_in_a_temporary_folder() {
    let root = std::env::temp_dir().join(format!("ft-plugin-store-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    let plugins = root.join("plugins");
    let fs = StdFs;
    let target = install(&fs, &plugins, &pkg("0.1.0"), "1").unwrap().target;
    assert!(target.join("echo.wasm").is_file() && target.join("plugin.json").is_file());
    assert!(!plugins.join(STAGING).join("echo-1.new").exists());
    std::fs::write(target.join("stale.txt"), b"x").unwrap();
    install(&fs, &plugins, &pkg("0.2.0"), "2").unwrap();
    assert!(!target.join("stale.txt").exists());
    assert_eq!(scan(&fs, &plugins)[0].plugin.as_ref().map(|p| p.version.to_string()), Ok("0.2.0".into()));
    assert_eq!(fs.dir_names(&plugins).unwrap(), [STAGING, "echo"]);
    assert_eq!(fs.dir_names(&plugins.join(STAGING)).unwrap(), Vec::<String>::new());
    assert_eq!(remove(&fs, &plugins, "echo", "3"), Ok(Removed::Gone));
    assert!(!target.exists());
    assert_eq!(scan(&fs, &plugins), []);
    assert_eq!(fs.dir_names(&root.join("nowhere")).unwrap(), Vec::<String>::new());
    let _ = std::fs::remove_dir_all(&root);
}

// ------------------------------------------------------------------------------------------------ every fault

/// What happens at one numbered file operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fault {
    /// The operation is refused; the program goes on.
    Fail,
    /// The process ends there: this operation and every one after it never happen.
    Crash,
}

/// The memory disk with faults at numbered operations, and an oracle that follows the commits as they happen on it
/// and checks the invariants of the module after every operation.
#[derive(Clone)]
struct Faulty {
    disk: Fake,
    /// The packages of versions 0.1.0, 0.2.0, 0.3.0.
    packages: Rc<Vec<Package>>,
    plan: Vec<(usize, Fault)>,
    step: Cell<usize>,
    fired: Cell<usize>,
    crashed: Cell<bool>,
    /// The version a start must find, or none after a committed removal.
    committed: Cell<Option<Version>>,
    /// A removal committed at some point.
    removed_ever: Cell<bool>,
    violations: RefCell<Vec<String>>,
}

enum Gate {
    Go,
    /// This operation is the fault.
    Hit(io::Error),
    /// The process ended earlier.
    Dead(io::Error),
}

impl Faulty {
    fn new(packages: Rc<Vec<Package>>) -> Faulty {
        Faulty {
            disk: Fake::default(),
            packages,
            plan: Vec::new(),
            step: Cell::new(0),
            fired: Cell::new(0),
            crashed: Cell::new(false),
            committed: Cell::new(None),
            removed_ever: Cell::new(false),
            violations: RefCell::new(Vec::new()),
        }
    }

    /// A new phase (a run of the program) with its faults.
    fn phase(&mut self, plan: Vec<(usize, Fault)>) {
        self.plan = plan;
        self.step.set(0);
        self.fired.set(0);
        self.crashed.set(false);
    }

    fn all_fired(&self) -> bool {
        self.fired.get() == self.plan.len()
    }

    fn gate(&self) -> Gate {
        if self.crashed.get() {
            return Gate::Dead(io::Error::other("the process has ended"));
        }
        let n = self.step.get();
        self.step.set(n + 1);
        match self.plan.iter().find(|(k, _)| *k == n).map(|(_, f)| *f) {
            None => Gate::Go,
            Some(f) => {
                self.fired.set(self.fired.get() + 1);
                if f == Fault::Crash {
                    self.crashed.set(true);
                }
                Gate::Hit(io::Error::other(format!("{f:?} at operation {n}")))
            }
        }
    }

    /// `plugins.json` written whole (the app's write replaces the file at once): one operation that a fault stops.
    fn save(&self) -> bool {
        matches!(self.gate(), Gate::Go)
    }

    fn violation(&self, what: String) {
        self.violations.borrow_mut().push(format!("{what}; disk {:?}", self.disk.paths()));
    }

    /// The version whose package `dir` holds exactly, every file and nothing else.
    fn version_in(&self, dir: &Path) -> Option<Version> {
        if self.disk.dirs.borrow().iter().any(|d| d.parent() == Some(dir)) {
            return None;
        }
        let files = self.disk.files.borrow();
        let here: BTreeMap<String, &Vec<u8>> = files.iter().filter(|(f, _)| f.parent() == Some(dir)).map(|(f, d)| (f.file_name().unwrap().to_string_lossy().into_owned(), d)).filter(|(n, _)| n != MARK).collect();
        let p = self.packages.iter().find(|p| p.file(manifest::FILE).is_some_and(|m| here.get(manifest::FILE).is_some_and(|h| h.as_slice() == m)))?;
        (here.len() == p.files.len() && p.files.iter().all(|f| here.get(&f.name).is_some_and(|d| d.as_slice() == f.data.as_slice()))).then_some(p.plugin.version)
    }

    fn backups(&self) -> Vec<String> {
        staged_of(&self.disk, &staging(), "echo", Kind::Backup).unwrap()
    }

    /// After every operation: the committed version is whole where a start looks for it, or, after a committed
    /// removal, nothing of the plug-in is left that a start could put back.
    fn check(&self) {
        let target = plugins().join("echo");
        let backups = self.backups();
        match self.committed.get() {
            Some(v) => {
                let whole = if self.disk.exists(&target) { self.version_in(&target) == Some(v) } else { backups.first().is_some_and(|b| self.version_in(&staging().join(b)) == Some(v)) };
                if !whole {
                    self.violation(format!("(a) the committed {v} is not whole where a start looks for it"));
                }
            }
            None => {
                if self.disk.exists(&target) || !backups.is_empty() {
                    self.violation("(b) something of a removed or never installed plug-in is left to come back".into());
                }
            }
        }
    }

    /// A rename that happened, as a commit or a put-back.
    fn follow(&self, from: &Path, to: &Path) {
        let target = plugins().join("echo");
        let kind = |p: &Path| p.file_name().and_then(|n| n.to_str()).and_then(staged).map(|s| s.2);
        if to == target {
            let v = self.version_in(&target);
            match kind(from) {
                Some(Kind::New) if v.is_some() => self.committed.set(v),
                Some(Kind::Backup) if v == self.committed.get() => {}
                Some(Kind::Backup) => self.violation(format!("(c) {v:?} put back while {:?} is the committed version", self.committed.get())),
                _ => self.violation(format!("{from:?} renamed into place")),
            }
        } else if kind(to) == Some(Kind::Gone) {
            if self.committed.get().is_some() {
                self.removed_ever.set(true);
            }
            self.committed.set(None);
        }
    }

    /// After the last start, with no fault in it: everything settled.
    fn settled(&self, persisted: &Record, settings_before: &Settings, off_before: bool, case: &str) {
        let target = plugins().join("echo");
        match self.committed.get() {
            Some(v) if self.version_in(&target) != Some(v) => self.violation(format!("{case}: (a)/(c) {v} is not what is installed")),
            None if self.disk.exists(&target) => self.violation(format!("{case}: (b) a removed plug-in came back")),
            _ => {}
        }
        if !self.disk.dir_names(&staging()).unwrap().is_empty() {
            self.violation(format!("{case}: staging not settled by a start with no fault"));
        }
        // (e) the settings follow the disk: none for a plug-in that is not there; the ones it had while it is the
        // installation it was (its mark); the defaults for another installation (after a removal, or after an update
        // that lost its version and a first install in its place).
        let off = read_disabled(&self.disk, &plugins()).unwrap().iter().any(|i| i == "echo");
        if self.disk.exists(&target) {
            let same = self.disk.read(&target.join(MARK)).ok().as_deref() == Some(b"1".as_slice());
            let want = if same { settings_before.clone() } else { Settings::default() };
            let got = persisted.settings("echo");
            if got.keywords != want.keywords {
                self.violation(format!("{case}: (e) settings {got:?}, not {want:?}"));
            }
            if off != (same && off_before) {
                self.violation(format!("{case}: (e) turned off {off}, not {}", same && off_before));
            }
            if self.removed_ever.get() && same {
                self.violation(format!("{case}: a removed installation is back"));
            }
        } else if persisted.plugins.contains_key("echo") {
            self.violation(format!("{case}: (e) settings kept for a plug-in that is not there"));
        } else if off {
            self.violation(format!("{case}: (e) a plug-in that is not there is on the list of plug-ins turned off"));
        }
    }
}

impl Fs for Faulty {
    fn exists(&self, p: &Path) -> bool {
        self.disk.exists(p)
    }
    fn create_dir_all(&self, p: &Path) -> io::Result<()> {
        match self.gate() {
            Gate::Go => {
                let r = self.disk.create_dir_all(p);
                self.check();
                r
            }
            Gate::Hit(e) | Gate::Dead(e) => Err(e),
        }
    }
    fn write(&self, p: &Path, data: &[u8]) -> io::Result<()> {
        match self.gate() {
            Gate::Go => {
                let r = self.disk.write(p, data);
                self.check();
                r
            }
            Gate::Hit(e) | Gate::Dead(e) => Err(e),
        }
    }
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        match self.gate() {
            Gate::Go => {
                let r = self.disk.rename(from, to);
                if r.is_ok() {
                    self.follow(from, to);
                }
                self.check();
                r
            }
            Gate::Hit(e) | Gate::Dead(e) => Err(e),
        }
    }
    fn replace(&self, from: &Path, to: &Path) -> io::Result<()> {
        match self.gate() {
            Gate::Go => {
                let r = self.disk.replace(from, to);
                self.check();
                r
            }
            Gate::Hit(e) | Gate::Dead(e) => Err(e),
        }
    }
    fn remove_dir_all(&self, p: &Path) -> io::Result<()> {
        if p.file_name().and_then(|n| n.to_str()).and_then(staged).is_some_and(|s| s.2 == Kind::Backup) || p == plugins().join("echo") {
            self.violation(format!("(d) {p:?} removed in place"));
        }
        match self.gate() {
            Gate::Go => {
                let r = self.disk.remove_dir_all(p);
                self.check();
                r
            }
            Gate::Hit(e) => {
                // A removal that fails or is cut part way: the files are gone, the folders stay.
                self.disk.files.borrow_mut().retain(|f, _| !f.starts_with(p));
                self.check();
                Err(e)
            }
            Gate::Dead(e) => Err(e),
        }
    }
    fn read(&self, p: &Path) -> io::Result<Vec<u8>> {
        match self.gate() {
            Gate::Go => self.disk.read(p),
            Gate::Hit(e) | Gate::Dead(e) => Err(e),
        }
    }
    fn dir_names(&self, p: &Path) -> io::Result<Vec<String>> {
        match self.gate() {
            Gate::Go => self.disk.dir_names(p),
            Gate::Hit(e) | Gate::Dead(e) => Err(e),
        }
    }
}

/// What the person does in one run, as the app does it: the step, and `plugins.json` written after a step that
/// succeeded.
#[derive(Clone, Copy, Debug)]
enum Op {
    /// The package of version index 0, 1 or 2.
    Install(usize),
    Remove,
}

fn run_ops(fs: &Faulty, ops: &[Op], persisted: &mut Record) {
    let mut record = persisted.clone();
    for (i, op) in ops.iter().enumerate() {
        if fs.crashed.get() {
            break;
        }
        let nonce = (10 * (i + 1)).to_string();
        let ok = match op {
            Op::Install(v) => install_recorded(fs, &plugins(), &mut record, &fs.packages[*v], &nonce).is_ok(),
            Op::Remove => remove_recorded(fs, &plugins(), &mut record, "echo", &nonce).is_ok(),
        };
        if ok && fs.save() {
            *persisted = record.clone();
        }
    }
}

/// A start of the app: the record as stored, staging settled, the record written if a plug-in's settings went.
fn restart(fs: &Faulty, persisted: &mut Record) {
    let mut record = persisted.clone();
    let started = start(fs, &plugins(), &mut record);
    if !started.forgotten.is_empty() && fs.save() {
        *persisted = record;
    }
}

/// The plans of faults for one phase that all fire: none, one refusal or cut at any operation, and a refusal at any
/// operation followed by a refusal or a cut at any later one.
fn plans(fires: impl Fn(&[(usize, Fault)]) -> bool, pairs: bool) -> Vec<Vec<(usize, Fault)>> {
    let mut out = vec![Vec::new()];
    let mut k = 0;
    while fires(&[(k, Fault::Fail)]) {
        out.push(vec![(k, Fault::Fail)]);
        out.push(vec![(k, Fault::Crash)]);
        if pairs {
            let mut k2 = k + 1;
            while fires(&[(k, Fault::Fail), (k2, Fault::Fail)]) {
                out.push(vec![(k, Fault::Fail), (k2, Fault::Fail)]);
                out.push(vec![(k, Fault::Fail), (k2, Fault::Crash)]);
                k2 += 1;
            }
        }
        k += 1;
    }
    out
}

/// Every sequence of one or two steps after a start with nothing or with 0.1.0 installed (its settings changed by the
/// person): install or update, remove, then nothing, the same version again, a newer one, or a removal. In it, every
/// file operation refused or cut, alone or after an earlier refusal; then a start with every operation of its own
/// refused or cut, or none; then a start with no fault. The invariants are checked after every operation, and the
/// settled state after the last start: (a) the committed version whole, never missing unless a removal committed;
/// (b) a committed removal stays; (c) a committed update is not undone; (d) no backup or installed folder is ever
/// removed in place; (e) `plugins.json` holds settings for the plug-in exactly when it is there, the ones it had
/// unless it was removed in between, and the list of plug-ins turned off has it exactly when it is there as the
/// installation the person turned off.
#[test]
fn every_refusal_and_cut_in_install_update_and_remove_sequences_keeps_the_invariants() {
    let packages = Rc::new(vec![pkg("0.1.0"), pkg("0.2.0"), pkg("0.3.0")]);
    let changed = Settings { keywords: Some(vec!["e1".into()]), install: Some("1".into()) };
    let (mut cases, mut sequences) = (0usize, 0usize);
    for installed in [false, true] {
        let mut base = Faulty::new(packages.clone());
        let mut stored = Record::default();
        let before = if installed { changed.clone() } else { Settings::default() };
        if installed {
            install(&base, &plugins(), &packages[0], "1").unwrap();
            set_disabled(&base, &plugins(), "echo", true).unwrap();
            stored.plugins.insert("echo".into(), changed.clone());
        }
        base.phase(Vec::new());
        for first in [Op::Install(1), Op::Remove] {
            for second in [None, Some(Op::Install(1)), Some(Op::Install(2)), Some(Op::Remove)] {
                sequences += 1;
                let ops: Vec<Op> = std::iter::once(first).chain(second).collect();
                let run = |plan: &[(usize, Fault)]| {
                    let mut fs = base.clone();
                    fs.phase(plan.to_vec());
                    let mut persisted = stored.clone();
                    run_ops(&fs, &ops, &mut persisted);
                    (fs, persisted)
                };
                for plan in plans(|p| run(p).0.all_fired(), true) {
                    let (after_ops, persisted_after_ops) = run(&plan);
                    let start_with = |restart_plan: &[(usize, Fault)]| {
                        let mut fs = after_ops.clone();
                        let mut persisted = persisted_after_ops.clone();
                        fs.phase(restart_plan.to_vec());
                        restart(&fs, &mut persisted);
                        (fs, persisted)
                    };
                    for restart_plan in plans(|p| start_with(p).0.all_fired(), false) {
                        let (mut fs, mut persisted) = start_with(&restart_plan);
                        let case = format!("{} then {ops:?}, faults {plan:?}, then a start with faults {restart_plan:?}", if installed { "0.1.0 installed" } else { "nothing installed" });
                        if restart_plan.is_empty() {
                            fs.settled(&persisted, &before, installed, &format!("{case} (the first start)"));
                        }
                        fs.phase(Vec::new());
                        restart(&fs, &mut persisted);
                        fs.settled(&persisted, &before, installed, &case);
                        let v = fs.violations.borrow();
                        assert!(v.is_empty(), "{case}:\n{}", v.join("\n"));
                        cases += 1;
                    }
                }
            }
        }
    }
    eprintln!("install, update and remove: {sequences} sequences, {cases} cases of faults, every invariant held");
    assert_eq!(sequences, 16);
    assert!(cases > 10_000, "{cases}");
}
