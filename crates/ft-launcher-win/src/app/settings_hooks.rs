use super::*;

/// The hub of the settings window (04-preferences' 5.1): its waiting changes in order, each over the values in
/// effect when its turn comes. The link's value is taken before each; a value passes the store's own check before
/// anything changes; the session's `SaveSettings` is its one save.
fn settings_run() {
    settings::run_queue(drain_mailboxes, || with(|a| a.session.settings().clone()), apply_settings);
}

pub(super) const SETTINGS_HOOKS: settings::Hooks = settings::Hooks { run: settings_run, current: settings_current, back: settings_back, row: settings_row };

/// The values the settings window shows.
fn settings_current() -> Option<settings::Current> {
    with(|a| settings::Current { launcher: a.session.settings().clone() })
}

/// How the management centre looks and where it goes: around the middle of the launcher's place, as a large panel. A strip that
/// moved the launcher down does not move it.
pub(super) fn settings_look() -> Option<settings::Look> {
    let (palette, over) = with(|a| (a.palette, a.session.placement().map(|p| POINT { x: p.x + p.width / 2, y: p.y + p.max_height / 2 })))?;
    settings::Look::at(handles().input, palette, over)
}

/// The way back from the management centre: the input window comes up, as from the tray.
fn settings_back() {
    log("settings: back to the input window");
    summon_from_tray(Mode::Launcher);
}

/// Where a summon from the tray would put the input window now ([`settings_back`]), as high as it was when it went: it
/// keeps what it showed.
fn settings_row() -> Option<RECT> {
    with(|a| {
        let p = launcher_at(a, *a.session.placement()?, a.plugins.strip().map(|s| s.strip.height()));
        let row = (ft_ui::input_window::INPUT_HEIGHT * p.dpi.0 as f32 / 96.0).round() as i32;
        let mut last = RECT::default();
        // SAFETY: a plain query of our own window into a local.
        let height = unsafe { GetWindowRect(handles().input, &mut last) }.map_or(row, |()| (last.bottom - last.top).clamp(row, p.max_height.max(row)));
        Some(RECT { left: p.x, top: p.y, right: p.x + p.width, bottom: p.y + height })
    })
    .flatten()
}
