//! A plug-in store of one's own, for the walk by hand (`docs/08-plugins/store.md`, section 8): a key pair made here,
//! a shell plug-in (a manifest, and this example's own program under it) packed and listed in a signed index, all written into the folder
//! given, and served on a loopback port until the process is ended. The lines printed go into `store-test.txt` in
//! the data folder of a `desktop-tests` build.
//!
//! `cargo run -p ft-launcher-win --example local_store -- <folder> [<port> [<how many> [<seconds>]]]`
//!
//! With more than one plug-in, each package takes that many seconds to come, so that several can be asked for meanwhile.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use ft_plugin_core::manifest::{self, English, Manifest};
use ft_plugin_store::index::{self, EntryFile, File, PackageFile};
use ft_plugin_store::zip;
use ft_update_core::hex;
use ft_update_win::crypto::{sha256, KeyPair};

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(folder) = args.next() else {
        eprintln!("usage: local_store <folder> [<port> [<how many> [<seconds>]]]");
        std::process::exit(2);
    };
    let port: u16 = args.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    let many: usize = args.next().and_then(|p| p.parse().ok()).unwrap_or(1);
    let held = Duration::from_secs(args.next().and_then(|p| p.parse().ok()).unwrap_or(0));
    let folder = Path::new(&folder);
    std::fs::create_dir_all(folder).expect("the folder");
    let listener = TcpListener::bind(("127.0.0.1", port)).expect("a loopback port");
    let port = listener.local_addr().expect("the address").port();
    let releases = format!("http://127.0.0.1:{port}/r");

    // Each shell plug-in: a manifest and a program that is no plug-in (this one: started without a folder it ends at
    // once), with a licence file, deflated.
    let program = std::env::current_exe().and_then(std::fs::read).expect("this program's own file");
    let (plugins, packages): (Vec<_>, Vec<_>) = (1..=many).map(|n| shell(n, &program, &releases)).unzip();
    let index_text = index::encode(&File { v: index::FORMAT, generated: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0), plugins, ..Default::default() });
    let pair = KeyPair::generate().expect("a key pair");
    let public = pair.public().expect("the public key");
    let signature = pair.sign(&sha256(index_text.as_bytes()).expect("a hash")).expect("a signature");

    let mut files: Vec<(String, Vec<u8>)> = vec![
        (format!("/r/download/{}/{}", index::INDEX_TAG, index::INDEX_NAME), index_text.into_bytes()),
        (format!("/r/download/{}/{}", index::INDEX_TAG, index::SIGNATURE_NAME), index::encode_signature(&signature).into_bytes()),
    ];
    files.extend(packages);
    for (path, bytes) in &files {
        let name = path.rsplit('/').next().unwrap_or("file");
        std::fs::write(folder.join(name), bytes).expect("a file written");
    }
    let mut lines = format!("url\t{releases}\nkey\t{}\n", hex::encode(&public));
    std::fs::write(folder.join("store-test.txt"), &lines).expect("store-test.txt written");
    lines.push_str(&format!("(store-test.txt written to {}; serving on {releases}; end with Ctrl+C)\n", folder.display()));
    print!("{lines}");

    let files = Arc::new(files);
    for stream in listener.incoming() {
        let Ok(mut stream) = stream else { continue };
        let files = files.clone();
        // Side by side, as they are asked for.
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap_or(0);
            let request = String::from_utf8_lossy(&buf[..n]);
            let path = request.split_whitespace().nth(1).unwrap_or("/");
            eprintln!("asked {path}");
            if path.ends_with(".zip") {
                std::thread::sleep(held);
            }
            let response = match files.iter().find(|(p, _)| p == path) {
                Some((_, body)) => {
                    let mut r = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).into_bytes();
                    r.extend_from_slice(body);
                    r
                }
                None => b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
            };
            let _ = stream.write_all(&response);
            let _ = stream.flush();
            eprintln!("{} {path}", if response.starts_with(b"HTTP/1.1 200") { "200" } else { "404" });
        });
    }
}

/// The `n`th shell plug-in as the index lists it, and its package under the path it is served at.
fn shell(n: usize, program: &[u8], releases: &str) -> (EntryFile, (String, Vec<u8>)) {
    let of = if n == 1 { String::new() } else { n.to_string() };
    let m = Manifest {
        api: ft_plugin_core::API,
        id: format!("shell{of}"),
        name: format!("空壳插件{of}"),
        version: "0.1.0".into(),
        author: "FinalTools".into(),
        description: "走查用的空壳插件：只有清单和一个不会响应的程序。".into(),
        keywords: vec![format!("shell{of}"), format!("空壳{of}")],
        amounts: Vec::new(),
        entry: "shell.exe".into(),
        permissions: Default::default(),
        panel: true,
        background: false,
        may_stay: false,
        large: false,
        lines: false,
        gauges: false,
        strip: false,
        settings: false,
        previews: false,
        answers: None,
        hosted: false,
        icon: None,
        app: None,
        account: None,
        close_first: false,
        memory: None,
        removal: None,
        en: Some(English { name: format!("Shell {of}").trim_end().into(), description: "An empty plug-in for walks: a manifest, and a program that doesn’t answer.".into(), removal: None }),
    };
    let text = manifest::encode(&m);
    let package = zip::write(&[(manifest::FILE, text.as_bytes()), ("shell.exe", program), ("LICENSE", b"MIT OR Apache-2.0")], true);
    let path = format!("/download/{0}-v0.1.0/{0}-0.1.0.zip", m.id);
    let entry = EntryFile {
        id: m.id.clone(),
        name: m.name.clone(),
        version: m.version.clone(),
        author: m.author.clone(),
        description: m.description.clone(),
        api: m.api,
        keywords: m.keywords.clone(),
        permissions: m.permissions.clone(),
        panel: m.panel,
        background: m.background,
        icon: None,
        app: None,
        en: m.en.clone(),
        page: serde_json::json!({ "summary": "只有清单和一个空程序", "features": ["看商店页面"], "changes": ["第一版"], "en": { "summary": "A manifest and an empty program", "features": ["See the store page"], "changes": ["First version"] } }),
        package: PackageFile { url: format!("{releases}{path}"), size: package.len() as u64, sha256: hex::encode(&sha256(&package).expect("a hash")) },
    };
    (entry, (format!("/r{path}"), package))
}
