//! The version resource `build.rs` writes into the launcher, read back through Windows itself: PowerShell's
//! `FileVersionInfo` calls `GetFileVersionInfo`, the reader Explorer, installers and the update check rely on. Cargo
//! builds the launcher for this test and names it in `CARGO_BIN_EXE_finaltools`.

use std::collections::BTreeMap;
use std::process::Command;

/// The fields PowerShell reports, as `name=value` lines.
fn version_info(exe: &str) -> BTreeMap<String, String> {
    let fields = [
        "FileVersion",
        "ProductVersion",
        "FileDescription",
        "ProductName",
        "CompanyName",
        "OriginalFilename",
        "InternalName",
        "LegalCopyright",
        "FileMajorPart",
        "FileMinorPart",
        "FileBuildPart",
        "FilePrivatePart",
        "ProductMajorPart",
        "ProductMinorPart",
        "ProductBuildPart",
        "ProductPrivatePart",
    ];
    let script = format!(
        "$v = [System.Diagnostics.FileVersionInfo]::GetVersionInfo('{}'); foreach ($f in '{}'.Split(',')) {{ Write-Output ($f + '=' + $v.$f) }}",
        exe.replace('\'', "''"),
        fields.join(",")
    );
    let out = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", &script])
        .output()
        .expect("powershell.exe runs");
    assert!(out.status.success(), "powershell: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .collect()
}

#[test]
fn the_launcher_carries_the_version_cargo_toml_names() {
    let version = env!("CARGO_PKG_VERSION");
    let info = version_info(env!("CARGO_BIN_EXE_finaltools"));
    let get = |k: &str| info.get(k).cloned().unwrap_or_else(|| panic!("{k} missing in {info:?}"));
    assert_eq!(get("FileVersion"), version);
    assert_eq!(get("ProductVersion"), version);
    let parts: Vec<&str> = version.split('.').collect();
    assert_eq!(parts.len(), 3, "MAJOR.MINOR.PATCH");
    assert_eq!(get("FileMajorPart"), parts[0]);
    assert_eq!(get("FileMinorPart"), parts[1]);
    assert_eq!(get("FileBuildPart"), parts[2]);
    assert_eq!(get("FilePrivatePart"), "0");
    assert_eq!(get("ProductMajorPart"), parts[0]);
    assert_eq!(get("ProductMinorPart"), parts[1]);
    assert_eq!(get("ProductBuildPart"), parts[2]);
    assert_eq!(get("ProductPrivatePart"), "0");
    assert_eq!(get("ProductName"), "FinalTools");
    // FileDescription is left out on purpose: 02 names a copy's program by it (`crates/ft-clip-win/src/source.rs`,
    // `description`), and "FinalTools" is its label for the launcher's own writes, so an ordinary copy made from
    // the launcher's window would be recorded as FinalTools' own; PowerShell reports an absent string as empty.
    assert_eq!(get("FileDescription"), "", "no FileDescription, so 02 falls back to the file name");
    assert_eq!(get("CompanyName"), "The FinalTools contributors");
    assert_eq!(get("OriginalFilename"), "finaltools.exe");
    assert_eq!(get("InternalName"), "finaltools");
    assert_eq!(get("LegalCopyright"), "Copyright The FinalTools contributors");
}
