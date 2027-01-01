//! 全部更新 on 我的扩展 (`docs/08-plugins/store.md`, section 5): the updates that need no answer of the person's own. Their
//! packages are fetched and checked side by side ([`Ahead`]); they are put in place one after another through the store's
//! own path, the smallest first. One that fails holds up no other, and what came of them all is said once, at the end.

use ft_plugin_store::auto::update_of;

use super::*;
use crate::app::renew;

/// How many packages come at once, each on a thread of its own; the step that installs one only waits for it.
const AT_ONCE: usize = 4;

type Fetched = Result<Box<Package>, String>;

/// The packages of all of them, fetched side by side, each until the step that installs it takes it.
pub(super) struct Ahead {
    releases: String,
    agent: String,
    /// What no thread has begun, and what is here.
    state: Mutex<(VecDeque<Entry>, HashMap<String, Fetched>)>,
    came: Condvar,
    /// The bytes that have come, and those of all packages: of one that failed, only what had come of it.
    here: AtomicU64,
    all: AtomicU64,
    stop: AtomicBool,
    /// No thread could start: each step fetches its own.
    alone: AtomicBool,
}

impl Ahead {
    fn state(&self) -> std::sync::MutexGuard<'_, (VecDeque<Entry>, HashMap<String, Fetched>)> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// How many bytes have come, of how many.
    fn bytes(&self) -> (u64, u64) {
        let all = self.all.load(Ordering::SeqCst);
        (self.here.load(Ordering::SeqCst).min(all), all)
    }

    fn fetch(&self, entry: &Entry) -> Fetched {
        let mine = AtomicU64::new(0);
        let count = |n: usize| {
            mine.fetch_add(n as u64, Ordering::SeqCst);
            self.here.fetch_add(n as u64, Ordering::SeqCst);
        };
        let get = |url: &str, limit: usize| counted_get(url, &self.agent, limit, &self.releases, &self.stop, &count);
        let result = fetch_package(&get, entry).map(Box::new);
        // The rest of one that failed is not waited for any more.
        self.all.fetch_sub(entry.size.saturating_sub(mine.load(Ordering::SeqCst)), Ordering::SeqCst);
        result
    }

    /// One of the threads: the next that nobody has begun, until there is none or they are stopped.
    fn work(&self) {
        while !self.stop.load(Ordering::SeqCst) {
            let Some(entry) = self.state().0.pop_front() else { return };
            let result = self.fetch(&entry);
            self.state().1.insert(entry.id, result);
            self.came.notify_all();
        }
    }

    /// The package of `entry`, on the thread of the step that installs it, once it is here.
    pub(super) fn take(&self, entry: &Entry) -> Fetched {
        if self.alone.load(Ordering::SeqCst) {
            return self.fetch(entry);
        }
        let mut state = self.state();
        loop {
            if let Some(result) = state.1.remove(&entry.id) {
                return result;
            }
            if self.stop.load(Ordering::SeqCst) {
                return Err(text::DOWNLOAD_FAILED.to_string());
            }
            state = self.came.wait_timeout(state, Duration::from_millis(200)).unwrap_or_else(|e| e.into_inner()).0;
        }
    }
}

#[derive(Default)]
pub(super) struct Together {
    ahead: Option<Arc<Ahead>>,
    /// Those of the batches before too, until they have ended.
    threads: Vec<JoinHandle<()>>,
    /// Still to be put in place, as the list had them when the button was pressed.
    left: VecDeque<Entry>,
    now: Option<Entry>,
    /// 允许连接扩展商店 was turned off: none after the one under way.
    stopped: bool,
    /// How many there were.
    of: usize,
    done: Vec<(String, Version)>,
    /// By name, with why.
    failed: Vec<(String, String)>,
    /// The names of those an update waits for that is confirmed on its own.
    apart: Vec<String>,
    /// All of them have been, and [`super::super::renew`] is still to hear what came of it.
    ended: Option<Ended>,
}

