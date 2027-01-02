//! A plug-in from a folder or a zip of the person's own (`docs/08-plugins/store.md`, section 9): one they made, or a version
//! that is not in the store. The files are read on a thread, held to what a package of the store's is but for its listing and
//! its signature, and kept in memory while the page asks. What is put in place is what was asked about, whatever became of the
//! files meanwhile. Nothing of it needs the store, or the network.

use ft_plugin_core::manifest;
use ft_plugin_store::package::{Refusal, LIMITS};
use ft_plugin_store::zip;

use super::*;
use crate::centre::plugins::{HandedNow, OfferNow};

#[derive(Default)]
pub(super) struct Handed {
    /// How often something was handed over: what was read for an earlier time is dropped.
    number: u64,
    offer: Option<Offer>,
}

enum Offer {
    Whole { path: String, read: Box<Read>, picture: Option<Picture> },
    Refused { title: String, why: String },
}

/// A plug-in as its files have it, and the names of what beside them does not come along.
pub(super) type Read = (Package, Vec<String>);

impl Handed {
    /// What the pages ask, or say.
    pub(super) fn now(&self) -> Option<HandedNow> {
        Some(match self.offer.as_ref()? {
            Offer::Refused { title, why } => HandedNow::Refused { title: title.clone(), why: why.clone() },
            Offer::Whole { path, read, picture } => {
                let (package, left) = &**read;
                let p = &package.plugin;
                HandedNow::Offer(Box::new(OfferNow {
                    number: self.number,
                    path: path.clone(),
                    id: p.id.clone(),
                    name: name_of(p).to_string(),
                    version: p.version,
                    author: p.author.clone(),
                    size: package.size(),
                    background: p.background,
                    app: p.app.clone(),
                    picture: picture.clone(),
                    // Nobody put those of a hidden name there to come along, and the program's own are among them.
                    left: left.iter().filter(|n| !n.starts_with('.')).cloned().collect(),
                }))
            }
        })
    }

    fn refuse(&mut self, title: String, why: impl Into<String>) {
        self.offer = Some(Offer::Refused { title, why: why.into() });
    }

    /// Nothing is asked any more, and what is still being read is not either.
    pub(super) fn drop_it(&mut self) {
        self.number += 1;
        self.offer = None;
    }
}

/// The person handed these over: one folder, or one zip. It is read, and the page asks once it is here.
pub(super) fn take(paths: Vec<String>) {
    let begun = with_live(|l| {
        l.handed.drop_it();
        let path = match &paths[..] {
            [] => return None,
            [one] => one.clone(),
            _ => {
                l.handed.refuse(text::ONE_AT_A_TIME.to_string(), text::ONE_AT_A_TIME_NOTE);
                return None;
            }
        };
        if !l.record_known {
            l.handed.refuse(text::not_from_file(&called(&path)), text::RECORD_UNKNOWN);
            return None;
        }
        Some((path, l.handed.number, l.mailbox.clone(), l.cancel.clone(), l.hwnd))
    });
    let Some((path, number, mailbox, cancel, hwnd)) = begun.flatten() else { return };
    let name = called(&path);
    let work = move || {
        let result = read(Path::new(&path));
        deliver(&mailbox, &cancel, hwnd, Arrived::Handed(number, path, result.map(Box::new)));
    };
    if let Err(e) = std::thread::Builder::new().name("ft-plugins-handed".into()).spawn(work) {
        with_live(|l| l.handed.refuse(text::not_from_file(&name), text::own_unreadable(&name, &e.to_string())));
    }
}

/// They were read, or are no plug-in.
pub(super) fn came(number: u64, path: String, result: Result<Box<Read>, String>) {
    with_live(|l| {
        if l.handed.number != number {
            return;
        }
        match result {
            Ok(read) => {
                log(&format!("plugins: {} {} read from files of the person's own", read.0.plugin.id, read.0.plugin.version));
                let picture = read.0.plugin.icon.as_deref().and_then(|icon| read.0.file(icon)).and_then(Picture::from_sent);
                l.handed.offer = Some(Offer::Whole { path, read, picture });
            }
            Err(why) => {
                log("plugins: files of the person's own are no plug-in");
                l.handed.refuse(text::not_from_file(&called(&path)), why);
            }
        }
    });
}

