use ft_shot_core::{
    notice::{HostNotice as N, Notice},
    watch::*,
    wire::*,
};
use Effect::{Allow, Confirm, Kill, Notify, PollHung, Send, StartHelper};
use Event::*;

fn msg(m: FromHelper) -> Event {
    Message(Ok(m))
}
fn start(m: &mut Monitor, now: u64) {
    assert_eq!(m.handle(now, Started), [Send(ToHelper::Hello { version: VERSION })]);
    assert!(m.handle(now, Invoke).is_empty());
    assert_eq!(m.handle(now, msg(FromHelper::Ready {})), [Effect::Ready]);
}
fn live() -> Monitor {
    let mut m = Monitor::new(true);
    start(&mut m, 0);
    m
}
fn overlay() -> State {
    State {
        overlay: true,
        overlay_window: Some(7),
        ..State::default()
    }
}

#[test]
fn startup_allows_slow_ready_and_ignores_early_pong() {
    let mut m = Monitor::new(true);
    m.handle(0, Started);
    assert!(m.handle(250, Tick).is_empty());
    assert!(m.handle(1000, msg(FromHelper::Pong {})).is_empty());
    assert!(m.handle(4999, Tick).is_empty());
    assert!(!m.needs_confirmation(4999));
    assert_eq!(m.handle(4999, msg(FromHelper::Ready {})), [Effect::Ready]);
    assert!(m.handle(5248, Tick).is_empty());
    assert_eq!(m.handle(5249, Tick), [Send(ToHelper::Ping {})]);
    assert_eq!(m.crashes(), 0);
}

#[test]
fn missed_startup_deadlines_trip_the_breaker_even_if_the_host_ticks_late() {
    let mut m = Monitor::new(true);
    for (attempt, start) in [0, 6000, 12000].into_iter().enumerate() {
        m.handle(start, Started);
        assert!(m.handle(start + 4999, msg(FromHelper::Pong {})).is_empty());
        assert!(m.handle(start + 4999, Tick).is_empty());
        let deadline = start + if attempt == 2 { 11000 } else { 5000 };
        assert_eq!(m.handle(deadline, Tick), [Kill]);
        assert!(m.handle(deadline, msg(FromHelper::Ready {})).is_empty());
        assert_eq!(usize::from(m.crashes()), attempt + 1);
        let mut expected = vec![Notify(N::StartupFailed)];
        if attempt == 2 {
            expected.push(Notify(N::Paused));
        }
        assert_eq!(m.handle(deadline + 1, Exited), expected);
    }
    assert_eq!(m.status(), Status::Paused);
    assert_eq!(N::StartupFailed.text(), "截图扩展启动失败");
}

#[test]
fn only_the_oldest_unanswered_ping_starts_the_timeout() {
    let mut m = live();
    assert!(m.handle(249, Tick).is_empty());
    assert_eq!(m.handle(250, Tick), [Send(ToHelper::Ping {})]);
    for now in [500, 750, 1000] {
        assert_eq!(m.handle(now, Tick), [Send(ToHelper::Ping {})]);
    }
    assert!(m.handle(1249, Tick).is_empty());
    assert_eq!(m.handle(1250, Tick), [Kill]);
    assert!(m.handle(1250, msg(FromHelper::Crashing {})).is_empty());
    assert_eq!(m.handle(1251, Exited), [Notify(N::Crashed)]);
    assert_eq!(m.crashes(), 1);
}

#[test]
fn responsive_helper_survives_random_host_delays_before_and_after_every_ping() {
    let mut seed = 371_u64;
    let mut delay = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        if seed & 4 == 0 {
            seed % 500
        } else {
            seed >> 32
        }
    };
    let mut m = live();
    let mut now = 0;
    let mut last_ping = 0;
    for _ in 0..10_000 {
        now += delay();
        assert!(!m.needs_confirmation(now));
        let out = m.handle(now, Tick);
        if now - last_ping >= POLL {
            assert_eq!(out, [Send(ToHelper::Ping {})]);
            last_ping = now;
            // The reply is already in the pipe when the host resumes.
            now += delay();
            assert!(m.handle(now, msg(FromHelper::Pong {})).is_empty());
        } else {
            assert!(out.is_empty());
        }
        assert_eq!(m.crashes(), 0);
        assert_eq!(m.status(), Status::Enabled);
    }
}

