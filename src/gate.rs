//! The second layer in front of the power calls (03's REQ-312 to REQ-314). The wall is that no test build contains
//! them: `src/power.rs` is compiled into a normal build of the program only. This layer covers what the wall
//! cannot: a normally built program started from where cargo put it, or by cargo. Such a copy is a development
//! build and refuses every power action. A copy moved to a folder of its own passes, which is how the operator
//! checks the calls by hand.

use std::path::Path;

/// Why this copy of the program does not run power actions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// The program's own path could not be resolved.
    Unresolved,
    /// The program's path is not absolute.
    Relative,
    /// Cargo's variables are set: cargo started it.
    CargoVariables,
    /// A folder above it, or its own, holds cargo's signed `CACHEDIR.TAG`, as cargo's `target` folder does.
    CacheFolder,
    /// It lies in a cargo profile folder, or in that folder's `deps`, `examples` or `build`.
    BuildFolder,
    /// Its own folder could not be looked at well enough to tell.
    Doubt,
}

impl Refusal {
    /// For the log: why, without any path.
    pub(crate) fn reason(self) -> &'static str {
        match self {
            Refusal::Unresolved => "its own path could not be resolved",
            Refusal::Relative => "its own path is not absolute",
            Refusal::CargoVariables => "cargo's variables are set",
            Refusal::CacheFolder => "a folder above it is tagged as a build cache",
            Refusal::BuildFolder => "it lies in a cargo build folder",
            Refusal::Doubt => "its own folder could not be looked at",
        }
    }
}

/// What a look at one path told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Seen {
    Yes,
    No,
    /// The path could not be looked at.
    Unknown,
}

impl Seen {
    fn all(seen: &[Seen]) -> Seen {
        if seen.contains(&Seen::No) {
            Seen::No
        } else if seen.contains(&Seen::Unknown) {
            Seen::Unknown
        } else {
            Seen::Yes
        }
    }

    fn any(seen: &[Seen]) -> Seen {
        if seen.contains(&Seen::Yes) {
            Seen::Yes
        } else if seen.contains(&Seen::Unknown) {
            Seen::Unknown
        } else {
            Seen::No
        }
    }
}

/// What a path is, as far as the gate asks: a real folder, a real file, or neither (missing, a link, anything else).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Look {
    Folder,
    File,
    Neither,
    /// The path could not be looked at.
    Unknown,
}

impl Look {
    fn is(self, want: Look) -> Seen {
        match self {
            Look::Unknown => Seen::Unknown,
            l if l == want => Seen::Yes,
            _ => Seen::No,
        }
    }
}

/// How cargo's `CACHEDIR.TAG` begins: a file of that name without it is not cargo's.
const CACHE_SIGNATURE: &[u8] = b"Signature: 8a477f597d28d172789f06886806bc55";

/// Whether a file that begins with `head` is cargo's cache tag.
fn signed(head: &[u8]) -> bool {
    head.starts_with(CACHE_SIGNATURE)
}

/// Whether a program at `exe` (its real path: links and junctions resolved) may run power actions. `look` says what a
/// path is; `tag` whether it is a file that begins with cargo's cache signature; `cargo_variables` whether `CARGO` or
/// `CARGO_MANIFEST_DIR` is set.
///
/// The folders asked about are where cargo puts a program: a profile folder itself, its `deps` and `examples`, and
/// its `build\<package>-<hash>` or `build\<package>\<hash>\out`. A doubt about the program's own folder refuses; one
/// about a folder above it does not.
pub(crate) fn may_power(exe: &Path, look: impl Fn(&Path) -> Look, tag: impl Fn(&Path) -> Seen, cargo_variables: bool) -> Result<(), Refusal> {
    if cargo_variables {
        return Err(Refusal::CargoVariables);
    }
    if !exe.is_absolute() {
        return Err(Refusal::Relative);
    }
    let folder = exe.parent().ok_or(Refusal::Relative)?;
    for profile in profile_folders(folder) {
        match is_profile(profile, &look) {
            Seen::Yes => return Err(Refusal::BuildFolder),
            Seen::Unknown if profile == folder => return Err(Refusal::Doubt),
            _ => {}
        }
    }
    for above in folder.ancestors() {
        match tag(&above.join("CACHEDIR.TAG")) {
            Seen::Yes => return Err(Refusal::CacheFolder),
            Seen::Unknown if above == folder => return Err(Refusal::Doubt),
            _ => {}
        }
    }
    Ok(())
}

