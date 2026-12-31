//! The installer script, compiled in its test variant (`/DTEST`, see `installer/FinalTools.iss`) and run for real
//! into a temporary folder. The variant has another AppId, writes no uninstall entry, no shortcut, starts nothing,
//! looks for a window class no program uses, reads a test Run key of this run alone
//! (`HKCU\Software\FinalTools\TestRun-<pid>`) and a test data root beside the install folder: nothing here touches a
//! real install, the real uninstall entries, the real startup entry or the real user data. The key and the folder
//! are removed at the end, after a failing run too. Inno Setup must be on this machine (`FINALTOOLS_ISCC`, or its
//! default folders); without it the test fails and says so.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The Run value's name, as 04 writes it under the real Run key.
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

/// This run's test Run key, under HKCU, and the same without the hive for the script's define.
struct TestKey {
    full: String,
    relative: String,
}

impl TestKey {
    fn new() -> TestKey {
        let relative = format!(r"Software\FinalTools\TestRun-{}", std::process::id());
        TestKey { full: format!(r"HKCU\{relative}"), relative }
    }

    fn set(&self, command: &str) {
        reg(&["add", &self.full, "/v", RUN_VALUE, "/t", "REG_SZ", "/d", command, "/f"]).expect("the test Run value is written");
    }

    fn value(&self) -> Option<String> {
        reg(&["query", &self.full, "/v", RUN_VALUE])
    }

    /// Removes this run's key, and `HKCU\Software\FinalTools` when nothing else is left under it.
    fn remove(&self) {
        let _ = Command::new("reg.exe").args(["delete", &self.full, "/f"]).output();
        let parent = r"HKCU\Software\FinalTools";
        if let Some(listing) = reg(&["query", parent, "/s"]) {
            let lines: Vec<&str> = listing.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
            if lines.len() <= 1 {
                let _ = Command::new("reg.exe").args(["delete", parent, "/f"]).output();
            }
        }
    }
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

fn log_of(log: &Path) -> String {
    std::fs::read_to_string(log).unwrap_or_default()
}

fn wait_gone(p: &Path) {
    let end = Instant::now() + Duration::from_secs(60);
    while p.exists() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(200));
    }
    assert!(!p.exists(), "{} is still there", p.display());
}

/// The temporary folder and the test key, removed when the test ends, however it ends.
struct Scratch {
    dir: PathBuf,
    key: TestKey,
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // A few tries: a log may still be open for a moment after a failing step.
        for _ in 0..10 {
            if std::fs::remove_dir_all(&self.dir).is_ok() || !self.dir.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        self.key.remove();
    }
}

/// Compiles the test variant for `version` into `out`; returns the installer's path.
fn compile(scratch: &Scratch, version: &str, exe: &Path, out: &Path) -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    // Only that it comes and goes with the others is looked at.
    let files = scratch.dir.join("the file search");
    std::fs::write(&files, version).unwrap();
    run(
        "ISCC",
        Command::new(iscc()).args([
            "/DTEST",
            &format!("/DTestRunKey={}", scratch.key.relative),
            &format!("/DAppVersion={version}"),
            &format!("/DExePath={}", exe.display()),
            &format!("/DFilesPath={}", files.display()),
            &format!("/O{}", out.display()),
            "/Qp",
            &root.join("installer").join("FinalTools.iss").display().to_string(),
        ]),
    );
    let setup = out.join(format!("FinalTools-{version}-Setup.exe"));
    assert!(setup.is_file(), "{} was produced", setup.display());
    setup
}

fn install(setup: &Path, app: &Path, log: &Path) {
    install_with(setup, app, log, &[]);
}

fn install_with(setup: &Path, app: &Path, log: &Path, extra: &[&str]) {
    run(
        "setup",
        Command::new(setup)
            .args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", &format!("/DIR={}", app.display()), &format!("/LOG={}", log.display())])
            .args(extra),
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
        panic!("uninstall failed ({:?}); its log:\n{text}", status.code());
    }
    wait_log_closed(log);
    wait_gone(&app.join("finaltools.exe"));
}

