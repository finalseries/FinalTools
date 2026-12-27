//! What becomes of a note and of the folders that were changed on two computers (REQ-1154 to REQ-1157).
//!
//! Three versions go in: the last one both computers had (`base`), the one of this computer (`local`), and the one of the
//! account's site (`site`). A change of one side only is taken over. Where both changed the same thing in different ways the
//! site's wins, as it was there first; but nobody's words are ever dropped for it. Without a `base`, as after synchronising was
//! off, nothing is known to be deleted: what either side has stays.
//!
//! Nothing here asks what the time is or who is asking: the same three versions always give the same result, but for the ids of
//! new lines.

use std::collections::{HashMap, HashSet};
use std::hash::Hash;

use crate::library::Folder;
use crate::note::{Body, FolderId, Head, Line, LineId, Mark, Style, Words};

/// One version of a note.
#[derive(Clone, Copy)]
pub struct Version<'a> {
    pub head: &'a Head,
    pub lines: &'a [Line],
}

impl<'a> Version<'a> {
    pub fn new(head: &'a Head, lines: &'a [Line]) -> Version<'a> {
        Version { head, lines }
    }
}

/// What only one side changed is that side's; what both changed is the site's.
fn pick<T: PartialEq>(base: Option<T>, local: T, site: T) -> T {
    match base {
        Some(base) if base == site => local,
        _ => site,
    }
}

// ---- Notes ----

/// REQ-1154 to REQ-1157 for one note that both sides still have. `new_id` gives 16 random bytes each time.
pub fn merge_note(
    base: Option<Version<'_>>,
    local: Version<'_>,
    site: Version<'_>,
    new_id: &mut dyn FnMut() -> [u8; 16],
) -> (Head, Vec<Line>) {
    let lines = merge_lines(
        base.map_or(&[], |b| b.lines),
        local.lines,
        site.lines,
        new_id,
    );
    (merge_head(base, local, site), lines)
}

/// REQ-1156: one side deleted the note for good. Whether the version of the `other` side stays, as it was changed or restored
/// there since `base`. When it does, it stays as it is.
pub fn outlives(base: Version<'_>, other: Version<'_>) -> bool {
    let restored = base.head.trashed.is_some();
    other.head.trashed.is_none() && (restored || other.lines != base.lines)
}

fn merge_head(base: Option<Version<'_>>, local: Version<'_>, site: Version<'_>) -> Head {
    let (l, s) = (local.head, site.head);
    let (trashed, with_folder) = merge_trashed(base, local, site);
    Head {
        id: s.id,
        folder: pick(base.map(|b| b.head.folder), l.folder, s.folder),
        pinned: pick(base.map(|b| b.head.pinned), l.pinned, s.pinned),
        created: l.created.min(s.created),
        modified: l.modified.max(s.modified),
        trashed,
        with_folder,
    }
}

/// When the note went to 最近删除, if it is there now, and whether it went with its folder.
fn merge_trashed(
    base: Option<Version<'_>>,
    local: Version<'_>,
    site: Version<'_>,
) -> (Option<u64>, bool) {
    let of = |v: Version<'_>| (v.head.trashed, v.head.with_folder);
    let (deleted, other) = match (local.head.trashed, site.head.trashed) {
        (None, None) => return (None, false),
        (Some(_), Some(_)) => return pick(base.map(of), of(local), of(site)),
        (Some(_), None) => (local, site),
        (None, Some(_)) => (site, local),
    };
    let Some(base) = base else {
        return (None, false);
    };
    // REQ-1157: a note that was moved out of the folder, or into another one, was not what the other side deleted.
    let moved = deleted.head.with_folder && other.head.folder != base.head.folder;
    let restored = base.head.trashed.is_some();
    if restored || moved || other.lines != base.lines {
        (None, false)
    } else {
        of(deleted)
    }
}

/// The lines that belong together because two computers gave one line different words (REQ-1155), by the id they carry. One
/// alone is no conflict any more.
fn rivals(lines: &[Line]) -> HashMap<LineId, Vec<LineId>> {
    let mut groups: HashMap<LineId, Vec<LineId>> = HashMap::new();
    for line in lines {
        if let Some(group) = line.rival {
            groups.entry(group).or_default().push(line.id);
        }
    }
    groups.retain(|_, lines| lines.len() > 1);
    groups
}

