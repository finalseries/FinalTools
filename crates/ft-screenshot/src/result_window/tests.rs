use super::{
    confirm::Confirm,
    copy::write,
    focus::takes,
    tools::{Act, Entry, Tool},
    window::{place, screen, work_area},
    *,
};
use crate::ask::{beside, YES};
use crate::theme::{Theme, DARK};
use crate::{ocr::fake::page, overlay::pick::clipboard::Clipboard, pin_window::NATIVE_TEST};
use ft_screenshot::output::copy::Attempt;
use ft_shot_core::{
    ocr::{Find, Language, Layout, TextSize, Tidy},
    region::DesktopRect,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::MutexGuard,
};
use windows::Win32::{
    Foundation::{LPARAM, LRESULT, RECT, WPARAM},
    Graphics::Gdi::{MonitorFromWindow, MONITOR_DEFAULTTONEAREST},
    UI::{
        Controls::{EM_GETHANDLE, EM_GETLIMITTEXT, EM_GETSEL, EM_REPLACESEL, EM_SETSEL, EM_UNDO},
        Input::KeyboardAndMouse::*,
    },
};

/// Larger than the pane, so that there is something to move.
fn image() -> PinImage {
    PinImage::from_vec(1200, 900, [30, 60, 90, 255].repeat(1200 * 900)).unwrap()
}

fn native() -> MutexGuard<'static, ()> {
    NATIVE_TEST.lock().unwrap_or_else(|e| e.into_inner())
}

/// As if this text had been read, one of its words after another.
fn read(text: &str) -> Read {
    let language = |tag: &str, name: &str, english: &str| Language {
        tag: tag.into(),
        name: name.into(),
        english: english.into(),
    };
    let installed = vec![
        language("en-US", "英语", "English"),
        language("zh-Hans-CN", "中文", "Chinese"),
    ];
    Read {
        page: page(text),
        wanted: None,
        language: "zh-Hans-CN".into(),
        installed: installed.try_into().unwrap(),
    }
}

/// What the stand-in clipboard answers next, and every text it accepted.
#[derive(Default)]
struct Board {
    next: Vec<Attempt<()>>,
    taken: Vec<String>,
}

/// Never shown and never in the foreground.
struct Desk {
    results: Results,
    board: Rc<RefCell<Board>>,
    notices: Vec<Notice>,
    now: u64,
}

impl Desk {
    fn new(text: &str) -> Self {
        let board = Rc::new(RefCell::new(Board::default()));
        let seen = board.clone();
        let commit: Commit = Box::new(move |text| {
            let mut board = seen.borrow_mut();
            let answer = board.next.pop().unwrap_or(Attempt::Committed);
            if matches!(answer, Attempt::Committed) {
                board.taken.push(String::from_utf16(text).unwrap());
            }
            answer
        });
        let mut desk = Self {
            results: Results::new(commit),
            board,
            notices: Vec::new(),
            now: 0,
        };
        desk.add(text);
        desk
    }

    fn add(&mut self, text: &str) {
        let origin = Origin {
            center: Point { x: 10, y: 10 },
            from: HWND::default(),
            back: HWND::default(),
        };
        self.results.open(read(text), image(), &origin).unwrap();
    }

    fn poll(&mut self) -> bool {
        self.now += 10;
        let notices = &mut self.notices;
        self.results.poll(self.now, &mut |n| notices.push(n))
    }

    fn frame(&self, i: usize) -> HWND {
        self.results.windows[i].hwnd()
    }
    fn child(&self, i: usize, class: PCWSTR) -> HWND {
        unsafe { FindWindowExW(Some(self.frame(i)), None, class, None) }.unwrap()
    }
    fn edit(&self) -> HWND {
        self.child(0, windows::core::w!("EDIT"))
    }
    fn button(&self) -> HWND {
        self.child(0, windows::core::w!("BUTTON"))
    }

    fn press_copy(&mut self) {
        let button = self.button();
        let id = unsafe { GetDlgCtrlID(button) } as usize;
        let w = id | (BN_CLICKED as usize) << 16;
        send(self.frame(0), WM_COMMAND, w, button.0 as isize);
    }

    fn dirty(&self) -> (u32, u32) {
        let state = self.results.merge_state(State::default());
        (state.results, state.dirty_results)
    }

    fn taken(&self) -> Vec<String> {
        std::mem::take(&mut self.board.borrow_mut().taken)
    }
    fn notices(&mut self) -> Vec<Notice> {
        std::mem::take(&mut self.notices)
    }
}

fn send(h: HWND, m: u32, w: usize, l: isize) -> isize {
    unsafe { SendMessageW(h, m, Some(WPARAM(w)), Some(LPARAM(l))) }.0
}

fn text(h: HWND) -> String {
    unsafe {
        let mut units = vec![0; GetWindowTextLengthW(h) as usize + 1];
        let n = GetWindowTextW(h, &mut units);
        String::from_utf16(&units[..n as usize]).unwrap()
    }
}

fn select(h: HWND, start: usize, end: isize) {
    send(h, EM_SETSEL, start, end);
}

fn selection(h: HWND) -> (u32, u32) {
    let (mut start, mut end) = (0u32, 0u32);
    let w = std::ptr::from_mut(&mut start) as usize;
    send(h, EM_GETSEL, w, std::ptr::from_mut(&mut end) as isize);
    (start, end)
}

fn type_(h: HWND, text: &str) {
    for unit in text.encode_utf16() {
        send(h, WM_CHAR, unit.into(), 1);
    }
}

// Only this test thread's keyboard queue is changed. No system input.
// https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setkeyboardstate
fn key_with(h: HWND, vk: VIRTUAL_KEY, held: &[VIRTUAL_KEY], l: isize) {
    unsafe {
        let mut saved = [0; 256];
        GetKeyboardState(&mut saved).unwrap();
        let mut state = [0; 256];
        for key in held {
            state[key.0 as usize] = 128;
        }
        SetKeyboardState(&state).unwrap();
        send(h, WM_KEYDOWN, vk.0 as usize, l);
        SetKeyboardState(&saved).unwrap();
    }
}

fn key(h: HWND, vk: VIRTUAL_KEY, held: &[VIRTUAL_KEY]) {
    key_with(h, vk, held, 1);
}

const CTRL: &[VIRTUAL_KEY] = &[VK_CONTROL];

