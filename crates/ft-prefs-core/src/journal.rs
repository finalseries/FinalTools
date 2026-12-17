//! The roll-forward journal that makes an import, or a restore, all or nothing (SAFE-405): after a failure, a power
//! cut or the program being ended, the settings and command data are wholly the old or wholly the new.
//!
//! One run, over a [`Disk`] (the data folder):
//! 1. Each file's new text is written to `<file>.import-tmp` and forced to disk.
//! 2. `import.pending`, naming the files and the startup entry's new state, is written to its own temporary file,
//!    forced, and renamed into place. **This is the commit point.**
//! 3. Each temporary file is renamed over its file, the rename forced to disk before the next.
//! 4. The startup entry is set (D2).
//! 5. The manifest is removed.
//!
//! Before anything is loaded at start, [`recover_files`] finishes a manifest it finds (step 3 for every temporary
//! file still there) and removes temporary files no manifest names. Every step can be repeated. A manifest that holds
//! a startup state stays until [`finish`] has set the entry, which needs the app's startup seam.

use std::io;

use serde::{Deserialize, Serialize};

/// The manifest, in the data folder.
pub const MANIFEST: &str = "import.pending";
/// The manifest's own temporary name.
pub const MANIFEST_TMP: &str = "import.pending.tmp";
/// Appended to a file's name for its new text.
pub const TMP_SUFFIX: &str = ".import-tmp";

/// The data folder, as the journal uses it. Names are plain file names in the folder.
pub trait Disk {
    /// Writes `name` whole and forces it to disk before returning. Only temporary names are written this way.
    fn write_synced(&mut self, name: &str, bytes: &[u8]) -> io::Result<()>;
    /// Renames `from` over `to` in one step, replacing `to`, and returns once the rename is on disk.
    fn replace(&mut self, from: &str, to: &str) -> io::Result<()>;
    /// The file's bytes; `None` when it does not exist.
    fn read(&self, name: &str) -> io::Result<Option<Vec<u8>>>;
    /// Removes `name`; a missing file is not an error.
    fn remove(&mut self, name: &str) -> io::Result<()>;
    /// The names of the files in the folder.
    fn list(&self) -> io::Result<Vec<String>>;
}

/// What one run writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    /// Each file's name and its new text.
    pub files: Vec<(String, String)>,
    /// The startup entry's new state; `None` leaves it alone.
    pub autostart: Option<bool>,
}

#[derive(Serialize, Deserialize)]
struct Manifest {
    files: Vec<String>,
    autostart: Option<bool>,
}

fn tmp(name: &str) -> String {
    format!("{name}{TMP_SUFFIX}")
}

/// What a committed run did after the commit point.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Committed {
    /// Every file was renamed into place. When not, the manifest stays and the next start finishes the renames.
    pub renamed: bool,
    /// The startup entry was set as planned: `None` when the plan leaves it alone or the renames did not finish.
    pub autostart: Option<bool>,
}

/// Runs `plan`. `Err` means the commit point was not reached: nothing changed, and the temporary files written are
/// removed as far as possible. `set_autostart` sets the startup entry and says whether it succeeded.
pub fn run(disk: &mut dyn Disk, plan: &Plan, set_autostart: &mut dyn FnMut(bool) -> bool) -> io::Result<Committed> {
    if disk.read(MANIFEST)?.is_some() {
        return Err(io::Error::other("an earlier import is not finished"));
    }
    let prepared = (|| {
        for (name, text) in &plan.files {
            disk.write_synced(&tmp(name), text.as_bytes())?;
        }
        let manifest = Manifest { files: plan.files.iter().map(|(n, _)| n.clone()).collect(), autostart: plan.autostart };
        let text = serde_json::to_string(&manifest).expect("plain data serializes");
        disk.write_synced(MANIFEST_TMP, text.as_bytes())?;
        disk.replace(MANIFEST_TMP, MANIFEST)
    })();
    if let Err(e) = prepared {
        for (name, _) in &plan.files {
            let _ = disk.remove(&tmp(name));
        }
        let _ = disk.remove(MANIFEST_TMP);
        return Err(e);
    }
    // Committed: from here on the new state is the one a restart finishes.
    let renamed = roll(disk, &plan.files.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>()).is_ok();
    if !renamed {
        return Ok(Committed { renamed, autostart: None });
    }
    let autostart = plan.autostart.and_then(|on| set_autostart(on).then_some(on));
    let _ = disk.remove(MANIFEST);
    Ok(Committed { renamed, autostart })
}

