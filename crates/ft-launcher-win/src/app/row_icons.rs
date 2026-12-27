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
            if let Line::Row(r) = line {
                let e = &v.rows[*r].entry;
                let k = (e.key.clone(), size);
                if !a.icons.contains_key(&k) && a.icons_asked.insert(k.clone()) {
                    let _ = a.icon_tx.send(IconRequest { key: k.0, source: icons::source_of(e), px: size });
                }
            }
        }
    });
}

/// Which entries keep their icons after a catalog replacement: the catalog's entries and the user items. The
/// user items' keys are made once here, so each cached icon is one lookup; this runs on the UI thread.
pub fn icon_keep<'a>(catalog: &'a CatalogSnapshot, user_items: &[UserItem]) -> impl Fn(&EntryKey) -> bool + 'a {
    let users: HashSet<EntryKey> = user_items.iter().map(|u| EntryKey::for_user_item(&u.path)).collect();
    move |k: &EntryKey| catalog.get(k).is_some() || users.contains(k)
}

/// After a catalog replacement: icons of entries that are gone are dropped, and icons that failed are asked
/// for again when next shown.
pub fn prune_icons<V>(icons: &mut HashMap<(EntryKey, u32), Option<V>>, asked: &mut HashSet<(EntryKey, u32)>, keep: impl Fn(&EntryKey) -> bool) {
    let failed: HashSet<(EntryKey, u32)> = icons.iter().filter(|(_, v)| v.is_none()).map(|(k, _)| k.clone()).collect();
    icons.retain(|(k, _), v| v.is_some() && keep(k));
    asked.retain(|k| keep(&k.0) && !failed.contains(k));
}

pub(super) fn drain_icons() {
    with(|a| {
        while let Ok(r) = a.icon_rx.try_recv() {
            let picture = r.pixels.and_then(|p| ft_ui::picture::Picture::from_premultiplied_bgra(r.px, r.px, &p));
            a.icons.insert((r.key, r.px), picture);
        }
    });
    gui::refresh();
}