struct Ended {
    done: Vec<(String, Version)>,
    /// How many have come, of all their packages: not those of one that was passed over before it was fetched.
    bytes: u64,
    /// What is said of those that failed.
    failed: Option<String>,
}

impl Together {
    /// Where plug-in `id`, being fetched, stands among them: the how-manieth of how many.
    pub(super) fn place(&self, id: &str) -> Option<(usize, usize)> {
        self.now.as_ref().filter(|e| e.id == id).and_then(|_| self.at())
    }

    /// The one under way: the how-manieth of how many.
    fn at(&self) -> Option<(usize, usize)> {
        (self.of > 0).then(|| (self.of - self.left.len(), self.of))
    }

    /// How many they are, and how much of all their packages is here.
    pub(super) fn under_way(&self) -> Option<renew::Plugins> {
        let ahead = self.ahead.as_ref().filter(|_| self.of > 0)?;
        let (here, all) = ahead.bytes();
        Some(renew::Plugins { count: self.of, here, all })
    }

    /// Where the package of `entry` comes from, when it is the one of them whose turn it is.
    pub(super) fn ahead(&self, entry: &Entry) -> Option<Arc<Ahead>> {
        self.ahead.clone().filter(|_| self.now.as_ref() == Some(entry))
    }

    /// Whether plug-in `id` is one of those still to be put in place.
    pub(super) fn has(&self, id: &str) -> bool {
        self.now.iter().chain(&self.left).any(|e| e.id == id)
    }

    /// Those whose turn is still to come, as the pages show them.
    pub(super) fn waiting(&self) -> impl Iterator<Item = GettingNow> + '_ {
        self.left.iter().map(|e| GettingNow { id: e.id.clone(), line: text::waiting(e.shown_name()), waits: true, part: None })
    }

    /// 允许连接扩展商店 was turned off, or the program ends.
    pub(super) fn stop(&mut self) {
        self.stopped = true;
        self.fetch_no_more();
    }

    fn fetch_no_more(&self) {
        if let Some(ahead) = &self.ahead {
            ahead.stop.store(true, Ordering::SeqCst);
        }
    }

    /// The threads that have not ended, for what comes after this batch to keep.
    fn still_run(&mut self) -> Vec<JoinHandle<()>> {
        self.workers().into_iter().filter(|w| !w.is_finished()).collect()
    }

    /// The threads, for the exit to wait for.
    pub(super) fn workers(&mut self) -> Vec<JoinHandle<()>> {
        std::mem::take(&mut self.threads)
    }

    /// Has the packages of `left` fetched.
    fn fetch_all(&mut self, releases: String, agent: String) {
        let ahead = Arc::new(Ahead {
            releases,
            agent,
            state: Mutex::new((self.left.clone(), HashMap::new())),
            came: Condvar::new(),
            here: AtomicU64::new(0),
            all: AtomicU64::new(self.left.iter().map(|e| e.size).sum()),
            stop: AtomicBool::new(false),
            alone: AtomicBool::new(false),
        });
        let mut started = 0;
        for _ in 0..self.left.len().min(AT_ONCE) {
            let of = ahead.clone();
            match std::thread::Builder::new().name("ft-plugins-ahead".into()).spawn(move || of.work()) {
                Ok(thread) => {
                    started += 1;
                    self.threads.push(thread);
                }
                Err(e) => log(&format!("plugins: a thread for packages could not start ({e})")),
            }
        }
        ahead.alone.store(started == 0, Ordering::SeqCst);
        self.ahead = Some(ahead);
    }
}

/// What 全部更新 brings in: what 自动更新扩展 would, so not a folder put there by hand, nor a version that starts to run
/// all the time, nor one the person asked for by itself.
pub(super) fn updates(l: &Live) -> Vec<&Entry> {
    let entries = l.index.as_ref().map_or(&[][..], |i| &i.plugins);
    l.found.iter().filter(|f| !l.is_getting(&f.id)).filter_map(|f| update_of(f, &l.record, entries)).collect()
}