#[test]
fn a_result_opens_unselected_unlimited_and_in_nobodys_way() {
    let _guard = native();
    let mut desk = Desk::new("Clean Room\r\n離线");
    let (frame, edit) = (desk.frame(0), desk.edit());
    assert!(text(edit) == "Clean Room\r\n離线");
    assert_eq!(selection(edit), (0, 0));
    assert!(send(edit, EM_GETLIMITTEXT, 0, 0) > 1 << 30);
    // The title and the label say nothing about the content.
    assert!(text(frame) == "文字识别结果");
    assert!(text(desk.child(0, windows::core::w!("STATIC"))) == "识别出的文字");
    unsafe {
        let ex = GetWindowLongW(frame, GWL_EXSTYLE) as u32;
        assert_eq!(ex & (WS_EX_TOPMOST | WS_EX_TOOLWINDOW).0, 0);
        assert!(GetWindow(frame, GW_OWNER).is_err());
        assert!(!IsWindowVisible(frame).as_bool());
    }
    assert!(!desk.poll());
    assert_eq!(desk.dirty(), (1, 0));
    assert!(desk.notices().is_empty() && desk.taken().is_empty());
}

#[test]
fn long_texts_are_complete_and_stay_editable() {
    let _guard = native();
    let long = ["一二三四五六七八"; 10_000].join("\r\n");
    let mut desk = Desk::new(&long);
    let edit = desk.edit();
    assert!(text(edit) == long);
    type_(edit, "字");
    assert!(text(edit).starts_with("字一二"));
    assert_eq!(desk.dirty(), (1, 1));
    desk.press_copy();
    desk.poll();
    assert!(desk.taken() == ["字".to_owned() + &long]);
    assert_eq!(desk.dirty(), (1, 0));
}

#[test]
fn the_button_copies_everything_and_ctrl_c_the_selection() {
    let _guard = native();
    let mut desk = Desk::new("AB\r\nCD");
    let edit = desk.edit();
    // Without a selection the clipboard is not even asked.
    key(edit, VK_C, CTRL);
    send(edit, WM_CHAR, 3, 1);
    desk.poll();
    assert!(desk.taken().is_empty() && desk.notices().is_empty());

    select(edit, 1, 5);
    key(edit, VK_C, CTRL);
    // Held down, it does not copy again.
    key_with(edit, VK_C, CTRL, 1 << 30 | 1);
    desk.poll();
    desk.poll();
    assert_eq!(desk.taken(), ["B\r\nC"]);
    send(edit, WM_COPY, 0, 0);
    desk.poll();
    assert_eq!(desk.taken(), ["B\r\nC"]);

    // A selection makes no difference to the button.
    desk.press_copy();
    desk.poll();
    key(desk.button(), VK_RETURN, &[]);
    desk.poll();
    assert_eq!(desk.taken(), ["AB\r\nCD", "AB\r\nCD"]);
    assert_eq!(desk.notices(), vec![Notice::Copied; 4]);

    select(edit, 0, -1);
    send(edit, WM_CLEAR, 0, 0);
    desk.press_copy();
    desk.poll();
    assert!(desk.taken().is_empty());
    assert_eq!(desk.notices(), [Notice::OcrNothingToCopy]);
}

#[test]
fn only_a_full_copy_makes_an_edited_text_safe_to_close() {
    let _guard = native();
    let mut desk = Desk::new("AB");
    let edit = desk.edit();
    type_(edit, "x");
    assert_eq!(desk.dirty(), (1, 1));
    select(edit, 0, 2);
    key(edit, VK_C, CTRL);
    desk.poll();
    assert_eq!(desk.dirty(), (1, 1));
    // Selecting everything first is a full copy too.
    key(edit, VK_A, CTRL);
    assert_eq!(selection(edit), (0, 3));
    key(edit, VK_C, CTRL);
    desk.poll();
    assert_eq!(desk.taken(), ["xA", "xAB"]);
    assert_eq!(desk.dirty(), (1, 0));
    // Back at the original text, which is no longer what was copied last.
    key(edit, VK_Z, CTRL);
    assert!(text(edit) == "AB");
    assert_eq!(desk.dirty(), (1, 1));
    key(edit, VK_Y, CTRL);
    assert_eq!(desk.dirty(), (1, 0));
}

#[test]
fn a_busy_clipboard_is_retried_with_the_text_of_the_request() {
    let _guard = native();
    let mut desk = Desk::new("AB");
    let edit = desk.edit();
    desk.board.borrow_mut().next = vec![Attempt::Busy(()), Attempt::Busy(())];
    desk.press_copy();
    assert!(desk.poll());
    type_(edit, "x");
    // A second request while the first one waits starts nothing.
    desk.press_copy();
    assert!(desk.poll());
    assert!(!desk.poll());
    assert!(!desk.poll());
    assert_eq!(desk.taken(), ["AB"]);
    assert_eq!(desk.notices(), [Notice::Copied]);
    assert_eq!(desk.dirty(), (1, 1));

    for (answer, notice) in [
        (Attempt::Failed, Notice::CopyFailed),
        (Attempt::Cleared, Notice::CopyFailedCleared),
        (Attempt::OutOfMemory, Notice::OutOfMemory),
    ] {
        desk.board.borrow_mut().next = vec![answer];
        desk.press_copy();
        assert!(!desk.poll());
        assert_eq!(desk.notices(), [notice]);
        assert_eq!(desk.dirty(), (1, 1));
    }

    desk.board.borrow_mut().next = (0..200).map(|_| Attempt::Busy(())).collect();
    desk.press_copy();
    let start = desk.now;
    while desk.poll() {}
    assert_eq!(desk.notices(), [Notice::CopyFailed]);
    assert!((1_000..=1_020).contains(&(desk.now - start)));
    assert!(desk.taken().is_empty() && text(edit) == "xAB");
}

#[test]
fn a_cut_deletes_only_after_the_clipboard_has_the_text() {
    let _guard = native();
    let mut desk = Desk::new("ABCD");
    let edit = desk.edit();
    desk.board.borrow_mut().next = vec![Attempt::Failed];
    select(edit, 1, 3);
    key(edit, VK_X, CTRL);
    send(edit, WM_CHAR, 24, 1);
    desk.poll();
    assert!(text(edit) == "ABCD");
    assert_eq!(desk.notices(), [Notice::CopyFailed]);

    key(edit, VK_DELETE, &[VK_SHIFT]);
    assert!(text(edit) == "ABCD");
    desk.poll();
    assert!(text(edit) == "AD");
    assert_eq!(desk.taken(), ["BC"]);
    assert_eq!(desk.dirty(), (1, 1));
    key(edit, VK_Z, CTRL);
    assert!(text(edit) == "ABCD");
    assert_eq!(desk.dirty(), (1, 0));

    // An edit during the retries leaves nothing to delete safely.
    desk.board.borrow_mut().next = vec![Attempt::Busy(())];
    select(edit, 1, 3);
    send(edit, WM_CUT, 0, 0);
    desk.poll();
    select(edit, 0, 0);
    type_(edit, "x");
    desk.poll();
    assert!(text(edit) == "xABCD");
    assert_eq!(desk.taken(), ["BC"]);

    // Cutting everything is an edit, not a copy of the current text.
    select(edit, 0, -1);
    send(edit, WM_CUT, 0, 0);
    desk.poll();
    assert!(text(edit).is_empty());
    assert_eq!(desk.dirty(), (1, 1));
}

