//! 安装 and 更新 of one plug-in, as the person asks for them (`docs/08-plugins/store.md`, section 5): each on its own, the
//! packages of a few side by side and the others in turn. A package is put in place on the window's thread as it comes,
//! so two never are at once. One that fails holds up no other.

use super::*;

/// How many packages come at once, each on a thread of its own.
pub(super) const AT_ONCE: usize = 4;

/// One asked for, until it is in place or it is known why not.
pub(super) struct Getting {
    /// As the list had it when it was asked for.
    pub(super) entry: Entry,
    /// Its thread sends no request after this is set, and what it brings is dropped.
    stop: Arc<AtomicBool>,
    /// Its thread is there; else others go first.
    begun: bool,
    /// How many of its bytes have come.
    here: Arc<AtomicU64>,
}

impl Getting {
    /// How much of it has come, in hundredths. All of it is only once it is in place.
    fn part(&self) -> u8 {
        (self.here.load(Ordering::SeqCst) * 100 / self.entry.size.max(1)).min(99) as u8
    }
}

/// How many times the pages hear of a package on its way, at the most.
const TOLD: u64 = 20;

/// Counts `n` more bytes of `size` to those that have come; whether there are enough more for the pages to hear of it.
fn count(here: &AtomicU64, n: usize, size: u64) -> bool {
    let was = here.fetch_add(n as u64, Ordering::SeqCst);
    let step = (size / TOLD).max(1);
    was / step != (was + n as u64) / step
}

impl Live {
    /// Whether plug-in `id` was asked for and is still to come.
    pub(super) fn is_getting(&self, id: &str) -> bool {
        self.getting.iter().any(|g| g.entry.id == id)
    }

    /// Whether the step under way, or 全部更新, has plug-in `id` in hand.
    pub(super) fn in_hand(&self, id: &str) -> bool {
        matches!(&self.job, Some(Job::Install { id: of, .. }) if of == id) || self.together.has(id)
    }

    /// Those asked for, as the pages show them.
    pub(super) fn getting_now(&self) -> impl Iterator<Item = GettingNow> + '_ {
        self.getting.iter().map(|g| GettingNow { id: g.entry.id.clone(), line: if g.begun { text::downloading(g.entry.shown_name()) } else { text::waiting(g.entry.shown_name()) }, waits: !g.begun, part: g.begun.then(|| g.part()) })
    }
}

/// The person asked for the plug-in `id` at `version`, the one the page showed. It is said why it cannot be had; one that
/// is on its way already stays so.
pub(super) fn get(id: &str, version: Version) {
    // Before its package is fetched for nothing. It is looked at again when that is here.
    if farewell::is_kept_by_running(id, false) {
        with_live(|l| {
            let name = l.name_of(id);
            l.say_of(id, false, farewell::close_to_update(l, id, &name));
        });
        return;
    }
    with_live(|l| {
        if l.is_getting(id) || l.farewell.as_ref().is_some_and(|f| f.is_of(id)) {
            return;
        }
        let entry = if l.job == Some(Job::Index) || l.in_hand(id) { Err(text::BUSY.s()) } else { may_reach(l).and_then(|()| listed(l, id, version)) };
        match entry {
            Ok(entry) => {
                l.unsaid(Some(id));
                l.getting.push(Getting { entry, stop: Arc::default(), begun: false, here: Arc::default() });
                begin(l);
            }
            Err(why) => l.say_of(id, false, why),
        }
    });
}

/// Has the packages of the next of them fetched, while there is room.
fn begin(l: &mut Live) {
    while l.getting.iter().filter(|g| g.begun).count() < AT_ONCE {
        let (Some(at), Some(releases)) = (l.getting.iter().position(|g| !g.begun), l.releases.clone()) else { return };
        let (entry, stop, here) = (l.getting[at].entry.clone(), l.getting[at].stop.clone(), l.getting[at].here.clone());
        let (agent, mailbox, cancel, hwnd) = (l.user_agent.clone(), l.mailbox.clone(), l.cancel.clone(), l.hwnd);
        log(&format!("plugins: fetching {} {} ({} bytes)", entry.id, entry.version, entry.size));
        let work = move || {
            let came = |n: usize| {
                if count(&here, n, entry.size) {
                    deliver(&mailbox, &cancel, hwnd, Arrived::Part);
                }
            };
            let get = |url: &str, limit: usize| counted_get(url, &agent, limit, &releases, &stop, &came);
            let result = fetch_package(&get, &entry).map(Box::new);
            deliver(&mailbox, &cancel, hwnd, Arrived::Got(entry.id, result));
        };
        match std::thread::Builder::new().name("ft-plugins-package".into()).spawn(work) {
            Ok(thread) => {
                l.getting[at].begun = true;
                l.getters.retain(|t| !t.is_finished());
                l.getters.push(thread);
            }
            Err(e) => {
                log(&format!("plugins: a thread for a package could not start ({e})"));
                let id = l.getting[at].entry.id.clone();
                l.say_of(&id, false, text::DOWNLOAD_FAILED);
                l.getting.remove(at);
            }
        }
    }
}

