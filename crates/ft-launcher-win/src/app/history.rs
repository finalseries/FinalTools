// ------------------------------------------------------------------------------------------------ history

use super::*;

/// The history window's settings: its own hotkey and take, and the launcher's 呼出位置 (REQ-257).
fn history_settings(launcher: &ft_launcher_core::settings::Settings, clip: &ClipSettings) -> clip::Settings {
    clip::Settings { take: clip.default_take, position: launcher.summon_position, hotkey: clip.hotkey }
}

/// The history's session. Its gate always allows: the surface asks the program's gate for every press (WIN-204).
pub(super) fn history_session(
    launcher: &ft_launcher_core::settings::Settings,
    clip: &ClipSettings,
    monitors: &Monitors,
    remembered: Option<PointPx>,
) -> clip::Session {
    clip::Session::new(history_settings(launcher, clip), monitors.infos.clone(), remembered, Box::new(AllowAll))
}

/// The clipboard history's engine while it starts: the store is opened and the clipboard thread started on a
/// thread of their own, so neither the launcher's start nor a summon right after it waits for them.
pub(super) struct EngineStart {
    pub(super) thread: std::thread::JoinHandle<()>,
    answer: Receiver<Result<Arc<Engine>, String>>,
    /// The settings it was started with.
    settings: ClipSettings,
    /// Its answer has arrived.
    pub(super) ready: bool,
}

/// Starts the clipboard history's engine and clipboard threads (plan 1.1) on a thread of their own; the window is
/// told when they are ready. Copy path's slot learns the outcome before the window can attach the engine.
pub(super) fn start_engine(data_dir: &std::path::Path, settings: ClipSettings, hwnd: HWND) {
    let Some(slot) = with(|a| a.engine_slot.clone()) else { return };
    // Test builds only: the engine never starts, as when its start thread cannot be made (K-18's direct write).
    #[cfg(feature = "desktop-tests")]
    if std::env::var_os("FT_TEST_ENGINE_FAIL").is_some() {
        slot.publish(Slot::Failed);
        log("clipboard history: the engine could not be started (test switch); the history stays empty");
        return;
    }
    let started = slot.clone();
    let dir = data_dir.to_path_buf();
    let window = hwnd.0 as isize;
    let (tx, answer) = std::sync::mpsc::channel();
    #[cfg(feature = "desktop-tests")]
    let fault = with(|a| a.write_fault.clone());
    // 03's tap: the clipboard thread hands it each copy it reads, with recording on or off (03's REQ-327).
    let tap = with(|a| a.tap.clone());
    let thread = std::thread::Builder::new().name("clip-start".into()).spawn(move || {
        #[cfg_attr(not(feature = "desktop-tests"), allow(unused_mut))]
        let mut options = EngineOptions { settings, tap, ..EngineOptions::default() };
        #[cfg(feature = "desktop-tests")]
        {
            options.io.write_fault = fault;
        }
        let answer = Engine::start(&dir, options).map(Arc::new);
        started.publish(match &answer {
            Ok(e) => Slot::Ready(e.clone()),
            Err(_) => Slot::Failed,
        });
        let _ = tx.send(answer);
        // SAFETY: posting a message with no pointers in it; a window that is gone makes the call fail.
        unsafe {
            let _ = PostMessageW(Some(HWND(window as *mut _)), WM_ENGINE_STARTED, WPARAM(0), LPARAM(0));
        }
    });
    match thread {
        Ok(thread) => {
            with(|a| a.engine_start = Some(EngineStart { thread, answer, settings, ready: false }));
        }
        Err(e) => {
            slot.publish(Slot::Failed);
            log(&format!("clipboard history: the engine could not be started ({e}); the history stays empty"));
        }
    }
}

