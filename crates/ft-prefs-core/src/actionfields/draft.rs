//! The 动作 page's engine draft (G1-4, R3): the row the name and template fields were filled from. What was typed on a
//! row is saved onto that row or onto none. The page's own edit carries the row along once, from the list it was
//! applied to; a list changed elsewhere keeps the row only where it can be told with certainty, and drops it otherwise.

use ft_actions_core::settings::ActionSettings;

use super::ActionsEdit;

/// An engine row as the draft compares it: name, template and switch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub name: String,
    pub template: String,
    pub enabled: bool,
}

/// `a`'s engines as rows, in order.
pub fn rows(a: &ActionSettings) -> Vec<Row> {
    a.engines.iter().map(|e| Row { name: e.name().to_string(), template: e.template.as_str().to_string(), enabled: e.enabled }).collect()
}

/// Row `row` of `list` (the list as it was when the row was last known).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    pub row: usize,
    pub list: Vec<Row>,
}

impl Draft {
    /// The draft of row `row` of `list`; `None` when there is no such row.
    pub fn of(list: Vec<Row>, row: usize) -> Option<Draft> {
        (row < list.len()).then_some(Draft { row, list })
    }

    /// The draft against `now`, a list changed elsewhere: the same list keeps the row. Otherwise the row is kept only
    /// where its name and template were the only such pair before and are the only such pair in `now`, with the same
    /// switch; anything else drops it. Rows that differ only in their switch are not told apart by it: two of them
    /// switched the other way round elsewhere would look like the same row.
    pub fn against(self, now: &[Row]) -> Option<Draft> {
        if self.list == now {
            return Some(self);
        }
        let mine = self.list.get(self.row)?;
        let pair = |r: &&Row| r.name == mine.name && r.template == mine.template;
        if self.list.iter().filter(pair).count() != 1 {
            return None;
        }
        let mut found = now.iter().enumerate().filter(|(_, r)| pair(r)).map(|(i, _)| i);
        match (found.next(), found.next()) {
            (Some(i), None) if now[i] == *mine => Some(Draft { row: i, list: now.to_vec() }),
            _ => None,
        }
    }

