//! Updating the installed plug-ins without being asked (自动更新扩展): when the index is fetched again, which plug-ins
//! are brought up to it, and when one that failed is tried again. The app keeps the time and runs the steps
//! (`docs/08-plugins/store.md`, section 5).

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use ft_plugin_core::version::Version;

use crate::catalog;
use crate::index::Entry;
use crate::install::Found;
use crate::record::Record;

/// The list in hand is fetched again when it is this old.
pub const CHECK_EVERY: Duration = Duration::from_secs(60 * 60);
/// After a step that failed, the next one waits this long.
pub const RETRY_AFTER: Duration = Duration::from_secs(60 * 60);
/// One version is tried this often in one run; then it is left to the person, or to the next start.
pub const MAX_TRIES: u32 = 3;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Next {
    /// Fetch the index.
    Check,
    /// Bring this plug-in in: its package fetched, unless it is in hand, and installed.
    Update(Box<Entry>),
}

/// What failed in this run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Auto {
    /// When a step last failed.
    failed: Option<Instant>,
    tries: BTreeMap<(String, Version), u32>,
}

impl Auto {
    /// The next step at `now`, with `index` the list in hand and when it was fetched. Nothing is asked of the network
    /// while either switch is off or no installed plug-in came from the store. One that is `in_use` holds up no other,
    /// and one whose package is `ready` goes before those still to be fetched.
    /// The times are on a clock nobody can set: setting the system's makes no wait longer and no list newer.
    pub fn next(&self, now: Instant, record: &Record, found: &[Found], index: Option<(&[Entry], Instant)>, ready: &dyn Fn(&Entry) -> bool, in_use: &dyn Fn(&str) -> bool) -> Option<Next> {
        let waits = self.failed.is_some_and(|at| now.saturating_duration_since(at) < RETRY_AFTER);
        if !record.store_allowed || !record.auto_update || waits || !found.iter().any(|f| f.from_store(record)) {
            return None;
        }
        let Some((entries, _)) = index.filter(|(_, at)| now.saturating_duration_since(*at) < CHECK_EVERY) else { return Some(Next::Check) };
        let left = |e: &&Entry| self.tries.get(&(e.id.clone(), e.version)).is_none_or(|n| *n < MAX_TRIES);
        let can: Vec<&Entry> = found.iter().filter_map(|f| update_of(f, record, entries)).filter(left).filter(|e| !in_use(&e.id)).collect();
        can.iter().find(|e| ready(e)).or(can.first()).map(|e| Next::Update(Box::new((*e).clone())))
    }

    /// The index could not be had.
    pub fn check_failed(&mut self, now: Instant) {
        self.failed = Some(now);
    }

    /// Plug-in `id` could not be brought to `version`.
    pub fn update_failed(&mut self, now: Instant, id: &str, version: Version) {
        self.failed = Some(now);
        *self.tries.entry((id.to_string(), version)).or_default() += 1;
    }
}

