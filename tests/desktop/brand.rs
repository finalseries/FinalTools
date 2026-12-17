//! The brand PR: the icon group the root build script embeds in `finaltools.exe`, the side the system takes from it,
//! the icons the running program gives the settings window's class, and the logo at the left end of the input row. The group is compared byte for byte with the
//! committed `assets/brand/app-icon.ico.b64`; the logo's pixels on screen with its pre-rendered picture.

use ft_launcher_win::windows::core::{HSTRING, PCWSTR};
use ft_launcher_win::windows::Win32::Foundation::{FreeLibrary, HMODULE, HWND};
use ft_launcher_win::windows::Win32::Graphics::Gdi::{
    DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
};
use ft_launcher_win::windows::Win32::System::LibraryLoader::{
    FindResourceW, LoadLibraryExW, LoadResource, LockResource, SizeofResource, LOAD_LIBRARY_AS_DATAFILE, LOAD_LIBRARY_AS_IMAGE_RESOURCE,
};
use ft_launcher_win::windows::Win32::UI::HiDpi::GetSystemMetricsForDpi;
use ft_launcher_win::windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, GetClassLongPtrW, GetIconInfo, LoadImageW, GCLP_HICON, GCLP_HICONSM, HICON, ICONINFO, IMAGE_ICON, LR_DEFAULTCOLOR,
    SM_CXICON, SM_CXSMICON,
};

use crate::kit::*;

const ICO_B64: &[u8] = include_bytes!("../../assets/brand/app-icon.ico.b64");
const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
const SIDES: [u32; 8] = [16, 20, 24, 32, 40, 48, 64, 256];
/// The tray's 设置 (PR 3's seam: 10 + the menu item).
const TRAY_SETTINGS: usize = 13;

/// The executable mapped as resources only, unmapped on drop.
struct Exe(HMODULE);

impl Exe {
    fn open() -> Exe {
        // SAFETY: mapping a file as a resource image; nothing in it runs.
        let m = unsafe {
            LoadLibraryExW(&HSTRING::from(env!("CARGO_BIN_EXE_finaltools")), None, LOAD_LIBRARY_AS_DATAFILE | LOAD_LIBRARY_AS_IMAGE_RESOURCE)
        };
        Exe(m.expect("the executable maps"))
    }

    /// A resource's bytes, by numeric type and id.
    fn resource(&self, kind: u16, id: u16) -> Option<Vec<u8>> {
        // SAFETY: the module stays mapped while the bytes are copied out; integer ids stand in for the names.
        unsafe {
            let res = FindResourceW(Some(self.0), PCWSTR(std::ptr::without_provenance(usize::from(id))), PCWSTR(std::ptr::without_provenance(usize::from(kind))));
            if res.is_invalid() {
                return None;
            }
            let data = LoadResource(Some(self.0), res).ok()?;
            let size = SizeofResource(Some(self.0), res) as usize;
            Some(std::slice::from_raw_parts(LockResource(data) as *const u8, size).to_vec())
        }
    }

    /// The program's icon at `side`, as the program loads it (`tray_icon::brand`).
    fn icon(&self, side: u32) -> HICON {
        // SAFETY: the module stays mapped for the call; the icon is the caller's.
        let h = unsafe { LoadImageW(Some(self.0.into()), PCWSTR(std::ptr::without_provenance(1)), IMAGE_ICON, side as i32, side as i32, LR_DEFAULTCOLOR) };
        HICON(h.expect("the icon loads").0)
    }
}

