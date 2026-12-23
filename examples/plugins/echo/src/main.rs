//! The example plug-in as a process of its own (`docs/08-plugins/native.md`).
#![windows_subsystem = "windows"]

#[cfg(all(windows, not(target_arch = "wasm32")))]
fn main() {
    ft_plugin_guest::run::<ft_plugin_echo::Echo>()
}

#[cfg(not(all(windows, not(target_arch = "wasm32"))))]
fn main() {}
