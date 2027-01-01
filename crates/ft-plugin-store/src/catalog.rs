//! The index and the installed plug-ins put together: what the store page lists for a search, what each row's
//! mark says, and which installed plug-in the index has a newer version of.

use ft_common::han::simplify;
use ft_common::text::Query;
use ft_plugin_core::manifest::{App, Plugin};
use ft_plugin_core::version::Version;

use crate::index::Entry;
use crate::news::News;

/// Where a listed plug-in stands against what is installed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Standing {
    /// Not installed; this build can install it.
    Available,
    /// Not installed, and built for a later host API than this build's.
    NeedsNewerHost,
    /// Not installed, and built for an earlier one: its author has not brought it over yet.
    NotUpdated,
    /// Installed at the index's version (or a newer one).
    Installed(Version),
    /// Installed at an older version than the index offers.
    Updatable { installed: Version },
    /// Its folder is there and does not load, so it has no version; this build can install the entry over it.
    Broken,
}

/// One row of the store page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listing<'a> {
    pub entry: &'a Entry,
    pub standing: Standing,
}

/// Whether a single entry matches. For a whole index, use [`prepare_search`] once.
pub fn found(entry: &Entry, query: &str) -> bool {
    prepare_search(query)(entry)
}

/// Normalize and parse the search once for all entries. An empty query matches every entry.
pub fn prepare_search(query: &str) -> impl Fn(&Entry) -> bool {
    let needle = simplify(query.trim()).to_lowercase();
    let parsed = Query::parse(&needle);
    move |entry| parsed.as_ref().is_none_or(|q| matches(entry, q, &needle))
}

/// Short names and inferred terms use launcher matching. Keep prose searches linear.
fn matches(entry: &Entry, q: &Query, needle: &str) -> bool {
    use ft_common::{
        concepts::{plugin_phrases, plugin_synonyms},
        matcher::Matcher,
        name::IndexedName,
    };

    let mut matcher = Matcher::new();
    let mut hit = |s: &str| matcher.match_name(q, &IndexedName::new(&simplify(s))).is_some();
    if hit(&entry.id)
        || hit(&entry.name)
        || entry.en.as_ref().is_some_and(|en| hit(&en.name) || en.description.to_lowercase().contains(needle))
        || entry.keywords.iter().any(|k| hit(k))
        || simplify(&entry.author).to_lowercase().contains(needle)
        || simplify(&entry.description).to_lowercase().contains(needle)
        || entry.page.as_ref().is_some_and(|p| {
            let en = p.en.iter().flat_map(|en| std::iter::once(&en.summary).chain(&en.features));
            let news = p.news.iter().flat_map(News::texts);
            std::iter::once(&p.summary).chain(&p.features).chain(en).map(String::as_str).chain(news).any(|l| simplify(l).to_lowercase().contains(needle))
        })
    {
        return true;
    }
    let terms = plugin_synonyms(&entry.id, &entry.name, &entry.keywords, &entry.description);
    terms.iter().chain(&plugin_phrases(&terms)).any(|term| hit(term))
}

/// Where `entry` stands: against the version installed, if any, and whether its folder is there and does not load.
pub fn standing(entry: &Entry, installed: Option<Version>, broken: bool) -> Standing {
    let other = if entry.api > ft_plugin_core::API { Standing::NeedsNewerHost } else { Standing::NotUpdated };
    match installed {
        _ if broken => if entry.runnable() { Standing::Broken } else { other },
        Some(v) if v < entry.version && entry.runnable() => Standing::Updatable { installed: v },
        Some(v) => Standing::Installed(v),
        None => if entry.runnable() { Standing::Available } else { other },
    }
}

/// The index's plug-ins found by `query`, in the index's order, each with its standing against the installed
/// plug-ins that load and the ids of folders that do not.
pub fn listings<'a>(index: &'a [Entry], installed: &[Plugin], broken: &[&str], query: &str) -> Vec<Listing<'a>> {
    if index.is_empty() { return Vec::new(); }
    let matches = prepare_search(query);
    let version = |e: &Entry| installed.iter().find(|p| p.id == e.id).map(|p| p.version);
    index.iter().filter(|e| matches(e)).map(|e| Listing { entry: e, standing: standing(e, version(e), broken.contains(&e.id.as_str())) }).collect()
}