/// `poll` may come much later, for example while a menu is open.
#[test]
fn a_copy_or_cut_takes_what_was_there_at_the_request() {
    let _guard = native();
    let mut desk = Desk::new("ABCD");
    let edit = desk.edit();
    select(edit, 1, 3);
    send(edit, WM_CUT, 0, 0);
    select(edit, 0, 1);
    // The first request still waits, so this one is dropped.
    send(edit, WM_COPY, 0, 0);
    desk.poll();
    assert_eq!(desk.taken(), ["BC"]);
    assert!(text(edit) == "AD");

    desk.press_copy();
    type_(edit, "x");
    desk.poll();
    assert_eq!(desk.taken(), ["AD"]);
    assert_eq!(desk.dirty(), (1, 1));
    // Edited since the request, so nothing is deleted.
    let before = text(edit);
    select(edit, 0, 1);
    key(edit, VK_X, CTRL);
    type_(edit, "y");
    let after = text(edit);
    desk.poll();
    assert!(desk.taken() == [&before[..1]] && text(edit) == after);
    assert_eq!(desk.notices(), vec![Notice::Copied; 3]);
}

/// Runs `f` while the control refuses one message: new text for lack of memory,
/// or a look at the text it has.
/// https://learn.microsoft.com/en-us/windows/win32/controls/en-errspace
fn without_memory(edit: HWND, refused: u32, f: impl FnOnce()) {
    thread_local!(static NEXT: Cell<(u32, WNDPROC)> = const { Cell::new((0, None)) });
    unsafe extern "system" fn refuse(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        let (refused, next) = NEXT.get();
        if m != refused {
            return CallWindowProcW(next, h, m, w, l);
        }
        if m == EM_REPLACESEL {
            let w = (EN_ERRSPACE as usize) << 16;
            send(GetParent(h).unwrap(), WM_COMMAND, w, h.0 as isize);
        }
        LRESULT(0)
    }
    unsafe {
        let old = SetWindowLongPtrW(edit, GWLP_WNDPROC, refuse as *const () as isize);
        NEXT.set((refused, std::mem::transmute::<isize, WNDPROC>(old)));
        f();
        SetWindowLongPtrW(edit, GWLP_WNDPROC, old);
    }
}

#[test]
fn a_cut_spares_text_that_could_not_be_read_since() {
    let _guard = native();
    let mut desk = Desk::new("ABCD");
    let edit = desk.edit();
    desk.board.borrow_mut().next = vec![Attempt::Busy(())];
    select(edit, 1, 3);
    send(edit, WM_CUT, 0, 0);
    assert!(desk.poll());
    without_memory(edit, EM_GETHANDLE, || {
        select(edit, 0, 0);
        type_(edit, "x");
        desk.poll();
    });
    assert_eq!(desk.taken(), ["BC"]);
    assert!(text(edit) == "xABCD");
    assert_eq!(desk.dirty(), (1, 1));
}

#[test]
fn the_clipboard_ends_up_with_the_last_request_of_all_windows() {
    let _guard = native();
    let mut desk = Desk::new("AB");
    desk.add("CD");
    let (first, second) = (desk.edit(), desk.child(1, windows::core::w!("EDIT")));
    // The second window asks first, and the clipboard is busy for a while.
    desk.board.borrow_mut().next = vec![Attempt::Busy(()), Attempt::Busy(())];
    for edit in [second, first] {
        select(edit, 0, 1);
        send(edit, WM_CUT, 0, 0);
        assert!(desk.poll());
        assert!(desk.taken().is_empty());
    }
    assert!(!desk.poll());
    assert_eq!(desk.taken(), ["C", "A"]);
    assert!(text(first) == "B" && text(second) == "D");
    assert_eq!(desk.notices(), [Notice::Copied, Notice::Copied]);
}

#[test]
fn a_refused_undo_does_not_make_an_edit_look_saved() {
    let _guard = native();
    let mut desk = Desk::new("AB");
    let edit = desk.edit();
    type_(edit, "x");
    without_memory(edit, EM_REPLACESEL, || key(edit, VK_Z, CTRL));
    assert!(text(edit) == "xAB");
    assert_eq!(desk.dirty(), (1, 1));
    send(desk.frame(0), WM_CLOSE, 0, 0);
    desk.poll();
    assert_eq!(desk.notices(), [Notice::OutOfMemory]);
    assert!(desk.results.windows[0].prompt().is_some());
}

#[test]
fn undo_goes_back_over_many_edits() {
    let _guard = native();
    let mut desk = Desk::new("一\r\n二");
    let edit = desk.edit();
    type_(edit, "ab");
    send(edit, WM_CHAR, 13, 1);
    // Replacing a selection is one step, however many messages it takes.
    select(edit, 0, 2);
    type_(edit, "三");
    assert!(text(edit) == "三\r\n一\r\n二");
    key(edit, VK_Z, CTRL);
    assert!(text(edit) == "ab\r\n一\r\n二");
    send(edit, EM_UNDO, 0, 0);
    assert!(text(edit) == "ab一\r\n二");
    send(edit, WM_UNDO, 0, 0);
    assert!(text(edit) == "一\r\n二");
    assert_eq!(desk.dirty(), (1, 0));
    key(edit, VK_Z, CTRL);
    for _ in 0..2 {
        key(edit, VK_Y, CTRL);
    }
    key(edit, VK_Z, &[VK_CONTROL, VK_SHIFT]);
    assert!(text(edit) == "三\r\n一\r\n二");
    // A tool that sets the whole text is an edit like any other.
    unsafe { SetWindowTextW(edit, windows::core::w!("新")) }.unwrap();
    key(edit, VK_Z, CTRL);
    assert!(text(edit) == "三\r\n一\r\n二");
    let new: Vec<u16> = "四\0".encode_utf16().collect();
    send(edit, EM_REPLACESEL, 1, new.as_ptr() as isize);
    assert_eq!(desk.dirty(), (1, 1));
    desk.poll();
    assert!(desk.notices().is_empty());
}

