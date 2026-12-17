//! The installer script, compiled in its test variant (`/DTEST`, see `installer/FinalTools.iss`) and run for real
//! into a temporary folder. The variant has another AppId, writes no uninstall entry, no shortcut, starts nothing,
//! looks for a window class no program uses, reads a test Run key (`HKCU\Software\FinalTools\TestRun`) and a test
//! data folder beside the install folder: nothing here touches a real install, the real uninstall entries, the real
//! startup entry or the real user data. Inno Setup must be on this machine (`FINALTOOLS_ISCC`, or its default
//! folders); without it the test fails and says so.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

/// The test Run key and its value, mirroring 04's `FinalTools` value under the real Run key.
const TEST_RUN_KEY: &str = r"HKCU\Software\FinalTools\TestRun";
const RUN_VALUE: &str = "FinalTools";

fn iscc() -> PathBuf {
    let mut candidates = Vec::new();
    if let Some(p) = std::env::var_os("FINALTOOLS_ISCC") {
        candidates.push(PathBuf::from(p));
    }
    for base in ["LOCALAPPDATA", "ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(b) = std::env::var_os(base) {
            let b = PathBuf::from(b);
            let b = if base == "LOCALAPPDATA" { b.join("Programs") } else { b };
            candidates.push(b.join("Inno Setup 7").join("ISCC.exe"));
            candidates.push(b.join("Inno Setup 6").join("ISCC.exe"));
        }
    }
    candidates.into_iter().find(|c| c.is_file()).expect(
        "Inno Setup's ISCC.exe was not found: install Inno Setup 7 (winget install --id JRSoftware.InnoSetup.7 --exact) or set FINALTOOLS_ISCC",
    )
}

/// Runs a program to its end and returns its output; panics with the output when it fails.
fn run(what: &str, cmd: &mut Command) -> String {
    let out = cmd.output().unwrap_or_else(|e| panic!("{what}: {e}"));
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "{what} failed ({:?}):\n{text}", out.status.code());
    text
}

fn reg(args: &[&str]) -> Option<String> {
    let out = Command::new("reg.exe").args(args).output().expect("reg.exe runs");
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).to_string())
}

fn set_test_run_value(command: &str) {
    reg(&["add", TEST_RUN_KEY, "/v", RUN_VALUE, "/t", "REG_SZ", "/d", command, "/f"]).expect("the test Run value is written");
}

fn test_run_value() -> Option<String> {
    reg(&["query", TEST_RUN_KEY, "/v", RUN_VALUE])
}

fn remove_test_run_key() {
    let _ = Command::new("reg.exe").args(["delete", TEST_RUN_KEY, "/f"]).output();
}

/// Setup and the uninstaller both hand the work to a second process (the loader to the real Setup, the uninstaller to a
/// copy of itself in TEMP) and may return before it ends; each writes "Log closed." as its last log line.
fn wait_log_closed(log: &Path) {
    let end = Instant::now() + Duration::from_secs(120);
    while Instant::now() < end {
        if std::fs::read_to_string(log).is_ok_and(|t| t.contains("Log closed.")) {
            return;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    panic!("{} was not closed within 120 s", log.display());
}

fn wait_gone(p: &Path) {
    let end = Instant::now() + Duration::from_secs(60);
    while p.exists() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(200));
    }
    assert!(!p.exists(), "{} is still there", p.display());
}

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
        remove_test_run_key();
    }
}

fn install(setup: &Path, app: &Path, log: &Path) {
    run(
        "setup",
        Command::new(setup).args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", &format!("/DIR={}", app.display()), &format!("/LOG={}", log.display())]),
    );
    wait_log_closed(log);
    assert!(app.join("finaltools.exe").is_file(), "the launcher was installed");
    assert!(app.join("unins000.exe").is_file(), "the uninstaller was installed");
}

fn uninstall(app: &Path, log: &Path, extra: &[&str]) {
    let unins = app.join("unins000.exe");
    let mut cmd = Command::new(&unins);
    cmd.args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", &format!("/LOG={}", log.display())]).args(extra);
    let status = cmd.status().expect("the uninstaller runs");
    if !status.success() {
        std::thread::sleep(Duration::from_secs(2));
        let text = std::fs::read_to_string(log).unwrap_or_default();
        let listing: Vec<String> = std::fs::read_dir(app).map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect()).unwrap_or_default();
        panic!("uninstall failed ({:?}); folder {listing:?}; its log:
{text}", status.code());
    }
    wait_log_closed(log);
    wait_gone(&app.join("finaltools.exe"));
}

#[test]
fn the_test_installer_installs_and_uninstalls_in_a_temporary_folder() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let version = env!("CARGO_PKG_VERSION");
    let exe = Path::new(env!("CARGO_BIN_EXE_finaltools"));
    let temp = Temp(std::env::temp_dir().join(format!("ft-installer-test-{}", std::process::id())));
    let tmp = &temp.0;
    let _ = std::fs::remove_dir_all(tmp);
    std::fs::create_dir_all(tmp).expect("the temporary folder is made");
    remove_test_run_key();

    // The script compiles in its test variant; the output name is the release's.
    let out = tmp.join("out");
    run(
        "ISCC",
        Command::new(iscc()).args([
            "/DTEST",
            &format!("/DAppVersion={version}"),
            &format!("/DExePath={}", exe.display()),
            &format!("/O{}", out.display()),
            "/Qp",
            &root.join("installer").join("FinalTools.iss").display().to_string(),
        ]),
    );
    let setup = out.join(format!("FinalTools-{version}-Setup.exe"));
    assert!(setup.is_file(), "{} was produced", setup.display());

    // Install into the temporary folder: the launcher, the licences and the uninstaller; no uninstall entry.
    let app = tmp.join("app");
    install(&setup, &app, &tmp.join("setup-1.log"));
    assert_eq!(std::fs::metadata(app.join("finaltools.exe")).unwrap().len(), std::fs::metadata(exe).unwrap().len(), "the same file");
    assert!(app.join("LICENSE-MIT").is_file() && app.join("LICENSE-APACHE").is_file(), "the licences");
    assert!(reg(&["query", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\FinalToolsTest_is1"]).is_none(), "no uninstall entry");

    // Uninstall 1: a Run value that starts another copy is kept, and the data folder is kept without /DELETEDATA.
    let data = tmp.join("testdata");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("settings.json"), b"{}").unwrap();
    let other = format!("\"{}\" --autostart", tmp.join("elsewhere").join("finaltools.exe").display());
    set_test_run_value(&other);
    uninstall(&app, &tmp.join("unins-1.log"), &[]);
    assert!(test_run_value().is_some_and(|v| v.contains("elsewhere")), "the foreign Run value is kept");
    assert!(data.join("settings.json").is_file(), "the data folder is kept by default");

    // Uninstall 2: a Run value that starts the installed copy (the path spelt in another case) is removed, and
    // /DELETEDATA=1 removes the data folder.
    install(&setup, &app, &tmp.join("setup-2.log"));
    let own = format!("\"{}\" --autostart", app.join("FINALTOOLS.EXE").display().to_string().to_uppercase());
    set_test_run_value(&own);
    uninstall(&app, &tmp.join("unins-2.log"), &["/DELETEDATA=1"]);
    assert!(test_run_value().is_none(), "the own Run value is removed");
    assert!(!data.exists(), "the data folder is removed when asked");
}
