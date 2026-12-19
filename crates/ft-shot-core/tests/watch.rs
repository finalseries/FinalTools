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
fn heartbeat_starts_at_spawn_and_only_pong_extends_it() {
    let mut m = Monitor::new(true);
    m.handle(0, Started);
    assert!(m.handle(249, Tick).is_empty());
    assert_eq!(m.handle(250, Tick), [Send(ToHelper::Ping {})]);
    assert_eq!(m.handle(999, Tick), [Send(ToHelper::Ping {})]);
    assert_eq!(m.handle(1000, Tick), [Kill]);
    assert_eq!(m.handle(1001, Exited), [Notify(N::Crashed)]);
    assert_eq!(m.crashes(), 1);
    start(&mut m, 1100);
    m.handle(1800, msg(FromHelper::Pong {}));
    assert_eq!(m.handle(2799, Tick), [Send(ToHelper::Ping {})]);
    assert_eq!(m.handle(2800, msg(FromHelper::Pong {})), [Kill]);
    assert_eq!(m.crashes(), 2);
    assert!(m.handle(2800, msg(FromHelper::Crashing {})).is_empty());
    m.handle(2800, Exited);
    assert_eq!(m.crashes(), 2);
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
    for e in [Tick, Started, Invoke, EndPlugin, msg(FromHelper::Pong {})] {
        assert!(m.handle(2000, e).is_empty());
    }
    assert_eq!(m.handle(2001, Exited), [Notify(N::Ended)]);
    assert_eq!(m.handle(2002, Invoke), [StartHelper]);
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
    assert_eq!(m.handle(23_000, Tick), [Kill]);
    assert_eq!(m.handle(23_001, Exited), [Notify(N::Crashed), Notify(N::Paused)]);
    assert_eq!(m.status(), Status::Paused);
    assert!(m.status().actions_and_hotkeys());
    assert_eq!(m.handle(23_002, Invoke), [Notify(N::Paused)]);
    assert!(m.handle(23_003, Started).is_empty());
    let restarted = Monitor::new(true);
    assert_eq!((restarted.status(), restarted.crashes()), (Status::Enabled, 0));
    m.handle(23_004, Enable);
    assert_eq!(m.crashes(), 0);
    assert_eq!(m.handle(23_005, Invoke), [StartHelper]);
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
    assert!(!m.needs_confirmation(999));
    assert_eq!(
        m.handle(1000, Request(source)),
        [Confirm {
            source,
            hung: true,
            default: Choice::Cancel
        }]
    );
    assert_eq!(m.handle(1000, Tick), [Kill]);
    assert_eq!(m.handle(1001, Exited), [Notify(N::Crashed)]);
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