/// Takes the started engine into the history mode: when its answer has arrived and the history is not shown (a
/// shown history takes it at its next hide).
pub(super) fn attach_engine() {
    if history_shown() {
        return;
    }
    let Some(start) = with(|a| if a.engine_start.as_ref().is_some_and(|s| s.ready) { a.engine_start.take() } else { None }).flatten() else {
        return;
    };
    let _ = start.thread.join();
    let engine = match start.answer.try_recv() {
        Ok(Ok(e)) => e,
        Ok(Err(e)) => {
            log(&format!("clipboard history: the engine could not start ({e}); the history stays empty"));
            return;
        }
        Err(_) => {
            log("clipboard history: the engine's start gave no answer; the history stays empty");
            return;
        }
    };
    // 04's PR 9: the stored settings reach it through the hold, as at any arrival; the pages refresh after.
    pr9::attached(&engine, start.settings);
    engine.notify(handles().hwnd.0 as isize, WM_HISTORY_CHANGED);
    shots::history(engine.clone());
    let remembered = engine.remembered();
    let ops = Ops::start(engine.clone(), (handles().hwnd.0 as isize, WM_HISTORY_OPS));
    if ops.is_none() {
        log("clipboard history: the command thread could not be started; takes and changes are refused");
    }
    with(|a| {
        a.history.session = history_session(a.session.settings(), &a.clip, &a.monitors, remembered);
        a.history.engine = Some(engine);
        a.ops = ops;
    });
}

/// The history's settings after the page's guarded save: in force at once, as `apply_clip_settings` puts a hand
/// edit's (the clipboard session pushes no save).
pub(super) fn history_settings_saved(c: ClipSettings) {
    with(|a| a.clip = c);
    let engine = with(|a| a.history.engine.clone()).flatten();
    if engine.is_some() {
        // 04's PR 9: through the hold (H2); limits that would remove items are held.
        pr9::arrive(c);
    }
    let Some(settings) = with(|a| history_settings(a.session.settings(), &c)) else { return };
    history_dispatch(clip::Event::SettingsChanged(settings));
}

/// New clipboard history settings, from the link or `clipboard.json`, applied without a restart (REQ-297). A
/// history hotkey equal to the launcher's is refused with a notice and the earlier one stays (REQ-249).
pub(super) fn apply_clip_settings(mut s: ClipSettings) {
    let Some((refused, stored)) = with(|a| (a.table.refuses(HotkeySlot::History, s.hotkey), a.table.row(HotkeySlot::History).stored)) else { return };
    if refused.is_some() {
        show_notice(&equal_hotkeys_text(s.hotkey, true));
        s.hotkey = stored;
    }
    with(|a| a.clip = s);
    // 04's PR 9 (H2): an outside edit that would remove items is held and told; it removes only once confirmed.
    pr9::arrive(s);
    let Some(settings) = with(|a| history_settings(a.session.settings(), &s)) else { return };
    history_dispatch(clip::Event::SettingsChanged(settings));
    adopt(HotkeySlot::History, s.hotkey);
    settings::more::refresh();
}

/// One event through the history's session, then its effects, in order; then the preview follows the highlight.
pub(super) fn history_dispatch(event: clip::Event) {
    let effects = with(|a| guarded("history event", || a.history.session.handle(event))).flatten().unwrap_or_default();
    for e in effects {
        if guarded("history effect", || apply_history(e)).is_none() {
            break;
        }
    }
    follow_highlight();
    write_test_state();
}

/// Asks the worker for the preview of the highlighted item when it changed (REQ-250, REQ-263).
fn follow_highlight() {
    with(|a| {
        if !a.history.session.visible() {
            return;
        }
        let pane = a.history.session.layout().as_ref().and_then(crate::history::preview_pane);
        if let Some((id, pane)) = a.history.preview_wanted(pane) {
            a.history.send(Job::Preview { id, pane });
        }
    });
}

