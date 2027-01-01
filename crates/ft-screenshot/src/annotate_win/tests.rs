use super::{
    color_picker::*,
    discard_confirm::{DiscardConfirm, Words},
    gdi_text::{label, GdiTextRasterizer},
    text_edit::{Event, FinishReason, TextEdit},
    Window,
};
use crate::{
    ask::{Part, DETAIL, TITLE, YES},
    pin_window::NATIVE_TEST,
};
use ft_screenshot::{
    annotate::{compose, TextRasterizer},
    glass::Icon,
};
use ft_shot_core::{
    annotate::{Color, Key, LocalPoint, Mark, Thickness},
    region::DesktopRect,
    watch::Choice,
};
use windows::{
    core::w,
    Win32::{
        Foundation::{HWND, LPARAM, RECT, WPARAM},
        System::Threading::{GetCurrentProcess, GetGuiResources, GR_GDIOBJECTS},
        UI::{
            Controls::{EM_GETLINECOUNT, EM_GETSEL},
            HiDpi::GetDpiForWindow,
            Input::KeyboardAndMouse::*,
            WindowsAndMessaging::*,
        },
    },
};

#[test]
fn cjk_and_line_metrics() {
    let _guard = NATIVE_TEST.lock().unwrap();
    let mut previous = 0;
    for size in [18, 28, 40] {
        let single = GdiTextRasterizer.rasterize("AB", size, 500, 200).unwrap();
        assert!(single.height > previous);
        previous = single.height;
        for text in ["繁體中文", "简体中文", "日本語", "한국어", "&"] {
            let mask = GdiTextRasterizer.rasterize(text, size, 500, 200).unwrap();
            assert!(mask.alpha.iter().any(|&a| a != 0));
            assert_eq!(mask.height, single.height);
        }
        let both = GdiTextRasterizer
            .rasterize("AB\r\nCD", size, 500, 200)
            .unwrap();
        assert_eq!(both.height, 2 * single.height);
        let lf = GdiTextRasterizer
            .rasterize("AB\nCD", size, 500, 200)
            .unwrap();
        assert!(both.alpha == lf.alpha);
        for row in both
            .alpha
            .chunks_exact((single.height * both.width) as usize)
        {
            assert!(row.iter().any(|&a| a != 0));
        }
    }
}

#[test]
fn clipping_without_wrap_or_resident_gdi() {
    let _guard = NATIVE_TEST.lock().unwrap();
    for (text, w, h) in [("X", 0, 100), ("X", 100, 0), ("", 100, 100)] {
        let m = GdiTextRasterizer.rasterize(text, 28, w, h).unwrap();
        assert_eq!((m.width, m.height, m.alpha.len()), (0, 0, 0));
    }
    let single = GdiTextRasterizer.rasterize("ABC", 28, 500, 200).unwrap();
    let long = "A".repeat(8191) + "😀ABC";
    let objects = || unsafe { GetGuiResources(GetCurrentProcess(), GR_GDIOBJECTS) };
    let before = objects();
    for _ in 0..8 {
        let narrow = GdiTextRasterizer.rasterize(&long, 28, 17, 200).unwrap();
        assert_eq!((narrow.width, narrow.height), (17, single.height));
        assert!(narrow.alpha.iter().any(|&a| a != 0));
        let short = GdiTextRasterizer.rasterize("A\nB", 28, 100, 10).unwrap();
        assert_eq!(short.height, 10);
    }
    assert!(objects() <= before);
}

#[test]
fn compose_text_and_number_in_selection() {
    let _guard = NATIVE_TEST.lock().unwrap();
    let marks = [
        Mark::Text {
            origin: LocalPoint { x: 75, y: 8 },
            color: Color::RED,
            font_px: 40,
            text: "ABCD".into(),
        },
        Mark::Number {
            center: LocalPoint { x: 25, y: 25 },
            value: 1,
            color: Color::BLUE,
            thickness: Thickness::MEDIUM,
        },
    ];
    let white = vec![255; 100 * 50 * 4];
    let image = compose(100, 50, &white, &marks, None, &GdiTextRasterizer).unwrap();
    assert_eq!(image.len(), white.len());
    let mut red = false;
    let mut blue = false;
    let mut digit = false;
    for (i, &p) in image.as_chunks::<4>().0.iter().enumerate() {
        let (x, y) = (i % 100, i / 100);
        if x >= 75 && y >= 8 {
            red |= p == [0, 0, 255, 255];
        } else if (7..43).contains(&x) && (7..43).contains(&y) {
            blue |= p == [255, 121, 41, 255];
            digit |= (20..30).contains(&x) && (16..34).contains(&y) && p == [255; 4];
        } else {
            assert!(p == [255; 4]);
        }
    }
    assert!(red && blue && digit);
}

