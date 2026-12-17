//! PR B: the command line the update starts a downloaded installer with (`ft_update_core::installer::args`) runs
//! the installer's test variant (`/DTEST`, see `installer/FinalTools.iss` and `tests/installer.rs`) silently into a
//! temporary folder and writes its log where the update looks for it. The variant writes no uninstall entry, no
//! shortcut and starts nothing; the test passes `/DIR` so the install goes to the temporary folder and names a test
//! Run key of this run alone, which it never creates. The folder is removed at the end, after a failing run too.
//! Inno Setup must be on this machine (`FINALTOOLS_ISCC`, or its default folders); without it the test fails and
//! says so.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use ft_launcher_win::app::update_core::installer;

fn iscc() -> PathBuf {
    let mut candidates = Vec::new();
    if let Some(p) = std::env::var_os("FINALTOOLS_ISCC") {
        candidates.push(PathBuf::from(p));
    }
    for var in ["LOCALAPPDATA", "ProgramFiles(x86)", "ProgramFiles"] {
        if let Some(base) = std::env::var_os(var) {
            let b = if var == "LOCALAPPDATA" { Path::new(&base).join("Programs") } else { PathBuf::from(&base) };
            candidates.push(b.join("Inno Setup 7").join("ISCC.exe"));
            candidates.push(b.join("Inno Setup 6").join("ISCC.exe"));
        }
    }
    candidates.into_iter().find(|p| p.is_file()).expect(
        "Inno Setup's ISCC.exe was not found: install Inno Setup 7 (winget install --id JRSoftware.InnoSetup.7 --exact) or set FINALTOOLS_ISCC",
    )
}

fn run(what: &str, cmd: &mut Command) {
    let out = cmd.output().unwrap_or_else(|e| panic!("{what}: could not run ({e})"));
    assert!(out.status.success(), "{what} failed ({:?}):\n{}\n{}", out.status.code(), String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}

/// Waits until `log` can be opened for writing, which the installer holds until it ends.
fn wait_log_closed(log: &Path) {
    let end = Instant::now() + Duration::from_secs(30);
    while Instant::now() < end {
        if std::fs::OpenOptions::new().append(true).open(log).is_ok() {
            return;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        for _ in 0..10 {
            if std::fs::remove_dir_all(&self.0).is_ok() || !self.0.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    }
}

#[test]
fn the_update_s_silent_command_line_installs_and_logs() {
    let version = env!("CARGO_PKG_VERSION");
    let exe = Path::new(env!("CARGO_BIN_EXE_finaltools"));
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let scratch = Scratch(std::env::temp_dir().join(format!("ft-update-install-test-{}", std::process::id())));
    let tmp = &scratch.0;
    let _ = std::fs::remove_dir_all(tmp);
    std::fs::create_dir_all(tmp).expect("the temporary folder is made");

    let out = tmp.join("out");
    run(
        "ISCC",
        Command::new(iscc()).args([
            "/DTEST",
            &format!("/DTestRunKey=Software\\FinalTools\\TestRun-update-{}", std::process::id()),
            &format!("/DAppVersion={version}"),
            &format!("/DExePath={}", exe.display()),
            &format!("/O{}", out.display()),
            "/Qp",
            &root.join("installer").join("FinalTools.iss").display().to_string(),
        ]),
    );
    let setup = out.join(format!("FinalTools-{version}-Setup.exe"));
    assert!(setup.is_file(), "{} was produced", setup.display());

    // The update's own arguments, with the log under a data folder's `updates`, as the app passes it; `/DIR` keeps
    // the test out of the real program folder.
    let data = tmp.join("data");
    let log = installer::log_file(&data);
    std::fs::create_dir_all(installer::folder(&data)).unwrap();
    let app = tmp.join("app");
    let args = installer::args(&log);
    assert_eq!(&args[..3], &installer::SILENT.map(String::from));
    run("the installer with the update's command line", Command::new(&setup).args(&args).arg(format!("/DIR={}", app.display())));
    wait_log_closed(&log);
    assert!(app.join("finaltools.exe").is_file(), "the launcher was installed");
    assert_eq!(std::fs::metadata(app.join("finaltools.exe")).unwrap().len(), std::fs::metadata(exe).unwrap().len(), "the same file");
    let text = std::fs::read(&log).expect("the log the update names was written");
    assert!(!text.is_empty(), "the log has content");
    let names: Vec<String> = std::fs::read_dir(installer::folder(&data)).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
    assert_eq!(names, [installer::LOG], "the log alone in the updates folder");

    // Silent uninstall, so nothing of the install stays.
    let unins = app.join("unins000.exe");
    assert!(unins.is_file());
    run("the uninstaller", Command::new(&unins).args(installer::SILENT).arg(format!("/LOG={}", tmp.join("unins.log").display())));
    let end = Instant::now() + Duration::from_secs(30);
    while app.join("finaltools.exe").exists() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(200));
    }
    assert!(!app.join("finaltools.exe").exists(), "the installed launcher is gone");
}
