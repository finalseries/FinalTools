use super::*;

/// What the 外观 page shows: the two settings, the shade the theme mode gives on the system as it is, and high
/// contrast. The page's own reads (at opening, at a page switch) read the system once here.
pub(super) fn appearance_current() -> Option<settings::AppearanceNow> {
    with(|a| appearance_now(&a.prefs, theme::system(), &a.worn, own::now(a.store.dir())))
}

/// The same from preferences and a system already read: [`refresh_palette`] reads the system once and hands it to
/// both the palette and the page (R1, one reader, one read).
pub(super) fn appearance_now(p: &Prefs, system: ft_prefs_core::palette::System, worn: &skins::Worn, own: settings::appearance::OwnNow) -> settings::AppearanceNow {
    let high_contrast = system.high_contrast.is_some();
    // High contrast goes before a theme (REQ-446).
    let skin = worn.skin().filter(|_| !high_contrast);
    settings::AppearanceNow {
        theme: p.theme,
        accent: ft_prefs_core::skin::accent(p, system.dark, skin),
        chosen: p.own_accent.then_some(p.accent),
        pins: p.pin_look,
        width: p.launcher_width,
        frames: p.frame_rate,
        look: settings::appearance::Look::of(&p.skin),
        own,
        character: p.show_character,
        has_character: worn.has_character(),
        ground: ft_prefs_core::skin::Ground::of(p.theme, system.dark, skin),
        high_contrast,
    }
}

/// Whether the program's look is dark, for the plug-ins.
pub(super) fn dark(p: &Prefs, system: ft_prefs_core::palette::System, skin: Option<&ft_prefs_core::skin::Skin>) -> bool {
    let skin = skin.filter(|_| system.high_contrast.is_none());
    ft_prefs_core::skin::Ground::of(p.theme, system.dark, skin).shade == ft_prefs_core::palette::Shade::Dark
}

/// The hub of the 外观 page: one edit, applied against the values the page showed under the store's generation
/// (as [`general_apply`]), then the palette everywhere before it returns (K-402). R13: stale compares the stored
/// theme and accent only ([`settings::AppearanceNow::stored`]); after each stale drain it compares again against
/// `base` ([`settings::appearance::after_drain`]) and retries only over unrelated changes. `base` is the stored pair
/// the edit was made on: the rows shown, the dialog's opening, or the first change of typed text (S5).
pub(super) fn appearance_apply(edit: settings::AppearanceEdit, base: settings::appearance::Stored) -> settings::AppearanceDone {
    use settings::appearance::{after_drain, AfterDrain};
    use settings::{AppearanceDone, AppearanceEdit};
    // With the app state in use, the values the edit was made on, on the system as it is.
    let fallback = || {
        appearance_current().unwrap_or_else(|| {
            let system = theme::system();
            let defaults = Prefs::default();
            let made_on = Prefs { theme: base.theme, accent: base.accent.unwrap_or(defaults.accent), own_accent: base.accent.is_some(), pin_look: base.pins, launcher_width: base.width, frame_rate: base.frames, show_character: base.character, ..defaults };
            appearance_now(&made_on, system, &skins::Worn::default(), Default::default())
        })
    };
    let refused = || AppearanceDone::Refused { reason: settings::general::text::NOT_SAVED.to_string(), now: fallback() };
    let Some(seen) = with(|a| a.store.accepted(Group::Preferences)) else { return refused() };
    drain_mailboxes();
    let Some(now) = appearance_current() else { return refused() };
    if now.stored() != base {
        log("settings: a 外观 edit was made on values that had changed; nothing written");
        return AppearanceDone::Stale(now);
    }
    let mut seen = seen;
    for attempt in 0..2 {
        let Some(saved) = with(|a| {
            let mut p = a.prefs.clone();
            match edit {
                AppearanceEdit::Theme(t) => p.theme = t,
                AppearanceEdit::Accent(c) => (p.accent, p.own_accent) = (c, true),
                AppearanceEdit::Pins(l) => p.pin_look = l,
                AppearanceEdit::Width(w) => p.launcher_width = w,
                AppearanceEdit::Frames(f) => p.frame_rate = f,
                AppearanceEdit::Look(l) => {
                    if let Some(skin) = l.choice() {
                        p.skin = skin;
                    }
                }
                AppearanceEdit::Character(on) => p.show_character = on,
            }
            a.store.save_unless_accepted_since(ft_prefs_core::groups::Value::Preferences(p.clone()), seen).map(|()| p)
        }) else {
            return refused();
        };
        match saved {
            Ok(p) => {
                let (look, width) = (p.pin_look, p.launcher_width);
                ft_ui::pace::set(p.frame_rate);
                with(|a| a.prefs = p);
                dispatch(Event::PinLookChanged(look));
                dispatch(Event::WidthChanged(width));
                // K-402: every window of the program in the new palette before the page shows the answer.
                refresh_palette();
                return AppearanceDone::Applied(appearance_current().unwrap_or(now));
            }
            Err(crate::storage::SaveRefusal::Stale { now: fresh }) if attempt == 0 => {
                // R13: an outside edit was accepted after the generation was read. It is applied first; the edit is
                // made again only if the theme and the accent are still those it was made on.
                seen = fresh;
                drain_mailboxes();
                let Some(after) = appearance_current() else { return refused() };
                if after_drain(base, &after) == AfterDrain::Conflict {
                    log("settings: preferences.json changed the theme or the accent under the 外观 edit; nothing written");
                    return AppearanceDone::Stale(after);
                }
                log("settings: preferences.json changed under the 外观 edit; merged again");
            }
            Err(crate::storage::SaveRefusal::Stale { .. }) => {
                drain_mailboxes();
                return AppearanceDone::Stale(fallback());
            }
            Err(crate::storage::SaveRefusal::Refused(e)) => {
                log(&format!("settings: preferences not saved ({e:?})"));
                return refused();
            }
        }
    }
    AppearanceDone::Stale(fallback())
}