/// Step 3: every temporary file still there renamed over its file.
fn roll(disk: &mut dyn Disk, files: &[String]) -> io::Result<()> {
    for name in files {
        if disk.read(&tmp(name))?.is_some() {
            disk.replace(&tmp(name), name)?;
        }
    }
    Ok(())
}

/// What [`recover_files`] found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Recovered {
    /// No manifest: temporary files left by a run that never committed were removed.
    Nothing,
    /// A committed run was finished: these files hold its texts now.
    Finished { files: Vec<String> },
    /// The files were finished; the startup entry still waits for [`finish`], and the manifest stays until then.
    AutostartWaits { files: Vec<String>, on: bool },
    /// A manifest that cannot be read: written by nothing this program does. It and every temporary file are removed,
    /// and the files are left as they are.
    Unreadable,
}

/// At start, before any file is loaded.
pub fn recover_files(disk: &mut dyn Disk) -> io::Result<Recovered> {
    let manifest = disk.read(MANIFEST)?;
    let parsed = manifest.as_deref().map(|b| serde_json::from_slice::<Manifest>(b).ok());
    let result = match parsed {
        None => Recovered::Nothing,
        Some(None) => Recovered::Unreadable,
        Some(Some(m)) => {
            roll(disk, &m.files)?;
            match m.autostart {
                Some(on) => return Ok(Recovered::AutostartWaits { files: m.files, on }),
                None => {
                    disk.remove(MANIFEST)?;
                    Recovered::Finished { files: m.files }
                }
            }
        }
    };
    // Whatever temporary file is left belongs to a run that never committed, or was finished above.
    for name in disk.list()? {
        if name.ends_with(TMP_SUFFIX) || name == MANIFEST_TMP {
            disk.remove(&name)?;
        }
    }
    if result == Recovered::Unreadable {
        disk.remove(MANIFEST)?;
    }
    Ok(result)
}

