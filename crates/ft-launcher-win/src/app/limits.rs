//! Clipboard history limits when importing settings or restoring defaults.

use super::*;

/// The clipboard history's three limits in an import or a restore (04's integration with PR 9, the owner's item 26):
/// the journal writes `clipboard.json` with the limits as stored ([`replace_settings`]); the run that finished the
/// files then applies the wanted ones once through [`pr9::apply_agreed`]. A start never applies them: its notice says
/// they may not have been applied (J5c's rule, a second time). The wanted triple is kept for every run (fix round 3,
/// L2); what the confirm step said of it is `asked`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct LimitsStep {
    wanted: ft_prefs_core::cliphold::Limits,
    asked: LimitsAsked,
    /// The stored limits the question was asked on (fix round 4, M1): changed since, its answer is not used.
    seen: ft_prefs_core::cliphold::Limits,
}

/// What the confirm step said of the clipboard history's limits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LimitsAsked {
    /// The wanted limits were the stored ones: nothing.
    Nothing,
    /// This many items go (0: none); the person's yes agreed to it.
    Count(usize),
    /// The count could not be had (L3, a raise too): the limits were said to stay.
    Unknown,
}

/// How many times the count may move before the step gives up, as PR 9's own step (cliphold's rounds).
const LIMITS_ROUNDS: usize = 4;

/// What the limits step needs from the app; [`AppLimits`] in the program, a fake in the tests.
trait LimitsHost {
    /// The clipboard settings in effect now, after the links were drained.
    fn clip(&mut self) -> Option<ClipSettings>;
    /// How many items `new` would remove now; `None` when that cannot be had.
    fn count(&mut self, new: ClipSettings) -> Option<usize>;
    /// PR 9's step with the count the person agreed to.
    fn apply(&mut self, new: ClipSettings, count: usize) -> pr9::Agreed;
}

struct AppLimits;

impl LimitsHost for AppLimits {
    fn clip(&mut self) -> Option<ClipSettings> {
        drain_mailboxes();
        with(|a| a.clip)
    }
    fn count(&mut self, new: ClipSettings) -> Option<usize> {
        pr9::removal_count(new)
    }
    fn apply(&mut self, new: ClipSettings, count: usize) -> pr9::Agreed {
        pr9::apply_agreed(new, count)
    }
}

impl LimitsStep {
    /// For the clipboard settings an import or a restore brings, against the stored ones.
    pub(super) fn of(wanted: &ClipSettings) -> Option<LimitsStep> {
        LimitsStep::with_host(wanted, &mut AppLimits)
    }

    fn with_host(wanted: &ClipSettings, host: &mut impl LimitsHost) -> Option<LimitsStep> {
        use ft_prefs_core::cliphold::Limits;
        let stored = host.clip()?;
        let want = Limits::of(wanted);
        let asked = if want == Limits::of(&stored) {
            LimitsAsked::Nothing
        } else {
            match host.count(want.on(stored)) {
                Some(n) => LimitsAsked::Count(n),
                None => LimitsAsked::Unknown,
            }
        };
        Some(LimitsStep { wanted: want, asked, seen: Limits::of(&stored) })
    }

    /// Whether the question says that items of the clipboard history go (G2 2): then it does not also say the history
    /// is unaffected.
    pub(super) fn removes(self) -> bool {
        matches!(self.asked, LimitsAsked::Count(n) if n > 0)
    }

    /// What the confirm step adds to its question.
    pub(super) fn ask_line(self) -> String {
        match self.asked {
            LimitsAsked::Count(n) if n > 0 => pr9::text::remove(n),
            LimitsAsked::Unknown => ft_prefs_core::backup::text::LIMITS_UNKNOWN.to_string(),
            _ => String::new(),
        }
    }

    /// After the files: the line for the notice when the limits did not become the wanted ones.
    pub(super) fn apply(self, ask: &mut dyn FnMut(&str) -> bool) -> String {
        self.apply_with(&mut AppLimits, ask)
    }

