//! Puts test pictures on the REAL clipboard, for the owner's own acceptance of
//! "从剪贴板贴图" with the release program. No test and no walk runs this.
//!
//! cargo run -p ft-screenshot --features shot-test-actions --example shot-clipboard -- <command>
use ft_shot_core::source::{dib, format};
use std::{
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
    io::Write,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};
use windows::{
    core::{w, Result},
    Win32::{
        Foundation::{HANDLE, HGLOBAL, HWND, LPARAM, LRESULT, WPARAM},
        System::{DataExchange::*, LibraryLoader::GetModuleHandleW, Memory::*},
        UI::WindowsAndMessaging::*,
    },
};

const HELP: &str = "\
picture        400x300 不透明測試圖，加上一段文字
alpha          400x300，左半全透明、中間半透明、右半不透明
transparent    400x300，宣告透明通道，但每個像素都完全透明
deep           400x300，每個色版 10 位元
delayed <秒>   放一張延後提供的圖，被要求時過這麼久才回應
hold <秒>      占住剪貼簿這麼久（可用小數，例如 0.5）
compare        比對貼圖前後的格式、擁有者、序號與內容
check          不碰剪貼簿，只驗證上面的測試圖";
const TEXT: u32 = 13;
const WIDTH: usize = 400;
const HEIGHT: usize = 300;
static DELAY: AtomicU64 = AtomicU64::new(0);

/// Ends the program unless Enter was really pressed.
fn ask(prompt: &str) {
    print!("{prompt}，按 Enter 繼續…");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    let read = std::io::stdin().read_line(&mut line);
    if read.is_err() || !line.ends_with('\n') {
        println!("沒有確認，已取消");
        std::process::exit(1);
    }
}

/// Every pixel tells where it belongs: a gradient within four coloured corners.
fn colour(x: usize, y: usize) -> [u8; 3] {
    match (x < WIDTH / 2, y < HEIGHT / 2) {
        (true, true) => [(x / 2) as u8, 0, 220],
        (false, true) => [0, 220, (y / 2) as u8],
        (true, false) => [220, (x / 2) as u8, 0],
        (false, false) => [(y / 2) as u8, 200, 230],
    }
}

fn v5(masks: [u32; 4], pixel: impl Fn(usize, usize) -> u32) -> Vec<u8> {
    let mut bytes = vec![0; 124];
    let mut set = |at: usize, v: u32| bytes[at..at + 4].copy_from_slice(&v.to_le_bytes());
    set(0, 124);
    set(4, WIDTH as u32);
    set(8, HEIGHT as u32);
    set(12, 32 << 16 | 1);
    set(16, 3);
    for (i, mask) in masks.into_iter().enumerate() {
        set(40 + i * 4, mask);
    }
    set(56, 0x7352_4742);
    for y in (0..HEIGHT).rev() {
        for x in 0..WIDTH {
            bytes.extend(pixel(x, y).to_le_bytes());
        }
    }
    bytes
}

fn with_alpha(alpha: impl Fn(usize) -> u8) -> Vec<u8> {
    v5([0xff_0000, 0xff00, 0xff, 0xff00_0000], |x, y| {
        let [b, g, r] = colour(x, y);
        u32::from_le_bytes([b, g, r, alpha(x)])
    })
}

fn opaque() -> Vec<u8> {
    v5([0xff_0000, 0xff00, 0xff, 0], |x, y| {
        let [b, g, r] = colour(x, y);
        u32::from_le_bytes([b, g, r, 0])
    })
}

fn deep() -> Vec<u8> {
    v5([0x3ff0_0000, 0xf_fc00, 0x3ff, 0], |x, y| {
        let [b, g, r] = colour(x, y).map(|c| u32::from(c) << 2);
        r << 20 | g << 10 | b
    })
}

fn put(format: u32, bytes: &[u8]) -> Result<()> {
    // SAFETY: a private block, filled before the clipboard takes it over.
    unsafe {
        let block = GlobalAlloc(GMEM_MOVEABLE, bytes.len())?;
        let at = GlobalLock(block).cast::<u8>();
        assert!(!at.is_null());
        at.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
        let _ = GlobalUnlock(block);
        SetClipboardData(format, Some(HANDLE(block.0)))?;
    }
    Ok(())
}

unsafe extern "system" fn window_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if m == WM_RENDERFORMAT {
        let delay = Duration::from_millis(DELAY.load(Ordering::Relaxed));
        println!("被要求提供圖片，{delay:?} 後回應");
        std::thread::sleep(delay);
        let given = put(w.0 as u32, &opaque());
        println!(
            "回應{}",
            if given.is_ok() {
                "成功"
            } else {
                "時對方已放棄"
            }
        );
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(h, m, w, l) }
}

fn window() -> Result<HWND> {
    unsafe {
        let class = WNDCLASSW {
            hInstance: GetModuleHandleW(None)?.into(),
            lpszClassName: w!("shot-clipboard"),
            lpfnWndProc: Some(window_proc),
            ..Default::default()
        };
        RegisterClassW(&class);
        let popup = (WINDOW_EX_STYLE(0), WS_POPUP);
        let owner = Some(class.hInstance);
        CreateWindowExW(
            popup.0,
            class.lpszClassName,
            None,
            popup.1,
            0,
            0,
            0,
            0,
            None,
            None,
            owner,
            None,
        )
    }
}