/// Whether `folder` is a cargo profile folder (`target\debug`, `target\release`, a custom profile's), as cargo lays
/// one out whatever the package builds. Older cargo keeps the compiled crates in a real `deps` folder and its records
/// in a real `.fingerprint` folder; newer cargo keeps both under a real `build` folder, beside the `.cargo-lock` file
/// it locks the folder with. Any one of these names alone is common, so each layout asks for two.
fn is_profile(folder: &Path, look: impl Fn(&Path) -> Look) -> Seen {
    let at = |name: &str, want: Look| look(&folder.join(name)).is(want);
    let older = Seen::all(&[at("deps", Look::Folder), at(".fingerprint", Look::Folder)]);
    let newer = Seen::all(&[at("build", Look::Folder), at(".cargo-lock", Look::File)]);
    Seen::any(&[older, newer])
}

/// The folders that would be a cargo profile folder if the program at `folder` were cargo's: `folder` itself; the one
/// above when `folder` is `deps` or `examples`; the one above `build` when `build` is one, two or three folders up
/// (`build\<package>-<hash>`, `build\<package>\<hash>\out`).
fn profile_folders(folder: &Path) -> Vec<&Path> {
    let named = |p: &Path, n: &str| p.file_name().and_then(|f| f.to_str()).is_some_and(|f| f.eq_ignore_ascii_case(n));
    let mut out = vec![folder];
    if named(folder, "deps") || named(folder, "examples") {
        out.extend(folder.parent());
    }
    for up in folder.ancestors().skip(1).take(3) {
        if named(up, "build") {
            out.extend(up.parent());
        }
    }
    out
}

/// [`may_power`] for this process. A path that cannot be looked at is [`Seen::Unknown`].
#[cfg(not(test))]
pub(crate) fn this_process() -> Result<(), Refusal> {
    let cargo_variables = ["CARGO", "CARGO_MANIFEST_DIR"].iter().any(|v| std::env::var_os(v).is_some());
    let exe = std::env::current_exe().and_then(std::fs::canonicalize).map_err(|_| Refusal::Unresolved)?;
    may_power(&exe, look, cache_tag, cargo_variables)
}