/// 全部更新 pressed; or a button that named `only` these.
pub(super) fn start(only: Option<&[(String, Version)]>) {
    // As the folders are now.
    rescan();
    with_live(|l| {
        if let Err(why) = may_connect(l) {
            return l.say(why);
        }
        let all: Vec<Entry> = updates(l).into_iter().cloned().collect();
        let mut left: Vec<Entry> = all.iter().filter(|e| only.is_none_or(|o| o.iter().any(|(id, v)| *id == e.id && *v == e.version))).cloned().collect();
        // Most often in the order they come, so that none waits here for a larger one.
        left.sort_by_key(|e| e.size);
        let left = VecDeque::from(left);
        let (loaded, broken) = installed_now(l);
        let waiting = loaded.into_iter().filter_map(|p| p.update).chain(broken.into_iter().filter(|b| b.outdated).filter_map(|b| b.entry).filter(Entry::runnable));
        let apart: Vec<String> = waiting.filter(|e| !all.contains(e) && !l.is_getting(&e.id)).map(|e| e.shown_name().to_string()).collect();
        if left.is_empty() {
            // The page showed one, whose folder has gone or changed since.
            return l.say(ft_common::lang::sentences([text::CHANGED_MEANWHILE.s(), &text::updated_all(&[], &[], &apart)]));
        }
        // Named by the button, and gone or changed since: said at the end, as with one that goes later.
        let gone = only.unwrap_or_default().iter().filter(|(id, v)| !left.iter().any(|e| e.id == *id && e.version == *v));
        let name = |id: &str| l.index.as_ref().and_then(|i| i.plugins.iter().find(|e| e.id == id)).map_or_else(|| id.to_string(), |e| e.shown_name().to_string());
        let failed = gone.map(|(id, _)| (name(id), text::CHANGED_MEANWHILE.into())).collect();
        l.unsaid(None);
        renew::ring_gone();
        l.together = Together { of: left.len(), left, apart, failed, threads: l.together.still_run(), ..Together::default() };
        if let Some(releases) = l.releases.clone() {
            l.together.fetch_all(releases, l.user_agent.clone());
        }
    });
    go_on();
}

/// During a batch, check the folder on disk again after the fetch. A replacement may even carry the same mark.
pub(super) fn still_wanted(l: &Live, id: &str) -> bool {
    let Some(entry) = &l.together.now else { return true };
    entry.id == id && install::look(&StdFs, &l.plugins_dir, id).is_some_and(|f| update_of(&f, &l.record, std::slice::from_ref(entry)).is_some())
}

/// Once no step is under way: the next of them, or what came of them all.
pub(super) fn go_on() {
    if with_live(|l| l.job.is_none() && l.together.of > 0).unwrap_or(false) {
        // Also after a package that never came, which leaves the folders unread.
        rescan();
    }
    while let Some((id, version)) = with_live(next).flatten() {
        start_install(&id, version);
    }
    if let Some(all) = with_live(|l| l.together.ended.take()).flatten() {
        renew::plugins_came(&all.done, all.bytes, all.failed.as_deref());
    }
}

