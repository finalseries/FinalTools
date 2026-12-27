//! What becomes of a note and of the folders that were changed on two computers (REQ-1154 to REQ-1157).
//!
//! Three versions go in: the last one both computers had (`base`), the one of this computer (`local`), and the one of the
//! account's site (`site`). A change of one side only is taken over. Where both changed the same thing in different ways the
//! site's wins, as it was there first; but nobody's words are ever dropped for it. Without a `base`, as after synchronising was
//! off, nothing is known to be deleted: what either side has stays.
//!
//! Nothing here asks what the time is or who is asking: the same three versions always give the same result, but for the ids of
//! new lines.

use std::collections::{BTreeSet, HashMap, HashSet};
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

/// REQ-1154 to REQ-1157 for one note that both sides still have. `folders` are those of `base`, as a note can be
/// in one of them by the id of another that became a part of it. `new_id` gives 16 random bytes each time.
pub fn merge_note(
    base: Option<Version<'_>>,
    local: Version<'_>,
    site: Version<'_>,
    folders: &[Folder],
    new_id: &mut dyn FnMut() -> [u8; 16],
) -> (Head, Vec<Line>) {
    let lines = merge_lines(
        base.map_or(&[], |b| b.lines),
        local.lines,
        site.lines,
        new_id,
    );
    (merge_head(base, local, site, folders), lines)
}

/// REQ-1156: one side deleted the note for good. Whether the version of the `other` side stays, as it was changed or restored
/// there since `base`. When it does, it stays as it is.
pub fn outlives(base: Version<'_>, other: Version<'_>) -> bool {
    let restored = base.head.trashed.is_some();
    other.head.trashed.is_none() && (restored || changed(base.lines, other.lines))
}

/// Whether the content is another one. A mark that means nothing makes no difference.
fn changed(base: &[Line], other: &[Line]) -> bool {
    let plain = |lines: &[Line]| {
        let mut lines = lines.to_vec();
        unmark_single(&mut lines);
        lines
    };
    base != other && plain(base) != plain(other)
}

fn merge_head(
    base: Option<Version<'_>>,
    local: Version<'_>,
    site: Version<'_>,
    folders: &[Folder],
) -> Head {
    let whole = |id: Option<FolderId>| {
        let of = |id: FolderId| {
            folders
                .iter()
                .find(|f| f.also.contains(&id))
                .map_or(id, |f| f.id)
        };
        id.map(of)
    };
    let differs = |a: Version<'_>, b: Version<'_>| whole(a.head.folder) != whole(b.head.folder);
    let moved = |to: Version<'_>| base.is_none_or(|base| differs(base, to));
    let (l, s) = (local.head, site.head);
    let (trashed, with_folder) = merge_trashed(base, local, site, differs);
    Head {
        id: s.id,
        folder: match (moved(site), moved(local)) {
            (true, _) => s.folder,
            (_, true) => l.folder,
            _ => pick(base.map(|b| b.head.folder), l.folder, s.folder),
        },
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
    moved: impl Fn(Version<'_>, Version<'_>) -> bool,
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
    let moved = deleted.head.with_folder && moved(base, other) && moved(deleted, other);
    let restored = base.head.trashed.is_some();
    if restored || moved || changed(base.lines, other.lines) {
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

/// Takes the mark from every line that has no rival left, as after one of two was deleted: that was the choice.
fn unmark_single(lines: &mut [Line]) {
    let groups = rivals(lines);
    for line in lines {
        line.rival = line.rival.filter(|group| groups.contains_key(group));
    }
}

/// REQ-1155: the lines that were chosen in different ways on the two sides, with the id they carry. All of them stay, and
/// the choice is to be made once more. A side that has not chosen yet goes along with the other, but for a line that it changed
/// and the other dropped: that is another text than the one that was not chosen, and is to be chosen from with those that were.
fn chosen_differently(base: &[Line], local: &[Line], site: &[Line]) -> HashMap<LineId, LineId> {
    let groups = rivals(base);
    if groups.is_empty() {
        return HashMap::new();
    }
    fn by_id(lines: &[Line]) -> ById<'_> {
        lines.iter().map(|l| (l.id, l)).collect()
    }
    let (had, sides) = (by_id(base), [by_id(local), by_id(site)]);
    let mut again = HashMap::new();
    for (group, lines) in groups {
        let [l, s] = sides.each_ref().map(|side| {
            let kept = lines.iter().filter(|id| side.contains_key(id));
            kept.copied().collect::<Vec<_>>()
        });
        // Of those the group had: one that is left can have new rivals by now, and was chosen all the same.
        let open = |kept: &[LineId], side: &ById<'_>| {
            let mark = kept.first().and_then(|id| side[id].rival);
            kept.len() > 1 && mark.is_some() && kept.iter().all(|id| side[id].rival == mark)
        };
        let within = |a: &[LineId], b: &[LineId]| a.iter().all(|id| b.contains(id));
        // What stays when the first chose, and the second changed what the first dropped.
        let changed = |chosen: &[LineId], open: &[LineId], side: &ById<'_>| -> Vec<LineId> {
            let dropped = open.iter().filter(|id| !chosen.contains(id));
            let mut new: Vec<LineId> = dropped
                .filter(|id| side[id].body != had[id].body)
                .copied()
                .collect();
            if !new.is_empty() {
                new.extend(chosen);
            }
            new
        };
        let every = || l.iter().chain(&s).copied().collect::<Vec<_>>();
        let once_more = match (open(&l, &sides[0]), open(&s, &sides[1])) {
            // Neither chose yet: what one deleted goes, as other lines do. But not all of them, one side's by the other.
            (true, true) if l.iter().any(|id| s.contains(id)) => Vec::new(),
            (true, false) if within(&s, &l) => changed(&s, &l, &sides[0]),
            (false, true) if within(&l, &s) => changed(&l, &s, &sides[1]),
            (false, false) if l == s => Vec::new(),
            _ => every(),
        };
        again.extend(once_more.into_iter().map(|id| (id, group)));
    }
    again
}

