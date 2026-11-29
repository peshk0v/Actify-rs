//! Рабочий стол: окна, браузерные вкладки (UIA) и IDE-активность на один тик.
//!
//! SMTC сам по себе не знает, какая страница браузера или какая IDE активна:
//! снимок Win32/UIA собирается здесь, на отдельном MTA-потоке рядом с
//! SMTC-поллером, и публикуется в [`Latest`] для ядра. Опрос идёт реже SMTC
//! (UIA на 120 мс бюджета на окно), поэтому вынесен в собственный поток и не
//! задерживает чтение медиа-сессии.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use tracing::{debug, info, warn};

use crate::browser::host::BrowserWorld;
use crate::ide;
use crate::latest::Latest;
use crate::supervisor::Backoff;

/// Интервал опроса рабочего стола. UIA дороже SMTC, а переключение окон
/// пользователь воспринимает с задержкой в сотни миллисекунд.
pub const DESKTOP_POLL_INTERVAL: Duration = Duration::from_millis(900);
/// Пауза после ошибки опроса.
const DESKTOP_RESTART_BASE: Duration = Duration::from_secs(2);
const DESKTOP_RESTART_MAX: Duration = Duration::from_secs(30);

/// Что видно на рабочем столе в момент опроса.
#[derive(Debug, Clone, Default)]
pub struct DesktopSnapshot {
    pub world: BrowserWorld,
    pub development: Option<crate::model::Track>,
    pub captured_at_ms: u64,
}

impl DesktopSnapshot {
    /// Есть ли окно IDE на переднем плане.
    pub fn development_foreground(&self) -> bool {
        self.development.as_ref().is_some_and(|track| track.foreground)
    }
}

/// Один опрос: окна, UIA каждого браузерного окна, IDE.
pub fn read_once(previous_browser_handle: i64) -> DesktopSnapshot {
    let world = BrowserWorld::collect(previous_browser_handle);
    let development = ide::read_development_current(&world.visible);
    DesktopSnapshot {
        world,
        development,
        captured_at_ms: crate::model::now_unix_ms(),
    }
}

/// Живой опрос рабочего стола.
pub struct DesktopPoller {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl DesktopPoller {
    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.thread.take()
            && handle.join().is_err()
        {
            warn!(stage = "desktop.poller_panicked");
        }
    }
}

impl Drop for DesktopPoller {
    fn drop(&mut self) {
        self.stop();
    }
}

pub fn spawn(slot: Arc<Latest<DesktopSnapshot>>) -> DesktopPoller {
    let stop = Arc::new(AtomicBool::new(false));
    let thread = {
        let stop = Arc::clone(&stop);
        thread::Builder::new()
            .name("actify-desktop".to_string())
            .spawn(move || run(slot, stop))
            .map_err(|error| warn!(stage = "desktop.spawn_failed", error = %error))
            .ok()
    };
    DesktopPoller { stop, thread }
}

fn run(slot: Arc<Latest<DesktopSnapshot>>, stop: Arc<AtomicBool>) {
    info!(
        stage = "desktop.started",
        interval_ms = DESKTOP_POLL_INTERVAL.as_millis() as u64
    );
    let mut backoff = Backoff::new(DESKTOP_RESTART_BASE, DESKTOP_RESTART_MAX);
    let mut last_browser = 0i64;
    while !stop.load(Ordering::Relaxed) {
        let started = Instant::now();
        let snapshot = read_once(last_browser);
        last_browser = snapshot.world.last_browser_handle;
        backoff.reset();
        debug!(
            stage = "desktop.snapshot",
            windows = snapshot.world.visible.len(),
            browsers = snapshot.world.browsers.len(),
            ide = snapshot.development.as_ref().map(|track| track.platform.key()),
        );
        slot.publish(snapshot);
        // Перечитываем `stop` после сна: остановка во время паузы не должна
        // приводить к лишнему опросу UIA.
        crate::supervisor::sleep_unless_stopped(
            &stop,
            DESKTOP_POLL_INTERVAL.saturating_sub(started.elapsed()),
        );
    }
    info!(stage = "desktop.stopped");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_without_ide_is_not_foreground_development() {
        let snapshot = DesktopSnapshot::default();
        assert!(!snapshot.development_foreground());
        assert_eq!(snapshot.captured_at_ms, 0);
    }

    #[test]
    fn poll_interval_is_slower_than_smtc() {
        assert!(DESKTOP_POLL_INTERVAL > crate::consts::SMTC_POLL_INTERVAL);
    }
}
