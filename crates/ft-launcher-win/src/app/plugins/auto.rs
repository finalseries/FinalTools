//! 自动更新扩展 (`docs/08-plugins/store.md`, section 5): the steps of [`ft_plugin_store::auto`], run on the update's
//! clock through the store's own checked path. A check may come at any time. A package is fetched and installed only
//! while the person is away and the plug-in is not in use, since that ends the plug-in's process, on the window's
//! thread. What fails is logged and never shown: nobody asked. What went in is said in the next input window
//! (`renew.rs`), so that an update the person saw there does not just go.

use ft_plugin_store::auto::{self, Auto, Next};

use super::super::renew;
use super::*;

/// The person has touched neither the keyboard nor the mouse for this long.
const AWAY_AFTER: Duration = Duration::from_secs(60);

#[derive(Default)]
pub(super) struct Unasked {
    /// Off in a test build whose file does not ask for it: its server counts the requests.
    on: bool,
    rules: Auto,
    /// The step under way is one of these, not the person's.
    pub(super) step: bool,
    /// The person pressed 刷新 while such a check was being stopped: the list is fetched again once it has.
    pub(super) again: bool,
    /// Fetched, and then the person came back or the plug-in was in use: each with the entry it was fetched for. One is
    /// never dropped for another, so none is fetched twice from one list.
    pub(super) ready: Vec<(Entry, Box<Package>)>,
    /// When the folders were last read for a step.
    looked: Option<Instant>,
    /// Updated since the list in hand came, for the pages.
    pub(super) done: Vec<(String, Version)>,
}

impl Unasked {
    pub(super) fn new(on: bool) -> Unasked {
        Unasked { on, ..Unasked::default() }
    }
}

/// Once a minute.
pub(in crate::app) fn tick() {
    drain();
    // The last input is timed from when it was first seen, so it is looked at also while no step can be taken.
    away();
    advance();
}

fn advance() {
    if !with_live(|l| l.auto.on && l.record.store_allowed && l.record.auto_update && l.releases.is_some() && l.key.is_some() && l.job.is_none() && l.getting.is_empty() && !l.wanted.busy()).unwrap_or(false) {
        return;
    }
    let next = || {
        with_live(|l| {
            let index = l.index.as_ref().map(|i| (i.plugins.as_slice(), i.at));
            // One that is asked before its removal is left as it is; the others are not held up by it.
            let held = |id: &str| l.farewell.as_ref().is_some_and(|f| f.is_of(id)) || in_use(id);
            l.auto.rules.next(now(), &l.record, &l.found, index, &|e| l.auto.ready.iter().any(|(of, _)| of == e), &held)
        })
        .flatten()
    };
    // The folders are not read every minute while no step can be taken, but once an hour: one moved away may be back.
    let looked = with_live(|l| l.auto.looked).flatten().is_some_and(|at| now().saturating_duration_since(at) < auto::RETRY_AFTER);
    match next() {
        None if looked => return let_go(),
        Some(Next::Update(_)) if !away() => return,
        _ => {}
    }
    // Nothing is asked of the network, and nothing goes in, but for the folders as they are now.
    rescan();
    with_live(|l| l.auto.looked = Some(now()));
    let_go();
    while let Some(next) = next() {
        match next {
            Next::Check => return step(start_index),
            Next::Update(entry) if away() => match with_live(|l| l.auto.ready.iter().position(|(of, _)| *of == *entry).map(|at| l.auto.ready.remove(at))).flatten() {
                Some((_, package)) => bring_in(&package),
                None => return step(|| start_install(&entry.id, entry.version)),
            },
            Next::Update(_) => return,
        }
    }
}

/// Drops the waiting packages that are no update any more.
fn let_go() {
    with_live(|l| {
        let entries = l.index.as_ref().map_or(&[][..], |i| &i.plugins);
        let wanted = |of: &Entry| l.found.iter().any(|f| f.id == of.id && auto::update_of(f, &l.record, entries) == Some(of));
        l.auto.ready.retain(|(of, _)| wanted(of));
    });
}