#[test]
fn control_characters_and_altgr_do_not_disturb_the_text() {
    let _guard = native();
    let mut desk = Desk::new("");
    let edit = desk.edit();
    for unit in (1..32).filter(|c| ![8, 13, 22].contains(c)).chain([127]) {
        send(edit, WM_CHAR, unit, 1);
    }
    assert!(text(edit).is_empty());
    for (vk, letter) in [(VK_A, "ą"), (VK_Z, "ż"), (VK_C, "ć"), (VK_X, "ź")] {
        key(edit, vk, &[VK_CONTROL, VK_MENU]);
        type_(edit, letter);
    }
    assert!(text(edit) == "ążćź");
    desk.poll();
    assert!(desk.taken().is_empty());
}

#[test]
fn an_input_method_keeps_its_keys_while_composing() {
    let _guard = native();
    let mut desk = Desk::new("AB");
    let edit = desk.edit();
    send(edit, WM_IME_STARTCOMPOSITION, 0, 0);
    for vk in [VK_ESCAPE, VK_TAB, VK_PROCESSKEY] {
        key(edit, vk, &[]);
    }
    desk.poll();
    assert_eq!(desk.dirty(), (1, 0));
    // Committed text counts once the composition is over.
    type_(edit, "字");
    assert_eq!(desk.dirty(), (1, 0));
    send(edit, WM_IME_ENDCOMPOSITION, 0, 0);
    assert_eq!(desk.dirty(), (1, 1));

    // Closing in the middle of one does not lose what was typed before.
    let mut desk = Desk::new("AB");
    let edit = desk.edit();
    send(edit, WM_IME_STARTCOMPOSITION, 0, 0);
    type_(edit, "字");
    send(desk.frame(0), WM_CLOSE, 0, 0);
    desk.poll();
    assert_eq!(desk.dirty(), (1, 1));
}

#[test]
fn tab_moves_between_text_and_button() {
    let _guard = native();
    let mut desk = Desk::new("AB");
    let (edit, button) = (desk.edit(), desk.button());
    let focus = || unsafe { GetFocus() };
    unsafe { SetFocus(Some(desk.frame(0))) }.unwrap();
    assert_eq!(focus(), edit);
    key(edit, VK_TAB, &[]);
    send(edit, WM_CHAR, 9, 1);
    assert_eq!(focus(), button);
    key(button, VK_TAB, &[VK_SHIFT]);
    assert_eq!(focus(), edit);
    assert!(text(edit) == "AB");
    // The picture is the third stop.
    let pane = desk.child(0, windows::core::w!("FinalTools.Screenshot.OcrPicture"));
    key(button, VK_TAB, &[]);
    assert_eq!(focus(), pane);
    // Then the tools, and the text again.
    key(pane, VK_TAB, &[]);
    for id in 110..115 {
        assert_eq!(unsafe { GetDlgCtrlID(focus()) }, id);
        key(focus(), VK_TAB, &[]);
    }
    assert_eq!(focus(), edit);
    key(edit, VK_TAB, &[VK_SHIFT]);
    assert_eq!(unsafe { GetDlgCtrlID(focus()) }, 114);
    key(button, VK_TAB, &[]);
    assert_eq!(focus(), pane);
    key(pane, VK_ESCAPE, &[]);
    desk.poll();
    assert_eq!(desk.dirty(), (0, 0));
}

#[test]
fn the_picture_is_beside_the_text_and_both_sides_can_be_changed() {
    let _guard = native();
    let desk = Desk::new("AB");
    let (frame, edit) = (desk.frame(0), desk.edit());
    let pane = desk.child(0, windows::core::w!("FinalTools.Screenshot.OcrPicture"));
    let rect = |h| {
        let mut r = RECT::default();
        unsafe { GetWindowRect(h, &mut r) }.unwrap();
        r
    };
    let width = |h| rect(h).right - rect(h).left;
    assert!(rect(pane).right < rect(edit).left && width(pane) > 0);
    // Two halves, as far as each side has what it needs at least.
    let px = |n: i32| {
        (n * unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(frame) } as i32 + 48) / 96
    };
    let mut area = RECT::default();
    unsafe { GetClientRect(frame, &mut area) }.unwrap();
    let most = (area.right - px(7) - px(180)).max(0);
    let least = px(264).min(most);
    assert_eq!(rect(edit).left - rect(pane).right, px(7));
    assert!((width(pane) - (area.right / 2).clamp(least, most)).abs() <= 1);

    // The line between them follows the pointer, but not to the very edge.
    let at = |x: i32| (20 << 16 | x) as isize;
    let was = width(pane);
    send(frame, WM_LBUTTONDOWN, 1, at(was + 2));
    send(frame, WM_MOUSEMOVE, 1, at(was + 62));
    assert_eq!(width(pane), (was + 60).min(most));
    send(frame, WM_MOUSEMOVE, 1, at(0));
    assert_eq!(width(pane), least);
    send(frame, WM_LBUTTONUP, 0, at(0));
    send(frame, WM_MOUSEMOVE, 0, at(was + 60));
    assert_eq!(width(pane), least);

    let view = || desk.results.windows[0].view();
    let whole = view();
    key(pane, VK_ADD, &[]);
    assert!(view().percent() > whole.percent());
    key(pane, VK_1, &[]);
    assert_eq!(view().percent(), 100);
    // Larger than the pane by enough on both sides, whatever the screen.
    while view().content().width() < width(pane) + 160 {
        key(pane, VK_ADD, &[]);
    }
    let left = view().content().left;
    send(pane, WM_LBUTTONDOWN, 1, 50 << 16 | 50);
    send(pane, WM_MOUSEMOVE, 1, 50 << 16 | 90);
    send(pane, WM_LBUTTONUP, 0, 50 << 16 | 90);
    assert_eq!(view().content().left, left + 40);
    key(pane, VK_0, &[]);
    assert_eq!(view(), whole);
}