fn next(l: &mut Live) -> Option<(String, Version)> {
    if l.job.is_some() || l.together.of == 0 {
        return None;
    }
    if let Some(e) = l.together.now.take() {
        // By what its own step came to: its folder may hold that version from elsewhere. It is said at the end.
        let step = l.came_of(&e.id).cloned();
        l.outcomes.retain(|o| Some(o) != step.as_ref());
        match step {
            Some(o) if o.ok => l.together.done.push((e.shown_name().to_string(), e.version)),
            o => l.together.failed.push((e.shown_name().to_string(), o.map(|o| o.text).unwrap_or_default())),
        }
    }
    while let Some(e) = l.together.left.pop_front() {
        let why = if l.together.stopped {
            text::DOWNLOAD_STOPPED
        } else if l.found.iter().find(|f| f.id == e.id).and_then(|f| update_of(f, &l.record, std::slice::from_ref(&e))).is_none() {
            text::CHANGED_MEANWHILE
        } else {
            let step = (e.id.clone(), e.version);
            l.together.now = Some(e);
            return Some(step);
        };
        l.together.failed.push((e.shown_name().to_string(), why.into()));
    }
    let mut all = std::mem::take(&mut l.together);
    // Packages may still be on their way for those that were passed over: nobody waits for them now.
    all.fetch_no_more();
    l.together.threads = all.still_run();
    // Beside what came of those the person asked for meanwhile.
    l.outcomes.retain(|o| o.plugin.is_some());
    l.outcomes.push(LastStep { plugin: None, ok: all.failed.is_empty(), text: text::updated_all(&all.done, &all.failed, &all.apart) });
    let failed = (!all.failed.is_empty()).then(|| text::updated_all(&[], &all.failed, &[]));
    l.together.ended = Some(Ended { done: all.done, bytes: all.ahead.as_ref().map_or(0, |a| a.bytes().0), failed });
    None
}

#[cfg(test)]
mod tests {
    use super::super::auto::tests::{another, at_work, begin, line, over, version_of};
    use super::super::tests::{manifest, package, wait_and_drain};
    use super::*;
    use ft_plugin_core::manifest::Manifest;

    /// `echo` 0.1.0 with 0.2.0 in the list, and `before` ahead of it, whose package in the list is not its own.
    fn two(name: &str) -> (PathBuf, impl Fn() -> Vec<String>) {
        let (data, asked) = begin(name);
        act(PluginsAct::Refresh);
        wait_and_drain();
        another("before");
        asked();
        (data, asked)
    }

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    #[test]
    fn they_go_in_one_after_another_and_one_that_fails_holds_up_no_other() {
        let (data, asked) = two("together");
        assert_eq!(current().unwrap().together, 2);
        let now = act(PluginsAct::UpdateAll);
        assert_eq!((now.getting[0].id.as_str(), now.busy), ("before", Some(text::downloading_of("Echo", 1, 2))));
        // The pages left meanwhile stop nothing.
        leave();
        wait_and_drain();
        let now = current().unwrap();
        assert_eq!((now.getting[0].id.as_str(), now.busy), ("echo", Some(text::downloading_of("Echo", 2, 2))));
        assert_eq!(now.outcomes, [], "what came of them is said at the end");
        wait_and_drain();
        assert_eq!((version_of("before").as_str(), version_of("echo").as_str(), at_work(), asked().len()), ("0.1.0", "0.2.0", false, 2));
        let now = current().unwrap();
        let said = &now.outcomes[0];
        assert!(!said.ok && said.plugin.is_none() && said.text.starts_with("已更新：「Echo」0.2.0。「Echo」没有更新："), "{}", said.text);
        assert_eq!(now.together, 1, "the one that failed may be tried again");
        over(&data);
    }

    #[test]
    fn a_press_in_the_input_windows_bar_is_told_there_once_they_are_in() {
        let (data, asked) = begin("together-bar");
        act(PluginsAct::Refresh);
        assert_eq!((offered().len(), stepping()), (0, true), "not while a step is under way");
        wait_and_drain();
        assert_eq!((offered().len(), under_way(), stepping()), (1, None, false));
        let asks = renew::asks();
        renew::pressed(asks);
        renew::pressed(asks);
        assert_eq!((offered().len(), under_way().map(|p| p.count)), (0, Some(1)));
        assert_eq!(renew::told(true, Instant::now()), None, "not before it is in");
        wait_and_drain();
        assert_eq!((version_of("echo").as_str(), offered().len(), under_way(), asked().len()), ("0.2.0", 0, None, 3));
        assert_eq!(renew::told(true, Instant::now()).map(|(says, _)| says).as_deref(), Some("「Echo」已更新到 0.2.0"));
        assert_eq!(renew::told(true, Instant::now() + Duration::from_secs(60)), None, "and not for long: nothing of it is left to the next test on this thread");
        over(&data);
    }