/// REQ-1155: the lines that were chosen in different ways on the two sides, with the id they carry. All of them stay, and
/// the choice is to be made once more.
fn chosen_differently(base: &[Line], local: &[Line], site: &[Line]) -> HashMap<LineId, LineId> {
    let groups = rivals(base);
    if groups.is_empty() {
        return HashMap::new();
    }
    let ids = |lines: &[Line]| lines.iter().map(|l| l.id).collect::<HashSet<_>>();
    let (left, open) = ([ids(local), ids(site)], [rivals(local), rivals(site)]);
    let mut again = HashMap::new();
    for (group, lines) in groups {
        if open.iter().any(|o| o.contains_key(&group)) {
            continue;
        }
        let kept = |side: &HashSet<LineId>| {
            let kept = lines.iter().filter(|id| side.contains(id));
            kept.copied().collect::<Vec<_>>()
        };
        let (l, s) = (kept(&left[0]), kept(&left[1]));
        if l != s {
            again.extend(l.into_iter().chain(s).map(|id| (id, group)));
        }
    }
    again
}

fn merge_lines(
    base: &[Line],
    local: &[Line],
    site: &[Line],
    new_id: &mut dyn FnMut() -> [u8; 16],
) -> Vec<Line> {
    if local == site || base == local {
        return site.to_vec();
    }
    if base == site {
        return local.to_vec();
    }
    let by_id = |lines| -> HashMap<LineId, &Line> {
        let lines: &[Line] = lines;
        lines.iter().map(|l| (l.id, l)).collect()
    };
    let (b, l, s) = (by_id(base), by_id(local), by_id(site));
    let again = chosen_differently(base, local, site);
    // A line that only one side has is new there, or was deleted on the other. It goes when it is as it was.
    let stays = |line: &Line| match b.get(&line.id) {
        Some(old) => old.body != line.body || again.contains_key(&line.id),
        None => true,
    };
    let kept: HashSet<LineId> = local
        .iter()
        .chain(site)
        .filter(|line| (l.contains_key(&line.id) && s.contains_key(&line.id)) || stays(line))
        .map(|line| line.id)
        .collect();
    let ids = |lines: &[Line]| lines.iter().map(|l| l.id).collect::<Vec<_>>();
    let order = merge_order(&ids(base), &ids(local), &ids(site), &kept);

    let mut out = Vec::with_capacity(order.len());
    for id in order {
        let (mut line, mut other) = match (l.get(&id), s.get(&id)) {
            (Some(local), Some(site)) => merge_line(b.get(&id).copied(), local, site, new_id),
            (Some(line), None) | (None, Some(line)) => ((*line).clone(), None),
            (None, None) => unreachable!("every id is of a side"),
        };
        if let Some(group) = again.get(&id) {
            line.rival = Some(*group);
            if let Some(other) = &mut other {
                other.rival = Some(*group);
            }
        }
        out.push(line);
        out.extend(other);
    }
    if out.is_empty() {
        // Each side deleted what the other had left. A note has a line.
        out.push(Line::new(LineId(new_id()), Mark::BODY, ""));
    }
    out
}

/// One line that both sides have. The second line is there when both gave it other words: the site's words stay in the line,
/// and this computer's go under it (REQ-1155).
fn merge_line(
    base: Option<&Line>,
    local: &Line,
    site: &Line,
    new_id: &mut dyn FnMut() -> [u8; 16],
) -> (Line, Option<Line>) {
    let id = site.id;
    let rival = pick(base.map(|b| b.rival), local.rival, site.rival);
    let one = |body: Body| (Line { id, body, rival }, None);
    let mut both = |site: Body, local: Body| {
        let rival = Some(rival.unwrap_or(id));
        let other = LineId(new_id());
        (
            Line {
                id,
                body: site,
                rival,
            },
            Some(Line {
                id: other,
                body: local,
                rival,
            }),
        )
    };
    match (&local.body, &site.body) {
        (Body::Words(l), Body::Words(s)) => {
            let b = base.and_then(Line::words);
            let style = pick(b.map(|b| b.mark.style), l.mark.style, s.mark.style);
            let done = pick(b.map(|b| b.mark.done), l.mark.done, s.mark.done);
            let mark = Mark {
                style,
                done: done && style == Style::Todo,
            };
            let body = |text: &str| {
                Body::Words(Words {
                    mark,
                    text: text.to_owned(),
                })
            };
            let same = l.text == s.text;
            let changed = |own: &str| b.is_none_or(|b| b.text != own);
            if same || !changed(&l.text) {
                one(body(&s.text))
            } else if !changed(&s.text) {
                one(body(&l.text))
            } else if l.text.is_empty() {
                // As with a line that was deleted: the words stay, and there is nothing to choose between.
                one(body(&s.text))
            } else if s.text.is_empty() {
                one(body(&l.text))
            } else {
                both(body(&s.text), body(&l.text))
            }
        }
        // The program never makes a picture of a line with words, or the other way round. Nothing is lost if it is so.
        (l, s) if l == s => one(s.clone()),
        (l, s) => match base.map(|b| &b.body) {
            Some(b) if b == l => one(s.clone()),
            Some(b) if b == s => one(l.clone()),
            _ => both(s.clone(), l.clone()),
        },
    }
}

