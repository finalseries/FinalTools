//! The measurement of `docs/08-plugins/design.md`, section 6: the engine made, the echo plug-in loaded, a file of
//! the given size handed over, then the session dropped. Between the phases it prints a line and waits for a line
//! on stdin, so `scripts/plugin-memory.ps1` can read this process's private bytes and working set at each point.
//! For the comparison of the two engines it took the engine's name first; that build is not kept.
//!
//!     measure <MiB> [path to ft_plugin_echo.wasm]

use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::time::Instant;

use ft_plugin_core::manifest;
use ft_plugin_core::protocol::{FileOutcome, RequestId};
use ft_plugin_host::{Dropped, Engine, Limits, Session};

fn pause(phase: &str) {
    println!("phase {phase}");
    std::io::stdout().flush().unwrap();
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line).unwrap();
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mib: usize = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(16);
    let ws = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let wasm_path = args.get(2).map(PathBuf::from).unwrap_or_else(|| ws.join("target/plugins/wasm32-unknown-unknown/release/ft_plugin_echo.wasm"));
    let plugin = manifest::decode(&std::fs::read_to_string(ws.join("examples/plugins/echo/plugin.json")).unwrap()).unwrap();
    let wasm = std::fs::read(&wasm_path).expect("the echo module; build it first");
    println!("pid {}", std::process::id());
    pause("0 started, nothing loaded");

    {
        let t = Instant::now();
        let engine = Engine::new();
        let engine_time = t.elapsed();
        let t = Instant::now();
        let (mut session, _) = Session::open(&engine, plugin, &wasm, Limits::default()).unwrap();
        let load_time = t.elapsed();
        println!("time engine {:?} load+open {:?}", engine_time, load_time);
        pause("1 engine made, echo loaded and opened");

        // The file's bytes are made here, so that phase 1 is the plug-in alone; the program would read them from disk.
        let bytes = vec![0x5au8; mib << 20];
        session.drop_files("drop", vec![Dropped { path: PathBuf::from("C:/fake/big.bin"), name: "big.bin".into(), size: bytes.len() as u64 }]).unwrap();
        let t = Instant::now();
        let actions = session.file_read(RequestId(0), FileOutcome::Data { size: bytes.len() as u64 }, bytes).unwrap();
        let read_time = t.elapsed();
        println!("time read+hash {mib} MiB {:?}; {} actions; module memory {} MiB", read_time, actions.len(), session.memory_bytes() >> 20);
        pause("2 a file handed over and hashed");

        let t = Instant::now();
        let _ = session.close();
        drop(session);
        println!("time close+drop {:?}", t.elapsed());
        pause("3 session dropped, engine kept");
    }
    pause("4 engine dropped");
}
