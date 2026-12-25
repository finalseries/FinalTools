//! SAFE-1104: a file on another computer is not read, as that asks the network for it. This is settled before anything
//! touches the file, by its path and the links on the way to it.

use std::ffi::OsStr;
use std::fs;
use std::path::{Component, Path, PathBuf, Prefix};

use crate::sys;

/// The file is on a drive of this computer.
pub(crate) fn is_local(path: &Path) -> bool {
    follow(path, &sys::is_network_drive)
}

/// `network` says it of a drive's letter.
fn follow(path: &Path, network: &dyn Fn(u8) -> bool) -> bool {
    // Windows follows no more links than this either.
    const LINKS: usize = 63;
    let mut path = path.to_path_buf();
    for _ in 0..=LINKS {
        // As Windows does it before it looks at the disk: `..` takes away the part before it, also when that is a link. A path
        // that begins with `\\?\` stays as it is.
        let Ok(whole) = std::path::absolute(&path) else {
            return false;
        };
        path = whole;
        if !root_is_local(&path, network) {
            return false;
        }
        match without_first_link(&path) {
            Ok(None) => return true,
            Ok(Some(next)) => path = next,
            Err(_) => return false,
        }
    }
    false
}

fn root_is_local(path: &Path, network: &dyn Fn(u8) -> bool) -> bool {
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return false;
    };
    match prefix.kind() {
        Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => !network(letter),
        // A drive without a letter, as a folder that is one leads to it.
        Prefix::Verbatim(name) => is_volume(name),
        _ => false,
    }
}

fn is_volume(name: &OsStr) -> bool {
    let name = name.to_string_lossy().to_ascii_lowercase();
    name.starts_with("volume{")
}

/// The path with the first link on it replaced by where it leads. `None`: there is none. Only folders whose own place is
/// known to be local are looked into.
fn without_first_link(path: &Path) -> std::io::Result<Option<PathBuf>> {
    let mut at = PathBuf::new();
    let mut parts = path.components();
    while let Some(part) = parts.next() {
        at.push(part);
        let named = matches!(part, Component::Normal(_));
        // What is not there is no link. Opening the file tells.
        if named && fs::symlink_metadata(&at).is_ok_and(|about| about.is_symlink()) {
            let target = fs::read_link(&at)?;
            at.pop();
            at.push(target);
            at.push(parts.as_path());
            return Ok(Some(at));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_tells_where_it_leads() {
        let network = |letter: u8| letter == b'Z';
        for (path, local) in [
            (r"C:\none\a.png", true),
            (r"\\?\C:\none\a.png", true),
            (r"\\?\Volume{0}\a.png", true),
            (r"Z:\a.png", false),
            (r"\\?\Z:\a.png", false),
            (r"\\server\share\a.png", false),
            ("//server/share/a.png", false),
            (r"\\?\UNC\server\share\a.png", false),
            (r"\\.\UNC\server\share\a.png", false),
            (r"\\?\GLOBALROOT\Device\Mup\server\share\a.png", false),
            (r"C:\none\..\a.png", true),
            (r"Z:\none\..\a.png", false),
        ] {
            assert_eq!(follow(Path::new(path), &network), local, "{path}");
        }
    }

    #[test]
    fn links_are_followed() {
        let dir = std::env::temp_dir().join(format!("ft-notes-links-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("real")).unwrap();
        fs::write(dir.join("real/a.png"), "").unwrap();
        let none = |_: u8| false;
        assert!(follow(&dir.join("real/a.png"), &none));

        // Every user may make a junction, also one that leads to itself.
        for (name, target) in [("junction", "real"), ("circle", "circle")] {
            let made = std::process::Command::new("cmd")
                .args(["/d", "/c", "mklink", "/J", name, target])
                .current_dir(&dir)
                .output()
                .unwrap();
            assert!(made.status.success());
        }
        assert!(follow(&dir.join("junction/a.png"), &none));
        assert!(!follow(&dir.join("circle/a.png"), &none));
        // Windows opens `real/a.png` here, and does not look at `circle`.
        assert!(follow(&dir.join("circle/../real/a.png"), &none));

        // Links of the other kind need a right that not every account has.
        use std::os::windows::fs::{symlink_dir, symlink_file};
        let links = [
            symlink_dir(r"\\localhost\none", dir.join("away")),
            symlink_file(r"..\real\a.png", dir.join("real/near.png")),
            symlink_file(r"..\junction\..\away\a.png", dir.join("real/far.png")),
            symlink_file("round.png", dir.join("round.png")),
        ];
        if links.iter().all(Result::is_ok) {
            assert!(!follow(&dir.join("away/a.png"), &none));
            assert!(follow(&dir.join("away/../real/a.png"), &none));
            assert!(follow(&dir.join("real/near.png"), &none));
            assert!(!follow(&dir.join("real/far.png"), &none));
            assert!(!follow(&dir.join("round.png"), &none));
        } else {
            eprintln!("no right to make links: only the junction was tested");
        }
        fs::remove_dir_all(&dir).unwrap();
    }
}