    /// The draft after the page's own engine edit `edit`, applied to `before` (the list the page showed) and saved as
    /// `after`. The row is carried once, by the edit's own indices: a move follows the row, a removal of it or 恢复默认
    /// drops it, 保存修改 and 新增 make their row the draft. A draft taken from another list is first held
    /// [`against`](Draft::against) `before`. The row it lands on must hold what the draft's row held (with the switch
    /// turned where the edit turned it), or the draft is dropped.
    pub fn after_edit(self, edit: &ActionsEdit, before: &[Row], after: &[Row]) -> Option<Draft> {
        if let ActionsEdit::AddEngine { .. } = edit {
            return Draft::of(after.to_vec(), after.len().checked_sub(1)?);
        }
        let d = self.against(before)?;
        let r = d.row;
        let mut expect = before.get(r)?.clone();
        let row = match *edit {
            ActionsEdit::SetEngine { index, .. } => return Draft::of(after.to_vec(), index),
            ActionsEdit::DefaultEngines => return None,
            ActionsEdit::RemoveEngine { index: i, .. } if i == r => return None,
            ActionsEdit::RemoveEngine { index: i, .. } if i < r => r - 1,
            ActionsEdit::MoveEngine { index, up, .. } => {
                let other = if up { index.checked_sub(1) } else { Some(index + 1) };
                match other {
                    Some(o) if r == index => o,
                    Some(o) if r == o => index,
                    _ => r,
                }
            }
            ActionsEdit::PlaceEngine { index, to, .. } => {
                if to >= after.len() || index == to {
                    r
                } else if r == index {
                    to
                } else if index < r && to >= r {
                    r - 1
                } else if index > r && to <= r {
                    r + 1
                } else {
                    r
                }
            }
            ActionsEdit::ToggleEngine { index: i, .. } => {
                if i == r {
                    expect.enabled = !expect.enabled;
                }
                r
            }
            _ => r,
        };
        (after.get(row) == Some(&expect)).then(|| Draft { row, list: after.to_vec() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(name: &str) -> Row {
        Row { name: name.to_string(), template: format!("https://{name}/?q=%s"), enabled: true }
    }

    fn list(names: &[&str]) -> Vec<Row> {
        names.iter().map(|n| row(n)).collect()
    }

    #[test]
    fn removing_row_0_of_two_equal_rows_after_typing_on_it_drops_the_draft() {
        // The reviewer's first case: [必应, Google, 百度, 必应], row 0 typed on, then 删除.
        let before = list(&["必应", "Google", "百度", "必应"]);
        let after = list(&["Google", "百度", "必应"]);
        let d = Draft::of(before.clone(), 0).unwrap();
        let remove = ActionsEdit::RemoveEngine { index: 0, was: before[0].clone() };
        assert_eq!(d.clone().after_edit(&remove, &before, &after), None, "removed with its row");
        // And the list shown again after the edit cannot bring it back on the other 必应.
        assert_eq!(d.against(&after), None, "one of two equal rows before: dropped");
    }

    #[test]
    fn moving_a_down_in_a_b_then_saving_saves_onto_a() {
        // The reviewer's second case: [A, B], A typed on, 下移, then 保存修改.
        let before = list(&["A", "B"]);
        let after = list(&["B", "A"]);
        let down = ActionsEdit::MoveEngine { index: 0, up: false, was: before[0].clone() };
        let d = Draft::of(before.clone(), 0).unwrap().after_edit(&down, &before, &after).unwrap();
        assert_eq!(d.row, 1, "the draft follows A");
        // The list shown again after the move does not move it a second time.
        assert_eq!(d.clone().against(&after), Some(d.clone()));
        let save = ActionsEdit::SetEngine { index: d.row, was: after[d.row].clone(), name: "A2".into(), template: "https://A2/?q=%s".into() };
        let saved = list(&["B", "A2"]);
        assert_eq!(d.after_edit(&save, &after, &saved).map(|d| d.row), Some(1), "saved onto A's row");
    }

    /// A drag's place carries the draft as the move does: the dragged row goes to its new place, a row between
    /// shifts, a row outside the span stays.
    #[test]
    fn a_dragged_row_carries_the_draft_and_shifts_the_rows_between() {
        let before = list(&["A", "B", "C", "D"]);
        let after = list(&["B", "C", "A", "D"]);
        let place = ActionsEdit::PlaceEngine { index: 0, to: 2, was: before[0].clone() };
        let at = |r: usize| Draft::of(before.clone(), r).unwrap().after_edit(&place, &before, &after).map(|d| d.row);
        assert_eq!(at(0), Some(2), "A follows the drag");
        assert_eq!(at(1), Some(0), "B shifts up");
        assert_eq!(at(2), Some(1), "C shifts up");
        assert_eq!(at(3), Some(3), "D stays");
        let after = list(&["D", "A", "B", "C"]);
        let place = ActionsEdit::PlaceEngine { index: 3, to: 0, was: before[3].clone() };
        let at = |r: usize| Draft::of(before.clone(), r).unwrap().after_edit(&place, &before, &after).map(|d| d.row);
        assert_eq!((at(3), at(0), at(2)), (Some(0), Some(1), Some(3)), "D first, the others down one");
    }

    #[test]
    fn a_list_changed_elsewhere_keeps_the_draft_only_where_it_can_be_told() {
        let before = list(&["A", "B", "C"]);
        let d = Draft::of(before.clone(), 1).unwrap();
        assert_eq!(d.clone().against(&list(&["C", "B", "A"])).map(|d| d.row), Some(1), "found once");
        assert_eq!(d.clone().against(&list(&["A", "C"])), None, "gone");
        assert_eq!(d.clone().against(&list(&["B", "A", "B"])), None, "two equal rows after");
        let mut off = before.clone();
        off[1].enabled = false;
        assert_eq!(d.against(&off), None, "its switch turned elsewhere: cannot tell");
        // Two rows of one name and template, one off: the switches turned the other way round elsewhere.
        let mut two = list(&["A", "B", "A"]);
        two[0].enabled = false;
        let mut swapped = two.clone();
        swapped[0].enabled = true;
        swapped[2].enabled = false;
        assert_eq!(Draft::of(two, 0).unwrap().against(&swapped), None, "one name and template twice: dropped");
    }

    /// A small deterministic generator, so a failing sequence can be run again by its seed.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn below(&mut self, n: usize) -> usize {
            (self.next() % n as u64) as usize
        }
    }

    /// Rows from a three-name alphabet, so equal rows are common.
    fn random_row(r: &mut Rng) -> Row {
        Row { enabled: r.below(4) != 0, ..row(["必应", "Google", "百度"][r.below(3)]) }
    }

    /// The list with an identity for each row, which the page never sees: the property is about identities.
    type Model = Vec<(u64, Row)>;

    fn visible(m: &Model) -> Vec<Row> {
        m.iter().map(|(_, r)| r.clone()).collect()
    }

    /// The page's edit applied to the list as it stands, as `actionfields::apply` applies engine edits: an edit that
    /// names a row is stale unless that row is still at its index. `Ok(true)`: the list changed.
    fn apply_rows(m: &mut Model, edit: &ActionsEdit, fresh: &mut impl FnMut(Row) -> (u64, Row), defaults: Vec<Row>) -> Result<bool, ()> {
        let at = |m: &Model, i: usize, was: &Row| if m.get(i).map(|(_, r)| r) == Some(was) { Ok(i) } else { Err(()) };
        match edit {
            ActionsEdit::RemoveEngine { index, was } => {
                let i = at(m, *index, was)?;
                m.remove(i);
            }
            ActionsEdit::MoveEngine { index, up, was } => {
                let i = at(m, *index, was)?;
                let j = if *up { i.checked_sub(1) } else { Some(i + 1).filter(|j| *j < m.len()) };
                let Some(j) = j else { return Ok(false) };
                m.swap(i, j);
            }
            ActionsEdit::ToggleEngine { index, was } => {
                let i = at(m, *index, was)?;
                m[i].1.enabled = !m[i].1.enabled;
            }
            ActionsEdit::SetEngine { index, was, name, template } => {
                let i = at(m, *index, was)?;
                if m[i].1.name == *name && m[i].1.template == *template {
                    return Ok(false);
                }
                m[i].1.name = name.clone();
                m[i].1.template = template.clone();
            }
            ActionsEdit::AddEngine { name, template } => m.push(fresh(Row { name: name.clone(), template: template.clone(), enabled: true })),
            ActionsEdit::DefaultEngines => *m = defaults.into_iter().map(&mut *fresh).collect(),
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// The draft held against `now` (the page shows a changed list), checked against identities: its own row; or the
    /// list as it was (the file holds only what each row holds, so a change among equal rows leaves it as it was, and
    /// a save onto any of them writes the same file); or, when its row went and one equal to it came in the same
    /// change, that one: nothing the page can see tells the two apart, and it holds what was typed on. Returns the
    /// draft with the identity it is on now.
    fn hold_against(d: Draft, id: u64, m: &Model, log: &[String], seed: u64) -> Option<(Draft, u64)> {
        let mine = d.list[d.row].clone();
        let now = visible(m);
        let unchanged = d.list == now;
        let d = d.against(&now)?;
        let same = m[d.row].0 == id || unchanged || (!m.iter().any(|(i, _)| *i == id) && m[d.row].1 == mine);
        assert!(same, "seed {seed}: the draft landed on another row\n{log:#?}");
        let now_id = m[d.row].0;
        Some((d, now_id))
    }

    #[test]
    fn random_lists_with_equal_rows_never_carry_a_draft_onto_another_row() {
        let (runs, steps) = (5000u64, 40);
        let (mut kept, mut dropped, mut outside, mut stale) = (0usize, 0usize, 0usize, 0usize);
        for seed in 1..=runs {
            let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
            let mut next_id = 0u64;
            let mut fresh = |row: Row| {
                next_id += 1;
                (next_id, row)
            };
            let mut m: Model = (0..1 + r.below(5)).map(|_| fresh(random_row(&mut r))).collect();
            // What the page shows. After a change elsewhere it can lag the list until the page shows the list again,
            // so edits are built from an older snapshot than the one they are applied to.
            let mut shown: Model = m.clone();
            // The draft and the identity of the row it was typed on.
            let mut draft: Option<(Draft, u64)> = None;
            let mut log = Vec::new();
            for _ in 0..steps {
                if draft.is_none() && !shown.is_empty() && r.below(2) == 0 {
                    let i = r.below(shown.len());
                    draft = Some((Draft::of(visible(&shown), i).unwrap(), shown[i].0));
                    log.push(format!("type on row {i} of {:?}", visible(&shown)));
                    continue;
                }
                let sv = visible(&shown);
                let n = sv.len();
                let was = |i: usize| sv[i].clone();
                let local = match r.below(8) {
                    0 if n > 0 => {
                        let i = r.below(n);
                        Some(ActionsEdit::RemoveEngine { index: i, was: was(i) })
                    }
                    1 if n > 1 => {
                        let index = r.below(n);
                        Some(ActionsEdit::MoveEngine { index, up: index == n - 1 || (index > 0 && r.below(2) == 0), was: was(index) })
                    }
                    2 if n > 0 => {
                        let i = r.below(n);
                        Some(ActionsEdit::ToggleEngine { index: i, was: was(i) })
                    }
                    3 => {
                        let w = random_row(&mut r);
                        Some(ActionsEdit::AddEngine { name: w.name, template: w.template })
                    }
                    4 if n > 0 => {
                        // 保存修改 goes only onto the draft's row as shown, as the page allows it.
                        draft.as_ref().and_then(|(d, _)| d.clone().against(&sv)).map(|d| {
                            let w = random_row(&mut r);
                            ActionsEdit::SetEngine { index: d.row, was: was(d.row), name: w.name, template: w.template }
                        })
                    }
                    5 if r.below(4) == 0 => Some(ActionsEdit::DefaultEngines),
                    _ => None,
                };
                if let Some(edit) = local {
                    let before = visible(&m);
                    let pre = m.clone();
                    let defaults = (0..3).map(|_| random_row(&mut r)).collect();
                    let applied = apply_rows(&mut m, &edit, &mut fresh, defaults);
                    log.push(format!("{edit:?} on {:?} -> {applied:?} {:?}", before, visible(&m)));
                    match applied {
                        Ok(true) => {
                            // The page's own edit: the draft is held against the list it was applied to, then carried
                            // once by the edit's indices.
                            let held = draft.take().and_then(|(d, id)| hold_against(d, id, &pre, &log, seed));
                            let after = visible(&m);
                            let carried = match (&edit, held) {
                                (ActionsEdit::AddEngine { .. }, _) => Draft::of(after.clone(), after.len() - 1).map(|d| (d, m[m.len() - 1].0)),
                                (_, Some((d, id))) => d.after_edit(&edit, &before, &after).map(|d| (d, id)),
                                (_, None) => None,
                            };
                            if let Some((d, id)) = &carried {
                                assert_eq!(m[d.row].0, *id, "seed {seed}: the edit carried the draft onto another row\n{log:#?}");
                            }
                            draft = carried;
                        }
                        Ok(false) => {
                            // Nothing changed: the page shows the list as it stands.
                            draft = draft.take().and_then(|(d, id)| hold_against(d, id, &m, &log, seed));
                        }
                        Err(()) => {
                            // Stale: nothing changed; the page shows the list as it stands and the ordinary rule
                            // remaps or clears the draft.
                            stale += 1;
                            draft = draft.take().and_then(|(d, id)| hold_against(d, id, &m, &log, seed));
                        }
                    }
                    shown = m.clone();
                } else {
                    // A change elsewhere: rows reordered, some removed, some switched, some added (equal ones too).
                    outside += 1;
                    for _ in 0..1 + r.below(3) {
                        let n = m.len();
                        match r.below(5) {
                            0 if n > 1 => {
                                let (a, b) = (r.below(n), r.below(n));
                                m.swap(a, b);
                            }
                            1 if n > 0 => {
                                m.remove(r.below(n));
                            }
                            2 if n > 0 => {
                                let i = r.below(n);
                                m[i].1.enabled = !m[i].1.enabled;
                            }
                            3 if n > 0 => {
                                // A copy of a row: equal content, another row.
                                let c = m[r.below(n)].1.clone();
                                let e = fresh(c);
                                m.insert(r.below(n + 1), e);
                            }
                            _ => {
                                let e = fresh(random_row(&mut r));
                                m.insert(r.below(n + 1), e);
                            }
                        }
                    }
                    log.push(format!("elsewhere -> {:?}", visible(&m)));
                    // The page shows it at once, or only later (it lags until the next edit).
                    if r.below(2) == 0 {
                        draft = draft.take().and_then(|(d, id)| hold_against(d, id, &m, &log, seed));
                        shown = m.clone();
                        log.push("the page shows it".to_string());
                    }
                }
                if draft.is_some() {
                    kept += 1;
                } else {
                    dropped += 1;
                }
            }
        }
        assert!(kept > 10_000 && dropped > 10_000 && stale > 1_000, "kept ({kept}), dropped ({dropped}) and stale ({stale}) were all exercised");
        println!("{runs} sequences of {steps} steps: {outside} changes elsewhere, {stale} edits refused as stale; a draft kept after {kept} steps, none after {dropped}");
    }
}
