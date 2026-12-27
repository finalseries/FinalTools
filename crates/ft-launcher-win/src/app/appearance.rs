use super::*;

/// What the 外观 page shows: the two settings, the shade the theme mode gives on the system as it is, and high
/// contrast. The page's own reads (at opening, at a page switch) read the system once here.
pub(super) fn appearance_current() -> Option<settings::AppearanceNow> {
    let prefs = with(|a| a.prefs.clone())?;
    Some(appearance_now(&prefs, theme::system()))
}

/// The same from preferences and a system already read: [`refresh_palette`] reads the system once and hands it to
/// both the palette and the page (R1, one reader, one read).
pub(super) fn appearance_now(p: &Prefs, system: ft_prefs_core::palette::System) -> settings::AppearanceNow {
    settings::AppearanceNow {
        theme: p.theme,
        accent: p.accent,
        pins: p.pin_look,
        shade: ft_prefs_core::palette::shade(p.theme, system.dark),
        high_contrast: system.high_contrast.is_some(),
    }
}

/// Whether the program's look is dark, for the plug-ins.
pub(super) fn dark(p: &Prefs, system: ft_prefs_core::palette::System) -> bool {
    appearance_now(p, system).shade == ft_prefs_core::palette::Shade::Dark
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
            settings::AppearanceNow {
                theme: base.0,
                accent: base.1,
                pins: base.2,
                shade: ft_prefs_core::palette::shade(base.0, system.dark),
                high_contrast: system.high_contrast.is_some(),
            }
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
                AppearanceEdit::Accent(c) => p.accent = c,
                AppearanceEdit::Pins(l) => p.pin_look = l,
            }
            a.store.save_unless_accepted_since(ft_prefs_core::groups::Value::Preferences(p.clone()), seen).map(|()| p)
        }) else {
            return refused();
        };
        match saved {
            Ok(p) => {
                let look = p.pin_look;
                with(|a| a.prefs = p);
                dispatch(Event::PinLookChanged(look));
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