    /// The server answers none before all are asked for, and no step has asked for its own by then: one after another they
    /// would never come. Two are the least that can come together.
    #[test]
    fn the_packages_are_fetched_side_by_side() {
        for many in [2, AT_ONCE] {
            side_by_side(many);
        }
    }

    fn side_by_side(many: usize) {
        use std::io::{BufRead, BufReader, Write};
        let (data, _) = begin("together-ahead");
        act(PluginsAct::Refresh);
        wait_and_drain();
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let releases = format!("http://127.0.0.1:{}/r", server.local_addr().unwrap().port());
        let one = with_live(|l| l.index.as_ref().unwrap().plugins[0].clone()).unwrap();
        let left: VecDeque<Entry> = (0..many).map(|n| Entry { id: format!("p{n}"), url: format!("{releases}/p{n}"), size: 4, ..one.clone() }).collect();
        let (tell, all_asked) = std::sync::mpsc::channel();
        let answers = std::thread::spawn(move || {
            let all: Vec<_> = (0..many)
                .map(|_| {
                    let mut stream = BufReader::new(server.accept().unwrap().0);
                    let mut line = String::new();
                    while stream.read_line(&mut line).unwrap() > 2 {
                        line.clear();
                    }
                    stream.into_inner()
                })
                .collect();
            tell.send(()).unwrap();
            for mut stream in all {
                stream.write_all(b"HTTP/1.1 200 X\r\nContent-Length: 4\r\nConnection: close\r\n\r\nnope").unwrap();
            }
        });
        let mut all = Together { of: left.len(), left: left.clone(), ..Together::default() };
        all.fetch_all(releases, "FinalTools/0.0.0-test".into());
        assert_eq!(all.under_way().map(|p| (p.count, p.all)), Some((many, 4 * many as u64)));
        all_asked.recv_timeout(Duration::from_secs(20)).expect("all of them are on their way together");
        for entry in &left {
            all.now = Some(entry.clone());
            // Checked as ever: these are not the files the index names.
            assert_eq!(all.ahead(entry).unwrap().take(entry).err().as_deref(), Some(text::HASH_FAILED.s()));
            assert!(all.ahead(&Entry { size: 5, ..entry.clone() }).is_none(), "only the one whose turn it is");
        }
        answers.join().unwrap();
        assert_eq!(all.under_way().map(|p| p.here), Some(4 * many as u64));
        all.stop();
        all.workers().into_iter().for_each(|w| w.join().unwrap());
        over(&data);
    }

    /// Their folders are gone, so none is put in place: what is on its way then stops, and the rest is not asked for.
    #[test]
    fn nothing_is_fetched_once_they_are_over() {
        let (data, _) = begin("together-over");
        act(PluginsAct::Refresh);
        wait_and_drain();
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let releases = format!("http://127.0.0.1:{}/r", server.local_addr().unwrap().port());
        let one = with_live(|l| l.index.as_ref().unwrap().plugins[0].clone()).unwrap();
        let left: VecDeque<Entry> = (0..AT_ONCE + 2).map(|n| Entry { id: format!("p{n}"), url: format!("{releases}/p{n}"), size: 4, ..one.clone() }).collect();
        let mut all = Together { of: left.len(), left, ..Together::default() };
        all.fetch_all(releases, "FinalTools/0.0.0-test".into());
        // Each of the threads waits for an answer that does not come.
        let held: Vec<_> = (0..AT_ONCE).map(|_| server.accept().unwrap().0).collect();
        let ahead = all.ahead.clone().unwrap();
        with_live(|l| {
            l.together = all;
            assert!(next(l).is_none());
            assert_eq!(l.together.ended.as_ref().map(|e| e.bytes), Some(0), "nothing came, whatever was still to come");
        });
        go_on();
        assert!(!at_work() && under_way().is_none() && ahead.stop.load(Ordering::SeqCst));
        let threads = with_live(|l| l.together.workers()).unwrap();
        assert_eq!(threads.len(), AT_ONCE, "the exit still waits for them");
        drop(held);
        threads.into_iter().for_each(|w| w.join().unwrap());
        assert_eq!(ahead.state().0.len(), 2, "those nobody had begun are left");
        assert_eq!(ahead.bytes(), (0, 8), "one that failed counts with what had come of it: nothing");
        over(&data);
    }