/// The marks of the lines that have rivals: which of them are new since `base`, and which mean the same.
struct Marks {
    /// Of the lines that had rivals in `base`, the mark there.
    before: HashMap<LineId, LineId>,
    /// Of this computer and of the site, those with a line that had no rival in `base`: nobody can have chosen there yet.
    fresh: [HashSet<LineId>; 2],
    joined: HashMap<LineId, LineId>,
}

impl Marks {
    fn new(base: &[Line], local: &[Line], site: &[Line]) -> Marks {
        let groups = rivals(base).into_iter();
        let marks = groups.flat_map(|(group, lines)| lines.into_iter().map(move |id| (id, group)));
        let before: HashMap<LineId, LineId> = marks.collect();
        let fresh = [local, site].map(|side| {
            let groups = rivals(side).into_iter();
            let fresh = groups.filter(|(_, lines)| lines.iter().any(|id| !before.contains_key(id)));
            fresh.map(|(group, _)| group).collect()
        });
        let joined = HashMap::new();
        Marks {
            before,
            fresh,
            joined,
        }
    }

    /// The mark of a line that both have. Taking it away is a choice, but only between the lines that were known. So is another
    /// mark: the line was chosen, and got a new rival afterwards.
    fn of(&mut self, local: &Line, site: &Line) -> Option<LineId> {
        let before = self.before.get(&local.id).copied();
        let sides = [local.rival, site.rival];
        let as_before = |at: usize| {
            let mark = sides[at].filter(|mark| Some(*mark) == before);
            mark.is_some_and(|mark| !self.fresh[at].contains(&mark))
        };
        match (as_before(0), as_before(1)) {
            (true, false) => return site.rival,
            (false, true) => return local.rival,
            _ => {}
        }
        if let [Some(local), Some(site)] = sides {
            self.join(local, site);
        }
        site.rival.or(local.rival)
    }

    /// From now on `other` means the same as `one`.
    fn join(&mut self, other: LineId, one: LineId) {
        let (other, one) = (self.meaning(other), self.meaning(one));
        if other != one {
            self.joined.insert(other, one);
        }
    }

    fn meaning(&self, mut mark: LineId) -> LineId {
        while let Some(one) = self.joined.get(&mark) {
            mark = *one;
        }
        mark
    }
}

type ById<'a> = HashMap<LineId, &'a Line>;