fn open(window: HWND) -> Result<()> {
    let mut last = Ok(());
    for _ in 0..100 {
        last = unsafe { OpenClipboard(Some(window)) };
        if last.is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    last
}

fn place(window: HWND, picture: Option<&[u8]>, text: bool) -> Result<()> {
    ask("這會取代你目前剪貼簿的內容");
    open(window)?;
    unsafe {
        EmptyClipboard()?;
        let placed = match picture {
            Some(bytes) => put(format::V5, bytes),
            None => {
                // The null handle means "on request", so there is none to check.
                let _ = SetClipboardData(format::V5, None);
                Ok(())
            }
        };
        if text {
            let wide = "测试文字\0".encode_utf16().flat_map(u16::to_le_bytes);
            put(TEXT, &wide.collect::<Vec<_>>())?;
        }
        CloseClipboard()?;
        placed
    }
}

/// Never prints any contents, only whether they are the same.
#[derive(PartialEq)]
struct Snapshot {
    formats: Vec<u32>,
    owner: isize,
    sequence: u32,
    contents: Vec<(u32, u64)>,
}

fn snapshot(window: HWND) -> Result<Snapshot> {
    open(window)?;
    unsafe {
        let next = |f| Some(EnumClipboardFormats(f)).filter(|&f| f != 0);
        let formats: Vec<u32> = std::iter::successors(next(0), |&f| next(f)).collect();
        let mut contents = Vec::new();
        // In the safe order: asking for a made-up V5 first spoils the DIB.
        for format in [TEXT, format::DIB, format::V5] {
            if !formats.contains(&format) {
                continue;
            }
            let block = HGLOBAL(GetClipboardData(format)?.0);
            let at = GlobalLock(block).cast::<u8>();
            assert!(!at.is_null());
            let bytes = std::slice::from_raw_parts(at, GlobalSize(block));
            let mut hash = DefaultHasher::new();
            bytes.hash(&mut hash);
            let _ = GlobalUnlock(block);
            contents.push((format, hash.finish()));
        }
        let owner = GetClipboardOwner().map_or(0, |h| h.0 as isize);
        CloseClipboard()?;
        Ok(Snapshot {
            formats,
            owner,
            sequence: GetClipboardSequenceNumber(),
            contents,
        })
    }
}

fn compare(window: HWND) -> Result<()> {
    let before = snapshot(window)?;
    println!("格式：{:?}", before.formats);
    ask("已記下目前的剪貼簿。現在執行「从剪贴板贴图」");
    let after = snapshot(window)?;
    let same = |same| if same { "相同" } else { "不同" };
    println!("格式清單：{}", same(before.formats == after.formats));
    println!("擁有者：{}", same(before.owner == after.owner));
    println!("序號：{}", same(before.sequence == after.sequence));
    println!("內容：{}", same(before.contents == after.contents));
    Ok(())
}

fn main() -> Result<()> {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    let command = arguments.first().map_or("", String::as_str);
    let seconds = arguments.get(1).and_then(|s| s.parse::<f64>().ok());
    let duration = seconds
        .filter(|s| (0.0..=60.0).contains(s))
        .map(Duration::from_secs_f64);
    let window = window()?;
    match (command, duration) {
        ("picture", _) => place(window, Some(&opaque()), true)?,
        ("alpha", _) => {
            let alpha = |x| [0, 128, 255][x * 3 / WIDTH];
            place(window, Some(&with_alpha(alpha)), false)?;
        }
        ("transparent", _) => place(window, Some(&with_alpha(|_| 0)), false)?,
        ("deep", _) => place(window, Some(&deep()), false)?,
        ("delayed", Some(delay)) => {
            DELAY.store(delay.as_millis() as u64, Ordering::Relaxed);
            println!("先暫停剪貼簿歷史，否則它會先來讀這張圖。");
            place(window, None, false)?;
            println!("就緒。現在執行「从剪贴板贴图」。結束請按 Ctrl+C。");
            let mut msg = MSG::default();
            while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
                unsafe { DispatchMessageW(&msg) };
            }
        }
        ("hold", Some(time)) => {
            ask("按下後 2 秒開始占住剪貼簿");
            std::thread::sleep(Duration::from_secs(2));
            open(window)?;
            println!("占住 {time:?}，現在執行「从剪贴板贴图」");
            std::thread::sleep(time);
            unsafe { CloseClipboard()? };
            println!("已釋放");
        }
        ("compare", _) => compare(window)?,
        // Without a clipboard: do the pictures mean what they should?
        ("check", _) => {
            let read = |v5: &[u8]| dib::from_clipboard(v5, dib::Alpha::AsDeclared).unwrap();
            assert!(read(&opaque()).bgra() == read(&with_alpha(|_| 0)).bgra());
            assert!(read(&deep()).reduced());
            assert!(read(&with_alpha(|_| 128)).bgra()[3] == 128);
            println!("測試圖正確");
        }
        _ => println!("{HELP}"),
    }
    Ok(())
}
