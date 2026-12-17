//! How the downloaded installer is run: the Inno Setup command line of a silent install (the Setup command-line page:
//! `/VERYSILENT` "this installation progress window is not displayed", `/SUPPRESSMSGBOXES`, `/NORESTART`, `/LOG=`), the
//! same the installer's own tests use, and where the download and its log live under the data folder.

use std::path::{Path, PathBuf};

/// The folder under the data folder that holds the downloaded installer and its log.
pub const FOLDER: &str = "updates";
/// The installer's log, beside it.
pub const LOG: &str = "install.log";
/// A download in progress carries this suffix until its hash is checked.
pub const PART: &str = ".part";

pub const SILENT: [&str; 3] = ["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"];

/// The arguments the installer is started with: the silent switches and its log file.
pub fn args(log: &Path) -> Vec<String> {
    let mut v: Vec<String> = SILENT.iter().map(|s| s.to_string()).collect();
    v.push(format!("/LOG={}", log.display()));
    v
}

pub fn folder(data_dir: &Path) -> PathBuf {
    data_dir.join(FOLDER)
}

pub fn log_file(data_dir: &Path) -> PathBuf {
    folder(data_dir).join(LOG)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_line_is_the_silent_install_with_a_log() {
        assert_eq!(args(Path::new(r"C:\d\updates\install.log")), ["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", r"/LOG=C:\d\updates\install.log"]);
        assert_eq!(log_file(Path::new(r"C:\d")), PathBuf::from(r"C:\d\updates\install.log"));
        assert_eq!(folder(Path::new(r"C:\d")), PathBuf::from(r"C:\d\updates"));
    }
}