/// The package of plug-in `id` came, or did not: it is put in place, and the next is fetched.
pub(super) fn came(id: &str, result: Result<Box<Package>, String>) {
    let Some((entry, stopped)) = with_live(|l| {
        let g = l.getting.iter().find(|g| g.entry.id == id)?;
        Some((g.entry.clone(), g.stop.load(Ordering::SeqCst) || !l.record.store_allowed))
    })
    .flatten() else {
        return;
    };
    // Another list may have come meanwhile: only what the one in hand names goes in.
    let named = || with_live(|l| listed(l, id, entry.version).and_then(|e| if e.sha256 == entry.sha256 { Ok(()) } else { Err(text::LIST_CHANGED.s()) })).unwrap_or(Ok(()));
    let failed = match result {
        // The switch was turned off while the package came: nothing of it is installed, even whole.
        _ if stopped => Some(text::DOWNLOAD_STOPPED.to_string()),
        Ok(package) => match named() {
            Ok(()) => {
                install_package(&package, entry.shown_name());
                None
            }
            Err(why) => Some(why.to_string()),
        },
        Err(why) => Some(why),
    };
    with_live(|l| {
        if let Some(why) = failed {
            log(&format!("plugins: {id} not installed: {why}"));
            l.say_of(id, false, why);
        }
        // Only now: what came of the others is kept while one of them is here.
        l.getting.retain(|g| g.entry.id != id);
        begin(l);
    });
}

/// 允许连接扩展商店 was turned off, or the program ends: those on their way stop, and the others are not begun.
pub(super) fn stop(l: &mut Live) {
    l.getting.iter().for_each(|g| g.stop.store(true, Ordering::SeqCst));
    let waiting: Vec<String> = l.getting.iter().filter(|g| !g.begun).map(|g| g.entry.id.clone()).collect();
    for id in &waiting {
        l.say_of(id, false, text::DOWNLOAD_STOPPED);
    }
    l.getting.retain(|g| g.begun);
}

#[cfg(test)]
mod tests {
    use super::super::auto::tests::{another, begin, over, version_of};
    use super::super::tests::{manifest, package, wait_and_drain};
    use super::*;
    use ft_plugin_core::manifest::Manifest;
    use std::io::{BufRead, BufReader, Write};
    use std::net::{TcpListener, TcpStream};

    /// The store with `many` plug-ins that are not here, `p0` and on, in its list, and the server their packages come from.
    fn listing(name: &str, many: usize) -> (PathBuf, TcpListener) {
        let (data, _) = begin(name);
        act(PluginsAct::Refresh);
        wait_and_drain();
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let releases = format!("http://127.0.0.1:{}/r", server.local_addr().unwrap().port());
        with_live(|l| {
            let plugins = Arc::make_mut(&mut l.index.as_mut().unwrap().plugins);
            let one = plugins[0].clone();
            plugins.extend((0..many).map(|n| {
                let bytes = package_of(n);
                Entry { id: format!("p{n}"), name: format!("P{n}"), version: v("0.1.0"), url: format!("{releases}/p{n}"), size: bytes.len() as u64, sha256: ft_update_win::crypto::sha256(&bytes).unwrap(), ..one.clone() }
            }));
            l.releases = Some(releases);
        });
        (data, server)
    }

    fn package_of(n: usize) -> Vec<u8> {
        package(&Manifest { id: format!("p{n}"), name: format!("P{n}"), ..manifest() })
    }

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    fn install(n: usize) -> PluginsNow {
        act(PluginsAct::Install { id: format!("p{n}"), version: v("0.1.0") })
    }

    /// The next request: the number of the plug-in it is for, and where its answer goes.
    fn asked(server: &TcpListener) -> (usize, TcpStream) {
        let mut stream = BufReader::new(server.accept().unwrap().0);
        let (mut first, mut line) = (String::new(), String::new());
        stream.read_line(&mut first).unwrap();
        while stream.read_line(&mut line).unwrap() > 2 {
            line.clear();
        }
        let path = first.split_whitespace().nth(1).unwrap();
        (path.rsplit('p').next().unwrap().parse().unwrap(), stream.into_inner())
    }