#[cfg(not(test))]
fn looked(p: &Path) -> Result<Option<std::fs::Metadata>, ()> {
    match std::fs::symlink_metadata(p) {
        Ok(m) => Ok(Some(m)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(()),
    }
}

#[cfg(not(test))]
fn look(p: &Path) -> Look {
    match looked(p) {
        Ok(Some(m)) if m.file_type().is_symlink() => Look::Neither,
        Ok(Some(m)) if m.is_dir() => Look::Folder,
        Ok(Some(m)) if m.is_file() => Look::File,
        Ok(_) => Look::Neither,
        Err(()) => Look::Unknown,
    }
}

#[cfg(not(test))]
fn cache_tag(p: &Path) -> Seen {
    use std::io::Read;
    match looked(p) {
        Ok(Some(m)) if m.is_file() => {
            let mut head = Vec::new();
            match std::fs::File::open(p).and_then(|f| f.take(CACHE_SIGNATURE.len() as u64).read_to_end(&mut head)) {
                Ok(_) if signed(&head) => Seen::Yes,
                Ok(_) => Seen::No,
                Err(_) => Seen::Unknown,
            }
        }
        Ok(_) => Seen::No,
        Err(()) => Seen::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::path::{Path, PathBuf};

    use super::{may_power, signed, Look, Refusal, Seen};

    #[cfg(not(feature = "desktop-tests"))]
    #[test]
    fn screenshot_test_actions_are_absent_from_regular_builds() {
        assert!(ft_launcher_win::app::SHOT_TEST_ACTIONS.is_empty());
    }

    /// A disk: real folders, real files, signed cache tags, and paths that cannot be looked at. Anything else is not
    /// there, or is there as something else (a file named like a folder, an unsigned tag).
    #[derive(Default)]
    struct Disk {
        dirs: HashSet<PathBuf>,
        files: HashSet<PathBuf>,
        tags: HashSet<PathBuf>,
        unknown: HashSet<PathBuf>,
    }

    fn disk(dirs: &[&str]) -> Disk {
        Disk { dirs: dirs.iter().map(PathBuf::from).collect(), ..Disk::default() }
    }

    /// A profile folder as cargo 1.85 lays it out.
    fn older(profile: &str) -> Vec<String> {
        vec![format!(r"{profile}\deps"), format!(r"{profile}\.fingerprint"), format!(r"{profile}uild"), format!(r"{profile}\examples")]
    }

    /// A profile folder as newer cargo lays it out: its folders, and its lock file.
    fn newer(profile: &str) -> Disk {
        let dirs = [r"build", r"examples", r"incremental"].map(|d| format!(r"{profile}\{d}"));
        disk(&dirs.iter().map(String::as_str).collect::<Vec<_>>()).files(&[&format!(r"{profile}\.cargo-lock")])
    }

    impl Disk {
        fn files(mut self, files: &[&str]) -> Disk {
            self.files = files.iter().map(PathBuf::from).collect();
            self
        }
        fn tags(mut self, tags: &[&str]) -> Disk {
            self.tags = tags.iter().map(PathBuf::from).collect();
            self
        }
        fn unknown(mut self, unknown: &[&str]) -> Disk {
            self.unknown = unknown.iter().map(PathBuf::from).collect();
            self
        }
        fn seen(&self, set: &HashSet<PathBuf>, p: &Path) -> Seen {
            if self.unknown.contains(p) {
                Seen::Unknown
            } else if set.contains(p) {
                Seen::Yes
            } else {
                Seen::No
            }
        }
        fn look(&self, p: &Path) -> Look {
            if self.unknown.contains(p) {
                Look::Unknown
            } else if self.dirs.contains(p) {
                Look::Folder
            } else if self.files.contains(p) {
                Look::File
            } else {
                Look::Neither
            }
        }
        fn check(&self, exe: &str) -> Result<(), Refusal> {
            may_power(Path::new(exe), |p| self.look(p), |p| self.seen(&self.tags, p), false)
        }
    }

    #[test]
    fn a_cargo_build_folder_closes_the_gate() {
        let release = disk(&[r"C:\w\target\release\.fingerprint", r"C:\w\target\release\deps", r"C:\w\target\release\build"]);
        assert_eq!(release.check(r"C:\w\target\release\finaltools.exe"), Err(Refusal::BuildFolder));
        let debug = disk(&[r"C:\w\target\debug\.fingerprint", r"C:\w\target\debug\deps"]);
        assert_eq!(debug.check(r"C:\w\target\debug\finaltools.exe"), Err(Refusal::BuildFolder));
        assert_eq!(debug.check(r"C:\w\target\debug\deps\finaltools-0123.exe"), Err(Refusal::BuildFolder), "a test program");
        assert_eq!(debug.check(r"C:\w\target\debug\examples\demo.exe"), Err(Refusal::BuildFolder), "an example");
        assert_eq!(debug.check(r"C:\w\target\debug\build\finaltools-77\build-script-build.exe"), Err(Refusal::BuildFolder), "a build script");
        let custom = disk(&[r"D:\out\x86_64-pc-windows-msvc\fast\.fingerprint", r"D:\out\x86_64-pc-windows-msvc\fast\deps"]);
        assert_eq!(custom.check(r"D:\out\x86_64-pc-windows-msvc\fast\finaltools.exe"), Err(Refusal::BuildFolder));
        let verbatim = disk(&[r"\\?\C:\w\target\release\.fingerprint", r"\\?\C:\w\target\release\deps"]);
        assert_eq!(verbatim.check(r"\\?\C:\w\target\release\finaltools.exe"), Err(Refusal::BuildFolder), "a resolved path");
        let old = older(r"C:\w\target\debug");
        let old = disk(&old.iter().map(String::as_str).collect::<Vec<_>>());
        assert_eq!(old.check(r"C:\w\target\debug\build\finaltools-0f0e\build-script-build.exe"), Err(Refusal::BuildFolder));
    }

    /// Newer cargo: no `deps` or `.fingerprint` in the profile folder; programs in it, in `examples`, and under
    /// `build\<package>\<hash>\out`, test programs and build scripts among them.
    #[test]
    fn a_newer_cargo_build_folder_closes_the_gate() {
        let release = newer(r"C:\w\target\release");
        for exe in [
            r"C:\w\target\release\finaltools.exe",
            r"C:\w\target\release\examples\bounds.exe",
            r"C:\w\target\release\build\finaltools\0abdc9c842e0030d\out\finaltools.exe",
            r"C:\w\target\release\build\finaltools\0abdc9c842e0030d\out\build_script_build.exe",
            r"C:\w\target\release\build\ft-launcher-win\0123456789abcdef\out\headless-0123456789abcdef.exe",
        ] {
            assert_eq!(release.check(exe), Err(Refusal::BuildFolder), "{exe}");
        }
        let build_only = disk(&[r"D:\app\build"]);
        assert_eq!(build_only.check(r"D:\app\finaltools.exe"), Ok(()), "a build folder without cargo's lock file");
        let lock_folder = disk(&[r"D:\app\build", r"D:\app\.cargo-lock"]);
        assert_eq!(lock_folder.check(r"D:\app\finaltools.exe"), Ok(()), "a lock that is a folder is not cargo's");
        let lock_only = disk(&[]).files(&[r"D:\app\.cargo-lock"]);
        assert_eq!(lock_only.check(r"D:\app\finaltools.exe"), Ok(()), "the lock file alone");
        assert_eq!(release.check(r"C:\w\target\release\build\finaltools\0abd\out\more\finaltools.exe"), Ok(()), "build four up");
    }

    #[test]
    fn a_cache_tag_above_closes_it() {
        let tagged = disk(&[]).tags(&[r"C:\w\target\CACHEDIR.TAG"]);
        for exe in [r"C:\w\target\release\finaltools.exe", r"C:\w\target\finaltools.exe", r"C:\w\target\a\b\c\finaltools.exe"] {
            assert_eq!(tagged.check(exe), Err(Refusal::CacheFolder), "{exe}");
        }
        assert_eq!(tagged.check(r"C:\w\finaltools.exe"), Ok(()), "beside the tagged folder, not in it");
        assert_eq!(disk(&[]).tags(&[r"C:\CACHEDIR.TAG"]).check(r"C:\finaltools.exe"), Err(Refusal::CacheFolder), "the root");
    }

    #[test]
    fn cargo_variables_close_it() {
        let none = disk(&[]);
        let check = may_power(Path::new(r"C:\Program Files\FinalTools\finaltools.exe"), |p| none.look(p), |p| none.seen(&none.tags, p), true);
        assert_eq!(check, Err(Refusal::CargoVariables));
    }

    #[test]
    fn an_installed_program_passes() {
        assert_eq!(disk(&[]).check(r"C:\Program Files\FinalTools\finaltools.exe"), Ok(()));
        let one_of_them = disk(&[r"D:\tools\ft\deps", r"D:\tools\deps", r"D:\tools\ft\build"]);
        assert_eq!(one_of_them.check(r"D:\tools\ft\finaltools.exe"), Ok(()), "a folder named deps alone is not cargo's");
        let higher = disk(&[r"D:\w\target\release\.fingerprint", r"D:\w\target\release\deps"]);
        assert_eq!(higher.check(r"D:\w\target\release\copies\mine\finaltools.exe"), Ok(()), "two folders below a profile folder");
        assert_eq!(higher.check(r"D:\w\target\release\copies\finaltools.exe"), Ok(()), "one folder below, not deps or examples");
    }

    /// Review 6: a folder above that holds `deps` and `.fingerprint`, or files with those names beside the program,
    /// do not close the gate; nor does a `CACHEDIR.TAG` without cargo's signature.
    #[test]
    fn names_alone_do_not_close_it() {
        let parent = disk(&[r"D:\tools\deps", r"D:\tools\.fingerprint"]);
        assert_eq!(parent.check(r"D:\tools\ft\finaltools.exe"), Ok(()), "the folder above is not where cargo puts a program");
        // Files named like the folders: not in `dirs`, so not real folders.
        assert_eq!(disk(&[]).check(r"D:\tools\finaltools.exe"), Ok(()), "files named deps and .fingerprint");
        assert_eq!(disk(&[]).check(r"D:\app\target\finaltools.exe"), Ok(()), "a CACHEDIR.TAG without the signature");
    }

    /// Review 6: a doubt refuses only about the program's own folder.
    #[test]
    fn a_doubt_refuses_only_about_its_own_folder() {
        let own = r"D:\tools\ft";
        let exe = r"D:\tools\ft\finaltools.exe";
        let deps = format!(r"{own}\deps");
        let prints = format!(r"{own}\.fingerprint");
        let tag = format!(r"{own}\CACHEDIR.TAG");
        let build = format!(r"{own}\build");
        let lock = format!(r"{own}\.cargo-lock");
        assert_eq!(disk(&[]).unknown(&[&deps]).check(exe), Ok(()), "neither layout: .fingerprint and .cargo-lock are not there");
        assert_eq!(disk(&[&build]).unknown(&[&lock]).check(exe), Err(Refusal::Doubt), "the newer layout, but for a doubt");
        assert_eq!(disk(&[]).unknown(&[&deps, &build]).check(exe), Ok(()), "both ruled out by what is missing");
        assert_eq!(disk(&[&prints]).unknown(&[&deps]).check(exe), Err(Refusal::Doubt));
        assert_eq!(disk(&[]).unknown(&[&deps, &prints]).check(exe), Err(Refusal::Doubt));
        assert_eq!(disk(&[]).unknown(&[&tag]).check(exe), Err(Refusal::Doubt), "its own folder's tag");
        assert_eq!(disk(&[]).unknown(&[r"D:\tools\CACHEDIR.TAG", r"D:\CACHEDIR.TAG"]).check(exe), Ok(()), "a tag above");
        assert_eq!(disk(&[]).unknown(&[r"D:\tools\deps", r"D:\tools\.fingerprint"]).check(exe), Ok(()), "folders above");
        let in_deps = r"D:\x\deps\finaltools.exe";
        assert_eq!(disk(&[]).unknown(&[r"D:\x\deps\deps", r"D:\x\deps\.fingerprint"]).check(in_deps), Err(Refusal::Doubt));
    }

    #[test]
    fn a_cache_tag_is_cargo_s_by_its_signature() {
        assert!(signed(b"Signature: 8a477f597d28d172789f06886806bc55
# This file is a cache directory tag."));
        assert!(!signed(b"Signature: 8a477f597d28d172789f06886806bc5"), "cut short");
        assert!(!signed(b""));
        assert!(!signed(b"signature: 8a477f597d28d172789f06886806bc55"));
    }

    #[test]
    fn a_relative_path_closes_it() {
        for exe in ["finaltools.exe", r"target\release\finaltools.exe", r"\finaltools.exe"] {
            assert_eq!(disk(&[]).check(exe), Err(Refusal::Relative), "{exe}");
        }
    }

    #[test]
    fn every_refusal_has_its_own_reason() {
        let all = [Refusal::Unresolved, Refusal::Relative, Refusal::CargoVariables, Refusal::CacheFolder, Refusal::BuildFolder, Refusal::Doubt];
        let reasons: HashSet<&str> = all.iter().map(|r| r.reason()).collect();
        assert_eq!(reasons.len(), all.len());
        assert!(reasons.iter().all(|r| !r.contains(':') && !r.contains('\\')), "no path in a reason");
    }

    /// The power calls are named in `src/power.rs` only, and the feature that declares most of them in the root
    /// manifest only; nothing includes `power.rs` by path. Only this repository's sources are read. The names are
    /// built by concatenation, so this file does not match itself.
    #[test]
    fn only_power_rs_names_a_power_api() {
        let apis = [
            ["Lock", "WorkStation"].concat(),
            ["Exit", "WindowsEx"].concat(),
            ["Set", "SuspendState"].concat(),
            ["Initiate", "SystemShutdown"].concat(),
            ["Initiate", "Shutdown"].concat(),
        ];
        let feature = ["Win32_System_", "Shutdown"].concat();
        let include = ["power", ".rs"].concat();
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let power = root.join("src").join(&include);
        let manifest = root.join("Cargo.toml");
        let mut files = vec![manifest.clone(), root.join("build.rs")];
        for dir in ["crates", "src", "tests"] {
            collect(&root.join(dir), &mut files);
        }
        assert!(files.len() > 50, "the sources are found: {}", files.len());
        let mut found = Vec::new();
        for f in &files {
            let text = std::fs::read_to_string(f).unwrap_or_else(|e| panic!("{}: {e}", f.display()));
            for api in &apis {
                if text.contains(api.as_str()) && *f != power {
                    found.push(format!("{}: {api}", f.display()));
                }
            }
            if text.contains(feature.as_str()) && *f != manifest {
                found.push(format!("{}: {feature}", f.display()));
            }
            if text.lines().any(|l| l.contains("#[path") && l.contains(include.as_str())) {
                found.push(format!("{}: includes {include}", f.display()));
            }
        }
        assert!(found.is_empty(), "{found:#?}");
        // The search finds what it looks for: the one file that may name them does.
        let own = std::fs::read_to_string(&power).expect("src/power.rs");
        for api in &apis[..3] {
            assert!(own.contains(api.as_str()), "{api}");
        }
        assert!(std::fs::read_to_string(&manifest).expect("Cargo.toml").contains(feature.as_str()));
    }

    /// 04-preferences' REQ-410 (the sketch's 7.3): a registry function that writes, the Run key's path and the
    /// approval key's path are named in `src/autostart.rs` only, whatever a file's extension; the `windows`
    /// feature that declares them is on in three manifests only; and every inclusion by path or by macro names a
    /// literal on the list of the ones that exist today, so no file is read in under another name. The needles are
    /// built by concatenation, so this file does not match itself. A tripwire against an accidental second writer,
    /// not a defence against a concealed one: the release proof covers what reaches the executable.
    #[test]
    fn only_autostart_rs_names_a_startup_write() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let own = root.join("src").join(["auto", "start.rs"].concat());
        let manifest = root.join("Cargo.toml");
        let prefixes = [
            "CopyTree",
            "CreateKey",
            "DeleteKey",
            "DeleteTree",
            "DeleteValue",
            "LoadAppKey",
            "LoadKey",
            "OverridePredefKey",
            "RenameKey",
            "ReplaceKey",
            "RestoreKey",
            "SaveKey",
            "SetKey",
            "SetValue",
            "UnLoadKey",
            "DisableReflectionKey",
            "EnableReflectionKey",
        ];
        let writes: Vec<String> = prefixes.iter().map(|p| ["Reg", p].concat()).collect();
        let run_path = ["currentversion", "\\run"].concat();
        let approved_path = ["startup", "approved"].concat();
        let feature = ["Win32_System_", "Registry"].concat();
        let feature_allowed = [manifest.clone(), root.join("crates/ft-launcher-win/Cargo.toml"), root.join("crates/ft-actions-win/Cargo.toml")];
        // Each inclusion as it stands today: the file (relative, `/` separators) and the literal it names.
        let includes_allowed: [(&str, &str); 32] = [
            ("crates/ft-clip-core/tests/common/mod.rs", "../../../../specs/02-clipboard.md"),
            ("crates/ft-clip-core/tests/support/mod.rs", "../../../../specs/02-clipboard.md"),
            ("crates/ft-clip-core/tests/support/mod.rs", "../../../../specs/01-launcher.md"),
            ("crates/ft-clip-core/tests/vectors.rs", "../Cargo.toml"),
            ("crates/ft-clip-core/tests/window/mod.rs", "../../../../specs/01-launcher.md"),
            ("crates/ft-clip-win/tests/clip_thread.rs", "../../../specs/02-clipboard.md"),
            ("crates/ft-clip-win/tests/h_vectors.rs", "../../../docs/02-clipboard/plan.md"),
            ("crates/ft-clip-win/tests/h_vectors.rs", "h_vectors.rs"),
            ("crates/ft-launcher-core/tests/common/mod.rs", "../../../../specs/01-launcher.md"),
            ("crates/ft-clip-win/src/lib.rs", "diag_off.rs"),
            ("crates/ft-clip-win/tests/h_vectors.rs", "../../ft-clip-core/tests/common/mod.rs"),
            ("tests/desktop.rs", "desktop/kit.rs"),
            ("build.rs", "crates/ft-launcher-win/src/base64.rs"),
            ("crates/ft-launcher-win/src/logo.rs", "../../../assets/brand/in-app-logo-28.bgra.b64"),
            ("crates/ft-launcher-win/src/logo.rs", "../../../assets/brand/in-app-logo-35.bgra.b64"),
            ("crates/ft-launcher-win/src/logo.rs", "../../../assets/brand/in-app-logo-42.bgra.b64"),
            ("crates/ft-launcher-win/src/logo.rs", "../../../assets/brand/in-app-logo-49.bgra.b64"),
            ("crates/ft-launcher-win/src/logo.rs", "../../../assets/brand/in-app-logo-56.bgra.b64"),
            ("crates/ft-launcher-win/src/app/setup_ui.rs", "../../../../assets/brand/setup-logo-208.png.b64"),
            ("crates/ft-launcher-win/src/app/plugins.rs", "../../../../assets/plugins/composio-180.png.b64"),
            ("crates/ft-launcher-win/src/app/plugins.rs", "../../../../assets/plugins/volume-72.png.b64"),
            ("crates/ft-launcher-win/src/app/plugins.rs", "../../../../assets/plugins/display-72.png.b64"),
            ("crates/ft-launcher-win/src/app/plugins.rs", "../../../../assets/plugins/localsend-72.png.b64"),
            ("tests/desktop/brand.rs", "../../assets/brand/app-icon.ico.b64"),
            // Tests of the plug-ins.
            ("crates/ft-launcher-win/src/app/plugins.rs", "../../../../examples/plugins/echo/built.rs"),
            ("crates/ft-plugin-host/tests/process.rs", "../../../examples/plugins/echo/built.rs"),
            ("crates/ft-plugin-core/src/manifest.rs", "../../../installer/FinalTools.iss"),
            ("crates/ft-plugin-core/tests/released.rs", "released.jsonl"),
            ("crates/ft-plugin-core/tests/released.rs", "released-messages.jsonl"),
            ("crates/ft-plugin-core/tests/released.rs", "../src/ui.rs"),
            ("crates/ft-plugin-core/tests/released.rs", "released-settings.jsonl"),
            ("crates/ft-plugin-core/tests/released.rs", "../src/settings.rs"),
        ];
        // Each inclusion by a computed path allowed for one file, as a whole expression in the scan's stripped
        // lower-case form: 04-preferences' generated notices (D13). Built by concatenation, as the needles are.
        let expressions_allowed = [notices_inclusion()];
        let inclusions = inclusion_needles();
        let mut files = vec![manifest.clone(), root.join("build.rs")];
        for dir in ["crates", "src", "tests"] {
            collect_all(&root.join(dir), &mut files);
        }
        assert!(files.len() > 150, "the sources are found: {}", files.len());
        let mut found = Vec::new();
        for f in &files {
            let bytes = std::fs::read(f).unwrap_or_else(|e| panic!("{}: {e}", f.display()));
            let text = String::from_utf8_lossy(&bytes);
            let rel = f.strip_prefix(root).unwrap_or(f).to_string_lossy().replace('\\', "/");
            if *f != own {
                for w in &writes {
                    if text.contains(w.as_str()) {
                        found.push(format!("{rel}: {w}"));
                    }
                }
                let folded = text.to_lowercase().replace('/', "\\").replace("\\\\", "\\");
                for p in [&run_path, &approved_path] {
                    if folded.contains(p.as_str()) {
                        found.push(format!("{rel}: {p}"));
                    }
                }
            }
            if text.contains(feature.as_str()) && !feature_allowed.contains(f) {
                found.push(format!("{rel}: {feature}"));
            }
            found.extend(inclusions_off_lists(&rel, &text, &inclusions, &includes_allowed, &expressions_allowed));
        }
        assert!(found.is_empty(), "{found:#?}");
        // The one declaration of the writer's module, under the one cfg that keeps it out of every test build.
        let main = std::fs::read_to_string(root.join("src/main.rs")).expect("src/main.rs");
        assert_eq!(writer_declarations(&main), Ok(()), "src/main.rs");
        // The search finds what it looks for: the one file that may name them does.
        let own_text = std::fs::read_to_string(&own).expect("src/autostart.rs");
        for w in ["CreateKey", "SetValue", "DeleteValue"] {
            assert!(own_text.contains(&["Reg", w].concat()), "{w}");
        }
        let folded = own_text.to_lowercase().replace('/', "\\").replace("\\\\", "\\");
        assert!(folded.contains(run_path.as_str()) && folded.contains(approved_path.as_str()));
        assert!(std::fs::read_to_string(&manifest).expect("Cargo.toml").contains(feature.as_str()));
    }

    /// The inclusion forms, lower case and without whitespace: the three macros with each of their three delimiters,
    /// and the path attribute. Built by concatenation, so this file does not match itself.
    fn inclusion_needles() -> Vec<String> {
        let mut out = Vec::new();
        for name in ["include", "include_str", "include_bytes"] {
            for open in ["(", "{", "["] {
                out.push([name, "!", open].concat());
            }
        }
        out.push(["#[", "path="].concat());
        out
    }

    /// The one inclusion by a computed path that is allowed: 04-preferences' notices, generated into `OUT_DIR` by
    /// `crates/ft-launcher-win/build.rs` (D13), in `app/pr9.rs`.
    fn notices_inclusion() -> (&'static str, String) {
        ("crates/ft-launcher-win/src/app/pr9.rs", ["include_str", "!(concat!(env!(\"out_dir\"),\"/notices.txt\"))"].concat())
    }

    /// Each inclusion in `text` (the file at `rel`) whose literal is not on `allowed` for that file.
    fn inclusions_off_list(rel: &str, text: &str, needles: &[String], allowed: &[(&str, &str)]) -> Vec<String> {
        inclusions_off_lists(rel, text, needles, allowed, &[])
    }

    /// As [`inclusions_off_list`]; and a non-literal is let through only when the file and the whole expression, from
    /// the macro's name to its closing delimiter, match an entry of `expressions`.
    fn inclusions_off_lists(rel: &str, text: &str, needles: &[String], allowed: &[(&str, &str)], expressions: &[(&str, String)]) -> Vec<String> {
        let mut found = Vec::new();
        let stripped: String = text.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_lowercase();
        for needle in needles {
            let mut from = 0;
            while let Some(i) = stripped[from..].find(needle.as_str()) {
                let start = from + i + needle.len();
                from = start;
                let literal = stripped[start..].strip_prefix('"').and_then(|r| r.split('"').next());
                let ok = literal.is_some_and(|l| allowed.iter().any(|(file, lit)| rel.eq_ignore_ascii_case(file) && l == lit.to_lowercase()));
                let whole = literal.is_none() && expressions.iter().any(|(file, e)| rel.eq_ignore_ascii_case(file) && stripped[start - needle.len()..].starts_with(e.as_str()));
                if !ok && !whole {
                    found.push(format!("{rel}: {needle}{}", literal.map_or("<not a literal>".to_string(), |l| format!("{l:?}"))));
                }
            }
        }
        found
    }

    /// The cfg the writer's module is declared under today: never in a unit-test build, never in a desktop-tests
    /// build.
    const WRITER_CFG: &str = r#"#[cfg(all(not(test), not(feature = "desktop-tests")))]"#;

    /// `main` declares the writer's module exactly once, as `mod autostart;` on its own line, with [`WRITER_CFG`] as
    /// the nearest line above it that is not a doc comment.
    fn writer_declarations(main: &str) -> Result<(), String> {
        let name = ["auto", "start"].concat();
        let decl = ["mod ", &name, ";"].concat();
        let stripped: String = main.chars().filter(|c| !c.is_whitespace()).collect();
        let mentions = stripped.matches(&["mod", &name].concat()).count();
        if mentions != 1 {
            return Err(format!("the module is declared {mentions} times"));
        }
        let lines: Vec<&str> = main.lines().map(str::trim).collect();
        let Some(at) = lines.iter().position(|l| *l == decl) else { return Err(format!("no line `{decl}`")) };
        let above = lines[..at].iter().rev().find(|l| !l.starts_with("///"));
        match above {
            Some(&cfg) if cfg == WRITER_CFG => Ok(()),
            other => Err(format!("the cfg above `{decl}` is {other:?}")),
        }
    }

    /// The scan's own forms: each macro with each delimiter, and the path attribute, is found when its literal is
    /// off the list, and let through when it is on it; a non-literal is always found. The texts are built here, so
    /// this file holds none of them.
    #[test]
    fn the_inclusion_scan_finds_every_form() {
        let needles = inclusion_needles();
        let allowed = [("a/b.rs", "kept.rs")];
        for name in ["include", "include_str", "include_bytes"] {
            for (open, close) in [("(", ")"), ("{", "}"), ("[", "]")] {
                let off = format!("let x = {name}! {open} \"other.rs\" {close};");
                assert_eq!(inclusions_off_list("a/b.rs", &off, &needles, &allowed).len(), 1, "{off}");
                let on = format!("let x = {name}!{open}\"kept.rs\"{close};");
                assert!(inclusions_off_list("a/b.rs", &on, &needles, &allowed).is_empty(), "{on}");
                assert_eq!(inclusions_off_list("c/d.rs", &on, &needles, &allowed).len(), 1, "another file: {on}");
                let computed = format!("let x = {name}!{open}concat!(\"kept\", \".rs\"){close};");
                assert_eq!(inclusions_off_list("a/b.rs", &computed, &needles, &allowed).len(), 1, "{computed}");
            }
        }
        let path = format!("#[{} = \"other.rs\"]\nmod m;", "path");
        assert_eq!(inclusions_off_list("a/b.rs", &path, &needles, &allowed).len(), 1);
        assert!(inclusions_off_list("a/b.rs", "nothing included here", &needles, &allowed).is_empty());
        // The one computed inclusion on the list: let through as that whole expression in its file only.
        let (file, _) = notices_inclusion();
        let listed = [notices_inclusion()];
        let notices = format!("const N: &str = {}!(concat!(env!(\"OUT_DIR\"), \"/notices.txt\"));", "include_str");
        assert!(inclusions_off_lists(file, &notices, &needles, &allowed, &listed).is_empty(), "{notices}");
        assert_eq!(inclusions_off_lists("c/d.rs", &notices, &needles, &allowed, &listed).len(), 1, "another file: {notices}");
        let other = notices.replace("notices.txt", "other.txt");
        assert_eq!(inclusions_off_lists(file, &other, &needles, &allowed, &listed).len(), 1, "another file name: {other}");
        assert_eq!(inclusions_off_list(file, &notices, &needles, &allowed).len(), 1, "with no expression listed: {notices}");
    }

    /// The declaration check: today's form passes; a wider cfg, a second declaration, an inline module and a missing
    /// one fail.
    #[test]
    fn the_writer_declaration_check_fails_on_a_change() {
        let name = ["auto", "start"].concat();
        let ok = format!("/// doc\n{WRITER_CFG}\nmod {name};\n");
        assert_eq!(writer_declarations(&ok), Ok(()));
        let wider = format!("#[cfg(not(feature = \"desktop-tests\"))]\nmod {name};\n");
        assert!(writer_declarations(&wider).is_err());
        let none = "#[cfg(test)]\nmod other;\n".to_string();
        assert!(writer_declarations(&none).is_err());
        let twice = format!("{ok}#[cfg(test)]\nmod {name};\n");
        assert!(writer_declarations(&twice).is_err());
        let inline = format!("{WRITER_CFG}\nmod {name} {{}}\n");
        assert!(writer_declarations(&inline).is_err());
        let public = format!("{WRITER_CFG}\npub mod {name};\n");
        assert!(writer_declarations(&public).is_err());
    }

    /// Every file under `dir`, whatever its extension, skipping build output.
    fn collect_all(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                if p.file_name().is_some_and(|n| n != "target") {
                    collect_all(&p, out);
                }
            } else {
                out.push(p);
            }
        }
    }

    /// Every `.rs` file and `Cargo.toml` under `dir`, skipping build output.
    fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                if p.file_name().is_some_and(|n| n != "target") {
                    collect(&p, out);
                }
            } else if p.extension().is_some_and(|x| x == "rs") || p.file_name().is_some_and(|n| n == "Cargo.toml") {
                out.push(p);
            }
        }
    }
}
