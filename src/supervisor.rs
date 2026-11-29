//! Общие примитивы супервизора фоновых задач.
//!
//! Legacy не перезапускал media bridge: его смерть означала потерю данных
//! навсегда. Здесь каждая фоновая задача (SMTC-ридер, резолвер, Discord)
//! может использовать экспоненциальный backoff, чтобы не перезапускаться
//! в tight loop.

use std::time::Duration;

/// Экспоненциальная задержка с потолком.
#[derive(Debug, Clone)]
pub struct Backoff {
    base: Duration,
    max: Duration,
    attempt: u32,
}

impl Backoff {
    pub fn new(base: Duration, max: Duration) -> Self {
        Self {
            base,
            max: max.max(base),
            attempt: 0,
        }
    }

    /// Сколько ждать перед следующей попыткой; затем увеличивает счётчик.
    pub fn next_delay(&mut self) -> Duration {
        let factor = 1u32 << self.attempt.min(16);
        let delay = self.base.saturating_mul(factor).min(self.max);
        self.attempt = self.attempt.saturating_add(1);
        delay
    }

    /// Сбрасывает backoff после успешного цикла.
    pub fn reset(&mut self) {
        self.attempt = 0;
    }

    pub fn attempt(&self) -> u32 {
        self.attempt
    }
}

/// Сон, который просыпается раньше при выставлении `stop`.
pub fn sleep_unless_stopped(stop: &std::sync::atomic::AtomicBool, total: Duration) {
    use std::sync::atomic::Ordering;
    const STEP: Duration = Duration::from_millis(50);
    let mut slept = Duration::ZERO;
    while slept < total {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        let step = STEP.min(total - slept);
        std::thread::sleep(step);
        slept += step;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    #[test]
    fn backoff_is_exponential_and_capped() {
        let mut backoff = Backoff::new(Duration::from_secs(1), Duration::from_secs(5));
        assert_eq!(backoff.next_delay(), Duration::from_secs(1));
        assert_eq!(backoff.next_delay(), Duration::from_secs(2));
        assert_eq!(backoff.next_delay(), Duration::from_secs(4));
        assert_eq!(backoff.next_delay(), Duration::from_secs(5));
        assert_eq!(backoff.next_delay(), Duration::from_secs(5));
        assert_eq!(backoff.attempt(), 5);
        backoff.reset();
        assert_eq!(backoff.next_delay(), Duration::from_secs(1));
    }

    #[test]
    fn sleep_unless_stopped_returns_early() {
        let stop = AtomicBool::new(true);
        let start = std::time::Instant::now();
        sleep_unless_stopped(&stop, Duration::from_secs(5));
        assert!(start.elapsed() < Duration::from_secs(1));
    }
}