fn apply_history(effect: clip::Effect) {
    let h = handles();
    match effect {
        clip::Effect::Show { placement, .. } => {
            // A take of an earlier showing that is still unanswered is no longer this window's (REQ-282).
            with(|a| a.pending_take = None);
            // A press before this showing was not in the history: its double-click takes nothing.
            with(|a| a.history_pressed = false);
            surface_step(surface::Event::Shown { mode: Mode::History, foreground: foreground() }, None);
            with(|a| a.history.start_worker(h.hwnd.0 as isize, WM_HISTORY_WORKER));
            hgui::clear_text();
            place_history(placement);
            hgui::show();
        }
        clip::Effect::Focus => {
            // Back to the front as it is; the origin becomes the window in front now (REQ-248, REQ-287).
            surface_step(surface::Event::Shown { mode: Mode::History, foreground: foreground() }, None);
            with(|a| a.history.hold = false);
            hgui::focus();
        }
        clip::Effect::Hide { restore_origin } => {
            // The surface forgets the origin as it hides; a paste that follows goes to it (REQ-280, REQ-287).
            with(|a| {
                a.handed = if restore_origin { a.surface.origin() } else { None };
                a.history.release();
            });
            surface_step(surface::Event::Hidden { mode: Mode::History, restore: restore_origin }, None);
            // Hidden, not switched: an engine that started while the history was shown is taken now.
            if with(|a| a.surface.shown().is_none()).unwrap_or(false) {
                attach_engine();
            }
        }
        clip::Effect::Move { placement, .. } => place_history(placement),
        clip::Effect::SetText(text) => hgui::set_text(&text),
        clip::Effect::Redraw => hgui::refresh(),
        clip::Effect::Search(r) => with(|a| a.history.send(Job::Search(r))).unwrap_or(()),
        clip::Effect::SaveRemembered(at) => {
            if let Some(e) = with(|a| a.history.engine.clone()).flatten() {
                e.remember(at);
            }
        }
        clip::Effect::RememberFromNow => remember_from_now(),
        // REQ-401 ③: the history-taken notice carries the entry too (S4).
        clip::Effect::Notify(n @ clip::Notice::HotkeyUnavailable(_)) => show_linked_notice(&history_notice_text(&n)),
        clip::Effect::Notify(n) => show_notice(&history_notice_text(&n)),
        clip::Effect::Take { id, mode } => {
            let queued = with(|a| {
                a.take_ticket += 1;
                let ticket = a.take_ticket;
                a.pending_take = Some(ticket);
                a.ops.as_ref().is_some_and(|o| o.send(Op::Take { ticket, id, mode }))
            })
            .unwrap_or(false);
            if !queued {
                with(|a| a.pending_take = None);
                history_dispatch(clip::Event::TakeDone(Err(Refusal::StoreFailed)));
            }
        }
        clip::Effect::Paste | clip::Effect::Settle => {
            let paste = matches!(effect, clip::Effect::Paste);
            let origin = with(|a| a.handed.take()).flatten().map(|w| w.0 as isize);
            trace(|| format!("take written: {} toward the origin {}", if paste { "paste" } else { "settle" }, origin.unwrap_or(0)));
            if !send_op(Op::Deliver { origin, paste }) && paste {
                history_dispatch(clip::Event::Pasted { sent: false });
            }
        }
        clip::Effect::Pin(id) => change(Op::Pin(id)),
        clip::Effect::Unpin(id) => change(Op::Unpin(id)),
        clip::Effect::Delete(id) => change(Op::Delete(id)),
        clip::Effect::Clear(c) => change(Op::Clear(c)),
        clip::Effect::ShowItemMenu { id, items } => {
            match show_menu(items, history_item_look, history_menu_point()) {
                Some(item) => history_dispatch(clip::Event::MenuChosen { id, item }),
                None => history_dispatch(clip::Event::MenuClosed),
            }
            after_history_modal();
        }
        clip::Effect::ShowWindowMenu(scopes) => {
            match show_menu(scopes, |k| (0, '\u{E74D}', clear_label(*k).to_string()), history_menu_point()) {
                Some(scope) => history_dispatch(clip::Event::WindowMenuChosen(scope)),
                None => history_dispatch(clip::Event::MenuClosed),
            }
            after_history_modal();
        }
        clip::Effect::AskClear(scope) => {
            let (dpi, font) = with(|a| (a.font_dpi, a.font)).unwrap_or((96, HFONT::default()));
            let what = clear_question(scope);
            #[cfg(feature = "desktop-tests")]
            {
                with(|a| a.dialog_open = Some(clear_label(scope).to_string()));
                write_test_state();
            }
            let answer = ask_clear(h.history, what, dpi, font);
            #[cfg(feature = "desktop-tests")]
            with(|a| a.dialog_open = None);
            history_dispatch(clip::Event::ClearAnswered(answer.map(|pinned_too| Clear { kind: scope, pinned_too })));
            after_history_modal();
        }
    }
}

