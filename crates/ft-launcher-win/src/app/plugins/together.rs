//! 全部更新 on 我的插件 (`docs/08-plugins/store.md`, section 5): the updates that need no answer of the person's own, one
//! after another through the store's own checked path. One that fails holds up no other, and what came of them all is
//! said once, at the end.

use ft_plugin_store::auto::update_of;

use super::*;

#[derive(Default)]
pub(super) struct Together {
    /// Still to be fetched, as the list had them when the button was pressed.
    left: VecDeque<Entry>,
    now: Option<Entry>,
    /// 允许连接插件商店 was turned off: none after the one under way.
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
    /// What is said of those that failed.
    failed: Option<String>,
}

impl Together {
    /// Where plug-in `id`, being fetched, stands among them: the how-manieth of how many.
    pub(super) fn place(&self, id: &str) -> Option<(usize, usize)> {
        self.now.as_ref().filter(|e| e.id == id).and_then(|_| self.at())
    }

    /// The one under way: the how-manieth of how many.
    pub(super) fn at(&self) -> Option<(usize, usize)> {
        (self.of > 0).then(|| (self.of - self.left.len(), self.of))
    }

    /// 允许连接插件商店 was turned off.
    pub(super) fn stop(&mut self) {
        self.stopped = true;
    }
}

/// What 全部更新 brings in: what 自动更新插件 would, so not a folder put there by hand, nor a version that starts to run
/// all the time.
pub(super) fn updates(l: &Live) -> Vec<&Entry> {
    let entries = l.index.as_ref().map_or(&[][..], |i| &i.plugins);
    l.found.iter().filter_map(|f| update_of(f, &l.record, entries)).collect()
}

/// 全部更新 pressed.
pub(super) fn start() {
    // As the folders are now.
    rescan();
    with_live(|l| {
        if let Err(why) = may_connect(l) {
            return l.say(why);
        }
        let left: VecDeque<Entry> = updates(l).into_iter().cloned().collect();
        let (loaded, broken) = installed_now(l);
        let waiting = loaded.into_iter().filter_map(|p| p.update).chain(broken.into_iter().filter(|b| b.outdated).filter_map(|b| b.entry).filter(Entry::runnable));
        let apart: Vec<String> = waiting.filter(|e| !left.contains(e)).map(|e| e.name).collect();
        if left.is_empty() {
            // The page showed one, whose folder has gone or changed since.
            return l.say(ft_common::lang::sentences([text::CHANGED_MEANWHILE.s(), &text::updated_all(&[], &[], &apart)]));
        }
        l.outcome = None;
        l.together = Together { of: left.len(), left, apart, ..Together::default() };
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
        crate::app::renew::plugins_came(&all.done, all.failed.as_deref());
    }
}

fn next(l: &mut Live) -> Option<(String, Version)> {
    if l.job.is_some() || l.together.of == 0 {
        return None;
    }
    if let Some(e) = l.together.now.take() {
        // By what its own step came to: its folder may hold that version from elsewhere.
        if l.outcome.as_ref().is_some_and(|o| o.ok && o.plugin.as_ref() == Some(&e.id)) {
            l.together.done.push((e.name, e.version));
        } else {
            let why = l.said();
            l.together.failed.push((e.name, why));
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
        l.together.failed.push((e.name, why.into()));
    }
    let all = std::mem::take(&mut l.together);
    l.outcome = Some(LastStep { plugin: None, ok: all.failed.is_empty(), text: text::updated_all(&all.done, &all.failed, &all.apart) });
    let failed = (!all.failed.is_empty()).then(|| text::updated_all(&[], &all.failed, &[]));
    l.together.ended = Some(Ended { done: all.done, failed });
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
        assert_eq!((now.busy_plugin.as_deref(), now.busy), (Some("before"), Some(text::downloading_of("Echo", 1, 2))));
        // The pages left meanwhile stop nothing.
        leave();
        wait_and_drain();
        let now = current().unwrap();
        assert_eq!((now.busy_plugin.as_deref(), now.busy), (Some("echo"), Some(text::downloading_of("Echo", 2, 2))));
        assert_eq!(now.outcome, None, "what came of them is said at the end");
        wait_and_drain();
        assert_eq!((version_of("before").as_str(), version_of("echo").as_str(), at_work(), asked().len()), ("0.1.0", "0.2.0", false, 2));
        let now = current().unwrap();
        let said = now.outcome.unwrap();
        assert!(!said.ok && said.plugin.is_none() && said.text.starts_with("已更新：「Echo」0.2.0。「Echo」没有更新："), "{}", said.text);
        assert_eq!(now.together, 1, "the one that failed may be tried again");
        over(&data);
    }

    #[test]
    fn a_press_in_the_input_windows_bar_is_told_there_once_they_are_in() {
        use crate::app::renew;
        let (data, asked) = begin("together-bar");
        act(PluginsAct::Refresh);
        assert_eq!(offered(), 0, "not while a step is under way");
        wait_and_drain();
        assert_eq!((offered(), under_way()), (1, None));
        renew::pressed();
        renew::pressed();
        assert_eq!((offered(), under_way()), (0, Some((1, 1))));
        assert_eq!(renew::told(true, Instant::now()), None, "not before it is in");
        wait_and_drain();
        assert_eq!((version_of("echo").as_str(), offered(), under_way(), asked().len()), ("0.2.0", 0, None, 3));
        assert_eq!(renew::told(true, Instant::now()).map(|(says, _)| says).as_deref(), Some("「Echo」已更新到 0.2.0"));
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
        assert_eq!(crate::app::renew::told(true, Instant::now()), None);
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
        assert!(current().unwrap().outcome.unwrap().ok);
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
        assert!(asked().len() <= 1);
        assert_eq!(line(), text::updated_all(&[], &[("Before".into(), text::DOWNLOAD_STOPPED.into()), ("Echo".into(), text::DOWNLOAD_STOPPED.into())], &[]));
        assert!(!current().unwrap().outcome.unwrap().ok);
        over(&data);
    }

    #[test]
    fn one_whose_folder_goes_meanwhile_is_not_brought_back_and_is_said() {
        let (data, asked) = two("together-gone");
        act(PluginsAct::UpdateAll);
        std::fs::remove_dir_all(data.join("plugins").join("echo")).unwrap();
        wait_and_drain();
        assert_eq!((at_work(), asked().len()), (false, 1), "nothing fetched for it");
        assert!(!data.join("plugins").join("echo").exists());
        let said = current().unwrap().outcome.unwrap();
        assert!(!said.ok && said.text.ends_with(&text::updated_all(&[], &[("Echo".into(), text::CHANGED_MEANWHILE.into())], &[])), "{}", said.text);
        over(&data);
    }

    #[test]
    fn the_folder_being_fetched_must_still_be_the_one_to_update() {
        for change in ["gone", "copy", "newer"] {
            let (data, _) = begin(&format!("together-fetch-{change}"));
            act(PluginsAct::Refresh);
            wait_and_drain();
            assert_eq!(act(PluginsAct::UpdateAll).busy_plugin.as_deref(), Some("echo"));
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
