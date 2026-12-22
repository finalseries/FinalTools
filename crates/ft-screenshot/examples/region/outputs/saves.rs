//! Exercise the product binary with synthetic pixels and a private save root.
use super::*;
use ft_shot_core::{
    notice::{FileName, SaveError},
    settings::{Format, SaveMode},
    wire::SaveOptions,
};
use std::{
    fs,
    path::{Path, PathBuf},
};

struct Sandbox(PathBuf);

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn start(
    host: &mut Host,
    pattern: &Fixture,
    folder: &Path,
    selection: Selection,
    format: Format,
    mode: SaveMode,
) -> (HWND, u64) {
    let mut settings = Settings::defaults(&Context {
        pictures: folder.to_str().unwrap(),
        installed: &|_| false,
    });
    settings.detect_windows = false;
    settings.selection = selection;
    settings.format = format;
    settings.quality = 93;
    settings.save_mode = mode;
    unsafe {
        DwmFlush().unwrap();
        assert_eq!(GetForegroundWindow(), pattern.1);
        let _ = AllowSetForegroundWindow(host.child.id());
    }
    host.send(ToHelper::Run {
        action: Action::Capture,
        trigger_window: (pattern.1).0 as u64,
        settings: Box::new(settings),
    });
    let h = host.overlay();
    mouse(h, WM_LBUTTONDOWN, 300, 100);
    mouse(h, WM_LBUTTONUP, 500, 250);
    if selection == Selection::Toolbar {
        click(h, 248, 93);
    }
    let FromHelper::RequestSaveContext { id } = host.next() else {
        panic!("missing save request")
    };
    (h, id)
}

fn click(h: HWND, width: i32, offset: i32) {
    let dpi = unsafe { GetDpiForWindow(h) } as i32;
    let px = |n: i32| (n * dpi + 48) / 96;
    let x = (500 - px(width)).max(0) + px(offset);
    let y = 250 + px(25);
    mouse(h, WM_LBUTTONDOWN, x, y);
    mouse(h, WM_LBUTTONUP, x, y);
}

fn reply(host: &mut Host, root: &Path, id: u64) {
    // Changing the four settings during capture must not change this output.
    let path = root.to_str().unwrap().to_owned();
    host.send(ToHelper::SaveContext {
        id,
        previous: Some(path.clone().try_into().unwrap()),
        options: Some(SaveOptions {
            save_mode: SaveMode::Ask,
            folder: path,
            format: Format::Jpeg,
            quality: 35,
        }),
    });
}

fn saved(
    host: &Host,
    pattern: &Fixture,
    folder: &Path,
    h: HWND,
    expected: image::ImageFormat,
    start: [i32; 2],
) {
    let FromHelper::Saved {
        folder: actual,
        file_name,
    } = host.next()
    else {
        panic!("missing Saved")
    };
    assert!(Path::new(actual.path()) == folder);
    state(host, 0, 0, 0);
    assert!(!unsafe { IsWindow(Some(h)) }.as_bool());
    assert_eq!(unsafe { GetForegroundWindow() }, pattern.1);
    let files: Vec<_> = fs::read_dir(folder).unwrap().collect();
    assert_eq!(files.len(), 1);
    let path = files[0].as_ref().unwrap().path();
    assert!(
        FileName::try_from(path.file_name().unwrap().to_str().unwrap().to_owned()).unwrap()
            == file_name
    );
    let bytes = fs::read(path).unwrap();
    assert_eq!(image::guess_format(&bytes).unwrap(), expected);
    let decoded = image::load_from_memory(&bytes).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (200, 150));
    let x0 = start[0] + 300 - unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) };
    let y0 = start[1] + 100 - unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) };
    let pixels = image::RgbaImage::from_fn(200, 150, |x, y| {
        let (x, y) = (x + x0 as u32, y + y0 as u32);
        image::Rgba([
            x as u8,
            y as u8,
            ((x >> 8) & 15 | (y >> 4) & 240) as u8,
            255,
        ])
    });
    if expected == image::ImageFormat::Png {
        assert!(decoded.to_rgba8() == pixels, "saved crop mismatch");
    } else {
        let mut encoded = Vec::new();
        let rgb = image::DynamicImage::ImageRgba8(pixels).to_rgb8();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut encoded, 93)
            .encode_image(&rgb)
            .unwrap();
        assert!(encoded == bytes, "JPEG source or quality mismatch");
    }
}