#[test]
fn colorref_roundtrips() {
    for color in Color::PALETTE.into_iter().chain([Color {
        r: 7,
        g: 128,
        b: 231,
    }]) {
        let raw = color_to_colorref(color);
        assert_eq!(raw.to_le_bytes(), [color.r, color.g, color.b, 0]);
        assert_eq!(colorref_to_color(raw), color);
    }
}

const WORK: DesktopRect = DesktopRect {
    left: 10,
    top: 15,
    right: 610,
    bottom: 415,
};
fn owner() -> Window {
    unsafe {
        Window(
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("STATIC"),
                None,
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                None,
                None,
            )
            .unwrap(),
        )
    }
}
fn rect(h: HWND) -> RECT {
    let mut r = RECT::default();
    unsafe {
        GetWindowRect(h, &mut r).unwrap();
    }
    r
}
fn send(h: HWND, msg: u32, w: usize) -> usize {
    unsafe { SendMessageW(h, msg, Some(WPARAM(w)), Some(LPARAM(0))).0 as usize }
}

// Only this test thread's keyboard queue is changed. No system input.
// https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setkeyboardstate
fn key(h: HWND, vk: VIRTUAL_KEY, ctrl: bool, shift: bool) {
    modified_key(h, vk, ctrl, shift, false);
}

fn modified_key(h: HWND, vk: VIRTUAL_KEY, ctrl: bool, shift: bool, alt: bool) {
    unsafe {
        let mut saved = [0; 256];
        GetKeyboardState(&mut saved).unwrap();
        let mut state = saved;
        state[VK_CONTROL.0 as usize] = if ctrl { 128 } else { 0 };
        state[VK_SHIFT.0 as usize] = if shift { 128 } else { 0 };
        state[VK_MENU.0 as usize] = if alt { 128 } else { 0 };
        SetKeyboardState(&state).unwrap();
        send(h, WM_KEYDOWN, vk.0 as usize);
        SetKeyboardState(&saved).unwrap();
    }
}

#[test]
fn altgr_preserves_input_and_history() {
    let _guard = NATIVE_TEST.lock().unwrap();
    let owner = owner();
    let editor =
        TextEdit::open(owner.0, WORK, LocalPoint { x: 0, y: 0 }, Color::BLACK, 28).unwrap();
    let edit = unsafe { GetWindow(editor.hwnd(), GW_CHILD).unwrap() };
    send(edit, WM_CHAR, 'B' as usize);
    for (vk, ch) in [(VK_A, 'ą'), (VK_Z, 'ż'), (VK_Y, 'ý')] {
        modified_key(edit, vk, true, false, true);
        send(edit, WM_CHAR, ch as usize);
        assert_eq!(editor.take_event(), None);
    }
    assert!(editor.text() == "Bążý");
    key(edit, VK_Z, true, false);
    assert!(editor.text() == "Bąż");
}

#[test]
fn edit_history_restores_clipped_origin() {
    use windows::Win32::UI::Controls::{EM_GETFIRSTVISIBLELINE, EM_POSFROMCHAR};
    let _guard = NATIVE_TEST.lock().unwrap();
    let owner = owner();
    let editor = TextEdit::open(
        owner.0,
        WORK,
        LocalPoint { x: 450, y: 330 },
        Color::BLACK,
        28,
    )
    .unwrap();
    let edit = unsafe { GetWindow(editor.hwnd(), GW_CHILD).unwrap() };
    send(edit, WM_CHAR, 'B' as usize);
    unsafe {
        SetWindowTextW(edit, w!("ABCDEFGHIJKLMNOP\r\nEFGH\r\nABCDEFGHIJKLMNOP")).unwrap();
    }
    key(edit, VK_A, true, false);
    send(edit, WM_CHAR, 'X' as usize);
    assert!(editor.text() == "X");
    for vk in [VK_Z, VK_Y] {
        key(edit, vk, true, false);
        assert!(!editor.text().is_empty());
        assert!(editor.text().starts_with("ABC"));
        assert_eq!(rect(editor.hwnd()).right, WORK.right);
        assert_eq!(send(edit, EM_GETFIRSTVISIBLELINE, 0), 0);
        assert_eq!(send(edit, EM_POSFROMCHAR, 0) as i16, 0);
        key(edit, VK_Z, true, false);
        assert!(editor.text() == "B");
    }
}