/// Queues a command for the history's command thread; false when there is none.
fn send_op(op: Op) -> bool {
    with(|a| a.ops.as_ref().is_some_and(|o| o.send(op))).unwrap_or(false)
}

/// A pin, unpin, delete or clear; refused at once when it cannot be queued.
fn change(op: Op) {
    if !send_op(op) {
        history_dispatch(clip::Event::Refused(Refusal::StoreFailed));
    }
}

/// The command thread's answers: a take's outcome, a refused change, the paste's fate.
pub(super) fn drain_history_ops() {
    let Some(answers) = with(|a| a.ops.as_ref().map(Ops::answers).unwrap_or_default()) else { return };
    for answer in answers {
        match answer {
            Done::Take { ticket, id, reply } => {
                let current = with(|a| {
                    if let Err(r) = reply.result {
                        a.history.take_refused(id, r);
                    }
                    let current = a.pending_take == Some(ticket);
                    if current {
                        a.pending_take = None;
                    }
                    current
                })
                .unwrap_or(false);
                trace(|| format!("take {ticket} answered: written {}, current {current}", reply.result.is_ok()));
                if current {
                    history_dispatch(clip::Event::TakeDone(reply.result));
                }
            }
            Done::Changed(Ok(())) => {}
            Done::Changed(Err(r)) => history_dispatch(clip::Event::Refused(r)),
            Done::Delivered { paste, outcome } => {
                trace(|| format!("delivered: paste {paste}, {outcome:?}"));
                if paste {
                    history_dispatch(clip::Event::Pasted { sent: outcome == Delivered::Sent });
                }
            }
        }
    }
}

/// After a menu or the clear dialog of the history: back to the search box, or hidden when the user went to
/// another application meanwhile (REQ-252).
fn after_history_modal() {
    let h = handles();
    if !history_shown() || !with(|a| a.history.session.visible()).unwrap_or(false) {
        return;
    }
    // SAFETY: plain queries and focusing our own control.
    unsafe {
        if counts_as_ours(GetForegroundWindow()) {
            let _ = SetFocus(Some(h.history));
        } else {
            history_dispatch(clip::Event::Deactivated);
        }
    }
}

/// An item menu entry with the key that does the same beside it (REQ-276, REQ-277).
fn history_item_look(item: &clip::MenuItem) -> (u8, char, String) {
    let (group, glyph, name) = match item {
        clip::MenuItem::Paste => (0, '\u{E77F}', tr!("粘贴", "Paste")),
        clip::MenuItem::CopyOnly => (0, '\u{E8C8}', tr!("仅复制", "Copy Only")),
        clip::MenuItem::Pin => (1, '\u{E718}', tr!("置顶", "Pin")),
        clip::MenuItem::Unpin => (1, '\u{E77A}', tr!("取消置顶", "Unpin")),
        clip::MenuItem::Delete => (1, '\u{E74D}', tr!("删除", "Delete")),
    };
    (group, glyph, format!("{name}\t{}", item.key_label()))
}

/// The window menu's clear commands (REQ-292).
fn clear_label(scope: Option<Kind>) -> &'static str {
    match scope {
        None => tr!("清空全部", "Clear All"),
        Some(Kind::Text) => tr!("清空文本", "Clear Text"),
        Some(Kind::Image) => tr!("清空图片", "Clear Images"),
        Some(Kind::Files) => tr!("清空文件", "Clear Files"),
    }
}

