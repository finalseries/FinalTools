//! The example plug-in's program (`docs/08-plugins/native.md`).
#![windows_subsystem = "windows"]

#[cfg(windows)]
fn main() {
    use ft_plugin_echo::window;
    let mut arguments = std::env::args().skip(1);
    if arguments.next().as_deref() == Some(window::ALONE) {
        window::alone(arguments.next().and_then(|ms| ms.parse().ok()).unwrap_or(0));
    }
    if is_silent().unwrap_or(false) {
        let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
        return;
    }
    ft_plugin_guest::run::<ft_plugin_echo::Echo>()
}

/// With `silent` written behind the program it takes what it is told and says nothing, not even that it is ready.
#[cfg(windows)]
fn is_silent() -> std::io::Result<bool> {
    use std::io::{Read, Seek, SeekFrom};
    let mut end = [0; 6];
    let mut program = std::fs::File::open(std::env::current_exe()?)?;
    program.seek(SeekFrom::End(-(end.len() as i64)))?;
    program.read_exact(&mut end)?;
    Ok(&end == b"silent")
}

#[cfg(not(windows))]
fn main() {}
