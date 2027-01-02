use super::*;

use ft_launcher_core::session::SUM_LINES;
use ft_ui::input_window::SumCard;

/// The plug-in rows over the session's lines for the typed text ([`plugins::Plugins::rows_for`]), a line always left
/// for the session's own (the session keeps its selection inside the rest, [`Session::set_reserved_lines`]); none
/// in a confirm step, while a panel is open, or where a typed text is a sum (03's REQ-338). What a sum that was attached comes to
/// stands over them (REQ-349).
pub(super) fn plugin_rows(a: &App) -> plugins::Rows {
    rows_over(&a.session, &a.plugins, preview::line_room(a))
}

/// `room`: how many lines the window has room for.
pub(super) fn rows_over(session: &Session, plugins: &plugins::Plugins, room: usize) -> plugins::Rows {
    matching_rows(session, plugins, room).0
}

/// Keep the matches for drawing this scene only.
fn matching_rows(session: &Session, plugins: &plugins::Plugins, room: usize) -> (plugins::Rows, Vec<plugins::Match>) {
    let under = session.view().sum_lines();
    if session.confirm().is_some() || plugins.is_open() || under > 0 && session.attachment().is_none() {
        return Default::default();
    }
    let found = plugins.matches(session.text());
    // All of the sum's lines are left for it.
    let rows = plugins.rows_for(session.text(), found.len(), room.saturating_sub(under.saturating_sub(1)));
    (plugins::Rows { under, ..rows }, found)
}

/// How many of them the window shows.
pub(super) fn plugin_lines(a: &App) -> usize {
    plugin_rows(a).shown
}

/// The lines that are not the session's: the plug-in rows over them, and the room of a question under them; and those there are
/// only beside a file.
pub(super) fn reserve_lines(a: &mut App) {
    preview::look(a);
    let lines = plugin_lines(a) + files::question_lines(a);
    a.session.set_reserved_lines(lines);
}

/// The selected plug-in row, if it is one the arrow keys reach.
pub(super) fn plugin_selected(a: &App) -> Option<usize> {
    selected_in(a, || plugin_rows(a))
}

fn selected_in(a: &App, rows: impl FnOnce() -> plugins::Rows) -> Option<usize> {
    a.plugins.selected(a.session.view().first_is_settled).filter(|s| *s < rows().reach)
}

/// Result lines shown now: the plug-in rows, then the session's from its first visible one, as many as the
/// session's own lines (the placement's, less the rows); none while a plug-in's panel takes the area, or the first are held back.
pub(super) fn shown_lines(a: &App) -> usize {
    shown_lines_with(a, || plugin_lines(a))
}

fn shown_lines_with(a: &App, plugin_lines: impl FnOnce() -> usize) -> usize {
    if a.session.confirm().is_some() {
        return CONFIRM_LINES;
    }
    if a.plugins.is_open() {
        return 0;
    }
    // The answers to what came along are a moment away, and their rows stand over these ([`plugins::answers`]).
    if a.plugins.answers_hold() {
        return 0;
    }
    let v = a.session.view();
    let rows = plugin_lines();
    let own = a.session.session_lines().min(preview::line_room(a).saturating_sub(rows));
    rows + v.lines.len().saturating_sub(v.top).min(own)
}

/// A plug-in's panel is what the window draws: one is open and no confirm step shows over it.
pub(super) fn panel_shows(a: &App) -> bool {
    a.plugins.is_open() && a.session.confirm().is_none()
}

/// What the box is given as a confirm step comes over an open panel or goes from it: empty while the step shows, as D8
/// has it, then the plug-in's input back, which `kept` holds meanwhile. `None` when the box keeps what it has. A panel
/// that closed under the step has no input to come back.
pub(super) fn cover_panel(kept: &mut Option<String>, open: bool, step: bool, boxed: impl FnOnce() -> String) -> Option<String> {
    if !open {
        *kept = None;
        return None;
    }
    match (step, kept.is_some()) {
        (true, false) => {
            *kept = Some(boxed());
            Some(String::new())
        }
        (false, true) => kept.take(),
        _ => None,
    }
}