/// What the clear dialog asks (REQ-292, REQ-293).
pub(super) fn clear_question(scope: Option<Kind>) -> &'static str {
    match scope {
        None => tr!("清空全部历史项", "Clear all history items"),
        Some(Kind::Text) => tr!("清空全部文本项", "Clear all text items"),
        Some(Kind::Image) => tr!("清空全部图片项", "Clear all image items"),
        Some(Kind::Files) => tr!("清空全部文件项", "Clear all file items"),
    }
}

/// Where a history menu opens: at the pointer after a right-click, else under the highlighted row, or under the
/// search box when no row is highlighted.
fn history_menu_point() -> POINT {
    let h = handles();
    let (at_pointer, spot) = with(|a| {
        let l = a.history.session.layout()?;
        let v = a.history.session.view();
        let spot = match v.selected.filter(|s| *s >= v.top && *s < v.top + l.rows as usize) {
            Some(s) => {
                let r = l.row((s - v.top) as u32);
                POINT { x: r.left + l.dpi.px(48), y: r.bottom }
            }
            None => POINT { x: l.search_box.left, y: l.search_box.bottom },
        };
        Some((a.menu_at == MenuAt::Pointer, spot))
    })
    .flatten()
    .unwrap_or((true, POINT::default()));
    if at_pointer {
        return pointer();
    }
    let mut pt = spot;
    // SAFETY: converting a point of our own window.
    unsafe {
        let _ = ClientToScreen(h.history, &mut pt);
    }
    pt
}

fn history_notice_text(n: &clip::Notice) -> String {
    match n {
        clip::Notice::HotkeyUnavailable(hk) => trf!(
            "FinalTools：快捷键 {} 已被其他程序占用，暂时无法用它呼出剪贴板历史。{HOTKEY_LINK}更换剪贴板历史的快捷键。",
            "FinalTools: Another app is using {}, so it can’t open the clipboard history for now. {HOTKEY_LINK} and change the clipboard history shortcut.",
            hotkey_text(*hk)
        ),
        clip::Notice::Refused(r) => refusal_text(r),
        clip::Notice::SkippedPaths(n) => trf!(zh: ("FinalTools：已复制，略过了 {n} 项已不存在的路径。"), en: ("FinalTools: Copied, except for {}.", lang::count(*n, "path that no longer exists", "paths that no longer exist"))),
        clip::Notice::PasteByHand => tr!("FinalTools：内容已复制到剪贴板，但没能自动粘贴，请手动粘贴（Ctrl+V）。", "FinalTools: The content was copied, but couldn’t be pasted automatically. Press Ctrl+V to paste it.").to_owned(),
    }
}

/// The notice for a refused history command (REQ-236, REQ-243, REQ-245, REQ-286). The wording is the
/// implementation's choice; each says what failed and what was left unchanged.
fn refusal_text(r: &Refusal) -> String {
    let text = match r {
        Refusal::Gone => tr!("这一条已不在历史里。", "This item is no longer in the history."),
        Refusal::PinnedFull => tr!("置顶的条目已达上限，请先取消一些置顶。", "You’ve reached the limit for pinned items. Unpin some first."),
        Refusal::ImageUnavailable => tr!("这张图片不可用，没有复制。可以删除这一条。", "This image isn’t available, so nothing was copied. You can delete this item."),
        Refusal::TextDamaged => tr!("这一条的内容已损坏，无法使用，已从历史里移除。", "This item was damaged and couldn’t be used, so it was removed from the history."),
        Refusal::AllPathsGone => tr!("这一条里的文件都已不存在，没有复制。可以删除这一条。", "The files in this item no longer exist, so nothing was copied. You can delete this item."),
        Refusal::ClipboardBusy => tr!("剪贴板正被其他程序占用，没有复制。请稍后再试。", "Another app is using the clipboard, so nothing was copied. Try again later."),
        Refusal::ClipboardEmptied => tr!("写入剪贴板失败：剪贴板已被清空，这一条没能写入。请再试一次。", "This item couldn’t be copied, and the clipboard is now empty. Try again."),
        Refusal::OutOfRange(_) => tr!("设置的值超出了允许的范围。", "This value is outside the allowed range."),
        Refusal::StoreFailed => tr!("没能保存这次更改，请稍后再试。", "This change couldn’t be saved. Try again later."),
    };
    trf!("FinalTools：{text}", "FinalTools: {text}")
}