/// The person said that the one the page asks about is to be installed.
pub(super) fn install(number: u64) {
    let asked = with_live(|l| {
        if l.handed.number != number || !matches!(l.handed.offer, Some(Offer::Whole { .. })) {
            return None;
        }
        let Some(Offer::Whole { read, .. }) = l.handed.offer.take() else { return None };
        let id = &read.0.plugin.id;
        let held = l.is_getting(id) || l.in_hand(id);
        Some((read, held))
    });
    let Some((read, held)) = asked.flatten() else { return };
    let (id, name) = (&read.0.plugin.id, name_of(&read.0.plugin).to_string());
    if held {
        with_live(|l| l.say_of(id, false, text::BUSY));
    } else {
        place_package(&read.0, &name, true);
    }
    // Said where it was asked: no row of the store need show this plug-in.
    with_live(|l| {
        if let Some(at) = l.outcomes.iter().position(|o| !o.ok && o.plugin.as_ref() == Some(id)) {
            let why = l.outcomes.remove(at).text;
            l.handed.refuse(text::not_from_file(&name), why);
        }
    });
}

/// What a file or a folder is called.
fn called(path: &str) -> String {
    Path::new(path).file_name().map_or_else(|| path.to_string(), |n| n.to_string_lossy().into_owned())
}

/// The plug-in at `path`, a folder or a zip. Else why there is none, for the page.
fn read(path: &Path) -> Result<Read, String> {
    let unreadable = |e: std::io::Error| text::own_unreadable(&called(&path.to_string_lossy()), &e.to_string());
    let refused = |r: Refusal| text::own_refused(&r);
    if std::fs::metadata(path).map_err(unreadable)?.is_dir() {
        let (files, left) = files_of(path).map_err(unreadable)?.map_err(refused)?;
        return package::of_files(files).map(|p| (p, left)).map_err(refused);
    }
    // Packed they are no larger than unpacked, but for the names.
    match bytes_of(path, LIMITS.total).map_err(unreadable)? {
        Some(bytes) => package::read_own(&bytes).map_err(refused),
        None => Err(refused(Refusal::Archive(zip::Refusal::TotalTooLarge))),
    }
}

/// The files of a plug-in's folder, and the names of what else is in it: of `dir`, or where that has no manifest, of the one
/// folder in it that does.
#[allow(clippy::type_complexity)]
fn files_of(dir: &Path) -> std::io::Result<Result<(Vec<zip::Entry>, Vec<String>), Refusal>> {
    let has = |dir: &Path| dir.join(manifest::FILE).is_file();
    let mut dir = dir.to_path_buf();
    if !has(&dir) {
        let mut within = std::fs::read_dir(&dir)?.filter_map(|e| Some(e.ok()?.path())).filter(|p| has(p));
        match (within.next(), within.next()) {
            (Some(one), None) => dir = one,
            _ => return Ok(Err(Refusal::NoManifest)),
        }
    }
    let (mut names, mut left) = (Vec::new(), Vec::new());
    for entry in std::fs::read_dir(&dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        // A link counts as what it leads to.
        if zip::is_plain_name(&name) && std::fs::metadata(entry.path())?.is_file() {
            names.push(name);
        } else {
            left.push(name);
        }
    }
    if names.len() > LIMITS.entries {
        return Ok(Err(Refusal::Archive(zip::Refusal::TooManyEntries)));
    }
    let mut room = LIMITS.total;
    let mut files = Vec::new();
    for name in names {
        let Some(data) = bytes_of(&dir.join(&name), LIMITS.entry.min(room))? else { return Ok(Err(Refusal::Archive(zip::Refusal::EntryTooLarge(name)))) };
        room -= data.len() as u64;
        files.push(zip::Entry { name, data });
    }
    Ok(Ok((files, left)))
}

/// The file whole; none when it is longer than `most`, of which no more than that is read.
fn bytes_of(path: &Path, most: u64) -> std::io::Result<Option<Vec<u8>>> {
    use std::io::Read as _;
    let mut bytes = Vec::new();
    std::fs::File::open(path)?.take(most + 1).read_to_end(&mut bytes)?;
    Ok((bytes.len() as u64 <= most).then_some(bytes))
}

