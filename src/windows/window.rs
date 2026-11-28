//! Перечисление окон Win32 и определение процесса окна.
//!
//! Тонкий слой над `user32`/`kernel32`: используется и для браузерных вкладок,
//! и для IDE-детекта. HTTP/UIA-логика сюда не входит.

use std::collections::HashSet;

use ::windows::Win32::Foundation::{CloseHandle, HWND, LPARAM};
use ::windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use ::windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetForegroundWindow, GetWindowTextLengthW, GetWindowTextW,
    GetWindowThreadProcessId, IsWindowVisible,
};

/// Видимое окно верхнего уровня.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowInfo {
    pub handle: i64,
    pub title: String,
    pub class_name: String,
    pub process: String,
    pub foreground: bool,
}

const BROWSER_PROCESSES: [&str; 7] = [
    "chrome", "msedge", "firefox", "opera", "brave", "vivaldi", "yandex",
];
const BROWSER_CLASSES: [&str; 2] = ["Chrome_WidgetWin_1", "MozillaWindowClass"];

struct EnumState {
    windows: Vec<WindowInfo>,
    seen: HashSet<i64>,
}

pub fn foreground_handle() -> i64 {
    let handle = unsafe { GetForegroundWindow() };
    handle.0 as i64
}

pub fn foreground_title() -> String {
    let handle = unsafe { GetForegroundWindow() };
    if handle.0.is_null() {
        return String::new();
    }
    window_text(handle)
}

fn window_text(handle: HWND) -> String {
    let length = unsafe { GetWindowTextLengthW(handle) };
    if length <= 0 {
        return String::new();
    }
    let mut buffer = vec![0u16; length as usize + 1];
    let written = unsafe { GetWindowTextW(handle, &mut buffer) };
    if written <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buffer[..written as usize])
}

fn class_name(handle: HWND) -> String {
    let mut buffer = vec![0u16; 256];
    let written = unsafe { GetClassNameW(handle, &mut buffer) };
    if written <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buffer[..written as usize])
}

/// Имя процесса без расширения, в нижнем регистре.
pub fn process_name(pid: u32) -> String {
    if pid == 0 {
        return String::new();
    }
    let Ok(handle) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }) else {
        return String::new();
    };
    let mut buffer = vec![0u16; 1024];
    let mut size = buffer.len() as u32;
    let result = unsafe {
        QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            ::windows::core::PWSTR(buffer.as_mut_ptr()),
            &mut size,
        )
    };
    let _ = unsafe { CloseHandle(handle) };
    if result.is_err() || size == 0 {
        return String::new();
    }
    let path = String::from_utf16_lossy(&buffer[..size as usize]);
    path.rsplit(['\\', '/'])
        .next()
        .unwrap_or_default()
        .trim_end_matches(".exe")
        .to_lowercase()
}

pub fn is_browser_process(process: &str) -> bool {
    let process = process.to_lowercase();
    BROWSER_PROCESSES.contains(&process.as_str())
}

fn is_browser_class(class_name: &str) -> bool {
    BROWSER_CLASSES
        .iter()
        .any(|candidate| class_name.eq_ignore_ascii_case(candidate))
}

/// Описание конкретного окна по handle.
pub fn describe(handle: i64) -> Option<WindowInfo> {
    if handle == 0 {
        return None;
    }
    let hwnd = HWND(handle as *mut core::ffi::c_void);
    let title = window_text(hwnd).trim().to_string();
    let mut pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    Some(WindowInfo {
        handle,
        title,
        class_name: class_name(hwnd),
        process: process_name(pid),
        foreground: handle == foreground_handle(),
    })
}

/// Является ли окно браузерным (процесс или класс Chromium/Firefox).
pub fn is_browser_window(window: &WindowInfo) -> bool {
    is_browser_process(&window.process) || is_browser_class(&window.class_name)
}

/// Все видимые окна верхнего уровня в z-порядке (сверху вниз).
///
/// `include` фильтрует окна до нужных: например, только браузерные окна.
pub fn visible_windows() -> Vec<WindowInfo> {
    let foreground = foreground_handle();
    let mut state = EnumState {
        windows: Vec::new(),
        seen: HashSet::new(),
    };
    let pointer = &mut state as *mut EnumState as isize;
    unsafe {
        let _ = EnumWindows(Some(enum_window), LPARAM(pointer));
    }
    for window in &mut state.windows {
        window.foreground = window.handle == foreground;
    }
    state.windows
}

unsafe extern "system" fn enum_window(handle: HWND, lparam: LPARAM) -> ::windows::core::BOOL {
    let state = unsafe { &mut *(lparam.0 as *mut EnumState) };
    let handle_value = handle.0 as i64;
    if !unsafe { IsWindowVisible(handle) }.as_bool() || !state.seen.insert(handle_value) {
        return true.into();
    }
    let title = window_text(handle);
    if title.trim().is_empty() {
        return true.into();
    }
    let mut pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(handle, Some(&mut pid));
    }
    let class_name = class_name(handle);
    let process = process_name(pid);
    state.windows.push(WindowInfo {
        handle: handle_value,
        title: title.trim().to_string(),
        class_name,
        process,
        foreground: false,
    });
    true.into()
}

/// Окна браузеров (класс Chromium/Firefox и известный процесс).
pub fn browser_windows(windows: &[WindowInfo]) -> Vec<WindowInfo> {
    windows
        .iter()
        .filter(|window| is_browser_process(&window.process) || is_browser_class(&window.class_name))
        .cloned()
        .collect()
}

/// Самое верхнее видимое браузерное окно.
pub fn most_recent_browser(windows: &[WindowInfo]) -> Option<i64> {
    windows
        .iter()
        .find(|window| is_browser_process(&window.process) || is_browser_class(&window.class_name))
        .map(|window| window.handle)
}

/// Окно, принадлежащее foreground-процессу.
pub fn foreground_window(windows: &[WindowInfo]) -> Option<&WindowInfo> {
    windows.iter().find(|window| window.foreground)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(handle: i64, process: &str, class_name: &str, title: &str, foreground: bool) -> WindowInfo {
        WindowInfo {
            handle,
            title: title.to_string(),
            class_name: class_name.to_string(),
            process: process.to_string(),
            foreground,
        }
    }

    #[test]
    fn browser_processes_are_recognized_case_insensitively() {
        for process in BROWSER_PROCESSES {
            assert!(is_browser_process(&process.to_uppercase()), "{process}");
        }
        assert!(is_browser_process("msedge"));
        assert!(!is_browser_process("spotify"));
        assert!(!is_browser_process("code"));
    }

    #[test]
    fn browser_windows_include_class_only_matches() {
        let windows = vec![
            window(1, "unknown", "Chrome_WidgetWin_1", "Tab", false),
            window(2, "firefox", "MozillaWindowClass", "Tab", false),
            window(3, "explorer", "CabinetWClass", "Folder", true),
        ];
        let browsers = browser_windows(&windows);
        assert_eq!(browsers.len(), 2);
        assert_eq!(most_recent_browser(&windows), Some(1));
        assert_eq!(most_recent_browser(&windows[2..]), None);
    }

    #[test]
    fn foreground_window_is_found_by_flag() {
        let windows = vec![
            window(1, "chrome", "Chrome_WidgetWin_1", "A", false),
            window(2, "code", "Chrome_WidgetWin_1", "B", true),
        ];
        assert_eq!(foreground_window(&windows).map(|item| item.handle), Some(2));
    }
}