#[test]
fn overlay_blocks_all_actions_except_end_and_polls_only_its_own_window() {
    let mut m = live();
    assert_eq!(m.handle(0, Invoke), [Allow]);
    m.handle(1, msg(FromHelper::State(overlay())));
    for _ in 0..10 {
        assert!(m.handle(2, Invoke).is_empty());
    }
    assert_eq!(m.handle(250, Tick), [Send(ToHelper::Ping {})]);
    assert_eq!(m.handle(251, Tick), [PollHung(7)]);
    assert!(m.handle(252, OverlayHung { window: 7, hung: false }).is_empty());
    assert!(m.handle(252, OverlayHung { window: 9, hung: true }).is_empty());
    assert_eq!(m.handle(253, OverlayHung { window: 7, hung: true }), [Kill]);
    assert_eq!(m.handle(254, Exited), [Notify(N::Hung)]);
    assert_eq!(m.crashes(), 0);
    start(&mut m, 260);
    m.handle(261, msg(FromHelper::State(overlay())));
    assert_eq!(m.handle(262, EndPlugin), [Kill]);
    assert_eq!(m.handle(263, Exited), [Notify(N::Ended)]);
    assert_eq!(m.handle(264, EndPlugin), [Notify(N::NotRunning)]);
}

#[test]
fn timeout_notifies_once_without_releasing_the_process_slot() {
    let mut m = live();
    assert_eq!(m.handle(1, EndPlugin), [Kill]);
    assert!(m.handle(1500, Tick).is_empty());
    assert_eq!(m.handle(1501, Tick), [Notify(N::ExitTimeout)]);
    for e in [Tick, Started, EndPlugin, msg(FromHelper::Pong {})] {
        assert!(m.handle(2000, e).is_empty());
    }
    assert_eq!(m.handle(2001, Exited), [Notify(N::Ended)]);
    assert_eq!(m.handle(2002, Invoke), [StartHelper]);
}

#[test]
fn invocations_during_idle_exit_or_crash_restart_exactly_once_after_exit() {
    for crashing in [false, true] {
        let mut m = live();
        if crashing {
            assert_eq!(m.handle(1, msg(FromHelper::Crashing {})), [Kill]);
        } else {
            assert!(m.handle(1, msg(FromHelper::IdleExit {})).is_empty());
        }
        assert_eq!(m.handle(2, Invoke), [Effect::DeferAction]);
        for now in 3..12 {
            assert!(m.handle(now, Invoke).is_empty());
        }
        if crashing {
            assert_eq!(m.handle(1501, Tick), [Notify(N::ExitTimeout)]);
            assert_eq!(m.handle(1502, Exited), [Notify(N::Crashed), StartHelper]);
        } else {
            assert_eq!(m.handle(12, Exited), [StartHelper]);
        }
        assert!(m.handle(1503, Exited).is_empty());
        start(&mut m, 1504);
        assert_eq!(m.handle(1505, EndPlugin), [Kill]);
        assert_eq!(m.handle(1506, Exited), [Notify(N::Ended)]);
    }
}

#[test]
fn killing_never_prompts_and_exit_or_disable_cancels_a_deferred_action() {
    for source in [EventSource::Disable, EventSource::HostExit] {
        for hung in [false, true] {
            let mut m = live();
            m.handle(1, msg(FromHelper::State(overlay())));
            let event = if hung {
                OverlayHung { window: 7, hung: true }
            } else {
                msg(FromHelper::Crashing {})
            };
            assert_eq!(m.handle(2, event), [Kill]);
            assert!(!m.needs_confirmation(2));
            assert_eq!(m.handle(3, Invoke), [Effect::DeferAction]);
            assert_eq!(m.handle(1502, Tick), [Notify(N::ExitTimeout)]);
            assert!(!m.needs_confirmation(1502));
            assert!(m.handle(1503, Request(source)).is_empty());
            assert!(!m.status().actions_and_hotkeys());
            assert_eq!(
                m.handle(1504, Exited),
                [Notify(if hung { N::Hung } else { N::Crashed })]
            );
        }
    }
}