/// A choice between a text and the same text is none: of the lines with one mark one with each text stays (REQ-1143). That is
/// one that was chosen before one that was not, and then one that has it on the `site`. Where one side chose a line and dropped
/// another, which the other side made the same as the chosen one, there is nothing to keep of it. Two that were both kept on
/// purpose stay. `parted` has the lines that are new now, with the line they are a text of.
fn without_doubles(
    marks: &Marks,
    lines: &mut Vec<Line>,
    parted: &HashMap<LineId, LineId>,
    base: &ById<'_>,
    local: &ById<'_>,
    site: &ById<'_>,
) {
    fn same(a: &Body, b: &Body) -> bool {
        match (a, b) {
            (Body::Words(a), Body::Words(b)) => a.text == b.text,
            (a, b) => a == b,
        }
    }
    let sides = [(local, site), (site, local)];
    let mark = |side: &ById<'_>, id: &LineId| side.get(id).and_then(|l| l.rival);
    let origin = |line: &Line| parted.get(&line.id).copied().unwrap_or(line.id);
    // What one side kept, by the mark it has on the other.
    let mut kept: [HashMap<LineId, Vec<&Body>>; 2] = Default::default();
    for line in lines.iter() {
        let id = origin(line);
        for ((open, other), kept) in sides.iter().zip(&mut kept) {
            let mark = mark(open, &id).filter(|_| other.contains_key(&id));
            if let Some(mark) = mark {
                kept.entry(mark).or_default().push(&line.body);
            }
        }
    }
    let mut marked: Vec<&Line> = lines.iter().filter(|l| l.rival.is_some()).collect();
    let was_chosen = |id: LineId| {
        let before = marks.before.get(&id).copied();
        let taken = |side: &ById<'_>| side.get(&id).is_some_and(|l| l.rival != before);
        before.is_some() && (taken(local) || taken(site))
    };
    marked.sort_by_key(|line| {
        let there = match site.get(&line.id) {
            Some(there) if same(&there.body, &line.body) => 0,
            Some(_) => 1,
            None => 2,
        };
        (!was_chosen(origin(line)), there)
    });
    let mut there: HashMap<Option<LineId>, Vec<&Body>> = HashMap::new();
    let mut doubles: HashSet<LineId> = HashSet::new();
    for line in marked {
        let has = |bodies: &[&Body]| bodies.iter().any(|body| same(body, &line.body));
        let dropped = sides.iter().zip(&kept).any(|((open, other), kept)| {
            let mark = mark(open, &line.id)
                .filter(|_| base.contains_key(&line.id) && !other.contains_key(&line.id));
            mark.and_then(|mark| kept.get(&mark))
                .is_some_and(|k| has(k))
        });
        let there = there.entry(line.rival).or_default();
        if dropped || has(there) {
            doubles.insert(line.id);
        } else {
            there.push(&line.body);
        }
    }
    lines.retain(|l| !doubles.contains(&l.id));
}