#[test]
fn closing_asks_only_when_an_edit_would_be_lost() {
    let _guard = native();
    // Escape, from either control, and the close button.
    for how in 0..3 {
        let mut desk = Desk::new("AB");
        let (frame, edit, button) = (desk.frame(0), desk.edit(), desk.button());
        match how {
            0 => key(edit, VK_ESCAPE, &[]),
            1 => key(button, VK_ESCAPE, &[]),
            _ => _ = send(frame, WM_CLOSE, 0, 0),
        }
        assert!(unsafe { IsWindow(Some(frame)) }.as_bool());
        desk.poll();
        assert_eq!(desk.dirty(), (0, 0));
        assert!(!unsafe { IsWindow(Some(frame)) }.as_bool());
    }

    let mut desk = Desk::new("AB");
    desk.add("CD");
    let (frame, edit) = (desk.frame(0), desk.edit());
    type_(edit, "x");
    let enabled = |h| unsafe { IsWindowEnabled(h) }.as_bool();
    let prompt = |desk: &Desk| desk.results.windows[0].prompt();
    for discard in [false, true] {
        send(frame, WM_CLOSE, 0, 0);
        desk.poll();
        let shown = prompt(&desk).unwrap();
        // Only this window is locked. Asking again opens no second prompt.
        assert!(!enabled(frame) && enabled(desk.frame(1)));
        send(frame, WM_CLOSE, 0, 0);
        desk.poll();
        assert_eq!(prompt(&desk), Some(shown));
        if discard {
            send(shown, WM_COMMAND, YES, 0);
            desk.poll();
        } else {
            // Enter means the default, and that is to keep the text.
            let msg = MSG {
                hwnd: unsafe { GetFocus() },
                message: WM_KEYDOWN,
                wParam: WPARAM(VK_RETURN.0 as usize),
                ..Default::default()
            };
            assert!(desk.results.prompt_message(&msg));
            desk.poll();
            assert!(prompt(&desk).is_none() && enabled(frame));
            assert!(text(edit) == "xAB");
            assert_eq!(desk.dirty(), (2, 1));
        }
    }
    assert!(!unsafe { IsWindow(Some(frame)) }.as_bool());
    assert_eq!(desk.dirty(), (1, 0));
    assert!(desk.taken().is_empty());
}

#[test]
fn escape_and_the_close_box_of_the_prompt_cancel() {
    let _guard = native();
    let desk = Desk::new("AB");
    for (m, w) in [(WM_COMMAND, 2), (WM_CLOSE, 0)] {
        let confirm = Confirm::open(desk.frame(0), false).unwrap();
        assert_eq!(confirm.choice(), None);
        send(confirm.hwnd(), m, w, 0);
        assert_eq!(confirm.choice(), Some(ft_shot_core::watch::Choice::Cancel));
    }
}

#[test]
fn the_prompt_stays_on_the_screen_of_its_window() {
    let work = DesktopRect {
        left: -1920,
        top: 40,
        right: 0,
        bottom: 1080,
    };
    let owner = |left, top| RECT {
        left,
        top,
        right: left + 600,
        bottom: top + 400,
    };
    for (at, expected) in [
        (owner(-1500, 300), (-1350, 425)),
        (owner(-2500, -340), (-1920, 40)),
        (owner(-20, 1070), (-300, 930)),
    ] {
        assert_eq!(beside(work, at, 300, 150), expected);
    }
    // Too large for the screen: the start of it stays visible.
    assert_eq!(beside(work, owner(-1500, 300), 3000, 2000), (-1920, 40));

    let _guard = native();
    let desk = Desk::new("AB");
    let frame = desk.frame(0);
    for (x, y) in [(-540, 100), (100_000, 100_000)] {
        let flags = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
        unsafe { SetWindowPos(frame, None, x, y, 0, 0, flags) }.unwrap();
        let confirm = Confirm::open(frame, false).unwrap();
        let mut r = RECT::default();
        let monitor = unsafe {
            GetWindowRect(confirm.hwnd(), &mut r).unwrap();
            MonitorFromWindow(frame, MONITOR_DEFAULTTONEAREST)
        };
        let work = work_area(monitor).unwrap();
        assert!(r.left >= work.left && r.right <= work.right);
        assert!(r.top >= work.top && r.bottom <= work.bottom);
    }
}

#[test]
fn closing_a_window_ends_its_retries() {
    let _guard = native();
    let mut desk = Desk::new("AB");
    desk.board.borrow_mut().next = (0..9).map(|_| Attempt::Busy(())).collect();
    desk.press_copy();
    assert!(desk.poll());
    send(desk.frame(0), WM_CLOSE, 0, 0);
    assert!(!desk.poll());
    desk.board.borrow_mut().next.clear();
    desk.poll();
    assert!(desk.taken().is_empty() && desk.notices().is_empty());
}

#[test]
fn windows_keep_separate_texts() {
    let _guard = native();
    let mut desk = Desk::new("AB");
    desk.add("CD");
    type_(desk.child(1, windows::core::w!("EDIT")), "x");
    assert_eq!(desk.dirty(), (2, 1));
    assert!(text(desk.edit()) == "AB");
    send(desk.frame(0), WM_CLOSE, 0, 0);
    desk.poll();
    assert_eq!(desk.dirty(), (1, 1));
    assert!(text(desk.edit()) == "xCD");
}

#[test]
fn placement_is_centred_and_never_larger_than_the_work_area() {
    let work = DesktopRect {
        left: -1920,
        top: 40,
        right: 0,
        bottom: 1080,
    };
    for (dpi, width, height) in [(96, 960, 560), (144, 1440, 840), (192, 1920, 1040)] {
        let r = place(work, dpi);
        assert_eq!((r.width(), r.height()), (width, height));
        assert_eq!((r.left - work.left, r.top - work.top), {
            ((1920 - width) / 2, (1040 - height) / 2)
        });
    }
    let small = DesktopRect {
        left: 5,
        top: 5,
        right: 300,
        bottom: 200,
    };
    assert_eq!(place(small, 192), small);
}

#[test]
fn a_centre_outside_every_screen_means_the_primary_one() {
    let far = Point {
        x: -1_000_000,
        y: -1_000_000,
    };
    let (work, dpi) = screen(far).unwrap();
    // The primary screen starts at the origin of the desktop.
    let primary = screen(Point { x: 0, y: 0 }).unwrap();
    assert!((work, dpi) == primary && dpi != 0);
}

