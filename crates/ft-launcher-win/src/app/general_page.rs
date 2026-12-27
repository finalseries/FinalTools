// ------------------------------------------------------------------------------------- 04's 常规 page

use super::*;

thread_local! {
    /// Approval bytes off the observed rule that were logged already, so one value is logged once, not at every read.
    static UNKNOWN_APPROVAL_LOGGED: RefCell<Vec<Vec<u8>>> = const { RefCell::new(Vec::new()) };
}

/// The values the 常规 page shows: 托盘图标 from the preferences, the startup entry read now through the seam.
pub(super) fn general_current() -> Option<settings::GeneralNow> {
    let (tray, language, startup) = with(|a| (a.prefs.tray, a.prefs.language, a.startup))?;
    Some(settings::GeneralNow { tray, language, startup: read_startup(startup) })
}

/// The startup entry as the system holds it, classified against this executable; approval bytes off the observed
/// rule are logged in hex once per distinct value (the settings window reads at every activation).
pub(super) fn read_startup(seam: Option<&'static dyn StartupEntry>) -> Result<ft_prefs_core::startup::StartupState, StartupError> {
    let Some(seam) = seam else { return Err(StartupError::NotProvided) };
    let raw = seam.read()?;
    let exe = std::env::current_exe().map_err(|e| {
        log(&format!("startup: the program's own path is unknown ({e})"));
        StartupError::Unavailable
    })?;
    let state = ft_prefs_core::startup::classify(&raw, &exe);
    if let Some(ft_prefs_core::startup::Entry { approval: ft_prefs_core::startup::Approval::Unknown(bytes), .. }) = &state.entry {
        let first_time = UNKNOWN_APPROVAL_LOGGED.with(|seen| {
            let mut seen = seen.borrow_mut();
            let new = !seen.contains(bytes);
            if new {
                seen.push(bytes.clone());
            }
            new
        });
        if first_time {
            log(&format!("startup: approval bytes not recognised: {}", ft_prefs_core::startup::hex(bytes)));
        }
    }
    Ok(state)
}

/// Whether the entry starts this program at sign-in, as the 常规 page's switch shows it.
pub(super) fn entry_on(s: &ft_prefs_core::startup::StartupState) -> bool {
    matches!(&s.entry, Some(e) if e.approval != ft_prefs_core::startup::Approval::Disabled)
}

