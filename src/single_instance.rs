use std::sync::atomic::{AtomicIsize, Ordering};

use ::windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_OBJECT_0};
use ::windows::Win32::System::Threading::{CreateEventW, CreateMutexW, SetEvent, WaitForSingleObject};
use ::windows::core::HSTRING;
use tracing::{info, warn};

use crate::consts::SINGLE_INSTANCE_MUTEX;

/// Событие, которым второй экземпляр просит первичный показать окно.
static SHOW_EVENT: AtomicIsize = AtomicIsize::new(0);

fn show_event_name(name: &str) -> HSTRING {
    // В имени объекта ядра обратный слэш допустим только в префиксе `Local\`.
    HSTRING::from(format!("{name}ShowWindow"))
}

fn raw_handle(handle: isize) -> HANDLE {
    HANDLE(handle as *mut core::ffi::c_void)
}

/// Просит первичный экземпляр показать окно (вызывает вторичный).
pub fn signal_show() {
    let handle = SHOW_EVENT.load(Ordering::Relaxed);
    if handle != 0 {
        unsafe {
            let _ = SetEvent(raw_handle(handle));
        }
    }
}

/// Снимает запрос на показ окна (проверяет первичный экземпляр).
pub fn take_show_request() -> bool {
    let handle = SHOW_EVENT.load(Ordering::Relaxed);
    handle != 0 && unsafe { WaitForSingleObject(raw_handle(handle), 0) == WAIT_OBJECT_0 }
}

pub struct InstanceGuard {
    handle: isize,
    show_event: isize,
    primary: bool,
    name: &'static str,
}

impl InstanceGuard {
    pub fn acquire(name: &'static str) -> Self {
        let wide = HSTRING::from(name);
        let shown = show_event_name(name);
        // Событие создаётся в обоих экземплярах: второй получит уже существующий объект.
        let show_event = unsafe {
            match CreateEventW(None, false, false, &shown) {
                Ok(handle) => handle.0 as isize,
                Err(error) => {
                    warn!(stage = "instance.show_event_failed", error = %error, name);
                    0
                }
            }
        };
        SHOW_EVENT.store(show_event, Ordering::Relaxed);
        match unsafe { CreateMutexW(None, false, &wide) } {
            Ok(handle) => {
                let raw = handle.0 as isize;
                let primary = unsafe { GetLastError() } != ERROR_ALREADY_EXISTS;
                if primary {
                    info!(stage = "instance.acquired", name);
                } else {
                    warn!(stage = "instance.already_running", name);
                }
                Self {
                    handle: raw,
                    show_event,
                    primary,
                    name,
                }
            }
            Err(error) => {
                warn!(stage = "instance.mutex_failed", error = %error, name);
                Self {
                    handle: 0,
                    show_event,
                    primary: true,
                    name,
                }
            }
        }
    }

    pub fn primary() -> Self {
        Self::acquire(SINGLE_INSTANCE_MUTEX)
    }

    pub fn is_primary(&self) -> bool {
        self.primary
    }

    pub fn name(&self) -> &'static str {
        self.name
    }

    /// Сигнал «покажи окно» для уже запущенного экземпляра.
    pub fn request_show(&self) {
        if self.show_event != 0 {
            unsafe {
                let _ = SetEvent(raw_handle(self.show_event));
            }
        }
    }

    /// Был ли запрос на показ окна с прошлой проверки.
    pub fn take_show_request(&self) -> bool {
        self.show_event != 0
            && unsafe { WaitForSingleObject(raw_handle(self.show_event), 0) == WAIT_OBJECT_0 }
    }
}

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        for handle in [self.handle, self.show_event] {
            if handle != 0 {
                unsafe {
                    let _ = CloseHandle(raw_handle(handle));
                }
            }
        }
        self.handle = 0;
        self.show_event = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_guard_is_primary_and_second_is_not() {
        let first = InstanceGuard::acquire("Local\\ActifyRsTestMutexA");
        assert!(first.is_primary());
        let second = InstanceGuard::acquire("Local\\ActifyRsTestMutexA");
        assert!(!second.is_primary());
    }

    #[test]
    fn guard_reports_its_name() {
        let guard = InstanceGuard::acquire("Local\\ActifyRsTestMutexB");
        assert_eq!(guard.name(), "Local\\ActifyRsTestMutexB");
    }

    #[test]
    fn mutex_is_released_after_drop() {
        {
            let guard = InstanceGuard::acquire("Local\\ActifyRsTestMutexC");
            assert!(guard.is_primary());
        }
        let guard = InstanceGuard::acquire("Local\\ActifyRsTestMutexC");
        assert!(guard.is_primary());
    }

    #[test]
    fn show_request_is_delivered_once() {
        let guard = InstanceGuard::acquire("Local\\ActifyRsTestShow");
        assert!(!guard.take_show_request());
        guard.request_show();
        assert!(guard.take_show_request());
        assert!(!guard.take_show_request());
    }
}