    #[test]
    fn those_that_were_named_go_in_and_no_other() {
        let (data, asked) = two("together-named");
        let all = offered();
        assert_eq!(all.len(), 2);
        update_these(&[("echo".into(), v("0.2.0")), ("before".into(), v("0.0.9"))]);
        wait_and_drain();
        assert_eq!((version_of("echo").as_str(), version_of("before").as_str(), at_work(), asked().len()), ("0.2.0", "0.1.0", false, 1));
        let changed = [("Echo".into(), text::CHANGED_MEANWHILE.into())];
        assert_eq!(line(), text::updated_all(&[("Echo".into(), v("0.2.0"))], &changed, &[]), "the version of the other that was named is not there");
        over(&data);
    }

    #[test]
    fn a_press_on_the_page_is_not_told_in_the_input_window() {
        let (data, _) = begin("together-page");
        act(PluginsAct::Refresh);
        wait_and_drain();
        act(PluginsAct::UpdateAll);
        wait_and_drain();
        assert_eq!(version_of("echo"), "0.2.0");
        assert_eq!(renew::told(true, Instant::now()), None);
        over(&data);
    }

    #[test]
    fn one_that_starts_to_run_all_the_time_and_one_made_by_hand_are_left_and_said() {
        let (data, asked) = two("together-apart");
        with_live(|l| {
            let list = Arc::make_mut(&mut l.index.as_mut().unwrap().plugins);
            list.iter_mut().find(|e| e.id == "before").unwrap().background = true;
        });
        another("hand");
        with_live(|l| {
            l.record.plugins.get_mut("hand").unwrap().placed = None;
            Arc::make_mut(&mut l.index.as_mut().unwrap().plugins).iter_mut().find(|e| e.id == "hand").unwrap().name = "Hand".into();
        });
        assert_eq!((current().unwrap().updates(), current().unwrap().together), (3, 1));
        act(PluginsAct::UpdateAll);
        wait_and_drain();
        assert_eq!((version_of("echo").as_str(), version_of("before").as_str(), version_of("hand").as_str(), at_work(), asked().len()), ("0.2.0", "0.1.0", "0.1.0", false, 1));
        assert_eq!(line(), text::updated_all(&[("Echo".into(), v("0.2.0"))], &[], &["Echo".into(), "Hand".into()]));
        assert!(current().unwrap().outcomes[0].ok);
        over(&data);
    }

    #[test]
    fn the_store_turned_off_stops_the_rest() {
        let (data, asked) = two("together-off");
        with_live(|l| Arc::make_mut(&mut l.index.as_mut().unwrap().plugins).iter_mut().find(|e| e.id == "before").unwrap().name = "Before".into());
        act(PluginsAct::UpdateAll);
        let set = |allowed| switches_apply(settings::general::StoreSwitches { allowed, auto_update: true }).unwrap();
        set(false);
        // On again before the step has ended: they stay stopped.
        set(true);
        assert_eq!(current().unwrap().busy, Some(text::downloading_of("Before", 1, 2)), "still the first of two");
        // Put there from elsewhere, the version it was to come to is not what this brought in.
        install_package(&package::read(&package(&Manifest { id: "before".into(), version: "0.2.0".into(), ..manifest() })).unwrap(), "Before");
        wait_and_drain();
        assert_eq!((version_of("before").as_str(), version_of("echo").as_str(), at_work()), ("0.2.0", "0.1.0", false));
        assert!(asked().len() <= 2, "both may have been on their way");
        assert_eq!(line(), text::updated_all(&[], &[("Before".into(), text::DOWNLOAD_STOPPED.into()), ("Echo".into(), text::DOWNLOAD_STOPPED.into())], &[]));
        assert!(!current().unwrap().outcomes[0].ok);
        over(&data);
    }