#[test]
fn idle_timer_requires_thirty_continuous_seconds_without_work() {
    let empty = State::default();
    for busy in [
        overlay(),
        State { pins: 1, ..empty },
        State {
            hidden_pins: 1,
            ..empty
        },
        State { results: 1, ..empty },
        State { dialog: true, ..empty },
        State {
            recognizing: true,
            ..empty
        },
        State { gif: true, ..empty },
    ] {
        let mut timer = IdleTimer::default();
        assert!(!timer.expired(0, empty));
        assert!(!timer.expired(30000, busy));
        assert!(!timer.expired(30001, empty));
        assert!(!timer.expired(60000, empty));
        assert!(timer.expired(60001, empty));
    }
}

#[test]
fn unrequested_exits_crashes_and_timeouts_trip_the_same_breaker() {
    let mut m = live();
    assert_eq!(m.handle(10_000, Exited), [Notify(N::Crashed)]);
    assert_eq!(m.crashes(), 1);
    start(&mut m, 11_000);
    assert_eq!(m.handle(20_999, msg(FromHelper::Crashing {})), [Kill]);
    m.handle(21_001, Exited);
    assert_eq!(m.crashes(), 2);
    start(&mut m, 22_000);
    assert_eq!(m.handle(22_250, Tick), [Send(ToHelper::Ping {})]);
    assert_eq!(m.handle(23_250, Tick), [Kill]);
    assert_eq!(m.handle(23_251, Exited), [Notify(N::Crashed), Notify(N::Paused)]);
    assert_eq!(m.status(), Status::Paused);
    assert!(m.status().actions_and_hotkeys());
    assert_eq!(m.handle(23_252, Invoke), [Notify(N::Paused)]);
    assert!(m.handle(23_253, Started).is_empty());
    let restarted = Monitor::new(true);
    assert_eq!((restarted.status(), restarted.crashes()), (Status::Enabled, 0));
    m.handle(23_254, Enable);
    assert_eq!(m.crashes(), 0);
    assert_eq!(m.handle(23_255, Invoke), [StartHelper]);
}

#[test]
fn forced_exit_does_not_count_and_normal_exit_or_survival_clears_the_streak() {
    let mut m = live();
    m.handle(0, Exited);
    start(&mut m, 1);
    m.handle(2, EndPlugin);
    m.handle(3, Exited);
    assert_eq!(m.crashes(), 1);
    start(&mut m, 4);
    m.handle(5, msg(FromHelper::State(overlay())));
    m.handle(6, OverlayHung { window: 7, hung: true });
    m.handle(7, Exited);
    assert_eq!(m.crashes(), 1);
    start(&mut m, 8);
    m.handle(9, msg(FromHelper::IdleExit {}));
    assert!(m.handle(10, Exited).is_empty());
    assert_eq!(m.crashes(), 0);
    start(&mut m, 11);
    m.handle(12, Exited);
    start(&mut m, 13);
    for n in 1..=20 {
        m.handle(13 + 500 * n, msg(FromHelper::Pong {}));
    }
    assert_eq!(m.crashes(), 1);
    m.handle(10_014, Tick);
    assert_eq!(m.crashes(), 0);
    m.handle(10_015, Exited);
    assert_eq!(m.crashes(), 0);
}