/// 08-plugins: a confirm step that opened while a panel is open (a command hotkey's, which shows over whatever the
/// window holds) takes the window and its keys; the panel and its plug-in go on under it, and are what the window
/// shows again when the step goes.
pub(super) fn cover_with_step() {
    let text = with(|a| {
        let (open, step) = (a.plugins.is_open(), a.session.confirm().is_some());
        cover_panel(&mut a.covered_input, open, step, gui::box_text)
    });
    if let Some(text) = text.flatten() {
        gui::set_text(&text);
    }
}

/// The text the input box takes for a session's effect, if any: a `SetText`'s and a showing's, unless a plug-in's panel
/// is open: the box then holds the plug-in's input, which the session knows nothing of (its text is the query the panel
/// opened with).
pub(super) fn box_text_for(effect: &Effect, panel_open: bool) -> Option<&str> {
    match effect {
        Effect::SetText(text) | Effect::Show { text, .. } if !panel_open => Some(text),
        _ => None,
    }
}

/// Of the lines shown, the session's own: those after the plug-in rows.
pub(super) fn session_lines_shown(a: &App) -> usize {
    shown_lines(a).saturating_sub(plugin_lines(a))
}

/// The confirm step's lines (03's REQ-311): what will happen, then Cancel, then the action.
pub(super) use ft_launcher_core::session::confirm::{CANCEL_LINE, LINES as CONFIRM_LINES, PROCEED_LINE};

fn confirm_scene(c: Confirm) -> Vec<SceneLine> {
    let line = |text: &str, glyph: char, selected: bool| SceneLine::Action { selected, name: Marked::plain(text), second: None, glyph, pinned: false };
    let prompt = match &c.action {
        Asked::Named(n) => confirm_prompt(*n).to_string(),
        Asked::EndPlugin(what) => ending::prompt(what),
    };
    let (proceed, glyph) = asked_face(&c.action);
    vec![
        SceneLine::Status(prompt),
        line(tr!("取消", "Cancel"), '\u{E711}', c.choice == Choice::Cancel),
        line(&proceed, glyph, c.choice == Choice::Proceed),
    ]
}

/// An action line as the session shows it: a renamed built-in shows its new name, marked where the match falls in it.
pub(super) fn displayed_action(session: &Session, row: &ActionRow) -> (Marked, Marked, char) {
    let name = match row.action {
        Action::Named(n) => session.named_display(n).to_owned(),
        _ => row.action.display().into_owned(),
    };
    labelled_action_text(row, name)
}

/// The same in the window: 窗口置顶 says what it would do and to which window (03's REQ-362).
pub(super) fn action_now(a: &App, row: &ActionRow) -> (Marked, Marked, char) {
    let (name, second, glyph) = displayed_action(&a.session, row);
    let says = matches!(row.action, Action::Named(Named::AlwaysOnTop)).then(|| on_top::row_says(a.surface.origin())).flatten();
    (name, says.map_or(second, |says| on_top::second_line(row, says)), glyph)
}

fn file_glyph(is_folder: bool) -> char {
    if is_folder { '\u{E8B7}' } else { '\u{E8A5}' }
}

/// How many pinned icons the longest line of them holds, which is the first.
pub(super) fn pins_on_first_line(v: &ft_launcher_core::session::View) -> usize {
    if let Some(Line::Pins { len, .. }) = v.lines.first() { *len } else { 1 }
}

/// The open plug-in's end of the bar at the bottom. Where its own window has Esc for itself nothing says that Esc closes it.
fn plugin_footer(a: &App) -> Footer {
    let plugin = a.plugins.open_plugin().map(|p| (p.name.clone(), a.plugins.icon(&p.id)));
    Footer { plugin, back: esc_closes(a.plugins.panel_scene().as_ref()), ..Footer::default() }
}

/// Esc closes the open plug-in, and is neither its own window's nor for one of its actions.
pub(super) fn esc_closes(panel: Option<&ft_ui::plugin_panel::PanelScene>) -> bool {
    !panel.is_some_and(|s| matches!(s.tree.root.kind, ft_plugin_core::ui::Kind::Window { back, keys, .. } if back || keys) || s.tree.esc_action().is_some())
}