    #[test]
    fn one_whose_folder_goes_meanwhile_is_not_brought_back_and_is_said() {
        let (data, asked) = two("together-gone");
        act(PluginsAct::UpdateAll);
        std::fs::remove_dir_all(data.join("plugins").join("echo")).unwrap();
        wait_and_drain();
        assert!(!at_work());
        assert!(asked().len() <= 2, "its package may have been on its way, and is not put in place");
        assert!(!data.join("plugins").join("echo").exists());
        let said = current().unwrap().outcomes.remove(0);
        assert!(!said.ok && said.text.ends_with(&text::updated_all(&[], &[("Echo".into(), text::CHANGED_MEANWHILE.into())], &[])), "{}", said.text);
        over(&data);
    }

    #[test]
    fn the_folder_being_fetched_must_still_be_the_one_to_update() {
        for change in ["gone", "copy", "newer"] {
            let (data, _) = begin(&format!("together-fetch-{change}"));
            act(PluginsAct::Refresh);
            wait_and_drain();
            assert_eq!(act(PluginsAct::UpdateAll).getting[0].id, "echo");
            let dir = data.join("plugins").join("echo");
            let old = data.join("old");
            if change == "newer" {
                let newer = Manifest { version: "0.3.0".into(), ..manifest() };
                std::fs::write(dir.join("plugin.json"), serde_json::to_vec(&newer).unwrap()).unwrap();
            } else {
                std::fs::rename(&dir, &old).unwrap();
                if change == "copy" {
                    std::fs::create_dir(&dir).unwrap();
                    for file in std::fs::read_dir(&old).unwrap() {
                        let file = file.unwrap();
                        std::fs::copy(file.path(), dir.join(file.file_name())).unwrap();
                    }
                }
            }
            wait_and_drain();
            assert_eq!(line(), text::updated_all(&[], &[("Echo".into(), text::CHANGED_MEANWHILE.into())], &[]), "{change}");
            match change {
                "gone" => assert!(!dir.exists()),
                "copy" => assert_eq!(version_of("echo"), "0.1.0"),
                _ => assert_eq!(version_of("echo"), "0.3.0"),
            }
            over(&data);
        }
    }

    #[test]
    fn with_nothing_left_to_bring_in_it_says_so() {
        let (data, asked) = two("together-none");
        with_live(|l| Arc::make_mut(&mut l.index.as_mut().unwrap().plugins).iter_mut().find(|e| e.id == "before").unwrap().background = true);
        assert_eq!(current().unwrap().together, 1);
        std::fs::remove_dir_all(data.join("plugins").join("echo")).unwrap();
        act(PluginsAct::UpdateAll);
        assert_eq!((at_work(), asked().len()), (false, 0));
        assert_eq!(line(), format!("{}{}", text::CHANGED_MEANWHILE, text::updated_all(&[], &[], &["Echo".into()])));
        over(&data);
    }

    #[test]
    fn pressed_during_another_step_it_says_to_wait() {
        let (data, _) = two("together-busy");
        act(PluginsAct::Refresh);
        act(PluginsAct::UpdateAll);
        assert_eq!(line(), text::BUSY);
        wait_and_drain();
        assert!(!at_work(), "and does not begin by itself afterwards");
        over(&data);
    }
}
