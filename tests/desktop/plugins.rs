//! Plug-ins PR 3: the store through the real launcher, against a server of the test's own on 127.0.0.1 that stands
//! in for the plug-in repository (`store-test.txt` in the data folder points the test build at it; a normal build
//! never reads that file). The index is signed with a key pair made in the test, never the owner's. The plug-in is a
//! shell: a manifest and a program of the system's that is no plug-in. As the update's tests, `open_page` summons the GPUI input
//! window by its hotkey, types the pinyin of 设置 and presses Enter, then drives the management centre through
//! `WM_TEST_FORM` and `WM_TEST_SETTINGS` and reads its state lines.

use ft_launcher_win::app::plugin_core::manifest::{self, Manifest};
use ft_launcher_win::app::plugin_store::index::{self, EntryFile, File, PackageFile};
use ft_launcher_win::app::plugin_store::{install, record, text, zip};
use ft_launcher_win::app::update_core::hex;
use ft_launcher_win::app::update_win::crypto::{self, KeyPair};
use ft_launcher_win::app::{STORE_TEST_FILE, WM_TEST_FORM, WM_TEST_SETTINGS};
use ft_launcher_win::centre::apps;
use ft_launcher_win::centre::general::{ID_PLUGIN_UPDATE, ID_STORE};
use ft_launcher_win::centre::plugins::ids;
use ft_launcher_win::windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use ft_launcher_win::windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
use ft_launcher_win::windows::Win32::Graphics::Gdi::{
    CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SelectObject, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HDC,
};
use ft_launcher_core::{catalog::EntryKey, persist, placement, session::PIN_PLACE, user::{QueryUse, UserData}};
use ft_launcher_win::windows::Win32::UI::Input::KeyboardAndMouse::{VK_A, VK_APPS, VK_BACK, VK_CONTROL, VK_DOWN, VK_END, VK_ESCAPE, VK_F5, VK_LEFT, VK_P, VK_RETURN, VK_RIGHT};
use ft_launcher_win::windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, PostMessageW};

use crate::desktop::update::{arrived, click, close_settings, open_page, query, says, show_page, Answer, Server};
use crate::kit::*;

const QUERY: usize = 5;
const CHOOSE: usize = 2;
const INDEX_PATH: &str = "/releases/download/store-index/index.json";
const SIG_PATH: &str = "/releases/download/store-index/index.json.sig";
const PACKAGE_PATH: &str = "/releases/download/shell-v0.1.0/shell-0.1.0.zip";
const NEWER_PATH: &str = "/releases/download/shell-v0.2.0/shell-0.2.0.zip";

fn shell_manifest() -> Manifest {
    Manifest {
        api: ft_launcher_win::app::plugin_core::API,
        id: "shell".into(),
        name: "空壳插件".into(),
        version: "0.1.0".into(),
        author: "FinalTools".into(),
        description: "走查用的空壳插件。".into(),
        keywords: vec!["shell".into(), "空壳".into()],
        amounts: Vec::new(),
        entry: "shell.exe".into(),
        permissions: Default::default(),
        panel: true,
        background: false,
        may_stay: false,
        large: false,
        gauges: false,
        strip: false,
        settings: false,
        answers: None,
        hosted: false,
        lines: false,
        previews: false,
        icon: None,
        app: None,
        account: None,
        close_first: false,
        memory: None,
        removal: None,
        en: None,
    }
}

/// Version 0.2.0 of the shell plug-in, which starts to run all the time.
fn newer_manifest() -> Manifest {
    Manifest { version: "0.2.0".into(), background: true, ..shell_manifest() }
}

fn package_of(m: &Manifest) -> Vec<u8> {
    let text = manifest::encode(m);
    let program = std::fs::read(std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join(r"System32\sort.exe")).unwrap();
    zip::write(&[(manifest::FILE, text.as_bytes()), ("shell.exe", &program), ("LICENSE", b"MIT OR Apache-2.0")], true)
}

fn package() -> Vec<u8> {
    package_of(&shell_manifest())
}

/// The index of the shell plug-in and its signature, for a server at `releases`.
fn signed_index(pair: &KeyPair, releases: &str, package: &[u8]) -> (String, String) {
    signed_index_of(pair, releases, &shell_manifest(), PACKAGE_PATH, package)
}

/// The index listing `m` with its package at `path`, and its signature.
fn signed_index_of(pair: &KeyPair, releases: &str, m: &Manifest, path: &str, package: &[u8]) -> (String, String) {
    signed_index_all(pair, releases, &[(m, path, package)])
}

/// The index listing each of these with its package at that path, and its signature.
fn signed_index_all(pair: &KeyPair, releases: &str, listed: &[(&Manifest, &str, &[u8])]) -> (String, String) {
    let entry = |&(m, path, package): &(&Manifest, &str, &[u8])| EntryFile {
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
        app: m.app.clone(),
        en: m.en.clone(),
        page: Default::default(),
        package: PackageFile { url: format!("{releases}{}", &path["/releases".len()..]), size: package.len() as u64, sha256: hex::encode(&crypto::sha256(package).unwrap()) },
    };
    let text = index::encode(&File { v: index::FORMAT, generated: 1, plugins: listed.iter().map(entry).collect(), ..File::default() });
    let sig = pair.sign(&crypto::sha256(text.as_bytes()).unwrap()).unwrap();
    (text, index::encode_signature(&sig))
}

/// `plugins\t<switch>\t<index>\t<job>\t<line>` and the `plugin\t…` lines of one complete state file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct StoreLines {
    switch: String,
    index: String,
    job: String,
    line: String,
    plugins: Vec<Vec<String>>,
}

fn store_lines(setup: &Setup) -> Option<StoreLines> {
    let text = std::fs::read_to_string(setup.state_file()).ok()?;
    if !text.lines().any(|l| l.starts_with("catalog\t")) {
        return None;
    }
    let mut out = StoreLines::default();
    let mut seen = false;
    for l in text.lines() {
        if let Some(rest) = l.strip_prefix("plugins\t") {
            let f: Vec<&str> = rest.split('\t').collect();
            out.switch = f.first().copied().unwrap_or("").to_string();
            out.index = f.get(1).copied().unwrap_or("").to_string();
            out.job = f.get(2).copied().unwrap_or("").to_string();
            out.line = f.get(3).copied().unwrap_or("").to_string();
            seen = true;
        } else if let Some(rest) = l.strip_prefix("plugin\t") {
            out.plugins.push(rest.split('\t').map(str::to_string).collect());
        }
    }
    seen.then_some(out)
}

fn wait_store(l: &Launcher, setup: &Setup, what: &str, pred: impl Fn(&StoreLines) -> bool) -> StoreLines {
    let mut last = None;
    let ok = wait_until(WAIT, || {
        if windows_of_process(ft_launcher_win::centre::CLASS, l.pid()).into_iter().any(is_shown) {
            l.command(WM_TEST_SETTINGS, QUERY);
        }
        last = store_lines(setup);
        last.as_ref().is_some_and(&pred)
    });
    assert!(ok, "{what}: not reached; last store lines {last:?}\n{}", desk_report());
    last.unwrap()
}

/// Posts a choice of row `row` of list `id`.
fn choose(l: &Launcher, id: u32, row: usize) {
    let wp = id as usize | (CHOOSE << 16) | (row << 24);
    // SAFETY: posting a message with no pointers to this test's own launcher window.
    unsafe { PostMessageW(Some(l.hwnd), WM_TEST_FORM, WPARAM(wp), LPARAM(0)) }.expect("the post");
}

/// The walk's pictures: with `FT_WALK_CAPTURES` naming a folder (outside the repository), the centre window
/// is saved there as `<n>-<name>.png` after a short settle; without it nothing is captured.
fn capture(l: &Launcher, name: &str) {
    let Ok(folder) = std::env::var("FT_WALK_CAPTURES") else { return };
    let Some(h) = windows_of_process(ft_launcher_win::centre::CLASS, l.pid()).into_iter().find(|h| is_shown(*h)) else { return };
    std::thread::sleep(std::time::Duration::from_millis(600));
    let Some((w, h_px, bgra)) = grab(h) else { return };
    let n = std::fs::read_dir(&folder).map(|d| d.count()).unwrap_or(0) + 1;
    let _ = std::fs::create_dir_all(&folder);
    let _ = std::fs::write(std::path::Path::new(&folder).join(format!("{n:02}-{name}.png")), png(w, h_px, &bgra));
}