#[test]
fn manual_exit_and_disable_confirm_only_for_data_or_hangs() {
    let empty = State::default();
    for (source, reason, status) in [
        (EventSource::HostExit, QuitReason::HostExit, Status::Exiting),
        (EventSource::Disable, QuitReason::Disable, Status::Disabled),
    ] {
        for state in [empty, overlay(), State { results: 1, ..empty }] {
            let mut m = live();
            m.handle(0, msg(FromHelper::State(state)));
            assert_eq!(m.handle(1, Request(source)), [Send(ToHelper::Quit { reason })]);
            assert_eq!(m.status(), status);
            assert!(m.handle(1000, Tick).is_empty());
            assert_eq!(m.handle(1001, Tick), [Kill]);
        }
        for state in [
            State {
                unexported_marks: true,
                ..overlay()
            },
            State { pins: 1, ..empty },
            State {
                hidden_pins: 1,
                ..empty
            },
            State {
                results: 1,
                dirty_results: 1,
                ..empty
            },
            State {
                recording: true,
                ..empty
            },
            empty,
        ] {
            let mut m = live();
            let hung = state == empty;
            m.handle(0, msg(FromHelper::State(state)));
            m.handle(1, OtherHung(hung));
            assert_eq!(
                m.handle(2, Request(source)),
                [Confirm {
                    source,
                    hung,
                    default: Choice::Cancel
                }]
            );
            assert!(m.handle(3, Answer(Choice::default())).is_empty());
            assert!(m.needs_confirmation(3));
            assert_eq!(m.status(), Status::Enabled);
            m.handle(4, Request(source));
            assert_eq!(m.handle(5, Answer(Choice::Confirm)), [Send(ToHelper::Quit { reason })]);
            assert_eq!(m.status(), status);
            assert!(m.handle(6, Exited).is_empty());
            assert!(m.handle(7, EndPlugin).is_empty());
        }
    }
}

#[test]
fn shutdown_never_prompts_or_waits_for_a_dialog() {
    let mut m = live();
    m.handle(
        1,
        msg(FromHelper::State(State {
            pins: 1,
            ..State::default()
        })),
    );
    m.handle(2, Request(EventSource::Disable));
    assert!(m.handle(3, QueryShutdown).is_empty());
    assert_eq!(m.handle(4, Shutdown), [Kill]);
    m.handle(5, Answer(Choice::Confirm));
    assert_eq!(m.status(), Status::Exiting);
    let mut m = live();
    m.handle(1, OtherHung(true));
    assert_eq!(m.handle(2, QueryShutdown), [Kill]);
}

#[test]
fn mismatch_protocol_failure_and_notices_are_distinct_from_crashes() {
    let mut m = Monitor::new(true);
    m.handle(0, Started);
    m.handle(1, msg(FromHelper::Mismatch {}));
    assert_eq!(m.handle(2, Exited), [Notify(N::Mismatch)]);
    start(&mut m, 3);
    assert_eq!(
        m.handle(4, msg(FromHelper::Notice(Notice::OutOfMemory))),
        [Notify(N::Helper(Notice::OutOfMemory))]
    );
    assert_eq!(
        m.handle(5, Message(Err(Error::InvalidMessage))),
        [Effect::Log(Error::InvalidMessage), Kill]
    );
    assert_eq!(m.handle(6, Exited), [Notify(N::ProtocolError)]);
    assert_eq!(m.crashes(), 0);
}

#[test]
fn arbitrary_sequences_preserve_lifecycle_invariants() {
    let mut seed = 70891_u64;
    for _ in 0..400 {
        let mut m = Monitor::new(true);
        let mut killing = false;
        let mut now = 0;
        for _ in 0..200 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            now += (seed >> 32) % 500;
            let e = match seed % 23 {
                0 | 1 => Started,
                2 => msg(FromHelper::Ready {}),
                3 => msg(FromHelper::Pong {}),
                4 => msg(FromHelper::State(overlay())),
                5 => msg(FromHelper::State(State::default())),
                6 => msg(FromHelper::Crashing {}),
                7 => msg(FromHelper::IdleExit {}),
                8 | 9 => {
                    killing = false;
                    Exited
                }
                10 => OverlayHung { window: 7, hung: true },
                11 => OtherHung(true),
                12 => EndPlugin,
                13 => Request(EventSource::Disable),
                14 => Answer(Choice::Confirm),
                15 => Answer(Choice::Cancel),
                16 => Enable,
                17 => Message(Err(Error::Truncated)),
                18 | 19 => Tick,
                20 => QueryShutdown,
                _ => Invoke,
            };
            for effect in m.handle(now, e) {
                match effect {
                    Kill => {
                        assert!(!killing);
                        killing = true;
                    }
                    Allow | StartHelper | Send(_) | Effect::Ready => assert!(!killing),
                    Confirm { default, .. } => assert_eq!(default, Choice::Cancel),
                    _ => {}
                }
            }
            assert!(m.crashes() <= 3);
            if m.status() == Status::Paused {
                assert_eq!(m.crashes(), 3);
            }
            let invoke = m.handle(now, Invoke);
            if killing || m.status() != Status::Enabled {
                assert!(!invoke.contains(&Allow) && !invoke.contains(&StartHelper));
            }
        }
    }
}