#[cfg(test)]
mod tests {
    use super::super::auto::tests::{at_work, begin, over, version_of};
    use super::super::tests::{manifest, package, wait_and_drain};
    use super::*;
    use ft_plugin_core::manifest::Manifest;

    /// A folder of the person's own with these files in it.
    fn folder(data: &Path, name: &str, files: &[(&str, &[u8])]) -> String {
        let dir = data.join(name);
        for (file, bytes) in files {
            let at = dir.join(file);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(at, bytes).unwrap();
        }
        dir.to_string_lossy().into_owned()
    }

    /// What is in a good package of `m`.
    fn files(m: &Manifest) -> Vec<zip::Entry> {
        package::read(&package(m)).unwrap().files
    }

    fn of(files: &[zip::Entry]) -> Vec<(&str, &[u8])> {
        files.iter().map(|f| (f.name.as_str(), f.data.as_slice())).collect()
    }

    fn hand(path: &str) -> Option<HandedNow> {
        act(PluginsAct::Hand(vec![path.to_string()]));
        wait_and_drain();
        current().unwrap().handed
    }

    fn offered(path: &str) -> OfferNow {
        match hand(path) {
            Some(HandedNow::Offer(offer)) => *offer,
            other => panic!("{other:?}"),
        }
    }

    fn refused(path: &str) -> String {
        match hand(path) {
            Some(HandedNow::Refused { why, .. }) => why,
            other => panic!("{other:?}"),
        }
    }

    fn hand_made() -> bool {
        current().unwrap().installed.iter().find(|p| p.id == "echo").unwrap().hand_made
    }

    #[test]
    fn a_version_of_ones_own_stays_until_the_stores_is_asked_for() {
        let (data, asked) = begin("handed-over");
        act(PluginsAct::Keywords("echo".into(), Some(vec!["mine".into()])));
        act(PluginsAct::Refresh);
        wait_and_drain();
        let trial = Manifest { version: "0.3.0".into(), ..manifest() };
        let whole = files(&trial);
        let path = folder(&data, "trial", &[&of(&whole)[..], &[("src/main.rs", b"x"), (".git/HEAD", b"x")]].concat());
        asked();
        let offer = offered(&path);
        assert_eq!((offer.id.as_str(), offer.version.to_string().as_str(), offer.path.as_str()), ("echo", "0.3.0", path.as_str()));
        assert_eq!(offer.left, ["src"], "a hidden folder is not worth a word");
        assert_eq!(version_of("echo"), "0.1.0", "nothing is done before the answer");
        // What was asked about goes in, whatever became of the files.
        std::fs::remove_dir_all(&path).unwrap();
        let now = act(PluginsAct::TakeHanded(offer.number));
        assert_eq!((now.handed, version_of("echo").as_str()), (None, "0.3.0"));
        let p = now.installed.iter().find(|p| p.id == "echo").unwrap();
        assert!(p.hand_made && p.may_run && p.opens());
        assert_eq!(p.keywords, ["mine"]);
        assert!(now.outcomes.iter().all(|o| o.ok));
        // Nothing of that asked the store, and nothing of the store's goes over it unasked.
        assert!(asked().is_empty());
        assert_eq!(now.together, 0);
        // The same number again is no answer to anything.
        assert_eq!(act(PluginsAct::TakeHanded(offer.number)).outcomes, now.outcomes);
        // A start finds it as it is.
        rescan();
        assert!(hand_made() && current().unwrap().installed[0].may_run);
        // Back to the store's, though that is older.
        act(PluginsAct::Install { id: "echo".into(), version: Version::parse("0.2.0").unwrap() });
        wait_and_drain();
        assert_eq!((version_of("echo").as_str(), hand_made()), ("0.2.0", false));
        let now = current().unwrap();
        assert_eq!(now.installed[0].keywords, ["mine"]);
        assert!(!at_work());
        over(&data);
    }

