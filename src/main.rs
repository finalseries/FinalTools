//! FinalTools launcher. `--data-dir <folder>` chooses where settings, user data and the log live; the default
//! is `%LOCALAPPDATA%\FinalTools\launcher`. `--autostart` marks a start from the system's startup entry
//! (04-preferences' REQ-410): a second start then hands over silently. An `ms-screenclip:` address, which the system
//! passes when FinalTools is its screenshot program, takes a capture. `--setup-keys <file>` writes the hotkeys in force
//! to a file for the installer and ends, `--setup-files <file> <language>` what it asks about the file search;
//! `--setup-ui <file>` is the installer's window. `--before-uninstall` has the plug-ins
//! say what they have to before the uninstaller takes anything away, and ends with 1 when FinalTools is to stay.
#![windows_subsystem = "windows"]

use std::path::PathBuf;

use ft_launcher_win::app::{run, Options, UpdateOptions};
use ft_launcher_win::sources::SourceDirs;
#[cfg(not(feature = "desktop-tests"))]
use ft_launcher_win::startup::StartupEntry;
use ft_launcher_win::storage::default_data_dir;

/// The second layer in front of the power calls; a `desktop-tests` build has no power calls to guard.
#[cfg(not(feature = "desktop-tests"))]
mod gate;
/// The power calls: in a normal build of the program only, never in a test build (03's power wall).
#[cfg(all(not(test), not(feature = "desktop-tests")))]
mod power;
/// The system's startup entry (04's REQ-410): behind the same wall, so no test build names the registry's writers.
#[cfg(all(not(test), not(feature = "desktop-tests")))]
mod autostart;

/// The power calls handed to the launcher: a normal build hands over its own; a test build of this binary has none.
#[cfg(all(not(test), not(feature = "desktop-tests")))]
const POWER: Option<fn(ft_launcher_core::session::Power) -> ft_launcher_core::session::ActionOutcome> = Some(power::run);
#[cfg(all(test, not(feature = "desktop-tests")))]
const POWER: Option<fn(ft_launcher_core::session::Power) -> ft_launcher_core::session::ActionOutcome> = None;

/// The startup entry handed to the launcher: a normal build hands over the registry's; a test build of this binary
/// has none (the library's test builds use their fake whatever is handed over).
#[cfg(all(not(test), not(feature = "desktop-tests")))]
const STARTUP: Option<&'static dyn StartupEntry> = Some(&autostart::Registry);
#[cfg(all(test, not(feature = "desktop-tests")))]
const STARTUP: Option<&'static dyn StartupEntry> = None;

/// PR B: whether this is a development build, which never installs an update on its own: a normal build asks 03's
/// gate; a test build of this binary has no gate to ask and counts as one.
#[cfg(all(not(test), not(feature = "desktop-tests")))]
fn dev_build() -> bool {
    gate::this_process().is_err()
}
#[cfg(all(test, not(feature = "desktop-tests")))]
fn dev_build() -> bool {
    true
}

/// What the command line says about the data folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum DataDirArg {
    Given(PathBuf),
    Absent,
    /// `--data-dir` with no value, an empty one, or another flag in its place: the process ends with code 5 in every
    /// build, since every later path would be relative to the working directory.
    MissingValue,
}

/// `--data-dir X` is `Given(X)` unless `X` is empty or starts with `--`, which is `MissingValue`; no flag is `Absent`.
pub(crate) fn data_dir_arg(args: &[String]) -> DataDirArg {
    let Some(i) = args.iter().position(|a| a == "--data-dir") else { return DataDirArg::Absent };
    match args.get(i + 1) {
        Some(v) if !v.is_empty() && !v.starts_with("--") => DataDirArg::Given(PathBuf::from(v)),
        _ => DataDirArg::MissingValue,
    }
}

/// Test builds only: a summon gate that refuses while its file exists.
#[cfg(feature = "desktop-tests")]
struct FileGate(PathBuf);

