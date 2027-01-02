use super::*;
use crate::package;
use crate::record::Settings;
use ft_plugin_core::version::Version;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

/// A disk in memory: folders and files by path, with up to two operations told to fail (a query among them:
/// `exists`, `list`, `read`).
#[derive(Default, Clone)]
struct Fake {
    dirs: RefCell<Vec<PathBuf>>,
    files: RefCell<BTreeMap<PathBuf, Vec<u8>>>,
    /// `(operation, path suffix)` that fails.
    fail: RefCell<Option<(&'static str, &'static str)>>,
    /// A second one.
    fail_too: RefCell<Option<(&'static str, &'static str)>>,
    /// The bytes `read` handed out, all files together.
    taken: Cell<usize>,
    /// What every folder says it is.
    place: Cell<u32>,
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

    /// Whether `p` is there, as the test sees it (never fails).
    fn has(&self, p: &Path) -> bool {
        self.dirs.borrow().contains(&p.to_path_buf()) || self.files.borrow().contains_key(p)
    }

    fn under(&self, p: &Path) -> bool {
        self.dirs.borrow().iter().any(|d| d.starts_with(p)) || self.files.borrow().keys().any(|f| f.starts_with(p))
    }
}

impl Fs for Fake {
    fn exists(&self, p: &Path) -> io::Result<bool> {
        self.fails("exists", p)?;
        Ok(self.has(p))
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
        if !self.has(p.parent().unwrap()) {
            return Err(io::Error::new(io::ErrorKind::NotFound, "no folder"));
        }
        self.files.borrow_mut().insert(p.to_path_buf(), data.to_vec());
        Ok(())
    }
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.fails("rename", from)?;
        if !self.has(from) {
            return Err(io::Error::new(io::ErrorKind::NotFound, "no source"));
        }
        if self.has(to) {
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
        if !self.has(p) {
            return Err(io::Error::new(io::ErrorKind::NotFound, "no folder"));
        }
        self.dirs.borrow_mut().retain(|d| !d.starts_with(p));
        self.files.borrow_mut().retain(|f, _| !f.starts_with(p));
        Ok(())
    }
    fn read(&self, p: &Path, max: usize) -> io::Result<Vec<u8>> {
        self.fails("read", p)?;
        let files = self.files.borrow();
        let whole = files.get(p).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no file"))?;
        let bytes = whole[..whole.len().min(max.saturating_add(1))].to_vec();
        self.taken.set(self.taken.get() + bytes.len());
        Ok(bytes)
    }
    fn dir_names(&self, p: &Path) -> io::Result<Vec<String>> {
        self.fails("list", p)?;
        let mut names: Vec<String> = self.dirs.borrow().iter().filter(|d| d.parent() == Some(p)).filter_map(|d| d.file_name().map(|n| n.to_string_lossy().into_owned())).collect();
        names.sort();
        Ok(names)
    }
    fn place(&self, _: &Path) -> io::Result<String> {
        Ok(self.place.get().to_string())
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
    scan(fs, &plugins()).unwrap().first().and_then(|f| f.plugin.as_ref().ok()).map(|p| p.version.to_string())
}

#[test]
fn a_first_install_writes_the_files_under_the_id_and_leaves_no_staging() {
    let fs = Fake::default();
    let placed = install(&fs, &plugins(), &pkg("0.1.0"), "1").unwrap();
    let target = placed.target;
    assert_eq!((target.clone(), placed.mark.as_str()), (plugins().join("echo"), "1"), "a first install's mark is its own number");
    assert_eq!(installed_files(&fs), ["D:/data/plugins/echo/.install", "D:/data/plugins/echo/LICENSE", "D:/data/plugins/echo/echo.exe", "D:/data/plugins/echo/plugin.json"]);
    assert_eq!(fs.dir_names(&staging()).unwrap(), Vec::<String>::new());
    assert_eq!(fs.read(&target.join("echo.exe"), usize::MAX).unwrap(), package::tests::PROGRAM);
    let found = scan(&fs, &plugins()).unwrap();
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
    assert_eq!(installed_files(&fs), ["D:/data/plugins/echo/.install", "D:/data/plugins/echo/LICENSE", "D:/data/plugins/echo/echo.exe", "D:/data/plugins/echo/plugin.json"], "the stale file went with the old folder");
    assert_eq!(version_of(&fs), Some("0.2.0".into()));
    assert_eq!(fs.dir_names(&staging()).unwrap(), Vec::<String>::new(), "the backup retired and removed");
}

#[test]
fn a_name_windows_keeps_for_a_device_is_refused_before_anything_is_written() {
    for bad in ["CON", "nul.txt", "Com1.exe", "lpt9", "AUX.json", "conin$", "a/b", "..", ""] {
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
    let fs = Fake::failing("write", "echo.exe");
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
    assert!(fs.has(&plugins().join("echo").join("echo.exe")));
}

#[test]
fn a_removal_whose_delete_fails_is_done_and_the_next_start_finishes_it() {
    let fs = Fake::default();
    install(&fs, &plugins(), &pkg("0.1.0"), "1").unwrap();
    *fs.fail.borrow_mut() = Some(("rmdir", ".gone"));
    assert_eq!(remove(&fs, &plugins(), "echo", "7"), Ok(Removed::Deferred));
    assert!(!fs.under(&plugins().join("echo")), "nothing is left under its name");
    assert_eq!(scan(&fs, &plugins()).unwrap(), []);
    assert!(fs.under(&staging().join("echo-7.gone")));
    // Still held at the next start: left again, counted, and never put back as a plug-in.
    assert_eq!(clean_staging(&fs, &plugins()), Cleaned { left: 1, ..Cleaned::default() });
    assert_eq!(scan(&fs, &plugins()).unwrap(), []);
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
    record.plugins.insert("echo".into(), Settings { keywords: Some(vec!["mine".into()]), install: Some("1".into()), ..Settings::default() });
    set_disabled(&fs, &plugins(), "echo", true).unwrap();
    let started = start(&fs, &plugins(), Some(&mut record));
    assert_eq!(started.cleaned, Cleaned { pending: vec!["echo".into()], removed: 1, left: 1, ..Cleaned::default() });
    assert!(fs.has(&staging().join("echo-2.old").join("echo.exe")), "the only copy is kept");
    assert!(started.forgotten.is_empty() && record.plugins.contains_key("echo"), "its settings wait with it");
    assert_eq!(read_disabled(&fs, &plugins()).unwrap(), ["echo"], "and it stays turned off");
    *fs.fail.borrow_mut() = None;
    let started = start(&fs, &plugins(), Some(&mut record));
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
    assert!(fs.has(&staging().join("echo-2.old")), "its backup stayed");
    *fs.fail.borrow_mut() = None;
    assert_eq!(remove(&fs, &plugins(), "echo", "3"), Ok(Removed::Gone));
    clean_staging(&fs, &plugins());
    assert_eq!(scan(&fs, &plugins()).unwrap(), [], "the removal holds after a start");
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
    let started = start(&fs, &plugins(), Some(&mut record));
    assert_eq!((started.forgotten.as_slice(), started.enabled_again.as_slice()), (&["unit".to_string()][..], &["unit".to_string()][..]));
    assert!(record.plugins.contains_key("echo") && !record.plugins.contains_key("unit"));
    assert_eq!(read_disabled(&fs, &plugins()).unwrap(), ["echo"], "the list loses the plug-in that is gone");
    // A plug-ins folder that cannot be listed forgets nothing and takes nothing off the list.
    let fs = Fake::failing("list", "data/plugins");
    set_disabled(&fs, &plugins(), "unit", true).unwrap();
    let mut record = Record::default();
    record.plugins.insert("unit".into(), mine());
    let started = start(&fs, &plugins(), Some(&mut record));
    assert!(started.forgotten.is_empty() && started.enabled_again.is_empty() && !started.unknown.is_empty());
    assert!(record.plugins.contains_key("unit"));
    assert_eq!(read_disabled(&fs, &plugins()).unwrap(), ["unit"]);
    // The recorded steps: an install keeps the settings an update had, a removal forgets them.
    let fs = Fake::default();
    let mut record = Record::default();
    install_recorded(&fs, &plugins(), &mut record, &pkg("0.1.0"), "1").unwrap();
    assert_eq!(record.settings("echo"), Settings { install: Some("1".into()), placed: Some("1 0".into()), ..Settings::default() });
    set_keywords(&fs, &plugins(), &mut record, "echo", Some(vec!["mine".into()])).unwrap();
    install_recorded(&fs, &plugins(), &mut record, &pkg("0.2.0"), "2").unwrap();
    assert!(record.settings("echo").keywords.is_some(), "an update keeps the settings");
    remove_recorded(&fs, &plugins(), &mut record, "echo", "3").unwrap();
    assert!(!record.plugins.contains_key("echo"));
    // Settings that name another installation are not the new one's: a removal whose write never happened, then the
    // plug-in installed again.
    let mut record = Record::default();
    record.plugins.insert("echo".into(), Settings { keywords: Some(vec!["old".into()]), install: Some("1".into()), ..Settings::default() });
    let fs = Fake::default();
    install_recorded(&fs, &plugins(), &mut record, &pkg("0.1.0"), "4").unwrap();
    assert_eq!(record.settings("echo"), Settings { install: Some("4".into()), placed: Some("4 0".into()), ..Settings::default() });
    // A start sees it too, before any install: the folder's mark is not the settings' own, so the folder's
    // installation gets settings of its own.
    record.plugins.insert("echo".into(), Settings { keywords: Some(vec!["old".into()]), install: Some("1".into()), ..Settings::default() });
    let started = start(&fs, &plugins(), Some(&mut record));
    assert_eq!((started.forgotten.len(), started.recorded.as_slice()), (0, &["echo".to_string()][..]));
    assert_eq!(record.plugins.get("echo"), Some(&Settings { keywords: None, install: Some("4".into()), ..Settings::default() }));
    // Settings written before the mark existed are taken over by the next start, their keywords kept.
    record.plugins.insert("echo".into(), Settings { keywords: Some(vec!["kept".into()]), install: None, ..Settings::default() });
    let started = start(&fs, &plugins(), Some(&mut record));
    assert!(started.forgotten.is_empty() && started.recorded == ["echo"]);
    assert_eq!(record.settings("echo"), Settings { keywords: Some(vec!["kept".into()]), install: Some("4".into()), ..Settings::default() });
    install_recorded(&fs, &plugins(), &mut record, &pkg("0.2.0"), "5").unwrap();
    assert_eq!(record.settings("echo"), Settings { keywords: Some(vec!["kept".into()]), install: Some("4".into()), placed: Some("4 0".into()), ..Settings::default() });
}

#[test]
fn a_large_start_keeps_pending_backups_and_preserves_reconciliation_order() {
    let fs = Fake::failing("rename", "waiting-2.old");
    fs.create_dir_all(&staging().join("waiting-2.old")).unwrap();
    let mut record = Record::default();
    let ids: Vec<_> = (0..80).map(|i| format!("tool{i:02}")).collect();
    for id in &ids {
        // Even a folder without a manifest still owns its settings.
        fs.create_dir_all(&plugins().join(id)).unwrap();
        record.plugins.insert(id.clone(), mine());
    }
    for id in ["waiting", "lost", "removed"] {
        record.plugins.insert(id.into(), mine());
    }
    for id in ["tool79", "tool52"] {
        fs.write(&plugins().join(id).join(MARK), b"7").unwrap();
    }
    let off = ["tool79", "removed", "waiting", "tool00", "lost", "tool52"];
    fs.write(&plugins().join(DISABLED), off.join("\n").as_bytes()).unwrap();

    *fs.fail_too.borrow_mut() = Some(("read", "tool79/.install"));
    let before = record.clone();
    let unknown = start(&fs, &plugins(), Some(&mut record));
    assert_eq!(unknown.unknown.len(), 1);
    assert_eq!(record, before);
    assert_eq!(read_disabled(&fs, &plugins()).unwrap(), off);

    *fs.fail_too.borrow_mut() = None;
    let started = start(&fs, &plugins(), Some(&mut record));
    assert!(started.unknown.is_empty());
    assert_eq!(started.cleaned.pending, ["waiting"]);
    assert!(started.found.iter().map(|f| &f.id).eq(&ids));
    assert_eq!(started.forgotten, ["lost", "removed"]);
    assert_eq!(started.recorded, ["tool52", "tool79"]);
    assert_eq!(record.settings("waiting"), mine());
    assert_eq!(record.settings("tool79"), Settings { install: Some("7".into()), ..mine() });
    assert_eq!(started.enabled_again, ["removed", "lost"]);
    assert_eq!(read_disabled(&fs, &plugins()).unwrap(), ["tool79", "waiting", "tool00", "tool52"]);
}

#[test]
fn a_large_disabled_list_is_reconciled_even_without_a_readable_record() {
    let fs = Fake::default();
    let mut ids: Vec<_> = (0..80).rev().map(|i| format!("tool{i}")).collect();
    for id in &ids {
        fs.create_dir_all(&plugins().join(id)).unwrap();
    }
    ids.push("gone".into());
    write_disabled(&fs, &plugins(), &ids).unwrap();
    *fs.fail.borrow_mut() = Some(("replace", "disabled.txt.tmp"));
    assert!(start(&fs, &plugins(), None).enabled_again.is_empty());
    assert_eq!(read_disabled(&fs, &plugins()).unwrap(), ids);

    *fs.fail.borrow_mut() = None;
    assert_eq!(start(&fs, &plugins(), None).enabled_again, ["gone"]);
    assert_eq!(read_disabled(&fs, &plugins()).unwrap(), ids[..80]);
}

/// Settings of the person's own: keywords chosen.
fn mine() -> Settings {
    Settings { keywords: Some(vec!["mine".into()]), install: None, ..Settings::default() }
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
    assert_eq!(fs.read(&list, usize::MAX).unwrap(), b"echo\nunit\n");
    set_disabled(&fs, &plugins(), "echo", false).unwrap();
    assert_eq!(fs.read(&list, usize::MAX).unwrap(), b"unit\n");
    assert!(!fs.has(&plugins().join("disabled.txt.tmp")), "the temporary file became the list");
    // CRLF, blank lines, spaces, a repeat, a line that is not an id.
    fs.write(&list, b"\r\n echo \r\nunit\r\nNot An Id\r\nunit\r\n").unwrap();
    assert_eq!(read_disabled(&fs, &plugins()).unwrap(), ["echo", "unit"]);
    // A write or a rename over the list that is refused leaves it as it was.
    for (op, at) in [("write", "disabled.txt.tmp"), ("replace", "disabled.txt.tmp")] {
        let fs = Fake::failing(op, at);
        fs.create_dir_all(&plugins()).unwrap();
        fs.write(&list, b"echo\n").unwrap();
        assert!(set_disabled(&fs, &plugins(), "unit", true).is_err(), "{op}");
        assert_eq!(fs.read(&list, usize::MAX).unwrap(), b"echo\n", "{op}");
    }
}

#[test]
fn a_long_disabled_list_keeps_the_first_occurrence_of_each_valid_id_in_order() {
    let fs = Fake::default();
    fs.create_dir_all(&plugins()).unwrap();
    let list = plugins().join(DISABLED);
    let ids: Vec<_> = (0..80).rev().map(|i| format!("tool{i}")).collect();
    let mut bytes = Vec::new();
    for id in &ids {
        bytes.extend_from_slice(format!("\u{3000}{id}\t\r\n {id} \ntool79\n").as_bytes());
        bytes.extend_from_slice(b"bad\xffid\ncon\nNot-an-id\n");
    }
    fs.write(&list, &bytes).unwrap();
    assert_eq!(read_disabled(&fs, &plugins()).unwrap(), ids);
    fs.write(&list, b"tool2\ntool79\n").unwrap();
    assert_eq!(read_disabled(&fs, &plugins()).unwrap(), ["tool2", "tool79"]);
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
    assert!(!fs.has(&plugins().join("echo")), "nothing placed while the leftover id stays");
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
    let started = start(&fs, &plugins(), Some(&mut record));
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
    let found = scan(&fs, &plugins()).unwrap();
    assert_eq!(found.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(), ["bad-json", "echo", "empty", "no-module", "wrong-id"]);
    assert!(found[0].plugin.as_ref().is_err_and(|e| e.contains("JSON")));
    assert!(found[1].plugin.is_ok());
    assert!(found[2].plugin.as_ref().is_err_and(|e| e.contains("not read")));
    assert!(found[3].plugin.as_ref().is_err_and(|e| e.contains("missing")));
    assert!(found[4].plugin.as_ref().is_err_and(|e| e.contains("not the folder's")));
    assert_eq!(clean_staging(&fs, &plugins()), Cleaned { removed: 1, ..Cleaned::default() });
    assert!(!fs.under(&staging().join("echo-9")));
    assert_eq!(scan(&Fake::default(), &plugins()).unwrap(), []);
}

#[test]
fn the_scan_finds_removal_messages_even_when_the_manifest_is_refused() {
    let fs = Fake::default();
    let dir = plugins().join("echo");
    put(&fs, &dir, "0.1.0");
    let read = |text: &str| {
        fs.write(&dir.join(manifest::FILE), text.as_bytes()).unwrap();
        let found = scan(&fs, &plugins()).unwrap().remove(0);
        assert_eq!(found.removal, manifest::removal_in(text, "zh-CN"), "{text}");
        found
    };
    let mut m = package::tests::manifest();
    assert!(read(&manifest::encode(&m)).plugin.is_ok());
    m.removal = Some("Keep your notes.".into());
    let text = manifest::encode(&m);
    assert!(read(&text).plugin.is_ok());
    assert!(read(&text.replace("removal", r"remo\u0076al")).plugin.is_ok());
    m.api -= 1;
    assert!(read(&manifest::encode(&m)).outdated);
    for broken in [
        "{",
        r#"{"removal":"Keep your notes."}"#,
        r#"{"\u0072emoval":"Keep your notes."}"#,
        r#"{"nested":{"removal":"inner"}}"#,
        r#"{"note":"removal"}"#,
        r#"{"removal":"first","removal":"last"}"#,
        r#"{"removal":"first","removal":null}"#,
        r#"{"removal":"unfinished""#,
    ] {
        assert!(read(broken).plugin.is_err(), "{broken}");
    }
}

/// A plug-in made for an earlier host API is told from one that is broken: an update puts it right.
#[test]
fn the_scan_tells_an_outdated_plug_in_from_a_broken_one() {
    let fs = Fake::default();
    let of = |id: &str, api: u32| ft_plugin_core::manifest::Manifest { id: id.into(), api, ..package::tests::manifest() };
    let api = ft_plugin_core::API;
    for (id, text) in [("newer", manifest::encode(&of("newer", api + 1))), ("older", manifest::encode(&of("older", api - 1))), ("torn", "{".into())] {
        fs.create_dir_all(&plugins().join(id)).unwrap();
        fs.write(&plugins().join(id).join(manifest::FILE), text.as_bytes()).unwrap();
    }
    let found = scan(&fs, &plugins()).unwrap();
    assert!(found.iter().all(|f| f.plugin.is_err()));
    assert_eq!(found.iter().map(|f| (f.id.as_str(), f.outdated)).collect::<Vec<_>>(), [("newer", false), ("older", true), ("torn", false)]);
    assert_eq!(found.iter().map(|f| f.outdated_version.map(|v| v.to_string())).collect::<Vec<_>>(), [None, Some(package::tests::manifest().version), None]);
}

/// A folder the store did not make runs once the person allowed that folder: not one put in its place later.
#[test]
fn a_folder_put_there_by_hand_runs_once_allowed_and_only_that_one() {
    let fs = Fake::default();
    let dir = plugins().join("echo");
    put(&fs, &dir, "0.1.0");
    let mut record = Record::default();
    let may = |record: &Record| scan(&fs, &plugins()).unwrap()[0].may_run(record);
    assert!(!scan(&fs, &plugins()).unwrap()[0].from_store(&record) && !may(&record));
    fs.write(&dir.join(KEPT), b"kept-1").unwrap();
    assert!(!may(&record));
    record.allow("echo", scan(&fs, &plugins()).unwrap()[0].allowance().unwrap());
    assert!(may(&record));
    fs.place.set(2);
    assert!(!may(&record), "a copy of it, mark and all");
    fs.place.set(0);
    let again = record::decode(&record::encode(&record)).unwrap();
    assert!(may(&again), "the answer is kept");
    fs.write(&dir.join(KEPT), b"kept-2").unwrap();
    assert!(!may(&record), "another folder");
    // The store's own needs no answer, whatever was there before; a folder that only says it is the store's does.
    install_recorded(&fs, &plugins(), &mut record, &pkg("0.2.0"), "1").unwrap();
    let found = || scan(&fs, &plugins()).unwrap().remove(0);
    assert!(may(&record) && found().from_store(&record));
    fs.place.set(3);
    assert!(!may(&record) && !found().from_store(&record), "a copy of the store's");
    fs.place.set(0);
    assert!(found().mark.is_some() && !may(&Record::default()) && !found().from_store(&Record::default()));
    let mut started = Record::default();
    start(&fs, &plugins(), Some(&mut started));
    assert!(started.settings("echo").install.is_some() && !may(&started), "settings of its own, and no leave to run");
}

/// A package of the person's own over the store's: the same installation with its settings, allowed and no longer the store's;
/// and the store's over that again, of whatever version.
#[test]
fn a_package_of_ones_own_takes_the_place_of_the_stores_and_gives_it_back() {
    let fs = Fake::default();
    let mut record = Record::default();
    let found = || scan(&fs, &plugins()).unwrap().remove(0);
    install_recorded(&fs, &plugins(), &mut record, &pkg("0.1.0"), "1").unwrap();
    set_keywords(&fs, &plugins(), &mut record, "echo", Some(vec!["mine".into()])).unwrap();
    fs.place.set(1);
    let placed = install_own(&fs, &plugins(), &mut record, &pkg("0.2.0"), "2").unwrap();
    assert_eq!(placed.mark, "1");
    assert!(!found().from_store(&record) && found().may_run(&record));
    assert_eq!(record.settings("echo").keywords, Some(vec!["mine".to_string()]));
    fs.place.set(2);
    assert!(!found().may_run(&record), "a copy of it");
    install_recorded(&fs, &plugins(), &mut record, &pkg("0.1.0"), "3").unwrap();
    assert!(found().from_store(&record));
    assert_eq!(found().plugin.unwrap().version.to_string(), "0.1.0");
    assert_eq!(record.settings("echo").keywords, Some(vec!["mine".to_string()]));
    // One that could not be put in place changes nothing of what is known of the one there.
    let before = record.clone();
    *fs.fail.borrow_mut() = Some(("write", "echo.exe"));
    assert!(install_own(&fs, &plugins(), &mut record, &pkg("0.2.0"), "4").is_err());
    assert_eq!(record, before);
}

/// Over a folder put there by hand, what is kept for that one stays its own, and the new one is allowed by it.
#[test]
fn a_package_of_ones_own_over_a_folder_made_by_hand_is_allowed() {
    let fs = Fake::default();
    put(&fs, &plugins().join("echo"), "0.1.0");
    fs.write(&plugins().join("echo").join(KEPT), b"kept-1").unwrap();
    let mut record = Record::default();
    install_own(&fs, &plugins(), &mut record, &pkg("0.2.0"), "1").unwrap();
    let found = scan(&fs, &plugins()).unwrap().remove(0);
    assert!(found.may_run(&record) && !found.from_store(&record));
    assert_eq!(found.kept.as_deref(), Some("kept-1"));
}

/// One for an earlier host in a folder of another name is in the wrong place, and no update mends that.
#[test]
fn an_outdated_plugin_in_a_folder_of_another_name_is_not_offered_an_update() {
    let fs = Fake::default();
    let old = ft_plugin_core::manifest::Manifest { id: "unit".into(), api: ft_plugin_core::API - 1, ..package::tests::manifest() };
    for id in ["unit", "echo"] {
        fs.create_dir_all(&plugins().join(id)).unwrap();
        fs.write(&plugins().join(id).join(manifest::FILE), manifest::encode(&old).as_bytes()).unwrap();
    }
    let found = scan(&fs, &plugins()).unwrap();
    assert_eq!(found.iter().map(|f| (f.id.as_str(), f.outdated)).collect::<std::collections::BTreeMap<_, _>>(), [("echo", false), ("unit", true)].into());
}

/// A folder is the same one under another name, and a copy of it is not.
#[cfg(windows)]
#[test]
fn a_rename_keeps_a_folders_place_and_a_copy_does_not() {
    let dir = std::env::temp_dir().join(format!("ft-store-place-{}", std::process::id()));
    let (a, b) = (dir.join("a"), dir.join("b"));
    std::fs::create_dir_all(&a).unwrap();
    let place = StdFs.place(&a).unwrap();
    std::fs::rename(&a, &b).unwrap();
    assert_eq!(StdFs.place(&b).unwrap(), place);
    std::fs::create_dir(&a).unwrap();
    assert_ne!(StdFs.place(&a).unwrap(), place);
    assert!(StdFs.place(&dir.join("none")).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

/// The real disk once, in a temporary folder of the test's own: the trait's `StdFs` does what the fake does.
#[test]
fn the_std_fs_installs_updates_and_removes_in_a_temporary_folder() {
    let root = std::env::temp_dir().join(format!("ft-plugin-store-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    let plugins = root.join("plugins");
    let fs = StdFs;
    let target = install(&fs, &plugins, &pkg("0.1.0"), "1").unwrap().target;
    assert!(target.join("echo.exe").is_file() && target.join("plugin.json").is_file());
    assert!(!plugins.join(STAGING).join("echo-1.new").exists());
    std::fs::write(target.join("stale.txt"), b"x").unwrap();
    install(&fs, &plugins, &pkg("0.2.0"), "2").unwrap();
    assert!(!target.join("stale.txt").exists());
    assert_eq!(scan(&fs, &plugins).unwrap()[0].plugin.as_ref().map(|p| p.version.to_string()), Ok("0.2.0".into()));
    assert_eq!(fs.dir_names(&plugins).unwrap(), [STAGING, "echo"]);
    assert_eq!(fs.dir_names(&plugins.join(STAGING)).unwrap(), Vec::<String>::new());
    assert_eq!(remove(&fs, &plugins, "echo", "3"), Ok(Removed::Gone));
    assert!(!target.exists());
    assert_eq!(scan(&fs, &plugins).unwrap(), []);
    assert_eq!(fs.dir_names(&root.join("nowhere")).unwrap(), Vec::<String>::new());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_large_disk_scan_keeps_listing_order_and_leaves_an_interrupted_update_for_start() {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let root = std::env::temp_dir().join(format!("ft-store-scan-{}-{now}", std::process::id()));
    let plugins = folder(&root);
    assert!(scan_disk(&plugins).unwrap().is_empty());
    let echo = install(&StdFs, &plugins, &pkg("0.1.0"), "1").unwrap().target;
    let staging = plugins.join(STAGING);
    StdFs.rename(&echo, &staging.join("echo-2.old")).unwrap();
    StdFs.create_dir_all(&staging.join("echo-2.new")).unwrap();
    StdFs.create_dir_all(&plugins.join("not.an.id")).unwrap();
    for i in 0..=MIN_PARALLEL_SCAN {
        let dir = plugins.join(format!("plug-{i:04}"));
        StdFs.create_dir_all(&dir).unwrap();
        if i % 125 == 0 {
            StdFs.write(&dir.join(manifest::FILE), br#"{"removal":"Keep this."}"#).unwrap();
            StdFs.write(&dir.join(MARK), b"42").unwrap();
        }
    }
    let before = scan(&StdFs, &plugins).unwrap();
    assert_eq!(before.len(), MIN_PARALLEL_SCAN + 1);
    assert_eq!(scan_disk(&plugins).unwrap(), before);
    assert_eq!(StdFs.dir_names(&staging).unwrap(), ["echo-2.new", "echo-2.old"]);
    let started = start(&StdFs, &plugins, None);
    assert!(started.found[0].plugin.is_ok());
    assert_eq!(scan_disk(&plugins).unwrap(), started.found);
    StdFs.remove_dir_all(&root).unwrap();
}

// ------------------------------------------------------------------------------------------------ unknown

/// Review round 3, item 1: a query the disk cannot answer (whether a folder is there, what staging holds) is unknown,
/// never "not there". Every step that needs it stops before it changes anything: a removal that would miss a stale
/// backup (which a start would then put back), an install or a start that would miss the installed folder (and drop
/// its settings or its place on the list of plug-ins turned off).
#[test]
fn a_query_the_disk_cannot_answer_changes_nothing() {
    // An update that committed with its backup left behind, the plug-in turned off, its settings of its own.
    let setup = |op: &'static str, at: &'static str| {
        let fs = Fake::default();
        install(&fs, &plugins(), &pkg("0.1.0"), "1").unwrap();
        *fs.fail.borrow_mut() = Some(("rename", "echo-2.old"));
        install(&fs, &plugins(), &pkg("0.2.0"), "2").unwrap();
        set_disabled(&fs, &plugins(), "echo", true).unwrap();
        *fs.fail.borrow_mut() = Some((op, at));
        fs
    };
    let mut record = Record::default();
    record.plugins.insert("echo".into(), Settings { keywords: Some(vec!["mine".into()]), install: Some("1".into()), ..Settings::default() });
    for (op, at) in [("list", "plugins/.staging"), ("exists", "plugins/echo")] {
        let fs = setup(op, at);
        let before = fs.paths();
        assert!(matches!(remove(&fs, &plugins(), "echo", "3"), Err(Failure::Unknown(_))), "{op}");
        assert!(matches!(install(&fs, &plugins(), &pkg("0.3.0"), "4"), Err(Failure::Unknown(_))), "{op}");
        let mut r = record.clone();
        assert!(matches!(install_recorded(&fs, &plugins(), &mut r, &pkg("0.3.0"), "5"), Err(Failure::Unknown(_))), "{op}");
        assert!(matches!(remove_recorded(&fs, &plugins(), &mut r, "echo", "6"), Err(Failure::Unknown(_))), "{op}");
        let cleaned = clean_staging(&fs, &plugins());
        assert!(cleaned.unknown.is_some() && cleaned.restored.is_empty() && cleaned.removed == 0, "{op}: {cleaned:?}");
        let started = start(&fs, &plugins(), Some(&mut r));
        assert!(!started.unknown.is_empty() && started.forgotten.is_empty() && started.enabled_again.is_empty(), "{op}: {started:?}");
        assert_eq!(fs.paths(), before, "{op}: nothing changed");
        assert_eq!(r, record, "{op}: the settings kept");
        // The disk answers again: the removal goes, stale backup first, and a start brings nothing back.
        *fs.fail.borrow_mut() = None;
        assert_eq!(remove_recorded(&fs, &plugins(), &mut r, "echo", "7"), Ok(Removed::Gone));
        start(&fs, &plugins(), Some(&mut r));
        assert_eq!((scan(&fs, &plugins()).unwrap(), fs.dir_names(&staging()).unwrap()), (vec![], vec![]), "{op}");
    }
    // A mark that cannot be read: an update refused rather than made another installation; a start leaves the record
    // and the list alone.
    let fs = setup("read", "echo/.install");
    let before = fs.paths();
    assert!(matches!(install(&fs, &plugins(), &pkg("0.3.0"), "4"), Err(Failure::Unknown(_))));
    let mut r = Record::default();
    r.plugins.insert("unit".into(), mine());
    let started = start(&fs, &plugins(), Some(&mut r));
    assert!(started.forgotten.is_empty() && started.recorded.is_empty() && !started.unknown.is_empty(), "{started:?}");
    assert!(r.plugins.contains_key("unit"));
    assert_eq!(fs.paths().into_iter().filter(|p| !p.contains(".staging")).collect::<Vec<_>>(), before.into_iter().filter(|p| !p.contains(".staging")).collect::<Vec<_>>());
    // A list of plug-ins turned off that cannot be read: not written, not taken for empty.
    let fs = setup("read", "plugins/disabled.txt");
    assert!(set_disabled(&fs, &plugins(), "unit", true).is_err());
    let started = start(&fs, &plugins(), Some(&mut Record::default()));
    assert!(started.unknown.iter().any(|u| u.contains("disabled.txt")), "{started:?}");
    *fs.fail.borrow_mut() = None;
    assert_eq!(read_disabled(&fs, &plugins()).unwrap(), ["echo"]);
    // The real disk: a name it cannot look up is an error, not "not there".
    let bad = std::env::temp_dir().join("ft-plugin-store-a<b");
    assert!(StdFs.exists(&bad).is_err());
    assert!(StdFs.dir_names(&bad).is_err());
    assert!(scan_disk(&bad).is_err());
    assert!(read_disabled(&StdFs, &bad).is_err());
    assert!(read_record(&StdFs, &bad.join(record::FILE)).is_err());
    assert!(!StdFs.exists(&std::env::temp_dir().join("ft-plugin-store-nowhere")).unwrap());
}

/// Review round 3, item 2: with the plug-in only as a backup (an update that could not put it back), a staging
/// folder that cannot be listed is not "nothing installed": an install again changes nothing, and keeps the plug-in
/// turned off. Once it can be listed, the install is the update it is.
#[test]
fn an_install_that_cannot_tell_a_waiting_backup_from_nothing_changes_nothing() {
    let fs = Fake::default();
    let mut record = Record::default();
    install_recorded(&fs, &plugins(), &mut record, &pkg("0.1.0"), "1").unwrap();
    set_disabled(&fs, &plugins(), "echo", true).unwrap();
    *fs.fail.borrow_mut() = Some(("rename", ".staging/echo-2.new"));
    *fs.fail_too.borrow_mut() = Some(("rename", ".staging/echo-2.old"));
    assert!(matches!(install_recorded(&fs, &plugins(), &mut record, &pkg("0.2.0"), "2"), Err(Failure::Lost(_))));
    *fs.fail_too.borrow_mut() = None;
    *fs.fail.borrow_mut() = Some(("list", "plugins/.staging"));
    let before = fs.paths();
    assert!(matches!(install_recorded(&fs, &plugins(), &mut record, &pkg("0.2.0"), "3"), Err(Failure::Unknown(_))));
    assert_eq!(fs.paths(), before, "nothing changed");
    assert_eq!(read_disabled(&fs, &plugins()).unwrap(), ["echo"], "still turned off");
    *fs.fail.borrow_mut() = None;
    assert_eq!(install_recorded(&fs, &plugins(), &mut record, &pkg("0.2.0"), "4").unwrap().mark, "1", "the waiting plug-in updated");
    assert_eq!(read_disabled(&fs, &plugins()).unwrap(), ["echo"]);
    assert_eq!(version_of(&fs), Some("0.2.0".into()));
}

/// Review round 3, item 3: a first install renamed into place whose write of `plugins.json` never happened. The next
/// start gives it settings of its own, with the folder's mark, so the record has it.
#[test]
fn a_start_records_a_plug_in_whose_install_was_never_written() {
    let fs = Fake::default();
    let placed = install_recorded(&fs, &plugins(), &mut Record::default(), &pkg("0.1.0"), "1").unwrap();
    let mut stored = Record::default();
    let started = start(&fs, &plugins(), Some(&mut stored));
    assert_eq!(started.recorded, ["echo"]);
    assert_eq!(stored.plugins.get("echo"), Some(&Settings { keywords: None, install: Some(placed.mark.clone()), ..Settings::default() }));
    assert_eq!(fs.read(&placed.target.join(MARK), usize::MAX).unwrap(), placed.mark.as_bytes());
    // The next start has nothing to add.
    assert!(start(&fs, &plugins(), Some(&mut stored)).recorded.is_empty());
    // `plugins.json` that cannot be read: the start leaves the settings alone (none passed) and does the rest.
    let started = start(&fs, &plugins(), None);
    assert!(started.recorded.is_empty() && started.found.len() == 1);
    // Read and written through the same disk: written whole, read back the same; none is the defaults.
    let file = PathBuf::from("D:/data").join(record::FILE);
    assert_eq!(read_record(&fs, &file).unwrap(), Ok(Record::default()));
    write_record(&fs, &file, &stored).unwrap();
    assert_eq!(read_record(&fs, &file).unwrap(), Ok(stored.clone()));
    assert!(!fs.has(&file.with_extension("json.tmp")));
    *fs.fail.borrow_mut() = Some(("replace", "plugins.json.tmp"));
    assert!(write_record(&fs, &file, &Record::default()).is_err());
    assert_eq!(read_record(&fs, &file).unwrap(), Ok(stored));
}

/// Review round 4, item 2: a first install whose write of `plugins.json` never happened, a first start that cannot
/// list staging (so it gives the plug-in no settings, while the page shows it), the keywords edited between the two
/// starts, then a start with no fault. The keywords are written bound to the folder's mark, never to no
/// installation; while the mark cannot be read they are not set at all; settings that name no installation are given
/// the folder's mark by the healthy start.
#[test]
fn keywords_edited_between_two_starts_are_bound_to_the_installation_on_disk() {
    let fs = Fake::default();
    let placed = install_recorded(&fs, &plugins(), &mut Record::default(), &pkg("0.1.0"), "1").unwrap();
    let mut stored = Record::default();
    *fs.fail.borrow_mut() = Some(("list", "plugins/.staging"));
    let started = start(&fs, &plugins(), Some(&mut stored));
    assert_eq!((started.found.len(), started.recorded.len()), (1, 0), "shown, no settings made: {started:?}");
    // While staging still cannot be listed, or the mark cannot be read: nothing set.
    assert!(matches!(set_keywords(&fs, &plugins(), &mut stored, "echo", Some(vec!["mine".into()])), Err(KeywordsFailure::Unknown(_))));
    *fs.fail.borrow_mut() = Some(("read", "echo/.install"));
    assert!(matches!(set_keywords(&fs, &plugins(), &mut stored, "echo", Some(vec!["mine".into()])), Err(KeywordsFailure::Unknown(_))));
    assert_eq!(stored, Record::default(), "nothing set while the installation is unknown");
    // The disk answers: bound to the folder's mark.
    *fs.fail.borrow_mut() = None;
    set_keywords(&fs, &plugins(), &mut stored, "echo", Some(vec!["mine".into()])).unwrap();
    assert_eq!(stored.plugins.get("echo"), Some(&Settings { keywords: Some(vec!["mine".into()]), install: Some(placed.mark.clone()), ..Settings::default() }));
    let started = start(&fs, &plugins(), Some(&mut stored));
    assert!(started.recorded.is_empty() && started.forgotten.is_empty(), "{started:?}");
    assert_eq!(stored.plugins.get("echo"), Some(&Settings { keywords: Some(vec!["mine".into()]), install: Some(placed.mark.clone()), ..Settings::default() }));
    // Keywords that are not allowed, or for a plug-in that is not there: refused, nothing set.
    assert_eq!(set_keywords(&fs, &plugins(), &mut stored, "echo", Some(vec![])), Err(KeywordsFailure::Refused(record::KeywordsRefusal::Count)));
    assert_eq!(set_keywords(&fs, &plugins(), &mut stored, "unit", Some(vec!["u".into()])), Err(KeywordsFailure::Absent));
    // Settings that name no installation (left by the step before this fix): the healthy start gives them the mark.
    stored.plugins.insert("echo".into(), Settings { keywords: Some(vec!["mine".into()]), install: None, ..Settings::default() });
    let started = start(&fs, &plugins(), Some(&mut stored));
    assert_eq!(started.recorded, ["echo"]);
    assert_eq!(stored.plugins.get("echo"), Some(&Settings { keywords: Some(vec!["mine".into()]), install: Some(placed.mark), ..Settings::default() }));
    // Settings of another installation are not carried over by an edit.
    stored.plugins.insert("echo".into(), Settings { keywords: Some(vec!["old".into()]), install: Some("99".into()), ..Settings::default() });
    set_keywords(&fs, &plugins(), &mut stored, "echo", None).unwrap();
    assert_eq!(stored.plugins.get("echo"), Some(&Settings { keywords: None, install: Some("1".into()), ..Settings::default() }));
}

/// Review round 5: `plugins.json` with a byte that is not UTF-8 inside a keyword is not a record: decoded with the
/// byte replaced it would be one (a known record whose entry names no installation, which a start would then
/// complete and write over the file), so it is decoded strictly and refused.
#[test]
fn a_record_with_a_byte_that_is_not_utf8_is_refused() {
    let bytes: &[u8] = b"{\"v\":1,\"data\":{\"store_allowed\":false,\"plugins\":{\"echo\":{\"keywords\":[\"a\xffb\"]}}}}";
    assert!(record::decode(&String::from_utf8_lossy(bytes)).is_ok(), "replaced, it would decode");
    let fs = Fake::default();
    let file = PathBuf::from("D:/data").join(record::FILE);
    fs.create_dir_all(Path::new("D:/data")).unwrap();
    fs.write(&file, bytes).unwrap();
    assert!(matches!(read_record(&fs, &file), Ok(Err(record::DecodeError::Json(_)))));
}

// ------------------------------------------------------------------------------------------------ bounded reads

/// #61 review: a file the scan reads is read up to one byte past its limit, never whole. A `plugin.json` past
/// `MAX_MANIFEST` is a folder that does not load, as before; one at the limit is read; a mark past its limit is no
/// mark. However large the files, the scan takes no more than the limits allow.
#[test]
fn a_manifest_past_its_limit_is_not_listed_and_not_read_whole() {
    let fs = Fake::default();
    install(&fs, &plugins(), &pkg("0.1.0"), "1").unwrap();
    let big = plugins().join("big");
    put(&fs, &big, "0.1.0");
    let text = manifest::encode(&ft_plugin_core::manifest::Manifest { id: "big".into(), ..package::tests::manifest() });
    let mut huge = text.clone().into_bytes();
    huge.resize(8 << 20, b' ');
    fs.write(&big.join(manifest::FILE), &huge).unwrap();
    fs.write(&big.join(MARK), &vec![b'7'; 4 << 20]).unwrap();
    let at = plugins().join("at");
    put(&fs, &at, "0.1.0");
    let mut exact = manifest::encode(&ft_plugin_core::manifest::Manifest { id: "at".into(), ..package::tests::manifest() }).into_bytes();
    exact.resize(manifest::MAX_MANIFEST, b' ');
    fs.write(&at.join(manifest::FILE), &exact).unwrap();
    fs.taken.set(0);
    let found = scan(&fs, &plugins()).unwrap();
    assert_eq!(found.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(), ["at", "big", "echo"]);
    assert!(found[0].plugin.is_ok(), "at the limit: {:?}", found[0].plugin);
    assert_eq!(found[1].plugin, Err(manifest::Refusal::TooLong.to_string()));
    assert_eq!(found[1].mark, None, "a mark past its limit is no mark");
    assert!(found[2].plugin.is_ok());
    let most = 3 * (manifest::MAX_MANIFEST + 1) + 3 * (MAX_MARK + 1);
    assert!(fs.taken.get() <= most, "read {} bytes, at most {most}", fs.taken.get());
}

/// #61 review: `disabled.txt` past `MAX_DISABLED` cannot be read (an error, as an unreadable list: nothing is written
/// over it), and only one byte past the limit is read of it; a list at the limit is read.
#[test]
fn a_list_of_plug_ins_turned_off_past_its_limit_cannot_be_read_and_is_not_read_whole() {
    let fs = Fake::default();
    fs.create_dir_all(&plugins()).unwrap();
    let list = plugins().join(DISABLED);
    let mut at = b"echo\n".repeat(MAX_DISABLED / 5);
    at.resize(MAX_DISABLED, b'\n');
    fs.write(&list, &at).unwrap();
    assert_eq!(read_disabled(&fs, &plugins()).unwrap(), ["echo"]);
    fs.write(&list, &b"echo\n".repeat(1 << 20)).unwrap();
    fs.taken.set(0);
    assert_eq!(read_disabled(&fs, &plugins()).map_err(|e| e.kind()), Err(io::ErrorKind::InvalidData));
    assert_eq!(fs.taken.get(), MAX_DISABLED + 1);
    assert_eq!(set_disabled(&fs, &plugins(), "unit", true).map_err(|e| e.kind()), Err(io::ErrorKind::InvalidData));
    assert_eq!(fs.files.borrow()[&list].len(), 5 << 20, "nothing written over it");
}

/// #61 review: `plugins.json` past `record::MAX_FILE` cannot be read (an error, so nothing is known of the settings
/// and nothing is written over them), and only one byte past the limit is read of it.
#[test]
fn a_record_past_its_limit_cannot_be_read_and_is_not_read_whole() {
    let fs = Fake::default();
    fs.create_dir_all(Path::new("D:/data")).unwrap();
    let mut big = record::encode(&Record::default()).into_bytes();
    big.resize(16 << 20, b' ');
    fs.write(&record_file(), &big).unwrap();
    fs.taken.set(0);
    assert_eq!(read_record(&fs, &record_file()).map(|_| ()).map_err(|e| e.kind()), Err(io::ErrorKind::InvalidData));
    assert_eq!(fs.taken.get(), record::MAX_FILE + 1);
    let mut at = record::encode(&Record::default()).into_bytes();
    at.resize(record::MAX_FILE, b' ');
    fs.write(&record_file(), &at).unwrap();
    assert_eq!(read_record(&fs, &record_file()).unwrap(), Ok(Record::default()));
}

/// #61 review, round 2: a list of plug-ins turned off that would be longer than `MAX_DISABLED` once written is not
/// written (it could not be read back): 停用 is refused with the reason and the list stays as it was; a list at the
/// limit is written and read back.
#[test]
fn a_list_that_would_pass_its_limit_is_not_written() {
    let fs = Fake::default();
    let at: Vec<String> = (0..MAX_DISABLED / 64).map(|i| format!("p{i:062}")).collect();
    assert_eq!(at[0].len(), 63);
    fs.create_dir_all(&plugins()).unwrap();
    let list = plugins().join(DISABLED);
    let before: String = at[..at.len() - 1].iter().map(|id| format!("{id}\n")).collect();
    fs.write(&list, before.as_bytes()).unwrap();
    // The last one fills the list to the limit exactly.
    assert_eq!(set_disabled(&fs, &plugins(), at.last().unwrap(), true).unwrap().len(), at.len());
    assert_eq!(fs.files.borrow()[&list].len(), MAX_DISABLED);
    assert_eq!(read_disabled(&fs, &plugins()).unwrap(), at);
    // One more would pass it.
    let e = set_disabled(&fs, &plugins(), "one-more", true).unwrap_err();
    assert_eq!(e.kind(), io::ErrorKind::InvalidData);
    assert!(e.to_string().contains("not written"), "{e}");
    assert_eq!(fs.files.borrow()[&list].len(), MAX_DISABLED, "the list as it was");
    assert!(!fs.has(&plugins().join(DISABLED_TEMP)), "nothing written for it");
    assert_eq!(read_disabled(&fs, &plugins()).unwrap(), at);
}

/// #61 review, round 2: a record that would be longer than `record::MAX_FILE` once written is not written (it could
/// not be read back): the save fails with the reason, and `plugins.json` stays as it was.
#[test]
fn a_record_that_would_pass_its_limit_is_not_written() {
    let fs = Fake::default();
    fs.create_dir_all(Path::new("D:/data")).unwrap();
    let small = Record::default();
    write_record(&fs, &record_file(), &small).unwrap();
    let kept = fs.files.borrow()[&record_file()].clone();
    let words: Vec<String> = (0..8).map(|k| format!("{k}{}", "w".repeat(30))).collect();
    let entry = |i: usize| (format!("p{i:060}"), Settings { keywords: Some(words.clone()), install: Some(i.to_string()), ..Settings::default() });
    // The most entries within the limit, then one more.
    let (mut within, mut n) = (Record::default(), 0);
    while record::encode(&within).len() <= record::MAX_FILE {
        for _ in 0..200 {
            within.plugins.extend([entry(n)]);
            n += 1;
        }
    }
    while record::encode(&within).len() > record::MAX_FILE {
        n -= 1;
        within.plugins.remove(&entry(n).0);
    }
    let mut big = within.clone();
    big.plugins.extend([entry(n)]);
    let e = write_record(&fs, &record_file(), &big).unwrap_err();
    assert_eq!(e.kind(), io::ErrorKind::InvalidData);
    assert!(e.to_string().contains("not written"), "{e}");
    assert_eq!(fs.files.borrow()[&record_file()], kept, "plugins.json as it was");
    assert!(!fs.has(&record_file().with_extension("json.tmp")), "nothing written for it");
    // One entry fewer is within the limit: written and read back.
    write_record(&fs, &record_file(), &within).unwrap();
    assert_eq!(read_record(&fs, &record_file()).unwrap(), Ok(within));
}

/// #61 review: the real disk reads at most one byte past the limit it is given; a file within it whole; a file that
/// is not there is `NotFound`.
#[test]
fn the_std_fs_reads_at_most_one_byte_past_the_limit() {
    let root = std::env::temp_dir().join(format!("ft-plugin-store-read-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    std::fs::create_dir_all(&root).unwrap();
    let file = root.join(manifest::FILE);
    std::fs::write(&file, vec![b'x'; 4 << 20]).unwrap();
    assert_eq!(StdFs.read(&file, manifest::MAX_MANIFEST).unwrap().len(), manifest::MAX_MANIFEST + 1);
    std::fs::write(&file, b"{}").unwrap();
    assert_eq!(StdFs.read(&file, manifest::MAX_MANIFEST).unwrap(), b"{}");
    assert_eq!(StdFs.read(&root.join("none"), 10).map_err(|e| e.kind()), Err(io::ErrorKind::NotFound));
    let _ = std::fs::remove_dir_all(&root);
}

// ------------------------------------------------------------------------------------------------ every fault

/// What happens at one numbered file operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fault {
    /// The operation is refused (a query: cannot be answered); the program goes on.
    Fail,
    /// The process ends there: this operation and every one after it never happen.
    Crash,
}

/// `plugins.json`, in the data folder beside the plug-ins folder, as in the app.
fn record_file() -> PathBuf {
    PathBuf::from("D:/data").join(record::FILE)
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

    fn violation(&self, what: String) {
        self.violations.borrow_mut().push(format!("{what}; disk {:?}", self.disk.paths()));
    }

    /// `plugins.json` as it is on disk, read past the faults (the oracle's look).
    fn stored(&self) -> Record {
        match read_record(&self.disk, &record_file()) {
            Ok(Ok(r)) => r,
            other => panic!("plugins.json is not whole: {other:?}"),
        }
    }

    /// Everything a later phase reads or the oracle knows: the disk whole, the committed version, a removal ever.
    fn key(&self) -> String {
        let mut dirs = self.disk.dirs.borrow().clone();
        dirs.sort();
        format!("{dirs:?} {:?} {:?} {}", self.disk.files.borrow(), self.committed.get(), self.removed_ever.get())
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
        of_kind(&self.disk.dir_names(&staging()).unwrap(), "echo", Kind::Backup)
    }

    /// After every operation: the committed version is whole where a start looks for it, or, after a committed
    /// removal, nothing of the plug-in is left that a start could put back.
    fn check(&self) {
        let target = plugins().join("echo");
        let backups = self.backups();
        match self.committed.get() {
            Some(v) => {
                let whole = if self.disk.has(&target) { self.version_in(&target) == Some(v) } else { backups.first().is_some_and(|b| self.version_in(&staging().join(b)) == Some(v)) };
                if !whole {
                    self.violation(format!("(a) the committed {v} is not whole where a start looks for it"));
                }
            }
            None => {
                if self.disk.has(&target) || !backups.is_empty() {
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

    /// After a start with no fault in it: everything settled, `plugins.json` and the list as they are on disk.
    fn settled(&self, settings_before: &Settings, off_before: bool, case: &str) {
        let target = plugins().join("echo");
        match self.committed.get() {
            Some(v) if self.version_in(&target) != Some(v) => self.violation(format!("{case}: (a)/(c) {v} is not what is installed")),
            None if self.disk.has(&target) => self.violation(format!("{case}: (b) a removed plug-in came back")),
            _ => {}
        }
        if !self.disk.dir_names(&staging()).unwrap().is_empty() {
            self.violation(format!("{case}: staging not settled by a start with no fault"));
        }
        // (e) the settings follow the disk: an entry for the plug-in exactly when it is there, naming the folder's
        // mark; the keywords it had while it is the installation it was; none for another installation (after a
        // removal, or after an update that lost its version and a first install in its place).
        let stored = self.stored();
        let entry = stored.plugins.get("echo");
        let off = read_disabled(&self.disk, &plugins()).unwrap().iter().any(|i| i == "echo");
        if self.disk.has(&target) {
            let mark = self.disk.read(&target.join(MARK), usize::MAX).ok().and_then(|m| String::from_utf8(m).ok());
            let same = mark.as_deref() == Some("1");
            match entry {
                None => self.violation(format!("{case}: (e) plugins.json has no entry for the installed plug-in")),
                Some(s) if s.install != mark => self.violation(format!("{case}: (e) the entry names the installation {:?}, the folder {mark:?}", s.install)),
                Some(s) => {
                    let want = if same { settings_before.keywords.clone() } else { None };
                    if s.keywords != want {
                        self.violation(format!("{case}: (e) keywords {:?}, not {want:?}", s.keywords));
                    }
                }
            }
            if off != (same && off_before) {
                self.violation(format!("{case}: (e) turned off {off}, not {}", same && off_before));
            }
            if self.removed_ever.get() && same {
                self.violation(format!("{case}: a removed installation is back"));
            }
        } else if entry.is_some() {
            self.violation(format!("{case}: (e) settings kept for a plug-in that is not there"));
        } else if off {
            self.violation(format!("{case}: (e) a plug-in that is not there is on the list of plug-ins turned off"));
        }
    }
}

impl Fs for Faulty {
    fn exists(&self, p: &Path) -> io::Result<bool> {
        match self.gate() {
            Gate::Go => Ok(self.disk.has(p)),
            Gate::Hit(e) | Gate::Dead(e) => Err(e),
        }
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
    fn read(&self, p: &Path, max: usize) -> io::Result<Vec<u8>> {
        match self.gate() {
            Gate::Go => self.disk.read(p, max),
            Gate::Hit(e) | Gate::Dead(e) => Err(e),
        }
    }
    fn dir_names(&self, p: &Path) -> io::Result<Vec<String>> {
        match self.gate() {
            Gate::Go => self.disk.dir_names(p),
            Gate::Hit(e) | Gate::Dead(e) => Err(e),
        }
    }
    /// No step turns on it.
    fn place(&self, p: &Path) -> io::Result<String> {
        self.disk.place(p)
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

/// One run of the app after its start: the record as the start read it, each step, and `plugins.json` written
/// through the disk after each step that succeeded (a temporary file, then renamed over it).
fn run_ops(fs: &Faulty, ops: &[Op]) {
    let mut record = fs.stored();
    for (i, op) in ops.iter().enumerate() {
        if fs.crashed.get() {
            break;
        }
        let nonce = (10 * (i + 1)).to_string();
        let ok = match op {
            Op::Install(v) => install_recorded(fs, &plugins(), &mut record, &fs.packages[*v], &nonce).is_ok(),
            Op::Remove => remove_recorded(fs, &plugins(), &mut record, "echo", &nonce).is_ok(),
        };
        if ok {
            let _ = write_record(fs, &record_file(), &record);
        }
    }
}

/// A start of the app: `plugins.json` read through the disk (unknown when it cannot be: the start leaves the settings
/// alone), the start, and the record written if it changed.
fn restart(fs: &Faulty) {
    match read_record(fs, &record_file()) {
        Ok(Ok(mut record)) => {
            let started = start(fs, &plugins(), Some(&mut record));
            if !started.forgotten.is_empty() || !started.recorded.is_empty() {
                let _ = write_record(fs, &record_file(), &record);
            }
        }
        Ok(Err(e)) => fs.violation(format!("plugins.json is not whole: {e:?}")),
        Err(_) => {
            start(fs, &plugins(), None);
        }
    }
}

/// The plans of faults for one phase that all fire: none, one refusal or cut at any operation, and (with `pairs`) a
/// refusal at any operation followed by a refusal or a cut at any later one. `steps` runs the phase with a plan and
/// says how many operations it made.
fn plans(steps: impl Fn(&[(usize, Fault)]) -> usize, pairs: bool) -> Vec<Vec<(usize, Fault)>> {
    let mut out = vec![Vec::new()];
    for k in 0..steps(&[]) {
        out.push(vec![(k, Fault::Fail)]);
        out.push(vec![(k, Fault::Crash)]);
        if pairs {
            for k2 in k + 1..steps(&[(k, Fault::Fail)]) {
                out.push(vec![(k, Fault::Fail), (k2, Fault::Fail)]);
                out.push(vec![(k, Fault::Fail), (k2, Fault::Crash)]);
            }
        }
    }
    out
}

/// Every sequence of one or two steps after a start with nothing or with 0.1.0 installed (its settings changed by the
/// person, turned off): install or update, remove, then nothing, the same version again, a newer one, or a removal.
/// Every file operation is numbered, the queries among them (whether a folder is there, a folder's listing, a file
/// read: the marks, `disabled.txt`, `plugins.json`) and the writes of `plugins.json`; in the steps, every one refused
/// or cut, alone or after an earlier refusal; then a start with the same faults of its own, or none; then a start
/// with no fault. A start reads `plugins.json` through the same disk. The invariants are checked after every
/// operation, and the settled state after a start with no fault: (a) the committed version whole, never missing
/// unless a removal committed; (b) a committed removal stays; (c) a committed update is not undone; (d) no backup or
/// installed folder is ever removed in place; (e) `plugins.json` has an entry for the plug-in exactly when it is
/// there, naming the folder's mark, with the keywords it had unless it was removed in between, and the list of
/// plug-ins turned off has it exactly when it is there as the installation the person turned off.
///
/// What the steps leave decides the starts: each distinct disk (with what the oracle knows) is tried with every plan
/// of the starts once, and counted for every plan of the steps that leaves it.
#[test]
fn every_refusal_and_cut_in_install_update_and_remove_sequences_keeps_the_invariants() {
    let clock = std::time::Instant::now();
    let packages = Rc::new(vec![pkg("0.1.0"), pkg("0.2.0"), pkg("0.3.0")]);
    let changed = Settings { keywords: Some(vec!["e1".into()]), install: Some("1".into()), ..Settings::default() };
    let (mut sequences, mut step_plans, mut states, mut start_plans, mut cases) = (0usize, 0usize, 0usize, 0usize, 0usize);
    for installed in [false, true] {
        let mut base = Faulty::new(packages.clone());
        base.disk.create_dir_all(Path::new("D:/data")).unwrap();
        let before = if installed { changed.clone() } else { Settings::default() };
        if installed {
            install(&base, &plugins(), &packages[0], "1").unwrap();
            set_disabled(&base, &plugins(), "echo", true).unwrap();
            let mut stored = Record::default();
            stored.plugins.insert("echo".into(), changed.clone());
            write_record(&base, &record_file(), &stored).unwrap();
        }
        base.phase(Vec::new());
        let mut seen: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        for first in [Op::Install(1), Op::Remove] {
            for second in [None, Some(Op::Install(1)), Some(Op::Install(2)), Some(Op::Remove)] {
                sequences += 1;
                let ops: Vec<Op> = std::iter::once(first).chain(second).collect();
                let run = |plan: &[(usize, Fault)]| {
                    let mut fs = base.clone();
                    fs.phase(plan.to_vec());
                    run_ops(&fs, &ops);
                    fs
                };
                for plan in plans(|p| run(p).step.get(), true) {
                    step_plans += 1;
                    let after_steps = run(&plan);
                    assert_eq!(after_steps.fired.get(), plan.len(), "{plan:?}");
                    let case = format!("{} then {ops:?}, faults {plan:?}", if installed { "0.1.0 installed" } else { "nothing installed" });
                    {
                        let v = after_steps.violations.borrow();
                        assert!(v.is_empty(), "{case}:\n{}", v.join("\n"));
                    }
                    let key = after_steps.key();
                    if let Some(n) = seen.get(&key) {
                        cases += n;
                        continue;
                    }
                    let start_with = |start_plan: &[(usize, Fault)]| {
                        let mut fs = after_steps.clone();
                        fs.phase(start_plan.to_vec());
                        restart(&fs);
                        fs
                    };
                    let these = plans(|p| start_with(p).step.get(), true);
                    for start_plan in &these {
                        let mut fs = start_with(start_plan);
                        assert_eq!(fs.fired.get(), start_plan.len(), "{case}, {start_plan:?}");
                        let case = format!("{case}, then a start with faults {start_plan:?}");
                        if start_plan.is_empty() {
                            fs.settled(&before, installed, &format!("{case} (the first start)"));
                        }
                        fs.phase(Vec::new());
                        restart(&fs);
                        fs.settled(&before, installed, &case);
                        let v = fs.violations.borrow();
                        assert!(v.is_empty(), "{case}:\n{}", v.join("\n"));
                    }
                    states += 1;
                    start_plans += these.len();
                    cases += these.len();
                    seen.insert(key, these.len());
                }
            }
        }
    }
    eprintln!(
        "install, update and remove: {sequences} sequences, {step_plans} plans of faults in the steps leaving {states} distinct disks, {start_plans} starts with faults run on them, {cases} cases in all; every invariant held ({:.1} s)",
        clock.elapsed().as_secs_f64()
    );
    assert_eq!(sequences, 16);
    assert!(cases > 100_000, "{cases}");
}

/// The virus scanner reads a program just written, and Windows renames no folder with an open file in it.
#[cfg(windows)]
#[test]
fn a_folder_is_renamed_once_nobody_reads_a_file_in_it() {
    let dir = std::env::temp_dir().join(format!("ft-store-held-{}", std::process::id()));
    let (from, to) = (dir.join("a.new"), dir.join("a"));
    std::fs::create_dir_all(&from).unwrap();
    std::fs::write(from.join("a.exe"), b"MZ").unwrap();
    let read = std::fs::File::open(from.join("a.exe")).unwrap();
    assert!(is_held(&std::fs::rename(&from, &to).unwrap_err()));
    let reader = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        drop(read);
    });
    StdFs.rename(&from, &to).unwrap();
    reader.join().unwrap();
    // A name that is taken is not waited for.
    std::fs::create_dir_all(&from).unwrap();
    let t = Instant::now();
    assert!(StdFs.rename(&from, &to).is_err());
    assert!(t.elapsed() < HELD / 2);
    let _ = std::fs::remove_dir_all(&dir);
}