/// Moves the history window to its placement at its full size. The font of the dialogs it owns follows its scale.
fn place_history(p: ft_launcher_core::placement::Placement) {
    hgui::place_at(p.x, p.y, p.width, p.max_height);
    set_edit_font(p.dpi.0);
}

pub(super) fn history_shown() -> bool {
    with(|a| a.surface.shown() == Some(Mode::History)).unwrap_or(false)
}

/// The engine says the history changed (REQ-258, CW-10): the list follows while the window is shown.
pub(super) fn on_history_changed() {
    let Some(items) = with(|a| a.history.session.visible().then(|| a.history.load())).flatten() else { return };
    history_dispatch(clip::Event::HistoryChanged(items));
}

/// The worker's answers: search results and previews.
pub(super) fn drain_history_worker() {
    let Some(answers) = with(|a| a.history.answers()) else { return };
    let mut redraw = false;
    for answer in answers {
        match answer {
            Answer::Found { generation, hits } => history_dispatch(clip::Event::Found { generation, hits }),
            Answer::Preview { id, pane, preview } => {
                if with(|a| a.history.preview_read(id, pane, preview)) == Some(true) {
                    history_dispatch(clip::Event::Refused(Refusal::TextDamaged));
                }
                redraw = true;
            }
        }
    }
    if redraw {
        write_test_state();
        hgui::refresh();
    }
}

/// A click in the history window: on a filter chip, at this pixel of the window, or on the row the window drew
/// under the pointer (REQ-269, REQ-273).
pub(super) fn history_click(x: i32, y: i32, row: Option<u64>) {
    let chip = with(|a| a.history.session.layout().and_then(|l| l.chip_at(x, y))).flatten();
    if let Some(c) = chip {
        history_dispatch(clip::Event::FilterChosen(ft_clip_core::search::Filter::ORDER[c]));
    } else if let Some(r) = row.and_then(history_row_of) {
        history_dispatch(clip::Event::RowClicked(r));
    }
}

/// Where the item a row was drawn for is in the list now; `None` once it has left the list.
pub(super) fn history_row_of(id: u64) -> Option<usize> {
    with(|a| crate::history::row_of(a.history.session.view(), ft_clip_core::model::ItemId(id))).flatten()
}

/// Opens the history window on this item, in the way of its hotkey (15's REQ-1522). One that is not there any more is
/// told, and the input window stays.
pub(super) fn open_clip(clip: u64) {
    let id = ft_clip_core::model::ItemId(clip);
    let there = with(|a| a.history.engine.clone()).flatten().is_some_and(|e| {
        let all = e.snapshot();
        all.pinned.iter().chain(&all.normal).any(|i| i.id() == id)
    });
    if there {
        summon_by(HotkeySlot::History);
        if !history_shown() {
            // The summon gate or a dialog refused.
            return;
        }
        if let Some(row) = history_row_of(clip) {
            return history_dispatch(clip::Event::RowClicked(row));
        }
    }
    // It may also have gone while the window opened.
    show_notice(&notice_text(&Notice::ShotGone));
    shots::gone(ft_shots_core::Place::Clip(clip));
}

/// The window menu, as Ctrl+M opens it.
pub(super) fn history_window_menu() {
    let composing = hgui::composing();
    history_dispatch(clip::Event::Key { key: clip::WINDOW_MENU_KEY.0, mods: clip::WINDOW_MENU_KEY.1, composing });
}