fn cancel_picker(host: &Host, owner: HWND) {
    let FromHelper::State(opened) = host.next() else {
        panic!("expected save dialog")
    };
    assert!(opened.overlay && opened.dialog);
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let hwnd = unsafe { GetForegroundWindow() };
        if unsafe { GetWindow(hwnd, GW_OWNER) } == Ok(owner)
            && unsafe { IsWindowVisible(hwnd) }.as_bool()
        {
            check_owner(hwnd, host.child.id());
            send(hwnd, WM_CLOSE, 0, 0);
            break;
        }
        assert!(Instant::now() < deadline, "picker did not open");
        thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(
        host.next(),
        FromHelper::State(State {
            dialog: false,
            ..opened
        })
    );
}

// Completion is reported from the worker before the UI consumes it. Until
// the toolbar is enabled, requests are ignored and cannot change the crop.
fn retry_request(host: &Host, h: HWND, width: i32, offset: i32) -> u64 {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        check_owner(h, host.child.id());
        click(h, width, offset);
        match host.replies.recv_timeout(Duration::from_millis(100)) {
            Ok(FromHelper::RequestSaveContext { id }) => return id,
            Err(mpsc::RecvTimeoutError::Timeout) if Instant::now() < deadline => continue,
            _ => panic!("missing retry"),
        }
    }
}

pub(super) fn verify(host: &mut Host, pattern: &Fixture) {
    use SaveMode::{Ask, Automatic};
    let root = std::env::temp_dir().join(format!("ft-save-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let dir = Sandbox(root);
    let root = &dir.0;
    let png = root.join("nested").join("png");
    let (h, id) = start(
        host,
        pattern,
        &png,
        Selection::Toolbar,
        Format::Png,
        Automatic,
    );
    let pos = origin(h);
    click(h, 248, 93);
    draw(h, 50);
    host.send(ToHelper::Ping {});
    assert_eq!(host.next(), FromHelper::Pong {});
    reply(host, root, id);
    saved(host, pattern, &png, h, image::ImageFormat::Png, pos);

    let jpg = root.join("jpeg");
    let (h, id) = start(
        host,
        pattern,
        &jpg,
        Selection::Save,
        Format::Jpeg,
        Automatic,
    );
    let pos = origin(h);
    reply(host, root, id);
    saved(host, pattern, &jpg, h, image::ImageFormat::Jpeg, pos);

    let cancelled = root.join("cancelled");
    let (h, id) = start(host, pattern, &cancelled, Selection::Save, Format::Png, Ask);
    reply(host, root, id);
    cancel_picker(host, h);
    let id = retry_request(host, h, 248, 93);
    reply(host, root, id);
    cancel_picker(host, h);
    send(h, WM_KEYDOWN, VK_ESCAPE.0 as usize, 0);
    state(host, 0, 0, 0);

    let (h, id) = start(
        host,
        pattern,
        &cancelled,
        Selection::Save,
        Format::Png,
        Automatic,
    );
    send(h, WM_KEYDOWN, VK_ESCAPE.0 as usize, 0);
    state(host, 0, 0, 0);
    reply(host, root, id);

    let retry = root.join("retry");
    fs::write(&retry, b"occupied").unwrap();
    let (h, id) = start(
        host,
        pattern,
        &retry,
        Selection::Save,
        Format::Png,
        Automatic,
    );
    let pos = origin(h);
    reply(host, root, id);
    assert_eq!(
        host.next(),
        FromHelper::Notice(Notice::SaveFailed {
            reason: SaveError::CreateFolder
        })
    );
    assert!(fs::read(&retry).unwrap() == b"occupied");
    let id = retry_request(host, h, 350, 175);
    reply(host, root, id);
    cancel_picker(host, h);
    assert!(fs::read(&retry).unwrap() == b"occupied");
    fs::remove_file(&retry).unwrap();
    let id = retry_request(host, h, 350, 105);
    reply(host, root, id);
    saved(host, pattern, &retry, h, image::ImageFormat::Png, pos);
    assert!(!cancelled.exists());
    assert_eq!(fs::read_dir(root).unwrap().count(), 3);
    println!("O5b live PNG/JPEG 200x150, snapshot, busy, cancel, Save As and retry passed");
}