#[test]
fn edit_clips_and_routes_ime() {
    let _guard = NATIVE_TEST.lock().unwrap();
    let owner = owner();
    let mut editor =
        TextEdit::open(owner.0, WORK, LocalPoint { x: 450, y: 330 }, Color::RED, 28).unwrap();
    let popup = editor.hwnd();
    let edit = unsafe { GetWindow(popup, GW_CHILD).unwrap() };
    let small = rect(popup);
    assert_eq!((small.left, small.top), (460, 345));
    send(edit, WM_IME_STARTCOMPOSITION, 0);
    assert!(editor.is_composing());
    for vk in [VK_ESCAPE, VK_RETURN, VK_SPACE, VK_2, VK_C, VK_PROCESSKEY] {
        key(edit, vk, vk == VK_C, vk == VK_C);
        assert_eq!(editor.take_event(), None);
    }
    send(edit, WM_IME_ENDCOMPOSITION, 0);
    assert!(!editor.is_composing());
    for vk in [VK_ESCAPE, VK_RETURN] {
        key(edit, vk, vk == VK_RETURN, false);
        assert_eq!(
            editor.take_event(),
            Some(Event::Finish(FinishReason::Commit))
        );
        assert!(unsafe { IsWindow(Some(edit)) }.as_bool());
    }
    unsafe {
        SetWindowTextW(edit, w!("繁體简体日本語한국어\r\n第二行\r\n第三行")).unwrap();
    }
    let large = rect(popup);
    assert_eq!((large.right, large.bottom), (WORK.right, WORK.bottom));
    assert!(large.right > small.right && large.bottom > small.bottom);
    assert_eq!(send(edit, EM_GETLINECOUNT, 0), 3);
    assert!(editor.text_changed());
    assert!(editor.finish_and_read() == "繁體简体日本語한국어\r\n第二行\r\n第三行");
    assert!(!editor.text_changed());
    drop(editor);
    for h in [edit, popup] {
        assert!(!unsafe { IsWindow(Some(h)) }.as_bool());
    }
}

#[test]
fn edit_keeps_clipped_origin() {
    use windows::Win32::UI::Controls::{EM_GETFIRSTVISIBLELINE, EM_POSFROMCHAR};
    let _guard = NATIVE_TEST.lock().unwrap();
    let owner = owner();
    let editor = TextEdit::open(
        owner.0,
        WORK,
        LocalPoint { x: 540, y: 350 },
        Color::BLUE,
        28,
    )
    .unwrap();
    let edit = unsafe { GetWindow(editor.hwnd(), GW_CHILD).unwrap() };
    for _ in 0..20 {
        send(edit, WM_CHAR, 65);
    }
    assert_eq!(send(edit, EM_POSFROMCHAR, 0) as i16, 0);
    for _ in 0..3 {
        send(edit, WM_CHAR, 13);
    }
    assert_eq!(send(edit, EM_GETFIRSTVISIBLELINE, 0), 0);
}

#[test]
fn edit_history_and_focus() {
    let _guard = NATIVE_TEST.lock().unwrap();
    let owner = owner();
    let editor =
        TextEdit::open(owner.0, WORK, LocalPoint { x: 0, y: 0 }, Color::WHITE, 18).unwrap();
    let edit = unsafe { GetWindow(editor.hwnd(), GW_CHILD).unwrap() };
    send(edit, WM_CHAR, 65);
    key(edit, VK_RETURN, false, false);
    send(edit, WM_CHAR, 13);
    assert!(editor.text() == "A\r\n");
    key(edit, VK_A, true, false);
    assert_eq!(send(edit, EM_GETSEL, 0), 3 << 16);
    assert_eq!(editor.take_event(), Some(Event::Key(Key::CtrlA)));
    for (vk, shift, action, value) in [
        (VK_Z, false, Key::CtrlZ, "A"),
        (VK_Y, false, Key::CtrlY, "A\r\n"),
        (VK_Z, false, Key::CtrlZ, "A"),
        (VK_Z, true, Key::CtrlShiftZ, "A\r\n"),
    ] {
        key(edit, vk, true, shift);
        assert_eq!(editor.take_event(), Some(Event::Key(action)));
        assert!(editor.text() == value);
    }
    key(edit, VK_C, true, true);
    for control in [1, 10, 25, 26, 27] {
        send(edit, WM_CHAR, control);
    }
    assert!(editor.text() == "A\r\n");
    send(edit, WM_KILLFOCUS, owner.0 .0 as usize);
    assert_eq!(
        editor.take_event(),
        Some(Event::Finish(FinishReason::FocusLost))
    );
}

