//! A plug-in for the tests that takes what it is told and says nothing, not even that it is ready.
//!
//! Not one of Windows' own programs: `sort` ends at a byte 0x1A, which the length of what it is told may have. And a small one of
//! its own: the tests write it anew each time, and the folder of a large one is held by the virus scanner for seconds.
#![windows_subsystem = "windows"]

fn main() {
    let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
}
