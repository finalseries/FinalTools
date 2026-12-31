#![windows_subsystem = "windows"]

use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, Once};
use std::time::Duration;

use ft_files::engine::{Engine, Places, Setup, Times};
use ft_files_core::wire::{answer, receive, send, FromFiles, State, Status, ToFiles, VERSION};

fn main() {
    // A thread that is gone would leave the search half alive: FinalTools starts the program again.
    std::panic::set_hook(Box::new(|_| std::process::exit(3)));
    ft_win_common::crash::install_as_told(ft_common::crash::Program::Files);
    if std::env::args_os().nth(1).is_some_and(|a| a == "look") {
        std::process::exit(ft_files::win::look().and_then(|c| send(&mut io::stdout(), &c)).is_err().into());
    }
    std::process::exit(match run(io::stdin().lock(), io::stdout()) {
        Ok(()) => 0,
        Err(_) => 1,
    });
}

fn run(mut from: impl Read, to: impl Write + Send + 'static) -> io::Result<()> {
    let ToFiles::Start { version, folder, settings } = receive(&mut from)? else {
        return Err(io::ErrorKind::InvalidData.into());
    };
    let to = Arc::new(Mutex::new(to));
    let tell = move |m: FromFiles| {
        static DEAF: Once = Once::new();
        if answer(&mut *to.lock().unwrap_or_else(|e| e.into_inner()), m).is_err() {
            // FinalTools is gone. The end of the input says so too, and leaves time to save; without it nobody would
            // ever hear of this program again.
            DEAF.call_once(|| {
                std::thread::spawn(|| {
                    std::thread::sleep(Duration::from_secs(10));
                    std::process::exit(1);
                });
            });
        }
    };
    tell(FromFiles::Ready { version: VERSION });
    if version != VERSION {
        return Ok(());
    }
    let say = tell.clone();
    let setup = Setup {
        folder: PathBuf::from(folder),
        settings,
        places: Box::new(Places::of_this_computer),
        times: Times::default(),
        follow: true,
        tell: Box::new(tell),
    };
    let mut engine = match Engine::start(setup) {
        Ok(engine) => engine,
        Err(_) => {
            let (choice, state) = (0, State::NoFolder);
            let (names, memory, disk, denied, not_followed, full) = (0, 0, 0, 0, vec![], false);
            say(FromFiles::Status(Status { choice, state, names, memory, disk, denied, not_followed, full }));
            // There until FinalTools ends it: started again, it would find the same.
            while receive::<ToFiles>(&mut from).is_ok() {}
            return Ok(());
        }
    };
    loop {
        match receive(&mut from) {
            Ok(ToFiles::Settings { choice, settings }) => engine.settings(choice, settings),
            Ok(ToFiles::Search { id, text, limit }) => engine.search(id, text, limit as usize),
            Ok(ToFiles::Rebuild {}) => engine.rebuild(),
            Ok(ToFiles::Look { id, path }) => engine.look(id, path),
            Ok(ToFiles::Start { .. }) | Err(_) => break,
        }
    }
    engine.save_and_stop();
    std::mem::forget(engine);
    Ok(())
}