/// What Enter does with the selected line, and whether it has a menu.
fn launcher_footer(a: &App, selected: Option<usize>) -> Footer {
    if a.plugins.answers_hold() {
        return Footer::default();
    }
    if let Some(row) = selected {
        let text = a.session.text();
        let enter = a.plugins.answers_verb(row, text).unwrap_or_else(|| tr!("打开", "Open").into());
        return Footer { enter: Some(enter), more: a.plugins.key_of_row(row, text).is_some(), ..Footer::default() };
    }
    let v = a.session.view();
    let (enter, more) = match v.selected.and_then(|n| v.pick(n)) {
        None => return Footer::default(),
        Some(Pick::File(f)) if preview::shows(a) => return Footer { enter: Some(tr!("打开", "Open").into()), more: true, place: Some(f.folder.clone()), ..Footer::default() },
        Some(Pick::Entry(_) | Pick::Extension(_) | Pick::Note(_) | Pick::File(_) | Pick::Shot(_)) => (tr!("打开", "Open"), true),
        Some(Pick::MoreFiles | Pick::MoreShots(_)) => (tr!("显示", "Show"), false),
        Some(Pick::ReadAnswer(on)) => (shot_results::answer_label(on), false),
        Some(Pick::Action(row)) => match &row.action {
            Action::Named(_) => (tr!("执行", "Run"), true),
            // It has no menu (03).
            Action::Content(c) => (content_verb(c.kind()), false),
        },
    };
    Footer { enter: Some(enter.into()), more, ..Footer::default() }
}