#[test]
fn lost_heartbeat_before_next_poll_also_requires_confirmation() {
    let mut m = live();
    let source = EventSource::Disable;
    assert_eq!(m.handle(250, Tick), [Send(ToHelper::Ping {})]);
    assert!(!m.needs_confirmation(1249));
    assert_eq!(
        m.handle(1250, Request(source)),
        [Confirm {
            source,
            hung: true,
            default: Choice::Cancel
        }]
    );
    assert_eq!(m.handle(1250, Tick), [Kill]);
    assert!(!m.needs_confirmation(1250));
    assert_eq!(m.handle(1251, Exited), [Notify(N::Crashed)]);
}

#[test]
fn disabled_actions_are_hidden_until_enabled() {
    let mut m = Monitor::new(false);
    assert!(!m.status().actions_and_hotkeys());
    assert!(m.handle(0, Invoke).is_empty());
    assert!(m.handle(0, EndPlugin).is_empty());
    m.handle(0, Enable);
    assert!(m.status().actions_and_hotkeys());
    assert_eq!(m.handle(0, Invoke), [StartHelper]);
}

fn languages(tags: &[&str]) -> ft_shot_core::ocr::Languages {
    let list = tags.iter().map(|tag| ft_shot_core::ocr::Language {
        tag: (*tag).into(),
        name: (*tag).into(),
        english: (*tag).into(),
    });
    list.collect::<Vec<_>>().try_into().unwrap()
}
fn listed(tags: &[&str]) -> Event {
    msg(FromHelper::Languages {
        list: Some(languages(tags)),
    })
}
const ASK: Effect = Send(ToHelper::Languages {});

#[test]
fn a_query_starts_the_helper_without_an_action_and_never_swallows_one() {
    let mut m = Monitor::new(true);
    assert_eq!(m.handle(0, QueryLanguages), [Effect::StartForQuery]);
    assert_eq!(m.handle(0, Started).len(), 1);
    assert!(m.handle(1, QueryLanguages).is_empty());
    // The first action is kept for Ready, repeats are dropped as usual.
    assert_eq!(m.handle(2, Invoke), [Effect::DeferAction]);
    assert!(m.handle(3, Invoke).is_empty());
    assert_eq!(m.handle(4, msg(FromHelper::Ready {})), [Effect::Ready, ASK]);
    assert_eq!(
        m.handle(5, listed(&["ja"])),
        [Effect::Languages(Some(languages(&["ja"])))]
    );
    // An action starts the helper as before.
    let mut m = Monitor::new(true);
    assert_eq!(m.handle(0, Invoke), [StartHelper]);
    m.handle(0, Started);
    assert!(m.handle(0, QueryLanguages).is_empty());
    assert!(m.handle(0, Invoke).is_empty());
    assert_eq!(m.handle(1, msg(FromHelper::Ready {})), [Effect::Ready, ASK]);
}

#[test]
fn a_running_helper_answers_each_query_once() {
    let mut m = live();
    assert_eq!(m.handle(0, QueryLanguages), [ASK]);
    assert!(m.handle(0, QueryLanguages).is_empty());
    assert_eq!(
        m.handle(1, msg(FromHelper::Languages { list: None })),
        [Effect::Languages(None)]
    );
    assert!(m.handle(2, listed(&["ja"])).is_empty());
    assert_eq!(m.handle(3, QueryLanguages), [ASK]);
}