/// Window `h` as it draws itself, whatever lies over it: a person's own windows may, and are never captured. Cut to its
/// visible frame (DWM's extended frame bounds, so without the invisible resize border), top row first, BGRA.
fn grab(h: HWND) -> Option<(u32, u32, Vec<u8>)> {
    #[link(name = "user32")]
    extern "system" {
        fn PrintWindow(hwnd: HWND, hdc: HDC, flags: u32) -> i32;
    }
    /// What the graphics card draws too.
    const PW_RENDERFULLCONTENT: u32 = 2;
    let (mut all, mut r) = (RECT::default(), RECT::default());
    // SAFETY: plain queries and GDI objects made and released here, on a window of this test's own process.
    let px = unsafe {
        GetWindowRect(h, &mut all).ok()?;
        if DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, (&mut r as *mut RECT).cast(), std::mem::size_of::<RECT>() as u32).is_err() {
            r = all;
        }
        let (w, ht) = ((all.right - all.left).max(1), (all.bottom - all.top).max(1));
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let bmp = CreateCompatibleBitmap(screen, w, ht);
        let old = SelectObject(mem, bmp.into());
        let ok = PrintWindow(h, mem, PW_RENDERFULLCONTENT) != 0;
        let mut info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -ht, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() };
        let mut px = vec![0u8; (w * ht * 4) as usize];
        let rows = GetDIBits(mem, bmp, 0, ht as u32, Some(px.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
        SelectObject(mem, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        (ok && rows == ht).then_some(px)?
    };
    // Both are in the screen's own pixels: `serial` makes this process per-monitor DPI aware. They were asked for one after
    // the other, so a window that moved between may leave nothing to cut to.
    let (left, top, right, bottom) = (r.left.max(all.left), r.top.max(all.top), r.right.min(all.right), r.bottom.min(all.bottom));
    if left >= right || top >= bottom {
        return None;
    }
    let (w, ht) = ((right - left) as usize, (bottom - top) as usize);
    let (x, y, row) = ((left - all.left) as usize, (top - all.top) as usize, (all.right - all.left) as usize);
    let cut = (y..y + ht).flat_map(|n| px[(n * row + x) * 4..(n * row + x + w) * 4].iter().copied()).collect();
    Some((w as u32, ht as u32, cut))
}

/// A PNG of BGRA pixels: RGB, 8 bits, the image data in stored (uncompressed) deflate blocks.
fn png(w: u32, h: u32, bgra: &[u8]) -> Vec<u8> {
    let mut raw = Vec::with_capacity((w * h * 3 + h) as usize);
    for row in bgra.chunks(w as usize * 4) {
        raw.push(0);
        for p in row.chunks(4) {
            raw.extend_from_slice(&[p[2], p[1], p[0]]);
        }
    }
    let mut z = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(65_535).collect();
    for (i, b) in blocks.iter().enumerate() {
        z.push(u8::from(i + 1 == blocks.len()));
        z.extend_from_slice(&(b.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(b.len() as u16)).to_le_bytes());
        z.extend_from_slice(b);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &x in &raw {
        a = (a + u32::from(x)) % 65_521;
        b = (b + a) % 65_521;
    }
    z.extend_from_slice(&((b << 16) | a).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |kind: &[u8], data: &[u8]| {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend_from_slice(data);
        out.extend_from_slice(&body);
        out.extend_from_slice(&zip::crc32(&body).to_be_bytes());
    };
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(b"IHDR", &ihdr);
    chunk(b"IDAT", &z);
    chunk(b"IEND", &[]);
    out
}

/// Whether the page shows `text` as a heading (the state file's `heading_<n>` lines).
fn headed(m: &std::collections::BTreeMap<String, String>, text: &str) -> bool {
    m.iter().any(|(k, v)| k.starts_with("heading_") && v == text)
}

fn read_record(setup: &Setup) -> Option<record::Record> {
    record::decode(&std::fs::read_to_string(setup.data.join(record::FILE)).ok()?).ok()
}

/// The store through the pages: nothing fetched at start; 商店 opened fetches the index and its signature once and
/// lists the shell plug-in; its row leads to its page, whose 安装 asks first and says what a plug-in can do; 安装 there fetches the package
/// and puts it under `plugins/shell/`; 我的扩展 lists it, 停用 and 启用 put it on and take it off `plugins/disabled.txt`; 检查扩展更新 finds 0.2.0,
/// which starts to run all the time: that, the source and what a plug-in can do are shown, 更新 asks again
/// and fetches nothing until 更新 there; a 检查扩展更新 that fails keeps the list under 刷新失败; 移除… asks, 移除 removes
/// the folder and the entry; a folder that does not load (found by the rescan after the removal) stands apart with
/// the reason, no version and nothing to enable, says the list has nothing to reinstall it from, and 移除 removes it;
/// 允许连接扩展商店 off on 常规 makes 刷新 dead and no request goes out; after a restart with `plugins/disabled.txt`
/// unreadable (a folder in its place), the installed plug-in is shown 状态未知, never on, with the line that says why.
#[test]
fn p01_the_store_lists_installs_disables_and_removes_a_plug_in() {
    let _one = serial();
    let _desk = Desk::new();
    let pair = KeyPair::generate().unwrap();
    let package = package();
    let server = Server::start(vec![]);
    let (index_text, sig_text) = signed_index(&pair, &server.releases(), &package);
    server.set(vec![(INDEX_PATH, Answer::ok(index_text)), (SIG_PATH, Answer::ok(sig_text)), (PACKAGE_PATH, Answer::ok(package))]);
    let setup = Setup::new("plugins-p01");
    std::fs::write(setup.data.join(STORE_TEST_FILE), format!("url\t{}\nkey\t{}\n", server.releases(), hex::encode(&pair.public().unwrap()))).unwrap();
    let l = setup.start_test_build();
    let s = wait_store(&l, &setup, "the store's state at start", |s| s.switch == "on");
    assert_eq!((s.index.as_str(), s.job.as_str(), s.plugins.len()), ("none", "idle", 0), "{s:?}");
    assert!(server.paths().is_empty(), "nothing fetched at start: {:?}", server.paths());

    // 商店 opened: the index and its signature, once; the shell plug-in listed.
    open_page(&l, &setup, text::STORE.s());
    let s = wait_store(&l, &setup, "the index fetched", |s| s.index == "ready:1" && s.job == "idle");
    assert_eq!(s.plugins.len(), 0);
    assert_eq!(server.paths(), vec![INDEX_PATH.to_string(), SIG_PATH.to_string()]);
    let m = query(&l, &setup, "the list and the status", |m| m.values().any(|v| v.starts_with("1 个 · ")));
    assert!(says(&m, text::SOURCE), "{m:?}");
    // The row chosen: the plug-in's page. 安装 on it asks first, and says what a plug-in can do.
    choose(&l, ids::STORE_LIST, 0);
    query(&l, &setup, "its page", |m| headed(m, "空壳插件") && says(m, text::version_of("0.1.0")) && says(m, text::try_it("shell")));
    capture(&l, "store-page");
    click(&l, ids::GET);
    let m = query(&l, &setup, "what asks first", |m| says(m, text::TRUST));
    assert!(headed(&m, &text::ask(text::INSTALL.s(), "空壳插件")), "{m:?}");
    assert_eq!(server.paths().len(), 2, "nothing more fetched yet");
    assert!(!says(&m, text::BACKGROUND), "{m:?}");
    capture(&l, "store-ask");
    // 安装 there: the package fetched, verified and installed.
    click(&l, ids::INSTALL);
    let s = wait_store(&l, &setup, "installed", |s| s.plugins.iter().any(|p| p[0] == "shell" && p[1] == "0.1.0" && p[2] == "on"));
    assert_eq!(s.line, text::installed("空壳插件", &ft_launcher_win::app::plugin_core::version::Version { major: 0, minor: 1, patch: 0 }));
    assert_eq!(server.paths(), vec![INDEX_PATH.to_string(), SIG_PATH.to_string(), PACKAGE_PATH.to_string()]);
    let folder = install::folder(&setup.data).join("shell");
    assert!(folder.join(manifest::FILE).is_file() && folder.join("shell.exe").is_file() && folder.join("LICENSE").is_file(), "the files under plugins/shell");
    assert!(!install::folder(&setup.data).join(install::STAGING).join("shell-").exists());
    assert!(wait_until(WAIT, || read_record(&setup).is_some_and(|r| r.plugins.contains_key("shell"))), "plugins.json has the plug-in");
    query(&l, &setup, "the page says it is installed, and how to open it", |m| says(m, &s.line) && says(m, text::try_it("shell")));
    capture(&l, "store-installed");

    // 我的扩展: the row; 停用 then 启用; the keywords.
    show_page(&l, &setup, text::INSTALLED.s());
    choose(&l, ids::INSTALLED_LIST, 0);
    let m = query(&l, &setup, "the installed details", |m| says(m, "0.1.0 · FinalTools"));
    assert!(headed(&m, "空壳插件"), "{m:?}");
    click(&l, ids::ENABLE);
    wait_store(&l, &setup, "disabled", |s| s.plugins.iter().any(|p| p[0] == "shell" && p[2] == "off"));
    let disabled = install::folder(&setup.data).join(install::DISABLED);
    assert!(wait_until(WAIT, || std::fs::read_to_string(&disabled).is_ok_and(|t| t == "shell\n")), "plugins/disabled.txt lists it");
    click(&l, ids::ENABLE);
    wait_store(&l, &setup, "enabled again", |s| s.plugins.iter().any(|p| p[0] == "shell" && p[2] == "on"));
    assert!(wait_until(WAIT, || std::fs::read_to_string(&disabled).is_ok_and(|t| t.is_empty())), "plugins/disabled.txt no longer lists it");

    // 检查扩展更新: 0.2.0 is listed, which runs all the time, as the installed version does not.
    let newer = newer_manifest();
    let newer_package = package_of(&newer);
    let (index2, sig2) = signed_index_of(&pair, &server.releases(), &newer, NEWER_PATH, &newer_package);
    server.set(vec![(INDEX_PATH, Answer::ok(index2)), (SIG_PATH, Answer::ok(sig2)), (NEWER_PATH, Answer::ok(newer_package))]);
    click(&l, ids::CHECK_UPDATES);
    assert!(wait_until(WAIT, || server.paths().len() == 5), "the index and its signature fetched again: {:?}", server.paths());
    wait_store(&l, &setup, "the newer index taken", |s| s.index == "ready:1" && s.job == "idle");
    choose(&l, ids::INSTALLED_LIST, 0);
    let m = query(&l, &setup, "what the update does", |m| says(m, text::BACKGROUND));
    assert!(says(&m, "0.1.0 → 0.2.0 · FinalTools") && says(&m, text::SOURCE) && says(&m, text::TRUST), "{m:?}");
    capture(&l, "installed-update-details");
    // 更新 asks first, since the new version starts to run all the time, and nothing is fetched until 更新 there.
    let v020 = ft_launcher_win::app::plugin_core::version::Version { major: 0, minor: 2, patch: 0 };
    click(&l, ids::UPDATE);
    query(&l, &setup, "the update's confirm", |m| says(m, text::starts_to_stay("空壳插件", &v020)));
    capture(&l, "update-confirm");
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert_eq!(server.paths().len(), 5, "nothing fetched before the confirm: {:?}", server.paths());
    click(&l, ids::INSTALL);
    let s = wait_store(&l, &setup, "updated", |s| s.plugins.iter().any(|p| p[0] == "shell" && p[1] == "0.2.0" && p[2] == "on"));
    assert_eq!(s.line, text::updated("空壳插件", &v020));
    query(&l, &setup, "the updated line shown", |m| says(m, text::updated("空壳插件", &v020)));
    capture(&l, "updated");
    assert_eq!(server.paths().last().map(String::as_str), Some(NEWER_PATH));
    assert!(!install::folder(&setup.data).join(install::STAGING).exists() || std::fs::read_dir(install::folder(&setup.data).join(install::STAGING)).unwrap().next().is_none(), "nothing left under staging");
    // A 检查扩展更新 that fails (the index is gone): the list stays, under 刷新失败 and the reason.
    server.set(vec![]);
    click(&l, ids::CHECK_UPDATES);
    wait_store(&l, &setup, "the refresh failed", |s| s.index == "stale:1" && s.job == "idle");
    query(&l, &setup, "刷新失败 shown", |m| says(m, text::refresh_failed(&text::http(404))));
    // 商店 then 我的扩展 again: a new visit of the page, which starts scrolled to the top, so the status line with
    // 刷新失败 is in view for the picture.
    show_page(&l, &setup, text::STORE.s());
    query(&l, &setup, "刷新失败 shown on 商店 too", |m| says(m, text::refresh_failed(&text::http(404))));
    show_page(&l, &setup, text::INSTALLED.s());
    query(&l, &setup, "刷新失败 shown on the page shown again", |m| says(m, text::refresh_failed(&text::http(404))));
    capture(&l, "refresh-failed");
    choose(&l, ids::INSTALLED_LIST, 0);
    query(&l, &setup, "the row chosen again", |m| says(m, "0.2.0 · FinalTools"));
    assert_eq!(server.paths().len(), 7, "the index asked for once, the signature not: {:?}", server.paths());

    // 移除… asks; 移除 removes the folder and the entry.
    click(&l, ids::REMOVE);
    query(&l, &setup, "the confirm", |m| says(m, text::confirm_remove("空壳插件")));
    capture(&l, "remove-confirm");
    // A folder that does not load, there before the removal's rescan: a manifest that is not one.
    let bad = install::folder(&setup.data).join("broken");
    std::fs::create_dir_all(&bad).unwrap();
    std::fs::write(bad.join(manifest::FILE), "not a manifest").unwrap();
    click(&l, ids::CONFIRM_REMOVE);
    let s = wait_store(&l, &setup, "removed", |s| !s.plugins.iter().any(|p| p[0] == "shell"));
    assert_eq!(s.line, text::removed("空壳插件"));
    assert!(!folder.exists(), "the folder is gone");
    assert!(wait_until(WAIT, || read_record(&setup).is_some_and(|r| !r.plugins.contains_key("shell"))), "plugins.json forgot the plug-in");

    // The folder that does not load: its own row, the reason, no version, nothing to enable; the list in hand has no
    // such plug-in, so the page says so and 移除 is the one thing to do.
    assert_eq!(s.plugins, vec![vec!["broken".to_string(), "-".into(), "broken".into(), String::new()]], "{s:?}");
    choose(&l, ids::INSTALLED_LIST, 0);
    let m = query(&l, &setup, "the broken details", |m| says(m, text::NOT_IN_STORE));
    assert!(headed(&m, "broken") && m.values().any(|v| v.starts_with("无法加载：")), "{m:?}");
    assert!(!m.values().any(|v| v.ends_with(" · FinalTools")), "no version: {m:?}");
    capture(&l, "broken");
    click(&l, ids::REMOVE);
    query(&l, &setup, "the broken one's confirm", |m| says(m, text::confirm_remove("broken")));
    click(&l, ids::CONFIRM_REMOVE);
    let s = wait_store(&l, &setup, "the broken one removed", |s| s.plugins.is_empty());
    assert_eq!(s.line, text::removed("broken"));
    assert!(!bad.exists(), "its folder is gone");

    // 常规: the switch off; 商店's 刷新 then makes no request.
    show_page(&l, &setup, "常规");
    query(&l, &setup, "the switch shown", |m| m.values().any(|v| v.starts_with(text::SWITCH_NOTE.s())));
    click(&l, ID_STORE);
    wait_store(&l, &setup, "the switch off", |s| s.switch == "off");
    assert!(wait_until(WAIT, || read_record(&setup).is_some_and(|r| !r.store_allowed)), "plugins.json says off");
    show_page(&l, &setup, text::STORE.s());
    query(&l, &setup, "the page says the store is off", |m| says(m, text::STORE_OFF));
    capture(&l, "store-off");
    click(&l, ids::REFRESH);
    std::thread::sleep(std::time::Duration::from_millis(800));
    assert_eq!(server.paths().len(), 7, "no request with the switch off: {:?}", server.paths());
    close_settings(&l);
    l.quit();

    // The list of plug-ins turned off cannot be read (a folder in its place): unknown, never "nothing is off". The
    // shell plug-in put back under `plugins/` while the launcher is closed, then a start.
    let p = ft_launcher_win::app::plugin_store::package::read(&package_of(&shell_manifest())).unwrap();
    install::install(&install::StdFs, &install::folder(&setup.data), &p, "9").unwrap();
    let _ = std::fs::remove_file(&disabled);
    std::fs::create_dir_all(&disabled).unwrap();
    let l = setup.start_test_build();
    wait_store(&l, &setup, "the state unknown at start", |s| s.plugins.iter().any(|p| p[0] == "shell" && p[2] == "unknown"));
    open_page(&l, &setup, text::INSTALLED.s());
    choose(&l, ids::INSTALLED_LIST, 0);
    // The row's mark (状态未知) is in the picture; the state line above says `unknown`, and the page says why. It says
    // so before a row is chosen too, so the row's details are waited for.
    query(&l, &setup, "状态未知 said over the row's details", |m| says(m, text::STATE_UNKNOWN) && headed(m, "空壳插件"));
    capture(&l, "state-unknown");
    assert!(disabled.is_dir(), "nothing written over it");
    close_settings(&l);
    l.quit();
}

// ------------------------------------------------------------------------------------------------ #61 on the store

/// The input window's plug-in lines from the state file: the plug-in rows shown and the selected one, the open panel's
/// plug-in.
#[derive(Debug, Default, PartialEq)]
struct PanelLines {
    rows: usize,
    selected: Option<usize>,
    panel: Option<String>,
    notice: Option<String>,
}

fn panel_lines(setup: &Setup) -> Option<PanelLines> {
    let text = std::fs::read_to_string(setup.state_file()).ok()?;
    let mut out = PanelLines::default();
    let mut seen = false;
    for l in text.lines() {
        if let Some(rest) = l.strip_prefix("plugin_rows\t") {
            let mut fields = rest.split('\t');
            out.rows = fields.next()?.parse().ok()?;
            out.selected = fields.next()?.parse().ok();
            seen = true;
        } else if let Some(rest) = l.strip_prefix("plugin_panel\t") {
            out.panel = Some(rest.to_string());
        } else if let Some(rest) = l.strip_prefix("plugin_notice\t") {
            out.notice = Some(rest.to_string());
        }
    }
    seen.then_some(out)
}

fn wait_panel(setup: &Setup, what: &str, pred: impl Fn(&PanelLines) -> bool) -> PanelLines {
    let mut last = None;
    let ok = wait_until(WAIT, || {
        last = panel_lines(setup);
        last.as_ref().is_some_and(&pred)
    });
    assert!(ok, "{what}: not reached; last {last:?}\n{}", desk_report());
    last.unwrap()
}

/// The input window summoned with `text` typed into an empty box.
fn typed(l: &Launcher, text: &str) {
    emptied(l);
    l.search(text);
}

/// The input window with nothing typed in it.
fn emptied(l: &Launcher) {
    // The key that shows it would hide it.
    if !l.shown() {
        l.summon();
    }
    send_keys(&[key_input(VK_CONTROL, false), key_input(VK_A, false), key_input(VK_A, true), key_input(VK_CONTROL, true)]);
    press(VK_BACK);
    l.wait("the box empty", |s| s.text.is_empty());
}

/// The input window hidden (Esc until it is).
fn hidden(l: &Launcher) {
    for _ in 0..4 {
        if !l.shown() {
            return;
        }
        press(VK_ESCAPE);
        wait_until(std::time::Duration::from_millis(800), || !l.shown());
    }
    assert!(!l.shown(), "the input window hidden\n{}", desk_report());
}

/// The working plug-in in folder `from` put where the store puts one, which starts without being asked about: its id, a
/// keyword and its name.
fn placed(setup: &Setup, from: &std::path::Path) -> (String, String, String) {
    let text = std::fs::read_to_string(from.join(manifest::FILE)).expect("the working plug-in's manifest");
    let m = manifest::decode(&text).expect("a manifest that passes");
    let to = install::folder(&setup.data).join(&m.id);
    std::fs::create_dir_all(&to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        std::fs::copy(e.path(), to.join(e.file_name())).unwrap();
    }
    std::fs::write(to.join(install::MARK), "1").unwrap();
    recorded(setup, &m.id);
    (m.id.clone(), m.keywords[0].clone(), m.name.clone())
}

/// Plug-in `id`, installed as number 1, written down as one of the store's.
fn recorded(setup: &Setup, id: &str) {
    let to = install::folder(&setup.data).join(id);
    let mut r = record::Record::default();
    r.plugins.insert(id.into(), record::Settings { install: Some("1".into()), placed: Some(install::folder_name("1", &install::Fs::place(&install::StdFs, &to).unwrap())), ..Default::default() });
    std::fs::write(setup.data.join(record::FILE), record::encode(&r)).unwrap();
}

/// As [`capture`], of the input window.
fn capture_input(l: &Launcher, name: &str) {
    capture_window(l.input_window(), name);
}

/// As [`capture`], of the menu that is open.
fn capture_menu(l: &Launcher, name: &str) {
    capture_window(windows_of_process("#32768", l.pid()).into_iter().find(|h| is_shown(*h)), name);
}

fn capture_window(h: Option<HWND>, name: &str) {
    if std::env::var_os("FT_WALK_CAPTURES").is_none() {
        return;
    }
    if h.is_some() {
        std::thread::sleep(std::time::Duration::from_millis(600));
    }
    capture_now(h, name);
}

/// As [`capture_window`], without waiting until it is still.
fn capture_now(h: Option<HWND>, name: &str) {
    let Ok(folder) = std::env::var("FT_WALK_CAPTURES") else { return };
    let Some(h) = h else { return };
    let Some((w, h_px, bgra)) = grab(h) else { return };
    let n = std::fs::read_dir(&folder).map(|d| d.count()).unwrap_or(0) + 1;
    let _ = std::fs::create_dir_all(&folder);
    let _ = std::fs::write(std::path::Path::new(&folder).join(format!("{n:02}-{name}.png")), png(w, h_px, &bgra));
}

/// #61 on #60: what the store does to the installed plug-ins shows in the input window at once, with no restart.
/// 安装 brings the shell plug-in's row for `shell`; 停用 takes it away and 启用 brings it back; 移除 takes it away.
/// With `FT_WALK_PLUGIN` naming a folder that holds a working plug-in (its `plugin.json` and module; the walk uses
/// TinyImg, built from the plug-ins repository), that plug-in is placed under `plugins/` before the start, its panel
/// opened from the input window, and 停用 on the 已安装 page while the panel is open closes the panel; without it
/// that part is left out (said on stderr).
#[test]
fn p02_the_input_window_follows_the_store_without_a_restart() {
    let _one = serial();
    let _desk = Desk::new();
    let pair = KeyPair::generate().unwrap();
    let package = package();
    let server = Server::start(vec![]);
    let (index_text, sig_text) = signed_index(&pair, &server.releases(), &package);
    server.set(vec![(INDEX_PATH, Answer::ok(index_text)), (SIG_PATH, Answer::ok(sig_text)), (PACKAGE_PATH, Answer::ok(package))]);
    let setup = Setup::new("plugins-p02");
    std::fs::write(setup.data.join(STORE_TEST_FILE), format!("url\t{}\nkey\t{}\n", server.releases(), hex::encode(&pair.public().unwrap()))).unwrap();
    let working = std::env::var("FT_WALK_PLUGIN").ok().map(std::path::PathBuf::from);
    let working_id = working.as_ref().map(|from| placed(&setup, from));
    let l = setup.start_test_build();
    wait_store(&l, &setup, "the store's state at start", |s| s.switch == "on");

    // Not installed: no row for `shell`.
    typed(&l, "shell");
    let p = wait_panel(&setup, "no row yet", |p| p.rows == 0);
    assert_eq!(p.panel, None);
    capture_input(&l, "shell-not-installed");
    hidden(&l);

    // 安装 on 商店.
    open_page(&l, &setup, text::STORE.s());
    wait_store(&l, &setup, "the index fetched", |s| s.index == "ready:1" && s.job == "idle");
    choose(&l, ids::STORE_LIST, 0);
    query(&l, &setup, "its page", |m| headed(m, "空壳插件"));
    click(&l, ids::GET);
    query(&l, &setup, "what asks first", |m| says(m, text::TRUST));
    click(&l, ids::INSTALL);
    wait_store(&l, &setup, "installed", |s| s.plugins.iter().any(|p| p[0] == "shell" && p[2] == "on"));
    capture(&l, "shell-installed");
    // The input window, no restart: the row.
    typed(&l, "shell");
    wait_panel(&setup, "the installed plug-in's row", |p| p.rows == 1);
    capture_input(&l, "shell-row-after-install");
    hidden(&l);

    // 停用 on 我的扩展: the row goes; 启用: it comes back.
    show_page(&l, &setup, text::INSTALLED.s());
    let shell_row = store_lines(&setup).unwrap().plugins.iter().position(|p| p[0] == "shell").unwrap();
    choose(&l, ids::INSTALLED_LIST, shell_row);
    query(&l, &setup, "the shell plug-in's details", |m| headed(m, "空壳插件"));
    click(&l, ids::ENABLE);
    wait_store(&l, &setup, "disabled", |s| s.plugins.iter().any(|p| p[0] == "shell" && p[2] == "off"));
    capture(&l, "shell-disabled");
    typed(&l, "shell");
    wait_panel(&setup, "no row once disabled", |p| p.rows == 0);
    capture_input(&l, "shell-no-row-after-disable");
    hidden(&l);
    show_page(&l, &setup, text::INSTALLED.s());
    choose(&l, ids::INSTALLED_LIST, shell_row);
    query(&l, &setup, "the shell plug-in's details again", |m| headed(m, "空壳插件"));
    click(&l, ids::ENABLE);
    wait_store(&l, &setup, "enabled again", |s| s.plugins.iter().any(|p| p[0] == "shell" && p[2] == "on"));
    typed(&l, "shell");
    wait_panel(&setup, "the row back once enabled", |p| p.rows == 1);
    hidden(&l);

    // 移除: the row goes.
    show_page(&l, &setup, text::INSTALLED.s());
    choose(&l, ids::INSTALLED_LIST, shell_row);
    query(&l, &setup, "the shell plug-in's details for 移除", |m| headed(m, "空壳插件"));
    click(&l, ids::REMOVE);
    query(&l, &setup, "the confirm", |m| says(m, text::confirm_remove("空壳插件")));
    click(&l, ids::CONFIRM_REMOVE);
    wait_store(&l, &setup, "removed", |s| !s.plugins.iter().any(|p| p[0] == "shell"));
    typed(&l, "shell");
    wait_panel(&setup, "no row once removed", |p| p.rows == 0);
    capture_input(&l, "shell-no-row-after-remove");
    hidden(&l);

    // 停用 while the working plug-in's panel is open: the panel closes.
    match working_id {
        None => eprintln!("p02: FT_WALK_PLUGIN not set; the open panel's part left out"),
        Some((id, keyword, name)) => {
            show_page(&l, &setup, text::INSTALLED.s());
            let row = store_lines(&setup).unwrap().plugins.iter().position(|p| p[0] == id).expect("the working plug-in listed");
            choose(&l, ids::INSTALLED_LIST, row);
            query(&l, &setup, "the working plug-in's details", |m| headed(m, &name));
            typed(&l, &keyword);
            wait_panel(&setup, "its row", |p| p.rows >= 1);
            press(VK_RETURN);
            wait_panel(&setup, "its panel open", |p| p.panel.as_deref() == Some(id.as_str()));
            capture_input(&l, "panel-open");
            // The centre stays where it is, behind; the click goes to it by its test command.
            click(&l, ids::ENABLE);
            wait_store(&l, &setup, "the working plug-in disabled", |s| s.plugins.iter().any(|p| p[0] == id && p[2] == "off"));
            let p = wait_panel(&setup, "its panel closed", |p| p.panel.is_none());
            assert_eq!(p.rows, 0);
            capture_input(&l, "panel-closed-after-disable");
            assert!(wait_until(WAIT, || std::fs::read_to_string(install::folder(&setup.data).join(install::DISABLED)).is_ok_and(|t| t.lines().any(|l| l == id))));
        }
    }
    hidden(&l);
    close_settings(&l);
    l.quit_clean();
}

/// A keyword half typed selects the plug-in's row, and Enter opens it; one letter does not; and a result the person has
/// learned for the same text stays the selected one. The data folder starts with 剪贴板历史 learned for `histor`.
#[test]
fn p04_a_beginning_selects_the_plug_in_unless_a_learned_result_is_there() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("plugins-p04");
    let history = Manifest { id: "history".into(), name: "浏览历史".into(), keywords: vec!["历史".into(), "history".into()], ..shell_manifest() };
    let p = ft_launcher_win::app::plugin_store::package::read(&package_of(&history)).unwrap();
    install::install(&install::StdFs, &install::folder(&setup.data), &p, "1").unwrap();
    recorded(&setup, "history");
    let mut user = UserData::default();
    let learned = EntryKey::new("action|clipboard-history");
    user.history.by_query.entry("histor".into()).or_default().insert(learned, QueryUse { count: 2, last: 2 });
    std::fs::write(setup.data.join(persist::USER_DATA_FILE), persist::encode_user_data(&user)).unwrap();
    let l = setup.start_test_build();

    typed(&l, "h");
    // The mock begins so too, by the sound of its name.
    wait_panel(&setup, "one letter leaves the session's", |p| p.rows == 2 && p.selected.is_none());
    capture_input(&l, "one-letter");
    typed(&l, "histo");
    wait_panel(&setup, "the plug-in selected", |p| p.rows == 1 && p.selected == Some(0));
    capture_input(&l, "beginning-selected");
    typed(&l, "histor");
    wait_panel(&setup, "the learned result selected", |p| p.rows == 1 && p.selected.is_none());
    assert_eq!(l.state().selected, Some(0), "the first of the session's");
    capture_input(&l, "learned-selected");
    typed(&l, "history");
    wait_panel(&setup, "the whole keyword selects", |p| p.rows == 1 && p.selected == Some(0));
    capture_input(&l, "whole-keyword-selected");

    // Enter on a beginning: the mock's panel opens.
    typed(&l, "moc");
    wait_panel(&setup, "the mock selected", |p| p.rows == 1 && p.selected == Some(0));
    press(VK_RETURN);
    wait_panel(&setup, "its panel open", |p| p.panel.as_deref() == Some("mock-echo"));
    capture_input(&l, "opened-by-enter");
    hidden(&l);
    l.quit_clean();
}

/// A plug-in is pinned as an entry is: its row's menu has 固定 and nothing of the window's, the pin is there with an empty
/// box, opens it, and is taken away by Ctrl+P on the row. The menus are captured in both looks. With `FT_WALK_PLUGIN` it is
/// that plug-in, else the example.
#[test]
fn p07_a_plug_in_is_pinned_by_its_menu_and_opened_from_its_pin() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("plugins-p07");
    let from = std::env::var("FT_WALK_PLUGIN").map(std::path::PathBuf::from).unwrap_or_else(|_| {
        let from = setup.root.dir("pinwalk");
        // Not by the name of the test build's own plug-in, which is there as well.
        let m = Manifest { id: "pinwalk".into(), name: "固定走查".into(), keywords: vec!["pinwalk".into()], entry: "echo.exe".into(), ..shell_manifest() };
        std::fs::write(from.join(manifest::FILE), manifest::encode(&m)).unwrap();
        std::fs::write(from.join("echo.exe"), echo_program()).unwrap();
        from
    });
    let (id, keyword, name) = placed(&setup, &from);
    let exe = setup.root.0.join("Apps").join("ft-tool.exe");
    probe_copy(&exe);
    // Offered the first pins already: this is about one pin alone.
    let mut user = UserData { offered_pins: true, ..UserData::default() };
    user.add_user_item(&exe.display().to_string(), false);
    std::fs::write(setup.data.join(persist::USER_DATA_FILE), persist::encode_user_data(&user)).unwrap();
    let pinned = || {
        let text = std::fs::read_to_string(setup.data.join(persist::USER_DATA_FILE)).unwrap_or_default();
        text.contains(&format!("plugin|{id}"))
    };
    let l = setup.start_test_build();
    // The first line under the box, where the plug-in's row is.
    let row = |right: bool| {
        let input = l.input_window().expect("the input window");
        // SAFETY: a plain query of the launcher's own window.
        let scale = unsafe { ft_launcher_win::windows::Win32::UI::HiDpi::GetDpiForWindow(input) } as f32 / 96.0;
        let y = placement::INPUT_HEIGHT_DIP as f32 + placement::LINE_HEIGHT_DIP as f32 / 2.0;
        click_client(input, (120.0 * scale) as i32, (y * scale) as i32, right);
    };

    typed(&l, &keyword);
    wait_panel(&setup, "its row", |p| p.rows == 1);
    row(true);
    l.wait("its menu", |s| s.menu.as_deref() == Some(&["固定".to_string()]));
    capture_menu(&l, "menu-plugin");
    press(VK_DOWN);
    press(VK_RETURN);
    assert!(wait_until(WAIT, pinned), "the pin kept");
    capture_input(&l, "plugin-row-pinned");
    row(true);
    l.wait("its menu now", |s| s.menu.as_deref() == Some(&["取消固定".to_string()]));
    press(VK_ESCAPE);
    l.wait("the menu closed", |s| s.menu.is_none());
    hidden(&l);

    // The pin, alone in the first line under an empty box.
    l.summon();
    l.wait("the empty box", |s| s.text.is_empty());
    capture_input(&l, "pin");
    press(VK_RETURN);
    wait_panel(&setup, "its panel from the pin", |p| p.panel.as_deref() == Some(id.as_str()));
    capture_input(&l, "opened-from-the-pin");
    hidden(&l);

    // An entry's menu, with its groups, in both looks.
    for (dark, theme) in [(false, "light"), (true, "dark")] {
        std::fs::write(setup.data.join("preferences.json"), format!(r#"{{"v":1,"data":{{"theme":"{theme}"}}}}"#)).unwrap();
        l.wait("the look", |s| s.settings.get("preferences").is_some_and(|p| p.contains(theme)));
        typed(&l, "ft-tool");
        wait_panel(&setup, "no row of a plug-in", |p| p.rows == 0);
        row(true);
        l.wait("the entry's menu", |s| s.menu.as_ref().is_some_and(|m| m.len() > 4));
        press(VK_DOWN);
        capture_menu(&l, if dark { "menu-entry-dark" } else { "menu-entry-light" });
        press(VK_ESCAPE);
        l.wait("the menu closed", |s| s.menu.is_none());
        hidden(&l);
    }

    // 停用 while its panel is open: the panel closes and its pin goes with it, but is kept; 启用 brings it back.
    let has_pin = |s: &State| s.actions.iter().any(|a| a.kind == format!("plugin|{id}"));
    open_page(&l, &setup, text::INSTALLED.s());
    wait_store(&l, &setup, "it is listed", |s| s.plugins.iter().any(|p| p[0] == id && p[2] == "on"));
    choose(&l, ids::INSTALLED_LIST, 0);
    query(&l, &setup, "its details", |m| headed(m, &name));
    emptied(&l);
    l.wait("its pin in the empty box", |s| s.text.is_empty() && has_pin(s));
    press(VK_RETURN);
    wait_panel(&setup, "its panel from the pin again", |p| p.panel.as_deref() == Some(id.as_str()));
    click(&l, ids::ENABLE);
    wait_store(&l, &setup, "disabled", |s| s.plugins.iter().any(|p| p[0] == id && p[2] == "off"));
    wait_panel(&setup, "its panel closed", |p| p.panel.is_none());
    if !l.shown() {
        l.summon();
    }
    l.wait("no pin while it is disabled", |s| s.text.is_empty() && !has_pin(s));
    capture_input(&l, "no-pin-while-disabled");
    assert!(pinned(), "the pin is kept");
    click(&l, ids::ENABLE);
    wait_store(&l, &setup, "enabled again", |s| s.plugins.iter().any(|p| p[0] == id && p[2] == "on"));
    l.wait("its pin again", |s| has_pin(s));
    hidden(&l);
    close_settings(&l);

    typed(&l, &keyword);
    wait_panel(&setup, "its row again", |p| p.rows == 1 && p.selected == Some(0));
    send_keys(&[key_input(VK_CONTROL, false), key_input(VK_P, false), key_input(VK_P, true), key_input(VK_CONTROL, true)]);
    assert!(wait_until(WAIT, || !pinned()), "taken away by Ctrl+P");
    hidden(&l);
    l.quit_clean();
}

/// A first install pins 音量, 显示器亮度 and LocalSend 互传. None is there: each keeps its place. Enter on
/// the first installs it through the store, its own pin takes the place, and opens it. The two others stay, and one goes
/// by its menu; a later start pins nothing again.
#[test]
fn p08_a_first_installs_pins_wait_for_their_plug_ins() {
    let _one = serial();
    let program = echo_program();
    let _desk = Desk::new();
    let pair = KeyPair::generate().unwrap();
    let m = Manifest { id: "volume".into(), name: "音量".into(), keywords: vec!["volume".into()], entry: "echo.exe".into(), ..shell_manifest() };
    let bytes = zip::write(&[(manifest::FILE, manifest::encode(&m).as_bytes()), ("echo.exe", &program), ("LICENSE", b"MIT OR Apache-2.0")], true);
    let server = Server::start(vec![]);
    let (index_text, sig_text) = signed_index_of(&pair, &server.releases(), &m, PACKAGE_PATH, &bytes);
    server.set(vec![(INDEX_PATH, Answer::ok(index_text)), (SIG_PATH, Answer::ok(sig_text)), (PACKAGE_PATH, Answer::ok(bytes))]);
    let setup = Setup::new("plugins-p08");
    std::fs::write(setup.data.join(STORE_TEST_FILE), format!("url\t{}\nkey\t{}\n", server.releases(), hex::encode(&pair.public().unwrap()))).unwrap();
    std::fs::write(setup.data.join("setup-choices.txt"), "pins\n").unwrap();
    let user_file = setup.data.join(persist::USER_DATA_FILE);
    let pinned = || persist::decode_user_data(&std::fs::read_to_string(&user_file).unwrap_or_default()).map(|u| u.pinned.iter().map(|k| k.as_str().to_string()).collect::<Vec<_>>()).unwrap_or_default();
    let shown = |s: &State| s.actions.iter().map(|a| a.kind.clone()).filter(|k| k.starts_with("plugin|")).collect::<Vec<_>>();
    let first = ["plugin|+volume", "plugin|+display", "plugin|+localsend", PIN_PLACE];
    let three = ["plugin|volume", first[1], first[2], first[3]];

    let l = setup.start_test_build();
    assert!(wait_until(WAIT, || pinned() == first), "{:?}", pinned());
    assert!(!setup.data.join("setup-choices.txt").exists(), "taken over");
    l.summon();
    l.wait("the three places", |s| s.text.is_empty() && shown(s) == first);
    capture_input(&l, "pins-waiting");
    press(VK_RETURN);
    let there = install::folder(&setup.data).join("volume").join("echo.exe");
    assert!(wait_until(WAIT, || there.is_file()), "installed by its pin");
    if !l.shown() {
        l.summon();
    }
    l.wait("the three places again", |s| s.text.is_empty() && shown(s) == three);
    assert!(wait_until(WAIT, || pinned() == three), "its own pin is kept: {:?}", pinned());
    capture_input(&l, "pins-one-there");
    press(VK_RETURN);
    wait_panel(&setup, "opened from its pin", |p| p.panel.as_deref() == Some("volume"));
    capture_input(&l, "pins-opened");
    hidden(&l);

    // The second's menu: nothing but its pin.
    l.summon();
    l.wait("the empty box", |s| s.text.is_empty() && shown(s) == three);
    press(VK_RIGHT);
    press(VK_APPS);
    l.wait("its menu", |s| s.menu.as_deref() == Some(&["取消固定".to_string()]));
    press(VK_DOWN);
    press(VK_RETURN);
    assert!(wait_until(WAIT, || pinned() == [three[0], three[2], three[3]]), "{:?}", pinned());
    hidden(&l);
    l.quit_clean();

    let l = setup.start_test_build();
    l.summon();
    l.wait("what was left", |s| s.text.is_empty() && shown(s) == [three[0], three[2], three[3]]);
    hidden(&l);
    // Something of their own: the empty place is not needed any more.
    typed(&l, "shezhi");
    l.wait("an action found", |s| !s.actions.is_empty());
    send_keys(&[key_input(VK_CONTROL, false), key_input(VK_P, false), key_input(VK_P, true), key_input(VK_CONTROL, true)]);
    assert!(wait_until(WAIT, || pinned().len() == 3 && !pinned().iter().any(|k| k == PIN_PLACE)), "{:?}", pinned());
    capture_input(&l, "pins-own");
    hidden(&l);
    l.quit_clean();
}

/// The strip and its list from the state file (left, top, width, height), and what the strip says.
#[derive(Debug, Default, PartialEq)]
struct StripLines {
    strip: Option<[i32; 4]>,
    list: Option<[i32; 4]>,
    says: String,
}

fn wait_strip(l: &Launcher, setup: &Setup, what: &str, pred: impl Fn(&StripLines) -> bool) -> StripLines {
    let mut last = StripLines::default();
    let ok = wait_until(WAIT, || {
        let Ok(text) = std::fs::read_to_string(setup.state_file()) else { return false };
        if !text.lines().any(|l| l.starts_with("plugin_rows\t")) {
            return false;
        }
        let rect = |name: &str| {
            let n: Vec<i32> = text.lines().find_map(|l| l.strip_prefix(name)?.strip_prefix('\t'))?.split('\t').filter_map(|n| n.parse().ok()).collect();
            n.try_into().ok()
        };
        let says = text.lines().find_map(|l| l.strip_prefix("strip_says\t")).unwrap_or_default().to_string();
        last = StripLines { strip: rect("strip"), list: rect("strip_list"), says };
        pred(&last)
    });
    assert!(ok, "{what}: not reached; last {last:?}, {:?}\n{}", l.try_state(), desk_report());
    last
}

/// A plug-in's strip stands over the input window and goes with it. What is pressed on it is told to the plug-in, and the
/// box keeps the keyboard; Esc takes its list away first; its title opens the plug-in, under whose panel it is not there.
#[test]
fn p09_a_strip_stands_over_the_input_window_and_leaves_it_the_keyboard() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("plugins-p09");
    // Not `echo`: the test build has one of its own.
    let from = setup.root.dir("stripwalk");
    let m = Manifest { id: "stripwalk".into(), name: "条走查".into(), keywords: vec!["stripwalk".into()], entry: "echo.exe".into(), background: true, strip: true, ..shell_manifest() };
    std::fs::write(from.join(manifest::FILE), manifest::encode(&m)).unwrap();
    std::fs::write(from.join("echo.exe"), echo_program()).unwrap();
    placed(&setup, &from);
    let its = setup.data.join("plugin-data").join("stripwalk");
    std::fs::create_dir_all(&its).unwrap();
    std::fs::write(its.join("on-start.txt"), "strip 琥珀色黄昏").unwrap();
    // An evening: from orange down to a dark violet.
    let evening: Vec<u8> = (0..104 * 104).flat_map(|i| { let k = i / 104; [60 + k / 3, 150 - k, 240 - k * 3 / 2, 255].map(|c| c as u8) }).collect();
    std::fs::write(its.join("strip.png"), png(104, 104, &evening)).unwrap();
    let look = |theme: &str| std::fs::write(setup.data.join("preferences.json"), format!(r#"{{"v":1,"data":{{"theme":"{theme}"}}}}"#)).unwrap();
    look("light");
    let l = setup.start_test_build();
    let capture_strip = |name: &str| {
        let all = windows_of_process("Zed::Window", l.pid()).into_iter().filter(|h| is_shown(*h) && title_of(*h) == "FinalTools");
        for (n, h) in all.enumerate() {
            capture_window(Some(h), &format!("{name}-{n}"));
        }
        capture_input(&l, name);
    };
    // A press at a place of the strip or its list, in logical units from its upper left.
    let press_at = |r: [i32; 4], width: f32, (x, y): (f32, f32)| {
        let scale = r[2] as f32 / width;
        click_at(r[0] + (x * scale) as i32, r[1] + (y * scale) as i32, false);
    };
    let on_strip = |at: (f32, f32)| {
        let r = wait_strip(&l, &setup, "the strip to press", |s| s.strip.is_some()).strip.unwrap();
        press_at(r, 640.0, at);
    };
    const NEXT: (f32, f32) = (581.0, 29.0);
    const CAPSULE: (f32, f32) = (466.0, 29.0);
    const TITLE: (f32, f32) = (100.0, 20.0);
    const MIDDLE: (f32, f32) = (350.0, 56.5);
    const SECOND_GOES: (f32, f32) = (274.0, 126.0);
    let in_front = || l.input_window().is_some_and(|h| foreground() == h);

    emptied(&l);
    let over = |s: &StripLines| {
        let Some([x, y, w, h]) = s.strip else { return false };
        let i = l.state().rect;
        (x, w) == (i.0, i.2) && y + h < i.1 && i.1 - (y + h) <= h / 6
    };
    wait_strip(&l, &setup, "the strip over the window", |s| over(s) && s.says == "琥珀色黄昏\t" && s.list.is_none());
    capture_strip("strip-light");
    on_strip(NEXT);
    wait_strip(&l, &setup, "its button told", |s| s.says.ends_with("\tnext"));
    on_strip(MIDDLE);
    wait_strip(&l, &setup, "its progress told", |s| s.says.rsplit_once("\tat ").and_then(|(_, at)| at.parse().ok()).is_some_and(|at: u32| (45_000..55_000).contains(&at)));
    assert!(in_front(), "the input window is in front\n{}", desk_report());
    l.search("shezhi");
    wait_strip(&l, &setup, "the strip over the results", |s| over(s));

    on_strip(CAPSULE);
    let s = wait_strip(&l, &setup, "its list", |s| s.list.is_some());
    capture_strip("strip-list-light");
    press_at(s.list.unwrap(), 324.0, SECOND_GOES);
    wait_strip(&l, &setup, "the list's button told", |s| s.says.ends_with("\ttwo go") && s.list.is_some());
    assert!(in_front(), "still\n{}", desk_report());
    press(VK_ESCAPE);
    wait_strip(&l, &setup, "the list gone alone", |s| s.list.is_none() && over(s));
    assert_eq!(l.state().text, "shezhi", "Esc was the list's");

    // It goes into the window as the panel comes.
    let strip = windows_of_process("Zed::Window", l.pid()).into_iter().find(|h| is_shown(*h) && Some(*h) != l.input_window()).expect("the strip's window");
    let went = way_of(strip, None, || on_strip(TITLE));
    assert!(glides(&went, false) && went.last() == Some(&0), "{went:?}\n{}", desk_report());
    wait_panel(&setup, "its panel from the strip", |p| p.panel.as_deref() == Some("stripwalk"));
    wait_strip(&l, &setup, "no strip over a panel", |s| s.strip.is_none());
    hidden(&l);
    wait_strip(&l, &setup, "none without the window", |s| s.strip.is_none());

    look("dark");
    l.wait("the look", |s| s.settings.get("preferences").is_some_and(|p| p.contains("dark")));
    emptied(&l);
    wait_strip(&l, &setup, "the strip again", |s| over(s));
    on_strip(CAPSULE);
    wait_strip(&l, &setup, "its list again", |s| s.list.is_some());
    capture_strip("strip-dark");
    press(VK_ESCAPE);
    wait_strip(&l, &setup, "the list gone again", |s| s.list.is_none());
    hidden(&l);
    wait_strip(&l, &setup, "both gone", |s| s.strip.is_none() && s.list.is_none());
    l.quit_clean();
}

/// A plug-in's own window as its panel: it stands right under the input row, over a notice, moves and hides with the input
/// window, and never has the keyboard. What is typed is in the box, and the plug-in is told the keys the box has no use for; Esc
/// is its while it says so, and then closes the panel. Behind another program both are gone, and both come back.
#[test]
fn p10_a_plug_in_s_own_window_is_its_panel() {
    let _one = serial();
    let desk = Desk::new();
    let setup = Setup::new("plugins-p10");
    let from = setup.root.dir("windowwalk");
    let m = Manifest { id: "windowwalk".into(), name: "窗口走查".into(), keywords: vec!["windowwalk".into()], entry: "echo.exe".into(), panel: false, hosted: true, ..shell_manifest() };
    std::fs::write(from.join(manifest::FILE), manifest::encode(&m)).unwrap();
    std::fs::write(from.join("echo.exe"), echo_program()).unwrap();
    placed(&setup, &from);
    let its = setup.data.join("plugin-data").join("windowwalk");
    std::fs::create_dir_all(&its).unwrap();
    std::fs::write(its.join("on-open.txt"), "window").unwrap();
    let l = setup.start_test_build();
    // Where it was told to stand, and where the window is.
    let told = || {
        let text = std::fs::read_to_string(setup.state_file()).unwrap_or_default();
        let n: Vec<i32> = text.lines().find_map(|l| l.strip_prefix("hosted\t"))?.split('\t').filter_map(|n| n.parse().ok()).collect();
        <[i32; 4]>::try_from(n).ok()
    };
    let panels = || windows_of("EchoPanel", "");
    let stands = || {
        let w = panels().into_iter().find(|h| is_shown(*h))?;
        let mut r = RECT::default();
        // SAFETY: a plain query.
        unsafe { GetWindowRect(w, &mut r) }.ok()?;
        let r = [r.left, r.top, r.right - r.left, r.bottom - r.top];
        (told() == Some(r)).then_some(r)
    };
    let under_the_row = |notice: bool| {
        let i = l.state().rect;
        let dip = |n: i32| (n * i.2 + 320) / 640;
        stands().is_some_and(|r| (r[0], r[2]) == (i.0, i.2) && (r[1] - i.1 - dip(48)).abs() <= 1 && (r[3] - dip(240)).abs() <= 1 && (r[1] + r[3] + if notice { dip(24) } else { 0 } + dip(40) - i.1 - i.3).abs() <= 1)
    };
    let wait = |what: &str, ok: &dyn Fn() -> bool| assert!(wait_until(WAIT, ok), "{what}: {:?}, told {:?}, {:?}\n{}", stands(), told(), l.try_state(), desk_report());
    let says = |text: &str| wait_panel(&setup, text, |p| p.notice.as_deref() == Some(text));
    let in_front = || l.input_window().is_some_and(|h| foreground() == h);

    typed(&l, "windowwalk");
    press(VK_RETURN);
    wait_panel(&setup, "its panel", |p| p.panel.as_deref() == Some("windowwalk"));
    wait("its window under the row", &|| under_the_row(false));
    allow_process(pid_of(panels()[0]));
    assert!(in_front(), "the input window has the keyboard\n{}", desk_report());
    capture_input(&l, "own-window-row");
    capture_window(panels().first().copied(), "own-window");
    press(VK_DOWN);
    says("key down");
    wait("over the notice", &|| under_the_row(true));
    type_text("ab");
    let boxed = |text: &str| std::fs::read_to_string(setup.state_file()).is_ok_and(|t| t.lines().any(|l| l == format!("box\t{text}")));
    wait("typed in the box", &|| boxed("ab"));
    press(VK_LEFT);
    press(VK_F5);
    says("key f5");
    // Every key is its for a while, and none is typed.
    press(VK_END);
    type_text("keys");
    says("every key");
    std::thread::sleep(std::time::Duration::from_millis(200));
    press(VK_P);
    says("key p");
    press(VK_ESCAPE);
    says("key escape");
    assert!(boxed("abkeys"), "nothing of it is typed");
    press(VK_F5);
    says("key f5");

    // Pressed, it leaves the keyboard where it is.
    let on_it = || {
        let r = stands().expect("it stands");
        click_at(r[0] + r[2] / 2, r[1] + r[3] / 2, false);
    };
    on_it();
    says("pressed");
    assert!(in_front(), "still\n{}", desk_report());
    desk.focus_editor();
    wait("gone with the input window, another program in front", &|| !l.shown() && told().is_none() && panels().into_iter().all(|h| !is_shown(h)));
    l.summon();
    wait("the window under the row again", &|| under_the_row(true));
    assert!(boxed("abkeys"), "and what was typed");

    // Esc is its while something is typed, and closes the panel after.
    press(VK_ESCAPE);
    says("key escape");
    hidden(&l);
    wait("gone with the input window", &|| told().is_none() && panels().into_iter().all(|h| !is_shown(h)));
    l.quit_clean();
}

/// A press on another program takes the window away, whatever it shows, and the hotkey brings back what was there: the input
/// window with the plug-in's panel, or 管理中心 on the page it was on. With 管理中心 in front the hotkey is the input window's.
#[test]
fn p12_what_was_open_comes_back_with_the_hotkey() {
    let _one = serial();
    let desk = Desk::new();
    let setup = Setup::new("plugins-p12");
    let from = setup.root.dir("backwalk");
    let m = Manifest { id: "backwalk".into(), name: "回来走查".into(), keywords: vec!["backwalk".into()], entry: "echo.exe".into(), ..shell_manifest() };
    std::fs::write(from.join(manifest::FILE), manifest::encode(&m)).unwrap();
    std::fs::write(from.join("echo.exe"), echo_program()).unwrap();
    placed(&setup, &from);
    let l = setup.start_test_build();
    let boxed = |text: &str| std::fs::read_to_string(setup.state_file()).is_ok_and(|t| t.lines().any(|l| l == format!("box\t{text}")));

    typed(&l, "backwalk");
    wait_panel(&setup, "its row", |p| p.rows == 1);
    press(VK_RETURN);
    wait_panel(&setup, "its panel", |p| p.panel.as_deref() == Some("backwalk"));
    type_text("ab");
    assert!(wait_until(WAIT, || boxed("ab")), "typed in the panel's box\n{}", desk_report());
    capture_input(&l, "panel-before");
    for _ in 0..2 {
        desk.focus_editor();
        assert!(wait_until(WAIT, || !l.shown()), "the window goes with a panel open\n{}", desk_report());
        wait_panel(&setup, "the panel is not closed", |p| p.panel.as_deref() == Some("backwalk"));
        l.summon();
        wait_panel(&setup, "the panel again", |p| p.panel.as_deref() == Some("backwalk"));
        assert!(wait_until(WAIT, || boxed("ab")), "as it was\n{}", desk_report());
    }
    capture_input(&l, "panel-again");
    hidden(&l);

    let centre = open_page(&l, &setup, text::INSTALLED.s());
    capture(&l, "my-plug-ins");
    for _ in 0..2 {
        desk.focus_editor();
        hotkey();
        assert!(wait_until(WAIT, || foreground() == centre), "管理中心 is there again\n{}", desk_report());
        assert!(!l.shown(), "and the input window is not over it");
        query(&l, &setup, "on its page", |m| m.get("page").map(String::as_str) == Some(text::INSTALLED.s()));
    }
    capture(&l, "my-plug-ins-again");
    hotkey();
    l.wait_shown("the input window over it", |_| true);
    // It was used last: from now on it is what comes.
    desk.focus_editor();
    assert!(wait_until(WAIT, || !l.shown()), "{}", desk_report());
    l.summon();
    hidden(&l);
    close_settings(&l);
    l.summon();
    hidden(&l);
    l.quit_clean();
}

/// The height of window `h` from the moment `then` is done until it has been still for a while, each change once; 0 once it
/// is not shown. With `pictured` it is captured on its way, which takes so long that heights are missed.
fn way_of(h: HWND, pictured: Option<&str>, then: impl FnOnce()) -> Vec<i32> {
    let at = h.0 as usize;
    let high = move || {
        let (h, mut r) = (HWND(at as *mut _), RECT::default());
        // SAFETY: a plain query.
        if !is_shown(h) || unsafe { GetWindowRect(h, &mut r) }.is_err() {
            return 0;
        }
        r.bottom - r.top
    };
    // On a thread of its own: what `then` presses is waited for after the press.
    let done = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|s| {
        let (first, done) = (high(), &done);
        let watch = s.spawn(move || {
            let mut way = vec![first];
            let (began, mut still) = (std::time::Instant::now(), std::time::Instant::now());
            while (still.elapsed().as_millis() < 700 || !done.load(std::sync::atomic::Ordering::Relaxed)) && began.elapsed() < 2 * WAIT {
                let now = high();
                if way.last() != Some(&now) {
                    way.push(now);
                    still = std::time::Instant::now();
                    if let Some(name) = pictured.filter(|_| way.len() == 5) {
                        capture_now(Some(HWND(at as *mut _)), &format!("{name}-on-its-way"));
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            way
        });
        then();
        done.store(true, std::sync::atomic::Ordering::Relaxed);
        watch.join().unwrap()
    })
}

/// Whether `way` went one way only, and little by little unless Windows is told not to animate what is inside windows.
fn glides(way: &[i32], up: bool) -> bool {
    let one_way = if up { way.is_sorted() } else { way.is_sorted_by(|a, b| a >= b) };
    one_way && (!animates() || way.len() > 4)
}

/// The person's own switch, 动画效果 in Windows' settings.
fn animates() -> bool {
    use ft_launcher_win::windows::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS};
    let mut on = 1i32;
    // SAFETY: a documented query into a local of the size it names.
    let read = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&mut on as *mut i32).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
    read.is_err() || on != 0
}

/// The window glides to a plug-in's panel and back from it: many heights, each further than the last, with no jump back and
/// never hidden. A ring's card stands under the ring while the pointer is on it, and goes when the panel comes.
#[test]
fn p11_the_window_glides_to_a_panel_and_a_ring_shows_its_card() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("plugins-p11");
    let from = setup.root.dir("glidewalk");
    let m = Manifest { id: "glidewalk".into(), name: "过渡走查".into(), keywords: vec!["glidewalk".into()], entry: "echo.exe".into(), background: true, gauges: true, large: true, ..shell_manifest() };
    std::fs::write(from.join(manifest::FILE), manifest::encode(&m)).unwrap();
    std::fs::write(from.join("echo.exe"), echo_program()).unwrap();
    placed(&setup, &from);
    let its = setup.data.join("plugin-data").join("glidewalk");
    std::fs::create_dir_all(&its).unwrap();
    std::fs::write(its.join("on-start.txt"), "gauges 70").unwrap();
    let user = UserData { offered_pins: true, ..UserData::default() };
    std::fs::write(setup.data.join(persist::USER_DATA_FILE), persist::encode_user_data(&user)).unwrap();
    let l = setup.start_test_build();

    for (theme, pictured) in [("light", false), ("light", true), ("dark", true)] {
        std::fs::write(setup.data.join("preferences.json"), format!(r#"{{"v":1,"data":{{"theme":"{theme}"}}}}"#)).unwrap();
        l.wait("the look", |s| s.settings.get("preferences").is_some_and(|p| p.contains(theme)));
        typed(&l, "glidewalk");
        wait_panel(&setup, "its row", |p| p.rows == 1);
        std::thread::sleep(std::time::Duration::from_millis(500));
        let input = l.input_window().expect("the input window");
        let names = pictured.then(|| (format!("open-{theme}"), format!("close-{theme}")));
        let opened = way_of(input, names.as_ref().map(|n| n.0.as_str()), || press(VK_RETURN));
        wait_panel(&setup, "its panel", |p| p.panel.as_deref() == Some("glidewalk"));
        if pictured {
            capture_input(&l, &format!("opened-{theme}"));
        }
        let closed = way_of(input, names.as_ref().map(|n| n.1.as_str()), || press(VK_ESCAPE));
        wait_panel(&setup, "no panel", |p| p.panel.is_none());
        note(&format!("{theme}: opened {opened:?}, closed {closed:?}"));
        assert!(!opened.contains(&0) && !closed.contains(&0), "never away: {opened:?} {closed:?}");
        assert!(pictured || glides(&opened, true) && glides(&closed, false), "{opened:?} {closed:?}");
        hidden(&l);
    }

    // The card, found by going along the input row.
    let card = || {
        let text = std::fs::read_to_string(setup.state_file()).unwrap_or_default();
        text.lines().any(|l| l.starts_with("gauge_card\t"))
    };
    for theme in ["dark", "light"] {
        std::fs::write(setup.data.join("preferences.json"), format!(r#"{{"v":1,"data":{{"theme":"{theme}"}}}}"#)).unwrap();
        l.wait("the look", |s| s.settings.get("preferences").is_some_and(|p| p.contains(theme)));
        emptied(&l);
        let (x, y, w, _) = l.state().rect;
        let found = (1..40).map(|n| x + w - n * w / 80).find(|at| {
            point_at(*at, y + w * 24 / 640);
            wait_until(std::time::Duration::from_millis(700), card)
        });
        let found = found.unwrap_or_else(|| panic!("no card: {:?}\n{}", l.try_state(), desk_report()));
        capture_input(&l, &format!("card-row-{theme}"));
        for (n, h) in windows_of_process("Zed::Window", l.pid()).into_iter().filter(|h| is_shown(*h) && Some(*h) != l.input_window()).enumerate() {
            capture_window(Some(h), &format!("card-{theme}-{n}"));
        }
        assert!(card(), "it stays while the pointer does");
        point_at(found, y - w / 4);
        assert!(wait_until(WAIT, || !card()), "gone with the pointer\n{}", desk_report());
        hidden(&l);
    }
    l.quit_clean();
}

// ------------------------------------------------------------------------------------------ the updates nobody asks for

/// 自动更新扩展 in the real program: 0.1.0 put in from 商店; the switch on 常规 turned off and on, and kept in
/// `plugins.json`; started again with the server listing 0.2.0, the program fetches the list by itself, and installs 0.2.0
/// once nobody has touched the keyboard or mouse for a minute, which 我的扩展 says. The test touches nothing meanwhile; a person
/// who does makes it wait, for [`AWAY_WAIT`] at most.
#[test]
fn p03_a_plug_in_is_updated_while_the_person_is_away() {
    const AWAY_WAIT: std::time::Duration = std::time::Duration::from_secs(900);
    let _one = serial();
    let _desk = Desk::new();
    let pair = KeyPair::generate().unwrap();
    let old = package();
    let server = Server::start(vec![]);
    let (index_text, sig_text) = signed_index(&pair, &server.releases(), &old);
    server.set(vec![(INDEX_PATH, Answer::ok(index_text)), (SIG_PATH, Answer::ok(sig_text)), (PACKAGE_PATH, Answer::ok(old))]);
    let setup = Setup::new("plugins-p03");
    let lines = format!("url\t{}\nkey\t{}\n", server.releases(), hex::encode(&pair.public().unwrap()));
    std::fs::write(setup.data.join(STORE_TEST_FILE), &lines).unwrap();
    let l = setup.start_test_build();
    open_page(&l, &setup, text::STORE.s());
    wait_store(&l, &setup, "the index fetched", |s| s.index == "ready:1" && s.job == "idle");
    choose(&l, ids::STORE_LIST, 0);
    query(&l, &setup, "its page", |m| headed(m, "空壳插件"));
    click(&l, ids::GET);
    query(&l, &setup, "what asks first", |m| says(m, text::TRUST));
    click(&l, ids::INSTALL);
    let has = |v: &'static str| move |s: &StoreLines| s.job == "idle" && s.plugins.iter().any(|p| p[0] == "shell" && p[1] == v && p[2] == "on");
    wait_store(&l, &setup, "0.1.0 installed", has("0.1.0"));

    // The switch: on at first, off and on again, each time in the file.
    show_page(&l, &setup, "常规");
    query(&l, &setup, "the switch and what it does", |m| says(m, text::AUTO_UPDATE_NOTE));
    let kept = |on: bool| assert!(wait_until(WAIT, || read_record(&setup).is_some_and(|r| r.auto_update == on)), "plugins.json says {on}");
    kept(true);
    capture(&l, "switch-on");
    click(&l, ID_PLUGIN_UPDATE);
    kept(false);
    capture(&l, "switch-off");
    click(&l, ID_PLUGIN_UPDATE);
    kept(true);
    close_settings(&l);
    l.quit();

    // Started again, and left alone.
    let newer = Manifest { version: "0.2.0".into(), ..shell_manifest() };
    let newer_package = package_of(&newer);
    let (index2, sig2) = signed_index_of(&pair, &server.releases(), &newer, NEWER_PATH, &newer_package);
    server.set(vec![(INDEX_PATH, Answer::ok(index2)), (SIG_PATH, Answer::ok(sig2)), (NEWER_PATH, Answer::ok(newer_package))]);
    std::fs::write(setup.data.join(STORE_TEST_FILE), format!("{lines}auto\n")).unwrap();
    let before = server.paths().len();
    let l = setup.start_test_build();
    open_page(&l, &setup, text::INSTALLED.s());
    query(&l, &setup, "0.1.0 before", |m| m.values().any(|v| v.contains("空壳插件")));
    assert_eq!(server.paths().len(), before, "nothing fetched for the page");
    capture(&l, "before");
    let folder = install::folder(&setup.data).join("shell").join(manifest::FILE);
    let is_new = || std::fs::read_to_string(&folder).is_ok_and(|t| t.contains("0.2.0"));
    assert!(wait_until(AWAY_WAIT, is_new), "0.2.0 came by itself; asked for: {:?}\n{}", server.paths(), person_report());
    let v020 = ft_launcher_win::app::plugin_core::version::Version { major: 0, minor: 2, patch: 0 };
    let s = wait_store(&l, &setup, "0.2.0 listed", has("0.2.0"));
    assert_eq!(s.line, text::auto_updated(&[("空壳插件".to_string(), v020)]));
    assert_eq!(server.paths()[before..], [INDEX_PATH, SIG_PATH, NEWER_PATH], "each once");
    choose(&l, ids::INSTALLED_LIST, 0);
    query(&l, &setup, "the page says so", |m| says(m, "0.2.0 · FinalTools") && says(m, &s.line));
    capture(&l, "after");
    close_settings(&l);
    l.quit();
}

/// 全部更新 on 我的扩展 in the real program: of three plug-ins an update waits for, the two that need no answer go in one after
/// the other on one press, each fetched once; the one that starts to run all the time stays under 有更新 and is named.
#[test]
fn p05_all_the_updates_go_in_on_one_press() {
    let _one = serial();
    let _desk = Desk::new();
    let pair = KeyPair::generate().unwrap();
    let server = Server::start(vec![]);
    let setup = Setup::new("plugins-p05");
    std::fs::write(setup.data.join(STORE_TEST_FILE), format!("url\t{}\nkey\t{}\n", server.releases(), hex::encode(&pair.public().unwrap()))).unwrap();
    let of = |id: &str, name: &str, version: &str| Manifest { id: id.into(), name: name.into(), version: version.into(), keywords: vec![id.into()], ..shell_manifest() };
    // 0.1.0 of each, as the store leaves them.
    let mut r = record::Record::default();
    for (n, (id, name)) in [("one", "插件甲"), ("two", "插件乙"), ("stays", "插件丙")].into_iter().enumerate() {
        let package = ft_launcher_win::app::plugin_store::package::read(&package_of(&of(id, name, "0.1.0"))).unwrap();
        install::install_recorded(&install::StdFs, &install::folder(&setup.data), &mut r, &package, &(n + 1).to_string()).unwrap();
    }
    std::fs::write(setup.data.join(record::FILE), record::encode(&r)).unwrap();
    let (one, two) = (of("one", "插件甲", "0.2.0"), of("two", "插件乙", "0.2.0"));
    let stays = Manifest { background: true, ..of("stays", "插件丙", "0.2.0") };
    let paths = ["one", "two", "stays"].map(|id| format!("/releases/download/{id}-v0.2.0/{id}-0.2.0.zip"));
    let packages = [&one, &two, &stays].map(package_of);
    let listed = [(&one, paths[0].as_str(), packages[0].as_slice()), (&two, &paths[1], &packages[1]), (&stays, &paths[2], &packages[2])];
    let (index_text, sig_text) = signed_index_all(&pair, &server.releases(), &listed);
    let mut routes = vec![(INDEX_PATH, Answer::ok(index_text)), (SIG_PATH, Answer::ok(sig_text))];
    // Slow enough for the pictures of the steps.
    routes.extend(listed.iter().map(|(_, path, package)| (*path, Answer::ok(*package).late(std::time::Duration::from_millis(1500)))));
    server.set(routes);

    let l = setup.start_test_build();
    open_page(&l, &setup, text::INSTALLED.s());
    click(&l, ids::CHECK_UPDATES);
    wait_store(&l, &setup, "the index fetched", |s| s.index == "ready:3" && s.job == "idle" && s.plugins.len() == 3);
    query(&l, &setup, "an update waits", |m| m.values().any(|v| v.contains("0.1.0 → 0.2.0")));
    capture(&l, "update-all-before");
    click(&l, ids::UPDATE_ALL);
    wait_store(&l, &setup, "the first on its way", |s| s.job == "busy");
    capture(&l, "update-all-under-way");
    let at = |s: &StoreLines, id: &str, v: &str| s.plugins.iter().any(|p| p[0] == id && p[1] == v && p[2] == "on");
    let s = wait_store(&l, &setup, "both updated", |s| s.job == "idle" && at(s, "one", "0.2.0") && at(s, "two", "0.2.0"));
    assert!(at(&s, "stays", "0.1.0"), "{s:?}");
    query(&l, &setup, "the page says what came of them", |m| says(m, &s.line));
    capture(&l, "update-all-after");
    let v020 = ft_launcher_win::app::plugin_core::version::Version { major: 0, minor: 2, patch: 0 };
    // In the order of their folders.
    assert_eq!(s.line, text::updated_all(&[("插件甲".into(), v020), ("插件乙".into(), v020)], &[], &["插件丙".into()]));
    assert_eq!(server.paths(), [INDEX_PATH, SIG_PATH, &paths[0], &paths[1]], "each once, and not the third");
    close_settings(&l);
    l.quit_clean();
}

/// The example plug-in as a program, in the folder the other tests build it in.
fn echo_program() -> Vec<u8> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let built = std::process::Command::new(cargo)
        .args(["build", "--locked", "-p", "ft-plugin-echo", "--bin", "echo-plugin", "--target-dir", "target/plugins", "--message-format", "json"])
        .current_dir(root)
        .output()
        .expect("cargo runs");
    assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
    let said = String::from_utf8(built.stdout).unwrap();
    // One JSON message a line; a path in it has its separators escaped.
    let mut named = said.lines().filter_map(|l| l.split_once(r#""executable":""#)?.1.split_once('"')).map(|(exe, _)| exe.replace(r"\\", r"\"));
    std::fs::read(named.next_back().expect("cargo names the program")).unwrap()
}

/// 应用 in the real program, against a store and a Composio of the test's own (`composio-test.txt`): one press installs the
/// example plug-in, signs in and connects the service, each page of the browser's said on the way (no browser opens: the
/// address is in the log); its panel says the service is there and a tool answers; disconnected, the panel's button leads
/// back to the page, on it; signing out asks first. No key is in the log.
#[test]
fn p06_an_app_is_connected_used_and_disconnected() {
    const KEY: &str = "ak_0123456789abcdef";
    const LIST: u32 = apps::ids::LIST;
    let _one = serial();
    let program = echo_program();
    let _desk = Desk::new();
    let pair = KeyPair::generate().unwrap();
    let mail = Manifest {
        id: "mail".into(),
        name: "邮件示例".into(),
        description: "走查用的应用。".into(),
        keywords: vec!["mail".into()],
        entry: "echo-plugin.exe".into(),
        app: Some(manifest::App { service: "gmail".into(), tools: vec!["GMAIL_FETCH_EMAILS".into()] }),
        ..shell_manifest()
    };
    let package = zip::write(&[(manifest::FILE, manifest::encode(&mail).as_bytes()), ("echo-plugin.exe", &program), ("LICENSE", b"MIT OR Apache-2.0")], true);
    let server = Server::start(vec![]);
    let (index_text, sig_text) = signed_index_of(&pair, &server.releases(), &mail, PACKAGE_PATH, &package);
    server.set(vec![(INDEX_PATH, Answer::ok(index_text)), (SIG_PATH, Answer::ok(sig_text)), (PACKAGE_PATH, Answer::ok(package))]);
    let setup = Setup::new("plugins-p06");
    std::fs::write(setup.data.join(STORE_TEST_FILE), format!("url\t{}\nkey\t{}\n", server.releases(), hex::encode(&pair.public().unwrap()))).unwrap();
    // Composio, each answer as the walk comes to it.
    let site = Server::start(vec![]);
    let at = |path: &str| format!("/releases{path}");
    let (begin, look, project) = (at("/cli/create-session"), at("/cli/get-session?id=cli_1"), at("/auth/session/info"));
    let (accounts, session) = (at("/connected_accounts?toolkit_slugs=gmail&statuses=ACTIVE&user_ids=finaltools-gmail"), at("/tool_router/session"));
    let (link, account, execute, revoke) = (at("/tool_router/session/s_1/link"), at("/connected_accounts/ca_1"), at("/tool_router/session/s_1/execute"), at("/connected_accounts/ca_1/revoke"));
    let answers = |signed_in: bool, allowed: bool| {
        let looked = if signed_in { format!(r#"{{"status":"linked","api_key":"{KEY}"}}"#) } else { r#"{"status":"pending"}"#.into() };
        site.set(vec![
            (&begin, Answer::ok(r#"{"id":"cli_1","code":"AB12","code_challenge_method":"S256"}"#)),
            (&look, Answer::ok(looked)),
            (&project, Answer::ok(r#"{"project":{"name":"my_project"}}"#)),
            (&accounts, Answer::ok(r#"{"items":[]}"#)),
            (&session, Answer::ok(r#"{"session_id":"s_1"}"#)),
            (&link, Answer::ok(r#"{"redirect_url":"https://connect.composio.dev/link/lk_1","connected_account_id":"ca_1"}"#)),
            (&account, Answer::ok(if allowed { r#"{"status":"ACTIVE"}"# } else { r#"{"status":"INITIATED"}"# })),
            (&execute, Answer::ok(r#"{"result_type":"completed","data":{"n":1}}"#)),
            (&revoke, Answer::ok("{}")),
        ]);
    };
    answers(false, false);
    std::fs::write(setup.data.join("composio-test.txt"), format!("url\t{}", site.releases())).unwrap();
    let l = setup.start_test_build();
    let opened = |address: &str| assert!(wait_until(WAIT, || l.log_text().contains(&format!("would open {address}"))), "{address}\n{}", l.log_text());

    open_page(&l, &setup, apps::text::TITLE.s());
    arrived(&l, &setup);
    query(&l, &setup, "the app listed", |m| m.get("list_1701").is_some_and(|v| v.ends_with("\t2")));
    capture(&l, "apps");
    choose(&l, LIST, 1);
    query(&l, &setup, "what comes, before anything is done", |m| headed(m, &apps::text::ask("邮件示例")) && says(m, text::TRUST));
    capture(&l, "apps-ask");
    assert_eq!(site.paths(), Vec::<String>::new(), "nothing is asked of Composio before the press");
    click(&l, apps::ids::JOIN);
    query(&l, &setup, "the sign-in", |m| says(m, apps::text::sign_in_there(None)));
    opened("https://dashboard.composio.dev/?cliKey=cli_1");
    capture(&l, "apps-sign-in");
    answers(true, false);
    query(&l, &setup, "agreeing to the service", |m| says(m, apps::text::allow_there("邮件示例")));
    opened("https://connect.composio.dev/link/lk_1");
    capture(&l, "apps-agree");
    answers(true, true);
    query(&l, &setup, "connected", |m| says(m, format!("{}。", apps::text::joined(Some("mail")))));
    capture(&l, "apps-connected");
    choose(&l, LIST, 1);
    query(&l, &setup, "what is connected", |m| headed(m, "邮件示例"));
    capture(&l, "apps-connected-ask");

    typed(&l, "mail");
    wait_panel(&setup, "its row", |p| p.rows >= 1);
    press(VK_RETURN);
    wait_panel(&setup, "its panel", |p| p.panel.as_deref() == Some("mail"));
    // The box is the plug-in's now, not the search's.
    type_text("!tool GMAIL_FETCH_EMAILS {} ;");
    assert!(wait_until(WAIT, || site.paths().contains(&execute)), "the tool called: {:?}", site.paths());
    capture_input(&l, "panel-tool");

    // Disconnected behind the panel, which hears of it.
    click(&l, apps::ids::PART);
    assert!(wait_until(WAIT, || site.paths().contains(&revoke)), "{:?}", site.paths());
    query(&l, &setup, "disconnected", |m| says(m, apps::text::PARTED));
    capture_input(&l, "panel-apart");
    // Its last line is the button, a little over the bar at the window's foot.
    let input = l.input_window().expect("the input window");
    let mut r = RECT::default();
    // SAFETY: plain queries of the launcher's own window into a local.
    let scale = unsafe {
        ft_launcher_win::windows::Win32::UI::WindowsAndMessaging::GetClientRect(input, &mut r).expect("the client area");
        ft_launcher_win::windows::Win32::UI::HiDpi::GetDpiForWindow(input) as f32 / 96.0
    };
    let gone = [30.0, 38.0, 22.0, 46.0].into_iter().any(|over| {
        click_client(input, (52.0 * scale) as i32, r.bottom - ((40.0 + over) * scale) as i32, false);
        wait_until(std::time::Duration::from_millis(800), || !l.shown())
    });
    assert!(gone, "the input window gave its place\n{}", desk_report());
    query(&l, &setup, "the page, on the app", |m| headed(m, &apps::text::ask("邮件示例")));
    capture(&l, "apps-from-the-panel");
    click(&l, apps::ids::CLOSE);

    choose(&l, LIST, 0);
    query(&l, &setup, "Composio", |m| says(m, apps::text::signed_in(Some("my_project"))));
    capture(&l, "apps-composio");
    click(&l, apps::ids::SIGN_OUT);
    query(&l, &setup, "asked first", |m| headed(m, "登出 Composio？"));
    capture(&l, "apps-sign-out");
    click(&l, apps::ids::CONFIRM_SIGN_OUT);
    query(&l, &setup, "signed out", |m| says(m, apps::text::SIGNED_OUT));
    // The next sign-in says which project it was.
    choose(&l, LIST, 0);
    click(&l, apps::ids::SIGN_IN);
    answers(false, false);
    query(&l, &setup, "the project named", |m| says(m, apps::text::sign_in_there(Some("my_project"))));
    capture(&l, "apps-sign-in-again");
    click(&l, apps::ids::CANCEL);
    let log = l.log_text();
    assert!(!log.contains(KEY), "no key in the log");
    close_settings(&l);
    l.quit_clean();
}
