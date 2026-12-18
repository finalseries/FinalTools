//! The index and the installed plug-ins put together: what the store page lists for a search, what each row's
//! mark says, and which installed plug-in the index has a newer version of.

use ft_plugin_core::manifest::Plugin;
use ft_plugin_core::version::Version;

use crate::index::Entry;

/// Where a listed plug-in stands against what is installed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Standing {
    /// Not installed; this build can install it.
    Available,
    /// Not installed, and built for another host API.
    NeedsNewerHost,
    /// Installed at the index's version (or a newer one).
    Installed(Version),
    /// Installed at an older version than the index offers.
    Updatable { installed: Version },
}

/// One row of the store page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listing<'a> {
    pub entry: &'a Entry,
    pub standing: Standing,
}

/// Whether `entry` is found by `query`: a case-insensitive substring of its id, name, author, description or a
/// keyword; an empty query finds everything.
pub fn found(entry: &Entry, query: &str) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    let hit = |s: &str| s.to_lowercase().contains(&q);
    hit(&entry.id) || hit(&entry.name) || hit(&entry.author) || hit(&entry.description) || entry.keywords.iter().any(|k| hit(k))
}

fn standing(entry: &Entry, installed: &[Plugin]) -> Standing {
    match installed.iter().find(|p| p.id == entry.id) {
        Some(p) if p.version < entry.version && entry.runnable() => Standing::Updatable { installed: p.version },
        Some(p) => Standing::Installed(p.version),
        None if entry.runnable() => Standing::Available,
        None => Standing::NeedsNewerHost,
    }
}

/// The index's plug-ins found by `query`, in the index's order, each with its standing.
pub fn listings<'a>(index: &'a [Entry], installed: &[Plugin], query: &str) -> Vec<Listing<'a>> {
    index.iter().filter(|e| found(e, query)).map(|e| Listing { entry: e, standing: standing(e, installed) }).collect()
}

/// The index entry that is a newer, runnable version of the installed plug-in `p`.
pub fn update_for<'a>(p: &Plugin, index: &'a [Entry]) -> Option<&'a Entry> {
    index.iter().find(|e| e.id == p.id && e.version > p.version && e.runnable())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::{self, EntryFile};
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
        index::decode(&index::encode(&index::File { v: 1, generated: 0, plugins }), crate::RELEASES).unwrap().plugins
    }

    fn installed(list: &[(&str, &str)]) -> Vec<Plugin> {
        list.iter().map(|(id, v)| manifest::check(&Manifest { id: id.to_string(), version: v.to_string(), ..crate::package::tests::manifest() }).unwrap()).collect()
    }

    #[test]
    fn a_search_finds_by_id_name_author_description_or_keyword_without_case() {
        let idx = entries(&[("echo", "0.1.0", 1), ("unit-convert", "1.0.0", 1)]);
        let ids = |q: &str| listings(&idx, &[], q).iter().map(|l| l.entry.id.as_str()).collect::<Vec<_>>();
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
        let idx = entries(&[("echo", "0.2.0", 1), ("unit-convert", "1.0.0", 1), ("future", "1.0.0", 2), ("same", "1.0.0", 1), ("ahead", "1.0.0", 1)]);
        let inst = installed(&[("echo", "0.1.0"), ("same", "1.0.0"), ("ahead", "2.0.0")]);
        let standings: Vec<Standing> = listings(&idx, &inst, "").into_iter().map(|l| l.standing).collect();
        let v = |s: &str| Version::parse(s).unwrap();
        assert_eq!(standings, [Standing::Updatable { installed: v("0.1.0") }, Standing::Available, Standing::NeedsNewerHost, Standing::Installed(v("1.0.0")), Standing::Installed(v("2.0.0"))]);
        assert_eq!(update_for(&inst[0], &idx).map(|e| e.version), Some(v("0.2.0")));
        assert_eq!(update_for(&inst[1], &idx), None, "the same version");
        assert_eq!(update_for(&inst[2], &idx), None, "a newer one installed");
        // A newer version for another host API is not an update.
        let idx = entries(&[("echo", "0.3.0", 2)]);
        assert_eq!(update_for(&inst[0], &idx), None);
        assert_eq!(listings(&idx, &inst, "").remove(0).standing, Standing::Installed(v("0.1.0")));
    }
}