/// The startup seam as an import or a restore reaches it (J5a): the raw values, unclassified.
struct StartupSeam(&'static dyn StartupEntry);

impl ft_prefs_core::backup::StartupIo for StartupSeam {
    fn read(&self) -> Result<ft_prefs_core::startup::RawEntry, String> {
        self.0.read().map_err(|e| format!("{e:?}"))
    }
    fn write(&self, command: &str) -> Result<(), String> {
        self.0.write(command).map_err(|e| format!("{e:?}"))
    }
    fn remove(&self) -> Result<(), String> {
        self.0.remove().map_err(|e| format!("{e:?}"))
    }
}

/// Applies the startup entry once for an import or a restore: [`ft_prefs_core::backup::apply_startup`] through the
/// seam this build hands over; none is not applied.
pub(super) fn apply_startup(seam: Option<&'static dyn StartupEntry>, on: bool) -> Result<(), ft_prefs_core::backup::StartupNotApplied> {
    let Some(seam) = seam else {
        log("startup (import or restore): this build provides no startup entry; not applied");
        return Err(ft_prefs_core::backup::StartupNotApplied::Failed);
    };
    let exe = std::env::current_exe().ok();
    ft_prefs_core::backup::apply_startup(&StartupSeam(seam), exe.as_deref(), on, &mut |line| log(&line))
}

/// The hub of the 常规 page (04's PR 3, 8.2): one click, applied against the values the page showed, under the
/// store's generation so an outside edit of `preferences.json` is never overwritten; the answer is what the page
/// shows next.
pub(super) fn general_apply(edit: settings::GeneralEdit, shown: &settings::GeneralNow) -> settings::GeneralDone {
    use settings::{GeneralDone, GeneralEdit};
    let refused = |reason: String| GeneralDone::Refused { reason, now: general_current().unwrap_or_else(|| shown.clone()) };
    let Some(seen) = with(|a| a.store.accepted(Group::Preferences)) else { return refused(settings::general::text::NOT_SAVED.to_string()) };
    drain_mailboxes();
    let Some(now) = general_current() else { return refused(settings::general::text::NOT_SAVED.to_string()) };
    if now != *shown {
        log("settings: a 常规 click was made on values that had changed; nothing written");
        return GeneralDone::Stale(now);
    }
    // Q6 a, against the entry as read now: an entry the system switched off is not switched on from here.
    if edit == GeneralEdit::Autostart(true) && settings::general::system_disabled(&now) {
        log("settings: 开机启动 is switched off by the system; the click does nothing");
        return GeneralDone::Refused { reason: settings::general::note(&now).1.to_string(), now };
    }
    match edit {
        GeneralEdit::Tray(_) | GeneralEdit::Language(_) => {
            let mut seen = seen;
            for attempt in 0..2 {
                let Some(saved) = with(|a| {
                    let mut p = a.prefs.clone();
                    if let GeneralEdit::Tray(on) = edit {
                        p.tray = on;
                    }
                    if let GeneralEdit::Language(l) = edit {
                        p.language = l;
                    }
                    a.store.save_unless_accepted_since(ft_prefs_core::groups::Value::Preferences(p.clone()), seen).map(|()| p)
                }) else {
                    return refused(settings::general::text::NOT_SAVED.to_string());
                };
                match saved {
                    Ok(p) => {
                        with(|a| a.prefs = p);
                        tray_sync();
                        language_sync();
                        break;
                    }
                    Err(crate::storage::SaveRefusal::Stale { now: fresh }) if attempt == 0 => {
                        // An outside edit was accepted after the generation was read: it is applied first, then the
                        // click is merged onto it once more, unless the edit changed what the page showed.
                        log("settings: preferences.json changed under the 常规 click; looked at again");
                        seen = fresh;
                        drain_mailboxes();
                        let Some(now) = general_current() else { return refused(settings::general::text::NOT_SAVED.to_string()) };
                        if now != *shown {
                            return GeneralDone::Stale(now);
                        }
                    }
                    Err(crate::storage::SaveRefusal::Stale { .. }) => {
                        drain_mailboxes();
                        return GeneralDone::Stale(general_current().unwrap_or_else(|| shown.clone()));
                    }
                    Err(crate::storage::SaveRefusal::Refused(e)) => {
                        log(&format!("settings: preferences not saved ({e:?})"));
                        return refused(settings::general::text::NOT_SAVED.to_string());
                    }
                }
            }
        }
        GeneralEdit::Autostart(on) => {
            let Some(seam) = with(|a| a.startup).flatten() else { return refused(settings::general::text::NOT_PROVIDED.to_string()) };
            let result = if on {
                match std::env::current_exe() {
                    Err(e) => {
                        log(&format!("startup: the program's own path is unknown ({e})"));
                        Err(StartupError::Unavailable)
                    }
                    Ok(exe) => match ft_prefs_core::startup::command_line(&exe) {
                        Err(ft_prefs_core::startup::TooLong) => return refused(settings::general::text::TOO_LONG.to_string()),
                        Ok(command) => seam.write(&command),
                    },
                }
            } else {
                seam.remove()
            };
            log(&format!("startup: {} -> {result:?}", if on { "write" } else { "remove" }));
            if let Err(e) = result {
                let reason = match e {
                    StartupError::Refused(code) => settings::general::text::write_refused(code),
                    StartupError::DevelopmentBuild => settings::general::text::DEVELOPMENT_BUILD.to_string(),
                    StartupError::Unavailable => settings::general::text::write_refused(0),
                    StartupError::NotProvided => settings::general::text::NOT_PROVIDED.to_string(),
                };
                return refused(reason);
            }
        }
    }
    let now = general_current().unwrap_or_else(|| shown.clone());
    settings::general_changed(&now);
    write_test_state();
    GeneralDone::Applied(now)
}