#[test]
fn the_window_shrinks_no_further_than_its_controls_need() {
    let _guard = native();
    let desk = Desk::new("AB");
    let (frame, edit, button) = (desk.frame(0), desk.edit(), desk.button());
    let rect = |h| {
        let mut r = RECT::default();
        unsafe { GetWindowRect(h, &mut r) }.unwrap();
        r
    };
    let mut limits = MINMAXINFO::default();
    let l = std::ptr::from_mut(&mut limits) as isize;
    send(frame, WM_GETMINMAXINFO, 0, l);
    let (width, height) = (limits.ptMinTrackSize.x, limits.ptMinTrackSize.y);
    assert!(width >= 320 && height >= 200);
    for (w, h) in [(width, height), (width * 3, height * 2)] {
        let flags = SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE;
        unsafe { SetWindowPos(frame, None, 0, 0, w, h, flags) }.unwrap();
        let (outer, text, copy) = (rect(frame), rect(edit), rect(button));
        assert!(text.bottom > text.top && text.bottom <= copy.top);
        assert!(copy.bottom <= outer.bottom && copy.right <= outer.right);
        assert!(copy.left > outer.left && text.right <= outer.right);
    }
}

#[test]
fn only_the_starting_window_gives_up_the_focus() {
    let window = |n: usize| HWND(n as *mut _);
    assert!(takes(window(1), window(1)));
    assert!(!takes(window(2), window(1)));
    assert!(takes(HWND::default(), window(1)));
}

#[test]
fn the_old_clipboard_goes_only_after_the_text_is_ready() {
    struct Fake(&'static str, Vec<&'static str>);
    impl Fake {
        fn step(&mut self, name: &'static str) -> bool {
            self.1.push(name);
            self.0 != name
        }
    }
    impl Clipboard for Fake {
        type Block = ();
        fn prepare(&mut self, _: &str) -> Option<()> {
            unreachable!()
        }
        fn open(&mut self) -> bool {
            self.step("open")
        }
        fn empty(&mut self) -> bool {
            self.step("empty")
        }
        fn set(&mut self, _: ()) -> bool {
            self.step("set")
        }
        fn close(&mut self) {
            self.step("close");
        }
    }
    let run = |refuse, block| {
        let mut fake = Fake(refuse, Vec::new());
        (write(&mut fake, block), fake.1)
    };
    assert!(matches!(run("", None), (Attempt::OutOfMemory, s) if s.is_empty()));
    assert!(matches!(run("open", Some(())), (Attempt::Busy(()), s) if s == ["open"]));
    let (outcome, steps) = run("empty", Some(()));
    assert!(matches!(outcome, Attempt::Failed) && steps == ["open", "empty", "close"]);
    let all = ["open", "empty", "set", "close"];
    assert!(matches!(run("set", Some(())), (Attempt::Cleared, s) if s == all));
    assert!(matches!(run("", Some(())), (Attempt::Committed, s) if s == all));
}

fn act(desk: &Desk, act: Act) {
    desk.results.windows[0].state().act(act);
}

fn status(desk: &Desk) -> String {
    let label = desk.child(0, windows::core::w!("STATIC"));
    let class = windows::core::w!("STATIC");
    text(unsafe { FindWindowExW(Some(desk.frame(0)), Some(label), class, None) }.unwrap())
}

#[test]
fn another_layout_is_no_edit_but_can_be_undone() {
    let _guard = native();
    let mut desk = Desk::new("AB CD\r\nEF");
    let edit = desk.edit();
    assert_eq!(status(&desk), "6 字 · 2 行 · 中文");
    act(&desk, Act::Layout(Layout::OneLine));
    assert!(text(edit) == "AB CD EF");
    assert_eq!(status(&desk), "6 字 · 1 行 · 中文");
    assert_eq!(desk.dirty(), (1, 0));
    // An edit of the user is still one afterwards.
    type_(edit, "x");
    act(&desk, Act::Layout(Layout::Lines));
    assert!(text(edit) == "AB CD\r\nEF");
    assert_eq!(desk.dirty(), (1, 1));
    key(edit, VK_Z, CTRL);
    assert!(text(edit) == "xAB CD EF");
    // The next result opens as the settings say, not as this one was used.
    assert_eq!(desk.results.prefs().layout, Layout::Lines);
    act(&desk, Act::Layout(Layout::OneLine));
    act(&desk, Act::KeepLayout);
    desk.add("GH\r\nIJ");
    assert!(text(desk.child(1, windows::core::w!("EDIT"))) == "GH IJ");
    desk.poll();
    assert!(desk.notices().is_empty());
}

/// Next to typed letters, a layout can look like one more of them.
#[test]
fn another_layout_is_a_step_of_its_own() {
    let _guard = native();
    let desk = Desk::new("AB");
    let edit = desk.edit();
    select(edit, 0, -1);
    send(edit, WM_CLEAR, 0, 0);
    type_(edit, "A");
    act(&desk, Act::Layout(Layout::OneLine));
    assert!(text(edit) == "AB");
    select(edit, 2, 2);
    type_(edit, "C");
    act(&desk, Act::Undo);
    assert!(text(edit) == "AB");
    act(&desk, Act::Undo);
    assert!(text(edit) == "A");
}

#[test]
fn tidy_retries_an_edit_that_did_not_fit_the_document() {
    let _guard = native();
    let mut desk = Desk::new("ab");
    let edit = desk.edit();
    let state = desk.results.windows[0].state();
    state.refuse_edit.set(true);
    type_(edit, "x");
    select(edit, 0, -1);
    act(&desk, Act::Tidy(Tidy::Upper));
    assert_eq!(text(edit), "xab");
    assert_eq!(desk.dirty(), (1, 1));
    state.refuse_edit.set(false);
    act(&desk, Act::Tidy(Tidy::Upper));
    assert_eq!(text(edit), "XAB");
    desk.poll();
    assert_eq!(desk.notices(), [Notice::OutOfMemory]);
}

#[test]
fn tidying_takes_the_selection_or_everything_in_one_step() {
    let _guard = native();
    let desk = Desk::new("ab cd\r\nef");
    let edit = desk.edit();
    select(edit, 3, 5);
    act(&desk, Act::Tidy(Tidy::Upper));
    assert!(text(edit) == "ab CD\r\nef");
    assert_eq!(selection(edit), (3, 5));
    select(edit, 0, 0);
    act(&desk, Act::Tidy(Tidy::Upper));
    assert!(text(edit) == "AB CD\r\nEF");
    assert_eq!(desk.dirty(), (1, 1));
    act(&desk, Act::Undo);
    act(&desk, Act::Undo);
    assert!(text(edit) == "ab cd\r\nef");
    assert_eq!(desk.dirty(), (1, 0));
    // Nothing to tidy is no step.
    act(&desk, Act::Tidy(Tidy::BlankLines));
    assert_eq!(desk.dirty(), (1, 0));
}