/// What the input window draws now, for a client area `height_px` high at `dpi`: the chip, the lines, and what the
/// frame is to report once it is on the screen (a confirm step not yet shown, front rows not yet marked on the lines
/// wholly inside the window).
pub(super) fn input_scene(a: &App, height_px: i32, dpi: u32) -> Scene {
    // A plug-in's panel takes the whole result area; the chip names the plug-in. Until its first tree arrives the
    // area is empty. A confirm step comes first: the panel is under it and comes back after it (`cover_with_step`).
    if panel_shows(a) {
        let chip = a.plugins.open_plugin().map(|p| p.name.clone());
        if let Some(held) = glide::holds(a).then(|| glide::held_scene(chip.clone(), plugin_footer(a))).flatten() {
            return held;
        }
        let shown = Shown::default();
        let room = a.session.placement().and_then(|p| large_room(a, &shown_at(a, *p, strip_height(a))));
        let footer = plugin_footer(a);
        return match a.plugins.panel_scene() {
            Some(panel) => Scene { chip, chip_close: true, shown, footer, takes_lines: a.plugins.takes_lines(), panel: Some(ft_ui::plugin_panel::PanelScene { room, wide: panel_wide(a), ..panel }), ..Scene::default() },
            None => Scene { lines: vec![SceneLine::Status(tr!("扩展正在打开……", "Opening extension…").into())], chip, chip_close: true, shown, footer, takes_lines: a.plugins.takes_lines(), ..Scene::default() },
        };
    }
    let chip = chip_label(a);
    let (rows, found) = matching_rows(&a.session, &a.plugins, preview::line_room(a));
    let plugin_rows = rows.shown;
    let total = shown_lines_with(a, || plugin_rows);
    // Once: what it leaves room for is what is drawn.
    let question = files::question(a);
    let over = if question.is_some() { ft_ui::input_window::QUESTION_LINES } else { 0 };
    let shown = Shown {
        step: a.session.confirm_unshown(),
        front: a.session.front_unshown(lines_inside(height_px - px(dpi, over as u32 * LINE_HEIGHT_DIP), dpi, total).saturating_sub(plugin_rows)),
        files: a.session.files_unshown().filter(|_| !a.plugins.answers_hold()),
        answers: a.plugins.answers_unshown(),
        showing: None,
    };
    if let Some(c) = a.session.confirm() {
        // Over a panel the chip would name what the session has attached under it, which is not the panel's.
        let covered = a.plugins.is_open();
        return Scene { lines: confirm_scene(c), chip: chip.filter(|_| !covered), shown, covered, confirm: true, ..Scene::default() };
    }
    let one_line = a.session.attachment().is_some();
    let v = a.session.view();
    let icon_px = px(dpi, ICON_DIP) as u32;
    let n = total.saturating_sub(plugin_rows);
    let mut lines = Vec::with_capacity(n + plugin_rows);
    // The plug-in rows first (08-plugins); while one of them is selected, no line of the session's is.
    let selected = selected_in(a, || rows);
    lines.extend(a.plugins.lines_for(a.session.text(), found, plugin_rows, selected, &a.session.user().pinned));
    let plugin_selected = selected.is_some();
    let pinned = |section: Section, key: &EntryKey| section == Section::Results && a.session.user().pinned.contains(key);
    let icon = |of| a.icons.get(&(of, icon_px)).cloned().flatten();
    let entry_icon = |e: &ft_launcher_core::catalog::Entry| icon(IconOf::Entry(e.key.clone()));
    // The pick each visible row or action line is: picks above the first visible line come first.
    let mut pick = v.picks().take_while(|(l, _)| *l < v.top).count();
    for (at, line) in v.lines.iter().enumerate().skip(v.top).take(n) {
        let one_pick = matches!(
            line,
            Line::Row(_) | Line::Action(_) | Line::Extension(_) | Line::Note(_) | Line::File(_) | Line::MoreFiles | Line::Shot(_) | Line::MoreShots(_) | Line::ReadAnswer(_)
        );
        let selected = one_pick && v.selected == Some(pick) && !plugin_selected;
        if one_pick {
            pick += 1;
        }
        if let Some(card) = card_line(v, at, n, !plugin_selected) {
            lines.push(card);
            continue;
        }
        lines.push(match line {
            Line::Pins { .. } | Line::Recents { .. } => {
                let len = v.parts(line).len();
                let icons: Vec<Pin> = v
                    .picks()
                    .enumerate()
                    .skip(pick)
                    .take(len)
                    .filter_map(|(k, (_, pick))| {
                        let key = pick.pin_key()?;
                        let mut detail = v.pinned_detail(k).map(str::to_string);
                        let (name, face, gone) = match pick {
                            Pick::Entry(row) => {
                                let e = &row.entry;
                                (e.shown_name(), Face::Icon(entry_icon(e)), e.broken)
                            }
                            Pick::Extension(row) => {
                                let e = &row.extension;
                                let face = a.plugins.pin_face(&e.key).unwrap_or(Face::Glyph(e.glyph));
                                (e.display.to_string(), face, false)
                            }
                            Pick::Action(row) => {
                                let (name, second, glyph) = action_now(a, row);
                                if matches!(row.action, Action::Named(Named::AlwaysOnTop)) {
                                    detail = Some(second.text);
                                }
                                (name.text, Face::Glyph(glyph), false)
                            }
                            // It has no key to be pinned by.
                            Pick::Note(_) | Pick::File(_) | Pick::MoreFiles | Pick::Shot(_) | Pick::MoreShots(_) | Pick::ReadAnswer(_) => return None,
                        };
                        Some(Pin { key: key.as_str().into(), selected: v.selected == Some(k) && !plugin_selected, name, detail, face, gone })
                    })
                    .collect();
                pick += len;
                match line {
                    Line::Pins { from, .. } => {
                        let last = !matches!(v.lines.get(at + 1), Some(Line::Pins { .. }));
                        SceneLine::Pins { from: *from, across: pins_on_first_line(v), icons, first: *from == 0, last }
                    }
                    _ => {
                        // The first line of them is whole, or the only one.
                        let columns = v.lines.iter().find_map(|l| if let Line::Recents { len, .. } = l { Some(*len) } else { None });
                        SceneLine::Cells { columns: columns.unwrap_or(1).max(len), cells: icons }
                    }
                }
            }
            Line::PinName => SceneLine::PinName,
            Line::Header(Section::Recent) => SceneLine::Header(tr!("最近", "Recent").into()),
            Line::Header(Section::Files) => {
                let n = v.files_total;
                SceneLine::Header(trf!("文件（共找到 {n} 个）", "Files ({n} found)"))
            }
            Line::Header(section @ (Section::Shots | Section::Films | Section::OtherPictures)) => SceneLine::Header(shot_results::heading(*section, v)),
            Line::Header(
                Section::Sum | Section::Pinned | Section::Results | Section::Recognized | Section::Notes | Section::WebSearch | Section::SaveNote | Section::Front,
            ) => SceneLine::Header(String::new()),
            Line::Status(s) => SceneLine::Status(status_text(*s)),
            // 08-plugins: a recent one, with its own icon as among the pins.
            Line::Extension(j) if plugins::id_of(&v.extensions[*j].extension.key).is_some() => {
                let row = &v.extensions[*j];
                let (name, second) = (Marked::plain(&*row.extension.display), Some(Marked::plain(tr!("扩展", "Extension"))));
                let pinned = pinned(row.section, &row.extension.key);
                match a.plugins.pin_face(&row.extension.key) {
                    Some(Face::Tile(icon)) => SceneLine::Row { selected, name, second, flag: None, icon: Some(icon), pinned },
                    _ => SceneLine::Action { selected, name, second, glyph: row.extension.glyph, pinned },
                }
            }
            Line::Extension(j) => {
                let row = &v.extensions[*j];
                let mut name = Marked::plain(&*row.extension.display);
                let second = if let Some(alias) = &row.matched {
                    Marked { text: alias.to_string(), marks: row.highlights.clone() }
                } else {
                    name.marks.clone_from(&row.highlights);
                    Marked::plain(tr!("截图与贴图", "Screenshots & Pins"))
                };
                SceneLine::Action { selected, name, second: Some(second), glyph: row.extension.glyph, pinned: pinned(row.section, &row.extension.key) }
            }
            Line::Action(j) => {
                let row = &v.actions[*j];
                let (name, mut second, glyph) = action_now(a, row);
                let one_line = one_line || matches!(row.action, Action::Content(ContentAction::SaveAsNote(_)));
                // A target from what was attached, or a folder, may hold line breaks and run long: one line, cut short.
                if row.matched.is_none() {
                    let file = matches!(row.action, Action::Content(ContentAction::CopyPath(_) | ContentAction::OpenInTerminal(_)));
                    second.text = shown_target(second.text, one_line || file);
                }
                let pinned = matches!(row.action, Action::Named(n) if pinned(row.section, &EntryKey::for_named(n)));
                SceneLine::Action { selected, name, second: Some(second), glyph, pinned }
            }
            Line::Note(j) => {
                let row = &v.notes[*j];
                let second = match row.text.is_empty() {
                    true => Marked::plain(tr!("笔记", "Notes")),
                    false => Marked { text: row.text.clone(), marks: row.text_marks.clone() },
                };
                let name = Marked { text: row.name.clone(), marks: row.name_marks.clone() };
                SceneLine::Action { selected, name, second: Some(second), glyph: named_glyph(Named::Notes), pinned: false }
            }
            Line::File(j) => {
                let row = &v.files[*j];
                let name = Marked { text: row.name.clone(), marks: row.name_marks.clone() };
                let second = Some(Marked::plain(row.folder.clone()));
                let icon = icon(IconOf::found(&row.name, row.is_folder));
                match row.changed.and_then(files::changed_text) {
                    Some(at) => SceneLine::Dated { selected, name, second, icon, glyph: file_glyph(row.is_folder), at },
                    None if icon.is_some() => SceneLine::Row { selected, name, second, flag: None, icon, pinned: false },
                    None => SceneLine::Action { selected, name, second, glyph: file_glyph(row.is_folder), pinned: false },
                }
            }
            Line::MoreFiles => {
                let name = Marked::plain(tr!("显示更多文件", "Show More Files"));
                SceneLine::Action { selected, name, second: None, glyph: '\u{E712}', pinned: false }
            }
            Line::Shot(j) => shot_results::row(&v.shots[*j], selected, dpi),
            Line::MoreShots(_) => {
                let name = Marked::plain(tr!("显示更多", "Show More"));
                SceneLine::Action { selected, name, second: None, glyph: '\u{E712}', pinned: false }
            }
            // [`card_line`] has it.
            Line::SumRest(_) => SceneLine::SumRest,
            Line::ReadPictures => SceneLine::Explains(shot_results::explains_reading().into()),
            Line::ReadAnswer(on) => {
                let glyph = if *on { '\u{E73E}' } else { '\u{E711}' };
                SceneLine::Action { selected, name: Marked::plain(shot_results::answer_label(*on)), second: None, glyph, pinned: false }
            }
            Line::Row(r) => {
                let row = &v.rows[*r];
                let e = &row.entry;
                let detail = e.detail.clone();
                let (name, second) = match row.alias.as_ref().or(row.matched.as_ref()) {
                    Some(term) => {
                        let prefix = if row.alias.is_some() { tr!("别名：", "Alias: ") } else { "" };
                        let mut text = format!("{prefix}{term}");
                        let shift = prefix.chars().count() as u32;
                        if let Some(d) = &detail {
                            text.push_str("  ·  ");
                            text.push_str(d);
                        }
                        let marks = row.highlights.iter().map(|m| m + shift).collect();
                        (Marked { text: e.name.display.to_string(), marks: Vec::new() }, Some(Marked { text, marks }))
                    }
                    None => (
                        Marked { text: e.name.display.to_string(), marks: row.highlights.clone() },
                        detail.map(|d| Marked { text: d, marks: Vec::new() }),
                    ),
                };
                SceneLine::Row {
                    selected,
                    name,
                    second,
                    flag: e.broken.then(|| ft_launcher_core::catalog::BROKEN.to_string()),
                    icon: entry_icon(e),
                    pinned: pinned(row.section, &e.key),
                }
            }
        });
    }
    // The rows were put first.
    let over = rows.over(v.top).min(lines.len() - plugin_rows);
    lines[..plugin_rows + over].rotate_right(over);
    // Plug-in rows that scroll are one list with the session's lines.
    let extent = if rows.scroll() {
        Extent { top: rows.top + v.top, shown: rows.shown + n, total: rows.reach + v.lines.len() }
    } else {
        Extent { top: v.top, shown: n, total: v.lines.len() }
    };
    let hint = a.ask_offered().map(|p| ("Ctrl+Enter", p.name.clone()));
    // Typing or something attached needs the room.
    let room = a.session.text().is_empty() && chip.is_none();
    let gauges = if room { a.plugins.gauges() } else { Vec::new() };
    let stickers = if room { shot::launcher::stickers() } else { None };
    Scene { lines, extent, chip, shown, hint, gauges, stickers, pins_stamp: a.session.pins_stamp(), pin_look: a.session.pin_look(), question, preview: preview::scene(a), info: preview::info(a), footer: launcher_footer(a, selected), ..Scene::default() }
}