/// Starts a step of the store's as one nobody asked for; what the pages say of the last one stays.
fn step(start: impl FnOnce()) {
    let outcomes = with_live(|l| {
        l.auto.step = true;
        l.outcomes.clone()
    });
    start();
    with_live(|l| {
        l.auto.step = l.job.is_some();
        l.outcomes = outcomes.unwrap_or_default();
    });
    changed();
}

/// The index did not come, whoever asked for it.
pub(super) fn check_failed(l: &mut Live, why: &FetchFailure) {
    if *why != FetchFailure::Cancelled {
        l.auto.rules.check_failed(now());
    }
}

/// The package of plug-in `id` came, or did not; `stopped` when a switch was turned off meanwhile.
pub(super) fn fetched(id: &str, result: Result<Box<Package>, String>, stopped: bool) {
    with_live(|l| {
        l.job = None;
        // The list is the one it was fetched from: one step at a time.
        let Some(entry) = l.index.as_ref().and_then(|i| i.plugins.iter().find(|e| e.id == id)).cloned() else { return };
        match result {
            _ if stopped => log(&format!("plugins: the update of {id} was stopped; nothing installed")),
            Ok(package) => l.auto.ready.push((entry, package)),
            Err(line) => {
                log(&format!("plugins: {id} not updated: {line}"));
                l.auto.rules.update_failed(now(), id, entry.version);
            }
        }
    });
    advance();
}

/// Installs a package [`Auto::next`] has just asked for. One that fails makes the next step wait.
fn bring_in(package: &Package) {
    let (id, name, version) = (&package.plugin.id, super::name_of(&package.plugin), package.plugin.version);
    let outcomes = with_live(|l| l.outcomes.clone()).unwrap_or_default();
    install_package(package, name);
    let is_in = has(id, &version);
    if is_in {
        renew::plugin_came_unasked(id, name, version);
    }
    with_live(|l| {
        if is_in {
            l.auto.done.push((name.to_string(), version));
            l.outcomes = vec![LastStep { plugin: None, ok: true, text: text::auto_updated(&l.auto.done) }];
        } else {
            l.auto.rules.update_failed(now(), id, version);
            l.outcomes = outcomes;
        }
    });
    changed();
}

/// The switch clicked: written first, as [`store_switch_apply`] does. Turned off, it stops the step under way if that is
/// one of these.
pub(super) fn switch(on: bool) -> Result<(), String> {
    let Some(was) = with_live(|l| std::mem::replace(&mut l.record.auto_update, on)) else { return Err(text::NOT_SAVED.to_string()) };
    if !save_record() {
        with_live(|l| l.record.auto_update = was);
        return Err(text::NOT_SAVED.to_string());
    }
    log(&format!("plugins: 自动更新扩展 {}", if on { "on" } else { "off" }));
    with_live(|l| {
        if !on {
            l.auto.ready.clear();
            if l.auto.step {
                l.job_stop.store(true, Ordering::SeqCst);
            }
        }
    });
    changed();
    Ok(())
}

/// The time on a clock nobody can set.
#[cfg(not(test))]
pub(super) fn now() -> Instant {
    Instant::now()
}

/// Whether the last input is still the one it was, `AWAY_AFTER` ago. Its tick is only told from others: it may be ahead of the
/// system's count, which also starts again at zero every 49.7 days.
fn is_quiet(seen: &mut Option<(u32, Instant)>, input: u32, now: Instant) -> bool {
    match seen {
        Some((of, since)) if *of == input => now.saturating_duration_since(*since) >= AWAY_AFTER,
        _ => {
            *seen = Some((input, now));
            false
        }
    }
}

