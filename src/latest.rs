use std::sync::{Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

pub struct Latest<T> {
    state: Mutex<State<T>>,
    changed: Condvar,
}

struct State<T> {
    value: Option<T>,
    version: u64,
    closed: bool,
}

pub struct Tick<T> {
    pub version: u64,
    pub value: T,
}

pub enum Waited<T> {
    Fresh(Tick<T>),
    Timeout,
    Closed,
}

impl<T> Default for Latest<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> Latest<T> {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(State {
                value: None,
                version: 0,
                closed: false,
            }),
            changed: Condvar::new(),
        }
    }

    pub fn publish(&self, value: T) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.value = Some(value);
        state.version = state.version.wrapping_add(1);
        self.changed.notify_all();
    }

    pub fn close(&self) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.closed = true;
        self.changed.notify_all();
    }

    pub fn version(&self) -> u64 {
        self.state.lock().unwrap_or_else(PoisonError::into_inner).version
    }
}

impl<T: Clone> Latest<T> {
    pub fn wait_after(&self, seen: u64, timeout: Duration) -> Waited<T> {
        let deadline = Instant::now() + timeout;
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            if state.version > seen {
                if let Some(value) = state.value.clone() {
                    return Waited::Fresh(Tick {
                        version: state.version,
                        value,
                    });
                }
            }
            if state.closed {
                return Waited::Closed;
            }
            let now = Instant::now();
            if now >= deadline {
                return Waited::Timeout;
            }
            let (next, result) = self
                .changed
                .wait_timeout(state, deadline - now)
                .unwrap_or_else(PoisonError::into_inner);
            state = next;
            if result.timed_out() && state.version <= seen && !state.closed {
                return Waited::Timeout;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::thread;

    #[test]
    fn wait_after_returns_published_value_once() {
        let slot = Latest::new();
        slot.publish(7u32);
        match slot.wait_after(0, Duration::from_millis(10)) {
            Waited::Fresh(tick) => {
                assert_eq!(tick.value, 7);
                assert_eq!(tick.version, 1);
            }
            _ => panic!("expected a fresh value"),
        }
        assert!(matches!(
            slot.wait_after(1, Duration::from_millis(10)),
            Waited::Timeout
        ));
    }

    #[test]
    fn published_from_another_thread_wakes_the_waiter() {
        let slot = Arc::new(Latest::new());
        let producer = {
            let slot = Arc::clone(&slot);
            thread::spawn(move || {
                thread::sleep(Duration::from_millis(20));
                slot.publish("ready");
            })
        };
        match slot.wait_after(0, Duration::from_secs(2)) {
            Waited::Fresh(tick) => assert_eq!(tick.value, "ready"),
            _ => panic!("expected the producer value"),
        }
        producer.join().expect("join");
    }

    #[test]
    fn close_unblocks_waiters() {
        let slot: Latest<u32> = Latest::new();
        slot.close();
        assert!(matches!(
            slot.wait_after(0, Duration::from_secs(1)),
            Waited::Closed
        ));
    }
}
