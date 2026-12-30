use super::*;

/// An entry's icon, in logical units.
pub(super) const ICON_DIP: u32 = 32;

/// Asks the icon thread for the icons of the rows on screen that are not known yet.
pub(super) fn ask_icons() {
    let h = handles();
    // SAFETY: plain query.
    let dpi = unsafe { GetDpiForWindow(h.input) }.max(96);
    let size = px(dpi, ICON_DIP) as u32;
    with(|a| {
        let v = a.session.view();
        let n = session_lines_shown(a);
        for line in v.lines.iter().skip(v.top).take(n).flat_map(|l| v.parts(l)) {
            let (of, entry) = match line {
                Line::Row(r) => (IconOf::Entry(v.rows[*r].entry.key.clone()), Some(&v.rows[*r].entry)),
                Line::File(f) => (IconOf::found(&v.files[*f].name, v.files[*f].is_folder), None),
                _ => continue,
            };
            let k = (of, size);
            if !a.icons.contains_key(&k) && a.icons_asked.insert(k.clone()) {
                let _ = a.icon_tx.send(IconRequest { of: k.0, source: entry.map(|e| icons::source_of(e)).unwrap_or_default(), px: size });
            }
        }
    });
}

/// Keep catalog entries and user items. On the UI thread, build the user keys only on the first
/// catalog miss and share them across cached icons and outstanding requests.
pub fn icon_keep<'a>(catalog: &'a CatalogSnapshot, user_items: &'a [UserItem]) -> impl Fn(&IconOf) -> bool + 'a {
    let users = std::sync::LazyLock::new(move || user_items.iter().map(|u| EntryKey::for_user_item(&u.path)).collect::<HashSet<_>>());
    move |of: &IconOf| match of {
        IconOf::Entry(k) => catalog.get(k).is_some() || users.contains(k),
        // Another program may open them now.
        IconOf::Type(_) => false,
        IconOf::Folder => true,
    }
}

/// After a catalog replacement: icons of entries that are gone are dropped, and icons that failed are asked
/// for again when next shown.
pub fn prune_icons<K: Clone + Eq + std::hash::Hash, V>(icons: &mut HashMap<(K, u32), Option<V>>, asked: &mut HashSet<(K, u32)>, keep: impl Fn(&K) -> bool) {
    let failed: HashSet<(K, u32)> = icons.iter().filter(|(_, v)| v.is_none()).map(|(k, _)| k.clone()).collect();
    icons.retain(|(k, _), v| v.is_some() && keep(k));
    asked.retain(|k| keep(&k.0) && !failed.contains(k));
}

/// An icon that [`prune_icons`] dropped while it was on its way is not kept: it is asked for again when next shown.
fn put_icon<K: Eq + std::hash::Hash, V>(icons: &mut HashMap<(K, u32), Option<V>>, asked: &HashSet<(K, u32)>, of: (K, u32), icon: Option<V>) {
    if asked.contains(&of) {
        icons.insert(of, icon);
    }
}

pub(super) fn drain_icons() {
    with(|a| {
        while let Ok(r) = a.icon_rx.try_recv() {
            let picture = r.pixels.and_then(|(side, p)| ft_ui::picture::Picture::from_premultiplied_bgra(side, side, &p));
            put_icon(&mut a.icons, &a.icons_asked, (r.of, r.px), picture);
        }
    });
    gui::refresh();
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_launcher_core::catalog::{CatalogBuilder, RawItem, RawTarget, ScanOutcome, SourceId};

    #[test]
    fn an_icon_dropped_on_its_way_is_not_kept() {
        let (mut icons, mut asked) = (HashMap::new(), HashSet::from([(".txt", 32), ("folder", 32)]));
        prune_icons(&mut icons, &mut asked, |k| *k == "folder");
        put_icon(&mut icons, &asked, (".txt", 32), Some(1));
        put_icon(&mut icons, &asked, ("folder", 32), Some(2));
        assert_eq!(icons, HashMap::from([(("folder", 32), Some(2))]));
    }

    #[test]
    fn pruning_matches_eager_membership_for_cached_and_pending_icons() {
        let mut builder = CatalogBuilder::new();
        let app = RawItem {
            source: SourceId::PackagedApps,
            file: None,
            display_name: "Editor".into(),
            target: RawTarget::Packaged { app_id: "Example!Editor".into() },
        };
        builder.apply(app.source, ScanOutcome::Ok(vec![app]));
        let catalog = builder.build();
        let items = [UserItem { path: r"C:\Projects".into(), is_dir: true }, UserItem { path: r"C:\missing.txt".into(), is_dir: false }];
        let keys = [
            catalog.entries[0].key.clone(),
            EntryKey::for_user_item("c:/projects"),
            EntryKey::for_user_item(&items[1].path),
            EntryKey::for_user_item(r"C:\removed.txt"),
            EntryKey::new("invalid"),
        ]
        .map(IconOf::Entry);
        let types = [IconOf::Type(".txt".into()), IconOf::Folder];

        for users in [&items[..], &[]] {
            let eager: HashSet<_> = users.iter().map(|u| EntryKey::for_user_item(&u.path)).collect();
            for cached in [false, true] {
                let mut icons = HashMap::new();
                let mut asked = HashSet::new();
                for key in keys.iter().chain(&types) {
                    asked.insert((key.clone(), 32));
                    if cached {
                        icons.insert((key.clone(), 32), Some(1));
                        icons.insert((key.clone(), 48), None);
                        asked.insert((key.clone(), 48));
                        asked.insert((key.clone(), 64));
                    }
                }
                let mut expected = (icons.clone(), asked.clone());
                prune_icons(&mut expected.0, &mut expected.1, |k| match k {
                    IconOf::Entry(k) => catalog.get(k).is_some() || eager.contains(k),
                    of => *of == IconOf::Folder,
                });
                prune_icons(&mut icons, &mut asked, icon_keep(&catalog, users));
                assert_eq!((icons, asked), expected);
            }
        }
    }
}