/// Whether the person is away, with neither the input window nor the history up.
#[cfg(not(test))]
fn away() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    thread_local! {
        /// The tick of the last input, and since when it has been the last.
        static SEEN: std::cell::Cell<Option<(u32, Instant)>> = const { std::cell::Cell::new(None) };
    }
    let mut last = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    // SAFETY: a synchronous query, no retained pointers.
    let known = unsafe { GetLastInputInfo(&mut last) }.as_bool();
    let mut seen = SEEN.get();
    let quiet = known && is_quiet(&mut seen, last.dwTime, now());
    SEEN.set(seen);
    quiet && crate::app::with(|a| a.surface.shown().is_none()).unwrap_or(false)
}

#[cfg(not(test))]
fn in_use(id: &str) -> bool {
    crate::app::with(|a| a.plugins.in_use(id)).unwrap_or(true)
}

#[cfg(test)]
thread_local! {
    static AWAY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// How often the last input was looked at.
    static ASKED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    /// The plug-in in use.
    static IN_USE: std::cell::Cell<&'static str> = const { std::cell::Cell::new("") };
    /// How much later than it is.
    static LATER: std::cell::Cell<Duration> = const { std::cell::Cell::new(Duration::ZERO) };
}

#[cfg(test)]
pub(super) fn now() -> Instant {
    Instant::now() + LATER.with(|l| l.get())
}

#[cfg(test)]
fn away() -> bool {
    ASKED.with(|a| a.set(a.get() + 1));
    AWAY.with(|a| a.get())
}