// ---- Order ----

/// The ids that stand in another order than in `base`: the fewest that have to be taken out for the rest to stand as before.
fn moved<I: Copy + Eq + Hash>(base: &[I], side: &[I]) -> HashSet<I> {
    let places: HashMap<I, usize> = base.iter().enumerate().map(|(at, id)| (*id, at)).collect();
    let known: Vec<(I, usize)> = side
        .iter()
        .filter_map(|id| Some((*id, *places.get(id)?)))
        .collect();
    // The longest run of places that only grow. `ends[n]` is where the best run of `n + 1` ends.
    let mut ends: Vec<usize> = Vec::new();
    let mut before: Vec<Option<usize>> = Vec::with_capacity(known.len());
    for (at, (_, place)) in known.iter().enumerate() {
        let n = ends.partition_point(|end| known[*end].1 < *place);
        before.push(n.checked_sub(1).map(|n| ends[n]));
        match ends.get_mut(n) {
            Some(end) => *end = at,
            None => ends.push(at),
        }
    }
    let mut moved: HashSet<I> = known.iter().map(|(id, _)| *id).collect();
    let mut at = ends.last().copied();
    while let Some(place) = at {
        moved.remove(&known[place].0);
        at = before[place];
    }
    moved
}

/// The `kept` ids, each of which is in `local` or in `site`. They stand as the site has them. What only this computer added,
/// moved or did not let go stands where this computer has it: after what is before it there. Where both added something at one
/// place, the site's comes first, and neither runs into the other (REQ-1154).
fn merge_order<I: Copy + Eq + Hash>(
    base: &[I],
    local: &[I],
    site: &[I],
    kept: &HashSet<I>,
) -> Vec<I> {
    let of_base: HashSet<I> = base.iter().copied().collect();
    let of_site: HashSet<I> = site.iter().copied().collect();
    let moved_there = moved(base, site);
    let moved_here = moved(base, local);
    // Two lines next to each other, each deleted on one side and changed on the other: only `base` knows which was first.
    let of_local: HashSet<I> = local.iter().copied().collect();
    let mut behind: HashMap<I, I> = HashMap::new();
    let mut above = None;
    for id in base.iter().filter(|id| kept.contains(id)) {
        if let Some(above) = above.filter(|a| !of_local.contains(a) && !moved_here.contains(id)) {
            behind.insert(*id, above);
        }
        // One that the site moved stands somewhere else now, and takes nothing along.
        if !moved_there.contains(id) {
            above = Some(*id);
        }
    }
    let mut own = moved_here;
    own.retain(|id| !moved_there.contains(id));
    own.extend(local.iter().filter(|id| !of_site.contains(id)));
    own.retain(|id| kept.contains(id));

    // A chain, so that putting something in costs the same everywhere. `None` is before the first.
    let mut next: HashMap<Option<I>, I> = HashMap::with_capacity(kept.len());
    let mut last = None;
    for id in site {
        if kept.contains(id) && !own.contains(id) {
            next.insert(last, *id);
            last = Some(*id);
        }
    }
    let known = |id: &I| of_base.contains(id) || of_local.contains(id);
    let new_there = |id: &I| of_site.contains(id) && !known(id);
    let mut before = None;
    for id in local.iter().filter(|id| kept.contains(id)) {
        if own.contains(id) {
            before = behind.get(id).copied().or(before);
            // Not between what the site has added there. After one of this computer's own there is nothing to pass.
            if before.is_none_or(|b| !own.contains(&b)) {
                while let Some(added) = next.get(&before).filter(|id| new_there(id)) {
                    before = Some(*added);
                }
            }
            if let Some(after) = next.insert(before, *id) {
                next.insert(Some(*id), after);
            }
        }
        before = Some(*id);
    }
    let first = next.get(&None).copied();
    let order = std::iter::successors(first, |id| next.get(&Some(*id)).copied());
    order.collect()
}

