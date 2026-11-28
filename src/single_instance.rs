use ::windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
use ::windows::Win32::System::Threading::CreateMutexW;
use ::windows::core::HSTRING;
use tracing::{info, warn};

use crate::consts::SINGLE_INSTANCE_MUTEX;

pub struct InstanceGuard {
    handle: isize,
    primary: bool,
    name: &'static str,
}

impl InstanceGuard {
    pub fn acquire(name: &'static str) -> Self {
        let wide = HSTRING::from(name);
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
                    primary,
                    name,
                }
            }
            Err(error) => {
                warn!(stage = "instance.mutex_failed", error = %error, name);
                Self {
                    handle: 0,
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
}

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        if self.handle != 0 {
            unsafe {
                let _ = CloseHandle(HANDLE(self.handle as *mut core::ffi::c_void));
            }
            self.handle = 0;
        }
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
}
