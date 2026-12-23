//! The example plug-in's program (`docs/08-plugins/native.md`).
#![windows_subsystem = "windows"]

#[cfg(windows)]
fn main() {
    ft_plugin_guest::run::<ft_plugin_echo::Echo>()
}

#[cfg(not(windows))]
fn main() {}