#[test]
fn what_was_found_is_copied_without_counting_as_the_text() {
    let _guard = native();
    let mut desk = Desk::new("see https://a.cn or b@c.cn and d@e.cn or b@c.cn");
    let edit = desk.edit();
    let entries = desk.results.windows[0].state().entries(Tool::Find);
    // Two kinds, each with a heading; three finds, a line, and all of one kind.
    assert_eq!(entries.len(), 7);
    type_(edit, "x");
    act(&desk, Act::TakeAll(Find::Mail));
    desk.poll();
    act(&desk, Act::Take(5..17));
    desk.poll();
    assert_eq!(desk.taken(), ["b@c.cn\r\nd@e.cn", "https://a.cn"]);
    assert_eq!(selection(edit), (5, 17));
    assert_eq!(desk.dirty(), (1, 1));
}

#[test]
fn nothing_is_taken_from_a_text_that_is_no_longer_there() {
    let _guard = native();
    let mut desk = Desk::new("a@b.cn c@d.cn");
    let edit = desk.edit();
    without_memory(edit, EM_GETHANDLE, || {
        type_(edit, "x");
        act(&desk, Act::TakeAll(Find::Mail));
        act(&desk, Act::Take(0..6));
        let state = desk.results.windows[0].state();
        state
            .open_menu(Tool::Find, desk.child(0, windows::core::w!("BUTTON")))
            .unwrap();
    });
    desk.poll();
    assert!(desk.taken().is_empty());
    let notices = desk.notices();
    assert!(
        notices.len() >= 3 && notices.iter().all(|n| *n == Notice::OutOfMemory),
        "{notices:?}"
    );
}

#[test]
fn the_picture_is_read_again_in_the_language_that_was_chosen() {
    let _guard = native();
    let mut desk = Desk::new("AB");
    let edit = desk.edit();
    let tool = unsafe { GetDlgItem(Some(desk.frame(0)), 110) }.unwrap();
    let enabled = || unsafe { IsWindowEnabled(tool) }.as_bool();
    let ask = |desk: &mut Desk, tag: &str| {
        act(desk, Act::Language(Some(tag.into())));
        // A second choice while the first one runs is dropped.
        act(desk, Act::Language(None));
        desk.poll();
        let (id, language, image) = desk.results.asked().unwrap();
        assert_eq!(
            (language.as_deref(), image.as_output_image().width),
            (Some(tag), 1200)
        );
        id
    };
    let id = ask(&mut desk, "en-US");
    assert!(desk.results.asked().is_none());
    assert!(!enabled() && status(&desk) == "正在重新识别…");
    let mut notices = Vec::new();
    let again = Read {
        wanted: Some("en-US".into()),
        language: "en-US".into(),
        ..read("CD")
    };
    desk.results.reread(id, Ok(again), &mut |n| notices.push(n));
    assert!(enabled() && text(edit) == "CD");
    assert_eq!(status(&desk), "2 字 · 1 行 · 英语");
    assert_eq!(desk.dirty(), (1, 0));
    act(&desk, Act::KeepLanguage);
    assert_eq!(desk.results.prefs().language.as_deref(), Some("en-US"));

    // Without a result the text stays, and so does what it was read in.
    let id = ask(&mut desk, "zh-Hans-CN");
    let failed = Err(Notice::OcrNoText);
    desk.results.reread(id, failed, &mut |n| notices.push(n));
    assert_eq!(notices, [Notice::OcrNoText]);
    assert!(enabled() && text(edit) == "CD");
    act(&desk, Act::KeepLanguage);
    assert_eq!(desk.results.prefs().language.as_deref(), Some("en-US"));
    assert!(desk.results.contains(id) && !desk.results.contains(id + 1));
}

#[test]
fn a_result_is_copied_by_itself_only_if_that_is_wanted() {
    let _guard = native();
    let mut desk = Desk::new("AB");
    desk.poll();
    assert!(desk.taken().is_empty());
    act(&desk, Act::AutoCopy);
    desk.poll();
    assert!(desk.taken().is_empty() && desk.results.prefs().copy);
    desk.add("CD\r\nEF");
    desk.poll();
    assert_eq!(desk.taken(), ["CD\r\nEF"]);
    assert_eq!(desk.dirty(), (2, 0));
}

#[test]
fn the_text_can_have_the_whole_window_and_another_size() {
    let _guard = native();
    let desk = Desk::new("AB");
    let (frame, edit) = (desk.frame(0), desk.edit());
    let pane = desk.child(0, windows::core::w!("FinalTools.Screenshot.OcrPicture"));
    let width = |h| {
        let mut r = RECT::default();
        unsafe { GetWindowRect(h, &mut r) }.unwrap();
        r.right - r.left
    };
    let mut area = RECT::default();
    unsafe { GetClientRect(frame, &mut area) }.unwrap();
    let half = width(edit);
    unsafe { SetFocus(Some(pane)) }.unwrap();
    act(&desk, Act::Picture);
    assert_eq!(width(edit), area.right);
    assert_eq!(unsafe { GetFocus() }, edit);
    assert!(!desk.results.prefs().picture);
    // The marks are of no use without the picture, so it comes back with them.
    act(&desk, Act::Marks);
    assert_eq!(width(edit), half);
    assert!(desk.results.prefs().picture && desk.results.prefs().marks);

    let before = send(edit, WM_GETFONT, 0, 0);
    act(&desk, Act::Size(TextSize::Huge));
    assert_ne!(send(edit, WM_GETFONT, 0, 0), before);
    assert_eq!(desk.results.prefs().size, TextSize::Huge);
}

#[test]
fn each_window_keeps_its_own_size_of_the_text() {
    use windows::Win32::Graphics::Gdi::{GetObjectW, HGDIOBJ, LOGFONTW};
    let _guard = native();
    let mut desk = Desk::new("AB");
    desk.add("CD");
    let state = |i: usize| desk.results.windows[i].state();
    let chosen = |i: usize| {
        let entries = state(i).entries(Tool::Settings);
        let sizes = entries.into_iter().find_map(|e| match e {
            Entry::Sub(_, sizes) => Some(sizes),
            _ => None,
        });
        sizes.unwrap().into_iter().find_map(|e| match e {
            Entry::Choice {
                act: Act::Size(size),
                checked: true,
                ..
            } => Some(size),
            _ => None,
        })
    };
    let height = || {
        let font = send(desk.child(1, windows::core::w!("EDIT")), WM_GETFONT, 0, 0);
        let mut of = LOGFONTW::default();
        let size = size_of::<LOGFONTW>() as i32;
        unsafe {
            GetObjectW(
                HGDIOBJ(font as *mut _),
                size,
                Some(std::ptr::from_mut(&mut of).cast()),
            )
        };
        of.lfHeight
    };
    let (size, before) = (desk.results.prefs().size, height());
    state(0).act(Act::Size(TextSize::Huge));
    assert_eq!((chosen(0), chosen(1)), (Some(TextSize::Huge), Some(size)));
    // As after a change of the scale.
    state(1).renew_font();
    assert_eq!(height(), before);
    assert_eq!(desk.results.prefs().size, TextSize::Huge);
}