#[cfg(test)]
fn in_use(id: &str) -> bool {
    IN_USE.with(|u| u.get() == id)
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::panel_tests::{local_server, store_over, temp_dir};
    use super::super::tests::{entry_of, manifest, package, signed, wait_and_drain, R};
    use super::*;
    use ft_plugin_core::manifest::Manifest;
    use ft_update_win::crypto::KeyPair;
    use std::io::Write;

    /// Each path's status and body.
    type Files = HashMap<String, (u32, Vec<u8>)>;

    /// `echo` 0.1.0 installed by the store, and a server whose list has 0.2.0; what the server was asked for.
    pub(in super::super) fn begin(name: &str) -> (PathBuf, impl Fn() -> Vec<String>) {
        let old = manifest();
        let new = Manifest { version: "0.2.0".into(), ..manifest() };
        let bytes = package(&new);
        let files: Arc<Mutex<Files>> = Arc::default();
        let (served, asked) = (files.clone(), Arc::new(Mutex::new(Vec::new())));
        let seen = asked.clone();
        let (port, _) = local_server(move |head, _, stream| {
            let path = head.split_whitespace().nth(1).unwrap_or("/").to_string();
            let (status, body) = served.lock().unwrap().get(&path).cloned().unwrap_or((404, Vec::new()));
            seen.lock().unwrap().push(path.rsplit('/').next().unwrap_or_default().to_string());
            let _ = stream.write_all(format!("HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes());
            let _ = stream.write_all(&body);
        });
        let releases = format!("http://127.0.0.1:{port}/r");
        let mut entry = entry_of(&new, &bytes);
        entry.package.url = entry.package.url.replace(R, &releases);
        let path = |url: &str| url[url.find("/r/").unwrap()..].to_string();
        let pair = KeyPair::generate().unwrap();
        let mut all = HashMap::from([(path(&entry.package.url), (200, bytes))]);
        all.extend(signed(&pair, &index::encode(&index::File { v: 1, generated: 0, plugins: vec![entry], ..Default::default() })).into_iter().map(|(url, answer)| (path(&url), answer)));
        *files.lock().unwrap() = all;

        let data = temp_dir(name);
        store_over(&data);
        install_package(&package::read(&package(&old)).unwrap(), "Echo");
        with_live(|l| {
            (l.releases, l.key, l.auto.on) = (Some(releases), pair.public(), true);
            l.say("as it was");
        });
        AWAY.with(|a| a.set(false));
        IN_USE.with(|u| u.set(""));
        (data, move || std::mem::take(&mut *asked.lock().unwrap()))
    }

    pub(in super::super) fn over(data: &Path) {
        LIVE.with(|l| *l.borrow_mut() = None);
        let _ = std::fs::remove_dir_all(data);
    }

    fn version() -> String {
        with_live(|l| l.found[0].plugin.as_ref().unwrap().version.to_string()).unwrap()
    }

    pub(in super::super) fn version_of(id: &str) -> String {
        with_live(|l| l.found.iter().find(|f| f.id == id).unwrap().plugin.as_ref().unwrap().version.to_string()).unwrap()
    }

    pub(in super::super) fn line() -> String {
        with_live(|l| l.said()).unwrap()
    }

    pub(in super::super) fn at_work() -> bool {
        with_live(|l| l.job.is_some()).unwrap()
    }

    #[test]
    fn an_update_is_found_at_once_and_goes_in_while_the_person_is_away() {
        let (data, asked) = begin("auto-update");
        act(PluginsAct::Keywords("echo".into(), Some(vec!["mine".into()])));
        act(PluginsAct::Enable("echo".into(), false));
        with_live(|l| l.say("as it was"));
        tick();
        leave();
        wait_and_drain();
        assert_eq!(asked(), ["index.json", "index.json.sig"]);
        tick();
        AWAY.with(|a| a.set(true));
        IN_USE.with(|u| u.set("echo"));
        tick();
        assert!(!at_work() && asked().is_empty(), "the person is there, then the plug-in is in use");

        // They come back while the package is on its way: it waits, and is not fetched again.
        IN_USE.with(|u| u.set(""));
        tick();
        AWAY.with(|a| a.set(false));
        wait_and_drain();
        tick();
        assert_eq!((version().as_str(), line().as_str(), asked().len()), ("0.1.0", "as it was", 1));
        assert_eq!(renew::unasked(), None, "not before it is in");
        AWAY.with(|a| a.set(true));
        tick();
        assert_eq!((version(), line()), ("0.2.0".into(), text::auto_updated(&[(manifest().name, Version::parse("0.2.0").unwrap())])));
        let now = current().unwrap().installed.remove(0);
        assert_eq!((now.keywords, now.enabled), (vec!["mine".to_string()], Some(false)), "its settings stay");
        assert_eq!(renew::unasked().as_deref(), Some("「Echo」已自动更新到 0.2.0"), "for the next input window");
        tick();
        assert!(!at_work() && asked().is_empty() && SAID.with(|s| s.borrow().is_empty()));
        act(PluginsAct::Refresh);
        wait_and_drain();
        assert!(with_live(|l| l.auto.done.is_empty()).unwrap(), "what is said next is of the new list");
        over(&data);
    }

    #[test]
    fn the_person_is_away_once_the_last_input_has_been_the_last_for_a_minute() {
        let (mut seen, start) = (None, Instant::now());
        let mut quiet = |input, secs| is_quiet(&mut seen, input, start + Duration::from_secs(secs));
        assert!(!quiet(1_000, 0) && !quiet(1_000, 59) && quiet(1_000, 60));
        assert!(!quiet(2_000, 61) && !quiet(2_000, 120) && quiet(2_000, 121), "another input");
        assert!(quiet(2_000, 25 * 24 * 60 * 60), "for weeks");
    }

    #[test]
    fn a_waiting_update_does_not_go_in_over_an_open_plug_in_or_the_persons_own_copy() {
        let (data, asked) = waiting("auto-let-go");
        AWAY.with(|a| a.set(true));
        IN_USE.with(|u| u.set("echo"));
        let before = ASKED.with(|a| a.get());
        tick();
        assert_eq!((version().as_str(), at_work()), ("0.1.0", false), "in use");
        assert!(ASKED.with(|a| a.get()) > before, "the last input is timed all the same");
        IN_USE.with(|u| u.set(""));
        with_live(|l| l.farewell = Some(farewell::Farewell::of("echo")));
        tick();
        assert_eq!((version().as_str(), at_work()), ("0.1.0", false), "asked before its removal");
        with_live(|l| l.farewell = None);
        // The person's own copy, in place of the store's. Written there: a folder of fresh files may not be renamed while
        // a virus scanner reads them.
        let folder = data.join("plugins").join("echo");
        let files: Vec<_> = std::fs::read_dir(&folder).unwrap().flatten().map(|f| (f.file_name(), std::fs::read(f.path()).unwrap())).collect();
        std::fs::remove_dir_all(&folder).unwrap();
        std::fs::create_dir(&folder).unwrap();
        for (name, bytes) in files {
            std::fs::write(folder.join(name), bytes).unwrap();
        }
        tick();
        assert_eq!((version().as_str(), at_work(), asked().len()), ("0.1.0", false, 0));
        assert!(with_live(|l| l.auto.ready.is_empty()).unwrap(), "let go");
        over(&data);
    }

    /// However long the person takes over one, the others are kept up to date.
    #[test]
    fn a_waiting_update_goes_in_while_another_plug_in_is_asked_before_its_removal() {
        let (data, _) = waiting("auto-other-asked");
        with_live(|l| l.farewell = Some(farewell::Farewell::of("other")));
        AWAY.with(|a| a.set(true));
        tick();
        assert_eq!(version(), "0.2.0");
        over(&data);
    }

    #[test]
    fn the_folders_are_read_again_only_when_a_step_can_be_taken() {
        let (data, asked) = begin("auto-read");
        tick();
        wait_and_drain();
        asked();
        let (folder, elsewhere) = (data.join("plugins").join("echo"), data.join("elsewhere"));
        std::fs::rename(&folder, &elsewhere).unwrap();
        let listed = || with_live(|l| l.found.len()).unwrap();
        tick();
        assert_eq!(listed(), 1, "the person is there");
        AWAY.with(|a| a.set(true));
        tick();
        assert_eq!((listed(), at_work(), asked().len()), (0, false, 0), "gone, so nothing is fetched");
        std::fs::rename(&elsewhere, &folder).unwrap();
        tick();
        assert_eq!(listed(), 0);
        LATER.with(|l| l.set(auto::RETRY_AFTER));
        tick();
        assert_eq!((listed(), at_work()), (1, true), "back within the hour");
        wait_and_drain();
        over(&data);
    }

    /// The update fetched, and the person back before it was here.
    fn waiting(name: &str) -> (PathBuf, impl Fn() -> Vec<String>) {
        let (data, asked) = begin(name);
        tick();
        wait_and_drain();
        AWAY.with(|a| a.set(true));
        tick();
        AWAY.with(|a| a.set(false));
        wait_and_drain();
        assert!(with_live(|l| !l.auto.ready.is_empty()).unwrap());
        asked();
        (data, asked)
    }

    #[test]
    fn a_waiting_update_is_let_go_with_either_switch() {
        let (data, asked) = waiting("auto-either-switch");
        let set = |allowed, auto_update| switches_apply(settings::general::StoreSwitches { allowed, auto_update }).unwrap();
        for off in [(false, true), (true, false)] {
            set(off.0, off.1);
            assert!(with_live(|l| l.auto.ready.is_empty()).unwrap(), "{off:?}");
            // On again, it is fetched again, and waits again.
            set(true, true);
            AWAY.with(|a| a.set(true));
            tick();
            AWAY.with(|a| a.set(false));
            wait_and_drain();
            assert_eq!((asked().len(), version().as_str()), (1, "0.1.0"));
            assert!(with_live(|l| !l.auto.ready.is_empty()).unwrap());
        }
        over(&data);
    }

    #[test]
    fn a_waiting_update_is_held_to_a_list_that_is_not_too_old() {
        let (data, asked) = waiting("auto-old-list");
        LATER.with(|l| l.set(auto::CHECK_EVERY));
        let releases = with_live(|l| {
            let real = l.releases.clone().unwrap();
            l.releases = Some(real.replace("/r", "/gone"));
            real
        });
        tick();
        wait_and_drain();
        AWAY.with(|a| a.set(true));
        tick();
        assert_eq!((version().as_str(), at_work()), ("0.1.0", false), "the check failed: it waits its hour");
        assert!(with_live(|l| !l.auto.ready.is_empty()).unwrap());
        with_live(|l| (l.releases, l.auto.rules) = (releases, Auto::default()));
        tick();
        wait_and_drain();
        asked();
        tick();
        assert_eq!((version().as_str(), asked().len()), ("0.2.0", 0), "then goes in as it was fetched");
        over(&data);
    }

    #[test]
    fn a_waiting_update_the_list_has_another_package_for_is_fetched_again() {
        let (data, asked) = waiting("auto-other-package");
        with_live(|l| Arc::make_mut(&mut l.index.as_mut().unwrap().plugins)[0].sha256[0] ^= 1);
        AWAY.with(|a| a.set(true));
        tick();
        assert!(at_work());
        wait_and_drain();
        assert_eq!((version().as_str(), asked()), ("0.1.0", vec!["echo.zip".to_string()]), "and this one is not what the list says");
        over(&data);
    }

    #[test]
    fn a_refresh_pressed_while_a_check_is_being_stopped_is_made_after_it() {
        let (data, _) = begin("auto-again");
        let set = |auto_update| switches_apply(settings::general::StoreSwitches { allowed: true, auto_update });
        tick();
        set(false).unwrap();
        act(PluginsAct::Refresh);
        wait_and_drain();
        assert!(at_work());
        wait_and_drain();
        assert!(matches!(current().unwrap().index, IndexNow::Ready { .. }));
        // Not once the pages are left.
        set(true).unwrap();
        with_live(|l| l.index = None);
        tick();
        set(false).unwrap();
        act(PluginsAct::Refresh);
        leave();
        wait_and_drain();
        assert!(!at_work());
        over(&data);
    }

    #[test]
    fn nothing_is_asked_for_once_the_folder_is_gone() {
        let (data, asked) = begin("auto-gone");
        std::fs::remove_dir_all(data.join("plugins").join("echo")).unwrap();
        tick();
        assert!(!at_work() && asked().is_empty());
        over(&data);
    }

    /// Another plug-in of the store's, 0.1.0 here and 0.2.0 in the list.
    pub(in super::super) fn another(id: &str) {
        install_package(&package::read(&package(&Manifest { id: id.into(), version: "0.1.0".into(), ..manifest() })).unwrap(), id);
        with_live(|l| {
            let list = Arc::make_mut(&mut l.index.as_mut().unwrap().plugins);
            let entry = Entry { id: id.into(), ..list[0].clone() };
            list.push(entry);
        });
    }

    #[test]
    fn the_package_in_hand_goes_in_before_another_is_fetched() {
        let (data, asked) = waiting("auto-in-hand");
        another("before");
        assert_eq!(with_live(|l| l.found[0].id.clone()).unwrap(), "before");
        AWAY.with(|a| a.set(true));
        tick();
        assert_eq!((version_of("echo").as_str(), at_work()), ("0.2.0", true));
        wait_and_drain();
        assert_eq!(asked().len(), 1, "the other one's");
        over(&data);
    }

    #[test]
    fn plug_ins_in_use_by_turns_keep_the_packages_they_have() {
        let (data, asked) = waiting("auto-by-turns");
        another("before");
        with_live(|l| {
            let entry = l.index.as_ref().unwrap().plugins[1].clone();
            let new = Manifest { id: "before".into(), version: "0.2.0".into(), ..manifest() };
            l.auto.ready.push((entry, Box::new(package::read(&package(&new)).unwrap())));
        });
        AWAY.with(|a| a.set(true));
        IN_USE.with(|u| u.set("echo"));
        tick();
        assert_eq!((version_of("before").as_str(), version_of("echo").as_str(), at_work()), ("0.2.0", "0.1.0", false));
        IN_USE.with(|u| u.set("before"));
        tick();
        assert_eq!((version_of("echo").as_str(), at_work(), asked().len()), ("0.2.0", false, 0), "not fetched again");
        over(&data);
    }

    #[test]
    fn the_person_back_while_one_goes_in_puts_off_the_next() {
        let (data, asked) = waiting("auto-two");
        another("unit");
        WITHDRAW.with(|w| {
            *w.borrow_mut() = Some(Box::new(|_: &str| {
                AWAY.with(|a| a.set(false));
                true
            }))
        });
        AWAY.with(|a| a.set(true));
        tick();
        WITHDRAW.with(|w| *w.borrow_mut() = None);
        assert_eq!((version().as_str(), at_work(), asked().len()), ("0.2.0", false, 0));
        AWAY.with(|a| a.set(true));
        tick();
        assert!(at_work(), "the other one's turn");
        wait_and_drain();
        over(&data);
    }

    #[test]
    fn a_check_that_fails_is_not_shown_and_waits() {
        let (data, asked) = begin("auto-fails");
        with_live(|l| l.releases = l.releases.take().map(|r| r.replace("/r", "/gone")));
        tick();
        wait_and_drain();
        assert_eq!((line().as_str(), asked().len()), ("as it was", 1));
        assert_eq!(current().unwrap().index, IndexNow::NotFetched, "opening the store still fetches the list");
        tick();
        assert!(!at_work());
        // The person's own is made, and says why it failed.
        act(PluginsAct::Refresh);
        wait_and_drain();
        assert!(matches!(current().unwrap().index, IndexNow::Failed(_)));
        over(&data);
    }

    #[test]
    fn a_check_the_person_asks_for_meanwhile_is_theirs() {
        let (data, _) = begin("auto-adopted");
        with_live(|l| l.releases = l.releases.take().map(|r| r.replace("/r", "/gone")));
        tick();
        assert_eq!(act(PluginsAct::Refresh).outcomes, [], "not told to wait");
        wait_and_drain();
        assert!(matches!(current().unwrap().index, IndexNow::Failed(_)), "and hear why it failed");
        tick();
        assert!(!at_work(), "the next one waits its hour all the same");
        LATER.with(|l| l.set(auto::RETRY_AFTER));
        tick();
        assert!(at_work());
        wait_and_drain();
        over(&data);
    }

    #[test]
    fn the_switch_turned_off_stops_what_nobody_asked_for() {
        let (data, asked) = begin("auto-off");
        let set = |auto_update| switches_apply(settings::general::StoreSwitches { allowed: true, auto_update }).map(|s| s.auto_update);
        tick();
        wait_and_drain();
        AWAY.with(|a| a.set(true));
        tick();
        assert!(at_work());
        assert_eq!(set(false), Ok(false));
        assert!(!read_record(&data.join(record::FILE)).0.auto_update);
        wait_and_drain();
        asked();
        tick();
        assert_eq!((version().as_str(), line().as_str(), at_work()), ("0.1.0", "as it was", false));
        assert_eq!(set(true), Ok(true));
        tick();
        assert!(at_work(), "and on again");
        wait_and_drain();
        assert_eq!(version(), "0.2.0");
        // The person's own steps are not stopped by it.
        act(PluginsAct::Refresh);
        assert_eq!(set(false), Ok(false));
        assert!(!with_live(|l| l.job_stop.load(Ordering::SeqCst)).unwrap());
        wait_and_drain();
        over(&data);
    }
}