    /// L2: decided here, on the settings in effect now (PR 9's step guards them by their generation): equal to the
    /// wanted limits, nothing to do; otherwise the count first. Unknown keeps the limits and says so, a raise too
    /// (L3); zero applies; a positive count the person has not agreed to is asked first. A count that moved is asked
    /// again only while another attempt remains (G2 3).
    ///
    /// Fix round 4. M2: a question that said the count is unknown promised the limits stay; they stay for the run,
    /// also when a count can be had by now. M1: the value handed to PR 9 is built on the settings read after the last
    /// question, so a field changed from outside meanwhile (recording switched off) is carried, not overwritten; an
    /// answer given on limits that changed from outside since is not used: asked again on the new count while a round
    /// remains, else the limits are kept.
    fn apply_with(self, host: &mut impl LimitsHost, ask: &mut dyn FnMut(&str) -> bool) -> String {
        use ft_prefs_core::backup::text;
        use ft_prefs_core::cliphold::Limits;
        let not_saved = || lang::sentences([pr9::text::NOT_SAVED.s(), text::LIMITS_KEPT.s()]);
        if self.asked == LimitsAsked::Unknown {
            let Some(base) = host.clip() else { return not_saved() };
            if Limits::of(&base) == self.wanted {
                return String::new();
            }
            log("settings replace: the question said the count is unknown; the clipboard limits stay as stored");
            return text::LIMITS_UNKNOWN_KEPT.to_string();
        }
        let mut agreed = match self.asked {
            LimitsAsked::Count(n) => Some(n),
            LimitsAsked::Nothing | LimitsAsked::Unknown => None,
        };
        let mut seen = self.seen;
        for _ in 0..LIMITS_ROUNDS {
            let Some(base) = host.clip() else { return not_saved() };
            if Limits::of(&base) != seen {
                // The limits the last answer was given on changed from outside: that answer is not used.
                agreed = None;
                seen = Limits::of(&base);
            }
            let mut new = self.wanted.on(base);
            if Limits::of(&new) == Limits::of(&base) {
                return String::new();
            }
            let Some(n) = host.count(new) else {
                log("settings replace: the clipboard limits differ and the count is unknown; kept as stored");
                return text::LIMITS_UNKNOWN_KEPT.to_string();
            };
            if n > 0 && agreed != Some(n) {
                log(&format!("settings replace: the clipboard limits would remove {n} items; asked"));
                if !ask(&pr9::text::remove(n)) {
                    return text::LIMITS_KEPT.to_string();
                }
                agreed = Some(n);
                // M1: the settings again after the question; the value is built on them.
                let Some(now) = host.clip() else { return not_saved() };
                if Limits::of(&now) != seen {
                    log("settings replace: the clipboard limits changed from outside while asked; not applied on that answer");
                    continue;
                }
                new = self.wanted.on(now);
            }
            match host.apply(new, n) {
                pr9::Agreed::Applied => {
                    log(&format!("settings replace: the clipboard limits applied ({n} items removed at most)"));
                    return String::new();
                }
                pr9::Agreed::Recount(m) => log(&format!("settings replace: the clipboard count moved to {m}")),
                // PR 9's own reason: the new limits stayed stored, held (G2 2).
                pr9::Agreed::NotDone(why) if why == pr9::text::WAITING => {
                    log("settings replace: the clipboard limits stored and held");
                    return why.to_string();
                }
                pr9::Agreed::NotDone(why) => {
                    log(&format!("settings replace: the clipboard limits not applied: {why}"));
                    return lang::sentences([why, text::LIMITS_KEPT.s()]);
                }
            }
        }
        if host.clip().is_some_and(|c| Limits::of(&c) == self.wanted) {
            return String::new();
        }
        lang::sentences([pr9::text::BUSY.s(), text::LIMITS_KEPT.s()])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fix round 3: the app as the limits step sees it. `clips` are the settings in effect at each read (the last
    /// one stays); `counts` the engine's counts at each lookup (`None`: no engine, or the lookup failed; the last
    /// one stays); `answers` PR 9's step's answers in turn. Every question, count lookup and step is recorded.
    struct FakeLimits {
        clips: Vec<ClipSettings>,
        counts: Vec<Option<usize>>,
        answers: Vec<pr9::Agreed>,
        applied: Vec<(ClipSettings, usize)>,
    }

    impl FakeLimits {
        fn new(clips: Vec<ClipSettings>, counts: Vec<Option<usize>>, answers: Vec<pr9::Agreed>) -> FakeLimits {
            FakeLimits { clips, counts, answers, applied: Vec::new() }
        }
    }

    impl LimitsHost for FakeLimits {
        fn clip(&mut self) -> Option<ClipSettings> {
            let c = self.clips[0];
            if self.clips.len() > 1 {
                self.clips.remove(0);
            }
            Some(c)
        }
        fn count(&mut self, _new: ClipSettings) -> Option<usize> {
            let n = self.counts[0];
            if self.counts.len() > 1 {
                self.counts.remove(0);
            }
            n
        }
        fn apply(&mut self, new: ClipSettings, count: usize) -> pr9::Agreed {
            self.applied.push((new, count));
            if self.answers.is_empty() {
                return pr9::Agreed::Applied;
            }
            self.answers.remove(0)
        }
    }

    fn items(n: u32) -> ClipSettings {
        ClipSettings { max_items: n, ..ClipSettings::default() }
    }

    /// Runs the step decided at the question (`at_question`, against the first read) and then at the limits step;
    /// the questions asked after the files, answered with `yes`, and the result line.
    fn run(wanted: ClipSettings, host: &mut FakeLimits, yes: bool) -> (LimitsStep, Vec<String>, String) {
        let step = LimitsStep::with_host(&wanted, host).unwrap();
        let mut asked = Vec::new();
        let line = step.apply_with(host, &mut |q: &str| {
            asked.push(q.to_string());
            yes
        });
        (step, asked, line)
    }

    /// L2: the backup and the app both at 100 when the question is asked, so it says nothing of the limits; 200 is
    /// accepted from outside while it is open. At the limits step 100 differs from 200: the count step runs (here 50
    /// go, asked, agreed) and 100 is applied through PR 9's step; declined, the result says the limits were kept.
    #[test]
    fn l2_the_limits_are_decided_at_the_step_on_the_settings_then() {
        for yes in [true, false] {
            let mut host = FakeLimits::new(vec![items(100), items(200)], vec![Some(50)], Vec::new());
            let (step, asked, line) = run(items(100), &mut host, yes);
            assert_eq!(step.asked, LimitsAsked::Nothing, "equal at the question");
            assert_eq!(asked, vec![pr9::text::remove(50)], "yes {yes}");
            if yes {
                assert_eq!(host.applied, vec![(items(100), 50)]);
                assert_eq!(line, "");
            } else {
                assert!(host.applied.is_empty());
                assert_eq!(line, ft_prefs_core::backup::text::LIMITS_KEPT);
            }
        }
        // Equal at the step: nothing to do.
        let mut host = FakeLimits::new(vec![items(100)], vec![Some(0)], Vec::new());
        let (_, asked, line) = run(items(100), &mut host, true);
        assert!(asked.is_empty() && host.applied.is_empty() && line.is_empty());
    }

    /// L3: no engine (the count cannot be had) and a raise: the question carries the unknown-count line, the step
    /// keeps the limits and says so, and PR 9's step is never called. A raise under a hold, where the engine still
    /// runs on a higher record, counts what it removes: positive, it is asked like a lowering.
    #[test]
    fn l3_an_unknown_count_keeps_the_limits_also_for_a_raise() {
        use ft_prefs_core::backup::text;
        let mut host = FakeLimits::new(vec![items(100)], vec![None], Vec::new());
        let (step, asked, line) = run(items(200), &mut host, true);
        assert_eq!(step.asked, LimitsAsked::Unknown);
        assert_eq!(step.ask_line(), text::LIMITS_UNKNOWN);
        assert!(!step.removes());
        assert!(asked.is_empty() && host.applied.is_empty());
        assert_eq!(line, text::LIMITS_UNKNOWN_KEPT);
        // Known at the question, unknown at the step: kept and told as well.
        let mut host = FakeLimits::new(vec![items(100)], vec![Some(0), None], Vec::new());
        let (_, _, line) = run(items(200), &mut host, true);
        assert!(host.applied.is_empty());
        assert_eq!(line, text::LIMITS_UNKNOWN_KEPT);
        // A raise under a hold: 30 would go; the question says so, agreed at the question, applied with 30.
        let mut host = FakeLimits::new(vec![items(100)], vec![Some(30)], Vec::new());
        let (step, asked, line) = run(items(200), &mut host, true);
        assert_eq!(step.asked, LimitsAsked::Count(30));
        assert!(step.removes());
        assert_eq!(step.ask_line(), pr9::text::remove(30));
        assert!(asked.is_empty(), "agreed at the question");
        assert_eq!(host.applied, vec![(items(200), 30)]);
        assert_eq!(line, "");
    }

    /// Fix round 4, M1: recording switched off from outside while the recount question is open, then yes: the value
    /// handed to PR 9 is built on the settings read after the question, so recording stays off.
    #[test]
    fn m1_recording_switched_off_during_the_recount_question_stays_off() {
        let off = ClipSettings { record: false, ..items(100) };
        let mut host = FakeLimits::new(vec![items(100), items(100), items(100), off], vec![Some(5), Some(5), Some(6)], vec![pr9::Agreed::Recount(6)]);
        let (_, asked, line) = run(items(50), &mut host, true);
        assert_eq!(asked, vec![pr9::text::remove(6)]);
        assert_eq!(host.applied, vec![(items(50), 5), (ClipSettings { max_items: 50, ..off }, 6)]);
        assert!(!host.applied[1].0.record, "recording stays off");
        assert_eq!(line, "");
    }

    /// Fix round 4, M1: the three limits changed from outside while a question is open: that answer is not used; the
    /// new count is asked while a round remains, and applied on the new settings. Changed at every question until
    /// the rounds are used up: nothing is applied and the result says the limits were kept.
    #[test]
    fn m1_an_answer_on_limits_changed_meanwhile_is_not_used() {
        use ft_prefs_core::backup::text;
        let moved = pr9::Agreed::Recount(7);
        let mut host = FakeLimits::new(vec![items(100), items(100), items(100), items(80), items(80), items(80)], vec![Some(5), Some(5), Some(7), Some(3)], vec![moved]);
        let (_, asked, line) = run(items(50), &mut host, true);
        assert_eq!(asked, vec![pr9::text::remove(7), pr9::text::remove(3)], "asked again on the new count");
        assert_eq!(host.applied, vec![(items(50), 5), (items(50), 3)], "never with the answer to 7");
        assert_eq!(line, "");
        let clips = vec![items(100), items(100), items(110), items(110), items(120), items(120), items(130), items(130), items(140)];
        let mut host = FakeLimits::new(clips, vec![Some(1), Some(2)], Vec::new());
        let (_, asked, line) = run(items(50), &mut host, true);
        assert_eq!(asked.len(), LIMITS_ROUNDS);
        assert!(host.applied.is_empty());
        assert_eq!(line, lang::sentences([pr9::text::BUSY.s(), text::LIMITS_KEPT.s()]));
    }

    /// Fix round 4, M2: the question said the count is unknown (no engine yet), and the engine attaches while it is
    /// open, so the count at the step is 0. The limits stay for the run, and the result is the unknown-count line;
    /// the same for an import's raise and a restore's defaults (lower than the stored).
    #[test]
    fn m2_an_unknown_count_at_the_question_keeps_the_limits_for_the_run() {
        use ft_prefs_core::backup::text;
        for (what, stored, wanted) in [("import", items(100), items(200)), ("restore", items(3000), ClipSettings::default())] {
            let mut host = FakeLimits::new(vec![stored], vec![None, Some(0)], Vec::new());
            let (step, asked, line) = run(wanted, &mut host, true);
            assert_eq!(step.asked, LimitsAsked::Unknown, "{what}");
            assert_eq!(step.ask_line(), text::LIMITS_UNKNOWN, "{what}");
            assert!(asked.is_empty() && host.applied.is_empty(), "{what}: PR 9's step is not called");
            assert_eq!(line, text::LIMITS_UNKNOWN_KEPT, "{what}");
        }
    }

    /// G2 3: a count that keeps moving. Each question after the first answer is followed by an attempt with it;
    /// when the rounds are used up the step ends with the kept-limits result and asks nothing more.
    #[test]
    fn g2_3_the_recount_asks_only_while_an_attempt_remains() {
        use ft_prefs_core::backup::text;
        let moved = |m| pr9::Agreed::Recount(m);
        let mut host = FakeLimits::new(vec![items(100)], vec![Some(5), Some(6), Some(7), Some(8)], vec![moved(6), moved(7), moved(8), moved(9)]);
        let (_, asked, line) = run(items(50), &mut host, true);
        assert_eq!(host.applied.len(), LIMITS_ROUNDS);
        assert_eq!(asked, vec![pr9::text::remove(6), pr9::text::remove(7), pr9::text::remove(8)], "each question has its attempt");
        assert_eq!(line, lang::sentences([pr9::text::BUSY.s(), text::LIMITS_KEPT.s()]));
    }

    /// G2 2: PR 9's Waiting (the new limits stayed stored, held) is said in PR 9's own words alone; another reason
    /// comes with the kept-limits line. The question that names a count does not say the clipboard history is
    /// unaffected.
    #[test]
    fn g2_2_the_texts_follow_what_happened() {
        use ft_prefs_core::backup::text;
        let mut host = FakeLimits::new(vec![items(100)], vec![Some(5)], vec![pr9::Agreed::NotDone(pr9::text::WAITING.s())]);
        let (_, _, line) = run(items(50), &mut host, true);
        assert_eq!(line, pr9::text::WAITING);
        let mut host = FakeLimits::new(vec![items(100)], vec![Some(5)], vec![pr9::Agreed::NotDone(pr9::text::BUSY.s())]);
        let (_, _, line) = run(items(50), &mut host, true);
        assert_eq!(line, lang::sentences([pr9::text::BUSY.s(), text::LIMITS_KEPT.s()]));
        assert!(!text::IMPORT_ASK_REMOVING.contains("剪贴板历史") && text::IMPORT_ASK_REMOVING.ends_with("使用历史不受影响。"));
        assert!(!text::RESTORE_ASK_REMOVING.contains("剪贴板历史") && text::RESTORE_ASK_REMOVING.ends_with("使用历史不受影响。"));
    }
}
