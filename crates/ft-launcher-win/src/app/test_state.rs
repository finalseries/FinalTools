//! The state file read by the desktop tests.

#[cfg(feature = "desktop-tests")]
use super::*;

// ------------------------------------------------------------------------------------------- test state

/// Test builds only, written whether or not a notice is up, from the app's own state inside `write_test_state`'s one
/// borrow (S4): `hotkey` with the slot as the second field, then the name and `registered <id>`, `form`, `taken` or
/// `same`; `hotkey_counts` with the registrations and releases since start and the ids kept aside; PR 6's
/// `quiet_dnd` 0 or 1, `quiet_list` with how many names the list holds, `quiet_commits` with the page's adds since
/// start, and `guard_hooks` with the hooks installed and
/// the hooks whose removal was refused; `notice_entry` 0 or 1 from `a.notice_entry`; `notice_clicks`, the clicks on
/// the notice since start. All fields tab-separated. The tests read these raw from the state file: the kit's `query`
/// keeps only `settings_` keys.
#[cfg(feature = "desktop-tests")]
fn hotkey_lines(a: &App) -> String {
    let mut out = String::new();
    for slot in HotkeySlot::ALL {
        let row = a.table.row(slot);
        let status = match row.status {
            RowStatus::Registered(id) => format!("registered {}", id.get()),
            RowStatus::Unavailable(Why::Form(_)) => "form".to_string(),
            RowStatus::Unavailable(Why::Taken) => "taken".to_string(),
            RowStatus::Unavailable(Why::SameAs(_)) => "same".to_string(),
            RowStatus::Unavailable(Why::Lost) => "lost".to_string(),
            RowStatus::Yielded => "yielded".to_string(),
        };
        out.push_str(&format!("hotkey	{}	{}	{status}
", slot_name(slot), hotkey_text(row.stored)));
    }
    let (registered, released) = crate::hotkeys::counts();
    out.push_str(&format!("hotkey_counts	{registered}	{released}	{}
", a.table.aside().len()));
    // PR 6, always written (B1): the two settings as the guard reads them, and the guard's hooks: installed now
    // (foreground, window) and those whose removal was refused (N9; kept and tried again).
    out.push_str(&format!("quiet_dnd	{}
", u8::from(a.prefs.fullscreen_dnd)));
    out.push_str(&format!("quiet_list	{}
", a.prefs.no_summon.iter().count()));
    // Each add the 免打扰 page sent to the hub since start, session-wide (8.3).
    out.push_str(&format!("quiet_commits	{}
", settings::quiet_commits()));
    // Always present: the guard's borrows never span a call into the app, so `hooks` answers here; were it ever in
    // use, the line says so rather than going missing.
    match crate::guard::hooks() {
        Some((installed, unresolved)) => out.push_str(&format!("guard_hooks	{installed}	{unresolved}
")),
        None => out.push_str("guard_hooks	busy	busy
"),
    }
    out.push_str(&format!("notice_entry	{}
", u8::from(a.notice_entry)));
    out.push_str(&format!("notice_clicks	{}
", NOTICE_CLICKS.with(|c| c.get())));
    // PR 6 (B14): each showing of the launcher or the history (`a.showings`), and each notice placed (`place_entry`).
    out.push_str(&format!("shows	{}
", a.showings));
    out.push_str(&format!("notices	{}
", NOTICES.with(|c| c.get())));
    out.push_str(&format!("guard_runs	{}
", GUARD_RUNS.with(|c| c.get())));
    out.push_str(&command_lines(a));
    out
}

/// Test builds only: PR 8's lines, after the lines above: each command row (`command`, its binding, hotkey, target
/// key, status and the target's state now), whether a confirm-only step shows, the repeated Alt+F4 messages
/// swallowed (K-410) and the command presses C3 dropped.
#[cfg(feature = "desktop-tests")]
fn command_lines(a: &App) -> String {
    let mut out = String::new();
    for c in a.table.commands() {
        let key = c.target.key();
        let state = match a.session.target_state(key) {
            TargetState::Ready => "ready",
            TargetState::Gone => "gone",
            TargetState::Disabled => "disabled",
        };
        let status = match c.row.status {
            RowStatus::Registered(id) => format!("registered {}", id.get()),
            RowStatus::Unavailable(Why::Form(_)) => "form".to_string(),
            RowStatus::Unavailable(Why::Taken) => "taken".to_string(),
            RowStatus::Unavailable(Why::SameAs(_)) => "same".to_string(),
            RowStatus::Unavailable(Why::Lost) => "lost".to_string(),
            RowStatus::Yielded => "yielded".to_string(),
        };
        out.push_str(&format!("command\t{}\t{}\t{}\t{status}\t{state}\n", c.binding.get(), hotkey_text(c.row.stored), key.as_str()));
    }
    out.push_str(&format!("confirm_only\t{}\n", u8::from(a.session.confirm_only())));
    out.push_str(&format!("repeats_swallowed\t{}\n", REPEATS_SWALLOWED.with(|c| c.get())));
    out.push_str(&format!("presses_dropped\t{}\n", PRESSES_DROPPED.with(|c| c.get())));
    out
}

#[cfg(feature = "desktop-tests")]
thread_local! {
    /// Test builds only (S8, T5): clicks on the notice since start, advanced and published after the gate and the
    /// decision to open, on every return path of `notice_clicked`, so a test knows the click was handled in full
    /// before it asserts that nothing opened.
    pub(super) static NOTICE_CLICKS: Cell<u32> = const { Cell::new(0) };
    /// Test builds only (PR 6, B14): notices placed since start, counted in `place_entry`, the writer every notice
    /// path goes through (linked notices and released holds included).
    pub(super) static NOTICES: Cell<u64> = const { Cell::new(0) };
    /// Test builds only (PR 6, finding 15): evaluations that ran since start (`guard_run`), changed or not.
    pub(super) static GUARD_RUNS: Cell<u64> = const { Cell::new(0) };
}

/// Test builds only: what the window shows, one fact per line, for the desktop tests to read.
#[cfg(feature = "desktop-tests")]
pub(super) fn write_test_state() {
    let h = handles();
    // SAFETY: plain queries on our windows.
    let shown = if history_shown() { h.history } else { h.input };
    let (visible, rect) = unsafe {
        let mut rc = RECT::default();
        let _ = GetWindowRect(shown, &mut rc);
        (IsWindowVisible(shown).as_bool(), rc)
    };
    let in_box = gui::box_text();
    let Some((path, text)) = with(|a| {
        let path = a.state_file.clone()?;
        let v = a.session.view();
        let mut out = String::new();
        // Written only by a desktop-tests build: the desktop tests check it before any input.
        out.push_str("build\tdesktop-tests\n");
        out.push_str(&format!("visible\t{}\n", u8::from(visible)));
        out.push_str(&format!("text\t{}\n", a.session.text()));
        // 08-plugins: what the input box shows (the plug-in's input while a panel is open).
        out.push_str(&format!("box\t{in_box}\n"));
        // 08-plugins: the open panel's plug-in, and the plug-in rows for the text with the selected one.
        if let Some(id) = a.plugins.open_id() {
            out.push_str(&format!("plugin_panel\t{id}\n"));
        }
        if let Some(text) = a.plugins.notice() {
            out.push_str(&format!("plugin_notice\t{text}\n"));
        }
        out.push_str(&format!("plugin_rows\t{}\t{}\n", plugin_lines(a), plugin_selected(a).map_or("-".to_string(), |s| s.to_string())));
        // Whether the lines are held back for the plug-ins' answers, or changed for one and no frame has shown that; and the answers.
        out.push_str(&format!("plugin_answers\t{}\t{}\n", u8::from(a.plugins.answers_hold()), u8::from(a.plugins.answers_unshown().is_some())));
        for line in a.plugins.lines(a.session.text(), plugin_lines(a), None, &[]) {
            if let SceneLine::Answer { title, note, text, .. } = line {
                out.push_str(&format!("plugin_answer\t{title}\t{note}\t{text}\n"));
            }
        }
        out.push_str(&strip::state());
        if let Some(s) = shot::launcher::stickers() {
            out.push_str(&format!("stickers\t{}\t{}\n", s.count, s.text));
        }
        out.push_str(&hosted::state());
        out.push_str(&preview::state(a));
        out.push_str(&format!("rect\t{}\t{}\t{}\t{}\n", rect.left, rect.top, rect.right - rect.left, rect.bottom - rect.top));
        if let Some(p) = a.session.placement() {
            out.push_str(&format!("placement\t{}\t{}\t{}\t{}\n", p.monitor, p.x, p.y, p.width));
        }
        // 03: what is attached, its count (characters or files), the chip's label, and the age the tap gave it at
        // its summon (`-` for a paste).
        if let Some(at) = a.session.attachment() {
            let (kind, n) = match at {
                Attachment::Text(_) => ("text", at.as_text().map_or(0, |t| t.chars().count())),
                Attachment::Files(p) => ("files", p.len()),
            };
            let age = a.brought_age.map_or("-".to_string(), |ms| ms.to_string());
            out.push_str(&format!("attached\t{kind}\t{n}\t{}\t{age}\n", chip::label(at)));
        }
        // 03: the window in front, its folder or why there is none, and which of its rows a frame displayed.
        if let Some(w) = a.session.front() {
            let folder = match &w.kind {
                WindowKind::FileManager { folder } => file_target(folder.as_deref().map_err(|e| *e)),
                WindowKind::Other => "-".to_string(),
            };
            out.push_str(&format!("front\t{}\t{folder}\n", w.program));
        }
        let [copy, terminal] = a.session.front_shown();
        out.push_str(&format!("front_shown\t{}\t{}\n", u8::from(copy), u8::from(terminal)));
        {
            use std::sync::atomic::Ordering;
            out.push_str(&format!("direct_opens_failed\t{}\n", a.direct_seen.opens_failed.load(Ordering::SeqCst)));
            let owner = match a.direct_seen.owner.load(Ordering::SeqCst) {
                2 => "1",
                1 => "0",
                _ => "-",
            };
            out.push_str(&format!("direct_owner_ok\t{owner}\n"));
        }
        out.push_str(&format!("selected\t{}\n", v.selected.map_or("-".to_string(), |s| s.to_string())));
        out.push_str(&format!("top\t{}\n", v.top));
        for line in v.lines.iter().flat_map(|l| v.parts(l)) {
            match line {
                Line::Pins { .. } | Line::PinName | Line::Recents { .. } | Line::SumRest(_) => {}
                Line::Header(s) => out.push_str(&format!("header\t{s:?}\n")),
                Line::Status(s) => out.push_str(&format!("status\t{s:?}\t{}\n", status_text(*s))),
                Line::Row(r) => {
                    let row = &v.rows[*r];
                    out.push_str(&format!(
                        "row\t{:?}\t{}\t{}\t{}\t{}\n",
                        row.section,
                        row.entry.name.display,
                        row.alias.as_deref().unwrap_or(""),
                        u8::from(row.entry.broken),
                        row.entry.key.as_str()
                    ));
                }
                Line::Extension(j) => {
                    let row = &v.extensions[*j];
                    let second = if plugins::id_of(&row.extension.key).is_some() { tr!("扩展", "Extension") } else { tr!("截图与贴图", "Screenshots & Pins") };
                    out.push_str(&format!("action\t{:?}\t{}\t{}\t{second}\n", row.section, row.extension.display, row.extension.key.as_str()));
                }
                Line::Note(j) => out.push_str(&format!("note\tNotes\t{}\t{}\n", v.notes[*j].name, v.notes[*j].text)),
                // Which file it is a test sees by its place: names stay out of every file the program writes.
                Line::File(j) => out.push_str(&format!("file\tFiles\t{j}\t{}\n", u8::from(v.files[*j].is_folder))),
                Line::MoreFiles => out.push_str("more\tFiles\n"),
                Line::Shot(j) => {
                    let hit = &v.shots[*j];
                    let from = if matches!(hit.place, ft_shots_core::Place::Clip(_)) { "clip" } else { "file" };
                    out.push_str(&format!("shot\t{:?}\t{j}\t{from}\n", hit.class));
                }
                Line::MoreShots(part) => out.push_str(&format!("more\t{part:?}\n")),
                Line::ReadPictures => out.push_str("reading\n"),
                Line::ReadAnswer(on) => out.push_str(&format!("answer\t{}\n", u8::from(*on))),
                // 03: one line per action, the second line it shows as its target.
                Line::Action(j) => {
                    let row = &v.actions[*j];
                    let id = match &row.action {
                        Action::Content(c) => c.kind().row().id,
                        Action::Named(n) => n.row().id,
                    };
                    let (name, _, _) = displayed_action(&a.session, row);
                    let target = match &row.action {
                        Action::Named(Named::AlwaysOnTop) => action_now(a, row).1.text,
                        action => action_face(action).0,
                    };
                    let target = shown_target(target, a.session.attachment().is_some());
                    out.push_str(&format!("action\t{:?}\t{}\t{id}\t{target}\n", row.section, name.text));
                }
            }
        }
        // The selected pick: which list, and its index there.
        let list = |p: &Pick| match p {
            Pick::Entry(_) => "row",
            Pick::Note(_) => "note",
            Pick::File(_) => "file",
            Pick::MoreFiles | Pick::MoreShots(_) => "more",
            Pick::Shot(_) => "shot",
            Pick::ReadAnswer(_) => "answer",
            Pick::Action(_) | Pick::Extension(_) => "action",
        };
        out.push_str(&match v.selected.and_then(|n| Some((n, list(&v.pick(n)?)))) {
            Some((n, kind)) => {
                let j = v.picks().take(n).filter(|(_, p)| list(p) == kind).count();
                format!("pick\t{kind}\t{j}\n")
            }
            None => "pick\t-\n".to_string(),
        });
        for handed in a.recorder.handed() {
            out.push_str(&match handed {
                ft_actions_win::Handed::Address(x) => format!("opened\t{x}\n"),
                ft_actions_win::Handed::Explorer(x) => format!("explorer\t{x}\n"),
                // What a normal build would have locked, slept, signed out, restarted or shut down, by action id.
                ft_actions_win::Handed::Power(p) => {
                    let id = ft_actions_core::registry::NAMED.iter().find(|r| r.action.power() == Some(p)).map_or("?", |r| r.id);
                    format!("ran\t{id}\n")
                }
                // A terminal start that was recorded, not made: preset or custom, the file, the start folder, then
                // each argument.
                ft_actions_win::Handed::Start { exe, args, dir, custom } => {
                    let from = if custom { "custom" } else { "preset" };
                    format!("started\t{from}\t{exe}\t{dir}\t{}\n", args.join("\t"))
                }
                // A screenshot that would have started the snipping tool.
                ft_actions_win::Handed::Snip => "snipped\n".to_string(),
            });
        }
        // 03's tools: window info's values while it is up, and the pick's phase.
        out.push_str(&info::test_lines());
        out.push_str(&settings::test_lines());
        out.push_str(&update::test_lines());
        out.push_str(&plugins::test_lines());
        out.push_str(&renew::test_line());
        out.push_str(&crashes::test_line());
        out.push_str(&settings::plugins::test_lines());
        out.push_str(&crate::on_top::state_lines());
        if let Some(phase) = picker::test_phase() {
            out.push_str(&format!("picker\t{phase}\n"));
        }
        if let Some(c) = a.session.confirm() {
            let choice = match c.choice {
                Choice::Cancel => "cancel",
                Choice::Proceed => "proceed",
            };
            let shown = if a.session.confirm_unshown().is_some() { "unshown" } else { "shown" };
            let id = match &c.action {
                Asked::Named(n) => n.row().id,
                Asked::EndPlugin(what) if what.again => "restart_plugin",
                Asked::EndPlugin(_) => "end_plugin",
            };
            out.push_str(&format!("confirm\t{id}\t{choice}\t{shown}\n"));
        }
        if let Some(m) = &a.menu_open {
            out.push_str(&format!("menu\t{}\n", m.join("\t")));
        }
        if let Some(d) = &a.dialog_open {
            out.push_str(&format!("dialog\tclear\t{d}\n"));
        }
        if !a.notice.is_empty() {
            out.push_str(&format!("notice\t{}\n", a.notice));
        }
        out.push_str(&hotkey_lines(a));
        // The history mode, and the window the focus goes back to (02's REQ-287), so the tests can tell it from
        // the window the system would choose.
        let mode = match a.surface.shown() {
            None => "hidden",
            Some(Mode::Launcher) => "launcher",
            Some(Mode::History) => "history",
        };
        out.push_str(&format!("mode\t{mode}\n"));
        out.push_str(&format!("origin\t{}\n", a.surface.origin().map_or("-".to_string(), |w| (w.0 as isize).to_string())));
        // 04's tray: shown, adds, resyncs, fails, and what the last press saw.
        if let Some(tray::Counts { shown, adds, resyncs, fails, mark }) = tray::state() {
            let mark = match mark {
                Some(tray::ClickMark { shown_at_press: Some(_) }) => "shown",
                Some(tray::ClickMark { shown_at_press: None }) => "hidden",
                None => "none",
            };
            out.push_str(&format!("tray\t{}\t{adds}\t{resyncs}\t{fails}\t{mark}\n", u8::from(shown)));
        }
        if let Some(labels) = TRAY_MENU.with(|m| m.borrow().clone()) {
            out.push_str(&format!("tray_menu\t{}\n", labels.join("\t")));
        }
        if a.history.session.visible() {
            out.push_str(&a.history.test_lines());
        }
        // What the program runs for each settings group, one line each.
        for (name, v) in [
            ("launcher", ft_prefs_core::groups::Value::Launcher(a.session.settings().clone())),
            ("clipboard", ft_prefs_core::groups::Value::Clipboard(a.clip)),
            ("actions", ft_prefs_core::groups::Value::Actions(a.session.action_settings().clone())),
            ("preferences", ft_prefs_core::groups::Value::Preferences(a.prefs.clone())),
        ] {
            out.push_str(&format!("settings\t{name}\t{}\n", v.compact()));
        }
        out.push_str(&format!("catalog\t{}\t{}\n", a.session.catalog().entries.len(), u8::from(a.session.catalog().all_scanned())));
        Some((path, out))
    })
    .flatten() else {
        return;
    };
    let tmp = path.with_extension("tmp");
    if std::fs::write(&tmp, text).is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
}

#[cfg(not(feature = "desktop-tests"))]
pub(super) fn write_test_state() {}