#[cfg(feature = "desktop-tests")]
impl ft_launcher_core::session::SummonGate for FileGate {
    fn allows_summon(&self) -> bool {
        !self.0.exists()
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (data_dir, data_dir_given) = match data_dir_arg(&args) {
        DataDirArg::Given(p) => (p, true),
        DataDirArg::Absent => (default_data_dir(), false),
        DataDirArg::MissingValue => std::process::exit(5),
    };
    // The installer's question (`installer/FinalTools.iss`): answered into a file, and nothing is started.
    if let Some(i) = args.iter().position(|a| a == "--setup-keys") {
        let told = args.get(i + 1).filter(|v| !v.is_empty()).is_some_and(|out| ft_launcher_win::app::setup_keys(&data_dir, out.as_ref()).is_ok());
        std::process::exit(if told { 0 } else { 5 });
    }
    if let Some(i) = args.iter().position(|a| a == "--setup-files") {
        let told = match (args.get(i + 1), args.get(i + 2)) {
            (Some(out), Some(language)) if !out.is_empty() => ft_launcher_win::app::setup_files(&data_dir, out.as_ref(), language).is_ok(),
            _ => false,
        };
        std::process::exit(if told { 0 } else { 5 });
    }
    // The installer's own window, drawn by the copy Setup unpacked for it: no launcher is started here.
    if let Some(i) = args.iter().position(|a| a == "--setup-ui") {
        std::process::exit(args.get(i + 1).filter(|v| !v.is_empty()).map_or(5, |request| ft_launcher_win::app::setup_ui(request.as_ref())));
    }
    if args.iter().any(|a| a == "--before-uninstall") {
        std::process::exit(if ft_launcher_win::app::before_uninstall(&data_dir) { 0 } else { 1 });
    }
    let autostart = args.iter().any(|a| a == ft_launcher_win::startup::ARG);
    let capture = args.iter().any(|a| ft_launcher_win::snip::asks(a));
    #[cfg_attr(not(feature = "desktop-tests"), allow(unused_mut))]
    let mut sources = SourceDirs::system();
    #[cfg(feature = "desktop-tests")]
    let opts = {
        // Test builds only: injected source folders (`none` turns a source off), no packaged apps, no input
        // method on the input boxes, a state file for the desktop tests, a gate they control, and smaller work
        // areas.
        use ft_launcher_core::catalog::SourceId;
        let value = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
        use ft_launcher_win::sources::Folder;
        for (name, s) in [
            ("--start-menu-user", SourceId::StartMenuUser),
            ("--start-menu-common", SourceId::StartMenuCommon),
            ("--desktop-user", SourceId::DesktopUser),
            ("--desktop-common", SourceId::DesktopCommon),
        ] {
            if let (Some(v), Some(f)) = (value(name), sources.folder_mut(s)) {
                *f = if v == "none" { Folder::Off } else { Folder::Path(PathBuf::from(v)) };
            }
        }
        if args.iter().any(|a| a == "--no-packaged") {
            sources.packaged = false;
        }
        let mut opts = Options::new(data_dir, sources);
        opts.autostart = autostart;
        opts.capture = capture;
        opts.data_dir_given = data_dir_given;
        opts.detach_input_method = args.iter().any(|a| a == "--no-ime");
        opts.state_file = value("--state-file").map(PathBuf::from);
        // The summon gate refuses while this file exists: the do-not-disturb case of WIN-204 and CW-14.
        if let Some(path) = value("--gate-file") {
            opts.gate = Box::new(FileGate(PathBuf::from(path)));
        }
        // Every work area cut to at most this many pixels, `<width>x<height>` (CM-05).
        opts.work_area = value("--work-area").and_then(|v| {
            let (w, h) = v.split_once('x')?;
            Some((w.parse().ok()?, h.parse().ok()?))
        });
        // PR B: the program's version for 关于 and the manifest. A test build is no development build to the update
        // (03's gate is not compiled into it) and no installed copy either; its server, key and clock come from a
        // file in its data folder (`update-test.txt`).
        opts.update = UpdateOptions { version: env!("CARGO_PKG_VERSION"), dev_build: false };
        opts
    };
    #[cfg(not(feature = "desktop-tests"))]
    let opts = Options {
        power: POWER,
        startup: STARTUP,
        autostart,
        capture,
        data_dir_given,
        // PR B: the program's version for 关于 and the manifest; a development build (03's gate) never installs an
        // update on its own.
        update: UpdateOptions { version: env!("CARGO_PKG_VERSION"), dev_build: dev_build() },
        ..Options::new(data_dir, sources)
    };
    std::process::exit(run(opts));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn data_dir_arg_reads_the_four_cases() {
        assert_eq!(data_dir_arg(&args(&["--data-dir", r"C:\x\data", "--no-ime"])), DataDirArg::Given(PathBuf::from(r"C:\x\data")));
        assert_eq!(data_dir_arg(&args(&["--no-ime"])), DataDirArg::Absent);
        assert_eq!(data_dir_arg(&args(&[])), DataDirArg::Absent);
        assert_eq!(data_dir_arg(&args(&["--data-dir", "--autostart"])), DataDirArg::MissingValue);
        assert_eq!(data_dir_arg(&args(&["--data-dir", ""])), DataDirArg::MissingValue);
        assert_eq!(data_dir_arg(&args(&["--data-dir"])), DataDirArg::MissingValue);
    }
}
