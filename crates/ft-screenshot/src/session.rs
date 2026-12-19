use ft_shot_core::{
    watch::IdleTimer,
    wire::{FromHelper, State},
};

#[derive(Default)]
pub struct Session {
    timer: IdleTimer,
    state: State,
}

impl Session {
    // Sample on every transition, including work that starts and ends between two timer ticks.
    pub fn observe(&mut self, now: u64, state: State) -> Option<FromHelper> {
        if state != self.state {
            self.state = state;
            self.timer.expired(now, state);
            Some(FromHelper::State(state))
        } else if self.timer.expired(now, state) {
            Some(FromHelper::IdleExit {})
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_shot_core::watch::IDLE;

    #[test]
    fn sub_tick_overlay_and_hidden_pins_restart_the_full_idle_interval() {
        let mut session = Session::default();
        let idle = State::default();
        let overlay = State {
            overlay: true,
            overlay_window: Some(1),
            ..idle
        };
        let pin = State {
            pins: 1,
            hidden_pins: 1,
            ..idle
        };
        assert_eq!(session.observe(0, idle), None);
        for (now, state) in [(IDLE - 1, overlay), (IDLE, idle), (IDLE + 1, pin)] {
            assert_eq!(session.observe(now, state), Some(FromHelper::State(state)));
        }
        assert_eq!(session.observe(IDLE * 3, pin), None);
        assert_eq!(
            session.observe(IDLE * 4, idle),
            Some(FromHelper::State(idle))
        );
        assert_eq!(session.observe(IDLE * 5 - 1, idle), None);
        assert_eq!(
            session.observe(IDLE * 5, idle),
            Some(FromHelper::IdleExit {})
        );
    }
}