/// Whether updating to `entry` leaves the person with a plug-in that runs all the time where they had one that did not:
/// shown, and confirmed, before it is installed.
pub fn moves_to_background(runs_in_background: bool, entry: &Entry) -> bool {
    entry.background && !runs_in_background
}

/// Whether updating to `entry` lets the plug-in do more with a service of the person's than the version they agreed to, which
/// was an app of `had`: shown, and confirmed, before it is installed.
pub fn asks_for_more(had: Option<&App>, entry: &Entry) -> bool {
    entry.app.as_ref().is_some_and(|app| app.asks_more_than(had))
}

/// The index entry that is a newer, runnable version of the installed plug-in `p`.
pub fn update_for<'a>(p: &Plugin, index: &'a [Entry]) -> Option<&'a Entry> {
    index.iter().find(|e| e.id == p.id && e.version > p.version && e.runnable())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::{self, EntryFile};
    use crate::page::Page;
    use ft_common::lang::Lang;
    use ft_plugin_core::manifest::English;
    use ft_plugin_core::manifest::{self, Manifest};

    fn entries(list: &[(&str, &str, u32)]) -> Vec<Entry> {
        let plugins: Vec<EntryFile> = list
            .iter()
            .map(|(id, v, api)| {
                let mut e = crate::package::tests::entry_of(&Manifest { id: id.to_string(), name: format!("{id} tool"), version: v.to_string(), keywords: vec![id.to_string(), "工具".into()], ..crate::package::tests::manifest() }).to_file();
                e.api = *api;
                e
            })
            .collect();
        index::decode(&index::encode(&index::File { v: 1, plugins, ..Default::default() }), crate::RELEASES).unwrap().plugins
    }

    fn installed(list: &[(&str, &str)]) -> Vec<Plugin> {
        list.iter().map(|(id, v)| manifest::check(&Manifest { id: id.to_string(), version: v.to_string(), ..crate::package::tests::manifest() }).unwrap()).collect()
    }

    #[test]
    fn localized_compression_search() {
        let mut e = entries(&[("tinyimg", "1.0.0", 2)]).pop().unwrap();
        e.name = "图片压缩".into();
        for q in ["壓縮", "compress", "yasuo", "ys", "tpys", "圖片", "圖片壓縮", "nyim", "image compress"] {
            assert!(found(&e, q), "{q}");
        }
    }

    #[test]
    fn a_search_keeps_spaces_in_prose_and_matches_names_across_entries() {
        let mut idx = entries(&[("first", "1.0.0", 2), ("second", "1.0.0", 2), ("third", "1.0.0", 2)]);
        idx[0].name = "图片Tool".into();
        idx[1].description = "图片 tool".into();
        idx[2].page = Some(crate::page::Page { features: vec!["图片  Tool".into()], ..Default::default() });

        let rows = listings(&idx, &[], &[], "  圖片  TOOL  ");
        assert_eq!(rows.iter().map(|row| row.entry.id.as_str()).collect::<Vec<_>>(), ["first", "third"]);
    }

    #[test]
    fn a_search_finds_what_is_said_in_english_in_either_language() {
        let mut idx = entries(&[("one", "1.0.0", 2), ("two", "1.0.0", 2)]);
        idx[0].en = Some(English { name: "Disk Space".into(), description: "See what fills a drive.".into(), removal: None });
        idx[0].page = Some(Page { en: Some(crate::page::English { summary: "Find large folders".into(), ..Default::default() }), ..Default::default() });
        for q in ["disk space", "ds", "fills a", "LARGE folders"] {
            for lang in [Lang::Zh, Lang::En] {
                let rows = ft_common::lang::with(lang, || listings(&idx, &[], &[], q).len());
                assert_eq!(rows, 1, "{q}");
            }
        }
    }

    #[test]
    fn a_search_finds_what_is_told_of_what_is_new() {
        let mut idx = entries(&[("one", "1.0.0", 2), ("two", "1.0.0", 2)]);
        idx[1].page = Some(Page { news: Some(crate::news::tests::told()), ..Default::default() });
        for text in crate::news::tests::told().texts() {
            let found = |q: &str| listings(&idx, &[], &[], q).iter().map(|l| l.entry.id.clone()).collect::<Vec<_>>();
            assert_eq!(found(text), ["two"], "{text}");
        }
    }

    #[test]
    fn a_search_finds_by_id_name_author_description_or_keyword_without_case() {
        let idx = entries(&[("echo", "0.1.0", 2), ("unit-convert", "1.0.0", 2)]);
        let ids = |q: &str| listings(&idx, &[], &[], q).iter().map(|l| l.entry.id.as_str()).collect::<Vec<_>>();
        assert_eq!(ids(""), ["echo", "unit-convert"]);
        assert_eq!(ids("  "), ["echo", "unit-convert"]);
        assert_eq!(ids("ECHO"), ["echo"]);
        assert_eq!(ids("convert tool"), ["unit-convert"]);
        assert_eq!(ids("finaltools"), ["echo", "unit-convert"], "the author");
        assert_eq!(ids("test plug"), ["echo", "unit-convert"], "the description");
        assert_eq!(ids("工具"), ["echo", "unit-convert"], "a keyword");
        assert_eq!(ids("zzz"), Vec::<&str>::new());
    }

    #[test]
    fn each_listing_stands_against_what_is_installed() {
        let idx = entries(&[("echo", "0.2.0", 2), ("unit-convert", "1.0.0", 2), ("future", "1.0.0", 3), ("past", "1.0.0", 1), ("same", "1.0.0", 2), ("ahead", "1.0.0", 2)]);
        let inst = installed(&[("echo", "0.1.0"), ("same", "1.0.0"), ("ahead", "2.0.0")]);
        let standings: Vec<Standing> = listings(&idx, &inst, &[], "").into_iter().map(|l| l.standing).collect();
        let v = |s: &str| Version::parse(s).unwrap();
        assert_eq!(standings, [Standing::Updatable { installed: v("0.1.0") }, Standing::Available, Standing::NeedsNewerHost, Standing::NotUpdated, Standing::Installed(v("1.0.0")), Standing::Installed(v("2.0.0"))]);
        assert_eq!(update_for(&inst[0], &idx).map(|e| e.version), Some(v("0.2.0")));
        assert_eq!(update_for(&inst[1], &idx), None, "the same version");
        assert_eq!(update_for(&inst[2], &idx), None, "a newer one installed");
        // A newer version for another host API is not an update.
        let idx = entries(&[("echo", "0.3.0", 3)]);
        assert_eq!(update_for(&inst[0], &idx), None);
        assert_eq!(listings(&idx, &inst, &[], "").remove(0).standing, Standing::Installed(v("0.1.0")));
    }

    #[test]
    fn a_folder_that_does_not_load_stands_apart_with_no_version() {
        let idx = entries(&[("echo", "0.2.0", 2), ("future", "1.0.0", 3), ("past", "1.0.0", 1)]);
        let standings: Vec<Standing> = listings(&idx, &[], &["echo", "future", "past"], "").into_iter().map(|l| l.standing).collect();
        assert_eq!(standings, [Standing::Broken, Standing::NeedsNewerHost, Standing::NotUpdated], "never an update from 0.0.0");
    }

    #[test]
    fn an_update_that_starts_to_run_all_the_time_is_told() {
        let of = |background| crate::package::tests::entry_of(&Manifest { background, ..crate::package::tests::manifest() });
        assert!(moves_to_background(false, &of(true)));
        assert!(!moves_to_background(true, &of(true)) && !moves_to_background(true, &of(false)) && !moves_to_background(false, &of(false)));
    }
}