    #[test]
    fn a_new_plug_in_comes_from_a_zip_of_its_folder_with_the_store_off() {
        let (data, asked) = begin("handed-new");
        store_switch_apply(false).unwrap();
        let mine = Manifest { id: "mine".into(), name: "Mine".into(), ..manifest() };
        let whole = files(&mine);
        let names: Vec<String> = whole.iter().map(|f| format!("mine/{}", f.name)).collect();
        let packed = zip::write(&names.iter().zip(&whole).map(|(n, f)| (n.as_str(), f.data.as_slice())).collect::<Vec<_>>(), true);
        let path = folder(&data, "zips", &[("mine.zip", &packed)]) + "/mine.zip";
        let offer = offered(&path);
        act(PluginsAct::TakeHanded(offer.number));
        assert_eq!(version_of("mine"), "0.1.0");
        assert!(asked().is_empty());
        over(&data);
    }

    #[test]
    fn what_is_no_plug_in_says_why() {
        let (data, _) = begin("handed-refused");
        let text_of = |r: Refusal| text::own_refused(&r);
        assert_eq!(refused(&folder(&data, "empty", &[("a.txt", b"x")])), text_of(Refusal::NoManifest));
        assert_eq!(refused(&(folder(&data, "file", &[("a.zip", b"no zip")]) + "/a.zip")), text_of(Refusal::Archive(zip::Refusal::NotZip)));
        let whole = files(&manifest());
        let bare: Vec<_> = of(&whole).into_iter().filter(|(n, _)| !n.ends_with(".exe")).collect();
        assert_eq!(refused(&folder(&data, "bare", &bare)), text_of(Refusal::NoEntry(manifest().entry)));
        let names: Vec<String> = (0..40).map(|n| format!("{n}.pdb")).collect();
        let many: Vec<_> = of(&whole).into_iter().chain(names.iter().map(|n| (n.as_str(), &b"x"[..]))).collect();
        assert_eq!(refused(&folder(&data, "many", &many)), text_of(Refusal::Archive(zip::Refusal::TooManyEntries)));
        assert!(refused(&data.join("nowhere").to_string_lossy()).contains("nowhere"));
        // Of two folders that are each a plug-in it cannot be told which is meant; one in a folder of its own is found.
        folder(&data, "pair/one", &of(&whole));
        assert_eq!(offered(&data.join("pair").to_string_lossy()).id, "echo");
        folder(&data, "pair/two", &of(&whole));
        assert_eq!(refused(&data.join("pair").to_string_lossy()), text_of(Refusal::NoManifest));
        let two = act(PluginsAct::Hand(vec!["a".into(), "b".into()])).handed;
        assert_eq!(two, Some(HandedNow::Refused { title: text::ONE_AT_A_TIME.into(), why: text::ONE_AT_A_TIME_NOTE.into() }));
        assert_eq!(act(PluginsAct::DropHanded).handed, None);
        assert_eq!(version_of("echo"), "0.1.0");
        over(&data);
    }

    /// The answer to one question is not taken for another's, and what is read for a question nobody asks any more is dropped.
    #[test]
    fn what_was_handed_over_last_counts() {
        let (data, _) = begin("handed-last");
        let of_version = |v: &str| folder(&data, v, &of(&files(&Manifest { version: v.into(), ..manifest() })));
        let first = offered(&of_version("0.3.0"));
        let second = offered(&of_version("0.4.0"));
        assert!(act(PluginsAct::TakeHanded(first.number)).handed.is_some());
        assert_eq!(version_of("echo"), "0.1.0");
        act(PluginsAct::Hand(vec![second.path.clone()]));
        leave();
        wait_and_drain();
        assert_eq!(current().unwrap().handed, None);
        // While the plug-in comes from the store, its files are left alone; the page says so where it asked.
        let offer = offered(&second.path);
        with_live(|l| l.job = Some(Job::Install { id: "echo".into(), name: "Echo".into() }));
        let now = act(PluginsAct::TakeHanded(offer.number));
        assert_eq!(now.handed, Some(HandedNow::Refused { title: text::not_from_file("Echo"), why: text::BUSY.into() }));
        assert_eq!((version_of("echo").as_str(), now.outcomes.len()), ("0.1.0", 0));
        over(&data);
    }
}