#[test]
fn a_query_gets_an_answer_even_if_the_helper_never_gives_one() {
    let mut m = live();
    m.handle(0, QueryLanguages);
    for now in (250..LANGUAGES_TIMEOUT).step_by(250) {
        assert_eq!(m.handle(now, Tick), [Send(ToHelper::Ping {})]);
        m.handle(now, msg(FromHelper::Pong {}));
    }
    assert_eq!(
        m.handle(LANGUAGES_TIMEOUT, Tick),
        [Effect::Languages(None), Send(ToHelper::Ping {})]
    );
    assert!(m.handle(LANGUAGES_TIMEOUT, listed(&["ja"])).is_empty());
    assert_eq!(m.crashes(), 0);

    m.handle(6000, QueryLanguages);
    m.handle(6001, msg(FromHelper::Crashing {}));
    assert_eq!(
        m.handle(6002, Exited),
        [Notify(N::Crashed), Effect::Languages(None)]
    );

    let mut m = Monitor::new(true);
    m.handle(0, QueryLanguages);
    assert_eq!(m.handle(0, LaunchFailed), [Effect::Languages(None)]);
    assert_eq!(m.handle(1, QueryLanguages), [Effect::StartForQuery]);
}

#[test]
fn a_late_list_never_answers_a_newer_query_or_piles_up_requests() {
    let mut m = live();
    assert_eq!(m.handle(0, QueryLanguages), [ASK]);
    let mut now = 0;
    // The first request stays stuck. Later visits send nothing and time out.
    for _ in 0..3 {
        now += LANGUAGES_TIMEOUT;
        assert!(m.handle(now, Tick).contains(&Effect::Languages(None)));
        m.handle(now, msg(FromHelper::Pong {}));
        assert!(m.handle(now, QueryLanguages).is_empty());
    }
    assert_eq!(m.handle(now + 1, listed(&["old"])), [ASK]);
    assert_eq!(
        m.handle(now + 2, listed(&["new"])),
        [Effect::Languages(Some(languages(&["new"])))]
    );
    // Without a newer query the late list only frees the helper.
    m.handle(now + 3, QueryLanguages);
    m.handle(now + 3 + LANGUAGES_TIMEOUT, Tick);
    assert!(m
        .handle(now + 4 + LANGUAGES_TIMEOUT, listed(&["old"]))
        .is_empty());
    assert_eq!(m.handle(now + 5 + LANGUAGES_TIMEOUT, QueryLanguages), [ASK]);
}

#[test]
fn a_query_that_meets_an_ending_helper_goes_to_the_next_one() {
    // Already sent when the idle exit arrives, or asked just after it.
    for before in [true, false] {
        let mut m = live();
        if before {
            assert_eq!(m.handle(30_000, QueryLanguages), [ASK]);
        }
        m.handle(30_000, msg(FromHelper::IdleExit {}));
        assert!(m.handle(30_001, QueryLanguages).is_empty());
        assert_eq!(m.handle(30_002, Exited), [Effect::StartForQuery]);
        m.handle(30_002, Started);
        assert_eq!(
            m.handle(30_003, msg(FromHelper::Ready {})),
            [Effect::Ready, ASK]
        );
    }
    let mut m = live();
    m.handle(30_000, msg(FromHelper::IdleExit {}));
    m.handle(30_001, QueryLanguages);
    assert_eq!(m.handle(30_001, Invoke), [Effect::DeferAction]);
    assert_eq!(m.handle(30_002, Exited), [StartHelper]);
    m.handle(30_002, Started);
    assert_eq!(
        m.handle(30_003, msg(FromHelper::Ready {})),
        [Effect::Ready, ASK]
    );
}