impl Drop for Exe {
    fn drop(&mut self) {
        // SAFETY: the module this value mapped.
        let _ = unsafe { FreeLibrary(self.0) };
    }
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// The committed .ico's images, in its order.
fn ico_images() -> Vec<Vec<u8>> {
    let ico = ft_launcher_win::base64::decode_vec(ICO_B64);
    assert_eq!((u16_at(&ico, 0), u16_at(&ico, 2)), (0, 1), "an icon file");
    (0..usize::from(u16_at(&ico, 4)))
        .map(|k| {
            let e = 6 + 16 * k;
            let (size, offset) = (u32_at(&ico, e + 8) as usize, u32_at(&ico, e + 12) as usize);
            ico[offset..offset + size].to_vec()
        })
        .collect()
}

/// An icon's colour pixels, BGRA rows top first, and its side, read back through `GetIconInfo` and `GetDIBits`.
fn icon_pixels(icon: HICON) -> (u32, Vec<u8>) {
    let mut ii = ICONINFO::default();
    // SAFETY: the icon is valid; both bitmaps GetIconInfo makes are deleted here; the buffer has the room
    // `GetDIBits` writes for `side` rows of `side` 32-bit pixels.
    unsafe {
        GetIconInfo(icon, &mut ii).expect("the icon's bitmaps");
        let mut bm = BITMAP::default();
        GetObjectW(ii.hbmColor.into(), std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut _));
        let side = bm.bmWidth as u32;
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: side as i32,
                biHeight: -(side as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut px = vec![0u8; (side * side * 4) as usize];
        let dc = GetDC(None);
        let rows = GetDIBits(dc, ii.hbmColor, 0, side, Some(px.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        let _ = DeleteObject(ii.hbmColor.into());
        let _ = DeleteObject(ii.hbmMask.into());
        assert_eq!(rows, side as i32, "every row read");
        (side, px)
    }
}

/// A 32-bit .ico image's colour pixels (after its 40-byte header, rows bottom first), turned top first.
fn entry_pixels(entry: &[u8], side: u32) -> Vec<u8> {
    assert_eq!(u32_at(entry, 0), 40, "a BITMAPINFOHEADER");
    assert_eq!(u16_at(entry, 14), 32, "32 bits a pixel");
    let row = (side * 4) as usize;
    let bits = &entry[40..40 + row * side as usize];
    bits.chunks_exact(row).rev().flatten().copied().collect()
}

/// The executable holds icon group 1 with the eight sides, each image identical to the committed .ico's.
#[test]
fn the_launcher_carries_the_brand_icon_group() {
    let exe = Exe::open();
    let group = exe.resource(RT_GROUP_ICON, 1).expect("icon group 1 in finaltools.exe");
    assert_eq!((u16_at(&group, 0), u16_at(&group, 2)), (0, 1), "a NEWHEADER of icons");
    let count = usize::from(u16_at(&group, 4));
    assert_eq!(group.len(), 6 + 14 * count, "one RESDIR per image");
    let images = ico_images();
    assert_eq!(count, images.len());
    let mut sides = Vec::new();
    for (k, image) in images.iter().enumerate() {
        let e = 6 + 14 * k;
        let side = if group[e] == 0 { 256 } else { u32::from(group[e]) };
        assert_eq!(group[e], group[e + 1], "square");
        assert_eq!(u16_at(&group, e + 6), 32, "{side}: 32 bits a pixel");
        assert_eq!(u32_at(&group, e + 8) as usize, image.len(), "{side}: BytesInRes");
        let id = u16_at(&group, e + 12);
        assert_eq!(exe.resource(RT_ICON, id).as_deref(), Some(image.as_slice()), "{side}: RT_ICON {id} is the committed image");
        sides.push(side);
    }
    assert_eq!(sides, SIDES);
}

/// Every side below 256 loads as its own entry, pixel for pixel: the small sides drawn for the grid are what the
/// tray and the title bar get, not a scaled 256.
#[test]
fn each_side_loads_as_its_own_entry() {
    let exe = Exe::open();
    let images = ico_images();
    for (k, &side) in SIDES.iter().enumerate().filter(|(_, &s)| s < 256) {
        let icon = exe.icon(side);
        let (got_side, got) = icon_pixels(icon);
        // SAFETY: the icon this test loaded.
        let _ = unsafe { DestroyIcon(icon) };
        assert_eq!(got_side, side);
        assert!(got == entry_pixels(&images[k], side), "{side}: the loaded icon is not the {side} px entry");
    }
}

/// The running program gives the settings window's class the brand icons at the sides the system asks for at the
/// primary monitor's DPI: the large one (Alt+Tab) at `SM_CXICON` and the small one at `SM_CXSMICON`, each the brand
/// icon of that side pixel for pixel. The tray's own image is not read here.
#[test]
fn the_settings_window_carries_the_brand_icons() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("brand-settings");
    let l = setup.start_test_build();
    l.wait("the tray icon shown", |s| s.tray.as_ref().is_some_and(|t| t.shown));
    assert_eq!(l.tray(TRAY_SETTINGS), 1, "the tray's 设置");
    let mut hwnd = HWND::default();
    assert!(
        wait_until(WAIT, || {
            hwnd = windows_of_process(ft_launcher_win::settings::CLASS, l.pid()).into_iter().find(|h| is_shown(*h)).unwrap_or_default();
            !hwnd.is_invalid()
        }),
        "the settings window shown\n{}",
        desk_report()
    );
    // SAFETY: plain queries of a window of this test's launcher.
    let (big, small) = unsafe { (GetClassLongPtrW(hwnd, GCLP_HICON), GetClassLongPtrW(hwnd, GCLP_HICONSM)) };
    assert!(big != 0 && small != 0, "the class has both icons");
    let primary = ft_launcher_win::monitors::enumerate().infos.iter().find(|m| m.primary).map_or(96, |m| m.dpi.0);
    // SAFETY: plain queries.
    let (large_side, small_side) = unsafe { (GetSystemMetricsForDpi(SM_CXICON, primary), GetSystemMetricsForDpi(SM_CXSMICON, primary)) };
    let exe = Exe::open();
    for (what, handle, asked) in [("large", big, large_side), ("small", small, small_side)] {
        let (side, got) = icon_pixels(HICON(handle as *mut _));
        assert_eq!(side as i32, asked, "the class's {what} icon has the side the system asks for at DPI {primary}");
        let want = exe.icon(side);
        let (_, expected) = icon_pixels(want);
        // SAFETY: the icon this test loaded.
        let _ = unsafe { DestroyIcon(want) };
        println!("the class's {what} icon: {side} px");
        assert!(got == expected, "the class's {what} icon ({side} px) is not the brand icon at that side");
    }
    close(hwnd);
    l.quit();
}


/// The window's pixels in a rectangle of the screen, BGRA rows top first.
fn screen_pixels(x: i32, y: i32, w: i32, h: i32) -> Vec<u8> {
    use ft_launcher_win::windows::Win32::Graphics::Gdi::{BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, SelectObject, SRCCOPY};
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut px = vec![0u8; (w * h * 4) as usize];
    // SAFETY: a memory DC and bitmap made, used and deleted here; the buffer holds `h` rows of `w` 32-bit pixels.
    unsafe {
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let bmp = CreateCompatibleBitmap(screen, w, h);
        let old = SelectObject(mem, bmp.into());
        BitBlt(mem, 0, 0, w, h, Some(screen), x, y, SRCCOPY).expect("the screen copies");
        SelectObject(mem, old);
        let rows = GetDIBits(mem, bmp, 0, h as u32, Some(px.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        assert_eq!(rows, h, "every row read");
    }
    px
}

/// The largest difference of a colour channel between the screen and the picture drawn over `bg`.
fn largest_difference(screen: &[u8], premultiplied: &[u8], bg: [u8; 3]) -> i32 {
    screen
        .chunks_exact(4)
        .zip(premultiplied.chunks_exact(4))
        .flat_map(|(s, p)| {
            let a = i32::from(p[3]);
            // B, G, R: the picture over the background, as Direct2D blends a premultiplied bitmap.
            (0..3).map(move |c| {
                let want = i32::from(p[c]) + (i32::from(bg[2 - c]) * (255 - a) + 127) / 255;
                (i32::from(s[c]) - want).abs()
            })
        })
        .max()
        .unwrap_or(0)
}

/// Whether the screen's `n`-pixel box shows the pre-rendered picture of `side` pixels over `bg`. Same sides: every
/// channel of every pixel within 3. Other sides (a scale between or beyond the five, drawn scaled): the corners are
/// the background, and interior points where the picture is opaque and even (a 5-by-5 neighbourhood of the picture
/// within 8 per channel) show that colour within 12; at least four such points.
fn logo_on_screen(screen: &[u8], n: i32, picture: &[u8], side: u32, bg: [u8; 3]) -> Result<(), String> {
    if side as i32 == n {
        let worst = largest_difference(screen, picture, bg);
        return if worst <= 3 { Ok(()) } else { Err(format!("one to one: largest channel difference {worst}")) };
    }
    let n = n as usize;
    let s = side as usize;
    let at = |buf: &[u8], w: usize, x: usize, y: usize| -> [i32; 4] {
        let i = (y * w + x) * 4;
        [i32::from(buf[i]), i32::from(buf[i + 1]), i32::from(buf[i + 2]), i32::from(buf[i + 3])]
    };
    for (x, y) in [(0, 0), (n - 1, 0), (0, n - 1), (n - 1, n - 1)] {
        let p = at(screen, n, x, y);
        if (0..3).any(|c| (p[c] - i32::from(bg[2 - c])).abs() > 3) {
            return Err(format!("scaled {side} to {n}: corner ({x}, {y}) is {p:?}, not the background"));
        }
    }
    let mut checked = 0;
    for gy in 0..9 {
        for gx in 0..9 {
            let (x, y) = (n * (2 + gx) / 13, n * (2 + gy) / 13);
            let (sx, sy) = ((2 * x + 1) * s / (2 * n), (2 * y + 1) * s / (2 * n));
            if sx < 2 || sy < 2 || sx + 2 >= s || sy + 2 >= s {
                continue;
            }
            let centre = at(picture, s, sx, sy);
            let even = (sy - 2..=sy + 2).all(|j| {
                (sx - 2..=sx + 2).all(|i| {
                    let q = at(picture, s, i, j);
                    q[3] == 255 && (0..3).all(|c| (q[c] - centre[c]).abs() <= 8)
                })
            });
            if !even {
                continue;
            }
            let got = at(screen, n, x, y);
            if (0..3).any(|c| (got[c] - centre[c]).abs() > 12) {
                return Err(format!("scaled {side} to {n}: ({x}, {y}) is {got:?}, the picture there {centre:?}"));
            }
            checked += 1;
        }
    }
    if checked < 4 { Err(format!("scaled {side} to {n}: only {checked} even points")) } else { Ok(()) }
}

/// The logo at the left end of the input row, at this machine's scale (the only one this desk can show), in the
/// light and the dark theme: the screen in its whole-pixel box is the pre-rendered picture over the theme's
/// background (`logo_on_screen`: exact at the five scales, sampled where the picture is drawn scaled); the input box starts right of it by the logo's room, holds the keyboard focus
/// after the summon, and takes typed text; the logo's box answers a hit test as the rest of the row does (it is not
/// a control); the logo is still there after the typing.
#[test]
fn the_logo_is_drawn_left_of_the_input_box() {
    use ft_launcher_core::placement::Dpi;
    use ft_launcher_win::logo::{self, Side};
    use ft_launcher_win::windows::Win32::Foundation::{LPARAM, WPARAM};
    use ft_launcher_win::windows::Win32::UI::HiDpi::GetDpiForWindow;
    use ft_launcher_win::windows::Win32::UI::WindowsAndMessaging::{
        GetGUIThreadInfo, GetWindowThreadProcessId, SendMessageW, GUITHREADINFO, WM_NCHITTEST,
    };
    let _one = serial();
    let _desk = Desk::new();
    for (theme, json, bg) in [
        ("light", r#"{"v":1,"data":{"theme":"light"}}"#, [0xFF, 0xFF, 0xFF]),
        ("dark", r#"{"v":1,"data":{"theme":"dark"}}"#, [0x20, 0x20, 0x20]),
    ] {
        let setup = Setup::new(&format!("brand-logo-{theme}"));
        std::fs::write(setup.data.join(ft_prefs_core::groups::Group::Preferences.file()), json).unwrap();
        let l = setup.start_test_build();
        l.summon();
        // SAFETY: plain query on this test's launcher window.
        let dpi = unsafe { GetDpiForWindow(l.hwnd) };
        let win = rect_of(l.hwnd);
        let (left, top, n) = logo::rect_px(Side::Left, win.right - win.left, dpi);
        println!("{theme}: dpi {dpi}, the logo's box {n} px at ({left}, {top})");
        let (picture, side) = logo::for_dpi(dpi);
        println!("{theme}: the picture used is {side} px ({})", if side as i32 == n { "one to one" } else { "scaled" });
        let mut last = Ok(());
        let drawn = wait_until(WAIT, || {
            last = logo_on_screen(&screen_pixels(win.left + left, win.top + top, n, n), n, picture, side, bg);
            last.is_ok()
        });
        assert!(drawn, "{theme}: the logo is drawn in its box ({last:?})\n{}", desk_report());
        let edit = rect_of(l.edit());
        let d = Dpi(dpi);
        assert_eq!(edit.left - win.left, d.px(16) + logo::room_px(dpi), "{theme}: the input box starts after the logo's room");
        assert!(edit.left - win.left >= left + n + d.px(logo::GAP_DIP), "{theme}: the box does not cover the logo");
        assert_eq!(edit.right - win.left, (win.right - win.left) - d.px(16), "{theme}: the box still ends where it did");
        assert!(wait_until(WAIT, || foreground() == l.hwnd), "{theme}: the input window in front\n{}", desk_report());
        let mut gui = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        // SAFETY: plain queries on this test's launcher window's thread; the structure is sized.
        unsafe { GetGUIThreadInfo(GetWindowThreadProcessId(l.hwnd, None), &mut gui) }.expect("the thread's GUI state");
        assert_eq!(gui.hwndFocus, l.edit(), "{theme}: the focus is in the input box");
        let hit = |x: i32, y: i32| {
            let at = (((win.top + y) as u32 as isize) << 16) | ((win.left + x) as u16 as isize);
            // SAFETY: a hit test sent to this test's launcher window; no pointers.
            unsafe { SendMessageW(l.hwnd, WM_NCHITTEST, Some(WPARAM(0)), Some(LPARAM(at))) }.0
        };
        assert_eq!(hit(left + n / 2, top + n / 2), hit(d.px(6), d.px(28)), "{theme}: the logo answers as the row around it");
        type_text("ab");
        l.wait("the box takes text", |s| s.text == "ab");
        // SAFETY: as above.
        unsafe { GetGUIThreadInfo(GetWindowThreadProcessId(l.hwnd, None), &mut gui) }.expect("the thread's GUI state");
        assert_eq!(gui.hwndFocus, l.edit(), "{theme}: the focus stays in the input box");
        let still = logo_on_screen(&screen_pixels(win.left + left, win.top + top, n, n), n, picture, side, bg);
        assert!(still.is_ok(), "{theme}: the logo is still drawn after the typing ({still:?})");
        l.quit();
    }
}