#[test]
fn picker_cancel_joins() {
    let _guard = NATIVE_TEST.lock().unwrap();
    let owner = owner();
    let mut job = ColorPickerJob::open(owner.0, Color::BLUE, [7; 16]).unwrap();
    job.cancel();
    assert!(
        matches!(job.try_finish(),Some(ColorPickerResult::Cancelled{custom_colors}) if custom_colors==[7;16])
    );
    assert!(job.try_finish().is_none());
}

#[test]
fn picker_cancel_after_init() {
    use std::time::{Duration, Instant};
    let _guard = NATIVE_TEST.lock().unwrap();
    let owner = owner();
    let mut job = ColorPickerJob::open(owner.0, Color::RED, [0; 16]).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while job.hwnd().is_invalid() && Instant::now() < deadline {
        unsafe {
            let _ = PeekMessageW(
                &mut MSG::default(),
                None,
                0,
                0,
                PM_QS_SENDMESSAGE | PM_NOREMOVE,
            );
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let h = job.hwnd();
    job.cancel();
    assert!(!h.is_invalid());
    assert!(!unsafe { IsWindow(Some(h)) }.as_bool());
    assert!(matches!(
        job.try_finish(),
        Some(ColorPickerResult::Cancelled { .. })
    ));
}

/// SC-REQ-1143, 04's REQ-442: also of a longer text nothing is cut off, when it
/// opens and after a change of the language.
#[test]
fn a_question_has_room_for_its_texts() {
    let _guard = NATIVE_TEST.lock().unwrap();
    let owner = owner();
    let words = Words {
        icon: Icon::Again,
        says: |part| match part {
            Part::Yes => ft_common::tr!("好", "Record Again"),
            _ => ft_common::tr!(
                "好吗？",
                "Is there room for a text that is as long as this?"
            ),
        },
    };
    let dialog = DiscardConfirm::ask(owner.0, owner.0, WORK, words).unwrap();
    let h = dialog.hwnd();
    let seen = || unsafe {
        let (dpi, mut window) = (GetDpiForWindow(h), RECT::default());
        GetClientRect(h, &mut window).unwrap();
        for (id, size) in [(TITLE, 17), (DETAIL, 13), (YES, 14)] {
            let control = GetDlgItem(Some(h), id as i32).unwrap();
            let (mut text, mut r) = ([0; 128], RECT::default());
            let len = GetWindowTextW(control, &mut text) as usize;
            GetClientRect(control, &mut r).unwrap();
            let bold = id != DETAIL;
            let text = String::from_utf16_lossy(&text[..len]);
            let mask = label(&text, (size * dpi + 48) / 96, bold).unwrap();
            assert!(r.right >= mask.width as i32, "{text}: {r:?}");
            assert!(r.right < window.right);
        }
        window.right
    };
    let short = seen();
    let long = ft_common::lang::with(ft_common::lang::Lang::En, || {
        crate::labels::renew();
        seen()
    });
    crate::labels::renew();
    assert!(short < long && seen() == short, "{short} {long}");
}

#[test]
fn discard_enter_keeps_marks() {
    let _guard = NATIVE_TEST.lock().unwrap();
    let owner = owner();
    let dialog = DiscardConfirm::open(owner.0, WORK).unwrap();
    // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-isdialogmessagew
    unsafe {
        let msg = MSG {
            hwnd: GetFocus(),
            message: WM_KEYDOWN,
            wParam: WPARAM(VK_RETURN.0 as usize),
            ..Default::default()
        };
        assert!(IsDialogMessageW(dialog.hwnd(), &msg).as_bool());
    }
    assert_eq!(dialog.choice(), Some(Choice::Cancel));
}

#[test]
fn discard_defaults_to_cancel() {
    let _guard = NATIVE_TEST.lock().unwrap();
    let owner = owner();
    for (msg, id, expected) in [
        (WM_COMMAND, 2, Choice::Cancel),
        (WM_CLOSE, 0, Choice::Cancel),
        (WM_COMMAND, YES, Choice::Confirm),
    ] {
        let dialog = DiscardConfirm::open(owner.0, WORK).unwrap();
        let h = dialog.hwnd();
        assert_eq!(dialog.choice(), None);
        assert_eq!(send(h, DM_GETDEFID, 0), ((DC_HASDEFID as usize) << 16) | 2);
        unsafe {
            assert_eq!(GetFocus(), GetDlgItem(Some(h), 2).unwrap());
        }
        send(h, msg, id);
        assert_eq!(dialog.choice(), Some(expected));
        drop(dialog);
        assert!(!unsafe { IsWindow(Some(h)) }.as_bool());
    }
}