    fn answer(mut to: TcpStream, body: &[u8]) {
        to.write_all(format!("HTTP/1.1 200 X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes()).unwrap();
        to.write_all(body).unwrap();
    }

    fn here(id: &str) -> bool {
        with_live(|l| l.found.iter().any(|f| f.id == id && f.plugin.is_ok())).unwrap()
    }

    fn ways() -> Vec<(String, bool)> {
        current().unwrap().getting.into_iter().map(|g| (g.id, g.waits)).collect()
    }

    /// Takes what arrives until `done`. Not [`wait_and_drain`], which waits for the threads of the others too.
    fn wait_for(done: impl Fn() -> bool) {
        let until = Instant::now() + Duration::from_secs(10);
        while !done() {
            assert!(Instant::now() < until, "it waits for the others");
            std::thread::sleep(Duration::from_millis(10));
            drain();
        }
    }

    /// The pages hear how much of a package has come, a few times and not with every piece.
    #[test]
    fn how_much_has_come_is_told_in_steps() {
        let come = AtomicU64::new(0);
        assert_eq!((0..1000).filter(|_| count(&come, 1, 1000)).count(), TOLD as usize);
        assert_eq!(come.load(Ordering::SeqCst), 1000);
        assert!(count(&AtomicU64::new(0), 5, 3), "smaller than there are steps");
        let (data, server) = listing("part", 1);
        install(0);
        let (_, mut to) = asked(&server);
        let body = package_of(0);
        let part = || current().unwrap().getting.first().and_then(|g| g.part);
        assert_eq!(part(), Some(0));
        to.write_all(format!("HTTP/1.1 200 X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes()).unwrap();
        to.write_all(&body[..body.len() / 2]).unwrap();
        wait_for(|| part().is_some_and(|p| (40..=50).contains(&p)));
        to.write_all(&body[body.len() / 2..]).unwrap();
        drop(to);
        wait_for(|| here("p0"));
        assert_eq!(part(), None);
        over(&data);
    }

    /// None is answered before all there is room for are asked for: one after another they would never come. The one over
    /// begins as soon as another is in, and each keeps what came of it.
    #[test]
    fn they_come_side_by_side_and_the_next_begins_when_one_is_in() {
        let (data, server) = listing("getting", AT_ONCE + 1);
        for n in 0..=AT_ONCE {
            install(n);
        }
        install(0);
        let all = (0..=AT_ONCE).map(|n| (format!("p{n}"), n == AT_ONCE)).collect::<Vec<_>>();
        assert_eq!(ways(), all, "each once, the last in turn");
        assert_eq!((current().unwrap().busy, stepping(), current().unwrap().outcomes), (None, true, vec![]));
        let mut held: HashMap<usize, TcpStream> = (0..AT_ONCE).map(|_| asked(&server)).collect();

        answer(held.remove(&2).unwrap(), &package_of(2));
        wait_and_drain();
        assert!(here("p2") && ways().iter().all(|(id, waits)| id != "p2" && !waits));
        let (next, to) = asked(&server);
        assert_eq!(next, AT_ONCE);
        held.insert(next, to);

        // Another package than the list names: this one fails, and no other.
        answer(held.remove(&1).unwrap(), b"nope");
        wait_and_drain();
        let came = |id: &str| current().unwrap().outcomes.into_iter().find(|o| o.plugin.as_deref() == Some(id)).map(|o| (o.ok, o.text));
        assert_eq!((came("p1"), came("p2")), (Some((false, text::HASH_FAILED.into())), Some((true, text::installed("P2", &v("0.1.0"))))));
        for (n, to) in held {
            answer(to, &package_of(n));
            wait_and_drain();
        }
        assert!(ways().is_empty() && !stepping() && !here("p1"));
        assert!((0..=AT_ONCE).filter(|n| *n != 1).all(|n| here(&format!("p{n}"))));
        assert_eq!(current().unwrap().outcomes.len(), AT_ONCE + 1);
        // The next round begins with nothing said.
        install(1);
        assert_eq!(current().unwrap().outcomes, []);
        answer(asked(&server).1, &package_of(1));
        wait_and_drain();
        assert!(here("p1"));
        over(&data);
    }

    /// 允许连接扩展商店 turned off: those on their way bring nothing, and those that wait are not asked for.
    #[test]
    fn the_store_turned_off_stops_them_all() {
        let (data, server) = listing("getting-off", AT_ONCE + 1);
        for n in 0..=AT_ONCE {
            install(n);
        }
        let held: Vec<_> = (0..AT_ONCE).map(|_| asked(&server)).collect();
        assert_eq!(store_switch_apply(false), Ok(false));
        assert_eq!(ways().len(), AT_ONCE);
        for (n, to) in held {
            answer(to, &package_of(n));
        }
        while !ways().is_empty() {
            wait_and_drain();
        }
        let now = current().unwrap();
        assert!(now.outcomes.len() == AT_ONCE + 1 && now.outcomes.iter().all(|o| !o.ok && o.text == text::DOWNLOAD_STOPPED));
        assert!((0..=AT_ONCE).all(|n| !here(&format!("p{n}"))));
        server.set_nonblocking(true).unwrap();
        assert!(server.accept().is_err(), "nothing more was asked for");
        over(&data);
    }

    /// The list may be fetched anew meanwhile. What it no longer names does not go in; nor is one that is on its way taken
    /// out, while another can be.
    #[test]
    fn only_what_the_list_in_hand_names_goes_in() {
        let (data, server) = listing("getting-list", 2);
        another("other");
        install(0);
        install(1);
        let held = [asked(&server), asked(&server)];
        with_live(|l| Arc::make_mut(&mut l.index.as_mut().unwrap().plugins).retain(|e| e.id != "p0"));
        assert_eq!(act(PluginsAct::Remove("p1".into())).line(), text::BUSY);
        act(PluginsAct::Remove("other".into()));
        assert!(!here("other"));
        for (n, to) in held {
            answer(to, &package_of(n));
            wait_and_drain();
        }
        assert!(!here("p0") && here("p1"));
        let said = with_live(|l| l.came_of("p0").map(|o| o.text.clone())).flatten();
        assert_eq!(said.as_deref(), Some(text::NOT_LISTED.s()));
        over(&data);
    }

    /// Beside 全部更新: a plug-in that is not among them comes meanwhile, one that is does not twice, and what came of each
    /// is said.
    #[test]
    fn one_is_asked_for_while_all_updates_come() {
        let (data, server) = listing("getting-together", 1);
        with_live(|l| {
            let bytes = package(&Manifest { version: "0.2.0".into(), ..manifest() });
            let url = format!("{}/p9", l.releases.as_ref().unwrap());
            let e = &mut Arc::make_mut(&mut l.index.as_mut().unwrap().plugins)[0];
            (e.url, e.size) = (url, bytes.len() as u64);
        });
        act(PluginsAct::UpdateAll);
        assert_eq!(act(PluginsAct::Install { id: "echo".into(), version: v("0.2.0") }).line(), text::BUSY);
        install(0);
        assert_eq!(ways(), [("echo".to_string(), false), ("p0".into(), false)]);
        let mut held: HashMap<usize, TcpStream> = [asked(&server), asked(&server)].into();
        answer(held.remove(&0).unwrap(), &package_of(0));
        wait_for(|| here("p0"));
        assert!(version_of("echo") == "0.1.0");
        answer(held.remove(&9).unwrap(), &package(&Manifest { version: "0.2.0".into(), ..manifest() }));
        wait_and_drain();
        assert_eq!(version_of("echo"), "0.2.0");
        let said: Vec<String> = current().unwrap().outcomes.into_iter().map(|o| o.text).collect();
        assert_eq!(said, [text::installed("P0", &v("0.1.0")), text::updated_all(&[("Echo".into(), v("0.2.0"))], &[], &[])]);
        over(&data);
    }

    /// The other way round: 全部更新 is over first, and what failed in it is still said when the others are in.
    #[test]
    fn what_came_of_all_updates_stays_while_others_come() {
        let (data, server) = listing("getting-after-together", 2);
        with_live(|l| {
            let url = format!("{}/p9", l.releases.as_ref().unwrap());
            Arc::make_mut(&mut l.index.as_mut().unwrap().plugins)[0].url = url;
        });
        act(PluginsAct::UpdateAll);
        install(0);
        install(1);
        let mut held: HashMap<usize, TcpStream> = (0..3).map(|_| asked(&server)).collect();
        answer(held.remove(&9).unwrap(), b"nope");
        wait_for(|| with_live(|l| l.together.under_way().is_none()).unwrap());
        let updates = text::updated_all(&[], &[("Echo".into(), text::HASH_FAILED.into())], &[]);
        let said = || current().unwrap().outcomes.into_iter().map(|o| (o.ok, o.text)).collect::<Vec<_>>();
        assert_eq!(said(), [(false, updates.clone())]);
        // One goes in and one fails.
        answer(held.remove(&0).unwrap(), &package_of(0));
        wait_for(|| here("p0"));
        answer(held.remove(&1).unwrap(), b"nope");
        wait_and_drain();
        assert_eq!(said(), [(false, updates), (true, text::installed("P0", &v("0.1.0"))), (false, text::HASH_FAILED.into())]);
        over(&data);
    }

    /// Those chosen on 快速设置 come side by side too.
    #[test]
    fn those_wanted_without_a_page_are_all_asked_for_at_once() {
        let (data, server) = listing("getting-wanted", 3);
        for n in 0..3 {
            act(PluginsAct::Want(format!("p{n}")));
        }
        let held: Vec<_> = (0..3).map(|_| asked(&server)).collect();
        assert_eq!(current().unwrap().wanted, ["p0", "p1", "p2"]);
        for (n, to) in held {
            answer(to, &package_of(n));
            wait_and_drain();
        }
        assert!(current().unwrap().wanted.is_empty() && (0..3).all(|n| here(&format!("p{n}"))));
        over(&data);
    }
}