// ---- Folders ----

/// REQ-1157 for the folders themselves. First what became of each one, then those of one name become one: the site's, when it
/// has one of them, so that the ids there stay.
pub fn merge_folders(base: &[Folder], local: &[Folder], site: &[Folder]) -> Vec<Folder> {
    fn find(folders: &[Folder], id: FolderId) -> Option<&Folder> {
        folders.iter().find(|f| f.id == id)
    }
    let ids = |folders: &[Folder]| folders.iter().map(|f| f.id).collect::<Vec<_>>();
    // One that became a part of another is not deleted.
    let has = |folders: &[Folder], id: &FolderId| {
        let mut folders = folders.iter();
        folders.any(|f| f.id == *id || f.also.contains(id))
    };
    let both = || site.iter().chain(local);
    let mut kept: HashSet<FolderId> = both()
        .map(|f| f.id)
        .filter(|id| !has(base, id) || (has(local, id) && has(site, id)))
        .collect();
    // One that both sides still have, but each in a folder that the other deleted: a folder of it stays.
    let mut held: HashSet<FolderId> = both()
        .filter(|f| kept.contains(&f.id))
        .flat_map(|f| f.also.iter().copied().chain([f.id]))
        .collect();
    for folder in both().filter(|f| !f.also.is_empty()) {
        let lost = |id: &FolderId| has(local, id) && has(site, id) && !held.contains(id);
        if folder.also.iter().any(lost) {
            kept.insert(folder.id);
            held.extend(&folder.also);
        }
    }
    let order = merge_order(&ids(base), &ids(local), &ids(site), &kept);

    let mut out: Vec<Folder> = Vec::with_capacity(order.len());
    for id in order {
        let (l, s) = (find(local, id), find(site, id));
        let name = match (l, s) {
            (Some(l), Some(s)) => pick(find(base, id).map(|b| &b.name), &l.name, &s.name).clone(),
            (one, other) => one.or(other).map(|f| f.name.clone()).unwrap_or_default(),
        };
        let mut also: Vec<FolderId> = Vec::new();
        also.extend([l, s].into_iter().flatten().flat_map(|f| &f.also));
        out.push(Folder { id, name, also });
    }
    join(out, site)
}

/// Makes one of the folders that one side made one already, and then of those that have one name. What each folder is comes
/// first: a name can be another folder's by now.
fn join(folders: Vec<Folder>, site: &[Folder]) -> Vec<Folder> {
    let there: HashSet<FolderId> = site.iter().map(|f| f.id).collect();
    let places = folders.iter().enumerate().map(|(at, f)| (f.id, at));
    let places: HashMap<FolderId, usize> = places.collect();
    // The site's first, each part in its order: the first of those that become one keeps its id and its name.
    let (first, rest): (Vec<_>, Vec<_>) = folders.into_iter().partition(|f| there.contains(&f.id));

    // Which folders share an id, directly or by a third one.
    let mut out: Vec<Folder> = Vec::with_capacity(places.len());
    for mut folder in first.into_iter().chain(rest) {
        let ids: HashSet<FolderId> = folder.also.iter().copied().chain([folder.id]).collect();
        let shares = |f: &Folder| ids.contains(&f.id) || f.also.iter().any(|id| ids.contains(id));
        let (same, others): (Vec<_>, Vec<_>) = out.into_iter().partition(shares);
        out = others;
        let mut same = same.into_iter();
        if let Some(mut one) = same.next() {
            same.chain([folder]).for_each(|f| absorb(&mut one, f));
            folder = one;
        }
        out.push(folder);
    }
    out.sort_by_key(|f| (!there.contains(&f.id), places[&f.id]));

    let mut named: Vec<Folder> = Vec::with_capacity(out.len());
    for folder in out {
        let name = folder.name.to_lowercase();
        match named.iter_mut().find(|f| f.name.to_lowercase() == name) {
            Some(one) => absorb(one, folder),
            None => named.push(folder),
        }
    }
    named.sort_by_key(|f| places[&f.id]);
    for folder in &mut named {
        let own = folder.id;
        folder.also.retain(|id| *id != own);
        folder.also.sort_unstable();
        folder.also.dedup();
    }
    named
}

fn absorb(one: &mut Folder, other: Folder) {
    one.also.push(other.id);
    one.also.extend(other.also);
}
