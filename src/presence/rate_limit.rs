use std::time::{Duration, Instant};

use crate::consts::RATE_LIMIT_UPDATES;

#[derive(Debug, Default)]
pub struct RateLimiter {
    stamps: Vec<Instant>,
}

impl RateLimiter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn allow(&mut self, now: Instant, window: Duration) -> bool {
        self.stamps
            .retain(|stamp| now.saturating_duration_since(*stamp) < window);
        self.stamps.len() < RATE_LIMIT_UPDATES as usize
    }

    pub fn record(&mut self, now: Instant, window: Duration) {
        self.allow(now, window);
        self.stamps.push(now);
    }

    pub fn len(&self) -> usize {
        self.stamps.len()
    }

    pub fn is_empty(&self) -> bool {
        self.stamps.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::consts::RATE_LIMIT_WINDOW;

    #[test]
    fn allows_five_updates_per_window() {
        let mut limiter = RateLimiter::new();
        let start = Instant::now();
        for index in 0..5 {
            let now = start + Duration::from_millis(index * 100);
            assert!(limiter.allow(now, RATE_LIMIT_WINDOW));
            limiter.record(now, RATE_LIMIT_WINDOW);
        }
        assert!(!limiter.allow(start + Duration::from_secs(1), RATE_LIMIT_WINDOW));
        assert!(limiter.allow(
            start + RATE_LIMIT_WINDOW + Duration::from_millis(1),
            RATE_LIMIT_WINDOW
        ));
    }

    #[test]
    fn expired_stamps_are_pruned() {
        let mut limiter = RateLimiter::new();
        let start = Instant::now();
        for index in 0..5 {
            limiter.record(start + Duration::from_millis(index), RATE_LIMIT_WINDOW);
        }
        assert_eq!(limiter.len(), 5);
        let later = start + RATE_LIMIT_WINDOW + Duration::from_secs(1);
        assert!(limiter.allow(later, RATE_LIMIT_WINDOW));
        assert!(limiter.is_empty());
    }
}
