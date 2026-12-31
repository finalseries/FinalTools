//! The measurement of `docs/08-plugins/native.md`, section 9: a plug-in started as a process until its first tree, fifty
//! times, then one typed character there and back, two hundred times.
//!
//!     cargo build -p ft-plugin-echo --bin echo-plugin --release --target-dir target/plugins
//!     cargo run -p ft-plugin-host --example process --release -- target/plugins/release/echo-plugin.exe

#[cfg(windows)]
fn main() {
    use std::sync::mpsc::{channel, Receiver};
    use std::time::{Duration, Instant};

    use ft_plugin_host::{Host, Launch, Limits, Step};

    let exe = std::env::args_os().nth(1).expect("the program of a plug-in");
    let exe = std::path::absolute(exe).unwrap();
    let data_dir = std::env::temp_dir().join(format!("ft-plugin-measure-{}", std::process::id()));
    std::fs::create_dir_all(&data_dir).unwrap();

    /// Until the plug-in is done with one message.
    fn done(host: &mut Host, woken: &Receiver<()>) {
        loop {
            match host.next() {
                Some(Step::Done) => return,
                Some(Step::NotGone(end) | Step::Ended(end)) => panic!("{end:?}"),
                Some(Step::Action(_)) => {}
                None => drop(woken.recv_timeout(Duration::from_secs(1))),
            }
        }
    }
    let start = || {
        let (tx, woken) = channel();
        let launch = Launch { exe: exe.clone(), data_dir: data_dir.clone(), dark: false, language: "en", settings: true, stays: None };
        let host = Host::start(&launch, Limits::default(), move || tx.send(()).unwrap_or(())).unwrap();
        (host, woken)
    };
    let report = |what: &str, mut times: Vec<Duration>| {
        times.sort_unstable();
        let at = |part: usize| times[(times.len() - 1) * part / 100];
        println!("{what}: median {:.2?}, p95 {:.2?}, worst {:.2?}", at(50), at(95), at(100));
    };

    let mut starts = Vec::new();
    for _ in 0..50 {
        let began = Instant::now();
        let (mut host, woken) = start();
        host.open(None);
        done(&mut host, &woken);
        starts.push(began.elapsed());
        assert!(host.end(Duration::from_secs(5)));
    }
    report("start to first tree", starts);

    let (mut host, woken) = start();
    host.open(None);
    done(&mut host, &woken);
    let mut trips = Vec::new();
    for i in 0..200 {
        // As someone types: the two processes are at rest in between.
        std::thread::sleep(Duration::from_millis(20));
        let began = Instant::now();
        host.input(&(i % 10).to_string());
        done(&mut host, &woken);
        trips.push(began.elapsed());
    }
    report("one character there and back", trips);
    assert!(host.end(Duration::from_secs(5)));
    std::fs::remove_dir_all(&data_dir).unwrap();
}

#[cfg(not(windows))]
fn main() {}
