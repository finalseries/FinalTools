//! Writes the third-party notices the 关于 page shows (04-preferences' REQ-436, decision D13) into `OUT_DIR`, so no
//! licence text of another project is committed. The packages are those `Cargo.lock` says the root package reaches;
//! each registry package's licence files are read from the source Cargo already unpacked for the build, so nothing is
//! fetched and an `--offline` build works. Identical licence texts are written once, with every package they cover.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

struct Package {
    name: String,
    version: String,
    registry: bool,
    deps: Vec<String>,
}

fn main() {
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("cargo sets OUT_DIR")).join("notices.txt");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=CARGO_HOME");
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"));
    let text = match find_lock(&manifest) {
        Some(lock) => {
            println!("cargo:rerun-if-changed={}", lock.display());
            notices(&std::fs::read_to_string(&lock).unwrap_or_default())
        }
        None => {
            println!("cargo:warning=Cargo.lock not found; the notices list no package");
            notices("")
        }
    };
    std::fs::write(&out, text).expect("OUT_DIR is writable");
    // An example that runs GPUI imports what only Common Controls v6 has, so it needs the program's own manifest.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        let program = manifest.join("../../src/finaltools.manifest");
        println!("cargo:rerun-if-changed={}", program.display());
        println!("cargo:rustc-link-arg-examples=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg-examples=/MANIFESTINPUT:{}", program.display());
    }
}

fn find_lock(from: &Path) -> Option<PathBuf> {
    from.ancestors().map(|d| d.join("Cargo.lock")).find(|p| p.is_file())
}

/// The value of a `key = "value"` line.
fn quoted_value(line: &str, key: &str) -> Option<String> {
    let rest = line.strip_prefix(key)?.trim_start().strip_prefix('=')?.trim();
    Some(rest.trim_matches('"').to_string())
}

/// The packages of a `Cargo.lock`, in its order.
fn parse_lock(lock: &str) -> Vec<Package> {
    let mut packages = Vec::new();
    let mut current: Option<Package> = None;
    let mut in_deps = false;
    for raw in lock.lines() {
        let line = raw.trim();
        if line == "[[package]]" {
            packages.extend(current.take());
            current = Some(Package { name: String::new(), version: String::new(), registry: false, deps: Vec::new() });
            in_deps = false;
            continue;
        }
        let Some(p) = current.as_mut() else { continue };
        if in_deps {
            if line.starts_with(']') {
                in_deps = false;
            } else if let Some(d) = line.trim_end_matches(',').strip_prefix('"').and_then(|d| d.strip_suffix('"')) {
                p.deps.push(d.to_string());
            }
            continue;
        }
        if let Some(v) = quoted_value(line, "name") {
            p.name = v;
        } else if let Some(v) = quoted_value(line, "version") {
            p.version = v;
        } else if let Some(v) = quoted_value(line, "source") {
            p.registry = v.starts_with("registry+") || v.starts_with("sparse+");
        } else if line.starts_with("dependencies") && line.ends_with('[') {
            in_deps = true;
        } else if line.starts_with("dependencies") {
            // A list on one line.
            if let Some(list) = line.split_once('[').map(|(_, r)| r.trim_end_matches(']')) {
                p.deps.extend(list.split(',').map(|d| d.trim().trim_matches('"').to_string()).filter(|d| !d.is_empty()));
            }
        }
    }
    packages.extend(current);
    packages
}

/// The packages the root package reaches, by index, root excluded.
fn reached(packages: &[Package]) -> BTreeSet<usize> {
    let root = ["finaltools", "ft-launcher-win"].iter().find_map(|r| packages.iter().position(|p| p.name == *r));
    let mut seen = BTreeSet::new();
    let Some(root) = root else { return seen };
    let mut stack = vec![root];
    while let Some(i) = stack.pop() {
        for d in &packages[i].deps {
            // `name`, or `name version`, or `name version (source)` when names repeat.
            let mut words = d.split_whitespace();
            let name = words.next().unwrap_or_default();
            let version = words.next();
            let found = packages.iter().position(|p| p.name == name && version.is_none_or(|v| p.version == v));
            if let Some(j) = found {
                if seen.insert(j) {
                    stack.push(j);
                }
            }
        }
    }
    seen.remove(&root);
    seen
}

/// Cargo's unpacked registry sources: `$CARGO_HOME/registry/src/<index>/`.
fn source_roots() -> Vec<PathBuf> {
    let home = std::env::var_os("CARGO_HOME").map(PathBuf::from).or_else(|| {
        std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(|h| PathBuf::from(h).join(".cargo"))
    });
    let Some(home) = home else { return Vec::new() };
    let Ok(dirs) = std::fs::read_dir(home.join("registry").join("src")) else { return Vec::new() };
    let mut roots: Vec<PathBuf> = dirs.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    roots.sort();
    roots
}

fn is_licence_file(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    ["license", "licence", "copying", "notice", "unlicense"].iter().any(|p| n.starts_with(p))
}

/// The `license` expression of a package's manifest, if it gives one.
fn licence_expression(dir: &Path) -> Option<String> {
    let manifest = std::fs::read_to_string(dir.join("Cargo.toml")).ok()?;
    manifest.lines().find_map(|l| quoted_value(l.trim(), "license"))
}

/// A package's licence files, by file name.
fn licence_files(dir: &Path) -> Vec<(String, String)> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut files: Vec<(String, String)> = entries
        .flatten()
        .filter(|e| e.path().is_file())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if !is_licence_file(&name) {
                return None;
            }
            let text = std::fs::read_to_string(e.path()).ok()?;
            Some((name, text.replace("\r\n", "\n").trim_end().to_string()))
        })
        .collect();
    files.sort();
    files
}

/// A line for each package, then the texts, each after the packages it covers. The page says so in its own language:
/// nothing here is in one.
fn notices(lock: &str) -> String {
    let packages = parse_lock(lock);
    let roots = source_roots();
    let mut list = String::new();
    // Each distinct text, with the packages (and file names) it covers.
    let mut texts: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut order: HashMap<String, usize> = HashMap::new();
    for i in reached(&packages) {
        let p = &packages[i];
        if !p.registry {
            continue;
        }
        let label = format!("{} {}", p.name, p.version);
        let dir = roots.iter().map(|r| r.join(format!("{}-{}", p.name, p.version))).find(|d| d.is_dir());
        let Some(dir) = dir else {
            println!("cargo:warning=no unpacked source for {label}; its notice lists the name only");
            list.push_str(&format!("{label}: NOASSERTION (no license file)\n"));
            continue;
        };
        let expression = licence_expression(&dir).unwrap_or_else(|| "NOASSERTION".to_string());
        list.push_str(&format!("{label}: {expression}\n"));
        for (file, text) in licence_files(&dir) {
            let n = order.len();
            order.entry(text.clone()).or_insert(n);
            texts.entry(text).or_default().push(format!("{label} ({file})"));
        }
    }
    let mut out = list;
    let mut by_order: Vec<(usize, &String, &Vec<String>)> = texts.iter().map(|(t, who)| (order[t], t, who)).collect();
    by_order.sort();
    for (_, text, who) in by_order {
        out.push_str("\n――――――――\n");
        out.push_str(&who.join(", "));
        out.push_str("\n\n");
        out.push_str(text);
        out.push('\n');
    }
    out
}