/// The windows share the settings, and each goes by what it shows itself.
#[test]
fn each_window_switches_its_own_picture_and_marks() {
    let _guard = native();
    let mut desk = Desk::new("AB");
    desk.add("CD");
    let do_ = |i: usize, act: Act| desk.results.windows[i].state().act(act);
    let checked = |i: usize| {
        let entries = desk.results.windows[i].state().entries(Tool::Settings);
        let find = |what: Act| {
            entries
                .iter()
                .any(|e| matches!(e, Entry::Choice { act, checked: true, .. } if *act == what))
        };
        (find(Act::Picture), find(Act::Marks))
    };
    let prefs = || {
        let prefs = desk.results.prefs();
        (prefs.picture, prefs.marks)
    };
    do_(0, Act::Picture);
    assert_eq!(
        (checked(0), checked(1), prefs()),
        ((false, false), (true, false), (false, false))
    );
    do_(1, Act::Picture);
    assert_eq!((checked(1), prefs()), ((false, false), (false, false)));
    do_(0, Act::Picture);
    do_(0, Act::Marks);
    assert_eq!(
        (checked(0), checked(1), prefs()),
        ((true, true), (false, false), (true, true))
    );
    // The settings have the picture, this window does not.
    do_(1, Act::Marks);
    assert_eq!((checked(1), prefs()), ((true, true), (true, true)));
    do_(1, Act::Picture);
    do_(1, Act::Marks);
    assert_eq!(
        (checked(1), prefs()),
        ((true, true), (true, true)),
        "marks nobody saw come with the picture"
    );
}

/// Another window changed the settings while the picture was being read.
#[test]
fn a_result_knows_the_language_that_was_asked_for() {
    let _guard = native();
    let mut desk = Desk::new("AB");
    let mut prefs = desk.results.prefs();
    prefs.language = Some("en-US".into());
    desk.results.set_prefs(prefs);
    desk.add("CD");
    let state = desk.results.windows[1].state();
    let chosen = |e: &Entry| {
        matches!(
            e,
            Entry::Choice {
                act: Act::Language(None),
                checked: true,
                ..
            }
        )
    };
    assert!(state.entries(Tool::Language).iter().any(chosen));
    state.act(Act::KeepLanguage);
    assert_eq!(desk.results.prefs().language, None);
}

#[test]
fn a_text_that_cannot_be_shown_changes_nothing() {
    let _guard = native();
    let mut desk = Desk::new("AB\r\nCD");
    act(&desk, Act::AutoCopy);
    let edit = desk.edit();
    let id = desk.results.windows[0].id;
    let again = Read {
        wanted: Some("en-US".into()),
        language: "en-US".into(),
        ..read("EF")
    };
    without_memory(edit, EM_REPLACESEL, || {
        desk.results.reread(id, Ok(again), &mut |_| ());
        act(&desk, Act::Layout(Layout::OneLine));
    });
    desk.poll();
    assert!(text(edit) == "AB\r\nCD" && desk.taken().is_empty());
    assert!(desk.notices().iter().all(|n| *n == Notice::OutOfMemory));
    let state = desk.results.windows[0].state();
    assert_eq!(
        (state.used.borrow().as_str(), state.layout_used.get()),
        ("zh-Hans-CN", Layout::Lines)
    );
    assert_eq!(*state.wanted.borrow(), None);
    // The page is still the one of the text.
    act(&desk, Act::Layout(Layout::OneLine));
    assert!(text(edit) == "AB CD");
}

#[test]
fn a_high_contrast_theme_has_only_the_colours_of_the_system() {
    let system = Theme::system();
    assert!(system.plain && !DARK.plain);
    assert_eq!(system.quiet, system.text);
    // Each kind of ground has its own colour for text, and only that one is
    // sure to be seen on it.
    use windows::Win32::Graphics::Gdi::{
        GetSysColor, COLOR_BTNTEXT, COLOR_WINDOW, COLOR_WINDOWTEXT,
    };
    let of = |index| unsafe { GetSysColor(index) };
    let pairs = [
        (system.text, COLOR_BTNTEXT),
        (system.written, COLOR_WINDOWTEXT),
        (system.field, COLOR_WINDOW),
    ];
    for (own, index) in pairs {
        assert_eq!(crate::theme::colour(own).0, of(index));
    }
    // Readable without one: white on the accent, and grey on the ground.
    let light = |c: [u8; 3]| c.map(u32::from).iter().sum::<u32>();
    assert!(light(DARK.quiet) > light(DARK.ground) + 300);
}

#[test]
fn every_tool_has_a_menu() {
    let _guard = native();
    let desk = Desk::new("AB");
    let state = desk.results.windows[0].state();
    for tool in Tool::ALL {
        assert!(!state.entries(tool).is_empty(), "{tool:?}");
    }
}

/// 04's REQ-442: an open window goes along with the language, and what was
/// typed stays.
#[test]
fn an_open_window_and_its_prompt_change_their_language() {
    let _guard = native();
    let desk = Desk::new("AB CD\r\nEF");
    let (frame, edit) = (desk.frame(0), desk.edit());
    type_(edit, "x");
    let prompt = Confirm::open(frame, false).unwrap();
    let discard = unsafe { GetDlgItem(Some(prompt.hwnd()), YES as i32) }.unwrap();
    let seen = || [frame, desk.button(), prompt.hwnd(), discard].map(text);
    let chinese = ["文字识别结果", "复制", "文字识别结果", "舍弃"];
    assert_eq!(seen(), chinese);
    ft_common::lang::with(ft_common::lang::Lang::En, || {
        crate::labels::renew();
        assert_eq!(
            seen(),
            ["Recognized Text", "Copy", "Recognized Text", "Discard"]
        );
        assert_eq!(status(&desk), "7 characters · 2 lines · Chinese");
        assert!(text(edit) == "xAB CD\r\nEF");
    });
    crate::labels::renew();
    assert_eq!(seen(), chinese);
}
