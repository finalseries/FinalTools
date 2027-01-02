//! The example plug-in's program (`docs/08-plugins/native.md`).
#![windows_subsystem = "windows"]

#[cfg(windows)]
fn main() {
    use ft_plugin_echo::window;
    let mut arguments = std::env::args().skip(1);
    if arguments.next().as_deref() == Some(window::ALONE) {
        window::alone(arguments.next().and_then(|ms| ms.parse().ok()).unwrap_or(0));
    }
    // A panic ends the process though it is caught here: nobody ever sees this other number.
    let _ = std::panic::catch_unwind(|| ft_plugin_guest::run::<ft_plugin_echo::Echo>());
    std::process::exit(3)
}

#[cfg(not(windows))]
fn main() {}