/// Sets the startup entry a recovered manifest waits for, then removes the manifest. `None` when nothing waited;
/// otherwise whether the entry was set. The manifest is removed either way, so a refused entry is not tried at every
/// start.
pub fn finish(disk: &mut dyn Disk, set_autostart: &mut dyn FnMut(bool) -> bool) -> io::Result<Option<bool>> {
    let Some(bytes) = disk.read(MANIFEST)? else { return Ok(None) };
    let Ok(m) = serde_json::from_slice::<Manifest>(&bytes) else {
        disk.remove(MANIFEST)?;
        return Ok(None);
    };
    roll(disk, &m.files)?;
    let set = m.autostart.map(&mut *set_autostart);
    disk.remove(MANIFEST)?;
    Ok(set)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::cell::Cell;
    use std::collections::BTreeMap;
    use std::rc::Rc;

    /// A data folder in memory that loses power after a given number of steps: from then on every step fails and
    /// changes nothing. A write cut by the loss leaves half its bytes, as a real one may.
    #[derive(Clone, Default)]
    pub(crate) struct MemDisk {
        pub(crate) files: BTreeMap<String, Vec<u8>>,
        /// Steps left before the power goes; `None` never.
        budget: Option<Rc<Cell<usize>>>,
        /// The last write before the power goes is cut half-way; otherwise it completes.
        tear: bool,
    }

    impl MemDisk {
        fn with_budget(files: BTreeMap<String, Vec<u8>>, steps: usize, tear: bool) -> MemDisk {
            MemDisk { files, budget: Some(Rc::new(Cell::new(steps))), tear }
        }

        fn working(files: BTreeMap<String, Vec<u8>>) -> MemDisk {
            MemDisk { files, budget: None, tear: false }
        }

        /// Takes one step; `false` once the power is gone.
        fn step(&self) -> bool {
            match &self.budget {
                None => true,
                Some(b) if b.get() == 0 => false,
                Some(b) => {
                    b.set(b.get() - 1);
                    true
                }
            }
        }

        fn out(&self) -> bool {
            self.budget.as_ref().is_some_and(|b| b.get() == 0)
        }
    }

    fn cut() -> io::Error {
        io::Error::other("power cut")
    }

    impl Disk for MemDisk {
        fn write_synced(&mut self, name: &str, bytes: &[u8]) -> io::Result<()> {
            if !self.step() {
                return Err(cut());
            }
            if self.out() && self.tear {
                // The step that used the last of the power: the write is cut half-way.
                self.files.insert(name.to_string(), bytes[..bytes.len() / 2].to_vec());
                return Err(cut());
            }
            self.files.insert(name.to_string(), bytes.to_vec());
            Ok(())
        }

        fn replace(&mut self, from: &str, to: &str) -> io::Result<()> {
            if !self.step() {
                return Err(cut());
            }
            let b = self.files.remove(from).ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
            self.files.insert(to.to_string(), b);
            Ok(())
        }

        fn read(&self, name: &str) -> io::Result<Option<Vec<u8>>> {
            if self.out() {
                return Err(cut());
            }
            Ok(self.files.get(name).cloned())
        }

        fn remove(&mut self, name: &str) -> io::Result<()> {
            if !self.step() {
                return Err(cut());
            }
            self.files.remove(name);
            Ok(())
        }

        fn list(&self) -> io::Result<Vec<String>> {
            if self.out() {
                return Err(cut());
            }
            Ok(self.files.keys().cloned().collect())
        }
    }

    const NAMES: [&str; 5] = ["settings.json", "clipboard.json", "actions.json", "preferences.json", "userdata.json"];

    fn folder(tag: &str) -> BTreeMap<String, Vec<u8>> {
        let mut f: BTreeMap<String, Vec<u8>> = NAMES.iter().map(|n| (n.to_string(), format!("{tag} {n}").into_bytes())).collect();
        f.insert("history.db".to_string(), b"not touched".to_vec());
        f
    }

    fn plan(autostart: Option<bool>) -> Plan {
        Plan { files: NAMES.iter().map(|n| (n.to_string(), format!("new {n}"))).collect(), autostart }
    }

    /// The folder holds wholly the old or wholly the new, and nothing of the journal's.
    fn whole(files: &BTreeMap<String, Vec<u8>>) -> &'static str {
        let old = folder("old");
        let new = folder("new");
        if *files == old {
            "old"
        } else if *files == new {
            "new"
        } else {
            panic!("neither old nor new: {:?}", files.iter().map(|(k, v)| (k, String::from_utf8_lossy(v))).collect::<Vec<_>>())
        }
    }

    /// Recovery as the next start runs it: the files, then the startup entry once the app has its seam.
    fn restart(disk: &mut MemDisk, entry: &mut Option<bool>) {
        recover_files(disk).expect("recovery on a working disk");
        finish(disk, &mut |on| {
            *entry = Some(on);
            true
        })
        .expect("finish on a working disk");
    }

    /// SAFE-405: the run stopped after each of its steps (the last write cut half-way or not), then the program
    /// started again: the files are wholly the old or wholly the new, and the startup entry is new exactly when the
    /// files are.
    #[test]
    fn stopped_after_each_step_then_reopened() {
        let mut full = MemDisk::working(folder("old"));
        let mut set = 0;
        run(&mut full, &plan(Some(true)), &mut |_| {
            set += 1;
            true
        })
        .unwrap();
        assert_eq!(whole(&full.files), "new");
        assert_eq!(set, 1);
        let mut seen = BTreeMap::new();
        for tear in [false, true] {
            for steps in 0..20 {
                let mut disk = MemDisk::with_budget(folder("old"), steps, tear);
                let mut entry: Option<bool> = None;
                let _ = run(&mut disk, &plan(Some(true)), &mut |on| {
                    entry = Some(on);
                    true
                });
                let mut after = MemDisk::working(disk.files.clone());
                restart(&mut after, &mut entry);
                let state = whole(&after.files);
                assert_eq!(entry == Some(true), state == "new", "steps {steps}, tear {tear}: the entry follows the files");
                *seen.entry(state).or_insert(0) += 1;
                // Every step can be repeated: a second start changes nothing.
                let before = after.files.clone();
                restart(&mut after, &mut entry);
                assert_eq!(after.files, before, "steps {steps}");
            }
        }
        assert!(seen.get("old").copied().unwrap_or(0) > 0 && seen.get("new").copied().unwrap_or(0) > 0, "{seen:?}");
    }

    /// The recovery itself stopped after each of its steps, then run again: still all or nothing.
    #[test]
    fn recovery_stopped_after_each_step() {
        for cut_run in 0..(NAMES.len() * 2 + 3) {
            let mut disk = MemDisk::with_budget(folder("old"), cut_run, true);
            let _ = run(&mut disk, &plan(None), &mut |_| true);
            for cut_recovery in 0..20 {
                let mut again = MemDisk::with_budget(disk.files.clone(), cut_recovery, false);
                let _ = recover_files(&mut again);
                let mut last = MemDisk::working(again.files.clone());
                let mut entry = None;
                restart(&mut last, &mut entry);
                whole(&last.files);
                assert_eq!(entry, None, "this plan leaves the entry alone");
            }
        }
    }

    #[test]
    fn a_run_that_fails_before_its_commit_changes_nothing() {
        for steps in 0..(NAMES.len() + 2) {
            let mut disk = MemDisk::with_budget(folder("old"), steps, true);
            assert!(run(&mut disk, &plan(Some(false)), &mut |_| panic!("not committed")).is_err(), "{steps}");
            let mut after = MemDisk::working(disk.files.clone());
            assert_eq!(recover_files(&mut after).unwrap(), Recovered::Nothing);
            assert_eq!(whole(&after.files), "old");
        }
    }

    #[test]
    fn a_refused_entry_is_reported_and_the_files_stand() {
        let mut disk = MemDisk::working(folder("old"));
        let c = run(&mut disk, &plan(Some(true)), &mut |_| false).unwrap();
        assert_eq!(c, Committed { renamed: true, autostart: None });
        assert_eq!(whole(&disk.files), "new");
        let c = run(&mut MemDisk::working(folder("old")), &plan(None), &mut |_| panic!("left alone")).unwrap();
        assert_eq!(c, Committed { renamed: true, autostart: None });
        let c = run(&mut MemDisk::working(folder("old")), &plan(Some(false)), &mut |_| true).unwrap();
        assert_eq!(c, Committed { renamed: true, autostart: Some(false) });
    }

    #[test]
    fn a_manifest_waiting_for_its_entry() {
        let mut files = folder("old");
        for n in NAMES {
            files.insert(tmp(n), format!("new {n}").into_bytes());
        }
        files.insert(MANIFEST.to_string(), br#"{"files":["settings.json","clipboard.json","actions.json","preferences.json","userdata.json"],"autostart":false}"#.to_vec());
        let mut disk = MemDisk::working(files);
        let r = recover_files(&mut disk).unwrap();
        assert_eq!(r, Recovered::AutostartWaits { files: NAMES.map(String::from).to_vec(), on: false });
        assert!(disk.files.contains_key(MANIFEST), "kept until the entry is set");
        assert!(run(&mut disk, &plan(None), &mut |_| true).is_err(), "no second run meanwhile");
        assert_eq!(finish(&mut disk, &mut |on| !on).unwrap(), Some(true));
        assert_eq!(whole(&disk.files), "new");
        assert_eq!(finish(&mut disk, &mut |_| panic!("nothing waits")).unwrap(), None);
    }

    #[test]
    fn orphans_and_a_broken_manifest() {
        let mut files = folder("old");
        files.insert(tmp("settings.json"), b"half".to_vec());
        files.insert(MANIFEST_TMP.to_string(), b"{".to_vec());
        let mut disk = MemDisk::working(files);
        assert_eq!(recover_files(&mut disk).unwrap(), Recovered::Nothing);
        assert_eq!(whole(&disk.files), "old");
        let mut files = folder("old");
        files.insert(tmp("settings.json"), b"new".to_vec());
        files.insert(MANIFEST.to_string(), b"garbage".to_vec());
        let mut disk = MemDisk::working(files);
        assert_eq!(recover_files(&mut disk).unwrap(), Recovered::Unreadable);
        assert_eq!(whole(&disk.files), "old");
    }
}