/// The folder as one made before FinalTools had a language to choose.
fn make_older(dir: &Path) {
    use std::os::windows::fs::{FileTimesExt, OpenOptionsExt};
    // FILE_WRITE_ATTRIBUTES, and FILE_FLAG_BACKUP_SEMANTICS, which opens a folder.
    let folder = std::fs::OpenOptions::new().access_mode(0x100).custom_flags(0x0200_0000).open(dir).unwrap();
    // 2026-12-20 00:00 UTC.
    let then = std::time::UNIX_EPOCH + Duration::from_secs(1_797_724_800);
    folder.set_times(std::fs::FileTimes::new().set_created(then)).unwrap();
}

/// The names in a folder, sorted.
fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir).map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect()).unwrap_or_default();
    v.sort();
    v
}

/// The data layout the uninstaller sees in the test variant: the root beside the install folder, the owned
/// `launcher` folder with a settings file in it, and a file the user put beside it.
fn lay_out_data(root: &Path) {
    std::fs::create_dir_all(root.join("launcher")).unwrap();
    std::fs::write(root.join("launcher").join("settings.json"), b"{}").unwrap();
    std::fs::write(root.join("backup.json"), b"{}").unwrap();
}

#[test]
fn the_test_installer_installs_upgrades_and_uninstalls_in_a_temporary_folder() {
    let version = env!("CARGO_PKG_VERSION");
    let exe = Path::new(env!("CARGO_BIN_EXE_finaltools"));
    let scratch = Scratch { dir: std::env::temp_dir().join(format!("ft-installer-test-{}", std::process::id())), key: TestKey::new() };
    let tmp = &scratch.dir;
    let _ = std::fs::remove_dir_all(tmp);
    std::fs::create_dir_all(tmp).expect("the temporary folder is made");
    scratch.key.remove();

    // Two installers: this version and the next patch, for the upgrade in place.
    let setup = compile(&scratch, version, exe, &tmp.join("out"));
    let mut parts: Vec<u32> = version.split('.').map(|p| p.parse().expect("MAJOR.MINOR.PATCH")).collect();
    assert_eq!(parts.len(), 3);
    parts[2] += 1;
    let next = format!("{}.{}.{}", parts[0], parts[1], parts[2]);
    let setup_next = compile(&scratch, &next, exe, &tmp.join("out-next"));

    // Install into the temporary folder: the launcher, the licence, the notice and the uninstaller; no uninstall entry.
    let app = tmp.join("app");
    install(&setup, &app, &tmp.join("setup-1.log"));
    let size = std::fs::metadata(exe).unwrap().len();
    assert_eq!(std::fs::metadata(app.join("finaltools.exe")).unwrap().len(), size, "the same file");
    assert!(app.join("LICENSE-APACHE").is_file() && app.join("NOTICE").is_file(), "the licence and the notice");
    let files = || std::fs::read_to_string(app.join("ft-files.exe")).ok();
    assert_eq!(files().as_deref(), Some(version), "the program that searches files");
    assert!(reg(&["query", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\FinalToolsTest_is1"]).is_none(), "no uninstall entry");

    // The choices for the next start: a first silent install has the default plug-ins, and pins.
    let data = tmp.join("testdata");
    let choices = data.join("launcher").join("setup-choices.txt");
    let chosen = || std::fs::read_to_string(&choices).ok().map(|t| t.lines().map(str::to_string).collect::<Vec<_>>());
    assert_eq!(chosen().as_deref(), Some(&["pins", "plugin\tvolume", "plugin\tdisplay", "plugin\tlocalsend", "plugin\ttinyimg"].map(String::from)[..]));

    // An upgrade in place: the next version over the first, into the same folder, one uninstall log.
    // The MIT text an older version left is taken away.
    std::fs::write(app.join("stale.txt"), b"not ours").unwrap();
    std::fs::write(app.join("LICENSE-MIT"), b"from an older version").unwrap();
    install(&setup_next, &app, &tmp.join("setup-upgrade.log"));
    assert_eq!(std::fs::metadata(app.join("finaltools.exe")).unwrap().len(), size, "the launcher replaced in place");
    assert_eq!(files(), Some(next.clone()));
    let after = names(&app);
    assert_eq!(after, ["LICENSE-APACHE", "NOTICE", "finaltools.exe", "ft-files.exe", "stale.txt", "unins000.dat", "unins000.exe"], "one uninstall log, nothing doubled");

    // What an earlier install left there is not a silent update's; one run by the installer's own window, as here, is
    // given what the person chose, and says how far it is.
    std::fs::write(&choices, "plugin\timagegen\r\n").unwrap();
    install(&setup_next, &app, &tmp.join("setup-again.log"));
    assert_eq!(chosen().as_deref(), Some(&["plugin\timagegen".to_string()][..]), "a silent update touches no choice");
    // Hotkeys of an install after which FinalTools was not started yet stay as the plug-ins are replaced.
    std::fs::write(&choices, "plugin\timagegen\r\nstarts\t2\r\nfiles\tusual\tdrive\r\nplugin\tpreview\r\nsummon\t196640\r\ncapture\t393281\r\ntake_back\r\n").unwrap();
    // And what of the files is to be searched, with the preview that was chosen there.
    let hotkeys = ["summon\t196640", "capture\t393281", "take_back", "files\tusual\tdrive", "plugin\tpreview"];
    // So does a language, whatever that silent run speaks itself.
    let waiting = format!("{}language\ten\r\n", std::fs::read_to_string(&choices).unwrap());
    install_with(&setup_next, &app, &tmp.join("setup-language.log"), &["/PLUGINS=tinyimg", "/LANG=zh_cn"]);
    assert_eq!(chosen().unwrap(), [&["plugin\ttinyimg"][..], &hotkeys].concat(), "none was chosen");
    std::fs::write(&choices, &waiting).unwrap();
    install_with(&setup_next, &app, &tmp.join("setup-language-waits.log"), &["/PLUGINS=tinyimg", "/LANG=zh_cn"]);
    assert_eq!(chosen().unwrap(), [&["plugin\ttinyimg", "language\ten"][..], &hotkeys].concat());
    // FinalTools takes a file with a byte order mark too.
    std::fs::write(&choices, "\u{feff}language\ten\r\nplugin\timagegen\r\n").unwrap();
    install_with(&setup_next, &app, &tmp.join("setup-language-mark.log"), &["/PLUGINS=tinyimg", "/LANG=zh_cn"]);
    assert_eq!(chosen().unwrap(), ["plugin\ttinyimg", "language\ten"], "behind the mark");
    std::fs::write(&choices, waiting.replace("language\ten\r\n", "")).unwrap();
    let told = tmp.join("told 安装.txt");
    let told_arg = format!("/TOLD={}", told.display());
    // The window reads the file all the time, which nothing it is told may be lost by.
    let log = tmp.join("setup-told.log");
    let (over, listened) = (Arc::new(AtomicBool::new(false)), told.clone());
    let listener = std::thread::spawn({
        let over = over.clone();
        move || {
            let mut reads = 0;
            while !over.load(Ordering::Relaxed) {
                reads += usize::from(std::fs::read(&listened).is_ok());
            }
            reads
        }
    });
    install_with(&setup_next, &app, &log, &["/PLUGINS=tinyimg,imagegen", &told_arg]);
    over.store(true, Ordering::Relaxed);
    assert!(listener.join().unwrap() > 0, "it was read meanwhile");
    assert!(!String::from_utf8_lossy(&std::fs::read(&log).unwrap()).contains("could not be told"), "every line was written");
    assert_eq!(chosen().unwrap(), [&["plugin\ttinyimg", "plugin\timagegen"][..], &hotkeys].concat());
    let said = std::fs::read_to_string(&told).expect("the installation said how far it is");
    assert!(said.lines().any(|l| l == "percent\t100"), "{said}");
    assert_eq!(said.lines().last(), Some(format!("app\t{}", app.display()).as_str()), "{said}");
    install_with(&setup_next, &app, &tmp.join("setup-none.log"), &["/PLUGINS="]);
    assert_eq!(chosen().unwrap(), hotkeys, "no plug-in chosen, and an update pins nothing");
    std::fs::write(&choices, "pins\r\nplugin\timagegen\r\n").unwrap();
    install_with(&setup_next, &app, &tmp.join("setup-pins.log"), &["/PLUGINS=tinyimg"]);
    assert_eq!(chosen().unwrap(), ["pins", "plugin\ttinyimg"], "a first install's pins wait for the first start");
    std::fs::write(&choices, "files\toff\tpacked\r\nno_preview\r\nplugin\timagegen\r\n").unwrap();
    install_with(&setup_next, &app, &tmp.join("setup-no-preview.log"), &["/PLUGINS="]);
    assert_eq!(chosen().unwrap(), ["files\toff\tpacked", "no_preview"], "nor is a preview that was left out");
    std::fs::write(&choices, "pins_disabled\r\nplugin\timagegen\r\n").unwrap();
    install_with(&setup_next, &app, &tmp.join("setup-unknown.log"), &["/PLUGINS=tinyimg"]);
    assert_eq!(chosen().unwrap(), ["plugin\ttinyimg"], "a line that only begins like one is none");

    // Choices that cannot be written: the files are in place, and both the exit code and `/TOLD=` say what is not.
    let before = "plugin\timagegen\r\nsummon\t196640\r\n";
    std::fs::write(&choices, before).unwrap();
    let read_only = |on: bool| {
        let mut p = std::fs::metadata(&choices).unwrap().permissions();
        p.set_readonly(on);
        std::fs::set_permissions(&choices, p).unwrap();
    };
    read_only(true);
    std::fs::remove_file(&told).unwrap();
    // It is said in the language asked for, else in the one of FinalTools' settings (04's REQ-442).
    let set = data.join("launcher").join("preferences.json");
    std::fs::write(&set, "{\r\n\t\"v\": 1,\r\n\t\"data\": { \"x\": [{ \"language\": \"en\" }], \"l\\u0061nguage\" :\r\n\t\t\"zh\\u002DCN\", \"language \": \"en\", \"y\": \"笔\\\"\" }, \"language\": \"en\" }").unwrap();
    // On an English Windows, whatever this one is.
    let failed_on = |windows: u16, n: &str, language: Option<&str>| {
        let log = tmp.join(format!("setup-unwritten-{n}.log"));
        let status = Command::new(&setup_next)
            .args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/PLUGINS=", &told_arg, &format!("/DIR={}", app.display()), &format!("/LOG={}", log.display())])
            .arg(format!("/WINDOWS={windows}"))
            .args(language)
            .status()
            .expect("setup runs");
        wait_log_closed(&log);
        assert_eq!(status.code(), Some(10));
        let said = std::fs::read_to_string(&told).unwrap();
        assert!(said.lines().any(|l| l.starts_with("app\t")), "{said}");
        std::fs::remove_file(&told).unwrap();
        said.lines().find_map(|l| l.strip_prefix("failed\t").map(str::to_string)).expect("it is said")
    };
    let failed = |n: &str, language: Option<&str>| failed_on(0x0409, n, language);
    let (english, chinese) = ("FinalTools is installed, but your choices", "文件已装好");
    let says = failed("asked", Some("/LANG=en"));
    assert!(says.starts_with(english), "{says}");
    let says = failed("set", None);
    assert!(says.starts_with(chinese), "{says}");
    // Whoever had a version with only Chinese keeps it, until FinalTools has seen to that itself; else as Windows.
    std::fs::write(&set, r#"{"v":1,"data":{"language":"system"}}"#).unwrap();
    let says = failed("windows", None);
    assert!(says.starts_with(english), "{says}");
    let says = failed_on(0x0404, "windows-chinese", None);
    assert!(says.starts_with(chinese), "{says}");
    let old_log = data.join("launcher").join("launcher.log.1");
    std::fs::write(&old_log, "1.0 update: version 0.11.0, an installed copy\n2.0 update: version 0.16.0, an installed copy\n").unwrap();
    let says = failed("before", None);
    assert!(says.starts_with(chinese), "{says}");
    let kept = data.join("launcher").join("language-kept");
    std::fs::write(&kept, "1").unwrap();
    let says = failed("kept", None);
    assert!(says.starts_with(english), "{says}");
    std::fs::remove_file(&kept).unwrap();
    std::fs::write(&old_log, "2.0 update: version 0.16.0, an installed copy\n").unwrap();
    let says = failed("later", None);
    assert!(says.starts_with(english), "{says}");
    std::fs::remove_file(&old_log).unwrap();
    make_older(&data.join("launcher"));
    let says = failed("older", None);
    assert!(says.starts_with(chinese), "{says}");
    std::fs::remove_file(&set).unwrap();
    read_only(false);
    assert_eq!(std::fs::read_to_string(&choices).unwrap(), before);

    // Uninstall 1: a Run value that starts another copy is kept; without /DELETEDATA the data stays untouched.
    lay_out_data(&data);
    let other = format!("\"{}\" --autostart", tmp.join("elsewhere").join("finaltools.exe").display());
    scratch.key.set(&other);
    // The mark that 开机启动 was switched on once goes only with the entry (04's REQ-410).
    let startup_set = data.join("launcher").join("startup-set");
    std::fs::write(&startup_set, "1").unwrap();
    uninstall(&app, &tmp.join("unins-1.log"), &[]);
    assert!(!log_of(&tmp.join("unins-1.log")).contains("plug-ins were heard"), "a silent run asks no plug-in");
    assert!(scratch.key.value().is_some_and(|v| v.contains("elsewhere")), "the foreign Run value is kept");
    assert_eq!(names(&data), ["backup.json", "launcher"], "the data root is untouched");
    assert!(data.join("launcher").join("settings.json").is_file());
    assert!(!app.join("unins000.exe").exists() && !app.join("LICENSE-APACHE").exists() && !app.join("NOTICE").exists() && files().is_none(), "the installed files are gone");
    assert!(app.join("stale.txt").is_file(), "a file the installer did not put there stays");
    assert!(startup_set.is_file(), "no entry of this copy was removed, so the mark stays");
    std::fs::remove_dir_all(&app).unwrap();

    // The own entry goes, the data stays: the mark goes too, so a later install switches 开机启动 on again.
    // In a folder with a Chinese name, as of a person whose Windows name is one: the entry's path is read in characters.
    let named = app.with_file_name("应用 程序");
    install(&setup, &named, &tmp.join("setup-startup.log"));
    scratch.key.set(&format!("\"{}\" --autostart", named.join("finaltools.exe").display()));
    uninstall(&named, &tmp.join("unins-startup.log"), &[]);
    assert!(scratch.key.value().is_none() && !startup_set.exists(), "the entry and its mark are removed");
    assert!(data.join("launcher").join("settings.json").is_file(), "the data stays");
    let _ = std::fs::remove_dir_all(&named);

    // Uninstall 2: a Run value that starts the installed copy (the path spelt in another case) is removed, and
    // /DELETEDATA=1 removes exactly the owned folder: the user's file beside it and the root stay.
    install(&setup, &app, &tmp.join("setup-2.log"));
    let own = format!("\"{}\" --autostart", app.join("FINALTOOLS.EXE").display().to_string().to_uppercase());
    scratch.key.set(&own);
    uninstall(&app, &tmp.join("unins-2.log"), &["/DELETEDATA=1", "/HEARPLUGINS=1"]);
    assert!(log_of(&tmp.join("unins-2.log")).contains("the plug-ins were heard: 0"), "none has anything to say");
    assert!(scratch.key.value().is_none(), "the own Run value is removed");
    assert_eq!(names(&data), ["backup.json"], "the owned folder is gone, the user's file stays");

    // Uninstall 3: with nothing but the owned folder under the root, the root goes too.
    install(&setup, &app, &tmp.join("setup-3.log"));
    std::fs::remove_file(data.join("backup.json")).unwrap();
    std::fs::create_dir_all(data.join("launcher")).unwrap();
    std::fs::write(data.join("launcher").join("launcher.log"), b"").unwrap();
    uninstall(&app, &tmp.join("unins-3.log"), &["/DELETEDATA=1"]);
    assert!(!data.exists(), "the empty data root is removed");
    assert!(!app.join("finaltools.exe").exists());

    // A plug-in is to stay: the launcher asked says so with 1, as this program of Windows' does for an argument it does not know.
    // Nothing is taken away, and the next uninstall that does not ask takes all of it.
    let stays = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join(r"System32\whoami.exe");
    let setup_stays = compile(&scratch, version, &stays, &tmp.join("out-stays"));
    install(&setup_stays, &app, &tmp.join("setup-stays.log"));
    scratch.key.set(&own);
    let (before, log) = (names(&app), tmp.join("unins-stays.log"));
    let _ = Command::new(app.join("unins000.exe")).args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/DELETEDATA=1", "/HEARPLUGINS=1", &format!("/LOG={}", log.display())]).status().expect("the uninstaller runs");
    wait_log_closed(&log);
    assert!(log_of(&log).contains("a plug-in is to stay"), "{}", log_of(&log));
    assert_eq!(names(&app), before, "every file is where it was");
    assert!(scratch.key.value().is_some() && data.join("launcher").is_dir(), "so are the Run value and the data");
    uninstall(&app, &tmp.join("unins-4.log"), &["/DELETEDATA=1"]);
}
