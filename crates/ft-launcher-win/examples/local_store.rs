//! A plug-in store of one's own, for the walk by hand (`docs/08-plugins/store.md`, section 8): a key pair made here,
//! a shell plug-in (a manifest, and this example's own program under it) packed and listed in a signed index, all written into the folder
//! given, and served on a loopback port until the process is ended. The lines printed go into `store-test.txt` in
//! the data folder of a `desktop-tests` build.
//!
//! `cargo run -p ft-launcher-win --example local_store -- <folder> [<port> [<how many> [<seconds> [<a store>]]]]`
//!
//! Each package takes that many seconds to come, a piece at a time, so that several can be asked for meanwhile. `<a store>` is
//! a folder with the `index.json` of a store and, under any name, the pictures it lists: its plug-ins are listed then, with
//! their pages and pictures, and each package is as empty as the shell plug-in's.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use ft_plugin_core::manifest::{self, English, Manifest};
use ft_plugin_store::index::{self, EntryFile, File, PackageFile};
use ft_plugin_store::{zip, RELEASES};
use ft_update_core::hex;
use ft_update_win::crypto::{sha256, KeyPair};

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(folder) = args.next() else {
        eprintln!("usage: local_store <folder> [<port> [<how many> [<seconds> [<a store>]]]]");
        std::process::exit(2);
    };
    let port: u16 = args.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    let many: usize = args.next().and_then(|p| p.parse().ok()).unwrap_or(1);
    let held = Duration::from_secs(args.next().and_then(|p| p.parse().ok()).unwrap_or(0));
    let like = args.next();
    let folder = Path::new(&folder);
    std::fs::create_dir_all(folder).expect("the folder");
    let listener = TcpListener::bind(("127.0.0.1", port)).expect("a loopback port");
    let port = listener.local_addr().expect("the address").port();
    let releases = format!("http://127.0.0.1:{port}/r");

    // Each shell plug-in: a manifest and a program that is no plug-in (this one: started without a folder it ends at
    // once), with a licence file, deflated.
    let program = std::env::current_exe().and_then(std::fs::read).expect("this program's own file");
    let (list, packages) = match &like {
        Some(like) => listed(Path::new(like), &program, &releases),
        None => {
            let (plugins, packages) = (1..=many).map(|n| shell(n, &program, &releases)).unzip();
            (File { plugins, ..File::default() }, packages)
        }
    };
    let index_text = index::encode(&File { v: index::FORMAT, generated: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0), ..list });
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
            let response = match files.iter().find(|(p, _)| p == path) {
                Some((_, body)) => {
                    let mut r = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).into_bytes();
                    if path.ends_with(".zip") && !held.is_zero() {
                        let _ = stream.write_all(&r);
                        for piece in body.chunks(body.len() / PIECES + 1) {
                            std::thread::sleep(held / PIECES as u32);
                            let _ = stream.write_all(piece);
                        }
                        return;
                    }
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

/// How many pieces a package comes in.
const PIECES: usize = 40;

/// The list that `index.json` in folder `like` is, with a package for each of its plug-ins, and the pictures it names that
/// are there.
fn listed(like: &Path, program: &[u8], releases: &str) -> (File, Vec<(String, Vec<u8>)>) {
    let text = std::fs::read_to_string(like.join("index.json")).expect("the store's index.json").replace(RELEASES, releases);
    let list: File = serde_json::from_str(&text).expect("an index");
    let mut pictures = HashMap::new();
    let mut folders = vec![like.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for file in std::fs::read_dir(folder).expect("a folder").flatten() {
            // What is only a link to elsewhere is neither here.
            let Ok(kind) = file.file_type() else { continue };
            if kind.is_dir() {
                folders.push(file.path());
            } else if let Some(bytes) = kind.is_file().then(|| std::fs::read(file.path()).ok()).flatten() {
                pictures.insert(hex::encode(&sha256(&bytes).expect("a hash")), bytes);
            }
        }
    }
    let base = releases.strip_suffix("/r").expect("where the releases are");
    let mut files = Vec::new();
    let mut serve = |url: &str, sha256: &str| files.extend(pictures.get(sha256).map(|bytes| (url.replacen(base, "", 1), bytes.clone())));
    find(&list.news, &mut serve);
    list.plugins.iter().for_each(|e| find(&e.page, &mut serve));
    let plugins = list.plugins.into_iter().map(|e| {
        let (mut made, package) = shell_of(Manifest { id: e.id.clone(), name: e.name.clone(), version: e.version.clone(), description: e.description.clone(), keywords: e.keywords.clone(), background: e.background, en: e.en.clone(), ..manifest_of(1) }, program, releases);
        (made.page, made.author) = (e.page, e.author);
        files.push(package);
        made
    });
    let plugins = plugins.collect();
    (File { plugins, news: list.news, collections: list.collections, ..File::default() }, files)
}

/// Each picture that `page`, or another part of the list, names.
fn find(page: &serde_json::Value, each: &mut dyn FnMut(&str, &str)) {
    match page {
        serde_json::Value::Object(o) => {
            if let (Some(url), Some(sha256)) = (o.get("url").and_then(|v| v.as_str()), o.get("sha256").and_then(|v| v.as_str())) {
                each(url, sha256);
            }
            o.values().for_each(|v| find(v, each));
        }
        serde_json::Value::Array(all) => all.iter().for_each(|v| find(v, each)),
        _ => {}
    }
}

/// The `n`th shell plug-in as the index lists it, and its package under the path it is served at.
fn shell(n: usize, program: &[u8], releases: &str) -> (EntryFile, (String, Vec<u8>)) {
    shell_of(manifest_of(n), program, releases)
}

fn manifest_of(n: usize) -> Manifest {
    let of = if n == 1 { String::new() } else { n.to_string() };
    Manifest {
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
    }
}

/// The plug-in `m` with a program that does not answer.
fn shell_of(m: Manifest, program: &[u8], releases: &str) -> (EntryFile, (String, Vec<u8>)) {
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
