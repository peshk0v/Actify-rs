use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

/// Канал «последнее значение важнее очереди».
///
/// Один `Latest` — один подписчик: снимок публикуется в mpsc, поэтому SMTC-поллер
/// и рабочий цикл ядра не теряют события и не буферизуют устаревшие значения.
pub struct Latest<T> {
    sender: Mutex<Option<Sender<T>>>,
    receiver: Mutex<mpsc::Receiver<T>>,
    version: AtomicU64,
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
        let (sender, receiver) = mpsc::channel();
        Self {
            sender: Mutex::new(Some(sender)),
            receiver: Mutex::new(receiver),
            version: AtomicU64::new(0),
        }
    }

    /// Публикует значение. Ошибка доставки не критична: получатель мог закрыться.
    pub fn publish(&self, value: T) {
        let version = self.version.fetch_add(1, Ordering::AcqRel) + 1;
        let _ = version;
        if let Ok(guard) = self.sender.lock()
            && let Some(sender) = guard.as_ref()
        {
            let _ = sender.send(value);
        }
    }

    /// Закрывает канал: ожидающие получат [`Waited::Closed`].
    pub fn close(&self) {
        if let Ok(mut guard) = self.sender.lock() {
            guard.take();
        }
    }

    pub fn version(&self) -> u64 {
        self.version.load(Ordering::Acquire)
    }

    /// `true`, пока у канала есть отправитель.
    pub fn is_open(&self) -> bool {
        self.sender.lock().map(|guard| guard.is_some()).unwrap_or(false)
    }
}

impl<T: Clone> Latest<T> {
    pub fn wait_after(&self, _seen: u64, timeout: Duration) -> Waited<T> {
        let deadline = Instant::now() + timeout;
        let guard = match self.receiver.lock() {
            Ok(guard) => guard,
            Err(poison) => poison.into_inner(),
        };
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return match guard.try_recv() {
                Ok(value) => Waited::Fresh(Tick {
                    version: self.version(),
                    value,
                }),
                Err(mpsc::TryRecvError::Empty) => Waited::Timeout,
                Err(mpsc::TryRecvError::Disconnected) => Waited::Closed,
            };
        }
        match guard.recv_timeout(remaining) {
            Ok(value) => Waited::Fresh(Tick {
                version: self.version(),
                value,
            }),
            Err(RecvTimeoutError::Timeout) => Waited::Timeout,
            Err(RecvTimeoutError::Disconnected) => Waited::Closed,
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
            Waited::Fresh(tick) => assert_eq!(tick.value, 7),
            _ => panic!("expected a fresh value"),
        }
        assert!(slot.version() >= 1);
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
        assert!(!slot.is_open());
        assert!(matches!(
            slot.wait_after(0, Duration::from_secs(1)),
            Waited::Closed
        ));
    }

    #[test]
    fn zero_timeout_does_not_block() {
        let slot: Latest<u8> = Latest::new();
        assert!(matches!(slot.wait_after(0, Duration::ZERO), Waited::Timeout));
        slot.publish(1);
        assert!(matches!(slot.wait_after(0, Duration::ZERO), Waited::Fresh(_)));
    }

    #[test]
    fn every_value_is_delivered_in_order() {
        let slot = Latest::new();
        slot.publish(1u8);
        slot.publish(2u8);
        let first = match slot.wait_after(0, Duration::from_millis(10)) {
            Waited::Fresh(tick) => tick.value,
            _ => panic!("expected first"),
        };
        let second = match slot.wait_after(0, Duration::from_millis(10)) {
            Waited::Fresh(tick) => tick.value,
            _ => panic!("expected second"),
        };
        assert_eq!((first, second), (1, 2));
    }
}