fn merge_lines(
    base: &[Line],
    local: &[Line],
    site: &[Line],
    new_id: &mut dyn FnMut() -> [u8; 16],
) -> Vec<Line> {
    fn by_id(lines: &[Line]) -> ById<'_> {
        lines.iter().map(|l| (l.id, l)).collect()
    }
    let only = match (local == site || base == local, base == site) {
        (true, _) => Some(site),
        (_, true) => Some(local),
        _ => None,
    };
    if let Some(only) = only {
        let mut out = only.to_vec();
        let marks = Marks::new(base, local, site);
        without_doubles(
            &marks,
            &mut out,
            &HashMap::new(),
            &by_id(base),
            &by_id(local),
            &by_id(site),
        );
        unmark_single(&mut out);
        return out;
    }
    let mut sides = [local.to_vec(), site.to_vec()];
    sides.iter_mut().for_each(|side| unmark_single(side));
    let [local, site] = &sides;
    let (b, l, s) = (by_id(base), by_id(local), by_id(site));
    let again = chosen_differently(base, local, site);
    // A line that only one side has is new there, or was deleted on the other. It goes when it is as it was.
    let stays = |line: &Line| match b.get(&line.id) {
        Some(old) => old.body != line.body || again.contains_key(&line.id),
        None => true,
    };
    // Their order comes last, when it is known which of them are left.
    let only_here = local.iter().filter(|line| !s.contains_key(&line.id));
    let every = site.iter().chain(only_here);
    let kept =
        every.filter(|line| (l.contains_key(&line.id) && s.contains_key(&line.id)) || stays(line));

    let mut marks = Marks::new(base, local, site);
    // What came to belong to one of them since belongs to all of them.
    for line in local.iter().chain(site) {
        if let (Some(rival), Some(group)) = (line.rival, again.get(&line.id)) {
            marks.join(rival, *group);
        }
    }

    let mut out = Vec::with_capacity(local.len().max(site.len()));
    let mut parted = HashMap::new();
    for id in kept.map(|line| line.id) {
        let (line, other) = match (l.get(&id), s.get(&id)) {
            (Some(local), Some(site)) => {
                let rival = again.get(&id).copied().or(marks.of(local, site));
                merge_line(b.get(&id).copied(), local, site, rival, new_id)
            }
            (Some(line), None) | (None, Some(line)) => {
                let rival = again.get(&id).copied().or(line.rival);
                let body = line.body.clone();
                (Line { id, body, rival }, None)
            }
            (None, None) => unreachable!("every id is of a side"),
        };
        parted.extend(other.iter().map(|other| (other.id, id)));
        out.push(line);
        out.extend(other);
    }
    for line in &mut out {
        line.rival = line.rival.map(|mark| marks.meaning(mark));
    }
    without_doubles(&marks, &mut out, &parted, &b, &l, &s);
    unmark_single(&mut out);

    // A text that got a line of its own goes under the line it is of. When only that text is left, it is the line.
    let mut texts: HashMap<LineId, Vec<Line>> = HashMap::with_capacity(out.len());
    for mut line in out {
        let of = parted.get(&line.id).copied().unwrap_or(line.id);
        let texts = texts.entry(of).or_default();
        if texts.is_empty() {
            line.id = of;
        }
        texts.push(line);
    }
    let ids = |lines: &[Line]| lines.iter().map(|l| l.id).collect::<Vec<_>>();
    let left: HashSet<LineId> = texts.keys().copied().collect();
    let order = merge_order(&ids(base), &ids(local), &ids(site), &left);
    let mut out: Vec<Line> = order
        .iter()
        .filter_map(|id| texts.remove(id))
        .flatten()
        .collect();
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
    rival: Option<LineId>,
    new_id: &mut dyn FnMut() -> [u8; 16],
) -> (Line, Option<Line>) {
    let id = site.id;
    let one = |body: Body| (Line { id, body, rival }, None);
    let mut both = |site: Body, local: Body| {
        let other = LineId(new_id());
        // A new id also for the two: that of the line can still be the mark of others.
        let rival = Some(rival.unwrap_or(other));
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
    let places = places(base);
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

fn places<I: Copy + Eq + Hash>(ids: &[I]) -> HashMap<I, usize> {
    ids.iter().enumerate().map(|(at, id)| (*id, at)).collect()
}

/// The `kept` ids, each of which is in `local` or in `site`. Two that both have stand as on the side that turned them. What only
/// one side has stands where that side has it: after what is before it there. Where both added something at one place, the site's
/// comes first, and neither runs into the other (REQ-1154). Of two neighbours that were each deleted on one side and changed on
/// the other, only `base` knows which was first.
fn merge_order<I: Copy + Eq + Hash>(
    base: &[I],
    local: &[I],
    site: &[I],
    kept: &HashSet<I>,
) -> Vec<I> {
    // A line that goes is in nobody's way, and nothing was moved past it.
    let left = |ids: &[I]| -> Vec<I> {
        let ids = ids.iter().filter(|id| kept.contains(id));
        ids.copied().collect()
    };
    let (base, local, site) = (&left(base), &left(local), &left(site));
    let had = places(base);
    let of_local: HashSet<I> = local.iter().copied().collect();
    let shared = shared_order(base, local, site);
    let mut of_site: Vec<Vec<I>> = vec![Vec::new(); shared.len() + 1];
    for (id, gap) in own_places(&shared, site, true) {
        of_site[gap].push(id);
    }
    let all = fill(shared.clone(), of_site);

    // Now what only this computer has goes in, after the line before it here.
    let moved_there = moved(base, site);
    let moved_here = moved(base, local);
    let index = places(&all);
    let mut gaps: Vec<Vec<I>> = vec![Vec::new(); all.len() + 1];
    // For each place between the shared lines, how far it is filled.
    let first = |at: usize| {
        at.checked_sub(1)
            .map_or(0, |before| index[&shared[before]] + 1)
    };
    let mut filled: Vec<usize> = (0..=shared.len()).map(first).collect();
    for (id, at) in &own_places(&shared, local, false) {
        let mut gap = filled[*at];
        let place = had.get(id).filter(|_| !moved_here.contains(id));
        while let Some(next) = all.get(gap).filter(|next| !of_local.contains(next)) {
            // Not between what the site has added.
            let new = !had.contains_key(next);
            // Two that were each deleted on one side stand as they did.
            let was = had.get(next).filter(|_| !moved_there.contains(next));
            let older = was.zip(place).is_some_and(|(was, place)| was < place);
            if !new && !older {
                break;
            }
            gap += 1;
        }
        filled[*at] = gap;
        gaps[gap].push(*id);
    }
    fill(all, gaps)
}

/// The lines with what goes into the gaps between them: gap `n` is before line `n`.
fn fill<I>(lines: Vec<I>, gaps: Vec<Vec<I>>) -> Vec<I> {
    let mut gaps = gaps.into_iter();
    let mut out: Vec<I> = gaps.next().unwrap_or_default();
    for (line, gap) in lines.into_iter().zip(gaps) {
        out.push(line);
        out.extend(gap);
    }
    out
}

/// The lines that only `side` has, in its order, each with its place in `shared`: before the line with that number.
///
/// Such a line stays between the two shared lines that it is between there, right after the first one. Within that the lines
/// keep their order as well, where that can be. When its two lines were turned it goes after the first one, or, if it `stays`,
/// to where those are that were not moved.
fn own_places<I: Copy + Eq + Hash>(shared: &[I], side: &[I], stays: bool) -> Vec<(I, usize)> {
    let order = places(shared);
    let moved = moved(side, shared);
    let known = |id: &I| order.get(id).map(|at| (*at, !moved.contains(id)));
    let end = shared.len();
    // From the end on: the next shared line, and the next one that was not moved.
    let mut nexts: Vec<((usize, bool), usize)> = Vec::with_capacity(side.len());
    let mut next = ((end, true), end);
    for id in side.iter().rev() {
        match known(id) {
            Some((at, true)) => next = ((at, true), at),
            Some((at, false)) => next.0 = (at, false),
            None => {}
        }
        nexts.push(next);
    }

    // The lowest and the highest place of each, and the one that it would have alone.
    let mut own: Vec<(I, usize, usize, usize)> = Vec::new();
    let mut last = ((0, true), 0);
    for (id, ((high, next_still), next)) in side.iter().zip(nexts.into_iter().rev()) {
        if let Some((at, still)) = known(id) {
            last = ((at + 1, still), if still { at + 1 } else { last.1 });
            continue;
        }
        let ((low, still), last) = last;
        let turned = low > high;
        own.push(match (turned, stays) {
            (true, false) => (*id, low, low, low),
            (true, true) => {
                let low = if still { low } else { last };
                (*id, low, if next_still { high } else { next }, low)
            }
            (false, true) if !still && next_still => (*id, low, high, low.max(last)),
            (false, _) => (*id, low, high, low),
        });
    }

    // None goes further than one that comes after it can go, nor less far than one before it, when it has the choice.
    let mut later: BTreeSet<usize> = BTreeSet::new();
    for (_, low, high, alone) in own.iter_mut().rev() {
        if let Some(limit) = later.range(*low..).next() {
            *alone = (*alone).min(*limit);
        }
        later.insert(*high);
    }
    let mut earlier: BTreeSet<usize> = BTreeSet::new();
    let mut out = Vec::with_capacity(own.len());
    for (id, _, high, alone) in own {
        let at = earlier.range(..=high).next_back();
        let at = at.map_or(alone, |at| alone.max(*at));
        earlier.insert(at);
        out.push((id, at));
    }
    out
}

/// The order of the lines that both sides have. Two that one side turned since `base` are turned. When that is not possible, as
/// both moved one line to different places, the site's order stays.
fn shared_order<I: Copy + Eq + Hash>(base: &[I], local: &[I], site: &[I]) -> Vec<I> {
    let of_local: HashSet<I> = local.iter().copied().collect();
    let of_site: HashSet<I> = site.iter().copied().collect();
    let there: Vec<I> = site
        .iter()
        .filter(|id| of_local.contains(id))
        .copied()
        .collect();
    let had: HashSet<I> = base.iter().copied().collect();
    if !there.iter().any(|id| had.contains(id)) {
        return there;
    }
    // One that both have but `base` has not was where the site has it.
    let old = base
        .iter()
        .filter(|id| of_local.contains(id) && of_site.contains(id));
    let old: Vec<I> = old.copied().collect();
    let index = places(&old);
    let mut gaps: Vec<Vec<I>> = vec![Vec::new(); old.len() + 1];
    let mut gap = 0;
    for id in &there {
        match index.get(id) {
            Some(at) => gap = at + 1,
            None => gaps[gap].push(*id),
        }
    }
    let was = fill(old, gaps);

    // By their places there from here on.
    let new: HashSet<usize> = (0..was.len()).filter(|n| !had.contains(&was[*n])).collect();
    let place = places(&was);
    let by_place = |ids: &[I]| {
        ids.iter()
            .filter_map(|id| place.get(id).copied())
            .collect::<Vec<_>>()
    };
    let (local, site) = (by_place(local), by_place(site));
    let mut out = Vec::with_capacity(was.len());
    // Each part that has the same lines on both sides is looked at alone.
    let (mut from, mut last) = (0, 0);
    for at in 0..was.len() {
        last = last.max(local[at]).max(site[at]);
        if last == at {
            let part =
                |side: &[usize]| side[from..=at].iter().map(|n| n - from).collect::<Vec<_>>();
            let new = (from..=at).filter(|n| new.contains(n)).map(|n| n - from);
            let order = part_order(&part(&local), &part(&site), &new.collect());
            out.extend(order.into_iter().map(|n| was[from + n]));
            from = at + 1;
        }
    }
    out
}

/// The same for the numbers from 0 on, which stood in their order, but for the `new` ones.
fn part_order(local: &[usize], site: &[usize], new: &HashSet<usize>) -> Vec<usize> {
    if local.is_sorted() || local == site {
        return site.to_vec();
    }
    if site.is_sorted() && new.is_empty() {
        return local.to_vec();
    }
    let at = |side: &[usize]| {
        let mut at = vec![0; side.len()];
        side.iter().enumerate().for_each(|(n, id)| at[*id] = n);
        at
    };
    let (here, there) = (at(local), at(site));
    // Which can have been moved on both sides, and to two places. These stand as on the site.
    let old = |side: &[usize]| {
        let old = side.iter().filter(|id| !new.contains(id));
        can_be_moved(&old.copied().collect::<Vec<_>>())
    };
    let (moved_here, moved_there) = (old(local), old(site));
    let apart = can_be_moved(&local.iter().map(|id| there[*id]).collect::<Vec<_>>());
    let apart: HashSet<usize> = apart.into_iter().map(|at| site[at]).collect();
    let twice =
        |id: &usize| moved_here.contains(id) && moved_there.contains(id) && apart.contains(id);
    let fixed = (0..site.len()).map(|id| new.contains(&id) || twice(&id));
    let fixed: Vec<bool> = fixed.collect();
    both_turned(&here, &there, &fixed).unwrap_or_else(|| {
        let not = moved_there.union(new).copied().collect();
        site_first(local, site, &here, &there, &fixed, &not)
    })
}

/// Those of the numbers that could be the ones that were moved, when as few as possible were.
fn can_be_moved(side: &[usize]) -> HashSet<usize> {
    // How long a run of growing numbers can be that ends with each, and that starts with it.
    let mut ends: Vec<usize> = Vec::new();
    let mut run = |n: usize| {
        let at = ends.partition_point(|end| *end < n);
        match ends.get_mut(at) {
            Some(end) => *end = n,
            None => ends.push(n),
        }
        at + 1
    };
    let until: Vec<usize> = side.iter().map(|n| run(*n)).collect();
    let longest = ends.len();
    let mut ends: Vec<usize> = Vec::new();
    let mut run = |n: usize| {
        let at = ends.partition_point(|end| *end > n);
        match ends.get_mut(at) {
            Some(end) => *end = n,
            None => ends.push(n),
        }
        at + 1
    };
    let mut from: Vec<usize> = side.iter().rev().map(|n| run(*n)).collect();
    from.reverse();
    // One that is in every longest run is alone at its place in it.
    let in_one = |at: &usize| until[*at] + from[*at] == longest + 1;
    let mut alone = vec![0; longest + 1];
    (0..side.len())
        .filter(in_one)
        .for_each(|at| alone[until[at]] += 1);
    let moved = (0..side.len()).filter(|at| !in_one(at) || alone[until[*at]] > 1);
    moved.map(|at| side[at]).collect()
}

/// The order in which those are turned that a side turned, and the `fixed` ones stand as on the site. `None` when there is none.
fn both_turned(here: &[usize], there: &[usize], fixed: &[bool]) -> Option<Vec<usize>> {
    // How many are before each. If no two have as many, that is the order.
    let mut before = vec![0; here.len()];
    for y in 0..here.len() {
        for x in 0..y {
            let only_site = fixed[x] || fixed[y];
            if there[x] > there[y] || (here[x] > here[y] && !only_site) {
                before[x] += 1;
            } else {
                before[y] += 1;
            }
        }
    }
    let mut order = vec![None; here.len()];
    for (id, before) in before.into_iter().enumerate() {
        if order[before].replace(id).is_some() {
            return None;
        }
    }
    order.into_iter().collect()
}

/// The site's order, with those that only this computer moved at their places here, as far as nothing is turned by it that stands
/// the same way on both sides. Those in `not` can have been moved there too.
fn site_first(
    local: &[usize],
    site: &[usize],
    here: &[usize],
    there: &[usize],
    fixed: &[bool],
    not: &HashSet<usize>,
) -> Vec<usize> {
    let was: Vec<usize> = (0..site.len()).collect();
    let others = local.iter().filter(|id| !not.contains(id));
    let mut taken = moved(&was, &others.copied().collect::<Vec<_>>());
    // Those for which there is no place here. They stand as on the site.
    let mut back: HashSet<usize> = HashSet::new();
    loop {
        let stay = site.iter().filter(|id| !taken.contains(id));
        let stay: Vec<usize> = stay.copied().collect();
        // Whether `a` has to be before `b`, a moved one. `None` if it does not matter.
        let before = |a: usize, b: usize| {
            let (h, t) = (here[a] < here[b], there[a] < there[b]);
            if h == t || t != (a < b) || fixed[a] {
                return Some(t);
            }
            (!back.contains(&a)).then_some(h)
        };
        let index = places(&stay);
        let mut gaps: Vec<Vec<usize>> = vec![Vec::new(); stay.len() + 1];
        let mut no_place = HashSet::new();
        let (mut gap, mut first) = (0, 0);
        for id in local {
            if let Some(at) = index.get(id) {
                gap = at + 1;
                continue;
            }
            // The first and the last gap it can be in. Those that were moved stand to each other as here.
            let (mut from, mut to) = (first, stay.len());
            for (at, other) in stay.iter().enumerate() {
                match before(*other, *id) {
                    Some(true) => from = from.max(at + 1),
                    Some(false) => to = to.min(at),
                    None => {}
                }
            }
            if from > to {
                no_place.insert(*id);
                continue;
            }
            gap = gap.clamp(from, to);
            first = gap;
            gaps[gap].push(*id);
        }
        if no_place.is_empty() {
            return fill(stay, gaps);
        }
        taken.retain(|id| !no_place.contains(id));
        back.extend(no_place);
    }
}

// ---- Folders ----

/// REQ-1157 for the folders themselves. First what became of each one, then those of one name become one: the site's, when it
/// has one of them, so that the ids there stay.
pub fn merge_folders(base: &[Folder], local: &[Folder], site: &[Folder]) -> Vec<Folder> {
    let find = |folders: &[Folder], id| folders.iter().find(|f| f.id == id).cloned();
    let all = |f: &Folder| [f.id].into_iter().chain(f.also.clone()).collect::<Vec<_>>();
    let every = |folders: &[Folder]| folders.iter().flat_map(all).collect::<HashSet<_>>();
    // Whether an id is deleted is asked for each by itself: one that became a part of another folder is not.
    let (b, l, s) = (every(base), every(local), every(site));
    let stays = |id: &FolderId| !b.contains(id) || (l.contains(id) && s.contains(id));
    // What is left of each folder. When its own id was deleted, the first of the others stands for it.
    let left = |folders: &[Folder]| -> Vec<Folder> {
        let left = folders.iter().filter_map(|f| {
            let mut ids = all(f).into_iter().filter(stays);
            Some(Folder {
                id: ids.next()?,
                name: f.name.clone(),
                also: ids.collect(),
            })
        });
        left.collect()
    };
    let (left_here, left_there) = (left(local), left(site));
    let ids = |folders: &[Folder]| folders.iter().map(|f| f.id).collect::<Vec<_>>();
    let (here, there) = (ids(&left_here), ids(&left_there));
    let only_here = here.iter().filter(|id| !there.contains(id));

    let mut out: Vec<Folder> = Vec::with_capacity(here.len() + there.len());
    for id in there.iter().chain(only_here).copied() {
        let parts = [find(&left_there, id), find(&left_here, id)];
        let also = parts.into_iter().flatten().flat_map(|f| f.also).collect();
        let name = String::new();
        out.push(Folder { id, name, also });
    }
    // An id that only stands for a deleted folder gives way to a folder's own.
    let own = |folders: &[Folder], id| folders.iter().any(|f| f.id == id);
    // Of the site's, one that this computer made a part of another comes after that other.
    let part = |id| local.iter().any(|f| f.also.contains(&id));
    let mut out = join_ids(out, |id| match (own(site, id), own(local, id)) {
        (true, _) => u8::from(part(id)),
        (_, true) => 2,
        _ => 3,
    });
    for folder in &mut out {
        folder.name = folder_name(folder, base, local, site);
    }
    let mut out = join_names(out);
    // As with the lines, the order is that of those that are left. One that became a part of another says where that one is.
    let whole = out
        .iter()
        .flat_map(|f| all(f).into_iter().map(|id| (id, f.id)));
    let whole: HashMap<FolderId, FolderId> = whole.collect();
    let places = |ids: &[FolderId]| -> Vec<FolderId> {
        let own = |id: &&FolderId| whole.get(id) == Some(*id) || !ids.contains(&whole[id]);
        let mut seen = HashSet::new();
        let ids = ids.iter().filter(own).map(|id| whole[id]);
        ids.filter(|id| seen.insert(*id)).collect()
    };
    let had = places(&ids(&left(base)));
    let order = merge_order(
        &had,
        &places(&here),
        &places(&there),
        &whole.values().copied().collect(),
    );
    let places: HashMap<FolderId, usize> = order.into_iter().zip(0..).collect();
    out.sort_by_key(|f| places.get(&f.id).copied());
    out
}

/// The name of a folder with all its ids: the one that a side gave it, the site's when both did.
fn folder_name(folder: &Folder, base: &[Folder], local: &[Folder], site: &[Folder]) -> String {
    let holds = |f: &Folder, id: FolderId| f.id == id || f.also.contains(&id);
    // Whether the side renamed it. `None` when it was not there before. A new one that others were made parts of was called what
    // they were: folders become one by their name.
    let renamed = |f: &Folder| {
        let (parts, deleted): (Vec<FolderId>, Vec<FolderId>) =
            f.also.iter().partition(|id| holds(folder, **id));
        let mut ids = [f.id].into_iter().chain(parts).chain(deleted);
        let was = ids.find_map(|id| base.iter().find(|f| holds(f, id)));
        was.map(|was| was.name != f.name)
    };
    // The folder that a side has for it: the one with its id, else the one that has it, else any part, a renamed one first.
    let of = |side: &[Folder]| {
        let part = |f: &&Folder| holds(folder, f.id) || f.also.iter().any(|id| holds(folder, *id));
        let best = |f: &&Folder| {
            let other = f.id != folder.id;
            (other, !holds(f, folder.id), renamed(f) != Some(true))
        };
        side.iter().filter(part).min_by_key(best).cloned()
    };
    // Whether one of its parts has another name on the side than before, if only by becoming a part of another folder.
    let other = |f: &Folder| {
        let ids = [f.id].into_iter().chain(f.also.iter().copied());
        let mut had = ids.filter_map(|id| base.iter().find(|b| holds(folder, id) && holds(b, id)));
        had.any(|had| had.name != f.name)
    };
    let one = match (of(local), of(site)) {
        (Some(l), Some(s)) if renamed(&s) == Some(false) => match renamed(&l) {
            Some(true) => Some(l),
            Some(false) if other(&l) && !other(&s) => Some(l),
            _ => Some(s),
        },
        (l, s) => s.or(l),
    };
    one.map(|f| f.name).unwrap_or_default()
}

/// Makes one of the folders that one side made one already. The one with the lowest `rank` is the one that stays.
fn join_ids(folders: Vec<Folder>, rank: impl Fn(FolderId) -> u8) -> Vec<Folder> {
    let places = folders.iter().enumerate().map(|(at, f)| (f.id, at));
    let places: HashMap<FolderId, usize> = places.collect();
    // By rank, each in its order: the first of those that become one keeps its id.
    let mut folders = folders;
    let first = |f: &Folder| (rank(f.id), places[&f.id]);
    folders.sort_by_key(first);

    // Which folders share an id, directly or by a third one.
    let mut out: Vec<Folder> = Vec::with_capacity(places.len());
    for mut folder in folders {
        let ids: HashSet<FolderId> = folder.also.iter().copied().chain([folder.id]).collect();
        let shares = |f: &Folder| ids.contains(&f.id) || f.also.iter().any(|id| ids.contains(id));
        let (mut same, others): (Vec<_>, Vec<_>) = out.into_iter().partition(shares);
        same.sort_by_key(first);
        out = others;
        let mut same = same.into_iter();
        if let Some(mut one) = same.next() {
            same.chain([folder]).for_each(|f| absorb(&mut one, f));
            folder = one;
        }
        out.push(folder);
    }
    out.sort_by_key(first);
    out
}

/// Makes one of the folders that have one name: the first of them. That comes after what each folder is, as a name can be another
/// folder's by now.
fn join_names(folders: Vec<Folder>) -> Vec<Folder> {
    let mut named: Vec<Folder> = Vec::with_capacity(folders.len());
    for folder in folders {
        let name = folder.name.to_lowercase();
        match named.iter_mut().find(|f| f.name.to_lowercase() == name) {
            Some(one) => absorb(one, folder),
            None => named.push(folder),
        }
    }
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