#[test]
fn a_disabled_or_paused_plugin_is_never_started_for_a_query() {
    let mut m = Monitor::new(false);
    assert_eq!(m.handle(0, QueryLanguages), [Effect::Languages(None)]);
    let mut m = live();
    m.handle(0, QueryLanguages);
    m.handle(0, Request(EventSource::Disable));
    assert_eq!(m.handle(1, Exited), [Effect::Languages(None)]);
    assert_eq!(m.status(), Status::Disabled);
}

#[test]
fn each_clipboard_press_survives_a_start_or_a_restart() {
    let mut m = Monitor::new(true);
    assert_eq!(m.handle(0, InvokeEach), [StartHelper]);
    m.handle(0, Started);
    assert_eq!(m.handle(1, InvokeEach), [Effect::DeferAnother]);
    assert!(m.handle(2, Invoke).is_empty());
    assert_eq!(m.handle(3, msg(FromHelper::Ready {})), [Effect::Ready]);
    assert_eq!(m.handle(4, InvokeEach), [Allow]);
    m.handle(5, msg(FromHelper::IdleExit {}));
    assert_eq!(m.handle(6, InvokeEach), [Effect::DeferAction]);
    assert_eq!(m.handle(7, InvokeEach), [Effect::DeferAnother]);
    assert!(m.handle(8, Invoke).is_empty());
    assert_eq!(m.handle(9, Exited), [StartHelper]);
}

#[test]
fn each_clipboard_press_still_obeys_the_overlay_the_breaker_and_disable() {
    let mut m = live();
    m.handle(1, msg(FromHelper::State(overlay())));
    assert!(m.handle(2, InvokeEach).is_empty());
    let mut m = Monitor::new(false);
    assert!(m.handle(0, InvokeEach).is_empty());
    // Started to list the languages. The first press takes that process over.
    let mut m = Monitor::new(true);
    assert_eq!(m.handle(0, QueryLanguages), [Effect::StartForQuery]);
    m.handle(0, Started);
    assert_eq!(m.handle(1, InvokeEach), [Effect::DeferAction]);
    assert_eq!(m.handle(2, InvokeEach), [Effect::DeferAnother]);
}

#[test]
fn loading_a_picture_is_not_idle_and_needs_no_confirmation() {
    let loading = State {
        loading: true,
        ..State::default()
    };
    assert!(!loading.idle());
    assert!(!loading.needs_confirmation());
}

#[test]
fn pins_are_known_only_while_their_helper_lives() {
    let mut m = live();
    assert_eq!(m.pins(), (0, 0));
    let state = |pins, hidden_pins| {
        msg(FromHelper::State(State {
            pins,
            hidden_pins,
            ..State::default()
        }))
    };
    m.handle(1, state(3, 1));
    assert_eq!(m.pins(), (3, 1));
    m.handle(2, state(0, 0));
    assert_eq!(m.pins(), (0, 0));
    m.handle(3, state(2, 0));
    m.handle(4, Exited);
    assert_eq!(m.pins(), (0, 0));
}

/// 15's REQ-1505. A film is closed, and told, after the host asked the helper to end.
#[test]
fn what_was_made_is_passed_on_also_while_the_helper_ends() {
    let made = Made {
        kind: Kind::Film,
        at: 1,
        program: None,
        length_ms: Some(1),
        out: Out::Saved(vec![1]),
    };
    let told = || msg(FromHelper::Made(made.clone()));
    let mut m = live();
    assert_eq!(m.handle(1, told()), [Effect::Made(made.clone())]);
    m.handle(2, Request(EventSource::Disable));
    assert_eq!(m.status(), Status::Disabled);
    assert_eq!(m.handle(3, told()), [Effect::Made(made.clone())]);
    assert_eq!(m.handle(2 + QUIT_GRACE, Tick), [Kill]);
    assert_eq!(m.handle(3 + QUIT_GRACE, told()), [Effect::Made(made.clone())]);
    m.handle(4 + QUIT_GRACE, Exited);
    assert!(m.handle(5 + QUIT_GRACE, told()).is_empty());
    let mut early = Monitor::new(true);
    early.handle(0, Started);
    assert!(early.handle(1, told()).contains(&Kill));
}
