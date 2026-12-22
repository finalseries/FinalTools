//! Makes test files for the owner's own acceptance of "从文件贴图" with the
//! release program.
//!
//! cargo run -p ft-screenshot --features shot-test-actions --example shot-files -- <command>
#[allow(dead_code)]
mod picture_files;

use picture_files::*;
use std::{fs, path::Path, process::Command, time::Duration};
use windows::{
    core::{w, PWSTR},
    Win32::{
        Foundation::CloseHandle,
        System::Threading::{
            OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
            PROCESS_QUERY_LIMITED_INFORMATION,
        },
        UI::WindowsAndMessaging::{FindWindowExW, GetWindowThreadProcessId},
    },
};

const HELP: &str = "\
make <資料夾>   在新的資料夾產生測試圖片
race <資料夾>   產生 race.png，並在它被選取後、讀取前刪除";

fn make(folder: &Path) {
    // Never into a folder with anything else in it.
    fs::create_dir(folder).expect("資料夾必須還不存在");
    let write = |name: &str, bytes: &[u8]| fs::write(folder.join(name), bytes).unwrap();
    let small = picture(400, 300);
    for (kind, bytes) in four(&small) {
        write(&format!("400x300.{kind}"), &bytes);
        write(&format!("截斷.{kind}"), &bytes[..bytes.len() / 2]);
    }
    write("其實是PNG.jpg", &png(&small));
    write("沒有副檔名", &png(&small));
    let mut clear = small.clone();
    for (x, _, p) in clear.enumerate_pixels_mut() {
        p[3] = [0, 128, 255][x as usize * 3 / 400];
    }
    write("透明.png", &png(&clear));
    write("16位元.png", &deep_png(&small));
    write("向右轉90度.jpg", &jpeg(&picture(2000, 1000), 6));
    write("1x1.png", &png(&picture(1, 1)));
    write("6000x4000.png", &png(&picture(6000, 4000)));
    for (kind, bytes) in four(&picture(3840, 2160)) {
        write(&format!("4K.{kind}"), &bytes);
    }
    // Only its beginning. Nothing more is read.
    write(
        "不支持.webp",
        &[b"RIFF\x1a\0\0\0WEBPVP8L".as_slice(), &[0; 64]].concat(),
    );
    // Too long for programs that keep to the old limit.
    let deep = folder.join("長".repeat(120)).join("長".repeat(120));
    let deep = std::path::absolute(&deep).unwrap();
    let deep = Path::new(r"\\?\").join(deep);
    fs::create_dir_all(&deep).unwrap();
    fs::write(deep.join("超長路徑.png"), png(&small)).unwrap();
    println!("已產生。測完可直接刪除整個資料夾。");

    let denied = folder.join("無讀取權限.png");
    write("無讀取權限.png", &png(&small));
    let user = std::env::var("USERNAME").unwrap();
    let done = Command::new("icacls")
        .arg(&denied)
        .args(["/deny", &format!("{user}:(RD)")])
        .output();
    if done.is_ok_and(|done| done.status.success()) {
        println!("還原「無讀取權限.png」：");
        println!("icacls \"{}\" /remove:d {user}", denied.display());
    } else {
        println!("無法移除「無讀取權限.png」的讀取權限，這一項請略過");
    }
}

/// The process whose dialog is open, if it is the helper.
fn helper() -> Option<u32> {
    let mut after = None;
    while let Ok(h) = unsafe { FindWindowExW(None, after, w!("#32770"), None) } {
        let mut process = 0;
        let mut name = [0; 1024];
        let mut len = name.len() as u32;
        unsafe {
            GetWindowThreadProcessId(h, Some(&mut process));
            if let Ok(open) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process) {
                let text = PWSTR(name.as_mut_ptr());
                if QueryFullProcessImageNameW(open, PROCESS_NAME_WIN32, text, &mut len).is_err() {
                    len = 0;
                }
                let _ = CloseHandle(open);
            } else {
                len = 0;
            }
        }
        let name = String::from_utf16_lossy(&name[..len as usize]);
        if name.ends_with(r"\ft-screenshot.exe") && !dialogs(process).is_empty() {
            return Some(process);
        }
        after = Some(h);
    }
    None
}

fn race(folder: &Path) {
    let file = folder.join("race.png");
    let mut new = fs::File::create_new(&file).expect("資料夾要存在，而且還沒有 race.png");
    std::io::Write::write_all(&mut new, &png(&picture(400, 300))).unwrap();
    drop(new);
    println!("執行「从文件贴图」，在三分鐘內選取 race.png");
    for _ in 0..1800 {
        if let Some(dialog) = helper().and_then(|process| dialogs(process).pop()) {
            println!("看到對話框，請選取 race.png 並按「打开」");
            if delete_after(dialog, &file, Duration::from_secs(180)) {
                println!("已刪除。預期通知「找不到图片文件」，沒有貼圖。");
                println!("如果出現貼圖，表示讀取比刪除早，請再執行一次。");
                return;
            }
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = fs::remove_file(&file);
    println!("沒有選取，已清除 race.png");
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["make", folder] => make(Path::new(folder)),
        ["race", folder] => race(Path::new(folder)),
        _ => println!("{HELP}"),
    }
}
