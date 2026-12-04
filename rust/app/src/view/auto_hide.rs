use std::time::{Duration, Instant};

const IDLE_TIME: Duration = Duration::from_secs(100);
const COUNTDOWN_TIME: Duration = Duration::from_secs(5);
const COPY_TIME: Duration = Duration::from_millis(500);

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Tick {
    Unchanged,
    CountdownChanged,
    Hide,
}

pub(super) struct AutoHide {
    last_activity: Instant,
    copied_at: Option<Instant>,
    pub(super) countdown: Option<u64>,
}

impl AutoHide {
    pub(super) fn new(now: Instant) -> Self {
        Self {
            last_activity: now,
            copied_at: None,
            countdown: None,
        }
    }

    pub(super) fn activity(&mut self, now: Instant) -> bool {
        self.last_activity = now;
        self.countdown.take().is_some()
    }

    pub(super) fn copied(&mut self, now: Instant) {
        self.copied_at = Some(now);
    }

    pub(super) fn reset(&mut self, now: Instant) -> bool {
        self.copied_at = None;
        self.activity(now)
    }

    pub(super) fn tick(&mut self, now: Instant) -> Tick {
        let remaining = IDLE_TIME.saturating_sub(now.duration_since(self.last_activity));
        if remaining.is_zero()
            || self
                .copied_at
                .is_some_and(|copied| now.duration_since(copied) >= COPY_TIME)
        {
            return Tick::Hide;
        }
        let countdown = (remaining <= COUNTDOWN_TIME)
            .then(|| remaining.as_secs() + u64::from(remaining.subsec_nanos() > 0));
        if countdown != self.countdown {
            self.countdown = countdown;
            Tick::CountdownChanged
        } else {
            Tick::Unchanged
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{AutoHide, Tick};
    use std::time::{Duration, Instant};

    #[test]
    fn counts_down_and_restarts_on_input() {
        let start = Instant::now();
        let mut timer = AutoHide::new(start);
        assert_eq!(timer.tick(start + Duration::from_secs(94)), Tick::Unchanged);
        let warning = start + Duration::from_secs(95);
        assert_eq!(timer.tick(warning), Tick::CountdownChanged);
        assert_eq!(timer.countdown, Some(5));
        assert!(timer.activity(warning));
        assert_eq!(
            timer.tick(warning + Duration::from_secs(99)),
            Tick::CountdownChanged
        );
        assert_eq!(timer.countdown, Some(1));
        assert_eq!(timer.tick(warning + Duration::from_secs(100)), Tick::Hide);
    }

    #[test]
    fn copying_hides_after_half_a_second_and_reset_cancels_it() {
        let start = Instant::now();
        let mut timer = AutoHide::new(start);
        timer.copied(start);
        assert_eq!(
            timer.tick(start + Duration::from_millis(499)),
            Tick::Unchanged
        );
        assert_eq!(timer.tick(start + Duration::from_millis(500)), Tick::Hide);
        timer.reset(start + Duration::from_millis(500));
        assert_eq!(timer.tick(start + Duration::from_secs(1)), Tick::Unchanged);
    }
}