/// Line `at` of the `n` in sight as a part of the card of what a sum comes to (03's REQ-345), if it is one: the first of its
/// lines in sight has the card. Without room for the last of them the sum's own line is a line as the others. `own`: the
/// selection is one of these lines.
fn card_line(v: &ft_launcher_core::session::View, at: usize, n: usize, own: bool) -> Option<SceneLine> {
    let above = match v.lines[at] {
        Line::SumRest(k) => k,
        Line::Action(_) if v.lines.get(at + 1) == Some(&Line::SumRest(1)) => 0,
        _ => return None,
    };
    let head = at - above;
    if head + SUM_LINES > v.top + n {
        return (above > 0).then_some(SceneLine::SumRest);
    }
    if at > head.max(v.top) {
        return Some(SceneLine::SumRest);
    }
    let Line::Action(j) = v.lines[head] else { return None };
    let Action::Content(ContentAction::Calculate(s)) = &v.actions[j].action else { return None };
    let card = SumCard { selected: own && v.selected == v.pick_at_line(head), sum: s.text().into(), result: s.shown(), rounded: s.rounded() };
    Some(SceneLine::Sum { card, above })
}

/// Of the first `shown` result lines, how many lie wholly inside a client area `height_px` high at `dpi`, over the bar at its
/// bottom: line k ends where 01's placement puts the next line's top, in pixels by the placement's own rounding (`Dpi::px`, which
/// `window_height` and `slot_rect` use), so a window sized for its lines holds every one of them at any scale.
fn lines_inside(height_px: i32, dpi: u32, shown: usize) -> usize {
    (0..shown).take_while(|k| px(dpi.max(1), INPUT_HEIGHT_DIP + (*k as u32 + 1) * LINE_HEIGHT_DIP + FOOTER_HEIGHT_DIP) <= height_px).count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::tests::shown_session;

    #[test]
    fn the_next_scene_omits_a_withdrawn_match_for_the_same_text() {
        let (mut s, _) = shown_session();
        let mut p = plugins::Plugins::new(Box::new(plugins::mock::MockRuntime::new()), Arc::new(|| {}));
        s.handle(3, Event::TextChanged("mock".into()));
        p.text_changed(s.text());
        let (rows, found) = matching_rows(&s, &p, 8);
        assert_eq!((rows.shown, rows.reach), (1, 1));
        let lines = p.lines_for(s.text(), found, rows.shown, p.selected(false), &[]);
        assert!(matches!(lines.as_slice(), [SceneLine::Row { selected: true, .. }]));

        p.withdraw(plugins::mock::ID);
        assert_eq!(matching_rows(&s, &p, 8), (plugins::Rows::default(), Vec::new()));
    }

    /// The step's lines come from the one rule that decides whether it fits.
    #[test]
    fn the_step_draws_the_lines_the_room_rule_counts() {
        assert_eq!((CONFIRM_LINES, CANCEL_LINE, PROCEED_LINE), (3, 1, 2));
    }

    /// The confirm step says what will happen for each of the four that ask, and draws Cancel, then the action.
    #[test]
    fn the_confirm_step_names_what_will_happen() {
        use ft_actions_core::registry::NAMED;
        for r in NAMED.iter().filter(|r| r.confirm) {
            let prompt = confirm_prompt(r.action);
            assert!(prompt.starts_with(r.display.s()), "{prompt}");
            for (choice, selected) in [(Choice::Cancel, [true, false]), (Choice::Proceed, [false, true])] {
                let lines = confirm_scene(Confirm { action: Asked::Named(r.action), choice });
                assert_eq!(lines.len(), CONFIRM_LINES);
                assert_eq!(lines[0], SceneLine::Status(prompt.to_string()));
                let SceneLine::Action { selected: cancel, name, .. } = &lines[CANCEL_LINE] else { panic!("{lines:?}") };
                assert_eq!((name.text.as_str(), *cancel), ("取消", selected[0]));
                let SceneLine::Action { selected: proceed, name, .. } = &lines[PROCEED_LINE] else { panic!("{lines:?}") };
                assert_eq!((name.text.as_str(), *proceed), (r.display.s(), selected[1]));
            }
        }
    }

    /// A renamed built-in found by its original name: the marks sit on that name inside the shown label.
    #[test]
    fn a_renamed_action_marks_the_matched_name_in_its_shown_label() {
        let (mut s, _) = shown_session();
        s.replace_extensions([], Some(ft_common::lang::Text::new("系统截图工具", "Windows screenshot tool")));
        let original = Named::Screenshot.row().display.s();
        let count = original.chars().count() as u32;
        let row = ActionRow { action: Action::Named(Named::Screenshot), section: Section::Results, matched: Some(original.into()), highlights: (0..count).collect() };
        let (name, _, _) = displayed_action(&s, &row);
        assert_eq!(name.text, "系统截图工具");
        let marked: String = name.marks.iter().map(|&i| name.text.chars().nth(i as usize).unwrap()).collect();
        assert!(name.marks.is_empty() || marked == original, "marks {:?} spell {marked:?} in {:?}", name.marks, name.text);
    }

    /// 03's REQ-345: the lines of the card, whichever of them are in sight, and what has no card.
    #[test]
    fn a_sum_is_a_card_over_three_lines() {
        let (mut s, _) = shown_session();
        let typed = |s: &mut Session, text: &str| {
            s.handle(3, Event::TextChanged(text.into()));
        };
        let card = |selected, sum: &str, result: &str, rounded| SumCard { selected, sum: sum.into(), result: result.into(), rounded };
        for (text, shown) in [("1200*1.5", card(true, "1200*1.5", "1,800", false)), ("20/3=", card(true, "20/3", "6.66666666666667", true))] {
            typed(&mut s, text);
            let v = s.view();
            let n = v.lines.len();
            assert_eq!(card_line(v, 0, n, true), Some(SceneLine::Sum { card: shown.clone(), above: 0 }), "{text}");
            assert_eq!([1, 2].map(|at| card_line(v, at, n, true)), [Some(SceneLine::SumRest), Some(SceneLine::SumRest)], "{text}");
            assert_eq!(card_line(v, 0, n, false), Some(SceneLine::Sum { card: SumCard { selected: false, ..shown }, above: 0 }), "a plug-in's line is selected");
            assert!((3..n).all(|at| card_line(v, at, n, true).is_none()), "{text}");
            assert!((1..3).all(|room| card_line(v, 0, room, true).is_none()), "there is no room for all of it");
        }
        // The first of them are out of sight.
        let mut v = s.view().clone();
        for above in 1..3 {
            v.top = above;
            let all: Vec<_> = (above..3).map(|at| card_line(&v, at, v.lines.len() - above, true)).collect();
            assert_eq!(all[0], Some(SceneLine::Sum { card: card(true, "20/3", "6.66666666666667", true), above }));
            assert!(all[1..].iter().all(|l| *l == Some(SceneLine::SumRest)), "{all:?}");
        }
        for text in ["128", "计算"] {
            typed(&mut s, text);
            let v = s.view();
            assert!((0..v.lines.len()).all(|at| card_line(v, at, v.lines.len(), true).is_none()), "{text}");
        }
    }

    /// 03's REQ-338, REQ-345: where it has one line, the result is over the sum, and beside it where that was attached.
    #[test]
    fn a_sum_is_the_first_line() {
        let first = |s: &Session| {
            let v = s.view();
            let Some(Line::Action(first)) = v.lines.first() else { panic!("{:?}", v.lines) };
            let (name, second, glyph) = displayed_action(s, &v.actions[*first]);
            assert_eq!((v.selected, glyph), (Some(0), content_glyph(ft_actions_core::registry::ContentKind::Calculate)));
            (name.text, shown_target(second.text, s.attachment().is_some()))
        };
        let (mut s, _) = shown_session();
        s.handle(3, Event::TextChanged("1200*1.5".into()));
        assert_eq!(first(&s), ("1,800".into(), "1200*1.5 =".into()));
        s.handle(4, Event::TextChanged(String::new()));
        s.handle(5, Event::Hotkey { focused: true, at: PlaceInput { pointer_monitor: 0, foreground_monitor: 0 } });
        s.handle(6, Event::LastCopy(ft_launcher_core::session::Copied { age_ms: 100, content: ft_launcher_core::session::Attachment::text(" 20/3\r\n".into()) }));
        s.handle(7, Event::Hotkey { focused: false, at: PlaceInput { pointer_monitor: 0, foreground_monitor: 0 } });
        assert_eq!(first(&s), ("6.66666666666667".into(), "20/3 ≈".into()));
    }

    /// Only lines wholly inside the client area count as shown: a short area lowers the count.
    #[test]
    fn lines_inside_the_client_height() {
        let full = (INPUT_HEIGHT_DIP + 3 * LINE_HEIGHT_DIP + FOOTER_HEIGHT_DIP) as i32;
        assert_eq!(lines_inside(full, 96, 3), 3);
        assert_eq!(lines_inside(full, 96, 2), 2, "never more than the scene's lines");
        assert_eq!(lines_inside(full - 1, 96, 3), 2, "the last line cut by one pixel");
        assert_eq!(lines_inside(full * 2, 192, 3), 3, "the same height at 200 %");
        assert_eq!(lines_inside(full * 2 - 1, 192, 3), 2);
        assert_eq!(lines_inside(INPUT_HEIGHT_DIP as i32, 96, 3), 0);
        assert_eq!(lines_inside(0, 96, 3), 0);
        // A scale where a line's end is no whole pixel: the window 01's placement makes for its lines holds them all.
        for dpi in [100, 106, 110, 115, 120, 131, 144, 168, 192, 211, 240] {
            for lines in 1..=8usize {
                let height = px(dpi, INPUT_HEIGHT_DIP + lines as u32 * LINE_HEIGHT_DIP + FOOTER_HEIGHT_DIP);
                assert_eq!(lines_inside(height, dpi, lines), lines, "{lines} lines at {dpi} DPI");
                assert_eq!(lines_inside(height - 1, dpi, lines), lines - 1, "{lines} lines at {dpi} DPI, one pixel short");
            }
        }
    }
}