/// The entry `f` is brought up to without asking. Not a folder the store did not make, which is the person's own work;
/// and not a version that starts to run all the time where the installed one does not, or that does more with a service of
/// the person's, which the person confirms.
pub fn update_of<'a>(f: &Found, record: &Record, index: &'a [Entry]) -> Option<&'a Entry> {
    if !f.from_store(record) {
        return None;
    }
    let (entry, background, app) = match &f.plugin {
        Ok(p) => (catalog::update_for(p, index)?, p.background, p.app.as_ref()),
        // Made for an earlier host, so it never ran here. The same version may be listed again, built for this one.
        Err(_) if f.outdated => (index.iter().find(|e| e.id == f.id && e.runnable() && f.outdated_version.is_some_and(|v| v <= e.version))?, false, None),
        Err(_) => return None,
    };
    (!catalog::moves_to_background(background, entry) && !catalog::asks_for_more(app, entry)).then_some(entry)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::install::folder_name;
    use crate::package::tests::{entry_of, manifest};
    use ft_plugin_core::manifest::{self, App, Manifest};

    const HOUR: u64 = 60 * 60;

    fn at(secs: u64) -> Instant {
        static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
        *START.get_or_init(Instant::now) + Duration::from_secs(secs)
    }

    fn none(_: &Entry) -> bool {
        false
    }

    fn free(_: &str) -> bool {
        false
    }

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    fn made(id: &str, version: &str, background: bool) -> Manifest {
        Manifest { id: id.into(), version: version.into(), background, ..manifest() }
    }

    fn entry(id: &str, version: &str, background: bool) -> Entry {
        entry_of(&made(id, version, background))
    }

    fn found(id: &str, version: &str) -> Found {
        let plugin = Ok(manifest::check(&made(id, version, false)).unwrap());
        Found { id: id.into(), plugin, removal: None, outdated: false, outdated_version: None, mark: Some("1".into()), kept: None, place: Some(format!("at-{id}")) }
    }

    /// The record of a store that made each of these folders.
    fn placed(found: &[Found]) -> Record {
        let mut r = Record::default();
        for f in found {
            r.plugins.entry(f.id.clone()).or_default().placed = Some(folder_name("1", f.place.as_ref().unwrap()));
        }
        r
    }

    #[test]
    fn the_list_is_fetched_at_first_and_when_it_is_an_hour_old() {
        let here = [found("echo", "0.1.0")];
        let (r, a, list) = (placed(&here), Auto::default(), [entry("echo", "0.1.0", false)]);
        assert_eq!(a.next(at(100), &r, &here, None, &none, &free), Some(Next::Check));
        assert_eq!(a.next(at(100), &r, &here, Some((&list, at(100))), &none, &free), None);
        assert_eq!(a.next(at(99 + HOUR), &r, &here, Some((&list, at(100))), &none, &free), None);
        assert_eq!(a.next(at(100 + HOUR), &r, &here, Some((&list, at(100))), &none, &free), Some(Next::Check));
    }

    #[test]
    fn nothing_is_asked_with_a_switch_off_or_nothing_from_the_store() {
        let here = [found("echo", "0.1.0")];
        let (r, a) = (placed(&here), Auto::default());
        let list = [entry("echo", "0.2.0", false)];
        for r in [Record { store_allowed: false, ..r.clone() }, Record { auto_update: false, ..r.clone() }, Record::default()] {
            assert_eq!(a.next(at(100), &r, &here, None, &none, &free), None);
            assert_eq!(a.next(at(100), &r, &here, Some((&list, at(100))), &none, &free), None);
        }
        assert_eq!(a.next(at(100), &r, &[], None, &none, &free), None);
    }

    #[test]
    fn only_a_newer_version_of_the_stores_own_plug_in_goes_in_unasked() {
        let list = [entry("echo", "0.2.0", false)];
        let update = |f: &Found, r: &Record, list: &[Entry]| update_of(f, r, list).map(|e| e.version);
        let old = found("echo", "0.1.0");
        let r = placed(std::slice::from_ref(&old));
        assert_eq!(update(&old, &r, &list), Some(v("0.2.0")));
        assert_eq!(update(&found("echo", "0.2.0"), &r, &list), None, "the same version");
        assert_eq!(update(&found("echo", "0.3.0"), &r, &list), None, "a newer one");
        assert_eq!(update(&old, &r, &[]), None, "not listed");
        let by_hand = Found { place: Some("elsewhere".into()), ..old.clone() };
        assert_eq!(update(&by_hand, &r, &list), None, "a folder the store did not make");
        let mut allowed = Record::default();
        allowed.allow("echo", by_hand.allowance().unwrap());
        assert!(by_hand.may_run(&allowed));
        assert_eq!(update(&by_hand, &allowed, &list), None, "allowed to run is not from the store");
    }

    #[test]
    fn a_version_that_starts_to_run_all_the_time_waits_for_the_person() {
        let stays = [entry("echo", "0.2.0", true)];
        let old = found("echo", "0.1.0");
        let r = placed(std::slice::from_ref(&old));
        assert_eq!(update_of(&old, &r, &stays), None);
        let already = Found { plugin: Ok(manifest::check(&made("echo", "0.1.0", true)).unwrap()), ..old };
        assert!(update_of(&already, &r, &stays).is_some());
    }

    #[test]
    fn a_version_that_does_more_with_a_service_waits_for_the_person() {
        let with = |version: &str, tools: &[&str]| {
            let app = App { service: "gmail".into(), tools: tools.iter().map(|t| t.to_string()).collect() };
            Manifest { app: Some(app), ..made("echo", version, false) }
        };
        let old = found("echo", "0.1.0");
        let r = placed(std::slice::from_ref(&old));
        assert_eq!(update_of(&old, &r, &[entry_of(&with("0.2.0", &["A"]))]), None, "it becomes an app");
        let app = Found { plugin: Ok(manifest::check(&with("0.1.0", &["A", "B"])).unwrap()), ..old };
        assert_eq!(update_of(&app, &r, &[entry_of(&with("0.2.0", &["A", "C"]))]), None, "a tool it did not have");
        assert!(update_of(&app, &r, &[entry_of(&with("0.2.0", &["B"]))]).is_some(), "fewer");
        assert!(update_of(&app, &r, &[entry("echo", "0.2.0", false)]).is_some(), "none any more");
    }

    #[test]
    fn one_made_for_an_earlier_host_is_brought_over_and_a_damaged_one_is_not() {
        let damaged = Found { plugin: Err("no".into()), ..found("echo", "0.1.0") };
        let outdated = Found { outdated: true, outdated_version: Some(v("0.2.0")), ..damaged.clone() };
        let r = placed(std::slice::from_ref(&outdated));
        let list = [entry("echo", "0.2.0", false)];
        assert_eq!(update_of(&damaged, &r, &list), None);
        assert_eq!(update_of(&outdated, &r, &list), Some(&list[0]));
        let newer = Found { outdated_version: Some(v("0.3.0")), ..outdated.clone() };
        assert_eq!(update_of(&newer, &r, &list), None, "never an older version");
        assert_eq!(update_of(&Found { outdated_version: None, ..newer }, &r, &list), None, "its version cannot be read");
        assert_eq!(update_of(&outdated, &r, &[entry("echo", "0.2.0", true)]), None);
        let earlier = Entry { api: ft_plugin_core::API - 1, ..list[0].clone() };
        assert_eq!(update_of(&outdated, &r, &[earlier]), None, "its author has not brought it over");
    }

    #[test]
    fn a_failure_waits_an_hour_and_a_version_is_tried_three_times() {
        let here = [found("echo", "0.1.0"), found("unit", "0.1.0")];
        let r = placed(&here);
        let list = [entry("echo", "0.2.0", false), entry("unit", "0.2.0", false)];
        let mut a = Auto::default();
        let update = |id: &str, version: &str| Some(Next::Update(Box::new(entry(id, version, false))));
        a.check_failed(at(100));
        assert_eq!(a.next(at(99 + HOUR), &r, &here, None, &none, &free), None);
        assert_eq!(a.next(at(100 + HOUR), &r, &here, None, &none, &free), Some(Next::Check));
        let mut now = 10 * HOUR;
        assert_eq!(a.next(at(now), &r, &here, Some((&list, at(now))), &none, &|id| id == "echo"), update("unit", "0.2.0"), "one in use holds up no other");
        assert_eq!(a.next(at(now), &r, &here, Some((&list, at(now))), &|e| e.id == "unit", &free), update("unit", "0.2.0"), "the one in hand goes first");
        assert_eq!(a.next(at(now), &r, &here, Some((&list, at(now))), &|e| e.id == "unit", &|id| id == "unit"), update("echo", "0.2.0"), "unless it is in use");
        for _ in 0..MAX_TRIES {
            assert_eq!(a.next(at(now), &r, &here, Some((&list, at(now))), &none, &free), update("echo", "0.2.0"));
            a.update_failed(at(now), "echo", v("0.2.0"));
            assert_eq!(a.next(at(now), &r, &here, Some((&list, at(now))), &none, &free), None);
            now += HOUR;
        }
        assert_eq!(a.next(at(now), &r, &here, Some((&list, at(now))), &none, &free), update("unit", "0.2.0"), "the others go on");
        let newer = [entry("echo", "0.3.0", false)];
        assert_eq!(a.next(at(now), &r, &here, Some((&newer, at(now))), &none, &free), update("echo", "0.3.0"), "another version has tries of its own");
        a.update_failed(at(now), "echo", v("0.3.0"));
        now += HOUR;
        assert_eq!(a.next(at(now), &r, &here[..1], Some((&list, at(now))), &none, &free), None, "listed again, it has had its three");
    }
}
